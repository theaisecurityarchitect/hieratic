//! Tables of contents, lists of figures and the index of a file that is
//! changed. The writer gives those of new content without entries, only with
//! a sample of each kind of line; here they get the headings, the captions
//! and the terms of the whole file. Those the file had are worked out again
//! by Word if what they list has changed.

use std::collections::{BTreeMap, BTreeSet};

use crate::counts::{Counting, Lists};
use crate::docx::body::WITHIN;
use crate::edit::{Trouble, new_text, set_text, text_of};
use crate::index::{IndexEntry, Term, lines};
use crate::places::{at_mut, set_attr, val};
use crate::xml::{Element, Node};

/// On the beginning of the field of a new list: its levels.
pub(crate) const NEW: &str = "hieratic:new";
/// On a sample: its level. 0 is the heading of a letter.
pub(crate) const LEVEL: &str = "hieratic:level";

/// The most entries a list gets here. Word lists more.
const MAX_ENTRIES: usize = 20_000;

/// What the styles of paragraphs say: by the identifier, the outline level
/// from 1, and the names of those of the entries of lists.
pub(crate) struct Levels {
    outline: BTreeMap<String, usize>,
    /// The headings of Word itself.
    headings: BTreeMap<String, usize>,
    /// The identifier of the style of each level of a table of contents.
    toc: BTreeMap<usize, String>,
    /// What numbers the headings.
    lists: Lists,
    /// The names of the styles that mark texts for headers.
    marks: BTreeMap<String, String>,
}

impl Levels {
    pub fn of(styles: Option<&Element>, numbering: Option<&Element>) -> Self {
        let mut own: BTreeMap<&str, (Option<usize>, Option<&str>)> = BTreeMap::new();
        let mut headings = BTreeMap::new();
        let mut toc = BTreeMap::new();
        let mut marks = BTreeMap::new();
        for e in styles.into_iter().flat_map(Element::elements) {
            let Some(id) = e.attr("w:styleId").filter(|_| e.name == "w:style") else {
                continue;
            };
            let name = val(e, "w:name").unwrap_or_default();
            if crate::tally::Role::of(name).is_some() {
                marks.insert(id.to_owned(), name.to_owned());
            }
            let name = name.to_lowercase();
            let numbered = |start: &str| -> Option<usize> {
                let n = name.strip_prefix(start)?.trim().parse().ok()?;
                (1..=9).contains(&n).then_some(n)
            };
            if let Some(level) = numbered("toc ") {
                toc.entry(level).or_insert_with(|| id.to_owned());
            }
            // The headings of Word have their levels by name.
            let by_name = numbered("heading ");
            if let Some(level) = by_name {
                headings.insert(id.to_owned(), level);
            }
            let level = level_of(e.child("w:pPr")).or(by_name);
            own.entry(id).or_insert((level, val(e, "w:basedOn")));
        }
        let levels = own.keys().filter_map(|id| {
            let (mut at, mut steps) = (*id, 0);
            loop {
                let (level, based) = own.get(at)?;
                if let Some(level) = level {
                    return (1..=9).contains(level).then(|| ((*id).to_owned(), *level));
                }
                at = (*based)?;
                steps += 1;
                if steps > 50 {
                    return None;
                }
            }
        });
        Self {
            outline: levels.collect(),
            headings,
            toc,
            lists: Lists::of(numbering, styles),
            marks,
        }
    }
}

impl Levels {
    /// The level of a paragraph in a heading style of Word itself.
    fn of_word(&self, p: &Element) -> Option<usize> {
        let style = p.child("w:pPr").and_then(|pr| val(pr, "w:pStyle"))?;
        let known = self.headings.get(style)?;
        Some(*known)
    }

    /// The names of the styles that mark texts for headers, by identifier.
    pub fn names(&self) -> &BTreeMap<String, String> {
        &self.marks
    }

    /// The heading styles of Word itself with their levels.
    pub fn of_headings(&self) -> &BTreeMap<String, usize> {
        &self.headings
    }
}

/// The level a paragraph says itself: 0 for none, from 1.
fn level_of(props: Option<&Element>) -> Option<usize> {
    let level: usize = val(props?, "w:outlineLvl")?.trim().parse().ok()?;
    Some(if level < 9 { level + 1 } else { 0 })
}

/// What lists can list.
#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) struct Listed {
    /// The level and the text of each heading.
    headings: Vec<(usize, String)>,
    /// The sequence, in lower case, and the text of each caption.
    captions: Vec<(String, String)>,
    /// The codes that mark terms.
    terms: BTreeSet<String>,
}

