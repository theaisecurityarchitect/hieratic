//! What hangs on a text from outside, in parts of a file that are written
//! several times: notes, comments and charts. Every copy of the text gets
//! one of its own, filled with the values of its entry.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::Value;

use crate::edit::{Filler, Trouble, end_with_paragraph, weigh};
use crate::graft::{Graft, target, written};
use crate::places::{el_mut, set_attr};
use crate::template::{Rel, each_mut, resolve};
use crate::xml::{Element, Node};

/// On a sign in the text: the number its note had in the file, or nothing
/// once the marks around it have the new number as well.
const WAS: &str = "\u{1}was";
/// On a note that was filled, or whose sign is gone.
const DONE: &str = "\u{1}done";
/// In front of the number of a chart that is to be copied.
const CHART: char = '\u{1}';

/// How deep notes can stand in notes.
const MAX_WITHIN: usize = 4;

/// The kinds of notes: the sign in the text, the note, and where it stands
/// for messages.
const KINDS: [(&str, &str, &str); 3] = [
    ("w:footnoteReference", "w:footnote", " (in a footnote)"),
    ("w:endnoteReference", "w:endnote", " (in an endnote)"),
    ("w:commentReference", "w:comment", " (in a comment)"),
];

struct Original {
    note: Element,
    /// The part it stands in.
    story: usize,
    uses: usize,
}

/// A chart or a diagram that is to be copied for an entry.
struct Chart {
    story: usize,
    /// Its relationship in the file.
    id: String,
    names: Vec<(String, Value)>,
}

/// What is known about the notes and charts of the file, and what was made.
#[derive(Default)]
pub(crate) struct Copies {
    notes: BTreeMap<(usize, String), Original>,
    /// The highest number of each kind.
    last: [i64; 3],
    /// The notes that were filled.
    made: Vec<(usize, String, Element)>,
    /// The notes that are being filled now.
    within: Vec<(usize, String)>,
    /// The part the work is in.
    pub story: usize,
    /// The relationships that lead to a chart with placeholders.
    drawn: BTreeSet<(usize, String)>,
    charts: Vec<Chart>,
    /// The numbers paragraphs of comments are known by.
    paragraphs: BTreeSet<String>,
    next_paragraph: u32,
    /// Which comment answers which, by those numbers, and the number the
    /// last copy of each has.
    answers: BTreeMap<String, String>,
    latest: BTreeMap<String, String>,
    /// The copies: the old number, the new one, and the one it answers.
    threads: Vec<(String, String, Option<String>)>,
}

fn number(e: &Element) -> Option<&str> {
    e.attr("w:id").map(str::trim)
}

/// The number of its last paragraph, by which other parts know a comment.
fn known_by(note: &Element) -> Option<String> {
    let last = note.elements().filter(|e| e.name == "w:p").last()?;
    Some(last.attr("w14:paraId")?.to_ascii_uppercase())
}

/// An attribute by the end of its name: prefixes differ.
fn ending<'e>(e: &'e Element, key: &str) -> Option<&'e str> {
    e.attrs
        .iter()
        .find(|(k, _)| k.rsplit(':').next() == Some(key))
        .map(|(_, v)| v.as_str())
}

impl Copies {
    /// Takes down the notes of a part.
    pub fn read(&mut self, story: usize, root: &Element) {
        for note in root.elements() {
            let Some(kind) = KINDS.iter().position(|k| k.1 == note.name) else {
                continue;
            };
            let Some(id) = number(note) else { continue };
            if let Ok(n) = id.parse::<i64>() {
                self.last[kind] = self.last[kind].max(n.min(i64::from(i32::MAX / 2)));
            }
            if note.attr("w:type").is_some_and(|t| t != "normal") {
                continue;
            }
            self.notes
                .entry((kind, id.to_owned()))
                .or_insert_with(|| Original {
                    note: note.clone(),
                    story,
                    uses: 0,
                });
        }
        for p in root.descendants("w:p") {
            if let Some(id) = p.attr("w14:paraId") {
                self.paragraphs.insert(id.to_ascii_uppercase());
            }
        }
    }

