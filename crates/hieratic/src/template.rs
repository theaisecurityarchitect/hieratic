//! A Word file used as a template: its styles, theme, fonts, numbering,
//! page setup, headers and footers are taken over, and the content of the
//! new document is written into it.
//!
//! The file is treated as hostile. Only the parts named here are read, and
//! only what is understood is carried over: the text of the template, its
//! macros, embedded objects and anything that points outside the file stay
//! behind.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use crate::model::{
    BUILTIN_STYLES, ColumnWidth, CustomValue, FontName, PageColumns, PageSetup, StyleKind, Theme,
};
use crate::values::{Color, Length, Sides, Size};
use crate::xml::{self, Element, Node, XmlLimits};
use crate::zip::{self, ZipLimits};

/// The most bytes a template may have, packed.
pub const MAX_TEMPLATE_BYTES: usize = 32 << 20;
/// The most headers and footers taken from a template.
const MAX_MARGIN_PARTS: usize = 60;
/// The most bytes these have together, unpacked.
const MAX_MARGIN_BYTES: usize = 32 << 20;
/// The most sections of a template that can be named.
const MAX_TEMPLATE_SECTIONS: usize = 100;
/// The most styles a template may have.
const MAX_TEMPLATE_STYLES: usize = 5000;
/// The most pictures the headers, footers and theme of a template hold.
const MAX_TEMPLATE_MEDIA: usize = 200;
/// The most relationships one part of a template may have.
const MAX_PART_LINKS: usize = 500;
/// The most bytes one picture of a template may have.
const MAX_MEDIA_BYTES: usize = 32 << 20;
/// Where the numbers of bookmarks and drawings of a template start, far
/// from those of the document.
const FIRST_TEMPLATE_ID: u32 = 0x5000_0000;

const REL_DOCUMENT: &str = "/officeDocument";
const REL_IMAGE: &str = "/image";
const REL_HYPERLINK: &str = "/hyperlink";
const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const A: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";

/// The short names Word writes its languages with. Everything here tells
/// elements apart by these names, so a part that gives one of the
/// languages another short name, or one of the names to another language,
/// is not read: it could hide a field or an object from every check.
pub(crate) const PREFIXES: &[(&str, &str)] = &[
    ("w", W),
    ("a", A),
    (
        "r",
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships",
    ),
    ("v", "urn:schemas-microsoft-com:vml"),
    ("o", "urn:schemas-microsoft-com:office:office"),
    ("w10", "urn:schemas-microsoft-com:office:word"),
    (
        "wp",
        "http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing",
    ),
    (
        "pic",
        "http://schemas.openxmlformats.org/drawingml/2006/picture",
    ),
    (
        "mc",
        "http://schemas.openxmlformats.org/markup-compatibility/2006",
    ),
    (
        "m",
        "http://schemas.openxmlformats.org/officeDocument/2006/math",
    ),
    (
        "w14",
        "http://schemas.microsoft.com/office/word/2010/wordml",
    ),
    (
        "w15",
        "http://schemas.microsoft.com/office/word/2012/wordml",
    ),
    (
        "wp14",
        "http://schemas.microsoft.com/office/word/2010/wordprocessingDrawing",
    ),
    (
        "wps",
        "http://schemas.microsoft.com/office/word/2010/wordprocessingShape",
    ),
    (
        "wpg",
        "http://schemas.microsoft.com/office/word/2010/wordprocessingGroup",
    ),
    (
        "wpc",
        "http://schemas.microsoft.com/office/word/2010/wordprocessingCanvas",
    ),
];

/// Whether every language in the part has the short name Word gives it,
/// on every element. See [`PREFIXES`].
pub(crate) fn usual_prefixes(root: &Element) -> bool {
    let mut stack = vec![root];
    while let Some(e) = stack.pop() {
        for (key, value) in &e.attrs {
            // A language without a short name would rename everything
            // below.
            if key == "xmlns" {
                return false;
            }
            let Some(prefix) = key.strip_prefix("xmlns:") else {
                continue;
            };
            // The same languages under the names of the strict form of
            // the format would pass every check under another short
            // name.
            if value.starts_with("http://purl.oclc.org/ooxml/") {
                return false;
            }
            // Word 2007 gave one language another short name than its
            // successors do. Nothing here goes by that name: what
            // stands in it is told by the names of the elements inside.
            if prefix == "ve"
                && value == "http://schemas.openxmlformats.org/markup-compatibility/2006"
            {
                continue;
            }
            if PREFIXES
                .iter()
                .any(|(p, uri)| (*p == prefix) != (*uri == value))
            {
                return false;
            }
        }
        stack.extend(e.elements());
    }
    true
}

/// "is" or "are", for a message about `what`.
fn verb(what: &str) -> &'static str {
    if what.ends_with('s') { "are" } else { "is" }
}

fn odd(what: &str) -> String {
    format!(
        "{what} of the template {} written in a way Hieratic does not read; open the template in Word and save it again",
        verb(what)
    )
}

/// The elements of styles and lists that are taken over, without the
/// short name of Word's language. Anything else in those parts stays
/// behind.
const STYLE_PARTS: &[&str] = &[
    // The parts themselves.
    "docDefaults",
    "rPrDefault",
    "pPrDefault",
    "latentStyles",
    "lsdException",
    "style",
    "abstractNum",
    "num",
    "lvl",
    "lvlOverride",
    "startOverride",
    "numIdMacAtCleanup",
    // A style.
    "name",
    "aliases",
    "basedOn",
    "next",
    "link",
    "autoRedefine",
    "hidden",
    "uiPriority",
    "semiHidden",
    "unhideWhenUsed",
    "qFormat",
    "locked",
    "personal",
    "personalCompose",
    "personalReply",
    "rsid",
    "pPr",
    "rPr",
    "tblPr",
    "trPr",
    "tcPr",
    "tblStylePr",
    // A list.
    "nsid",
    "multiLevelType",
    "tmpl",
    "styleLink",
    "numStyleLink",
    "start",
    "numFmt",
    "lvlRestart",
    "isLgl",
    "suff",
    "lvlText",
    "lvlPicBulletId",
    "legacy",
    "lvlJc",
    "abstractNumId",
    // A paragraph.
    "pStyle",
    "keepNext",
    "keepLines",
    "pageBreakBefore",
    "framePr",
    "widowControl",
    "numPr",
    "ilvl",
    "numId",
    "suppressLineNumbers",
    "pBdr",
    "top",
    "left",
    "bottom",
    "right",
    "between",
    "bar",
    "start",
    "end",
    "shd",
    "tabs",
    "tab",
    "suppressAutoHyphens",
    "kinsoku",
    "wordWrap",
    "overflowPunct",
    "topLinePunct",
    "autoSpaceDE",
    "autoSpaceDN",
    "bidi",
    "adjustRightInd",
    "snapToGrid",
    "spacing",
    "ind",
    "contextualSpacing",
    "mirrorIndents",
    "suppressOverlap",
    "jc",
    "textDirection",
    "textAlignment",
    "textboxTightWrap",
    "outlineLvl",
    // Text.
    "rStyle",
    "rFonts",
    "b",
    "bCs",
    "i",
    "iCs",
    "caps",
    "smallCaps",
    "strike",
    "dstrike",
    "outline",
    "shadow",
    "emboss",
    "imprint",
    "noProof",
    "vanish",
    "webHidden",
    "color",
    "w",
    "kern",
    "position",
    "sz",
    "szCs",
    "highlight",
    "u",
    "effect",
    "bdr",
    "fitText",
    "vertAlign",
    "rtl",
    "cs",
    "em",
    "lang",
    "eastAsianLayout",
    "specVanish",
    "oMath",
    // A table, its rows and cells.
    "tblStyle",
    "tblpPr",
    "tblOverlap",
    "bidiVisual",
    "tblStyleRowBandSize",
    "tblStyleColBandSize",
    "tblW",
    "tblCellSpacing",
    "tblInd",
    "tblBorders",
    "insideH",
    "insideV",
    "tblLayout",
    "tblCellMar",
    "tblLook",
    "gridBefore",
    "gridAfter",
    "wBefore",
    "wAfter",
    "cantSplit",
    "trHeight",
    "tblHeader",
    "tcW",
    "gridSpan",
    "vMerge",
    "tcBorders",
    "tl2br",
    "tr2bl",
    "noWrap",
    "tcMar",
    "tcFitText",
    "vAlign",
    "hideMark",
];

/// Leaves in the styles or lists of a template only what says how text
/// looks: no pictures, no objects, nothing that points at another part.
fn keep_looks(root: &mut Element) {
    // The later languages of Word that only say how text looks, by the
    // short names the part gives them.
    let later: BTreeSet<String> = root
        .attrs
        .iter()
        .filter_map(|(k, v)| {
            let prefix = k.strip_prefix("xmlns:")?;
            (prefix.starts_with("w16")
                && v.starts_with("http://schemas.microsoft.com/office/word/"))
            .then(|| prefix.to_owned())
        })
        .collect();
    prune_looks(root, &later);
}

/// Whether an element stays; takes out of it what does not.
fn prune_looks(e: &mut Element, later: &BTreeSet<String>) -> bool {
    let looks_only = |prefix: &str| matches!(prefix, "w" | "w14" | "w15") || later.contains(prefix);
    e.attrs.retain(|(k, _)| match k.split_once(':') {
        Some(("xmlns" | "mc", _)) => true,
        Some((prefix, _)) => looks_only(prefix),
        None => k == "Requires",
    });
    let mut lost = false;
    e.children.retain_mut(|n| match n {
        Node::Element(c) => {
            let known = match c.name.split_once(':') {
                Some(("w", name)) => STYLE_PARTS.contains(&name),
                Some(("mc", name)) => matches!(name, "AlternateContent" | "Choice" | "Fallback"),
                Some((prefix, _)) => looks_only(prefix),
                None => false,
            };
            let keep = known && prune_looks(c, later);
            lost |= !keep;
            keep
        }
        Node::Text(_) => true,
    });
    // What is left of an element of a later language that lost a part
    // says something else than it did.
    !(lost && !e.name.starts_with("w:") && !e.name.starts_with("mc:"))
}

/// Styles every Word file has, under the names Word gives them and the
/// identifiers Hieratic writes.
const BASE_STYLES: &[(&str, &str)] = &[
    ("default paragraph font", "DefaultParagraphFont"),
    ("normal table", "TableNormal"),
    ("no list", "NoList"),
];

/// What is taken over from the settings of a template: how text is set,
/// nothing that names a file, a program or a person.
pub const SETTINGS: &[&str] = &[
    "w:mirrorMargins",
    "w:bordersDoNotSurroundHeader",
    "w:bordersDoNotSurroundFooter",
    "w:gutterAtTop",
    "w:defaultTabStop",
    "w:autoHyphenation",
    "w:consecutiveHyphenLimit",
    "w:hyphenationZone",
    "w:doNotHyphenateCaps",
    "w:noPunctuationKerning",
    "w:characterSpacingControl",
    "w:compat",
    "w:themeFontLang",
    "w:clrSchemeMapping",
    "w:decimalSymbol",
    "w:listSeparator",
];

/// The fields a header or footer of a template may hold: those that show
/// something about the document. Fields that load a file, run a program or
/// ask the reader are refused.
const FIELDS: &[&str] = &[
    "PAGE",
    "NUMPAGES",
    "SECTION",
    "SECTIONPAGES",
    "DATE",
    "TIME",
    "CREATEDATE",
    "SAVEDATE",
    "PRINTDATE",
    "AUTHOR",
    "TITLE",
    "SUBJECT",
    "KEYWORDS",
    "COMMENTS",
    "FILENAME",
    "DOCPROPERTY",
    "STYLEREF",
    "REF",
    "PAGEREF",
    "SEQ",
    "HYPERLINK",
    "QUOTE",
    "IF",
    "=",
    "FORMTEXT",
    "SYMBOL",
];

/// A relationship of a part that is carried over.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Link {
    /// The identifier the part uses.
    pub id: String,
    /// The type.
    pub kind: String,
    /// A picture of the template, by its place in [`Template::media`], or
    /// an address outside.
    pub target: Target,
}

/// What a relationship of a template part points at.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    /// A picture, by its place in the list of pictures.
    Media(usize),
    /// A web address a reader may click on.
    Address(String),
    /// A chart, a diagram or something that belongs to one, by its place in
    /// [`Template::parts`].
    Part(usize),
}

/// Which pages a header or footer is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Pages {
    /// The usual pages.
    Usual,
    /// The first page.
    First,
    /// Even pages.
    Even,
}

/// What stands in the headers (`true`) and footers, by the pages they are
/// for.
pub type Slots<T> = BTreeMap<(bool, Pages), T>;

impl Pages {
    /// The word Word uses.
    pub fn word(self) -> &'static str {
        match self {
            Self::Usual => "default",
            Self::First => "first",
            Self::Even => "even",
        }
    }
}

/// A header or footer of the template.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Margin {
    /// Whether it is a header.
    pub header: bool,
    /// The part, as XML.
    pub xml: String,
    /// Where in `xml` the content starts, behind the first tag.
    pub body_at: usize,
    /// Its relationships.
    pub links: Vec<Link>,
}

/// A picture of the template.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Media {
    /// The ending of its file name.
    pub extension: &'static str,
    /// The content type.
    pub content_type: &'static str,
    /// The bytes.
    pub data: Arc<[u8]>,
}

/// A chart or a diagram in a header or footer of the template, or a part
/// that belongs to one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Part {
    /// Its name, seen from the folder of the document.
    pub name: String,
    /// The content type.
    pub content_type: &'static str,
    /// The bytes.
    pub data: Vec<u8>,
    /// Its relationships.
    pub links: Vec<Link>,
}

/// The kinds of such parts: how their relationships end, the folder they go
/// to, and their content types.
const PART_KINDS: &[(&str, &str, &str)] = &[
    (
        "/relationships/chart",
        "charts/template",
        "application/vnd.openxmlformats-officedocument.drawingml.chart+xml",
    ),
    (
        "/relationships/chartEx",
        "charts/templateEx",
        "application/vnd.ms-office.chartex+xml",
    ),
    (
        "/relationships/chartStyle",
        "charts/templateStyle",
        "application/vnd.ms-office.chartstyle+xml",
    ),
    (
        "/relationships/chartColorStyle",
        "charts/templateColors",
        "application/vnd.ms-office.chartcolorstyle+xml",
    ),
    (
        "/relationships/chartUserShapes",
        "drawings/template",
        "application/vnd.openxmlformats-officedocument.drawingml.chartshapes+xml",
    ),
    (
        "/relationships/themeOverride",
        "theme/templateOverride",
        "application/vnd.openxmlformats-officedocument.themeOverride+xml",
    ),
    (
        "/relationships/package",
        "embeddings/template",
        crate::docx::WORKBOOK,
    ),
    (
        "/relationships/diagramData",
        "diagrams/templateData",
        "application/vnd.openxmlformats-officedocument.drawingml.diagramData+xml",
    ),
    (
        "/relationships/diagramLayout",
        "diagrams/templateLayout",
        "application/vnd.openxmlformats-officedocument.drawingml.diagramLayout+xml",
    ),
    (
        "/relationships/diagramQuickStyle",
        "diagrams/templateStyle",
        "application/vnd.openxmlformats-officedocument.drawingml.diagramStyle+xml",
    ),
    (
        "/relationships/diagramColors",
        "diagrams/templateColors",
        "application/vnd.openxmlformats-officedocument.drawingml.diagramColors+xml",
    ),
    (
        "/relationships/diagramDrawing",
        "diagrams/templateDrawing",
        "application/vnd.ms-office.drawingml.diagramDrawing+xml",
    ),
];
/// The most such parts of a template.
const MAX_TEMPLATE_PARTS: usize = 300;
/// The most bytes they have together.
const MAX_PARTS_BYTES: usize = 32 << 20;
/// The most bytes the workbooks of their charts are unpacked to together,
/// to see what they hold.
const MAX_BOOK_BYTES: usize = 256 << 20;

