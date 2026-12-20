//! Values a file stores apart from its text, and the controls that show
//! them. Word puts the stored value into such a control whenever it opens
//! the file, so a change of the text has to reach the stored value too.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};

use crate::edit::{Trouble, limits, text_of};
use crate::places::{Story, child_mut, choices, control_kind, el_mut, set_control};
use crate::template::{rels_of, resolve};
use crate::xml::{self, Element, Node};

/// The stores every file has: its properties.
const CORE: &str = "{6C3C8BC8-F283-45AE-878A-BAB7291924A1}";
const EXTENDED: &str = "{6668398D-A668-4E3E-A5EB-62B293D839F1}";

/// One store: a part with XML of its own.
struct Part {
    name: String,
    root: Element,
    changed: bool,
}

/// Where a value stands: the store, the way to the element in it, and
/// perhaps an attribute.
type Place = (usize, Vec<usize>, Option<String>);

/// What tells two bindings apart: the place, or, if it is not found, the
/// words that name it.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Key {
    Place(Place),
    Words(String),
}

/// The text a control shows, or nothing while it shows its prompt.
type Shown = Option<String>;

type Named = BTreeMap<(usize, Vec<usize>, String), Vec<usize>>;

/// The stored values of a file, and what its controls showed before it was
/// changed.
pub(crate) struct Bound {
    parts: Vec<Part>,
    /// The stores by their name.
    ids: BTreeMap<String, Option<usize>>,
    before: BTreeMap<Key, BTreeSet<Shown>>,
    /// Which children of an element have a name, by the store, the way to
    /// the element, and the name with what its short name stands for.
    named: RefCell<Named>,
}

fn binding(sdt: &Element) -> Option<&Element> {
    let pr = sdt.child("w:sdtPr").filter(|_| sdt.name == "w:sdt")?;
    // Parts that repeat show no value of their own.
    if pr.child("w15:repeatingSection").is_some() {
        return None;
    }
    pr.child("w:dataBinding").or(pr.child("w15:dataBinding"))
}

/// Runs `f` with every bound control of the stories.
fn each<'a>(stories: &'a [Story], f: &mut impl FnMut(&'a Element, &'a Element)) {
    for story in stories {
        let mut stack = vec![&story.root];
        while let Some(e) = stack.pop() {
            if let Some(b) = binding(e) {
                f(e, b);
            }
            stack.extend(e.elements());
        }
    }
}

/// The text a control shows, without what a tracked change has deleted.
/// Its prompt is none.
fn shown(sdt: &Element) -> Shown {
    fn read(e: &Element, out: &mut String, paragraphs: &mut usize) {
        for c in e.elements() {
            match c.name.as_str() {
                "w:t" => out.push_str(&text_of(c)),
                "w:br" | "w:cr" => out.push('\n'),
                "w:tab" | "w:ptab" => out.push('\t'),
                "w:noBreakHyphen" => out.push('-'),
                "w:del" | "w:moveFrom" | "w:pPr" | "w:rPr" | "w:sdtPr" => {}
                "w:p" => {
                    if *paragraphs > 0 {
                        out.push('\n');
                    }
                    *paragraphs += 1;
                    read(c, out, paragraphs);
                }
                _ => read(c, out, paragraphs),
            }
        }
    }
    let mut out = String::new();
    if let Some(content) = sdt.child("w:sdtContent") {
        read(content, &mut out, &mut 0);
    }
    let waits = sdt
        .child("w:sdtPr")
        .is_some_and(|pr| pr.child("w:showingPlcHdr").is_some());
    (!waits).then_some(out)
}

