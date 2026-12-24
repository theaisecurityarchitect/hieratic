//! Changes an existing Word file and leaves everything else in it as it
//! is: fills its placeholders with data, and exchanges texts.
//!
//! A placeholder is written into the text of the file, in Word, between
//! two pairs of braces. What stands between them is the same small
//! language as in a document written as JSON (see [`crate::data`]):
//!
//! - `{{ name }}`, `{{ order.total | currency:EUR }}` is replaced by a
//!   value.
//! - `{{#each items}}` … `{{/each}}` is a part that is written once for
//!   every entry of a list. The entry is called `item`, or what `as`
//!   says: `{{#each items as it}}`; `index n` names a counter from 1.
//! - `{{#if total > 100}}` … `{{/if}}` is a part that is kept where the
//!   test holds.
//! - `\{{` stands for two braces that are meant as text.
//!
//! The start and the end of a part stand in the same paragraph, or in the
//! same table (the part is then whole rows), or each in a paragraph of
//! its own (the part is then everything between the two).
//!
//! The file is treated as hostile: it is refused if it loads something
//! from outside, holds macros, or holds a field that loads or runs
//! something. Parts of the file that nothing changes are copied byte for
//! byte.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::Value;

use crate::data::{DataLimits, Scope, is_a_name};
use crate::docx::WORKBOOK;

use crate::places::{Places, Step, Story};
use crate::template::{
    FieldCode, FieldFault, field_codes, rels_of, resolve, safe_address, safe_link_code,
    safe_target, usual_prefixes,
};
use crate::xml::{self, Element, Node, XmlLimits};
use crate::zip::{self, ZipLimits, ZipWriter};

const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
/// The most bytes between the braces of a placeholder.
const MAX_TAG: usize = 1000;
/// The most problems that are collected before giving up.
const MAX_TROUBLES: usize = 50;

/// Fields that load a file, run a program or ask the reader. A file that
/// holds one is not filled and passed on.
const LOADING_FIELDS: &[&str] = &[
    "DDE",
    "DDEAUTO",
    "INCLUDETEXT",
    "INCLUDEPICTURE",
    "INCLUDE",
    "IMPORT",
    "LINK",
    "EMBED",
    "DATABASE",
    "MACROBUTTON",
    "GOTOBUTTON",
    "PRINT",
    "RD",
    "FILLIN",
    "ASK",
];

/// What bounds the work.
#[derive(Debug, Clone, Copy)]
pub struct EditLimits {
    /// The most elements the changed parts may have together.
    pub max_nodes: usize,
    /// The most bytes the file written may have, unpacked.
    pub max_bytes: usize,
    /// The most places at which texts are exchanged.
    pub max_replacements: usize,
    /// When to give up.
    pub deadline: Option<std::time::Instant>,
}

/// The data for the placeholders of a file.
#[derive(Debug, Clone, Copy)]
pub struct Fill<'a> {
    /// The values by name.
    pub data: &'a Value,
    /// The language whose formats numbers and dates take, as in `lang`.
    pub lang: &'a str,
    /// What calculating may cost.
    pub limits: &'a DataLimits,
    /// The list of the data the text is written for, once for each entry.
    pub records: Option<&'a str>,
}

/// What to do with a file.
#[derive(Debug, Clone, Default)]
pub struct Job<'a> {
    /// Fill the placeholders: the data, and the place of the change that
    /// asks for it, for messages.
    pub fill: Option<(Fill<'a>, String)>,
    /// What else to do, in order, each with the place of the change in
    /// the request, for messages.
    pub steps: Vec<(Step, String)>,
    /// Who signs the changes, and when, if they are shown as tracked.
    pub track: Option<(String, Option<String>)>,
    /// The new content, as the document it was written as, every piece in
    /// an element of its own.
    pub new: Option<&'a [u8]>,
    /// The files for pictures that are exchanged.
    pub images: Vec<crate::imagery::New>,
}

/// Finds the file for a picture that the data names, or says why it cannot
/// be used and what to do about it.
pub type Finder<'a> =
    dyn FnMut(&str) -> Result<crate::decode::Found, (String, Option<String>)> + 'a;

/// Something that keeps a file from being changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Trouble {
    /// Where in the request the trouble comes from, as a JSON Pointer;
    /// empty for the file itself.
    pub path: String,
    /// What is wrong.
    pub message: String,
    /// What to do about it.
    pub hint: Option<String>,
}

impl Trouble {
    pub(crate) fn new(message: impl Into<String>) -> Self {
        Self {
            path: String::new(),
            message: message.into(),
            hint: None,
        }
    }

    pub(crate) fn hint(message: impl Into<String>, hint: impl Into<String>) -> Self {
        Self {
            path: String::new(),
            message: message.into(),
            hint: Some(hint.into()),
        }
    }

