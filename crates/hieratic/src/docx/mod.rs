//! Writes a document as a DOCX file: a ZIP archive of XML parts.
//!
//! The package layer here is small on purpose. It is to be replaced by the
//! shared crate `kheru-ooxml` once that exists.

pub mod body;
pub mod lists;
pub mod math;
pub mod props;
pub mod styles;

use crate::model::{Document, normal_date};
use crate::values::{Color, THEME_COLORS};
use crate::xml::Xml;
use crate::zip::ZipWriter;

/// The namespaces declared on the root of every WordprocessingML part.
pub const NAMESPACES: &[(&str, &str)] = &[
    (
        "xmlns:w",
        "http://schemas.openxmlformats.org/wordprocessingml/2006/main",
    ),
    (
        "xmlns:r",
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships",
    ),
    (
        "xmlns:wp",
        "http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing",
    ),
    ("xmlns:m", math::NS),
    // The older drawing language, which Word still uses for watermarks.
    ("xmlns:v", "urn:schemas-microsoft-com:vml"),
    ("xmlns:o", "urn:schemas-microsoft-com:office:office"),
    // What later versions of Word added: check boxes, and the threads and
    // the state of comments. Programs that do not know them pass them over.
    (
        "xmlns:mc",
        "http://schemas.openxmlformats.org/markup-compatibility/2006",
    ),
    (
        "xmlns:w14",
        "http://schemas.microsoft.com/office/word/2010/wordml",
    ),
    (
        "xmlns:w15",
        "http://schemas.microsoft.com/office/word/2012/wordml",
    ),
    // Shapes and groups.
    ("xmlns:wps", body::WPS),
    ("xmlns:wpg", body::WPG),
    ("xmlns:wpc", body::WPC),
    ("mc:Ignorable", "w14 w15"),
];

/// Relationship types.
pub mod rel {
    /// The main document.
    pub const DOCUMENT: &str =
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument";
    /// The comments.
    pub const COMMENTS: &str =
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/comments";
    /// Which comment answers which, and which are settled.
    pub const COMMENTS_EXTENDED: &str =
        "http://schemas.microsoft.com/office/2011/relationships/commentsExtended";
    /// The properties of the document's own.
    pub const CUSTOM: &str =
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/custom-properties";
    /// Core properties.
    pub const CORE: &str =
        "http://schemas.openxmlformats.org/package/2006/relationships/metadata/core-properties";
    /// Application properties.
    pub const APP: &str =
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/extended-properties";
    /// Styles.
    pub const STYLES: &str =
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles";
    /// Settings.
    pub const SETTINGS: &str =
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/settings";
    /// Numbering definitions.
    pub const NUMBERING: &str =
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/numbering";
    /// Data of other programs, such as the works that can be cited.
    pub const DATA: &str =
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/customXml";
    /// What names such data.
    pub const DATA_PROPS: &str =
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/customXmlProps";
    /// Building blocks, such as the words of empty controls.
    pub const GLOSSARY: &str =
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/glossaryDocument";
    /// The theme.
    pub const THEME: &str =
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/theme";
    /// The font table.
    pub const FONTS: &str =
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/fontTable";
    /// A font that travels inside the document.
    pub const FONT: &str =
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/font";
    /// A header.
    pub const HEADER: &str =
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/header";
    /// A footer.
    pub const FOOTER: &str =
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/footer";
    /// The footnotes.
    pub const FOOTNOTES: &str =
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/footnotes";
    /// The endnotes.
    pub const ENDNOTES: &str =
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/endnotes";
    /// A chart.
    pub const CHART: &str =
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/chart";
    /// The workbook of a chart.
    pub const PACKAGE: &str =
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/package";
    /// A picture.
    pub const IMAGE: &str =
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/image";
    /// A link to an address outside the document.
    pub const HYPERLINK: &str =
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink";
}

/// The relationships of one part.
#[derive(Debug, Default, Clone)]
pub struct Rels {
    items: Vec<(String, String, bool)>,
    /// Where each relationship is, so that looking one up does not take
    /// longer the more there are.
    index: std::collections::BTreeMap<(String, String, bool), usize>,
    /// Relationships taken over from a template, under the identifiers
    /// its part uses: identifier, type, target, and whether it is outside.
    fixed: Vec<(String, String, String, bool)>,
    /// What the identifiers of new relationships start with.
    prefix: String,
}

impl Rels {
    /// Adds a relationship and gives its identifier. The same target of
    /// the same type is stored once.
    pub fn add(&mut self, kind: &str, target: &str, external: bool) -> String {
        let key = (kind.to_owned(), target.to_owned(), external);
        if let Some(i) = self.index.get(&key) {
            return self.id(*i);
        }
        self.items.push(key.clone());
        self.index.insert(key, self.items.len() - 1);
        self.id(self.items.len() - 1)
    }

    fn id(&self, place: usize) -> String {
        let prefix = if self.prefix.is_empty() {
            "rId"
        } else {
            &self.prefix
        };
        format!("{prefix}{}", place + 1)
    }

    /// The relationships of a part of a template, which keep their
    /// identifiers. New ones get identifiers that none of them has.
    pub fn of_template(fixed: Vec<(String, String, String, bool)>) -> Self {
        let mut prefix = String::from("rIdH");
        while fixed.iter().any(|(id, ..)| id.starts_with(&prefix)) {
            prefix.push('h');
        }
        Self {
            fixed,
            prefix,
            ..Self::default()
        }
    }

    /// Whether there are no relationships.
    pub fn is_empty(&self) -> bool {
        self.items.is_empty() && self.fixed.is_empty()
    }

