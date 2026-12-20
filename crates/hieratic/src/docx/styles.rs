//! Builds `word/styles.xml`: the built-in styles with Hieratic's defaults,
//! changed by what the document says, and the document's own styles.

use crate::docx::props::{border, shading};
use std::collections::BTreeMap;

use crate::docx::props::{ParExtra, RunExtra, par_props, run_props};
use crate::model::{
    BUILTIN_STYLES, Document, FontName, Leader, ParProps, Style, StyleKind, TabAlign, TabStop,
    TextProps,
};
use crate::values::{Color, HAlign, Length, LineSpacing, Size};
use crate::xml::Xml;

/// The identifier of the numbering that numbers headings.
pub const HEADING_NUM_ID: u32 = 1;

/// The distance between lines if nothing is said.
/// The distance between lines if nothing is said.
const DEFAULT_LINES: LineSpacing = LineSpacing::Multiple(1.15);

/// One style, ready to be written.
#[derive(Clone)]
struct Def {
    id: String,
    name: String,
    kind: StyleKind,
    based_on: Option<String>,
    next: Option<String>,
    link: Option<&'static str>,
    text: TextProps,
    par: ParProps,
    major_font: bool,
    no_proof: bool,
    outline: Option<u8>,
    priority: u8,
    quick: bool,
    default: bool,
    numbered_level: Option<u8>,
    unnumbered: bool,
    /// What a table style says about tables.
    table: Option<crate::model::TableLook>,
    /// The list a list style stands for.
    list: Option<u32>,
}

/// The distance above and below the content of a cell in the usual style of
/// tables, in twips.
const USUAL_ROOM: i32 = 40;

fn size(pt: f64) -> Option<Size> {
    Some(Size(Length::pt(pt)))
}

fn tab(at: i32, align: TabAlign, leader: Leader) -> TabStop {
    TabStop {
        at: Size(Length::pt(f64::from(at) / 20.0)),
        align,
        leader,
    }
}

/// The styles of a document and how their names map to identifiers.
pub struct Styles {
    defs: Vec<Def>,
    ids: BTreeMap<String, String>,
    unlisted: [bool; 9],
    /// The kinds of the styles of a template, by identifier.
    template_kinds: BTreeMap<String, StyleKind>,
}

impl Styles {
    /// Works out the styles of `doc`.
    pub fn new(doc: &Document) -> Self {
        let text_width = doc.page.text_width();
        let mut defs: Vec<Def> = Vec::new();
        let mut ids = BTreeMap::new();
        let mut pages_right = false;
        crate::docx::body::walk(&doc.content.0, &mut |b| {
            pages_right |= matches!(b, crate::model::Block::Index(i) if i.pages == crate::index::IndexPages::Right);
        });
        let numbered = doc
            .styles
            .get("heading")
            .is_some_and(|s| s.numbering.is_some());
        for (key, id, name, kind) in BUILTIN_STYLES {
            let mut def = builtin(key, id, name, *kind, text_width);
            if *key == "normal" {
                def.text = def.text.merged(&doc.props);
                def.par = def.par.merged(&doc.par);
            }
            // Word takes the indent of the second line for a tab stop, and a
            // short term would have its page number there.
            if pages_right && key.starts_with("index") {
                def.par.hanging_indent = None;
            }
            let groups: &[&str] = match *key {
                "normal" => &["paragraph", "normal"],
                k if k.starts_with("heading") => &["heading", k],
                k if k.starts_with("toc") && k != "toc_heading" => &["toc", k],
                k => &[k],
            };
            for group in groups {
                // The group and the style itself may be the same word.
                let source = if *group == *key { key } else { group };
                if let Some(style) = doc.styles.get(*source) {
                    def.text = def.text.merged(&style.props);
                    def.par = def.par.merged(&style.par);
                    if style.table.is_some() {
                        def.table.clone_from(&style.table);
                    }
                    if source == key {
                        if let Some(next) = &style.next {
                            def.next = Some(next.clone());
                        }
                        if let Some(base) = &style.extends {
                            def.based_on = Some(base.clone());
                        }
                    }
                }
            }
            if numbered
                && let Some(level) = key
                    .strip_prefix("heading")
                    .and_then(|n| n.parse::<u8>().ok())
            {
                def.numbered_level = Some(level - 1);
            }
            // The heading of a table of contents looks like a heading but
            // is not counted as one.
            if numbered && *key == "toc_heading" {
                def.unnumbered = true;
            }
            ids.insert((*key).to_owned(), (*id).to_owned());
            defs.push(def);
        }
        // The document's own styles. Identifiers are plain ASCII.
        let template = doc.template();
        let mut n = 0;
        for (key, style) in &doc.styles {
            if crate::model::is_builtin_style(key) {
                continue;
            }
            if style.only_counts() {
                ids.insert(key.clone(), "Normal".to_owned());
                continue;
            }
            let ascii: String = key
                .chars()
                .filter(char::is_ascii_alphanumeric)
                .take(24)
                .collect();
            // A template may use the identifier already.
            let id = loop {
                n += 1;
                let id = format!("H{n}{ascii}");
                if !template.is_some_and(|t| t.style_ids.contains(&id)) {
                    break id;
                }
            };
            ids.insert(key.clone(), id.clone());
            defs.push(custom(key, id, style));
        }
        // The styles of a template are named as Word shows them.
        let mut template_kinds = BTreeMap::new();
        if let Some(t) = template {
            for (name, (id, kind)) in &t.style_names {
                ids.entry(name.clone()).or_insert_with(|| id.clone());
                template_kinds.insert(id.clone(), *kind);
            }
        }
        // Names used in "extends" and "next" become identifiers.
        let resolve = |name: &Option<String>| -> Option<String> {
            let name = name.as_deref()?;
            let name = if name == "paragraph" { "normal" } else { name };
            ids.get(name).cloned().or_else(|| Some(name.to_owned()))
        };
        for def in &mut defs {
            def.based_on = resolve(&def.based_on);
            def.next = resolve(&def.next);
        }
        set_stripes(&mut defs, template.and_then(|t| t.styles.as_ref()));
        spread_tables(&mut defs, |id| {
            template.is_some_and(|t| t.style_ids.contains(id))
        });
        Self {
            defs,
            ids,
            unlisted: [false; 9],
            template_kinds,
        }
    }