    pub(crate) fn at(mut self, path: &str) -> Self {
        self.path = path.to_owned();
        self
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    /// A value.
    Value,
    /// The start of a part that repeats.
    Each,
    /// The start of a part that is kept or left out.
    If,
    /// The end of a part.
    Close,
    /// Two braces that are meant as text.
    Braces,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Tag {
    pub kind: Kind,
    /// What is calculated: the value, the list or the test. For an end,
    /// the word of the part it ends.
    name: String,
    /// What an entry of the list is called.
    entry: String,
    /// What the counter is called, if it has a name.
    index: Option<String>,
    /// The placeholder as it stands in the file.
    raw: String,
}

impl Tag {
    fn is_section(&self) -> bool {
        matches!(self.kind, Kind::Each | Kind::If | Kind::Close)
    }

    /// The word that ends the part this starts.
    fn word(&self) -> &str {
        match self.kind {
            Kind::Each => "each",
            Kind::If => "if",
            _ => &self.name,
        }
    }

    pub fn shown(&self) -> String {
        shorten(&self.raw)
    }

    /// What is asked for.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Whether it stands for a mail merge field.
    fn is_merged(&self) -> bool {
        crate::merge::is_ask(&self.name)
    }
}

/// Reads what stands between the braces.
fn parse_tag(inner: &str) -> Option<Tag> {
    let raw = format!("{{{{{inner}}}}}");
    let inner = inner.trim();
    if inner.is_empty() || inner.len() > MAX_TAG {
        return None;
    }
    let tag = |kind, name: &str| Tag {
        kind,
        name: name.trim().to_owned(),
        entry: "item".to_owned(),
        index: None,
        raw: raw.clone(),
    };
    if let Some(end) = inner.strip_prefix('/') {
        let end = end.trim();
        return matches!(end, "each" | "if").then(|| tag(Kind::Close, end));
    }
    let Some(start) = inner.strip_prefix('#') else {
        return Some(tag(Kind::Value, inner));
    };
    let (word, rest) = start
        .trim_start()
        .split_once(char::is_whitespace)
        .unwrap_or((start, ""));
    match word {
        "if" if !rest.trim().is_empty() => Some(tag(Kind::If, rest)),
        "each" => {
            // Behind the list: "as name", then "index name".
            let mut words: Vec<&str> = rest.split_whitespace().collect();
            let mut named = |key: &str| -> Result<Option<String>, ()> {
                match words.len().checked_sub(2) {
                    Some(at) if words[at] == key => {
                        let name = words[at + 1];
                        if !is_a_name(name) {
                            return Err(());
                        }
                        let name = name.to_owned();
                        words.truncate(at);
                        Ok(Some(name))
                    }
                    _ => Ok(None),
                }
            };
            let index = named("index").ok()?;
            let entry = named("as").ok()?;
            if words.is_empty() {
                return None;
            }
            let mut out = tag(Kind::Each, &words.join(" "));
            out.index = index;
            if let Some(entry) = entry {
                out.entry = entry;
            }
            Some(out)
        }
        _ => None,
    }
}

/// The placeholders of a text: where each stands, and what it says, or
/// `None` where braces hold something that is no placeholder.
///
/// The text is gone through once, whatever it holds: a file may be made
/// of braces.
pub(crate) fn find_tags(text: &str) -> Vec<(std::ops::Range<usize>, Option<Tag>)> {
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    // Behind the last pair that closes, nothing is a placeholder.
    let Some(last_close) = text.rfind("}}") else {
        if let Some(start) = text.find("{{") {
            out.push((start..text.len(), None));
        }
        return out;
    };
    let mut from = 0;
    while let Some(at) = text[from..].find("{{") {
        let start = from + at;
        // `\{{` is two braces, not a placeholder.
        if text[from..start].ends_with('\\') {
            out.push((
                start - 1..start + 2,
                Some(Tag {
                    kind: Kind::Braces,
                    name: String::new(),
                    entry: String::new(),
                    index: None,
                    raw: "\\{{".to_owned(),
                }),
            ));
            from = start + 2;
            continue;
        }
        if start + 2 > last_close {
            out.push((start..text.len(), None));
            break;
        }
        // One brace too many in front: the inner pair is the placeholder.
        if bytes.get(start + 2) == Some(&b'{') {
            out.push((start..start + 1, None));
            from = start + 1;
            continue;
        }
        // The next pair of braces, opening or closing.
        let mut at = start + 2;
        let mut next = None;
        while at + 1 < bytes.len() {
            if bytes[at] == bytes[at + 1] && (bytes[at] == b'{' || bytes[at] == b'}') {
                next = Some(at);
                break;
            }
            at += 1;
        }
        match next {
            Some(end) if bytes[end] == b'}' => {
                out.push((start..end + 2, parse_tag(&text[start + 2..end])));
                from = end + 2;
            }
            // A pair that is opened again before it ends holds no name.
            Some(again) => {
                out.push((start..start + 2, None));
                from = again;
            }
            None => {
                out.push((start..text.len(), None));
                break;
            }
        }
    }
    out
}

pub(crate) fn shorten(text: &str) -> String {
    let mut out: String = text.chars().take(60).collect();
    if text.chars().count() > 60 {
        out.push('…');
    }
    out
}

/// The text of a `w:t`.
pub(crate) fn text_of(t: &Element) -> String {
    t.children
        .iter()
        .filter_map(|n| match n {
            Node::Text(s) => Some(s.as_str()),
            Node::Element(_) => None,
        })
        .collect()
}

pub(crate) fn set_text(t: &mut Element, text: String) {
    t.children = vec![Node::Text(text)];
    t.attrs.retain(|(k, _)| k != "xml:space");
    t.attrs.push(("xml:space".into(), "preserve".into()));
}

pub(crate) fn new_text(text: &str) -> Node {
    Node::Element(Element {
        name: "w:t".into(),
        attrs: vec![("xml:space".into(), "preserve".into())],
        children: vec![Node::Text(text.to_owned())],
    })
}

pub(crate) fn empty(name: &str) -> Node {
    Node::Element(Element {
        name: name.into(),
        ..Element::default()
    })
}

/// The texts of a paragraph in order, without those of paragraphs inside
/// it (in a text box).
fn texts(e: &Element, out: &mut Vec<String>) {
    for child in e.elements() {
        match child.name.as_str() {
            "w:p" => {}
            "w:t" => out.push(text_of(child)),
            _ => texts(child, out),
        }
    }
}

/// Sets the texts of a paragraph, in the order [`texts`] gives them.
fn set_texts(e: &mut Element, new: &mut std::vec::IntoIter<Option<String>>) {
    for child in &mut e.children {
        let Node::Element(child) = child else {
            continue;
        };
        match child.name.as_str() {
            "w:p" => {}
            "w:t" => {
                if let Some(Some(text)) = new.next() {
                    set_text(child, text);
                }
            }
            _ => set_texts(child, new),
        }
    }
}

/// Word cuts text into pieces as it likes, also in the middle of a
/// placeholder. Every placeholder is moved whole into the piece it starts
/// in.
fn join_split_tags(p: &mut Element) {
    let mut pieces = Vec::new();
    texts(p, &mut pieces);
    if pieces.len() < 2 || !pieces.iter().any(|t| t.contains('{')) {
        return;
    }
    let joined: String = pieces.concat();
    let tags = find_tags(&joined);
    // Where each piece starts in the joined text.
    let mut starts = Vec::with_capacity(pieces.len());
    let mut at = 0;
    for piece in &pieces {
        starts.push(at);
        at += piece.len();
    }
    let piece_of = |offset: usize| starts.partition_point(|s| *s <= offset).saturating_sub(1);
    let mut new: Vec<String> = vec![String::new(); pieces.len()];
    let mut changed = vec![false; pieces.len()];
    // Text outside placeholders stays in its piece.
    let plain = |new: &mut Vec<String>, range: std::ops::Range<usize>| {
        if range.is_empty() {
            return;
        }
        let mut k = piece_of(range.start);
        while k < pieces.len() && starts[k] < range.end {
            let from = starts[k].max(range.start);
            let to = (starts[k] + pieces[k].len()).min(range.end);
            if from < to {
                new[k].push_str(&joined[from..to]);
            }
            k += 1;
        }
    };
    let mut done = 0;
    for (range, tag) in &tags {
        if tag.is_none() {
            continue;
        }
        plain(&mut new, done..range.start);
        let first = piece_of(range.start);
        let last = piece_of(range.end - 1);
        new[first].push_str(&joined[range.clone()]);
        if first != last {
            for flag in &mut changed[first..=last] {
                *flag = true;
            }
        }
        done = range.end;
    }
    plain(&mut new, done..joined.len());
    if !changed.iter().any(|c| *c) {
        return;
    }
    let new: Vec<Option<String>> = new
        .into_iter()
        .zip(changed)
        .map(|(text, changed)| changed.then_some(text))
        .collect();
    set_texts(p, &mut new.into_iter());
}

fn join_everywhere(e: &mut Element) {
    if e.name == "w:p" {
        join_split_tags(e);
    }
    for child in &mut e.children {
        if let Node::Element(child) = child {
            join_everywhere(child);
        }
    }
}

/// The parts of a paragraph or row, in order: the tags that start and end
/// parts, each with the number of the paragraph it stands in.
fn section_tags(e: &Element, paragraph: &mut usize, out: &mut Vec<(usize, Tag)>) {
    for child in e.elements() {
        match child.name.as_str() {
            "w:p" => {
                *paragraph += 1;
                section_tags(child, paragraph, out);
            }
            "w:t" => {
                let text = text_of(child);
                for (_, tag) in find_tags(&text) {
                    if let Some(tag) = tag.filter(Tag::is_section) {
                        out.push((*paragraph, tag));
                    }
                }
            }
            // A table in a cell has rows and parts of its own.
            "w:tbl" => {}
            _ => section_tags(child, paragraph, out),
        }
    }
}

/// The tag a paragraph consists of, if it holds one start or end of a
/// part and nothing else.
fn sole_tag(p: &Element) -> Option<Tag> {
    let mut pieces = Vec::new();
    texts(p, &mut pieces);
    let joined = pieces.concat();
    let text = joined.trim();
    if !text.starts_with("{{") {
        return None;
    }
    let tags = find_tags(text);
    let [(range, Some(tag))] = tags.as_slice() else {
        return None;
    };
    let alone = range.start == 0 && range.end == text.len() && tag.is_section();
    // The paragraph goes with its tag: it must hold nothing else.
    (alone && is_plain(p)).then(|| tag.clone())
}

/// Whether a paragraph holds text and nothing that would be lost with
/// it: no picture, no break, no bookmark, no field, no end of a section.
fn is_plain(p: &Element) -> bool {
    // Word marks the place of the last change with a bookmark of its own.
    let cursor: Vec<&str> = p
        .elements()
        .filter(|e| e.name == "w:bookmarkStart" && e.attr("w:name") == Some("_GoBack"))
        .filter_map(|e| e.attr("w:id"))
        .collect();
    p.elements().all(|child| match child.name.as_str() {
        "w:pPr" => child.child("w:sectPr").is_none(),
        "w:proofErr" => true,
        "w:bookmarkStart" => child.attr("w:name") == Some("_GoBack"),
        "w:bookmarkEnd" => child.attr("w:id").is_some_and(|id| cursor.contains(&id)),
        "w:r" => child
            .elements()
            .all(|c| matches!(c.name.as_str(), "w:rPr" | "w:t" | "w:lastRenderedPageBreak")),
        _ => false,
    })
}

/// For every place where a part starts, the place where it ends. `kinds`
/// says of each place whether a part starts there (`Some(true)`), ends
/// there (`Some(false)`) or neither. One pass, however many parts never
/// end.
fn pair_up(kinds: impl Iterator<Item = Option<bool>>) -> Vec<Option<usize>> {
    let mut ends = Vec::new();
    let mut open = Vec::new();
    for (i, kind) in kinds.enumerate() {
        ends.push(None);
        match kind {
            Some(true) => open.push(i),
            Some(false) => {
                if let Some(start) = open.pop() {
                    ends[start] = Some(i);
                }
            }
            None => {}
        }
    }
    ends
}

/// Whether a table has a row.
fn has_rows(table: &Element) -> bool {
    let mut stack = vec![table];
    while let Some(e) = stack.pop() {
        for child in e.elements() {
            match child.name.as_str() {
                "w:tr" => return true,
                "w:sdt" | "w:sdtContent" | "w:customXml" => stack.push(child),
                _ => {}
            }
        }
    }
    false
}

/// A cell, a text box, a header, a footer and a note end with a
/// paragraph: Word takes a file for damaged where one does not.
pub(crate) fn end_with_paragraph(children: &mut Vec<Node>) {
    let last = children.iter().rev().find_map(|n| match n {
        Node::Element(e)
            if matches!(e.name.as_str(), "w:p" | "w:tbl" | "w:sdt" | "w:customXml") =>
        {
            Some(e.name.as_str())
        }
        _ => None,
    });
    if matches!(last, None | Some("w:tbl")) {
        children.push(empty("w:p"));
    }
}

/// Takes the first or the last start or end of a part out of the text
/// below `e`. Gives back whether one was found.
fn strip_tag(e: &mut Element, last: bool) -> bool {
    let visit = |child: &mut Node| -> bool {
        let Node::Element(child) = child else {
            return false;
        };
        if child.name == "w:t" {
            let text = text_of(child);
            let tags: Vec<_> = find_tags(&text)
                .into_iter()
                .filter(|(_, t)| t.as_ref().is_some_and(Tag::is_section))
                .collect();
            let found = if last { tags.last() } else { tags.first() };
            if let Some((range, _)) = found {
                let mut text = text.clone();
                text.replace_range(range.clone(), "");
                set_text(child, text);
                return true;
            }
            false
        } else if child.name == "w:tbl" {
            // As in `section_tags`.
            false
        } else {
            strip_tag(child, last)
        }
    };
    if last {
        e.children.iter_mut().rev().any(visit)
    } else {
        e.children.iter_mut().any(visit)
    }
}

/// What nodes weigh: how many there are, and about how many bytes they
/// take when written.
pub(crate) fn weigh(nodes: &[Node]) -> (usize, usize) {
    let (mut n, mut bytes) = (0usize, 0usize);
    let mut stack: Vec<&Node> = nodes.iter().collect();
    while let Some(node) = stack.pop() {
        n += 1;
        match node {
            Node::Text(text) => bytes += text.len(),
            Node::Element(e) => {
                bytes += 2 * e.name.len() + 5;
                for (key, value) in &e.attrs {
                    bytes += key.len() + value.len() + 4;
                }
                stack.extend(e.children.iter());
            }
        }
    }
    (n, bytes)
}

pub(crate) fn count_nodes(nodes: &[Node]) -> usize {
    weigh(nodes).0
}

fn weigh_items(items: &[Item]) -> (usize, usize) {
    let (mut n, mut bytes) = (0usize, 0usize);
    for item in items {
        match item {
            Item::Node(node) => {
                let (more, wide) = weigh(std::slice::from_ref(node));
                n += more;
                bytes += wide;
            }
            Item::Open(tag) | Item::Close(tag) => {
                n += 1;
                bytes += tag.raw.len();
            }
        }
    }
    (n, bytes)
}

/// One piece of a paragraph: something to keep, or the start or end of a
/// part.
#[derive(Debug, Clone)]
enum Item {
    Node(Node),
    Open(Tag),
    Close(Tag),
}

/// One time a part is written.
enum Round {
    /// As it stands.
    Plain,
    /// For an entry of a list, with its number from 1.
    Entry(Value, usize),
}

pub(crate) struct Filler {
    pub scope: Scope,
    /// Where the change that asks for filling stands in the request.
    path: String,
    pub troubles: Vec<Trouble>,
    /// How many elements may still be written.
    budget: usize,
    /// How many bytes of text may still be written.
    bytes: usize,
    /// In which part of the file the work is, for messages: empty for
    /// the text itself.
    pub place: &'static str,
    deadline: Option<std::time::Instant>,
    ticks: u32,
    stopped: bool,
    /// How many placeholders were filled.
    filled: usize,
    /// The next number for a bookmark or a drawing in a part that is
    /// written a second time.
    next_id: u32,
    /// The files that placeholders in the alternative texts of pictures
    /// named.
    images: Vec<String>,
    /// The notes, comments and charts that hang on the text.
    pub copies: crate::copies::Copies,
    /// What the mail merge fields ask.
    pub merge: crate::merge::Merge,
}

/// The name of a drawing that goes, because the data has no picture for
/// it.
const NONE: &str = "\u{1}none";

/// Whether an element below a drawing says on itself what is seen.
fn about_itself(e: &Element) -> bool {
    e.name.starts_with("v:") || e.name.ends_with(":docPr") || e.name.ends_with(":cNvPr")
}

/// What the placeholders of a part may name: all its text.
fn said(root: &Element) -> String {
    let mut out = String::new();
    for text in root.descendants("w:t") {
        out.push_str(&text.text());
    }
    let about = root.descendants("wp:docPr");
    for e in about {
        out.push_str(e.attr("descr").unwrap_or_default());
    }
    out.push(' ');
    out
}

/// Whether there are placeholders in a part: in its text, or in what is
/// said about its pictures.
pub(crate) fn holds_tags(root: &Element) -> bool {
    let mut stack = vec![root];
    while let Some(e) = stack.pop() {
        if matches!(e.name.as_str(), "w:t" | "w:instrText") && text_of(e).contains("{{")
            || e.attrs
                .iter()
                .any(|(k, v)| matches!(k.as_str(), "descr" | "title" | "alt") && v.contains("{{"))
        {
            return true;
        }
        stack.extend(e.elements());
    }
    false
}

impl Filler {
    pub fn trouble(&mut self, trouble: Trouble) {
        let trouble = trouble.at(&self.path);
        if self.troubles.len() < MAX_TROUBLES && !self.troubles.contains(&trouble) {
            self.troubles.push(trouble);
        }
    }

    /// Looks at the clock now and then; stops everything when the work
    /// takes too long.
    fn tick(&mut self) {
        self.ticks = self.ticks.wrapping_add(1);
        if !self.stopped
            && self.ticks.is_multiple_of(64)
            && self
                .deadline
                .is_some_and(|d| std::time::Instant::now() >= d)
        {
            self.stopped = true;
            self.trouble(Trouble::new("filling the file takes too long"));
        }
    }

    /// Counts what is written; stops everything when it is too much or
    /// takes too long.
    pub fn charge(&mut self, nodes: usize, bytes: usize) -> bool {
        self.tick();
        if self.stopped {
            return false;
        }
        if nodes > self.budget || bytes > self.bytes {
            self.stopped = true;
            self.trouble(Trouble::hint(
                "the filled file would be too large",
                "the data is long, or parts that are repeated stand inside one another: give less data, or repeat less",
            ));
            return false;
        }
        self.budget -= nodes;
        self.bytes -= bytes;
        true
    }

    /// Says what is wrong with one placeholder.
    fn fault(&mut self, tag: &Tag, (message, hint): crate::data::Fault) {
        self.trouble(Trouble {
            path: String::new(),
            message: format!(
                "the file has the placeholder {}{}: {message}",
                tag.shown(),
                self.place
            ),
            hint,
        });
    }

    /// Fills the placeholders in what is said about a drawing. Gives the
    /// name of a file if one of them asks for a picture: empty if the data
    /// has none.
    fn described(&mut self, about: &mut Element) -> Option<String> {
        let mut file = None;
        for (key, value) in &mut about.attrs {
            if !matches!(key.as_str(), "descr" | "title" | "alt") || !value.contains("{{") {
                continue;
            }
            let text = std::mem::take(value);
            let mut done = 0;
            for (range, tag) in find_tags(&text) {
                value.push_str(&text[done..range.start]);
                done = range.end;
                match tag {
                    Some(tag) if tag.kind == Kind::Value => {
                        match crate::imagery::asked(&tag.name) {
                            Some(name) => {
                                let tag = Tag {
                                    name: name.to_owned(),
                                    ..tag.clone()
                                };
                                let found = self.value_text(&tag).trim().to_owned();
                                if file.as_ref().is_some_and(|f| *f != found) {
                                    self.trouble(Trouble::hint(
                                        format!(
                                            "the alternative text of a picture asks for two pictures{}",
                                            self.place
                                        ),
                                        "leave one placeholder for a picture in it, in Word",
                                    ));
                                }
                                file = Some(found);
                            }
                            None => value.push_str(&self.value_text(&tag)),
                        }
                    }
                    Some(tag) if tag.kind == Kind::Braces => value.push_str("{{"),
                    Some(tag) => self.trouble(Trouble::hint(
                        format!(
                            "the alternative text of a picture holds {}{}",
                            tag.shown(),
                            self.place
                        ),
                        "parts that repeat or are left out stand in the text; an alternative text holds values only",
                    )),
                    None => value.push_str(&text[range.clone()]),
                }
            }
            value.push_str(&text[done..]);
            let clean: String = value
                .chars()
                .map(|c| if c.is_control() { ' ' } else { c })
                .filter(|c| xml::is_xml_char(*c))
                .collect();
            *value = clean.trim().to_owned();
        }
        file
    }

    /// Takes what a placeholder names as the file of a picture.
    fn show(&mut self, drawing: &mut Element, file: Option<String>) {
        let Some(file) = file else { return };
        // A shape or a chart has none to exchange.
        let other = drawing.name.ends_with("Pr");
        if file.is_empty() && !other {
            drawing.name = NONE.into();
            return;
        }
        let index = match self.images.iter().position(|f| *f == file) {
            Some(i) => i,
            None => {
                self.images.push(file);
                self.images.len() - 1
            }
        };
        if !crate::imagery::name_file(drawing, index) {
            self.trouble(Trouble::hint(
                format!(
                    "a placeholder for a picture stands in the alternative text of something else{}",
                    self.place
                ),
                "put a picture there in Word, of the size it is to have, and write the placeholder into its alternative text",
            ));
        }
    }

    /// The text a value stands for.
    pub fn value_text(&mut self, tag: &Tag) -> String {
        if tag.is_merged() {
            self.filled += 1;
            let text = self.merged(tag);
            if !self.charge(0, text.len()) {
                return String::new();
            }
            return text.replace("\r\n", "\n").replace('\r', "\n");
        }
        if crate::imagery::asked(&tag.name).is_some() {
            self.trouble(Trouble::hint(
                format!(
                    "the placeholder {} for a picture stands in the text{}",
                    tag.shown(),
                    self.place
                ),
                "put any picture there in Word, of the size it is to have, and write the placeholder into its alternative text",
            ));
            return String::new();
        }
        match self.scope.text(&tag.name) {
            Ok(text) => {
                self.filled += 1;
                if !self.charge(0, text.len()) {
                    return String::new();
                }
                text.replace("\r\n", "\n").replace('\r', "\n")
            }
            Err(fault) => {
                self.fault(tag, fault);
                String::new()
            }
        }
    }

    /// How often a part is written, and with what entry each time.
    fn rounds(&mut self, tag: &Tag) -> Vec<Round> {
        self.filled += 1;
        if tag.is_merged() {
            return match self.merged_test(tag) {
                true => vec![Round::Plain],
                false => Vec::new(),
            };
        }
        if tag.kind == Kind::If {
            return match self.scope.test(&tag.name) {
                Ok(true) => vec![Round::Plain],
                Ok(false) => Vec::new(),
                Err(fault) => {
                    self.fault(tag, fault);
                    Vec::new()
                }
            };
        }
        match self.scope.entries(&tag.name) {
            Ok(entries) => entries
                .into_iter()
                .enumerate()
                .map(|(i, entry)| Round::Entry(entry, i + 1))
                .collect(),
            Err(fault) => {
                self.fault(tag, fault);
                Vec::new()
            }
        }
    }

    /// Runs `body` once for every round of a part.
    fn each_round<T: Clone>(
        &mut self,
        tag: &Tag,
        inner: &[T],
        size: (usize, usize),
        mut body: impl FnMut(&mut Self, Vec<T>) -> Vec<Node>,
    ) -> Vec<Node> {
        let mut out = Vec::new();
        for (round, entry) in self.rounds(tag).into_iter().enumerate() {
            if !self.charge(size.0 + 1, size.1) {
                break;
            }
            let depth = self.scope.depth();
            if let Round::Entry(entry, number) = entry {
                self.scope.name(&tag.entry, entry);
                if let Some(index) = &tag.index {
                    self.scope.name(index, Value::from(number));
                }
            }
            let mut written = body(self, inner.to_vec());
            self.scope.leave(depth);
            self.signs_of_round(&mut written);
            // What must be there only once gets a name of its own in
            // every further copy.
            if round > 0 {
                self.renumber(&mut written);
            }
            out.extend(written);
        }
        out
    }

    /// Gives the bookmarks and drawings of a copy numbers and names of
    /// their own.
    pub fn renumber(&mut self, nodes: &mut [Node]) {
        let mut ids: BTreeMap<String, String> = BTreeMap::new();
        let mut pairs: BTreeMap<String, String> = BTreeMap::new();
        let mut stack: Vec<&mut Node> = nodes.iter_mut().collect();
        // Starts come before their ends; the stack gives the last first.
        stack.reverse();
        while let Some(node) = stack.pop() {
            let Node::Element(e) = node else { continue };
            match e.name.as_str() {
                "w:bookmarkStart" => {
                    self.next_id += 1;
                    let fresh = self.next_id.to_string();
                    for (key, value) in &mut e.attrs {
                        if key == "w:id" {
                            ids.insert(value.clone(), fresh.clone());
                            value.clone_from(&fresh);
                        } else if key == "w:name" {
                            // Word allows forty characters.
                            let base: String = value.chars().take(28).collect();
                            *value = format!("{base}_{fresh}");
                        }
                    }
                }
                "w:bookmarkEnd" => {
                    for (key, value) in &mut e.attrs {
                        if key == "w:id"
                            && let Some(fresh) = ids.get(value.as_str())
                        {
                            value.clone_from(fresh);
                        }
                    }
                }
                "wp:docPr" => {
                    self.next_id += 1;
                    let fresh = self.next_id.to_string();
                    for (key, value) in &mut e.attrs {
                        if key == "id" {
                            value.clone_from(&fresh);
                        }
                    }
                }
                // Marks that come in pairs: the end has the number of
                // its start.
                "w:permStart"
                | "w:moveFromRangeStart"
                | "w:moveToRangeStart"
                | "w:customXmlInsRangeStart"
                | "w:customXmlDelRangeStart"
                | "w:customXmlMoveFromRangeStart"
                | "w:customXmlMoveToRangeStart" => {
                    self.next_id += 1;
                    let fresh = self.next_id.to_string();
                    for (key, value) in &mut e.attrs {
                        if key == "w:id" {
                            pairs.insert(value.clone(), fresh.clone());
                            value.clone_from(&fresh);
                        } else if key == "w:name" {
                            let base: String = value.chars().take(28).collect();
                            *value = format!("{base}_{fresh}");
                        }
                    }
                }
                "w:permEnd"
                | "w:moveFromRangeEnd"
                | "w:moveToRangeEnd"
                | "w:customXmlInsRangeEnd"
                | "w:customXmlDelRangeEnd"
                | "w:customXmlMoveFromRangeEnd"
                | "w:customXmlMoveToRangeEnd" => {
                    for (key, value) in &mut e.attrs {
                        if key == "w:id"
                            && let Some(fresh) = pairs.get(value.as_str())
                        {
                            value.clone_from(fresh);
                        }
                    }
                }
                // A tracked change has a number of its own.
                "w:ins" | "w:del" | "w:moveFrom" | "w:moveTo" | "w:rPrChange" | "w:pPrChange"
                | "w:tblPrChange" | "w:trPrChange" | "w:tcPrChange" | "w:sectPrChange"
                | "w:tblGridChange" | "w:numberingChange" | "w:cellIns" | "w:cellDel"
                | "w:cellMerge" => {
                    self.next_id += 1;
                    let fresh = self.next_id.to_string();
                    for (key, value) in &mut e.attrs {
                        if key == "w:id" {
                            value.clone_from(&fresh);
                        }
                    }
                }
                // So has a content control.
                "w:sdtPr" => {
                    self.next_id += 1;
                    let fresh = self.next_id.to_string();
                    for child in &mut e.children {
                        if let Node::Element(id) = child
                            && id.name == "w:id"
                        {
                            for (key, value) in &mut id.attrs {
                                if key == "w:val" {
                                    value.clone_from(&fresh);
                                }
                            }
                        }
                    }
                }
                _ => {}
            }
            e.attrs
                .retain(|(key, _)| key != "w14:paraId" && key != "w14:textId");
            let mut children: Vec<&mut Node> = e.children.iter_mut().collect();
            children.reverse();
            stack.extend(children);
        }
    }

    // -- Blocks -------------------------------------------------------------

    /// Fills what stands in a body, a cell, a header, a footer, a note or
    /// a text box.
    pub fn blocks(&mut self, children: Vec<Node>) -> Vec<Node> {
        // The paragraphs that are the start or the end of a part, and
        // which end belongs to which start.
        let sole: Vec<Option<Tag>> = children
            .iter()
            .map(|n| match n {
                Node::Element(e) if e.name == "w:p" => sole_tag(e),
                _ => None,
            })
            .collect();
        let ends = pair_up(
            sole.iter()
                .map(|t| t.as_ref().map(|t| t.kind != Kind::Close)),
        );
        // The last paragraph stays: a table cell ends with one.
        let last_block = children.iter().rposition(
            |n| matches!(n, Node::Element(e) if matches!(e.name.as_str(), "w:p" | "w:tbl")),
        );
        let mut out = Vec::with_capacity(children.len());
        let mut i = 0;
        while i < children.len() {
            self.tick();
            if self.stopped {
                out.extend(children[i..].iter().cloned());
                break;
            }
            let Node::Element(e) = &children[i] else {
                out.push(children[i].clone());
                i += 1;
                continue;
            };
            match e.name.as_str() {
                "w:p" => match &sole[i] {
                    Some(tag) if tag.kind == Kind::Close => {
                        self.trouble(Trouble::hint(
                            format!("{} ends a part that was not started", tag.shown()),
                            format!("put {{{{#{} …}}}} in front of the part", tag.name),
                        ));
                        i += 1;
                    }
                    Some(tag) => match ends[i].and_then(|j| Some((j, sole[j].as_ref()?))) {
                        Some((j, close)) if close.name == tag.word() => {
                            let inner = &children[i + 1..j];
                            let size = weigh(inner);
                            out.extend(self.each_round(tag, inner, size, Self::blocks));
                            i = j + 1;
                        }
                        Some((j, close)) => {
                            self.mismatch(tag, close);
                            i = j + 1;
                        }
                        None => {
                            self.unclosed(tag);
                            i += 1;
                        }
                    },
                    None => {
                        // A paragraph that holds nothing but parts, all
                        // of which were left out, goes with them.
                        let only_parts =
                            Some(i) != last_block && only_parts(e, !self.merge.keeps_blank_lines);
                        let filled = self.paragraph(e.clone());
                        if !(only_parts && is_bare(&filled)) {
                            out.push(Node::Element(filled));
                        }
                        i += 1;
                    }
                },
                "w:tbl" => {
                    let table = self.table(e.clone());
                    // A table whose rows were all left out goes with
                    // them: Word does not open a table without rows.
                    if has_rows(&table) || !has_rows(e) {
                        out.push(Node::Element(table));
                    }
                    i += 1;
                }
                _ => {
                    let filled = self.other(e.clone());
                    // So does a control with nothing left in it.
                    if !(crate::places::wrapper(&e.name)
                        && holds_blocks(e)
                        && !holds_blocks(&filled))
                    {
                        out.push(Node::Element(filled));
                    }
                    i += 1;
                }
            }
        }
        out
    }

    fn unclosed(&mut self, tag: &Tag) {
        self.trouble(Trouble::hint(
            format!(
                "{} starts a part that does not end{}",
                tag.shown(),
                self.place
            ),
            format!(
                "put {{{{/{}}}}} behind the part: in the same paragraph, in the same table, or, if the start is a paragraph of its own, in a paragraph of its own; a link, a tracked change or a content control must hold both the start and the end, or neither",
                tag.word()
            ),
        ));
    }

    fn mismatch(&mut self, open: &Tag, close: &Tag) {
        self.trouble(Trouble::hint(
            format!(
                "{} is ended by {}{}",
                open.shown(),
                close.shown(),
                self.place
            ),
            "parts end in the order they start, the inner one first",
        ));
    }

    /// Anything else that can hold paragraphs: a content control, a
    /// tracked change, a text box.
    fn other(&mut self, mut e: Element) -> Element {
        let holds_blocks = matches!(
            e.name.as_str(),
            "w:sdtContent"
                | "w:customXml"
                | "w:smartTag"
                | "w:ins"
                | "w:del"
                | "w:moveFrom"
                | "w:moveTo"
                | "w:tc"
                | "w:txbxContent"
        );
        let asked = e.name == "w:sdt" && asks(&e);
        let children = std::mem::take(&mut e.children);
        e.children = if holds_blocks {
            let mut filled = self.blocks(children);
            if matches!(e.name.as_str(), "w:tc" | "w:txbxContent") {
                end_with_paragraph(&mut filled);
            }
            filled
        } else if matches!(e.name.as_str(), "w:sdt") {
            children
                .into_iter()
                .map(|n| match n {
                    Node::Element(c) => Node::Element(self.other(c)),
                    text => text,
                })
                .collect()
        } else {
            children
        };
        if asked {
            answered(&mut e);
        }
        e
    }

    fn table(&mut self, mut table: Element) -> Element {
        let children = std::mem::take(&mut table.children);
        table.children = self.rows(children);
        table
    }

    /// Fills the rows in a control.
    fn rows_within(&mut self, mut e: Element) -> Element {
        let children = std::mem::take(&mut e.children);
        if e.name == "w:sdt" {
            e.children = children
                .into_iter()
                .map(|n| match n {
                    Node::Element(c) if c.name == "w:sdtContent" => {
                        Node::Element(self.rows_within(c))
                    }
                    other => other,
                })
                .collect();
        } else {
            e.children = self.rows(children);
        }
        e
    }

    /// Fills rows that stand behind one another, and repeats those that
    /// a part holds.
    fn rows(&mut self, children: Vec<Node>) -> Vec<Node> {
        // The starts and ends of parts of all rows: the row each stands
        // in, and whether it is the last one there.
        let mut tags: Vec<(usize, Tag, bool)> = Vec::new();
        let mut first_of: Vec<Option<usize>> = vec![None; children.len()];
        for (i, node) in children.iter().enumerate() {
            let Node::Element(row) = node else { continue };
            if row.name != "w:tr" {
                continue;
            }
            let mut found = Vec::new();
            section_tags(row, &mut 0, &mut found);
            if !found.is_empty() {
                first_of[i] = Some(tags.len());
            }
            let count = found.len();
            for (k, (_, tag)) in found.into_iter().enumerate() {
                tags.push((i, tag, k + 1 == count));
            }
        }
        let ends = pair_up(tags.iter().map(|(_, t, _)| Some(t.kind != Kind::Close)));
        let mut out = Vec::with_capacity(children.len());
        let mut i = 0;
        while i < children.len() {
            self.tick();
            if self.stopped {
                out.extend(children[i..].iter().cloned());
                break;
            }
            let row = match &children[i] {
                Node::Element(e) if e.name == "w:tr" => e,
                // Rows may stand in a control, such as those a reader can
                // repeat. One whose rows were all left out goes with them.
                Node::Element(e) if has_rows(e) => {
                    let filled = self.rows_within(e.clone());
                    if has_rows(&filled) {
                        out.push(Node::Element(filled));
                    }
                    i += 1;
                    continue;
                }
                Node::Element(e) => {
                    out.push(Node::Element(self.other(e.clone())));
                    i += 1;
                    continue;
                }
                text => {
                    out.push(text.clone());
                    i += 1;
                    continue;
                }
            };
            let Some(tag) = row_start(row) else {
                out.push(Node::Element(self.row(row.clone())));
                i += 1;
                continue;
            };
            // The end of the part: the last start or end in its row.
            let end = first_of[i]
                .and_then(|k| ends[k])
                .map(|k| (tags[k].0, tags[k].1.clone(), tags[k].2));
            match end {
                Some((j, close, true)) if close.name == tag.word() => {
                    let mut rows: Vec<Node> = children[i..=j].to_vec();
                    let mut stripped = false;
                    if let Some(Node::Element(first)) = rows.first_mut() {
                        stripped = strip_tag(first, false);
                    }
                    if let Some(Node::Element(last)) = rows.last_mut() {
                        stripped &= strip_tag(last, true);
                    }
                    if !stripped {
                        self.unclosed(&tag);
                        i += 1;
                        continue;
                    }
                    // Rows that held the start or the end and nothing else go
                    // with them.
                    let blank =
                        |n: Option<&Node>| matches!(n, Some(Node::Element(e)) if is_blank(e));
                    if rows.len() > 1 && blank(rows.last()) {
                        rows.pop();
                    }
                    if rows.len() > 1 && blank(rows.first()) {
                        rows.remove(0);
                    }
                    let size = weigh(&rows);
                    // The rows of a part may hold parts of rows again.
                    out.extend(self.each_round(&tag, &rows, size, Self::rows));
                    i = j + 1;
                }
                Some((j, close, true)) => {
                    self.mismatch(&tag, &close);
                    i = j + 1;
                }
                Some((_, close, false)) => {
                    self.trouble(Trouble::hint(
                        format!(
                            "{} and {} stand in different cells, with more parts behind the end in its row",
                            tag.shown(),
                            close.shown()
                        ),
                        "a part that repeats rows starts with the first placeholder of its first row and ends with the last one of its last row",
                    ));
                    i += 1;
                }
                None => {
                    self.unclosed(&tag);
                    i += 1;
                }
            }
        }
        out
    }

    fn row(&mut self, mut row: Element) -> Element {
        let children = std::mem::take(&mut row.children);
        row.children = children
            .into_iter()
            .map(|n| match n {
                Node::Element(c) => Node::Element(self.other(c)),
                text => text,
            })
            .collect();
        row
    }

    // -- Text ---------------------------------------------------------------

    fn paragraph(&mut self, mut p: Element) -> Element {
        if !self.charge(1, 0) {
            return p;
        }
        let children = std::mem::take(&mut p.children);
        p.children = self.inline(children);
        p
    }

    /// Fills the runs of a paragraph, a link or anything else that holds
    /// runs.
    fn inline(&mut self, children: Vec<Node>) -> Vec<Node> {
        let mut items = Vec::with_capacity(children.len());
        for child in children {
            match child {
                Node::Element(run) if run.name == "w:r" => split_run(run, &mut items),
                other => items.push(Item::Node(other)),
            }
        }
        self.items(items)
    }

    fn items(&mut self, items: Vec<Item>) -> Vec<Node> {
        let ends = pair_up(items.iter().map(|item| match item {
            Item::Open(_) => Some(true),
            Item::Close(_) => Some(false),
            Item::Node(_) => None,
        }));
        let mut out = Vec::with_capacity(items.len());
        let mut i = 0;
        while i < items.len() {
            self.tick();
            if self.stopped {
                break;
            }
            match &items[i] {
                Item::Node(node) => {
                    out.push(self.inline_node(node.clone()));
                    i += 1;
                }
                Item::Close(tag) => {
                    self.trouble(Trouble::hint(
                        format!("{} ends a part that was not started", tag.shown()),
                        format!(
                            "put {{{{#{} …}}}} in front of the part: in the same paragraph, in the same table, or each of the two in a paragraph of its own",
                            tag.name
                        ),
                    ));
                    i += 1;
                }
                Item::Open(tag) => {
                    let end = ends[i].and_then(|j| match &items[j] {
                        Item::Close(close) => Some((j, close)),
                        _ => None,
                    });
                    match end {
                        Some((j, close)) if close.name == tag.word() => {
                            let inner = &items[i + 1..j];
                            let size = weigh_items(inner);
                            let tag = tag.clone();
                            out.extend(self.each_round(&tag, inner, size, Self::items));
                            i = j + 1;
                        }
                        Some((j, close)) => {
                            let (tag, close) = (tag.clone(), close.clone());
                            self.mismatch(&tag, &close);
                            i = j + 1;
                        }
                        None => {
                            let tag = tag.clone();
                            self.unclosed(&tag);
                            i += 1;
                        }
                    }
                }
            }
        }
        out
    }

    fn inline_node(&mut self, node: Node) -> Node {
        let Node::Element(mut e) = node else {
            return node;
        };
        match e.name.as_str() {
            "w:r" => Node::Element(self.run(e)),
            // What somebody took out stays as it was.
            "w:del" | "w:moveFrom" => Node::Element(e),
            "w:hyperlink" | "w:ins" | "w:smartTag" | "w:fldSimple" | "w:sdtContent"
            | "w:customXml" | "w:dir" | "w:bdo" | "w:moveTo" => {
                let children = std::mem::take(&mut e.children);
                e.children = self.inline(children);
                Node::Element(e)
            }
            "w:sdt" => {
                let asked = asks(&e);
                let children = std::mem::take(&mut e.children);
                e.children = children.into_iter().map(|n| self.inline_node(n)).collect();
                if asked {
                    answered(&mut e);
                }
                Node::Element(e)
            }
            _ => Node::Element(e),
        }
    }

    /// Puts values into the text of a run, and fills text boxes that
    /// hang on it.
    fn run(&mut self, mut run: Element) -> Element {
        let children = std::mem::take(&mut run.children);
        let mut out = Vec::with_capacity(children.len());
        for child in children {
            match child {
                Node::Element(t) if t.name == "w:t" => {
                    let text = text_of(&t);
                    if !text.contains("{{") {
                        out.push(Node::Element(t));
                        continue;
                    }
                    let mut filled = String::with_capacity(text.len());
                    let mut done = 0;
                    for (range, tag) in find_tags(&text) {
                        filled.push_str(&text[done..range.start]);
                        match tag {
                            Some(tag) if tag.kind == Kind::Value => {
                                filled.push_str(&self.value_text(&tag));
                            }
                            Some(tag) if tag.kind == Kind::Braces => filled.push_str("{{"),
                            // Starts and ends of parts were taken out
                            // before; what is left has no place here.
                            Some(tag) => {
                                self.unclosed(&tag);
                            }
                            None => {
                                self.trouble(Trouble::hint(
                                    format!(
                                        "the file has braces that are no placeholder{}: {}",
                                        self.place,
                                        // With what follows, so that
                                        // the place can be found.
                                        text[range.start..]
                                            .chars()
                                            .take(30)
                                            .collect::<String>()
                                    ),
                                    "a placeholder is a value between two pairs of braces, such as {{ name }}; parts are {{#each list}} … {{/each}} and {{#if test}} … {{/if}}; write \\{{ for two braces that are meant as text",
                                ));
                                filled.push_str(&text[range.clone()]);
                            }
                        }
                        done = range.end;
                    }
                    filled.push_str(&text[done..]);
                    // Line breaks and tabs are elements of their own.
                    let mut piece = String::new();
                    let flush = |piece: &mut String, out: &mut Vec<Node>| {
                        if !piece.is_empty() {
                            out.push(new_text(piece));
                            piece.clear();
                        }
                    };
                    for c in filled.chars() {
                        match c {
                            '\n' => {
                                flush(&mut piece, &mut out);
                                out.push(empty("w:br"));
                            }
                            '\t' => {
                                flush(&mut piece, &mut out);
                                out.push(empty("w:tab"));
                            }
                            c if xml::is_xml_char(c) => piece.push(c),
                            _ => {}
                        }
                    }
                    flush(&mut piece, &mut out);
                }
                // A value in the code of a field. Only mail merge fields
                // are written there.
                Node::Element(mut code)
                    if code.name == "w:instrText" && text_of(&code).contains("{{") =>
                {
                    let text = text_of(&code);
                    let (mut filled, mut done) = (String::new(), 0);
                    for (range, tag) in find_tags(&text) {
                        if let Some(tag) = tag.filter(Tag::is_merged) {
                            filled.push_str(&text[done..range.start]);
                            filled.push_str(&self.value_text(&tag));
                            done = range.end;
                        }
                    }
                    filled.push_str(&text[done..]);
                    code.children = vec![Node::Text(filled)];
                    out.push(Node::Element(code));
                }
                Node::Element(mut sign)
                    if matches!(
                        sign.name.as_str(),
                        "w:footnoteReference" | "w:endnoteReference" | "w:commentReference"
                    ) =>
                {
                    self.sign(&mut sign, true);
                    out.push(Node::Element(sign));
                }
                Node::Element(other) => {
                    let filled = self.boxes(other);
                    if filled.name != NONE {
                        out.push(Node::Element(filled));
                    }
                }
                text => out.push(text),
            }
        }
        run.children = out;
        run
    }

    /// Fills the text boxes below an element of a run.
    fn boxes(&mut self, mut e: Element) -> Element {
        if matches!(
            e.name.as_str(),
            "w:rPr" | "w:t" | "w:instrText" | "w:delText"
        ) {
            return e;
        }
        self.chart(&mut e);
        // What is said about a drawing stands in a child of it, or on it.
        let way: &[&str] = match e.name.as_str() {
            "wp:inline" | "wp:anchor" => &["wp:docPr"],
            "pic:pic" => &["pic:nvPicPr", "pic:cNvPr"],
            _ => &[],
        };
        let about = way
            .iter()
            .try_fold(&mut e, |e, name| crate::places::child_mut(e, name));
        let file = match about {
            Some(about) => self.described(about),
            None => None,
        };
        let file = if about_itself(&e) {
            self.described(&mut e)
        } else {
            file
        };
        self.show(&mut e, file);
        if e.name == NONE {
            return e;
        }
        let children = std::mem::take(&mut e.children);
        e.children = if e.name == "w:txbxContent" {
            self.blocks(children)
        } else {
            children
                .into_iter()
                .map(|n| match n {
                    // Filled already.
                    Node::Element(c) if way.first() == Some(&c.name.as_str()) => Node::Element(c),
                    Node::Element(c) => Node::Element(self.boxes(c)),
                    text => text,
                })
                .collect()
        };
        let goes = |n: &Node| matches!(n, Node::Element(c) if c.name == NONE);
        if e.children.iter().any(goes) {
            if matches!(
                e.name.as_str(),
                "w:drawing"
                    | "w:pict"
                    | "mc:AlternateContent"
                    | "mc:Choice"
                    | "wp:inline"
                    | "wp:anchor"
                    | "a:graphic"
                    | "a:graphicData"
            ) {
                e.name = NONE.into();
            }
            e.children.retain(|n| !goes(n));
            // A group goes with the last thing in it.
            if matches!(
                e.name.as_str(),
                "wpc:wpc" | "wpg:wgp" | "wpg:grpSp" | "v:group"
            ) && !e.elements().any(|c| {
                matches!(
                    c.name.as_str(),
                    "pic:pic"
                        | "wps:wsp"
                        | "wpg:grpSp"
                        | "wpg:wgp"
                        | "wpg:graphicFrame"
                        | "wpc:graphicFrame"
                        | "wp14:contentPart"
                ) || c.name.starts_with("v:")
            }) {
                e.name = NONE.into();
            }
        }
        e
    }
}

/// The part a row starts, if its first start or end of a part is a start
/// that does not end in its own paragraph or, as a paragraph of its own,
/// in its own cell.
fn row_start(row: &Element) -> Option<Tag> {
    let mut tags = Vec::new();
    section_tags(row, &mut 0, &mut tags);
    let (paragraph, first) = tags.first()?;
    if first.kind == Kind::Close {
        return None;
    }
    // Ended in its own paragraph?
    let mut depth = 0usize;
    for (at, tag) in tags.iter().skip(1) {
        if at != paragraph {
            break;
        }
        if tag.kind == Kind::Close {
            if depth == 0 {
                return None;
            }
            depth -= 1;
        } else {
            depth += 1;
        }
    }
    // A paragraph of its own, ended by one in the same cell?
    for cell in row.elements().filter(|e| e.name == "w:tc") {
        let mut depth = 0usize;
        let mut started = false;
        for p in cell.elements().filter(|e| e.name == "w:p") {
            match sole_tag(p) {
                Some(t) if t.kind == Kind::Close => {
                    if started && depth == 0 {
                        return None;
                    }
                    depth = depth.saturating_sub(1);
                }
                Some(t) => {
                    if started {
                        depth += 1;
                    } else if t == *first {
                        started = true;
                    }
                }
                None => {}
            }
        }
        // Only the cell with the first tag of the row counts.
        let mut inside = Vec::new();
        section_tags(cell, &mut 0, &mut inside);
        if !inside.is_empty() {
            break;
        }
    }
    Some(first.clone())
}

/// Whether a row of a table holds nothing at all, and is joined with none.
fn is_blank(row: &Element) -> bool {
    let mut stack = vec![row];
    while let Some(e) = stack.pop() {
        match e.name.as_str() {
            "w:trPr" | "w:pPr" | "w:rPr" | "w:tblPrEx" | "w:proofErr" => {}
            "w:tcPr" if e.child("w:vMerge").is_none() => {}
            "w:t" if text_of(e).trim().is_empty() => {}
            "w:tr" | "w:tc" | "w:p" | "w:r" => stack.extend(e.elements()),
            _ => return false,
        }
    }
    row.name == "w:tr"
}

/// Cuts a run at the starts and ends of parts, so that each stands
/// between runs.
fn split_run(run: Element, items: &mut Vec<Item>) {
    let has_section = run.elements().any(|t| {
        t.name == "w:t"
            && find_tags(&text_of(t))
                .iter()
                .any(|(_, tag)| tag.as_ref().is_some_and(Tag::is_section))
    });
    if !has_section {
        items.push(Item::Node(Node::Element(run)));
        return;
    }
    let props: Option<Node> = run
        .elements()
        .find(|e| e.name == "w:rPr")
        .map(|e| Node::Element(e.clone()));
    let piece = |children: &mut Vec<Node>, items: &mut Vec<Item>| {
        let content = children
            .iter()
            .any(|n| !matches!(n, Node::Element(e) if e.name == "w:rPr"));
        if content {
            items.push(Item::Node(Node::Element(Element {
                name: run.name.clone(),
                attrs: run.attrs.clone(),
                children: std::mem::take(children),
            })));
        }
        children.clear();
        children.extend(props.clone());
    };
    let mut current: Vec<Node> = Vec::new();
    for child in &run.children {
        match child {
            Node::Element(t) if t.name == "w:t" => {
                let text = text_of(t);
                let mut done = 0;
                for (range, tag) in find_tags(&text) {
                    let Some(tag) = tag.filter(Tag::is_section) else {
                        continue;
                    };
                    if range.start > done {
                        current.push(new_text(&text[done..range.start]));
                    }
                    piece(&mut current, items);
                    items.push(if tag.kind == Kind::Close {
                        Item::Close(tag)
                    } else {
                        Item::Open(tag)
                    });
                    done = range.end;
                }
                if done == 0 {
                    current.push(child.clone());
                } else if done < text.len() {
                    current.push(new_text(&text[done..]));
                }
            }
            Node::Element(e) if e.name == "w:rPr" => {
                if current.is_empty() {
                    current.push(child.clone());
                }
            }
            other => current.push(other.clone()),
        }
    }
    piece(&mut current, items);
}

/// Whether all the text of a paragraph stands inside parts: between
/// `{{#x}}` or `{{^x}}` and its end. A line with nothing but mail merge
/// fields goes as well if they are empty, unless the file says otherwise.
fn only_parts(p: &Element, merged: bool) -> bool {
    let mut found = Vec::new();
    texts(p, &mut found);
    let text = found.concat();
    let (mut depth, mut at, mut parts) = (0usize, 0usize, 0usize);
    for (range, tag) in find_tags(&text) {
        let Some(tag) = tag else { return false };
        if depth == 0 && !text[at..range.start].trim().is_empty() {
            return false;
        }
        match tag.kind {
            Kind::Close => {
                let Some(less) = depth.checked_sub(1) else {
                    return false;
                };
                depth = less;
            }
            _ if tag.is_section() => {
                depth += 1;
                parts += 1;
            }
            _ if merged && tag.is_merged() => parts += 1,
            // A value outside every part.
            _ if depth == 0 => return false,
            _ => {}
        }
        at = range.end;
    }
    depth == 0 && parts > 0 && text[at..].trim().is_empty()
}

/// Whether a control shows its prompt, with a placeholder in it.
fn asks(sdt: &Element) -> bool {
    sdt.child("w:sdtPr")
        .is_some_and(|pr| pr.child("w:showingPlcHdr").is_some())
        && sdt
            .descendants("w:t")
            .iter()
            .any(|t| text_of(t).contains("{{"))
}

/// Whether an element has paragraphs or tables in it, also within controls.
fn holds_blocks(e: &Element) -> bool {
    e.elements().any(|c| {
        matches!(c.name.as_str(), "w:p" | "w:tbl")
            || crate::places::wrapper(&c.name) && holds_blocks(c)
    })
}

/// What the data put into a control is its text and not its prompt any
/// more, and looks so.
fn answered(sdt: &mut Element) {
    let mut own = None;
    for pr in sdt.children.iter_mut().filter_map(crate::places::el_mut) {
        if pr.name == "w:sdtPr" {
            own = pr.child("w:rPr").cloned();
            pr.children
                .retain(|n| !matches!(n, Node::Element(c) if c.name == "w:showingPlcHdr"));
        }
    }
    crate::template::each_mut(sdt, &mut |run| {
        if run.name == "w:r" {
            run.children
                .retain(|n| !matches!(n, Node::Element(c) if c.name == "w:rPr"));
            if let Some(own) = &own {
                run.children.insert(0, Node::Element(own.clone()));
            }
        }
    });
}

/// What the content controls around a text leave of it to a change.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Hold {
    Free,
    /// The text is fixed, but not the controls in it.
    Fixed,
    Locked,
}

impl Hold {
    /// The same inside of an element.
    fn within(self, e: &Element) -> Self {
        let Some(pr) = e.child("w:sdtPr").filter(|_| e.name == "w:sdt") else {
            return self;
        };
        let locked = crate::places::is_locked(pr);
        match self {
            Self::Locked => self,
            _ if locked && pr.child("w:group").is_some() => Self::Fixed,
            _ if locked => Self::Locked,
            _ => Self::Free,
        }
    }
}

/// Whether a paragraph holds no text and nothing else to keep: no
/// picture, no break, no bookmark, no end of a section.
fn is_bare(p: &Element) -> bool {
    p.elements().all(|child| match child.name.as_str() {
        "w:pPr" => child.child("w:sectPr").is_none(),
        "w:proofErr" => true,
        "w:r" => child.elements().all(|c| match c.name.as_str() {
            "w:rPr" => true,
            "w:t" => text_of(c).trim().is_empty(),
            _ => false,
        }),
        _ => false,
    })
}

/// Fills the placeholders of one part with text.
pub(crate) fn fill_story(filler: &mut Filler, root: &mut Element) {
    let children = std::mem::take(&mut root.children);
    root.children = match root.name.as_str() {
        "w:document" => children
            .into_iter()
            .map(|n| match n {
                Node::Element(mut body) if body.name == "w:body" => {
                    let inner = std::mem::take(&mut body.children);
                    if filler.merge.has_records() {
                        body.children = filler.letters(inner);
                        return Node::Element(body);
                    }
                    body.children = filler.blocks(inner);
                    // The last section stands behind the text.
                    let section = body
                        .children
                        .iter()
                        .rposition(|n| matches!(n, Node::Element(e) if e.name == "w:sectPr"));
                    let rest = section.map(|at| body.children.split_off(at));
                    end_with_paragraph(&mut body.children);
                    body.children.extend(rest.unwrap_or_default());
                    Node::Element(body)
                }
                other => other,
            })
            .collect(),
        "w:hdr" | "w:ftr" => {
            let mut filled = filler.blocks(children);
            end_with_paragraph(&mut filled);
            filled
        }
        // Notes: each is a body of its own.
        _ => children
            .into_iter()
            .map(|n| match n {
                Node::Element(mut note)
                    if matches!(note.name.as_str(), "w:footnote" | "w:endnote" | "w:comment")
                        && !crate::copies::is_done(&note) =>
                {
                    let inner = std::mem::take(&mut note.children);
                    note.children = filler.blocks(inner);
                    end_with_paragraph(&mut note.children);
                    Node::Element(note)
                }
                other => other,
            })
            .collect(),
    };
}

/// One piece of the text of a paragraph, or something between two
/// pieces that a text cannot run across: a line break, a tab, a picture,
/// the marks of a field.
enum Piece {
    Text(String),
    Gap,
}

/// The pieces of a paragraph in order, without those of paragraphs
/// inside it (in a text box).
fn pieces(e: &Element, hold: Hold, out: &mut Vec<Piece>) {
    for child in e.elements() {
        let hold = hold.within(child);
        match child.name.as_str() {
            "w:p" | "w:rPr" | "w:pPr" => {}
            "w:t" if hold != Hold::Free => out.push(Piece::Gap),
            "w:t" => out.push(Piece::Text(text_of(child))),
            // Text that was deleted, and the code of a field, are not
            // text of the document.
            "w:del" | "w:moveFrom" => out.push(Piece::Gap),
            "w:r" | "w:hyperlink" | "w:ins" | "w:moveTo" | "w:smartTag" | "w:sdt"
            | "w:sdtContent" | "w:customXml" | "w:dir" | "w:bdo" => pieces(child, hold, out),
            "w:fldSimple" => {
                out.push(Piece::Gap);
                pieces(child, hold, out);
                out.push(Piece::Gap);
            }
            // Marks that say nothing: where a bookmark, a comment or a
            // spelling mistake starts and ends.
            "w:proofErr"
            | "w:bookmarkStart"
            | "w:bookmarkEnd"
            | "w:commentRangeStart"
            | "w:commentRangeEnd"
            | "w:lastRenderedPageBreak"
            | "w:noBreakHyphen"
            | "w:softHyphen" => {}
            _ => out.push(Piece::Gap),
        }
    }
}

/// Sets the texts of a paragraph, in the order [`pieces`] gives them.
fn set_pieces(e: &mut Element, hold: Hold, new: &mut std::vec::IntoIter<Option<String>>) {
    for child in &mut e.children {
        let Node::Element(child) = child else {
            continue;
        };
        let hold = hold.within(child);
        match child.name.as_str() {
            "w:t" if hold != Hold::Free => {}
            "w:t" => {
                if let Some(Some(text)) = new.next() {
                    set_text(child, text);
                }
            }
            "w:r" | "w:hyperlink" | "w:ins" | "w:moveTo" | "w:smartTag" | "w:sdt"
            | "w:sdtContent" | "w:customXml" | "w:dir" | "w:bdo" | "w:fldSimple" => {
                set_pieces(child, hold, new);
            }
            _ => {}
        }
    }
}

/// One change that exchanges texts.
struct Exchange<'j> {
    /// Old and new, the longest old text first.
    pairs: Vec<(&'j str, &'j str)>,
    /// Which were found.
    found: Vec<bool>,
    path: &'j str,
}

