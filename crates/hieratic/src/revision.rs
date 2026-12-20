//! Tracked changes in an existing file: showing what a request changes as
//! tracked, and accepting or rejecting what the file holds.
//!
//! The changes themselves know nothing of this. Every paragraph, row and
//! cell is given a name before they begin, and afterwards the text is
//! compared with what it was: what kept its name is compared word by word,
//! what lost it was taken out, and what has none is new.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::time::Instant;

use serde_json::{Value, json};

use crate::edit::{Trouble, empty, new_text, shorten, text_of};
use crate::places::{
    BLOCK, GONE, ROW, Story, TABLE, cut, el_mut, gone, is_mark, set_attr, wrapper,
};
use crate::track::{self, Mark, signature};
use crate::xml::{Element, Node};

/// The name an element keeps through all changes. It cannot stand in XML
/// and is taken out before the file is written.
pub(crate) const SAME: &str = "\u{1}same";

/// The most steps all comparing may take together.
const WORK: usize = 200_000_000;
/// The largest table of words two versions of a line are compared with.
const GRID: usize = 4_000_000;

fn el(node: &Node) -> Option<&Element> {
    match node {
        Node::Element(e) => Some(e),
        Node::Text(_) => None,
    }
}

/// Whether an element only says where a bookmark or a comment begins or
/// ends.
fn mark(name: &str) -> bool {
    is_mark(name) || matches!(name, "w:commentRangeStart" | "w:commentRangeEnd")
}

/// What can hold text in a line, and is compared inside.
fn holder(name: &str) -> bool {
    matches!(
        name,
        "w:hyperlink"
            | "w:sdt"
            | "w:smartTag"
            | "w:customXml"
            | "w:fldSimple"
            | "w:dir"
            | "w:bdo"
            | "w:ins"
            | "w:moveTo"
    )
}

/// Gives every paragraph, table, row and cell its name.
pub(crate) fn name_all(root: &mut Element, next: &mut usize) {
    crate::template::each_mut(root, &mut |e| {
        if matches!(
            e.name.as_str(),
            "w:p" | "w:tbl" | "w:tr" | "w:tc" | "w:footnote" | "w:endnote"
        ) || holder(&e.name)
        {
            *next += 1;
            e.attrs.push((SAME.to_owned(), next.to_string()));
        }
    });
}

/// Takes the names out again.
pub(crate) fn unname(root: &mut Element) {
    crate::template::each_mut(root, &mut |e| e.attrs.retain(|(k, _)| k != SAME));
}

/// What stands side by side in an element.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Level {
    Blocks,
    Rows,
    Cells,
}

impl Level {
    fn holds(self, e: &Element) -> bool {
        match e.name.as_str() {
            "w:p" | "w:tbl" => self == Self::Blocks,
            "w:tr" => self == Self::Rows,
            "w:tc" => self == Self::Cells,
            "w:sdt" | "w:customXml" => true,
            _ => false,
        }
    }
}

/// Whether a piece of a line is the same, gone or new.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Way {
    Same,
    Gone,
    New,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// A word, or a sign that is none.
    Word,
    /// White space.
    Space,
    /// Something that is taken as a whole: a picture, a field, a tab.
    Whole,
    /// Something that is compared inside if it differs.
    Holder,
    /// The start or the end of a bookmark or a comment.
    Mark,
    /// A part of a field that goes on in other paragraphs. It stays.
    Torn,
}

/// The smallest piece of a line.
struct Token<'n> {
    kind: Kind,
    /// What two pieces are told apart by.
    key: String,
    /// What stands in the line: links and controls in one another are not
    /// copied at every level.
    nodes: Vec<Cow<'n, Node>>,
    /// How much text it is.
    size: usize,
}

impl Token<'_> {
    /// What the mark of a bookmark or a comment is told apart by.
    fn mark(&self) -> Option<(String, String)> {
        if self.kind != Kind::Mark {
            return None;
        }
        self.nodes.first().and_then(|n| el(n)).map(mark_key)
    }
}

/// Who signs the changes, and the numbers they get.
pub(crate) struct Pen<'a> {
    author: &'a str,
    date: Option<&'a str>,
    used: BTreeSet<u32>,
    /// The numbers of the changes that were there before.
    theirs: BTreeSet<u32>,
    last: u32,
    /// The marks of bookmarks and comments that the changed text still has:
    /// what comes back does so without them.
    kept: BTreeSet<(String, String)>,
    work: usize,
    deadline: Option<Instant>,
}

impl<'a> Pen<'a> {
    pub fn new(
        author: &'a str,
        date: Option<&'a str>,
        stories: &[Story],
        before: &[Element],
        deadline: Option<Instant>,
    ) -> Self {
        let mut used = BTreeSet::new();
        let mut theirs = BTreeSet::new();
        let number = |e: &Element| e.attr("w:id").and_then(|v| v.trim().parse::<u32>().ok());
        for root in before {
            for name in ["w:ins", "w:del"] {
                theirs.extend(root.descendants(name).into_iter().filter_map(number));
            }
        }
        // What was taken out comes back with its numbers.
        for root in stories.iter().map(|s| &s.root).chain(before) {
            let mut stack = vec![root];
            while let Some(e) = stack.pop() {
                used.extend(number(e));
                stack.extend(e.elements());
            }
        }
        // Word takes 31 bits.
        let last = used
            .last()
            .map_or(0, |n| (*n).min(i32::MAX as u32 - 10_000_000));
        Self {
            author,
            date,
            used,
            theirs,
            last,
            kept: BTreeSet::new(),
            work: WORK,
            deadline,
        }
    }

    fn id(&mut self) -> u32 {
        loop {
            self.last += 1;
            if !self.used.contains(&self.last) {
                return self.last;
            }
        }
    }

    /// Whether a mark is one of those given here.
    fn own(&self, e: &Element) -> bool {
        e.attr("w:id")
            .and_then(|v| v.parse::<u32>().ok())
            .is_some_and(|n| !self.used.contains(&n))
    }