    /// The identifier of the style with this name in JSON.
    pub fn id(&self, name: &str) -> &str {
        self.ids.get(name).map_or("Normal", String::as_str)
    }

    /// Says which list the list style with this name stands for.
    pub fn set_list(&mut self, name: &str, list: u32) {
        let id = self.id(name).to_owned();
        if let Some(def) = self.defs.iter_mut().find(|d| d.id == id) {
            def.list = Some(list);
        }
    }

    /// What kind of style the name stands for.
    pub fn kind(&self, name: &str) -> StyleKind {
        let id = self.id(name);
        if let Some(kind) = self.template_kinds.get(id) {
            return *kind;
        }
        self.defs
            .iter()
            .find(|d| d.id == id)
            .map_or(StyleKind::Paragraph, |d| d.kind)
    }

    /// The size, the distance between lines and the font a paragraph style
    /// gives its text, as far as it or a style it builds on says so.
    pub fn letters(
        &self,
        id: &str,
        template: Option<&crate::xml::Element>,
    ) -> (Option<f64>, Option<LineSpacing>, Option<String>) {
        let (mut size, mut lines, mut font) = (None, None, None);
        let mut from = |e: &crate::xml::Element| {
            let number = |e: Option<&crate::xml::Element>, key: &str| {
                e.and_then(|e| e.attr(key))
                    .and_then(|v| v.parse::<f64>().ok())
                    .filter(|v| (1.0..=31680.0).contains(v))
            };
            let text = e.child("w:rPr");
            size = size.or(number(text.and_then(|t| t.child("w:sz")), "w:val").map(|v| v / 2.0));
            font = font.take().or_else(|| {
                text.and_then(|t| t.child("w:rFonts"))
                    .and_then(|f| f.attr("w:ascii"))
                    .map(str::to_owned)
            });
            let spacing = e.child("w:pPr").and_then(|p| p.child("w:spacing"));
            lines = lines.or_else(|| {
                let v = number(spacing, "w:line")?;
                Some(match spacing.and_then(|s| s.attr("w:lineRule")) {
                    Some("exact") => LineSpacing::Exact(Length::pt(v / 20.0)),
                    Some("atLeast") => LineSpacing::AtLeast(Length::pt(v / 20.0)),
                    _ => LineSpacing::Multiple(v / 240.0),
                })
            });
        };
        let mut next = Some(id.to_owned());
        // A style may build on itself by way of others.
        for _ in 0..16 {
            let Some(id) = next.take() else { break };
            let own = template.and_then(|t| {
                t.elements()
                    .find(|e| e.name == "w:style" && e.attr("w:styleId") == Some(&id))
            });
            if let Some(e) = own {
                from(e);
                next = e
                    .child("w:basedOn")
                    .and_then(|b| b.attr("w:val"))
                    .map(str::to_owned);
            }
        }
        if let Some(defaults) = template.and_then(|t| t.child("w:docDefaults")) {
            for (outer, inner) in [("w:rPrDefault", "w:rPr"), ("w:pPrDefault", "w:pPr")] {
                if let Some(props) = defaults.child(outer).and_then(|d| d.child(inner)) {
                    let mut e = crate::xml::Element::default();
                    e.children.push(crate::xml::Node::Element(props.clone()));
                    from(&e);
                }
            }
        }
        let mut next = template.is_none().then(|| id.to_owned());
        for _ in 0..16 {
            let Some(def) = next
                .take()
                .and_then(|id| self.defs.iter().find(|d| d.id == id))
            else {
                break;
            };
            size = size.or(def.text.size.map(|s| s.0.0));
            lines = lines.or(def.par.line_spacing);
            font = font.or_else(|| def.text.font.as_ref().map(|f| f.0.clone()));
            next.clone_from(&def.based_on);
        }
        if template.is_none() {
            lines = lines.or(Some(DEFAULT_LINES));
        }
        (size, lines, font)
    }