/// Exchanges texts, old for new, paragraph by paragraph.
struct Replacer<'j> {
    exchanges: Vec<Exchange<'j>>,
    /// Which of them is at work.
    current: usize,
    /// How many places may still be changed.
    places: usize,
    /// How many bytes of new text may still be written.
    bytes: usize,
    deadline: Option<std::time::Instant>,
    stopped: Option<&'static str>,
}

impl<'j> Replacer<'j> {
    fn new(job: &'j Job, bounds: &EditLimits) -> Self {
        Self {
            exchanges: job
                .steps
                .iter()
                .filter_map(|(step, path)| match step {
                    Step::Replace(pairs) => Some((pairs, path)),
                    _ => None,
                })
                .map(|(pairs, path)| {
                    let mut pairs: Vec<(&str, &str)> = pairs
                        .iter()
                        .filter(|(old, _)| !old.is_empty())
                        .map(|(old, new)| (old.as_str(), new.as_str()))
                        .collect();
                    pairs.sort_by(|a, b| b.0.len().cmp(&a.0.len()).then(a.0.cmp(b.0)));
                    Exchange {
                        found: vec![false; pairs.len()],
                        pairs,
                        path,
                    }
                })
                .collect(),
            current: 0,
            places: bounds.max_replacements,
            bytes: bounds.max_bytes.min(64 << 20),
            deadline: bounds.deadline,
            stopped: None,
        }
    }