    fn mark(&self, deleted: bool) -> Mark<'a> {
        Mark {
            deleted,
            author: self.author,
            date: self.date,
        }
    }

    fn blocks(&mut self, nodes: &mut [Node], deleted: bool) {
        let mark = self.mark(deleted);
        track::blocks(nodes, &mark, &mut || self.id());
    }

    fn runs(&mut self, nodes: Vec<Node>, deleted: bool) -> Vec<Node> {
        let mark = self.mark(deleted);
        track::runs(nodes, &mark, &mut || self.id())
    }

    fn in_time(&self) -> Result<(), Trouble> {
        match self.deadline {
            Some(d) if Instant::now() >= d => Err(Trouble::new("changing the file takes too long")),
            _ => Ok(()),
        }
    }

    /// Marks in a part what is not as it was in `old`.
    pub fn story(&mut self, old: &Element, new: &mut Element) -> Result<(), Trouble> {
        if old == new {
            return Ok(());
        }
        self.kept.clear();
        let mut stack = vec![&*new];
        while let Some(e) = stack.pop() {
            if mark(&e.name) {
                self.kept.insert(mark_key(e));
            }
            stack.extend(e.elements());
        }
        let nothing = Element::default();
        match new.name.as_str() {
            "w:document" => {
                let was = old.child("w:body").unwrap_or(&nothing);
                for body in new.children.iter_mut() {
                    if let Node::Element(body) = body
                        && body.name == "w:body"
                    {
                        self.text(was, body)?;
                        self.last_page(was, body);
                    }
                }
            }
            "w:footnotes" | "w:endnotes" => {
                let was: BTreeMap<&str, &Element> = old
                    .elements()
                    .filter_map(|e| Some((e.attr(SAME)?, e)))
                    .collect();
                for note in new.children.iter_mut() {
                    // A note that is new comes and goes with its sign.
                    if let Node::Element(note) = note
                        && let Some(was) = note.attr(SAME).and_then(|id| was.get(id))
                    {
                        self.text(was, note)?;
                    }
                }
            }
            _ => self.text(old, new)?,
        }
        Ok(())
    }

    /// Takes the marks out that the changed text still has.
    fn without_kept(&self, e: &mut Element) {
        if !self.kept.is_empty() {
            crate::template::each_mut(e, &mut |e| {
                e.children.retain(|n| {
                    el(n).is_none_or(|c| !mark(&c.name) || !self.kept.contains(&mark_key(c)))
                });
            });
        }
    }

    /// Compares two texts of their own: a body, a note, a cell.
    fn text(&mut self, old: &Element, new: &mut Element) -> Result<(), Trouble> {
        let list = std::mem::take(&mut new.children);
        new.children = self.list(&old.children, list, Level::Blocks)?;
        self.end(&mut new.children);
        Ok(())
    }

    /// A new section at the end brings its page setup to the end of the
    /// text: it remembers the one that was there. Which headers it had
    /// cannot be said.
    fn last_page(&mut self, old: &Element, new: &mut Element) {
        let bare = |sect: &Element| {
            let mut sect = Element {
                name: "w:sectPr".into(),
                children: sect.children.clone(),
                ..Element::default()
            };
            sect.children.retain(|n| {
                el(n).is_some_and(|e| {
                    !props_beside("w:sectPr", &e.name) && e.name != "w:sectPrChange"
                })
            });
            sect
        };
        let last = new.children.iter_mut().rev().find_map(el_mut);
        let Some(now) = last.filter(|e| e.name == "w:sectPr") else {
            return;
        };
        let was = old
            .child("w:sectPr")
            .map_or_else(|| bare(&Element::default()), bare);
        if was == bare(now) || now.child("w:sectPrChange").is_some() {
            return;
        }
        let change = Element {
            name: "w:sectPrChange".into(),
            attrs: signature(self.id(), self.author, self.date),
            children: vec![Node::Element(was)],
        };
        now.children.push(Node::Element(change));
    }

    /// Compares what stands side by side.
    fn list(&mut self, old: &[Node], new: Vec<Node>, level: Level) -> Result<Vec<Node>, Trouble> {
        self.in_time()?;
        let was: Vec<&Element> = old
            .iter()
            .filter_map(el)
            .filter(|e| level.holds(e))
            .collect();
        let places: BTreeMap<&str, usize> = was
            .iter()
            .enumerate()
            .filter_map(|(i, e)| Some((e.attr(SAME)?, i)))
            .collect();
        let there: BTreeSet<usize> = new
            .iter()
            .filter_map(|n| places.get(el(n)?.attr(SAME)?).copied())
            .collect();
        let mut out: Vec<Node> = Vec::with_capacity(new.len());
        let mut next = 0;
        for node in new {
            let Node::Element(mut e) = node else {
                out.push(node);
                continue;
            };
            let held = level.holds(&e);
            // The last section stands behind all that was taken out.
            if held || e.name == "w:sectPr" {
                while next < was.len() && !there.contains(&next) {
                    self.add(&mut out, was[next].clone(), Some(true));
                    next += 1;
                }
            }
            let at = e.attr(SAME).and_then(|id| places.get(id)).copied();
            match at {
                Some(i) if held && i == next => {
                    next += 1;
                    self.pair(was[i], e, level, &mut out)?;
                }
                // New, or one more of what was there.
                _ if held => {
                    unname(&mut e);
                    self.add(&mut out, e, Some(false));
                }
                _ => out.push(Node::Element(e)),
            }
        }
        while next < was.len() {
            if !there.contains(&next) {
                self.add(&mut out, was[next].clone(), Some(true));
            }
            next += 1;
        }
        Ok(out)
    }

    /// Adds something that stands side by side with the rest: as it is,
    /// or as taken out or new. A table is kept apart from another it would
    /// become one with, by a paragraph that goes whatever becomes of the
    /// change.
    fn add(&mut self, out: &mut Vec<Node>, mut e: Element, deleted: Option<bool>) {
        if deleted == Some(true) {
            self.without_kept(&mut e);
        }
        let table = |e: &Element| e.name == "w:tbl";
        let last = out.iter().rev().filter_map(el).find(|e| !mark(&e.name));
        let apart = table(&e)
            && last.is_some_and(table)
            && (deleted.is_some()
                || last.is_some_and(|l| {
                    l.descendants("w:trPr").iter().any(|p| {
                        p.elements()
                            .any(|m| matches!(m.name.as_str(), "w:ins" | "w:del") && self.own(m))
                    })
                }));
        if apart {
            let mut between = [empty("w:p")];
            self.blocks(&mut between, false);
            self.blocks(&mut between, true);
            out.extend(between);
        }
        let mut one = [Node::Element(e)];
        if let Some(deleted) = deleted {
            self.blocks(&mut one, deleted);
        }
        out.extend(one);
    }

    /// Compares two elements that have the same name.
    fn pair(
        &mut self,
        old: &Element,
        mut new: Element,
        level: Level,
        out: &mut Vec<Node>,
    ) -> Result<(), Trouble> {
        if *old == new {
            self.add(out, new, None);
            return Ok(());
        }
        match new.name.as_str() {
            "w:p" => {
                let is_props = |n: &Node| el(n).is_some_and(|e| e.name == "w:pPr");
                let was: Vec<&Node> = old.children.iter().filter(|n| !is_props(n)).collect();
                let (props, now) = std::mem::take(&mut new.children)
                    .into_iter()
                    .partition(is_props);
                new.children = props;
                new.children.extend(self.line(&was, now)?);
            }
            "w:tbl" => {
                let list = std::mem::take(&mut new.children);
                new.children = self.list(&old.children, list, Level::Rows)?;
            }
            "w:tr" => {
                let cells = |e: &Element| -> Vec<Option<String>> {
                    e.elements()
                        .filter(|c| Level::Cells.holds(c))
                        .map(|c| c.attr(SAME).map(str::to_owned))
                        .collect()
                };
                // Word tracks rows; cells only in a way few programs know.
                if cells(old) != cells(&new) {
                    self.add(out, old.clone(), Some(true));
                    self.add(out, new, Some(false));
                    return Ok(());
                }
                let list = std::mem::take(&mut new.children);
                new.children = self.list(&old.children, list, Level::Cells)?;
            }
            "w:tc" => {
                // Which cells are joined is not tracked: it stays as it
                // was as long as the old rows are there.
                new.children
                    .retain(|n| el(n).is_none_or(|e| e.name != "w:tcPr"));
                let props = old.child("w:tcPr").cloned().map(Node::Element);
                new.children.splice(0..0, props);
                self.text(old, &mut new)?;
            }
            "w:sdt" => {
                let nothing = Element::default();
                let was = old.child("w:sdtContent").unwrap_or(&nothing);
                for inner in new.children.iter_mut() {
                    if let Node::Element(inner) = inner
                        && inner.name == "w:sdtContent"
                    {
                        let list = std::mem::take(&mut inner.children);
                        inner.children = self.list(&was.children, list, level)?;
                        if level == Level::Blocks {
                            self.end(&mut inner.children);
                        }
                    }
                }
            }
            _ => {
                let list = std::mem::take(&mut new.children);
                new.children = self.list(&old.children, list, level)?;
            }
        }
        self.add(out, new, None);
        Ok(())
    }

    /// See [`steady_end`]. Only marks of this request are moved, be they
    /// of the new content itself.
    fn end(&mut self, list: &mut [Node]) {
        let used = std::mem::take(&mut self.used);
        let ours = |e: &Element| {
            e.attr("w:id")
                .and_then(|v| v.parse::<u32>().ok())
                .is_some_and(|n| !self.theirs.contains(&n))
        };
        let mut last = self.last;
        steady_end(list, &ours, &mut || {
            loop {
                last += 1;
                if !used.contains(&last) {
                    return last;
                }
            }
        });
        self.last = last;
        self.used = used;
    }

    /// Compares what stands in a line, and marks what differs.
    fn line(&mut self, old: &[&Node], new: Vec<Node>) -> Result<Vec<Node>, Trouble> {
        let mut out = Vec::new();
        for (way, nodes) in self.parts(old, new)? {
            match way {
                Way::Same => out.extend(nodes),
                Way::Gone => out.extend(self.runs(nodes, true)),
                Way::New => out.extend(self.runs(nodes, false)),
            }
        }
        Ok(out)
    }

    /// What of a line is the same, gone or new, in order.
    fn parts(
        &mut self,
        old: &[&Node],
        mut new: Vec<Node>,
    ) -> Result<Vec<(Way, Vec<Node>)>, Trouble> {
        self.in_time()?;
        // What is the same at both ends stays as it is written.
        let head = old.iter().zip(&new).take_while(|(a, b)| **a == *b).count();
        let tail = old[head..]
            .iter()
            .rev()
            .zip(new[head..].iter().rev())
            .take_while(|(a, b)| **a == *b)
            .count();
        let (head, tail) = around_fields(old, &new, head, tail);
        let end = new.split_off(new.len() - tail);
        let middle = new.split_off(head);
        let mut was = tokens(
            old[head..old.len() - tail]
                .iter()
                .map(|n| Cow::Borrowed(*n)),
        );
        // The marks of bookmarks and comments stand where the new text has
        // them; what goes keeps its side of them.
        let mut marks = BTreeMap::new();
        let mut seen = 0;
        was.retain(|t| {
            if t.kind != Kind::Mark {
                seen += 1;
                return true;
            }
            marks.extend(t.mark().map(|key| (key, seen)));
            false
        });
        let now = tokens(middle.into_iter().map(Cow::Owned));
        let pairs = self.pairs_around(&was, &now)?;

        let mut out = vec![(Way::Same, new)];
        let (mut same, mut lost, mut added) = (Vec::new(), Vec::new(), Vec::new());
        let mut was = was.into_iter().enumerate().peekable();
        for (j, token) in now.into_iter().enumerate() {
            let Some(i) = pairs.get(&j).copied() else {
                added.push(token);
                continue;
            };
            while let Some(gone) = was.next_if(|(k, _)| *k < i) {
                lost.push(gone);
            }
            let old = was.next().map(|(_, t)| t);
            if !lost.is_empty() || !added.is_empty() {
                out.push((Way::Same, join(std::mem::take(&mut same))));
                let (lost, added) = (std::mem::take(&mut lost), std::mem::take(&mut added));
                self.between(lost, added, &marks, &mut out);
            }
            same.push(match old {
                Some(old) if old.kind == Kind::Holder && old.nodes != token.nodes => {
                    self.inside(&old, token)?
                }
                _ => token,
            });
        }
        lost.extend(was);
        out.push((Way::Same, join(same)));
        self.between(lost, added, &marks, &mut out);
        out.push((Way::Same, end));
        Ok(out)
    }

    /// Puts what is gone at a place in front of what is new there, and both
    /// on the side of the bookmarks on which they stood. `marks` says how
    /// many pieces of the old line stood in front of each mark.
    fn between(
        &self,
        lost: Vec<(usize, Token)>,
        added: Vec<Token>,
        marks: &BTreeMap<(String, String), usize>,
        out: &mut Vec<(Way, Vec<Node>)>,
    ) {
        let gone = |list: Vec<Token>| {
            let mut around = Element {
                children: join(list),
                ..Element::default()
            };
            self.without_kept(&mut around);
            (Way::Gone, around.children)
        };
        let mut lost = lost.into_iter().peekable();
        let mut new = Vec::new();
        for token in added {
            let Some(at) = token.mark().and_then(|key| marks.get(&key)) else {
                new.push(token);
                continue;
            };
            let mut before = Vec::new();
            while let Some((_, t)) = lost.next_if(|(i, _)| i < at) {
                before.push(t);
            }
            out.push(gone(before));
            out.push((Way::New, join(std::mem::take(&mut new))));
            out.push((Way::Same, join(vec![token])));
        }
        out.push(gone(lost.map(|(_, t)| t).collect()));
        out.push((Way::New, join(new)));
    }

    /// Which pieces of the new line are which of the old one, between the
    /// parts of fields that go on in other paragraphs: each of those is in
    /// both lines.
    fn pairs_around(
        &mut self,
        old: &[Token],
        new: &[Token],
    ) -> Result<BTreeMap<usize, usize>, Trouble> {
        let torn = |list: &[Token]| -> Vec<usize> {
            let all = list.iter().enumerate();
            all.filter(|(_, t)| t.kind == Kind::Torn)
                .map(|(i, _)| i)
                .collect()
        };
        let (was, now) = (torn(old), torn(new));
        if was.len() != now.len()
            || was
                .iter()
                .zip(&now)
                .any(|(a, b)| old[*a].key != new[*b].key)
        {
            return Err(torn_apart());
        }
        let mut out = BTreeMap::new();
        let (mut a, mut b) = (0, 0);
        let ends = was.iter().zip(&now).map(|(a, b)| (*a, *b));
        for (to_a, to_b) in ends.chain([(old.len(), new.len())]) {
            let inner = self.pairs(&old[a..to_a], &new[b..to_b]);
            out.extend(inner.into_iter().map(|(j, i)| (j + b, i + a)));
            if to_a < old.len() && to_b < new.len() {
                out.insert(to_b, to_a);
            }
            (a, b) = (to_a + 1, to_b + 1);
        }
        Ok(out)
    }

    /// The same for lines without such parts.
    fn pairs(&mut self, old: &[Token], new: &[Token]) -> BTreeMap<usize, usize> {
        let places: Vec<usize> = (0..new.len())
            .filter(|i| new[*i].kind != Kind::Mark)
            .collect();
        let mut pairs = BTreeMap::new();
        let (n, m) = (old.len(), places.len());
        let size = (n + 1) * (m + 1);
        if n == 0 || m == 0 || size > GRID || size > self.work {
            return pairs;
        }
        self.work -= size;
        let mut names: BTreeMap<&str, u32> = BTreeMap::new();
        let mut number = |key| {
            let next = names.len() as u32;
            *names.entry(key).or_insert(next)
        };
        let a: Vec<u32> = old.iter().map(|t| number(t.key.as_str())).collect();
        let b: Vec<u32> = places
            .iter()
            .map(|j| number(new[*j].key.as_str()))
            .collect();
        // How much is the same from here to the end: words count more than
        // the space between them.
        let mut grid = vec![0u32; size];
        let at = |i: usize, j: usize| i * (m + 1) + j;
        let worth = |t: &Token| if t.kind == Kind::Space { 1 } else { 4 };
        for i in (0..n).rev() {
            for j in (0..m).rev() {
                let skip = grid[at(i + 1, j)].max(grid[at(i, j + 1)]);
                grid[at(i, j)] = if a[i] == b[j] {
                    skip.max(grid[at(i + 1, j + 1)] + worth(&old[i]))
                } else {
                    skip
                };
            }
        }
        let (mut i, mut j) = (0, 0);
        let mut found: Vec<(usize, usize)> = Vec::new();
        while i < n && j < m {
            if a[i] == b[j] && grid[at(i, j)] == grid[at(i + 1, j + 1)] + worth(&old[i]) {
                found.push((i, j));
                i += 1;
                j += 1;
            } else if grid[at(i + 1, j)] >= grid[at(i, j + 1)] {
                i += 1;
            } else {
                j += 1;
            }
        }
        // A space between two words that were exchanged is exchanged with
        // them, or the line falls apart into crumbs.
        let mut keep = vec![true; found.len()];
        let mut start = 0;
        while start < found.len() {
            let mut end = start + 1;
            while end < found.len()
                && found[end].0 == found[end - 1].0 + 1
                && found[end].1 == found[end - 1].1 + 1
            {
                end += 1;
            }
            let before = start
                .checked_sub(1)
                .map_or((0, 0), |k| (found[k].0 + 1, found[k].1 + 1));
            let after = found.get(end).copied().unwrap_or((n, m));
            let both = |from: (usize, usize), to: (usize, usize)| from.0 < to.0 && from.1 < to.1;
            let behind = (found[end - 1].0 + 1, found[end - 1].1 + 1);
            if found[start..end]
                .iter()
                .all(|(i, _)| old[*i].kind == Kind::Space)
                && both(before, found[start])
                && both(behind, after)
            {
                keep[start..end].fill(false);
            }
            start = end;
        }
        let found: Vec<(usize, usize)> = found
            .into_iter()
            .zip(keep)
            .filter_map(|(pair, keep)| keep.then_some(pair))
            .collect();
        // A line that is as good as new is shown as new.
        let whole =
            |list: &mut dyn Iterator<Item = &Token>| -> usize { list.map(|t| t.size).sum() };
        let same = whole(&mut found.iter().map(|(i, _)| &old[*i]));
        let all = whole(&mut old.iter()).max(whole(&mut new.iter()));
        if same * 4 < all
            && found
                .iter()
                .all(|(i, _)| matches!(old[*i].kind, Kind::Word | Kind::Space))
        {
            return pairs;
        }
        pairs.extend(found.into_iter().map(|(i, j)| (places[j], i)));
        pairs
    }

    /// Compares a link, a control or a text box inside.
    fn inside<'n>(&mut self, old: &Token, mut new: Token<'n>) -> Result<Token<'n>, Trouble> {
        let Some(Node::Element(was)) = old.nodes.first().map(|n| &**n) else {
            return Ok(new);
        };
        let Some(Node::Element(now)) = new.nodes.first_mut().map(Cow::to_mut) else {
            return Ok(new);
        };
        let nothing = Element::default();
        match now.name.as_str() {
            "w:r" => self.boxes(was, now)?,
            "w:sdt" => {
                let was = was.child("w:sdtContent").unwrap_or(&nothing);
                let was: Vec<&Node> = was.children.iter().collect();
                for inner in now.children.iter_mut() {
                    if let Node::Element(inner) = inner
                        && inner.name == "w:sdtContent"
                    {
                        let list = std::mem::take(&mut inner.children);
                        inner.children = self.line(&was, list)?;
                    }
                }
            }
            // What somebody else has added before: what is added now stands
            // beside it, what is taken out in it.
            "w:ins" | "w:moveTo" => {
                let list = std::mem::take(&mut now.children);
                let shell = now.clone();
                let mut nodes = Vec::new();
                let mut pieces = 0;
                let was: Vec<&Node> = was.children.iter().collect();
                for (way, list) in self.parts(&was, list)? {
                    if list.is_empty() {
                        continue;
                    }
                    let list = match way {
                        Way::New => {
                            nodes.extend(self.runs(list, false));
                            continue;
                        }
                        Way::Gone => self.runs(list, true),
                        Way::Same => list,
                    };
                    let mut around = shell.clone();
                    around.children = list;
                    // Every piece needs a number of its own, and is still
                    // the change of somebody else.
                    if pieces > 0 {
                        let id = self.id();
                        self.used.insert(id);
                        set_attr(&mut around, "w:id", id.to_string());
                    }
                    pieces += 1;
                    nodes.push(Node::Element(around));
                }
                new.nodes = nodes.into_iter().map(Cow::Owned).collect();
            }
            _ => {
                let list = std::mem::take(&mut now.children);
                let was: Vec<&Node> = was.children.iter().collect();
                now.children = self.line(&was, list)?;
            }
        }
        Ok(new)
    }

    /// Compares the text boxes of two drawings that are the same else.
    fn boxes(&mut self, old: &Element, new: &mut Element) -> Result<(), Trouble> {
        if old == new {
            return Ok(());
        }
        if new.name == "w:txbxContent" {
            return self.text(old, new);
        }
        let olds = old.elements();
        let news = new.children.iter_mut().filter_map(|n| match n {
            Node::Element(e) => Some(e),
            Node::Text(_) => None,
        });
        for (old, new) in olds.zip(news) {
            self.boxes(old, new)?;
        }
        Ok(())
    }
}

