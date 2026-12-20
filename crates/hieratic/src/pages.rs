//! Sections that new content brings into an existing file. The writer gives
//! them with marks; here they are fitted between the sections of the file:
//! what stands around goes on with its own page setup, headers and footers.

use std::collections::{BTreeMap, BTreeSet};

use crate::edit::{Trouble, empty};
use crate::places::{at, at_mut, set_attr, wrapper};
use crate::xml::{Element, Node};

/// On the mark that ends what stood before the new section: the setup of
/// the section around belongs there.
pub(crate) const AROUND: &str = "hieratic:around";
/// On the setup of a new section: what it says itself, by the names of the
/// elements, with spaces between them.
pub(crate) const OWN: &str = "hieratic:own";

/// Whether it is a footer, and the kind of pages.
type Kind = (bool, String);
/// The header or footer of each kind of page, by relationship.
type Margins = BTreeMap<Kind, String>;

/// What stands in the text, one after the other.
enum Stop {
    /// A paragraph or a table.
    Block,
    /// The end of a section: the way to its setup, and whether the
    /// paragraph it ends with shows something.
    End(Vec<usize>, bool),
}

fn shows(p: &Element) -> bool {
    let mut stack = vec![p];
    while let Some(e) = stack.pop() {
        match e.name.as_str() {
            "w:pPr" | "w:rPr" | "w:proofErr" => {}
            "w:r"
            | "w:bookmarkStart"
            | "w:bookmarkEnd"
            | "w:fldSimple"
            | "m:oMath"
            | "w:commentRangeStart"
            | "w:commentRangeEnd" => return true,
            _ => stack.extend(e.elements()),
        }
    }
    false
}

fn stops(e: &Element, way: &mut Vec<usize>, out: &mut Vec<Stop>) {
    for (i, node) in e.children.iter().enumerate() {
        let Node::Element(c) = node else { continue };
        way.push(i);
        match c.name.as_str() {
            "w:p" => {
                let pr = c.children.iter().position(|n| is(n, "w:pPr"));
                let sect = pr.and_then(|i| match &c.children[i] {
                    Node::Element(pr) => pr
                        .children
                        .iter()
                        .position(|n| is(n, "w:sectPr"))
                        .map(|j| (i, j)),
                    Node::Text(_) => None,
                });
                match sect {
                    Some((i, j)) => {
                        let mut to = way.clone();
                        to.extend([i, j]);
                        out.push(Stop::End(to, shows(c)));
                    }
                    None => out.push(Stop::Block),
                }
            }
            "w:tbl" => out.push(Stop::Block),
            "w:sectPr" => out.push(Stop::End(way.clone(), false)),
            "w:body" => stops(c, way, out),
            name if wrapper(name) => stops(c, way, out),
            _ => {}
        }
        way.pop();
    }
}

fn is(node: &Node, name: &str) -> bool {
    matches!(node, Node::Element(e) if e.name == name)
}

fn margins(sect: &Element) -> Margins {
    let mut out = Margins::new();
    for e in sect.elements() {
        let footer = match e.name.as_str() {
            "w:headerReference" => false,
            "w:footerReference" => true,
            _ => continue,
        };
        let pages = e.attr("w:type").unwrap_or("default");
        if let Some(id) = e.attr("r:id") {
            out.entry((footer, pages.to_owned()))
                .or_insert_with(|| id.to_owned());
        }
    }
    out
}

/// The elements of a page setup in the order Word wants them.
const ORDER: &[&str] = &[
    "w:headerReference",
    "w:footerReference",
    "w:footnotePr",
    "w:endnotePr",
    "w:type",
    "w:pgSz",
    "w:pgMar",
    "w:paperSrc",
    "w:pgBorders",
    "w:lnNumType",
    "w:pgNumType",
    "w:cols",
    "w:formProt",
    "w:vAlign",
    "w:noEndnote",
    "w:titlePg",
    "w:textDirection",
    "w:bidi",
    "w:rtlGutter",
    "w:docGrid",
    "w:printerSettings",
    "w:sectPrChange",
];

fn rank(node: &Node) -> usize {
    match node {
        Node::Element(e) => ORDER
            .iter()
            .position(|n| *n == e.name)
            .unwrap_or(ORDER.len()),
        Node::Text(_) => ORDER.len(),
    }
}