    /// Exchanges the texts of one part. Says whether anything changed.
    fn story(&mut self, root: &mut Element) -> bool {
        if self.current >= self.exchanges.len() {
            return false;
        }
        let mut changed = false;
        let mut stack = vec![(root, Hold::Free)];
        let mut seen = 0u32;
        while let Some((e, hold)) = stack.pop() {
            let hold = hold.within(e);
            if self.stopped.is_some() {
                break;
            }
            if e.name == "w:p" {
                seen = seen.wrapping_add(1);
                if seen.is_multiple_of(256)
                    && self
                        .deadline
                        .is_some_and(|d| std::time::Instant::now() >= d)
                {
                    self.stopped = Some("exchanging the texts takes too long");
                    break;
                }
                changed |= self.paragraph(e, hold);
            }
            for child in &mut e.children {
                if let Node::Element(child) = child {
                    stack.push((child, hold));
                }
            }
        }
        changed
    }

    fn paragraph(&mut self, p: &mut Element, hold: Hold) -> bool {
        let mut found = Vec::new();
        pieces(p, hold, &mut found);
        if !found.iter().any(|piece| matches!(piece, Piece::Text(_))) {
            return false;
        }
        // The text between two gaps is searched as one.
        let mut texts: Vec<String> = Vec::new();
        let mut runs: Vec<std::ops::Range<usize>> = Vec::new();
        let mut from = 0;
        for piece in found {
            match piece {
                Piece::Text(text) => texts.push(text),
                Piece::Gap => {
                    if from < texts.len() {
                        runs.push(from..texts.len());
                    }
                    from = texts.len();
                }
            }
        }
        if from < texts.len() {
            runs.push(from..texts.len());
        }
        let before = texts.clone();
        for exchange in self.exchanges.iter_mut().skip(self.current).take(1) {
            for run in &runs {
                let joined: String = texts[run.clone()].concat();
                // Most paragraphs hold none of the texts.
                if !exchange.pairs.iter().any(|(old, _)| joined.contains(old)) {
                    continue;
                }
                // Where each piece starts in the joined text.
                let mut starts = Vec::with_capacity(run.len());
                let mut at = 0;
                for text in &texts[run.clone()] {
                    starts.push(at);
                    at += text.len();
                }
                let mut new: Vec<String> = vec![String::new(); run.len()];
                let mut piece = 0;
                let mut at = 0;
                while at < joined.len() {
                    while piece + 1 < starts.len() && starts[piece + 1] <= at {
                        piece += 1;
                    }
                    let rest = &joined[at..];
                    let hit = exchange
                        .pairs
                        .iter()
                        .position(|(old, _)| rest.starts_with(old));
                    if let Some(hit) = hit {
                        let (old, with) = exchange.pairs[hit];
                        if self.places == 0 || with.len() > self.bytes {
                            self.stopped = Some("the texts would be exchanged at too many places");
                            return false;
                        }
                        self.places -= 1;
                        self.bytes -= with.len();
                        exchange.found[hit] = true;
                        // The new text stands where the old one started.
                        new[piece].push_str(with);
                        at += old.len();
                    } else {
                        let len = rest.chars().next().map_or(1, char::len_utf8);
                        new[piece].push_str(&rest[..len]);
                        at += len;
                    }
                }
                for (slot, text) in texts[run.clone()].iter_mut().zip(new) {
                    *slot = text;
                }
            }
        }
        if texts == before {
            return false;
        }
        let new: Vec<Option<String>> = texts
            .into_iter()
            .zip(before)
            .map(|(new, old)| (new != old).then_some(new))
            .collect();
        set_pieces(p, hold, &mut new.into_iter());
        true
    }

    /// What went wrong: a limit, or texts that are nowhere in the file.
    fn troubles(self) -> Vec<Trouble> {
        let mut out = Vec::new();
        if let Some(message) = self.stopped {
            let path = self.exchanges.first().map_or("", |e| e.path);
            out.push(Trouble::new(message).at(path));
            return out;
        }
        for exchange in &self.exchanges {
            for ((old, _), found) in exchange.pairs.iter().zip(&exchange.found) {
                if !found {
                    let key = old.replace('~', "~0").replace('/', "~1");
                    out.push(
                        Trouble::hint(
                            format!("the text \"{}\" is not in the file", shorten(old)),
                            "a text is found within one paragraph, with the same upper and lower case, and not across a line break, a tab or a picture; text in a content control that is locked is left alone; remove it from \"replace\" if it need not be there",
                        )
                        .at(&format!("{}/replace/{key}", exchange.path)),
                    );
                }
            }
        }
        out
    }
}

/// The fields a file that is changed may hold: those that show something
/// about the document, point at a place in it, or take a value of a
/// mail merge. Fields that load a file, run a program or ask the reader
/// are refused, and so is every field that is not listed here.
const EDIT_FIELDS: &[&str] = &[
    "PAGE",
    "NUMPAGES",
    "SECTION",
    "SECTIONPAGES",
    "DATE",
    "TIME",
    "CREATEDATE",
    "SAVEDATE",
    "PRINTDATE",
    "EDITTIME",
    "AUTHOR",
    "TITLE",
    "SUBJECT",
    "KEYWORDS",
    "COMMENTS",
    "FILENAME",
    "FILESIZE",
    "NUMCHARS",
    "NUMWORDS",
    "REVNUM",
    "TEMPLATE",
    "LASTSAVEDBY",
    "USERNAME",
    "USERINITIALS",
    "USERADDRESS",
    "INFO",
    "DOCPROPERTY",
    "DOCVARIABLE",
    "REF",
    "PAGEREF",
    "NOTEREF",
    "STYLEREF",
    "SEQ",
    "TOC",
    "TC",
    "XE",
    "INDEX",
    "TOA",
    "TA",
    "HYPERLINK",
    "IF",
    "COMPARE",
    "QUOTE",
    "SET",
    "SYMBOL",
    "EQ",
    "ADVANCE",
    "LISTNUM",
    "AUTONUM",
    "AUTONUMLGL",
    "AUTONUMOUT",
    "BIBLIOGRAPHY",
    "CITATION",
    "MERGEFIELD",
    "MERGEREC",
    "MERGESEQ",
    "NEXT",
    "NEXTIF",
    "SKIPIF",
    "ADDRESSBLOCK",
    "GREETINGLINE",
    "DISPLAYBARCODE",
    "MERGEBARCODE",
    "FORMTEXT",
    "FORMCHECKBOX",
    "FORMDROPDOWN",
    "SHAPE",
    "BIDIOUTLINE",
];

/// Looks at the fields of a part: only those of [`EDIT_FIELDS`] may be
/// there.
fn check_fields(root: &Element, fills: bool, links_later: bool) -> Result<(), Trouble> {
    const REMOVE: &str = "remove the field in Word, then change the file";
    let codes = field_codes(root).map_err(|fault| {
        if fault == FieldFault::Changes {
            return Trouble::hint(
                "the file holds a field with many tracked changes in its code",
                "accept or reject them in Word, then change the file",
            );
        }
        Trouble::hint(
            match fault {
                FieldFault::Deep => "the file holds fields that stand too deep inside one another",
                FieldFault::Long => "the file holds a field whose code is too long",
                FieldFault::MadeUpName => {
                    "the file holds a field whose name is worked out by another field"
                }
                FieldFault::Torn | FieldFault::Changes => {
                    "the file holds a field whose pieces are spread over different surroundings"
                }
            },
            REMOVE,
        )
    })?;
    for field in &codes {
        for code in field.readings() {
            let code = code.trim_start();
            // An empty field, or a formula, which starts with the sign
            // itself.
            if code.is_empty() || code.starts_with('=') {
                continue;
            }
            let name = FieldCode::name(code);
            if name.is_empty() {
                return Err(Trouble::hint(
                    "the file holds a field Hieratic cannot read",
                    REMOVE,
                ));
            }
            if !EDIT_FIELDS.contains(&name.as_str()) {
                let message = if LOADING_FIELDS.contains(&name.as_str()) {
                    format!(
                        "the file holds the field \"{name}\", which loads, runs or asks something"
                    )
                } else {
                    format!(
                        "the file holds the field \"{}\", which Hieratic does not know",
                        shorten(&name)
                    )
                };
                let hint = if LOADING_FIELDS.contains(&name.as_str()) {
                    REMOVE
                } else {
                    "fields are known by the English names Word usually writes; remove the field in Word, then change the file"
                };
                return Err(Trouble::hint(message, hint));
            }
            // An address from the data is looked at once it is there.
            if name == "HYPERLINK" && field.holds_field && links_later {
                continue;
            }
            if name == "HYPERLINK" && (field.holds_field || !safe_link_code(code)) {
                return Err(Trouble::hint(
                    "the file holds a link that goes neither to a web address, an e-mail address or a telephone number nor to a place in the file",
                    "remove the link in Word, then change the file",
                ));
            }
            if fills && code.contains("{{") {
                return Err(Trouble::hint(
                    format!(
                        "a placeholder stands in the code of the field \"{name}\", where Word would read its value as a command"
                    ),
                    "write the placeholder into the text, not into a field",
                ));
            }
        }
    }
    Ok(())
}

/// Looks for what a file must not hold besides fields, since it is
/// passed on as it is: things that are loaded or run when it is opened.
fn check_content(root: &Element) -> Result<(), Trouble> {
    let mut stack = vec![root];
    while let Some(e) = stack.pop() {
        let local = e.name.rsplit(':').next().unwrap_or_default();
        match local {
            "altChunk" | "subDoc" => {
                return Err(Trouble::hint(
                    "the file takes in another file when it is opened",
                    "put the text into the file itself, in Word, then change it",
                ));
            }
            "control" | "object" | "OLEObject" => {
                return Err(Trouble::hint(
                    "the file holds an embedded object or a control",
                    "replace it by a picture in Word, then change the file",
                ));
            }
            "webVideoPr" => {
                return Err(Trouble::hint(
                    "the file holds a video from the web",
                    "remove it in Word, then change the file",
                ));
            }
            _ => {}
        }
        for (key, value) in &e.attrs {
            let local = key.rsplit(':').next().unwrap_or_default();
            if !key.starts_with("xmlns")
                && matches!(local, "href" | "src" | "althref" | "movie" | "embeddedHtml")
                && !value.trim().is_empty()
            {
                return Err(Trouble::hint(
                    "the file names an address inside a drawing",
                    "store the linked pictures in the file (in Word: break the links), then change it",
                ));
            }
        }
        stack.extend(e.elements());
    }
    Ok(())
}

/// Placeholders that stand where they are not filled, although a reader
/// would see them.
fn left_over(root: &Element) -> Option<Trouble> {
    let mut stack = vec![root];
    while let Some(e) = stack.pop() {
        if e.name == "m:t" {
            let text = e.text();
            if text.contains("{{")
                && let Some((_, Some(tag))) = find_tags(&text)
                    .into_iter()
                    .find(|(_, tag)| tag.as_ref().is_some_and(|t| t.kind != Kind::Braces))
            {
                return Some(Trouble::hint(
                    format!(
                        "the file has the placeholder {} in a formula, where it is not filled",
                        tag.shown()
                    ),
                    "write the placeholder into the text, not into a formula",
                ));
            }
        }
        stack.extend(e.elements());
    }
    None
}

/// Checks that a web address the part may link to is used for nothing
/// else: a picture that names it would be loaded from there when the file
/// is opened.
fn check_link_uses(root: &Element, addresses: &BTreeSet<String>) -> Result<(), Trouble> {
    let mut stack = vec![root];
    while let Some(e) = stack.pop() {
        for (key, value) in &e.attrs {
            if !(key.starts_with("r:") || key == "o:relid") || !addresses.contains(value) {
                continue;
            }
            let link = key == "r:id"
                && matches!(
                    e.name.as_str(),
                    "w:hyperlink" | "a:hlinkClick" | "a:hlinkHover"
                );
            if !link {
                return Err(Trouble::hint(
                    "the file loads something from a web address it gives as a link",
                    "store the linked pictures and objects in the file (in Word: break the links), then change it",
                ));
            }
        }
        stack.extend(e.elements());
    }
    Ok(())
}

fn odd_file() -> Trouble {
    Trouble::hint(
        "the file is written in a way Hieratic does not read",
        "open it in Word and save it again as a usual Word document (.docx)",
    )
}

pub(crate) fn limits() -> XmlLimits {
    XmlLimits {
        max_depth: 256,
        max_nodes: 2_000_000,
        max_attrs: 256,
    }
}

/// What a relationship of this type would bring into the file, if it is
/// something a changed file must not hold.
fn refused_kind(kind: &str) -> Option<Trouble> {
    let lower = kind.to_ascii_lowercase();
    let ends = |tails: &[&str]| tails.iter().any(|t| lower.ends_with(t));
    if lower.contains("vba") || ends(&["/keymapcustomizations", "/attachedtoolbars"]) {
        Some(Trouble::hint(
            "the file holds macros",
            "save it in Word as .docx, which holds none",
        ))
    } else if lower.contains("digital-signature") {
        Some(Trouble::hint(
            "the file is signed, and changing it would break the signature",
            "change a copy without the signature and sign it afterwards",
        ))
    } else if ends(&["/afchunk", "/subdocument", "/frame"]) {
        Some(Trouble::hint(
            "the file takes in another file when it is opened",
            "put the text into the file itself, in Word, then change it",
        ))
    } else if ends(&[
        "/oleobject",
        "/control",
        "/package",
        "/activexcontrolbinary",
    ]) {
        Some(Trouble::hint(
            "the file holds an embedded object or a control",
            "replace it by a picture in Word, then change the file",
        ))
    } else {
        None
    }
}

/// The part whose relationships stand in the part `rels`.
fn source_of(rels: &str) -> Option<String> {
    let (folder, file) = rels.rsplit_once("_rels/")?;
    Some(format!("{folder}{}", file.strip_suffix(".rels")?))
}

/// Whether the relationships in the part `rels` are those of a chart.
fn is_chart(files: &BTreeMap<String, Vec<u8>>, rels: &str) -> bool {
    const CHARTS: [&str; 3] = [
        "http://schemas.openxmlformats.org/drawingml/2006/chart",
        "http://purl.oclc.org/ooxml/drawingml/chart",
        "http://schemas.microsoft.com/office/drawing/2014/chartex",
    ];
    source_of(rels)
        .and_then(|part| files.get(&part))
        .and_then(|bytes| xml::parse_bytes(bytes, limits()).ok())
        .is_some_and(|root| {
            let (prefix, local) = root.name.split_once(':').unwrap_or(("", &root.name));
            let space = if prefix.is_empty() {
                root.attr("xmlns")
            } else {
                root.attr(&format!("xmlns:{prefix}"))
            };
            local == "chartSpace" && space.is_some_and(|s| CHARTS.contains(&s))
        })
}

/// What `[Content_Types].xml` says a part is.
pub(crate) fn content_type(types: &Element, part: &str) -> Option<String> {
    let said = |e: &Element| e.attr("ContentType").map(str::to_owned);
    let own = types.elements().find(|e| {
        e.attr("PartName")
            .is_some_and(|n| n.trim_start_matches('/').eq_ignore_ascii_case(part))
    });
    if let Some(own) = own {
        return said(own);
    }
    let (_, extension) = part.rsplit_once('.')?;
    types
        .elements()
        .find(|e| {
            e.attr("Extension")
                .is_some_and(|x| x.eq_ignore_ascii_case(extension))
        })
        .and_then(said)
}