    /// Looks a style up, then those it builds on, until one of them says
    /// what is wanted: in the template, or among the styles of the document.
    fn along<T>(
        &self,
        id: &str,
        template: Option<&crate::xml::Element>,
        in_file: impl Fn(&crate::xml::Element) -> Option<T>,
        own: impl Fn(&Def) -> Option<T>,
    ) -> Option<T> {
        let mut at = id.to_owned();
        // A style may build on itself by way of others.
        for _ in 0..16 {
            let (found, next) = if let Some(styles) = template {
                let e = styles
                    .elements()
                    .find(|e| e.name == "w:style" && e.attr("w:styleId") == Some(&at))?;
                let base = e.child("w:basedOn").and_then(|b| b.attr("w:val"));
                (in_file(e), base.map(str::to_owned))
            } else {
                let def = self.defs.iter().find(|d| d.id == at)?;
                (own(def), def.based_on.clone())
            };
            if found.is_some() {
                return found;
            }
            at = next?;
        }
        None
    }

    /// The space a paragraph style keeps above, in points.
    pub fn space_above(&self, id: &str, template: Option<&crate::xml::Element>) -> f64 {
        let in_file = |e: &crate::xml::Element| {
            let space = e.child("w:pPr")?.child("w:spacing")?.attr("w:before")?;
            space.parse::<f64>().ok().map(|v| v / 20.0)
        };
        self.along(id, template, in_file, |d| d.par.above.map(|s| s.0.0))
            .unwrap_or(0.0)
    }

    /// The distance a table style keeps between the content of a cell and
    /// its upper and lower edge, in twips.
    pub fn cell_room(&self, id: &str, template: Option<&crate::xml::Element>) -> (i32, i32) {
        let in_file = |e: &crate::xml::Element| {
            let room = e.child("w:tblPr")?.child("w:tblCellMar")?;
            let side = |name: &str| {
                let v = room.child(name).and_then(|s| s.attr("w:w"));
                v.and_then(|v| v.parse::<i32>().ok())
                    .map_or(0, |v| v.clamp(0, 31_680))
            };
            Some((side("w:top"), side("w:bottom")))
        };
        let own = |d: &Def| match d.table.as_ref().and_then(|t| t.inset) {
            Some(inset) => Some((inset.top.0.twips(), inset.bottom.0.twips())),
            None => (d.id == "TableGrid").then_some((USUAL_ROOM, USUAL_ROOM)),
        };
        self.along(id, template, in_file, own).unwrap_or((0, 0))
    }

    /// The identifier of the style of a heading that is left out of the
    /// table of contents. The style is added to the document.
    pub fn unlisted_heading(&mut self, level: u8) -> String {
        let level = level.clamp(1, 9);
        self.unlisted[usize::from(level - 1)] = true;
        format!("Heading{level}Unlisted")
    }

