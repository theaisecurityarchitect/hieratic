//! Numbering definitions: what Word needs for bulleted and numbered lists
//! and for numbered headings.

use crate::numbering::Pattern;
use crate::xml::Xml;

/// How one level of a list is marked.
#[derive(Debug, Clone, PartialEq)]
pub enum Marker {
    /// A bullet.
    Bullet(String),
    /// A number: the pattern, whether higher levels are shown, the first number.
    Number(Pattern, bool, u32),
}

/// One level of a numbering definition.
#[derive(Debug, Clone, PartialEq)]
pub struct Level {
    /// The marker.
    pub marker: Marker,
    /// Where the marker starts, in twips from the margin.
    pub at: i32,
    /// The distance from the start of the marker to the text, in twips.
    pub body: i32,
    /// The identifier of a paragraph style tied to this level, for headings.
    pub style: Option<String>,
    /// Whether a space follows the marker in place of a tab, for headings.
    pub space_after: bool,
    /// Whether the marker ends where it would start, as numbers of lines do.
    pub to_the_left: bool,
    /// The look of the marker.
    pub look: crate::model::TextProps,
    /// The level as a template says it. It is written as it is; the rest
    /// only tells what has to be known about it.
    pub raw: Option<crate::xml::Element>,
}

impl Level {
    /// Where the text of the level starts, in twips from the margin.
    pub fn text_at(&self) -> i32 {
        self.at + self.body
    }

    /// Whether the two are the same but for the number they begin with.
    pub fn like(&self, other: &Self) -> bool {
        let mut same = self.clone();
        if let (Marker::Number(_, _, start), Marker::Number(_, _, n)) =
            (&mut same.marker, &other.marker)
        {
            *start = *n;
        }
        same == *other
    }
}

/// A numbering definition: up to nine levels. Levels not set yet take the
/// shape of the one above them when the file is written.
#[derive(Debug, Clone, Default)]
pub struct Abstract {
    /// The levels. `None` until a list uses the level.
    pub levels: [Option<Level>; 9],
    /// The identifier of the list style it belongs to.
    pub style: Option<String>,
    /// The definition of the template this is.
    pub template: Option<u32>,
    /// Where a level begins to count, if not where its style says.
    pub starts: [Option<u32>; 9],
    /// The definition it goes on with, if it is only a list that begins
    /// anew at some level, and that level. Its levels are those that are
    /// not as in the definition.
    pub of: Option<(u32, usize)>,
    /// How many lists it stands in without being a level of them, as in a
    /// table in an entry. Word counts by definition, so it must not share
    /// one with a list that goes on behind it.
    pub within: usize,
}

/// All numbering definitions of a document.
#[derive(Debug, Default)]
pub struct Numbering {
    abstracts: Vec<Abstract>,
    /// The highest numbers a template uses for its definitions and its
    /// lists; those of the document follow them.
    pub base: Option<(u32, u32)>,
}

/// The bullets of the levels of a list where the document says nothing.
pub const DEFAULT_BULLETS: [&str; 3] = ["\u{2022}", "\u{2013}", "\u{25E6}"];

impl Numbering {
    /// Adds a definition and gives the identifier lists use to refer to it.
    pub fn add(&mut self, def: Abstract) -> u32 {
        self.abstracts.push(def);
        self.abstracts.len() as u32 + self.base.map_or(0, |b| b.1)
    }

    /// Adds a list that goes on with `num_id`, but has a level of its own
    /// at this depth, or counts it from another number. The numbers of the
    /// levels above it are those of the list it goes on with.
    pub fn anew(&mut self, num_id: u32, depth: usize, level: &Level) -> u32 {
        let parent = self.at(num_id).map(|i| &self.abstracts[i]);
        let mut def = match parent {
            Some(p) if p.of.is_some() => p.clone(),
            _ => Abstract {
                of: Some((num_id, depth)),
                ..Abstract::default()
            },
        };
        if let Some((_, from)) = &mut def.of {
            *from = depth;
        }
        for deeper in &mut def.levels[depth..] {
            *deeper = None;
        }
        def.starts = [None; 9];
        if let Marker::Number(_, _, start) = level.marker {
            def.starts[depth] = Some(start);
        }
        let root = def.of.and_then(|(id, _)| self.at(id));
        let there = root.and_then(|i| self.abstracts[i].levels[depth].as_ref());
        if !there.is_some_and(|l| l.like(level)) {
            def.levels[depth] = Some(level.clone());
        }
        self.add(def)
    }