/// What the parts of a workbook may point at, by the last word of the kind
/// of the relationship.
const WORKBOOK_PARTS: &[&str] = &[
    "app",
    "calcchain",
    "chart",
    "chartcolorstyle",
    "chartsheet",
    "chartstyle",
    "chartusershapes",
    "classificationlabels",
    "comments",
    "connections",
    "core",
    "core-properties",
    "custom-properties",
    "customproperty",
    "customxml",
    "customxmlprops",
    "drawing",
    "extended-properties",
    "externallink",
    "externallinkpath",
    "featurepropertybag",
    "hyperlink",
    "image",
    "metadata",
    "officedocument",
    "oleobject",
    "package",
    "person",
    "pivotcachedefinition",
    "pivotcacherecords",
    "pivottable",
    "printersettings",
    "querytable",
    "sharedstrings",
    "sheetmetadata",
    "slicer",
    "slicercache",
    "styles",
    "table",
    "tablestyles",
    "theme",
    "themeoverride",
    "threadedcomment",
    "thumbnail",
    "timeline",
    "timelinecache",
    "vmldrawing",
    "worksheet",
];

/// The functions the cells of a workbook may calculate with: those that
/// only work with numbers and texts of the workbook itself. Sorted.
const WORKBOOK_FUNCTIONS: &[&str] = &[
    "ABS",
    "ACOS",
    "ACOSH",
    "ADDRESS",
    "AGGREGATE",
    "AND",
    "ASIN",
    "ASINH",
    "ATAN",
    "ATAN2",
    "ATANH",
    "AVEDEV",
    "AVERAGE",
    "AVERAGEA",
    "AVERAGEIF",
    "AVERAGEIFS",
    "BYCOL",
    "BYROW",
    "CEILING",
    "CEILING.MATH",
    "CHAR",
    "CHOOSE",
    "CHOOSECOLS",
    "CHOOSEROWS",
    "CLEAN",
    "CODE",
    "COLUMN",
    "COLUMNS",
    "COMBIN",
    "CONCAT",
    "CONCATENATE",
    "CORREL",
    "COS",
    "COSH",
    "COUNT",
    "COUNTA",
    "COUNTBLANK",
    "COUNTIF",
    "COUNTIFS",
    "COVAR",
    "COVARIANCE.P",
    "COVARIANCE.S",
    "DATE",
    "DATEDIF",
    "DATEVALUE",
    "DAVERAGE",
    "DAY",
    "DAYS",
    "DAYS360",
    "DCOUNT",
    "DEGREES",
    "DEVSQ",
    "DGET",
    "DMAX",
    "DMIN",
    "DOLLAR",
    "DROP",
    "DSUM",
    "EDATE",
    "EOMONTH",
    "EVEN",
    "EXACT",
    "EXP",
    "EXPAND",
    "FACT",
    "FALSE",
    "FILTER",
    "FIND",
    "FIXED",
    "FLOOR",
    "FLOOR.MATH",
    "FORECAST",
    "FORECAST.LINEAR",
    "FREQUENCY",
    "FV",
    "GCD",
    "GEOMEAN",
    "GETPIVOTDATA",
    "GROWTH",
    "HARMEAN",
    "HLOOKUP",
    "HOUR",
    "HSTACK",
    "IF",
    "IFERROR",
    "IFNA",
    "IFS",
    "INDEX",
    "INDIRECT",
    "INT",
    "INTERCEPT",
    "IPMT",
    "IRR",
    "ISBLANK",
    "ISERR",
    "ISERROR",
    "ISEVEN",
    "ISLOGICAL",
    "ISNA",
    "ISNONTEXT",
    "ISNUMBER",
    "ISODD",
    "ISOWEEKNUM",
    "ISTEXT",
    "KURT",
    "LAMBDA",
    "LARGE",
    "LCM",
    "LEFT",
    "LEN",
    "LET",
    "LINEST",
    "LN",
    "LOG",
    "LOG10",
    "LOGEST",
    "LOOKUP",
    "LOWER",
    "MATCH",
    "MAX",
    "MAXA",
    "MAXIFS",
    "MEDIAN",
    "MID",
    "MIN",
    "MINA",
    "MINIFS",
    "MINUTE",
    "MOD",
    "MODE",
    "MODE.SNGL",
    "MONTH",
    "MROUND",
    "N",
    "NA",
    "NETWORKDAYS",
    "NETWORKDAYS.INTL",
    "NORM.DIST",
    "NORM.INV",
    "NORM.S.DIST",
    "NORM.S.INV",
    "NORMDIST",
    "NORMINV",
    "NOT",
    "NOW",
    "NPER",
    "NPV",
    "ODD",
    "OFFSET",
    "OR",
    "PEARSON",
    "PERCENTILE",
    "PERCENTILE.EXC",
    "PERCENTILE.INC",
    "PERCENTRANK",
    "PI",
    "PMT",
    "POWER",
    "PPMT",
    "PRODUCT",
    "PROPER",
    "PV",
    "QUARTILE",
    "QUARTILE.EXC",
    "QUARTILE.INC",
    "QUOTIENT",
    "RADIANS",
    "RAND",
    "RANDARRAY",
    "RANDBETWEEN",
    "RANK",
    "RANK.AVG",
    "RANK.EQ",
    "RATE",
    "REPLACE",
    "REPT",
    "RIGHT",
    "ROUND",
    "ROUNDDOWN",
    "ROUNDUP",
    "ROW",
    "ROWS",
    "RSQ",
    "SEARCH",
    "SECOND",
    "SEQUENCE",
    "SIGN",
    "SIN",
    "SINH",
    "SKEW",
    "SLOPE",
    "SMALL",
    "SORT",
    "SORTBY",
    "SQRT",
    "STDEV",
    "STDEV.P",
    "STDEV.S",
    "STDEVA",
    "STDEVP",
    "STEYX",
    "SUBSTITUTE",
    "SUBTOTAL",
    "SUM",
    "SUMIF",
    "SUMIFS",
    "SUMPRODUCT",
    "SUMSQ",
    "SUMX2MY2",
    "SUMX2PY2",
    "SUMXMY2",
    "SWITCH",
    "T",
    "TAKE",
    "TAN",
    "TANH",
    "TEXT",
    "TEXTAFTER",
    "TEXTBEFORE",
    "TEXTJOIN",
    "TEXTSPLIT",
    "TIME",
    "TIMEVALUE",
    "TOCOL",
    "TODAY",
    "TOROW",
    "TRANSPOSE",
    "TREND",
    "TRIM",
    "TRIMMEAN",
    "TRUE",
    "TRUNC",
    "TYPE",
    "UNICHAR",
    "UNICODE",
    "UNIQUE",
    "UPPER",
    "VALUE",
    "VAR",
    "VAR.P",
    "VAR.S",
    "VARA",
    "VARP",
    "VLOOKUP",
    "VSTACK",
    "WEEKDAY",
    "WEEKNUM",
    "WORKDAY",
    "WORKDAY.INTL",
    "WRAPCOLS",
    "WRAPROWS",
    "XIRR",
    "XLOOKUP",
    "XMATCH",
    "XNPV",
    "YEAR",
    "YEARFRAC",
];

/// The elements of a workbook that hold something to calculate.
const FORMULA_ELEMENTS: &[&str] = &[
    "f",
    "formula",
    "formula1",
    "formula2",
    "definedName",
    "calculatedColumnFormula",
    "totalsRowFormula",
];

/// The first thing a part of a workbook calculates with that is not known
/// to be harmless. The part may be large, so it is not read into a tree.
fn odd_formula(text: &str) -> Option<String> {
    let broken = || Some("something that cannot be read".to_owned());
    let mut rest = text;
    'next: while let Some(at) = rest.find('<') {
        rest = &rest[at + 1..];
        // What looks like an element in here is none.
        for (open, close) in [("!--", "-->"), ("![CDATA[", "]]>"), ("?", "?>")] {
            if let Some(inner) = rest.strip_prefix(open) {
                let Some(end) = inner.find(close) else {
                    return broken();
                };
                rest = &inner[end + close.len()..];
                continue 'next;
            }
        }
        // Words that stand for others could hide a formula.
        if rest.starts_with('!') {
            return broken();
        }
        // A bracket in the value of an attribute ends nothing.
        let mut quote = None;
        let Some(end) = rest.bytes().position(|b| match quote {
            Some(q) => {
                if b == q {
                    quote = None;
                }
                false
            }
            None => {
                if matches!(b, b'"' | b'\'') {
                    quote = Some(b);
                }
                b == b'>'
            }
        }) else {
            return broken();
        };
        let tag = &rest[..end];
        let name = tag
            .split(|c: char| c.is_ascii_whitespace() || c == '/')
            .next()
            .unwrap_or_default();
        let local = name.rsplit(':').next().unwrap_or(name);
        // Some formulas stand in attributes: limits of colour scales and
        // the fields of pivot tables.
        if !tag.starts_with('/') && (local == "cfvo" || tag.contains("ormula")) {
            let whole = format!("<{}/>", tag.trim_end_matches('/'));
            let Ok(element) = xml::parse(&whole, limits()) else {
                return broken();
            };
            for (key, value) in &element.attrs {
                let key = key.rsplit(':').next().unwrap_or(key);
                if (key.to_ascii_lowercase().contains("formula") || local == "cfvo" && key == "val")
                    && let Some(odd) = odd_call(value)
                {
                    return Some(odd);
                }
            }
        }
        if tag.starts_with('/') || tag.ends_with('/') || !FORMULA_ELEMENTS.contains(&local) {
            continue;
        }
        rest = &rest[end + 1..];
        let close = format!("</{name}");
        let stop = rest.find(&close).unwrap_or(rest.len());
        // Read as Excel reads it: without comments, with what signs
        // written as numbers stand for.
        let whole = format!("<f>{}</f>", &rest[..stop]);
        let Ok(element) = xml::parse(&whole, limits()) else {
            return Some("a formula that cannot be read".into());
        };
        if let Some(odd) = odd_call(&element.text()) {
            return Some(odd);
        }
        rest = &rest[stop..];
    }
    None
}

/// A part of a workbook as text, if a program would read it as XML; an
/// error if it is in another encoding than UTF-8, where formulas could not
/// be seen.
fn xml_of(data: &[u8]) -> Option<Result<&str, ()>> {
    const OTHERS: &[&[u8]] = &[
        // UTF-16 and UTF-32, with and without a mark, and EBCDIC.
        &[0xFF, 0xFE],
        &[0xFE, 0xFF],
        &[0, b'<'],
        &[0, 0, 0xFE, 0xFF],
        &[0, 0, 0, b'<'],
        &[0x4C, 0x6F, 0xA7, 0x94],
    ];
    if OTHERS.iter().any(|o| data.starts_with(o)) {
        return Some(Err(()));
    }
    let data = data.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(data);
    if data.trim_ascii_start().first() != Some(&b'<') {
        return None;
    }
    let Ok(text) = std::str::from_utf8(data) else {
        return Some(Err(()));
    };
    let head = text.trim_start();
    let head = head
        .strip_prefix("<?xml")
        .map_or("", |h| h.split("?>").next().unwrap_or(h));
    let named = head.split_once("encoding").is_none_or(|(_, e)| {
        let e = e.trim_start_matches(|c: char| c.is_whitespace() || matches!(c, '=' | '"' | '\''));
        let e = e.split(['"', '\'']).next().unwrap_or(e);
        e.eq_ignore_ascii_case("utf-8") || e.eq_ignore_ascii_case("us-ascii")
    });
    Some(if named && !text.contains('\0') {
        Ok(text)
    } else {
        Err(())
    })
}

/// The first function of a formula that is not known to be harmless, or a
/// link to another program ("|").
fn odd_call(formula: &str) -> Option<String> {
    let known = |word: &str| {
        let name = word.to_ascii_uppercase();
        let name = name
            .trim_start_matches("_XLFN.")
            .trim_start_matches("_XLWS.");
        name.is_empty() || WORKBOOK_FUNCTIONS.binary_search(&name).is_ok()
    };
    // A function can be handed to another one by its name alone.
    let handed = |word: &str| {
        let name = word.to_ascii_uppercase();
        name.find("_XLETA.")
            .is_some_and(|at| at > 0 || !known(&name["_XLETA.".len()..]))
    };
    let mut word = String::new();
    let mut chars = formula.chars();
    while let Some(c) = chars.next() {
        match c {
            // Texts and names of sheets.
            '"' | '\'' => {
                if !chars.by_ref().any(|inner| inner == c) {
                    return Some("a text without an end".into());
                }
                word.clear();
            }
            // The columns of a table: any signs, some of them behind an
            // apostrophe.
            '[' => {
                let mut open = 1usize;
                while open > 0 {
                    match chars.next() {
                        Some('\'') => {
                            chars.next();
                        }
                        Some('[') => open += 1,
                        Some(']') => open -= 1,
                        Some(_) => {}
                        None => return Some("a name without an end".into()),
                    }
                }
                word.clear();
            }
            '|' => return Some("|".into()),
            '(' => {
                if !known(&word) {
                    return Some(word);
                }
                word.clear();
            }
            c if c.is_alphanumeric() || matches!(c, '_' | '.') => word.push(c),
            // A space may stand between a name and its bracket.
            c if c.is_whitespace() => {}
            _ if handed(&word) => return Some(word),
            _ => word.clear(),
        }
    }
    handed(&word).then_some(word)
}

/// The relationships a chart names for its workbook.
fn external_data(files: &BTreeMap<String, Vec<u8>>, rels: &str) -> Vec<String> {
    let Some(root) = source_of(rels)
        .and_then(|part| files.get(&part))
        .filter(|bytes| {
            bytes
                .windows(b"externalData".len())
                .any(|w| w == b"externalData")
        })
        .and_then(|bytes| xml::parse_bytes(bytes, limits()).ok())
    else {
        return Vec::new();
    };
    let mut found = Vec::new();
    let mut open = vec![&root];
    while let Some(e) = open.pop() {
        if e.name.rsplit(':').next() == Some("externalData") {
            found.extend(
                e.attrs
                    .iter()
                    .filter(|(k, _)| k.rsplit(':').next() == Some("id"))
                    .map(|(_, v)| v.clone()),
            );
        }
        open.extend(e.elements());
    }
    found
}

/// Whether a part is an archive or a file of older Office programs, by how
/// it begins.
fn holds_files(data: &[u8]) -> bool {
    data.starts_with(b"PK\x03\x04") || data.starts_with(&[0xD0, 0xCF, 0x11, 0xE0])
}

/// Looks into the workbook of a chart, which Excel opens when somebody
/// changes the numbers: there must be nothing in it that runs or that is
/// loaded from elsewhere. `room` is what workbooks may still unpack to.
fn check_workbook(
    data: &[u8],
    room: &mut usize,
    deadline: Option<std::time::Instant>,
) -> Result<(), Trouble> {
    let refuse = |what: &str| {
        Trouble::hint(
            format!("the workbook of a chart in the file {what}"),
            "replace the chart by a picture in Word, or embed plain numbers, then change the file",
        )
    };
    let entries = zip::read(
        data,
        ZipLimits {
            max_entries: 2000,
            max_entry_bytes: *room,
            max_total_bytes: *room,
        },
    )
    .map_err(|e| refuse(&format!("cannot be read: {e}")))?;
    for entry in &entries {
        *room = room.saturating_sub(entry.data.len());
    }
    for entry in &entries {
        if deadline.is_some_and(|d| std::time::Instant::now() >= d) {
            return Err(Trouble::new("reading the file takes too long"));
        }
        let lower = entry.name.to_ascii_lowercase();
        if ["vba", "macrosheet", "dialogsheet", "activex", "ctrlprops"]
            .iter()
            .any(|w| lower.contains(w))
        {
            return Err(refuse("holds macros or controls"));
        }
        if ["embeddings/", "externallink", "connections", "querytable"]
            .iter()
            .any(|w| lower.contains(w))
        {
            return Err(refuse("holds other files or takes numbers from elsewhere"));
        }
        let types = lower == "[content_types].xml";
        if !types && !lower.ends_with(".rels") {
            // What cells calculate may fetch something as well, or send
            // what stands in the workbook somewhere.
            // Names say nothing about what a part is, how it begins does.
            if let Some(xml) = xml_of(&entry.data) {
                let text = xml.map_err(|()| refuse("is not written in UTF-8"))?;
                if let Some(name) = odd_formula(text) {
                    return Err(refuse(&format!(
                        "calculates with \"{}\", which Hieratic does not know as harmless",
                        shorten(&name)
                    )));
                }
            }
            continue;
        }
        let root = xml::parse_bytes(&entry.data, limits())
            .map_err(|e| refuse(&format!("cannot be read: {e}")))?;
        for e in root.elements() {
            let kind = e
                .attr(if types { "ContentType" } else { "Type" })
                .unwrap_or_default()
                .to_ascii_lowercase();
            if ["macro", "vba", "activex", "dialogsheet"]
                .iter()
                .any(|w| kind.contains(w))
            {
                return Err(refuse("holds macros or controls"));
            }
            if !types {
                let last = kind.rsplit('/').next().unwrap_or_default();
                if !WORKBOOK_PARTS.contains(&last) {
                    return Err(refuse(&format!(
                        "holds a part Hieratic does not know ({})",
                        shorten(last)
                    )));
                }
            }
            let outside = e
                .attr("TargetMode")
                .is_some_and(|m| m.eq_ignore_ascii_case("external"));
            let link =
                kind.ends_with("/hyperlink") && safe_address(e.attr("Target").unwrap_or_default());
            if outside && !link
                || [
                    "externallink",
                    "oleobject",
                    "/package",
                    "connections",
                    "querytable",
                ]
                .iter()
                .any(|w| {
                    !types && kind.ends_with(w) || types && kind.contains(w) && *w != "/package"
                })
            {
                return Err(refuse("holds other files or takes numbers from elsewhere"));
            }
        }
    }
    Ok(())
}

/// Whether text in the language of Word documents may stand in bytes that
/// cannot be read as XML.
fn may_be_word_text(bytes: &[u8]) -> bool {
    // Also in two bytes for each letter, and with letters written as
    // numbers.
    let text: Vec<u8> = bytes.iter().copied().filter(|b| *b != 0).collect();
    let start = text
        .iter()
        .position(|b| !matches!(b, 0xEF | 0xBB | 0xBF | 0xFF | 0xFE) && !b.is_ascii_whitespace());
    start.is_some_and(|i| text[i] == b'<')
        && (text.windows(16).any(|w| w == b"wordprocessingml")
            || text.windows(2).any(|w| w == b"&#"))
}

/// Whether a part says anywhere that it speaks the language of Word
/// documents.
fn speaks_word(root: &Element) -> bool {
    let mut stack = vec![root];
    while let Some(e) = stack.pop() {
        if e.attrs.iter().any(|(k, v)| {
            k.starts_with("xmlns") && v.to_ascii_lowercase().contains("wordprocessingml")
        }) {
            return true;
        }
        stack.extend(e.elements());
    }
    false
}

/// What was taken out of a file because it reaches outside it.
#[derive(Default)]
struct Taken {
    /// The template it was made from.
    template: bool,
    /// The data source of a mail merge.
    source: bool,
}

impl Taken {
    /// What to tell about it. Where it was is left out: that is often the
    /// name of a person or of a machine.
    fn told(&self) -> Vec<Trouble> {
        let mut out = Vec::new();
        if self.template {
            out.push(Trouble::hint(
                "the link to the template the file was made from is taken out: Word would look for it outside the file",
                "text and styles stay; in Word the template can be attached again",
            ));
        }
        if self.source {
            out.push(Trouble::hint(
                "the data source of the mail merge is taken out: it lies outside the file",
                "the fields stay; choose the recipients again in Word, or fill the fields with \"fill\" and \"data\"",
            ));
        }
        out
    }
}

