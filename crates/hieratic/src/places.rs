//! Changes that name a place in a Word file, and a look at the places a
//! file has.
//!
//! A place is a bookmark, a content control, a table with its rows, or a
//! block: a paragraph or a table of the text, counted from 1 in the order
//! they stand in the file as it was handed over. So that the numbers keep
//! their meaning while placeholders are filled and other changes are made,
//! every block and row is marked before anything happens, with an
//! attribute whose name cannot stand in XML. The marks are taken out
//! again before the file is written.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Value, json};

use crate::edit::{Trouble, empty, find_tags, new_text, shorten, text_of, weigh};
use crate::xml::{Element, Node};

/// The number of a block, on the block.
pub(crate) const BLOCK: &str = "\u{1}block";
/// The number of a table, on the table.
pub(crate) const TABLE: &str = "\u{1}table";
/// The number of a row, on the row.
pub(crate) const ROW: &str = "\u{1}row";
/// On a block in a field that goes over several paragraphs: "s" if the
/// field is open where it starts, "e" if it is where it ends.
const FIELD: &str = "\u{1}field";
/// On what was added: the number of the place it was added after.
const AFTER: &str = "\u{1}after";
/// The name of what stands where a block or a row was removed, so that
/// later changes still find the place.
pub(crate) const GONE: &str = "\u{1}gone";

/// The most characters of a text that `inspect` shows.
const SHOWN: usize = 80;
/// The most blocks, bookmarks, controls and placeholders `inspect` lists.
const LISTED: usize = 5000;
/// The most rows of one table `inspect` shows.
const ROWS_SHOWN: usize = 50;

/// One thing to do with a file, after its placeholders are filled.
#[derive(Debug, Clone, PartialEq)]
pub enum Step {
    /// Exchange texts, old for new.
    Replace(Vec<(String, String)>),
    /// New text between the two ends of a bookmark.
    Bookmark {
        /// The name of the bookmark.
        name: String,
        /// The new text.
        text: String,
    },
    /// New content for the content controls with a tag or a title.
    Control {
        /// The tag, or the title.
        name: String,
        /// The new text.
        text: Option<String>,
        /// Whether a checkbox is ticked.
        checked: Option<bool>,
    },
    /// New texts for the cells of a row.
    Cells {
        /// The table, from 1.
        table: usize,
        /// The row, from 1.
        row: usize,
        /// The texts by cell; `None` leaves a cell alone.
        cells: Vec<Option<String>>,
    },
    /// Takes a row out.
    RemoveRow {
        /// The table, from 1.
        table: usize,
        /// The row, from 1.
        row: usize,
    },
    /// New rows.
    AddRows {
        /// The table, from 1.
        table: usize,
        /// The row they go behind; 0 for the start, `None` for the end.
        after: Option<usize>,
        /// The texts of each row by cell.
        rows: Vec<Vec<Option<String>>>,
    },
    /// New text for a paragraph.
    BlockText {
        /// The block, from 1.
        block: usize,
        /// The new text.
        text: String,
    },
    /// Takes a paragraph or a table out.
    RemoveBlock {
        /// The block, from 1.
        block: usize,
    },
    /// New content, written as in a new document.
    Insert {
        /// Where it goes.
        anchor: Anchor,
        /// Which of the pieces of new content it is.
        piece: usize,
    },
    /// Another file for a picture.
    Image {
        /// Which picture.
        which: crate::imagery::Which,
        /// Which of the files of the request.
        file: usize,
        /// How it is fitted into the frame.
        fit: crate::imagery::Fit,
        /// The new alternative text.
        alt: Option<String>,
    },
    /// Other numbers or texts for a chart.
    Chart {
        /// Which chart.
        which: crate::imagery::Which,
        /// What it is to show.
        new: crate::charting::New,
    },
    /// Accepts or rejects tracked changes.
    Settle(crate::revision::Settle),
    /// A step in a header or a footer, whose blocks are counted on their
    /// own.
    In(Part, Box<Self>),
    /// New paragraphs.
    AddBlocks {
        /// The block they go behind; 0 for the start, `None` for the end.
        after: Option<usize>,
        /// The text of each, and the block it is to look like.
        paragraphs: Vec<(String, Option<usize>)>,
    },
}

/// A header or a footer of the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Part {
    /// Whether it is a footer.
    pub footer: bool,
    /// Which of them, from 1; `None` for the only one.
    pub number: Option<usize>,
}

impl Part {
    /// Reads "header 2" or "footer".
    pub fn parse(text: &str) -> Option<Self> {
        let (word, number) = match text.split_once(' ') {
            Some((word, number)) => {
                let digits = number.bytes().all(|b| b.is_ascii_digit());
                let number: usize = number.parse().ok().filter(|n| *n > 0 && digits)?;
                (word, Some(number))
            }
            None => (text, None),
        };
        let footer = match word {
            "header" => false,
            "footer" => true,
            _ => return None,
        };
        Some(Self { footer, number })
    }

    fn word(self) -> &'static str {
        if self.footer { "footer" } else { "header" }
    }

    /// Which of the parts with text it is.
    pub(crate) fn find(self, stories: &[Story]) -> Result<usize, Trouble> {
        let word = self.word();
        let all: Vec<usize> = stories
            .iter()
            .enumerate()
            .filter(|(_, s)| story_kind(&s.root) == word)
            .map(|(i, _)| i)
            .collect();
        match (self.number, all.as_slice()) {
            (_, []) => Err(Trouble::hint(
                format!("the file has no {word}"),
                format!("make one in Word (Insert, {word}); it can be empty"),
            )),
            (None, [one]) => Ok(*one),
            (None, all) => Err(Trouble::hint(
                format!("the file has {} {word}s", all.len()),
                format!(
                    "say which: \"in\": \"{word} 1\"; \"hieratic inspect\" lists them with the pages they stand on"
                ),
            )),
            (Some(n), all) => all.get(n - 1).copied().ok_or_else(|| {
                Trouble::hint(
                    format!("there is no {word} {n}: the file has {}", all.len()),
                    "\"hieratic inspect\" lists them with the pages they stand on",
                )
            }),
        }
    }
}

/// Where new content goes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Anchor {
    /// Into a cell of a table, in place of what stands there: the table,
    /// the row and the cell, from 1.
    Cell(usize, usize, usize),
    /// Behind a block; 0 for the start, `None` for the end.
    After(Option<usize>),
    /// In place of a block.
    Block(usize),
    /// In place of the paragraphs a bookmark is around.
    Bookmark(String),
    /// Into a content control around paragraphs.
    Control(String),
}

impl Step {
    /// Whether the step names a block, a table or a row by its number.
    pub fn counts(&self) -> bool {
        if let Self::In(_, step) = self {
            return step.counts();
        }
        !matches!(
            self,
            Self::Replace(_)
                | Self::Settle(crate::revision::Settle { block: None, .. })
                | Self::Image {
                    which: crate::imagery::Which::Name(_),
                    ..
                }
                | Self::Chart {
                    which: crate::imagery::Which::Name(_),
                    ..
                }
                | Self::Bookmark { .. }
                | Self::Control { .. }
                | Self::Insert {
                    anchor: Anchor::Bookmark(_) | Anchor::Control(_),
                    ..
                }
        )
    }

    /// Whether the step brings or takes whole paragraphs, tables or rows,
    /// so that what comes behind gets other numbers and pages.
    pub fn moves(&self) -> bool {
        if let Self::In(_, step) = self {
            return step.moves();
        }
        !matches!(
            self,
            Self::Replace(_)
                | Self::Image { .. }
                | Self::Chart { .. }
                | Self::Bookmark { .. }
                | Self::Control { .. }
                | Self::Cells { .. }
                | Self::BlockText { .. }
        )
    }

    /// What a step says about a chart: the part it names, which chart, and
    /// what it is to show.
    pub(crate) fn chart(
        &self,
    ) -> Option<(Option<Part>, &crate::imagery::Which, &crate::charting::New)> {
        match self {
            Self::In(part, step) => {
                let (_, which, new) = step.chart()?;
                Some((Some(*part), which, new))
            }
            Self::Chart { which, new } => Some((None, which, new)),
            _ => None,
        }
    }

    /// What a step says about another file for a picture: the part it
    /// names, which picture, which file, and how it is shown.
    #[allow(clippy::type_complexity)]
    pub(crate) fn image(
        &self,
    ) -> Option<(
        Option<Part>,
        &crate::imagery::Which,
        usize,
        (crate::imagery::Fit, Option<&str>),
    )> {
        match self {
            Self::In(part, step) => {
                let (_, which, file, how) = step.image()?;
                Some((Some(*part), which, file, how))
            }
            Self::Image {
                which,
                file,
                fit,
                alt,
            } => Some((None, which, *file, (*fit, alt.as_deref()))),
            _ => None,
        }
    }

    /// Whether the step puts new content into the file.
    pub fn inserts(&self) -> bool {
        match self {
            Self::In(_, step) => step.inserts(),
            Self::Insert { .. } => true,
            _ => false,
        }
    }

    /// Whether the step accepts or rejects tracked changes.
    pub fn settles(&self) -> bool {
        match self {
            Self::In(_, step) => step.settles(),
            Self::Settle(_) => true,
            _ => false,
        }
    }
}

/// A part of the file that holds text.
pub(crate) struct Story {
    /// The name of the part in the package.
    pub name: String,
    /// What the part holds.
    pub root: Element,
    /// Whether anything in it was changed.
    pub touched: bool,
    /// Whether the part may hold placeholders.
    pub braces: bool,
}

pub(crate) fn el(node: &Node) -> Option<&Element> {
    match node {
        Node::Element(e) => Some(e),
        Node::Text(_) => None,
    }
}

pub(crate) fn el_mut(node: &mut Node) -> Option<&mut Element> {
    match node {
        Node::Element(e) => Some(e),
        Node::Text(_) => None,
    }
}

pub(crate) fn child_mut<'a>(e: &'a mut Element, name: &str) -> Option<&'a mut Element> {
    e.children
        .iter_mut()
        .filter_map(el_mut)
        .find(|c| c.name == name)
}

/// The `w:val` of a child.
pub(crate) fn val<'a>(e: &'a Element, child: &str) -> Option<&'a str> {
    e.child(child)?.attr("w:val")
}

/// What may stand around blocks, rows and cells without being one.
pub(crate) fn wrapper(name: &str) -> bool {
    matches!(name, "w:sdt" | "w:sdtContent" | "w:customXml")
}

pub(crate) fn set_attr(e: &mut Element, key: &str, value: String) {
    e.attrs.retain(|(k, _)| k != key);
    e.attrs.push((key.to_owned(), value));
}

/// How many fields are open behind an element, if `open` are in front.
fn fields_open(e: &Element, mut open: i64) -> i64 {
    for mark in e.descendants("w:fldChar") {
        match mark.attr("w:fldCharType") {
            Some("begin") => open += 1,
            Some("end") => open -= 1,
            _ => {}
        }
    }
    open
}

/// Numbers the blocks below `e`, and the rows of its tables. `open` counts
/// the fields that go on from one to the next.
fn mark_blocks(e: &mut Element, block: &mut usize, table: &mut usize, open: &mut i64) {
    for child in e.children.iter_mut().filter_map(el_mut) {
        let before = *open > 0;
        match child.name.as_str() {
            "w:p" => {
                *block += 1;
                set_attr(child, BLOCK, block.to_string());
                *open = fields_open(child, *open);
            }
            "w:tbl" => {
                *block += 1;
                *table += 1;
                set_attr(child, BLOCK, block.to_string());
                set_attr(child, TABLE, table.to_string());
                let mut row = 0;
                mark_rows(child, &mut row);
                *open = fields_open(child, *open);
            }
            name if wrapper(name) => mark_blocks(child, block, table, open),
            _ => continue,
        }
        let mut sides = String::new();
        if before {
            sides.push('s');
        }
        if *open > 0 {
            sides.push('e');
        }
        if !sides.is_empty() {
            set_attr(child, FIELD, sides);
        }
    }
}

fn mark_rows(e: &mut Element, row: &mut usize) {
    for child in e.children.iter_mut().filter_map(el_mut) {
        match child.name.as_str() {
            "w:tr" => {
                *row += 1;
                set_attr(child, ROW, row.to_string());
            }
            name if wrapper(name) => mark_rows(child, row),
            _ => {}
        }
    }
}

/// Numbers the blocks of a document.
pub(crate) fn mark(root: &mut Element) {
    if let Some(list) = blocks_mut(root) {
        mark_blocks(list, &mut 0, &mut 0, &mut 0);
    }
}

/// What holds the blocks of a part that are numbered: the body of the
/// document, or a header or a footer itself.
fn blocks_mut(root: &mut Element) -> Option<&mut Element> {
    match root.name.as_str() {
        "w:document" => child_mut(root, "w:body"),
        "w:hdr" | "w:ftr" => Some(root),
        _ => None,
    }
}

pub(crate) fn blocks_of(root: &Element) -> Option<&Element> {
    match root.name.as_str() {
        "w:document" => root.child("w:body"),
        "w:hdr" | "w:ftr" => Some(root),
        _ => None,
    }
}

/// The number of a block that was numbered.
pub(crate) fn number_of(e: &Element) -> Option<usize> {
    e.attr(BLOCK)?.parse().ok()
}

/// Whether all that stood in a content control was taken out. An empty
/// one is of no use, and Word may not like it.
fn emptied(e: &Element) -> bool {
    matches!(e.name.as_str(), "w:sdt" | "w:customXml" | "w:sdtContent") && {
        let mut inner = e
            .elements()
            .filter(|c| !matches!(c.name.as_str(), "w:sdtPr" | "w:sdtEndPr" | "w:customXmlPr"))
            .peekable();
        inner.peek().is_some() && inner.all(|c| c.name == GONE || emptied(c))
    }
}

/// Takes the marks out again, and what stands for removed places.
pub(crate) fn unmark(root: &mut Element) {
    let mut stack = vec![root];
    while let Some(e) = stack.pop() {
        e.attrs
            .retain(|(k, _)| !k.starts_with('\u{1}') || k == crate::revision::SAME);
        e.children
            .retain(|n| !matches!(n, Node::Element(c) if emptied(c)));
        e.children
            .retain(|n| !matches!(n, Node::Element(c) if c.name == GONE));
        stack.extend(e.children.iter_mut().filter_map(el_mut));
    }
}

/// Where the elements with a mark stand below `e`, as the way down to
/// each.
fn find(e: &Element, key: &str, value: &str, path: &mut Vec<usize>, out: &mut Vec<Vec<usize>>) {
    for (i, child) in e.children.iter().enumerate() {
        let Some(child) = el(child) else { continue };
        path.push(i);
        if child.attr(key) == Some(value) {
            out.push(path.clone());
        } else if wrapper(&child.name) {
            find(child, key, value, path, out);
        }
        path.pop();
    }
}

/// The element at the end of a way down.
pub(crate) fn at<'a>(root: &'a Element, path: &[usize]) -> Option<&'a Element> {
    let mut e = root;
    for &i in path {
        e = el(e.children.get(i)?)?;
    }
    Some(e)
}

pub(crate) fn at_mut<'a>(root: &'a mut Element, path: &[usize]) -> Option<&'a mut Element> {
    let mut e = root;
    for &i in path {
        e = el_mut(e.children.get_mut(i)?)?;
    }
    Some(e)
}

/// The list an element stands in, and its place there.
fn slot<'a>(root: &'a mut Element, path: &[usize]) -> Option<(&'a mut Vec<Node>, usize)> {
    let (last, parents) = path.split_last()?;
    let parent = at_mut(root, parents)?;
    (*last < parent.children.len()).then_some((&mut parent.children, *last))
}

/// What a new text would wipe out, if anything.
pub(crate) fn more_than_text(e: &Element) -> Option<&'static str> {
    let mut stack: Vec<&Element> = e.elements().collect();
    while let Some(e) = stack.pop() {
        let what = match e.name.as_str() {
            // How things look says nothing about what they hold.
            "w:pPr" | "w:rPr" | "w:tcPr" | "w:trPr" | "w:tblPr" | "w:sdtPr" => continue,
            "w:drawing" | "w:pict" | "w:object" | "mc:AlternateContent" | "ve:AlternateContent" => {
                "a picture or an object"
            }
            "w:footnoteReference" | "w:endnoteReference" => "a footnote or an endnote",
            "w:commentRangeStart" | "w:commentRangeEnd" | "w:commentReference" => "a comment",
            "w:fldChar" | "w:fldSimple" | "w:instrText" => "a field",
            "w:ins" | "w:del" | "w:moveFrom" | "w:moveTo" => "a tracked change",
            "w:sdt" => "a content control",
            "w:hyperlink" => "a link",
            "w:tbl" => "a table",
            "w:br" if matches!(e.attr("w:type"), Some("page" | "column")) => {
                "a page break or a column break"
            }
            "w:sectPr" => "a section break",
            "w:sym" => "a symbol",
            "w:ruby" => "a reading aid",
            "w:delText" => "deleted text",
            name if name.starts_with("m:") => "a formula",
            name if is_mark(name) => continue,
            name if name.contains("Range") => "the start or the end of a marked range",
            "w:p"
            | "w:r"
            | "w:t"
            | "w:tab"
            | "w:ptab"
            | "w:br"
            | "w:cr"
            | "w:noBreakHyphen"
            | "w:softHyphen"
            | "w:lastRenderedPageBreak"
            | "w:proofErr"
            | "w:smartTag"
            | "w:smartTagPr"
            | "w:customXml"
            | "w:customXmlPr"
            | "w:bdo"
            | "w:dir" => {
                if e.name == "w:p"
                    && e.child("w:pPr")
                        .is_some_and(|p| p.child("w:sectPr").is_some())
                {
                    return Some("a section break");
                }
                stack.extend(e.elements());
                continue;
            }
            _ => "more than plain text",
        };
        return Some(what);
    }
    None
}

