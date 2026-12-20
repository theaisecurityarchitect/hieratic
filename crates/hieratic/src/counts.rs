//! The numbers that lists give to the paragraphs of a file, as Word would
//! show them. Tables of contents repeat those of the headings.

use std::collections::BTreeMap;

use crate::numbering::Counter;
use crate::places::val;
use crate::xml::{Element, Node};

/// The levels of a list.
const LEVELS: usize = 9;

/// One level of a list.
#[derive(Debug, Clone)]
struct Level {
    /// How it counts; `None` is a level without a number.
    counter: Option<Counter>,
    start: u32,
    text: String,
    /// All numbers in it are written 1, 2, 3.
    legal: bool,
    /// Whether it goes on counting after a higher level.
    goes_on: bool,
    style: Option<String>,
}

/// A list as paragraphs name it.
#[derive(Debug, Clone)]
struct List {
    /// The definition it counts with. Lists of one definition count on.
    definition: String,
    levels: [Option<Level>; LEVELS],
    /// Where it begins anew.
    starts: [Option<u32>; LEVELS],
}

/// The lists of a file and the styles that lead to them.
#[derive(Debug, Default)]
pub(crate) struct Lists {
    lists: BTreeMap<String, List>,
    styles: BTreeMap<String, Style>,
}

/// What a style says about lists.
#[derive(Debug)]
struct Style {
    list: Option<String>,
    level: Option<usize>,
    based: Option<String>,
}

fn small(e: &Element, name: &str) -> Option<usize> {
    let n: usize = val(e, name)?.trim().parse().ok()?;
    (n < LEVELS).then_some(n)
}

fn on(e: &Element, name: &str) -> bool {
    e.child(name)
        .is_some_and(|e| !matches!(e.attr("w:val"), Some("0" | "false" | "off")))
}

fn level(e: &Element) -> Level {
    // One that is spelt out has a plain one for older programs beside it.
    let spelt = e
        .child("mc:AlternateContent")
        .and_then(|a| a.child("mc:Choice"))
        .and_then(|c| c.child("w:numFmt"));
    let fmt = spelt.or_else(|| e.child("w:numFmt"));
    let counter = match fmt.and_then(|f| f.attr("w:val")) {
        Some(name) => Counter::of_word(name, fmt.and_then(|f| f.attr("w:format"))),
        None => Some(Counter::Decimal),
    };
    Level {
        counter,
        start: val(e, "w:start")
            .and_then(|v| v.trim().parse().ok())
            .unwrap_or(0),
        text: val(e, "w:lvlText").unwrap_or_default().to_owned(),
        legal: on(e, "w:isLgl"),
        goes_on: val(e, "w:lvlRestart").map(str::trim) == Some("0"),
        style: val(e, "w:pStyle").map(str::to_owned),
    }
}