/// What is taken over from a template.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Template {
    /// The styles, with the built-in ones under the identifiers Hieratic
    /// uses, as the children of `w:styles`.
    pub styles: Option<Element>,
    /// The identifiers of the styles.
    pub style_ids: BTreeSet<String>,
    /// The styles by the name Word shows: identifier and kind.
    pub style_names: BTreeMap<String, (String, StyleKind)>,
    /// The names of the styles in lower case, which is how Word tells
    /// them apart.
    pub lower_names: BTreeSet<String>,
    /// The kinds of style the template has a default style for, in the
    /// words of Word.
    pub default_kinds: BTreeSet<String>,
    /// The numbering definitions.
    pub numbering: Option<Element>,
    /// The pictures that stand as bullets in it.
    pub numbering_links: Vec<Link>,
    /// The list styles by the name Word shows.
    pub lists: BTreeMap<String, ListStyle>,
    /// The highest number of an abstract definition and of a list.
    pub numbering_top: (u32, u32),
    /// The theme, with its relationships.
    pub theme: Option<(String, Vec<Link>)>,
    /// The colours and fonts of the theme.
    pub theme_model: Theme,
    /// The table of fonts.
    pub fonts: Option<Element>,
    /// The fonts stored in the template, as far as their makers let them
    /// stand in documents that are worked on.
    pub stored_fonts: Vec<crate::font::Font>,
    /// The settings.
    pub settings: Option<Element>,
    /// The last section, which is used if nothing is said.
    pub last: TemplateSection,
    /// The sections that can be named, from the first on.
    pub sections: Vec<TemplateSection>,
    /// How many sections there are.
    pub section_count: usize,
    /// Whether even pages have headers and footers of their own.
    pub even_pages: bool,
    /// The headers and footers of the sections.
    pub margins: Vec<Margin>,
    /// The pictures of headers, footers and theme.
    pub media: Vec<Media>,
    /// How many of them came as bullets.
    bullet_media: usize,
    /// The charts and diagrams of the headers and footers, with all that
    /// belongs to them.
    pub parts: Vec<Part>,
    /// Where those stand that were taken, by the names they had.
    part_places: BTreeMap<String, usize>,
    /// How many dots of pictures were read to write them anew.
    dots: u64,
    /// The workbooks that stay behind, by the names they had: none is
    /// looked into twice.
    left_books: BTreeSet<String>,
    /// How many bytes workbooks were unpacked to.
    book_bytes: usize,
}

impl Eq for Template {}

/// A section of a template.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TemplateSection {
    /// The page setup.
    pub page: PageSetup,
    /// What else it says about its pages, as Word writes it: see `KEPT`.
    pub kept: Vec<Element>,
    /// Whether its first page has a header and footer of its own.
    pub title_page: bool,
    /// Its headers (`true`) and footers, by the pages they are for: their
    /// places in [`Template::margins`].
    pub margins: Slots<usize>,
    /// Why it cannot be used.
    pub fault: Option<String>,
}

/// A list style of a template.
#[derive(Debug, Clone, PartialEq)]
pub struct ListStyle {
    /// The identifier of the style.
    pub style: String,
    /// The number of the definition with its levels.
    pub definition: u32,
    /// The levels, as `w:lvl`.
    pub levels: Vec<Element>,
}

/// The pictures that were looked at, by the names of their parts: the place
/// of each, or why it was not taken.
type Seen = BTreeMap<String, Result<usize, String>>;

/// The fonts stored in a file. One that cannot be read, that may not stand
/// in a new document or that holds only the letters of the old text is left
/// out, and Word goes by its name as before. Each part is read once. No more
/// than [`crate::font::MAX_FONTS`] parts are read, and no more fonts taken.
fn stored_fonts(
    files: &BTreeMap<String, Vec<u8>>,
    part: &str,
    table: &Element,
    deadline: Option<std::time::Instant>,
) -> Vec<crate::font::Font> {
    let mut out: Vec<crate::font::Font> = Vec::new();
    let mut read: BTreeMap<(String, &str), Option<crate::font::Font>> = BTreeMap::new();
    let rels = rels_of(files, part).unwrap_or_default();
    let off = |v: &str| matches!(v, "0" | "false" | "off");
    let mut there: BTreeSet<(String, bool, bool)> = BTreeSet::new();
    for entry in table.elements().filter(|e| e.name == "w:font") {
        // Whoever reads on finds that the time is up as well.
        if late(deadline) {
            return out;
        }
        let Some(family) = entry.attr("w:name").filter(|n| !n.trim().is_empty()) else {
            continue;
        };
        for (slot, bold, italic) in crate::font::SLOTS {
            let Some(face) = entry.child(slot) else {
                continue;
            };
            if !face.attr("w:subsetted").is_none_or(off) {
                continue;
            }
            let Some((id, key)) = face.attr("r:id").zip(face.attr("w:fontKey")) else {
                continue;
            };
            let name = rels
                .iter()
                .find(|r| r.id == id && !r.external)
                .and_then(|rel| resolve(part, &rel.target));
            let Some(name) = name else { continue };
            let place = (name, key);
            if !read.contains_key(&place) {
                if read.len() >= crate::font::MAX_FONTS {
                    return out;
                }
                let font = files
                    .get(&place.0)
                    .and_then(|data| crate::font::Font::unscramble(data, key));
                read.insert(place.clone(), font);
            }
            let Some(Some(font)) = read.get(&place) else {
                continue;
            };
            // It stays where it stood, whatever it calls itself: the styles
            // go by the name in the table.
            if there.insert((family.to_lowercase(), bold, italic)) {
                out.push(font.placed(family, bold, italic));
                if out.len() >= crate::font::MAX_FONTS {
                    return out;
                }
            }
        }
    }
    out
}

fn late(deadline: Option<std::time::Instant>) -> bool {
    deadline.is_some_and(|d| std::time::Instant::now() >= d)
}

/// The most bullets drawn from pictures.
const MAX_PICTURE_BULLETS: usize = 50;

/// The languages a bullet drawn from a picture is written in.
const BULLET_PREFIXES: &[(&str, &str)] = &[
    (
        "r",
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships",
    ),
    ("v", "urn:schemas-microsoft-com:vml"),
    ("o", "urn:schemas-microsoft-com:office:office"),
];

fn element(name: &str, attrs: &[(&str, &str)], children: Vec<Element>) -> Element {
    Element {
        name: name.to_owned(),
        attrs: attrs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect(),
        children: children.into_iter().map(Node::Element).collect(),
    }
}

/// The number of a bullet drawn from a picture.
fn bullet_number(bullet: &Element) -> Option<u16> {
    bullet.attr("w:numPicBulletId")?.trim().parse().ok()
}

/// The size of a bullet drawn from a picture, in points. Word fits it to the
/// text all the same.
fn bullet_size(bullet: &Element) -> (f64, f64) {
    let shape = bullet.descendants("v:shape");
    let style = shape.first().and_then(|s| s.attr("style")).unwrap_or("");
    let side = |name: &str| {
        style
            .split(';')
            .filter_map(|p| p.split_once(':'))
            .find(|(k, _)| k.trim() == name)
            .and_then(|(_, v)| {
                let v = v.trim();
                let units = [
                    ("pt", 1.0),
                    ("in", 72.0),
                    ("cm", 72.0 / 2.54),
                    ("mm", 7.2 / 2.54),
                    ("pc", 12.0),
                    ("px", 0.75),
                ];
                let (number, unit) = units
                    .iter()
                    .find_map(|(name, size)| Some((v.strip_suffix(name)?, size)))?;
                Some(number.trim().parse::<f64>().ok()? * unit)
            })
    };
    let extent = bullet.descendants("wp:extent");
    let drawn = |name: &str| {
        let side = extent.first()?.attr(name)?.parse::<f64>().ok()?;
        Some(side / 12700.0)
    };
    let fit = |v: Option<f64>| {
        let v = v.filter(|v| v.is_finite()).unwrap_or(9.0);
        (v.clamp(1.0, 72.0) * 100.0).round() / 100.0
    };
    (
        fit(side("width").or_else(|| drawn("cx"))),
        fit(side("height").or_else(|| drawn("cy"))),
    )
}

/// The definition behind a list style: the one its list leads to, or the one
/// that says it belongs to the style.
fn list_style(numbering: &Element, style: &str, list: Option<&str>) -> Option<ListStyle> {
    let val = |e: &Element, name: &str| Some(e.child(name)?.attr("w:val")?.trim().to_owned());
    let definitions = || numbering.elements().filter(|e| e.name == "w:abstractNum");
    let own = || definitions().find(|e| val(e, "w:styleLink").as_deref() == Some(style));
    let led = || {
        let list = list?.trim();
        let num = numbering
            .elements()
            .find(|e| e.name == "w:num" && e.attr("w:numId").map(str::trim) == Some(list))?;
        let id = val(num, "w:abstractNumId")?;
        let found = definitions()
            .find(|e| e.attr("w:abstractNumId").map(str::trim) == Some(id.as_str()))?;
        // It may only name the style whose definition counts.
        match val(found, "w:numStyleLink") {
            Some(other) => {
                definitions().find(|e| val(e, "w:styleLink").as_deref() == Some(other.as_str()))
            }
            None => Some(found),
        }
    };
    let found = own().or_else(led)?;
    let levels: Vec<Element> = found
        .elements()
        .filter(|e| e.name == "w:lvl")
        .cloned()
        .collect();
    (!levels.is_empty()).then_some(ListStyle {
        style: style.to_owned(),
        definition: found.attr("w:abstractNumId")?.trim().parse().ok()?,
        levels,
    })
}

fn limits() -> XmlLimits {
    XmlLimits {
        max_depth: 256,
        max_nodes: 1_000_000,
        max_attrs: 256,
    }
}

fn local(name: &str) -> &str {
    name.rsplit(':').next().unwrap_or(name)
}

/// Checks that a part is written the way Word writes it: with the usual
/// prefix for the usual language. Everything below relies on it.
fn expect_root(e: &Element, name: &str, what: &str) -> Result<(), String> {
    let (prefix, uri) = if name.starts_with("a:") {
        ("xmlns:a", A)
    } else {
        ("xmlns:w", W)
    };
    match e.attr(prefix) {
        Some(found) if found == uri && e.name == name => Ok::<(), String>(()),
        Some(found) if found.starts_with("http://purl.oclc.org/ooxml/") => Err(
            "the template is stored as \"Strict Open XML\"; save it as a usual Word document (.docx) or template (.dotx)"
                .into(),
        ),
        _ => Err(odd(what)),
    }?;
    if usual_prefixes(e) {
        Ok(())
    } else {
        Err(odd(what))
    }
}

/// Gives the root of a header or footer the prefixes Hieratic writes with,
/// so that a watermark can be set into it.
fn declare(root: &mut Element, what: &str) -> Result<(), String> {
    for (key, uri) in crate::docx::NAMESPACES {
        if !key.starts_with("xmlns:") {
            continue;
        }
        match root.attr(key) {
            Some(found) if found == *uri => {}
            Some(_) => return Err(odd(what)),
            None => root.attrs.push(((*key).to_owned(), (*uri).to_owned())),
        }
    }
    Ok(())
}

/// Reads the colours and fonts of a theme.
pub(crate) fn theme_model(theme: &Element) -> Theme {
    let mut out = Theme::default();
    let Some(elements) = theme.child("a:themeElements") else {
        return out;
    };
    let colour = |name: &str| -> Option<Color> {
        let c = elements.child("a:clrScheme")?.child(name)?;
        let hex = c
            .child("a:srgbClr")
            .and_then(|e| e.attr("val"))
            .or_else(|| c.child("a:sysClr").and_then(|e| e.attr("lastClr")))?;
        if hex.len() != 6 || !hex.is_ascii() {
            return None;
        }
        let part = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).ok();
        Some(Color::Rgb(part(0)?, part(2)?, part(4)?))
    };
    out.dark1 = colour("a:dk1");
    out.light1 = colour("a:lt1");
    out.dark2 = colour("a:dk2");
    out.light2 = colour("a:lt2");
    out.accent1 = colour("a:accent1");
    out.accent2 = colour("a:accent2");
    out.accent3 = colour("a:accent3");
    out.accent4 = colour("a:accent4");
    out.accent5 = colour("a:accent5");
    out.accent6 = colour("a:accent6");
    out.hyperlink = colour("a:hlink");
    out.followed_hyperlink = colour("a:folHlink");
    let font = |name: &str| -> Option<FontName> {
        let face = elements
            .child("a:fontScheme")?
            .child(name)?
            .child("a:latin")?
            .attr("typeface")?
            .trim();
        let fine = !face.is_empty()
            && face.chars().count() <= 64
            && !face.chars().any(|c| {
                c.is_control() || crate::model::hidden_sign(c) || matches!(c, '"' | ';' | '<' | '>')
            });
        fine.then(|| FontName(face.to_owned()))
    };
    out.heading_font = font("a:majorFont");
    out.body_font = font("a:minorFont");
    out
}

/// A relationship as it stands in a `.rels` part.
pub(crate) struct Rel {
    pub(crate) id: String,
    pub(crate) kind: String,
    pub(crate) target: String,
    pub(crate) external: bool,
}

/// Parts the controls of a header from the data and the prompts of its file,
/// which do not come along. Their texts stay, and Word numbers them anew.
fn free_controls(root: &mut Element) {
    each_mut(root, &mut |e| {
        if e.name == "w:sdtPr" {
            e.children.retain(|n| {
                !matches!(n, Node::Element(c) if matches!(
                    c.name.as_str(),
                    "w:id" | "w:dataBinding" | "w15:dataBinding" | "w:placeholder"
                ))
            });
        }
    });
}

/// The relationships of the part `part`, if it has any.
pub(crate) fn rels_of(files: &BTreeMap<String, Vec<u8>>, part: &str) -> Result<Vec<Rel>, String> {
    let (folder, file) = part.rsplit_once('/').unwrap_or(("", part));
    let name = if folder.is_empty() {
        format!("_rels/{file}.rels")
    } else {
        format!("{folder}/_rels/{file}.rels")
    };
    let Some(data) = files.get(&name) else {
        return Ok(Vec::new());
    };
    let root = xml::parse_bytes(data, limits())
        .map_err(|e| format!("the file cannot be read: {name}: {e}"))?;
    let mut ids: BTreeSet<&str> = BTreeSet::new();
    for e in root.elements().filter(|e| local(&e.name) == "Relationship") {
        if !ids.insert(e.attr("Id").unwrap_or_default()) {
            return Err(format!(
                "the file cannot be read: {name} gives two relationships the same name"
            ));
        }
    }
    Ok(root
        .elements()
        .filter(|e| local(&e.name) == "Relationship")
        .map(|e| Rel {
            id: e.attr("Id").unwrap_or_default().to_owned(),
            kind: e.attr("Type").unwrap_or_default().to_owned(),
            target: e.attr("Target").unwrap_or_default().to_owned(),
            external: e
                .attr("TargetMode")
                .is_some_and(|m| m.eq_ignore_ascii_case("external")),
        })
        .collect())
}