/// A mark between pieces of text that says where something starts or
/// ends. A new text leaves it there.
pub(crate) fn is_mark(name: &str) -> bool {
    matches!(
        name,
        "w:bookmarkStart" | "w:bookmarkEnd" | "w:permStart" | "w:permEnd"
    )
}

/// A new piece of text in place of what `old` holds, with the marks that
/// stood in it: those before all of the old text stay before the new one,
/// those behind it behind.
///
/// Marks in the middle of the old text enclose the new one: starts go
/// before it and ends behind it. Only what starts in the middle and ends
/// elsewhere, or ends in the middle and started elsewhere, would grow by
/// that, and stays on its own side.
pub(crate) fn in_place_of(old: &[&Element], new: Option<Node>) -> Vec<Node> {
    /// A mark and whether there is text before it.
    fn marks<'a>(e: &'a Element, seen: &mut usize, out: &mut Vec<(&'a Element, usize)>) {
        match e.name.as_str() {
            "w:pPr" | "w:rPr" | "w:tcPr" => {}
            "w:t" | "w:tab" | "w:ptab" | "w:br" | "w:cr" | "w:noBreakHyphen" | "w:softHyphen" => {
                *seen += 1;
            }
            name if is_mark(name) => out.push((e, *seen)),
            _ => {
                for child in e.elements() {
                    marks(child, seen, out);
                }
            }
        }
    }
    fn key(e: &Element) -> (bool, &str) {
        (
            e.name.starts_with("w:perm"),
            e.attr("w:id").unwrap_or_default(),
        )
    }
    let mut seen = 0;
    let mut found = Vec::new();
    for e in old {
        marks(e, &mut seen, &mut found);
    }
    let is_start = |e: &Element| e.name.ends_with("Start");
    let starts: BTreeSet<(bool, &str)> = found
        .iter()
        .filter(|(e, _)| is_start(e))
        .map(|(e, _)| key(e))
        .collect();
    let ends: BTreeSet<(bool, &str)> = found
        .iter()
        .filter(|(e, _)| !is_start(e))
        .map(|(e, _)| key(e))
        .collect();
    let mut before = Vec::new();
    let mut behind = Vec::new();
    for (e, at) in &found {
        let first = if *at == 0 && seen > 0 {
            true
        } else if *at == seen {
            // With no old text at all, the new one goes into what is
            // marked: between its start and its end.
            seen == 0 && is_start(e)
        } else if is_start(e) {
            ends.contains(&key(e))
        } else {
            !starts.contains(&key(e))
        };
        if first { &mut before } else { &mut behind }.push(Node::Element((*e).clone()));
    }
    before.extend(new.map(|new| keep_leaders(old, new)));
    before.extend(behind);
    before
}

/// Tabs of the new text that stand where the old one had a tab to the edge
/// of the line, with the dots in front of it, are such tabs again.
fn keep_leaders(old: &[&Element], mut new: Node) -> Node {
    fn tabs<'a>(e: &'a Element, out: &mut Vec<&'a Element>) {
        match e.name.as_str() {
            "w:pPr" | "w:rPr" | "w:tcPr" | "w:del" | "w:moveFrom" => {}
            "w:tab" | "w:ptab" => out.push(e),
            _ => e.elements().for_each(|c| tabs(c, out)),
        }
    }
    let mut there = Vec::new();
    old.iter().for_each(|e| tabs(e, &mut there));
    if let Node::Element(run) = &mut new {
        let own = run.children.iter_mut().filter_map(el_mut);
        for (tab, was) in own.filter(|e| e.name == "w:tab").zip(there) {
            if was.name == "w:ptab" {
                *tab = was.clone();
            }
        }
    }
    new
}

/// What stands in the way of taking something out, if anything.
fn held_by_others(e: &Element) -> Option<&'static str> {
    // Every field that begins in it ends in it.
    let mut open = 0usize;
    for mark in e.descendants("w:fldChar") {
        match mark.attr("w:fldCharType") {
            Some("begin") => open += 1,
            Some("end") if open > 0 => open -= 1,
            _ if open > 0 => {}
            _ => return Some("a part of a field"),
        }
    }
    if open > 0 {
        return Some("a part of a field");
    }
    // Comments, bookmarks and marked ranges stand in it from start to end.
    let mut starts = BTreeSet::new();
    let mut ends = BTreeSet::new();
    let mut signs = BTreeSet::new();
    let mut stack = vec![e];
    while let Some(e) = stack.pop() {
        let id = e.attr("w:id").unwrap_or_default();
        if e.name == "w:commentReference" {
            signs.insert(id);
        } else if let Some(kind) = e.name.strip_suffix("Start") {
            starts.insert((kind, id));
        } else if let Some(kind) = e.name.strip_suffix("End") {
            ends.insert((kind, id));
        }
        stack.extend(e.elements());
    }
    if let Some((kind, _)) = starts.symmetric_difference(&ends).next() {
        return Some(match *kind {
            "w:commentRange" => "a comment",
            "w:bookmark" | "w:perm" => "the start or the end of a bookmark or a marked range",
            _ => "a tracked change",
        });
    }
    let mut ranges = starts.iter().filter(|(k, _)| *k == "w:commentRange");
    let whole = ranges.clone().count() == signs.len() && ranges.all(|(_, id)| signs.contains(id));
    (!whole).then_some("a comment")
}

/// The runs of a paragraph in order, without those of paragraphs inside
/// it.
fn runs<'a>(e: &'a Element, out: &mut Vec<&'a Element>) {
    for child in e.elements() {
        match child.name.as_str() {
            "w:p" | "w:pPr" => {}
            "w:r" => out.push(child),
            _ => runs(child, out),
        }
    }
}

/// A copy of how something looks, without what records a tracked change.
pub(crate) fn look(props: &Element) -> Element {
    let mut props = props.clone();
    props.children.retain(|n| {
        !matches!(n, Node::Element(c) if matches!(
            c.name.as_str(),
            "w:rPrChange" | "w:pPrChange" | "w:tcPrChange" | "w:trPrChange" | "w:ins" | "w:del"
                | "w:moveFrom" | "w:moveTo" | "w:cellIns" | "w:cellDel" | "w:cellMerge"
                | "w:cnfStyle" | "w:sectPr"
        ))
    });
    for child in props.children.iter_mut().filter_map(el_mut) {
        if child.name == "w:rPr" {
            *child = look(child);
        }
    }
    props
}

/// How the text of a paragraph looks: as its first run with text, else
/// as its first run, else as its paragraph mark.
pub(crate) fn run_look(p: &Element) -> Option<Element> {
    let mut found = Vec::new();
    runs(p, &mut found);
    let run = found
        .iter()
        .find(|r| r.child("w:t").is_some())
        .or(found.first());
    match run {
        Some(run) => run.child("w:rPr").map(look),
        None => p.child("w:pPr")?.child("w:rPr").map(look),
    }
}

/// A run with a text. A line end in the text is a line break, a tab a
/// tab. An empty text needs no run.
pub(crate) fn new_run(props: Option<&Element>, text: &str) -> Option<Node> {
    if text.is_empty() {
        return None;
    }
    let mut children = Vec::new();
    if let Some(props) = props
        && !props.children.is_empty()
    {
        children.push(Node::Element(props.clone()));
    }
    for (i, line) in text.split('\n').enumerate() {
        if i > 0 {
            children.push(empty("w:br"));
        }
        for (j, part) in line.split('\t').enumerate() {
            if j > 0 {
                children.push(empty("w:tab"));
            }
            if !part.is_empty() {
                children.push(new_text(part));
            }
        }
    }
    Some(Node::Element(Element {
        name: "w:r".into(),
        attrs: Vec::new(),
        children,
    }))
}

/// Gives a paragraph a new text. The paragraph keeps how it looks, and
/// the marks that stand in it.
fn set_paragraph_text(
    p: &mut Element,
    text: &str,
    props: Option<&Element>,
) -> Result<(), &'static str> {
    if let Some(what) = more_than_text(p) {
        return Err(what);
    }
    let own = run_look(p);
    let run = new_run(props.or(own.as_ref()), text);
    let mut children = Vec::new();
    if let Some(ppr) = p.child("w:pPr") {
        children.push(Node::Element(ppr.clone()));
    }
    children.extend(in_place_of(&[&*p], run));
    p.children = children;
    Ok(())
}

/// Puts one paragraph with a new text in place of all that `e` holds. It
/// looks as the first one did, and the marks of all of them stay.
fn one_paragraph(
    e: &Element,
    text: &str,
    props: Option<&Element>,
) -> Result<Element, &'static str> {
    if let Some(what) = more_than_text(e) {
        return Err(what);
    }
    let first = e.child("w:p");
    let own = first.and_then(run_look);
    let mut children = Vec::new();
    if let Some(ppr) = first.and_then(|p| p.child("w:pPr")) {
        children.push(Node::Element(ppr.clone()));
    }
    children.extend(in_place_of(&[e], new_run(props.or(own.as_ref()), text)));
    Ok(Element {
        name: "w:p".into(),
        attrs: first.map(|p| p.attrs.clone()).unwrap_or_default(),
        children,
    })
}

/// The cells of a row in order.
fn cells_mut<'a>(e: &'a mut Element, out: &mut Vec<&'a mut Element>) {
    for child in e.children.iter_mut().filter_map(el_mut) {
        if child.name == "w:tc" {
            out.push(child);
        } else if wrapper(&child.name) {
            cells_mut(child, out);
        }
    }
}

pub(crate) fn cells<'a>(e: &'a Element, out: &mut Vec<&'a Element>) {
    for child in e.elements() {
        if child.name == "w:tc" {
            out.push(child);
        } else if wrapper(&child.name) {
            cells(child, out);
        }
    }
}

/// The rows of a table in order, also those that were removed.
fn rows<'a>(e: &'a Element, out: &mut Vec<&'a Element>) {
    for child in e.elements() {
        if child.name == "w:tr" || child.name == GONE {
            out.push(child);
        } else if wrapper(&child.name) {
            rows(child, out);
        }
    }
}

/// The ways to the rows of a table, in the order of [`rows`].
fn row_ways(e: &Element, path: &mut Vec<usize>, out: &mut Vec<Vec<usize>>) {
    for (i, child) in e.children.iter().enumerate() {
        let Some(child) = el(child) else { continue };
        path.push(i);
        if child.name == "w:tr" || child.name == GONE {
            out.push(path.clone());
        } else if wrapper(&child.name) {
            row_ways(child, path, out);
        }
        path.pop();
    }
}

/// The ways to the cells of a row, in the order of [`cells`].
fn cell_ways(e: &Element, path: &mut Vec<usize>, out: &mut Vec<Vec<usize>>) {
    for (i, child) in e.children.iter().enumerate() {
        let Some(child) = el(child) else { continue };
        path.push(i);
        if child.name == "w:tc" {
            out.push(path.clone());
        } else if wrapper(&child.name) {
            cell_ways(child, path, out);
        }
        path.pop();
    }
}

/// Gives a cell a new text: one paragraph that looks as its first did.
fn set_cell_text(
    tc: &mut Element,
    text: &str,
    props: Option<&Element>,
) -> Result<(), &'static str> {
    let p = one_paragraph(tc, text, props)?;
    let mut children = Vec::new();
    if let Some(tcpr) = tc.child("w:tcPr") {
        children.push(Node::Element(tcpr.clone()));
    }
    children.push(Node::Element(p));
    tc.children = children;
    Ok(())
}

/// A paragraph that looks like another and holds a text.
fn paragraph_like(model: Option<&Element>, text: &str) -> Element {
    let mut children = Vec::new();
    let mut props = None;
    if let Some(model) = model {
        if let Some(ppr) = model.child("w:pPr") {
            let ppr = look(ppr);
            if !ppr.children.is_empty() {
                children.push(Node::Element(ppr));
            }
        }
        props = run_look(model);
    }
    children.extend(new_run(props.as_ref(), text));
    Element {
        name: "w:p".into(),
        attrs: Vec::new(),
        children,
    }
}

/// A row that looks like another and holds the texts.
fn row_like(model: &Element, texts: &[Option<String>]) -> Result<Element, usize> {
    let mut children = Vec::new();
    if let Some(ex) = model.child("w:tblPrEx") {
        children.push(Node::Element(ex.clone()));
    }
    if let Some(trpr) = model.child("w:trPr") {
        let mut trpr = look(trpr);
        // The new row is a row of the table, not one more heading.
        trpr.children
            .retain(|n| !matches!(n, Node::Element(c) if c.name == "w:tblHeader"));
        if !trpr.children.is_empty() {
            children.push(Node::Element(trpr));
        }
    }
    let mut old = Vec::new();
    cells(model, &mut old);
    if texts.len() > old.len() {
        return Err(old.len());
    }
    for (i, cell) in old.iter().enumerate() {
        let mut tc = Vec::new();
        if let Some(tcpr) = cell.child("w:tcPr") {
            let mut tcpr = look(tcpr);
            tcpr.children
                .retain(|n| !matches!(n, Node::Element(c) if c.name == "w:vMerge"));
            if !tcpr.children.is_empty() {
                tc.push(Node::Element(tcpr));
            }
        }
        let text = texts.get(i).and_then(|t| t.as_deref()).unwrap_or_default();
        tc.push(Node::Element(paragraph_like(cell.child("w:p"), text)));
        children.push(Node::Element(Element {
            name: "w:tc".into(),
            attrs: Vec::new(),
            children: tc,
        }));
    }
    Ok(Element {
        name: "w:tr".into(),
        attrs: Vec::new(),
        children,
    })
}

/// The cells of a row that start a merge downwards: the column of each,
/// and what it holds.
fn merge_starts(row: &Element) -> Vec<(usize, Vec<Node>)> {
    let mut out = Vec::new();
    let mut col = grid_before(row);
    let mut found = Vec::new();
    cells(row, &mut found);
    for cell in found {
        let tcpr = cell.child("w:tcPr");
        if tcpr.and_then(|p| val(p, "w:vMerge")) == Some("restart") {
            let content = cell
                .children
                .iter()
                .filter(|n| !matches!(n, Node::Element(e) if e.name == "w:tcPr"))
                .cloned()
                .collect();
            out.push((col, content));
        }
        col = col.saturating_add(span(tcpr));
    }
    out
}

/// The columns at which the cells of a row go on with a merge from above,
/// with how many columns each is wide.
fn merges_going_on(row: &Element) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut col = grid_before(row);
    let mut found = Vec::new();
    cells(row, &mut found);
    for cell in found {
        let tcpr = cell.child("w:tcPr");
        let wide = span(tcpr);
        if tcpr
            .and_then(|p| p.child("w:vMerge"))
            .is_some_and(|m| m.attr("w:val") != Some("restart"))
        {
            out.push((col, wide));
        }
        col = col.saturating_add(wide);
    }
    out
}

/// Lets the cells of a new row be part of the merges it stands in. Gives
/// back the number of a cell that was to hold a text but cannot.
fn join_merges(row: &mut Element, merges: &[(usize, usize)]) -> Result<(), usize> {
    let mut col = grid_before(row);
    let mut found = Vec::new();
    cells_mut(row, &mut found);
    for (i, cell) in found.into_iter().enumerate() {
        let wide = span(cell.child("w:tcPr"));
        if merges.contains(&(col, wide)) {
            if cell.child("w:p").is_some_and(|p| p.child("w:r").is_some()) {
                return Err(i + 1);
            }
            if cell.child("w:tcPr").is_none() {
                cell.children.insert(0, empty("w:tcPr"));
            }
            if let Some(tcpr) = child_mut(cell, "w:tcPr") {
                put_merge(tcpr, false);
            }
        }
        col = col.saturating_add(wide);
    }
    Ok(())
}

/// Makes a cell part of some joined downwards, or the first of them.
pub(crate) fn put_merge(tcpr: &mut Element, first: bool) {
    let to = tcpr
        .children
        .iter()
        .rposition(|n| {
            matches!(n, Node::Element(e) if matches!(
                e.name.as_str(),
                "w:cnfStyle" | "w:tcW" | "w:gridSpan" | "w:hMerge"
            ))
        })
        .map_or(0, |i| i + 1);
    let mut merge = Element {
        name: "w:vMerge".into(),
        ..Element::default()
    };
    if first {
        set_attr(&mut merge, "w:val", "restart".into());
    }
    tcpr.children.insert(to, Node::Element(merge));
}

/// Lets the cells of a row that go on with a join start it where the row
/// above has none. Takes and gives the columns in which there is one.
pub(crate) fn go_on(row: &mut Element, above: &BTreeSet<usize>) -> BTreeSet<usize> {
    let mut joined = BTreeSet::new();
    let mut col = grid_before(row);
    let mut found = Vec::new();
    cells_mut(row, &mut found);
    for cell in found {
        let wide = span(cell.child("w:tcPr"));
        if let Some(merge) =
            child_mut(cell, "w:tcPr").and_then(|props| child_mut(props, "w:vMerge"))
        {
            if merge.attr("w:val") != Some("restart") && !above.contains(&col) {
                set_attr(merge, "w:val", "restart".into());
            }
            joined.insert(col);
        }
        col = col.saturating_add(wide);
    }
    joined
}