impl Lists {
    pub fn of(numbering: Option<&Element>, styles: Option<&Element>) -> Self {
        let mut out = Self::default();
        for e in styles.into_iter().flat_map(Element::elements) {
            if let Some(id) = e.attr("w:styleId").filter(|_| e.name == "w:style") {
                let own = e.child("w:pPr").and_then(|p| p.child("w:numPr"));
                let list = own.and_then(|n| val(n, "w:numId"));
                let based = val(e, "w:basedOn").map(str::to_owned);
                let depth = own.and_then(|n| small(n, "w:ilvl"));
                out.styles.entry(id.to_owned()).or_insert(Style {
                    list: list.map(|l| l.trim().to_owned()),
                    level: depth,
                    based,
                });
            }
        }
        let all = |name: &'static str| {
            numbering
                .into_iter()
                .flat_map(Element::elements)
                .filter(move |e| e.name == name)
        };
        let mut definitions: BTreeMap<&str, &Element> = BTreeMap::new();
        let mut by_style: BTreeMap<&str, &Element> = BTreeMap::new();
        for d in all("w:abstractNum") {
            if let Some(id) = d.attr("w:abstractNumId") {
                definitions.entry(id.trim()).or_insert(d);
            }
            if let Some(style) = val(d, "w:styleLink") {
                by_style.entry(style).or_insert(d);
            }
        }
        for num in all("w:num") {
            let found = val(num, "w:abstractNumId").and_then(|id| definitions.get(id.trim()));
            let (Some(id), Some(mut found)) = (num.attr("w:numId"), found) else {
                continue;
            };
            // It may only name the style whose definition counts.
            if let Some(real) = val(found, "w:numStyleLink").and_then(|s| by_style.get(s)) {
                found = real;
            }
            let mut list = List {
                definition: found
                    .attr("w:abstractNumId")
                    .unwrap_or_default()
                    .trim()
                    .to_owned(),
                levels: Default::default(),
                starts: [None; LEVELS],
            };
            let at = |e: &Element| {
                let n: usize = e.attr("w:ilvl")?.trim().parse().ok()?;
                (n < LEVELS).then_some(n)
            };
            for l in found.elements().filter(|e| e.name == "w:lvl") {
                if let Some(i) = at(l) {
                    list.levels[i] = Some(level(l));
                }
            }
            for own in num.elements().filter(|e| e.name == "w:lvlOverride") {
                let Some(i) = at(own) else { continue };
                if let Some(l) = own.child("w:lvl") {
                    list.levels[i] = Some(level(l));
                }
                list.starts[i] = val(own, "w:startOverride").and_then(|v| v.trim().parse().ok());
            }
            out.lists.entry(id.trim().to_owned()).or_insert(list);
        }
        out
    }

    /// A paragraph in a style, as far as its number goes.
    pub fn in_style(style: &str) -> Element {
        let holding = |name: &str, children| Element {
            name: name.into(),
            children,
            ..Element::default()
        };
        let mut named = holding("w:pStyle", Vec::new());
        named.attrs.push(("w:val".into(), style.to_owned()));
        let props = holding("w:pPr", vec![Node::Element(named)]);
        holding("w:p", vec![Node::Element(props)])
    }

    /// Whether paragraphs in a style stand in a list.
    pub fn numbers(&self, style: &str) -> bool {
        self.place(&Self::in_style(style)).is_some()
    }

    /// The list and the level of a paragraph.
    fn place(&self, p: &Element) -> Option<(&str, &List, usize)> {
        let pr = p.child("w:pPr")?;
        let own = pr.child("w:numPr");
        let mut id = own.and_then(|n| val(n, "w:numId")).map(str::trim);
        let mut depth = own.and_then(|n| small(n, "w:ilvl"));
        let style = val(pr, "w:pStyle");
        if id.is_none() {
            let (mut at, mut steps) = (style?, 0);
            loop {
                let Style { list, level, based } = self.styles.get(at)?;
                depth = depth.or(*level);
                if let Some(list) = list {
                    id = Some(list);
                    break;
                }
                at = based.as_deref()?;
                steps += 1;
                if steps > 50 {
                    return None;
                }
            }
        }
        let (id, list) = self.lists.get_key_value(id?)?;
        let linked = || {
            let of = |l: &Option<Level>| l.as_ref().is_some_and(|l| l.style.as_deref() == style);
            style.and_then(|_| list.levels.iter().position(of))
        };
        let depth = depth.or_else(linked).unwrap_or(0);
        Some((id, list, depth))
    }
}

/// Counts through a text.
pub(crate) struct Counting<'l> {
    lists: &'l Lists,
    /// What each definition has counted to.
    counts: BTreeMap<&'l str, [Option<u32>; LEVELS]>,
    /// The lists with a beginning of their own that have begun.
    begun: BTreeMap<&'l str, [bool; LEVELS]>,
}

impl<'l> Counting<'l> {
    pub fn new(lists: &'l Lists) -> Self {
        Self {
            lists,
            counts: BTreeMap::new(),
            begun: BTreeMap::new(),
        }
    }

    /// Counts the next paragraph and gives the number it shows.
    pub fn next(&mut self, p: &Element) -> Option<String> {
        self.whole_and_bare(p).map(|(whole, _)| whole)
    }