/// Runs `f` with every paragraph of the text, not those in drawings. With it
/// comes the way to it.
fn paragraphs<'e>(e: &'e Element, way: &mut Vec<usize>, f: &mut impl FnMut(&'e Element, &[usize])) {
    for (i, node) in e.children.iter().enumerate() {
        let Node::Element(c) = node else { continue };
        way.push(i);
        match c.name.as_str() {
            "w:p" => f(c, way),
            "w:pPr" | "w:rPr" | "w:sdtPr" | "w:tblPr" | "w:tcPr" | "w:trPr" | "w:sectPr" => {}
            _ => paragraphs(c, way, f),
        }
        way.pop();
    }
}

/// The code of a field, and whether it stands in the code of another.
type Code = (String, bool);

/// The text of a paragraph and the codes of the fields in it.
fn read(p: &Element) -> (String, Vec<Code>) {
    struct Reading {
        text: String,
        codes: Vec<Code>,
        /// The fields that are open: whether each shows something by now.
        open: Vec<(usize, bool)>,
    }
    fn walk(e: &Element, r: &mut Reading) {
        let shown = r.open.iter().all(|(_, shows)| *shows);
        match e.name.as_str() {
            "w:t" if shown => r.text.push_str(&text_of(e)),
            "w:tab" | "w:br" | "w:cr" if shown => r.text.push(' '),
            "w:noBreakHyphen" if shown => r.text.push('-'),
            "w:instrText" => {
                if let Some((i, false)) = r.open.last()
                    && r.codes[*i].0.len() < 2000
                {
                    r.codes[*i].0.push_str(&text_of(e));
                }
            }
            "w:fldChar" => match e.attr("w:fldCharType") {
                Some("begin") => {
                    r.open.push((r.codes.len(), false));
                    r.codes.push((String::new(), !shown));
                }
                Some("separate") => {
                    if let Some(field) = r.open.last_mut() {
                        field.1 = true;
                    }
                }
                Some("end") => {
                    r.open.pop();
                }
                _ => {}
            },
            "w:pPr"
            | "w:rPr"
            | "w:del"
            | "w:moveFrom"
            | "w:drawing"
            | "w:pict"
            | "w:object"
            | "mc:AlternateContent"
            | "w:sdtPr" => {}
            _ => {
                if e.name == "w:fldSimple" {
                    r.codes
                        .push((e.attr("w:instr").unwrap_or_default().to_owned(), !shown));
                }
                for c in e.elements() {
                    walk(c, r);
                }
            }
        }
    }
    let mut r = Reading {
        text: String::new(),
        codes: Vec::new(),
        open: Vec::new(),
    };
    for c in p.elements() {
        walk(c, &mut r);
    }
    let text = r.text.split_whitespace().collect::<Vec<_>>().join(" ");
    (text, r.codes)
}

fn first_word(code: &str) -> String {
    let word = code.split_whitespace().next().unwrap_or_default();
    word.to_ascii_uppercase()
}

/// The sequence a field counts in, in lower case. Lists do not look into the
/// codes of other fields.
fn sequence((code, nested): &Code) -> Option<String> {
    (!nested && first_word(code) == "SEQ")
        .then(|| code.split_whitespace().nth(1))
        .flatten()
        .map(|s| s.trim_matches('"').to_lowercase())
}

fn heading(p: &Element, levels: &Levels) -> Option<usize> {
    let pr = p.child("w:pPr");
    let style = pr.and_then(|pr| val(pr, "w:pStyle"));
    let level = level_of(pr).or_else(|| levels.outline.get(style?).copied())?;
    (level > 0).then_some(level)
}

impl Listed {
    /// What stands in the text of a document.
    pub fn of(document: &Element, levels: &Levels) -> Self {
        let mut out = Self::default();
        paragraphs(document, &mut Vec::new(), &mut |p, _| {
            let (text, codes) = read(p);
            if let Some(level) = heading(p, levels)
                && !text.is_empty()
            {
                out.headings.push((level, text.clone()));
            }
            for code in codes {
                if let Some(seq) = sequence(&code) {
                    out.captions.push((seq, text.clone()));
                }
                if first_word(&code.0) == "XE" {
                    out.terms.insert(code.0);
                }
            }
        });
        out
    }

    /// Lets Word work out the lists of the file again that list something
    /// else than before.
    pub fn refresh(&self, before: &Self, document: &mut Element) -> bool {
        let contents = self.headings != before.headings || self.captions != before.captions;
        let index = self.terms != before.terms;
        if !contents && !index {
            return false;
        }
        crate::graft::worked_out_again(document, &|code| match first_word(code).as_str() {
            "TOC" => contents,
            "INDEX" => index,
            _ => false,
        })
    }
}