/// Takes out of the settings of a file what reaches outside it: the
/// template it was made from, and the data source of a mail merge.
fn strip_settings(root: &mut Element, taken: &mut Taken) -> bool {
    let mut stripped = false;
    let mut stack = vec![root];
    while let Some(e) = stack.pop() {
        let before = e.children.len();
        e.children.retain(|n| {
            let Node::Element(e) = n else { return true };
            match e.name.rsplit(':').next() {
                Some("attachedTemplate") => taken.template = true,
                Some("mailMerge") => taken.source = true,
                _ => return true,
            }
            false
        });
        stripped |= e.children.len() != before;
        for child in &mut e.children {
            if let Node::Element(child) = child {
                stack.push(child);
            }
        }
    }
    stripped
}

/// A Word file, read and checked.
struct Opened {
    /// The names of the parts in the order of the package.
    order: Vec<String>,
    files: BTreeMap<String, Vec<u8>>,
    /// The parts that are written anew, whatever the changes do.
    changed: BTreeMap<String, Vec<u8>>,
    /// The parts with text: the document first, then headers, footers
    /// and notes, then those that are only looked at.
    stories: Vec<Story>,
    /// How many of the stories may be changed.
    live: usize,
    /// The names of the styles, by their identifiers.
    styles: BTreeMap<String, String>,
    /// The pages each header and footer stands on, by its part.
    pages: BTreeMap<String, Vec<String>>,
    /// The other parts with placeholders, such as charts, and these.
    drawn: Vec<(String, Vec<String>)>,
    /// What was taken out.
    taken: Taken,
}

/// Reads a Word file and refuses what must not be passed on.
fn open(archive: &[u8], bounds: &EditLimits, fills: bool) -> Result<Opened, Vec<Trouble>> {
    let one = |trouble: Trouble| vec![trouble];
    if archive.starts_with(&[0xD0, 0xCF, 0x11, 0xE0]) {
        return Err(one(Trouble::hint(
            "the file is an old Word file (.doc) or is encrypted with a password",
            "take the encryption off with its password first, or save it as .docx without one",
        )));
    }
    let unread = |e: String| {
        one(Trouble::hint(
            format!("the file cannot be read: {e}"),
            "hand over a Word document (.docx)",
        ))
    };
    let entries = zip::read(
        archive,
        ZipLimits {
            max_entries: 5000,
            max_entry_bytes: 64 << 20,
            max_total_bytes: bounds.max_bytes.min(256 << 20),
        },
    )
    .map_err(unread)?;
    let mut order: Vec<String> = Vec::with_capacity(entries.len());
    let mut files: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    for entry in entries {
        if files.insert(entry.name.clone(), entry.data).is_none() {
            order.push(entry.name);
        }
    }
    crate::usual::settle(&mut files, limits());
    let not_word = || one(Trouble::new("the file is not a Word document (.docx)"));
    // Word finds the parts that say what belongs together whatever the
    // case of their names; here they are found by their usual names.
    for name in files.keys() {
        let lower = name.to_ascii_lowercase();
        let rels = lower.ends_with(".rels") || lower.contains("_rels/");
        let usual = name.ends_with(".rels")
            && name
                .rsplit_once('/')
                .map_or(name.as_str(), |(folder, _)| folder)
                .ends_with("_rels");
        if rels && !usual || lower == "[content_types].xml" && name != "[Content_Types].xml" {
            return Err(one(odd_file()));
        }
    }
    let read_rels = |part: &str| rels_of(&files, part).map_err(|e| one(Trouble::new(e)));
    let parse = |name: &str, bytes: &[u8]| {
        xml::parse_bytes(bytes, limits()).map_err(|e| {
            one(Trouble::new(format!(
                "the file cannot be read: {}: {e}",
                shorten(name)
            )))
        })
    };

    // What kinds of parts the file says it holds.
    let types = files.get("[Content_Types].xml").ok_or_else(not_word)?;
    let types = parse("[Content_Types].xml", types)?;
    for kind in types.elements().filter_map(|e| e.attr("ContentType")) {
        let lower = kind.to_ascii_lowercase();
        let trouble = if lower.contains("macroenabled") || lower.contains("vba") {
            refused_kind("/vbaProject")
        } else if lower.contains("signature") {
            refused_kind("digital-signature")
        } else if lower.contains("activex") || lower.contains("oleobject") {
            refused_kind("/oleObject")
        } else {
            None
        };
        if let Some(trouble) = trouble {
            return Err(one(trouble));
        }
    }

    let main = read_rels("")?
        .into_iter()
        .find(|r| r.kind.ends_with("/officeDocument") && !r.external)
        .and_then(|r| resolve("", &r.target))
        .ok_or_else(not_word)?;
    if !files.contains_key(&main) {
        return Err(not_word());
    }
    let mut changed: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    let mut taken = Taken::default();
    // A template (.dotx) becomes a document: Word does not open a file
    // that says it is the one under the name of the other.
    {
        const TEMPLATE: &str =
            "application/vnd.openxmlformats-officedocument.wordprocessingml.template.main+xml";
        const DOCUMENT: &str =
            "application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml";
        let mut root = types.clone();
        let mut template = false;
        for node in &mut root.children {
            if let Node::Element(e) = node {
                for (key, value) in &mut e.attrs {
                    if key == "ContentType" && value.eq_ignore_ascii_case(TEMPLATE) {
                        DOCUMENT.clone_into(value);
                        template = true;
                    }
                }
            }
        }
        if template {
            let mut text = String::from(xml::DECLARATION);
            root.write(&mut text);
            changed.insert("[Content_Types].xml".into(), text.into_bytes());
        }
    }
    for name in files.keys() {
        let lower = name.to_ascii_lowercase();
        if lower.contains("vbaproject") || lower.ends_with(".bin") && lower.contains("vba") {
            return Err(one(refused_kind("/vbaProject").unwrap_or_else(odd_file)));
        }
        if lower.starts_with("_xmlsignatures/") {
            return Err(one(
                refused_kind("digital-signature").unwrap_or_else(odd_file)
            ));
        }
    }
    let main_rels = read_rels(&main)?;
    let rels_names: Vec<String> = files
        .keys()
        .filter(|n| n.ends_with(".rels"))
        .cloned()
        .collect();
    // The web addresses each part may link to, by the name of the part.
    let mut addresses: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    // What the workbooks of all charts may unpack to together.
    let mut workbook_room = bounds.max_bytes.min(256 << 20);
    for name in &rels_names {
        let root = parse(name, &files[name])?;
        let mut kept = root.clone();
        let mut dropped = false;
        // Whether these are the relationships of a chart, once asked.
        let mut chart = None;
        kept.children.retain(|n| {
            let Node::Element(rel) = n else { return true };
            // The template a file was made from is named by its place
            // on the machine of its author. Word does without it.
            let attached = rel
                .attr("Type")
                .is_some_and(|t| t.ends_with("/attachedTemplate"));
            if attached {
                dropped = true;
                taken.template = true;
            }
            !attached
        });
        for id in external_data(&files, name) {
            let sound = kept
                .elements()
                .filter(|r| r.attr("Id") == Some(id.as_str()))
                .all(|r| {
                    r.attr("Type").is_some_and(|t| {
                        let t = t.to_ascii_lowercase();
                        t.ends_with("/relationships/package")
                            || t.ends_with("/relationships/oleobject")
                    })
                });
            if !sound {
                return Err(one(Trouble::hint(
                    "a chart of the file takes its numbers from something other than a workbook of its own",
                    "paste the chart into the file with its data embedded, in Word, then change it",
                )));
            }
        }
        for rel in kept.elements() {
            if rel
                .attr("Type")
                .is_some_and(|t| t.contains(char::is_whitespace))
            {
                return Err(one(odd_file()));
            }
            let external = rel
                .attr("TargetMode")
                .is_some_and(|m| m.eq_ignore_ascii_case("external"));
            let kind = rel.attr("Type").unwrap_or_default();
            if let Some(trouble) = refused_kind(kind) {
                // A chart brings its numbers along as a workbook. That is
                // let through if it is nothing but that.
                let lower = kind.to_ascii_lowercase();
                let leads = lower.ends_with("/package") || lower.ends_with("/oleobject");
                let chart = leads && *chart.get_or_insert_with(|| is_chart(&files, name));
                if !chart {
                    return Err(one(trouble));
                }
                let target = rel.attr("Target").unwrap_or_default();
                let workbook = (!external)
                    .then(|| resolve(&source_of(name).unwrap_or_default(), target))
                    .flatten()
                    .filter(|part| content_type(&types, part).as_deref() == Some(WORKBOOK))
                    .and_then(|part| files.get(&part));
                let Some(workbook) = workbook else {
                    return Err(one(Trouble::hint(
                        "a chart of the file takes its numbers from something other than a workbook of its own",
                        "paste the chart into the file with its data embedded, in Word, then change it",
                    )));
                };
                if !holds_files(workbook) {
                    return Err(one(Trouble::hint(
                        "the workbook of a chart in the file cannot be read",
                        "paste the chart into the file with its data embedded, in Word, then change it",
                    )));
                }
                // What is in it is looked at below, with all the others.
                continue;
            }
            if external
                && let Some((folder, file)) = name.rsplit_once("_rels/")
                && let Some(file) = file.strip_suffix(".rels")
            {
                addresses
                    .entry(format!("{folder}{file}"))
                    .or_default()
                    .insert(rel.attr("Id").unwrap_or_default().to_owned());
            }
            if external && !kind.ends_with("/hyperlink") {
                let what = kind.rsplit('/').next().unwrap_or("something");
                return Err(one(Trouble::hint(
                    format!(
                        "the file loads something from outside itself ({})",
                        shorten(what)
                    ),
                    "store the linked pictures and objects in the file (in Word: break the links), then change it",
                )));
            }
            if external && !safe_target(rel.attr("Target").unwrap_or_default()) {
                return Err(one(Trouble::hint(
                    "the file holds a link that goes neither to a web address, an e-mail address nor a telephone number",
                    "remove the link in Word, then change the file",
                )));
            }
        }
        if dropped {
            let mut text = String::from(xml::DECLARATION);
            kept.write(&mut text);
            changed.insert(name.clone(), text.into_bytes());
        }
    }
    let mut drawn = Vec::new();
    let mut odd_links: BTreeMap<String, Trouble> = BTreeMap::new();
    for (name, bytes) in &files {
        // A workbook is looked into whether something points at it or not.
        let kind = content_type(&types, name).unwrap_or_default();
        if holds_files(bytes) {
            if kind != WORKBOOK {
                return Err(one(Trouble::hint(
                    "the file holds another file that is not the workbook of a chart",
                    "remove it in Word, then change the file",
                )));
            }
            check_workbook(bytes, &mut workbook_room, bounds.deadline).map_err(one)?;
            continue;
        }
        // Every part is looked at, also one that nothing points at, or
        // that is pointed at in a way only Word understands.
        if name.ends_with(".rels") || name == "[Content_Types].xml" {
            continue;
        }
        if bounds
            .deadline
            .is_some_and(|d| std::time::Instant::now() >= d)
        {
            return Err(one(Trouble::new("reading the file takes too long")));
        }
        let first = bytes.iter().find(|b| {
            !matches!(b, 0 | 0xEF | 0xBB | 0xBF | 0xFF | 0xFE) && !b.is_ascii_whitespace()
        });
        let links = addresses.get(name);
        if first != Some(&b'<') && links.is_none() {
            continue;
        }
        let Ok(mut root) = xml::parse_bytes(bytes, limits()) else {
            if links.is_some() || may_be_word_text(bytes) {
                return Err(one(odd_file()));
            }
            continue;
        };
        let word = speaks_word(&root);
        if bytes.contains(&b'{') && !root.name.starts_with("w:") {
            let tags = crate::charting::placeholders(&root);
            if !tags.is_empty() {
                drawn.push((name.clone(), tags));
            }
        }
        if !word && links.is_none() {
            continue;
        }
        if !usual_prefixes(&root) {
            return Err(one(odd_file()));
        }
        if word && strip_settings(&mut root, &mut taken) {
            let mut text = String::from(xml::DECLARATION);
            root.write(&mut text);
            changed.insert(name.clone(), text.into_bytes());
        }
        // A part that links to web addresses must use them as links,
        // whatever its name says about what it holds.
        if let Some(links) = links {
            check_link_uses(&root, links).map_err(one)?;
        }
        if word {
            check_fields(&root, false, fills).map_err(one)?;
            if fills && let Err(trouble) = check_fields(&root, false, false) {
                odd_links.insert(name.clone(), trouble);
            }
            check_content(&root).map_err(one)?;
        }
    }

    // The parts that hold text: the document, its headers, footers and
    // notes. Comments are looked at and left as they are, and so is
    // the text Word keeps ready for inserting.
    let mut names = vec![(main.clone(), false)];
    let mut later = Vec::new();
    // What notes and comments have to be.
    let mut roots: BTreeMap<String, &str> = BTreeMap::new();
    let mut styles_part = None;
    for rel in &main_rels {
        if rel.external {
            continue;
        }
        let ends = |tails: &[&str]| tails.iter().any(|t| rel.kind.ends_with(t));
        let name = resolve(&main, &rel.target).filter(|n| files.contains_key(n));
        let Some(name) = name else {
            // Word may still find it, and show text that was not changed.
            if ends(&["/header", "/footer", "/footnotes", "/endnotes", "/comments"]) {
                return Err(one(odd_file()));
            }
            continue;
        };
        for (tail, root) in [
            ("/footnotes", "w:footnotes"),
            ("/endnotes", "w:endnotes"),
            ("/comments", "w:comments"),
        ] {
            // Two kinds cannot share a part.
            if ends(&[tail]) && *roots.entry(name.clone()).or_insert(root) != root {
                return Err(one(odd_file()));
            }
        }
        if ends(&["/header", "/footer", "/footnotes", "/endnotes"]) {
            names.push((name, false));
        } else if ends(&["/comments"]) {
            later.push(name);
        } else if ends(&["/glossaryDocument"]) {
            // It has headers, footers and notes of its own.
            for inner in read_rels(&name)? {
                if !inner.external
                    && ["/header", "/footer", "/footnotes", "/endnotes", "/comments"]
                        .iter()
                        .any(|t| inner.kind.ends_with(t))
                    && let Some(inner) = resolve(&name, &inner.target)
                    && files.contains_key(&inner)
                {
                    later.push(inner);
                }
            }
            later.push(name);
        } else if ends(&["/styles"]) {
            styles_part = Some(name);
        }
    }
    let live = {
        let mut seen = BTreeSet::new();
        names.retain(|(name, _)| seen.insert(name.clone()));
        let live = names.len();
        for name in later {
            if seen.insert(name.clone()) {
                names.push((name, true));
            }
        }
        live
    };
    // A link that waits for an address from the data, in a part that is not
    // filled.
    let filled: Vec<&String> = names[..live].iter().map(|(n, _)| n).collect();
    odd_links.retain(|name, _| !filled.contains(&name));
    if let Some((_, trouble)) = odd_links.pop_first() {
        return Err(one(trouble));
    }
    let mut stories = Vec::with_capacity(names.len());
    let mut nodes = 0usize;
    for (name, fixed) in names {
        if bounds
            .deadline
            .is_some_and(|d| std::time::Instant::now() >= d)
        {
            return Err(one(Trouble::new("reading the file takes too long")));
        }
        let bytes = &files[&name];
        let mut root = parse(&name, bytes)?;
        // The checks tell elements apart by the short names Word gives
        // its languages.
        if root.attr("xmlns:w") != Some(W) || !usual_prefixes(&root) {
            return Err(one(odd_file()));
        }
        if roots.get(&name).is_some_and(|r| root.name != *r) {
            return Err(one(odd_file()));
        }
        let filled = fills && (!fixed || root.name == "w:comments");
        check_fields(&root, filled, fills && !fixed).map_err(one)?;
        check_content(&root).map_err(one)?;
        nodes = nodes.saturating_add(count_nodes(std::slice::from_ref(&Node::Element(
            Element::default(),
        ))));
        nodes = nodes.saturating_add(count_nodes(&root.children));
        if nodes > bounds.max_nodes {
            return Err(one(Trouble::new(
                "the file holds more text than Hieratic changes in one go",
            )));
        }
        // Old drawings carry a copy of themselves as a package of its
        // own, which nothing here looks into. Word does without it.
        let mut touched = false;
        if !fixed && bytes.windows(9).any(|w| w == b"o:gfxdata") {
            let mut stack = vec![&mut root];
            while let Some(e) = stack.pop() {
                let before = e.attrs.len();
                e.attrs.retain(|(k, _)| k != "o:gfxdata");
                touched |= e.attrs.len() != before;
                for child in &mut e.children {
                    if let Node::Element(child) = child {
                        stack.push(child);
                    }
                }
            }
        } else if fixed && bytes.windows(9).any(|w| w == b"o:gfxdata") {
            let mut stack = vec![&mut root];
            let mut found = false;
            while let Some(e) = stack.pop() {
                let before = e.attrs.len();
                e.attrs.retain(|(k, _)| k != "o:gfxdata");
                found |= e.attrs.len() != before;
                for child in &mut e.children {
                    if let Node::Element(child) = child {
                        stack.push(child);
                    }
                }
            }
            if found {
                let mut text = String::from(xml::DECLARATION);
                root.write(&mut text);
                changed.insert(name.clone(), text.into_bytes());
            }
        }
        stories.push(Story {
            braces: bytes.contains(&b'{'),
            name,
            root,
            touched,
        });
    }
    let mut styles = BTreeMap::new();
    if let Some(name) = styles_part
        && let Ok(root) = xml::parse_bytes(&files[&name], limits())
    {
        for style in root.elements().filter(|e| e.name == "w:style").take(5000) {
            if let Some(id) = style.attr("w:styleId")
                && let Some(shown) = style.child("w:name").and_then(|n| n.attr("w:val"))
            {
                styles.insert(id.to_owned(), shown.to_owned());
            }
        }
    }
    let even = main_rels
        .iter()
        .filter(|r| !r.external && r.kind.ends_with("/settings"))
        .filter_map(|r| files.get(&resolve(&main, &r.target)?))
        .filter_map(|data| xml::parse_bytes(data, limits()).ok())
        .any(|root| {
            root.child("w:evenAndOddHeaders")
                .is_some_and(|e| !matches!(e.attr("w:val"), Some("0" | "false" | "off")))
        });
    let parts: BTreeMap<String, String> = main_rels
        .iter()
        .filter(|r| !r.external)
        .filter_map(|r| Some((r.id.clone(), resolve(&main, &r.target)?)))
        .collect();
    let pages = stories
        .first()
        .map(|s| crate::places::shown_on(&s.root, &parts, even))
        .unwrap_or_default();
    Ok(Opened {
        order,
        files,
        changed,
        stories,
        live,
        styles,
        pages,
        drawn,
        taken,
    })
}

/// Says what a Word file holds that changes can name: its paragraphs
/// and tables by number, its bookmarks, content controls and
/// placeholders.
pub fn inspect(archive: &[u8], bounds: &EditLimits) -> Result<Value, Vec<Trouble>> {
    let mut opened = open(archive, bounds, false)?;
    // Placeholders are shown as they are read, whole.
    for story in &mut opened.stories {
        if story.braces {
            join_everywhere(&mut story.root);
        }
    }
    // What is only looked at and never changed is not described: a change
    // could not name it.
    let mut leads: BTreeMap<(String, String), String> = BTreeMap::new();
    for story in &opened.stories[..opened.live] {
        let rels = rels_of(&opened.files, &story.name).map_err(|e| vec![Trouble::new(e)])?;
        for rel in rels.into_iter().filter(|r| !r.external) {
            if let Some(to) = resolve(&story.name, &rel.target) {
                leads.insert((story.name.clone(), rel.id), to);
            }
        }
    }
    let part = |story: &str, id: &str| {
        let data = opened
            .files
            .get(leads.get(&(story.to_owned(), id.to_owned()))?)?;
        xml::parse_bytes(data, limits()).ok()
    };
    let drawn = opened.drawn.iter().flat_map(|(_, tags)| tags);
    crate::places::describe(
        &opened.stories[..opened.live],
        &part,
        drawn,
        &opened.styles,
        &opened.pages,
        bounds.deadline,
    )
    .ok_or_else(|| vec![Trouble::new("reading the file takes too long")])
}