/// What is to be stored for a control that shows `text`, if that can be
/// said. `old` is what is stored now.
fn stored(sdt: &Element, text: &str, old: &str) -> Option<String> {
    let pr = sdt.child("w:sdtPr")?;
    match control_kind(pr) {
        "text" => Some(text.to_owned()),
        kind @ ("choice" | "choice or text") => choices(pr)
            .into_iter()
            .find(|(name, _)| name == text)
            .map(|(_, value)| value)
            .or_else(|| (kind != "choice").then(|| text.to_owned())),
        "checkbox" => {
            let on = pr
                .child("w14:checkbox")
                .and_then(|c| c.child("w14:checked"))
                .and_then(|c| c.attr("w14:val"))
                .is_some_and(|v| matches!(v, "1" | "true" | "on"));
            let number = matches!(old.trim(), "0" | "1");
            Some(
                match (number, on) {
                    (true, true) => "1",
                    (true, false) => "0",
                    (false, true) => "true",
                    (false, false) => "false",
                }
                .to_owned(),
            )
        }
        // A date is stored as a date, unless the control says otherwise.
        "date" => pr
            .child("w:date")
            .and_then(|d| d.child("w:storeMappedDataAs"))
            .and_then(|s| s.attr("w:val"))
            .is_some_and(|v| v == "text")
            .then(|| text.to_owned()),
        _ => None,
    }
}

/// The elements on a path, each with its number among those of its name, and
/// the attribute at its end.
type Steps<'p> = (Vec<(&'p str, usize)>, Option<&'p str>);

/// The steps of a path such as `/a:form[1]/a:name[1]/@kind`: names and
/// which of those with this name. Anything else a path may say is not
/// understood.
fn steps(path: &str) -> Option<Steps<'_>> {
    let mut out = Vec::new();
    let mut attribute = None;
    for step in path.trim().strip_prefix('/')?.split('/') {
        if attribute.is_some() || out.len() > 64 {
            return None;
        }
        let (name, number) = match step.strip_suffix(']') {
            Some(step) => {
                let (name, number) = step.split_once('[')?;
                (name, number.trim().parse().ok().filter(|n| *n > 0)?)
            }
            None => (step, 1),
        };
        let name = name.trim();
        let (bare, is_attribute) = match name.strip_prefix('@') {
            Some(bare) => (bare, true),
            None => (name, false),
        };
        if bare.is_empty()
            || !bare
                .chars()
                .all(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | '.' | ':'))
        {
            return None;
        }
        if is_attribute {
            attribute = Some(bare);
        } else {
            out.push((name, number));
        }
    }
    (!out.is_empty()).then_some((out, attribute))
}

/// The short names in `xmlns:a='…' xmlns:b="…"`.
fn prefixes(text: &str) -> BTreeMap<&str, &str> {
    let mut out = BTreeMap::new();
    let mut rest = text.trim_start();
    while let Some((name, tail)) = rest.split_once('=') {
        let tail = tail.trim_start();
        let Some(quote) = tail.chars().next().filter(|c| matches!(c, '"' | '\'')) else {
            break;
        };
        let Some((value, tail)) = tail[1..].split_once(quote) else {
            break;
        };
        let name = name.trim();
        out.insert(
            name.strip_prefix("xmlns:")
                .unwrap_or(if name == "xmlns" { "" } else { name }),
            value,
        );
        rest = tail.trim_start();
    }
    out
}

