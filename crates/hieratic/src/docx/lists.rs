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
    /// The look of the marker.
    pub look: crate::model::TextProps,
}

impl Level {
    /// Where the text of the level starts, in twips from the margin.
    pub fn text_at(&self) -> i32 {
        self.at + self.body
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
    /// Where a level begins to count, if not where its style says.
    pub starts: [Option<u32>; 9],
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

    fn place(&self, num_id: u32) -> Option<usize> {
        Some(
            num_id
                .checked_sub(self.base.map_or(0, |b| b.1))?
                .checked_sub(1)? as usize,
        )
    }

    /// The definition with this identifier.
    pub fn get_mut(&mut self, num_id: u32) -> Option<&mut Abstract> {
        let place = self.place(num_id)?;
        self.abstracts.get_mut(place)
    }

    /// The definition with this identifier.
    pub fn get(&self, num_id: u32) -> Option<&Abstract> {
        self.abstracts.get(self.place(num_id)?)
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
        let filled: Vec<Vec<Level>> = self.abstracts.iter().map(fill).collect();
        let mut unique: Vec<(&Vec<Level>, &Option<String>)> = Vec::new();
        let mut uses: Vec<usize> = Vec::new();
        let mut index: std::collections::BTreeMap<String, usize> =
            std::collections::BTreeMap::new();
        let mut shape_of: Vec<usize> = Vec::with_capacity(filled.len());
        for (levels, def) in filled.iter().zip(&self.abstracts) {
            let key = format!("{:?}{levels:?}", def.style);
            let i = *index.entry(key).or_insert_with(|| {
                unique.push((levels, &def.style));
                uses.push(0);
                unique.len() - 1
            });
            uses[i] += 1;
            shape_of.push(i);
        }
        for (i, (levels, style)) in unique.iter().enumerate() {
            let id = (i + first_shape).to_string();
            x.open("w:abstractNum", &[("w:abstractNumId", &id)]);
            x.val("w:multiLevelType", "multilevel");
            if let Some(style) = style {
                x.val("w:styleLink", style);
            }
            for (l, level) in levels.iter().enumerate() {
                let ilvl = l.to_string();
                x.open("w:lvl", &[("w:ilvl", &ilvl)]);
                match &level.marker {
                    Marker::Bullet(b) => {
                        x.val("w:start", 1).val("w:numFmt", "bullet");
                        x.val("w:lvlText", b);
                    }
                    Marker::Number(pattern, full, start) => {
                        x.val("w:start", start)
                            .val("w:numFmt", pattern.counter(l).fmt());
                        if let Some(style) = &level.style {
                            x.val("w:pStyle", style);
                        }
                        if level.space_after {
                            x.val("w:suff", "space");
                        }
                        x.val("w:lvlText", pattern.level_text(l, *full));
                    }
                }
                x.val("w:lvlJc", "left");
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
            x.close("w:abstractNum");
        }
        own(&|e| e.name == "w:num", &mut x);
        for (i, shape) in shape_of.iter().enumerate() {
            let num = (i + 1 + first_list).to_string();
            x.open("w:num", &[("w:numId", &num)]);
            x.val("w:abstractNumId", shape + first_shape);
            // Lists that share a definition would count on from each
            // other; each one starts its numbered levels afresh.
            if uses[*shape] > 1 {
                for (l, level) in unique[*shape].0.iter().enumerate() {
                    // Only levels the list really uses.
                    if self.abstracts[i].levels[l].is_none() {
                        continue;
                    }
                    if let Marker::Number(_, _, start) = &level.marker {
                        x.open("w:lvlOverride", &[("w:ilvl", &l.to_string())]);
                        x.val(
                            "w:startOverride",
                            self.abstracts[i].starts[l].unwrap_or(*start),
                        );
                        x.close("w:lvlOverride");
                    }
                }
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
            },
            (None, None) => Level {
                marker: Marker::Bullet(DEFAULT_BULLETS[0].into()),
                at: 360,
                body: 360,
                style: None,
                space_after: false,
                look: Default::default(),
            },
        };
        out.push(level);
    }
    out
}