    /// Writes the relationships part.
    pub fn write(&self) -> String {
        let mut x = Xml::new();
        x.open(
            "Relationships",
            &[(
                "xmlns",
                "http://schemas.openxmlformats.org/package/2006/relationships",
            )],
        );
        for (id, kind, target, external) in &self.fixed {
            let mut attrs = vec![
                ("Id", id.as_str()),
                ("Type", kind.as_str()),
                ("Target", target.as_str()),
            ];
            if *external {
                attrs.push(("TargetMode", "External"));
            }
            x.empty("Relationship", &attrs);
        }
        for (i, (kind, target, external)) in self.items.iter().enumerate() {
            let id = self.id(i);
            let mut attrs = vec![
                ("Id", id.as_str()),
                ("Type", kind.as_str()),
                ("Target", target.as_str()),
            ];
            if *external {
                attrs.push(("TargetMode", "External"));
            }
            x.empty("Relationship", &attrs);
        }
        x.close("Relationships");
        x.finish()
    }
}

const CT_MAIN: &str = "application/vnd.openxmlformats-officedocument.wordprocessingml";

/// Whether a style, or one it is built on, begins a new page.
fn breaks(doc: &Document, name: &str) -> bool {
    let mut next = Some(name);
    // A circle is reported elsewhere.
    for _ in 0..16 {
        let Some(style) = next.and_then(|n| doc.styles.get(n)) else {
            break;
        };
        if let Some(b) = style.par.page_break_before {
            return b;
        }
        next = style.extends.as_deref();
    }
    name != "normal" && breaks(doc, "normal")
}

/// Whether a document begins with a table and has words in a group later on.
/// LibreOffice leaves out the words of every group then; a paragraph in front
/// of the table that nobody sees keeps them.
fn loses_words(body: &str, doc: &Document, styles: &styles::Styles) -> bool {
    let Some(table) = body.find("<w:tbl>") else {
        return false;
    };
    let par = body.find("<w:p>").into_iter().chain(body.find("<w:p "));
    let first = par.min().is_none_or(|par| table < par);
    // A new page in front of the table would leave one with nothing on it.
    let fresh = || {
        let end = body[table..]
            .find("</w:p>")
            .map_or(body.len(), |i| table + i);
        let first = &body[table..end];
        let id = |name: &str| format!("<w:pStyle w:val=\"{}\"/>", styles.id(name));
        let named = first.contains("<w:pStyle ");
        let by_style = doc.styles.keys().any(|name| {
            let used = if named {
                first.contains(&id(name))
            } else {
                name == "normal"
            };
            used && breaks(doc, name)
        });
        !by_style && !first.contains("<w:pageBreakBefore/>")
    };
    first
        && fresh()
        && body.split("<wpg:wgp>").skip(1).any(|group| {
            group
                .split("</wpg:wgp>")
                .next()
                .is_some_and(|g| g.contains("<w:t"))
        })
}

