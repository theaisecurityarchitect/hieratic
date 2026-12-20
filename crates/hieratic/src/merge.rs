//! The mail merge fields of a file, filled from the data.
//!
//! A merge field names a column of a list. Where the data has a value of
//! that name the field becomes a placeholder, and is filled like one: with
//! the look the field asks for. Fields that are built from merge fields are
//! worked out as Word does it: `IF`, formulas, address blocks and greeting
//! lines. With a list of records the text is written once for each of them,
//! or, as on a sheet of labels, goes on to the next one where it says so.

pub(crate) mod letters;
mod look;
mod people;
mod sum;
mod words;

use std::collections::{BTreeSet, HashMap};
use std::ops::Range;

use serde_json::Value;

use crate::data::Fault;
use crate::edit::{Filler, Tag, Trouble, empty, new_text, shorten};
use crate::format::Decimal;
use crate::places::{el, el_mut, set_attr};
use crate::xml::{Element, Node};

use look::{How, Look};
use sum::Bit as SumBit;

/// In front of the number of a question in a placeholder that stands for a
/// merge field. No file can hold it.
const ASKS: char = '\u{1}';
/// The end of a paragraph inside a field. It holds the properties of the
/// paragraph that ends there.
const ENDS: &str = "\u{1}ends";
/// The name a value is shown by.
const SHOWN: &str = "merged_value";
/// How deep fields are worked out inside one another.
const MAX_DEPTH: usize = 16;
/// The most merge fields of a file.
const MAX_ASKS: usize = 50_000;
/// The most records of a list.
const MAX_RECORDS: usize = 10_000;

// -- What a field asks ------------------------------------------------------

/// What a field asks of the data.
#[derive(Debug, Clone)]
struct Part {
    what: What,
    look: Look,
}

#[derive(Debug, Clone)]
enum What {
    Text(String),
    Value(Column),
    /// Several, one behind the other.
    Row(Vec<Part>),
    /// The number of the record in the list, and among those written.
    Record,
    Written,
    Choice(Box<Test>, Vec<Part>, Vec<Part>),
    Sum(Vec<Part>),
    People(People),
}

/// A column, and what stands around its value if that is not empty.
#[derive(Debug, Clone)]
struct Column {
    /// As the field names it.
    name: String,
    way: Way,
    before: String,
    after: String,
}

/// Where the value of a column is.
#[derive(Debug, Clone)]
enum Way {
    /// In the data, or in an entry of a part that repeats.
    Path(String),
    /// In the data, under a name that no path can hold.
    Value(Value),
    /// Nowhere but in the records.
    Record,
}

/// An address or a greeting.
#[derive(Debug, Clone)]
struct People {
    pieces: Vec<(people::Piece, Option<Column>)>,
    /// Whether the country is written: always, never, or for others than
    /// the one named.
    country: Country,
    /// What a greeting says to somebody without a name.
    nobody: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
enum Country {
    Always,
    Never,
    Besides(Vec<String>),
}

#[derive(Debug, Clone)]
struct Test {
    left: Vec<Part>,
    /// Text in quotes is compared as text.
    text: bool,
    sign: &'static str,
    right: Vec<Part>,
}

#[derive(Debug, Clone)]
enum Ask {
    Say(Part),
    /// The same inside the code of another field.
    Code(Part, bool),
    Test(Test),
    /// On to the next record, always or if a test holds.
    Next(Option<Test>),
    /// Leaves out this copy of the text.
    Skip(Test),
}

/// The records of a list, and which one is written.
#[derive(Debug)]
struct Records {
    rows: Vec<Value>,
    at: usize,
    written: usize,
    skip: bool,
    /// The columns of the rows as they are compared, with their names.
    keys: HashMap<String, Vec<String>>,
    /// The columns that placeholders of the file name.
    named: Vec<String>,
}

/// What the merge fields of a file ask, and the list it is written for.
#[derive(Debug, Default)]
pub(crate) struct Merge {
    /// The language numbers and dates are read and shown in.
    lang: String,
    asks: Vec<(Ask, String)>,
    records: Option<Records>,
    /// Whether a line stays that only held empty values.
    pub keeps_blank_lines: bool,
    /// Whether the records follow one another without a new page.
    pub runs_on: bool,
    /// The headers and footers of every copy of the text: the record, and
    /// the relationship in the file.
    margins: Vec<(usize, String)>,
}

/// How two names are compared: Word writes `First_Name` for `First Name`.
fn plain(name: &str) -> String {
    name.trim()
        .chars()
        .map(|c| if c.is_whitespace() { '_' } else { c })
        .collect::<String>()
        .to_lowercase()
}

/// The names of the data, as columns are compared with them.
///
/// The second are the names the file gives to the entries of its repeated
/// parts.
pub(crate) struct Names<'a> {
    names: HashMap<String, String>,
    repeated: BTreeSet<String>,
    data: &'a Value,
    /// What the list of the file calls the parts of an address.
    pub map: HashMap<String, String>,
    /// The columns of the records.
    columns: BTreeSet<String>,
}

impl<'a> Names<'a> {
    pub fn new(data: &'a Value, repeated: BTreeSet<String>) -> Self {
        let mut names = HashMap::new();
        for key in data.as_object().into_iter().flat_map(|o| o.keys()) {
            names.entry(plain(key)).or_insert_with(|| key.clone());
        }
        Self {
            names,
            repeated,
            data,
            map: HashMap::new(),
            columns: BTreeSet::new(),
        }
    }

    /// Takes the columns of a list of records as well.
    pub fn read(&mut self, merge: &Merge) {
        if let Some(records) = &merge.records {
            self.columns.extend(records.keys.keys().cloned());
        }
    }

    /// Where the value of a column is, if it is anywhere.
    fn way(&self, column: &str) -> Option<Way> {
        if let Some(path) = self.find(column) {
            if crate::data::is_a_name(&path) || path.contains('.') {
                return Some(Way::Path(path));
            }
            return Some(Way::Value(self.data.get(&path)?.clone()));
        }
        self.columns.contains(&plain(column)).then_some(Way::Record)
    }

    /// The column with the best of some names.
    fn best(&self, names: &[String]) -> Option<String> {
        names.iter().find_map(|name| {
            let bare = people::bare(name);
            let mut all = self.names.keys().chain(&self.columns);
            all.find(|k| people::bare(k) == bare).cloned()
        })
    }

    /// The name a column means: a value of the data itself, or a way to
    /// one, such as `item.price` in a part that the data repeats.
    fn find(&self, column: &str) -> Option<String> {
        if let Some(key) = self.names.get(&plain(column)) {
            return Some(key.clone());
        }
        let column = column.trim();
        let way = column.contains('.') && column.split('.').all(crate::data::is_a_name);
        if !way {
            return None;
        }
        let (first, rest) = column.split_once('.')?;
        let Some(key) = self.names.get(&plain(first)) else {
            return Some(column.to_owned());
        };
        if self.repeated.contains(first) {
            return Some(column.to_owned());
        }
        // Each step is compared like a whole name. One that is not there
        // stays as it is written, for the message.
        let mut out = key.clone();
        let mut at = self.data.get(key);
        for step in rest.split('.') {
            let there = at.and_then(Value::as_object).and_then(|o| {
                let like = |(k, _): &(&String, &Value)| {
                    crate::data::is_a_name(k) && plain(k) == plain(step)
                };
                o.get_key_value(step).or_else(|| o.iter().find(like))
            });
            out.push('.');
            out.push_str(there.map_or(step, |(k, _)| k));
            at = there.map(|(_, v)| v);
        }
        Some(out)
    }

    /// Whether the data has a value for a column, or for a part of an
    /// address if the column is one.
    pub fn knows(&self, column: &str) -> bool {
        if let Some(key) = column.strip_prefix(ASKS) {
            return self.best(&people::names_of(key, &self.map)).is_some();
        }
        self.names.contains_key(&plain(column))
            || self.columns.contains(&plain(column))
            || column.trim().split_once('.').is_some_and(|(first, _)| {
                self.names.contains_key(&plain(first)) || self.repeated.contains(first)
            })
    }
}

/// The names a part gives to the entries of what it repeats:
/// `{{#each items as it}}`.
pub(crate) fn repeated(root: &Element, out: &mut BTreeSet<String>) {
    let text: String = root.descendants("w:t").iter().map(|t| t.text()).collect();
    for tag in text.split("{{").filter(|t| t.contains("#each")) {
        let tag = tag.split("}}").next().unwrap_or_default();
        let mut words = tag.split_whitespace().skip_while(|w| *w != "as").skip(1);
        out.insert(words.next().unwrap_or("item").to_owned());
    }
}

