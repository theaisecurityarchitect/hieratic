//! A text that is written once for every record of a list: letters, each
//! with pages of its own, sheets of labels, and lists.

use std::collections::BTreeMap;

use crate::edit::{Filler, Trouble, end_with_paragraph, fill_story, holds_tags, weigh};
use crate::graft::{Graft, target};
use crate::places::{Story, child_mut, el, el_mut, set_attr};
use crate::template::each_mut;
use crate::xml::{Element, Node};

use super::Merge;

/// In front of the number of a header or footer that is written for one
/// record.
const MARGIN: char = '\u{1}';
/// How Word orders what the properties of a section hold, up to the start
/// of its page numbers.
const BEFORE_NUMBERS: [&str; 9] = [
    "w:headerReference",
    "w:footerReference",
    "w:footnotePr",
    "w:endnotePr",
    "w:type",
    "w:pgSz",
    "w:pgMar",
    "w:paperSrc",
    "w:pgBorders",
];

impl Merge {
    /// Reads what the settings of the file say about its mail merge.
    pub(crate) fn read(&mut self, settings: &Element) {
        let Some(merge) = settings.child("w:mailMerge") else {
            return;
        };
        let on = |e: &Element| !matches!(e.attr("w:val"), Some("0" | "false" | "off"));
        self.keeps_blank_lines = merge.child("w:doNotSuppressBlankLines").is_some_and(on);
        let kind = merge.child("w:mainDocumentType");
        self.runs_on = kind.and_then(|k| k.attr("w:val")) == Some("catalog");
    }
}

/// Where every copy of the text is a letter of its own, "page 1 of 2" counts
/// the pages of that letter.
pub(crate) fn pages_of_each(stories: &mut [Story], merge: &Merge) {
    let sections = stories
        .first()
        .map_or(0, |s| s.root.descendants("w:sectPr").len());
    if merge.runs_on || merge.count() < 2 || sections > 1 {
        return;
    }
    for story in stories {
        let mut any = false;
        each_mut(&mut story.root, &mut |e| {
            let code = match e.name.as_str() {
                "w:instrText" => e.text(),
                "w:fldSimple" => e.attr("w:instr").unwrap_or_default().to_owned(),
                _ => return,
            };
            if code.split_whitespace().next() != Some("NUMPAGES") {
                return;
            }
            let code = code.replacen("NUMPAGES", "SECTIONPAGES", 1);
            if e.name == "w:fldSimple" {
                set_attr(e, "w:instr", code);
            } else {
                e.children = vec![Node::Text(code)];
            }
            any = true;
        });
        story.touched |= any;
    }
}

/// The properties of the first section among these nodes.
fn first_section<'n>(
    nodes: &'n mut [Node],
    last: &'n mut Option<Element>,
) -> Option<&'n mut Element> {
    for e in nodes.iter_mut().filter_map(el_mut) {
        let own = e.name == "w:p"
            && e.child("w:pPr")
                .is_some_and(|p| p.child("w:sectPr").is_some());
        if own {
            return child_mut(child_mut(e, "w:pPr")?, "w:sectPr");
        }
    }
    last.as_mut()
}

/// Has a section begin on a new page, with page 1.
fn begin_anew(section: &mut Element) {
    let kind = section.child("w:type").and_then(|t| t.attr("w:val"));
    if matches!(kind, Some("continuous" | "nextColumn")) {
        section
            .children
            .retain(|n| el(n).is_none_or(|e| e.name != "w:type"));
    }
    if section.child("w:pgNumType").is_none() {
        let at = section
            .children
            .iter()
            .rposition(|n| {
                el(n).is_some_and(|e| {
                    BEFORE_NUMBERS.contains(&e.name.as_str()) || e.name == "w:lnNumType"
                })
            })
            .map_or(0, |i| i + 1);
        let numbers = Element {
            name: "w:pgNumType".into(),
            ..Element::default()
        };
        section.children.insert(at, Node::Element(numbers));
    }
    if let Some(numbers) = child_mut(section, "w:pgNumType")
        && numbers.attr("w:start").is_none()
    {
        set_attr(numbers, "w:start", "1".to_owned());
    }
}

/// Ends the last paragraph with a section. One that ends a section already
/// gets a paragraph behind it.
fn end_section(nodes: &mut Vec<Node>, section: Element) {
    end_with_paragraph(nodes);
    let fits = nodes.last().and_then(el).is_some_and(|p| {
        p.name == "w:p"
            && p.child("w:pPr")
                .is_none_or(|props| props.child("w:sectPr").is_none())
    });
    if !fits {
        nodes.push(crate::edit::empty("w:p"));
    }
    let Some(p) = nodes.last_mut().and_then(el_mut) else {
        return;
    };
    if p.child("w:pPr").is_none() {
        p.children.insert(0, crate::edit::empty("w:pPr"));
    }
    if let Some(props) = child_mut(p, "w:pPr") {
        // Only a tracked change of the paragraph stands behind it.
        let at = props
            .children
            .iter()
            .position(|n| el(n).is_some_and(|e| e.name == "w:pPrChange"))
            .unwrap_or(props.children.len());
        props.children.insert(at, Node::Element(section));
    }
}