    /// A level of a list, if a list uses it.
    pub fn level(&self, num_id: u32, depth: usize) -> Option<&Level> {
        let def = &self.abstracts[self.at(num_id)?];
        def.levels[depth].as_ref().or_else(|| {
            let (id, _) = def.of?;
            self.abstracts[self.at(id)?].levels[depth].as_ref()
        })
    }

    /// Gives a list a level it does not have yet.
    pub fn set_level(&mut self, num_id: u32, depth: usize, level: Level) {
        let Some(i) = self.at(num_id) else { return };
        // A list that only begins anew shares the levels of the first one.
        // Word shows no marks at all where it brings a level of its own and
        // another begins anew.
        let root = self.abstracts[i].of.and_then(|(id, _)| self.at(id));
        match root.filter(|r| self.abstracts[*r].levels[depth].is_none()) {
            Some(root) => self.abstracts[root].levels[depth] = Some(level),
            None => self.abstracts[i].levels[depth] = Some(level),
        }
    }

    /// The list style a list belongs to.
    pub fn style(&self, num_id: u32) -> Option<&str> {
        let def = &self.abstracts[self.at(num_id)?];
        let root = match def.of {
            Some((id, _)) => &self.abstracts[self.at(id)?],
            None => def,
        };
        root.style.as_deref()
    }

    /// The first number of a level, if the list says one of its own.
    pub fn start(&self, num_id: u32, depth: usize) -> Option<u32> {
        self.abstracts[self.at(num_id)?].starts[depth]
    }

    fn at(&self, num_id: u32) -> Option<usize> {
        let place = num_id
            .checked_sub(self.base.map_or(0, |b| b.1))?
            .checked_sub(1)? as usize;
        (place < self.abstracts.len()).then_some(place)
    }

    /// Whether there is nothing to write.
    pub fn is_empty(&self) -> bool {
        self.abstracts.is_empty()
    }

    /// How many definitions there are.
    pub fn len(&self) -> usize {
        self.abstracts.len()
    }