// -- The code of a field ----------------------------------------------------

/// A piece of the code of a field: a sign with the number of the run it
/// stands in, a field, or something else.
#[derive(Debug, Clone)]
enum Bit {
    Sign(char, usize),
    Field(Range<usize>),
    Thing(usize, Element),
}

impl Bit {
    fn is(&self, sign: char) -> bool {
        matches!(self, Self::Sign(c, _) if *c == sign)
    }

    fn is_space(&self) -> bool {
        matches!(self, Self::Sign(c, _) if c.is_whitespace())
    }
}

fn mark(node: &Node) -> Option<&str> {
    let run = el(node).filter(|e| e.name == "w:r")?;
    run.child("w:fldChar")?.attr("w:fldCharType")
}

/// A field among nodes: its beginning, where its result starts, its end.
#[derive(Debug, Clone, Copy)]
struct Field {
    from: usize,
    shows: Option<usize>,
    to: usize,
}

impl Field {
    fn code(&self) -> Range<usize> {
        self.from + 1..self.shows.unwrap_or(self.to)
    }
}

/// The field that begins at a node, if it ends among them.
fn field_at(nodes: &[Node], from: usize) -> Option<Field> {
    let mut depth = 0usize;
    let mut shows = None;
    for (i, node) in nodes.iter().enumerate().skip(from) {
        match mark(node) {
            Some("begin") => depth += 1,
            Some("separate") if depth == 1 => shows = Some(i),
            Some("end") => {
                depth -= 1;
                if depth == 0 {
                    return Some(Field { from, shows, to: i });
                }
            }
            None if depth == 0 => return None,
            _ => {}
        }
    }
    None
}

/// Cuts the code of a field into signs and the fields in it. Nothing where
/// something stands in it that cannot be read.
fn bits(nodes: &[Node], range: Range<usize>) -> Option<Vec<Bit>> {
    let mut out = Vec::new();
    let mut i = range.start;
    while i < range.end {
        let node = &nodes[i];
        if mark(node) == Some("begin") {
            let field = field_at(nodes, i)?;
            if field.to >= range.end {
                return None;
            }
            out.push(Bit::Field(field.from..field.to + 1));
            i = field.to + 1;
            continue;
        }
        let Some(e) = el(node) else {
            i += 1;
            continue;
        };
        match e.name.as_str() {
            "w:r" => {
                for part in e.elements() {
                    match part.name.as_str() {
                        "w:instrText" | "w:t" => {
                            let text = part.text();
                            let signs = text.chars().map(|c| if c == '\n' { ' ' } else { c });
                            out.extend(signs.map(|c| Bit::Sign(c, i)));
                        }
                        "w:tab" => out.push(Bit::Sign('\t', i)),
                        "w:br" | "w:cr" if part.attr("w:type").is_none() => {
                            out.push(Bit::Sign('\n', i));
                        }
                        "w:rPr" | "w:lastRenderedPageBreak" | "w:commentReference" => {}
                        _ => out.push(Bit::Thing(i, part.clone())),
                    }
                }
            }
            ENDS | "w:tbl" => out.push(Bit::Thing(i, e.clone())),
            // What somebody took out is not read.
            "w:del" | "w:moveFrom" | "w:proofErr" => {}
            name if name.ends_with("Start") || name.ends_with("End") => {}
            _ => return None,
        }
        i += 1;
    }
    Some(out)
}

/// A word of the code: text in quotes or a run of signs.
#[derive(Debug, Clone, Default)]
struct Word {
    quoted: bool,
    bits: Vec<Bit>,
}

struct Words {
    bits: Vec<Bit>,
    at: usize,
}

const OPEN: [char; 4] = ['"', '\u{201C}', '\u{201D}', '\u{201E}'];
const CLOSE: [char; 3] = ['"', '\u{201C}', '\u{201D}'];

impl Words {
    fn peek(&self) -> Option<&Bit> {
        self.bits.get(self.at)
    }

    fn space(&mut self) {
        while self.peek().is_some_and(Bit::is_space) {
            self.at += 1;
        }
    }

    /// The letter of a switch, such as `b` in `\b`.
    fn switch(&mut self) -> Option<char> {
        self.space();
        if !self.peek()?.is('\\') {
            return None;
        }
        let Some(Bit::Sign(c, _)) = self.bits.get(self.at + 1) else {
            return None;
        };
        let c = c.to_ascii_lowercase();
        self.at += 2;
        Some(c)
    }

    /// The next word. In a comparison one that is a field or stands in
    /// quotes ends where the sign begins.
    fn word(&mut self, compares: bool) -> Option<Word> {
        self.space();
        let first = self.peek()?.clone();
        let mut out = Word::default();
        if matches!(first, Bit::Sign(c, _) if OPEN.contains(&c)) {
            out.quoted = true;
            self.at += 1;
            while let Some(bit) = self.peek().cloned() {
                self.at += 1;
                if matches!(bit, Bit::Sign(c, _) if CLOSE.contains(&c)) {
                    break;
                }
                let escapes = bit.is('\\');
                out.bits.push(bit);
                // A backslash keeps the sign behind it.
                if escapes && let Some(next) = self.peek().cloned() {
                    out.bits.push(next);
                    self.at += 1;
                }
            }
            return Some(out);
        }
        while let Some(bit) = self.peek() {
            let quote = matches!(bit, Bit::Sign(c, _) if OPEN.contains(c));
            let sign = compares
                && matches!(bit, Bit::Sign('=' | '<' | '>', _))
                && matches!(out.bits.last(), Some(Bit::Field(_)));
            if bit.is_space() || !out.bits.is_empty() && (quote || sign || bit.is('\\')) {
                break;
            }
            out.bits.push(bit.clone());
            self.at += 1;
        }
        Some(out)
    }

    /// The sign of a comparison.
    fn sign(&mut self) -> Option<&'static str> {
        self.space();
        let sign = |i: usize| match self.bits.get(self.at + i) {
            Some(Bit::Sign(c, _)) => *c,
            _ => ' ',
        };
        let out = match (sign(0), sign(1)) {
            ('<', '>') => "<>",
            ('<', '=') => "<=",
            ('>', '=') => ">=",
            ('<', _) => "<",
            ('>', _) => ">",
            ('=', _) => "=",
            _ => return None,
        };
        self.at += out.len();
        Some(out)
    }
}

/// The text of bits without fields, without the backslashes that keep a
/// sign.
fn text_of(bits: &[Bit]) -> String {
    let mut out = String::new();
    let mut kept = false;
    for bit in bits {
        match bit {
            Bit::Sign('\\', _) if !kept => {
                kept = true;
                continue;
            }
            Bit::Sign(c, _) => out.push(*c),
            Bit::Thing(_, e) if e.name == ENDS => out.push('\n'),
            _ => {}
        }
        kept = false;
    }
    out
}

/// The name of a field: the first word of its code.
fn name_of(bits: &[Bit]) -> String {
    let mut out = String::new();
    for bit in bits.iter().skip_while(|b| b.is_space()) {
        match bit {
            Bit::Sign('=', _) if out.is_empty() => return "=".into(),
            Bit::Sign(c, _) if !c.is_whitespace() && *c != '\\' && *c != '"' => out.push(*c),
            _ => break,
        }
    }
    out.to_ascii_uppercase()
}

const ASKING: [&str; 8] = [
    "MERGEFIELD",
    "ADDRESSBLOCK",
    "GREETINGLINE",
    "MERGEREC",
    "MERGESEQ",
    "NEXT",
    "NEXTIF",
    "SKIPIF",
];

/// Whether a field asks for data, or holds one that does.
fn asks(nodes: &[Node], range: Range<usize>, depth: usize) -> bool {
    let Some(field) = field_at(nodes, range.start) else {
        return false;
    };
    let Some(bits) = bits(nodes, field.code()) else {
        return false;
    };
    let name = name_of(&bits);
    ASKING.contains(&name.as_str())
        || name == "MERGEBARCODE"
        || depth < 2 * MAX_DEPTH
            && bits.iter().any(|b| match b {
                Bit::Field(inner) => asks(nodes, inner.clone(), depth + 1),
                _ => false,
            })
}

/// Why a field is not worked out.
enum Stop {
    /// Only Word knows something in it, such as the number of the page.
    Word,
    Trouble(Trouble),
}

impl From<Trouble> for Stop {
    fn from(trouble: Trouble) -> Self {
        Self::Trouble(trouble)
    }
}