/// The headings of Word above a place: the number alone of the last one of
/// each level.
#[derive(Default, Clone)]
struct Above {
    /// Those the place is under. One without a number ends those below it.
    under: [Option<String>; 9],
    /// The last ones: `None` inside for one without a number.
    last: [Option<Option<String>>; 9],
}

/// Reads `STYLEREF 1 \\s`: the level of the headings whose number it takes.
fn chapter_of(code: &str) -> Option<usize> {
    let mut words = code.split_whitespace();
    let is = words.next()?.eq_ignore_ascii_case("STYLEREF");
    let level: usize = words.next()?.trim_matches('"').parse().ok()?;
    let switch = words.next()? == "\\s" && words.next().is_none();
    (is && switch && (1..=9).contains(&level)).then_some(level)
}

/// The fields of a paragraph that take the number of a heading: which of the
/// children begins each, and the level.
fn chapter_fields(p: &Element) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut open: Vec<(usize, String)> = Vec::new();
    for (i, node) in p.children.iter().enumerate() {
        let Node::Element(run) = node else { continue };
        for e in run.elements() {
            match (e.name.as_str(), e.attr("w:fldCharType")) {
                ("w:fldChar", Some("begin")) => open.push((i, String::new())),
                ("w:fldChar", Some("end")) => {
                    if let Some((at, code)) = open.pop()
                        && let Some(level) = chapter_of(&code)
                    {
                        out.push((at, level));
                    }
                }
                ("w:instrText", _) => {
                    if let Some((_, code)) = open.last_mut().filter(|o| o.1.len() < 200) {
                        code.push_str(&text_of(e));
                    }
                }
                _ => {}
            }
        }
    }
    out
}

/// Writes the numbers of headings into the captions that begin with one.
/// New captions say how many levels there may be; here they learn which
/// heading they stand under.
pub(crate) fn chapters(document: &mut Element, levels: &Levels) {
    let mut above = Above::default();
    let mut counting = Counting::new(&levels.lists);
    let mut found: Vec<(Vec<usize>, Above)> = Vec::new();
    let marked = |p: &Element| p.elements().any(|e| e.attr(WITHIN).is_some());
    paragraphs(document, &mut Vec::new(), &mut |p, way| {
        let number = counting.whole_and_bare(p).map(|(_, bare)| bare);
        if let Some(level) = levels.of_word(p) {
            let at = level - 1;
            above.last[at] = Some(number.clone());
            for lower in &mut above.under[at..] {
                *lower = None;
            }
            above.under[at] = number;
        }
        if marked(p) || !chapter_fields(p).is_empty() {
            found.push((way.to_vec(), above.clone()));
        }
    });
    for (way, above) in found {
        if let Some(p) = at_mut(document, &way) {
            settle_chapters(p, &above);
        }
    }
}

fn settle_chapters(p: &mut Element, above: &Above) {
    let within = |e: &Element| e.attr(WITHIN).and_then(|n| n.parse::<usize>().ok());
    let level_of = |n: usize| (1..=n.min(9)).rev().find(|l| above.under[l - 1].is_some());
    // Without a heading above there is nothing to show.
    p.children.retain(|node| match node {
        Node::Element(e) => within(e).is_none_or(|n| level_of(n).is_some()),
        Node::Text(_) => true,
    });
    for node in &mut p.children {
        let Node::Element(run) = node else { continue };
        let Some(level) = within(run).and_then(level_of) else {
            continue;
        };
        run.attrs.retain(|(k, _)| k != WITHIN);
        for e in run.children.iter_mut() {
            if let Node::Element(e) = e
                && e.name == "w:instrText"
            {
                set_text(e, format!(" STYLEREF {level} \\s "));
            }
        }
    }
    for (at, level) in chapter_fields(p) {
        let Some(Some(number)) = &above.last[level - 1] else {
            continue;
        };
        let mut shows = false;
        let mut new = Some(number.as_str());
        'runs: for node in &mut p.children[at..] {
            let Node::Element(run) = node else { continue };
            for e in run.children.iter_mut() {
                let Node::Element(e) = e else { continue };
                match (e.name.as_str(), e.attr("w:fldCharType")) {
                    ("w:fldChar", Some("separate")) => shows = true,
                    ("w:fldChar", Some("end")) => break 'runs,
                    ("w:t", _) if shows => {
                        set_text(e, new.take().unwrap_or_default().to_owned());
                    }
                    _ => {}
                }
            }
        }
    }
}