/// The element that carries a mark, looked for where blocks stand.
pub(crate) fn with_mark<'e>(root: &'e Element, key: &str, value: &str) -> Option<&'e Element> {
    let mut stack = vec![blocks_of(root)?];
    while let Some(e) = stack.pop() {
        for child in e.elements() {
            if child.attr(key) == Some(value) {
                return Some(child);
            }
            if wrapper(&child.name) {
                stack.push(child);
            }
        }
    }
    None
}

fn grid_before(row: &Element) -> usize {
    row.child("w:trPr")
        .and_then(|p| val(p, "w:gridBefore"))
        .and_then(|v| v.parse().ok())
        .unwrap_or(0)
}

fn span(tcpr: Option<&Element>) -> usize {
    tcpr.and_then(|p| val(p, "w:gridSpan"))
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(1)
        .max(1)
}

/// Whether a cell is joined with the one above it.
fn covered(tc: &Element) -> bool {
    tc.child("w:tcPr")
        .and_then(|p| p.child("w:vMerge"))
        .is_some_and(|m| m.attr("w:val") != Some("restart"))
}

/// Lets the cells of a row start the merges that the row above started,
/// and hold what stood there.
fn start_merges(row: &mut Element, starts: &[(usize, Vec<Node>)]) {
    let mut col = grid_before(row);
    let mut found = Vec::new();
    cells_mut(row, &mut found);
    for cell in found {
        let wide = span(cell.child("w:tcPr"));
        if let Some((_, content)) = starts.iter().find(|(c, _)| *c == col)
            && let Some(tcpr) = child_mut(cell, "w:tcPr")
            && let Some(merge) = child_mut(tcpr, "w:vMerge")
            && merge.attr("w:val") != Some("restart")
        {
            set_attr(merge, "w:val", "restart".into());
            cell.children
                .retain(|n| matches!(n, Node::Element(e) if e.name == "w:tcPr"));
            cell.children.extend(content.iter().cloned());
        }
        col = col.saturating_add(wide);
    }
}

pub(crate) fn gone(key: &str, number: usize) -> Node {
    Node::Element(Element {
        name: GONE.into(),
        attrs: vec![(key.to_owned(), number.to_string())],
        children: Vec::new(),
    })
}

/// Where new things go that are added after the place at `at`: behind it
/// and behind what was added there before.
fn behind(list: &[Node], at: usize, number: usize) -> usize {
    let number = number.to_string();
    let mut to = at + 1;
    while list
        .get(to)
        .and_then(el)
        .is_some_and(|e| e.attr(AFTER) == Some(number.as_str()))
    {
        to += 1;
    }
    to
}

/// Makes the changes that name a place.
pub(crate) struct Places {
    /// How many blocks and tables each part had that was numbered, by its
    /// place among the parts.
    counts: BTreeMap<usize, (usize, usize)>,
    /// Those of the part that is being changed.
    blocks: usize,
    tables: usize,
    /// How many elements may still be added.
    nodes: usize,
    /// How many bytes of text may still be written.
    bytes: usize,
    /// The blocks that are taken out together with all that begins or ends
    /// in them, by their part and number, and whether no field goes on
    /// around them.
    together: BTreeMap<(usize, usize), bool>,
    /// The part that is being changed.
    part: usize,
    /// Whether a block was taken out.
    removed: bool,
    /// When the work must be done.
    deadline: Option<std::time::Instant>,
    /// The new content, piece by piece; each is put in once.
    pub pieces: Vec<Vec<Node>>,
    /// The part each piece was made for: its pictures and links belong to
    /// that part.
    pub targets: Vec<usize>,
    /// Whether the changes are tracked: what is taken out stays then.
    pub tracked: bool,
    /// What the blocks that are being changed are those of.
    holder: &'static str,
    /// What tells an empty control.
    pub prompts: crate::revision::Prompts,
    /// What accepting and rejecting left to be done.
    settled: crate::revision::Settled,
}

impl Places {
    pub fn new(nodes: usize, bytes: usize, deadline: Option<std::time::Instant>) -> Self {
        Self {
            counts: BTreeMap::new(),
            blocks: 0,
            tables: 0,
            nodes,
            bytes,
            together: BTreeMap::new(),
            part: 0,
            removed: false,
            deadline,
            pieces: Vec::new(),
            targets: Vec::new(),
            tracked: false,
            holder: "file",
            prompts: crate::revision::Prompts::default(),
            settled: crate::revision::Settled::new(),
        }
    }

    /// Ends the accepting and rejecting that came before another change.
    pub fn settled(&mut self, stories: &mut [Story]) {
        if !self.settled.is_empty() {
            crate::revision::finish(stories, &mut self.settled);
        }
    }

    /// Numbers the blocks and rows of the parts whose blocks a step names.
    pub fn mark(&mut self, stories: &mut [Story], steps: &[(Step, String)]) {
        for (step, _) in steps {
            if !step.counts() {
                continue;
            }
            let at = match step {
                // What is wrong is told when the step is made.
                Step::In(part, _) => part.find(stories).ok(),
                _ => Some(0),
            };
            let Some(at) = at.filter(|at| !self.counts.contains_key(at)) else {
                continue;
            };
            if let Some(story) = stories.get_mut(at)
                && let Some(list) = blocks_mut(&mut story.root)
            {
                let (mut blocks, mut tables) = (0, 0);
                mark_blocks(list, &mut blocks, &mut tables, &mut 0);
                self.counts.insert(at, (blocks, tables));
                crate::imagery::mark(&mut story.root);
                crate::charting::mark(&mut story.root);
                story.touched = true;
            }
        }
        self.group(stories, steps);
    }

    /// Finds the blocks that stand behind one another and are all taken
    /// out: what one of them holds a part of may go with the others.
    fn group(&mut self, stories: &[Story], steps: &[(Step, String)]) {
        let mut going: BTreeMap<usize, BTreeSet<usize>> = BTreeMap::new();
        for (step, _) in steps {
            let (at, step) = match step {
                Step::In(part, step) => (part.find(stories).ok(), &**step),
                step => (Some(0), step),
            };
            if let (Some(at), Step::RemoveBlock { block }) = (at, step) {
                going.entry(at).or_default().insert(*block);
            }
        }
        for (at, going) in going {
            let Some(story) = stories.get(at) else {
                continue;
            };
            let mut found: Vec<(usize, &Element)> = Vec::new();
            let mut stack = vec![&story.root];
            while let Some(e) = stack.pop() {
                let block = e.attr(BLOCK).and_then(|n| n.parse().ok());
                if let Some(n) = block.filter(|n| going.contains(n)) {
                    found.push((n, e));
                } else {
                    stack.extend(e.elements());
                }
            }
            found.sort_by_key(|(n, _)| *n);
            for group in found.chunk_by(|a, b| a.0 + 1 == b.0) {
                let all = Element {
                    children: group
                        .iter()
                        .map(|(_, e)| Node::Element((*e).clone()))
                        .collect(),
                    ..Element::default()
                };
                if group.len() > 1 && held_by_others(&all).is_none() {
                    let first = group[0].1.attr(FIELD);
                    let free = first.is_none_or(|sides| !sides.contains('s'));
                    self.together
                        .extend(group.iter().map(|(n, _)| ((at, *n), free)));
                }
            }
        }
    }

    /// The part a step puts new content into.
    pub fn target(step: &Step, stories: &[Story]) -> Option<(usize, usize)> {
        match step {
            Step::In(part, step) => {
                let (piece, _) = Self::target(step, stories)?;
                Some((piece, part.find(stories).unwrap_or(0)))
            }
            Step::Insert { anchor, piece } => {
                let at = match anchor {
                    Anchor::Bookmark(name) => stories
                        .iter()
                        .position(|s| bookmark_path(&s.root, name, &mut Vec::new())),
                    Anchor::Control(name) => ["w:tag", "w:alias"].iter().find_map(|key| {
                        stories.iter().position(|s| {
                            s.root
                                .descendants("w:sdtPr")
                                .into_iter()
                                .any(|pr| val(pr, key) == Some(name.as_str()))
                        })
                    }),
                    _ => Some(0),
                };
                Some((*piece, at.unwrap_or(0)))
            }
            _ => None,
        }
    }

    /// Refuses a place that only an earlier change brought into another
    /// part than the one the content was made for.
    fn meant_for(&self, piece: usize, at: usize, what: &str) -> Result<(), Trouble> {
        if self.targets.get(piece).is_none_or(|t| *t == at) {
            return Ok(());
        }
        Err(Trouble::hint(
            format!("{what} was brought by an earlier change of this request"),
            "write all of the content there in one change",
        ))
    }

    /// Takes the marks out and leaves a text Word can open.
    pub fn tidy(&self, stories: &mut [Story]) {
        for at in self.counts.keys() {
            if let Some(story) = stories.get_mut(*at) {
                self.tidy_part(&mut story.root);
            }
        }
    }

    fn tidy_part(&self, root: &mut Element) {
        unmark(root);
        if !self.removed {
            return;
        }
        let Some(body) = blocks_mut(root) else {
            return;
        };
        // The text ends with a paragraph, also if its last one went.
        let last = body
            .elements()
            .filter(|e| e.name != "w:sectPr")
            .last()
            .map(|e| e.name.clone());
        if !matches!(last.as_deref(), Some("w:p" | "w:sdt" | "w:customXml")) {
            let to = end_of_text(&body.children);
            body.children.insert(to, empty("w:p"));
        }
    }

    pub(crate) fn charge(&mut self, nodes: usize, bytes: usize) -> Result<(), Trouble> {
        if nodes > self.nodes || bytes > self.bytes {
            return Err(Trouble::new("the changes add more than a file may hold"));
        }
        self.nodes -= nodes;
        self.bytes -= bytes;
        Ok(())
    }

    /// Takes what something new weighs, with the look it copied, from the
    /// nodes and bytes that are left.
    fn charge_for(new: &Node, room: &mut (usize, usize)) -> Result<(), Trouble> {
        let (nodes, bytes) = weigh(std::slice::from_ref(new));
        match (room.0.checked_sub(nodes), room.1.checked_sub(bytes)) {
            (Some(nodes), Some(bytes)) => {
                *room = (nodes, bytes);
                Ok(())
            }
            _ => Err(Trouble::new("the changes add more than a file may hold")),
        }
    }

    /// The way to the one element that carries a number.
    fn marked(
        &self,
        e: &Element,
        key: &str,
        number: usize,
        what: &str,
        total: usize,
    ) -> Result<Vec<usize>, Trouble> {
        // One change can look up many places, each of them through the
        // whole text.
        if self
            .deadline
            .is_some_and(|d| std::time::Instant::now() >= d)
        {
            return Err(Trouble::new("changing the file takes too long"));
        }
        let mut out = Vec::new();
        find(e, key, &number.to_string(), &mut Vec::new(), &mut out);
        match out.len() {
            1 => Ok(out.remove(0)),
            0 if number > total => Err(Trouble::hint(
                format!(
                    "there is no {what} {number}: the {} has {total}",
                    self.holder
                ),
                "\"hieratic inspect\" lists what the file holds; the numbers count from 1 in the file as it was handed over",
            )),
            0 => Err(Trouble::hint(
                format!("{what} {number} is not there any more"),
                "it stands in a part that the placeholders leave out, or it held a placeholder that starts or ends a part",
            )),
            _ => Err(Trouble::hint(
                format!("{what} {number} is there several times: the placeholders repeat it"),
                "let the data fill a part that is repeated, or name the place with a bookmark",
            )),
        }
    }

    /// The way to a row of a table.
    fn row(&self, body: &Element, table: usize, row: usize) -> Result<Vec<usize>, Trouble> {
        let mut path = self.marked(body, TABLE, table, "table", self.tables)?;
        let Some(tbl) = at(body, &path) else {
            return Err(Trouble::new("the table cannot be found"));
        };
        if tbl.name == GONE {
            return Err(was_removed(&format!("table {table}")));
        }
        let mut all = Vec::new();
        rows(tbl, &mut all);
        let total = all
            .iter()
            .filter_map(|r| r.attr(ROW)?.parse::<usize>().ok())
            .max()
            .unwrap_or(0);
        let what = format!("row {row} of table {table}");
        let mut out = Vec::new();
        find(tbl, ROW, &row.to_string(), &mut Vec::new(), &mut out);
        match out.len() {
            1 => {
                path.extend(out.remove(0));
                Ok(path)
            }
            0 if row > total => Err(Trouble::hint(
                format!("there is no {what}: the table has {total} rows"),
                "\"hieratic inspect\" shows the tables; rows count from 1 in the file as it was handed over",
            )),
            0 => Err(Trouble::hint(
                format!("{what} is not there any more"),
                "the placeholders left it out",
            )),
            _ => Err(Trouble::hint(
                format!("{what} is there several times: the placeholders repeat it"),
                "let the data fill the rows that are repeated",
            )),
        }
    }

    /// Makes one change. Says whether it changed the text of the
    /// document itself.
    pub fn apply(&mut self, step: &Step, stories: &mut [Story]) -> Result<(), Trouble> {
        match step {
            Step::In(part, step) => {
                let at = part.find(stories)?;
                self.apply_in(step, stories, Some(at))
            }
            _ => self.apply_in(step, stories, None),
        }
    }

    /// Makes a change in a part; `None` for the document, or for all parts
    /// where the change names no block.
    fn apply_in(
        &mut self,
        step: &Step,
        stories: &mut [Story],
        part: Option<usize>,
    ) -> Result<(), Trouble> {
        let at_story = part.unwrap_or(0);
        self.part = at_story;
        (self.blocks, self.tables) = self.counts.get(&at_story).copied().unwrap_or_default();
        self.holder = match stories.get(at_story).map(|s| story_kind(&s.root)) {
            Some("header") => "header",
            Some("footer") => "footer",
            _ => "file",
        };
        match step {
            // Made where the parts of the file are at hand.
            Step::Replace(_) | Step::In(..) | Step::Image { .. } | Step::Chart { .. } => Ok(()),
            Step::Settle(how) => {
                self.removed = true;
                let mut part = part;
                if let Some(block) = how.block {
                    part = Some(at_story);
                    let body = stories
                        .get(at_story)
                        .and_then(|s| blocks_of(&s.root))
                        .ok_or_else(lost)?;
                    let path = self.marked(body, BLOCK, block, "block", self.blocks)?;
                    if at(body, &path).is_some_and(|e| e.name == GONE) {
                        return Err(was_removed(&format!("block {block}")));
                    }
                }
                crate::revision::settle(
                    stories,
                    how,
                    part,
                    &self.prompts,
                    self.deadline,
                    &mut self.settled,
                )
            }
            Step::Bookmark { name, text } => {
                self.charge(8, text.len())?;
                for story in stories.iter_mut() {
                    let mut path = Vec::new();
                    if !bookmark_path(&story.root, name, &mut path) {
                        continue;
                    }
                    if let Some(what) = not_for_text(&story.root, &path) {
                        return Err(Trouble::hint(
                            format!("the bookmark \"{}\" stands in {what}", shorten(name)),
                            "set the bookmark around plain text, in Word",
                        ));
                    }
                    let holds = |e: &Element| bookmark_path(e, name, &mut Vec::new());
                    for way in both(&story.root, &path, &holds) {
                        let root = at_mut(&mut story.root, &way).ok_or_else(lost)?;
                        set_bookmark(root, name, text)?;
                    }
                    story.touched = true;
                    return Ok(());
                }
                let mut names = Vec::new();
                for story in stories.iter() {
                    bookmark_names(&story.root, &mut names);
                }
                Err(Trouble::hint(
                    format!("the file has no bookmark \"{}\"", shorten(name)),
                    if self.removed {
                        "it may have stood in a block that an earlier change took out; change the text first".to_owned()
                    } else if names.is_empty() {
                        "it has no bookmarks at all; set one in Word (Insert, Bookmark)".to_owned()
                    } else {
                        format!("it has: {}", listed(&names))
                    },
                ))
            }
            Step::Control {
                name,
                text,
                checked,
            } => self.controls(stories, name, text.as_deref(), *checked),
            Step::Insert {
                anchor: Anchor::Bookmark(name),
                piece,
            } => {
                let new = self.piece(*piece)?;
                let at = Self::target(step, stories).map_or(0, |(_, at)| at);
                self.meant_for(*piece, at, &format!("the bookmark \"{}\"", shorten(name)))?;
                at_bookmark(stories, name, new)
            }
            Step::Insert {
                anchor: Anchor::Control(name),
                piece,
            } => {
                let new = self.piece(*piece)?;
                let at = Self::target(step, stories).map_or(0, |(_, at)| at);
                let what = format!("the content control \"{}\"", shorten(name));
                self.meant_for(*piece, at, &what)?;
                into_control(stories, name, new)
            }
            _ => {
                let Some(story) = stories.get_mut(at_story) else {
                    return Err(Trouble::new("the file has no text"));
                };
                story.touched = true;
                let Some(body) = blocks_mut(&mut story.root) else {
                    return Err(Trouble::new("the file has no text"));
                };
                self.counted(step, body)
            }
        }
    }