/// Writes `doc` as the bytes of a DOCX file.
///
/// `max_bytes` bounds the parts together before compression, and the file.
pub fn write(
    doc: &Document,
    deadline: Option<std::time::Instant>,
    max_bytes: usize,
) -> Result<Vec<u8>, String> {
    let too_large = || format!("the file would be larger than {max_bytes} bytes");
    let mut body = body::Body::new(doc, deadline);
    body.max_bytes = max_bytes;
    let mut doc_rels = Rels::default();
    doc_rels.add(rel::STYLES, "styles.xml", false);
    doc_rels.add(rel::SETTINGS, "settings.xml", false);
    doc_rels.add(rel::THEME, "theme/theme1.xml", false);
    doc_rels.add(rel::FONTS, "fontTable.xml", false);

    let mut inner = Xml::fragment();
    body.body(&mut inner, &mut doc_rels);
    let mut x = Xml::new();
    x.open("w:document", NAMESPACES);
    if let Some(fill) = doc.page.paper_color() {
        let hex = fill.hex_string(&doc.theme);
        match fill.theme_name() {
            Some(name) => x.empty("w:background", &[("w:color", &hex), ("w:themeColor", name)]),
            None => x.empty("w:background", &[("w:color", &hex)]),
        };
    }
    x.open("w:body", &[]);
    let inner = inner.finish();
    if loses_words(&inner, doc, &body.styles) {
        body::thin_par(&mut x);
    }
    x.raw(&inner);
    x.close("w:body").close("w:document");
    let document = body.steady(x.finish());
    if body.timed_out {
        return Err("writing the document takes too long".into());
    }
    if body.too_large {
        return Err(too_large());
    }
    if let Some(fault) = body.chart_fault.take() {
        return Err(fault);
    }

    // Comments live in a part of their own; which answers which stands in
    // another.
    let has_comments = !body.comments.is_empty();
    let threads = body.comments.iter().any(|c| c.parent.is_some() || c.done);
    if has_comments {
        doc_rels.add(rel::COMMENTS, "comments.xml", false);
    }
    if threads {
        doc_rels.add(rel::COMMENTS_EXTENDED, "commentsExtended.xml", false);
    }

    // Footnotes and endnotes live in parts of their own.
    let note_parts: Vec<(&str, &body::Notes)> =
        [("footnote", &body.footnotes), ("endnote", &body.endnotes)]
            .into_iter()
            .filter(|(_, n)| !n.items.is_empty())
            .collect();
    for (kind, _) in &note_parts {
        doc_rels.add(
            if *kind == "footnote" {
                rel::FOOTNOTES
            } else {
                rel::ENDNOTES
            },
            &format!("{kind}s.xml"),
            false,
        );
    }

    let template = doc.template();
    let has_numbering =
        !body.numbering.is_empty() || template.is_some_and(|t| t.numbering.is_some());
    // The pictures of the template that the file uses: those of its theme
    // and of the headers and footers that were taken.
    let mut of_template = std::mem::take(&mut body.of_template);
    let theme_part = template.and_then(|t| t.theme.as_ref());
    let theme_rels = theme_part.zip(template).map(|((_, links), t)| {
        Rels::of_template(body::template_links(links, t, "../", &mut of_template))
    });
    let numbering_rels = template.filter(|t| !t.numbering_links.is_empty()).map(|t| {
        Rels::of_template(body::template_links(
            &t.numbering_links,
            t,
            "",
            &mut of_template,
        ))
    });
    // Parts of the template can use others, which are found on the way.
    let mut template_parts = Vec::new();
    let mut written = std::collections::BTreeSet::new();
    while let Some(next) = of_template.parts.difference(&written).next().copied() {
        written.insert(next);
        let Some((t, part)) = template.and_then(|t| Some((t, t.parts.get(next)?))) else {
            continue;
        };
        let links = body::template_links(&part.links, t, "../", &mut of_template);
        template_parts.push((part, Rels::of_template(links)));
    }
    // The works, where Word looks for them.
    let sources = doc
        .derived
        .literature
        .as_ref()
        .filter(|l| !l.works.is_empty())
        .map(|l| body::literature::sources(&l.works));
    if sources.is_some() {
        doc_rels.add(rel::DATA, "../customXml/item1.xml", false);
    }
    let hints = (!body.hints.is_empty()).then(|| crate::control::glossary(&body.hints));
    if hints.is_some() {
        doc_rels.add(rel::GLOSSARY, "glossary/document.xml", false);
    }
    // The data of the controls.
    let store = doc.derived.store.as_ref();
    if store.is_some() {
        doc_rels.add(rel::DATA, "../customXml/item2.xml", false);
    }
    if has_numbering {
        doc_rels.add(rel::NUMBERING, "numbering.xml", false);
    }

    // The table of fonts, with those that travel in the file. A font of the
    // document goes before the same one of its template.
    let mut font_table = template
        .and_then(|t| t.fonts.clone())
        .unwrap_or_else(|| font_table(doc));
    let mut fonts: Vec<&crate::font::Font> = doc.fonts.0.iter().map(|f| &**f).collect();
    for font in template.iter().flat_map(|t| &t.stored_fonts) {
        let own = doc.fonts.0.iter().any(|f| {
            crate::font::same(&f.family, &font.family)
                && (f.bold, f.italic) == (font.bold, font.italic)
        });
        if !own {
            fonts.push(font);
        }
    }
    // A family whose name is too long for Word goes by a shorter one.
    let short: Vec<(String, String)> = doc
        .fonts
        .0
        .iter()
        .filter_map(|f| Some((f.long.clone()?, f.family.clone())))
        .collect();
    for node in &mut font_table.children {
        if let crate::xml::Node::Element(entry) = node {
            for (key, value) in &mut entry.attrs {
                let found = short.iter().find(|(l, _)| crate::font::same(l, value));
                if let Some((_, name)) = found.filter(|_| key == "w:name") {
                    value.clone_from(name);
                }
            }
        }
    }
    let fonts = crate::font::embed(&mut font_table, &fonts);

    // [Content_Types].xml
    let mut ct = Xml::new();
    ct.open(
        "Types",
        &[(
            "xmlns",
            "http://schemas.openxmlformats.org/package/2006/content-types",
        )],
    );
    ct.empty(
        "Default",
        &[
            ("Extension", "rels"),
            (
                "ContentType",
                "application/vnd.openxmlformats-package.relationships+xml",
            ),
        ],
    );
    ct.empty(
        "Default",
        &[("Extension", "xml"), ("ContentType", "application/xml")],
    );
    let mut formats: std::collections::BTreeSet<(&str, &str)> = body
        .media
        .iter()
        .map(|m| (m.format.extension(), m.format.content_type()))
        .collect();
    if let Some(t) = template {
        formats.extend(
            of_template
                .media
                .iter()
                .filter_map(|i| t.media.get(*i))
                .map(|m| (m.extension, m.content_type)),
        );
    }
    if !body.charts.is_empty() || !body.trees.is_empty() {
        formats.insert(("xlsx", WORKBOOK));
    }
    if !fonts.is_empty() {
        formats.insert((
            "odttf",
            "application/vnd.openxmlformats-officedocument.obfuscatedFont",
        ));
    }
    for (extension, content_type) in formats {
        ct.empty(
            "Default",
            &[("Extension", extension), ("ContentType", content_type)],
        );
    }
    let mut overrides: Vec<(String, String)> = vec![
        (
            "/word/document.xml".into(),
            format!("{CT_MAIN}.document.main+xml"),
        ),
        ("/word/styles.xml".into(), format!("{CT_MAIN}.styles+xml")),
        (
            "/word/settings.xml".into(),
            format!("{CT_MAIN}.settings+xml"),
        ),
        (
            "/word/fontTable.xml".into(),
            format!("{CT_MAIN}.fontTable+xml"),
        ),
        (
            "/word/theme/theme1.xml".into(),
            "application/vnd.openxmlformats-officedocument.theme+xml".into(),
        ),
        (
            "/docProps/core.xml".into(),
            "application/vnd.openxmlformats-package.core-properties+xml".into(),
        ),
        (
            "/docProps/app.xml".into(),
            "application/vnd.openxmlformats-officedocument.extended-properties+xml".into(),
        ),
    ];
    let custom = !doc.info.custom.is_empty();
    if custom {
        overrides.push((
            "/docProps/custom.xml".into(),
            "application/vnd.openxmlformats-officedocument.custom-properties+xml".into(),
        ));
    }
    if has_numbering {
        overrides.push((
            "/word/numbering.xml".into(),
            format!("{CT_MAIN}.numbering+xml"),
        ));
    }
    for extra in &body.extras {
        let kind = if extra.header { "header" } else { "footer" };
        overrides.push((format!("/{}", extra.name), format!("{CT_MAIN}.{kind}+xml")));
    }
    for (part, _) in &template_parts {
        overrides.push((format!("/word/{}", part.name), part.content_type.to_owned()));
    }
    for n in 1..=body.charts.len() {
        overrides.push((
            format!("/word/charts/chart{n}.xml"),
            "application/vnd.openxmlformats-officedocument.drawingml.chart+xml".into(),
        ));
    }
    for (name, part) in body.trees.parts().filter(|(n, _)| !n.ends_with(".xlsx")) {
        overrides.push((name.to_owned(), part.content_type.clone()));
    }
    for (kind, _) in &note_parts {
        overrides.push((
            format!("/word/{kind}s.xml"),
            format!("{CT_MAIN}.{kind}s+xml"),
        ));
    }
    if has_comments {
        overrides.push((
            "/word/comments.xml".into(),
            format!("{CT_MAIN}.comments+xml"),
        ));
    }
    if threads {
        overrides.push((
            "/word/commentsExtended.xml".into(),
            format!("{CT_MAIN}.commentsExtended+xml"),
        ));
    }
    if hints.is_some() {
        overrides.push((
            "/word/glossary/document.xml".into(),
            format!("{CT_MAIN}.document.glossary+xml"),
        ));
    }
    for (there, name) in [
        (sources.is_some(), "/customXml/itemProps1.xml"),
        (store.is_some(), "/customXml/itemProps2.xml"),
    ] {
        if there {
            overrides.push((
                name.into(),
                "application/vnd.openxmlformats-officedocument.customXmlProperties+xml".into(),
            ));
        }
    }
    for (name, kind) in &overrides {
        ct.empty("Override", &[("PartName", name), ("ContentType", kind)]);
    }
    ct.close("Types");

    let mut root_rels = Rels::default();
    root_rels.add(rel::DOCUMENT, "word/document.xml", false);
    root_rels.add(rel::CORE, "docProps/core.xml", false);
    root_rels.add(rel::APP, "docProps/app.xml", false);
    if custom {
        root_rels.add(rel::CUSTOM, "docProps/custom.xml", false);
    }

    let mut zip = Parts {
        zip: ZipWriter::new(),
        short,
    };
    zip.zip.max_bytes = max_bytes;
    zip.add("[Content_Types].xml", ct.finish().as_bytes())?;
    zip.add("_rels/.rels", root_rels.write().as_bytes())?;
    zip.add("word/document.xml", document.as_bytes())?;
    zip.add("word/_rels/document.xml.rels", doc_rels.write().as_bytes())?;
    if let Some((works, props)) = &sources {
        let mut rels = Rels::default();
        rels.add(rel::DATA_PROPS, "itemProps1.xml", false);
        zip.add("customXml/item1.xml", works.as_bytes())?;
        zip.add("customXml/itemProps1.xml", props.as_bytes())?;
        zip.add("customXml/_rels/item1.xml.rels", rels.write().as_bytes())?;
    }
    if let Some(hints) = &hints {
        zip.add("word/glossary/document.xml", hints.as_bytes())?;
    }
    if let Some(store) = store {
        let mut rels = Rels::default();
        rels.add(rel::DATA_PROPS, "itemProps2.xml", false);
        zip.add("customXml/item2.xml", store.xml.as_bytes())?;
        let props = crate::control::store_props();
        zip.add("customXml/itemProps2.xml", props.as_bytes())?;
        zip.add("customXml/_rels/item2.xml.rels", rels.write().as_bytes())?;
    }
    zip.add("word/styles.xml", body.styles.write(doc).as_bytes())?;
    zip.add(
        "word/settings.xml",
        settings(
            doc,
            &document,
            template,
            body.even_headers,
            !body.footnotes.items.is_empty(),
            !body.endnotes.items.is_empty(),
            !fonts.is_empty(),
        )
        .as_bytes(),
    )?;
    let mut table = String::from(crate::xml::DECLARATION);
    font_table.write(&mut table);
    zip.add("word/fontTable.xml", table.as_bytes())?;
    if !fonts.is_empty() {
        let mut rels = Rels::default();
        for (name, font) in &fonts {
            rels.add(rel::FONT, name, false);
            zip.add(&format!("word/{name}"), &font.scrambled())?;
        }
        zip.add("word/_rels/fontTable.xml.rels", rels.write().as_bytes())?;
    }
    match theme_part {
        Some((xml, _)) => zip.add("word/theme/theme1.xml", xml.as_bytes())?,
        None => zip.add("word/theme/theme1.xml", theme(doc).as_bytes())?,
    }
    if let Some(rels) = theme_rels.filter(|r| !r.is_empty()) {
        zip.add("word/theme/_rels/theme1.xml.rels", rels.write().as_bytes())?;
    }
    if has_numbering {
        zip.add(
            "word/numbering.xml",
            body.numbering
                .write(template.and_then(|t| t.numbering.as_ref()), &doc.theme)
                .as_bytes(),
        )?;
        if let Some(rels) = &numbering_rels {
            zip.add("word/_rels/numbering.xml.rels", rels.write().as_bytes())?;
        }
    }
    for extra in &body.extras {
        zip.add(&extra.name, extra.xml.as_bytes())?;
        if !extra.rels.is_empty() {
            let file = extra.name.trim_start_matches("word/");
            zip.add(
                &format!("word/_rels/{file}.rels"),
                extra.rels.write().as_bytes(),
            )?;
        }
    }
    let mut last_id = body.last_id();
    for (kind, notes) in &note_parts {
        let part = crate::revision::steady_text(notes_part(kind, notes), &mut || {
            last_id += 1;
            last_id
        });
        zip.add(&format!("word/{kind}s.xml"), part.as_bytes())?;
        if !notes.rels.is_empty() {
            zip.add(
                &format!("word/_rels/{kind}s.xml.rels"),
                notes.rels.write().as_bytes(),
            )?;
        }
    }
    if has_comments {
        zip.add(
            "word/comments.xml",
            comments_part(&body.comments).as_bytes(),
        )?;
    }
    if threads {
        zip.add(
            "word/commentsExtended.xml",
            comment_threads(&body.comments).as_bytes(),
        )?;
    }
    for (i, (chart, workbook)) in body.charts.iter().enumerate() {
        let n = i + 1;
        let mut rels = Rels::default();
        let data = format!("embeddings/Microsoft_Excel_Worksheet{n}.xlsx");
        // The chart names its workbook by the first identifier.
        rels.add(rel::PACKAGE, &format!("../{data}"), false);
        zip.add(&format!("word/charts/chart{n}.xml"), chart.as_bytes())?;
        zip.add(
            &format!("word/charts/_rels/chart{n}.xml.rels"),
            rels.write().as_bytes(),
        )?;
        zip.add(&format!("word/{data}"), workbook)?;
    }
    for (name, part) in body.trees.parts() {
        zip.add(name.trim_start_matches('/'), &part.data)?;
        let mut rels = Rels::default();
        let of = body.trees.rels(name).into_iter().flat_map(|r| r.iter());
        for rel in of {
            rels.add(&rel.rel_type, &rel.target, rel.external);
        }
        if !rels.is_empty() {
            let (folder, file) = name.rsplit_once('/').unwrap_or(("", name));
            let name = format!("{}/_rels/{file}.rels", folder.trim_start_matches('/'));
            zip.add(&name, rels.write().as_bytes())?;
        }
    }
    for media in &body.media {
        zip.add(&format!("word/{}", media.name), &media.data)?;
    }
    if let Some(t) = template {
        for (i, media) in of_template
            .media
            .iter()
            .filter_map(|i| Some((i, t.media.get(*i)?)))
        {
            zip.add(
                &format!("word/media/template{}.{}", i + 1, media.extension),
                &media.data,
            )?;
        }
    }
    for (part, rels) in &template_parts {
        zip.add(&format!("word/{}", part.name), &part.data)?;
        if !rels.is_empty() {
            let (folder, file) = part.name.split_once('/').unwrap_or(("", &part.name));
            zip.add(
                &format!("word/{folder}/_rels/{file}.rels"),
                rels.write().as_bytes(),
            )?;
        }
    }
    zip.add("docProps/core.xml", core_props(doc).as_bytes())?;
    zip.add("docProps/app.xml", app_props(doc).as_bytes())?;
    if custom {
        zip.add("docProps/custom.xml", custom_props(doc).as_bytes())?;
    }
    zip.finish()
}

