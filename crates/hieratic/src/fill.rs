//! Fills the placeholders of an existing Word file with data and leaves
//! everything else in the file as it is.
//!
//! A placeholder is written into the text of the file, in Word, between
//! two pairs of braces:
//!
//! - `{{name}}` is replaced by a value.
//! - `{{#name}}` … `{{/name}}` is a part that is repeated for every entry
//!   of a list, kept or left out for true and false, and entered for an
//!   object.
//! - `{{^name}}` … `{{/name}}` is a part that is kept where the value is
//!   false, empty or an empty list.
//!
//! The start and the end of a part stand in the same paragraph, or in the
//! same table (the part is then whole rows), or each in a paragraph of
//! its own (the part is then everything between the two).
//!
//! The file is treated as hostile: it is refused if it loads something
//! from outside, holds macros, or holds a field that loads or runs
//! something. Parts of the file without a placeholder are copied byte for
//! byte.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::Value;

use crate::template::{rels_of, resolve, usual_prefixes};
use crate::xml::{self, Element, Node, XmlLimits};
use crate::zip::{self, ZipLimits, ZipWriter};

const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
/// The most characters the name in a placeholder has.
const MAX_NAME: usize = 100;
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
pub struct FillLimits {
    /// The most elements the filled parts may have together.
    pub max_nodes: usize,
    /// The most bytes the file written may have, unpacked.
    pub max_bytes: usize,
    /// When to give up.
    pub deadline: Option<std::time::Instant>,
}

/// Something that keeps a file from being filled.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Trouble {
    /// What is wrong.
    pub message: String,
    /// What to do about it.
    pub hint: Option<String>,
}

impl Trouble {
    fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            hint: None,
        }
    }

    fn hint(message: impl Into<String>, hint: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            hint: Some(hint.into()),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Value,
    Open,
    Inverted,
    Close,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Tag {
    kind: Kind,
    name: String,
}

impl Tag {
    fn is_section(&self) -> bool {
        self.kind != Kind::Value
    }

    fn shown(&self) -> String {
        let sign = match self.kind {
            Kind::Value => "",
            Kind::Open => "#",
            Kind::Inverted => "^",
            Kind::Close => "/",
        };
        format!("{{{{{sign}{}}}}}", self.name)
    }
}

/// Reads what stands between the braces.
fn parse_tag(inner: &str) -> Option<Tag> {
    let inner = inner.trim();
    let (kind, name) = match inner.chars().next()? {
        '#' => (Kind::Open, &inner[1..]),
        '^' => (Kind::Inverted, &inner[1..]),
        '/' => (Kind::Close, &inner[1..]),
        _ => (Kind::Value, inner),
    };
    let name = name.trim();
    let fine = !name.is_empty()
        && name.chars().count() <= MAX_NAME
        && name
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | '.' | '@'))
        && (name == "." || !name.split('.').any(str::is_empty));
    fine.then(|| Tag {
        kind,
        name: name.to_owned(),
    })
}

/// The placeholders of a text: where each stands, and what it says, or
/// `None` where braces hold something that is no placeholder.
fn find_tags(text: &str) -> Vec<(std::ops::Range<usize>, Option<Tag>)> {
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(at) = text[from..].find("{{") {
        let start = from + at;
        let Some(len) = text[start + 2..].find("}}") else {
            out.push((start..text.len(), None));
            break;
        };
        let inner = &text[start + 2..start + 2 + len];
        // One brace too many in front: the inner pair is the placeholder.
        if inner.starts_with('{') {
            out.push((start..start + 1, None));
            from = start + 1;
            continue;
        }
        // A pair that is opened again before it ends holds no name.
        if let Some(again) = inner.rfind("{{") {
            out.push((start..start + 2, None));
            from = start + 2 + again;
            continue;
        }
        let end = start + 2 + len + 2;
        out.push((start..end, parse_tag(inner)));
        from = end;
    }
    out
}

fn shorten(text: &str) -> String {
    let mut out: String = text.chars().take(60).collect();
    if text.chars().count() > 60 {
        out.push('…');
    }
    out
}