    /// A change that names a block, a table or a row.
    fn counted(&mut self, step: &Step, body: &mut Element) -> Result<(), Trouble> {
        const INSTEAD: &str =
            "exchange only the words with \"replace\", or change the file in Word";
        match step {
            Step::BlockText { block, text } => {
                self.charge(8, text.len())?;
                let path = self.marked(body, BLOCK, *block, "block", self.blocks)?;
                free(body, &path, Change::Text, &format!("block {block}"))?;
                no_prompt(body, &path);
                let e = at_mut(body, &path).ok_or_else(lost)?;
                match e.name.as_str() {
                    GONE => Err(was_removed(&format!("block {block}"))),
                    "w:tbl" => Err(Trouble::hint(
                        format!("block {block} is a table"),
                        "give a row of it new texts: {\"table\": 1, \"row\": 2, \"cells\": [\"…\"]}",
                    )),
                    _ => set_paragraph_text(e, text, None).map_err(|what| {
                        Trouble::hint(
                            format!("block {block} holds {what}, which a new text would wipe out"),
                            INSTEAD,
                        )
                    }),
                }
            }
            Step::RemoveBlock { block } => {
                self.take_out(body, *block, false)?;
                Ok(())
            }
            Step::Insert { anchor, piece } => {
                let new = self.piece(*piece)?;
                match anchor {
                    Anchor::Block(n) => {
                        let path = self.take_out(body, *n, true)?;
                        let (list, i) = slot(body, &path).ok_or_else(lost)?;
                        insert(list, i + 1, new, *n);
                    }
                    Anchor::After(after) => {
                        let path = match after {
                            Some(n) if *n > 0 => {
                                Some(self.marked(body, BLOCK, *n, "block", self.blocks)?)
                            }
                            _ => None,
                        };
                        let path = outside(body, path, *after)?;
                        beside_fields(body, path.as_deref(), "e")?;
                        let (list, to) = behind_anchor(body, path.as_deref(), *after)?;
                        insert(list, to, new, after.unwrap_or(usize::MAX));
                    }
                    Anchor::Cell(table, row, cell) => {
                        self.fill_cell(body, (*table, *row, *cell), new)?;
                    }
                    Anchor::Bookmark(_) | Anchor::Control(_) => {}
                }
                Ok(())
            }
            Step::AddBlocks { after, paragraphs } => {
                let mut new = Vec::with_capacity(paragraphs.len());
                let mut room = (self.nodes, self.bytes);
                let anchor = match after {
                    Some(n) if *n > 0 => {
                        Some(self.marked(body, BLOCK, *n, "block", self.blocks)?)
                    }
                    _ => None,
                };
                for (text, like) in paragraphs {
                    let model = match (like, &anchor) {
                        (Some(like), _) => {
                            let path = self.marked(body, BLOCK, *like, "block", self.blocks)?;
                            let e = at(body, &path).ok_or_else(lost)?;
                            match e.name.as_str() {
                                "w:p" => Some(e),
                                GONE => return Err(was_removed(&format!("block {like}"))),
                                _ => {
                                    return Err(Trouble::hint(
                                        format!("block {like} is a table"),
                                        "\"like\" names a paragraph whose look the new one takes",
                                    ));
                                }
                            }
                        }
                        (None, Some(path)) => at(body, path).filter(|e| e.name == "w:p"),
                        (None, None) => None,
                    };
                    let mut p = paragraph_like(model, text);
                    let number = after.unwrap_or(usize::MAX);
                    set_attr(&mut p, AFTER, number.to_string());
                    let p = Node::Element(p);
                    Self::charge_for(&p, &mut room)?;
                    new.push(p);
                }
                (self.nodes, self.bytes) = room;
                let anchor = outside(body, anchor, *after)?;
                beside_fields(body, anchor.as_deref(), "e")?;
                let (list, to) = behind_anchor(body, anchor.as_deref(), *after)?;
                list.splice(to..to, new);
                Ok(())
            }
            Step::Cells { table, row, cells } => {
                self.charge(
                    cells.len() * 8,
                    cells.iter().flatten().map(String::len).sum(),
                )?;
                let path = self.row(body, *table, *row)?;
                let what = format!("row {row} of table {table}");
                free(body, &path, Change::Text, &what)?;
                no_prompt(body, &path);
                let e = at_mut(body, &path).ok_or_else(lost)?;
                if e.name == GONE {
                    return Err(was_removed(&format!("row {row} of table {table}")));
                }
                let mut found = Vec::new();
                cells_mut(e, &mut found);
                if cells.len() > found.len() && cells.iter().flatten().count() == 1 {
                    return Err(Trouble::hint(
                        format!(
                            "there is no cell {} in row {row} of table {table}: the row has {}",
                            cells.len(),
                            found.len()
                        ),
                        "cells count from 1; those that are joined count as one",
                    ));
                }
                if cells.len() > found.len() {
                    return Err(Trouble::hint(
                        format!(
                            "row {row} of table {table} has {} cells, and {} texts are given",
                            found.len(),
                            cells.len()
                        ),
                        "give one text for each cell, or null to leave a cell as it is; cells that are joined count as one",
                    ));
                }
                for (i, (cell, text)) in found.into_iter().zip(cells).enumerate() {
                    let Some(text) = text else { continue };
                    if covered(cell) {
                        return Err(Trouble::hint(
                            format!(
                                "cell {} in row {row} of table {table} is joined with the cell above it, which holds the text of both",
                                i + 1
                            ),
                            "name the first row of the joined cells, and give null for this one",
                        ));
                    }
                    set_cell_text(cell, text, None).map_err(|what| {
                        Trouble::hint(
                            format!(
                                "cell {} in row {row} of table {table} holds {what}, which a new text would wipe out",
                                i + 1
                            ),
                            INSTEAD,
                        )
                    })?;
                }
                Ok(())
            }
            Step::RemoveRow { table, row } => {
                let path = self.row(body, *table, *row)?;
                let what = format!("row {row} of table {table}");
                free(body, &path, Change::Removal, &what)?;
                if let Some(e) = at(body, &path) {
                    holds_no_locked(e, &what)?;
                }
                let (table_path, _) = self.table_of(body, *table)?;
                let tbl = at(body, &table_path).ok_or_else(lost)?;
                let mut all = Vec::new();
                rows(tbl, &mut all);
                let e = at(body, &path).ok_or_else(lost)?;
                if e.name == GONE {
                    return Err(was_removed(&format!("row {row} of table {table}")));
                }
                if all.iter().filter(|r| r.name == "w:tr").count() < 2 {
                    return Err(Trouble::hint(
                        format!("row {row} is the last row of table {table}"),
                        "a table has at least one row; take the whole table out with {\"block\": …, \"remove\": true}",
                    ));
                }
                if let Some(what) = held_by_others(e) {
                    return Err(Trouble::hint(
                        format!("row {row} of table {table} holds {what} that goes on outside it"),
                        "give its cells empty texts instead, or take it out in Word",
                    ));
                }
                // Cells that were joined with cells of this row start
                // the join themselves from now on.
                let mut starts = merge_starts(e);
                // The old row stays until the change is accepted, with its
                // marks and the changes of others: what stands below is a
                // plain copy.
                if self.tracked {
                    for (_, content) in &mut starts {
                        *content = crate::revision::plain_copy(content, &self.prompts);
                    }
                }
                let next = all
                    .iter()
                    .skip_while(|r| !std::ptr::eq(**r, e))
                    .skip(1)
                    .position(|r| r.name == "w:tr");
                if !starts.is_empty()
                    && let Some(next) = next
                {
                    let mut ways = Vec::new();
                    row_ways(tbl, &mut Vec::new(), &mut ways);
                    let here = all.iter().position(|r| std::ptr::eq(*r, e));
                    if let Some(way) = here.and_then(|here| ways.get(here + 1 + next)) {
                        let mut full = table_path.clone();
                        full.extend(way);
                        if let Some(below) = at_mut(body, &full) {
                            start_merges(below, &starts);
                        }
                    }
                }
                let (list, i) = slot(body, &path).ok_or_else(lost)?;
                list[i] = gone(ROW, *row);
                Ok(())
            }
            Step::AddRows {
                table,
                after,
                rows: new_rows,
            } => {
                let (table_path, _) = self.table_of(body, *table)?;
                let tbl = at(body, &table_path).ok_or_else(lost)?;
                let mut all = Vec::new();
                rows(tbl, &mut all);
                if all.is_empty() {
                    return Err(Trouble::hint(
                        format!("table {table} has no rows"),
                        "there is no row a new one could look like; make the table in Word",
                    ));
                }
                // The row the new ones go behind, as its place among
                // the rows.
                let anchor = match after {
                    Some(0) => None,
                    Some(n) => {
                        let number = n.to_string();
                        let found: Vec<usize> = all
                            .iter()
                            .enumerate()
                            .filter(|(_, r)| r.attr(ROW) == Some(number.as_str()))
                            .map(|(i, _)| i)
                            .collect();
                        match found.as_slice() {
                            [one] => Some(*one),
                            // Says what is wrong.
                            _ => return Err(self.row(body, *table, *n).err().unwrap_or_else(lost)),
                        }
                    }
                    None => all.iter().rposition(|r| r.attr(ROW).is_some()),
                };
                // The new rows look like the row they follow; behind
                // the heading of the table, like the row below it.
                let heads = |r: &Element| {
                    r.child("w:trPr")
                        .is_some_and(|p| p.child("w:tblHeader").is_some())
                };
                let from = anchor.unwrap_or(0);
                let below = all
                    .iter()
                    .skip(from + usize::from(anchor.is_some()))
                    .find(|r| r.name == "w:tr");
                let above = all[..(from + 1).min(all.len())]
                    .iter()
                    .rev()
                    .find(|r| r.name == "w:tr");
                let model = match (anchor, above, below) {
                    (None, _, Some(below)) => *below,
                    (Some(_), Some(above), Some(below)) if heads(above) && !heads(below) => *below,
                    (Some(_), Some(above), _) => *above,
                    (_, _, Some(below)) => *below,
                    (_, Some(above), None) => *above,
                    _ => return Err(Trouble::new(format!("table {table} has no rows"))),
                };
                // Cells that are joined over the place where the new rows
                // go are joined over the new rows as well.
                let merges = match below {
                    Some(below) if anchor.is_some() => merges_going_on(below),
                    _ => Vec::new(),
                };
                let mut new = Vec::with_capacity(new_rows.len());
                let mut room = (self.nodes, self.bytes);
                let number = after.unwrap_or(usize::MAX);
                for texts in new_rows {
                    let mut row = row_like(model, texts).map_err(|have| {
                        Trouble::hint(
                            format!(
                                "the rows of table {table} have {have} cells here, and {} texts are given",
                                texts.len()
                            ),
                            "give at most one text for each cell; cells that are joined count as one",
                        )
                    })?;
                    join_merges(&mut row, &merges).map_err(|cell| {
                        Trouble::hint(
                            format!(
                                "cell {cell} of the new row of table {table} is joined with the cell above it and cannot hold a text of its own"
                            ),
                            "give null for that cell",
                        )
                    })?;
                    set_attr(&mut row, AFTER, number.to_string());
                    let row = Node::Element(row);
                    Self::charge_for(&row, &mut room)?;
                    new.push(row);
                }
                // Where the rows go, as the way to the row before them.
                let place = match (after, anchor) {
                    (Some(0), _) => all
                        .first()
                        .and_then(|r| r.attr(ROW))
                        .map(|n| (n.to_owned(), true)),
                    (_, Some(i)) => all[i].attr(ROW).map(|n| (n.to_owned(), false)),
                    _ => None,
                };
                (self.nodes, self.bytes) = room;
                let Some((row_number, before)) = place else {
                    return Err(Trouble::new(format!("table {table} has no rows")));
                };
                let way_to = |number: &str| {
                    let mut found = Vec::new();
                    find(tbl, ROW, number, &mut Vec::new(), &mut found);
                    found.into_iter().next().ok_or_else(lost)
                };
                let mut found = way_to(&row_number)?;
                let mut before = before;
                // Behind the heading row of rows that the reader can repeat
                // is the place in front of the first of them.
                if let Some(i) = anchor
                    && !before
                    && let Some(next) = all[i + 1..].iter().find_map(|r| r.attr(ROW))
                    && heads(all[i])
                {
                    let next = way_to(next)?;
                    if next.len() > found.len() {
                        found = next;
                        before = true;
                    }
                }
                let mut full = table_path;
                full.extend(found);
                free(
                    body,
                    &full,
                    Change::Blocks,
                    &format!("the place in table {table}"),
                )?;
                // A row that the reader can repeat stands in a control of
                // its own, and so does each new one.
                if full.len() > 2
                    && let Some(item) = at(body, &full[..full.len() - 2])
                        .filter(|e| e.name == "w:sdt")
                        .and_then(|e| e.child("w:sdtPr"))
                        .filter(|pr| pr.child("w15:repeatingSectionItem").is_some())
                {
                    let mut pr = item.clone();
                    // Word gives it a number when it opens the file.
                    pr.children
                        .retain(|n| !matches!(n, Node::Element(e) if e.name == "w:id"));
                    for row in &mut new {
                        let Node::Element(inner) =
                            std::mem::replace(row, Node::Text(String::new()))
                        else {
                            continue;
                        };
                        *row = Node::Element(Element {
                            name: "w:sdt".into(),
                            attrs: vec![(AFTER.to_owned(), number.to_string())],
                            children: vec![
                                Node::Element(pr.clone()),
                                Node::Element(Element {
                                    name: "w:sdtContent".into(),
                                    attrs: Vec::new(),
                                    children: vec![Node::Element(inner)],
                                }),
                            ],
                        });
                    }
                    full.truncate(full.len() - 2);
                }
                let (list, i) = slot(body, &full).ok_or_else(lost)?;
                let to = if before {
                    i
                } else {
                    let mut to = i + 1;
                    // Behind the rows added there before; at the end,
                    // behind everything that was added.
                    let mine = number.to_string();
                    while list.get(to).and_then(el).is_some_and(|e| {
                        e.attr(ROW).is_none()
                            && e.attr(AFTER)
                                .is_some_and(|n| after.is_none() || n == mine.as_str())
                    }) {
                        to += 1;
                    }
                    to
                };
                list.splice(to..to, new);
                Ok(())
            }
            Step::Replace(_)
            | Step::Bookmark { .. }
            | Step::Control { .. }
            | Step::Settle(_)
            | Step::Image { .. }
            | Step::Chart { .. }
            | Step::In(..) => Ok(()),
        }
    }

    /// Puts new content into a cell, in place of what stands there.
    fn fill_cell(
        &mut self,
        body: &mut Element,
        (table, row, cell): (usize, usize, usize),
        mut new: Vec<Node>,
    ) -> Result<(), Trouble> {
        let (table_path, ()) = self.table_of(body, table)?;
        beside_fields(body, Some(&table_path), "s")?;
        let mut path = self.row(body, table, row)?;
        let tr = at(body, &path).ok_or_else(lost)?;
        if tr.name == GONE {
            return Err(was_removed(&format!("row {row} of table {table}")));
        }
        let mut ways = Vec::new();
        cell_ways(tr, &mut Vec::new(), &mut ways);
        let Some(way) = cell.checked_sub(1).and_then(|i| ways.get(i)) else {
            return Err(Trouble::hint(
                format!(
                    "there is no cell {cell} in row {row} of table {table}: the row has {}",
                    ways.len()
                ),
                "cells count from 1; those that are joined count as one",
            ));
        };
        path.extend(way);
        let what = format!("cell {cell} in row {row} of table {table}");
        free(body, &path, Change::Blocks, &what)?;
        let tc = at(body, &path).ok_or_else(lost)?;
        if covered(tc) {
            return Err(Trouble::hint(
                format!("{what} is joined with the cell above it, which holds the text of both"),
                "name the first row of the joined cells",
            ));
        }
        holds_no_locked(tc, &what)?;
        if let Some(held) = held_by_others(tc) {
            return Err(Trouble::hint(
                format!("{what} holds {held} that goes on outside it"),
                "take it out in Word first",
            ));
        }
        // Plain paragraphs look like those that stood there.
        look_like(&mut new, tc.elements());
        no_prompt(body, &path);
        let tc = at_mut(body, &path).ok_or_else(lost)?;
        tc.children
            .retain(|n| el(n).is_some_and(|e| e.name == "w:tcPr"));
        let to = tc.children.len();
        insert(&mut tc.children, to, new, usize::MAX - 1);
        Ok(())
    }