/// The name of the part a relationship of `part` points at.
pub(crate) fn resolve(part: &str, target: &str) -> Option<String> {
    let mut pieces: Vec<&str> = if target.starts_with('/') {
        Vec::new()
    } else {
        let mut p: Vec<&str> = part.split('/').collect();
        p.pop();
        p
    };
    for piece in target.trim_start_matches('/').split('/') {
        match piece {
            "" | "." => {}
            ".." => {
                pieces.pop()?;
            }
            other => pieces.push(other),
        }
    }
    let name = pieces.join("/");
    zip::safe_name(&name).then_some(name)
}

/// Looks at a picture in one of the older Windows formats, which templates
/// often hold: its extension and its content type.
fn windows_picture(data: &[u8]) -> Option<Result<(&'static str, &'static str), String>> {
    let (sound, name, kind) =
        if data.get(40..44) == Some(b" EMF") && data.starts_with(&[1, 0, 0, 0]) {
            (emf_sound(data), "EMF", ("emf", "image/x-emf"))
        } else if data.starts_with(&[0xD7, 0xCD, 0xC6, 0x9A]) {
            (wmf_sound(data), "WMF", ("wmf", "image/x-wmf"))
        } else {
            return None;
        };
    Some(if sound {
        Ok(kind)
    } else {
        Err(format!("the {name} picture is damaged"))
    })
}

fn le32(data: &[u8], at: usize) -> Option<usize> {
    let b = data.get(at..at.checked_add(4)?)?;
    usize::try_from(u32::from_le_bytes([b[0], b[1], b[2], b[3]])).ok()
}

fn le16(data: &[u8], at: usize) -> Option<u16> {
    let b = data.get(at..at.checked_add(2)?)?;
    Some(u16::from_le_bytes([b[0], b[1]]))
}

/// Whether an EMF picture is a row of whole records that ends as it
/// should. What the records draw is for Word to read.
fn emf_sound(data: &[u8]) -> bool {
    let Some(total) = le32(data, 48).filter(|t| *t <= data.len()) else {
        return false;
    };
    let (mut at, mut last) = (0usize, 0usize);
    while at < total {
        let (Some(kind), Some(size)) = (le32(data, at), le32(data, at + 4)) else {
            return false;
        };
        if size < 8 || size % 4 != 0 || size > total - at {
            return false;
        }
        // The first record is the header, and only the first.
        if (kind == 1) != (at == 0) {
            return false;
        }
        last = kind;
        at += size;
    }
    // The last record says that the picture ends.
    last == 14
}

/// The same for a WMF picture with the header that gives its size.
fn wmf_sound(data: &[u8]) -> bool {
    let mut sum = 0u16;
    for i in 0..10 {
        let Some(word) = le16(data, i * 2) else {
            return false;
        };
        sum ^= word;
    }
    if le16(data, 20) != Some(sum)
        || !matches!(le16(data, 22), Some(1 | 2))
        || le16(data, 24) != Some(9)
    {
        return false;
    }
    let mut at = 22 + 18;
    loop {
        let (Some(words), Some(function)) = (le32(data, at), le16(data, at + 4)) else {
            return false;
        };
        let Some(size) = words.checked_mul(2).filter(|s| *s >= 6) else {
            return false;
        };
        if size > data.len() - at {
            return false;
        }
        if function == 0 {
            return true;
        }
        at += size;
    }
}

/// Whether a web address in a template may be carried over.
pub(crate) fn safe_address(address: &str) -> bool {
    let lower = address.trim().to_ascii_lowercase();
    ["https://", "http://", "mailto:", "tel:"]
        .iter()
        .any(|p| lower.starts_with(p))
        && address.len() <= 2048
        && !address.chars().any(|c| c.is_control() || c.is_whitespace())
}

/// Whether something drawn may lead there: to a web address, or to a place
/// in the document itself, which Word writes as "#" and its name.
pub(crate) fn safe_target(address: &str) -> bool {
    safe_address(address)
        || address.strip_prefix('#').is_some_and(|name| {
            !name.is_empty()
                && name.chars().count() <= 255
                && name.chars().all(|c| c.is_alphanumeric() || c == '_')
        })
}

/// Every element below `root`, `root` included, without recursion.
fn each<'e>(
    root: &'e Element,
    mut f: impl FnMut(&'e Element) -> Result<(), String>,
) -> Result<(), String> {
    let mut stack = vec![root];
    while let Some(e) = stack.pop() {
        f(e)?;
        stack.extend(e.elements());
    }
    Ok(())
}

/// Changes every element below `root`, `root` included.
pub(crate) fn each_mut(root: &mut Element, f: &mut impl FnMut(&mut Element)) {
    let mut stack = vec![root];
    while let Some(e) = stack.pop() {
        f(e);
        for child in &mut e.children {
            if let Node::Element(c) = child {
                stack.push(c);
            }
        }
    }
}

/// The elements whose `w:val` names a style.
const STYLE_REFERENCES: &[&str] = &[
    "w:pStyle",
    "w:rStyle",
    "w:tblStyle",
    "w:basedOn",
    "w:next",
    "w:link",
    "w:numStyleLink",
    "w:styleLink",
    "w:clickAndTypeStyle",
    "w:defaultTableStyle",
];

pub(crate) fn rename_styles(root: &mut Element, names: &BTreeMap<String, String>) {
    if names.is_empty() {
        return;
    }
    each_mut(root, &mut |e| {
        let key = if e.name == "w:style" {
            "w:styleId"
        } else if STYLE_REFERENCES.contains(&e.name.as_str()) {
            "w:val"
        } else {
            return;
        };
        for (k, v) in &mut e.attrs {
            if k == key
                && let Some(new) = names.get(v.as_str())
            {
                v.clone_from(new);
            }
        }
    });
}

/// The next word of the code of a field: bare, or in quotation marks.
fn field_word<'c>(rest: &mut &'c str) -> Option<(&'c str, bool)> {
    let text = rest.trim_start();
    if text.is_empty() {
        *rest = text;
        return None;
    }
    if let Some(quoted) = text.strip_prefix('"') {
        let end = quoted.find('"').unwrap_or(quoted.len());
        *rest = quoted.get(end + 1..).unwrap_or("");
        return Some((&quoted[..end], true));
    }
    let end = text.find(char::is_whitespace).unwrap_or(text.len());
    *rest = &text[end..];
    Some((&text[..end], false))
}

/// Checks the code of one field.
fn check_code(code: &str, what: &str) -> Result<(), String> {
    let code = code.trim_start();
    let name: String = code
        .chars()
        .take_while(|c| !c.is_whitespace() && *c != '\\' && *c != '"')
        .take(40)
        .collect();
    // A formula starts with the sign itself.
    if code.is_empty() || name.starts_with('=') {
        return Ok(());
    }
    if name.is_empty() {
        return Err(format!(
            "{what} of the template holds a field Hieratic cannot read; such templates are not taken"
        ));
    }
    let upper = name.to_ascii_uppercase();
    if !FIELDS.contains(&upper.as_str()) {
        return Err(format!(
            "{what} of the template holds the field \"{name}\"; fields that load, run or ask something are not taken over"
        ));
    }
    if matches!(
        upper.as_str(),
        "AUTHOR" | "TITLE" | "SUBJECT" | "KEYWORDS" | "COMMENTS"
    ) {
        // With a text behind it such a field does not show what the file
        // says about itself: it changes it.
        let mut rest = &code[name.len()..];
        while let Some((word, quoted)) = field_word(&mut rest) {
            if !quoted && word.starts_with('\\') {
                field_word(&mut rest);
            } else {
                return Err(format!(
                    "{what} of the template holds the field \"{name}\" with a text of its own, which would change what the file says about itself; such templates are not taken"
                ));
            }
        }
    }
    // A link goes to a place in the document or to a web address.
    if upper == "HYPERLINK" && !safe_link_code(code) {
        return Err(format!(
            "{what} of the template links to an address that is not a web address, an e-mail address or a telephone number, or holds a link Hieratic cannot read"
        ));
    }
    Ok(())
}

/// The code of one field, as Word may read it.
#[derive(Debug, Clone, Default)]
pub(crate) struct FieldCode {
    /// The code, with what a tracked change deleted from it.
    pub code: String,
    /// The other codes it can become when tracked changes in it are
    /// accepted or rejected, each on its own.
    pub others: Vec<String>,
    /// Whether a tracked change deleted the field or moved it away.
    pub gone: bool,
    /// Whether another field stands inside the code.
    pub holds_field: bool,
    /// Whether text of the document stands inside the code.
    pub holds_text: bool,
}

impl FieldCode {
    /// The code in every way Word may read it.
    pub fn readings(&self) -> impl Iterator<Item = &str> {
        std::iter::once(self.code.as_str()).chain(self.others.iter().map(String::as_str))
    }

    /// The name of the field, in capital letters.
    pub fn name(code: &str) -> String {
        code.trim_start()
            .chars()
            .take_while(|c| !c.is_whitespace() && *c != '\\' && *c != '"')
            .take(40)
            .collect::<String>()
            .to_ascii_uppercase()
    }
}

/// Why the fields of a part cannot be read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FieldFault {
    /// Fields stand too deep inside one another.
    Deep,
    /// The code of a field is too long.
    Long,
    /// The name of a field is made up, or made longer, by another field.
    MadeUpName,
    /// The pieces of a field stand in different surroundings, so that a
    /// reader who leaves some of them out sees another field.
    Torn,
    /// More tracked changes in one code than can be looked at.
    Changes,
}

/// What may stand around the pieces of one field without changing what a
/// reader sees. Everything else may be left out by Word, such as an
/// element of a language it does not know, or one of several versions of
/// the same content.
fn plain_surroundings(name: &str) -> bool {
    matches!(
        name,
        "w:body"
            | "w:p"
            | "w:r"
            | "w:tbl"
            | "w:tr"
            | "w:tc"
            | "w:sdt"
            | "w:sdtContent"
            | "w:customXml"
            | "w:smartTag"
            | "w:hyperlink"
            | "w:fldSimple"
            | "w:ins"
            | "w:del"
            | "w:moveFrom"
            | "w:moveTo"
            | "w:bdo"
            | "w:dir"
    )
}

/// The most fields that may stand inside one another.
const MAX_FIELD_DEPTH: usize = 32;

/// The most tracked changes in the code of one field: every choice of them
/// is looked at.
const MAX_CODE_CHANGES: usize = 5;

/// The pieces of the code of a field, each with the tracked change it stands
/// in, if that can go another way than the field itself.
#[derive(Default)]
struct Pieces(Vec<(String, Option<usize>)>);

impl Pieces {
    fn add(&mut self, text: &str, change: Option<usize>) {
        match self.0.last_mut().filter(|(_, c)| *c == change) {
            Some((piece, _)) => piece.push_str(text),
            None => self.0.push((text.to_owned(), change)),
        }
    }

    /// The codes that are left if some of the changed pieces go.
    fn others(&self) -> Result<Vec<String>, FieldFault> {
        let changed = self.0.iter().filter(|(_, c)| c.is_some()).count();
        if changed > MAX_CODE_CHANGES {
            return Err(FieldFault::Changes);
        }
        let mut out = Vec::new();
        for choice in 1..1u32 << changed {
            let mut code = String::new();
            let mut nth = 0;
            for (piece, change) in &self.0 {
                let goes = change.is_some() && {
                    nth += 1;
                    choice & (1 << (nth - 1)) != 0
                };
                if !goes {
                    code.push_str(piece);
                }
            }
            if !out.contains(&code) {
                out.push(code);
            }
        }
        Ok(out)
    }
}

/// The codes of all fields of a part.
///
/// The code of a field can be cut into pieces, and fields can stand
/// inside fields: each has its own code, between its own marks. A tab or
/// a line break in the code is a space to Word.
pub(crate) fn field_codes(root: &Element) -> Result<Vec<FieldCode>, FieldFault> {
    struct Open {
        field: FieldCode,
        /// What stays of the code whatever becomes of the changes in it.
        kept: String,
        pieces: Pieces,
        /// The tracked change the beginning stands in.
        change: usize,
        done: bool,
        place: usize,
        /// Whether the field makes up the name of the one around it, unless
        /// it was deleted as a whole.
        names: bool,
    }
    fn close(open: Open, bytes: &mut usize) -> Result<FieldCode, FieldFault> {
        let mut field = open.field;
        field.others = open.pieces.others()?;
        *bytes += field.others.iter().map(String::len).sum::<usize>();
        if *bytes > 32 << 20 {
            return Err(FieldFault::Changes);
        }
        Ok(field)
    }
    // Whether the name of a field is complete.
    fn named(code: &str) -> bool {
        let code = code.trim_start();
        code.starts_with('=') || code.contains(char::is_whitespace)
    }
    let mut out = Vec::new();
    let mut open: Vec<Open> = Vec::new();
    let mut bytes = 0;
    // Each element with the number of the surroundings it stands in,
    // whether it was deleted or moved away, and the tracked change it
    // stands in: what was changed in the same way by the same person is
    // one, and 0 stands for none.
    let mut order: Vec<(&Element, usize, (bool, usize))> = Vec::new();
    let mut stack = vec![(root, 0, (false, 0))];
    let mut changes: BTreeMap<(usize, &str, &str), usize> = BTreeMap::new();
    while let Some((e, place, state)) = stack.pop() {
        order.push((e, place, state));
        let (mut deleted, mut change) = state;
        if matches!(
            e.name.as_str(),
            "w:ins" | "w:del" | "w:moveFrom" | "w:moveTo"
        ) {
            deleted |= matches!(e.name.as_str(), "w:del" | "w:moveFrom");
            let next = changes.len() + 1;
            let author = e.attr("w:author").unwrap_or_default();
            change = *changes.entry((change, &e.name, author)).or_insert(next);
        }
        let deleted = (deleted, change);
        let inner = if plain_surroundings(&e.name) {
            place
        } else {
            order.len()
        };
        let kids: Vec<&Element> = e.elements().collect();
        stack.extend(kids.into_iter().rev().map(|k| (k, inner, deleted)));
    }
    let add = |open: &mut Vec<Open>,
               text: &str,
               state: (bool, usize),
               place: usize|
     -> Result<(), FieldFault> {
        let Some(top) = open.last_mut().filter(|o| !o.done) else {
            return Ok(());
        };
        if top.place != place {
            return Err(FieldFault::Torn);
        }
        if top.field.code.len() + text.len() > 8192 {
            return Err(FieldFault::Long);
        }
        top.field.code.push_str(text);
        let (deleted, change) = state;
        let own = change == 0 && !deleted || change == top.change;
        if own {
            top.kept.push_str(text);
        }
        top.pieces.add(text, (!own).then_some(change));
        Ok(())
    };
    for (e, place, state) in order {
        let (deleted, change) = state;
        // The marks of a field are changed together, or it would become
        // another one.
        if e.name == "w:fldChar"
            && matches!(e.attr("w:fldCharType"), Some("separate" | "end"))
            && open.last().is_some_and(|top| top.change != change)
        {
            return Err(FieldFault::Torn);
        }
        // Its marks were not deleted together with its beginning.
        if e.name == "w:fldChar"
            && !deleted
            && matches!(e.attr("w:fldCharType"), Some("separate" | "end"))
            && open.last().is_some_and(|top| top.names)
        {
            return Err(FieldFault::MadeUpName);
        }
        match e.name.as_str() {
            "w:fldSimple" => out.push(FieldCode {
                code: e.attr("w:instr").unwrap_or_default().to_owned(),
                gone: deleted,
                ..FieldCode::default()
            }),
            "w:fldChar" => match e.attr("w:fldCharType") {
                Some("begin") => {
                    if open.len() >= MAX_FIELD_DEPTH {
                        return Err(FieldFault::Deep);
                    }
                    let mut names = false;
                    if let Some(top) = open.last_mut().filter(|o| !o.done) {
                        // A field that makes up the name of the field
                        // around it, or the rest of it, could name
                        // anything.
                        names = !named(&top.kept);
                        if !named(&top.field.code) || names && !deleted {
                            return Err(FieldFault::MadeUpName);
                        }
                        top.field.holds_field = true;
                    }
                    open.push(Open {
                        field: FieldCode {
                            gone: deleted,
                            ..FieldCode::default()
                        },
                        kept: String::new(),
                        pieces: Pieces::default(),
                        change,
                        done: false,
                        place,
                        names,
                    });
                }
                Some("separate") => {
                    if let Some(top) = open.last_mut() {
                        if top.place != place {
                            return Err(FieldFault::Torn);
                        }
                        top.done = true;
                    }
                }
                Some("end") => {
                    if let Some(top) = open.pop() {
                        if top.place != place {
                            return Err(FieldFault::Torn);
                        }
                        out.push(close(top, &mut bytes)?);
                    }
                }
                _ => {}
            },
            "w:instrText" => add(&mut open, &e.text(), state, place)?,
            "w:delInstrText" => add(&mut open, &e.text(), (true, change), place)?,
            "w:tab" | "w:ptab" | "w:br" | "w:cr" | "w:noBreakHyphen" | "w:softHyphen" => {
                add(&mut open, " ", state, place)?;
            }
            "w:t" | "w:delText" => {
                let text = e.text();
                if !text.is_empty()
                    && let Some(top) = open.last_mut().filter(|o| !o.done)
                {
                    top.field.holds_text = true;
                    add(
                        &mut open,
                        &text,
                        (deleted || e.name == "w:delText", change),
                        place,
                    )?;
                }
            }
            _ => {}
        }
    }
    if open.iter().any(|o| o.names) {
        return Err(FieldFault::MadeUpName);
    }
    for rest in open {
        out.push(close(rest, &mut bytes)?);
    }
    Ok(out)
}