/// The text of a `w:t`.
fn text_of(t: &Element) -> String {
    t.children
        .iter()
        .filter_map(|n| match n {
            Node::Text(s) => Some(s.as_str()),
            Node::Element(_) => None,
        })
        .collect()
}

fn set_text(t: &mut Element, text: String) {
    t.children = vec![Node::Text(text)];
    t.attrs.retain(|(k, _)| k != "xml:space");
    t.attrs.push(("xml:space".into(), "preserve".into()));
}

fn new_text(text: &str) -> Node {
    Node::Element(Element {
        name: "w:t".into(),
        attrs: vec![("xml:space".into(), "preserve".into())],
        children: vec![Node::Text(text.to_owned())],
    })
}

fn empty(name: &str) -> Node {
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
    let drawn = ["w:drawing", "w:pict", "w:object"]
        .iter()
        .any(|name| !p.descendants(name).is_empty());
    (alone && !drawn).then(|| tag.clone())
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

fn count_nodes(nodes: &[Node]) -> usize {
    let mut n = 0;
    let mut stack: Vec<&Node> = nodes.iter().collect();
    while let Some(node) = stack.pop() {
        n += 1;
        if let Node::Element(e) = node {
            stack.extend(e.children.iter());
        }
    }
    n
}

/// One piece of a paragraph: something to keep, or the start or end of a
/// part.
#[derive(Debug, Clone)]
enum Item {
    Node(Node),
    Open(Tag),
    Close(Tag),
}

/// One level of the data a part was entered with.
#[derive(Clone, Copy)]
struct Frame<'d> {
    value: &'d Value,
    /// For an entry of a list: its place, from 0, and how many there are.
    place: Option<(usize, usize)>,
}

struct Filler<'d> {
    scopes: Vec<Frame<'d>>,
    troubles: Vec<Trouble>,
    budget: usize,
    deadline: Option<std::time::Instant>,
    ticks: u32,
    stopped: bool,
    /// How many placeholders were filled.
    filled: usize,
    /// The names at the top of the data, for hints.
    names: Vec<String>,
    /// Names that were looked for in vain, each reported once.
    missed: std::collections::BTreeSet<String>,
    /// The next number for a bookmark or a drawing in a part that is
    /// written a second time.
    next_id: u32,
}

impl<'d> Filler<'d> {
    fn trouble(&mut self, trouble: Trouble) {
        if self.troubles.len() < MAX_TROUBLES && !self.troubles.contains(&trouble) {
            self.troubles.push(trouble);
        }
    }

    /// Counts work done; stops everything when it is too much or takes
    /// too long.
    fn charge(&mut self, nodes: usize) -> bool {
        if self.stopped {
            return false;
        }
        self.ticks = self.ticks.wrapping_add(1);
        if self.ticks.is_multiple_of(256)
            && self
                .deadline
                .is_some_and(|d| std::time::Instant::now() >= d)
        {
            self.stopped = true;
            self.trouble(Trouble::new("filling the file takes too long"));
            return false;
        }
        if nodes > self.budget {
            self.stopped = true;
            self.trouble(Trouble::hint(
                "the filled file would be too large",
                "give fewer entries in the lists of \"data\"",
            ));
            return false;
        }
        self.budget -= nodes;
        true
    }