    /// The text properties of a built-in or own style, for places that
    /// need to know them, such as the bold header row of a table.
    pub fn write(&self, doc: &Document) -> String {
        let theme = &doc.theme;
        let mut x = Xml::new();
        // With a template its styles come first, as they are; only what
        // the template lacks is added.
        let template = doc.template().and_then(|t| Some((t, t.styles.as_ref()?)));
        let has = |id: &str| template.is_some_and(|(t, _)| t.style_ids.contains(id));
        // A kind of style has one default: where the template names one
        // under another name, the style added here is not it.
        let default_of = |kind: &str| {
            if template.is_some_and(|(t, _)| t.default_kinds.contains(kind)) {
                None
            } else {
                Some(("w:default", "1"))
            }
        };
        if let Some((_, root)) = template {
            let attrs: Vec<(&str, &str)> = root
                .attrs
                .iter()
                .map(|(k, v)| (k.as_str(), v.as_str()))
                .collect();
            x.open("w:styles", &attrs);
            if let Some(lang) = &doc.props.lang
                && root.child("w:docDefaults").is_none()
            {
                let mut defaults = crate::xml::Element {
                    name: "w:docDefaults".into(),
                    ..Default::default()
                };
                set_lang(&mut defaults, &lang.0);
                let mut text = String::new();
                defaults.write(&mut text);
                x.raw(&text);
            }
            for child in root.elements() {
                let mut text = String::new();
                match (&doc.props.lang, child.name.as_str()) {
                    (Some(lang), "w:docDefaults") => {
                        let mut defaults = child.clone();
                        set_lang(&mut defaults, &lang.0);
                        defaults.write(&mut text);
                    }
                    _ => child.write(&mut text),
                }
                x.raw(&text);
            }
        } else {
            x.open(
                "w:styles",
                &[(
                    "xmlns:w",
                    "http://schemas.openxmlformats.org/wordprocessingml/2006/main",
                )],
            );
            self.defaults(&mut x, doc);
        }
        for def in &self.defs {
            if has(&def.id) {
                continue;
            }
            if def.default && template.is_none() {
                // This stands in the defaults of the document.
                let mut def = def.clone();
                def.text.size = None;
                def.text.color = None;
                def.text.font = None;
                def.par.above = None;
                def.par.below = None;
                def.par.line_spacing = None;
                write_def(&mut x, &def, doc, true);
            } else {
                write_def(&mut x, def, doc, default_of("paragraph").is_some());
            }
        }
        for (i, used) in self.unlisted.iter().enumerate() {
            let level = i + 1;
            let id = format!("Heading{level}Unlisted");
            if *used && !has(&id) {
                let name = format!("Heading {level} Unlisted");
                x.open(
                    "w:style",
                    &[
                        ("w:type", "paragraph"),
                        ("w:customStyle", "1"),
                        ("w:styleId", &id),
                    ],
                );
                x.val("w:name", &name);
                x.val("w:basedOn", format!("Heading{level}"));
                x.val("w:next", "Normal");
                x.val("w:uiPriority", 9);
                x.open("w:pPr", &[]);
                x.open("w:numPr", &[]).val("w:numId", 0).close("w:numPr");
                x.val("w:outlineLvl", 9);
                x.close("w:pPr").close("w:style");
            }
        }
        // Word writes the numbers of lines in this style.
        let look = std::iter::once(&doc.page)
            .chain(doc.sections().into_iter().map(|s| &s.page))
            .find_map(|p| p.line_numbers.as_ref()?.0.as_ref()?.style.as_deref());
        if let Some(look) = look
            && !has("LineNumber")
        {
            let attrs = [("w:type", "character"), ("w:styleId", "LineNumber")];
            x.open("w:style", &attrs);
            x.val("w:name", "line number")
                .val("w:basedOn", "DefaultParagraphFont")
                .val("w:uiPriority", 99);
            x.empty("w:semiHidden", &[]).empty("w:unhideWhenUsed", &[]);
            crate::docx::props::rpr(&mut x, look, RunExtra::default(), theme);
            x.close("w:style");
        }
        // Styles Word expects in every document.
        if !has("DefaultParagraphFont") {
            let mut attrs = vec![("w:type", "character")];
            attrs.extend(default_of("character"));
            attrs.push(("w:styleId", "DefaultParagraphFont"));
            x.open("w:style", &attrs);
            x.val("w:name", "Default Paragraph Font")
                .val("w:uiPriority", 1);
            x.empty("w:semiHidden", &[])
                .empty("w:unhideWhenUsed", &[])
                .close("w:style");
        }
        if !has("TableNormal") {
            let mut attrs = vec![("w:type", "table")];
            attrs.extend(default_of("table"));
            attrs.push(("w:styleId", "TableNormal"));
            x.open("w:style", &attrs);
            x.val("w:name", "Normal Table").val("w:uiPriority", 99);
            x.empty("w:semiHidden", &[]).empty("w:unhideWhenUsed", &[]);
            x.open("w:tblPr", &[]);
            x.empty("w:tblInd", &[("w:w", "0"), ("w:type", "dxa")]);
            x.open("w:tblCellMar", &[]);
            x.empty("w:top", &[("w:w", "0"), ("w:type", "dxa")]);
            x.empty("w:left", &[("w:w", "108"), ("w:type", "dxa")]);
            x.empty("w:bottom", &[("w:w", "0"), ("w:type", "dxa")]);
            x.empty("w:right", &[("w:w", "108"), ("w:type", "dxa")]);
            x.close("w:tblCellMar").close("w:tblPr").close("w:style");
        }
        if !has("NoList") {
            let mut attrs = vec![("w:type", "numbering")];
            attrs.extend(default_of("numbering"));
            attrs.push(("w:styleId", "NoList"));
            x.open("w:style", &attrs);
            x.val("w:name", "No List").val("w:uiPriority", 99);
            x.empty("w:semiHidden", &[])
                .empty("w:unhideWhenUsed", &[])
                .close("w:style");
        }
        let _ = theme;
        x.close("w:styles");
        x.finish()
    }

    /// Defaults for everything that no style changes.
    fn defaults(&self, x: &mut Xml, doc: &Document) {
        x.open("w:docDefaults", &[])
            .open("w:rPrDefault", &[])
            .open("w:rPr", &[]);
        // Like its spacing, the size, the colour and the font of "normal"
        // would win over those of a table style.
        let text = self.defs.iter().find(|d| d.default).map(|d| &d.text);
        let props = TextProps {
            size: text.and_then(|t| t.size).or(size(11.0)),
            color: text.and_then(|t| t.color),
            font: text.and_then(|t| t.font.clone()),
            ..TextProps::default()
        };
        let extra = RunExtra {
            minor_font: true,
            ..RunExtra::default()
        };
        run_props(x, &props, extra, &doc.theme);
        let lang = doc.props.lang.as_ref().map_or("en-US", |l| l.0.as_str());
        x.empty(
            "w:lang",
            &[("w:val", lang), ("w:eastAsia", lang), ("w:bidi", "ar-SA")],
        );
        x.close("w:rPr").close("w:rPrDefault");
        x.open("w:pPrDefault", &[]).open("w:pPr", &[]);
        // The spacing of "normal" is written here and not into the style: what
        // the style says wins over a table style, and the cells of every
        // table would be spaced like the text.
        let normal = self.defs.iter().find(|d| d.default).map(|d| &d.par);
        let spacing = ParProps {
            above: normal.and_then(|p| p.above),
            below: normal.and_then(|p| p.below).or(Some(Size(Length(8.0)))),
            line_spacing: normal.and_then(|p| p.line_spacing).or(Some(DEFAULT_LINES)),
            ..ParProps::default()
        };
        par_props(x, &spacing, None, &ParExtra::default(), &doc.theme);
        x.close("w:pPr")
            .close("w:pPrDefault")
            .close("w:docDefaults");
    }
}