/// Turns the fields of a part into questions.
struct Reader<'a, 'm> {
    names: &'a Names<'a>,
    merge: &'m mut Merge,
    troubles: &'m mut Vec<Trouble>,
    any: bool,
}

impl Reader<'_, '_> {
    fn ask(&mut self, ask: Ask, code: &str) -> String {
        self.any = true;
        if self.merge.asks.len() >= MAX_ASKS {
            self.troubles.push(Trouble::new(format!(
                "the file has more than {MAX_ASKS} mail merge fields"
            )));
            return String::new();
        }
        self.merge.asks.push((ask, code.trim().to_owned()));
        format!("{ASKS}{}", self.merge.asks.len() - 1)
    }

    fn column(&mut self, name: &str) -> Result<Column, Trouble> {
        let way = self.names.way(name).ok_or_else(|| {
            Trouble::hint(
                format!(
                    "the data has no value for the mail merge field \"{}\"",
                    shorten(name)
                ),
                "give a value of this name in the data; spaces may be written as _",
            )
        })?;
        Ok(Column {
            name: name.to_owned(),
            way,
            before: String::new(),
            after: String::new(),
        })
    }

    /// The look behind a switch, or nothing if the switch is another one.
    fn look(
        &self,
        switch: char,
        words: &mut Words,
        look: &mut Look,
        name: &str,
    ) -> Result<bool, Trouble> {
        match switch {
            '#' => look.number = Some(argument(words)),
            '@' => look.date = Some(argument(words)),
            '*' => {
                let how = argument(words);
                match How::read(&how) {
                    Some(how) => look.hows.extend(how),
                    None => {
                        return Err(Trouble::hint(
                            format!(
                                "the mail merge field \"{}\" asks for the look \"\\* {}\", which is not known",
                                shorten(name),
                                shorten(&how)
                            ),
                            "take the switch out of the field, in Word",
                        ));
                    }
                }
            }
            _ => return Ok(false),
        }
        Ok(true)
    }

    /// Reads a field as something that has a value.
    fn part(&mut self, nodes: &[Node], range: Range<usize>, depth: usize) -> Result<Part, Stop> {
        let field = field_at(nodes, range.start).ok_or(Stop::Word)?;
        let bits = bits(nodes, field.code()).ok_or(Stop::Word)?;
        self.part_of(nodes, bits, depth)
    }

    fn part_of(&mut self, nodes: &[Node], bits: Vec<Bit>, depth: usize) -> Result<Part, Stop> {
        if depth > MAX_DEPTH {
            return Err(Trouble::new("mail merge fields stand too deep inside one another").into());
        }
        let name = name_of(&bits);
        let mut look = Look::default();
        if name == "=" {
            return self.sum(nodes, bits, depth);
        }
        let mut words = Words { bits, at: 0 };
        words.word(false);
        let what = match name.as_str() {
            "MERGEFIELD" => {
                let word = words.word(false).unwrap_or_default();
                let column = text_of(&word.bits);
                if column.trim().is_empty() || word.bits.iter().any(|b| matches!(b, Bit::Field(_)))
                {
                    return Err(Trouble::hint(
                        "a mail merge field of the file names no column",
                        "write its column into the field, in Word",
                    )
                    .into());
                }
                let mut before = String::new();
                let mut after = String::new();
                let mut mapped = false;
                while let Some(switch) = next_switch(&mut words) {
                    match switch {
                        'b' => before = argument(&mut words),
                        'f' => after = argument(&mut words),
                        'm' => mapped = true,
                        // For addresses in East Asian order, which changes
                        // no text.
                        'v' => {}
                        _ => {
                            self.known(switch, &mut words, &mut look, &column)?;
                        }
                    }
                }
                // A name Word itself gives to a part of an address.
                let own = (mapped && !self.names.knows(&column))
                    .then(|| self.names.map.get(&people::bare(&column)).cloned())
                    .flatten();
                let mut column = self.column(own.as_deref().unwrap_or(&column))?;
                column.before = before;
                column.after = after;
                What::Value(column)
            }
            "MERGEREC" | "MERGESEQ" => {
                self.looks(&mut words, &mut look, &name)?;
                if name == "MERGEREC" {
                    What::Record
                } else {
                    What::Written
                }
            }
            "QUOTE" => {
                let word = words.word(false).unwrap_or_default();
                let row = self.row(nodes, &word.bits, true, depth)?;
                self.looks(&mut words, &mut look, &name)?;
                What::Row(row)
            }
            "IF" | "COMPARE" => {
                let test = self.test(nodes, &mut words, depth)?;
                if name == "COMPARE" {
                    let says = |text: &str| vec![said(text)];
                    What::Choice(Box::new(test), says("1"), says("0"))
                } else {
                    let yes = words.word(false).unwrap_or_default();
                    let no = words.word(false).unwrap_or_default();
                    self.looks(&mut words, &mut look, &name)?;
                    What::Choice(
                        Box::new(test),
                        self.row(nodes, &yes.bits, false, depth)?,
                        self.row(nodes, &no.bits, false, depth)?,
                    )
                }
            }
            "ADDRESSBLOCK" | "GREETINGLINE" => self.people(&mut words, &mut look, &name)?,
            _ => return Err(Stop::Word),
        };
        Ok(Part { what, look })
    }

    fn known(
        &self,
        switch: char,
        words: &mut Words,
        look: &mut Look,
        name: &str,
    ) -> Result<(), Trouble> {
        if self.look(switch, words, look, name)? {
            return Ok(());
        }
        Err(Trouble::hint(
            format!(
                "the mail merge field \"{}\" has the switch \"\\{switch}\", which is not known",
                shorten(name)
            ),
            "take the switch out of the field, in Word",
        ))
    }

    fn looks(&self, words: &mut Words, look: &mut Look, name: &str) -> Result<(), Trouble> {
        while let Some(switch) = next_switch(words) {
            self.known(switch, words, look, name)?;
        }
        Ok(())
    }

    /// What bits say, one behind the other.
    fn row(
        &mut self,
        nodes: &[Node],
        bits: &[Bit],
        escapes: bool,
        depth: usize,
    ) -> Result<Vec<Part>, Stop> {
        let mut out = Vec::new();
        let mut text = String::new();
        let mut kept = false;
        for bit in bits {
            match bit {
                Bit::Sign('\\', _) if escapes && !kept => {
                    kept = true;
                    continue;
                }
                Bit::Sign(c, _) => text.push(*c),
                Bit::Thing(_, e) if e.name == ENDS => text.push('\n'),
                Bit::Thing(..) => return Err(Stop::Word),
                Bit::Field(range) => {
                    if !text.is_empty() {
                        out.push(said(&std::mem::take(&mut text)));
                    }
                    out.push(self.part(nodes, range.clone(), depth + 1)?);
                }
            }
            kept = false;
        }
        if !text.is_empty() {
            out.push(said(&text));
        }
        Ok(out)
    }

    fn test(&mut self, nodes: &[Node], words: &mut Words, depth: usize) -> Result<Test, Stop> {
        let odd = || {
            Trouble::hint(
                "a field \"IF\" of the file compares nothing",
                "a comparison is two values with =, <>, <, >, <= or >= between them and spaces around it",
            )
        };
        let left = words.word(true).ok_or_else(odd)?;
        let sign = words.sign().ok_or_else(odd)?;
        let right = words.word(true).unwrap_or_default();
        Ok(Test {
            text: left.quoted,
            left: self.row(nodes, &left.bits, false, depth)?,
            sign,
            right: self.row(nodes, &right.bits, false, depth)?,
        })
    }

    fn sum(&mut self, nodes: &[Node], bits: Vec<Bit>, depth: usize) -> Result<Part, Stop> {
        let from = bits.iter().position(|b| b.is('=')).map_or(0, |i| i + 1);
        let to = bits
            .iter()
            .position(|b| b.is('\\'))
            .unwrap_or(bits.len())
            .max(from);
        let row = self.row(nodes, &bits[from..to], false, depth)?;
        // What stands in a table or at a bookmark is for Word to look up.
        let names = row.iter().any(|p| match &p.what {
            What::Text(text) => {
                let upper = text.to_ascii_uppercase();
                ["ABOVE", "BELOW", "LEFT", "RIGHT"]
                    .iter()
                    .any(|w| upper.contains(w))
            }
            _ => false,
        });
        if names {
            return Err(Stop::Word);
        }
        let mut words = Words { bits, at: to };
        let mut look = Look::default();
        self.looks(&mut words, &mut look, "=")?;
        Ok(Part {
            what: What::Sum(row),
            look,
        })
    }