    /// Takes a block out and leaves a mark where it stood. `replaced` says
    /// that something else comes in its place.
    fn take_out(
        &mut self,
        body: &mut Element,
        block: usize,
        replaced: bool,
    ) -> Result<Vec<usize>, Trouble> {
        let path = self.marked(body, BLOCK, block, "block", self.blocks)?;
        let change = if replaced {
            Change::Blocks
        } else {
            Change::Removal
        };
        let what = format!("block {block}");
        free(body, &path, change, &what)?;
        if let Some(e) = at(body, &path) {
            holds_no_locked(e, &what)?;
        }
        if replaced {
            beside_fields(body, Some(&path), "s")?;
            no_prompt(body, &path);
        } else if let Some(sdt) = last_in_locked(body, &path) {
            return Err(Trouble::hint(
                format!("block {block} is all that stands in {sdt}, which cannot be removed"),
                "give it an empty text instead: {\"block\": …, \"text\": \"\"}",
            ));
        }
        let (list, i) = slot(body, &path).ok_or_else(lost)?;
        let Some(e) = el(&list[i]) else {
            return Err(lost());
        };
        if e.name == GONE {
            return Err(was_removed(&format!("block {block}")));
        }
        if e.name == "w:p" && e.child("w:pPr").and_then(|p| p.child("w:sectPr")).is_some() {
            return Err(Trouble::hint(
                format!(
                    "block {block} ends a section of the file: it says how the pages before it look"
                ),
                "give it an empty text instead: {\"block\": …, \"text\": \"\"}",
            ));
        }
        let together = self.together.get(&(self.part, block)).copied();
        let alone = replaced || together.is_none();
        if let Some(what) = held_by_others(e).filter(|_| alone) {
            return Err(Trouble::hint(
                format!("block {block} holds {what} that goes on outside it"),
                "take out all the blocks it goes over as well, give this one an empty text instead, or take it out in Word",
            ));
        }
        // Two tables with nothing between them become one.
        fn block_name(n: &Node) -> Option<&str> {
            el(n)
                .filter(|e| matches!(e.name.as_str(), "w:p" | "w:tbl" | "w:sdt"))
                .map(|e| e.name.as_str())
        }
        let before = list[..i].iter().rev().find_map(block_name);
        let after = list[i + 1..].iter().find_map(block_name);
        if !replaced && e.name == "w:p" && before == Some("w:tbl") && after == Some("w:tbl") {
            return Err(Trouble::hint(
                format!("block {block} keeps two tables apart, which would become one"),
                "give it an empty text instead: {\"block\": …, \"text\": \"\"}",
            ));
        }
        let mut left = gone(BLOCK, block);
        // A later change that names the table learns what became
        // of it.
        if let (Some(table), Some(left)) = (e.attr(TABLE).map(str::to_owned), el_mut(&mut left)) {
            set_attr(left, TABLE, table);
        }
        if together != Some(true)
            && let (Some(sides), Some(left)) = (e.attr(FIELD).map(str::to_owned), el_mut(&mut left))
        {
            set_attr(left, FIELD, sides);
        }
        list[i] = left;
        self.removed = true;
        Ok(path)
    }

    /// Takes a piece of new content, against what may still be added.
    fn piece(&mut self, piece: usize) -> Result<Vec<Node>, Trouble> {
        let new = self
            .pieces
            .get_mut(piece)
            .map(std::mem::take)
            .ok_or_else(lost)?;
        let (nodes, bytes) = weigh(&new);
        self.charge(nodes, bytes)?;
        Ok(new)
    }

    /// The way to a table that is still there.
    fn table_of(&self, body: &Element, table: usize) -> Result<(Vec<usize>, ()), Trouble> {
        let path = self.marked(body, TABLE, table, "table", self.tables)?;
        match at(body, &path) {
            Some(e) if e.name == GONE => Err(was_removed(&format!("table {table}"))),
            Some(_) => Ok((path, ())),
            None => Err(lost()),
        }
    }

    /// Sets the content controls with a tag, or else with a title.
    fn controls(
        &mut self,
        stories: &mut [Story],
        name: &str,
        text: Option<&str>,
        checked: Option<bool>,
    ) -> Result<(), Trouble> {
        let mut by_tag = false;
        let mut by_title = false;
        for story in stories.iter() {
            for sdt in story.root.descendants("w:sdt") {
                let Some(pr) = sdt.child("w:sdtPr") else {
                    continue;
                };
                by_tag |= val(pr, "w:tag") == Some(name);
                by_title |= val(pr, "w:alias") == Some(name);
            }
        }
        if !by_tag && !by_title {
            if stories.iter().any(|s| crate::formfield::has(&s.root, name)) {
                return self.form_fields(stories, name, text, checked);
            }
            if stories.iter().any(|s| crate::formfield::had(&s.root, name)) {
                return Err(Trouble::hint(
                    format!(
                        "the form field \"{}\" stands in text that was deleted or moved away",
                        shorten(name)
                    ),
                    "accept or refuse the tracked change first",
                ));
            }
            let mut names = Vec::new();
            let mut seen = std::collections::BTreeSet::new();
            for story in stories.iter() {
                for sdt in story.root.descendants("w:sdt") {
                    if let Some(pr) = sdt.child("w:sdtPr")
                        && let Some(name) = val(pr, "w:tag").or(val(pr, "w:alias"))
                        && seen.insert(name)
                    {
                        names.push(name.to_owned());
                    }
                }
                for name in crate::formfield::names(&story.root) {
                    if seen.insert(name) {
                        names.push(name.to_owned());
                    }
                }
            }
            return Err(Trouble::hint(
                format!("the file has no content control \"{}\"", shorten(name)),
                if names.is_empty() {
                    "it has no content control with a tag or a title; give one a tag in Word (Developer, Properties)".to_owned()
                } else {
                    format!("it has: {}", listed(&names))
                },
            ));
        }
        let key = if by_tag { "w:tag" } else { "w:alias" };
        for story in stories.iter_mut() {
            let mut paths = Vec::new();
            control_paths(&story.root, key, name, &mut Vec::new(), &mut paths);
            // From the end, so that a control inside another is set
            // before the one around it.
            for path in paths.into_iter().rev() {
                if let Some(what) = not_for_text(&story.root, &path) {
                    return Err(Trouble::hint(
                        format!("the content control \"{}\" stands in {what}", shorten(name)),
                        "accept or refuse the tracked change in Word first, or change it there",
                    ));
                }
                let what = format!("the content control \"{}\"", shorten(name));
                free(&story.root, &path, Change::Inside, &what)?;
                let Some(sdt) = at_mut(&mut story.root, &path) else {
                    continue;
                };
                self.nodes = self.nodes.saturating_sub(8);
                if let Some(text) = text {
                    if text.len() > self.bytes {
                        return Err(Trouble::new("the changes add more than a file may hold"));
                    }
                    self.bytes -= text.len();
                }
                set_control(sdt, name, text, checked)?;
                story.touched = true;
            }
        }
        Ok(())
    }

    /// Fills in the old form fields with a name.
    fn form_fields(
        &mut self,
        stories: &mut [Story],
        name: &str,
        text: Option<&str>,
        checked: Option<bool>,
    ) -> Result<(), Trouble> {
        let what = format!("the form field \"{}\"", shorten(name));
        for story in stories.iter_mut() {
            for path in crate::formfield::ways(&story.root, name) {
                if let Some(around) = not_for_text(&story.root, &path) {
                    return Err(Trouble::hint(
                        format!("{what} stands in {around}"),
                        "accept or refuse the tracked change first",
                    ));
                }
                free(&story.root, &path, Change::Inside, &what)?;
                let there = at_mut(&mut story.root, &path).ok_or_else(lost)?;
                self.charge(8, text.map_or(0, str::len))?;
                crate::formfield::set(there, name, text, checked)?;
                story.touched = true;
            }
        }
        Ok(())
    }
}

/// The control that cannot be removed and would be empty without a block.
fn last_in_locked(body: &Element, path: &[usize]) -> Option<String> {
    let mut e = body;
    for (depth, &i) in path.iter().enumerate() {
        e = e.children.get(i).and_then(el)?;
        if e.name != "w:sdt" || depth + 1 >= path.len() {
            continue;
        }
        let Some(pr) = e.child("w:sdtPr") else {
            continue;
        };
        if val(pr, "w:lock") != Some("sdtLocked") {
            continue;
        }
        let mut left = e.clone();
        if let Some((list, i)) = slot(&mut left, &path[depth + 1..]) {
            list[i] = gone(BLOCK, 0);
        }
        if emptied(&left) {
            let name = val(pr, "w:alias").or(val(pr, "w:tag"));
            return Some(name.map_or_else(
                || "a content control".to_owned(),
                |n| format!("the content control \"{}\"", shorten(n)),
            ));
        }
    }
    None
}

/// The way to what new blocks go behind: the block itself, or the content
/// control around it if that does not take them and ends with the block.
fn outside(
    body: &mut Element,
    path: Option<Vec<usize>>,
    after: Option<usize>,
) -> Result<Option<Vec<usize>>, Trouble> {
    let Some(mut path) = path else {
        return Ok(None);
    };
    if let Some((depth, why, hint)) = held(body, &path, Change::Blocks) {
        // Whether nothing follows the block, up to the control.
        let mut e = at(body, &path[..depth]);
        let mut last = true;
        for &i in &path[depth..] {
            let Some(inner) = e else { break };
            last &= inner.children[i + 1..]
                .iter()
                .filter_map(el)
                .all(|e| is_mark(&e.name) || e.name == GONE || e.name == "w:sdtEndPr");
            e = inner.children.get(i).and_then(el);
        }
        if !last {
            let what = after.map_or_else(|| "the place".to_owned(), |n| format!("block {n}"));
            return Err(Trouble::hint(format!("{what} {why}"), hint));
        }
        path.truncate(depth);
    } else {
        no_prompt(body, &path);
    }
    Ok(Some(path))
}

fn in_a_field() -> Trouble {
    Trouble::hint(
        "the place is inside of a field, such as a table of contents, which Word works out again",
        "put the new content behind the field, or in front of it",
    )
}

/// Refuses a place in the result of a field: the start ("s") or the end
/// ("e") of a block.
fn beside_fields(body: &Element, path: Option<&[usize]>, side: &str) -> Result<(), Trouble> {
    let field = path
        .and_then(|path| at(body, path))
        .and_then(|e| e.attr(FIELD));
    match field {
        Some(sides) if sides.contains(side) => Err(in_a_field()),
        _ => Ok(()),
    }
}

/// The same for a place in a part whose blocks are not numbered.
fn not_in_a_field(root: &Element, path: &[usize]) -> Result<(), Trouble> {
    let mut e = root;
    let mut open = 0;
    for &i in path {
        for before in e.children[..i].iter().filter_map(el) {
            open = fields_open(before, open);
        }
        e = e.children.get(i).and_then(el).ok_or_else(lost)?;
    }
    if open > 0 { Err(in_a_field()) } else { Ok(()) }
}

/// The list and the place in it for what is added behind a block, behind
/// what was added there before.
fn behind_anchor<'b>(
    body: &'b mut Element,
    anchor: Option<&[usize]>,
    after: Option<usize>,
) -> Result<(&'b mut Vec<Node>, usize), Trouble> {
    Ok(match (anchor, after) {
        (Some(path), Some(n)) => {
            let (list, i) = slot(body, path).ok_or_else(lost)?;
            let to = behind(list, i, n);
            (list, to)
        }
        (_, Some(_)) => {
            // At the start, behind what was added there.
            let mut to = 0;
            while body
                .children
                .get(to)
                .and_then(el)
                .is_some_and(|e| e.attr(AFTER) == Some("0"))
            {
                to += 1;
            }
            (&mut body.children, to)
        }
        (_, None) => {
            // At the end, before what says how the last pages look.
            let to = end_of_text(&body.children);
            (&mut body.children, to)
        }
    })
}

/// The end of the text: in front of what says how the last pages look,
/// which is the last element of the body. White space may follow it.
fn end_of_text(list: &[Node]) -> usize {
    match list.iter().rposition(|n| el(n).is_some()) {
        Some(i) if el(&list[i]).is_some_and(|e| e.name == "w:sectPr") => i,
        _ => list.len(),
    }
}

/// What a content control around a place keeps away.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Change {
    /// New blocks, beside or in place of those there.
    Blocks,
    /// A new text for a paragraph or a cell.
    Text,
    /// Blocks or rows that go.
    Removal,
    /// Something in a control inside of it.
    Inside,
}

/// Why a content control does not take a change of what stands in it.
fn refusal(pr: &Element, change: Change) -> Option<(String, &'static str)> {
    let name = val(pr, "w:alias").or(val(pr, "w:tag"));
    let name = name.map_or_else(
        || "a content control".to_owned(),
        |n| format!("the content control \"{}\"", shorten(n)),
    );
    let kind = control_kind(pr);
    if is_locked(pr) && !(kind == "group" && change == Change::Inside) {
        return Some((
            format!("stands in {name}, which is locked against changes"),
            "take the lock off in Word (Developer, Properties), or leave the place alone",
        ));
    }
    // A value is stored with the text, but blocks are not.
    if is_bound(pr) && matches!(change, Change::Blocks | Change::Removal) {
        return Some((
            format!("stands in {name}, which shows what is stored elsewhere in the file"),
            "change it in Word",
        ));
    }
    if change == Change::Inside {
        return None;
    }
    if kind == "group" {
        return Some((
            format!("stands in {name}, whose text is fixed"),
            "fill in the controls inside of it, or ungroup it in Word",
        ));
    }
    if change == Change::Removal {
        return None;
    }
    let listed = pr
        .child("w:docPartObj")
        .and_then(|d| val(d, "w:docPartGallery"))
        .is_some_and(|g| g.contains("Table of") || g.contains("Bibliograph"));
    if listed {
        return Some((
            format!("stands in {name}, which Word works out again"),
            "put it behind the list, or in front of it",
        ));
    }
    let free = matches!(kind, "rich text" | "repeating part" | "building block")
        || change == Change::Text && kind == "text";
    (!free).then(|| {
        (
            format!("stands in {name}, which holds {}", a(kind)),
            "give the control a new value with \"control\", or use a rich text control in Word",
        )
    })
}

/// The outermost content control on the way to a place that does not take
/// a change: how long the way to it is, and why.
fn held(root: &Element, path: &[usize], change: Change) -> Option<(usize, String, &'static str)> {
    let mut e = root;
    for (depth, &i) in path.iter().enumerate() {
        e = e.children.get(i).and_then(el)?;
        if e.name == "w:sdt"
            && depth + 1 < path.len()
            && let Some((why, hint)) = e.child("w:sdtPr").and_then(|pr| refusal(pr, change))
        {
            return Some((depth + 1, why, hint));
        }
    }
    None
}

/// Refuses a change in a content control that does not take it.
fn free(root: &Element, path: &[usize], change: Change, what: &str) -> Result<(), Trouble> {
    match held(root, path, change) {
        Some((_, why, hint)) => Err(Trouble::hint(format!("{what} {why}"), hint)),
        None => Ok(()),
    }
}

/// Refuses to wipe out a content control that cannot be removed.
fn holds_no_locked(e: &Element, what: &str) -> Result<(), Trouble> {
    let locked = e.descendants("w:sdtPr").into_iter().any(|pr| {
        matches!(
            val(pr, "w:lock"),
            Some("sdtLocked" | "contentLocked" | "sdtContentLocked")
        )
    });
    if locked {
        return Err(Trouble::hint(
            format!("{what} holds a content control that is locked"),
            "take the lock off in Word (Developer, Properties), or leave the place alone",
        ));
    }
    Ok(())
}

/// What is written into a control is not its prompt any more.
fn no_prompt(root: &mut Element, path: &[usize]) {
    let mut e = root;
    for &i in path {
        let Some(next) = e.children.get_mut(i).and_then(el_mut) else {
            return;
        };
        e = next;
        if e.name == "w:sdt"
            && let Some(pr) = child_mut(e, "w:sdtPr")
        {
            pr.children
                .retain(|n| !matches!(n, Node::Element(c) if c.name == "w:showingPlcHdr"));
        }
    }
}

/// Marks for the blocks that go with something around them, so that a
/// later change that names one of them learns what became of it.
fn leavings(nodes: &[Node], out: &mut Vec<Node>) {
    for e in nodes.iter().filter_map(el) {
        if let Some(number) = e.attr(BLOCK).and_then(|n| n.parse().ok()) {
            let mut left = gone(BLOCK, number);
            if let (Some(table), Some(left)) = (e.attr(TABLE), el_mut(&mut left)) {
                set_attr(left, TABLE, table.to_owned());
            }
            out.push(left);
        } else if wrapper(&e.name) {
            leavings(&e.children, out);
        }
    }
}

/// A paragraph one point high, which keeps two tables apart.
fn between_tables() -> Node {
    let node = |name: &str, attrs: &[(&str, &str)], children: Vec<Node>| {
        Node::Element(Element {
            name: name.into(),
            attrs: attrs
                .iter()
                .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                .collect(),
            children,
        })
    };
    node(
        "w:p",
        &[],
        vec![node(
            "w:pPr",
            &[],
            vec![node(
                "w:spacing",
                &[
                    ("w:before", "0"),
                    ("w:after", "0"),
                    ("w:line", "20"),
                    ("w:lineRule", "exact"),
                ],
                Vec::new(),
            )],
        )],
    )
}

/// Gives new plain paragraphs the style of the first one that stood there.
fn look_like<'e>(new: &mut [Node], mut old: impl Iterator<Item = &'e Element>) {
    let Some(style) = old
        .find(|e| e.name == "w:p")
        .and_then(|p| p.child("w:pPr"))
        .and_then(|p| p.child("w:pStyle"))
    else {
        return;
    };
    for p in new.iter_mut().filter_map(el_mut) {
        if p.name != "w:p" {
            continue;
        }
        if p.child("w:pPr").is_none() {
            p.children.insert(0, empty("w:pPr"));
        }
        if let Some(ppr) = child_mut(p, "w:pPr")
            && ppr.child("w:pStyle").is_none()
        {
            ppr.children.insert(0, Node::Element(style.clone()));
        }
    }
}