/// Sets the language in the defaults of a template. What the template
/// says about the languages of East Asian and of right-to-left text stays.
fn set_lang(defaults: &mut crate::xml::Element, lang: &str) {
    use crate::xml::{Element, Node};
    /// The child with this name; where there is none, a new one, first
    /// or last among the children.
    fn child<'e>(e: &'e mut Element, name: &str, first: bool) -> &'e mut Element {
        let at = e
            .children
            .iter()
            .position(|n| matches!(n, Node::Element(c) if c.name == name));
        let at = at.unwrap_or_else(|| {
            let new = Node::Element(Element {
                name: name.into(),
                ..Element::default()
            });
            if first {
                e.children.insert(0, new);
                0
            } else {
                e.children.push(new);
                e.children.len() - 1
            }
        });
        match &mut e.children[at] {
            Node::Element(c) => c,
            _ => unreachable!("the place of an element"),
        }
    }
    // The defaults of text stand before those of paragraphs.
    let props = child(child(defaults, "w:rPrDefault", true), "w:rPr", true);
    let found = child(props, "w:lang", false);
    found.attrs.retain(|(k, _)| k != "w:val");
    found.attrs.insert(0, ("w:val".into(), lang.to_owned()));
}

fn write_def(x: &mut Xml, def: &Def, doc: &Document, may_be_default: bool) {
    let theme = &doc.theme;
    let kind = match def.kind {
        StyleKind::Paragraph => "paragraph",
        StyleKind::Character => "character",
        StyleKind::Table => "table",
        StyleKind::List => "numbering",
    };
    let builtin = BUILTIN_STYLES.iter().any(|(_, id, ..)| *id == def.id);
    let mut attrs = vec![("w:type", kind)];
    if def.default && may_be_default {
        attrs.push(("w:default", "1"));
    }
    if !builtin {
        attrs.push(("w:customStyle", "1"));
    }
    attrs.push(("w:styleId", &def.id));
    x.open("w:style", &attrs);
    x.val("w:name", &def.name);
    match (&def.based_on, def.kind) {
        (Some(base), _) => {
            x.val("w:basedOn", base);
        }
        (None, StyleKind::Paragraph) if !def.default => {
            x.val("w:basedOn", "Normal");
        }
        (None, StyleKind::Table) => {
            x.val("w:basedOn", "TableNormal");
        }
        _ => {}
    }
    if let Some(next) = &def.next {
        x.val("w:next", next);
    }
    if let Some(link) = def.link {
        x.val("w:link", link);
    }
    x.val("w:uiPriority", def.priority);
    if def.quick {
        x.empty("w:qFormat", &[]);
    }
    match def.kind {
        StyleKind::Paragraph => {
            let mut inner = Xml::fragment();
            let extra = ParExtra {
                num: def
                    .numbered_level
                    .map(|l| (HEADING_NUM_ID, l))
                    .or(def.unnumbered.then_some((0, 0))),
                outline: def.outline,
                ..ParExtra::default()
            };
            par_props(&mut inner, &def.par, def.text.dir, &extra, theme);
            if !inner.is_empty() {
                x.open("w:pPr", &[]).raw(&inner.finish()).close("w:pPr");
            }
        }
        StyleKind::List => {
            if let Some(id) = def.list {
                x.open("w:pPr", &[]).open("w:numPr", &[]);
                x.val("w:numId", id);
                x.close("w:numPr").close("w:pPr");
            }
        }
        StyleKind::Table | StyleKind::Character => {}
    }
    let mut inner = Xml::fragment();
    let extra = RunExtra {
        major_font: def.major_font,
        no_proof: def.no_proof,
        ..RunExtra::default()
    };
    run_props(&mut inner, &def.text, extra, theme);
    if def.kind == StyleKind::Table {
        let par = if def.id == "TableGrid" {
            close_par().merged(&def.par)
        } else {
            def.par.clone()
        };
        let mut inner = Xml::fragment();
        par_props(&mut inner, &par, None, &ParExtra::default(), theme);
        if !inner.is_empty() {
            x.open("w:pPr", &[]).raw(&inner.finish()).close("w:pPr");
        }
    }
    if !inner.is_empty() {
        x.open("w:rPr", &[]).raw(&inner.finish()).close("w:rPr");
    }
    if def.kind == StyleKind::Table {
        table_look(x, def, theme);
    }
    x.close("w:style");
}