/// The namespace an element is in, seen from inside the elements around it.
fn space_of<'e>(e: &'e Element, around: &[&'e Element], prefix: &str) -> Option<&'e str> {
    let key = if prefix.is_empty() {
        "xmlns".to_owned()
    } else {
        format!("xmlns:{prefix}")
    };
    std::iter::once(e)
        .chain(around.iter().rev().copied())
        .find_map(|e| e.attr(&key))
}

impl Bound {
    /// Reads the stores of a file, if a control of it shows one.
    pub(crate) fn read(stories: &[Story], files: &BTreeMap<String, Vec<u8>>) -> Option<Self> {
        let mut wanted: BTreeSet<String> = BTreeSet::new();
        each(stories, &mut |_, b| {
            wanted.insert(id_of(b));
        });
        if wanted.is_empty() {
            return None;
        }
        let mut out = Self {
            parts: Vec::new(),
            ids: BTreeMap::new(),
            before: BTreeMap::new(),
            named: RefCell::default(),
        };
        let read = |name: &str| {
            let root = xml::parse_bytes(files.get(name)?, limits()).ok()?;
            Some(Part {
                name: name.to_owned(),
                root,
                changed: false,
            })
        };
        let mut found: Vec<(String, String)> = vec![
            (CORE.to_owned(), "docProps/core.xml".to_owned()),
            (EXTENDED.to_owned(), "docProps/app.xml".to_owned()),
        ];
        for rels in files.keys() {
            let Some((folder, file)) = rels.rsplit_once("_rels/") else {
                continue;
            };
            let Some(item) = file.strip_suffix(".rels").map(|f| format!("{folder}{f}")) else {
                continue;
            };
            if !item.to_ascii_lowercase().starts_with("customxml/") {
                continue;
            }
            for rel in rels_of(files, &item).unwrap_or_default() {
                if !rel.external
                    && rel.kind.ends_with("/customXmlProps")
                    && let Some(props) = resolve(&item, &rel.target)
                    && let Some(props) = files.get(&props)
                    && let Ok(props) = xml::parse_bytes(props, limits())
                    && let Some((_, id)) = props
                        .attrs
                        .iter()
                        .find(|(k, _)| k.rsplit(':').next() == Some("itemID"))
                {
                    found.push((id.trim().to_ascii_uppercase(), item.clone()));
                }
            }
        }
        for (id, name) in found {
            if !wanted.contains(&id) {
                continue;
            }
            let part = read(&name).map(|part| {
                out.parts.push(part);
                out.parts.len() - 1
            });
            // Two stores of one name: which one Word takes is open.
            out.ids
                .entry(id)
                .and_modify(|known| *known = None)
                .or_insert(part);
        }
        let mut before: BTreeMap<Key, BTreeSet<Shown>> = BTreeMap::new();
        each(stories, &mut |sdt, b| {
            before.entry(out.key(b)).or_default().insert(shown(sdt));
        });
        out.before = before;
        Some(out)
    }

    fn key(&self, binding: &Element) -> Key {
        self.find(binding).map_or_else(
            || {
                Key::Words(format!(
                    "{} {}",
                    id_of(binding),
                    binding.attr("w:xpath").unwrap_or_default()
                ))
            },
            Key::Place,
        )
    }

    /// Takes note of new controls, and of what came into the stores with
    /// them: nothing about them has changed yet.
    pub(crate) fn join(
        known: Option<Self>,
        pieces: &[Vec<Node>],
        files: &BTreeMap<String, Vec<u8>>,
        changed: &BTreeMap<String, Vec<u8>>,
    ) -> Option<Self> {
        let new: Vec<Story> = pieces
            .iter()
            .map(|piece| Story {
                name: String::new(),
                root: Element {
                    name: "w:body".into(),
                    children: piece.clone(),
                    ..Element::default()
                },
                touched: false,
                braces: false,
            })
            .collect();
        let mut any = false;
        each(&new, &mut |_, _| any = true);
        if !any {
            return known;
        }
        let mut all = files.clone();
        all.extend(changed.iter().map(|(k, v)| (k.clone(), v.clone())));
        // What stood in a store still stands in its place: new values come
        // behind it.
        let mut fresh = Self::read(&new, &all)?;
        let Some(mut known) = known else {
            return Some(fresh);
        };
        for (id, at) in std::mem::take(&mut fresh.ids) {
            let part = at.map(|at| Part {
                name: fresh.parts[at].name.clone(),
                root: std::mem::take(&mut fresh.parts[at].root),
                changed: false,
            });
            match (known.ids.get(&id).copied(), part) {
                (Some(Some(old)), Some(part)) => known.parts[old] = part,
                (None, Some(part)) => {
                    known.parts.push(part);
                    known.ids.insert(id, Some(known.parts.len() - 1));
                }
                _ => {}
            }
        }
        known.named.borrow_mut().clear();
        let mut before = std::mem::take(&mut known.before);
        each(&new, &mut |sdt, b| {
            before.entry(known.key(b)).or_default().insert(shown(sdt));
        });
        known.before = before;
        Some(known)
    }

    /// Where the value of a binding stands.
    fn find(&self, binding: &Element) -> Option<Place> {
        let part = (*self.ids.get(&id_of(binding))?)?;
        let (steps, attribute) = steps(binding.attr("w:xpath")?)?;
        let spaces = prefixes(binding.attr("w:prefixMappings").unwrap_or_default());
        // Whether a name in the store is the one in the path. Word for Mac
        // sometimes leaves out what a short name stands for.
        let same = |step: &str, e: &Element, around: &[&Element]| {
            let (prefix, local) = step.split_once(':').unwrap_or(("", step));
            let (own, name) = e.name.split_once(':').unwrap_or(("", &e.name));
            local == name
                && match (prefix, spaces.get(prefix)) {
                    ("", None) => space_of(e, around, own).is_none_or(str::is_empty),
                    (_, Some(space)) => space_of(e, around, own) == Some(*space),
                    (_, None) => true,
                }
        };
        let mut e = &self.parts[part].root;
        let mut around: Vec<&Element> = Vec::new();
        let mut way = Vec::new();
        let mut steps = steps.into_iter();
        let (first, number) = steps.next()?;
        if number != 1 || !same(first, e, &around) {
            return None;
        }
        for (step, number) in steps {
            around.push(e);
            let prefix = step.split_once(':').map_or("", |(p, _)| p);
            let name = format!("{step} {:?}", spaces.get(prefix));
            let i = *self
                .named
                .borrow_mut()
                .entry((part, way.clone(), name))
                .or_insert_with(|| {
                    let children = e.children.iter().enumerate();
                    children
                        .filter(|(_, n)| match n {
                            Node::Element(c) => same(step, c, &around),
                            Node::Text(_) => false,
                        })
                        .map(|(i, _)| i)
                        .collect()
                })
                .get(number - 1)?;
            let Some(Node::Element(next)) = e.children.get(i) else {
                return None;
            };
            way.push(i);
            e = next;
        }
        match attribute {
            Some(name) => e
                .attr(name)
                .is_some()
                .then(|| (part, way, Some(name.to_owned()))),
            // What holds more than a text is not a value.
            None => e.elements().next().is_none().then_some((part, way, None)),
        }
    }

    fn value(&self, (part, way, attribute): &Place) -> String {
        let mut e = &self.parts[*part].root;
        for &i in way {
            if let Some(Node::Element(next)) = e.children.get(i) {
                e = next;
            }
        }
        match attribute {
            Some(name) => e.attr(name).unwrap_or_default().to_owned(),
            None => text_of(e),
        }
    }

    fn set(&mut self, (part, way, attribute): &Place, value: String) {
        let part = &mut self.parts[*part];
        let mut e = &mut part.root;
        for &i in way {
            let Some(next) = e.children.get_mut(i).and_then(el_mut) else {
                return;
            };
            e = next;
        }
        part.changed = true;
        match attribute {
            Some(name) => crate::places::set_attr(e, name, value),
            None if value.is_empty() => e.children.clear(),
            None => e.children = vec![Node::Text(value)],
        }
    }

    /// Stores what the changed controls show now, and shows it at the other
    /// places with the same value. A control whose text cannot be stored,
    /// or that shows another text than one beside it with the same value,
    /// goes on without the store, so that its text stays. `charge` counts
    /// the text that is put into the other places.
    pub(crate) fn keep(
        mut self,
        stories: &mut [Story],
        changed_parts: &mut BTreeMap<String, Vec<u8>>,
        charge: &mut dyn FnMut(usize) -> Result<(), Trouble>,
    ) -> Result<(), Trouble> {
        // What the changed controls of each value show, and what that is
        // in the store.
        let mut news: BTreeMap<Key, BTreeSet<(Shown, Option<String>)>> = BTreeMap::new();
        let mut all = true;
        each(stories, &mut |sdt, b| {
            let text = shown(sdt);
            let key = self.key(b);
            if self.before.get(&key).is_some_and(|old| old.contains(&text)) {
                return;
            }
            all = false;
            let value = match &key {
                // An empty control belongs to an empty value.
                Key::Place(place) => text.as_ref().map_or(Some(String::new()), |text| {
                    stored(sdt, text, &self.value(place))
                }),
                Key::Words(_) => None,
            };
            news.entry(key).or_default().insert((text, value));
        });
        if all {
            return Ok(());
        }
        let mut fits: BTreeMap<Key, Shown> = BTreeMap::new();
        for (key, texts) in &news {
            let values: BTreeSet<&Option<String>> = texts.iter().map(|(_, v)| v).collect();
            if let (Key::Place(place), [Some(value)]) =
                (key, values.into_iter().collect::<Vec<_>>().as_slice())
            {
                self.set(place, value.clone());
                if let Some((text, _)) = texts.first() {
                    fits.insert(key.clone(), text.clone());
                }
            } else if let Key::Place(place) = key
                && self.value(place).contains("{{")
            {
                // A placeholder that was filled in is no value.
                self.set(place, String::new());
            }
        }
        let mut full = Ok(());
        for story in stories.iter_mut() {
            let mut touched = false;
            crate::template::each_mut(&mut story.root, &mut |sdt| {
                let Some(b) = binding(sdt) else { return };
                let key = self.key(b);
                let Some(texts) = news.get(&key) else { return };
                let now = shown(sdt);
                let is_new = texts.iter().any(|(t, _)| *t == now);
                match fits.get(&key) {
                    Some(_) if is_new => {}
                    Some(text) => {
                        let text = text.as_deref().unwrap_or_default();
                        if full.is_ok() {
                            full = charge(text.len());
                        }
                        if full.is_err() {
                            return;
                        }
                        // Another kind of control may not take the text;
                        // Word brings it in line when it opens the file.
                        touched |= set_control(sdt, "", Some(text), None).is_ok();
                    }
                    None if is_new => {
                        if let Some(pr) = child_mut(sdt, "w:sdtPr") {
                            pr.children.retain(|n| {
                                !matches!(n, Node::Element(c) if matches!(
                                    c.name.as_str(),
                                    "w:dataBinding" | "w15:dataBinding"
                                ))
                            });
                        }
                        touched = true;
                    }
                    None => {}
                }
            });
            story.touched |= touched;
        }
        full?;
        for part in self.parts.into_iter().filter(|p| p.changed) {
            let mut text = String::from(xml::DECLARATION);
            part.root.write(&mut text);
            changed_parts.insert(part.name, text.into_bytes());
        }
        Ok(())
    }
}

fn id_of(binding: &Element) -> String {
    binding
        .attr("w:storeItemID")
        .unwrap_or_default()
        .trim()
        .to_ascii_uppercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_and_short_names_are_read() {
        assert_eq!(
            steps("/a:form[1]/b[2]/@c"),
            Some((vec![("a:form", 1), ("b", 2)], Some("c")))
        );
        for odd in [
            "",
            "/",
            "a/b",
            "//a",
            "/a[0]",
            "/a[last()]",
            "/a/@b/c",
            "/*[1]",
            "/a[1",
        ] {
            assert_eq!(steps(odd), None, "{odd}");
        }
        let found = prefixes("xmlns:a='urn:x' xmlns:b = \"urn:y\" xmlns='z'");
        assert_eq!(found.get("a"), Some(&"urn:x"));
        assert_eq!(found.get("b"), Some(&"urn:y"));
        assert_eq!(found.get(""), Some(&"z"));
        assert!(prefixes("xmlns:a=é").is_empty());
    }
}