    fn lookup(&self, name: &str) -> Option<&'d Value> {
        if name == "." {
            return self.scopes.last().map(|f| f.value);
        }
        let mut parts = name.split('.');
        let first = parts.next()?;
        let mut found = self
            .scopes
            .iter()
            .rev()
            .find_map(|f| f.value.as_object()?.get(first))?;
        for part in parts {
            found = found.as_object()?.get(part)?;
        }
        Some(found)
    }

    /// What a list tells about the entry that is being written.
    fn place(&self, name: &str) -> Option<Value> {
        let (at, of) = self.scopes.iter().rev().find_map(|f| f.place)?;
        match name {
            "@index" => Some(Value::from(at + 1)),
            "@first" => Some(Value::from(at == 0)),
            "@last" => Some(Value::from(at + 1 == of)),
            _ => None,
        }
    }

    fn missing(&mut self, tag: &Tag) {
        if !self.missed.insert(tag.name.clone()) {
            return;
        }
        let known: Vec<&str> = self.names.iter().map(String::as_str).collect();
        let hint = if tag.name.starts_with('@') {
            Some(
                "\"@index\", \"@first\" and \"@last\" are known inside a part that repeats a list"
                    .to_owned(),
            )
        } else {
            crate::decode::closest(&tag.name, known.iter().copied())
                .map(|near| {
                    format!(
                        "did you mean \"{near}\"? The name is the same in the file and in \"data\""
                    )
                })
                .or_else(|| {
                    Some("add it to \"data\", or remove the placeholder from the file".to_owned())
                })
        };
        self.trouble(Trouble {
            message: format!(
                "the file has the placeholder {} but \"data\" has no \"{}\"",
                tag.shown(),
                tag.name
            ),
            hint,
        });
    }

    /// The text a value stands for.
    fn value_text(&mut self, tag: &Tag) -> String {
        let owned;
        let value = match self.lookup(&tag.name) {
            Some(v) => v,
            None => match self.place(&tag.name) {
                Some(v) => {
                    owned = v;
                    &owned
                }
                None => {
                    self.missing(tag);
                    return String::new();
                }
            },
        };
        self.filled += 1;
        match value {
            Value::String(s) => s.replace("\r\n", "\n").replace('\r', "\n"),
            Value::Number(n) => n.to_string(),
            Value::Null => String::new(),
            Value::Bool(_) => {
                self.trouble(Trouble::hint(
                    format!(
                        "\"{}\" is true or false, which is no text for {}",
                        tag.name,
                        tag.shown()
                    ),
                    format!(
                        "give a text, or use it as a condition: {{{{#{0}}}}} … {{{{/{0}}}}}",
                        tag.name
                    ),
                ));
                String::new()
            }
            Value::Array(_) | Value::Object(_) => {
                self.trouble(Trouble::hint(
                    format!(
                        "\"{}\" is a list or an object, which is no text for {}",
                        tag.name,
                        tag.shown()
                    ),
                    format!(
                        "enter it with {{{{#{0}}}}} … {{{{/{0}}}}} and name what is inside",
                        tag.name
                    ),
                ));
                String::new()
            }
        }
    }

    /// How often a part is written, and with what data each time.
    fn rounds(&mut self, tag: &Tag) -> Vec<Option<Frame<'d>>> {
        let owned;
        let value: &Value = match self.lookup(&tag.name) {
            Some(v) => v,
            None => match self.place(&tag.name) {
                Some(v) => {
                    owned = v;
                    // A place in a list is true or false.
                    let on = owned.as_bool().unwrap_or(true);
                    self.filled += 1;
                    return if on != (tag.kind == Kind::Inverted) {
                        vec![None]
                    } else {
                        Vec::new()
                    };
                }
                None => {
                    self.missing(tag);
                    return Vec::new();
                }
            },
        };
        self.filled += 1;
        let empty = match value {
            Value::Null | Value::Bool(false) => true,
            Value::String(s) => s.is_empty(),
            Value::Array(a) => a.is_empty(),
            _ => false,
        };
        if tag.kind == Kind::Inverted {
            return if empty { vec![None] } else { Vec::new() };
        }
        match value {
            _ if empty => Vec::new(),
            Value::Array(items) => items
                .iter()
                .enumerate()
                .map(|(i, value)| {
                    Some(Frame {
                        value,
                        place: Some((i, items.len())),
                    })
                })
                .collect(),
            Value::Object(_) => vec![Some(Frame { value, place: None })],
            _ => vec![None],
        }
    }

    /// Runs `body` once for every round of a part.
    fn each_round<T: Clone>(
        &mut self,
        tag: &Tag,
        inner: &[T],
        size: usize,
        mut body: impl FnMut(&mut Self, Vec<T>) -> Vec<Node>,
    ) -> Vec<Node> {
        let mut out = Vec::new();
        for (round, frame) in self.rounds(tag).into_iter().enumerate() {
            if !self.charge(size + 1) {
                break;
            }
            let mut written = if let Some(frame) = frame {
                self.scopes.push(frame);
                let written = body(self, inner.to_vec());
                self.scopes.pop();
                written
            } else {
                body(self, inner.to_vec())
            };
            // What must be there only once gets a name of its own in
            // every further copy.
            if round > 0 {
                self.renumber(&mut written, tag);
            }
            out.extend(written);
        }
        out
    }

    /// Gives the bookmarks and drawings of a copy numbers and names of
    /// their own, and refuses what cannot be there twice.
    fn renumber(&mut self, nodes: &mut [Node], tag: &Tag) {
        let mut ids: BTreeMap<String, String> = BTreeMap::new();
        let mut stack: Vec<&mut Node> = nodes.iter_mut().collect();
        let mut twice = None;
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
                "w:footnoteReference" | "w:endnoteReference" => twice = Some("a footnote"),
                "w:commentRangeStart" | "w:commentRangeEnd" | "w:commentReference" => {
                    twice = Some("a comment");
                }
                _ => {}
            }
            e.attrs
                .retain(|(key, _)| key != "w14:paraId" && key != "w14:textId");
            let mut children: Vec<&mut Node> = e.children.iter_mut().collect();
            children.reverse();
            stack.extend(children);
        }
        if let Some(what) = twice {
            self.trouble(Trouble::hint(
                format!(
                    "the part {} holds {what}, and it is written more than once",
                    tag.shown()
                ),
                format!("move {what} out of the part, or give the part one entry"),
            ));
        }
    }

    // -- Blocks -------------------------------------------------------------

    /// Fills what stands in a body, a cell, a header, a footer, a note or
    /// a text box.
    fn blocks(&mut self, children: Vec<Node>) -> Vec<Node> {
        let mut out = Vec::with_capacity(children.len());
        let mut i = 0;
        while i < children.len() {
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
                "w:p" => match sole_tag(e) {
                    Some(tag) if tag.kind == Kind::Close => {
                        self.trouble(Trouble::hint(
                            format!("{} ends a part that was not started", tag.shown()),
                            format!("put {{{{#{}}}}} in front of the part", tag.name),
                        ));
                        i += 1;
                    }
                    Some(tag) => {
                        // The end: a paragraph of its own further down.
                        let mut depth = 0usize;
                        let mut end = None;
                        for (j, later) in children.iter().enumerate().skip(i + 1) {
                            let Node::Element(later) = later else {
                                continue;
                            };
                            if later.name != "w:p" {
                                continue;
                            }
                            match sole_tag(later) {
                                Some(t) if t.kind == Kind::Close => {
                                    if depth == 0 {
                                        end = Some((j, t));
                                        break;
                                    }
                                    depth -= 1;
                                }
                                Some(_) => depth += 1,
                                None => {}
                            }
                        }
                        match end {
                            Some((j, close)) if close.name == tag.name => {
                                let inner = &children[i + 1..j];
                                let size = count_nodes(inner);
                                out.extend(self.each_round(&tag, inner, size, Self::blocks));
                                i = j + 1;
                            }
                            Some((j, close)) => {
                                self.mismatch(&tag, &close);
                                i = j + 1;
                            }
                            None => {
                                self.unclosed(&tag);
                                i += 1;
                            }
                        }
                    }
                    None => {
                        // A paragraph that holds nothing but parts, all
                        // of which were left out, goes with them. The
                        // last block stays: a table cell ends with a
                        // paragraph.
                        let last = !children[i + 1..]
                            .iter()
                            .any(|n| matches!(n, Node::Element(l) if l.name != "w:sectPr"));
                        let only_parts = !last && only_parts(e);
                        let filled = self.paragraph(e.clone());
                        if !(only_parts && is_bare(&filled)) {
                            out.push(Node::Element(filled));
                        }
                        i += 1;
                    }
                },
                "w:tbl" => {
                    out.push(Node::Element(self.table(e.clone())));
                    i += 1;
                }
                _ => {
                    out.push(Node::Element(self.other(e.clone())));
                    i += 1;
                }
            }
        }
        out
    }

    fn unclosed(&mut self, tag: &Tag) {
        self.trouble(Trouble::hint(
            format!("{} starts a part that does not end", tag.shown()),
            format!(
                "put {{{{/{}}}}} behind the part: in the same paragraph, in the same table, or, if the start is a paragraph of its own, in a paragraph of its own",
                tag.name
            ),
        ));
    }

    fn mismatch(&mut self, open: &Tag, close: &Tag) {
        self.trouble(Trouble::hint(
            format!("{} is ended by {}", open.shown(), close.shown()),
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
        let children = std::mem::take(&mut e.children);
        e.children = if holds_blocks {
            self.blocks(children)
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
        e
    }

    fn table(&mut self, mut table: Element) -> Element {
        let children = std::mem::take(&mut table.children);
        let mut out = Vec::with_capacity(children.len());
        let mut i = 0;
        while i < children.len() {
            let row = match &children[i] {
                Node::Element(e) if e.name == "w:tr" => e,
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
            let mut depth = 0usize;
            let mut end = None;
            'rows: for (j, later) in children.iter().enumerate().skip(i) {
                let Node::Element(later) = later else {
                    continue;
                };
                if later.name != "w:tr" {
                    continue;
                }
                let mut tags = Vec::new();
                section_tags(later, &mut 0, &mut tags);
                let skip = usize::from(j == i);
                for (k, (_, t)) in tags.iter().enumerate().skip(skip) {
                    if t.kind == Kind::Close {
                        if depth == 0 {
                            end = Some((j, t.clone(), k + 1 == tags.len()));
                            break 'rows;
                        }
                        depth -= 1;
                    } else {
                        depth += 1;
                    }
                }
            }
            match end {
                Some((j, close, true)) if close.name == tag.name => {
                    let mut rows: Vec<Node> = children[i..=j].to_vec();
                    if let Some(Node::Element(first)) = rows.first_mut() {
                        strip_tag(first, false);
                    }
                    if let Some(Node::Element(last)) = rows.last_mut() {
                        strip_tag(last, true);
                    }
                    let size = count_nodes(&rows);
                    out.extend(self.each_round(&tag, &rows, size, |filler, rows| {
                        rows.into_iter()
                            .map(|n| match n {
                                Node::Element(row) if row.name == "w:tr" => {
                                    Node::Element(filler.row(row))
                                }
                                other => other,
                            })
                            .collect()
                    }));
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
        table.children = out;
        table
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
        if !self.charge(1) {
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
        let mut out = Vec::with_capacity(items.len());
        let mut i = 0;
        while i < items.len() {
            match &items[i] {
                Item::Node(node) => {
                    out.push(self.inline_node(node.clone()));
                    i += 1;
                }
                Item::Close(tag) => {
                    self.trouble(Trouble::hint(
                        format!("{} ends a part that was not started", tag.shown()),
                        format!(
                            "put {{{{#{}}}}} in front of the part: in the same paragraph, in the same table, or each of the two in a paragraph of its own",
                            tag.name
                        ),
                    ));
                    i += 1;
                }
                Item::Open(tag) => {
                    let mut depth = 0usize;
                    let mut end = None;
                    for (j, later) in items.iter().enumerate().skip(i + 1) {
                        match later {
                            Item::Open(_) => depth += 1,
                            Item::Close(t) => {
                                if depth == 0 {
                                    end = Some((j, t));
                                    break;
                                }
                                depth -= 1;
                            }
                            Item::Node(_) => {}
                        }
                    }
                    match end {
                        Some((j, close)) if close.name == tag.name => {
                            let inner = &items[i + 1..j];
                            let size = inner.len();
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
            "w:hyperlink" | "w:ins" | "w:del" | "w:smartTag" | "w:fldSimple" | "w:sdtContent"
            | "w:customXml" | "w:dir" | "w:bdo" | "w:moveFrom" | "w:moveTo" => {
                let children = std::mem::take(&mut e.children);
                e.children = self.inline(children);
                Node::Element(e)
            }
            "w:sdt" => {
                let children = std::mem::take(&mut e.children);
                e.children = children.into_iter().map(|n| self.inline_node(n)).collect();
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
                            // Starts and ends of parts were taken out
                            // before; what is left has no place here.
                            Some(tag) => {
                                self.unclosed(&tag);
                            }
                            None => {
                                self.trouble(Trouble::hint(
                                    format!(
                                        "the file has braces that are no placeholder: {}",
                                        shorten(&text[range.clone()])
                                    ),
                                    "a placeholder is a name between two pairs of braces, such as {{name}}; a name has letters, digits, \"_\", \"-\" and \".\"",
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
                Node::Element(other) => out.push(Node::Element(self.boxes(other))),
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
        let children = std::mem::take(&mut e.children);
        e.children = if e.name == "w:txbxContent" {
            self.blocks(children)
        } else {
            children
                .into_iter()
                .map(|n| match n {
                    Node::Element(c) => Node::Element(self.boxes(c)),
                    text => text,
                })
                .collect()
        };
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

/// The name of a field, in capital letters.
fn field_name(code: &str) -> String {
    code.trim_start()
        .chars()
        .take_while(|c| !c.is_whitespace() && *c != '\\' && *c != '"')
        .take(40)
        .collect::<String>()
        .to_ascii_uppercase()
}

/// Looks for fields that load or run something.
fn check_fields(root: &Element) -> Result<(), Trouble> {
    let refuse = |code: &str| -> Result<(), Trouble> {
        let name = field_name(code);
        if LOADING_FIELDS.contains(&name.as_str()) {
            return Err(Trouble::hint(
                format!("the file holds the field \"{name}\", which loads, runs or asks something"),
                "remove the field in Word, then fill the file",
            ));
        }
        Ok(())
    };
    let mut open: Vec<String> = Vec::new();
    let mut stack = vec![root];
    let mut order = Vec::new();
    while let Some(e) = stack.pop() {
        order.push(e);
        let kids: Vec<&Element> = e.elements().collect();
        stack.extend(kids.into_iter().rev());
    }
    for e in order {
        match e.name.as_str() {
            "w:fldSimple" => refuse(e.attr("w:instr").unwrap_or_default())?,
            "w:fldChar" => match e.attr("w:fldCharType") {
                Some("begin") => {
                    // A name made up by a field inside could be any name.
                    if open.last().is_some_and(|code| code.trim().is_empty()) {
                        return Err(Trouble::hint(
                            "the file holds a field whose name is worked out by another field",
                            "remove the field in Word, then fill the file",
                        ));
                    }
                    if open.len() < 64 {
                        open.push(String::new());
                    }
                }
                Some("separate" | "end") => {
                    if let Some(code) = open.pop() {
                        refuse(&code)?;
                        if e.attr("w:fldCharType") == Some("separate") {
                            // The result follows; the name is known.
                            open.push("=".into());
                        }
                    }
                }
                _ => {}
            },
            "w:instrText" | "w:delInstrText" => {
                if let Some(code) = open.last_mut()
                    && code.len() < 8192
                {
                    code.push_str(&e.text());
                }
            }
            _ => {}
        }
    }
    for code in open {
        refuse(&code)?;
    }
    Ok(())
}

/// Whether all the text of a paragraph stands inside parts: between
/// `{{#x}}` or `{{^x}}` and its end.
fn only_parts(p: &Element) -> bool {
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
            // A value outside every part.
            _ if depth == 0 => return false,
            _ => {}
        }
        at = range.end;
    }
    depth == 0 && parts > 0 && text[at..].trim().is_empty()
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
                    "store the linked pictures and objects in the file (in Word: break the links), then fill it",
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

fn limits() -> XmlLimits {
    XmlLimits {
        max_depth: 256,
        max_nodes: 2_000_000,
        max_attrs: 256,
    }
}

/// Fills the placeholders of the Word file `archive` with `data`.
pub fn fill(archive: &[u8], data: &Value, bounds: &FillLimits) -> Result<Vec<u8>, Vec<Trouble>> {
    let one = |trouble: Trouble| vec![trouble];
    if archive.starts_with(&[0xD0, 0xCF, 0x11, 0xE0]) {
        return Err(one(Trouble::hint(
            "the file is an old Word file (.doc) or is protected with a password",
            "save it as .docx without a password",
        )));
    }
    let entries = zip::read(
        archive,
        ZipLimits {
            max_entries: 5000,
            max_entry_bytes: 64 << 20,
            max_total_bytes: bounds.max_bytes.min(256 << 20),
        },
    )
    .map_err(|e| one(Trouble::new(format!("the file cannot be read: {e}"))))?;
    let mut order: Vec<String> = Vec::with_capacity(entries.len());
    let mut files: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    for entry in entries {
        if files.insert(entry.name.clone(), entry.data).is_none() {
            order.push(entry.name);
        }
    }
    let not_word = || one(Trouble::new("the file is not a Word document (.docx)"));
    let read_rels = |part: &str| {
        rels_of(&files, part)
            .map_err(|e| one(Trouble::new(format!("the file cannot be read: {e}"))))
    };
    let main = read_rels("")?
        .into_iter()
        .find(|r| r.kind.ends_with("/officeDocument") && !r.external)
        .and_then(|r| resolve("", &r.target))
        .ok_or_else(not_word)?;
    if !files.contains_key(&main) {
        return Err(not_word());
    }

    // What the file must not hold, since it is passed on as it is.
    for name in files.keys() {
        let lower = name.to_ascii_lowercase();
        if lower.contains("vbaproject") || lower.ends_with(".bin") && lower.contains("vba") {
            return Err(one(Trouble::hint(
                "the file holds macros",
                "save it in Word as .docx, which holds none",
            )));
        }
        if lower.starts_with("_xmlsignatures/") {
            return Err(one(Trouble::hint(
                "the file is signed, and filling it would break the signature",
                "fill a copy without the signature and sign it afterwards",
            )));
        }
    }
    let main_rels = read_rels(&main)?;
    let settings = main_rels
        .iter()
        .find(|r| r.kind.ends_with("/settings") && !r.external)
        .and_then(|r| resolve(&main, &r.target));
    let rels_names: Vec<String> = files
        .keys()
        .filter(|n| n.ends_with(".rels"))
        .cloned()
        .collect();
    let mut changed: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    // The web addresses each part may link to, by the name of the part.
    let mut addresses: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for name in &rels_names {
        let root = xml::parse_bytes(&files[name], limits()).map_err(|e| {
            one(Trouble::new(format!(
                "the file cannot be read: {name}: {e}"
            )))
        })?;
        let mut kept = root.clone();
        let mut dropped = false;
        kept.children.retain(|n| {
            let Node::Element(rel) = n else { return true };
            // The template a file was made from is named by its place
            // on the machine of its author. Word does without it.
            let attached = rel
                .attr("Type")
                .is_some_and(|t| t.ends_with("/attachedTemplate"));
            if attached {
                dropped = true;
            }
            !attached
        });
        for rel in kept.elements() {
            let external = rel
                .attr("TargetMode")
                .is_some_and(|m| m.eq_ignore_ascii_case("external"));
            let kind = rel.attr("Type").unwrap_or_default();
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
                    "store the linked pictures and objects in the file (in Word: break the links), then fill it",
                )));
            }
        }
        if dropped {
            let mut text = String::from(xml::DECLARATION);
            kept.write(&mut text);
            changed.insert(name.clone(), text.into_bytes());
        }
    }
    if let Some(settings) = &settings
        && let Some(bytes) = files.get(settings)
        && bytes.windows(16).any(|w| w == b"attachedTemplate")
    {
        let mut root = xml::parse_bytes(bytes, limits()).map_err(|e| {
            one(Trouble::new(format!(
                "the file cannot be read: {settings}: {e}"
            )))
        })?;
        root.children
            .retain(|n| !matches!(n, Node::Element(e) if e.name.ends_with(":attachedTemplate")));
        let mut text = String::from(xml::DECLARATION);
        root.write(&mut text);
        changed.insert(settings.clone(), text.into_bytes());
    }

    // A part that links to web addresses must use them as links. The
    // parts with text are looked at below.
    let reads_as_xml = |name: &str| {
        let lower = name.to_ascii_lowercase();
        lower.ends_with(".xml") || lower.ends_with(".vml")
    };
    for (name, ids) in &addresses {
        let Some(bytes) = files.get(name).filter(|_| reads_as_xml(name)) else {
            continue;
        };
        let root = xml::parse_bytes(bytes, limits()).map_err(|e| {
            one(Trouble::new(format!(
                "the file cannot be read: {name}: {e}"
            )))
        })?;
        if !usual_prefixes(&root) {
            return Err(one(odd_file()));
        }
        check_link_uses(&root, ids).map_err(one)?;
    }

    // The parts that hold text: the document, its headers, footers,
    // notes and comments. Comments are looked at and left as they are.
    let mut stories = vec![main.clone()];
    for rel in &main_rels {
        let story = ["/header", "/footer", "/footnotes", "/endnotes", "/comments"]
            .iter()
            .any(|ending| rel.kind.ends_with(ending));
        if story
            && !rel.external
            && let Some(name) = resolve(&main, &rel.target)
            && files.contains_key(&name)
            && !stories.contains(&name)
        {
            stories.push(name);
        }
    }
    let mut filler = Filler {
        scopes: vec![Frame {
            value: data,
            place: None,
        }],
        troubles: Vec::new(),
        budget: bounds.max_nodes,
        deadline: bounds.deadline,
        ticks: 0,
        stopped: false,
        filled: 0,
        names: data
            .as_object()
            .map(|o| o.keys().take(200).cloned().collect())
            .unwrap_or_default(),
        missed: BTreeSet::new(),
        // Far above the numbers Word gives.
        next_id: 0x4000_0000,
    };
    let mut seen = false;
    for name in &stories {
        let bytes = &files[name];
        let mut root = xml::parse_bytes(bytes, limits()).map_err(|e| {
            one(Trouble::new(format!(
                "the file cannot be read: {name}: {e}"
            )))
        })?;
        // The checks tell elements apart by the short names Word gives
        // its languages.
        if root.attr("xmlns:w") != Some(W) || !usual_prefixes(&root) {
            return Err(one(odd_file()));
        }
        check_fields(&root).map_err(one)?;
        if !bytes.contains(&b'{') || root.name == "w:comments" {
            continue;
        }
        join_everywhere(&mut root);
        let mut any = Vec::new();
        for t in root.descendants("w:t") {
            if text_of(t).contains("{{") {
                any.push(());
                break;
            }
        }
        if any.is_empty() {
            continue;
        }
        seen = true;
        let children = std::mem::take(&mut root.children);
        root.children = match root.name.as_str() {
            "w:document" => children
                .into_iter()
                .map(|n| match n {
                    Node::Element(mut body) if body.name == "w:body" => {
                        let inner = std::mem::take(&mut body.children);
                        body.children = filler.blocks(inner);
                        Node::Element(body)
                    }
                    other => other,
                })
                .collect(),
            "w:hdr" | "w:ftr" => filler.blocks(children),
            // Notes: each is a body of its own.
            _ => children
                .into_iter()
                .map(|n| match n {
                    Node::Element(mut note)
                        if matches!(note.name.as_str(), "w:footnote" | "w:endnote") =>
                    {
                        let inner = std::mem::take(&mut note.children);
                        note.children = filler.blocks(inner);
                        Node::Element(note)
                    }
                    other => other,
                })
                .collect(),
        };
        let mut text = String::from(xml::DECLARATION);
        root.write(&mut text);
        changed.insert(name.clone(), text.into_bytes());
    }
    if !filler.troubles.is_empty() {
        return Err(filler.troubles);
    }
    if !seen {
        return Err(one(Trouble::hint(
            "the file has no placeholders",
            "write placeholders such as {{name}} into the text of the file, in Word",
        )));
    }

    let mut zip = ZipWriter::new();
    zip.max_bytes = bounds.max_bytes;
    for name in &order {
        let data = changed.get(name).unwrap_or(&files[name]);
        zip.add(name, data).map_err(|e| one(Trouble::new(e)))?;
    }
    zip.finish().map_err(|e| one(Trouble::new(e)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tags_are_found_and_read() {
        let found = find_tags("a {{x}} b {{#list}}{{ . }}{{/list}} {{^no}}{{/no}}");
        let names: Vec<String> = found
            .iter()
            .map(|(_, t)| t.as_ref().unwrap().shown())
            .collect();
        assert_eq!(
            names,
            [
                "{{x}}",
                "{{#list}}",
                "{{.}}",
                "{{/list}}",
                "{{^no}}",
                "{{/no}}"
            ]
        );
        assert!(find_tags("{{a b}}")[0].1.is_none());
        assert!(find_tags("{{}}")[0].1.is_none());
        assert!(find_tags("{{a..b}}")[0].1.is_none());
        assert!(find_tags("{{open")[0].1.is_none());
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