/// The part of a code between quotes that begins at `code`, and what follows.
fn quoted(code: &str) -> Option<(String, &str)> {
    let open = |c| matches!(c, '"' | '“' | '”' | '„');
    let from = code.find(open)?;
    let mut chars = code[from..].char_indices().skip(1);
    let mut out = String::new();
    while let Some((i, c)) = chars.next() {
        match c {
            '\\' => {
                // Kept, so that the levels can be told apart.
                out.push(c);
                out.extend(chars.next().map(|(_, c)| c));
            }
            c if open(c) => return Some((out, &code[from + i + c.len_utf8()..])),
            c => out.push(c),
        }
    }
    None
}

/// The levels of a term as they stand in a code.
fn levels_of(text: &str) -> Vec<String> {
    let mut out = vec![String::new()];
    let mut chars = text.chars();
    let mut sorted_by = false;
    while let Some(c) = chars.next() {
        match c {
            '\\' => {
                if let Some(c) = chars.next().filter(|_| !sorted_by)
                    && let Some(last) = out.last_mut()
                {
                    last.push(c);
                }
            }
            ':' => {
                out.push(String::new());
                sorted_by = false;
            }
            // A key for sorting follows.
            ';' => sorted_by = true,
            c if !sorted_by => {
                if let Some(last) = out.last_mut() {
                    last.push(c);
                }
            }
            _ => {}
        }
    }
    out.retain(|s| !s.trim().is_empty());
    out.truncate(crate::index::MAX_LEVELS);
    out
}

/// Reads the code of a field that marks a term.
fn term(code: &str) -> Option<IndexEntry> {
    let (text, rest) = quoted(code)?;
    // Terms of another index.
    if rest.contains("\\f") {
        return None;
    }
    let see = rest
        .find("\\t")
        .and_then(|i| quoted(&rest[i + 2..]))
        .map(|(see, _)| Term(vec![levels_of(&see).join(":")]));
    let term = Term(levels_of(&text));
    (!term.0.is_empty()).then(|| IndexEntry {
        term,
        see,
        ..IndexEntry::default()
    })
}

/// An entry of a list.
struct Entry {
    level: usize,
    /// The number of a heading.
    number: Option<String>,
    text: String,
    /// The bookmark of what it leads to.
    mark: Option<String>,
}

fn element(name: &str, attrs: &[(&str, &str)], children: Vec<Node>) -> Node {
    let mut e = Element {
        name: name.into(),
        children,
        ..Element::default()
    };
    for (k, v) in attrs {
        set_attr(&mut e, k, (*v).to_owned());
    }
    Node::Element(e)
}

fn run(children: Vec<Node>) -> Node {
    element("w:r", &[], children)
}

fn sign(kind: &str) -> Node {
    run(vec![element(
        "w:fldChar",
        &[("w:fldCharType", kind)],
        vec![],
    )])
}

fn said(text: &str) -> Node {
    run(vec![new_text(text)])
}

fn tab() -> Node {
    run(vec![element("w:tab", &[], vec![])])
}

/// The line of an entry, without its page, which only Word knows. `tabbed`
/// puts a tab behind its number.
fn line(entry: &Entry, tabbed: bool) -> Vec<Node> {
    let words = match &entry.number {
        Some(n) if tabbed => vec![said(n), tab(), said(&entry.text)],
        Some(n) => vec![said(&format!("{n} {}", entry.text))],
        None => vec![said(&entry.text)],
    };
    let Some(mark) = &entry.mark else {
        return words;
    };
    vec![element(
        "w:hyperlink",
        &[("w:anchor", mark), ("w:history", "1")],
        words,
    )]
}

/// A list: the way to what holds its lines, and the first and the last of
/// them.
struct List {
    holder: Vec<usize>,
    first: usize,
    last: usize,
    code: String,
    /// Whether it came with new content.
    new: bool,
}

/// Whether a table of contents of the file says no more than is understood
/// here. Word works out the others itself.
fn is_plain(code: &str) -> bool {
    first_word(code) == "TOC"
        && code.split('\\').skip(1).all(|switch| {
            matches!(
                switch.chars().next(),
                Some('o' | 'h' | 'z' | 'u' | 'c' | 'w')
            )
        })
}

/// The first and the last level of a code such as `TOC \o "1-3"`.
fn range(code: &str) -> (usize, usize) {
    let text = code
        .find("\\o")
        .and_then(|i| quoted(&code[i..]))
        .map(|(r, _)| r);
    let range = text.and_then(|r| {
        let (from, to) = r.split_once('-')?;
        Some((from.trim().parse().ok()?, to.trim().parse().ok()?))
    });
    range.unwrap_or((1, 9))
}