/// Says what in a Word file keeps people from reading it who cannot see it
/// well: an entry for each place, none if nothing was found.
pub fn accessibility(archive: &[u8], bounds: &EditLimits) -> Result<Value, Vec<Trouble>> {
    let opened = open(archive, bounds, false)?;
    let main = &opened.stories[0].name;
    // The part of this kind that belongs to another.
    let part = |owner: &str, kind: &str| {
        let rels = rels_of(&opened.files, owner).map_err(|e| vec![Trouble::new(e)])?;
        let name = rels
            .into_iter()
            .find(|r| r.kind.ends_with(kind) && !r.external)
            .and_then(|r| resolve(owner, &r.target));
        Ok::<_, Vec<Trouble>>(
            name.and_then(|name| opened.files.get(&name))
                .and_then(|data| xml::parse_bytes(data, limits()).ok()),
        )
    };
    let styles = part(main, "/styles")?;
    let title =
        part("", "/core-properties")?.and_then(|about| about.child("dc:title").map(Element::text));
    crate::access::check(
        &opened.stories[..opened.live],
        styles.as_ref(),
        title.as_deref(),
        bounds.deadline,
    )
    .ok_or_else(|| vec![Trouble::new("reading the file takes too long")])
}

/// Changes a Word file as `job` says and gives back the new file.
pub fn edit(
    archive: &[u8],
    job: &Job,
    bounds: &EditLimits,
    finder: &mut Finder,
) -> Result<(Vec<u8>, Vec<Trouble>), Vec<Trouble>> {
    let one = |trouble: Trouble| vec![trouble];
    let mut filled_images = Vec::new();
    let Opened {
        mut order,
        files,
        mut changed,
        mut stories,
        mut live,
        styles,
        drawn,
        taken,
        ..
    } = open(archive, bounds, job.fill.is_some())?;
    let late = || {
        bounds
            .deadline
            .is_some_and(|d| std::time::Instant::now() >= d)
    };
    // Text that is put in may take as much room as the data may.
    let room = bounds.max_bytes.min(64 << 20);
    let mut places = Places::new(bounds.max_nodes, room, bounds.deadline);
    if job.steps.iter().any(|(step, _)| step.settles()) {
        places.prompts = crate::revision::Prompts::of(&stories, &styles);
    }
    places.tracked = job.track.is_some();
    let signs = signs_of(&stories[..live]);
    let notes = notes_of(&stories, &changed, &files);
    let links = links_of(&stories[..live]);
    let mut bound = crate::bound::Bound::read(&stories[..live], &files);
    let counts = job.steps.iter().any(|(step, _)| step.counts());
    if counts {
        places.mark(&mut stories[..live], &job.steps);
    }
    let mut work = crate::graft::Work::default();
    /// Everything of the file that a change can add to.
    macro_rules! graft {
        () => {
            crate::graft::Graft {
                files: &files,
                order: &mut order,
                changed: &mut changed,
                stories: &mut stories,
                live: &mut live,
                work: std::mem::take(&mut work),
                deadline: bounds.deadline,
            }
        };
    }
    let mut troubles = Vec::new();
    if let Some((fill, path)) = &job.fill {
        let scope =
            Scope::new(fill.data, fill.lang, *fill.limits, bounds.deadline).map_err(|fault| {
                one(Trouble {
                    path: path.clone(),
                    message: fault.0,
                    hint: fault.1,
                })
            })?;
        let mut filler = Filler {
            scope,
            path: path.clone(),
            troubles: Vec::new(),
            budget: bounds.max_nodes,
            bytes: room,
            place: "",
            deadline: bounds.deadline,
            ticks: 0,
            stopped: false,
            filled: 0,
            // Far above the numbers Word gives.
            next_id: 0x4000_0000,
            images: Vec::new(),
            copies: crate::copies::Copies::default(),
            merge: crate::merge::Merge::new(fill.lang),
        };
        let mut seen = false;
        // Where the data has values for the mail merge fields of the file,
        // they are filled as well. A file that has nothing else is told
        // what is missing.
        let mut columns = Vec::new();
        for story in &stories[..live] {
            crate::merge::columns(&story.root, &mut columns);
        }
        let mut repeated = BTreeSet::new();
        if columns.iter().any(|c| c.contains('.')) {
            for story in &stories[..live] {
                crate::merge::repeated(&story.root, &mut repeated);
            }
        }
        let mut names = crate::merge::Names::new(fill.data, repeated);
        let settings = graft!().related("settings").ok().flatten();
        if let Some(settings) = settings.and_then(|name| files.get(&name))
            && let Ok(settings) = xml::parse_bytes(settings, limits())
        {
            crate::merge::mapped(&settings, &mut names.map);
            filler.merge.read(&settings);
        }
        if let Some(list) = fill.records {
            let rows = filler.scope.entries(list).and_then(|rows| {
                let texts: String = stories[..live].iter().map(|s| said(&s.root)).collect();
                filler.merge.take(rows, &texts)
            });
            rows.map_err(|fault| {
                one(Trouble {
                    path: format!("{}/records", path.trim_end_matches("/fill")),
                    message: fault.0,
                    hint: fault.1,
                })
            })?;
            names.read(&filler.merge);
            crate::merge::letters::pages_of_each(&mut stories[..live], &filler.merge);
        }
        let known = columns.iter().any(|c| names.knows(c));
        if known
            || !columns.is_empty() && drawn.is_empty() && !stories[..live].iter().any(|s| s.braces)
        {
            seen = true;
            for story in stories.iter_mut().take(live) {
                let mut found = Vec::new();
                story.braces |=
                    crate::merge::open(&mut story.root, &names, &mut filler.merge, &mut found);
                for trouble in found {
                    filler.trouble(trouble);
                }
                let mut left = Vec::new();
                crate::merge::codes(&story.root, &mut left);
                if filler.troubles.is_empty() && !left.is_empty() {
                    filler.trouble(Trouble::hint(
                        format!("the mail merge field \"{}\" is put together in a way that cannot be filled", shorten(&left[0])),
                        "write a placeholder in its place, in Word",
                    ));
                }
            }
        }
        // Comments stand outside of what is changed otherwise.
        let comments = graft!().related(crate::docx::rel::COMMENTS).ok().flatten();
        let comments = stories
            .iter()
            .position(|s| Some(&s.name) == comments.as_ref());
        let answers = graft!()
            .related(crate::docx::rel::COMMENTS_EXTENDED)
            .ok()
            .flatten();
        let read = |name: &str, changed: &BTreeMap<String, Vec<u8>>| {
            let data = changed.get(name).or_else(|| files.get(name))?;
            xml::parse_bytes(data, limits()).ok()
        };
        let mut threads = answers.and_then(|name| Some((read(&name, &changed)?, name)));
        if let Some((root, _)) = &threads {
            filler.copies.read_answers(root);
        }
        // Notes and comments are filled with the text they belong to: with
        // the values of the entry, if it stands in a part that repeats.
        let is_note = |story: &Story| {
            matches!(
                story.root.name.as_str(),
                "w:footnotes" | "w:endnotes" | "w:comments"
            )
        };
        for (i, story) in stories.iter_mut().enumerate() {
            if is_note(story) && (i < live || Some(i) == comments) {
                if story.braces {
                    join_everywhere(&mut story.root);
                }
                filler.copies.read(i, &story.root);
            }
        }
        let mut drawn: Vec<String> = drawn.iter().map(|(name, _)| name.clone()).collect();
        {
            let mut graft = graft!();
            let found = filler.copies.read_charts(&mut graft, &drawn);
            work = std::mem::take(&mut graft.work);
            found.map_err(one)?;
        }
        for (i, story) in stories.iter_mut().enumerate().take(live) {
            if !story.braces || filler.stopped || is_note(story) {
                continue;
            }
            join_everywhere(&mut story.root);
            let any = holds_tags(&story.root);
            if let Some(trouble) = left_over(&story.root) {
                filler.trouble(trouble);
            }
            // Headers are written anew for every record.
            if any && filler.merge.has_records() && i > 0 {
                seen = true;
                continue;
            }
            if any {
                seen = true;
                story.touched = true;
                filler.place = match story.root.name.as_str() {
                    "w:hdr" => " (in a header)",
                    "w:ftr" => " (in a footer)",
                    _ => "",
                };
                filler.copies.story = i;
                fill_story(&mut filler, &mut story.root);
            }
        }
        let left = signs_of(&stories[..live]);
        for (i, story) in stories.iter_mut().enumerate() {
            if !is_note(story) || i >= live && Some(i) != comments || filler.stopped {
                continue;
            }
            let mut any = crate::copies::settle_notes(&mut filler, &mut story.root, &signs, &left);
            if story.braces && holds_tags(&story.root) {
                any = true;
                if let Some(trouble) = left_over(&story.root) {
                    filler.trouble(trouble);
                }
                filler.place = match story.root.name.as_str() {
                    "w:footnotes" => " (in a footnote)",
                    "w:endnotes" => " (in an endnote)",
                    _ => " (in a comment)",
                };
                filler.copies.story = i;
                fill_story(&mut filler, &mut story.root);
            }
            crate::copies::unmark(&mut story.root);
            if !any {
                continue;
            }
            seen = true;
            story.touched = true;
            if i >= live {
                let mut text = String::from(xml::DECLARATION);
                story.root.write(&mut text);
                changed.insert(story.name.clone(), text.into_bytes());
            }
        }
        if let Some((root, name)) = &mut threads
            && crate::copies::settle_threads(&mut filler, root)
        {
            let mut text = String::from(xml::DECLARATION);
            root.write(&mut text);
            changed.insert(name.clone(), text.into_bytes());
        }
        if filler.merge.has_records() && !filler.stopped {
            let mut graft = graft!();
            let done = crate::merge::letters::settle_margins(&mut graft, &mut filler);
            work = std::mem::take(&mut graft.work);
            if let Err(trouble) = done {
                filler.trouble(trouble);
            }
        }
        for story in &mut stories {
            crate::merge::part_paragraphs(&mut story.root);
        }
        for story in stories.iter_mut().take(live) {
            if story.touched {
                crate::copies::unmark(&mut story.root);
            }
            // What came into the code of a field from the data is looked
            // at like the file itself.
            if filler.troubles.is_empty()
                && let Err(trouble) = check_fields(&story.root, false, false)
            {
                filler.trouble(trouble);
            }
        }
        if !drawn.is_empty() && !filler.stopped {
            seen = true;
            let shared = crate::charting::shared_books(&files);
            let mut graft = graft!();
            let copied = crate::copies::settle_charts(&mut graft, &mut filler, &mut drawn, &shared);
            if let Err(trouble) = copied {
                filler.trouble(trouble);
            }
            for part in &drawn {
                if let Err(trouble) = crate::charting::fill(&mut graft, part, &mut filler, &shared)
                {
                    filler.trouble(trouble);
                }
            }
            work = std::mem::take(&mut graft.work);
        }
        if !seen {
            troubles.push(
                Trouble::hint(
                    "the file has no placeholders to fill",
                    "write placeholders such as {{ name }} into the text of the file, in Word; or leave out \"fill\"",
                )
                .at(&filler.path),
            );
        }
        for name in &filler.images {
            match finder(name) {
                Ok(file) => filled_images.push(crate::imagery::New {
                    file,
                    fallback: None,
                }),
                Err((message, hint)) => filler.troubles.push(Trouble {
                    path: path.clone(),
                    message: format!("a picture of the file cannot be filled: {message}"),
                    hint,
                }),
            }
        }
        troubles.extend(filler.troubles);
    }
    if troubles.is_empty() && !filled_images.is_empty() {
        let mut graft = graft!();
        crate::imagery::fill(&mut graft, &filled_images).map_err(one)?;
        work = std::mem::take(&mut graft.work);
    }
    // New content gets its styles, lists, pictures and notes before it is
    // put in its place.
    let mut captions = BTreeSet::new();
    let mut brought_marks: BTreeSet<String> = BTreeSet::new();
    let mut headings = BTreeMap::new();
    if job.steps.iter().any(|(step, _)| step.moves()) {
        let graft = graft!();
        let levels =
            crate::registers::Levels::of(graft.styles().as_ref(), graft.numbering().as_ref());
        headings.clone_from(levels.of_headings());
        work = graft.work;
        if let Some(document) = stories.first_mut() {
            captions = crate::graft::steady_captions(&mut document.root, &headings);
        }
    }
    if let Some(new) = job.new
        && troubles.is_empty()
    {
        let mut graft = graft!();
        // Pictures and links belong to the part they stand in.
        let mut targets = Vec::new();
        let mut asked = Vec::new();
        for (step, path) in &job.steps {
            if let Some((piece, at)) = Places::target(step, &graft.stories[..*graft.live]) {
                if targets.len() <= piece {
                    targets.resize(piece + 1, 0);
                    asked.resize(piece + 1, "");
                }
                targets[piece] = at;
                asked[piece] = path;
            }
        }
        let taken = graft.take(new, &targets).map_err(|(piece, trouble)| {
            let path = piece.and_then(|i| asked.get(i)).copied();
            one(trouble.at(path.unwrap_or_default()))
        })?;
        work = std::mem::take(&mut graft.work);
        places.targets = targets;
        for node in taken.pieces.iter().flatten() {
            if let Node::Element(e) = node {
                let marks = e.descendants("w:ins").into_iter();
                let marks = marks.chain(e.descendants("w:del"));
                brought_marks.extend(marks.filter_map(|m| m.attr("w:id")).map(str::to_owned));
            }
        }
        bound = crate::bound::Bound::join(bound, &taken.pieces, &files, &changed);
        places.pieces = taken.pieces;
        captions.extend(taken.captions);
    }
    // What the lists of the file are made from, as it is before the changes.
    let listed = if job.steps.iter().any(|(step, _)| step.moves()) {
        let graft = graft!();
        let levels =
            crate::registers::Levels::of(graft.styles().as_ref(), graft.numbering().as_ref());
        let root = graft.stories.first().map(|s| &s.root);
        let listed = root.map(|root| crate::registers::Listed::of(root, &levels));
        work = graft.work;
        listed
    } else {
        None
    };
    // Then the other changes, in their order: what the data brought is
    // changed as well.
    let mut replacer = Replacer::new(job, bounds);
    let mut exchange = 0;
    // The text as it was, for what is shown as tracked. Accepting and
    // rejecting comes first and is no change of its own.
    let mut before: Option<Vec<Element>> = None;
    for (step, path) in &job.steps {
        if !step.settles() {
            places.settled(&mut stories[..live]);
        }
        if job.track.is_some() && before.is_none() && !step.settles() {
            let mut next = 0;
            before = Some(
                stories
                    .iter_mut()
                    .take(live)
                    .map(|story| {
                        crate::revision::name_all(&mut story.root, &mut next);
                        story.root.clone()
                    })
                    .collect(),
            );
        }
        if troubles.len() >= MAX_TROUBLES {
            break;
        }
        if late() {
            troubles.push(Trouble::new("changing the file takes too long").at(path));
            break;
        }
        match step {
            Step::Replace(_) => {
                replacer.current = exchange;
                exchange += 1;
                for story in stories.iter_mut().take(live) {
                    story.touched |= replacer.story(&mut story.root);
                }
            }
            other if other.image().is_some() => {
                let mut graft = graft!();
                if let Some((part, which, file, how)) = other.image()
                    && let Some(new) = job.images.get(file)
                {
                    let done = part
                        .map(|p| p.find(&graft.stories[..*graft.live]))
                        .transpose()
                        .and_then(|at| crate::imagery::exchange(&mut graft, which, at, new, how));
                    if let Err(trouble) = done {
                        troubles.push(trouble.at(path));
                    }
                }
                work = std::mem::take(&mut graft.work);
            }
            other if other.chart().is_some() => {
                let mut graft = graft!();
                let told = graft.work.said.len();
                if let Some((part, which, new)) = other.chart() {
                    let done = part
                        .map(|p| p.find(&graft.stories[..*graft.live]))
                        .transpose()
                        .and_then(|at| crate::charting::exchange(&mut graft, which, at, new));
                    if let Err(trouble) = done {
                        troubles.push(trouble.at(path));
                    }
                }
                work = std::mem::take(&mut graft.work);
                for said in &mut work.said[told..] {
                    said.path.clone_from(path);
                }
            }
            other => {
                if let Err(trouble) = places.apply(other, &mut stories[..live]) {
                    troubles.push(trouble.at(path));
                }
            }
        }
    }
    places.settled(&mut stories[..live]);
    troubles.extend(replacer.troubles());
    if !troubles.is_empty() {
        troubles.truncate(MAX_TROUBLES);
        return Err(troubles);
    }
    let mut said = taken.told();
    {
        let mut graft = graft!();
        graft.finish();
        said.append(&mut graft.work.said);
    }
    if counts {
        places.tidy(&mut stories[..live]);
    }
    if job.new.is_some() || listed.is_some() {
        let mut graft = graft!();
        let levels =
            crate::registers::Levels::of(graft.styles().as_ref(), graft.numbering().as_ref());
        let mut document = graft
            .stories
            .first_mut()
            .map(|s| std::mem::take(&mut s.root))
            .unwrap_or_default();
        let mut fit = || -> Result<(), Trouble> {
            if crate::pages::any(&document) {
                let had = graft.even_pages(false)?;
                let mut even = had;
                let mut blanks: [Option<String>; 2] = [None, None];
                crate::pages::settle(&mut document, &mut even, &mut |footer| {
                    if let Some(id) = &blanks[usize::from(footer)] {
                        return Ok(id.clone());
                    }
                    let id = graft.blank_margin(footer)?;
                    blanks[usize::from(footer)] = Some(id.clone());
                    Ok(id)
                })?;
                if even && !had {
                    graft.even_pages(true)?;
                }
            }
            crate::registers::chapters(&mut document, &levels);
            crate::registers::marks(&mut document, levels.names());
            headings.clone_from(levels.of_headings());
            // Those of the file are written anew, if what they list is
            // another now.
            let old = listed
                .as_ref()
                .is_some_and(|before| *before != crate::registers::Listed::of(&document, &levels));
            for list in crate::registers::fill(&mut document, &levels, &captions, old)? {
                if list == "pages" {
                    graft.work.said.push(Trouble::hint(
                        "a table of contents of the file has new lines, which have no page numbers until Word fills them in",
                        crate::warnings::FILL_IN,
                    ));
                    continue;
                }
                graft.work.said.push(Trouble::hint(
                    match list {
                        "index" => "the new index is empty: no term is marked in the file",
                        _ => "the new list is empty: the file has nothing it could list",
                    },
                    match list {
                        "index" => "mark terms with {\"type\": \"index_entry\", \"text\": \"…\"}, or in Word",
                        _ => "a table of contents lists headings; with \"target\" it lists the figures of one kind",
                    },
                ));
            }
            Ok(())
        };
        let done = fit();
        if let Some(before) = &listed {
            let now = crate::registers::Listed::of(&document, &levels);
            now.refresh(before, &mut document);
        }
        if let Some(story) = graft.stories.first_mut() {
            story.root = document;
        }
        // Captions in notes and boxes leave it to Word which heading it is.
        if job.new.is_some() {
            for story in graft.stories.iter_mut() {
                crate::template::each_mut(&mut story.root, &mut |e| {
                    e.attrs.retain(|(k, _)| k != crate::docx::body::WITHIN);
                });
            }
        }
        graft.finish();
        said.append(&mut graft.work.said);
        done.map_err(one)?;
    }
    // New content may bring tracked changes of its own.
    let into: BTreeSet<usize> = places.targets.iter().copied().collect();
    for document in stories
        .iter_mut()
        .enumerate()
        .filter(|(i, _)| !brought_marks.is_empty() && into.contains(i))
        .map(|(_, story)| story)
    {
        let used: BTreeSet<u32> = {
            let mut used = BTreeSet::new();
            let mut stack = vec![&document.root];
            while let Some(e) = stack.pop() {
                used.extend(e.attr("w:id").and_then(|v| v.trim().parse::<u32>().ok()));
                stack.extend(e.elements());
            }
            used
        };
        let mut last = 0;
        // Only marks that came with it: those of others stay where they are.
        let ours = |m: &Element| m.attr("w:id").is_some_and(|id| brought_marks.contains(id));
        crate::revision::steady_ends(&mut document.root, &ours, &mut || {
            last += 1;
            while used.contains(&last) {
                last += 1;
            }
            last
        });
    }
    if let Some(bound) = bound {
        bound
            .keep(&mut stories[..live], &mut changed, &mut |bytes| {
                places.charge(8, bytes)
            })
            .map_err(one)?;
    }
    if let Some((author, date)) = &job.track
        && let Some(before) = before
    {
        let mut pen =
            crate::revision::Pen::new(author, date.as_deref(), &stories, &before, bounds.deadline);
        let mut before = before;
        for (story, old) in stories.iter_mut().zip(&mut before) {
            if story.touched {
                crate::places::unmark(old);
                pen.story(old, &mut story.root).map_err(one)?;
            }
            crate::revision::unname(&mut story.root);
        }
        let shown = before.len();
        crate::revision::own_numbers(&mut stories[..shown], &before);
    }
    let lost: BTreeSet<(&str, String)> = {
        let left = signs_of(&stories[..live]);
        // Those the file had, and those that came and went again.
        let came = notes_of(&stories, &changed, &files);
        let all = signs.iter().chain(came.difference(&notes));
        all.filter(|s| !left.contains(s)).cloned().collect()
    };
    let mut lost_links = BTreeSet::new();
    if !lost.is_empty() {
        lost_links = leave_nothing(&lost, &mut stories, live, &files, &mut changed).map_err(one)?;
    }
    // Numbers the changes may have moved, and what shows them elsewhere.
    let mut recounted = false;
    if !captions.is_empty()
        && let Some(document) = stories.first_mut()
    {
        recounted = crate::graft::count_captions(&mut document.root, &captions, &headings);
    }
    if recounted || job.steps.iter().any(|(step, _)| step.moves()) {
        for story in stories.iter_mut().take(live) {
            story.touched |= crate::graft::refresh(&mut story.root, recounted);
        }
    }
    lost_links.extend({
        let left = links_of(&stories[..live]);
        let came = links_brought(&stories[..live], &files, &changed).map_err(one)?;
        let all = links.union(&came);
        all.filter(|l| !left.contains(l))
            .cloned()
            .collect::<Vec<_>>()
    });
    for story in stories.into_iter().take(live) {
        if story.touched {
            let mut text = String::from(xml::DECLARATION);
            story.root.write(&mut text);
            changed.insert(story.name, text.into_bytes());
        }
    }

    let gone = leave_no_parts(&lost_links, &files, &mut changed).map_err(one)?;
    order.retain(|name| !gone.contains(name));

    let mut zip = ZipWriter::new();
    zip.max_bytes = bounds.max_bytes;
    let large = |e: String| one(Trouble::hint(e, "give less data, or change a smaller file"));
    for name in &order {
        if let Some(data) = changed.get(name).or_else(|| files.get(name)) {
            zip.add(name, data).map_err(large)?;
        }
    }
    Ok((zip.finish().map_err(large)?, said))
}