    fn people(&mut self, words: &mut Words, look: &mut Look, name: &str) -> Result<What, Trouble> {
        let greets = name == "GREETINGLINE";
        let mut pattern = None;
        let mut country = 1;
        let mut besides = Vec::new();
        let mut nobody = None;
        while let Some(switch) = next_switch(words) {
            match switch {
                'f' => pattern = words.word(false).map(|w| text_of(&w.bits)),
                'l' => {
                    words.word(false);
                }
                'c' if !greets => {
                    let word = words.word(false).map(|w| text_of(&w.bits));
                    country = word.and_then(|w| w.trim().parse().ok()).unwrap_or(1);
                }
                'd' if !greets => {}
                'e' if greets => nobody = words.word(false).map(|w| text_of(&w.bits)),
                'e' => {
                    while words.peek().is_some_and(|b| b.is_space() || b.is('"')) {
                        match words.word(false) {
                            Some(word) if word.quoted => besides.push(text_of(&word.bits)),
                            _ => break,
                        }
                        words.space();
                    }
                }
                _ => self.known(switch, words, look, name)?,
            }
        }
        let usual = if greets {
            people::GREETING
        } else {
            people::ADDRESS
        };
        let mut pieces = Vec::new();
        let mut any = false;
        for piece in people::pattern(pattern.as_deref().unwrap_or(usual)) {
            let column = match &piece {
                people::Piece::Part { key, .. } => {
                    let names = people::names_of(key, &self.names.map);
                    match self.names.best(&names) {
                        Some(name) => Some(self.column(&name)?),
                        None => None,
                    }
                }
                people::Piece::Text(_) => None,
            };
            any |= column.is_some();
            pieces.push((piece, column));
        }
        if !any {
            return Err(Trouble::hint(
                format!("the data has none of the values the mail merge field {name} shows"),
                "give them under names such as \"Title\", \"First Name\", \"Last Name\", \"Company\", \"Address 1\", \"City\" and \"Postal Code\"",
            ));
        }
        Ok(What::People(People {
            pieces,
            country: match country {
                0 => Country::Never,
                2 => Country::Besides(besides),
                _ => Country::Always,
            },
            nobody,
        }))
    }

    // -- Writing placeholders ----------------------------------------------

    /// Turns the fields among nodes into placeholders.
    fn rewrite(&mut self, nodes: Vec<Node>, depth: usize) -> Vec<Node> {
        let mut out = Vec::with_capacity(nodes.len());
        let mut i = 0;
        while i < nodes.len() {
            let simple = el(&nodes[i]).filter(|e| e.name == "w:fldSimple");
            if let Some(simple) = simple {
                let opened = opened(simple);
                if asks(&opened, 0..opened.len(), 0) {
                    out.extend(self.rewrite(opened, depth + 1));
                } else {
                    out.push(nodes[i].clone());
                }
                i += 1;
                continue;
            }
            let field = (mark(&nodes[i]) == Some("begin"))
                .then(|| field_at(&nodes, i))
                .flatten();
            let Some(field) = field else {
                out.push(nodes[i].clone());
                i += 1;
                continue;
            };
            if asks(&nodes, field.from..field.to + 1, 0) {
                let inner = self.field(&nodes, field, depth);
                out.extend(inner);
            } else {
                // What it shows may hold merge fields.
                let shows = field.shows.unwrap_or(field.to);
                out.extend_from_slice(&nodes[field.from..=shows]);
                if shows < field.to {
                    out.extend(self.rewrite(nodes[shows + 1..field.to].to_vec(), depth + 1));
                    out.push(nodes[field.to].clone());
                }
            }
            i = field.to + 1;
        }
        out
    }

    /// Writes a field that asks for data as placeholders.
    fn field(&mut self, nodes: &[Node], field: Field, depth: usize) -> Vec<Node> {
        let all = &nodes[field.from..=field.to];
        if depth > MAX_DEPTH {
            self.troubles.push(Trouble::new(
                "mail merge fields stand too deep inside one another",
            ));
            return all.to_vec();
        }
        let Some(bits) = bits(nodes, field.code()) else {
            return all.to_vec();
        };
        let look = look_of(nodes, field);
        let code = text_of(&bits);
        let name = name_of(&bits);
        let made = match name.as_str() {
            "NEXT" | "NEXTIF" | "SKIPIF" => self.step(nodes, &name, bits, &code, look.as_ref()),
            "IF" => self.choice(nodes, bits, &code, look.as_ref(), depth),
            "MERGEBARCODE" => Err(Stop::Word),
            _ => self.part_of(nodes, bits, depth).map(|part| {
                let tag = self.ask(Ask::Say(part), &code);
                vec![run(
                    look.as_ref(),
                    vec![new_text(&format!("{{{{{tag}}}}}"))],
                )]
            }),
        };
        let inner = match made {
            Ok(inner) => inner,
            Err(Stop::Trouble(trouble)) => {
                self.troubles.push(trouble);
                return all.to_vec();
            }
            Err(Stop::Word) => {
                let mut out = self.code(nodes, field, &name, depth);
                let shows = field.shows.unwrap_or(field.to);
                if shows < field.to {
                    out.push(nodes[shows].clone());
                    out.extend(self.rewrite(nodes[shows + 1..field.to].to_vec(), depth + 1));
                }
                out.push(nodes[field.to].clone());
                return out;
            }
        };
        let (mut out, end) = marks_in(all);
        out.extend(inner);
        out.extend(end);
        out
    }

    fn step(
        &mut self,
        nodes: &[Node],
        name: &str,
        bits: Vec<Bit>,
        code: &str,
        look: Option<&Element>,
    ) -> Result<Vec<Node>, Stop> {
        if self.merge.records.is_none() {
            return Err(Trouble::hint(
                format!("the mail merge field {name} goes through a list, and no list is given"),
                "say which list of the data it is: {\"fill\": true, \"records\": \"people\"}",
            )
            .into());
        }
        let ask = if name == "NEXT" {
            Ask::Next(None)
        } else {
            let mut words = Words { bits, at: 0 };
            words.word(false);
            let test = self.test(nodes, &mut words, 0)?;
            if name == "NEXTIF" {
                Ask::Next(Some(test))
            } else {
                Ask::Skip(test)
            }
        };
        let tag = self.ask(ask, code);
        Ok(vec![run(look, vec![new_text(&format!("{{{{{tag}}}}}"))])])
    }

    /// Writes an `IF` as two parts of which one stays, with the look each
    /// of its texts has.
    fn choice(
        &mut self,
        nodes: &[Node],
        bits: Vec<Bit>,
        code: &str,
        look: Option<&Element>,
        depth: usize,
    ) -> Result<Vec<Node>, Stop> {
        let mut words = Words {
            bits: bits.clone(),
            at: 0,
        };
        words.word(false);
        let test = self.test(nodes, &mut words, depth)?;
        let yes = words.word(false).unwrap_or_default();
        let no = words.word(false).unwrap_or_default();
        let mut own = Look::default();
        self.looks(&mut words, &mut own, "IF")?;
        if !own.is_plain() {
            let part = self.part_of(nodes, bits, depth)?;
            let tag = self.ask(Ask::Say(part), code);
            return Ok(vec![run(look, vec![new_text(&format!("{{{{{tag}}}}}"))])]);
        }
        let tag = self.ask(Ask::Test(test), code);
        let mut out = Vec::new();
        for (word, not) in [(yes, ""), (no, "!")] {
            if word.bits.is_empty() {
                continue;
            }
            let start = tag.replacen(ASKS, &format!("{ASKS}{not}"), 1);
            out.push(run(look, vec![new_text(&format!("{{{{#if {start}}}}}"))]));
            let inner = nodes_of(nodes, &word.bits);
            out.extend(self.rewrite(inner, depth + 1));
            out.push(run(look, vec![new_text("{{/if}}")]));
        }
        if out.is_empty() {
            out.push(run(look, Vec::new()));
        }
        Ok(out)
    }