    /// Writes `word/numbering.xml`.
    ///
    /// Lists of the same shape share one definition, so that a document
    /// with thousands of small lists stays small. Each numbered list still
    /// counts for itself: it says where its levels start.
    ///
    /// The definitions and lists of a template come first, each kind in
    /// its place: Word wants all definitions before all lists.
    pub fn write(
        &self,
        template: Option<&crate::xml::Element>,
        theme: &crate::model::Theme,
    ) -> String {
        let mut x = Xml::new();
        let own = |part: &dyn Fn(&crate::xml::Element) -> bool, x: &mut Xml| {
            for child in template.iter().flat_map(|t| t.elements()) {
                if part(child) {
                    let mut text = String::new();
                    child.write(&mut text);
                    x.raw(&text);
                }
            }
        };
        match template {
            Some(root) => {
                let attrs: Vec<(&str, &str)> = root
                    .attrs
                    .iter()
                    .map(|(k, v)| (k.as_str(), v.as_str()))
                    .collect();
                x.open("w:numbering", &attrs);
            }
            None => {
                x.open(
                    "w:numbering",
                    &[(
                        "xmlns:w",
                        "http://schemas.openxmlformats.org/wordprocessingml/2006/main",
                    )],
                );
            }
        }
        let late =
            |e: &crate::xml::Element| matches!(e.name.as_str(), "w:num" | "w:numIdMacAtCleanup");
        own(&|e| !late(e), &mut x);
        let (first_shape, first_list) = self
            .base
            .map_or((0, 0), |b| (b.0 as usize + 1, b.1 as usize));
        // Those that only begin anew have the shape of another.
        let defs: Vec<&Abstract> = self
            .abstracts
            .iter()
            .map(|d| {
                let root = d.of.and_then(|(id, _)| self.at(id));
                root.map_or(d, |i| &self.abstracts[i])
            })
            .collect();
        let filled: Vec<Vec<Level>> = defs.iter().map(|d| fill(d)).collect();
        type Shape<'s> = (&'s Vec<Level>, Option<&'s String>, Option<u32>);
        let mut unique: Vec<Shape> = Vec::new();
        let mut uses: Vec<usize> = Vec::new();
        let mut index: std::collections::BTreeMap<String, usize> =
            std::collections::BTreeMap::new();
        let mut shape_of: Vec<usize> = Vec::with_capacity(filled.len());
        for (levels, def) in filled.iter().zip(&defs) {
            let key = match def.template.filter(|_| def.within == 0) {
                Some(id) => format!("template {id}"),
                None => format!("{}{:?}{levels:?}", def.within, def.style),
            };
            let i = *index.entry(key).or_insert_with(|| {
                // A style belongs to one definition.
                let style = def.style.as_ref().filter(|_| def.within == 0);
                unique.push((levels, style, def.template.filter(|_| def.within == 0)));
                uses.push(0);
                unique.len() - 1
            });
            uses[i] += 1;
            shape_of.push(i);
        }
        for (i, (levels, style, template)) in unique.iter().enumerate() {
            // It is there already.
            if template.is_some() {
                continue;
            }
            let id = (i + first_shape).to_string();
            x.open("w:abstractNum", &[("w:abstractNumId", &id)]);
            x.val("w:multiLevelType", "multilevel");
            if let Some(style) = style {
                x.val("w:styleLink", style);
            }
            for (l, level) in levels.iter().enumerate() {
                write_level(&mut x, l, level, theme);
            }
            x.close("w:abstractNum");
        }
        own(&|e| e.name == "w:num", &mut x);
        for (i, shape) in shape_of.iter().enumerate() {
            let num = (i + 1 + first_list).to_string();
            x.open("w:num", &[("w:numId", &num)]);
            let template = unique[*shape].2;
            x.val(
                "w:abstractNumId",
                template.map_or(shape + first_shape, |id| id as usize),
            );
            // Lists that share a definition would count on from each
            // other; each one starts its numbered levels afresh.
            let def = &self.abstracts[i];
            let from = def.of.map_or(0, |(_, depth)| depth);
            // Word shows no marks of a level that only begins anew beside one
            // the list brings itself, so it brings both.
            let brings = def.of.is_some() && def.levels.iter().any(Option::is_some);
            for (l, shared) in unique[*shape].0.iter().enumerate() {
                let own = def.of.and(def.levels[l].as_ref());
                let level = own.unwrap_or(shared);
                // Only levels the list really uses.
                let used = own.is_some() || defs[i].levels[l].is_some();
                let start = match &level.marker {
                    Marker::Number(_, _, start)
                        if (uses[*shape] > 1 || template.is_some()) && used && l >= from =>
                    {
                        Some(def.starts[l].unwrap_or(*start))
                    }
                    _ => None,
                };
                if start.is_none() && own.is_none() {
                    continue;
                }
                x.open("w:lvlOverride", &[("w:ilvl", &l.to_string())]);
                if let Some(start) = start {
                    x.val("w:startOverride", start);
                }
                if let Some(level) = own.or(brings.then_some(shared)) {
                    write_level(&mut x, l, level, theme);
                }
                x.close("w:lvlOverride");
            }
            x.close("w:num");
        }
        own(&|e| e.name == "w:numIdMacAtCleanup", &mut x);
        x.close("w:numbering");
        x.finish()
    }
}

/// The nine levels of a definition. A level no list uses still needs a
/// shape: one step further in than the level above.
fn fill(def: &Abstract) -> Vec<Level> {
    let mut out: Vec<Level> = Vec::with_capacity(9);
    for level in &def.levels {
        let level = match (level, out.last()) {
            (Some(level), _) => level.clone(),
            (None, Some(prev)) => Level {
                marker: prev.marker.clone(),
                at: prev.at + prev.body,
                body: prev.body,
                style: None,
                space_after: prev.space_after,
                look: prev.look.clone(),
                to_the_left: false,
                raw: None,
            },
            (None, None) => Level {
                marker: Marker::Bullet(DEFAULT_BULLETS[0].into()),
                at: 360,
                body: 360,
                style: None,
                space_after: false,
                to_the_left: false,
                look: Default::default(),
                raw: None,
            },
        };
        out.push(level);
    }
    out
}

/// The names that a spelt out number format needs.
const CUSTOM: &[(&str, &str)] = &[
    (
        "xmlns:mc",
        "http://schemas.openxmlformats.org/markup-compatibility/2006",
    ),
    (
        "xmlns:w14",
        "http://schemas.microsoft.com/office/word/2010/wordml",
    ),
];