/// Whether the words behind the name of a HYPERLINK field name a place
/// in the document or an address that is safe to click on.
pub(crate) fn safe_link_code(code: &str) -> bool {
    let name = FieldCode::name(code);
    let mut rest = code.trim_start().get(name.len()..).unwrap_or("");
    while let Some((word, quoted)) = field_word(&mut rest) {
        if !quoted && word.starts_with('\\') {
            match word.to_ascii_lowercase().as_str() {
                "\\l" | "\\o" | "\\t" => {
                    field_word(&mut rest);
                }
                "\\m" | "\\n" => {}
                _ => return false,
            }
        } else if !safe_address(word) {
            return false;
        }
    }
    true
}

/// Checks the fields of a header or footer, and that nothing in it names
/// an address outside the file.
fn check_fields(root: &Element, what: &str) -> Result<(), String> {
    let codes = field_codes(root).map_err(|fault| match fault {
        FieldFault::Deep => format!("{what} of the template nests fields too deeply"),
        FieldFault::Changes => format!(
            "{what} of the template holds tracked changes; accept or reject them in Word and save the template again"
        ),
        FieldFault::Long => format!("{what} of the template holds a field that is too long"),
        FieldFault::MadeUpName => format!(
            "{what} of the template holds a field whose name is worked out by another field; such templates are not taken"
        ),
        FieldFault::Torn => format!(
            "{what} of the template holds a field whose pieces are spread over different surroundings; such templates are not taken"
        ),
    })?;
    for field in &codes {
        if !field.others.is_empty() || field.gone {
            return Err(format!(
                "{what} of the template holds tracked changes; accept or reject them in Word and save the template again"
            ));
        }
        if field.holds_text {
            return Err(format!(
                "{what} of the template holds a field Hieratic cannot read; such templates are not taken"
            ));
        }
        check_code(&field.code, what)?;
        // What a field inside hands to these fields cannot be seen
        // here: an address, or a text that changes what the file says
        // about itself.
        if field.holds_field
            && matches!(
                FieldCode::name(&field.code).as_str(),
                "HYPERLINK" | "AUTHOR" | "TITLE" | "SUBJECT" | "KEYWORDS" | "COMMENTS"
            )
        {
            return Err(format!(
                "{what} of the template holds a field that takes its words from another field; such templates are not taken"
            ));
        }
    }
    check_foreign(root, what)?;
    each(root, |e| {
        let name = local(&e.name);
        if e.name.starts_with("w:")
            && (matches!(
                name,
                "ins"
                    | "del"
                    | "moveFrom"
                    | "moveTo"
                    | "cellIns"
                    | "cellDel"
                    | "cellMerge"
                    | "delInstrText"
                    | "delText"
            ) || name.ends_with("Change"))
        {
            return Err(format!(
                "{what} of the template holds tracked changes; accept or reject them in Word and save the template again"
            ));
        }
        if matches!(
            e.name.as_str(),
            "w:commentReference"
                | "w:commentRangeStart"
                | "w:commentRangeEnd"
                | "w:footnoteReference"
                | "w:endnoteReference"
        ) {
            return Err(format!(
                "{what} of the template holds a comment or a note in a place where none can stand; remove it in Word and save the template again"
            ));
        }
        Ok(())
    })
}

/// Checks that a part names no address and holds no object of a foreign
/// program.
fn check_foreign(root: &Element, what: &str) -> Result<(), String> {
    let mut order: Vec<&Element> = Vec::new();
    let mut stack = vec![root];
    while let Some(e) = stack.pop() {
        order.push(e);
        let kids: Vec<&Element> = e.elements().collect();
        stack.extend(kids.into_iter().rev());
    }
    for e in order {
        for (key, value) in &e.attrs {
            // Addresses belong in the relationships, where they are
            // checked. Old drawings can carry one of their own.
            let local = local(key);
            if !key.starts_with("xmlns")
                && matches!(local, "href" | "src" | "althref" | "movie" | "embeddedHtml")
                && !value.trim().is_empty()
            {
                return Err(format!(
                    "{what} of the template names an address inside a drawing; such templates are not taken"
                ));
            }
        }
        let name = local(&e.name);
        if matches!(
            name,
            "object" | "control" | "OLEObject" | "altChunk" | "subDoc" | "webVideoPr"
        ) {
            return Err(format!(
                "{what} of the template holds an embedded object; such templates are not taken"
            ));
        }
    }
    Ok(())
}

/// Leaves in a header or footer what it shows once its tracked changes are
/// accepted and its comments are gone. Those belong to whoever works on the
/// template, not into a new document.
fn as_shown(root: &mut Element) {
    let mut changes = false;
    let mut remarks = false;
    let remark = |name: &str| {
        matches!(
            name,
            "w:commentReference"
                | "w:commentRangeStart"
                | "w:commentRangeEnd"
                | "w:footnoteReference"
                | "w:endnoteReference"
        )
    };
    let _ = each(root, |e| {
        remarks |= remark(&e.name);
        changes |= crate::revision::is_change(&e.name);
        Ok(())
    });
    if changes {
        let mut story = [crate::places::Story {
            name: String::new(),
            root: std::mem::take(root),
            touched: false,
            braces: false,
        }];
        crate::revision::accept_all(&mut story);
        let [done] = story;
        *root = done.root;
    }
    if remarks {
        each_mut(root, &mut |e| {
            e.children
                .retain(|n| !matches!(n, Node::Element(c) if remark(&c.name)));
        });
    }
}

/// The kind of a part that belongs to a chart or a diagram: the folder it
/// goes to, and its content type.
fn part_kind(rel: &Rel) -> Option<(&'static str, &'static str)> {
    let found = PART_KINDS
        .iter()
        .find(|(end, _, _)| rel.kind.ends_with(end));
    found.map(|(_, folder, kind)| (*folder, *kind))
}

/// Whether the numbers behind a chart lie in a usual workbook, which runs
/// and loads nothing. To see that it is unpacked: `spent` counts the bytes
/// of all workbooks, also of those that cannot be read to their end, and
/// beyond [`MAX_BOOK_BYTES`] none is unpacked.
fn plain_workbook(data: &[u8], spent: &mut usize) -> bool {
    let room = MAX_BOOK_BYTES.saturating_sub(*spent);
    let limits = ZipLimits {
        max_entries: 2000,
        max_entry_bytes: room.min(64 << 20),
        max_total_bytes: room.min(128 << 20),
    };
    let Ok(entries) = zip::read(data, limits) else {
        // How far it was read is not known; DEFLATE makes at most 1032
        // bytes of one.
        let most = data.len().saturating_mul(1032).min(limits.max_total_bytes);
        *spent = spent.saturating_add(most);
        return false;
    };
    let unpacked: usize = entries.iter().map(|e| e.data.len()).sum();
    *spent = spent.saturating_add(unpacked);
    const ODD: [&str; 9] = [
        "vba",
        "externallink",
        "connections",
        "embeddings",
        "activex",
        "ctrlprops",
        "macro",
        "querytable",
        "customui",
    ];
    let names = entries.iter().all(|e| {
        let name = e.name.to_ascii_lowercase();
        !ODD.iter().any(|word| name.contains(word))
    });
    let book = entries.iter().find(|e| e.name == "[Content_Types].xml");
    let text = book.map(|e| String::from_utf8_lossy(&e.data).to_ascii_lowercase());
    names
        && text.is_some_and(|t| {
            t.contains("spreadsheetml.sheet.main+xml") && !ODD.iter().any(|word| t.contains(word))
        })
}

/// Takes out what old drawings carry besides themselves: a copy of the
/// drawing as a package of its own, which nothing here looks into.
fn drop_packed_copies(root: &mut Element) {
    each_mut(root, &mut |e| e.attrs.retain(|(k, _)| k != "o:gfxdata"));
}

/// Checks that every relationship a part uses is one that was taken
/// over, and is used for what it is: a picture as a picture, a web address
/// as a link to click on. A picture that is loaded from an address is
/// refused, however the address is dressed.
fn check_uses(root: &Element, links: &[Link], what: &str) -> Result<(), String> {
    let target = |id: &str| links.iter().find(|l| l.id == id).map(|l| &l.target);
    let is = |id: &str, media: bool| match target(id) {
        Some(Target::Media(_)) => media,
        Some(Target::Address(_)) => !media,
        _ => false,
    };
    let part = |id: &str| matches!(target(id), Some(Target::Part(_)));
    each(root, |e| {
        for (key, value) in &e.attrs {
            let fine = match key.as_str() {
                // The shapes of a diagram say that they show no picture.
                "r:blip" if value.is_empty() => true,
                "r:embed" | "r:pict" | "r:blip" | "o:relid" => is(value, true),
                "r:id" => match e.name.as_str() {
                    "w:hyperlink" | "a:hlinkClick" | "a:hlinkHover" => is(value, false),
                    "v:imagedata" | "v:fill" | "v:stroke" => is(value, true),
                    "c:chart" | "cx:chart" | "c:externalData" | "cx:externalData"
                    | "c:userShapes" => part(value),
                    _ => false,
                },
                "r:dm" | "r:lo" | "r:qs" | "r:cs" if e.name == "dgm:relIds" => part(value),
                "r:link" | "r:href" => {
                    return Err(format!(
                        "{what} of the template loads something from outside the file; such templates are not taken"
                    ));
                }
                other => !other.starts_with("r:"),
            };
            if !fine {
                return Err(format!(
                    "{what} of the template points at something that is no picture, chart, diagram or web address, or uses one as the other; such templates are not taken"
                ));
            }
        }
        Ok(())
    })
}

/// Gives the bookmarks and drawings of a header or footer numbers that
/// those of the document cannot have.
fn renumber(root: &mut Element, next: &mut u32) {
    let mut marks: BTreeMap<String, u32> = BTreeMap::new();
    each_mut(root, &mut |e| {
        let key = match e.name.as_str() {
            "w:bookmarkStart" | "w:bookmarkEnd" => "w:id",
            "wp:docPr" => "id",
            _ => return,
        };
        let pairs = key == "w:id";
        for (k, v) in &mut e.attrs {
            if k != key {
                continue;
            }
            let new = match marks.get(v.as_str()) {
                // The end of a bookmark has the number of its start.
                Some(found) if pairs => *found,
                _ => {
                    let new = *next;
                    *next = next.saturating_add(1);
                    if pairs {
                        marks.insert(v.clone(), new);
                    }
                    new
                }
            };
            *v = new.to_string();
        }
    });
}

/// What a file says about itself, for fields that show it.
fn info_of(files: &BTreeMap<String, Vec<u8>>) -> crate::model::Info {
    let mut info = crate::model::Info::default();
    let Some(Ok(root)) = files
        .get("docProps/core.xml")
        .map(|data| xml::parse_bytes(data, limits()))
    else {
        return info;
    };
    let text = |name: &str| {
        root.child(name)
            .map(Element::text)
            .filter(|t| !t.is_empty() && t.len() <= 4000)
    };
    info.title = text("dc:title");
    info.subject = text("dc:subject");
    info.author.0.extend(text("dc:creator"));
    info.keywords.0.extend(text("cp:keywords"));
    info
}

/// The properties of a file's own, with what each shows.
fn properties_of(files: &BTreeMap<String, Vec<u8>>) -> BTreeMap<String, CustomValue> {
    let Some(Ok(root)) = files
        .get("docProps/custom.xml")
        .map(|data| xml::parse_bytes(data, limits()))
    else {
        return BTreeMap::new();
    };
    let all = root.elements().take(1000).filter_map(|p| {
        let name = p.attr("name").filter(|n| !n.is_empty())?;
        let value = p.elements().next()?;
        let text: String = value.text().chars().take(4000).collect();
        let kind = value.name.rsplit(':').next().unwrap_or_default();
        let value = match kind {
            "bool" => CustomValue::Bool(matches!(text.trim(), "true" | "1")),
            "i4" | "int" | "i2" => CustomValue::Int(text.trim().parse().ok()?),
            "r8" | "r4" | "decimal" => {
                CustomValue::Number(text.trim().parse().ok().filter(|n: &f64| n.is_finite())?)
            }
            "filetime" | "date" if text.is_ascii() && text.len() >= 10 => CustomValue::Date(text),
            _ => CustomValue::Text(text),
        };
        Some((name.to_owned(), value))
    });
    all.collect()
}

/// The data a file has for its controls, if Hieratic wrote any into it.
fn data_of(files: &BTreeMap<String, Vec<u8>>) -> Option<Element> {
    let part = data_part(files)?;
    xml::parse_bytes(files.get(&part)?, limits()).ok()
}