/// Puts new content into a list of blocks. Tables do not grow together
/// with those beside them, and the text does not end with a table. What
/// is added later behind the same block stands behind it.
fn insert(list: &mut Vec<Node>, to: usize, mut new: Vec<Node>, number: usize) {
    fn block(n: &Node) -> Option<&str> {
        el(n)
            .filter(|e| matches!(e.name.as_str(), "w:p" | "w:tbl" | "w:sdt" | "w:sectPr"))
            .map(|e| e.name.as_str())
    }
    let before = list[..to].iter().rev().find_map(block);
    let after = list[to..].iter().find_map(block);
    if new.is_empty() {
        // Nothing to put there, but tables stay apart, and the text does
        // not end with one or become empty.
        if before == Some("w:tbl") && matches!(after, Some("w:tbl" | "w:sectPr") | None) {
            new.push(between_tables());
        } else if before.is_none() && matches!(after, Some("w:sectPr") | None) {
            new.push(empty("w:p"));
        } else {
            return;
        }
    } else if before == Some("w:tbl") && new.iter().find_map(block) == Some("w:tbl") {
        new.insert(0, between_tables());
    }
    if new.iter().rev().find_map(block) == Some("w:tbl")
        && matches!(after, Some("w:tbl" | "w:sectPr") | None)
    {
        new.push(between_tables());
    }
    for e in new.iter_mut().filter_map(el_mut) {
        set_attr(e, AFTER, number.to_string());
    }
    list.splice(to..to, new);
}

/// Whether what a way leads to holds blocks to which others can be added:
/// the text of the document, a header, a footer, a note, the cell of a table
/// or a text box in them, or a content control around blocks there.
fn in_the_text(root: &Element, path: &[usize]) -> bool {
    let takes = |name: &str| {
        matches!(
            name,
            "w:body" | "w:tc" | "w:hdr" | "w:ftr" | "w:footnote" | "w:endnote" | "w:txbxContent"
        )
    };
    let mut e = root;
    let mut blocks = takes(&root.name);
    for &i in path {
        match e.children.get(i).and_then(el) {
            Some(next) if wrapper(&next.name) => e = next,
            Some(next) => {
                blocks = takes(&next.name);
                e = next;
            }
            None => return false,
        }
    }
    blocks
}

/// Refuses content that Word does not take in the place it goes to. `path`
/// leads there from the root of a part.
fn fits(root: &Element, path: &[usize], new: &[Node], what: &str) -> Result<(), Trouble> {
    let (mut cell, mut tight) = (false, None);
    let mut e = root;
    for i in path {
        match e.name.as_str() {
            "w:tc" | "w:hdr" | "w:ftr" => cell = true,
            "w:footnote" | "w:endnote" => tight = tight.or(Some("a note")),
            "w:txbxContent" => tight = Some("a text box"),
            _ => {}
        }
        match e.children.get(*i).and_then(el) {
            Some(next) => e = next,
            None => break,
        }
    }
    let mut stack: Vec<&Element> = new.iter().filter_map(el).collect();
    while let Some(e) = stack.pop() {
        let no = match e.name.as_str() {
            "w:sectPr" if cell || tight.is_some() => "a section",
            "w:footnoteReference" | "w:endnoteReference" if tight.is_some() => "a note",
            "w:commentReference" if tight == Some("a text box") => "a comment",
            "wps:wsp" | "wpg:wgp" | "wpc:wpc" if tight.is_some() => "a shape or a drawing",
            _ => {
                stack.extend(e.elements());
                continue;
            }
        };
        return Err(Trouble::hint(
            format!(
                "{what} stands in {}, where Word takes no {}",
                tight.unwrap_or("a cell, a header or a footer"),
                no.trim_start_matches("a ")
            ),
            "put it into the text of the document",
        ));
    }
    Ok(())
}

/// The ways to what holds a place: Word keeps a text box twice, for itself
/// and for programs that do not know the newer kind, and both are changed.
/// Gives the ways to the two, or the empty one to the part itself.
fn both(root: &Element, path: &[usize], holds: &dyn Fn(&Element) -> bool) -> Vec<Vec<usize>> {
    let mut e = root;
    for (depth, i) in path.iter().enumerate() {
        if e.name == "mc:AlternateContent" {
            let kept = e.children.iter().enumerate();
            return kept
                .filter(|(_, n)| el(n).is_some_and(holds))
                .map(|(k, _)| {
                    let mut way = path[..depth].to_vec();
                    way.push(k);
                    way
                })
                .collect();
        }
        match e.children.get(*i).and_then(el) {
            Some(next) => e = next,
            None => break,
        }
    }
    vec![Vec::new()]
}

/// Puts new content in place of the paragraphs a bookmark is around. The
/// bookmark stays, around what is new.
fn at_bookmark(stories: &mut [Story], name: &str, new: Vec<Node>) -> Result<(), Trouble> {
    const LINE: &str =
        "in Word, set the bookmark in a paragraph of its own, with nothing beside it";
    let shown = shorten(name);
    let mut found = None;
    for (s, story) in stories.iter().enumerate() {
        let mut path = Vec::new();
        if bookmark_path(&story.root, name, &mut path) {
            found = Some((s, path));
            break;
        }
    }
    let Some((at_story, path)) = found else {
        let mut names = Vec::new();
        for story in stories.iter() {
            bookmark_names(&story.root, &mut names);
        }
        return Err(Trouble::hint(
            format!("the file has no bookmark \"{shown}\""),
            if names.is_empty() {
                "it has no bookmarks at all; set one in Word (Insert, Bookmark)".to_owned()
            } else {
                format!("it has: {}", listed(&names))
            },
        ));
    };
    let story = &mut stories[at_story];
    let what = format!("the bookmark \"{shown}\"");
    fits(&story.root, &path, &new, &what)?;
    // Locks and fields around a text box hold for what is in it, too.
    free(&story.root, &path, Change::Blocks, &what)?;
    let holds = |e: &Element| bookmark_path(e, name, &mut Vec::new());
    for way in both(&story.root, &path, &holds) {
        let root = at_mut(&mut story.root, &way).ok_or_else(lost)?;
        around_bookmark(root, name, new.clone(), LINE)?;
    }
    story.touched = true;
    Ok(())
}

/// The same in a part, or in one of the two kinds Word keeps a text box in.
#[allow(clippy::too_many_lines)]
fn around_bookmark(
    root: &mut Element,
    name: &str,
    mut new: Vec<Node>,
    line: &'static str,
) -> Result<(), Trouble> {
    let shown = shorten(name);
    let note = matches!(root.name.as_str(), "w:footnotes" | "w:endnotes");
    let mut path = Vec::new();
    if !bookmark_path(root, name, &mut path) {
        return Err(lost());
    }
    let start = at(root, &path).ok_or_else(lost)?.clone();
    let id = start.attr("w:id").unwrap_or_default().to_owned();
    // The way to the list of blocks, and the block the bookmark starts in.
    let depth = (0..path.len())
        .rev()
        .find(|d| in_the_text(root, &path[..*d]))
        .unwrap_or(0);
    let (way, first) = (&path[..depth], path[depth]);
    let inside = depth + 1 < path.len();
    let plain_block = at(root, &path[..=depth]).is_some_and(|e| !inside || e.name == "w:p");
    if !in_the_text(root, way) || !plain_block || start.attr("w:colFirst").is_some() {
        return Err(Trouble::hint(
            format!("the bookmark \"{shown}\" stands around rows or cells of a table"),
            "new content goes into the text, into a cell, a header, a footer, a note or a text box; set the bookmark around paragraphs there, in Word",
        ));
    }
    let what = format!("the bookmark \"{shown}\"");
    free(root, &path[..=depth], Change::Blocks, &what)?;
    not_in_a_field(root, &path[..=depth])?;
    let same_number = root
        .descendants("w:bookmarkStart")
        .into_iter()
        .filter(|b| b.attr("w:id") == Some(id.as_str()))
        .count();
    if same_number > 1 {
        return Err(Trouble::hint(
            format!(
                "the bookmark \"{shown}\" has the same number as another one, so its end is not clear"
            ),
            "open the file in Word and save it once; Word numbers them anew",
        ));
    }
    let prompt_way = way.to_vec();
    let list = &mut at_mut(root, way).ok_or_else(lost)?.children;

    /// Whether there is anything to see before and behind the end (or the
    /// start) of the bookmark in a paragraph; `None` if it is not there.
    fn around(p: &Element, name: &str, id: &str) -> Option<(bool, bool)> {
        let mut sides = [false, false];
        let mut at = None;
        let mut stack = vec![p];
        while let Some(e) = stack.pop() {
            match e.name.as_str() {
                "w:pPr" | "w:rPr" | "w:sdtPr" | "w:sdtEndPr" => continue,
                n if n == name && e.attr("w:id") == Some(id) => at = Some(()),
                "w:t" | "w:delText" | "w:instrText" if text_of(e).is_empty() => {}
                "w:r"
                | "w:hyperlink"
                | "w:ins"
                | "w:del"
                | "w:sdt"
                | "w:sdtContent"
                | "w:smartTag"
                | "w:customXml"
                | "w:proofErr"
                | "w:lastRenderedPageBreak"
                | "w:p" => {}
                n if is_mark(n) => {}
                _ => sides[usize::from(at.is_some())] = true,
            }
            let kids: Vec<&Element> = e.elements().collect();
            stack.extend(kids.into_iter().rev());
        }
        at.map(|()| (sides[0], sides[1]))
    }
    let wide = || {
        Trouble::hint(
            format!("the bookmark \"{shown}\" is around a part of a paragraph"),
            line,
        )
    };
    let starts = el(&list[first]).ok_or_else(lost)?;
    if inside && around(starts, "w:bookmarkStart", &id).is_none_or(|(before, _)| before) {
        return Err(wide());
    }
    // The last block that goes, and whether the end goes with it.
    let mut last = None;
    for (i, node) in list.iter().enumerate().skip(first) {
        let Some(e) = el(node) else { continue };
        if e.name == "w:bookmarkEnd" && e.attr("w:id") == Some(id.as_str()) {
            last = Some((i, true));
            break;
        }
        if e.name != "w:p" {
            continue;
        }
        if let Some((before, behind)) = around(e, "w:bookmarkEnd", &id) {
            last = match (before, behind) {
                // Marked to the end of a paragraph, Word sets the end at
                // the start of the next one.
                (false, _) if i > first => Some((i - 1, false)),
                (_, false) => Some((i, true)),
                _ => return Err(wide()),
            };
            break;
        }
    }
    let Some((last, with_end)) = last else {
        return Err(wide());
    };
    // What goes is whole: nothing in it goes on outside.
    let mut all = Element::default();
    for node in &list[first..=last] {
        if let Some(e) = el(node) {
            if e.name == GONE || e.attr(AFTER).is_some() && !inside {
                // What an earlier change left or added goes as well.
            } else if !matches!(e.name.as_str(), "w:p" | "w:tbl" | "w:sdt") && !is_mark(&e.name) {
                return Err(wide());
            }
            if !e.descendants("w:sectPr").is_empty() {
                return Err(Trouble::hint(
                    format!(
                        "the bookmark \"{shown}\" holds the end of a section, which says how the pages before it look"
                    ),
                    line,
                ));
            }
        }
        all.children.push(node.clone());
    }
    drop_mark(&mut all, &id);
    holds_no_locked(&all, &format!("the bookmark \"{shown}\""))?;
    if let Some(what) = held_by_others(&all) {
        return Err(Trouble::hint(
            format!("the bookmark \"{shown}\" holds {what} that goes on outside it"),
            line,
        ));
    }
    // Text in a note is small.
    if note {
        look_like(&mut new, list[first..=last].iter().filter_map(el));
    }
    let mut end = start.clone();
    end.name = "w:bookmarkEnd".into();
    end.attrs.retain(|(k, _)| k == "w:id");
    let mut left = Vec::new();
    leavings(&list[first..=last], &mut left);
    let mut to = first + left.len();
    list.splice(first..=last, left);
    list.insert(to, Node::Element(start));
    to += 1;
    let before = list.len();
    insert(list, to, new, usize::MAX - 1);
    for e in list[to..].iter_mut().filter_map(el_mut) {
        e.attrs
            .retain(|(k, v)| k != AFTER || *v != (usize::MAX - 1).to_string());
    }
    if with_end {
        to += list.len() - before;
        list.insert(to, Node::Element(end));
    }
    no_prompt(root, &prompt_way);
    Ok(())
}

/// Takes the two ends of a bookmark out.
fn drop_mark(e: &mut Element, id: &str) {
    let mut stack = vec![e];
    while let Some(e) = stack.pop() {
        e.children.retain(|n| {
            !matches!(n, Node::Element(c)
                if c.name.starts_with("w:bookmark") && c.attr("w:id") == Some(id))
        });
        stack.extend(e.children.iter_mut().filter_map(el_mut));
    }
}

/// Puts new content into a content control around paragraphs.
fn into_control(stories: &mut [Story], name: &str, new: Vec<Node>) -> Result<(), Trouble> {
    let shown = shorten(name);
    let mut found: Vec<(usize, Vec<usize>)> = Vec::new();
    for key in ["w:tag", "w:alias"] {
        for (s, story) in stories.iter().enumerate() {
            let mut paths = Vec::new();
            control_paths(&story.root, key, name, &mut Vec::new(), &mut paths);
            found.extend(paths.into_iter().map(|p| (s, p)));
        }
        if !found.is_empty() {
            break;
        }
    }
    let holds = |e: &Element| {
        ["w:tag", "w:alias"].iter().any(|key| {
            let mut paths = Vec::new();
            control_paths(e, key, name, &mut Vec::new(), &mut paths);
            !paths.is_empty()
        })
    };
    // One in a text box is there twice, for Word and for older programs.
    let ways = match found.first() {
        Some((s, path)) => both(&stories[*s].root, path, &holds),
        None => Vec::new(),
    };
    let twice = ways.len() == found.len() && found.iter().all(|(s, _)| *s == found[0].0);
    if found.len() > 1 && !twice {
        return Err(Trouble::hint(
            format!("the file has several content controls \"{shown}\""),
            "new content goes to one place; give the control a tag of its own, in Word",
        ));
    }
    let Some((s, path)) = found.into_iter().next() else {
        if stories.iter().any(|s| crate::formfield::has(&s.root, name)) {
            return Err(Trouble::hint(
                format!("\"{shown}\" is an old form field, which takes no content"),
                "give it a \"text\", or use a rich text content control in Word",
            ));
        }
        return Err(Trouble::hint(
            format!("the file has no content control \"{shown}\""),
            "\"hieratic inspect\" lists those it has",
        ));
    };
    let story = &mut stories[s];
    fits(
        &story.root,
        &path,
        &new,
        &format!("the content control \"{shown}\""),
    )?;
    free(
        &story.root,
        &path,
        Change::Inside,
        &format!("the content control \"{shown}\""),
    )?;
    for way in ways {
        let root = at_mut(&mut story.root, &way).ok_or_else(lost)?;
        let mut paths = Vec::new();
        for key in ["w:tag", "w:alias"] {
            control_paths(root, key, name, &mut Vec::new(), &mut paths);
        }
        let path = paths.into_iter().next().ok_or_else(lost)?;
        fill_control(root, &path, &shown, new.clone())?;
    }
    story.touched = true;
    Ok(())
}

/// The same in a part, or in one of the two kinds Word keeps a text box in.
fn fill_control(
    root: &mut Element,
    path: &[usize],
    shown: &str,
    mut new: Vec<Node>,
) -> Result<(), Trouble> {
    let note = matches!(root.name.as_str(), "w:footnotes" | "w:endnotes");
    let outside = path.len() - 1;
    if !in_the_text(root, &path[..outside]) {
        return Err(Trouble::hint(
            format!("the content control \"{shown}\" does not stand around paragraphs of the text"),
            "in Word, put a rich text control around a whole paragraph, not in a line",
        ));
    }
    let what = format!("the content control \"{shown}\"");
    free(root, path, Change::Inside, &what)?;
    not_in_a_field(root, path)?;
    no_prompt(root, &path[..outside]);
    let sdt = at_mut(root, path).ok_or_else(lost)?;
    let pr = sdt.child("w:sdtPr").ok_or_else(lost)?;
    if is_locked(pr) {
        return Err(Trouble::hint(
            format!("the content control \"{shown}\" is locked against changes"),
            "take the lock off in Word (Developer, Properties), or leave the control alone",
        ));
    }
    if is_bound(pr) || control_kind(pr) != "rich text" {
        return Err(Trouble::hint(
            format!(
                "the content control \"{shown}\" holds {}, not content of any kind",
                if is_bound(pr) {
                    "a value that is stored elsewhere".to_owned()
                } else {
                    a(control_kind(pr))
                }
            ),
            "use a rich text control in Word, or give this one a text",
        ));
    }
    let content = sdt.child("w:sdtContent").ok_or_else(lost)?;
    if content
        .elements()
        .any(|e| !matches!(e.name.as_str(), "w:p" | "w:tbl" | "w:sdt" | GONE) && !is_mark(&e.name))
        || !content.descendants("w:sectPr").is_empty()
    {
        return Err(Trouble::hint(
            format!(
                "the content control \"{shown}\" holds the end of a section, rows or a tracked change"
            ),
            "in Word, put a rich text control around a whole paragraph of the text",
        ));
    }
    holds_no_locked(content, &what)?;
    if let Some(what) = held_by_others(content) {
        return Err(Trouble::hint(
            format!("the content control \"{shown}\" holds {what} that goes on outside it"),
            "take it out in Word first",
        ));
    }
    if let Some(pr) = child_mut(sdt, "w:sdtPr") {
        pr.children
            .retain(|n| !matches!(n, Node::Element(e) if e.name == "w:showingPlcHdr"));
    }
    let content = child_mut(sdt, "w:sdtContent").ok_or_else(lost)?;
    if note {
        look_like(&mut new, content.elements());
    }
    let mut left = Vec::new();
    leavings(&content.children, &mut left);
    content.children = left;
    // A cell, a header and a footer end with a paragraph.
    let ends = new.iter().rev().filter_map(el).find(|e| !is_mark(&e.name));
    if ends.is_some_and(|e| e.name == "w:tbl") {
        new.push(between_tables());
    }
    if new.is_empty() {
        content.children.push(empty("w:p"));
    } else {
        content.children.extend(new);
    }
    Ok(())
}