/// What a mark is told apart by.
fn mark_key(e: &Element) -> (String, String) {
    (
        e.name.clone(),
        e.attr("w:id").unwrap_or_default().trim().to_owned(),
    )
}

/// What of the properties of a paragraph is not its look.
fn not_look(name: &str) -> bool {
    matches!(name, "w:rPr" | "w:sectPr" | "w:pPrChange")
}

fn look_of(p: &Element) -> Vec<Node> {
    p.child("w:pPr")
        .map(|props| {
            props
                .children
                .iter()
                .filter(|n| el(n).is_some_and(|e| !not_look(&e.name)))
                .cloned()
                .collect()
        })
        .unwrap_or_default()
}

/// What in the look of the end of a paragraph says that it was changed.
fn says_changed(name: &str) -> bool {
    matches!(
        name,
        "w:ins" | "w:del" | "w:moveFrom" | "w:moveTo" | "w:rPrChange"
    )
}

/// The look of the sign at the end of a paragraph.
fn sign_look(p: &Element) -> Vec<Node> {
    p.child("w:pPr")
        .and_then(|props| props.child("w:rPr"))
        .map(|look| {
            let look = look.children.iter();
            look.filter(|n| el(n).is_some_and(|e| !says_changed(&e.name)))
                .cloned()
                .collect()
        })
        .unwrap_or_default()
}

/// Gives the sign at the end of the last paragraph the look of the one in
/// whose place it is now. Word cannot settle a change of the look of the
/// very last sign, so none is noted.
fn set_sign_look(p: &mut Element, front: Vec<Node>) {
    if sign_look(p) == front {
        return;
    }
    let look = track::sign_props(p);
    look.children
        .retain(|n| el(n).is_some_and(|e| says_changed(&e.name)));
    let at = look
        .children
        .iter()
        .position(|n| el(n).is_some_and(|e| e.name == "w:rPrChange"))
        .unwrap_or(look.children.len());
    look.children.splice(at..at, front);
    tidy_look(p);
}

/// The end of the last paragraph of a text stays, so it can be neither
/// added nor taken out. As Word does, the one in front of the change goes in
/// its place, and the last one remembers how that looked. Only marks are
/// moved that are `ours`; `id` gives new numbers.
pub(crate) fn steady_end(
    list: &mut [Node],
    ours: &dyn Fn(&Element) -> bool,
    id: &mut dyn FnMut() -> u32,
) {
    let Some(last) = list
        .iter()
        .rposition(|n| el(n).is_some_and(|e| Level::Blocks.holds(e)))
    else {
        return;
    };
    for deleted in [false, true] {
        let name = if deleted { "w:del" } else { "w:ins" };
        let Some(Node::Element(p)) = list.get_mut(last) else {
            return;
        };
        let Some(old) = end_mark(p, name)
            .filter(|m| p.name == "w:p" && ours(m))
            .cloned()
        else {
            continue;
        };
        take_end_mark(p, name);
        let Some((at, theirs)) = in_front(&list[..last], name, ours) else {
            continue;
        };
        let (author, date) = (old.attr("w:author").unwrap_or_default(), old.attr("w:date"));
        let mark = Mark {
            deleted,
            author,
            date,
        };
        let Some(Node::Element(front)) = list.get_mut(at) else {
            continue;
        };
        // That somebody added the very last paragraph cannot be settled; now
        // that it is the last no more, the mark of this change takes the
        // place of theirs.
        if !theirs {
            take_end_mark(front, name);
            track::end_mark(front, &mark, id());
        }
        // The look it had before a change that is open still: what is
        // refused goes back to that.
        let before = front
            .child("w:pPr")
            .and_then(|p| p.child("w:pPrChange"))
            .map(|c| {
                c.child("w:pPr")
                    .map_or_else(Vec::new, |p| p.children.clone())
            });
        let (front, front_sign) = (look_of(front), sign_look(front));
        let Some(Node::Element(p)) = list.get_mut(last) else {
            return;
        };
        if !deleted {
            set_sign_look(p, front_sign);
        }
        let own = look_of(p);
        let was = if deleted {
            own.clone()
        } else {
            before.unwrap_or_else(|| front.clone())
        };
        let noted = p
            .child("w:pPr")
            .is_some_and(|p| p.child("w:pPrChange").is_some());
        if noted && !deleted || own == if deleted { front.clone() } else { was.clone() } {
            continue;
        }
        let props = track::child_at(p, "w:pPr", |_| 0);
        if deleted {
            let rest: Vec<Node> = std::mem::take(&mut props.children)
                .into_iter()
                .filter(|n| el(n).is_some_and(|e| not_look(&e.name)))
                .collect();
            props.children = front;
            props.children.extend(rest);
        }
        if noted {
            continue;
        }
        props.children.push(Node::Element(Element {
            name: "w:pPrChange".into(),
            attrs: signature(id(), author, date),
            children: vec![Node::Element(Element {
                name: "w:pPr".into(),
                attrs: Vec::new(),
                children: was,
            })],
        }));
    }
}

/// The same for every text in a part: the body, cells, notes, controls and
/// text boxes.
pub(crate) fn steady_ends(
    root: &mut Element,
    ours: &dyn Fn(&Element) -> bool,
    id: &mut dyn FnMut() -> u32,
) {
    let mut stack = vec![root];
    while let Some(e) = stack.pop() {
        // A row that goes takes the ends in its cells with it.
        let goes = e.name == "w:tr"
            && e.child("w:trPr")
                .is_some_and(|p| p.child("w:ins").is_some() || p.child("w:del").is_some());
        if goes {
            continue;
        }
        if matches!(
            e.name.as_str(),
            "w:body"
                | "w:tc"
                | "w:sdtContent"
                | "w:txbxContent"
                | "w:hdr"
                | "w:ftr"
                | "w:footnote"
                | "w:endnote"
        ) {
            steady_end(&mut e.children, ours, id);
        }
        stack.extend(e.children.iter_mut().filter_map(el_mut));
    }
}

/// The same for a part that has just been written.
pub(crate) fn steady_text(text: String, id: &mut dyn FnMut() -> u32) -> String {
    // Letters of the document are written with `&lt;`.
    if !text.contains("<w:ins ") && !text.contains("<w:del ") {
        return text;
    }
    let limits = crate::xml::XmlLimits {
        max_depth: 4096,
        max_nodes: usize::MAX,
        max_attrs: 256,
    };
    let Ok(mut root) = crate::xml::parse(&text, limits) else {
        return text;
    };
    drop(text);
    steady_ends(&mut root, &|_| true, id);
    let mut out = String::from(crate::xml::DECLARATION);
    root.write(&mut out);
    out
}

/// The mark that says the end of a paragraph was added or taken out.
fn end_mark<'e>(p: &'e Element, name: &str) -> Option<&'e Element> {
    p.child("w:pPr")?.child("w:rPr")?.child(name)
}