fn custom(key: &str, id: String, style: &Style) -> Def {
    let kind = style.kind.unwrap_or_default();
    Def {
        id,
        name: key.to_owned(),
        kind,
        based_on: style.extends.clone().or_else(|| match kind {
            StyleKind::Table => Some("table".to_owned()),
            _ => None,
        }),
        next: style.next.clone(),
        link: None,
        text: style.props.clone(),
        par: style.par.clone(),
        major_font: false,
        no_proof: false,
        outline: None,
        priority: 1,
        quick: crate::tally::Role::of(key).is_none(),
        default: false,
        numbered_level: None,
        unnumbered: false,
        table: style.table.clone(),
        list: None,
    }
}

/// Says how many rows make a stripe where a table style has stripes and
/// neither it nor a style it builds on says so: without it Word draws
/// none, though one is the default.
fn set_stripes(defs: &mut [Def], template: Option<&crate::xml::Element>) {
    let mut bases: BTreeMap<String, (Option<String>, bool)> = BTreeMap::new();
    for e in template.iter().flat_map(|t| t.elements()) {
        if e.name == "w:style"
            && let Some(id) = e.attr("w:styleId")
        {
            let says = e
                .child("w:tblPr")
                .is_some_and(|p| p.child("w:tblStyleRowBandSize").is_some());
            let base = e.child("w:basedOn").and_then(|b| b.attr("w:val"));
            bases.insert(id.to_owned(), (base.map(str::to_owned), says));
        }
    }
    let has = |def: &Def| {
        def.table
            .as_ref()
            .is_some_and(|t| t.odd.is_some() || t.even.is_some() || t.stripe.is_some())
    };
    for def in defs.iter().filter(|d| d.kind == StyleKind::Table) {
        bases
            .entry(def.id.clone())
            .or_insert_with(|| (def.based_on.clone(), has(def)));
    }
    for def in defs.iter_mut().filter(|d| d.kind == StyleKind::Table) {
        if !has(def) {
            continue;
        }
        let mut at = def.based_on.as_ref();
        let mut said = false;
        for _ in 0..=bases.len() {
            let Some((base, says)) = at.and_then(|id| bases.get(id)) else {
                break;
            };
            said |= *says;
            at = base.as_ref();
            if said {
                break;
            }
        }
        if !said && let Some(t) = &mut def.table {
            t.stripe.get_or_insert(1);
        }
    }
}

/// Says in each table style what it takes over of the one it builds on: how
/// its paragraphs are set, and that its header is bold. Word looks there
/// itself, but LibreOffice does not. What a template has stays as it is
/// there, so `theirs` are left to Word.
fn spread_tables(defs: &mut [Def], theirs: impl Fn(&str) -> bool) {
    let known: BTreeMap<String, (Option<String>, ParProps, TextProps)> = defs
        .iter()
        .filter(|d| d.kind == StyleKind::Table && !theirs(&d.id))
        .map(|d| {
            let grid = d.id == "TableGrid";
            let par = if grid {
                close_par().merged(&d.par)
            } else {
                d.par.clone()
            };
            let header = d.table.as_ref().and_then(|t| t.header.as_ref());
            let mut header = header.map(|h| h.props.clone()).unwrap_or_default();
            if grid && header.bold.is_none() && header.weight.is_none() {
                header.bold = Some(true);
            }
            (d.id.clone(), (d.based_on.clone(), par, header))
        })
        .collect();
    for def in defs.iter_mut().filter(|d| d.kind == StyleKind::Table) {
        let mut at = known.get(&def.id).and_then(|(base, ..)| base.as_ref());
        for _ in 0..known.len() {
            let Some((base, par, header)) = at.and_then(|id| known.get(id)) else {
                break;
            };
            def.par = par.merged(&def.par);
            let own = def
                .table
                .get_or_insert_with(Default::default)
                .header
                .get_or_insert_with(Default::default);
            own.props = header.merged(&own.props);
            at = base.as_ref();
        }
    }
}

/// Paragraphs in a table stand closer together than in the text.
fn close_par() -> ParProps {
    ParProps {
        above: Some(Size(Length::ZERO)),
        below: Some(Size(Length::ZERO)),
        line_spacing: Some(LineSpacing::Multiple(1.0)),
        ..ParProps::default()
    }
}