/// The part with that data.
pub(crate) fn data_part(files: &BTreeMap<String, Vec<u8>>) -> Option<String> {
    files.keys().find_map(|name| {
        let lower = name.to_ascii_lowercase();
        if !lower.starts_with("customxml/item") || !lower.ends_with(".xml") {
            return None;
        }
        rels_of(files, name).ok()?.iter().find_map(|rel| {
            let props = resolve(name, &rel.target)?;
            let is_props = !rel.external && rel.kind.ends_with("/customXmlProps");
            let props = xml::parse_bytes(files.get(&props).filter(|_| is_props)?, limits()).ok()?;
            let (_, id) = props
                .attrs
                .iter()
                .find(|(k, _)| k.rsplit(':').next() == Some("itemID"))?;
            id.trim()
                .eq_ignore_ascii_case(crate::control::STORE)
                .then(|| name.clone())
        })
    })
}

/// The bookmarks of a text, with the words in each.
fn marks_of(document: &Element) -> BTreeMap<String, String> {
    const MOST: usize = 500;
    /// The marks that are open: number, name and text.
    type Open = Vec<(String, String, String)>;
    fn walk(e: &Element, open: &mut Open, out: &mut BTreeMap<String, String>) {
        match e.name.as_str() {
            "w:bookmarkStart" => {
                if let (Some(id), Some(name)) = (e.attr("w:id"), e.attr("w:name"))
                    && open.len() < 100
                {
                    open.push((id.to_owned(), name.to_owned(), String::new()));
                }
                return;
            }
            "w:bookmarkEnd" => {
                if let Some(i) = open
                    .iter()
                    .position(|o| Some(o.0.as_str()) == e.attr("w:id"))
                {
                    let (_, name, text) = open.remove(i);
                    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
                    out.entry(name).or_insert(text);
                }
                return;
            }
            "w:t" => {
                let text = e.text();
                for (_, _, all) in open.iter_mut().filter(|o| o.2.len() < MOST) {
                    all.push_str(&text);
                }
                return;
            }
            "w:del" | "w:moveFrom" | "mc:Fallback" => return,
            "w:p" | "w:tab" | "w:br" => open.iter_mut().for_each(|o| o.2.push(' ')),
            _ => {}
        }
        for c in e.elements() {
            walk(c, open, out);
        }
    }
    let mut out = BTreeMap::new();
    let mut open = Open::new();
    walk(document, &mut open, &mut out);
    // What begins and never ends marks a place.
    for (_, name, _) in open {
        out.entry(name).or_default();
    }
    out
}

/// The room for text in a shape, in twips.
fn box_width(shape: &Element) -> Option<i32> {
    let size = shape.child("wps:spPr")?.child("a:xfrm")?.child("a:ext")?;
    let wide: i64 = size.attr("cx")?.trim().parse().ok()?;
    let edge = |key: &str| {
        let said = shape.child("wps:bodyPr").and_then(|b| b.attr(key));
        said.and_then(|v| v.trim().parse().ok())
            .unwrap_or(91_440i64)
    };
    let room = wide.checked_sub(edge("lIns"))?.checked_sub(edge("rIns"))? / 635;
    i32::try_from(room).ok().filter(|r| *r > 0)
}

/// Where in a file new content can stand: the page around each place, and
/// the room in the cells of its tables.
pub(crate) struct Ground {
    /// The number of the last block of each section, and its page.
    sections: Vec<(usize, PageSetup)>,
    /// The headers and the footers, with a page that shows each.
    headers: Vec<PageSetup>,
    footers: Vec<PageSetup>,
    /// Where each bookmark and each content control stands, by name, tag
    /// or title.
    bookmarks: BTreeMap<String, Spot>,
    controls: BTreeMap<String, Spot>,
    /// The room in the cells of each row: by part, table and row.
    cells: BTreeMap<(Area, usize, usize), Vec<i32>>,
    /// The block each table is, by part and number.
    tables: BTreeMap<(Area, usize), usize>,
    /// What the file says about itself.
    pub info: crate::model::Info,
    /// The bookmarks of its text, with the words in each.
    pub marks: BTreeMap<String, String>,
    /// The data of its controls.
    pub data: Option<Element>,
    /// The block of each note in the text, and whether it is an endnote.
    notes: Vec<(usize, bool)>,
}

/// A part with blocks: the document, or one of the headers or footers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Area {
    Document,
    Header(usize),
    Footer(usize),
}

/// Where a bookmark or a content control stands.
#[derive(Debug, Clone, Copy)]
struct Spot {
    area: Area,
    /// The block it stands in.
    block: usize,
    /// The room in the cell it stands in, if it stands in one.
    width: Option<i32>,
}

/// What the writer has to know about the place of a piece of new content.
#[derive(Debug, Clone, PartialEq)]
pub struct Room {
    /// The page around it.
    pub page: PageSetup,
    /// The width of the cell it stands in, in twips.
    pub cell: Option<i32>,
    /// Whether it stands in a header (true) or a footer.
    pub margin: Option<bool>,
}

/// What a file holds besides its text that is needed to add to it.
#[derive(Default)]
struct Around {
    info: crate::model::Info,
    /// The headers and footers, in the order the file names them, with the
    /// number of the first section that shows each.
    margins: Vec<(Element, Option<usize>)>,
    data: Option<Element>,
}

impl Around {
    /// `rels` are the relationships of the main part.
    fn of(
        files: &BTreeMap<String, Vec<u8>>,
        main: &str,
        rels: &[Rel],
        document: &Element,
        mut info: crate::model::Info,
    ) -> Self {
        info.custom = properties_of(files);
        let sections = crate::places::sections(document);
        let part = |id: &str| {
            let rel = rels.iter().find(|r| r.id == id && !r.external)?;
            resolve(main, &rel.target)
        };
        let mut shown: BTreeMap<String, usize> = BTreeMap::new();
        for (i, section) in sections.iter().enumerate() {
            for id in section.margins.values() {
                if let Some(name) = part(id) {
                    shown.entry(name).or_insert(i);
                }
            }
        }
        let mut seen = BTreeSet::new();
        let margins = rels
            .iter()
            .filter(|r| !r.external && (r.kind.ends_with("/header") || r.kind.ends_with("/footer")))
            .filter_map(|r| resolve(main, &r.target))
            .filter(|name| seen.insert(name.clone()))
            // What cannot be read is told when the file is changed.
            .filter_map(|name| {
                let root = xml::parse_bytes(files.get(&name)?, limits()).ok()?;
                Some((root, shown.get(&name).copied()))
            })
            .collect();
        Self {
            info,
            margins,
            data: data_of(files),
        }
    }
}

/// The room in the cells of a row, in twips.
fn cell_rooms(table: &TableRoom, row: &Element, cells: &[&Element]) -> Vec<i32> {
    let mut column: usize = row
        .child("w:trPr")
        .and_then(|p| p.child("w:gridBefore"))
        .and_then(|g| g.attr("w:val")?.parse().ok())
        .unwrap_or(0);
    cells
        .iter()
        .map(|cell| {
            let pr = cell.child("w:tcPr");
            let wide: usize = pr
                .and_then(|p| p.child("w:gridSpan"))
                .and_then(|g| g.attr("w:val")?.parse().ok())
                .unwrap_or(1)
                .max(1);
            let end = column.saturating_add(wide);
            let columns = table
                .columns
                .get(column.min(table.columns.len())..end.min(table.columns.len()))
                .unwrap_or_default();
            let grid: i32 = columns.iter().sum();
            column = end;
            let own = pr
                .and_then(|p| p.child("w:tcW"))
                .filter(|w| !matches!(w.attr("w:type"), Some("auto" | "nil" | "pct")))
                .and_then(|w| twips(w, "w:w"))
                .filter(|w| *w > 0);
            let width = own.unwrap_or(if grid > 0 { grid } else { table.avail });
            let sides = pr.and_then(|p| p.child("w:tcMar"));
            let (left, right) = cell_sides(sides, table.sides);
            (width.min(31_680) - left - right).max(0)
        })
        .collect()
}

/// The space at the left and the right of the text in a cell.
fn cell_sides(sides: Option<&Element>, usual: (i32, i32)) -> (i32, i32) {
    let side = |names: [&str; 2], usual: i32| {
        sides
            .and_then(|s| names.iter().find_map(|n| s.child(n)))
            .and_then(|m| twips(m, "w:w"))
            .filter(|w| *w >= 0)
            .unwrap_or(usual)
    };
    (
        side(["w:left", "w:start"], usual.0),
        side(["w:right", "w:end"], usual.1),
    )
}

/// What is known of a table when its rows are looked at.
struct TableRoom {
    /// Its number, if its rows can be named.
    number: Option<usize>,
    /// The widths of the columns of its grid.
    columns: Vec<i32>,
    /// The room around it.
    avail: i32,
    sides: (i32, i32),
}

impl Ground {
    fn of(mut document: Element, around: Around) -> Self {
        let mut out = Self {
            sections: Vec::new(),
            headers: Vec::new(),
            footers: Vec::new(),
            bookmarks: BTreeMap::new(),
            controls: BTreeMap::new(),
            cells: BTreeMap::new(),
            tables: BTreeMap::new(),
            info: around.info,
            marks: marks_of(&document),
            data: around.data,
            notes: Vec::new(),
        };
        crate::places::mark(&mut document);
        out.walk(&document, Area::Document);
        let pages: Vec<PageSetup> = out.sections.iter().map(|(_, page)| page.clone()).collect();
        // The last section holds everything behind the others.
        if let Some(last) = out.sections.last_mut() {
            last.0 = usize::MAX;
        }
        for (mut root, section) in around.margins {
            crate::places::mark(&mut root);
            let page = section.and_then(|i| pages.get(i)).or(pages.last());
            let page = page.cloned().unwrap_or_default();
            let area = if root.name == "w:ftr" {
                out.footers.push(page);
                Area::Footer(out.footers.len() - 1)
            } else {
                out.headers.push(page);
                Area::Header(out.headers.len() - 1)
            };
            out.walk(&root, area);
        }
        out
    }

    /// Looks for the places in a part whose blocks are numbered.
    fn walk(&mut self, root: &Element, area: Area) {
        use std::rc::Rc;
        /// An element with the room and the table it stands in.
        type Open<'e> = (&'e Element, Option<i32>, Option<Rc<TableRoom>>);
        let mut block = 0usize;
        // The room of cells that are still to come, by where they are.
        let mut rooms: BTreeMap<*const Element, i32> = BTreeMap::new();
        // A content control around blocks starts before the first of them.
        let mut stack: Vec<Open> = vec![(root, None, None)];
        while let Some((e, mut width, mut table)) = stack.pop() {
            if let Some(n) = crate::places::number_of(e) {
                block = n;
            }
            match e.name.as_str() {
                "w:sectPr" => {
                    self.sections.push((block, page_setup(e)));
                    continue;
                }
                "w:tbl" => {
                    let columns = e.child("w:tblGrid").map(|g| {
                        g.elements()
                            .filter(|c| c.name == "w:gridCol")
                            .map(|c| twips(c, "w:w").unwrap_or(0).max(0))
                            .collect()
                    });
                    let sides = e.child("w:tblPr").and_then(|p| p.child("w:tblCellMar"));
                    let number = e.attr(crate::places::TABLE).and_then(|n| n.parse().ok());
                    if let Some(number) = number {
                        self.tables.insert((area, number), block);
                    }
                    table = Some(Rc::new(TableRoom {
                        number,
                        columns: columns.unwrap_or_default(),
                        avail: width.unwrap_or(9000),
                        // What Word gives cells that say nothing.
                        sides: cell_sides(sides, (108, 108)),
                    }));
                }
                "w:tr" => {
                    if let Some(table) = &table {
                        let mut cells = Vec::new();
                        crate::places::cells(e, &mut cells);
                        let all = cell_rooms(table, e, &cells);
                        for (cell, room) in cells.iter().zip(&all) {
                            rooms.insert(std::ptr::from_ref(*cell), *room);
                        }
                        let row = e.attr(crate::places::ROW).and_then(|n| n.parse().ok());
                        if let (Some(number), Some(row)) = (table.number, row) {
                            self.cells.insert((area, number, row), all);
                        }
                    }
                }
                "w:tc" => {
                    if let Some(room) = rooms.remove(&std::ptr::from_ref(e)) {
                        width = Some(room);
                    }
                }
                "w:footnoteReference" | "w:endnoteReference" if area == Area::Document => {
                    self.notes.push((block, e.name == "w:endnoteReference"));
                }
                "wps:wsp" => width = box_width(e).or(width),
                "w:bookmarkStart" => {
                    if let Some(name) = e.attr("w:name") {
                        self.bookmarks.entry(name.to_owned()).or_insert(Spot {
                            area,
                            block,
                            width,
                        });
                    }
                }
                "w:sdtPr" => {
                    // In a table the number is that of the table.
                    let block = if width.is_some() { block } else { block + 1 };
                    for key in ["w:tag", "w:alias"] {
                        if let Some(name) = e.child(key).and_then(|c| c.attr("w:val")) {
                            self.controls.entry(name.to_owned()).or_insert(Spot {
                                area,
                                block,
                                width,
                            });
                        }
                    }
                }
                _ => {}
            }
            let kids: Vec<&Element> = e.elements().collect();
            stack.extend(kids.into_iter().rev().map(|k| (k, width, table.clone())));
        }
    }

    /// How many works the lists of literature in the file have, if they are
    /// numbered.
    pub fn works(&self) -> usize {
        let entries = || {
            self.marks
                .iter()
                .filter(|(name, _)| name.starts_with("_Bib"))
        };
        let most = entries().count();
        let number = |text: &str| -> Option<usize> {
            let text = text.trim_start_matches(['[', '(', ' ']);
            let digits = text.bytes().take_while(u8::is_ascii_digit).count();
            text[..digits].parse().ok()
        };
        let numbers = entries().filter_map(|(_, text)| number(text));
        numbers.filter(|n| *n <= most).max().unwrap_or(0)
    }

    /// How many footnotes and endnotes stand in front of a place.
    pub fn notes_before(&self, at: (Area, usize)) -> [usize; 2] {
        let mut out = [0; 2];
        for (_, end) in self
            .notes
            .iter()
            .filter(|(b, _)| *b < at.1 && at.0 == Area::Document)
        {
            out[usize::from(*end)] += 1;
        }
        out
    }

    /// The part and the block a step puts something in front of.
    pub fn place(&self, step: &crate::places::Step) -> (Area, usize) {
        let spot = self.spot(step);
        (spot.area, spot.block)
    }

    fn spot(&self, step: &crate::places::Step) -> Spot {
        use crate::places::{Anchor as A, Step};
        let (area, step) = match step {
            Step::In(part, step) => {
                let at = part.number.unwrap_or(1).saturating_sub(1);
                let area = if part.footer {
                    Area::Footer(at)
                } else {
                    Area::Header(at)
                };
                (area, &**step)
            }
            _ => (Area::Document, step),
        };
        let end = Spot {
            area,
            block: usize::MAX,
            width: None,
        };
        match step {
            Step::Insert { anchor, .. } => match anchor {
                A::After(None) => end,
                // Behind the last block of a section the next one begins.
                A::After(Some(n)) => Spot {
                    block: n.saturating_add(1),
                    ..end
                },
                A::Block(n) => Spot { block: *n, ..end },
                A::Cell(table, row, cell) => Spot {
                    block: self
                        .tables
                        .get(&(area, *table))
                        .copied()
                        .unwrap_or(usize::MAX),
                    width: self
                        .cells
                        .get(&(area, *table, *row))
                        .and_then(|all| all.get(cell.saturating_sub(1)).copied()),
                    ..end
                },
                A::Bookmark(name) => self.bookmarks.get(name).copied().unwrap_or(end),
                A::Control(name) => self.controls.get(name).copied().unwrap_or(end),
            },
            _ => end,
        }
    }

    /// The room for what a step puts into the file.
    pub fn room(&self, step: &crate::places::Step) -> Room {
        let spot = self.spot(step);
        let page = match spot.area {
            Area::Document => self
                .sections
                .iter()
                .find(|(last, _)| spot.block <= *last)
                .map(|(_, page)| page),
            Area::Header(i) => self.headers.get(i),
            Area::Footer(i) => self.footers.get(i),
        };
        let mut page = page
            .cloned()
            .filter(PageSetup::has_room)
            .unwrap_or_default();
        let margin = match spot.area {
            Area::Document => None,
            Area::Header(_) => Some(true),
            Area::Footer(_) => Some(false),
        };
        if margin.is_some() {
            page.columns = None;
        }
        Room {
            page,
            // Word makes a cell wider for what does not fit.
            cell: spot.width.map(|w| w.max(720)),
            margin,
        }
    }
}