    /// Takes down which comment answers which.
    pub fn read_answers(&mut self, root: &Element) {
        for e in root.elements() {
            if let (Some(id), Some(to)) = (ending(e, "paraId"), ending(e, "paraIdParent")) {
                self.answers
                    .insert(id.to_ascii_uppercase(), to.to_ascii_uppercase());
            }
        }
    }

    /// Takes down where the charts with placeholders are shown.
    pub fn read_charts(&mut self, graft: &mut Graft, drawn: &[String]) -> Result<(), Trouble> {
        if drawn.is_empty() {
            return Ok(());
        }
        for story in 0..*graft.live {
            let mut shown = BTreeSet::new();
            let mut stack = vec![&graft.stories[story].root];
            while let Some(e) = stack.pop() {
                if let Some(id) = chart_key(e).and_then(|key| e.attr(key)) {
                    shown.insert(id.to_owned());
                }
                stack.extend(e.elements());
            }
            for (id, part) in graft.targets(story)? {
                if drawn.contains(&part) && shown.contains(&id) {
                    self.drawn.insert((story, id));
                }
            }
        }
        Ok(())
    }

    /// How many notes, charts and comments were written until now.
    pub fn so_far(&self) -> [usize; 3] {
        [self.made.len(), self.charts.len(), self.threads.len()]
    }

    /// Forgets those that were written since then.
    pub fn back_to(&mut self, [made, charts, threads]: [usize; 3]) {
        self.made.truncate(made);
        self.charts.truncate(charts);
        self.threads.truncate(threads);
    }

    fn paragraph(&mut self) -> String {
        loop {
            self.next_paragraph += 1;
            let fresh = format!("{:08X}", 0x2000_0000 + self.next_paragraph);
            if self.paragraphs.insert(fresh.clone()) {
                return fresh;
            }
        }
    }
}

/// The attribute that names the part a chart or a diagram stands in.
fn chart_key(e: &Element) -> Option<&'static str> {
    match e.name.as_str() {
        "c:chart" | "cx:chart" => Some("r:id"),
        "dgm:relIds" => Some("r:dm"),
        _ => None,
    }
}

impl Filler {
    /// Gives a sign in the text the note it has in this copy of the text.
    /// What somebody took out is not filled.
    pub(crate) fn sign(&mut self, e: &mut Element, fills: bool) {
        let Some(kind) = KINDS.iter().position(|k| k.0 == e.name) else {
            return;
        };
        let Some(id) = number(e).map(str::to_owned) else {
            return;
        };
        let key = (kind, id);
        if self.copies.within.len() >= MAX_WITHIN || self.copies.within.contains(&key) {
            return;
        }
        let Some(original) = self.copies.notes.get_mut(&key) else {
            return;
        };
        original.uses += 1;
        let first = original.uses == 1;
        let (mut note, story) = (original.note.clone(), original.story);
        let (nodes, bytes) = weigh(&note.children);
        if !self.charge(nodes + 1, bytes) {
            return;
        }
        let known = known_by(&note).filter(|_| kind == 2);
        set_attr(e, WAS, key.1.clone());
        let mut now = key.1.clone();
        if !first {
            self.copies.last[kind] += 1;
            now = self.copies.last[kind].to_string();
            set_attr(e, "w:id", now.clone());
            set_attr(&mut note, "w:id", now.clone());
        }
        if fills {
            let place = std::mem::replace(&mut self.place, KINDS[kind].2);
            let before = std::mem::replace(&mut self.copies.story, story);
            self.copies.within.push(key);
            let inner = std::mem::take(&mut note.children);
            note.children = self.blocks(inner);
            end_with_paragraph(&mut note.children);
            self.copies.within.pop();
            self.copies.story = before;
            self.place = place;
        }
        if !first {
            self.renumber(&mut note.children);
        }
        if let Some(known) = known {
            let mut fresh = known.clone();
            if !first {
                fresh = self.copies.paragraph();
                let last = note.children.iter_mut().rev().filter_map(el_mut);
                if let Some(p) = last.into_iter().find(|e| e.name == "w:p") {
                    set_attr(p, "w14:paraId", fresh.clone());
                }
                let answers = self
                    .copies
                    .answers
                    .get(&known)
                    .and_then(|to| self.copies.latest.get(to))
                    .cloned();
                self.copies
                    .threads
                    .push((known.clone(), fresh.clone(), answers));
            }
            self.copies.latest.insert(known, fresh);
        }
        self.copies.made.push((kind, now, note));
    }