    /// Counts the next paragraph. Gives the number it shows, and the same
    /// without the text before the first and behind the last number in it,
    /// as Word takes it over into captions.
    pub fn whole_and_bare(&mut self, p: &Element) -> Option<(String, String)> {
        let (id, list, depth) = self.lists.place(p)?;
        let own = list.levels[depth].as_ref()?;
        let counts = self.counts.entry(&list.definition).or_default();
        let begun = self.begun.entry(id).or_default();
        let first = |i: usize| {
            let start = list.levels[i].as_ref().map_or(1, |l| l.start);
            list.starts[i].unwrap_or(start)
        };
        for (i, count) in counts.iter_mut().enumerate().take(depth) {
            count.get_or_insert_with(|| first(i));
        }
        let anew = list.starts[depth].is_some() && !begun[depth];
        begun[depth] = true;
        counts[depth] = Some(match counts[depth] {
            Some(n) if !anew => n.saturating_add(1),
            _ => first(depth),
        });
        for (i, count) in counts.iter_mut().enumerate().skip(depth + 1) {
            if !list.levels[i].as_ref().is_some_and(|l| l.goes_on) {
                *count = None;
            }
        }
        own.counter?;
        let mut out = String::new();
        let (mut first, mut last) = (None, 0);
        let mut chars = own.text.chars();
        while let Some(c) = chars.next() {
            if c != '%' {
                out.push(c);
                continue;
            }
            let i = chars.next().and_then(|c| c.to_digit(10))?.checked_sub(1)? as usize;
            let of = list.levels.get(i)?.as_ref()?;
            let counter = if own.legal {
                Counter::Decimal
            } else {
                of.counter?
            };
            first.get_or_insert(out.len());
            out.push_str(&counter.format((*counts.get(i)?)?));
            last = out.len();
        }
        let bare = out[first.unwrap_or(0)..last].to_owned();
        let out = out.trim().to_owned();
        (!out.is_empty()).then_some((out, bare))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(inner: &str) -> Element {
        let limits = crate::xml::XmlLimits {
            max_depth: 50,
            max_nodes: 1000,
            max_attrs: 20,
        };
        crate::xml::parse(&format!("<w:x xmlns:w=\"w\">{inner}</w:x>"), limits)
            .expect("the XML is right")
    }

    #[test]
    fn numbers_are_those_of_word() {
        let numbering = read(
            r#"<w:abstractNum w:abstractNumId="0">
            <w:lvl w:ilvl="0"><w:start w:val="1"/><w:numFmt w:val="upperRoman"/><w:pStyle w:val="H1"/><w:lvlText w:val="%1."/></w:lvl>
            <w:lvl w:ilvl="1"><w:start w:val="1"/><w:numFmt w:val="decimal"/><w:pStyle w:val="H2"/><w:lvlText w:val="%1.%2"/></w:lvl>
            <w:lvl w:ilvl="2"><w:start w:val="1"/><w:numFmt w:val="lowerLetter"/><w:isLgl/><w:lvlText w:val="%1.%2.%3"/></w:lvl>
            </w:abstractNum>
            <w:num w:numId="1"><w:abstractNumId w:val="0"/></w:num>
            <w:num w:numId="2"><w:abstractNumId w:val="0"/><w:lvlOverride w:ilvl="0"><w:startOverride w:val="7"/></w:lvlOverride></w:num>"#,
        );
        let styles = read(
            r#"<w:style w:styleId="H1"><w:pPr><w:numPr><w:numId w:val="1"/></w:numPr></w:pPr></w:style>
            <w:style w:styleId="H2"><w:basedOn w:val="H1"/></w:style>"#,
        );
        let lists = Lists::of(Some(&numbering), Some(&styles));
        let mut counting = Counting::new(&lists);
        let mut of = |props: &str| {
            let p = read(&format!("<w:p><w:pPr>{props}</w:pPr></w:p>"));
            counting.next(p.child("w:p").expect("a paragraph"))
        };
        let one = r#"<w:pStyle w:val="H1"/>"#;
        let two = r#"<w:pStyle w:val="H2"/>"#;
        let direct = |level: usize, list: usize| {
            format!(r#"<w:numPr><w:ilvl w:val="{level}"/><w:numId w:val="{list}"/></w:numPr>"#)
        };
        assert_eq!(of(one).as_deref(), Some("I."));
        assert_eq!(of(two).as_deref(), Some("I.1"));
        assert_eq!(of(two).as_deref(), Some("I.2"));
        assert_eq!(of(&direct(2, 1)).as_deref(), Some("1.2.1"));
        assert_eq!(of(one).as_deref(), Some("II."));
        assert_eq!(of(two).as_deref(), Some("II.1"));
        // Another list of the same definition with a beginning of its own.
        assert_eq!(of(&direct(0, 2)).as_deref(), Some("VII."));
        assert_eq!(of(&direct(0, 2)).as_deref(), Some("VIII."));
        // A paragraph can step out of the list of its style.
        assert_eq!(of(&format!("{one}{}", direct(0, 0))), None);
        assert_eq!(of(one).as_deref(), Some("IX."));
        assert_eq!(of(""), None);
    }
}