    /// Puts values into the code of a field that stays one, and has Word
    /// work it out again.
    fn code(&mut self, nodes: &[Node], field: Field, name: &str, depth: usize) -> Vec<Node> {
        let mut begin = nodes[field.from].clone();
        if let Some(run) = el_mut(&mut begin)
            && let Some(sign) = crate::places::child_mut(run, "w:fldChar")
        {
            set_attr(sign, "w:dirty", "true".to_owned());
        }
        let mut out = vec![begin];
        let code = field.code();
        let mut i = code.start;
        let link = name == "HYPERLINK";
        if name == "MERGEBARCODE"
            && let Some(nodes) = self.barcode(nodes, field)
        {
            out.extend(nodes);
            return out;
        }
        while i < code.end {
            let inner = (mark(&nodes[i]) == Some("begin"))
                .then(|| field_at(nodes, i))
                .flatten();
            let Some(inner) = inner else {
                out.push(nodes[i].clone());
                i += 1;
                continue;
            };
            let range = inner.from..inner.to + 1;
            if asks(nodes, range.clone(), 0) {
                match self.part(nodes, range.clone(), depth + 1) {
                    Ok(part) => {
                        let tag = self.ask(Ask::Code(part, link), name);
                        out.push(instruct(&nodes[inner.from], &format!("{{{{{tag}}}}}")));
                    }
                    Err(Stop::Trouble(trouble)) => self.troubles.push(trouble),
                    Err(Stop::Word) if depth < MAX_DEPTH => {
                        let within = bits(nodes, inner.code()).map(|b| name_of(&b));
                        let within = within.unwrap_or_default();
                        out.extend(self.code(nodes, inner, &within, depth + 1));
                        out.push(nodes[inner.to].clone());
                    }
                    Err(Stop::Word) => out.extend_from_slice(&nodes[range]),
                }
            } else {
                out.extend_from_slice(&nodes[range]);
            }
            i = inner.to + 1;
        }
        out
    }

    /// The code of `DISPLAYBARCODE` for one that names a column.
    fn barcode(&mut self, nodes: &[Node], field: Field) -> Option<Vec<Node>> {
        let bits = bits(nodes, field.code())?;
        let mut words = Words { bits, at: 0 };
        words.word(false);
        let column = text_of(&words.word(false)?.bits);
        let whole: String = words.bits[words.at..]
            .iter()
            .filter_map(|b| match b {
                Bit::Sign(c, _) => Some(*c),
                _ => None,
            })
            .collect();
        let column = match self.column(&column) {
            Ok(column) => column,
            Err(trouble) => {
                self.troubles.push(trouble);
                return None;
            }
        };
        let part = Part {
            what: What::Value(column),
            look: Look::default(),
        };
        let tag = self.ask(Ask::Code(part, false), "MERGEBARCODE");
        Some(vec![instruct(
            &nodes[field.from],
            &format!(" DISPLAYBARCODE \"{{{{{tag}}}}}\"{whole}"),
        )])
    }
}

/// The next switch, passing over words that belong to none.
fn next_switch(words: &mut Words) -> Option<char> {
    loop {
        if let Some(switch) = words.switch() {
            return Some(switch);
        }
        words.word(false)?;
    }
}

fn argument(words: &mut Words) -> String {
    words
        .word(false)
        .map(|w| text_of(&w.bits))
        .unwrap_or_default()
}

fn said(text: &str) -> Part {
    Part {
        what: What::Text(text.to_owned()),
        look: Look::default(),
    }
}

fn run(look: Option<&Element>, inner: Vec<Node>) -> Node {
    let mut children: Vec<Node> = look.cloned().map(Node::Element).into_iter().collect();
    children.extend(inner);
    Node::Element(Element {
        name: "w:r".into(),
        attrs: Vec::new(),
        children,
    })
}

/// A run with a piece of code, with the look of another one.
fn instruct(like: &Node, code: &str) -> Node {
    let Node::Element(mut text) = new_text(code) else {
        return new_text(code);
    };
    text.name = "w:instrText".into();
    let look = el(like).and_then(|r| r.child("w:rPr"));
    run(look, vec![Node::Element(text)])
}

/// A field in one piece, as Word also writes it, with its marks.
fn opened(simple: &Element) -> Vec<Node> {
    let sign = |kind: &str| {
        let mut sign = Element {
            name: "w:fldChar".into(),
            ..Element::default()
        };
        set_attr(&mut sign, "w:fldCharType", kind.to_owned());
        run(None, vec![Node::Element(sign)])
    };
    let look = simple.child("w:r").and_then(|r| r.child("w:rPr")).cloned();
    let like = run(look.as_ref(), Vec::new());
    let mut out = vec![
        sign("begin"),
        instruct(&like, simple.attr("w:instr").unwrap_or_default()),
        sign("separate"),
    ];
    let shown = |n: &&Node| el(n).is_some_and(|e| e.name != "w:fldData");
    out.extend(simple.children.iter().filter(shown).cloned());
    out.push(sign("end"));
    out
}

/// The look of what a field shows, or else of its code.
fn look_of(nodes: &[Node], field: Field) -> Option<Element> {
    let look = |range: Range<usize>, text: &str| {
        nodes[range]
            .iter()
            .filter_map(el)
            .find(|r| r.name == "w:r" && r.child(text).is_some())
            .map(|r| r.child("w:rPr").cloned())
    };
    field
        .shows
        .and_then(|shows| look(shows..field.to, "w:t"))
        .or_else(|| look(field.code(), "w:instrText"))
        .flatten()
}

/// The text of a word of the code as runs, with the look it has there.
fn nodes_of(nodes: &[Node], bits: &[Bit]) -> Vec<Node> {
    let own = |i: usize| nodes.get(i).and_then(el).and_then(|r| r.child("w:rPr"));
    let mut out = Vec::new();
    let mut text = String::new();
    let mut last = 0;
    let flush = |text: &mut String, last: usize, out: &mut Vec<Node>| {
        if text.is_empty() {
            return;
        }
        let mut inner = Vec::new();
        for (n, line) in text.split('\n').enumerate() {
            if n > 0 {
                inner.push(empty("w:br"));
            }
            for (n, piece) in line.split('\t').enumerate() {
                if n > 0 {
                    inner.push(empty("w:tab"));
                }
                if !piece.is_empty() {
                    inner.push(new_text(piece));
                }
            }
        }
        text.clear();
        out.push(run(own(last), inner));
    };
    for bit in bits {
        match bit {
            Bit::Sign(c, i) => {
                if *i != last {
                    flush(&mut text, last, &mut out);
                    last = *i;
                }
                text.push(*c);
            }
            Bit::Field(range) => {
                flush(&mut text, last, &mut out);
                let field = nodes[range.clone()].iter().cloned();
                out.extend(field.filter_map(unmarked));
            }
            Bit::Thing(i, thing) => {
                flush(&mut text, last, &mut out);
                let thing = Node::Element(thing.clone());
                let block = el(&thing).is_some_and(|e| matches!(e.name.as_str(), ENDS | "w:tbl"));
                out.push(if block {
                    thing
                } else {
                    run(own(*i), vec![thing])
                });
            }
        }
    }
    flush(&mut text, last, &mut out);
    out
}

/// A node without the marks that [`marks_in`] keeps.
fn unmarked(node: Node) -> Option<Node> {
    let Node::Element(mut e) = node else {
        return Some(node);
    };
    if matches!(
        e.name.as_str(),
        "w:bookmarkStart"
            | "w:bookmarkEnd"
            | "w:commentRangeStart"
            | "w:commentRangeEnd"
            | "w:permStart"
            | "w:permEnd"
    ) || e.name == "w:r" && e.child("w:commentReference").is_some()
    {
        return None;
    }
    e.children = std::mem::take(&mut e.children)
        .into_iter()
        .filter_map(unmarked)
        .collect();
    Some(Node::Element(e))
}

/// What stands in a field without being shown by it, and goes on when the
/// field is filled: marks such as those of a bookmark or a comment. Gives
/// what begins there, and what ends there.
fn marks_in(nodes: &[Node]) -> (Vec<Node>, Vec<Node>) {
    let (mut begin, mut end) = (Vec::new(), Vec::new());
    let mut stack: Vec<&Element> = nodes.iter().rev().filter_map(el).collect();
    while let Some(e) = stack.pop() {
        match e.name.as_str() {
            "w:bookmarkStart" | "w:commentRangeStart" | "w:permStart" => {
                begin.push(Node::Element(e.clone()));
            }
            "w:bookmarkEnd" | "w:commentRangeEnd" | "w:permEnd" => {
                end.push(Node::Element(e.clone()));
            }
            "w:r" if e.child("w:commentReference").is_some() => {
                let mut run = e.clone();
                run.children.retain(|n| {
                    el(n).is_some_and(|p| matches!(p.name.as_str(), "w:rPr" | "w:commentReference"))
                });
                end.push(Node::Element(run));
            }
            _ => {
                let inner: Vec<&Element> = e.elements().collect();
                stack.extend(inner.into_iter().rev());
            }
        }
    }
    (begin, end)
}