fn take_end_mark(p: &mut Element, name: &str) {
    let Some(props) = child_mut(p, "w:pPr") else {
        return;
    };
    if let Some(look) = child_mut(props, "w:rPr") {
        look.children
            .retain(|n| el(n).is_none_or(|e| e.name != name));
    }
    tidy_look(p);
}

/// Takes out the properties of a paragraph that say nothing.
fn tidy_look(p: &mut Element) {
    if let Some(props) = child_mut(p, "w:pPr") {
        props
            .children
            .retain(|n| el(n).is_none_or(|e| e.name != "w:rPr" || !e.children.is_empty()));
    }
    p.children
        .retain(|n| el(n).is_none_or(|e| e.name != "w:pPr" || !e.children.is_empty()));
}

fn child_mut<'e>(e: &'e mut Element, name: &str) -> Option<&'e mut Element> {
    e.children.iter_mut().find_map(|n| match n {
        Node::Element(c) if c.name == name => Some(c),
        _ => None,
    })
}

/// The last paragraph in front of a change that is not part of it, and
/// whether somebody else deleted its end already.
fn in_front(list: &[Node], name: &str, ours: &dyn Fn(&Element) -> bool) -> Option<(usize, bool)> {
    for (i, node) in list.iter().enumerate().rev() {
        let Some(e) = el(node) else { continue };
        match e.name.as_str() {
            "w:p" => {
                // A section that came with the change goes with it.
                let came = name == "w:ins" && end_mark(e, name).is_some_and(ours);
                if !came
                    && e.child("w:pPr")
                        .is_some_and(|p| p.child("w:sectPr").is_some())
                {
                    return None;
                }
                let Some(mark) = end_mark(e, name) else {
                    return Some((i, false));
                };
                if !ours(mark) {
                    return Some((i, name == "w:del"));
                }
            }
            "w:tbl" => {
                let all = e
                    .elements()
                    .filter(|r| Level::Rows.holds(r))
                    .all(|r| r.child("w:trPr").is_some_and(|p| p.child(name).is_some()));
                if !all {
                    return None;
                }
            }
            other if mark(other) => {}
            // A control that came with the change, with all it holds.
            "w:sdt" if name == "w:ins" => {
                let all = e.descendants("w:p");
                if all.is_empty() || !all.iter().all(|p| end_mark(p, name).is_some_and(ours)) {
                    return None;
                }
            }
            _ => return None,
        }
    }
    None
}

/// The signs in a piece of a line at which fields begin and end. A field
/// can begin in a link and end behind it.
fn field_signs(e: &Element) -> Vec<&Element> {
    if e.name == "w:r" {
        let own = e.elements();
        return own.filter(|c| c.name == "w:fldChar").collect();
    }
    e.descendants("w:fldChar")
}

/// The first and the last node of each field that begins and ends in a
/// line, without those inside of others.
fn fields<'n>(nodes: impl Iterator<Item = &'n Node>) -> Vec<(usize, usize)> {
    let mut out: Vec<(usize, usize)> = Vec::new();
    let mut open = Vec::new();
    for (i, e) in nodes.enumerate().filter_map(|(i, n)| Some((i, el(n)?))) {
        for mark in field_signs(e) {
            match mark.attr("w:fldCharType") {
                Some("begin") => open.push(i),
                Some("end") => {
                    if let Some(start) = open.pop() {
                        while out.last().is_some_and(|(s, _)| *s >= start) {
                            out.pop();
                        }
                        out.push((start, i));
                    }
                }
                _ => {}
            }
        }
    }
    out
}

/// Makes what is the same at both ends of two lines end beside fields and
/// not inside of one: a field is changed as a whole.
fn around_fields(old: &[&Node], new: &[Node], head: usize, tail: usize) -> (usize, usize) {
    let (mut head, mut tail) = (head, tail);
    let lines = [
        (old.len(), fields(old.iter().copied())),
        (new.len(), fields(new.iter())),
    ];
    loop {
        let before = (head, tail);
        for (len, fields) in &lines {
            // The field that goes over the place, if there is one.
            let over = |at: usize| {
                let next = fields.partition_point(|(start, _)| *start < at);
                let last = next.checked_sub(1).and_then(|i| fields.get(i));
                last.filter(|(_, end)| *end >= at).copied()
            };
            if let Some((start, _)) = over(head) {
                head = start;
            }
            if let Some((_, end)) = over(len - tail) {
                tail = len - end - 1;
            }
        }
        if (head, tail) == before {
            return before;
        }
    }
}

/// Takes a line apart into words and what stands between them.
///
/// A field that goes over several paragraphs has only a part of it in a line:
/// its beginning with its code, or its end. Each of these is one piece that
/// has to stay, and what the field shows is text like any other.
fn tokens<'n>(nodes: impl Iterator<Item = Cow<'n, Node>>) -> Vec<Token<'n>> {
    let nodes: Vec<Cow<'n, Node>> = nodes.collect();
    let torn = torn_signs(nodes.iter().filter_map(|n| el(n)));
    let mut sign = 0usize;
    let mut torn_next = || {
        sign += 1;
        torn.contains(&(sign - 1))
    };
    let mut out: Vec<Token<'n>> = Vec::new();
    // Whether the code of a torn field is read.
    let mut code = false;
    // The pieces of a field that has not ended yet, and how many began.
    let mut field: Vec<Cow<Node>> = Vec::new();
    let mut open = 0usize;
    // What has a name needs no other key.
    let whole = |nodes: Vec<Cow<'n, Node>>, name: Option<String>| {
        let written = name.is_none();
        let mut key = format!("\u{1}{}", name.unwrap_or_default());
        let mut size = 1;
        for node in &nodes {
            if let Node::Element(e) = &**node {
                if written {
                    e.write(&mut key);
                }
                size += e
                    .descendants("w:t")
                    .iter()
                    .map(|t| text_of(t).len())
                    .sum::<usize>();
            }
        }
        Token {
            kind: Kind::Whole,
            key,
            nodes,
            size,
        }
    };
    for node in nodes {
        let Node::Element(e) = &*node else { continue };
        if e.name != "w:r" {
            let was = open;
            let mut part = code;
            for sign in field_signs(e) {
                match sign.attr("w:fldCharType") {
                    _ if torn_next() => {
                        part = true;
                        code = sign.attr("w:fldCharType") == Some("begin");
                    }
                    Some("begin") => open += 1,
                    Some("end") => open = open.saturating_sub(1),
                    _ => {}
                }
            }
            if part {
                field.push(node);
                let mut token = whole(std::mem::take(&mut field), None);
                token.kind = Kind::Torn;
                out.push(token);
            } else if was > 0 || open > 0 {
                field.push(node);
                if open == 0 {
                    out.push(whole(std::mem::take(&mut field), None));
                }
            } else if mark(&e.name) {
                let mut token = whole(vec![node], None);
                token.kind = Kind::Mark;
                token.size = 0;
                out.push(token);
            } else if e.name != "w:proofErr" {
                let holds = holder(&e.name);
                let name = e.attr(SAME).filter(|_| holds).map(str::to_owned);
                let mut token = whole(vec![node], name);
                if holds {
                    token.kind = Kind::Holder;
                }
                out.push(token);
            }
            continue;
        }
        let props = e.child("w:rPr");
        let mut look = String::new();
        if let Some(props) = props {
            props.write(&mut look);
        }
        let run = |inner: Node| {
            let mut children: Vec<Node> = props.cloned().map(Node::Element).into_iter().collect();
            children.push(inner);
            Cow::Owned(Node::Element(Element {
                name: "w:r".into(),
                attrs: Vec::new(),
                children,
            }))
        };
        for inner in e.elements() {
            let part = inner.name == "w:fldChar" && torn_next();
            match (inner.name.as_str(), inner.attr("w:fldCharType")) {
                ("w:rPr" | "w:lastRenderedPageBreak", _) => {}
                (_, kind) if part || code && open == 0 => {
                    if part {
                        code = kind == Some("begin");
                    }
                    let mut token = whole(vec![run(Node::Element(inner.clone()))], None);
                    token.kind = Kind::Torn;
                    out.push(token);
                }
                ("w:fldChar", Some("begin")) => {
                    open += 1;
                    field.push(run(Node::Element(inner.clone())));
                }
                ("w:fldChar", kind) => {
                    field.push(run(Node::Element(inner.clone())));
                    if kind == Some("end") {
                        open = open.saturating_sub(1);
                        if open == 0 {
                            let mut token = whole(std::mem::take(&mut field), None);
                            if code {
                                token.kind = Kind::Torn;
                            }
                            out.push(token);
                        }
                    }
                }
                _ if open > 0 => field.push(run(Node::Element(inner.clone()))),
                ("w:t", _) => {
                    for word in words(&text_of(inner)) {
                        let space = word.chars().all(char::is_whitespace);
                        out.push(Token {
                            kind: if space { Kind::Space } else { Kind::Word },
                            key: format!("{look}\u{0}{word}"),
                            size: word.len(),
                            nodes: vec![run(new_text(word))],
                        });
                    }
                }
                _ => {
                    let mut token = whole(vec![run(Node::Element(inner.clone()))], None);
                    // A drawing with text in it keeps its name if only
                    // the text differs.
                    let text = inner.descendants("w:txbxContent");
                    if let Some(id) = text
                        .first()
                        .and_then(|b| b.child("w:p"))
                        .and_then(|p| p.attr(SAME))
                    {
                        token.kind = Kind::Holder;
                        token.key = format!("\u{1}{id}");
                    }
                    out.push(token);
                }
            }
        }
    }
    out
}

/// The signs of fields, by their order in a line, that have no partner in
/// it: beginnings without an end, ends without a beginning, and what divides
/// their code from what they show.
fn torn_signs<'e>(nodes: impl Iterator<Item = &'e Element>) -> BTreeSet<usize> {
    let mut torn = BTreeSet::new();
    let mut open: Vec<(usize, Option<usize>)> = Vec::new();
    let signs = nodes.flat_map(field_signs);
    for (i, sign) in signs.enumerate() {
        match sign.attr("w:fldCharType") {
            Some("begin") => open.push((i, None)),
            Some("end") => {
                if open.pop().is_none() {
                    torn.insert(i);
                }
            }
            _ => match open.last_mut() {
                Some((_, divided)) => *divided = Some(i),
                None => {
                    torn.insert(i);
                }
            },
        }
    }
    for (begin, divided) in open {
        torn.insert(begin);
        torn.extend(divided);
    }
    torn
}

/// What a change does that would take out a part of a field.
fn torn_apart() -> Trouble {
    Trouble::hint(
        "a change takes out a part of a field that goes over several paragraphs",
        "take out all of its paragraphs, or only change what it shows",
    )
}

/// The words of a text, with every sign that is no letter or digit and all
/// white space between two words on their own.
fn words(text: &str) -> Vec<&str> {
    #[derive(PartialEq, Clone, Copy)]
    enum Sort {
        Letters,
        Space,
        Sign,
    }
    let sort = |c: char| {
        if c.is_alphanumeric()
            || matches!(
                c,
                '\u{300}'..='\u{36F}' | '\u{AD}' | '\u{200C}' | '\u{200D}'
            )
        {
            Sort::Letters
        } else if c.is_whitespace() {
            Sort::Space
        } else {
            Sort::Sign
        }
    };
    let mut out = Vec::new();
    let mut start = 0;
    let mut last: Option<Sort> = None;
    for (i, c) in text.char_indices() {
        let now = sort(c);
        if last.is_some_and(|l| l != now || l == Sort::Sign) {
            out.push(&text[start..i]);
            start = i;
        }
        last = Some(now);
    }
    if start < text.len() {
        out.push(&text[start..]);
    }
    out
}