/// Writes the parts, and says the short names of fonts in them.
struct Parts {
    zip: ZipWriter,
    short: Vec<(String, String)>,
}

impl Parts {
    fn add(&mut self, name: &str, data: &[u8]) -> Result<(), String> {
        if self.short.is_empty() || !name.ends_with(".xml") || !name.starts_with("word/") {
            return self.zip.add(name, data);
        }
        let Ok(text) = std::str::from_utf8(data) else {
            return self.zip.add(name, data);
        };
        let mut text = text.to_owned();
        for key in [
            " w:ascii=\"",
            " w:hAnsi=\"",
            " w:cs=\"",
            " w:eastAsia=\"",
            " w:font=\"",
            " typeface=\"",
        ] {
            let mut out = String::with_capacity(text.len());
            let mut rest = text.as_str();
            while let Some(at) = rest.find(key).map(|at| at + key.len()) {
                out.push_str(&rest[..at]);
                rest = &rest[at..];
                let said = &rest[..rest.find('"').unwrap_or(rest.len())];
                let found = self
                    .short
                    .iter()
                    .find(|(long, _)| crate::font::same(&crate::xml::escape(long), said));
                if let Some((_, short)) = found {
                    out.push_str(&crate::xml::escape(short));
                    rest = &rest[said.len()..];
                }
            }
            out.push_str(rest);
            text = out;
        }
        self.zip.add(name, text.as_bytes())
    }