impl Filler {
    /// Writes the text of a document once for every record.
    pub(crate) fn letters(&mut self, mut inner: Vec<Node>) -> Vec<Node> {
        let section = inner
            .iter()
            .rposition(|n| el(n).is_some_and(|e| e.name == "w:sectPr"))
            .map(|at| inner.remove(at));
        let section = match section {
            Some(Node::Element(e)) => Some(e),
            _ => None,
        };
        let runs_on = self.merge.runs_on;
        let count = self.merge.count();
        let (nodes, bytes) = weigh(&inner);
        let mut out: Vec<Node> = Vec::new();
        let mut open: Option<Element> = None;
        let mut at = 0;
        let mut written = 0;
        while at < count {
            if !self.charge(nodes + 20, bytes) {
                break;
            }
            self.begin_record(at);
            let before = self.copies.so_far();
            let mut copy = self.blocks(inner.clone());
            let (next, skip) = self.end_record();
            let from = at;
            at = next;
            if skip {
                self.copies.back_to(before);
                continue;
            }
            self.signs_of_round(&mut copy);
            if written > 0 {
                self.renumber(&mut copy);
            }
            written += 1;
            let mut own = section.clone();
            if !runs_on && count > 1 {
                if own.is_none() {
                    own = Some(Element {
                        name: "w:sectPr".into(),
                        ..Element::default()
                    });
                }
                if let Some(first) = first_section(&mut copy, &mut own) {
                    begin_anew(first);
                }
            }
            for node in &mut copy {
                if let Some(e) = el_mut(node) {
                    self.margins_of(e, from);
                }
            }
            if let Some(own) = &mut own {
                self.margins_of(own, from);
            }
            if runs_on {
                // The properties of the first copy serve them all.
                open = open.or(own);
            } else if let Some(last) = open.replace(own.unwrap_or_default()) {
                end_section(&mut out, last);
            }
            out.append(&mut copy);
        }
        self.scope.leave(0);
        end_with_paragraph(&mut out);
        out.extend(open.filter(|e| !e.name.is_empty()).map(Node::Element));
        out
    }

    /// Notes which headers and footers stand with a copy of the text.
    fn margins_of(&mut self, e: &mut Element, record: usize) {
        each_mut(e, &mut |e| {
            if matches!(e.name.as_str(), "w:headerReference" | "w:footerReference")
                && let Some(id) = e.attr("r:id").map(str::to_owned)
            {
                set_attr(e, "r:id", format!("{MARGIN}{}", self.merge.margins.len()));
                self.merge.margins.push((record, id));
            }
        });
    }
}

/// Writes the headers and footers that hold values once for every copy of
/// the text.
pub(crate) fn settle_margins(graft: &mut Graft, filler: &mut Filler) -> Result<(), Trouble> {
    let margins = std::mem::take(&mut filler.merge.margins);
    let main = graft.stories.first().map(|s| s.name.clone());
    let Some(main) = main else { return Ok(()) };
    // The stories as they were, and whether the first copy has taken its
    // own.
    let mut raw: BTreeMap<String, (usize, Option<Element>)> = BTreeMap::new();
    for (i, story) in graft.stories[..*graft.live].iter().enumerate() {
        if matches!(story.root.name.as_str(), "w:hdr" | "w:ftr") {
            let tags = story.braces && holds_tags(&story.root);
            raw.insert(story.name.clone(), (i, tags.then(|| story.root.clone())));
        }
    }
    let mut used: BTreeMap<String, ()> = BTreeMap::new();
    let mut made: BTreeMap<(usize, String), String> = BTreeMap::new();
    let mut ids: Vec<String> = Vec::with_capacity(margins.len());
    for (record, id) in margins {
        graft.in_time()?;
        if let Some(done) = made.get(&(record, id.clone())) {
            ids.push(done.clone());
            continue;
        }
        let part = graft.leads_to(0, &id)?;
        let found = part.and_then(|part| Some((raw.get(&part)?.clone(), part)));
        let Some(((at, Some(root)), part)) = found else {
            ids.push(id);
            continue;
        };
        let (nodes, bytes) = weigh(&root.children);
        if !filler.charge(nodes + 50, bytes) {
            return Ok(());
        }
        filler.begin_record(record);
        filler.place = if root.name == "w:hdr" {
            " (in a header)"
        } else {
            " (in a footer)"
        };
        let mut root = root;
        if used.insert(part.clone(), ()).is_none() {
            filler.copies.story = at;
            fill_story(filler, &mut root);
            graft.stories[at].root = root;
            graft.stories[at].touched = true;
            ids.push(id.clone());
            made.insert((record, id.clone()), id);
            continue;
        }
        filler.copies.story = usize::MAX;
        fill_story(filler, &mut root);
        let kind = if root.name == "w:hdr" {
            crate::docx::rel::HEADER
        } else {
            crate::docx::rel::FOOTER
        };
        let name = graft.copy_part(&part, &BTreeMap::new())?;
        let fresh = graft.relate(&main, kind, &target(&main, &name), false)?;
        let live = *graft.live;
        graft.stories.insert(
            live,
            Story {
                name,
                root,
                touched: true,
                braces: false,
            },
        );
        *graft.live += 1;
        ids.push(fresh.clone());
        made.insert((record, id), fresh);
    }
    // One that no section shows any more has no values of its own.
    filler.begin_record(0);
    for (part, (at, root)) in raw {
        if let Some(mut root) = root
            && !used.contains_key(&part)
        {
            fill_story(filler, &mut root);
            graft.stories[at].root = root;
            graft.stories[at].touched = true;
        }
    }
    filler.scope.leave(0);
    filler.place = "";
    each_mut(&mut graft.stories[0].root, &mut |e| {
        if let Some(n) = e.attr("r:id").and_then(|id| id.strip_prefix(MARGIN)) {
            let id = n.parse::<usize>().ok().and_then(|n| ids.get(n)).cloned();
            set_attr(e, "r:id", id.unwrap_or_default());
        }
    });
    Ok(())
}