/// The signs of notes and comments in the text, with their numbers.
fn signs_of(stories: &[Story]) -> BTreeSet<(&'static str, String)> {
    let mut out = BTreeSet::new();
    for story in stories {
        let mut stack = vec![&story.root];
        while let Some(e) = stack.pop() {
            let kind = match e.name.as_str() {
                "w:footnoteReference" => "w:footnote",
                "w:endnoteReference" => "w:endnote",
                "w:commentReference" => "w:comment",
                _ => {
                    stack.extend(e.elements());
                    continue;
                }
            };
            if let Some(id) = e.attr("w:id") {
                out.insert((kind, id.trim().to_owned()));
            }
        }
    }
    out
}

/// The notes and comments that are there, whether a sign in the text leads
/// to them or not.
fn notes_of(
    stories: &[Story],
    changed: &BTreeMap<String, Vec<u8>>,
    files: &BTreeMap<String, Vec<u8>>,
) -> BTreeSet<(&'static str, String)> {
    fn read(root: &Element, out: &mut BTreeSet<(&'static str, String)>) {
        for e in root.elements() {
            let kind = match e.name.as_str() {
                "w:footnote" => "w:footnote",
                "w:endnote" => "w:endnote",
                "w:comment" => "w:comment",
                _ => continue,
            };
            if e.attr("w:type").is_none_or(|t| t == "normal")
                && let Some(id) = e.attr("w:id")
            {
                out.insert((kind, id.trim().to_owned()));
            }
        }
    }
    let mut out = BTreeSet::new();
    for story in stories {
        match story.root.name.as_str() {
            "w:footnotes" | "w:endnotes" => read(&story.root, &mut out),
            // New comments are written at once.
            "w:comments" => {
                let data = changed.get(&story.name).or_else(|| files.get(&story.name));
                if let Some(root) = data.and_then(|d| xml::parse_bytes(d, limits()).ok()) {
                    read(&root, &mut out);
                }
            }
            _ => {}
        }
    }
    out
}

/// The relationships that were added to the texts and that only a sign in
/// the text can use: pictures, charts and links.
fn links_brought(
    stories: &[Story],
    files: &BTreeMap<String, Vec<u8>>,
    changed: &BTreeMap<String, Vec<u8>>,
) -> Result<BTreeSet<(String, String)>, Trouble> {
    let mut out = BTreeSet::new();
    for story in stories {
        let rels = rels_name(&story.name);
        let Some(now) = changed.get(&rels) else {
            continue;
        };
        let read = |data: &[u8]| {
            xml::parse_bytes(data, limits())
                .map_err(|_| Trouble::new("the relationships of the file cannot be read"))
        };
        let had = files.get(&rels).map(|data| read(data)).transpose()?;
        let had: BTreeSet<&str> = had
            .iter()
            .flat_map(Element::elements)
            .filter_map(|e| e.attr("Id"))
            .collect();
        for e in read(now)?.elements() {
            let kind = e.attr("Type").and_then(|t| t.rsplit('/').next());
            if let Some(id) = e.attr("Id").filter(|id| !had.contains(id))
                && matches!(kind, Some("image" | "hyperlink" | "chart" | "chartEx"))
            {
                out.insert((story.name.clone(), id.to_owned()));
            }
        }
    }
    Ok(out)
}

/// The name of the part with the relationships of a part.
fn rels_name(part: &str) -> String {
    let (folder, file) = part.rsplit_once('/').unwrap_or(("", part));
    if folder.is_empty() {
        format!("_rels/{file}.rels")
    } else {
        format!("{folder}/_rels/{file}.rels")
    }
}

/// The relationships the texts use, by the name of the part.
fn links_of(stories: &[Story]) -> BTreeSet<(String, String)> {
    let mut out = BTreeSet::new();
    for story in stories {
        links_in(&story.name, &story.root, &mut out);
    }
    out
}

fn links_in(name: &str, root: &Element, out: &mut BTreeSet<(String, String)>) {
    let mut stack = vec![root];
    while let Some(e) = stack.pop() {
        for (key, value) in &e.attrs {
            if (key.starts_with("r:") || key == "o:relid") && !value.is_empty() {
                out.insert((name.to_owned(), value.clone()));
            }
        }
        stack.extend(e.elements());
    }
}

/// The name of a part as another may be told from it by: some programs
/// write signs in a name as their numbers, or the wrong stroke between the
/// folders, and the case says nothing.
fn plain_name(name: &str) -> String {
    let bytes = name.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let code = (bytes[i] == b'%')
            .then(|| bytes.get(i + 1..i + 3))
            .flatten()
            .and_then(|d| std::str::from_utf8(d).ok())
            .filter(|d| d.chars().all(|c| c.is_ascii_hexdigit()))
            .and_then(|d| u8::from_str_radix(d, 16).ok());
        match code {
            Some(code) => {
                out.push(code);
                i += 3;
            }
            None => {
                out.push(if bytes[i] == b'\\' { b'/' } else { bytes[i] });
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).to_lowercase()
}

/// The names of the parts, to be found by how others write them.
struct Names {
    /// As they are, but for the case.
    exact: BTreeMap<String, String>,
    /// With the signs that are written as numbers.
    plain: BTreeMap<String, String>,
}

impl Names {
    fn of<'n>(names: impl Iterator<Item = &'n String> + Clone) -> Self {
        Self {
            exact: names
                .clone()
                .map(|n| (n.replace('\\', "/").to_lowercase(), n.clone()))
                .collect(),
            plain: names.map(|n| (plain_name(n), n.clone())).collect(),
        }
    }

    /// The part somebody calls so: the one with this very name comes first.
    fn find(&self, name: &str) -> Option<&str> {
        let plain = plain_name(name);
        self.exact
            .get(&name.replace('\\', "/").to_lowercase())
            .or_else(|| self.exact.get(&plain))
            .or_else(|| self.plain.get(&plain))
            .map(String::as_str)
    }
}

/// Takes out the relationships no text uses any more, and gives the names
/// of the parts that nothing points at then: the pictures and charts of
/// what was removed. Word would not show them, but they would still be in
/// the file.
fn leave_no_parts(
    lost: &BTreeSet<(String, String)>,
    files: &BTreeMap<String, Vec<u8>>,
    changed: &mut BTreeMap<String, Vec<u8>>,
) -> Result<BTreeSet<String>, Trouble> {
    let mut gone = BTreeSet::new();
    if lost.is_empty() {
        return Ok(gone);
    }
    let failed = |_| Trouble::new("the relationships of the file cannot be read");
    let names = Names::of(files.keys().chain(changed.keys()));
    // Every part that has relationships, with where they lead.
    let mut all: BTreeMap<String, Element> = BTreeMap::new();
    for name in files.keys().chain(changed.keys()) {
        if name.ends_with(".rels") && !all.contains_key(name) {
            let data = changed.get(name).or_else(|| files.get(name));
            let root = xml::parse_bytes(data.map_or(&[][..], Vec::as_slice), limits());
            all.insert(name.clone(), root.map_err(failed)?);
        }
    }
    let leads = |rels: &str, e: &Element| -> Option<String> {
        if e.attr("TargetMode")
            .is_some_and(|m| m.eq_ignore_ascii_case("external"))
        {
            return None;
        }
        // Those of the package itself belong to no part.
        let target = e.attr("Target")?;
        let from = source_of(rels).unwrap_or_default();
        let target = resolve(&from.replace('\\', "/"), &target.replace('\\', "/"))?;
        Some(names.find(&target).map_or(target, str::to_owned))
    };
    let mut users: BTreeMap<String, usize> = BTreeMap::new();
    for (rels, root) in &all {
        for target in root.elements().filter_map(|e| leads(rels, e)) {
            *users.entry(target).or_default() += 1;
        }
    }
    let mut left: Vec<String> = Vec::new();
    let mut free = |target: String, left: &mut Vec<String>| {
        if let Some(count) = users.get_mut(&target) {
            *count = count.saturating_sub(1);
            if *count == 0 {
                left.push(target);
            }
        }
    };
    let mut cut = BTreeSet::new();
    let mut by_part: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    for (part, id) in lost {
        by_part.entry(part).or_default().insert(id);
    }
    for (part, ids) in by_part {
        let rels = rels_name(part);
        let Some(root) = all.get_mut(&rels) else {
            continue;
        };
        root.children.retain(|n| match n {
            Node::Element(e) if e.attr("Id").is_some_and(|id| ids.contains(id)) => {
                if let Some(target) = leads(&rels, e) {
                    free(target, &mut left);
                }
                cut.insert(rels.clone());
                false
            }
            _ => true,
        });
    }
    while let Some(name) = left.pop() {
        if !files.contains_key(&name) && !changed.contains_key(&name) {
            continue;
        }
        let rels = rels_name(&name);
        if let Some(root) = all.remove(&rels) {
            for target in root.elements().filter_map(|e| leads(&rels, e)) {
                free(target, &mut left);
            }
            cut.remove(&rels);
            gone.insert(rels);
        }
        gone.insert(name);
    }
    for rels in cut {
        if let Some(root) = all.get(&rels) {
            let mut text = String::from(xml::DECLARATION);
            root.write(&mut text);
            changed.insert(rels, text.into_bytes());
        }
    }
    const TYPES: &str = "[Content_Types].xml";
    if !gone.is_empty()
        && let Some(data) = changed.get(TYPES).or_else(|| files.get(TYPES))
    {
        let mut root = xml::parse_bytes(data, limits()).map_err(failed)?;
        root.children.retain(|n| match n {
            Node::Element(e) => !e
                .attr("PartName")
                .and_then(|p| names.find(p.trim().trim_start_matches(['/', '\\'])))
                .is_some_and(|name| gone.contains(name)),
            Node::Text(_) => true,
        });
        let mut text = String::from(xml::DECLARATION);
        root.write(&mut text);
        changed.insert(TYPES.into(), text.into_bytes());
    }
    Ok(gone)
}

/// Takes out the notes and comments whose sign went with the text it stood
/// in. Word shows them no more, but whoever opens the package could read
/// them. Gives the relationships that only these comments used.
fn leave_nothing(
    lost: &BTreeSet<(&str, String)>,
    stories: &mut [Story],
    live: usize,
    files: &BTreeMap<String, Vec<u8>>,
    changed: &mut BTreeMap<String, Vec<u8>>,
) -> Result<BTreeSet<(String, String)>, Trouble> {
    let mut links = BTreeSet::new();
    // What the paragraphs of the comments were known by elsewhere.
    let mut known = BTreeSet::new();
    let drop = |root: &mut Element| {
        let before = root.children.len();
        root.children.retain(|n| match n {
            Node::Element(e) => {
                let id = e.attr("w:id").unwrap_or_default().trim();
                let kind = ["w:footnote", "w:endnote", "w:comment"]
                    .into_iter()
                    .find(|k| *k == e.name);
                e.attr("w:type").is_some_and(|t| t != "normal")
                    || !kind.is_some_and(|k| lost.contains(&(k, id.to_owned())))
            }
            Node::Text(_) => true,
        });
        before != root.children.len()
    };
    for (i, story) in stories.iter_mut().enumerate() {
        match story.root.name.as_str() {
            "w:footnotes" | "w:endnotes" if i < live => story.touched |= drop(&mut story.root),
            // Comments are only looked at, and new ones are in there
            // already.
            "w:comments" => {
                let Some(data) = changed.get(&story.name).or_else(|| files.get(&story.name)) else {
                    continue;
                };
                let mut root = xml::parse_bytes(data, limits())
                    .map_err(|_| Trouble::new("the comments of the file cannot be read"))?;
                let mut before = BTreeSet::new();
                links_in(&story.name, &root, &mut before);
                let ids = paragraph_ids(&root);
                if drop(&mut root) {
                    let mut left = BTreeSet::new();
                    links_in(&story.name, &root, &mut left);
                    links.extend(before.difference(&left).cloned());
                    let left = paragraph_ids(&root);
                    known.extend(ids.difference(&left).cloned());
                    let mut text = String::from(xml::DECLARATION);
                    root.write(&mut text);
                    changed.insert(story.name.clone(), text.into_bytes());
                }
            }
            _ => {}
        }
    }
    if !known.is_empty() {
        forget_comments(known, files, changed)?;
    }
    Ok(links)
}

/// The numbers by which other parts know the paragraphs of comments.
fn paragraph_ids(root: &Element) -> BTreeSet<String> {
    root.descendants("w:p")
        .into_iter()
        .filter_map(|p| Some(p.attr("w14:paraId")?.to_ascii_uppercase()))
        .collect()
}

/// Takes comments out of the parts that say more about them: which are
/// done, which answer others, when they were written.
fn forget_comments(
    mut known: BTreeSet<String>,
    files: &BTreeMap<String, Vec<u8>>,
    changed: &mut BTreeMap<String, Vec<u8>>,
) -> Result<(), Trouble> {
    let ending = |e: &Element, key: &str| {
        e.attrs
            .iter()
            .find(|(k, _)| k.rsplit(':').next() == Some(key))
            .map(|(_, v)| v.to_ascii_uppercase())
    };
    // The last of the parts knows the comments by the numbers the one
    // before it gives them.
    for kind in ["commentsEx", "commentsIds", "commentsExtensible"] {
        let names: BTreeSet<String> = files
            .keys()
            .chain(changed.keys())
            .filter(|n| {
                let file = n.rsplit('/').next().unwrap_or(n).to_ascii_lowercase();
                file.starts_with("comments") && file.ends_with(".xml")
            })
            .cloned()
            .collect();
        for name in names {
            let Some(data) = changed.get(&name).or_else(|| files.get(&name)) else {
                continue;
            };
            let mut root = xml::parse_bytes(data, limits())
                .map_err(|_| Trouble::new("the comments of the file cannot be read"))?;
            if root.name.rsplit(':').next() != Some(kind) {
                continue;
            }
            let before = root.children.len();
            let mut more = Vec::new();
            root.children.retain(|n| {
                let Node::Element(e) = n else { return true };
                let is = |key| ending(e, key).is_some_and(|id| known.contains(&id));
                let goes = if kind == "commentsExtensible" {
                    is("durableId")
                } else {
                    is("paraId")
                };
                if goes {
                    more.extend(ending(e, "durableId"));
                }
                !goes
            });
            if root.children.len() == before {
                continue;
            }
            // An answer to a comment that went stands on its own.
            for e in root.children.iter_mut().filter_map(crate::places::el_mut) {
                e.attrs.retain(|(k, v)| {
                    k.rsplit(':').next() != Some("paraIdParent")
                        || !known.contains(&v.to_ascii_uppercase())
                });
            }
            known.extend(more);
            let mut text = String::from(xml::DECLARATION);
            root.write(&mut text);
            changed.insert(name, text.into_bytes());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tags_are_found_and_read() {
        let found = find_tags(
            "a {{x}} b {{#each list as it index n}}{{ it.a | number:2 }}{{/each}} {{#if not no}}{{/if}} \\{{",
        );
        let kinds: Vec<Kind> = found
            .iter()
            .map(|(_, t)| t.as_ref().unwrap().kind)
            .collect();
        assert_eq!(
            kinds,
            [
                Kind::Value,
                Kind::Each,
                Kind::Value,
                Kind::Close,
                Kind::If,
                Kind::Close,
                Kind::Braces
            ]
        );
        let each = found[1].1.as_ref().unwrap();
        assert_eq!(
            (
                each.name.as_str(),
                each.entry.as_str(),
                each.index.as_deref()
            ),
            ("list", "it", Some("n"))
        );
        assert_eq!(found[2].1.as_ref().unwrap().name, "it.a | number:2");
        assert_eq!(found[4].1.as_ref().unwrap().name, "not no");
        let plain = parse_tag("#each a.b").unwrap();
        assert_eq!((plain.name.as_str(), plain.entry.as_str()), ("a.b", "item"));
        // What is no placeholder.
        for odd in [
            "{{}}",
            "{{#each}}",
            "{{#each a as 1x}}",
            "{{#if}}",
            "{{/a}}",
            "{{#x y}}",
            "{{open",
        ] {
            assert!(find_tags(odd)[0].1.is_none(), "{odd}");
        }
        // One brace too many: the inner pair is the placeholder.
        let odd = find_tags("{{{x}}}");
        assert_eq!(odd.len(), 2);
        assert!(odd[0].1.is_none() && odd[1].1.is_some());
        assert!(find_tags("no braces { } here").is_empty());
    }

    #[test]
    fn a_placeholder_cut_into_pieces_is_joined() {
        let mut p = xml::parse(
            r#"<w:p xmlns:w="x"><w:r><w:t>Dear {</w:t></w:r><w:r><w:t>{na</w:t></w:r><w:r><w:t>me}</w:t></w:r><w:r><w:t>}, hello {{x}}</w:t></w:r></w:p>"#,
            XmlLimits::default(),
        )
        .unwrap();
        join_split_tags(&mut p);
        let mut found = Vec::new();
        texts(&p, &mut found);
        assert_eq!(found, ["Dear {{name}}", "", "", ", hello {{x}}"]);
    }
}