    fn finish(self) -> Result<Vec<u8>, String> {
        self.zip.finish()
    }
}

/// The content type of a workbook without macros.
pub(crate) const WORKBOOK: &str =
    "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet";

/// The part that holds the footnotes or the endnotes. The first two
/// entries are the lines Word draws above the notes.
fn notes_part(kind: &str, notes: &body::Notes) -> String {
    let root = format!("w:{kind}s");
    let note = format!("w:{kind}");
    let mut x = Xml::new();
    x.open(&root, NAMESPACES);
    for (id, what, mark) in [
        ("-1", "separator", "w:separator"),
        ("0", "continuationSeparator", "w:continuationSeparator"),
    ] {
        x.open(&note, &[("w:type", what), ("w:id", id)]);
        x.open("w:p", &[]).open("w:pPr", &[]);
        x.empty(
            "w:spacing",
            &[("w:after", "0"), ("w:line", "240"), ("w:lineRule", "auto")],
        );
        x.close("w:pPr").open("w:r", &[]).empty(mark, &[]);
        x.close("w:r").close("w:p").close(&note);
    }
    for (i, item) in notes.items.iter().enumerate() {
        x.open(&note, &[("w:id", &(i + 1).to_string())]);
        x.raw(item);
        x.close(&note);
    }
    x.close(&root);
    x.finish()
}