/// Writes what a table style says about the table and its parts.
fn table_look(x: &mut Xml, def: &Def, theme: &crate::model::Theme) {
    use crate::values::Stroke;
    let none = crate::model::TableLook::default();
    let look = def.table.as_ref().unwrap_or(&none);
    let plain = def.id == "TableGrid";
    let pick = |a: &Stroke, b: &Stroke| if a.is_unset() { b.clone() } else { a.clone() };
    let mut props = Xml::fragment();
    if let Some(rows) = look.stripe {
        props.val("w:tblStyleRowBandSize", rows);
    }
    if look.odd_columns.is_some() || look.even_columns.is_some() {
        props.val("w:tblStyleColBandSize", 1);
    }
    if plain {
        props.empty("w:tblInd", &[("w:w", "0"), ("w:type", "dxa")]);
    }
    let grey = Stroke::Line(crate::values::Line {
        paint: Some(Color::hex(0xBFBFBF)),
        ..crate::values::Line::default()
    });
    let strokes = look.stroke.clone().unwrap_or_default();
    let all = match (&strokes.all, plain) {
        (Stroke::Unset, true) => &grey,
        (s, _) => s,
    };
    let outer = pick(&strokes.lines.outer, all);
    let mut borders = Xml::fragment();
    for (name, stroke) in [
        ("w:top", pick(&strokes.lines.top, &outer)),
        ("w:left", outer.clone()),
        ("w:bottom", pick(&strokes.lines.bottom, &outer)),
        ("w:right", outer.clone()),
        ("w:insideH", pick(&strokes.lines.rows, all)),
        ("w:insideV", pick(&strokes.lines.columns, all)),
    ] {
        border(&mut borders, name, &stroke, 0, theme);
    }
    if !borders.is_empty() {
        props
            .open("w:tblBorders", &[])
            .raw(&borders.finish())
            .close("w:tblBorders");
    }
    let usual = plain.then(|| {
        let up = Size(Length::pt(f64::from(USUAL_ROOM) / 20.0));
        let side = Size(Length::pt(5.4));
        crate::values::Sides {
            left: side,
            top: up,
            right: side,
            bottom: up,
        }
    });
    if let Some(inset) = look.inset.or(usual) {
        props.open("w:tblCellMar", &[]);
        crate::docx::body::cell_margins(&mut props, inset);
        props.close("w:tblCellMar");
    }
    if !props.is_empty() {
        x.open("w:tblPr", &[]).raw(&props.finish()).close("w:tblPr");
    }
    if let Some(fill) = look.fill {
        x.open("w:tcPr", &[]);
        shading(x, fill, theme);
        x.close("w:tcPr");
    }
    // The header is bold, and the line below it belongs to its look.
    let mut header = look.header.clone().unwrap_or_default();
    if plain && header.props.bold.is_none() && header.props.weight.is_none() {
        header.props.bold = Some(true);
    }
    if !strokes.lines.header.is_unset() {
        let edges = header.stroke.get_or_insert_with(Default::default);
        if edges.bottom.is_unset() {
            edges.bottom = strokes.lines.header.clone();
        }
    }
    let header = (header != crate::model::TablePart::default()).then_some(header);
    for (name, part) in [
        ("firstRow", &header),
        ("lastRow", &look.last_row),
        ("firstCol", &look.first_column),
        ("lastCol", &look.last_column),
        ("band1Vert", &look.odd_columns),
        ("band2Vert", &look.even_columns),
        ("band1Horz", &look.odd),
        ("band2Horz", &look.even),
    ] {
        let Some(part) = part else { continue };
        x.open("w:tblStylePr", &[("w:type", name)]);
        let par = ParProps {
            align: part.align,
            ..ParProps::default()
        };
        let mut inner = Xml::fragment();
        par_props(&mut inner, &par, None, &ParExtra::default(), theme);
        if !inner.is_empty() {
            x.open("w:pPr", &[]).raw(&inner.finish()).close("w:pPr");
        }
        let mut inner = Xml::fragment();
        run_props(&mut inner, &part.props, RunExtra::default(), theme);
        if !inner.is_empty() {
            x.open("w:rPr", &[]).raw(&inner.finish()).close("w:rPr");
        }
        let mut cell = Xml::fragment();
        if let Some(s) = &part.stroke {
            let mut edges = Xml::fragment();
            border(&mut edges, "w:top", &s.top, 0, theme);
            border(&mut edges, "w:left", &s.left, 0, theme);
            border(&mut edges, "w:bottom", &s.bottom, 0, theme);
            border(&mut edges, "w:right", &s.right, 0, theme);
            if !edges.is_empty() {
                cell.open("w:tcBorders", &[])
                    .raw(&edges.finish())
                    .close("w:tcBorders");
            }
        }
        if let Some(fill) = part.fill {
            shading(&mut cell, fill, theme);
        }
        if let Some(v) = part.valign {
            cell.val("w:vAlign", v.valign());
        }
        if !cell.is_empty() {
            x.open("w:tcPr", &[]).raw(&cell.finish()).close("w:tcPr");
        }
        x.close("w:tblStylePr");
    }
}