/// Finds the new lists of a text, and with `old` also the tables of contents
/// it had, as far as they can be written anew.
fn find_lists(e: &Element, old: bool, way: &mut Vec<usize>, out: &mut Vec<List>) {
    struct Open {
        first: usize,
        depth: usize,
        code: String,
        coded: bool,
        new: bool,
    }
    let mut open: Option<Open> = None;
    for (i, node) in e.children.iter().enumerate() {
        let Node::Element(c) = node else { continue };
        if c.name != "w:p" {
            if matches!(c.name.as_str(), "w:bookmarkStart" | "w:bookmarkEnd") {
                continue;
            }
            // Something else stands between the lines.
            open = None;
            way.push(i);
            find_lists(c, old, way, out);
            way.pop();
            continue;
        }
        let mut written = false;
        let mut stack: Vec<&Element> = vec![c];
        while let Some(x) = stack.pop() {
            match x.name.as_str() {
                "w:t" | "w:drawing" | "w:pict" => written = true,
                "w:instrText" => {
                    if let Some(o) = open.as_mut().filter(|o| o.depth == 1 && !o.coded) {
                        o.code.push_str(&text_of(x));
                    }
                }
                "w:fldChar" => match (x.attr("w:fldCharType"), open.as_mut()) {
                    (Some("begin"), Some(o)) => o.depth += 1,
                    // The lines begin with the field.
                    (Some("begin"), None) if !written => {
                        open = Some(Open {
                            first: i,
                            depth: 1,
                            code: String::new(),
                            coded: false,
                            new: x.attr(NEW).is_some(),
                        });
                    }
                    (Some("separate"), Some(o)) if o.depth == 1 => o.coded = true,
                    (Some("end"), Some(o)) => {
                        o.depth -= 1;
                        if o.depth == 0
                            && let Some(o) = open.take()
                            && (o.new
                                || old
                                    && o.coded
                                    && is_plain(&o.code)
                                    && is_free(&e.children[o.first..=i]))
                        {
                            out.push(List {
                                holder: way.clone(),
                                first: o.first,
                                last: i,
                                code: o.code,
                                new: o.new,
                            });
                        }
                    }
                    _ => {}
                },
                "w:pPr" | "w:sdtPr" => {}
                _ => {
                    let kids: Vec<&Element> = x.elements().collect();
                    stack.extend(kids.into_iter().rev());
                }
            }
        }
    }
}

/// What a field begins with in the first paragraph of its lines: all up to
/// what it shows.
fn start_of(p: &Element) -> Option<usize> {
    p.children.iter().position(|n| {
        let Node::Element(e) = n else { return false };
        e.name == "w:r"
            && e.elements()
                .any(|f| f.name == "w:fldChar" && f.attr("w:fldCharType") == Some("separate"))
    })
}

/// Whether the lines of a list of the file can be exchanged, and nothing
/// else is lost with them.
fn is_free(lines: &[Node]) -> bool {
    let lines: Vec<&Element> = lines
        .iter()
        .filter_map(|n| match n {
            Node::Element(e) => Some(e),
            Node::Text(_) => None,
        })
        .collect();
    let [first, between @ .., last] = lines.as_slice() else {
        return false;
    };
    let ends_section = |p: &Element| {
        p.child("w:pPr")
            .is_some_and(|p| p.child("w:sectPr").is_some())
    };
    if start_of(first).is_none()
        || text_behind_end(last)
        || ends_section(first)
        || between.iter().any(|p| ends_section(p))
        || ends_section(last) && !read(last).0.is_empty()
    {
        return false;
    }
    // Places that begin or end within the lines, and changes and comments.
    let mut open: BTreeSet<&str> = BTreeSet::new();
    let mut stack: Vec<&Element> = lines.iter().rev().copied().collect();
    while let Some(e) = stack.pop() {
        let id = e.attr("w:id").unwrap_or_default();
        match e.name.as_str() {
            "w:bookmarkStart" => {
                open.insert(id);
            }
            "w:bookmarkEnd" if !open.remove(id) => return false,
            "w:ins"
            | "w:del"
            | "w:moveFrom"
            | "w:moveTo"
            | "w:commentRangeStart"
            | "w:commentRangeEnd"
            | "w:commentReference"
            | "w:sdt"
            | "w:drawing"
            | "w:pict"
            | "w:footnoteReference"
            | "w:endnoteReference" => return false,
            _ => {}
        }
        let kids: Vec<&Element> = e.elements().collect();
        stack.extend(kids.into_iter().rev());
    }
    open.is_empty()
}

/// Whether text stands behind the last field of a paragraph.
fn text_behind_end(p: &Element) -> bool {
    let mut behind = false;
    let mut stack = vec![p];
    while let Some(e) = stack.pop() {
        match e.name.as_str() {
            "w:fldChar" => behind = false,
            "w:t" | "w:drawing" | "w:sectPr" => behind = true,
            _ => {}
        }
        let kids: Vec<&Element> = e.elements().collect();
        stack.extend(kids.into_iter().rev());
    }
    behind
}