fn without(sect: &mut Element, names: &[&str]) {
    sect.children
        .retain(|n| !matches!(n, Node::Element(e) if names.contains(&e.name.as_str())));
}

/// Whether the text of a file has new sections in it.
pub(crate) fn any(document: &Element) -> bool {
    let mut stack = vec![document];
    while let Some(e) = stack.pop() {
        if e.name == "w:sectPr" && (e.attr(AROUND).is_some() || e.attr(OWN).is_some()) {
            return true;
        }
        stack.extend(e.elements());
    }
    false
}

/// What the sections of the file become.
struct Section {
    /// The way to the setup it ends with.
    way: Vec<usize>,
    /// The setup, without headers and footers.
    setup: Element,
    margins: Margins,
}

/// Fits the new sections between those of the file. `even` says whether the
/// file tells even pages from odd ones, and is switched on if a new section
/// needs it. `blank` gives an empty header (false) or footer (true).
pub(crate) fn settle(
    document: &mut Element,
    even: &mut bool,
    blank: &mut dyn FnMut(bool) -> Result<String, Trouble>,
) -> Result<(), Trouble> {
    let mut found = Vec::new();
    stops(document, &mut Vec::new(), &mut found);
    let of = |way: &[usize]| at(document, way).cloned().unwrap_or_default();
    // The setup of the section of the file around each stop, and what its
    // pages show, also from the sections before it.
    let mut around: Vec<(Element, Margins)> = Vec::new();
    let mut shown = Margins::new();
    for stop in &found {
        let Stop::End(way, _) = stop else { continue };
        let sect = of(way);
        if sect.attr(AROUND).is_none() && sect.attr(OWN).is_none() {
            shown.extend(margins(&sect));
            around.push((sect, shown.clone()));
        }
    }
    if around.is_empty() {
        // A file need not say how its pages look.
        let body = document
            .children
            .iter()
            .position(|n| is(n, "w:body"))
            .ok_or_else(|| Trouble::new("the text of the file cannot be found"))?;
        if let Some(Node::Element(body)) = document.children.get_mut(body) {
            body.children.push(empty("w:sectPr"));
        }
        return settle(document, even, blank);
    }

    let turn_on = !*even
        && found.iter().any(|s| {
            matches!(s, Stop::End(way, _) if at(document, way).is_some_and(|e|
                e.attr(OWN).is_some() && margins(e).keys().any(|(_, pages)| pages == "even")))
        });
    let even_now = *even || turn_on;

    let mut sections: Vec<Section> = Vec::new();
    // The paragraphs that go, by the way to them.
    let mut gone: Vec<Vec<usize>> = Vec::new();
    // Those that end no section any more, by the way to their properties.
    let mut freed: Vec<Vec<usize>> = Vec::new();
    let mut here = 0;
    // Whether something stands in the section already, and whether any
    // part of the section of the file was ended before.
    let (mut filled, mut begun) = (false, false);
    // Whether the last new section goes on without a new page.
    let mut flows = false;
    for stop in &found {
        let (way, shows) = match stop {
            Stop::Block => {
                filled = true;
                continue;
            }
            Stop::End(way, shows) => (way, *shows),
        };
        let sect = of(way);
        let Some((file, margins_around)) = around.get(here) else {
            break;
        };
        // What goes on after a new section is not the beginning of one.
        let goes_on = |flows: bool| {
            let mut setup = file.clone();
            without(&mut setup, &["w:type", "w:titlePg", "w:sectPrChange"]);
            for n in &mut setup.children {
                if let Node::Element(e) = n
                    && e.name == "w:pgNumType"
                {
                    e.attrs.retain(|(k, _)| k != "w:start");
                }
            }
            if flows {
                setup.children.push(kind("continuous"));
            }
            setup
        };
        if let Some(own) = sect.attr(OWN) {
            let own: BTreeSet<&str> = own.split(' ').collect();
            let mut setup = goes_on(false);
            let says = |n: &Node| matches!(n, Node::Element(e) if own.contains(e.name.as_str()));
            setup.children.retain(|n| !says(n));
            setup
                .children
                .extend(sect.children.iter().filter(|n| says(n)).cloned());
            let mut all = margins_around.clone();
            all.retain(|(_, pages), _| pages != "first");
            let new = margins(&sect);
            for footer in [false, true] {
                // A side that is not given shows what the usual one does.
                if let Some(usual) = new.get(&(footer, "default".into())) {
                    all.insert((footer, "even".into()), usual.clone());
                }
            }
            all.extend(new);
            flows = sect
                .child("w:type")
                .is_some_and(|t| t.attr("w:val") == Some("continuous"));
            sections.push(Section {
                way: way.clone(),
                setup,
                margins: all,
            });
            (filled, begun) = (false, true);
            continue;
        }
        let end = sect.attr(AROUND).is_none();
        if !end && !filled {
            // Nothing stands between the new section and the one before.
            gone.push(way[..way.len() - 2].to_vec());
            continue;
        }
        let setup = if begun {
            goes_on(flows)
        } else {
            let mut setup = file.clone();
            without(&mut setup, &["w:sectPrChange"]);
            setup
        };
        let in_text = way.len() >= 2 && {
            let parent = at(document, &way[..way.len() - 1]);
            parent.is_some_and(|p| p.name == "w:pPr")
        };
        if end && begun && !filled && !shows {
            // Nothing is left of the section of the file behind the new one.
            let last_new = sections.len() - 1;
            if in_text {
                // Its last paragraph, an empty one, goes; what it ended is
                // ended by the new section.
                gone.push(way[..way.len() - 2].to_vec());
            } else {
                // The new section is the last one of the text.
                let last = &mut sections[last_new];
                let old = std::mem::replace(&mut last.way, way.clone());
                freed.push(old[..old.len() - 1].to_vec());
            }
        } else {
            sections.push(Section {
                way: way.clone(),
                setup,
                margins: margins_around.clone(),
            });
        }
        filled = false;
        if end {
            here += 1;
            (begun, flows) = (false, false);
        } else {
            begun = true;
        }
    }

    // Every section says what differs from the one before it.
    let mut shown = Margins::new();
    for section in &mut sections {
        let mut wanted = std::mem::take(&mut section.margins);
        if turn_on {
            for footer in [false, true] {
                if let Some(usual) = wanted.get(&(footer, "default".to_owned())).cloned() {
                    wanted.entry((footer, "even".into())).or_insert(usual);
                }
            }
        }
        let title = section
            .setup
            .child("w:titlePg")
            .is_some_and(|t| !matches!(t.attr("w:val"), Some("0" | "false" | "off")));
        without(
            &mut section.setup,
            &["w:headerReference", "w:footerReference"],
        );
        section
            .setup
            .attrs
            .retain(|(k, _)| !k.starts_with("hieratic:"));
        let kinds: BTreeSet<Kind> = wanted.keys().chain(shown.keys()).cloned().collect();
        for key in kinds {
            let id = match wanted.get(&key) {
                Some(id) => id.clone(),
                // Pages of a kind that are not told apart need none.
                None if key.1 == "first" && !title || key.1 == "even" && !even_now => continue,
                None => blank(key.0)?,
            };
            if shown.get(&key) == Some(&id) {
                continue;
            }
            let mut e = Element {
                name: if key.0 {
                    "w:footerReference"
                } else {
                    "w:headerReference"
                }
                .into(),
                ..Element::default()
            };
            set_attr(&mut e, "w:type", key.1.clone());
            set_attr(&mut e, "r:id", id.clone());
            section.setup.children.push(Node::Element(e));
            shown.insert(key, id);
        }
        section.setup.children.sort_by_key(rank);
    }
    for way in freed {
        if let Some(pr) = at_mut(document, &way) {
            without(pr, &["w:sectPr"]);
        }
    }
    for section in sections {
        if let Some(sect) = at_mut(document, &section.way) {
            *sect = section.setup;
        }
    }
    // From the back, so that the ways to the others stay right.
    gone.sort();
    for way in gone.into_iter().rev() {
        let Some((last, parent)) = way.split_last() else {
            continue;
        };
        if let Some(parent) = at_mut(document, parent) {
            parent.children.remove(*last);
        }
    }
    *even = even_now;
    Ok(())
}

fn kind(name: &str) -> Node {
    let mut e = Element {
        name: "w:type".into(),
        ..Element::default()
    };
    set_attr(&mut e, "w:val", name.to_owned());
    Node::Element(e)
}