fn twips(e: &Element, key: &str) -> Option<i32> {
    let v: f64 = e.attr(key)?.trim().parse().ok()?;
    (v.is_finite() && v.abs() <= 40_000.0).then_some(v.round() as i32)
}

fn size(e: &Element, key: &str) -> Option<Size> {
    twips(e, key).map(|t| Size(Length::pt(f64::from(t) / 20.0)))
}

/// Reads what a `w:sectPr` says about the page.
fn page_setup(sect: &Element) -> PageSetup {
    let mut page = PageSetup::default();
    if let Some(sz) = sect.child("w:pgSz") {
        let (w, h) = (twips(sz, "w:w"), twips(sz, "w:h"));
        if let (Some(w), Some(h)) = (w, h)
            && (144..=31_680).contains(&w)
            && (144..=31_680).contains(&h)
        {
            page.width = Some(Size(Length::pt(f64::from(w) / 20.0)));
            page.height = Some(Size(Length::pt(f64::from(h) / 20.0)));
        }
    }
    if let Some(m) = sect.child("w:pgMar") {
        let side = |key: &str| size(m, key).filter(|s| s.0.0 >= 0.0);
        if let (Some(left), Some(right), Some(top), Some(bottom)) = (
            side("w:left"),
            side("w:right"),
            // A negative margin means "exactly"; its amount is the margin.
            twips(m, "w:top").map(|t| Size(Length::pt(f64::from(t.abs()) / 20.0))),
            twips(m, "w:bottom").map(|t| Size(Length::pt(f64::from(t.abs()) / 20.0))),
        ) {
            page.margin = Some(Sides {
                left,
                top,
                right,
                bottom,
            });
        }
        page.header_distance = side("w:header");
        page.footer_distance = side("w:footer");
        page.gutter = side("w:gutter").filter(|g| g.0.0 > 0.0);
    }
    if let Some(cols) = sect.child("w:cols") {
        let own: Vec<&Element> = cols.elements().filter(|c| c.name == "w:col").collect();
        let alike = cols.attr("w:equalWidth").is_none_or(|v| !off(v));
        let n = cols
            .attr("w:num")
            .and_then(|n| n.parse::<u8>().ok())
            .filter(|n| (2..=45).contains(n));
        if !alike && (2..=45).contains(&own.len()) {
            let widths: Option<Vec<ColumnWidth>> = own
                .iter()
                .map(|c| {
                    size(c, "w:w")
                        .filter(|s| s.0.0 >= 36.0)
                        .map(ColumnWidth::Fixed)
                })
                .collect();
            page.columns = widths.map(|widths| PageColumns {
                count: widths.len() as u8,
                widths,
                gaps: own
                    .iter()
                    .map(|c| twips(c, "w:space").unwrap_or(0).max(0))
                    .collect(),
            });
        } else if let Some(n) = n {
            page.columns = Some(PageColumns::alike(n));
            page.column_gutter = size(cols, "w:space").filter(|s| s.0.0 >= 0.0);
        }
        if page.columns.is_some() && cols.attr("w:sep").is_some_and(|v| !off(v)) {
            page.column_rule = Some(true);
        }
    }
    page
}

/// Whether a value says no.
fn off(value: &str) -> bool {
    matches!(value, "0" | "false" | "off")
}

/// What a section says about its pages besides their size and columns, with
/// the attributes that are taken over. None of them names another part.
const KEPT: &[(&str, &[&str])] = &[
    ("w:pgBorders", &["w:zOrder", "w:display", "w:offsetFrom"]),
    (
        "w:lnNumType",
        &["w:countBy", "w:start", "w:distance", "w:restart"],
    ),
    (
        "w:pgNumType",
        &["w:fmt", "w:start", "w:chapStyle", "w:chapSep"],
    ),
    ("w:vAlign", &["w:val"]),
    ("w:textDirection", &["w:val"]),
    ("w:bidi", &["w:val"]),
    ("w:rtlGutter", &["w:val"]),
    ("w:docGrid", &["w:type", "w:linePitch", "w:charSpace"]),
];

/// A copy of an element with no more than these attributes, and of these
/// only values made of letters, digits and `-`. `None` if one is something
/// else.
fn plain_copy(e: &Element, allowed: &[&str]) -> Option<Element> {
    let mut out = Element {
        name: e.name.clone(),
        ..Element::default()
    };
    for (key, value) in &e.attrs {
        if allowed.contains(&key.as_str()) {
            let plain = !value.is_empty()
                && value.len() <= 40
                && value
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-');
            if !plain {
                return None;
            }
            out.attrs.push((key.clone(), value.clone()));
        }
    }
    Some(out)
}

/// What [`KEPT`] names, out of a `w:sectPr`.
fn kept_setup(sect: &Element) -> Vec<Element> {
    KEPT.iter()
        .filter_map(|(name, allowed)| {
            let found = sect.child(name)?;
            let mut copy = plain_copy(found, allowed)?;
            if *name == "w:pgBorders" {
                for side in ["w:top", "w:left", "w:bottom", "w:right"] {
                    let line = found.child(side).and_then(|line| {
                        plain_copy(
                            line,
                            &[
                                "w:val",
                                "w:sz",
                                "w:space",
                                "w:color",
                                "w:themeColor",
                                "w:themeTint",
                                "w:themeShade",
                                "w:shadow",
                                "w:frame",
                            ],
                        )
                    });
                    // Word's own border of pictures has a name; one drawn
                    // from a picture of the file is named "custom".
                    if let Some(line) = line.filter(|l| l.attr("w:val") != Some("custom")) {
                        copy.children.push(Node::Element(line));
                    }
                }
                if copy.children.is_empty() {
                    return None;
                }
            }
            Some(copy)
        })
        .collect()
}

impl Template {
    /// Reads a template from the bytes of a DOCX or DOTX file. Besides the
    /// last section, only the `wanted` ones can be used: the headers and
    /// footers of the others are not read.
    pub fn open(
        data: &[u8],
        wanted: &BTreeSet<u32>,
        deadline: Option<std::time::Instant>,
    ) -> Result<Self, String> {
        Ok(Self::read(data, Some((wanted, deadline)))?.0)
    }

    /// Reads a file that new content is to be written into: what the
    /// content can name, and where in the file it will stand.
    pub(crate) fn of_file(data: &[u8]) -> Result<(Self, Ground), String> {
        let (template, document, around) = Self::read(data, None)?;
        Ok((template, Ground::of(document, around)))
    }