/// The settings of the footnotes or the endnotes of the document.
fn note_settings(x: &mut Xml, kind: &str, setup: &crate::model::NoteSetup) {
    let name = format!("w:{kind}Pr");
    x.open(&name, &[]);
    note_props(x, setup);
    let note = format!("w:{kind}");
    x.empty(&note, &[("w:id", "-1")]);
    x.empty(&note, &[("w:id", "0")]);
    x.close(&name);
}

/// Position, format, start and restart of notes, in the order of the
/// schema. Word reads them from the section; the settings alone are not
/// enough.
pub fn note_props(x: &mut Xml, setup: &crate::model::NoteSetup) {
    use crate::model::{NotePosition, NoteRestart};
    if let Some(p) = setup.position {
        x.val(
            "w:pos",
            match p {
                NotePosition::PageBottom => "pageBottom",
                NotePosition::BeneathText => "beneathText",
                NotePosition::DocumentEnd => "docEnd",
                NotePosition::SectionEnd => "sectEnd",
            },
        );
    }
    if let Some(n) = setup.numbering {
        x.val("w:numFmt", n.0);
    }
    if let Some(n) = setup.start {
        x.val("w:numStart", n);
    }
    if let Some(r) = setup.restart {
        x.val(
            "w:numRestart",
            match r {
                NoteRestart::Never => "continuous",
                NoteRestart::Section => "eachSect",
                NoteRestart::Page => "eachPage",
            },
        );
    }
}

fn settings(
    doc: &Document,
    content: &str,
    template: Option<&crate::template::Template>,
    even_headers: bool,
    footnotes: bool,
    endnotes: bool,
    fonts: bool,
) -> String {
    // What the template says about a setting is written in its place.
    let carry = |x: &mut Xml, name: &str| -> bool {
        match template.and_then(|t| t.setting(name)) {
            Some(xml) => {
                x.raw(&xml);
                true
            }
            None => false,
        }
    };
    let mut x = Xml::new();
    x.open(
        "w:settings",
        &[(
            "xmlns:w",
            "http://schemas.openxmlformats.org/wordprocessingml/2006/main",
        )],
    );
    if doc.page.paper_color().is_some() {
        // Without this Word keeps the colour of the paper to itself.
        x.empty("w:displayBackgroundShape", &[]);
    }
    if fonts {
        // Word keeps the fonts then when it saves the file.
        x.empty("w:embedTrueTypeFonts", &[]);
    }
    if doc.page.two_sided == Some(true) {
        x.empty("w:mirrorMargins", &[]);
    } else if doc.page.two_sided.is_none() {
        carry(&mut x, "w:mirrorMargins");
    }
    carry(&mut x, "w:bordersDoNotSurroundHeader");
    carry(&mut x, "w:bordersDoNotSurroundFooter");
    carry(&mut x, "w:gutterAtTop");
    if doc.track_changes.as_ref().is_some_and(|t| t.on) {
        x.empty("w:trackRevisions", &[]);
    }
    if let Some(protect) = &doc.protect {
        use crate::model::Protect as P;
        let edit = match protect.allow {
            P::ReadOnly => "readOnly",
            P::Comments => "comments",
            P::TrackedChanges => "trackedChanges",
            P::Forms => "forms",
        };
        let mut attrs = vec![("w:edit", edit), ("w:enforcement", "1")];
        let rounds = crate::lock::ROUNDS.to_string();
        let held = protect.password.as_ref().map(|password| {
            let salt = crate::lock::salt(content.as_bytes());
            let hash = crate::lock::hash(password, &salt, crate::lock::ROUNDS);
            (crate::lock::base64(&hash), crate::lock::base64(&salt))
        });
        if let Some((hash, salt)) = &held {
            attrs.extend([
                ("w:cryptProviderType", "rsaAES"),
                ("w:cryptAlgorithmClass", "hash"),
                ("w:cryptAlgorithmType", "typeAny"),
                // SHA-512.
                ("w:cryptAlgorithmSid", "14"),
                ("w:cryptSpinCount", &rounds),
                ("w:hash", hash),
                ("w:salt", salt),
            ]);
        }
        x.empty("w:documentProtection", &attrs);
    }
    if !carry(&mut x, "w:defaultTabStop") {
        x.val("w:defaultTabStop", 720);
    }
    if doc.par.hyphenate == Some(true) {
        x.empty("w:autoHyphenation", &[]);
    } else {
        carry(&mut x, "w:autoHyphenation");
    }
    carry(&mut x, "w:consecutiveHyphenLimit");
    carry(&mut x, "w:hyphenationZone");
    carry(&mut x, "w:doNotHyphenateCaps");
    if even_headers {
        x.empty("w:evenAndOddHeaders", &[]);
    }
    carry(&mut x, "w:noPunctuationKerning");
    if !carry(&mut x, "w:characterSpacingControl") {
        x.val("w:characterSpacingControl", "doNotCompress");
    }
    if footnotes {
        note_settings(&mut x, "footnote", &doc.footnotes);
    }
    if endnotes {
        note_settings(&mut x, "endnote", &doc.endnotes);
    }
    // Without the mode Word opens the file in that of an older version,
    // so a template that names none gets it too.
    let mode = {
        let mut m = Xml::fragment();
        m.empty(
            "w:compatSetting",
            &[
                ("w:name", "compatibilityMode"),
                ("w:uri", "http://schemas.microsoft.com/office/word"),
                ("w:val", "15"),
            ],
        );
        m.finish()
    };
    match template.and_then(|t| t.setting("w:compat")) {
        Some(found) if template.is_some_and(|t| t.has_compat_mode()) => {
            x.raw(&found);
        }
        Some(found) => match found.strip_suffix("</w:compat>") {
            Some(open) => {
                x.raw(open).raw(&mode).raw("</w:compat>");
            }
            // An empty element.
            None => {
                x.open("w:compat", &[]).raw(&mode).close("w:compat");
            }
        },
        None => {
            // In justified text Word otherwise pulls the words of a line
            // that ends with a line break apart.
            x.open("w:compat", &[])
                .empty("w:doNotExpandShiftReturn", &[])
                .raw(&mode)
                .close("w:compat");
        }
    }
    let lang = doc.props.lang.as_ref().map_or("en-US", |l| l.0.as_str());
    if doc.props.lang.is_some() || !carry(&mut x, "w:themeFontLang") {
        x.empty("w:themeFontLang", &[("w:val", lang)]);
    }
    if !carry(&mut x, "w:clrSchemeMapping") {
        x.empty(
            "w:clrSchemeMapping",
            &[
                ("w:bg1", "light1"),
                ("w:t1", "dark1"),
                ("w:bg2", "light2"),
                ("w:t2", "dark2"),
                ("w:accent1", "accent1"),
                ("w:accent2", "accent2"),
                ("w:accent3", "accent3"),
                ("w:accent4", "accent4"),
                ("w:accent5", "accent5"),
                ("w:accent6", "accent6"),
                ("w:hyperlink", "hyperlink"),
                ("w:followedHyperlink", "followedHyperlink"),
            ],
        );
    }
    let (decimal, list) = crate::data::signs_of_lang(lang);
    if !carry(&mut x, "w:decimalSymbol") {
        x.val("w:decimalSymbol", decimal);
    }
    if !carry(&mut x, "w:listSeparator") {
        x.val("w:listSeparator", list);
    }
    x.close("w:settings");
    x.finish()
}

