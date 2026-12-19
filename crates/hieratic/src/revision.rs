//! Tracked changes in an existing file: showing what a request changes as
//! tracked, and accepting or rejecting what the file holds.
//!
//! The changes themselves know nothing of this. Every paragraph, row and
//! cell is given a name before they begin, and afterwards the text is
//! compared with what it was: what kept its name is compared word by word,
//! what lost it was taken out, and what has none is new.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Instant;

use serde_json::{Value, json};

use crate::edit::{Trouble, empty, new_text, shorten, text_of};
use crate::places::{BLOCK, GONE, ROW, Story, TABLE, cut, el_mut, gone, is_mark, wrapper};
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
}

/// The smallest piece of a line.
struct Token {
    kind: Kind,
    /// What two pieces are told apart by.
    key: String,
    nodes: Vec<Node>,
    /// How much text it is.
    size: usize,
}

/// Who signs the changes, and the numbers they get.
pub(crate) struct Pen<'a> {
    author: &'a str,
    date: Option<&'a str>,
    used: BTreeSet<u32>,
    last: u32,
    work: usize,
    deadline: Option<Instant>,
}

impl<'a> Pen<'a> {
    pub fn new(
        author: &'a str,
        date: Option<&'a str>,
        stories: &[Story],
        deadline: Option<Instant>,
    ) -> Self {
        let mut used = BTreeSet::new();
        for story in stories {
            let mut stack = vec![&story.root];
            while let Some(e) = stack.pop() {
                used.extend(e.attr("w:id").and_then(|v| v.trim().parse::<u32>().ok()));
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
            last,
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
        // What comes back does so without the marks that are still there.
        let mut kept = BTreeSet::new();
        let mut stack = vec![&*new];
        while let Some(e) = stack.pop() {
            if mark(&e.name) {
                kept.insert(mark_key(e));
            }
            stack.extend(e.elements());
        }
        let mut old = old.clone();
        if !kept.is_empty() {
            crate::template::each_mut(&mut old, &mut |e| {
                if e.name != "w:p" || e.children.iter().filter_map(el).any(|c| mark(&c.name)) {
                    e.children.retain(|n| {
                        el(n).is_none_or(|c| !mark(&c.name) || !kept.contains(&mark_key(c)))
                    });
                }
            });
        }
        match new.name.as_str() {
            "w:document" => {
                let was = old.child("w:body").cloned().unwrap_or_default();
                for body in new.children.iter_mut() {
                    if let Node::Element(body) = body
                        && body.name == "w:body"
                    {
                        self.text(&was, body)?;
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
            _ => self.text(&old, new)?,
        }
        Ok(())
    }

    /// Compares two texts of their own: a body, a note, a cell.
    fn text(&mut self, old: &Element, new: &mut Element) -> Result<(), Trouble> {
        let list = std::mem::take(&mut new.children);
        new.children = self.list(&old.children, list, Level::Blocks)?;
        self.end(&mut new.children);
        Ok(())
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
    fn add(&mut self, out: &mut Vec<Node>, e: Element, deleted: Option<bool>) {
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
                let was: Vec<Node> = old
                    .children
                    .iter()
                    .filter(|n| !is_props(n))
                    .cloned()
                    .collect();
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
                let was = old.child("w:sdtContent").cloned().unwrap_or_default();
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

    /// See [`steady_end`]. Only marks of this request are moved.
    fn end(&mut self, list: &mut [Node]) {
        let used = std::mem::take(&mut self.used);
        let ours = |e: &Element| {
            e.attr("w:id")
                .and_then(|v| v.parse::<u32>().ok())
                .is_some_and(|n| !used.contains(&n))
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
    fn line(&mut self, old: &[Node], new: Vec<Node>) -> Result<Vec<Node>, Trouble> {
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
        old: &[Node],
        mut new: Vec<Node>,
    ) -> Result<Vec<(Way, Vec<Node>)>, Trouble> {
        self.in_time()?;
        // What is the same at both ends stays as it is written.
        let head = old.iter().zip(&new).take_while(|(a, b)| a == b).count();
        let tail = old[head..]
            .iter()
            .rev()
            .zip(new[head..].iter().rev())
            .take_while(|(a, b)| a == b)
            .count();
        let (head, tail) = around_fields(old, &new, head, tail);
        let end = new.split_off(new.len() - tail);
        let middle = new.split_off(head);
        let mut was = tokens(&old[head..old.len() - tail])?;
        // The marks of bookmarks and comments stand where the new text
        // has them.
        was.retain(|t| t.kind != Kind::Mark);
        let now = tokens(&middle)?;
        let pairs = self.pairs(&was, &now);

        let mut out = vec![(Way::Same, new)];
        let (mut same, mut lost, mut added) = (Vec::new(), Vec::new(), Vec::new());
        let mut was = was.into_iter().enumerate().peekable();
        for (j, token) in now.into_iter().enumerate() {
            let Some(i) = pairs.get(&j).copied() else {
                added.push(token);
                continue;
            };
            while let Some((_, gone)) = was.next_if(|(k, _)| *k < i) {
                lost.push(gone);
            }
            let old = was.next().map(|(_, t)| t);
            if !lost.is_empty() || !added.is_empty() {
                out.push((Way::Same, join(std::mem::take(&mut same))));
                out.push((Way::Gone, join(std::mem::take(&mut lost))));
                out.push((Way::New, join(std::mem::take(&mut added))));
            }
            same.push(match old {
                Some(old) if old.kind == Kind::Holder && old.nodes != token.nodes => {
                    self.inside(&old, token)?
                }
                _ => token,
            });
        }
        lost.extend(was.map(|(_, t)| t));
        out.push((Way::Same, join(same)));
        out.push((Way::Gone, join(lost)));
        out.push((Way::New, join(added)));
        out.push((Way::Same, end));
        Ok(out)
    }

    /// Which pieces of the new line are which of the old one.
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
    fn inside(&mut self, old: &Token, mut new: Token) -> Result<Token, Trouble> {
        let (Some(Node::Element(was)), Some(Node::Element(now))) =
            (old.nodes.first(), new.nodes.first_mut())
        else {
            return Ok(new);
        };
        match now.name.as_str() {
            "w:r" => self.boxes(was, now)?,
            "w:sdt" => {
                let was = was.child("w:sdtContent").cloned().unwrap_or_default();
                for inner in now.children.iter_mut() {
                    if let Node::Element(inner) = inner
                        && inner.name == "w:sdtContent"
                    {
                        let list = std::mem::take(&mut inner.children);
                        inner.children = self.line(&was.children, list)?;
                    }
                }
            }
            // What somebody else has added before: what is added now stands
            // beside it, what is taken out in it.
            "w:ins" | "w:moveTo" => {
                let list = std::mem::take(&mut now.children);
                let shell = now.clone();
                let mut nodes = Vec::new();
                for (way, list) in self.parts(&was.children, list)? {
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
                    nodes.push(Node::Element(around));
                }
                new.nodes = nodes;
            }
            _ => {
                let list = std::mem::take(&mut now.children);
                now.children = self.line(&was.children, list)?;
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
        let Some(at) = in_front(&list[..last], name) else {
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
        track::end_mark(front, &mark, id());
        let front = look_of(front);
        let Some(Node::Element(p)) = list.get_mut(last) else {
            return;
        };
        let own = look_of(p);
        if own == front
            || p.child("w:pPr")
                .is_some_and(|p| p.child("w:pPrChange").is_some())
        {
            continue;
        }
        let was = if deleted { own } else { front.clone() };
        let props = track::child_at(p, "w:pPr", |_| 0);
        if deleted {
            let rest: Vec<Node> = std::mem::take(&mut props.children)
                .into_iter()
                .filter(|n| el(n).is_some_and(|e| not_look(&e.name)))
                .collect();
            props.children = front;
            props.children.extend(rest);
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
    props
        .children
        .retain(|n| el(n).is_none_or(|e| e.name != "w:rPr" || !e.children.is_empty()));
    p.children
        .retain(|n| el(n).is_none_or(|e| e.name != "w:pPr" || !e.children.is_empty()));
}

fn child_mut<'e>(e: &'e mut Element, name: &str) -> Option<&'e mut Element> {
    e.children.iter_mut().find_map(|n| match n {
        Node::Element(c) if c.name == name => Some(c),
        _ => None,
    })
}

/// The last paragraph in front of a change that is not part of it.
fn in_front(list: &[Node], name: &str) -> Option<usize> {
    for (i, node) in list.iter().enumerate().rev() {
        let Some(e) = el(node) else { continue };
        match e.name.as_str() {
            "w:p" => {
                if e.child("w:pPr")
                    .is_some_and(|p| p.child("w:sectPr").is_some())
                {
                    return None;
                }
                if end_mark(e, name).is_none() {
                    return Some(i);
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
            _ => return None,
        }
    }
    None
}

/// The first and the last node of each field that begins and ends in a
/// line, without those inside of others.
fn fields(nodes: &[Node]) -> Vec<(usize, usize)> {
    let mut out: Vec<(usize, usize)> = Vec::new();
    let mut open = Vec::new();
    for (i, e) in nodes
        .iter()
        .enumerate()
        .filter_map(|(i, n)| Some((i, el(n)?)))
    {
        if e.name != "w:r" {
            continue;
        }
        for mark in e.elements().filter(|c| c.name == "w:fldChar") {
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
fn around_fields(old: &[Node], new: &[Node], head: usize, tail: usize) -> (usize, usize) {
    let (mut head, mut tail) = (head, tail);
    let lines = [(old.len(), fields(old)), (new.len(), fields(new))];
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
fn tokens(nodes: &[Node]) -> Result<Vec<Token>, Trouble> {
    let mut out = Vec::new();
    // The pieces of a field that has not ended yet, and how many began.
    let mut field: Vec<Node> = Vec::new();
    let mut open = 0usize;
    let whole = |nodes: Vec<Node>| {
        let mut key = String::from("\u{1}");
        let mut size = 1;
        for node in &nodes {
            if let Node::Element(e) = node {
                e.write(&mut key);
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
    let torn = || {
        Trouble::hint(
            "a change reaches into a field that goes over several paragraphs, which cannot be shown as tracked",
            "leave \"track_changes\" out, or change the place in Word",
        )
    };
    for node in nodes {
        let Node::Element(e) = node else { continue };
        if e.name != "w:r" {
            if open > 0 {
                field.push(node.clone());
            } else if mark(&e.name) {
                let mut token = whole(vec![node.clone()]);
                token.kind = Kind::Mark;
                token.size = 0;
                out.push(token);
            } else if e.name != "w:proofErr" {
                let mut token = whole(vec![node.clone()]);
                if holder(&e.name) {
                    token.kind = Kind::Holder;
                    if let Some(id) = e.attr(SAME) {
                        token.key = format!("\u{1}{id}");
                    }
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
            Node::Element(Element {
                name: "w:r".into(),
                attrs: Vec::new(),
                children,
            })
        };
        for inner in e.elements() {
            match (inner.name.as_str(), inner.attr("w:fldCharType")) {
                ("w:rPr" | "w:lastRenderedPageBreak", _) => {}
                ("w:fldChar", Some("begin")) => {
                    open += 1;
                    field.push(run(Node::Element(inner.clone())));
                }
                ("w:fldChar", kind) => {
                    if open == 0 {
                        return Err(torn());
                    }
                    field.push(run(Node::Element(inner.clone())));
                    if kind == Some("end") {
                        open -= 1;
                        if open == 0 {
                            out.push(whole(std::mem::take(&mut field)));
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
                    let mut token = whole(vec![run(Node::Element(inner.clone()))]);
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
    if open > 0 {
        return Err(torn());
    }
    Ok(out)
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
            out.extend(token.nodes);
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
            out.extend(token.nodes);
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
    /// Only those of this author.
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
        self.active
            && self
                .author
                .is_none_or(|a| mark.attr("w:author").unwrap_or_default().trim() == a)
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
                        }
                        "w:rPr" | "w:sectPr" => self.props(&mut e),
                        "w:cellMerge" if self.mine(&e) => {
                            self.found += 1;
                            continue;
                        }
                        _ => {}
                    }
                    props.children.push(Node::Element(e));
                }
                text => props.children.push(text),
            }
        }
        let Some(old) = old.filter(|_| !self.accept) else {
            return;
        };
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
        e.children = self.list(children);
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
        // What stood in paragraphs whose end went: it belongs to the next.
        let mut carry: Option<(Element, Vec<Node>)> = None;
        for node in nodes {
            let Node::Element(mut e) = node else {
                out.push(node);
                continue;
            };
            let around = self.active;
            if self.block.is_some() && e.attr(BLOCK) == self.block.as_deref() {
                self.active = true;
            }
            match e.name.as_str() {
                "w:p" => {
                    let goes = self.paragraph(&mut e);
                    if let Some((_, held)) = carry.take() {
                        let to = usize::from(e.child("w:pPr").is_some());
                        e.children.splice(to..to, held);
                    }
                    if goes {
                        if let Some(n) = e.attr(BLOCK).and_then(|n| n.parse().ok()) {
                            out.push(gone(BLOCK, n));
                        }
                        let held = e
                            .children
                            .iter()
                            .filter(|n| el(n).is_none_or(|c| c.name != "w:pPr"))
                            .cloned()
                            .collect();
                        carry = Some((e, held));
                    } else {
                        out.push(Node::Element(e));
                    }
                }
                name if mark(name) && carry.is_some() => {
                    if let Some((_, held)) = &mut carry {
                        held.push(Node::Element(e));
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
        let inner = self.list(inner);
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
                self.within(&mut e);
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
                let full = |e: &Element| {
                    e.child("w:sdtContent")
                        .is_some_and(|c| c.elements().any(|c| c.name != GONE))
                };
                let was = full(&e);
                self.within(&mut e);
                if full(&e) || !was {
                    out.push(Node::Element(e));
                } else if let Some(inner) = e.child("w:sdtContent") {
                    // The places that went with it are remembered.
                    out.extend(inner.children.iter().cloned());
                }
            }
            "w:moveFromRangeStart"
            | "w:moveToRangeStart"
            | "w:customXmlInsRangeStart"
            | "w:customXmlDelRangeStart"
            | "w:customXmlMoveFromRangeStart"
            | "w:customXmlMoveToRangeStart"
                if self.mine(&e) =>
            {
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
                if self.author.is_none() && self.active {
                    e.children
                        .retain(|n| el(n).is_none_or(|c| c.name != "w:tblGridChange"));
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

/// What stands among the properties and is none that a change of the look
/// speaks of.
fn props_beside(props: &str, name: &str) -> bool {
    match props {
        "w:pPr" => matches!(name, "w:rPr" | "w:sectPr"),
        "w:sectPr" => matches!(name, "w:headerReference" | "w:footerReference"),
        _ => false,
    }
}

/// Puts what is left of paragraphs that went where no paragraph follows.
fn flush(carry: &mut Option<(Element, Vec<Node>)>, out: &mut Vec<Node>) {
    let Some((mut p, held)) = carry.take() else {
        return;
    };
    if held.iter().filter_map(el).all(|e| mark(&e.name)) {
        out.extend(held);
        return;
    }
    p.children
        .retain(|n| el(n).is_some_and(|e| e.name == "w:pPr"));
    p.children.extend(held);
    // It is there again.
    if let Some(at) = out
        .iter()
        .rposition(|n| el(n).is_some_and(|e| e.name == GONE && e.attr(BLOCK) == p.attr(BLOCK)))
    {
        out.remove(at);
    }
    out.push(Node::Element(p));
}

/// Makes deleted text usual text again.
fn undelete(e: &mut Element) {
    crate::template::each_mut(e, &mut |e| match e.name.as_str() {
        "w:delText" => e.name = "w:t".into(),
        "w:delInstrText" => e.name = "w:instrText".into(),
        _ => {}
    });
}

/// Accepts or rejects tracked changes of the file.
pub(crate) fn settle(
    stories: &mut [Story],
    how: &Settle,
    part: Option<usize>,
) -> Result<(), Trouble> {
    let mut found = 0;
    for (i, story) in stories.iter_mut().enumerate() {
        if part.is_some_and(|part| part != i) {
            continue;
        }
        let mut settler = Settler {
            accept: how.accept,
            author: how.author.as_deref().map(str::trim),
            block: how.block.map(|b| b.to_string()),
            active: how.block.is_none(),
            found: 0,
            ranges: BTreeSet::new(),
        };
        settler.within(&mut story.root);
        if !settler.ranges.is_empty() {
            let ranges = settler.ranges;
            crate::template::each_mut(&mut story.root, &mut |e| {
                e.children.retain(|n| {
                    el(n).is_none_or(|c| {
                        !(c.name.ends_with("RangeEnd")
                            && (c.name.starts_with("w:move") || c.name.starts_with("w:customXml"))
                            && c.attr("w:id").is_some_and(|id| ranges.contains(id.trim())))
                    })
                });
            });
        }
        if settler.found > 0 {
            story.touched = true;
            unused_comments(&mut story.root);
            ticks(&mut story.root);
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

/// Lets every checkbox hold the state its sign shows: a change marks only
/// the sign.
fn ticks(root: &mut Element) {
    crate::template::each_mut(root, &mut |sdt| {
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
    });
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
fn is_change(name: &str) -> bool {
    change_kind(name).is_some()
}

/// The word for a kind of change.
fn change_kind(name: &str) -> Option<&'static str> {
    Some(match name {
        "w:ins" | "w:cellIns" => "inserted",
        "w:del" | "w:cellDel" => "deleted",
        "w:moveFrom" => "moved_away",
        "w:moveTo" => "moved_here",
        "w:rPrChange" | "w:pPrChange" | "w:sectPrChange" | "w:tblPrChange" | "w:tblPrExChange"
        | "w:trPrChange" | "w:tcPrChange" | "w:cellMerge" => "formatted",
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
        for child in e.elements() {
            if let Some(kind) = change_kind(&child.name) {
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
        for child in e.elements() {
            match child.name.as_str() {
                "w:p" | "w:tbl" => {
                    *number += 1;
                    walk(child, place, Some(*number), out);
                }
                name if wrapper(name) => blocks(child, place, number, out),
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