    /// Reads a template. Without `sections`, the numbers of those that are
    /// used, its headers, footers and the pictures of its theme are left
    /// out, and its settings.
    fn read(
        data: &[u8],
        sections: Option<(&BTreeSet<u32>, Option<std::time::Instant>)>,
    ) -> Result<(Self, Element, Around), String> {
        let margins = sections.is_some();
        let deadline = sections.and_then(|(_, deadline)| deadline);
        let wanted = sections.map(|(wanted, _)| wanted);
        if margins && data.len() > MAX_TEMPLATE_BYTES {
            return Err(format!(
                "the template has {} bytes; the limit is {MAX_TEMPLATE_BYTES}",
                data.len()
            ));
        }
        if data.starts_with(&[0xD0, 0xCF, 0x11, 0xE0]) {
            return Err(
                "the template is an old Word file (.doc or .dot) or is encrypted with a password; take the encryption off with its password first (--password-file on the command line), or save it as .docx or .dotx without one"
                    .into(),
            );
        }
        let entries = zip::read(
            data,
            ZipLimits {
                max_entries: 5000,
                max_entry_bytes: 48 << 20,
                max_total_bytes: 192 << 20,
            },
        )
        .map_err(|e| format!("the template cannot be read: {e}"))?;
        let mut files: BTreeMap<String, Vec<u8>> =
            entries.into_iter().map(|e| (e.name, e.data)).collect();
        crate::usual::settle(&mut files, limits());
        let parse = |name: &str| -> Result<Option<Element>, String> {
            match files.get(name) {
                None => Ok(None),
                Some(data)
                    if data.starts_with(&[0xFF, 0xFE]) || data.starts_with(&[0xFE, 0xFF]) =>
                {
                    Err(format!(
                        "the template cannot be read: {name} is stored as UTF-16; open the template in Word and save it again"
                    ))
                }
                Some(data) => xml::parse_bytes(data, limits())
                    .map(Some)
                    .map_err(|e| format!("the template cannot be read: {name}: {e}")),
            }
        };
        let not_word = || "the template is not a Word document (.docx or .dotx)".to_owned();
        let main = rels_of(&files, "")?
            .into_iter()
            .find(|r| r.kind.ends_with(REL_DOCUMENT) && !r.external)
            .and_then(|r| resolve("", &r.target))
            .ok_or_else(not_word)?;
        let document = parse(&main)?.ok_or_else(not_word)?;
        if document.name != "w:document" {
            return Err(not_word());
        }
        let main_rels = rels_of(&files, &main)?;
        let part_of = |ending: &str| -> Option<String> {
            main_rels
                .iter()
                .find(|r| r.kind.ends_with(ending) && !r.external)
                .and_then(|r| resolve(&main, &r.target))
        };

        let mut out = Self::default();
        // The pictures that were taken already, by the name of their part.
        let mut seen = Seen::new();

        // The styles: the built-in ones get the identifiers Hieratic
        // uses, whatever the language of the Word that wrote the file.
        let mut renames: BTreeMap<String, String> = BTreeMap::new();
        let mut lists: Vec<(String, String, Option<String>)> = Vec::new();
        if let Some(name) = part_of("/styles")
            && let Some(mut styles) = parse(&name)?
        {
            expect_root(&styles, "w:styles", "the styles")?;
            keep_looks(&mut styles);
            // A style can have several names; the first is the one Word
            // goes by.
            let first_name = |e: &Element| -> String {
                e.child("w:name")
                    .and_then(|n| n.attr("w:val"))
                    .and_then(|n| n.split(',').next())
                    .unwrap_or_default()
                    .trim()
                    .to_owned()
            };
            // A style without an identifier cannot be named, and of two
            // with one identifier or one name Word takes the first.
            {
                let mut ids: BTreeSet<String> = BTreeSet::new();
                let mut names: BTreeSet<String> = BTreeSet::new();
                styles.children.retain(|n| {
                    let Node::Element(e) = n else { return true };
                    if e.name != "w:style" {
                        return true;
                    }
                    let id = e.attr("w:styleId").unwrap_or_default();
                    let name = first_name(e).to_lowercase();
                    !id.is_empty()
                        && ids.insert(id.to_owned())
                        && (name.is_empty() || names.insert(name))
                });
            }
            let found: Vec<(String, String, String)> = styles
                .elements()
                .filter(|e| e.name == "w:style")
                .map(|e| {
                    (
                        e.attr("w:styleId").unwrap_or_default().to_owned(),
                        first_name(e),
                        e.attr("w:type").unwrap_or("paragraph").to_owned(),
                    )
                })
                .collect();
            if found.len() > MAX_TEMPLATE_STYLES {
                return Err(format!(
                    "the template has more than {MAX_TEMPLATE_STYLES} styles"
                ));
            }
            // The styles Hieratic writes under identifiers of its own:
            // identifier, name and kind.
            let mut own: Vec<(String, String, &str)> = BUILTIN_STYLES
                .iter()
                .map(|(_, id, name, kind)| {
                    let kind = match kind {
                        StyleKind::Paragraph => "paragraph",
                        StyleKind::Character => "character",
                        StyleKind::Table => "table",
                        StyleKind::List => "numbering",
                    };
                    ((*id).to_owned(), (*name).to_owned(), kind)
                })
                .collect();
            for ((name, id), kind) in BASE_STYLES.iter().zip(["character", "table", "numbering"]) {
                own.push(((*id).to_owned(), (*name).to_owned(), kind));
            }
            for level in 1..=9 {
                own.push((
                    format!("Heading{level}Unlisted"),
                    format!("Heading {level} Unlisted"),
                    "paragraph",
                ));
            }
            // Which style of the template is which of those: the first
            // with the name and the kind.
            let mut claims: BTreeMap<&str, usize> = BTreeMap::new();
            for (i, (_, name, kind)) in found.iter().enumerate() {
                if let Some((id, ..)) = own
                    .iter()
                    .find(|(_, n, k)| n.eq_ignore_ascii_case(name) && k == kind)
                {
                    claims.entry(id.as_str()).or_insert(i);
                }
            }
            let mut taken: BTreeSet<String> = found
                .iter()
                .map(|(id, ..)| id.clone())
                .chain(own.iter().map(|(id, ..)| id.clone()))
                .collect();
            let mut fresh = 0u32;
            let mut first_with: BTreeSet<&str> = BTreeSet::new();
            for (i, (id, ..)) in found.iter().enumerate() {
                // Of two styles with one identifier the first counts.
                if !first_with.insert(id.as_str()) {
                    continue;
                }
                let wanted = claims.iter().find(|(_, at)| **at == i).map(|(id, _)| *id);
                let new = match wanted {
                    Some(wanted) => wanted.to_owned(),
                    // Another style sits on an identifier Hieratic
                    // writes: it moves away.
                    None if own.iter().any(|(o, ..)| o == id) => loop {
                        fresh += 1;
                        let candidate = format!("Template{fresh}");
                        if taken.insert(candidate.clone()) {
                            break candidate;
                        }
                    },
                    None => continue,
                };
                if new != *id {
                    renames.insert(id.clone(), new);
                }
            }
            rename_styles(&mut styles, &renames);
            // A style of another kind that has the name of a style
            // Hieratic writes gets a name of its own: two styles cannot
            // share one.
            for e in &mut styles.children {
                let Node::Element(e) = e else { continue };
                if e.name != "w:style" {
                    continue;
                }
                let name = first_name(e);
                let kind = e.attr("w:type").unwrap_or("paragraph").to_owned();
                let squats = own
                    .iter()
                    .any(|(_, n, k)| n.eq_ignore_ascii_case(&name) && *k != kind);
                if squats {
                    for child in &mut e.children {
                        if let Node::Element(c) = child
                            && c.name == "w:name"
                        {
                            for (k, v) in &mut c.attrs {
                                if k == "w:val" {
                                    *v = format!("{name} (template)");
                                }
                            }
                        }
                    }
                }
            }
            for e in styles.elements().filter(|e| e.name == "w:style") {
                let id = e.attr("w:styleId").unwrap_or_default().to_owned();
                let name = first_name(e);
                if id.is_empty() || !out.style_ids.insert(id.clone()) {
                    continue;
                }
                if e.attr("w:default")
                    .is_some_and(|v| !matches!(v, "0" | "false" | "off"))
                {
                    out.default_kinds
                        .insert(e.attr("w:type").unwrap_or("paragraph").to_owned());
                }
                let kind = match e.attr("w:type") {
                    Some("character") => StyleKind::Character,
                    Some("table") => StyleKind::Table,
                    Some("numbering") => StyleKind::List,
                    _ => StyleKind::Paragraph,
                };
                // A name with signs that cannot be seen is not one to
                // write in JSON, or to print.
                if !name.is_empty()
                    && name.chars().count() <= 255
                    && !name
                        .chars()
                        .any(|c| c.is_control() || crate::model::hidden_sign(c))
                    && out.lower_names.insert(name.to_lowercase())
                {
                    if kind == StyleKind::List {
                        let list = e
                            .child("w:pPr")
                            .and_then(|p| p.child("w:numPr"))
                            .and_then(|p| p.child("w:numId"))
                            .and_then(|n| n.attr("w:val"));
                        lists.push((name, id, list.map(str::to_owned)));
                    } else {
                        out.style_names.insert(name, (id, kind));
                    }
                }
            }
            out.styles = Some(styles);
        }

        if let Some(name) = part_of("/numbering")
            && let Some(mut numbering) = parse(&name)?
        {
            expect_root(&numbering, "w:numbering", "the lists")?;
            // Bullets drawn from pictures are written anew: the file says
            // with them much that is not needed. One that cannot be taken
            // falls back to its sign, and in a file that is changed they are
            // there already.
            let bullets = if margins {
                out.picture_bullets(&files, &name, &numbering, &mut seen)
            } else {
                Vec::new()
            };
            let known: BTreeSet<u16> = if margins {
                bullets.iter().map(|(n, _)| *n).collect()
            } else {
                let all = numbering.descendants("w:numPicBullet");
                all.into_iter().filter_map(bullet_number).collect()
            };
            keep_looks(&mut numbering);
            each_mut(&mut numbering, &mut |e| {
                for n in &mut e.children {
                    if let Node::Element(c) = n
                        && c.name == "w:lvlPicBulletId"
                    {
                        let number = c.attr("w:val").and_then(|v| v.trim().parse().ok());
                        let number = number.filter(|n| known.contains(n));
                        c.attrs = number
                            .map(|n: u16| ("w:val".to_owned(), n.to_string()))
                            .into_iter()
                            .collect();
                    }
                }
                e.children.retain(|n| {
                    !matches!(n, Node::Element(c) if c.name == "w:lvlPicBulletId"
                        && c.attrs.is_empty())
                });
            });
            if !bullets.is_empty() {
                for (prefix, uri) in BULLET_PREFIXES {
                    let key = format!("xmlns:{prefix}");
                    if numbering.attr(&key).is_none() {
                        numbering.attrs.push((key, (*uri).to_owned()));
                    }
                }
                let bullets = bullets.into_iter().map(|(_, e)| Node::Element(e));
                numbering.children.splice(0..0, bullets);
            }
            rename_styles(&mut numbering, &renames);
            let top = |element: &str, key: &str| {
                numbering
                    .elements()
                    .filter(|e| e.name == element)
                    .filter_map(|e| e.attr(key)?.trim().parse::<u32>().ok())
                    .max()
                    .unwrap_or(0)
            };
            out.numbering_top = (
                top("w:abstractNum", "w:abstractNumId"),
                top("w:num", "w:numId"),
            );
            if out.numbering_top.0 > 1_000_000 || out.numbering_top.1 > 1_000_000 {
                return Err("the numbering of the template uses numbers that are too large".into());
            }
            for (name, id, list) in lists {
                if let Some(list) = list_style(&numbering, &id, list.as_deref()) {
                    out.style_names.insert(name.clone(), (id, StyleKind::List));
                    out.lists.insert(name, list);
                }
            }
            out.numbering = Some(numbering);
        }

        if let Some(name) = part_of("/fontTable")
            && let Some(mut fonts) = parse(&name)?
        {
            expect_root(&fonts, "w:fonts", "the fonts")?;
            // A file that is changed keeps its own.
            if margins {
                out.stored_fonts = stored_fonts(&files, &name, &fonts, deadline);
            }
            // They are written anew: without them the table points at
            // nothing.
            each_mut(&mut fonts, &mut |e| {
                e.children
                    .retain(|n| !matches!(n, Node::Element(c) if c.name.starts_with("w:embed")));
            });
            fonts.attrs.retain(|(k, _)| k == "xmlns:w");
            let mut plain = true;
            each(&fonts, |e| {
                plain &= e.name.starts_with("w:")
                    && e.attrs
                        .iter()
                        .all(|(k, _)| k.starts_with("w:") || k == "xmlns:w");
                Ok(())
            })?;
            if plain {
                out.fonts = Some(fonts);
            }
        }

        if let Some(name) = part_of("/settings")
            && let Some(mut settings) = parse(&name)?
            && settings.name == "w:settings"
            && settings.attr("xmlns:w") == Some(W)
            && usual_prefixes(&settings)
        {
            rename_styles(&mut settings, &renames);
            out.even_pages = settings.child("w:evenAndOddHeaders").is_some_and(on);
            out.settings = Some(settings);
        }

        if let Some(name) = part_of("/theme")
            && let Some(theme) = parse(&name)?
        {
            expect_root(&theme, "a:theme", "the colours and fonts")?;
            out.theme_model = theme_model(&theme);
            if !margins {
                let around = Around::of(&files, &main, &main_rels, &document, info_of(&files));
                return Ok((out, document, around));
            }
            let links = out.links(&files, &name, "the theme", false, 0, &mut seen)?;
            check_uses(&theme, &links, "the theme")?;
            let mut text = String::from(xml::DECLARATION);
            theme.write(&mut text);
            out.theme = Some((text, links));
        }

        if !margins {
            let around = Around::of(&files, &main, &main_rels, &document, info_of(&files));
            return Ok((out, document, around));
        }

        // The page: that of the last section, which is the one new text
        // in Word would be written in, unless another is asked for. A
        // section that names no header has the one of the section before it.
        let mut sections: Vec<&Element> = Vec::new();
        if let Some(body) = document.child("w:body") {
            let mut stack = vec![body];
            while let Some(e) = stack.pop() {
                if e.name == "w:sectPr" {
                    sections.push(e);
                    continue;
                }
                let kids: Vec<&Element> = e.elements().collect();
                stack.extend(kids.into_iter().rev());
            }
        }
        // What each section shows, by the names of the parts.
        let mut slots: Slots<String> = BTreeMap::new();
        let mut shown: Vec<(TemplateSection, Slots<String>)> = Vec::new();
        let count = sections.len();
        for (i, sect) in sections.into_iter().enumerate() {
            let mut here: BTreeSet<(bool, Pages)> = BTreeSet::new();
            for reference in sect.elements() {
                let header = match reference.name.as_str() {
                    "w:headerReference" => true,
                    "w:footerReference" => false,
                    _ => continue,
                };
                let pages = match reference.attr("w:type") {
                    Some("first") => Pages::First,
                    Some("even") => Pages::Even,
                    _ => Pages::Usual,
                };
                // Of two for the same pages in one section the first
                // counts.
                if !here.insert((header, pages)) {
                    continue;
                }
                let id = reference.attr("r:id").unwrap_or_default();
                let part = main_rels
                    .iter()
                    .find(|r| r.id == id && !r.external)
                    .and_then(|r| resolve(&main, &r.target))
                    .filter(|part| files.contains_key(part));
                match part {
                    Some(part) => slots.insert((header, pages), part),
                    None => slots.remove(&(header, pages)),
                };
            }
            if i < MAX_TEMPLATE_SECTIONS || i + 1 == count {
                let section = TemplateSection {
                    page: page_setup(sect),
                    kept: kept_setup(sect),
                    title_page: sect.child("w:titlePg").is_some_and(on),
                    ..TemplateSection::default()
                };
                shown.push((section, slots.clone()));
            }
        }
        // The last section first: it is the one that is used if nothing is
        // said, so it must fit. What is wrong with another one counts when
        // that one is asked for.
        let mut next_id = FIRST_TEMPLATE_ID;
        let mut read: BTreeMap<(bool, String), Result<usize, String>> = BTreeMap::new();
        let mut done: Vec<TemplateSection> = Vec::new();
        let mut bytes = 0usize;
        let places = shown.len();
        for (i, (mut section, slots)) in shown.into_iter().rev().enumerate() {
            let number = places - i;
            let used = i == 0
                || wanted.is_some_and(|w| u32::try_from(number).is_ok_and(|n| w.contains(&n)));
            if !used {
                section.fault = Some("it was not read, since nothing named it".into());
                done.push(section);
                continue;
            }
            for ((header, pages), part) in slots {
                let key = (header, part);
                if !read.contains_key(&key) {
                    bytes = bytes.saturating_add(files.get(&key.1).map_or(0, Vec::len));
                    let found = if late(deadline) {
                        Err("reading the template takes too long".into())
                    } else if read.len() >= MAX_MARGIN_PARTS {
                        Err(format!(
                            "the sections that are used have more than {MAX_MARGIN_PARTS} headers and footers"
                        ))
                    } else if bytes > MAX_MARGIN_BYTES {
                        Err(format!(
                            "the headers and footers that are used have more than {MAX_MARGIN_BYTES} bytes"
                        ))
                    } else {
                        parse(&key.1).and_then(|root| {
                            let root = root.unwrap_or_default();
                            out.take_margin(
                                &files,
                                &key.1,
                                header,
                                root,
                                &renames,
                                &mut next_id,
                                &mut seen,
                            )
                        })
                    };
                    read.insert(key.clone(), found);
                }
                match &read[&key] {
                    Ok(index) => {
                        section.margins.insert((header, pages), *index);
                    }
                    Err(message) if i == 0 => return Err(message.clone()),
                    Err(message) => section.fault = Some(message.clone()),
                }
            }
            done.push(section);
        }
        done.reverse();
        out.section_count = count;
        if let Some(last) = done.last() {
            out.last = last.clone();
        }
        done.truncate(MAX_TEMPLATE_SECTIONS);
        out.sections = done;
        Ok((out, document, Around::default()))
    }

    /// The size of letters of one of them.
    pub fn letters_of(&self, name: &str) -> Option<f64> {
        self.letters().get(name).copied()
    }