/// Writes one level of a definition.
fn write_level(x: &mut Xml, l: usize, level: &Level, theme: &crate::model::Theme) {
    let ilvl = l.to_string();
    if let Some(raw) = &level.raw {
        let mut raw = raw.clone();
        // A paragraph style leads to one definition, that of the template.
        raw.children
            .retain(|n| !matches!(n, crate::xml::Node::Element(e) if e.name == "w:pStyle"));
        let mut text = String::new();
        raw.write(&mut text);
        x.raw(&text);
        return;
    }
    x.open("w:lvl", &[("w:ilvl", &ilvl)]);
    match &level.marker {
        Marker::Bullet(b) => {
            x.val("w:start", 1).val("w:numFmt", "bullet");
            x.val("w:lvlText", b);
        }
        Marker::Number(pattern, full, start) => {
            x.val("w:start", start);
            let counter = pattern.counter(l);
            match counter.custom() {
                // Older programs count 1, 2, 3.
                Some(format) => {
                    x.open("mc:AlternateContent", CUSTOM)
                        .open("mc:Choice", &[("Requires", "w14")])
                        .empty(
                            "w:numFmt",
                            &[("w:val", counter.fmt()), ("w:format", format)],
                        )
                        .close("mc:Choice")
                        .open("mc:Fallback", &[])
                        .val("w:numFmt", "decimal")
                        .close("mc:Fallback")
                        .close("mc:AlternateContent");
                }
                None => {
                    x.val("w:numFmt", counter.fmt());
                }
            }
            if let Some(style) = &level.style {
                x.val("w:pStyle", style);
            }
            if level.space_after {
                x.val("w:suff", "space");
            }
            x.val("w:lvlText", pattern.level_text(l, *full));
        }
    }
    x.val("w:lvlJc", if level.to_the_left { "right" } else { "left" });
    x.open("w:pPr", &[]);
    let left = (level.at + level.body).to_string();
    let hanging = level.body.to_string();
    x.empty("w:ind", &[("w:left", &left), ("w:hanging", &hanging)]);
    x.close("w:pPr");
    let mut look = Xml::fragment();
    let extra = crate::docx::props::RunExtra::default();
    crate::docx::props::run_props(&mut look, &level.look, extra, theme);
    if !look.is_empty() {
        x.open("w:rPr", &[]).raw(&look.finish()).close("w:rPr");
    }
    x.close("w:lvl");
}

/// A level as a template says it.
fn raw_level(e: &crate::xml::Element, depth: usize) -> Level {
    let val = |name: &str| e.child(name).and_then(|c| c.attr("w:val"));
    let indent = e.child("w:pPr").and_then(|p| p.child("w:ind"));
    let twips = |keys: &[&str]| {
        keys.iter()
            .find_map(|k| indent?.attr(k)?.trim().parse::<i32>().ok())
            .map(|n| n.clamp(-31_680, 31_680))
    };
    let left = twips(&["w:left", "w:start"]).unwrap_or(720 * (depth as i32 + 1));
    let hanging = twips(&["w:hanging"]).unwrap_or(0);
    let pattern = Pattern::parse("1.").ok();
    let marker = match (val("w:numFmt"), pattern) {
        (Some("bullet" | "none"), _) | (_, None) => {
            Marker::Bullet(val("w:lvlText").unwrap_or_default().to_owned())
        }
        (_, Some(pattern)) => {
            let start = val("w:start").and_then(|v| v.trim().parse().ok());
            Marker::Number(pattern, false, start.unwrap_or(1))
        }
    };
    Level {
        marker,
        at: left - hanging,
        body: hanging,
        style: val("w:pStyle").map(str::to_owned),
        space_after: false,
        to_the_left: val("w:lvlJc") == Some("right"),
        look: Default::default(),
        raw: Some(e.clone()),
    }
}

/// The definition of a list style of a template.
pub fn of_template(list: &crate::template::ListStyle) -> Abstract {
    let mut def = Abstract {
        style: Some(list.style.clone()),
        template: Some(list.definition),
        ..Abstract::default()
    };
    for e in &list.levels {
        let depth = e
            .attr("w:ilvl")
            .and_then(|v| v.trim().parse::<usize>().ok());
        if let Some(depth) = depth.filter(|d| *d < 9)
            && def.levels[depth].is_none()
        {
            def.levels[depth] = Some(raw_level(e, depth));
        }
    }
    def
}