fn fonts(doc: &Document) -> (String, String) {
    let body = doc
        .theme
        .body_font
        .as_ref()
        .map_or("Calibri", |f| f.0.as_str());
    let heading = doc
        .theme
        .heading_font
        .as_ref()
        .map_or(body, |f| f.0.as_str());
    (heading.to_owned(), body.to_owned())
}

/// The table of fonts, with those the document goes by if nothing else is
/// said.
pub(crate) fn font_table(doc: &Document) -> crate::xml::Element {
    let (heading, body) = fonts(doc);
    let mut table = crate::xml::Element {
        name: "w:fonts".to_owned(),
        attrs: vec![(
            "xmlns:w".to_owned(),
            "http://schemas.openxmlformats.org/wordprocessingml/2006/main".to_owned(),
        )],
        children: Vec::new(),
    };
    let mut seen: Vec<String> = Vec::new();
    for name in [body, heading, "Courier New".to_owned()] {
        if seen.contains(&name) {
            continue;
        }
        table
            .children
            .push(crate::xml::Node::Element(crate::xml::Element {
                name: "w:font".to_owned(),
                attrs: vec![("w:name".to_owned(), name.clone())],
                children: Vec::new(),
            }));
        seen.push(name);
    }
    table
}

fn theme(doc: &Document) -> String {
    const A: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";
    let (heading, body) = fonts(doc);
    let name = doc.theme.name.as_deref().unwrap_or("Hieratic");
    let mut x = Xml::new();
    x.open("a:theme", &[("xmlns:a", A), ("name", name)]);
    x.open("a:themeElements", &[]);
    x.open("a:clrScheme", &[("name", name)]);
    let tags = [
        "a:dk1",
        "a:lt1",
        "a:dk2",
        "a:lt2",
        "a:accent1",
        "a:accent2",
        "a:accent3",
        "a:accent4",
        "a:accent5",
        "a:accent6",
        "a:hlink",
        "a:folHlink",
    ];
    for (i, tag) in tags.iter().enumerate().take(THEME_COLORS.len()) {
        let hex = match doc.theme.color(i as u8) {
            Color::Rgb(r, g, b) => format!("{r:02X}{g:02X}{b:02X}"),
            _ => "000000".into(),
        };
        x.open(tag, &[])
            .empty("a:srgbClr", &[("val", &hex)])
            .close(tag);
    }
    x.close("a:clrScheme");
    x.open("a:fontScheme", &[("name", name)]);
    for (tag, font) in [("a:majorFont", &heading), ("a:minorFont", &body)] {
        x.open(tag, &[]);
        x.empty("a:latin", &[("typeface", font)]);
        x.empty("a:ea", &[("typeface", "")]);
        x.empty("a:cs", &[("typeface", "")]);
        x.close(tag);
    }
    x.close("a:fontScheme");
    // The format scheme is required. Word documents rarely use it; these
    // are three plain steps of each kind.
    x.open("a:fmtScheme", &[("name", name)]);
    let solid = "<a:solidFill><a:schemeClr val=\"phClr\"/></a:solidFill>";
    x.open("a:fillStyleLst", &[])
        .raw(solid)
        .raw(solid)
        .raw(solid)
        .close("a:fillStyleLst");
    x.open("a:lnStyleLst", &[]);
    for w in ["6350", "12700", "19050"] {
        x.open(
            "a:ln",
            &[("w", w), ("cap", "flat"), ("cmpd", "sng"), ("algn", "ctr")],
        );
        x.raw(solid)
            .empty("a:prstDash", &[("val", "solid")])
            .close("a:ln");
    }
    x.close("a:lnStyleLst");
    x.open("a:effectStyleLst", &[]);
    for _ in 0..3 {
        x.open("a:effectStyle", &[])
            .empty("a:effectLst", &[])
            .close("a:effectStyle");
    }
    x.close("a:effectStyleLst");
    x.open("a:bgFillStyleLst", &[])
        .raw(solid)
        .raw(solid)
        .raw(solid)
        .close("a:bgFillStyleLst");
    x.close("a:fmtScheme");
    x.close("a:themeElements");
    x.close("a:theme");
    x.finish()
}