fn lost() -> Trouble {
    Trouble::new("the place cannot be found any more")
}

fn was_removed(what: &str) -> Trouble {
    Trouble::hint(
        format!("{what} was taken out by an earlier change"),
        "leave out one of the two changes",
    )
}

/// Some names, for a message.
pub(crate) fn listed(names: &[String]) -> String {
    let mut out: Vec<String> = names
        .iter()
        .take(10)
        .map(|n| format!("\"{}\"", shorten(n)))
        .collect();
    if names.len() > 10 {
        out.push("…".into());
    }
    out.join(", ")
}

/// The names of the bookmarks somebody set.
fn bookmark_names(root: &Element, out: &mut Vec<String>) {
    for start in root.descendants("w:bookmarkStart") {
        if let Some(name) = start.attr("w:name")
            && !name.starts_with('_')
            && !out.iter().any(|n| n == name)
        {
            out.push(name.to_owned());
        }
    }
}

/// The way to the start of a bookmark.
fn bookmark_path(e: &Element, name: &str, path: &mut Vec<usize>) -> bool {
    for (i, child) in e.children.iter().enumerate() {
        let Some(child) = el(child) else { continue };
        path.push(i);
        if child.name == "w:bookmarkStart" && child.attr("w:name") == Some(name) {
            return true;
        }
        if bookmark_path(child, name, path) {
            return true;
        }
        path.pop();
    }
    false
}

/// What a place stands in that takes no plain text, if anything.
fn not_for_text(root: &Element, path: &[usize]) -> Option<&'static str> {
    let mut e = root;
    for &i in path {
        match e.name.as_str() {
            "w:del" | "w:moveFrom" => return Some("text that was deleted or moved away"),
            "w:ruby" => return Some("a reading aid"),
            name if name.starts_with("m:") => return Some("a formula"),
            _ => {}
        }
        e = el(e.children.get(i)?)?;
    }
    None
}

/// Whether an element in a paragraph holds runs as the paragraph does.
fn keeps_runs(name: &str) -> bool {
    matches!(
        name,
        "w:sdt"
            | "w:sdtContent"
            | "w:customXml"
            | "w:smartTag"
            | "w:hyperlink"
            | "w:ins"
            | "w:moveTo"
            | "w:bdo"
            | "w:dir"
            | "w:fldSimple"
    )
}

/// Whether a place stands among the runs of a paragraph, and not among
/// paragraphs, rows or cells.
fn among_runs(root: &Element, path: &[usize]) -> bool {
    let mut inside = false;
    let mut e = root;
    for &i in path {
        inside = match e.name.as_str() {
            "w:p" => true,
            name => inside && keeps_runs(name),
        };
        match e.children.get(i).and_then(el) {
            Some(next) => e = next,
            None => return false,
        }
    }
    inside
}

/// Puts a new text between the two ends of a bookmark. Says whether the
/// part has the bookmark.
fn set_bookmark(root: &mut Element, name: &str, text: &str) -> Result<bool, Trouble> {
    let mut path = Vec::new();
    if !bookmark_path(root, name, &mut path) {
        return Ok(false);
    }
    let shown = shorten(name);
    let wide = || {
        Trouble::hint(
            format!("the bookmark \"{shown}\" does not lie within one paragraph"),
            "set the bookmark around words of one paragraph, in Word; whole paragraphs are changed with \"block\"",
        )
    };
    if let Some(what) = not_for_text(root, &path) {
        return Err(Trouble::hint(
            format!("the bookmark \"{shown}\" stands in {what}"),
            "set the bookmark around plain text, in Word",
        ));
    }
    let in_text = among_runs(root, &path);
    let Some((list, i)) = slot(root, &path) else {
        return Err(lost());
    };
    let Some(start) = el(&list[i]) else {
        return Err(lost());
    };
    if start.attr("w:colFirst").is_some() || start.attr("w:colLast").is_some() {
        return Err(Trouble::hint(
            format!("the bookmark \"{shown}\" marks columns of a table"),
            "give the rows new texts: {\"table\": 1, \"row\": 2, \"cells\": [\"…\"]}",
        ));
    }
    let Some(id) = start.attr("w:id").map(str::to_owned) else {
        return Err(Trouble::hint(
            format!("the bookmark \"{shown}\" has no number, so its end cannot be found"),
            "open the file in Word and save it again",
        ));
    };
    let Some(end) = list[i + 1..].iter().position(
        |n| matches!(n, Node::Element(e) if e.name == "w:bookmarkEnd" && e.attr("w:id") == Some(id.as_str())),
    ) else {
        return Err(wide());
    };
    let end = i + 1 + end;
    // What stands between the two: runs of text, and marks that stay.
    let mut props = None;
    for node in &list[i + 1..end] {
        let Some(e) = el(node) else { continue };
        match e.name.as_str() {
            "w:r" => {
                if let Some(what) = more_than_text(e) {
                    return Err(Trouble::hint(
                        format!(
                            "the bookmark \"{shown}\" holds {what}, which a new text would wipe out"
                        ),
                        "set the bookmark around plain text, in Word",
                    ));
                }
                if props.is_none() {
                    props = Some(e.child("w:rPr").map(look));
                }
            }
            "w:proofErr" => {}
            name if is_mark(name) => {}
            "w:p" | "w:tbl" | "w:tr" | "w:tc" | "w:sectPr" => return Err(wide()),
            _ => {
                let what = more_than_text(&Element {
                    name: String::new(),
                    attrs: Vec::new(),
                    children: vec![node.clone()],
                })
                .unwrap_or("more than plain text");
                return Err(Trouble::hint(
                    format!(
                        "the bookmark \"{shown}\" holds {what}, which a new text would wipe out"
                    ),
                    "set the bookmark around plain text, in Word",
                ));
            }
        }
    }
    // The start must stand among the runs of a paragraph.
    if !in_text {
        return Err(wide());
    }
    // An empty bookmark takes the look of the text beside it.
    let props = match props {
        Some(props) => props,
        None => list[..i]
            .iter()
            .rev()
            .chain(list[end..].iter())
            .filter_map(el)
            .find(|e| e.name == "w:r")
            .and_then(|r| r.child("w:rPr"))
            .map(look),
    };
    let old: Vec<&Element> = list[i + 1..end].iter().filter_map(el).collect();
    let new = in_place_of(&old, new_run(props.as_ref(), text));
    list.splice(i + 1..end, new);
    Ok(true)
}

/// The ways to the content controls with a tag or a title.
fn control_paths(
    e: &Element,
    key: &str,
    name: &str,
    path: &mut Vec<usize>,
    out: &mut Vec<Vec<usize>>,
) {
    for (i, child) in e.children.iter().enumerate() {
        let Some(child) = el(child) else { continue };
        path.push(i);
        if child.name == "w:sdt"
            && child
                .child("w:sdtPr")
                .is_some_and(|pr| val(pr, key) == Some(name))
        {
            out.push(path.clone());
        }
        control_paths(child, key, name, path, out);
        path.pop();
    }
}

/// What kind of content control this is, as `inspect` names it.
pub(crate) fn control_kind(pr: &Element) -> &'static str {
    for child in pr.elements() {
        let kind = match child.name.as_str() {
            "w14:checkbox" => "checkbox",
            "w:dropDownList" => "choice",
            "w:comboBox" => "choice or text",
            "w:date" => "date",
            "w:text" => "text",
            "w:richText" => "rich text",
            "w:picture" => "picture",
            "w:docPartObj" | "w:docPartList" => "building block",
            "w:group" => "group",
            "w15:repeatingSection" | "w15:repeatingSectionItem" => "repeating part",
            "w:citation" | "w:bibliography" => "citation",
            "w:equation" => "equation",
            _ => continue,
        };
        return kind;
    }
    "rich text"
}

/// The choices of a list, as what is shown and what is stored.
pub(crate) fn choices(pr: &Element) -> Vec<(String, String)> {
    pr.elements()
        .filter(|e| matches!(e.name.as_str(), "w:dropDownList" | "w:comboBox"))
        .flat_map(|list| list.elements())
        .filter(|item| item.name == "w:listItem")
        .map(|item| {
            let value = item.attr("w:value").unwrap_or_default();
            let shown = item.attr("w:displayText").unwrap_or(value);
            (shown.to_owned(), value.to_owned())
        })
        .collect()
}

pub(crate) fn is_locked(pr: &Element) -> bool {
    matches!(
        val(pr, "w:lock"),
        Some("contentLocked" | "sdtContentLocked")
    )
}

fn is_bound(pr: &Element) -> bool {
    pr.elements()
        .any(|e| matches!(e.name.as_str(), "w:dataBinding" | "w15:dataBinding"))
}

/// Gives one content control a new text, or ticks it.
pub(crate) fn set_control(
    sdt: &mut Element,
    name: &str,
    text: Option<&str>,
    checked: Option<bool>,
) -> Result<(), Trouble> {
    let shown = shorten(name);
    let Some(pr) = sdt.child("w:sdtPr") else {
        return Err(lost());
    };
    if sdt.elements().filter(|e| e.name == "w:sdtPr").count() > 1 {
        return Err(Trouble::hint(
            format!("the content control \"{shown}\" says twice what it is"),
            "open the file in Word and save it again",
        ));
    }
    if is_locked(pr) {
        return Err(Trouble::hint(
            format!("the content control \"{shown}\" is locked against changes"),
            "take the lock off in Word (Developer, Properties), or leave the control alone",
        ));
    }
    let kind = control_kind(pr);
    let waiting = pr.child("w:showingPlcHdr").is_some();
    let own = pr.child("w:rPr").map(look);
    let mut new_text_value;
    let mut props: Option<Option<Element>> = None;
    let mut last_value = None;
    match (text, checked) {
        (_, Some(on)) => {
            let Some(checkbox) = pr.child("w14:checkbox") else {
                return Err(Trouble::hint(
                    format!(
                        "the content control \"{shown}\" is no checkbox: it holds {}",
                        a(kind)
                    ),
                    "give it a text: {\"control\": …, \"text\": \"…\"}",
                ));
            };
            let state = checkbox.child(if on {
                "w14:checkedState"
            } else {
                "w14:uncheckedState"
            });
            let sign = state
                .and_then(|s| s.attr("w14:val"))
                .and_then(|v| u32::from_str_radix(v, 16).ok())
                .and_then(char::from_u32)
                .filter(|c| crate::xml::is_xml_char(*c) && !c.is_control())
                .unwrap_or(if on { '\u{2612}' } else { '\u{2610}' });
            let font = state
                .and_then(|s| s.attr("w14:font"))
                .filter(|f| !f.trim().is_empty() && f.chars().count() <= 64)
                .unwrap_or("MS Gothic")
                .to_owned();
            new_text_value = sign.to_string();
            // The sign needs the font it was drawn for.
            let mut look = Element {
                name: "w:rPr".into(),
                ..Element::default()
            };
            look.children.push(Node::Element(Element {
                name: "w:rFonts".into(),
                attrs: ["w:ascii", "w:hAnsi", "w:eastAsia", "w:cs"]
                    .iter()
                    .map(|k| ((*k).to_owned(), font.clone()))
                    .collect(),
                children: Vec::new(),
            }));
            props = Some(Some(look));
        }
        (Some(text), None) => {
            new_text_value = text.to_owned();
            match kind {
                "text" | "rich text" | "date" => {}
                "choice" | "choice or text" => {
                    let all = choices(pr);
                    // What the reader sees counts before what is stored.
                    match all
                        .iter()
                        .find(|(shown, _)| shown == text)
                        .or_else(|| all.iter().find(|(_, value)| value == text))
                    {
                        Some((shown, value)) => {
                            new_text_value = shown.clone();
                            last_value = Some(value.clone());
                        }
                        None if kind == "choice" => {
                            let names: Vec<String> = all.into_iter().map(|(s, _)| s).collect();
                            return Err(Trouble::hint(
                                format!(
                                    "the content control \"{shown}\" has no choice \"{}\"",
                                    shorten(text)
                                ),
                                format!("it has: {}", listed(&names)),
                            ));
                        }
                        None => {}
                    }
                }
                "checkbox" => {
                    return Err(Trouble::hint(
                        format!("the content control \"{shown}\" is a checkbox"),
                        "tick it with {\"control\": …, \"checked\": true}",
                    ));
                }
                other => {
                    return Err(Trouble::hint(
                        format!(
                            "the content control \"{shown}\" holds {}, not a text",
                            a(other)
                        ),
                        "change it in Word",
                    ));
                }
            }
            // The grey words that ask for input look different from
            // what is put in.
            if waiting {
                props = Some(own);
            }
        }
        (None, None) => return Ok(()),
    }
    let Some(content) = child_mut(sdt, "w:sdtContent") else {
        return Err(Trouble::hint(
            format!("the content control \"{shown}\" has no content"),
            "open the file in Word and save it again",
        ));
    };
    let wipes = |what: &str| {
        Trouble::hint(
            format!(
                "the content control \"{shown}\" holds {what}, which a new text would wipe out"
            ),
            "change it in Word",
        )
    };
    let has = |content: &Element, name: &str| content.elements().any(|e| e.name == name);
    let props_ref = props.as_ref().and_then(|p| p.as_ref());
    // With the look given, the old run says nothing about the new one.
    let blank = Element {
        name: "w:rPr".into(),
        ..Element::default()
    };
    let props_ref = match (&props, props_ref) {
        (Some(None), _) => Some(&blank),
        (_, given) => given,
    };
    if has(content, "w:tr") {
        return Err(wipes("rows of a table"));
    } else if has(content, "w:tc") {
        let mut found = Vec::new();
        cells_mut(content, &mut found);
        if found.len() > 1 {
            return Err(wipes("several cells of a table"));
        }
        for cell in found {
            set_cell_text(cell, &new_text_value, props_ref).map_err(wipes)?;
        }
    } else if has(content, "w:p") || has(content, "w:tbl") {
        let p = one_paragraph(content, &new_text_value, props_ref).map_err(wipes)?;
        content.children = vec![Node::Element(p)];
    } else {
        if let Some(what) = more_than_text(content) {
            return Err(wipes(what));
        }
        let own = {
            let mut found = Vec::new();
            runs(content, &mut found);
            found
                .iter()
                .find(|r| r.child("w:t").is_some())
                .or(found.first())
                .and_then(|r| r.child("w:rPr"))
                .map(look)
        };
        let props = props_ref.or(own.as_ref());
        content.children = in_place_of(&[&*content], new_run(props, &new_text_value));
    }
    let Some(pr) = child_mut(sdt, "w:sdtPr") else {
        return Err(lost());
    };
    pr.children
        .retain(|n| !matches!(n, Node::Element(e) if e.name == "w:showingPlcHdr"));
    for child in pr.children.iter_mut().filter_map(el_mut) {
        match child.name.as_str() {
            "w14:checkbox" => {
                if let Some(on) = checked {
                    let value = if on { "1" } else { "0" };
                    match child_mut(child, "w14:checked") {
                        Some(state) => set_attr(state, "w14:val", value.into()),
                        None => child.children.insert(
                            0,
                            Node::Element(Element {
                                name: "w14:checked".into(),
                                attrs: vec![("w14:val".into(), value.into())],
                                children: Vec::new(),
                            }),
                        ),
                    }
                }
            }
            "w:dropDownList" | "w:comboBox" => {
                child.attrs.retain(|(k, _)| k != "w:lastValue");
                if let Some(value) = &last_value {
                    child.attrs.push(("w:lastValue".into(), value.clone()));
                }
            }
            // The date the control stood for is not the new text.
            "w:date" => child.attrs.retain(|(k, _)| k != "w:fullDate"),
            _ => {}
        }
    }
    Ok(())
}

/// "a" or "an" before a word.
fn a(word: &str) -> String {
    if word.starts_with(['a', 'e', 'i', 'o', 'u']) {
        format!("an {word}")
    } else {
        format!("a {word}")
    }
}

// ---------------------------------------------------------------------------
// Looking at a file
// ---------------------------------------------------------------------------