    /// The sizes of letters its styles of paragraphs have, by the names used
    /// in JSON, also those they build on.
    pub fn letters<'a>(&'a self) -> BTreeMap<String, f64> {
        let Some(root) = &self.styles else {
            return BTreeMap::new();
        };
        let size = |e: &Element| -> Option<f64> {
            let said = e.child("w:rPr")?.child("w:sz")?.attr("w:val")?;
            // Word writes whole half points, and no more than these.
            let half = said
                .parse::<u16>()
                .ok()
                .filter(|h| (1..=3276).contains(h))?;
            // Nothing larger can be said in the document, so where content
            // grows or moves, a larger size of a template counts as the most.
            Some((f64::from(half) / 2.0).min(1584.0))
        };
        let usual = root
            .child("w:docDefaults")
            .and_then(|d| d.child("w:rPrDefault"))
            .and_then(size);
        let mut all = BTreeMap::new();
        for e in root.elements().filter(|e| e.name == "w:style") {
            if let Some(id) = e.attr("w:styleId") {
                let base = e.child("w:basedOn").and_then(|b| b.attr("w:val"));
                all.insert(id, (size(e), base));
            }
        }
        // Without a word Word writes in this size.
        let usual = usual.unwrap_or(10.0);
        let mut known: BTreeMap<&str, f64> = BTreeMap::new();
        let mut of = |id: &'a str| -> Option<f64> {
            all.get(id)?;
            let mut chain = Vec::new();
            let mut next = Some(id);
            let mut found = usual;
            while let Some(id) = next {
                if let Some(size) = known.get(id) {
                    found = *size;
                    break;
                }
                // A style that builds on itself ends here.
                known.insert(id, usual);
                chain.push(id);
                let (own, base) = all.get(id).copied().unwrap_or((None, None));
                if let Some(own) = own {
                    found = own;
                    break;
                }
                next = base;
            }
            known.extend(chain.into_iter().map(|id| (id, found)));
            Some(found)
        };
        let own = BUILTIN_STYLES.iter().map(|(key, id, ..)| (*key, *id));
        let named = self.style_names.iter();
        let named = named.filter(|(_, (_, kind))| *kind == StyleKind::Paragraph);
        own.chain(named.map(|(name, (id, _))| (&**name, &**id)))
            .filter_map(|(name, id)| Some((name.to_owned(), of(id)?)))
            .collect()
    }

    /// One of the settings that are taken over, as XML, if the template
    /// has it and it says nothing but how text is set.
    pub fn setting(&self, name: &str) -> Option<String> {
        if !SETTINGS.contains(&name) {
            return None;
        }
        let e = self.settings.as_ref()?.child(name)?;
        let mut plain = true;
        let mut count = 0usize;
        each(e, |e| {
            count += 1;
            plain &= e.name.starts_with("w:")
                && e.attrs.iter().all(|(k, v)| {
                    k.starts_with("w:") && v.len() <= 200 && !v.chars().any(char::is_control)
                });
            Ok(())
        })
        .ok()?;
        plain &= count <= 500;
        plain.then(|| {
            let mut out = String::new();
            e.write(&mut out);
            out
        })
    }

    /// The language the text of the template is in, if it says one.
    pub fn language(&self) -> Option<String> {
        let lang = self
            .styles
            .as_ref()?
            .child("w:docDefaults")?
            .child("w:rPrDefault")?
            .child("w:rPr")?
            .child("w:lang")?
            .attr("w:val")?;
        (lang.len() <= 35 && lang.chars().all(|c| c.is_ascii_alphanumeric() || c == '-'))
            .then(|| lang.to_owned())
    }

    /// Whether the template says which version of Word its layout is
    /// for.
    pub fn has_compat_mode(&self) -> bool {
        self.settings
            .as_ref()
            .and_then(|s| s.child("w:compat"))
            .is_some_and(|compat| {
                compat.elements().any(|e| {
                    e.name == "w:compatSetting"
                        && e.attr("w:name") == Some("compatibilityMode")
                        && e.attr("w:uri") == Some("http://schemas.microsoft.com/office/word")
                        && e.attr("w:val").is_some_and(|v| v.parse::<u8>().is_ok())
                })
            })
    }

    /// A section by its number, beginning with 1, or the last one.
    pub fn section(&self, number: Option<u32>) -> &TemplateSection {
        number
            .and_then(|n| self.sections.get((n as usize).checked_sub(1)?))
            .unwrap_or(&self.last)
    }

    /// What is wrong with the number of a section, if anything is.
    pub fn section_fault(&self, number: u32) -> Option<String> {
        let place = (number as usize).checked_sub(1);
        match place.and_then(|i| self.sections.get(i)) {
            Some(section) => section
                .fault
                .as_ref()
                .map(|fault| format!("section {number} of the template cannot be used: {fault}")),
            None if place.is_some_and(|i| i < self.section_count) => Some(format!(
                "only the first {MAX_TEMPLATE_SECTIONS} sections of a template can be named"
            )),
            None => Some(match self.section_count {
                0 => "the template has no sections".to_owned(),
                1 => "the template has only one section".to_owned(),
                n => format!("the template has {n} sections, counted from 1"),
            }),
        }
    }

    /// Takes over a header or footer: its place among those that were.
    #[allow(clippy::too_many_arguments)]
    fn take_margin(
        &mut self,
        files: &BTreeMap<String, Vec<u8>>,
        part: &str,
        header: bool,
        mut root: Element,
        renames: &BTreeMap<String, String>,
        next_id: &mut u32,
        seen: &mut Seen,
    ) -> Result<usize, String> {
        let what = if header { "a header" } else { "a footer" };
        expect_root(&root, if header { "w:hdr" } else { "w:ftr" }, what)?;
        declare(&mut root, what)?;
        // A part ends with a paragraph.
        if root.elements().next().is_none() {
            root.children.push(Node::Element(Element {
                name: "w:p".into(),
                ..Element::default()
            }));
        }
        as_shown(&mut root);
        check_fields(&root, what)?;
        rename_styles(&mut root, renames);
        renumber(&mut root, next_id);
        free_controls(&mut root);
        drop_packed_copies(&mut root);
        let links = self.links(files, part, what, true, 0, seen)?;
        check_uses(&root, &links, what)?;
        let mut text = String::from(xml::DECLARATION);
        // Where the content starts: behind the first tag, which is the tag
        // of the root written without its content.
        let mut start = String::new();
        Element {
            name: root.name.clone(),
            attrs: root.attrs.clone(),
            ..Element::default()
        }
        .write(&mut start);
        let body_at = text.len() + start.len() - 1;
        root.write(&mut text);
        if text.as_bytes().get(body_at - 1) != Some(&b'>') {
            return Err(format!("{what} of the template cannot be read"));
        }
        self.margins.push(Margin {
            header,
            xml: text,
            body_at,
            links,
        });
        Ok(self.margins.len() - 1)
    }

    /// The pictures a file has as bullets: the number of each, and the element
    /// that brings it into the lists.
    fn picture_bullets(
        &mut self,
        files: &BTreeMap<String, Vec<u8>>,
        part: &str,
        numbering: &Element,
        seen: &mut Seen,
    ) -> Vec<(u16, Element)> {
        let mut out: Vec<(u16, Element)> = Vec::new();
        let rels = rels_of(files, part).unwrap_or_default();
        let all = numbering
            .descendants("w:numPicBullet")
            .into_iter()
            .take(MAX_PICTURE_BULLETS);
        for bullet in all {
            let Some(number) = bullet_number(bullet) else {
                continue;
            };
            if out.iter().any(|(n, _)| *n == number) {
                continue;
            }
            let old = bullet.descendants("v:imagedata");
            let new = bullet.descendants("a:blip");
            let id = old
                .iter()
                .find_map(|e| e.attr("r:id"))
                .or_else(|| new.iter().find_map(|e| e.attr("r:embed")));
            let name = id
                .and_then(|id| rels.iter().find(|r| r.id == id))
                .filter(|r| !r.external && r.kind.ends_with(REL_IMAGE))
                .and_then(|r| resolve(part, &r.target))
                .filter(|name| files.contains_key(name));
            let Some(name) = name else { continue };
            // They are counted apart from the other pictures.
            let before = self.media.len();
            let found = self.medium(files, &name, seen);
            self.bullet_media += self.media.len() - before;
            let Ok(index) = found else { continue };
            // The drawings bullets are written in know no SVG.
            if self.media[index].extension == "svg" {
                continue;
            }
            let (width, height) = bullet_size(bullet);
            let link = format!("rId{}", self.numbering_links.len() + 1);
            let image = element("v:imagedata", &[("r:id", &link), ("o:title", "")], vec![]);
            let shape = element(
                "v:shape",
                &[
                    (
                        "id",
                        &format!("_x0000_i{}", 1025 + self.numbering_links.len()),
                    ),
                    ("style", &format!("width:{width}pt;height:{height}pt")),
                    ("o:bullet", "t"),
                ],
                vec![image],
            );
            let picture = element("w:pict", &[], vec![shape]);
            out.push((
                number,
                element(
                    "w:numPicBullet",
                    &[("w:numPicBulletId", &number.to_string())],
                    vec![picture],
                ),
            ));
            self.numbering_links.push(Link {
                id: link,
                kind: REL_IMAGE.to_owned(),
                target: Target::Media(index),
            });
        }
        out
    }

    /// Takes over a picture, once: its place among those that were.
    fn medium(
        &mut self,
        files: &BTreeMap<String, Vec<u8>>,
        name: &str,
        seen: &mut Seen,
    ) -> Result<usize, String> {
        if let Some(found) = seen.get(name) {
            return found.clone();
        }
        let found = self.new_medium(files, name);
        seen.insert(name.to_owned(), found.clone());
        found
    }

    fn new_medium(
        &mut self,
        files: &BTreeMap<String, Vec<u8>>,
        name: &str,
    ) -> Result<usize, String> {
        let data = files.get(name).ok_or("it is missing")?;
        if data.len() > MAX_MEDIA_BYTES {
            return Err(format!(
                "it has {} bytes; the limit is {MAX_MEDIA_BYTES}",
                data.len()
            ));
        }
        if self.media.len() - self.bullet_media >= MAX_TEMPLATE_MEDIA {
            return Err(format!(
                "it is one of more than {MAX_TEMPLATE_MEDIA} pictures"
            ));
        }
        let (extension, content_type, data) = match windows_picture(data) {
            Some(kind) => {
                let (extension, content_type) = kind?;
                (extension, content_type, data.as_slice().into())
            }
            None => {
                let mut left = crate::convert::ALL_DOTS.saturating_sub(self.dots);
                let ready = crate::picture::ready(data, 30_000, &mut left);
                self.dots = crate::convert::ALL_DOTS - left;
                let ready = ready.map_err(|e| {
                    e.replace("BMP, WebP, TIFF or SVG", "BMP, WebP, TIFF, SVG, EMF or WMF")
                })?;
                let format = ready.info.format;
                (
                    format.extension(),
                    format.content_type(),
                    ready.data.into_owned().into(),
                )
            }
        };
        self.media.push(Media {
            extension,
            content_type,
            data,
        });
        Ok(self.media.len() - 1)
    }

    /// Takes over the relationships of a part: pictures inside the file
    /// and web addresses. Anything else is refused.
    fn links(
        &mut self,
        files: &BTreeMap<String, Vec<u8>>,
        part: &str,
        what: &str,
        web: bool,
        depth: usize,
        seen: &mut Seen,
    ) -> Result<Vec<Link>, String> {
        let mut links = Vec::new();
        let rels = rels_of(files, part)?;
        if rels.len() > MAX_PART_LINKS {
            return Err(format!(
                "{what} of the template has more than {MAX_PART_LINKS} relationships"
            ));
        }
        for rel in rels {
            let valid_id = !rel.id.is_empty()
                && rel.id.len() <= 64
                && rel
                    .id
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '_');
            if !valid_id {
                return Err(format!(
                    "{what} of the template has a relationship with an odd name"
                ));
            }
            let target = if web && rel.kind.ends_with(REL_HYPERLINK) && rel.external {
                if !safe_target(&rel.target) {
                    return Err(format!(
                        "{what} of the template links to an address that is not a web address, an e-mail address or a telephone number"
                    ));
                }
                Target::Address(rel.target.trim().to_owned())
            } else if rel.kind.ends_with(REL_IMAGE) && !rel.external {
                let name = resolve(part, &rel.target)
                    .filter(|name| files.contains_key(name))
                    .ok_or_else(|| format!("a picture of {what} of the template is missing"))?;
                let index = self
                    .medium(files, &name, seen)
                    .map_err(|e| format!("a picture of {what} of the template: {e}"))?;
                Target::Media(index)
            } else if let Some(kind) = part_kind(&rel).filter(|_| !rel.external) {
                match self.part(files, part, &rel, kind, what, depth, seen)? {
                    Some(place) => Target::Part(place),
                    None => continue,
                }
            } else if depth > 0
                && [
                    "/package",
                    "/oleObject",
                    "/externalLink",
                    "/externalLinkPath",
                ]
                .iter()
                .any(|end| rel.kind.ends_with(end))
            {
                // The numbers of a chart that lie in another file: the
                // chart goes on showing those it has.
                continue;
            } else if rel.external {
                return Err(format!(
                    "{what} of the template loads something from outside the file; such templates are not taken"
                ));
            } else {
                return Err(format!(
                    "{what} of the template holds something other than text, pictures, charts and diagrams, such as an embedded object; such templates are not taken"
                ));
            };
            links.push(Link {
                id: rel.id,
                kind: rel.kind,
                target,
            });
        }
        Ok(links)
    }

    /// Takes over a chart, a diagram or a part that belongs to one, once:
    /// its place among those that were. The workbook of a chart that is not
    /// a plain one stays behind.
    #[allow(clippy::too_many_arguments)]
    fn part(
        &mut self,
        files: &BTreeMap<String, Vec<u8>>,
        from: &str,
        rel: &Rel,
        (stem, content_type): (&str, &'static str),
        what: &str,
        depth: usize,
        seen: &mut Seen,
    ) -> Result<Option<usize>, String> {
        let name = resolve(from, &rel.target)
            .filter(|name| files.contains_key(name))
            .ok_or_else(|| format!("a chart or a diagram of {what} of the template is missing"))?;
        if let Some(place) = self.part_places.get(&name) {
            // One place in the file is one kind of thing.
            return match self.parts.get(*place) {
                Some(p) if p.content_type == content_type => Ok(Some(*place)),
                _ => Err(format!("a chart or a diagram of {what} is damaged")),
            };
        }
        let data = &files[&name];
        let book = rel.kind.ends_with("/package");
        if book && depth == 0 {
            return Err(format!(
                "{what} of the template holds an embedded object; such templates are not taken"
            ));
        }
        if book && self.left_books.contains(&name) {
            return Ok(None);
        }
        if book && !plain_workbook(data, &mut self.book_bytes) {
            self.left_books.insert(name);
            return Ok(None);
        }
        let held: usize = self.parts.iter().map(|p| p.data.len()).sum();
        if self.parts.len() >= MAX_TEMPLATE_PARTS
            || depth > 3
            || held.saturating_add(data.len()) > MAX_PARTS_BYTES
        {
            return Err("the headers and footers of the template hold too many or too large charts and diagrams".into());
        }
        let place = self.parts.len();
        let extension = if book { "xlsx" } else { "xml" };
        self.parts.push(Part {
            name: format!("{stem}{}.{extension}", place + 1),
            content_type,
            data: Vec::new(),
            links: Vec::new(),
        });
        self.part_places.insert(name.clone(), place);
        if book {
            self.parts[place].data.clone_from(data);
            return Ok(Some(place));
        }
        let about = format!("a chart or a diagram in {what}");
        let mut root = xml::parse_bytes(data, limits())
            .map_err(|e| format!("{about} of the template cannot be read: {e}"))?;
        let links = self.links(files, &name, &about, true, depth + 1, seen)?;
        // Where the numbers stayed behind, nothing may ask for them.
        each_mut(&mut root, &mut |e| {
            e.children.retain(|n| {
                !matches!(n, Node::Element(c)
                    if matches!(c.name.as_str(), "c:externalData" | "cx:externalData")
                        && !links.iter().any(|l| c.attr("r:id") == Some(&l.id)))
            });
        });
        check_foreign(&root, &about)?;
        check_uses(&root, &links, &about)?;
        let mut text = String::from(xml::DECLARATION);
        root.write(&mut text);
        self.parts[place].data = text.into_bytes();
        self.parts[place].links = links;
        Ok(Some(place))
    }
}

/// Whether an on/off element of Word is on.
fn on(e: &Element) -> bool {
    !matches!(e.attr("w:val"), Some("0" | "false" | "off"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::zip::ZipWriter;

    fn archive(parts: &[(&str, &[u8])]) -> Vec<u8> {
        let mut zip = ZipWriter::new();
        for (name, data) in parts {
            zip.add(name, data).unwrap();
        }
        zip.finish().unwrap()
    }

    const SHEET: &[u8] = b"<Types><Override ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml\"/></Types>";

    #[test]
    fn what_workbooks_unpack_to_is_counted() {
        let plain = archive(&[("[Content_Types].xml", SHEET), ("xl/a.xml", &[b' '; 5000])]);
        let mut spent = 0;
        assert!(plain_workbook(&plain, &mut spent));
        assert_eq!(spent, SHEET.len() + 5000);
        // One that is not plain is unpacked as well.
        let odd = archive(&[("xl/a.xml", &[b' '; 5000])]);
        assert!(!plain_workbook(&odd, &mut spent));
        assert_eq!(spent, SHEET.len() + 10_000);
        // One that cannot be read counts as far as it could have been read.
        let mut torn = plain.clone();
        let middle = torn.len() / 2;
        torn.truncate(middle);
        let before = spent;
        assert!(!plain_workbook(&torn, &mut spent));
        assert_eq!(spent, before + torn.len() * 1032);
        // Where nothing is left, nothing is unpacked.
        let mut spent = MAX_BOOK_BYTES - 100;
        assert!(!plain_workbook(&plain, &mut spent));
        assert_eq!(spent, MAX_BOOK_BYTES);
    }

    #[test]
    fn a_workbook_that_stays_behind_is_looked_into_once() {
        let json = br#"{"hieratic": 1, "page": {"header": [{"type": "chart", "kind": "column", "height": "3cm", "categories": ["a"], "series": [{"name": "S", "values": [3]}]}]}, "content": ["x"]}"#;
        let file = crate::render(json, &crate::Options::default()).unwrap();
        // The chart of the header names a workbook that is none, under
        // many relationships.
        let odd = archive(&[("xl/a.xml", &[b' '; 5000])]);
        let links: String = (0..40)
            .map(|i| {
                format!(
                    "<Relationship Id=\"b{i}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/package\" Target=\"../embeddings/odd.xlsx\"/>"
                )
            })
            .collect();
        let links = format!(
            "<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">{links}</Relationships>"
        );
        let mut zip = ZipWriter::new();
        let mut charts = 0;
        for entry in zip::read(&file, ZipLimits::default()).unwrap() {
            if entry.name.starts_with("word/charts/_rels/") {
                charts += 1;
                zip.add(&entry.name, links.as_bytes()).unwrap();
            } else {
                zip.add(&entry.name, &entry.data).unwrap();
            }
        }
        assert_eq!(charts, 1);
        zip.add("word/embeddings/odd.xlsx", &odd).unwrap();
        let template = Template::open(&zip.finish().unwrap(), &BTreeSet::new(), None).unwrap();
        assert_eq!(template.left_books.len(), 1);
        assert_eq!(template.book_bytes, 5000);
        // The chart came along, without numbers that can be opened.
        assert!(template.parts.iter().any(|p| p.name.ends_with(".xml")));
        assert!(!template.parts.iter().any(|p| p.name.ends_with(".xlsx")));
    }
}