fn builtin(key: &str, id: &str, name: &str, kind: StyleKind, text_width: i32) -> Def {
    let mut d = Def {
        id: id.to_owned(),
        name: name.to_owned(),
        kind,
        based_on: None,
        next: None,
        link: None,
        text: TextProps::default(),
        par: ParProps::default(),
        major_font: false,
        no_proof: false,
        outline: None,
        priority: 99,
        quick: false,
        default: false,
        numbered_level: None,
        unnumbered: false,
        table: None,
        list: None,
    };
    let grey = Some(Color::hex(0x595959));
    match key {
        "normal" => {
            d.default = true;
            d.priority = 0;
            d.quick = true;
        }
        k if k.starts_with("heading") => {
            let level: u8 = k[7..].parse().unwrap_or(1);
            // Size, bold, italic, space above and below, in points.
            let (pt, bold, italic, above, below) = match level {
                1 => (16.0, true, false, 18.0, 6.0),
                2 => (13.0, true, false, 14.0, 4.0),
                3 => (12.0, true, false, 12.0, 4.0),
                4 => (11.0, true, true, 10.0, 2.0),
                5 => (11.0, false, false, 10.0, 2.0),
                6 => (11.0, false, true, 10.0, 2.0),
                7 => (10.0, true, false, 8.0, 2.0),
                8 => (10.0, false, false, 8.0, 2.0),
                _ => (10.0, false, true, 8.0, 2.0),
            };
            d.next = Some("normal".into());
            d.priority = 9;
            d.quick = true;
            d.major_font = true;
            d.outline = Some(level - 1);
            d.text.size = size(pt);
            d.text.bold = bold.then_some(true);
            d.text.italic = italic.then_some(true);
            d.text.color = Some(Color::Theme(4).into());
            d.par.sticky = Some(true);
            d.par.breakable = Some(false);
            d.par.above = size(above);
            d.par.below = size(below);
        }
        "title" => {
            d.next = Some("normal".into());
            d.priority = 10;
            d.quick = true;
            d.major_font = true;
            d.text.size = size(26.0);
            d.text.color = Some(Color::Theme(4).into());
            d.par.below = size(6.0);
            d.par.line_spacing = Some(LineSpacing::Multiple(1.0));
            d.par.tight = Some(true);
        }
        "subtitle" => {
            d.next = Some("normal".into());
            d.priority = 11;
            d.quick = true;
            d.text.size = size(14.0);
            d.text.color = grey.map(Into::into);
            d.par.below = size(14.0);
        }
        "quote" => {
            d.priority = 29;
            d.quick = true;
            d.text.italic = Some(true);
            d.text.color = Some(Color::hex(0x404040).into());
            d.par.indent = Some(Length::mm(10.0));
            d.par.indent_end = Some(Length::mm(10.0));
            d.par.above = size(6.0);
        }
        "code" => {
            d.priority = 30;
            d.quick = true;
            d.link = Some("CodeChar");
            d.no_proof = true;
            d.text.font = Some(FontName("Courier New".into()));
            d.text.size = size(9.5);
            d.par.fill = Some(Color::hex(0xF3F3F3));
            d.par.line_spacing = Some(LineSpacing::Multiple(1.0));
            d.par.align = Some(HAlign::Left);
            d.par.hyphenate = Some(false);
        }
        "code_inline" => {
            d.link = Some("Code");
            d.no_proof = true;
            d.text.font = Some(FontName("Courier New".into()));
        }
        "caption" => {
            d.next = Some("normal".into());
            d.priority = 35;
            d.quick = true;
            d.text.size = size(9.0);
            d.text.italic = Some(true);
            d.text.color = grey.map(Into::into);
            d.par.below = size(10.0);
        }
        "list" => {
            d.priority = 34;
            d.quick = true;
        }
        "header" | "footer" => {
            d.par.below = size(0.0);
            d.par.line_spacing = Some(LineSpacing::Multiple(1.0));
            d.par.tabs = Some(vec![
                tab(text_width / 2, TabAlign::Center, Leader::None),
                tab(text_width, TabAlign::Right, Leader::None),
            ]);
            d.text.size = size(9.0);
        }
        "footnote" | "endnote" => {
            d.text.size = size(9.0);
            d.par.below = size(0.0);
            d.par.line_spacing = Some(LineSpacing::Multiple(1.0));
        }
        "toc_heading" => {
            d.based_on = Some("heading1".into());
            d.next = Some("normal".into());
            d.priority = 39;
            d.quick = true;
            d.outline = Some(9);
        }
        "bibliography" => {
            d.priority = 37;
            d.next = Some("normal".into());
        }
        "index_heading" => {
            d.next = Some("index1".into());
            d.priority = 99;
            d.text.bold = Some(true);
            d.par.above = size(10.0);
            d.par.below = size(2.0);
            d.par.sticky = Some(true);
        }
        k if k.starts_with("index") => {
            let level: i32 = k[5..].parse().unwrap_or(1);
            d.next = Some("normal".into());
            d.priority = 99;
            d.par.below = size(0.0);
            // A line that is broken goes on further in than the next level.
            d.par.indent = Some(Length::pt(f64::from(level - 1) * 11.0));
            d.par.hanging_indent = size(22.0);
        }
        k if k.starts_with("toc") => {
            let level: i32 = k[3..].parse().unwrap_or(1);
            d.next = Some("normal".into());
            d.priority = 39;
            d.par.below = size(5.0);
            d.par.indent = Some(Length::pt(f64::from(level - 1) * 11.0));
            d.par.tabs = Some(vec![tab(text_width, TabAlign::Right, Leader::Dots)]);
        }
        "strong" => {
            d.priority = 22;
            d.quick = true;
            d.text.bold = Some(true);
        }
        "emph" => {
            d.priority = 20;
            d.quick = true;
            d.text.italic = Some(true);
        }
        "footnote_ref" | "endnote_ref" => {
            d.text.script = Some(crate::model::Script::Super);
        }
        "link" => {
            d.text.color = Some(Color::Theme(10).into());
            d.text.underline = Some(crate::finer::Underline::plain(true));
        }
        "table" => {
            d.priority = 39;
        }
        _ => {}
    }
    d
}