/// The text of a paragraph, a table cell or anything else, in reading
/// order. A tab is a tab, a line break a line end; cells and paragraphs
/// are set apart by a space. Says whether it came to the end: it stops
/// after enough text, and after enough pieces without any.
fn plain(nodes: &[Node], out: &mut String, room: usize) -> bool {
    const PIECES: usize = 5000;
    let mut left = PIECES;
    let first = nodes.len().min(PIECES + 1);
    let mut stack: Vec<&Element> = nodes[..first].iter().filter_map(el).collect();
    stack.reverse();
    while let Some(e) = stack.pop() {
        if out.len() > room || left == 0 {
            return false;
        }
        left -= 1;
        match e.name.as_str() {
            "w:t" => out.push_str(&text_of(e)),
            "w:tab" | "w:ptab" => out.push('\t'),
            "w:br" | "w:cr" => out.push('\n'),
            "w:pPr" | "w:rPr" | "w:del" | "w:moveFrom" | "w:instrText" | "w:sdtPr" => {}
            _ => {
                let mut inner: Vec<&Element> = e.elements().collect();
                // Of two copies of a drawing one is read.
                if e.name == "mc:AlternateContent" {
                    inner.truncate(1);
                }
                inner.reverse();
                if matches!(e.name.as_str(), "w:p" | "w:tc")
                    && !out.is_empty()
                    && !out.ends_with([' ', '\n'])
                {
                    out.push(' ');
                }
                stack.extend(inner);
            }
        }
    }
    first == nodes.len()
}

pub(crate) fn cut(text: &str) -> String {
    let mut out: String = text.chars().take(SHOWN).collect();
    if text.chars().count() > SHOWN {
        out.push('…');
    }
    out
}

fn shown_text(e: &Element) -> String {
    shown_nodes(&e.children)
}

pub(crate) fn shown_nodes(nodes: &[Node]) -> String {
    let mut text = String::new();
    let whole = plain(nodes, &mut text, SHOWN * 8);
    let mut shown = cut(text.trim());
    if !whole && !shown.ends_with('…') {
        shown.push('…');
    }
    shown
}

/// The kind of a part, by what it holds.
pub(crate) fn story_kind(root: &Element) -> &'static str {
    match root.name.as_str() {
        "w:document" => "document",
        "w:hdr" => "header",
        "w:ftr" => "footer",
        "w:footnotes" => "footnotes",
        "w:endnotes" => "endnotes",
        "w:comments" => "comments",
        _ => "other",
    }
}

/// The blocks of a part with the way to each, for what stands in them.
fn block_ways(root: &Element) -> BTreeMap<Vec<usize>, usize> {
    fn walk(
        e: &Element,
        path: &mut Vec<usize>,
        number: &mut usize,
        out: &mut BTreeMap<Vec<usize>, usize>,
    ) {
        for (i, child) in e.children.iter().enumerate() {
            let Some(child) = el(child) else { continue };
            path.push(i);
            if matches!(child.name.as_str(), "w:p" | "w:tbl") {
                *number += 1;
                out.insert(path.clone(), *number);
            } else if wrapper(&child.name) || child.name == "w:body" {
                walk(child, path, number, out);
            }
            path.pop();
        }
    }
    let mut out = BTreeMap::new();
    if blocks_of(root).is_some() {
        walk(root, &mut Vec::new(), &mut 0, &mut out);
    }
    out
}

/// What each part with text is called where a place is named: "document",
/// "header 1", "header 2", "footer 1" and so on, in their order.
pub(crate) fn story_names(stories: &[Story]) -> Vec<String> {
    let (mut headers, mut footers) = (0usize, 0usize);
    stories
        .iter()
        .map(|story| match story_kind(&story.root) {
            "header" => {
                headers += 1;
                format!("header {headers}")
            }
            "footer" => {
                footers += 1;
                format!("footer {footers}")
            }
            kind => kind.to_owned(),
        })
        .collect()
}

/// A section of a document, with the headers and footers its pages show,
/// also those it has from the section before.
pub(crate) struct Section<'a> {
    /// What says how its pages look.
    pub element: &'a Element,
    /// Whether it is a footer, the kind of pages and the relationship.
    pub margins: BTreeMap<(bool, &'a str), &'a str>,
}

pub(crate) fn sections(document: &Element) -> Vec<Section<'_>> {
    let mut out: Vec<Section> = Vec::new();
    let mut stack = vec![document];
    while let Some(e) = stack.pop() {
        if e.name != "w:sectPr" {
            let kids: Vec<&Element> = e.elements().collect();
            stack.extend(kids.into_iter().rev());
            continue;
        }
        let mut margins = out.last().map(|s| s.margins.clone()).unwrap_or_default();
        let mut own = BTreeSet::new();
        for child in e.elements() {
            let footer = match child.name.as_str() {
                "w:headerReference" => false,
                "w:footerReference" => true,
                _ => continue,
            };
            let pages = child
                .attr("w:type")
                .filter(|pages| matches!(*pages, "first" | "even"))
                .unwrap_or("default");
            // Of two for the same pages the first counts.
            if let Some(id) = child.attr("r:id")
                && own.insert((footer, pages))
            {
                margins.insert((footer, pages), id);
            }
        }
        out.push(Section {
            element: e,
            margins,
        });
    }
    out
}

/// The pages each header and footer stands on, by the name of its part, in
/// words. `parts` gives the part of a relationship; `even` says whether
/// the file tells even pages from odd ones.
pub(crate) fn shown_on(
    document: &Element,
    parts: &BTreeMap<String, String>,
    even: bool,
) -> BTreeMap<String, Vec<String>> {
    let mut out: BTreeMap<String, Vec<String>> = Default::default();
    for (i, section) in sections(document).iter().enumerate() {
        let first = section
            .element
            .child("w:titlePg")
            .is_some_and(|e| !matches!(e.attr("w:val"), Some("0" | "false" | "off")));
        for ((_, pages), id) in &section.margins {
            let what = match *pages {
                "first" if first => "first page of section",
                "even" if even => "even pages of section",
                "default" => "section",
                _ => continue,
            };
            if let Some(part) = parts.get(*id) {
                let list = out.entry(part.clone()).or_default();
                if list.len() < ROWS_SHOWN {
                    list.push(format!("{what} {}", i + 1));
                }
            }
        }
    }
    out
}

fn describe_blocks(
    e: &Element,
    styles: &BTreeMap<String, String>,
    block: &mut usize,
    table: &mut usize,
    blocks: &mut Vec<Value>,
    tables: &mut Vec<Value>,
) {
    for child in e.elements() {
        match child.name.as_str() {
            "w:p" => {
                *block += 1;
                if blocks.len() >= LISTED {
                    continue;
                }
                let mut entry = serde_json::Map::new();
                entry.insert("block".into(), json!(*block));
                entry.insert("kind".into(), json!("paragraph"));
                if let Some(id) = child.child("w:pPr").and_then(|p| val(p, "w:pStyle")) {
                    let name = styles.get(id).map_or(id, String::as_str);
                    entry.insert("style".into(), json!(cut(name)));
                }
                entry.insert("text".into(), json!(shown_text(child)));
                blocks.push(Value::Object(entry));
            }
            "w:tbl" => {
                *block += 1;
                *table += 1;
                let mut all = Vec::new();
                rows(child, &mut all);
                if blocks.len() < LISTED {
                    blocks.push(json!({
                        "block": *block,
                        "kind": "table",
                        "table": *table,
                        "rows": all.len(),
                    }));
                }
                if tables.len() < LISTED {
                    let shown: Vec<Value> = all
                        .iter()
                        .take(ROWS_SHOWN)
                        .map(|row| {
                            let mut found = Vec::new();
                            cells(row, &mut found);
                            Value::Array(found.iter().map(|c| json!(shown_text(c))).collect())
                        })
                        .collect();
                    let mut entry = serde_json::Map::new();
                    entry.insert("table".into(), json!(*table));
                    entry.insert("block".into(), json!(*block));
                    entry.insert("rows".into(), json!(all.len()));
                    entry.insert("cells".into(), Value::Array(shown));
                    tables.push(Value::Object(entry));
                }
            }
            name if wrapper(name) => describe_blocks(child, styles, block, table, blocks, tables),
            _ => {}
        }
    }
}

/// For the place of each start of a bookmark in a list the place of its
/// end behind it, if the end is in the same list.
fn bookmark_ends(list: &[Node]) -> BTreeMap<usize, usize> {
    let mut out = BTreeMap::new();
    let mut next = BTreeMap::new();
    for (i, node) in list.iter().enumerate().rev() {
        let Some(e) = el(node) else { continue };
        let id = e.attr("w:id").unwrap_or_default();
        match e.name.as_str() {
            "w:bookmarkEnd" => {
                next.insert(id, i);
            }
            "w:bookmarkStart" => {
                if let Some(end) = next.get(id) {
                    out.insert(i, *end);
                }
            }
            _ => {}
        }
    }
    out
}

/// What a file holds that changes can name, as JSON; nothing if it takes
/// too long.
pub(crate) fn describe<'t>(
    stories: &[Story],
    part: &dyn Fn(&str, &str) -> Option<Element>,
    drawn: impl Iterator<Item = &'t String>,
    styles: &BTreeMap<String, String>,
    pages: &BTreeMap<String, Vec<String>>,
    deadline: Option<std::time::Instant>,
) -> Option<Value> {
    let mut seen = 0usize;
    let mut blocks = Vec::new();
    let mut tables = Vec::new();
    let (mut block, mut table) = (0, 0);
    let mut bookmarks = Vec::new();
    let mut controls = Vec::new();
    let mut placeholders: Vec<String> = Vec::new();
    let mut parts = BTreeMap::new();
    let (mut headers, mut footers) = (Vec::new(), Vec::new());
    let mut images = Vec::new();
    let mut charts = Vec::new();
    let mut listed_there = 0usize;
    let names = story_names(stories);
    for (story, name_of_part) in stories.iter().zip(&names) {
        let kind = story_kind(&story.root);
        match kind {
            "header" | "footer" => {
                let (mut own, mut own_tables) = (Vec::new(), Vec::new());
                let mut block = 0;
                if listed_there < LISTED {
                    describe_blocks(
                        &story.root,
                        styles,
                        &mut block,
                        &mut 0,
                        &mut own,
                        &mut own_tables,
                    );
                }
                listed_there += own.len();
                let mut entry = serde_json::Map::new();
                entry.insert("in".into(), json!(name_of_part));
                entry.insert(
                    "pages".into(),
                    json!(pages.get(&story.name).map_or(&[][..], Vec::as_slice)),
                );
                entry.insert("blocks".into(), Value::Array(own));
                if block > LISTED {
                    entry.insert("blocks_in_all".into(), json!(block));
                }
                entry.insert("tables".into(), Value::Array(own_tables));
                if kind == "header" {
                    &mut headers
                } else {
                    &mut footers
                }
                .push(Value::Object(entry));
            }
            "footnotes" | "endnotes" | "comments" => {
                // The two lines that set notes apart from the text are
                // no notes.
                let count = story
                    .root
                    .elements()
                    .filter(|e| !matches!(e.attr("w:type"), Some(t) if t != "normal"))
                    .count();
                *parts.entry(kind.to_owned()).or_insert(0usize) += count;
            }
            _ => {}
        }
        if kind == "document"
            && let Some(body) = story.root.child("w:body")
        {
            describe_blocks(
                body,
                styles,
                &mut block,
                &mut table,
                &mut blocks,
                &mut tables,
            );
        }
        if kind == "comments" {
            continue;
        }
        if story.root.descendants("a:blip").len() + story.root.descendants("v:imagedata").len() > 0
        {
            let ways = block_ways(&story.root);
            let block_of =
                |path: &[usize]| (1..=path.len()).find_map(|n| ways.get(&path[..n]).copied());
            crate::imagery::describe(&story.root, name_of_part, &block_of, &mut images, LISTED);
        }
        if !story.root.descendants("a:graphicData").is_empty() {
            let ways = block_ways(&story.root);
            let block_of =
                |path: &[usize]| (1..=path.len()).find_map(|n| ways.get(&path[..n]).copied());
            let part = |id: &str| part(&story.name, id);
            let most = 200usize.saturating_sub(charts.len());
            charts.extend(crate::charting::describe(
                &story.root,
                name_of_part,
                &part,
                &block_of,
                most,
                deadline,
            )?);
        }
        let mut stack = vec![(&story.root, false)];
        while let Some((e, inside)) = stack.pop() {
            seen += 1;
            if seen.is_multiple_of(256) && deadline.is_some_and(|d| std::time::Instant::now() >= d)
            {
                return None;
            }
            let inside = match e.name.as_str() {
                "w:p" => true,
                name => inside && keeps_runs(name),
            };
            let ends = bookmark_ends(&e.children);
            for (i, node) in e.children.iter().enumerate() {
                let Some(start) = el(node) else { continue };
                let Some(name) = start.attr("w:name") else {
                    continue;
                };
                if start.name != "w:bookmarkStart"
                    || name.starts_with('_')
                    || bookmarks.len() >= LISTED
                {
                    continue;
                }
                let end = ends.get(&i);
                let mut entry = serde_json::Map::new();
                entry.insert("bookmark".into(), json!(cut(name)));
                entry.insert("in".into(), json!(name_of_part));
                match end {
                    Some(end) if inside => {
                        let between = &e.children[i + 1..*end];
                        entry.insert("text".into(), json!(shown_nodes(between)));
                    }
                    _ => {
                        entry.insert("more_than_one_paragraph".into(), json!(true));
                    }
                }
                bookmarks.push(Value::Object(entry));
            }
            crate::formfield::describe(e, name_of_part, &mut controls, LISTED);
            for key in ["descr", "title", "alt"] {
                for (range, tag) in e
                    .attr(key)
                    .filter(|text| text.contains("{{"))
                    .map(|text| (text, find_tags(text)))
                    .into_iter()
                    .flat_map(|(text, tags)| {
                        tags.into_iter()
                            .map(move |(range, tag)| (text[range].to_owned(), tag))
                    })
                {
                    if tag.is_some()
                        && placeholders.len() < LISTED
                        && !placeholders.contains(&range)
                    {
                        placeholders.push(range);
                    }
                }
            }
            match e.name.as_str() {
                "w:p" => {
                    let mut text = String::new();
                    for t in e.descendants("w:t") {
                        text.push_str(&text_of(t));
                        if text.len() > 100_000 {
                            break;
                        }
                    }
                    if text.contains("{{") {
                        for (range, tag) in find_tags(&text) {
                            let raw = text[range].to_owned();
                            if tag.is_some()
                                && placeholders.len() < LISTED
                                && !placeholders.contains(&raw)
                            {
                                placeholders.push(raw);
                            }
                        }
                    }
                }
                "w:sdt" => {
                    if let Some(pr) = e.child("w:sdtPr")
                        && controls.len() < LISTED
                    {
                        let tag = val(pr, "w:tag").filter(|t| !t.is_empty());
                        let title = val(pr, "w:alias").filter(|t| !t.is_empty());
                        let kind_of = control_kind(pr);
                        let mut entry = serde_json::Map::new();
                        if let Some(name) = tag.or(title) {
                            entry.insert("control".into(), json!(cut(name)));
                        }
                        if let Some(title) = title {
                            entry.insert("title".into(), json!(cut(title)));
                        }
                        entry.insert("kind".into(), json!(kind_of));
                        entry.insert("in".into(), json!(name_of_part));
                        if let Some(checkbox) = pr.child("w14:checkbox") {
                            let on = checkbox
                                .child("w14:checked")
                                .and_then(|c| c.attr("w14:val"))
                                .is_some_and(|v| matches!(v, "1" | "true" | "on"));
                            entry.insert("checked".into(), json!(on));
                        } else if let Some(content) = e.child("w:sdtContent") {
                            if pr.child("w:showingPlcHdr").is_some() {
                                entry.insert("empty".into(), json!(true));
                            }
                            entry.insert("text".into(), json!(shown_text(content)));
                        }
                        let all = choices(pr);
                        if !all.is_empty() {
                            entry.insert(
                                "choices".into(),
                                Value::Array(
                                    all.iter().take(100).map(|(s, _)| json!(cut(s))).collect(),
                                ),
                            );
                        }
                        if is_locked(pr) {
                            entry.insert("locked".into(), json!(true));
                        }
                        if is_bound(pr) {
                            entry.insert("stored_elsewhere".into(), json!(true));
                        }
                        controls.push(Value::Object(entry));
                    }
                }
                _ => {}
            }
            let mut inner: Vec<(&Element, bool)> = e.elements().map(|c| (c, inside)).collect();
            inner.reverse();
            stack.extend(inner);
        }
    }
    let mut columns = Vec::new();
    for story in stories {
        crate::merge::columns(&story.root, &mut columns);
    }
    for tag in drawn {
        if placeholders.len() < LISTED && !placeholders.contains(tag) {
            placeholders.push(tag.clone());
        }
    }
    let mut out = serde_json::Map::new();
    out.insert("blocks".into(), Value::Array(blocks));
    if block > LISTED {
        out.insert("blocks_in_all".into(), json!(block));
    }
    out.insert("tables".into(), Value::Array(tables));
    out.insert("headers".into(), Value::Array(headers));
    out.insert("footers".into(), Value::Array(footers));
    out.insert("images".into(), Value::Array(images));
    out.insert("charts".into(), Value::Array(charts));
    out.insert("bookmarks".into(), Value::Array(bookmarks));
    out.insert("controls".into(), Value::Array(controls));
    out.insert("placeholders".into(), json!(placeholders));
    let mut columns = crate::merge::listed(columns);
    if !columns.is_empty() {
        columns.truncate(LISTED);
        out.insert("merge_fields".into(), json!(columns));
    }
    let (tracked, all) = crate::revision::describe(stories, LISTED);
    out.insert("tracked_changes".into(), Value::Array(tracked));
    if all > LISTED {
        out.insert("tracked_changes_in_all".into(), json!(all));
    }
    for (name, count) in parts {
        out.insert(name, json!(count));
    }
    Some(Value::Object(out))
}