/// The bookmarks of a paragraph that tables of contents made.
fn toc_mark(p: &Element) -> Option<String> {
    p.descendants("w:bookmarkStart")
        .into_iter()
        .filter_map(|b| b.attr("w:name"))
        .find(|n| n.starts_with("_Toc"))
        .map(str::to_owned)
}

/// Gives the new lists of a document their entries, and with `old` also the
/// tables of contents it had: Word itself only brings their page numbers up
/// to date. `captions` are the sequences that are counted anew before the
/// file is written. Says which of the new ones stay empty, and with "pages"
/// that a table of contents the file had got lines without a page number.
pub(crate) fn fill(
    document: &mut Element,
    levels: &Levels,
    captions: &BTreeSet<String>,
    old: bool,
) -> Result<Vec<&'static str>, Trouble> {
    let mut lists = Vec::new();
    find_lists(document, old, &mut Vec::new(), &mut lists);
    if lists.is_empty() {
        return Ok(Vec::new());
    }
    // Captions as they will be numbered.
    let counted = lists.iter().any(|l| l.code.contains("\\c")).then(|| {
        let mut copy = document.clone();
        crate::graft::count_captions(&mut copy, captions, &levels.headings);
        copy
    });
    let mut used = BTreeSet::new();
    let mut ids = BTreeSet::new();
    crate::template::each_mut(document, &mut |e| {
        if e.name == "w:bookmarkStart" {
            used.extend(e.attr("w:name").map(str::to_owned));
        }
        ids.extend(e.attr("w:id").and_then(|v| v.trim().parse::<i64>().ok()));
    });
    let mut numbers: BTreeMap<Vec<usize>, String> = BTreeMap::new();
    let mut counting = Counting::new(&levels.lists);
    paragraphs(document, &mut Vec::new(), &mut |p, way| {
        if let Some(number) = counting.next(p)
            && heading(p, levels).is_some()
        {
            numbers.insert(way.to_vec(), number);
        }
    });
    // The marks that headings and captions get, by the way to each.
    let mut marks: BTreeMap<Vec<usize>, (String, i64)> = BTreeMap::new();
    let (mut number, mut id) = (0usize, 0x2000_0000i64);
    let mut empty = Vec::new();
    let mut made: Vec<(List, Vec<Entry>)> = Vec::new();
    for list in lists {
        let mut entries = Vec::new();
        let is_index = first_word(&list.code) == "INDEX";
        if is_index {
            let listed = Listed::of(document, levels);
            let terms: Vec<IndexEntry> = listed.terms.iter().filter_map(|c| term(c)).collect();
            let letters = list.code.contains("\\h");
            for line in lines(terms.iter()) {
                if let Some(letter) = line.letter.filter(|_| letters) {
                    entries.push(Entry {
                        level: 0,
                        number: None,
                        text: letter.to_string(),
                        mark: None,
                    });
                }
                entries.push(Entry {
                    level: line.level + 1,
                    number: None,
                    text: match line.see {
                        Some(see) => format!("{}, {see}", line.term),
                        None => line.term,
                    },
                    mark: None,
                });
            }
        } else {
            let of = list
                .code
                .find("\\c")
                .and_then(|i| quoted(&list.code[i..]))
                .map(|(seq, _)| seq.to_lowercase());
            let (from, to) = range(&list.code);
            // Only the headings of Word, unless the code says otherwise.
            let outlined = list.code.contains("\\u");
            let source = counted
                .as_ref()
                .filter(|_| of.is_some())
                .unwrap_or(document);
            paragraphs(source, &mut Vec::new(), &mut |p, way| {
                let (text, codes) = read(p);
                let level = match &of {
                    Some(of) => codes
                        .iter()
                        .any(|c| sequence(c).as_ref() == Some(of))
                        .then_some(1),
                    None => heading(p, levels).filter(|l| {
                        let style = p.child("w:pPr").and_then(|pr| val(pr, "w:pStyle"));
                        let known = style.is_some_and(|s| levels.headings.contains_key(s));
                        (from..=to).contains(l) && (known || outlined)
                    }),
                };
                let Some(level) = level.filter(|_| !text.is_empty()) else {
                    return;
                };
                let mark = toc_mark(p)
                    .or_else(|| marks.get(way).map(|m| m.0.clone()))
                    .unwrap_or_else(|| {
                        let name = loop {
                            number += 1;
                            let name = format!("_Toc{:09}", 700_000_000 + number);
                            if used.insert(name.clone()) {
                                break name;
                            }
                        };
                        id += 1;
                        while !ids.insert(id) {
                            id += 1;
                        }
                        marks.insert(way.to_vec(), (name.clone(), id));
                        name
                    });
                entries.push(Entry {
                    level,
                    number: numbers.get(way).cloned(),
                    text,
                    mark: Some(mark),
                });
            });
        }
        if entries.is_empty() && list.new {
            empty.push(if is_index { "index" } else { "toc" });
        }
        entries.truncate(MAX_ENTRIES);
        made.push((list, entries));
    }
    for (way, (name, id)) in marks {
        let id = id.to_string();
        if let Some(p) = at_mut(document, &way) {
            let from = p
                .children
                .iter()
                .position(|n| !matches!(n, Node::Element(e) if e.name == "w:pPr"))
                .unwrap_or(p.children.len());
            p.children.insert(
                from,
                element(
                    "w:bookmarkStart",
                    &[("w:id", &id), ("w:name", &name)],
                    vec![],
                ),
            );
            p.children
                .push(element("w:bookmarkEnd", &[("w:id", &id)], vec![]));
        }
    }
    // From the back, so that the ways to the others stay right.
    for (list, entries) in made.into_iter().rev() {
        let Some(holder) = at_mut(document, &list.holder) else {
            continue;
        };
        let old: Vec<Node> = holder
            .children
            .splice(list.first..=list.last, std::iter::empty())
            .collect();
        let old: Vec<Element> = old
            .into_iter()
            .filter_map(|n| match n {
                Node::Element(e) => Some(e),
                Node::Text(_) => None,
            })
            .collect();
        let has_new = holder_lines(holder, list.first, &old, &entries, &list, levels);
        if has_new && !list.new && !empty.contains(&"pages") {
            empty.push("pages");
        }
    }
    Ok(empty)
}