/// The columns the merge fields of a part name. A part of an address that
/// no column is named for stands as its key.
pub(crate) fn columns(root: &Element, out: &mut Vec<String>) {
    let mut all = Vec::new();
    codes(root, &mut all);
    for code in &all {
        let bits: Vec<Bit> = code.chars().map(|c| Bit::Sign(c, 0)).collect();
        let name = name_of(&bits);
        let mut words = Words { bits, at: 0 };
        words.word(false);
        let mut found = Vec::new();
        match name.as_str() {
            "MERGEFIELD" | "MERGEBARCODE" => {
                found.extend(words.word(false).map(|w| text_of(&w.bits)))
            }
            "ADDRESSBLOCK" | "GREETINGLINE" => {
                let usual = if name == "ADDRESSBLOCK" {
                    people::ADDRESS
                } else {
                    people::GREETING
                };
                let mut pattern = usual.to_owned();
                loop {
                    match words.switch() {
                        Some('f') => pattern = argument(&mut words),
                        Some(_) => {}
                        None if words.word(false).is_none() => break,
                        None => {}
                    }
                }
                for piece in people::pattern(&pattern) {
                    if let people::Piece::Part { key, .. } = piece
                        && !people::names_of(&key, &HashMap::new()).is_empty()
                    {
                        found.push(format!("{ASKS}{key}"));
                    }
                }
            }
            _ => {}
        }
        for column in found {
            if !column.is_empty() && !out.contains(&column) {
                out.push(column);
            }
        }
    }
}

/// The columns as `inspect` lists them: those of an address by the names
/// the list of the file has for them.
pub(crate) fn listed(columns: Vec<String>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for column in columns {
        let name = match column.strip_prefix(ASKS) {
            Some(key) => people::shown(key, &HashMap::new()).unwrap_or_default(),
            None => column,
        };
        if !name.is_empty() && !out.contains(&name) {
            out.push(name);
        }
    }
    out
}

pub(crate) use people::mapped;

/// The codes of all merge fields of a part, however they are put together,
/// but for those that were deleted or moved away.
pub(crate) fn codes(root: &Element, out: &mut Vec<String>) {
    let all = crate::template::field_codes(root).unwrap_or_default();
    for field in all.into_iter().filter(|f| !f.gone) {
        for code in field.readings() {
            let name = code.split_whitespace().next().unwrap_or_default();
            let name = name.to_ascii_uppercase();
            if ASKING.contains(&name.as_str()) || name == "MERGEBARCODE" {
                out.push(code.trim().to_owned());
            }
        }
    }
}

// -- Paragraphs -------------------------------------------------------------

/// Makes one paragraph of those a merge field reaches over. The last one
/// keeps its own properties, and the ends of the others stand in it.
fn join(root: &mut Element) {
    let ends_open = |p: &Element, depth: &mut usize| {
        for run in p.elements().filter(|e| e.name == "w:r") {
            for sign in run.elements().filter(|e| e.name == "w:fldChar") {
                match sign.attr("w:fldCharType") {
                    Some("begin") => *depth += 1,
                    Some("end") => *depth = depth.saturating_sub(1),
                    _ => {}
                }
            }
        }
        *depth > 0
    };
    let mut i = 0;
    while i < root.children.len() {
        let first = el(&root.children[i]).filter(|e| e.name == "w:p");
        let mut depth = 0;
        if !first.is_some_and(|p| ends_open(p, &mut depth)) {
            i += 1;
            continue;
        }
        let mut to = i;
        while depth > 0 && to + 1 < root.children.len() {
            to += 1;
            match el(&root.children[to]) {
                Some(p) if p.name == "w:p" => {
                    ends_open(p, &mut depth);
                }
                Some(t) if t.name == "w:tbl" => {}
                None => {}
                Some(_) => break,
            }
        }
        // Only fields that ask for data are read; a table of contents also
        // reaches over paragraphs.
        if depth > 0 || !reaches(&root.children[i..=to]) {
            i += 1;
            continue;
        }
        let rest = root.children.split_off(to + 1);
        let all = root.children.split_off(i);
        let count = all.len();
        let mut joined = Element::default();
        for (n, node) in all.into_iter().enumerate() {
            let Node::Element(mut e) = node else { continue };
            if e.name != "w:p" {
                joined.children.push(Node::Element(e));
                continue;
            }
            let props = e
                .children
                .iter()
                .position(|c| el(c).is_some_and(|c| c.name == "w:pPr"))
                .map(|at| e.children.remove(at));
            joined.children.append(&mut e.children);
            if n + 1 < count {
                joined.children.push(Node::Element(Element {
                    name: ENDS.into(),
                    attrs: Vec::new(),
                    children: props.into_iter().collect(),
                }));
            } else {
                joined.name = e.name;
                joined.attrs = e.attrs;
                joined.children.splice(0..0, props);
            }
        }
        root.children.push(Node::Element(joined));
        root.children.extend(rest);
        i += 1;
    }
}

/// Whether the field that reaches over these paragraphs is one that shows
/// values of the data.
fn reaches(nodes: &[Node]) -> bool {
    let mut open: Vec<String> = Vec::new();
    let mut asks = false;
    let mut torn = None;
    for p in nodes.iter().filter_map(el) {
        for run in p.elements().filter(|e| e.name == "w:r") {
            for part in run.elements() {
                match part.attr("w:fldCharType") {
                    Some("begin") => open.push(String::new()),
                    Some("end") => {
                        open.pop();
                    }
                    _ if part.name == "w:instrText" => {
                        let text = part.text();
                        if let Some(code) = open.last_mut()
                            && code.len() < 8192
                        {
                            code.push_str(&text);
                            let name = code.split_whitespace().next().unwrap_or_default();
                            asks |= ASKING.contains(&name.to_ascii_uppercase().as_str());
                        }
                    }
                    _ => {}
                }
            }
        }
        if torn.is_none() {
            torn = Some(open.first().cloned().unwrap_or_default());
        }
    }
    let name = torn.unwrap_or_default();
    let name = name.split_whitespace().next().unwrap_or_default();
    let name = name.to_ascii_uppercase();
    asks && matches!(
        name.as_str(),
        "IF" | "QUOTE" | "ADDRESSBLOCK" | "GREETINGLINE" | "MERGEFIELD"
    )
}

/// Makes paragraphs of one that holds ends of paragraphs.
pub(crate) fn part_paragraphs(root: &mut Element) {
    let ends = |n: &Node| el(n).is_some_and(|e| e.name == ENDS);
    let mut out = Vec::with_capacity(root.children.len());
    for mut node in std::mem::take(&mut root.children) {
        let Some(e) = el_mut(&mut node) else {
            out.push(node);
            continue;
        };
        if e.name != "w:p" || !e.children.iter().any(ends) {
            part_paragraphs(e);
            out.push(node);
            continue;
        }
        let own = e
            .children
            .iter()
            .position(|c| el(c).is_some_and(|c| c.name == "w:pPr"))
            .map(|at| e.children.remove(at));
        let mut piece: Vec<Node> = Vec::new();
        for child in std::mem::take(&mut e.children) {
            let Node::Element(mut child) = child else {
                piece.push(child);
                continue;
            };
            match child.name.as_str() {
                ENDS => {
                    let mut p = Element {
                        name: "w:p".into(),
                        attrs: Vec::new(),
                        children: child.children,
                    };
                    p.children.append(&mut piece);
                    out.push(Node::Element(p));
                }
                "w:tbl" => {
                    part_paragraphs(&mut child);
                    out.push(Node::Element(child));
                }
                _ => {
                    part_paragraphs(&mut child);
                    piece.push(Node::Element(child));
                }
            }
        }
        e.children.extend(own);
        e.children.append(&mut piece);
        out.push(node);
    }
    root.children = out;
}

/// Puts the marks of each field into runs of their own, so
/// that what else stands in these runs is not part of the field.
fn part_runs(e: &mut Element) {
    let mut out = Vec::with_capacity(e.children.len());
    for node in std::mem::take(&mut e.children) {
        let Node::Element(mut run) = node else {
            out.push(node);
            continue;
        };
        let marks = run
            .children
            .iter()
            .any(|n| el(n).is_some_and(|p| p.name == "w:fldChar"));
        if run.name != "w:r" || !marks {
            out.push(Node::Element(run));
            continue;
        }
        let look = run.child("w:rPr").cloned();
        let mut piece: Vec<Node> = Vec::new();
        let mut close = |piece: &mut Vec<Node>| {
            if !piece.is_empty() {
                let mut children: Vec<Node> = look.iter().cloned().map(Node::Element).collect();
                children.append(piece);
                out.push(Node::Element(Element {
                    name: "w:r".into(),
                    attrs: run.attrs.clone(),
                    children,
                }));
            }
        };
        for part in std::mem::take(&mut run.children) {
            if el(&part).is_some_and(|p| p.name == "w:rPr") {
                continue;
            }
            let mark = el(&part).is_some_and(|p| p.name == "w:fldChar");
            if mark {
                close(&mut piece);
            }
            piece.push(part);
            if mark {
                close(&mut piece);
            }
        }
        close(&mut piece);
    }
    e.children = out;
}