/// Puts words that look the same into one run again.
fn join(list: Vec<Token>) -> Vec<Node> {
    let mut out: Vec<Node> = Vec::with_capacity(list.len());
    // The look of the last run, if it is one of words.
    let mut last: Option<String> = None;
    for token in list {
        if !matches!(token.kind, Kind::Word | Kind::Space) {
            last = None;
            out.extend(token.nodes.into_iter().map(Cow::into_owned));
            continue;
        }
        let (look, word) = token.key.split_once('\u{0}').unwrap_or_default();
        if last.as_deref() == Some(look)
            && let Some(Node::Element(run)) = out.last_mut()
            && let Some(Node::Element(text)) = run.children.last_mut()
            && let Some(Node::Text(text)) = text.children.first_mut()
        {
            text.push_str(word);
        } else {
            last = Some(look.to_owned());
            out.extend(token.nodes.into_iter().map(Cow::into_owned));
        }
    }
    out
}

// ---------------------------------------------------------------------------
// Accepting and rejecting
// ---------------------------------------------------------------------------

/// Which tracked changes of a file are settled, and how.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settle {
    /// Whether they are accepted, or else rejected.
    pub accept: bool,
    /// Only those of this author; an empty name stands for those without
    /// one.
    pub author: Option<String>,
    /// Only those in this block.
    pub block: Option<usize>,
}

/// Settles tracked changes.
struct Settler<'a> {
    accept: bool,
    author: Option<&'a str>,
    /// The mark of the only block to look at.
    block: Option<String>,
    /// Whether the place is one to look at.
    active: bool,
    found: usize,
    /// The numbers of moved ranges whose start was taken out.
    ranges: BTreeSet<String>,
    /// Whether changes outside of the block are settled as well: the other
    /// end of what was moved.
    moves: bool,
    /// The rows of tables that went.
    rows: usize,
    /// Whether what is settled stands in a line.
    line: bool,
    prompts: &'a Prompts,
    deadline: Option<Instant>,
    steps: usize,
    late: bool,
}

/// Carried by changes outside of the block that are settled with it.
const PAIRED: &str = "\u{1}paired";
/// Carried by a control that goes while its content stays.
const UNWRAP: &str = "\u{1}unwrap";
/// A control about which a change was settled so that it stays.
const KEEP: &str = "\u{1}keep";

/// What tells the prompt of an empty control from a text.
#[derive(Debug, Default)]
pub(crate) struct Prompts {
    /// The prompts the file keeps, by their names.
    texts: BTreeMap<String, String>,
    /// The styles prompts are written in.
    styles: BTreeSet<String>,
}

impl Prompts {
    /// Those of a file; `styles` are the names of its styles.
    pub(crate) fn of(stories: &[Story], styles: &BTreeMap<String, String>) -> Self {
        let mut texts = BTreeMap::new();
        for story in stories {
            if story.root.name != "w:glossaryDocument" {
                continue;
            }
            for part in story.root.descendants("w:docPart") {
                let name = part
                    .child("w:docPartPr")
                    .and_then(|p| p.child("w:name"))
                    .and_then(|n| n.attr("w:val"));
                if let (Some(name), Some(body)) = (name, part.child("w:docPartBody")) {
                    texts.insert(name.to_owned(), seen_text(body).0);
                }
            }
        }
        let mut styles: BTreeSet<String> = styles
            .iter()
            .filter(|(_, name)| name.eq_ignore_ascii_case("placeholder text"))
            .map(|(id, _)| id.clone())
            .collect();
        // Used by many programs without saying what it is.
        styles.insert("PlaceholderText".into());
        Self { texts, styles }
    }
}

/// The text of something without what is deleted in it, and the styles of
/// its runs.
fn seen_text(e: &Element) -> (String, Vec<Option<&str>>) {
    fn read<'e>(e: &'e Element, out: &mut (String, Vec<Option<&'e str>>)) {
        for c in e.elements() {
            match c.name.as_str() {
                "w:del" | "w:moveFrom" | "w:pPr" | "w:rPr" | "w:sdtPr" => {}
                "w:t" => out.0.push_str(&text_of(c)),
                "w:r" => {
                    let style = c.child("w:rPr").and_then(|p| p.child("w:rStyle"));
                    out.1.push(style.and_then(|s| s.attr("w:val")));
                    read(c, out);
                }
                _ => read(c, out),
            }
        }
    }
    let mut out = (String::new(), Vec::new());
    read(e, &mut out);
    out
}

/// Around a part of a line or of a text, without a look or a text of its
/// own.
fn shell(name: &str) -> bool {
    matches!(
        name,
        "w:hyperlink" | "w:smartTag" | "w:fldSimple" | "w:customXml" | "w:dir" | "w:bdo"
    )
}

/// Whether something stands in an element besides its properties, marks and
/// places that went.
fn holds_any(e: &Element) -> bool {
    e.elements().any(|c| !beside(&c.name))
}

fn beside(name: &str) -> bool {
    name == GONE
        || mark(name)
        || control_mark(name)
        || matches!(
            name,
            "w:sdtPr" | "w:sdtEndPr" | "w:customXmlPr" | "w:smartTagPr" | "w:fldData"
        )
}

/// An end of a range in which controls were changed.
fn control_mark(name: &str) -> bool {
    name.starts_with("w:customXml") && (name.ends_with("RangeStart") || name.ends_with("RangeEnd"))
}

/// The ranges around a place in which controls were changed, and whether
/// the controls in them go.
#[derive(Default)]
struct Ranges {
    all: BTreeMap<String, bool>,
    /// How many of them do.
    going: usize,
}

impl Ranges {
    fn add(&mut self, id: String, goes: bool) {
        self.close(&id);
        self.going += usize::from(goes);
        self.all.insert(id, goes);
    }

    fn close(&mut self, id: &str) {
        if self.all.remove(id) == Some(true) {
            self.going -= 1;
        }
    }
}

/// The start of a range in which controls were added, taken out or moved,
/// and whether they were added.
fn control_range(name: &str) -> Option<bool> {
    Some(match name {
        "w:customXmlInsRangeStart" | "w:customXmlMoveToRangeStart" => true,
        "w:customXmlDelRangeStart" | "w:customXmlMoveFromRangeStart" => false,
        _ => return None,
    })
}

/// What becomes of something a change is about.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Fate {
    /// Another change, which is left as it is.
    Other,
    Stays,
    Goes,
}