    /// Looks after the signs in what was written for one entry: those that
    /// nobody filled, as in text that was taken out, and the marks around
    /// the text of a comment.
    pub(crate) fn signs_of_round(&mut self, nodes: &mut [Node]) {
        fn refer(nodes: &mut [Node], f: &mut impl FnMut(&mut Element)) {
            for e in nodes.iter_mut().filter_map(el_mut) {
                each_mut(e, f);
            }
        }
        if self.copies.notes.is_empty() {
            return;
        }
        let mut moved: BTreeMap<String, String> = BTreeMap::new();
        refer(nodes, &mut |e| {
            if !KINDS.iter().any(|k| k.0 == e.name) {
                return;
            }
            if e.attr(WAS).is_none() {
                self.sign(e, false);
            }
            if e.name == "w:commentReference"
                && let (Some(was), Some(now)) = (e.attr(WAS), number(e))
                && !was.is_empty()
                && was != now
            {
                moved.insert(was.to_owned(), now.to_owned());
            }
            set_attr(e, WAS, String::new());
        });
        if moved.is_empty() {
            return;
        }
        refer(nodes, &mut |e| {
            if matches!(e.name.as_str(), "w:commentRangeStart" | "w:commentRangeEnd")
                && let Some(now) = number(e).and_then(|id| moved.get(id)).cloned()
            {
                set_attr(e, "w:id", now);
            }
        });
    }

    /// Remembers a chart that stands in a part that repeats.
    pub(crate) fn chart(&mut self, e: &mut Element) {
        let Some(key) = chart_key(e) else { return };
        if self.scope.depth() == 0 {
            return;
        }
        let Some(id) = e.attr(key).map(str::to_owned) else {
            return;
        };
        let at = (self.copies.story, id);
        if !self.copies.drawn.contains(&at) {
            return;
        }
        let names = self.scope.names().to_vec();
        let size = names.iter().map(|(_, v)| v.to_string().len()).sum();
        if !self.charge(50, size) {
            return;
        }
        set_attr(e, key, format!("{CHART}{}", self.copies.charts.len()));
        self.copies.charts.push(Chart {
            story: at.0,
            id: at.1,
            names,
        });
    }
}

/// Whether a note needs no filling any more.
pub(crate) fn is_done(note: &Element) -> bool {
    note.attr(DONE).is_some()
}