fn core_props(doc: &Document) -> String {
    let info = &doc.info;
    let mut x = Xml::new();
    x.open(
        "cp:coreProperties",
        &[
            (
                "xmlns:cp",
                "http://schemas.openxmlformats.org/package/2006/metadata/core-properties",
            ),
            ("xmlns:dc", "http://purl.org/dc/elements/1.1/"),
            ("xmlns:dcterms", "http://purl.org/dc/terms/"),
            ("xmlns:xsi", "http://www.w3.org/2001/XMLSchema-instance"),
        ],
    );
    if let Some(t) = &info.title {
        x.leaf("dc:title", &[], t);
    }
    if let Some(t) = &info.subject {
        x.leaf("dc:subject", &[], t);
    }
    if !info.author.0.is_empty() {
        x.leaf("dc:creator", &[], &info.author.0.join("; "));
    }
    if !info.keywords.0.is_empty() {
        x.leaf("cp:keywords", &[], &info.keywords.0.join(", "));
    }
    if let Some(t) = &info.description {
        x.leaf("dc:description", &[], t);
    }
    if let Some(t) = &info.category {
        x.leaf("cp:category", &[], t);
    }
    if let Some(date) = info.date.as_deref().and_then(normal_date) {
        x.leaf("dcterms:created", &[("xsi:type", "dcterms:W3CDTF")], &date);
        x.leaf("dcterms:modified", &[("xsi:type", "dcterms:W3CDTF")], &date);
    }
    x.close("cp:coreProperties");
    x.finish()
}

/// The name Word knows the paragraph of a comment by: eight hexadecimal
/// digits, above zero.
fn comment_paragraph(index: usize) -> String {
    format!("{:08X}", (index as u32).wrapping_add(1) & 0x7FFF_FFFF)
}

/// The part that holds the comments.
fn comments_part(comments: &[body::CommentOut]) -> String {
    let mut x = Xml::new();
    x.open("w:comments", NAMESPACES);
    for (i, c) in comments.iter().enumerate() {
        let id = i.to_string();
        let mut attrs = vec![
            ("w:id", id.as_str()),
            ("w:author", c.author.as_str()),
            ("w:initials", c.initials.as_str()),
        ];
        if let Some(date) = &c.date {
            attrs.push(("w:date", date));
        }
        x.open("w:comment", &attrs);
        x.open("w:p", &[("w14:paraId", &comment_paragraph(i))]);
        x.open("w:r", &[])
            .empty("w:annotationRef", &[])
            .close("w:r");
        x.raw(&c.runs);
        x.close("w:p").close("w:comment");
    }
    x.close("w:comments");
    x.finish()
}

/// The part that says which comment answers which, and which are settled.
fn comment_threads(comments: &[body::CommentOut]) -> String {
    let mut x = Xml::new();
    x.open("w15:commentsEx", NAMESPACES);
    for (i, c) in comments.iter().enumerate() {
        let own = comment_paragraph(i);
        let done = if c.done { "1" } else { "0" };
        match c.parent {
            Some(parent) => x.empty(
                "w15:commentEx",
                &[
                    ("w15:paraId", &own),
                    ("w15:paraIdParent", &comment_paragraph(parent)),
                    ("w15:done", done),
                ],
            ),
            None => x.empty("w15:commentEx", &[("w15:paraId", &own), ("w15:done", done)]),
        };
    }
    x.close("w15:commentsEx");
    x.finish()
}

/// The properties of the document's own.
fn custom_props(doc: &Document) -> String {
    use crate::model::CustomValue as V;
    let mut x = Xml::new();
    x.open(
        "Properties",
        &[
            (
                "xmlns",
                "http://schemas.openxmlformats.org/officeDocument/2006/custom-properties",
            ),
            (
                "xmlns:vt",
                "http://schemas.openxmlformats.org/officeDocument/2006/docPropsVTypes",
            ),
        ],
    );
    // The numbers 0 and 1 are taken.
    for (pid, (name, value)) in (2..).zip(&doc.info.custom) {
        x.open(
            "property",
            &[
                ("fmtid", "{D5CDD505-2E9C-101B-9397-08002B2CF9AE}"),
                ("pid", &pid.to_string()),
                ("name", name),
            ],
        );
        match value {
            V::Text(s) => x.leaf("vt:lpwstr", &[], s),
            V::Int(n) => x.leaf("vt:i4", &[], &n.to_string()),
            V::Number(n) => x.leaf("vt:r8", &[], &crate::model::number_text(*n)),
            V::Bool(b) => x.leaf("vt:bool", &[], if *b { "true" } else { "false" }),
            V::Date(d) => x.leaf("vt:filetime", &[], d),
        };
        x.close("property");
    }
    x.close("Properties");
    x.finish()
}

fn app_props(doc: &Document) -> String {
    let mut x = Xml::new();
    x.open(
        "Properties",
        &[(
            "xmlns",
            "http://schemas.openxmlformats.org/officeDocument/2006/extended-properties",
        )],
    );
    x.leaf("Application", &[], "Hieratic");
    if let Some(c) = &doc.info.company {
        x.leaf("Company", &[], c);
    }
    x.close("Properties");
    x.finish()
}