impl Settler<'_> {
    fn mine(&self, mark: &Element) -> bool {
        (self.active || mark.attr(PAIRED).is_some())
            && self.author.is_none_or(|a| {
                let name = mark.attr("w:author").unwrap_or_default().trim();
                // A long name may be given as it is shown.
                name == a || name.len() > a.len().min(80) && cut(name) == a
            })
    }

    /// Whether there is time left.
    fn in_time(&mut self) -> bool {
        self.steps += 1;
        if self.steps.is_multiple_of(256) && self.deadline.is_some_and(|d| Instant::now() >= d) {
            self.late = true;
        }
        !self.late
    }

    /// Finds the controls that were added or taken out while their content
    /// was not, and marks those that go.
    /// `open` holds the ranges around, and whether what is in them stays.
    fn controls(&mut self, e: &mut Element, open: &mut Ranges) {
        for child in e.children.iter_mut().filter_map(el_mut) {
            let around = self.active;
            if self.block.is_some() && child.attr(BLOCK) == self.block.as_deref() {
                self.active = true;
            }
            let id = || child.attr("w:id").unwrap_or_default().trim().to_owned();
            if let Some(added) = control_range(&child.name) {
                if self.mine(child) {
                    open.add(id(), added != self.accept);
                }
            } else if child.name.starts_with("w:customXml") && child.name.ends_with("RangeEnd") {
                open.close(&id());
            } else {
                if (wrapper(&child.name) || child.name == "w:smartTag")
                    && child.name != "w:sdtContent"
                    && !open.all.is_empty()
                {
                    set_attr(
                        child,
                        if open.going > 0 { UNWRAP } else { KEEP },
                        "1".into(),
                    );
                }
                self.controls(child, open);
            }
            self.active = around;
        }
    }

    /// Finds the names of the moves of which an end stands in the block.
    /// `open` holds the ranges that are open and not found yet.
    fn moved(
        &mut self,
        e: &Element,
        open: &mut BTreeMap<String, String>,
        names: &mut BTreeSet<String>,
    ) {
        for child in e.elements() {
            let around = self.active;
            if self.block.is_some() && child.attr(BLOCK) == self.block.as_deref() {
                self.active = true;
            }
            match child.name.as_str() {
                "w:moveFromRangeStart" | "w:moveToRangeStart" => {
                    open.insert(range_id(child), range_name(child));
                }
                "w:moveFromRangeEnd" | "w:moveToRangeEnd" => {
                    open.remove(&range_id(child));
                }
                "w:moveFrom" | "w:moveTo" if self.mine(child) => {
                    names.extend(std::mem::take(open).into_values());
                }
                _ => {}
            }
            self.moved(child, open, names);
            self.active = around;
        }
    }

    /// What becomes of what a mark of this name stands at.
    fn fate(&mut self, mark: &Element) -> Fate {
        if !self.mine(mark) {
            return Fate::Other;
        }
        self.found += 1;
        let added = matches!(mark.name.as_str(), "w:ins" | "w:moveTo" | "w:cellIns");
        if added == self.accept {
            Fate::Stays
        } else {
            Fate::Goes
        }
    }

    /// Takes the marks out of some properties and says whether what they
    /// belong to goes.
    fn marks(&mut self, props: &mut Element, names: &[&str]) -> bool {
        let mut goes = false;
        let children = std::mem::take(&mut props.children);
        for node in children {
            if let Node::Element(e) = &node
                && names.contains(&e.name.as_str())
            {
                match self.fate(e) {
                    Fate::Other => {}
                    Fate::Stays => continue,
                    Fate::Goes => {
                        goes = true;
                        continue;
                    }
                }
            }
            props.children.push(node);
        }
        goes
    }

    /// Settles changes of the look in some properties.
    fn props(&mut self, props: &mut Element) {
        let change = format!("{}Change", props.name);
        let mut old = None;
        // What a change of joined cells says: whether the cell is the
        // first of them, if it is one at all.
        let mut merge: Option<Option<bool>> = None;
        let children = std::mem::take(&mut props.children);
        for node in children {
            match node {
                Node::Element(e) if e.name == change && self.mine(&e) => {
                    self.found += 1;
                    old = Some(e.child(&props.name).cloned().unwrap_or_default());
                }
                Node::Element(mut e) => {
                    match e.name.as_str() {
                        // A numbering that was added.
                        "w:numPr" => {
                            if self.marks(&mut e, &["w:ins"]) {
                                continue;
                            }
                            self.props(&mut e);
                        }
                        "w:rPr" | "w:sectPr" => self.props(&mut e),
                        "w:numberingChange" if self.mine(&e) => {
                            self.found += 1;
                            continue;
                        }
                        "w:cellMerge" if self.mine(&e) => {
                            self.found += 1;
                            let now = e.attr("w:vMerge");
                            let then = e.attr("w:vMergeOrig");
                            let way = if self.accept { now } else { then };
                            merge = Some(way.map(|w| w == "rest"));
                            continue;
                        }
                        _ => {}
                    }
                    props.children.push(Node::Element(e));
                }
                text => props.children.push(text),
            }
        }
        if let Some(old) = old.filter(|_| !self.accept) {
            Self::restore(props, old);
        }
        if let Some(merge) = merge {
            props
                .children
                .retain(|n| el(n).is_none_or(|e| e.name != "w:vMerge"));
            if let Some(first) = merge {
                crate::places::put_merge(props, first);
            }
        }
    }

    /// Puts the look back that some properties had.
    fn restore(props: &mut Element, old: Element) {
        // What the old state does not speak of stays.
        let stays = |name: &str| {
            matches!(
                name,
                "w:ins" | "w:del" | "w:moveFrom" | "w:moveTo" | "w:cellIns" | "w:cellDel"
            ) || props_beside(&props.name, name)
        };
        let (kept, _): (Vec<Node>, Vec<Node>) = std::mem::take(&mut props.children)
            .into_iter()
            .partition(|n| el(n).is_some_and(|e| stays(&e.name)));
        let first = matches!(props.name.as_str(), "w:rPr" | "w:sectPr");
        props.children = old.children;
        if first {
            props.children.splice(0..0, kept);
        } else {
            props.children.extend(kept);
        }
    }

    /// Settles what stands in an element.
    fn within(&mut self, e: &mut Element) {
        let children = std::mem::take(&mut e.children);
        let line = self.line;
        self.line &= e.name != "w:txbxContent";
        e.children = self.list(children);
        self.line = line;
        // A text of its own ends with a paragraph.
        if matches!(
            e.name.as_str(),
            "w:body" | "w:tc" | "w:hdr" | "w:ftr" | "w:footnote" | "w:endnote" | "w:txbxContent"
        ) {
            let at = e
                .children
                .iter()
                .rposition(|n| el(n).is_some_and(|c| c.name != "w:sectPr" && !mark(&c.name)));
            let sound = at
                .and_then(|i| el(&e.children[i]))
                .is_some_and(|c| matches!(c.name.as_str(), "w:p" | "w:sdt" | "w:customXml" | GONE));
            let only_gone = !e.elements().any(|c| Level::Blocks.holds(c));
            if !sound || only_gone {
                let to = e
                    .children
                    .iter()
                    .rposition(|n| el(n).is_some_and(|c| c.name != "w:sectPr"))
                    .map_or(0, |i| i + 1);
                e.children.insert(to, empty("w:p"));
            }
        }
    }

    fn list(&mut self, nodes: Vec<Node>) -> Vec<Node> {
        let mut out: Vec<Node> = Vec::with_capacity(nodes.len());
        let mut carry: Option<Carry> = None;
        for node in nodes {
            let Node::Element(mut e) = node else {
                out.push(node);
                continue;
            };
            // Blocks beside the one that is meant are not looked into.
            let aside = self.block.is_some()
                && !self.active
                && !self.moves
                && carry.is_none()
                && (e.name == "w:p" || e.name == "w:tbl")
                && e.attr(BLOCK) != self.block.as_deref();
            if aside || !self.in_time() {
                out.push(Node::Element(e));
                continue;
            }
            let around = self.active;
            if self.block.is_some() && e.attr(BLOCK) == self.block.as_deref() {
                self.active = true;
            }
            match e.name.as_str() {
                "w:p" => {
                    let goes = self.paragraph(&mut e);
                    let before = carry.take();
                    if goes {
                        let mut held = before.map(|c| c.held).unwrap_or_default();
                        let (props, rest) = std::mem::take(&mut e.children)
                            .into_iter()
                            .partition(|n| el(n).is_some_and(|c| c.name == "w:pPr"));
                        e.children = props;
                        held.extend::<Vec<Node>>(rest);
                        let place = e.attr(BLOCK).and_then(|n| n.parse().ok()).map(|n| {
                            out.push(gone(BLOCK, n));
                            out.len() - 1
                        });
                        carry = Some(Carry {
                            last: e,
                            held,
                            place,
                        });
                    } else {
                        if let Some(before) = before {
                            let to = usize::from(e.child("w:pPr").is_some());
                            e.children.splice(to..to, before.held);
                        }
                        out.push(Node::Element(e));
                    }
                }
                name if mark(name) && carry.is_some() => {
                    if let Some(carry) = &mut carry {
                        carry.held.push(Node::Element(e));
                    }
                }
                _ => {
                    let mut left = Vec::new();
                    self.other(e, &mut left);
                    // A table that goes as well is no obstacle.
                    if left.iter().any(|n| el(n).is_none_or(|e| e.name != GONE)) {
                        flush(&mut carry, &mut out);
                    }
                    out.extend(left);
                }
            }
            self.active = around;
        }
        flush(&mut carry, &mut out);
        out
    }

    /// Settles a paragraph and says whether its end goes.
    fn paragraph(&mut self, p: &mut Element) -> bool {
        let mut goes = false;
        let children = std::mem::take(&mut p.children);
        let mut inner = Vec::with_capacity(children.len());
        for node in children {
            match node {
                Node::Element(mut props) if props.name == "w:pPr" => {
                    if let Some(look) = child_mut(&mut props, "w:rPr") {
                        goes = self.marks(look, &["w:ins", "w:del", "w:moveFrom", "w:moveTo"]);
                    }
                    self.props(&mut props);
                    props.children.retain(|n| {
                        el(n).is_none_or(|e| e.name != "w:rPr" || !e.children.is_empty())
                    });
                    if !props.children.is_empty() {
                        p.children.push(Node::Element(props));
                    }
                }
                node => inner.push(node),
            }
        }
        let line = std::mem::replace(&mut self.line, true);
        let mut inner = self.list(inner);
        self.line = line;
        // A paragraph that goes as a whole takes its empty controls along.
        if goes && inner.iter().filter_map(el).all(says_nothing) {
            let list = std::mem::take(&mut inner);
            for node in list {
                take_marks(node, &mut inner);
            }
        }
        p.children.extend(inner);
        goes
    }

    fn other(&mut self, mut e: Element, out: &mut Vec<Node>) {
        match e.name.as_str() {
            "w:ins" | "w:moveTo" | "w:del" | "w:moveFrom" => {
                let deleted = matches!(e.name.as_str(), "w:del" | "w:moveFrom");
                let fate = self.fate(&e);
                let inner = self.list(std::mem::take(&mut e.children));
                match fate {
                    Fate::Other => {
                        if !inner.is_empty() {
                            e.children = inner;
                            out.push(Node::Element(e));
                        }
                    }
                    Fate::Stays => out.extend(inner.into_iter().map(|mut n| {
                        if deleted && let Node::Element(e) = &mut n {
                            undelete(e);
                        }
                        n
                    })),
                    // The ends of bookmarks have their other end elsewhere.
                    Fate::Goes => out.extend(
                        inner
                            .into_iter()
                            .filter(|n| el(n).is_some_and(|e| mark(&e.name))),
                    ),
                }
            }
            "w:tr" => {
                let goes = child_mut(&mut e, "w:trPr")
                    .is_some_and(|props| self.marks(props, &["w:ins", "w:del"]));
                if goes {
                    self.rows += 1;
                    if let Some(n) = e.attr(ROW).and_then(|n| n.parse().ok()) {
                        out.push(gone(ROW, n));
                    }
                    return;
                }
                self.within(&mut e);
                if e.elements().any(|c| Level::Cells.holds(c)) {
                    out.push(Node::Element(e));
                }
            }
            "w:tc" => {
                let goes = child_mut(&mut e, "w:tcPr")
                    .is_some_and(|props| self.marks(props, &["w:cellIns", "w:cellDel"]));
                if !goes {
                    self.within(&mut e);
                    out.push(Node::Element(e));
                }
            }
            "w:tbl" => {
                let rows = self.rows;
                self.within(&mut e);
                if self.rows > rows {
                    start_joins(&mut e);
                }
                let left = e.elements().any(|c| c.name != GONE && Level::Rows.holds(c));
                if left {
                    out.push(Node::Element(e));
                } else if let Some(n) = e.attr(BLOCK).and_then(|n| n.parse().ok()) {
                    let mut left = gone(BLOCK, n);
                    if let (Node::Element(left), Some(table)) = (&mut left, e.attr(TABLE)) {
                        left.attrs.push((TABLE.to_owned(), table.to_owned()));
                    }
                    out.push(left);
                }
            }
            "w:sdt" => {
                let full = |e: &Element| e.child("w:sdtContent").is_some_and(holds_any);
                let (was, found) = (full(&e), self.found);
                self.within(&mut e);
                let unwrap = e.attr(UNWRAP).is_some();
                e.attrs.retain(|(k, _)| k != UNWRAP);
                // In a line a control stays when its text goes, unless the
                // change was about the control itself.
                if !unwrap && (self.line || full(&e) || !was) {
                    if self.found > found {
                        tick(&mut e);
                        last_choice(&mut e);
                        self.prompt(&mut e);
                    }
                    out.push(Node::Element(e));
                } else if let Some(inner) = child_mut(&mut e, "w:sdtContent") {
                    // The places that went with it are remembered.
                    out.append(&mut inner.children);
                }
            }
            name if shell(name) => {
                let was = holds_any(&e);
                self.within(&mut e);
                let unwrap = e.attr(UNWRAP).is_some();
                e.attrs.retain(|(k, _)| k != UNWRAP);
                if unwrap || was && !holds_any(&e) {
                    out.extend(e.children.into_iter().filter(|n| {
                        el(n).is_some_and(|c| {
                            mark(&c.name)
                                || control_mark(&c.name)
                                || !beside(&c.name)
                                || c.name == GONE
                        })
                    }));
                } else {
                    out.push(Node::Element(e));
                }
            }
            "w:numberingChange" if self.mine(&e) => self.found += 1,
            "w:moveFromRangeStart"
            | "w:moveToRangeStart"
            | "w:customXmlInsRangeStart"
            | "w:customXmlDelRangeStart"
            | "w:customXmlMoveFromRangeStart"
            | "w:customXmlMoveToRangeStart"
                if self.mine(&e) =>
            {
                self.found += usize::from(control_range(&e.name).is_some());
                self.ranges
                    .extend(e.attr("w:id").map(|id| id.trim().to_owned()));
            }
            "w:pPr" | "w:rPr" | "w:sectPr" | "w:tblPr" | "w:tblPrEx" | "w:trPr" | "w:tcPr" => {
                self.props(&mut e);
                if !e.children.is_empty() || e.name != "w:rPr" {
                    out.push(Node::Element(e));
                }
            }
            "w:tblGrid" => {
                // Says neither who nor when.
                if self.author.is_none_or(str::is_empty)
                    && self.active
                    && let Some(change) = e.child("w:tblGridChange").cloned()
                {
                    self.found += 1;
                    e.children
                        .retain(|n| el(n).is_none_or(|c| c.name != "w:tblGridChange"));
                    if !self.accept
                        && let Some(old) = change.child("w:tblGrid").filter(|g| holds_any(g))
                    {
                        e.children.clone_from(&old.children);
                    }
                }
                out.push(Node::Element(e));
            }
            _ => {
                self.within(&mut e);
                out.push(Node::Element(e));
            }
        }
    }
}