/// Makes placeholders of the merge fields of a part. Gives whether there was
/// any.
pub(crate) fn open(
    root: &mut Element,
    names: &Names<'_>,
    merge: &mut Merge,
    troubles: &mut Vec<Trouble>,
) -> bool {
    join(root);
    let coded = root
        .elements()
        .any(|e| e.name == "w:fldSimple" || e.name == "w:r" && e.child("w:instrText").is_some());
    let mut any = false;
    if coded {
        part_runs(root);
        let mut reader = Reader {
            names,
            merge,
            troubles,
            any: false,
        };
        let nodes = std::mem::take(&mut root.children);
        root.children = reader.rewrite(nodes, 0);
        any = reader.any;
    }
    let there = |e: &&mut Element| !matches!(e.name.as_str(), "w:del" | "w:moveFrom");
    for child in root.children.iter_mut().filter_map(el_mut).filter(there) {
        any |= open(child, names, merge, troubles);
    }
    any
}

// -- Filling ----------------------------------------------------------------

/// Whether a placeholder stands for a merge field.
pub(crate) fn is_ask(name: &str) -> bool {
    name.starts_with(ASKS)
}

/// A value: its text, and its number if it is one.
type Shown = (String, Option<Decimal>);

impl Merge {
    /// With the language numbers and dates are read and shown in.
    pub fn new(lang: &str) -> Self {
        Self {
            lang: lang.to_owned(),
            ..Self::default()
        }
    }

    fn ask(&self, name: &str) -> Option<(Ask, String, bool)> {
        let rest = name.strip_prefix(ASKS)?;
        let (rest, not) = match rest.strip_prefix('!') {
            Some(rest) => (rest, true),
            None => (rest, false),
        };
        let (ask, code) = self.asks.get(rest.parse::<usize>().ok()?)?;
        Some((ask.clone(), code.clone(), not))
    }

    /// Takes the list the text is written for. `texts` is what stands in the
    /// placeholders of the file.
    pub fn take(&mut self, rows: Vec<Value>, texts: &str) -> Result<(), Fault> {
        if rows.is_empty() {
            return Err(("the list of records is empty".into(), None));
        }
        if rows.len() > MAX_RECORDS {
            return Err((
                format!("a list holds at most {MAX_RECORDS} records"),
                Some("make several files".into()),
            ));
        }
        let mut keys: HashMap<String, Vec<String>> = HashMap::new();
        let mut named = BTreeSet::new();
        for row in &rows {
            let Value::Object(row) = row else {
                return Err((
                    format!(
                        "a record is an object with a value for each column, found {}",
                        crate::decode::describe(row)
                    ),
                    None,
                ));
            };
            for key in row.keys() {
                let all = keys.entry(plain(key)).or_default();
                if !all.contains(key) {
                    all.push(key.clone());
                    if crate::data::is_a_name(key) && texts.contains(key.as_str()) {
                        named.insert(key.clone());
                    }
                }
            }
        }
        self.records = Some(Records {
            rows,
            at: 0,
            written: 0,
            skip: false,
            keys,
            named: named.into_iter().collect(),
        });
        Ok(())
    }

    pub fn has_records(&self) -> bool {
        self.records.is_some()
    }

    /// How many records there are.
    pub fn count(&self) -> usize {
        self.records.as_ref().map_or(0, |r| r.rows.len())
    }
}

impl Records {
    fn value(&self, name: &str) -> Option<Value> {
        let keys = self.keys.get(&plain(name))?;
        let row = self.rows.get(self.at).and_then(Value::as_object);
        let found = row.and_then(|row| keys.iter().find_map(|k| row.get(k)));
        Some(found.cloned().unwrap_or(Value::Null))
    }

    /// The names placeholders know this record's values by.
    fn names(&self) -> Vec<(String, Value)> {
        let row = self.rows.get(self.at).and_then(Value::as_object);
        self.named
            .iter()
            .map(|key| {
                let value = row.and_then(|row| row.get(key));
                (key.clone(), value.cloned().unwrap_or(Value::Null))
            })
            .collect()
    }
}

impl Filler {
    /// The text of a merge field.
    pub(crate) fn merged(&mut self, tag: &Tag) -> String {
        let Some((ask, code, _)) = self.merge.ask(tag.name()) else {
            return String::new();
        };
        let done = match &ask {
            Ask::Say(part) => self.worked_out(part).map(|(text, _)| text),
            Ask::Code(part, link) => self.worked_out(part).map(|(text, _)| in_code(&text, *link)),
            Ask::Next(None) => {
                self.next_record();
                Ok(String::new())
            }
            Ask::Next(Some(test)) => self.holds(test).map(|yes| {
                if yes {
                    self.next_record();
                }
                String::new()
            }),
            Ask::Skip(test) => self.holds(test).map(|yes| {
                if let Some(records) = &mut self.merge.records {
                    records.skip |= yes;
                }
                String::new()
            }),
            Ask::Test(_) => Ok(String::new()),
        };
        self.said(done, &code).unwrap_or_default()
    }

    /// Whether the part of an `IF` stays.
    pub(crate) fn merged_test(&mut self, tag: &Tag) -> bool {
        let Some((Ask::Test(test), code, not)) = self.merge.ask(tag.name()) else {
            return false;
        };
        let done = self.holds(&test);
        self.said(done, &code).is_some_and(|yes| yes != not)
    }

    fn said<T>(&mut self, done: Result<T, Fault>, code: &str) -> Option<T> {
        match done {
            Ok(value) => Some(value),
            Err((message, hint)) => {
                self.trouble(Trouble {
                    path: String::new(),
                    message: format!(
                        "the mail merge field \"{}\"{}: {message}",
                        shorten(code),
                        self.place
                    ),
                    hint,
                });
                None
            }
        }
    }

    fn worked_out(&mut self, part: &Part) -> Result<Shown, Fault> {
        self.charge(0, 1);
        let (text, number) = match &part.what {
            What::Text(text) => (text.clone(), None),
            What::Value(column) => self.column_value(column)?,
            What::Row(row) => self.row_value(row)?,
            What::Record | What::Written => {
                let (at, written) = match &self.merge.records {
                    Some(r) => (r.at.min(r.rows.len().saturating_sub(1)) + 1, r.written + 1),
                    None => (1, 1),
                };
                let n = if matches!(part.what, What::Record) {
                    at
                } else {
                    written
                };
                let n = Decimal::from_int(i64::try_from(n).unwrap_or(0));
                (n.fixed(0), Some(n))
            }
            What::Choice(test, yes, no) => {
                let row = if self.holds(test)? { yes } else { no };
                self.row_value(row)?
            }
            What::Sum(row) => {
                let mut bits = Vec::with_capacity(row.len());
                for part in row {
                    bits.push(match &part.what {
                        What::Text(text) => SumBit::Text(text.clone()),
                        _ => {
                            let (text, number) = self.worked_out(part)?;
                            SumBit::Value(text, number)
                        }
                    });
                }
                let (n, shown) =
                    sum::work_out(&bits, &self.merge.lang).map_err(|message| (message, None))?;
                (shown, Some(n))
            }
            What::People(people) => (self.people_value(people)?, None),
        };
        if part.look.is_plain() {
            return Ok((text, number));
        }
        // Nothing has no look.
        if text.is_empty() {
            return Ok((text, None));
        }
        let shown = part
            .look
            .show(&text, number, &self.merge.lang)
            .map_err(|message| (message, None))?;
        Ok((shown, None))
    }

    fn row_value(&mut self, row: &[Part]) -> Result<Shown, Fault> {
        if let [part] = row {
            return self.worked_out(part);
        }
        let mut out = String::new();
        for part in row {
            out.push_str(&self.worked_out(part)?.0);
        }
        Ok((out, None))
    }