/// Puts the notes that were filled with the text into their part, and marks
/// those whose sign went with the text: there are no values for them.
/// `left` are the signs that are there still.
pub(crate) fn settle_notes(
    filler: &mut Filler,
    root: &mut Element,
    had: &BTreeSet<(&'static str, String)>,
    left: &BTreeSet<(&'static str, String)>,
) -> bool {
    let one = match root.name.as_str() {
        "w:footnotes" => 0,
        "w:endnotes" => 1,
        "w:comments" => 2,
        _ => return false,
    };
    let mut made: BTreeMap<String, Element> = BTreeMap::new();
    let mut order = Vec::new();
    filler.copies.made.retain_mut(|(kind, id, note)| {
        if *kind != one {
            return true;
        }
        order.push(id.clone());
        made.insert(std::mem::take(id), std::mem::take(note));
        false
    });
    let any = !made.is_empty();
    for note in root.children.iter_mut().filter_map(el_mut) {
        if note.name != KINDS[one].1 || note.attr("w:type").is_some_and(|t| t != "normal") {
            continue;
        }
        let Some(id) = number(note).map(str::to_owned) else {
            continue;
        };
        if let Some(new) = made.remove(&id) {
            *note = new;
            set_attr(note, DONE, String::new());
        } else {
            let sign = (KINDS[one].1, id);
            if had.contains(&sign) && !left.contains(&sign) {
                set_attr(note, DONE, String::new());
            }
        }
    }
    for id in order {
        if let Some(mut note) = made.remove(&id) {
            set_attr(&mut note, DONE, String::new());
            root.children.push(Node::Element(note));
        }
    }
    any
}

/// Takes the marks off.
pub(crate) fn unmark(root: &mut Element) {
    each_mut(root, &mut |e| {
        if e.name.ends_with("Reference") || KINDS.iter().any(|k| k.1 == e.name) {
            e.attrs.retain(|(k, _)| k != WAS && k != DONE);
        }
    });
}

/// Says which of the copied comments answer which, and which are done.
pub(crate) fn settle_threads(filler: &mut Filler, root: &mut Element) -> bool {
    let threads = std::mem::take(&mut filler.copies.threads);
    let mut known: BTreeMap<String, Element> = BTreeMap::new();
    for e in root.elements() {
        if let Some(id) = ending(e, "paraId") {
            known.insert(id.to_ascii_uppercase(), e.clone());
        }
    }
    let mut any = false;
    for (was, now, answers) in threads {
        let Some(mut e) = known.get(&was).cloned() else {
            continue;
        };
        e.attrs.retain_mut(|(k, v)| match k.rsplit(':').next() {
            Some("paraId") => {
                v.clone_from(&now);
                true
            }
            Some("paraIdParent") => match &answers {
                Some(to) => {
                    v.clone_from(to);
                    true
                }
                None => false,
            },
            _ => true,
        });
        root.children.push(Node::Element(e));
        any = true;
    }
    any
}

/// Gives every copy of a chart numbers of its own. `drawn` are the parts
/// with placeholders; those that only copies showed are taken out of it.
pub(crate) fn settle_charts(
    graft: &mut Graft,
    filler: &mut Filler,
    drawn: &mut Vec<String>,
    shared: &BTreeSet<String>,
) -> Result<(), Trouble> {
    let charts = std::mem::take(&mut filler.copies.charts);
    let links = std::mem::take(&mut filler.copies.drawn);
    let mut parts: BTreeMap<(usize, String), String> = BTreeMap::new();
    for (story, id) in &links {
        if let Some(part) = graft.leads_to(*story, id)? {
            parts.insert((*story, id.clone()), part);
        }
    }
    for (n, chart) in charts.iter().enumerate() {
        graft.in_time()?;
        let Some(part) = parts.get(&(chart.story, chart.id.clone())).cloned() else {
            continue;
        };
        if !filler.charge(1000, graft.bytes(&part).map_or(0, <[u8]>::len)) {
            return Ok(());
        }
        let depth = filler.scope.depth();
        for (name, value) in &chart.names {
            filler.scope.name(name, value.clone());
        }
        let done = copy(graft, chart.story, &part, drawn, filler).and_then(|(id, own)| {
            each_mut(&mut graft.stories[chart.story].root, &mut |e| {
                if let Some(key) = chart_key(e)
                    && e.attr(key) == Some(format!("{CHART}{n}").as_str())
                {
                    set_attr(e, key, id.clone());
                }
            });
            graft.stories[chart.story].touched = true;
            for part in own {
                crate::charting::fill(graft, &part, filler, shared)?;
            }
            Ok(())
        });
        filler.scope.leave(depth);
        done?;
    }
    // What nothing in the text shows any more goes with its values.
    let mut shown: BTreeSet<String> = BTreeSet::new();
    for (i, story) in graft.stories[..*graft.live].iter().enumerate() {
        let mut used = BTreeSet::new();
        let mut stack = vec![&story.root];
        while let Some(e) = stack.pop() {
            if let Some(id) = chart_key(e).and_then(|key| e.attr(key)) {
                used.insert(id.to_owned());
            }
            stack.extend(e.elements());
        }
        for id in used {
            shown.extend(parts.get(&(i, id)).cloned());
        }
    }
    let mut hidden: BTreeSet<String> = parts.into_values().filter(|p| !shown.contains(p)).collect();
    for part in hidden.clone() {
        hidden.extend(beside(graft, &part)?.into_iter().map(|(_, p)| p));
    }
    // A drawing on a chart, and the picture of a diagram.
    drawn.retain(|part| !hidden.contains(part));
    Ok(())
}

/// The parts that belong to a chart or a diagram and can hold text: the
/// drawing on a chart by its relationship, and the picture Word keeps of a
/// diagram, which the text leads to.
fn beside(graft: &mut Graft, part: &str) -> Result<Vec<(String, String)>, Trouble> {
    let mut out = Vec::new();
    for rel in graft.leads(part)? {
        if !rel.external
            && rel.kind.ends_with("/chartUserShapes")
            && let Some(to) = resolve(part, &rel.target)
        {
            out.push((rel.id, to));
        }
    }
    if let Some(id) = picture_of(graft, part) {
        for story in 0..*graft.live {
            let all = graft.targets(story)?;
            if all.values().any(|p| p == part)
                && let Some(to) = all.get(&id)
            {
                out.push((id.clone(), to.clone()));
            }
        }
    }
    Ok(out)
}

/// The relationship of the text that leads to the picture Word keeps of a
/// diagram.
fn picture_of(graft: &Graft, part: &str) -> Option<String> {
    let root = crate::xml::parse_bytes(graft.bytes(part)?, crate::edit::limits()).ok()?;
    if root.name != "dgm:dataModel" {
        return None;
    }
    let says = root.descendants("dsp:dataModelExt");
    says.first()?.attr("relId").map(str::to_owned)
}

/// Copies a chart or a diagram with what belongs to it. Gives its new
/// relationship, and the new parts that have placeholders.
fn copy(
    graft: &mut Graft,
    story: usize,
    part: &str,
    drawn: &[String],
    filler: &mut Filler,
) -> Result<(String, Vec<String>), Trouble> {
    let from = graft.stories[story].name.clone();
    let kind_of = |graft: &mut Graft, to: &str| -> Result<String, Trouble> {
        let all = graft.leads(&from)?;
        let same = |r: &&Rel| !r.external && resolve(&from, &r.target).as_deref() == Some(to);
        all.iter()
            .find(same)
            .map(|r| r.kind.clone())
            .ok_or_else(|| Trouble::new("a chart of the file cannot be found"))
    };
    let mut own = Vec::new();
    let mut swap = BTreeMap::new();
    let mut picture = None;
    let is_diagram = picture_of(graft, part);
    for rel in graft.leads(part)? {
        let Some(to) = resolve(part, &rel.target).filter(|_| !rel.external) else {
            continue;
        };
        let book = rel.kind.ends_with("/package");
        if book || drawn.contains(&to) {
            let size = graft.bytes(&to).map_or(0, <[u8]>::len);
            if !filler.charge(100, size) {
                return Err(Trouble::new("the charts in repeated parts are too large"));
            }
            let new = graft.copy_part(&to, &BTreeMap::new())?;
            if !book {
                own.push(new.clone());
            }
            swap.insert(rel.id, new);
        }
    }
    let new = graft.copy_part(part, &swap)?;
    if let Some(id) = is_diagram
        && let Some(to) = graft.leads_to(story, &id)?
    {
        let copied = graft.copy_part(&to, &BTreeMap::new())?;
        let kind = kind_of(graft, &to)?;
        picture = Some(graft.relate(&from, &kind, &target(&from, &copied), false)?);
        if drawn.contains(&to) {
            own.push(copied);
        }
    }
    if let Some(id) = picture
        && let Some(data) = graft.bytes(&new)
        && let Ok(mut root) = crate::xml::parse_bytes(data, crate::edit::limits())
    {
        each_mut(&mut root, &mut |e| {
            if e.name == "dsp:dataModelExt" {
                set_attr(e, "relId", id.clone());
            }
        });
        graft.store(&new, written(&root));
    }
    let kind = kind_of(graft, part)?;
    let id = graft.relate(&from, &kind, &target(&from, &new), false)?;
    own.push(new);
    Ok((id, own))
}