impl Settler<'_> {
    /// A control that shows its prompt again is an empty one again.
    fn prompt(&self, sdt: &mut Element) {
        let Some(pr) = sdt.child("w:sdtPr") else {
            return;
        };
        if pr.child("w:showingPlcHdr").is_some() || pr.child("w14:checkbox").is_some() {
            return;
        }
        let name = pr
            .child("w:placeholder")
            .and_then(|p| p.child("w:docPart"))
            .and_then(|d| d.attr("w:val"));
        let Some((text, styles)) = sdt.child("w:sdtContent").map(seen_text) else {
            return;
        };
        let known = name
            .and_then(|n| self.prompts.texts.get(n))
            .is_some_and(|prompt| *prompt == text);
        let styled = !styles.is_empty()
            && styles
                .iter()
                .all(|s| s.is_some_and(|s| self.prompts.styles.contains(s)));
        if text.is_empty() || !known && !styled {
            return;
        }
        if let Some(pr) = child_mut(sdt, "w:sdtPr") {
            let to = pr
                .children
                .iter()
                .rposition(|n| {
                    el(n).is_some_and(|e| {
                        matches!(
                            e.name.as_str(),
                            "w:rPr"
                                | "w:alias"
                                | "w:tag"
                                | "w:id"
                                | "w:lock"
                                | "w:placeholder"
                                | "w:temporary"
                        )
                    })
                })
                .map_or(0, |i| i + 1);
            pr.children.insert(to, empty("w:showingPlcHdr"));
        }
    }
}

/// Lets a choice remember the value that belongs to what it shows.
fn last_choice(sdt: &mut Element) {
    let Some(pr) = sdt.child("w:sdtPr") else {
        return;
    };
    let shown = sdt
        .child("w:sdtContent")
        .map(|c| seen_text(c).0)
        .unwrap_or_default();
    let value = crate::places::choices(pr)
        .into_iter()
        .find(|(name, _)| *name == shown)
        .map(|(_, value)| value);
    let Some(pr) = child_mut(sdt, "w:sdtPr") else {
        return;
    };
    for list in pr.children.iter_mut().filter_map(el_mut) {
        if matches!(list.name.as_str(), "w:dropDownList" | "w:comboBox") {
            list.attrs.retain(|(k, _)| k != "w:lastValue");
            if let Some(value) = &value {
                set_attr(list, "w:lastValue", value.clone());
            }
        }
    }
}

/// What stands among the properties and is none that a change of the look
/// speaks of.
fn props_beside(props: &str, name: &str) -> bool {
    match props {
        "w:pPr" => matches!(name, "w:rPr" | "w:sectPr"),
        "w:sectPr" => matches!(name, "w:headerReference" | "w:footerReference"),
        _ => false,
    }
}

/// What stood in paragraphs whose end went: it belongs to the next one.
struct Carry {
    /// The last of them, with nothing but its properties.
    last: Element,
    held: Vec<Node>,
    /// Where it is said that the last one went.
    place: Option<usize>,
}

/// Whether a piece of a line shows nothing: a mark, or a control without
/// content.
fn says_nothing(e: &Element) -> bool {
    mark(&e.name)
        || e.name == GONE
        || e.name == "w:proofErr"
        || e.name.ends_with("RangeStart")
        || e.name.ends_with("RangeEnd")
        || e.name == "w:sdt"
            && e.attr(KEEP).is_none()
            && e.elements()
                .filter(|c| c.name == "w:sdtContent")
                .flat_map(Element::elements)
                .all(says_nothing)
}

/// What is left of a control without content when it goes.
fn take_marks(node: Node, out: &mut Vec<Node>) {
    match node {
        Node::Element(e) if e.name == "w:sdt" => {
            for content in e.children {
                if let Node::Element(content) = content
                    && content.name == "w:sdtContent"
                {
                    for node in content.children {
                        take_marks(node, out);
                    }
                }
            }
        }
        node => out.push(node),
    }
}

/// Puts what is left of paragraphs that went where no paragraph follows.
fn flush(carry: &mut Option<Carry>, out: &mut Vec<Node>) {
    let Some(carry) = carry.take() else {
        return;
    };
    if carry.held.iter().filter_map(el).all(says_nothing) {
        let marks = carry.held.into_iter();
        out.extend(marks.filter(|n| el(n).is_some_and(|e| e.name != "w:proofErr")));
        return;
    }
    let mut p = carry.last;
    p.children.extend(carry.held);
    // It is there again.
    if let Some(at) = carry.place.filter(|at| *at < out.len()) {
        out.remove(at);
    }
    out.push(Node::Element(p));
}

/// The cells that go on with a join have one above them again in which it
/// starts, if that one went with its row.
fn start_joins(table: &mut Element) {
    fn rows<'e>(e: &'e mut Element, out: &mut Vec<&'e mut Element>) {
        for child in e.children.iter_mut().filter_map(el_mut) {
            match child.name.as_str() {
                "w:tr" => out.push(child),
                name if wrapper(name) => rows(child, out),
                _ => {}
            }
        }
    }
    let mut all = Vec::new();
    rows(table, &mut all);
    let mut above = BTreeSet::new();
    for row in all {
        above = crate::places::go_on(row, &above);
    }
}

/// What a range of moved text is called, and its number.
fn range_name(e: &Element) -> String {
    e.attr("w:name").unwrap_or_default().trim().to_owned()
}

fn range_id(e: &Element) -> String {
    e.attr("w:id").unwrap_or_default().trim().to_owned()
}

/// Marks all that belongs to the moves with these names.
fn pair_moves(e: &mut Element, open: &mut BTreeSet<String>, names: &BTreeSet<String>) {
    for child in e.children.iter_mut().filter_map(el_mut) {
        match child.name.as_str() {
            "w:moveFromRangeStart" | "w:moveToRangeStart" if names.contains(&range_name(child)) => {
                open.insert(range_id(child));
                set_attr(child, PAIRED, "1".into());
            }
            "w:moveFromRangeEnd" | "w:moveToRangeEnd" => {
                open.remove(&range_id(child));
            }
            "w:moveFrom" | "w:moveTo" if !open.is_empty() => {
                set_attr(child, PAIRED, "1".into());
            }
            _ => {}
        }
        pair_moves(child, open, names);
    }
}

/// Makes deleted text usual text again.
fn undelete(e: &mut Element) {
    match e.name.as_str() {
        "w:delText" => e.name = "w:t".into(),
        "w:delInstrText" => e.name = "w:instrText".into(),
        // What somebody else has deleted stays so.
        "w:del" | "w:moveFrom" => return,
        _ => {}
    }
    e.children.iter_mut().filter_map(el_mut).for_each(undelete);
}

/// What settling leaves to be done at the end in a part in which changes
/// were settled.
#[derive(Debug, Default)]
pub(crate) struct Rest {
    /// The numbers of the ranges that began there.
    ranges: BTreeSet<String>,
    /// The numbers of the bookmarks of tables of contents that stood around
    /// nothing before.
    empty: BTreeSet<String>,
}

/// The same for all parts.
pub(crate) type Settled = BTreeMap<usize, Rest>;

/// Takes the marks off that settling put on controls.
fn forget(e: &mut Element) {
    e.attrs.retain(|(k, _)| k != KEEP);
}

/// Accepts or rejects tracked changes of the file.
pub(crate) fn settle(
    stories: &mut [Story],
    how: &Settle,
    part: Option<usize>,
    prompts: &Prompts,
    deadline: Option<Instant>,
    settled: &mut Settled,
) -> Result<(), Trouble> {
    let mut found = 0;
    for (i, story) in stories.iter_mut().enumerate() {
        if part.is_some_and(|part| part != i) {
            continue;
        }
        let block = how.block.map(|b| b.to_string());
        let mut settler = Settler {
            accept: how.accept,
            author: how.author.as_deref().map(str::trim),
            active: block.is_none(),
            block,
            found: 0,
            ranges: BTreeSet::new(),
            moves: false,
            rows: 0,
            line: false,
            prompts,
            deadline,
            steps: 0,
            late: false,
        };
        // Whether the part, or the block in it, holds something special.
        let held = match settler.block.as_deref() {
            Some(block) => crate::places::with_mark(&story.root, BLOCK, block),
            None => Some(&story.root),
        };
        let (mut moves, mut controls) = (false, false);
        let mut stack: Vec<&Element> = held.into_iter().collect();
        while let Some(e) = stack.pop() {
            moves |= matches!(e.name.as_str(), "w:moveFrom" | "w:moveTo");
            controls |= control_range(&e.name).is_some();
            stack.extend(e.elements());
        }
        if moves && settler.block.is_some() {
            let mut names = BTreeSet::new();
            settler.moved(&story.root, &mut BTreeMap::new(), &mut names);
            settler.moves = !names.is_empty();
            if settler.moves {
                pair_moves(&mut story.root, &mut BTreeSet::new(), &names);
            }
        }
        if controls {
            settler.controls(&mut story.root, &mut Ranges::default());
        }
        let empty = match settled.contains_key(&i) {
            true => BTreeSet::new(),
            false => {
                let mut empty = BTreeSet::new();
                crate::template::each_mut(&mut story.root, &mut |e| {
                    empty.extend(empty_targets(&e.children).into_values());
                });
                empty
            }
        };
        settler.within(&mut story.root);
        if controls {
            crate::template::each_mut(&mut story.root, &mut forget);
        }
        if settler.late {
            return Err(Trouble::new("changing the file takes too long"));
        }
        if settler.found > 0 {
            story.touched = true;
            settled
                .entry(i)
                .or_insert_with(|| Rest {
                    empty,
                    ..Rest::default()
                })
                .ranges
                .extend(settler.ranges);
        }
        found += settler.found;
    }
    if found > 0 || how.author.is_none() && how.block.is_none() {
        return Ok(());
    }
    let mut authors: BTreeSet<String> = BTreeSet::new();
    for story in stories.iter() {
        let mut stack = vec![&story.root];
        while let Some(e) = stack.pop() {
            if let Some(author) = e.attr("w:author").filter(|_| is_change(&e.name)) {
                authors.insert(shorten(author.trim()));
            }
            stack.extend(e.elements());
        }
    }
    let place = match (how.block, &how.author) {
        (Some(block), None) => format!("block {block} holds no tracked change"),
        (Some(block), Some(a)) => {
            format!(
                "block {block} holds no tracked change by \"{}\"",
                shorten(a)
            )
        }
        (None, a) => format!(
            "the file holds no tracked change by \"{}\"",
            shorten(a.as_deref().unwrap_or_default())
        ),
    };
    let names: Vec<String> = authors
        .into_iter()
        .take(10)
        .map(|a| format!("\"{a}\""))
        .collect();
    Err(Trouble::hint(
        place,
        if names.is_empty() {
            "it holds none at all".to_owned()
        } else {
            format!("the file has changes by {}", names.join(", "))
        },
    ))
}

/// A copy of something with all changes in it accepted, and without the
/// marks of bookmarks and comments: those stay where they were.
pub(crate) fn plain_copy(nodes: &[Node], prompts: &Prompts) -> Vec<Node> {
    let mut settler = Settler {
        accept: true,
        author: None,
        active: true,
        block: None,
        found: 0,
        ranges: BTreeSet::new(),
        moves: false,
        rows: 0,
        line: false,
        prompts,
        deadline: None,
        steps: 0,
        late: false,
    };
    let mut around = Element {
        children: nodes.to_vec(),
        ..Element::default()
    };
    settler.controls(&mut around, &mut Ranges::default());
    settler.within(&mut around);
    crate::template::each_mut(&mut around, &mut forget);
    crate::template::each_mut(&mut around, &mut |e| {
        e.children.retain(|n| {
            el(n).is_none_or(|c| {
                !mark(&c.name)
                    && c.name != GONE
                    && !(c.name.ends_with("RangeEnd") && c.name.starts_with("w:"))
            })
        });
    });
    around.children
}