    /// The bare value of a column.
    fn bare_value(&mut self, column: &Column) -> Result<Shown, Fault> {
        let record = self
            .merge
            .records
            .as_ref()
            .and_then(|r| r.value(&column.name));
        let value = match (record, &column.way) {
            (Some(value), _) => value,
            (None, Way::Path(path)) => self.scope.value(path)?,
            (None, Way::Value(value)) => value.clone(),
            (None, Way::Record) => Value::Null,
        };
        let number = match &value {
            Value::Null => return Ok((String::new(), None)),
            Value::Number(n) => {
                Decimal::parse(&n.to_string()).or_else(|| Decimal::from_f64(n.as_f64()?).ok())
            }
            _ => None,
        };
        let depth = self.scope.depth();
        self.scope.name(SHOWN, value);
        let text = self.scope.text(SHOWN);
        self.scope.leave(depth);
        Ok((text?, number))
    }

    fn column_value(&mut self, column: &Column) -> Result<Shown, Fault> {
        let (text, number) = self.bare_value(column)?;
        if text.is_empty() || column.before.is_empty() && column.after.is_empty() {
            return Ok((text, number));
        }
        Ok((format!("{}{text}{}", column.before, column.after), None))
    }

    fn people_value(&mut self, people: &People) -> Result<String, Fault> {
        let mut out = String::new();
        let mut named = false;
        for (piece, column) in &people.pieces {
            let (before, key, after) = match piece {
                people::Piece::Text(text) => {
                    out.push_str(text);
                    continue;
                }
                people::Piece::Part { before, key, after } => (before, key.as_str(), after),
            };
            if matches!(key, "BEFORE" | "AFTER") {
                // One space sets the words apart from the name of the part.
                let text = after.strip_prefix(' ').unwrap_or(after);
                out.push_str(before);
                out.push_str(text);
                continue;
            }
            let Some(column) = column else { continue };
            let text = self.bare_value(column)?.0;
            let text = text.trim();
            let left = key == "COUNTRY"
                && match &people.country {
                    Country::Always => false,
                    Country::Never => true,
                    Country::Besides(all) => {
                        all.iter().any(|c| c.trim().eq_ignore_ascii_case(text))
                    }
                };
            if text.is_empty() || left {
                continue;
            }
            named |= ["FIRST", "LAST", "NICK"].iter().any(|k| key.starts_with(k));
            out.push_str(before);
            out.push_str(text);
            out.push_str(after);
        }
        if !named && let Some(nobody) = &people.nobody {
            return Ok(nobody.clone());
        }
        // Lines without anything are left out.
        let lines: Vec<&str> = out
            .split('\n')
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .collect();
        Ok(lines.join("\n"))
    }

    /// Whether a comparison holds, as Word compares: as numbers where both
    /// begin with one and the first is not in quotes, else as text, letter
    /// by letter; `*` and `?` stand for any signs.
    fn holds(&mut self, test: &Test) -> Result<bool, Fault> {
        let (left, a) = self.row_value(&test.left)?;
        let (right, b) = self.row_value(&test.right)?;
        let lang = self.merge.lang.clone();
        let number = |text: &str, n: Option<Decimal>| n.or_else(|| leading(text, &lang));
        let numbers = if test.text {
            None
        } else {
            number(&left, a).zip(number(&right, b))
        };
        let order = match numbers {
            Some((a, b)) => a.cmp_value(&b).unwrap_or(std::cmp::Ordering::Equal),
            None if matches!(test.sign, "=" | "<>") => {
                let same = if right.contains(['*', '?']) {
                    fits(&left, &right)
                } else {
                    left == right
                };
                return Ok(same == (test.sign == "="));
            }
            None => ordered(&left, &right, &lang),
        };
        Ok(match test.sign {
            "=" => order.is_eq(),
            "<>" => order.is_ne(),
            "<" => order.is_lt(),
            ">" => order.is_gt(),
            "<=" => order.is_le(),
            _ => order.is_ge(),
        })
    }

    fn next_record(&mut self) {
        let Some(records) = &mut self.merge.records else {
            return;
        };
        records.at += 1;
        let names = records.names();
        self.scope.rename(names);
    }

    /// Begins with a record: its values are there for what follows.
    pub(crate) fn begin_record(&mut self, at: usize) {
        if let Some(records) = &mut self.merge.records {
            records.at = at;
            records.skip = false;
            let names = records.names();
            self.scope.leave(0);
            for (name, value) in names {
                self.scope.name(&name, value);
            }
        }
    }

    /// The record the work has come to, and whether this copy of the text is
    /// left out.
    pub(crate) fn end_record(&mut self) -> (usize, bool) {
        let Some(records) = &mut self.merge.records else {
            return (0, false);
        };
        if !records.skip {
            records.written += 1;
        }
        (records.at + 1, records.skip)
    }
}

/// A value as it may stand in the code of a field: without what Word would
/// read as a command.
fn in_code(text: &str, link: bool) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.trim().chars() {
        match c {
            '"' | '\u{201C}' | '\u{201D}' | '\u{201E}' if link => out.push_str("%22"),
            '\\' if link => out.push_str("%5C"),
            '"' => out.push_str("\\\""),
            // These end a text in quotes as well.
            '\u{201C}' | '\u{201D}' | '\u{201E}' => out.push('\''),
            '\\' => out.push_str("\\\\"),
            c if c.is_control() => out.push(' '),
            c => out.push(c),
        }
    }
    out
}

/// The number a text begins with, if it holds one only.
fn leading(text: &str, lang: &str) -> Option<Decimal> {
    let text = text.trim();
    let first = text.trim_start_matches(['-', '\u{2212}', '+', '(', '$', '€', '£', ' ']);
    if !first.starts_with(|c: char| c.is_ascii_digit() || matches!(c, '.' | ',')) {
        return None;
    }
    look::read_number(text, lang)
}

/// Whether a text is like a pattern with `*` and `?`.
fn fits(text: &str, pattern: &str) -> bool {
    let text: Vec<char> = text.chars().take(10_000).collect();
    let pattern: Vec<char> = pattern.chars().take(1000).collect();
    let (mut t, mut p) = (0, 0);
    let mut back: Option<(usize, usize)> = None;
    while t < text.len() {
        match pattern.get(p) {
            Some('*') => {
                back = Some((p + 1, t));
                p += 1;
            }
            Some(c) if *c == '?' || *c == text[t] => {
                p += 1;
                t += 1;
            }
            _ => match back {
                Some((after, from)) => {
                    p = after;
                    t = from + 1;
                    back = Some((after, from + 1));
                }
                None => return false,
            },
        }
    }
    pattern[p..].iter().all(|c| *c == '*')
}

/// The order of two texts: by their letters, and of the same ones the small
/// one first.
fn ordered(left: &str, right: &str, lang: &str) -> std::cmp::Ordering {
    // Digits count one by one here, not as numbers.
    let key = |text: &str| -> String {
        let lang = lang.get(..2).unwrap_or(lang);
        let pieces = text.split_inclusive(|c: char| c.is_ascii_digit());
        pieces
            .flat_map(|piece| {
                let words = piece.trim_end_matches(|c: char| c.is_ascii_digit());
                [
                    crate::bib::cite::collated(words, lang),
                    piece[words.len()..].to_owned(),
                ]
            })
            .collect()
    };
    let case = |text: &str| -> Vec<bool> {
        text.chars()
            .filter(|c| c.is_alphabetic())
            .map(char::is_uppercase)
            .collect()
    };
    key(left)
        .cmp(&key(right))
        .then_with(|| case(left).cmp(&case(right)))
        .then_with(|| left.cmp(right))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn patterns_with_stars_fit() {
        for (text, pattern, fit) in [
            ("abcd", "ab*", true),
            ("abcd", "ab??", true),
            ("abcd", "ab?", false),
            ("abc", "*c", true),
            ("ABC", "a*", false),
            ("", "*", true),
            ("aXbXc", "a*b*c", true),
        ] {
            assert_eq!(fits(text, pattern), fit, "{text} {pattern}");
        }
        assert!(!fits(
            &"a".repeat(9000),
            &"*a".repeat(400).replace("a*", "ab*")
        ));
    }

    #[test]
    fn texts_are_in_order_like_in_word() {
        for (a, b) in [
            ("a", "b"),
            ("a", "B"),
            ("a", "Z"),
            ("ä", "z"),
            ("Müller", "Mz"),
            ("a", "A"),
            ("ab", "a-c"),
        ] {
            assert!(ordered(a, b, "de").is_lt(), "{a} {b}");
        }
    }

    #[test]
    fn values_in_codes_are_no_commands() {
        assert_eq!(in_code("a\" \\o \"b", true), "a%22 %5Co %22b");
        assert_eq!(in_code("a\"\\\nb”", false), "a\\\"\\\\ b'");
    }
}