/// Writes the lines of a list between those of its holder, and says whether
/// one of them was not there before.
fn holder_lines(
    holder: &mut Element,
    at: usize,
    old: &[Element],
    entries: &[Entry],
    list: &List,
    levels: &Levels,
) -> bool {
    let mut has_new = false;
    let first = old.first();
    let from = first.and_then(start_of).map_or(0, |i| i + 1);
    let mut start: Vec<Node> = first
        .map_or(&[][..], |p| &p.children[..from])
        .iter()
        .filter(|n| matches!(n, Node::Element(e) if e.name == "w:r"))
        .cloned()
        .collect();
    for n in &mut start {
        if let Node::Element(e) = n {
            crate::template::each_mut(e, &mut |e| e.attrs.retain(|(k, _)| k != NEW));
        }
    }
    // Word puts a tab behind the number, others a space.
    let tabbed = !list.new
        && old.iter().any(|p| {
            p.descendants("w:r")
                .iter()
                .filter(|r| r.child("w:tab").is_some())
                .count()
                > 1
        });
    let sample = |level: usize| {
        let of = |p: &&Element| p.attr(LEVEL).and_then(|l| l.parse::<usize>().ok());
        if !list.new {
            let style = |p: &&Element| {
                let style = p.child("w:pPr").and_then(|pr| val(pr, "w:pStyle"));
                style.is_some() && style == levels.toc.get(&level).map(String::as_str)
            };
            return old.iter().find(style);
        }
        let samples = || old.iter().filter(|p| p.attr(LEVEL).is_some());
        samples()
            .find(|p| of(p) == Some(level))
            .or_else(|| samples().rfind(|p| of(p) <= Some(level)))
    };
    let mut new = Vec::with_capacity(entries.len() + 1);
    for entry in entries {
        // A line that is there stays, if it says the same.
        let words = [entry.number.as_deref().unwrap_or_default(), &entry.text].concat();
        let bare = |s: &str| {
            let s: String = s.split_whitespace().collect();
            s.trim_end_matches(|c: char| c.is_ascii_digit()).to_owned()
        };
        let same = old.iter().position(|p| {
            !list.new
                && entry.mark.is_some()
                && p.descendants("w:hyperlink")
                    .iter()
                    .any(|l| l.attr("w:anchor") == entry.mark.as_deref())
                && bare(&read(p).0) == bare(&words)
        });
        if let Some(i) = same {
            let mut kept = old[i].clone();
            if i == 0 {
                kept.children.drain(..from);
                if let Some(pr) = old[0].child("w:pPr") {
                    kept.children.insert(0, Node::Element(pr.clone()));
                }
            }
            let signs = kept.descendants("w:fldChar");
            let of = |kind: &str| {
                let kind = Some(kind);
                signs
                    .iter()
                    .filter(|f| f.attr("w:fldCharType") == kind)
                    .count()
            };
            // The list itself may end in its last line.
            if of("begin") == of("end") {
                let at = usize::from(kept.child("w:pPr").is_some());
                kept.children.splice(at..at, start.drain(..));
                new.push(Node::Element(kept));
                continue;
            }
        }
        has_new = true;
        let mut p = Element {
            name: "w:p".into(),
            ..Element::default()
        };
        if let Some(sample) = sample(entry.level) {
            p.attrs = sample.attrs.clone();
            // Each paragraph has an identifier of its own.
            p.attrs
                .retain(|(k, _)| !matches!(k.as_str(), LEVEL | "w14:paraId" | "w14:textId"));
            p.children
                .extend(sample.child("w:pPr").cloned().map(Node::Element));
        } else if let Some(style) = levels.toc.get(&entry.level) {
            // A level the list did not have by now.
            let tabs = old.iter().find_map(|p| p.child("w:pPr")?.child("w:tabs"));
            let mut props = vec![element("w:pStyle", &[("w:val", style)], vec![])];
            props.extend(tabs.cloned().map(Node::Element));
            p.children.push(element("w:pPr", &[], props));
        }
        p.children.append(&mut start);
        p.children.extend(line(entry, tabbed));
        new.push(Node::Element(p));
    }
    let mut last = Element {
        name: "w:p".into(),
        attrs: old.last().map(|p| p.attrs.clone()).unwrap_or_default(),
        ..Element::default()
    };
    last.attrs.retain(|(k, _)| k != LEVEL);
    // The last line of a list of the file may end a section.
    if let Some(p) = old.last().filter(|p| !list.new && read(p).0.is_empty()) {
        last.children
            .extend(p.child("w:pPr").cloned().map(Node::Element));
    }
    last.children.append(&mut start);
    last.children.push(sign("end"));
    new.push(Node::Element(last));
    holder.children.splice(at..at, new);
    has_new
}