/// How often each number of a drawing or a control is there.
fn numbers(root: &Element, out: &mut BTreeMap<(bool, String), usize>) {
    let mut stack = vec![root];
    while let Some(e) = stack.pop() {
        if let Some((control, key)) = number_of(e)
            && let Some(id) = e.attr(key)
        {
            *out.entry((control, id.trim().to_owned())).or_default() += 1;
        }
        stack.extend(e.elements());
    }
}

/// Whether an element holds the number of a control or of a drawing, and
/// under which name.
fn number_of(e: &Element) -> Option<(bool, &'static str)> {
    match e.name.as_str() {
        "wp:docPr" => Some((false, "id")),
        "w:id" => Some((true, "w:val")),
        _ => None,
    }
}

/// Gives the drawings and controls numbers of their own that a tracked
/// change shows twice: as they were and as they are.
pub(crate) fn own_numbers(stories: &mut [Story], before: &[Element]) {
    let (mut was, mut now) = (BTreeMap::new(), BTreeMap::new());
    for root in before {
        numbers(root, &mut was);
    }
    for story in stories.iter() {
        numbers(&story.root, &mut now);
    }
    let mut left: BTreeMap<(bool, String), usize> = now
        .iter()
        .filter_map(|(key, many)| {
            let may = was.get(key).copied().unwrap_or(0).max(1);
            (*many > may).then(|| (key.clone(), may))
        })
        .collect();
    if left.is_empty() {
        return;
    }
    let mut next = 1u32;
    for story in stories.iter_mut().filter(|s| s.touched) {
        let mut stack = vec![&mut story.root];
        while let Some(e) = stack.pop() {
            if let Some((control, key)) = number_of(e)
                && let Some(id) = e.attr(key)
                && let Some(may) = left.get_mut(&(control, id.trim().to_owned()))
            {
                if *may > 0 {
                    *may -= 1;
                } else {
                    let new = loop {
                        next += 1;
                        let new = next.to_string();
                        if !now.contains_key(&(control, new.clone())) {
                            break new;
                        }
                    };
                    set_attr(e, key, new);
                }
            }
            stack.extend(e.children.iter_mut().rev().filter_map(el_mut));
        }
    }
}

/// Accepts every tracked change of a part that stands for itself.
pub(crate) fn accept_all(story: &mut [Story; 1]) {
    let how = Settle {
        accept: true,
        author: None,
        block: None,
    };
    let prompts = Prompts::of(story, &BTreeMap::new());
    let mut settled = Settled::new();
    if settle(story, &how, None, &prompts, None, &mut settled).is_ok() {
        finish(story, &mut settled);
    }
}

/// Does what settling has left for the end.
pub(crate) fn finish(stories: &mut [Story], settled: &mut Settled) {
    for (i, Rest { ranges, empty }) in std::mem::take(settled) {
        let Some(story) = stories.get_mut(i) else {
            continue;
        };
        if !ranges.is_empty() {
            crate::template::each_mut(&mut story.root, &mut |e| {
                e.children.retain(|n| {
                    el(n).is_none_or(|c| {
                        !(c.name.ends_with("RangeEnd")
                            && (c.name.starts_with("w:move") || c.name.starts_with("w:customXml"))
                            && ranges.contains(&range_id(c)))
                    })
                });
            });
        }
        unused_comments(&mut story.root);
        // Where the heading of a table of contents went, its bookmark goes.
        crate::template::each_mut(&mut story.root, &mut |e| {
            let mut goes = empty_targets(&e.children);
            goes.retain(|_, id| !empty.contains(id));
            if !goes.is_empty() {
                let mut i = 0;
                e.children.retain(|_| {
                    i += 1;
                    !goes.contains_key(&(i - 1))
                });
            }
        });
    }
}

/// The marks in a list that belong to bookmarks of a table of contents
/// that stand around nothing, by their places, with their numbers.
fn empty_targets(list: &[Node]) -> BTreeMap<usize, String> {
    let mut goes = BTreeMap::new();
    let mut open: BTreeMap<String, usize> = BTreeMap::new();
    for (i, node) in list.iter().enumerate() {
        match el(node).filter(|e| mark(&e.name)) {
            Some(e) if e.name == "w:bookmarkStart" => {
                let name = e.attr("w:name").unwrap_or_default();
                if name.starts_with("_Toc") {
                    open.insert(range_id(e), i);
                }
            }
            Some(e) if e.name == "w:bookmarkEnd" => {
                if let Some(start) = open.remove(&range_id(e)) {
                    goes.extend([(start, range_id(e)), (i, range_id(e))]);
                }
            }
            Some(_) => {}
            None => open.clear(),
        }
    }
    goes
}

/// Lets a checkbox hold the state its sign shows: a change marks only the
/// sign.
fn tick(sdt: &mut Element) {
    let Some(checkbox) = sdt
        .child("w:sdtPr")
        .filter(|_| sdt.name == "w:sdt")
        .and_then(|pr| pr.child("w14:checkbox"))
    else {
        return;
    };
    let shown: String = sdt
        .child("w:sdtContent")
        .map(|c| c.descendants("w:t").into_iter().map(text_of).collect())
        .unwrap_or_default();
    let is = |state: &str| {
        checkbox
            .child(state)
            .and_then(|s| s.attr("w14:val"))
            .and_then(|v| u32::from_str_radix(v, 16).ok())
            .and_then(char::from_u32)
            .is_some_and(|c| shown.trim() == c.to_string())
    };
    let on = is("w14:checkedState");
    if on == is("w14:uncheckedState") {
        return;
    }
    let state = sdt
        .children
        .iter_mut()
        .filter_map(el_mut)
        .find(|c| c.name == "w:sdtPr")
        .into_iter()
        .flat_map(|pr| pr.children.iter_mut().filter_map(el_mut))
        .filter(|c| c.name == "w14:checkbox")
        .flat_map(|c| c.children.iter_mut().filter_map(el_mut))
        .find(|c| c.name == "w14:checked");
    if let Some(state) = state {
        state.attrs = vec![("w14:val".into(), u8::from(on).to_string())];
    }
}

/// Takes out the marks of comments whose sign went with a text.
fn unused_comments(root: &mut Element) {
    let mut there = BTreeSet::new();
    let mut ranges = false;
    let mut stack = vec![&*root];
    while let Some(e) = stack.pop() {
        match e.name.as_str() {
            "w:commentReference" => {
                there.extend(e.attr("w:id").map(str::to_owned));
            }
            "w:commentRangeStart" | "w:commentRangeEnd" => ranges = true,
            _ => {}
        }
        stack.extend(e.elements());
    }
    if !ranges {
        return;
    }
    crate::template::each_mut(root, &mut |e| {
        e.children.retain(|n| {
            el(n).is_none_or(|c| {
                !matches!(c.name.as_str(), "w:commentRangeStart" | "w:commentRangeEnd")
                    || c.attr("w:id").is_some_and(|id| there.contains(id))
            })
        });
    });
}

/// Whether an element is the mark of a tracked change.
pub(crate) fn is_change(name: &str) -> bool {
    change_kind(name).is_some()
}

/// The word for a kind of change.
fn change_kind(name: &str) -> Option<&'static str> {
    Some(match name {
        "w:ins" | "w:cellIns" => "inserted",
        "w:del" | "w:cellDel" => "deleted",
        "w:moveFrom" => "moved_away",
        "w:moveTo" => "moved_here",
        "w:customXmlInsRangeStart" => "inserted",
        "w:customXmlDelRangeStart" => "deleted",
        "w:customXmlMoveFromRangeStart" => "moved_away",
        "w:customXmlMoveToRangeStart" => "moved_here",
        "w:numberingChange" | "w:tblGridChange" | "w:rPrChange" | "w:pPrChange"
        | "w:sectPrChange" | "w:tblPrChange" | "w:tblPrExChange" | "w:trPrChange"
        | "w:tcPrChange" | "w:cellMerge" => "formatted",
        _ => return None,
    })
}

/// The tracked changes of a file, block by block: who did what.
pub(crate) fn describe(stories: &[Story], most: usize) -> (Vec<Value>, usize) {
    struct Found<'s> {
        place: &'s str,
        block: Option<usize>,
        kind: &'static str,
        author: &'s str,
        date: &'s str,
        text: String,
    }
    fn walk<'s>(e: &'s Element, place: &'s str, block: Option<usize>, out: &mut Vec<Found<'s>>) {
        let mut beside = e.elements().peekable();
        while let Some(child) = beside.next() {
            // What was added or taken out in a range like this is the
            // control that begins in it, not what it holds.
            let control = control_range(&child.name).is_some();
            let begins = beside.peek().is_some_and(|next| {
                next.name != "w:sdtContent" && wrapper(&next.name) || next.name == "w:smartTag"
            });
            if let Some(kind) = change_kind(&child.name).filter(|_| !control || begins) {
                let author = child.attr("w:author").unwrap_or_default();
                let date = child.attr("w:date").unwrap_or_default();
                let mut text = String::new();
                if kind != "formatted" {
                    for name in ["w:t", "w:delText"] {
                        for t in child.descendants(name) {
                            if text.len() < 1000 {
                                text.push_str(&text_of(t));
                            }
                        }
                    }
                }
                match out.last_mut() {
                    Some(last)
                        if last.place == place
                            && last.block == block
                            && last.kind == kind
                            && last.author == author
                            && last.date == date =>
                    {
                        if last.text.len() < 1000 && !text.is_empty() {
                            if !last.text.is_empty() {
                                last.text.push_str(" … ");
                            }
                            last.text.push_str(&text);
                        }
                    }
                    _ => out.push(Found {
                        place,
                        block,
                        kind,
                        author,
                        date,
                        text,
                    }),
                }
            }
            if !child.name.ends_with("Change") {
                walk(child, place, block, out);
            }
        }
    }
    fn blocks<'s>(e: &'s Element, place: &'s str, number: &mut usize, out: &mut Vec<Found<'s>>) {
        let mut beside = e.elements().peekable();
        while let Some(child) = beside.next() {
            match child.name.as_str() {
                "w:p" | "w:tbl" => {
                    *number += 1;
                    walk(child, place, Some(*number), out);
                }
                name if wrapper(name) => blocks(child, place, number, out),
                // A control around blocks that was added or taken out.
                name if control_range(name).is_some() => {
                    let begins = beside
                        .peek()
                        .is_some_and(|next| next.name != "w:sdtContent" && wrapper(&next.name));
                    if let Some(kind) = change_kind(name).filter(|_| begins) {
                        out.push(Found {
                            place,
                            block: None,
                            kind,
                            author: child.attr("w:author").unwrap_or_default(),
                            date: child.attr("w:date").unwrap_or_default(),
                            text: String::new(),
                        });
                    }
                }
                _ => {}
            }
        }
    }
    let mut found = Vec::new();
    let names = crate::places::story_names(stories);
    for (story, name) in stories.iter().zip(&names) {
        match crate::places::blocks_of(&story.root) {
            Some(list) => blocks(list, name, &mut 0, &mut found),
            None => walk(&story.root, name, None, &mut found),
        }
    }
    let all = found.len();
    let list = found
        .into_iter()
        .take(most)
        .map(|f| {
            let mut entry = serde_json::Map::new();
            entry.insert("change".into(), json!(f.kind));
            entry.insert("in".into(), json!(f.place));
            if let Some(block) = f.block {
                entry.insert("block".into(), json!(block));
            }
            entry.insert("author".into(), json!(cut(f.author)));
            if !f.date.is_empty() {
                entry.insert("date".into(), json!(cut(f.date)));
            }
            if !f.text.is_empty() {
                entry.insert("text".into(), json!(cut(&f.text)));
            }
            Value::Object(entry)
        })
        .collect();
    (list, all)
}