/// Settles what the marks remember for the fields of headers: each one holds
/// the text of the one before it too, and the first one says that it is.
/// `names` are the styles, by their identifiers.
pub(crate) fn marks(document: &mut Element, names: &BTreeMap<String, String>) {
    use crate::tally::Role;
    /// How far the runs of a name have come.
    #[derive(Default)]
    struct At {
        /// The text of the mark before.
        before: Option<String>,
        /// Its own text, once it came by.
        own: Option<String>,
    }
    let styles: BTreeMap<&str, (&str, Role)> = names
        .iter()
        .filter_map(|(id, name)| Some((id.as_str(), Role::of(name)?)))
        .collect();
    if styles.is_empty() {
        return;
    }
    let mut all: BTreeMap<&str, At> = BTreeMap::new();
    let mut stack: Vec<&mut Element> = vec![document];
    while let Some(e) = stack.pop() {
        let style = (e.name == "w:r")
            .then(|| e.child("w:rPr").and_then(|p| val(p, "w:rStyle")))
            .flatten();
        let Some(&(name, role)) = style.and_then(|s| styles.get(s)) else {
            stack.extend(e.children.iter_mut().rev().filter_map(|n| match n {
                Node::Element(c) => Some(c),
                Node::Text(_) => None,
            }));
            continue;
        };
        let at = all.entry(name).or_default();
        let Some(Node::Element(text)) = e
            .children
            .iter_mut()
            .find(|n| matches!(n, Node::Element(t) if t.name == "w:t"))
        else {
            continue;
        };
        let wanted = match (role, &at.own) {
            (Role::Text, _) => {
                at.own = Some(text_of(text));
                continue;
            }
            (Role::Before, None) => at.before.clone().unwrap_or_else(|| " ".to_owned()),
            (Role::Before, Some(own)) => own.clone(),
            (Role::On, None) if at.before.is_none() => crate::tally::OFF.to_owned(),
            (Role::On, None) => crate::tally::ON.to_owned(),
            (Role::On, Some(_)) => {
                at.before = at.own.take();
                crate::tally::ON.to_owned()
            }
        };
        if text_of(text) != wanted {
            set_text(text, wanted);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_of_terms_are_read() {
        let of = |code: &str| term(code).map(|e| (e.term.0, e.see.map(|s| s.0[0].clone())));
        let words = |w: &[&str]| w.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        assert_eq!(
            of(r#"XE "Server:cooling" \b"#),
            Some((words(&["Server", "cooling"]), None))
        );
        assert_eq!(
            of(r#"XE "a\:b;key" \t "see “x""#),
            Some((words(&["a:b"]), Some("see ".into())))
        );
        assert_eq!(of(r#" XE "x" \f "other""#), None);
        assert_eq!(of("XE"), None);
        assert_eq!(of(r#"XE "open"#), None);
        assert_eq!(of(r#"XE "\"#), None);
    }
}
