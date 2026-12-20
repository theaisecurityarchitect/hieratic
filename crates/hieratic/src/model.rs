//! The document model: what a document written in JSON may contain.

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::fmt::Write as _;

use serde_json::{Map, Value, json};

use crate::decode::{
    Cx, Decode, Defs, Object, OneOrMany, decode_map, object_schema, shorten, suggest,
};
use crate::finer::{Highlight, Ink, Strike, Underline};
use crate::math::json::Part;
use crate::shape::Fill;
use crate::values::{
    Color, Dir, HAlign, Length, LineSpacing, Sides, Size, Stroke, THEME_COLORS, VAlign, Weight,
    Width,
};
use crate::{keyword, object};

/// The version of the document format this build reads.
pub const FORMAT_VERSION: u32 = 1;

// ---------------------------------------------------------------------------
// Checked strings
// ---------------------------------------------------------------------------

/// The name of a font: up to 64 characters, no control characters.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct FontName(pub String);

impl Decode for FontName {
    fn decode(v: &Value, cx: &mut Cx) -> Option<Self> {
        let Value::String(s) = v else {
            cx.expected("the name of a font", v);
            return None;
        };
        let t = s.trim();
        if t.is_empty() || t.chars().count() > 64 || t.chars().any(char::is_control) {
            cx.error(
                "the name of a font has 1 to 64 characters",
                Some("write the family name, such as \"Arial\"".into()),
            );
            return None;
        }
        cx.named_fonts.insert(t.to_lowercase());
        Some(Self(t.to_owned()))
    }

    fn schema(_: &mut Defs) -> Value {
        json!({ "type": "string", "description": "The family name of a font, such as \"Arial\". The font must be installed where the document is opened, or come along with the document (\"fonts\"); Word substitutes another one otherwise." })
    }
}

/// A language tag such as `en-GB` or `de-DE`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Lang(pub String);

impl Decode for Lang {
    fn decode(v: &Value, cx: &mut Cx) -> Option<Self> {
        let Value::String(s) = v else {
            cx.expected("a language tag", v);
            return None;
        };
        let ok = (2..=35).contains(&s.len())
            && s.split('-').all(|part| {
                (1..=8).contains(&part.len()) && part.chars().all(|c| c.is_ascii_alphanumeric())
            })
            && s.chars().take(2).all(|c| c.is_ascii_alphabetic());
        if !ok {
            cx.error(
                format!("\"{}\" is not a language tag", shorten(s)),
                Some("write a tag such as \"en-GB\", \"de-DE\" or \"ar-SA\"".into()),
            );
            return None;
        }
        Some(Self(s.clone()))
    }

    fn schema(_: &mut Defs) -> Value {
        json!({ "type": "string", "description": "A language tag such as \"en-GB\", \"de-DE\" or \"ar-SA\". It sets the spelling checker and hyphenation in Word." })
    }
}

/// Styles that every document has. The key is the name used in JSON, then
/// the identifier and the name Word knows the style by, then its kind.
pub const BUILTIN_STYLES: &[(&str, &str, &str, StyleKind)] = &[
    ("normal", "Normal", "Normal", StyleKind::Paragraph),
    ("heading1", "Heading1", "heading 1", StyleKind::Paragraph),
    ("heading2", "Heading2", "heading 2", StyleKind::Paragraph),
    ("heading3", "Heading3", "heading 3", StyleKind::Paragraph),
    ("heading4", "Heading4", "heading 4", StyleKind::Paragraph),
    ("heading5", "Heading5", "heading 5", StyleKind::Paragraph),
    ("heading6", "Heading6", "heading 6", StyleKind::Paragraph),
    ("heading7", "Heading7", "heading 7", StyleKind::Paragraph),
    ("heading8", "Heading8", "heading 8", StyleKind::Paragraph),
    ("heading9", "Heading9", "heading 9", StyleKind::Paragraph),
    ("title", "Title", "Title", StyleKind::Paragraph),
    ("subtitle", "Subtitle", "Subtitle", StyleKind::Paragraph),
    ("quote", "Quote", "Quote", StyleKind::Paragraph),
    ("code", "Code", "Code", StyleKind::Paragraph),
    ("caption", "Caption", "caption", StyleKind::Paragraph),
    (
        "list",
        "ListParagraph",
        "List Paragraph",
        StyleKind::Paragraph,
    ),
    ("header", "Header", "header", StyleKind::Paragraph),
    ("footer", "Footer", "footer", StyleKind::Paragraph),
    (
        "footnote",
        "FootnoteText",
        "footnote text",
        StyleKind::Paragraph,
    ),
    (
        "endnote",
        "EndnoteText",
        "endnote text",
        StyleKind::Paragraph,
    ),
    (
        "toc_heading",
        "TOCHeading",
        "TOC Heading",
        StyleKind::Paragraph,
    ),
    ("toc1", "TOC1", "toc 1", StyleKind::Paragraph),
    ("toc2", "TOC2", "toc 2", StyleKind::Paragraph),
    ("toc3", "TOC3", "toc 3", StyleKind::Paragraph),
    ("toc4", "TOC4", "toc 4", StyleKind::Paragraph),
    ("toc5", "TOC5", "toc 5", StyleKind::Paragraph),
    ("toc6", "TOC6", "toc 6", StyleKind::Paragraph),
    ("toc7", "TOC7", "toc 7", StyleKind::Paragraph),
    ("toc8", "TOC8", "toc 8", StyleKind::Paragraph),
    ("toc9", "TOC9", "toc 9", StyleKind::Paragraph),
    (
        "toc_figures",
        "TableofFigures",
        "table of figures",
        StyleKind::Paragraph,
    ),
    (
        "bibliography",
        "Bibliography",
        "Bibliography",
        StyleKind::Paragraph,
    ),
    (
        "index_heading",
        "IndexHeading",
        "index heading",
        StyleKind::Paragraph,
    ),
    ("index1", "Index1", "index 1", StyleKind::Paragraph),
    ("index2", "Index2", "index 2", StyleKind::Paragraph),
    ("index3", "Index3", "index 3", StyleKind::Paragraph),
    ("index4", "Index4", "index 4", StyleKind::Paragraph),
    ("index5", "Index5", "index 5", StyleKind::Paragraph),
    ("index6", "Index6", "index 6", StyleKind::Paragraph),
    ("index7", "Index7", "index 7", StyleKind::Paragraph),
    ("index8", "Index8", "index 8", StyleKind::Paragraph),
    ("index9", "Index9", "index 9", StyleKind::Paragraph),
    ("strong", "Strong", "Strong", StyleKind::Character),
    ("emph", "Emphasis", "Emphasis", StyleKind::Character),
    ("link", "Hyperlink", "Hyperlink", StyleKind::Character),
    (
        "footnote_ref",
        "FootnoteReference",
        "footnote reference",
        StyleKind::Character,
    ),
    (
        "endnote_ref",
        "EndnoteReference",
        "endnote reference",
        StyleKind::Character,
    ),
    ("code_inline", "CodeChar", "Code Char", StyleKind::Character),
    ("table", "TableGrid", "Table Grid", StyleKind::Table),
];

/// Names of styles that every Word document has, in small letters.
const RESERVED_STYLE_NAMES: &[&str] = &[
    "default paragraph font",
    "defaultparagraphfont",
    "normal table",
    "table normal",
    "tablenormal",
    "no list",
    "nolist",
];

/// Style names that set several built-in styles at once.
pub const GROUP_STYLES: &[&str] = &["heading", "paragraph", "toc"];

/// Whether `name` is the key of a built-in style or of a group.
pub fn is_builtin_style(name: &str) -> bool {
    BUILTIN_STYLES.iter().any(|(k, ..)| *k == name) || GROUP_STYLES.contains(&name)
}

/// The kind of the style with this name, if there is such a style.
fn style_kind_of(name: &str, cx: &Cx) -> Option<StyleKind> {
    if let Some((.., kind)) = BUILTIN_STYLES.iter().find(|(k, ..)| *k == name) {
        return Some(*kind);
    }
    cx.style_names
        .get(name)
        .and_then(|k| StyleKind::from_word(k))
}

impl Style {
    /// Checks what belongs to one kind of style only.
    fn check_kind(&self, kind: StyleKind, cx: &mut Cx) {
        if kind != StyleKind::Table && self.table.is_some() {
            cx.key("table", |cx| {
                cx.error_hint(
                    format!("a {} style says nothing about tables", kind.word()),
                    "add \"kind\": \"table\", or remove \"table\"",
                );
            });
        }
        if kind != StyleKind::List && !self.levels.is_empty() {
            cx.key("levels", |cx| {
                cx.error_hint(
                    format!("a {} style has no levels", kind.word()),
                    "add \"kind\": \"list\", or remove \"levels\"",
                );
            });
        }
        if kind == StyleKind::Table {
            for (key, given, place) in [
                ("stroke", self.par.stroke.is_some(), "stroke"),
                ("fill", self.par.fill.is_some(), "fill"),
                ("inset", self.par.inset.is_some(), "inset"),
            ] {
                if given {
                    cx.key(key, |cx| {
                        cx.error_hint(
                            "in a table style this belongs to the table",
                            &format!("write \"table\": {{\"{place}\": …}}"),
                        );
                    });
                }
            }
            if let Some(t) = &self.table
                && t.stripe.is_some_and(|s| !(1..=100).contains(&s))
            {
                cx.key("table", |cx| {
                    cx.key("stripe", |cx| cx.error("a stripe has 1 to 100 rows", None));
                });
            }
        }
        if kind != StyleKind::List {
            return;
        }
        if self.extends.is_some()
            || self.props != TextProps::default()
            || self.par != ParProps::default()
        {
            cx.error_hint(
                "a list style consists of its levels only",
                "write the look of the marks into \"levels\", and that of the text into the list",
            );
        }
        if !(1..=MAX_LIST_LEVELS).contains(&self.levels.len()) {
            cx.key("levels", |cx| {
                cx.error_hint(
                    format!("a list style has 1 to {MAX_LIST_LEVELS} levels"),
                    "write for example \"levels\": [{\"numbering\": \"1.\"}, {\"marker\": \"–\"}]",
                );
            });
            return;
        }
        for (i, level) in self.levels.iter().enumerate() {
            cx.key("levels", |cx| {
                cx.index(i, |cx| match (&level.marker, &level.numbering) {
                    (Some(m), None) => {
                        if m.trim().is_empty()
                            || m.chars().count() > 8
                            || m.chars().any(|c| c.is_control() || c == '%')
                        {
                            cx.key("marker", |cx| {
                                cx.error("a bullet has 1 to 8 characters, without \"%\"", None);
                            });
                        }
                    }
                    (None, Some(n)) => {
                        if let Err(message) = crate::numbering::Pattern::parse(n) {
                            cx.key("numbering", |cx| cx.error(message, None));
                        }
                        if level.start > 32_767 {
                            cx.key("start", |cx| {
                                cx.error("the first number is at most 32767", None);
                            });
                        }
                    }
                    _ => cx.error_hint(
                        "a level has either a \"marker\" or a \"numbering\"",
                        "write {\"marker\": \"•\"} or {\"numbering\": \"1.\"}",
                    ),
                });
            });
        }
    }
}

/// Decodes the name of a style that must be of one kind.
fn decode_style(v: &Value, want: StyleKind, cx: &mut Cx) -> Option<String> {
    let Value::String(s) = v else {
        cx.expected("the name of a style", v);
        return None;
    };
    let name = if s == "paragraph" {
        "normal"
    } else {
        s.as_str()
    };
    // The names for the hint, worked out only when a hint is shown.
    let hint = |cx: &Cx| {
        if cx.full() {
            return None;
        }
        let mut names: Vec<&str> = cx
            .style_names
            .iter()
            .filter(|(k, kind)| **kind == want.word() && !is_builtin_style(k))
            .map(|(k, _)| k.as_str())
            .collect();
        names.extend(
            BUILTIN_STYLES
                .iter()
                .filter(|(.., kind)| *kind == want)
                .map(|(k, ..)| *k),
        );
        suggest(name, &names)
    };
    if cx.template_failed && style_kind_of(name, cx).is_none() && !GROUP_STYLES.contains(&name) {
        // The template that may have this style could not be read, and
        // that has been said.
        return Some(name.to_owned());
    }
    if GROUP_STYLES.contains(&name) {
        // "heading" and "toc" set several styles at once; they are not
        // styles a paragraph can have.
        let hint = hint(cx);
        cx.error(
            format!("\"{name}\" stands for several styles at once and cannot be used as one"),
            hint,
        );
        return None;
    }
    match style_kind_of(name, cx) {
        Some(kind) if kind == want => Some(name.to_owned()),
        Some(kind) => {
            let hint = hint(cx);
            cx.error(
                format!(
                    "\"{}\" is a {} style; a {} style is needed here",
                    shorten(name),
                    kind.word(),
                    want.word()
                ),
                hint,
            );
            None
        }
        None => {
            let hint = hint(cx);
            cx.error(
                format!("there is no style named \"{}\"", shorten(name)),
                hint,
            );
            None
        }
    }
}

macro_rules! style_ref {
    ($(#[doc = $doc:literal])* $name:ident, $kind:expr, $what:literal) => {
        $(#[doc = $doc])*
        #[derive(Debug, Clone, PartialEq, Eq, Default)]
        pub struct $name(pub String);

        impl Decode for $name {
            fn decode(v: &Value, cx: &mut Cx) -> Option<Self> {
                decode_style(v, $kind, cx).map(Self)
            }

            fn schema(_: &mut Defs) -> Value {
                json!({ "type": "string", "description": $what })
            }
        }
    };
}

style_ref!(
    /// The name of a paragraph style to use on an element.
    StyleRef,
    StyleKind::Paragraph,
    "The name of a paragraph style: one from \"styles\", or a built-in one such as normal, title, subtitle, quote, code, caption, heading1."
);
style_ref!(
    /// The name of a character style to use on a piece of text.
    CharStyleRef,
    StyleKind::Character,
    "The name of a character style: one from \"styles\" with \"kind\": \"character\", or a built-in one: strong, emph, link, code_inline."
);
style_ref!(
    /// The name of a table style to use on a table.
    TableStyleRef,
    StyleKind::Table,
    "The name of a table style: one from \"styles\" with \"kind\": \"table\", or the built-in \"table\"."
);

style_ref!(
    /// The name of a list style to use on a list.
    ListStyleRef,
    StyleKind::List,
    "The name of a list style: one from \"styles\" with \"kind\": \"list\"."
);

/// A name by which an element can be referred to.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Label(pub String);

/// Whether what is being read stands in a header or a footer.
pub(crate) fn in_margin(cx: &Cx) -> bool {
    if cx.in_margin {
        return true;
    }
    let here = format!("{}/", cx.pointer());
    MARGIN_KEYS
        .iter()
        .any(|k| here.contains(k) || here.contains(&k.replace('_', "-")))
}

/// Whether a character can stand in the name of a bookmark or of a
/// sequence of captions: a letter, a digit of ASCII, or "_". Signs that
/// only count as numbers, such as "²" or "Ⅷ", cannot.
pub fn is_name_char(c: char) -> bool {
    c == '_' || c.is_ascii_alphanumeric() || (c.is_alphabetic() && !c.is_numeric())
}

impl Decode for Label {
    fn decode(v: &Value, cx: &mut Cx) -> Option<Self> {
        let Value::String(s) = v else {
            cx.expected("a label", v);
            return None;
        };
        if in_margin(cx) {
            cx.error(
                "a label cannot stand in a header or a footer",
                Some("label an element in the text of the document".into()),
            );
            return None;
        }
        if cx.in_tracked == Some(true) {
            cx.error_hint(
                "content that is marked as deleted cannot be referred to",
                "remove \"label\"",
            );
            return None;
        }
        cx.define_label(s);
        Some(Self(s.clone()))
    }

    fn schema(_: &mut Defs) -> Value {
        json!({ "type": "string", "description": "A name by which the element can be referred to: a letter, then up to 39 letters, digits, \"-\", \"_\", \".\" or \":\". Every label is used once." })
    }
}

// ---------------------------------------------------------------------------
// Properties of text and of paragraphs
// ---------------------------------------------------------------------------

keyword! {
    /// Whether text is raised or lowered.
    pub enum Script {
        /// On the line.
        Normal = "normal" | "none",
        /// Raised and smaller.
        Super = "super" | "superscript",
        /// Lowered and smaller.
        Sub = "sub" | "subscript",
    }
}

keyword! {
    /// How letters are shown, whatever was typed.
    pub enum Case {
        /// As typed.
        Normal = "normal" | "none",
        /// All capitals.
        Upper = "upper" | "uppercase" | "caps",
        /// All small letters. Word has no such look, so the text itself is written that way.
        Lower = "lower" | "lowercase",
    }
}

object! {
    /// How text looks. Every property is optional; what is left out comes
    /// from the style.
    pub struct TextProps {
        /// The font family.
        pub font: Option<FontName>,
        /// The font size.
        pub size: Option<Size>,
        /// The weight. Word shows 600 and more as bold.
        pub weight: Option<Weight>,
        /// Bold, as a short form of weight.
        pub bold: Option<bool>,
        /// Italic.
        pub italic: Option<bool>,
        /// The colour of the text, or a gradient of up to ten colours.
        pub color: Option<Ink>,
        /// An underline.
        pub underline: Option<Underline>,
        /// A line through the text.
        pub strike: Option<Strike>,
        /// Two lines through the text.
        pub double_strike: Option<bool>,
        /// A highlight behind the text.
        pub highlight: Option<Highlight>,
        /// Small capitals.
        pub smallcaps: Option<bool>,
        /// All capitals, whatever was typed.
        pub case: Option<Case>,
        /// Raised or lowered text.
        pub script: Option<Script>,
        /// Extra space between letters. Negative values tighten.
        pub tracking: Option<Length>,
        /// How far the text is raised above the line. Negative values lower it.
        pub baseline_shift: Option<Length>,
        /// The language of the text.
        pub lang: Option<Lang>,
        /// The direction of the text.
        pub dir: Option<Dir>,
        /// Hidden text: kept in the file, not shown or printed.
        pub hidden: Option<bool>,
    }
    flatten(finer: crate::finer::Finer)
}

impl TextProps {
    /// Whether nothing is set.
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// Whether the text is bold, if that is said.
    pub fn is_bold(&self) -> Option<bool> {
        self.bold.or(self.weight.map(Weight::is_bold))
    }

    /// These properties with those of `over` on top.
    pub fn merged(&self, over: &Self) -> Self {
        macro_rules! pick {
            ($($f:ident),*) => { Self {
                $($f: over.$f.clone().or_else(|| self.$f.clone()),)*
                finer: self.finer.merged(&over.finer),
            } };
        }
        let mut out = pick!(
            font,
            size,
            weight,
            bold,
            italic,
            color,
            underline,
            strike,
            double_strike,
            highlight,
            smallcaps,
            case,
            script,
            tracking,
            baseline_shift,
            lang,
            dir,
            hidden
        );
        // "bold" and "weight" say the same thing: the later one wins.
        if over.is_bold().is_some() {
            out.bold = over.is_bold();
            out.weight = None;
        }
        out
    }
}

keyword! {
    /// Where text stands at a tab stop.
    pub enum TabAlign {
        /// The text starts at the stop.
        Left = "left" | "start",
        /// The text is centred on the stop.
        Center = "center" | "centre",
        /// The text ends at the stop.
        Right = "right" | "end",
        /// The decimal point stands at the stop.
        Decimal = "decimal",
        /// A vertical bar at the stop.
        Bar = "bar",
        /// No stop here: removes one that the style has at this place.
        Clear = "clear",
    }
}

keyword! {
    /// What fills the space before a tab stop.
    pub enum Leader {
        /// Nothing.
        None = "none",
        /// Dots.
        Dots = "dots" | "dot" | "dotted",
        /// Hyphens.
        Dashes = "dashes" | "hyphen" | "dashed",
        /// A line.
        Line = "line" | "underscore",
        /// Small dots in the middle of the line.
        MiddleDots = "middle_dots",
    }
}

object! {
    /// A tab stop.
    pub struct TabStop {
        /// Where the stop is, from the left margin.
        pub at: Size,
        /// How text stands at the stop.
        pub align: TabAlign,
        /// What fills the space before the stop.
        pub leader: Leader,
    }
    required(at)
}

object! {
    /// How a paragraph is set. Every property is optional; what is left out
    /// comes from the style.
    pub struct ParProps {
        /// Left, center, right or justify.
        pub align: Option<HAlign>,
        /// Whether both margins are straight. A short form of "align": "justify".
        pub justify: Option<bool>,
        /// The indent on the left.
        pub indent: Option<Length>,
        /// The indent on the right.
        pub indent_end: Option<Length>,
        /// An extra indent of the first line.
        pub first_line_indent: Option<Size>,
        /// An indent of every line but the first.
        pub hanging_indent: Option<Size>,
        /// The space above the paragraph.
        pub above: Option<Size>,
        /// The space below the paragraph.
        pub below: Option<Size>,
        /// The distance between lines.
        pub line_spacing: Option<LineSpacing>,
        /// Whether the paragraph stays on the page of the next one.
        pub sticky: Option<bool>,
        /// Whether the paragraph may break across pages.
        pub breakable: Option<bool>,
        /// Whether single lines at the top or bottom of a page are avoided.
        pub widow_control: Option<bool>,
        /// Whether the paragraph starts a new page.
        pub page_break_before: Option<bool>,
        /// Tab stops.
        pub tabs: Option<Vec<TabStop>>,
        /// Lines around the paragraph.
        pub stroke: Option<Sides<Stroke>>,
        /// A background colour.
        pub fill: Option<Color>,
        /// The distance from the lines to the text.
        pub inset: Option<Sides<Size>>,
        /// Whether words may be hyphenated.
        pub hyphenate: Option<bool>,
        /// Whether the space between paragraphs of the same style is dropped.
        pub tight: Option<bool>,
        /// Whether the lines are counted where lines are numbered. For the document: numbers beside all lines, as in "page".
        pub line_numbers: Option<bool>,
        /// The level in the outline of the document, 1 to 9, for paragraphs that are not headings.
        pub outline_level: Option<u8>,
    }
}

impl ParProps {
    /// Whether nothing is set.
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// These properties with those of `over` on top.
    pub fn merged(&self, over: &Self) -> Self {
        macro_rules! pick {
            ($($f:ident),*) => { Self { $($f: over.$f.clone().or_else(|| self.$f.clone()),)* } };
        }
        let mut out = pick!(
            align,
            justify,
            indent,
            indent_end,
            first_line_indent,
            hanging_indent,
            above,
            below,
            line_spacing,
            sticky,
            breakable,
            widow_control,
            page_break_before,
            tabs,
            stroke,
            fill,
            inset,
            hyphenate,
            tight,
            line_numbers,
            outline_level
        );
        if over.align.is_some() {
            out.justify = over.justify;
        } else if over.justify.is_some() {
            out.align = None;
        }
        if over.first_line_indent.is_some() && over.hanging_indent.is_none() {
            out.hanging_indent = None;
        }
        if over.hanging_indent.is_some() && over.first_line_indent.is_none() {
            out.first_line_indent = None;
        }
        out
    }

    /// The alignment, taking "justify" into account.
    pub fn alignment(&self) -> Option<HAlign> {
        match (self.align, self.justify) {
            (Some(a), _) => Some(a),
            (None, Some(true)) => Some(HAlign::Justify),
            (None, Some(false)) => Some(HAlign::Start),
            (None, None) => None,
        }
    }
}

fn check_par_props(p: &ParProps, cx: &mut Cx) {
    if let Some(tabs) = &p.tabs
        && tabs.len() > 64
    {
        cx.key("tabs", |cx| {
            cx.error("a paragraph has at most 64 tab stops", None)
        });
    }
    if let Some(level) = p.outline_level
        && !(1..=9).contains(&level)
    {
        cx.key("outline_level", |cx| {
            cx.error("an outline level is a number from 1 to 9", None);
        });
    }
    if p.first_line_indent.is_some() && p.hanging_indent.is_some() {
        cx.error(
            "a paragraph has a first line indent or a hanging indent, not both",
            Some("remove one of \"first_line_indent\" and \"hanging_indent\"".into()),
        );
    }
}

// ---------------------------------------------------------------------------
// Text within a paragraph
// ---------------------------------------------------------------------------

/// A piece of a line of text.
#[derive(Debug, Clone, PartialEq)]
pub enum Inl {
    /// Plain text.
    Text(String),
    /// Text with its own look.
    Span(Span),
    /// A link.
    Link(Link),
    /// A forced line break.
    Linebreak,
    /// A tab.
    Tab,
    /// A sign that fills the rest of the line; what follows stands at its
    /// end.
    Repeat(Leader, Box<TextProps>),
    /// The number of the current page, and how it is written.
    PageNumber(Option<Box<PageNumberingSpec>>),
    /// The number of pages, and how it is written.
    PageCount(Option<Box<PageNumberingSpec>>),
    /// A number that counts something of one's own.
    Counter(Box<crate::tally::Counter>),
    /// A text that headers look for.
    Mark(Box<crate::tally::Mark>),
    /// The text of a mark.
    Running(Box<crate::tally::Running>),
    /// A note at the bottom of the page.
    Footnote(Box<Note>),
    /// A note at the end of the document.
    Endnote(Box<Note>),
    /// A field that Word fills in: a date, the title and so on.
    Field(Box<Field>),
    /// The heading current on the page.
    RunningHeading(Box<RunningHeading>),
    /// A mark for the index.
    IndexEntry(Box<crate::index::IndexEntry>),
    /// A citation.
    Cite(Box<crate::literature::Cited>),
    /// A reference to a labelled element.
    Ref(Box<Ref>),
    /// A picture.
    Image(Box<Picture>),
    /// A chart.
    Chart(Box<crate::chart::Chart>),
    /// A diagram.
    Diagram(Box<crate::diagram::Diagram>),
    /// A shape, a line or a box of text.
    Shape(Box<crate::shape::Shape>),
    /// Shapes, lines and pictures that belong together.
    Group(Box<crate::shape::Group>),
    /// A formula, and what was read from its notation.
    Math(Box<InlineMath>, Box<crate::math::Formula>),
    /// Text with a comment in the margin.
    Comment(Box<Comment>),
    /// Text marked as added or as taken out, for the reader to accept or
    /// refuse.
    Change(Box<Change>),
    /// A place the reader fills in.
    Control(Box<Control>),
}

/// A run of text within a paragraph.
///
/// In JSON: a string, an element object such as `{"type": "strong", ...}`, or
/// an array of these.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Inline(pub Vec<Inl>);

/// What stands in a line of text whose words are known elsewhere.
pub(crate) enum Aside<'d> {
    /// A citation.
    Cited(&'d crate::literature::Cited),
    /// A number.
    Counter(&'d crate::tally::Counter),
}

impl Inline {
    /// The text without any formatting, for tables of contents and titles.
    pub fn plain(&self) -> String {
        self.plain_with(&|_, _| {})
    }

    /// The same, with what `cite` writes for citations and counters.
    pub(crate) fn plain_with(&self, cite: &dyn Fn(Aside, &mut String)) -> String {
        fn walk(items: &[Inl], out: &mut String, cite: &dyn Fn(Aside, &mut String)) {
            for item in items {
                match item {
                    Inl::Text(t) => out.push_str(t),
                    Inl::Cite(c) => cite(Aside::Cited(c), out),
                    Inl::Counter(c) if !c.hidden => cite(Aside::Counter(c), out),
                    Inl::Span(s) if s.kind == "lower" || s.props.case == Some(Case::Lower) => {
                        let mut inner = String::new();
                        walk(&s.text.0, &mut inner, cite);
                        out.push_str(&inner.to_lowercase());
                    }
                    Inl::Span(s) => walk(&s.text.0, out, cite),
                    Inl::Link(l) => walk(&l.text.0, out, cite),
                    Inl::Comment(c) => walk(&c.text.0, out, cite),
                    // What was taken out is no longer part of the text.
                    Inl::Change(c) if c.deleted => {}
                    Inl::Change(c) => walk(&c.text.0, out, cite),
                    Inl::Control(c) => out.push_str(&c.shown(None)),
                    Inl::Math(_, formula) => out.push_str(&formula.words),
                    Inl::IndexEntry(e) => out.push_str(e.text.as_deref().unwrap_or_default()),
                    Inl::Linebreak | Inl::Tab | Inl::Repeat(..) => out.push(' '),
                    Inl::PageNumber(_)
                    | Inl::PageCount(_)
                    | Inl::Counter(_)
                    | Inl::Mark(_)
                    | Inl::Running(_)
                    | Inl::Footnote(_)
                    | Inl::Endnote(_)
                    | Inl::Field(_)
                    | Inl::RunningHeading(_)
                    | Inl::Image(_)
                    | Inl::Chart(_)
                    | Inl::Diagram(_)
                    | Inl::Shape(_)
                    | Inl::Group(_)
                    | Inl::Ref(_) => {}
                }
            }
        }
        let mut out = String::new();
        walk(&self.0, &mut out, cite);
        out
    }
}

/// The kinds of span that have their own element name, and what each sets.
pub const SPAN_KINDS: &[(&str, &str)] = &[
    ("span", "Text with its own look."),
    ("strong", "Strong emphasis: bold."),
    ("emph", "Emphasis: italic."),
    ("underline", "Underlined text."),
    ("strike", "Text with a line through it."),
    ("highlight", "Highlighted text."),
    ("sub", "Lowered text."),
    ("super", "Raised text."),
    ("smallcaps", "Text in small capitals."),
    ("upper", "Text in capitals."),
    ("lower", "Text in small letters."),
    ("overline", "Text with a line over it."),
    ("code", "A piece of code within a line."),
];

object! {
    /// Text with its own look. The element names strong, emph, underline,
    /// strike, highlight, sub, super, smallcaps, upper, lower, overline and code are spans
    /// with a preset look.
    pub struct Span {
        /// The text.
        pub text: Inline,
        /// Set by the element name.
        pub kind: String,
        /// A character style.
        pub style: Option<CharStyleRef>,
        /// The look the text had before: marks its look as a tracked change. Text properties that are left out were those of the text around.
        pub was: Option<Box<crate::track::SpanWas>>,
    }
    flatten(props: TextProps)
}

keyword! {
    /// What a field shows.
    pub enum FieldName {
        /// The date of today, whenever the document is opened.
        Date = "date" | "today",
        /// The time, whenever the document is opened.
        Time = "time" | "now",
        /// The date the document was created in Word.
        Created = "created" | "create_date",
        /// The date the document was last saved.
        Saved = "saved" | "save_date",
        /// The date the document was last printed.
        Printed = "printed" | "print_date",
        /// The author from the properties of the document.
        Author = "author",
        /// The title from the properties of the document.
        Title = "title",
        /// The subject from the properties of the document.
        Subject = "subject",
        /// The keywords from the properties of the document.
        Keywords = "keywords",
        /// The company from the properties of the document.
        Company = "company",
        /// The name of the file.
        FileName = "file_name" | "filename",
        /// The number of pages of the section.
        SectionPages = "section_pages",
        /// The number of the section.
        Section = "section",
        /// A property of the document's own, from "custom" in "info". Named by "property".
        Property = "property",
        /// A column of the list that Word's mail merge is run with. Named by "column".
        Merge = "merge" | "merge_field",
        /// The number of the letter of a mail merge.
        MergeRecord = "merge_record",
        /// Nothing: what follows is for the next row of the list, as on a sheet of labels.
        NextRecord = "next_record",
    }
}

impl FieldName {
    /// Whether the field shows a date or a time.
    pub fn is_date(self) -> bool {
        matches!(
            self,
            Self::Date | Self::Time | Self::Created | Self::Saved | Self::Printed
        )
    }
}

object! {
    /// A field: text that Word works out, and keeps up to date.
    pub struct Field {
        /// What the field shows: date, time, created, saved, printed, author, title, subject, keywords, company, file_name, section_pages, section, property, merge, merge_record or next_record.
        pub name: Option<FieldName>,
        /// For "property": the name of the property, as it stands in "custom" of "info".
        pub property: Option<String>,
        /// For "merge": the name of the column, as it stands in the list.
        pub column: Option<String>,
        /// For "merge": text in front of the value, left out where the value is empty.
        pub before: Option<String>,
        /// For "merge": text behind the value, left out where the value is empty.
        pub after: Option<String>,
        /// For dates and times: the picture, as in Word, for example "d MMMM yyyy" or "HH:mm".
        pub format: Option<String>,
    }
    flatten(props: TextProps)
    required(name)
}

object! {
    /// An answer to a comment.
    pub struct Reply {
        /// What is said.
        pub comment: Inline,
        /// Who says it. By default the first author of the document.
        pub author: Option<String>,
        /// The initials of the author. By default the first letters of the name.
        pub initials: Option<String>,
        /// When it was said, as "2026-01-31" or "2026-01-31T12:00:00Z". No date by default.
        pub date: Option<String>,
    }
    required(comment)
}

object! {
    /// Text with a comment in the margin. Without text the comment stands
    /// at a point.
    pub struct Comment {
        /// The text the comment is about.
        pub text: Inline,
        /// What is said about it: text, with spans, tabs and line breaks.
        pub comment: Inline,
        /// Who says it. By default the first author of the document.
        pub author: Option<String>,
        /// The initials of the author. By default the first letters of the name.
        pub initials: Option<String>,
        /// When it was said, as "2026-01-31" or "2026-01-31T12:00:00Z". No date by default.
        pub date: Option<String>,
        /// Whether the matter is settled: Word shows the comment greyed.
        pub resolved: bool,
        /// Answers, in order.
        pub replies: Vec<Reply>,
    }
    required(comment)
}

/// The most answers a comment has.
pub const MAX_REPLIES: usize = 100;

object! {
    /// Text marked as added or as taken out. Word shows it as a tracked
    /// change, which the reader accepts or refuses.
    pub struct Change {
        /// The text: words, spans, tabs and line breaks.
        pub text: Inline,
        /// Who made the change. By default the first author of the document.
        pub author: Option<String>,
        /// When, as "2026-01-31" or "2026-01-31T12:00:00Z". No date by default.
        pub date: Option<String>,
        /// Set by the element: "deleted" takes text out, "inserted" adds it.
        pub deleted: bool,
    }
    required(text)
}

keyword! {
    /// What a control takes.
    pub enum ControlKind {
        /// A line of text.
        Text = "text",
        /// One of a list of choices.
        Choice = "choice" | "dropdown" | "select",
        /// One of a list of choices, or a text of the reader's own.
        Combo = "combo" | "combobox",
        /// A date, picked from a calendar.
        Date = "date",
        /// A box that is ticked or not.
        Checkbox = "checkbox" | "check",
        /// A round button that is marked or not. Word lets go of no other.
        Radio = "radio",
    }
}

impl ControlKind {
    /// Whether it is ticked or not, and holds nothing else.
    pub fn is_tick(self) -> bool {
        matches!(self, Self::Checkbox | Self::Radio)
    }

    /// The signs of a control that is ticked and of one that is not.
    pub fn signs(self) -> [char; 2] {
        match self {
            Self::Radio => ['\u{25CF}', '\u{25CB}'],
            _ => ['\u{2612}', '\u{2610}'],
        }
    }
}

keyword! {
    /// What is kept from the reader.
    pub enum ControlLock {
        /// The control cannot be removed.
        Control = "control",
        /// Its content cannot be changed.
        Content = "content",
        /// Neither.
        Both = "both",
    }
}

/// One choice of a control: what is shown and what is stored.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Choice {
    /// What the reader sees.
    pub text: String,
    /// What is stored. The text by default.
    pub value: String,
}

impl Decode for Choice {
    fn decode(v: &Value, cx: &mut Cx) -> Option<Self> {
        let text_of = |v: &Value| match v {
            Value::String(s) => Some(s.clone()),
            Value::Number(n) => Some(n.to_string()),
            _ => None,
        };
        let choice = match v {
            Value::Object(map) => {
                for key in map.keys() {
                    if key != "text" && key != "value" {
                        cx.key(key, |cx| {
                            cx.error("a choice has \"text\" and \"value\"", None);
                        });
                    }
                }
                let text = map.get("text").and_then(text_of);
                let value = map.get("value").and_then(text_of);
                match (text, value) {
                    (Some(text), value) => Self {
                        value: value.unwrap_or_else(|| text.clone()),
                        text,
                    },
                    (None, Some(value)) => Self {
                        text: value.clone(),
                        value,
                    },
                    (None, None) => {
                        cx.error("a choice needs a \"text\"", None);
                        return None;
                    }
                }
            }
            other => match text_of(other) {
                Some(text) => Self {
                    value: text.clone(),
                    text,
                },
                None => {
                    cx.expected(
                        "a choice: a text, or an object with \"text\" and \"value\"",
                        v,
                    );
                    return None;
                }
            },
        };
        let fits = |s: &str| {
            !s.trim().is_empty()
                && s.chars().count() <= 255
                && !s.chars().any(char::is_control)
                && storable(s)
        };
        if !fits(&choice.text) || !fits(&choice.value) {
            cx.error("a choice has 1 to 255 characters on one line", None);
            return None;
        }
        Some(choice)
    }

    fn schema(_: &mut Defs) -> Value {
        json!({
            "description": "A choice: a text, or an object with the text shown and the value stored.",
            "anyOf": [
                { "type": "string" },
                { "type": "number" },
                { "type": "object", "required": ["text"], "properties": {
                    "text": { "type": "string" }, "value": { "type": "string" }
                }, "additionalProperties": false }
            ]
        })
    }
}

/// Whether a text has 1 to `most` characters that Word can show on one line.
pub fn one_line(t: &str, most: usize) -> bool {
    !t.trim().is_empty()
        && t.chars().count() <= most
        && !t.chars().any(char::is_control)
        && storable(t)
}

/// The most choices a control offers.
pub const MAX_CHOICES: usize = 500;

object! {
    /// A place the reader fills in. Word calls it a content control. It
    /// stays usable when the document is protected with "forms".
    pub struct Control {
        /// What it takes: "text" (the default), "choice", "combo", "date", "checkbox" or "radio" (a round checkbox).
        pub kind: ControlKind,
        /// A name shown above the control while it is filled in.
        pub title: Option<String>,
        /// A name for programs that read the document.
        pub tag: Option<String>,
        /// What it holds at first: a text, the value of a choice, or a date as "2026-01-31".
        pub value: Option<String>,
        /// What is shown, in grey, while it is empty.
        pub placeholder: Option<String>,
        /// For "choice" and "combo": the choices.
        pub options: Vec<Choice>,
        /// For "checkbox": whether it is ticked.
        pub checked: bool,
        /// For "text": whether the text may have several lines.
        pub multiline: bool,
        /// For "date": how the date is shown, from the parts d, dd, M, MM, yy and yyyy. "yyyy-MM-dd" by default.
        pub format: Option<String>,
        /// What is kept from the reader: "control" (it cannot be removed), "content" (it cannot be changed) or "both".
        pub lock: Option<ControlLock>,
        /// A name in the data of the document, such as "customer.name". Controls with the same name show the same value: what the reader writes into one stands in all of them.
        pub bind: Option<crate::control::Bind>,
        /// Whether the control goes away, and leaves its text, as soon as it is filled in.
        pub temporary: bool,
    }
    flatten(props: TextProps, looks: crate::control::Looks)
}

/// Writes a date by a pattern of Word: the parts d, dd, ddd, dddd, M, MM,
/// MMM, MMMM, yy and yyyy, and text between single quotes. `date` starts
/// with "yyyy-mm-dd". Gives nothing for other letters.
pub fn format_date(date: &str, pattern: &str, lang: Option<&str>) -> Option<String> {
    let lang = lang.unwrap_or("en-US");
    let locale = crate::data::locale_of_lang(lang);
    let date = crate::format::Date::parse(date.get(0..10)?)?;
    let chars: Vec<char> = pattern.chars().collect();
    let mut out = String::new();
    let (mut i, mut day, mut parts) = (0, false, 0);
    // The places of names of months.
    let mut months: Vec<std::ops::Range<usize>> = Vec::new();
    while i < chars.len() {
        let c = chars[i];
        if c == '\'' {
            let end = chars[i + 1..].iter().position(|c| *c == '\'')?;
            out.extend(&chars[i + 1..i + 1 + end]);
            i += end + 2;
            continue;
        }
        let run = chars[i..].iter().take_while(|x| **x == c).count();
        let part = match (c, run) {
            ('d', 1) => "D",
            ('d', 2) => "DD",
            ('d', 3) => "ddd",
            ('d', 4) => "dddd",
            ('M', 1) => "M",
            ('M', 2) => "MM",
            ('M', 3) => "MMM",
            ('M', 4) => "MMMM",
            ('y', 2) => "YY",
            ('y', 4) => "YYYY",
            (c, _) if c.is_alphanumeric() => return None,
            (c, n) => {
                out.extend(std::iter::repeat_n(c, n));
                i += run;
                continue;
            }
        };
        parts += 1;
        day |= matches!(part, "D" | "DD");
        let from = out.len();
        out.push_str(&locale.date(date, part));
        if part == "MMMM" {
            months.push(from..out.len());
        }
        i += run;
    }
    // In Polish a month without a day has a form of its own.
    if !day && lang.get(..2).is_some_and(|l| l.eq_ignore_ascii_case("pl")) {
        const ALONE: [&str; 12] = [
            "styczeń",
            "luty",
            "marzec",
            "kwiecień",
            "maj",
            "czerwiec",
            "lipiec",
            "sierpień",
            "wrzesień",
            "październik",
            "listopad",
            "grudzień",
        ];
        let name = ALONE.get(usize::from(date.month).checked_sub(1)?)?;
        for at in months.into_iter().rev() {
            out.replace_range(at, name);
        }
    }
    (parts > 0).then_some(out)
}

impl Control {
    /// The date of a date control as Word stores it.
    pub fn date(&self) -> Option<String> {
        self.value.as_deref().and_then(normal_date)
    }

    /// The pattern a date is shown by.
    pub fn date_format(&self) -> &str {
        self.format.as_deref().unwrap_or("yyyy-MM-dd")
    }

    /// What the control shows while it holds a value. Empty without one.
    /// `lang` is the language of the text around it.
    pub fn shown(&self, lang: Option<&str>) -> String {
        // The value may be given at another control with the same name.
        if let Some(value) = self.bind.as_ref().and_then(|b| b.value.get()) {
            let mut same = self.clone();
            same.bind = None;
            same.checked = value == "true";
            same.value = Some(value.clone());
            return same.shown(lang);
        }
        match self.kind {
            ControlKind::Checkbox | ControlKind::Radio => {
                let [on, off] = self.kind.signs();
                if self.checked { on } else { off }.to_string()
            }
            ControlKind::Date => self
                .date()
                .and_then(|d| {
                    let own = self.props.lang.as_ref().map(|l| l.0.as_str());
                    format_date(&d, self.date_format(), own.or(lang))
                })
                .unwrap_or_default(),
            ControlKind::Choice => self
                .value
                .as_ref()
                .and_then(|v| self.options.iter().find(|o| &o.value == v))
                .map(|o| o.text.clone())
                .unwrap_or_default(),
            ControlKind::Combo => self
                .value
                .as_ref()
                .map(|v| {
                    self.options
                        .iter()
                        .find(|o| &o.value == v)
                        .map_or_else(|| v.clone(), |o| o.text.clone())
                })
                .unwrap_or_default(),
            ControlKind::Text => self.value.clone().unwrap_or_default(),
        }
    }

    /// What the control holds as it stands in the data, and what it can
    /// show.
    pub fn takes(&self) -> (Option<String>, crate::control::Takes) {
        use crate::control::Takes;
        // A line ends in one way in the data.
        let value = self.value.as_ref().filter(|v| !v.is_empty());
        let value = value.map(|v| v.replace("\r\n", "\n").replace('\r', "\n"));
        match self.kind {
            ControlKind::Checkbox | ControlKind::Radio => {
                (self.checked.then(|| "true".to_owned()), Takes::Tick)
            }
            ControlKind::Date => (
                self.date().map(|d| d.chars().take(10).collect()),
                Takes::Date,
            ),
            ControlKind::Choice => (value, Takes::Choice(self.options.clone())),
            ControlKind::Combo => (value, Takes::Text(false)),
            ControlKind::Text => (value, Takes::Text(self.multiline)),
        }
    }

    /// The control with the value of the data it is bound to.
    pub fn with_value(&self, value: Option<&str>) -> Self {
        Self {
            checked: self.kind.is_tick() && value == Some("true"),
            value: value.filter(|_| !self.kind.is_tick()).map(str::to_owned),
            ..self.clone()
        }
    }

    /// Checks a control that was read from `map`, and makes its value known.
    pub(crate) fn finish(self, map: &Map<String, Value>, cx: &mut Cx) -> Option<Inl> {
        let given = map
            .get("options")
            .and_then(Value::as_array)
            .is_some_and(|a| !a.is_empty());
        if !self.check(cx, given) {
            return None;
        }
        if let Some(bind) = &self.bind {
            let (mut value, takes) = self.takes();
            // No tick is a value as well, if it was asked for.
            if takes == crate::control::Takes::Tick && map.contains_key("checked") {
                value = Some(self.checked.to_string());
            }
            cx.binds.control(bind, value, takes);
        }
        Some(Inl::Control(Box::new(self)))
    }

    /// `given` says that choices were written, even if none of them
    /// could be read: then that is the one thing to say.
    fn check(&self, cx: &mut Cx, given: bool) -> bool {
        use ControlKind as K;
        let mut ok = true;
        let mut wrong = |cx: &mut Cx, key: &str, message: String, hint: Option<&str>| {
            cx.key(key, |cx| cx.error(message, hint.map(str::to_owned)));
            ok = false;
        };
        for (key, text, most) in [
            ("title", &self.title, 255),
            ("tag", &self.tag, 64),
            ("placeholder", &self.placeholder, 255),
        ] {
            // Room to write in is made of wide spaces.
            let room = |t: &str| {
                key == "placeholder" && t.chars().all(|c| matches!(c, '\u{2002}' | '\u{A0}'))
            };
            if text
                .as_ref()
                .is_some_and(|t| !one_line(t, most) && (t.is_empty() || !room(t)))
            {
                wrong(
                    cx,
                    key,
                    format!("this has 1 to {most} characters on one line"),
                    None,
                );
            }
        }
        let choices = matches!(self.kind, K::Choice | K::Combo);
        if choices && self.options.is_empty() && !given {
            wrong(
                cx,
                "options",
                "a choice needs something to choose from".into(),
                Some("add \"options\": [\"Yes\", \"No\"]"),
            );
        }
        if !choices && !self.options.is_empty() {
            wrong(
                cx,
                "options",
                "only \"choice\" and \"combo\" have options".into(),
                Some("add \"kind\": \"choice\", or remove \"options\""),
            );
        }
        if self.options.len() > MAX_CHOICES {
            wrong(
                cx,
                "options",
                format!("a control offers at most {MAX_CHOICES} choices"),
                None,
            );
        }
        // Word tells the choices apart by what is shown and by what is stored.
        let mut texts = std::collections::BTreeSet::new();
        let mut values = std::collections::BTreeSet::new();
        for (i, o) in self.options.iter().enumerate().take(MAX_CHOICES) {
            if !texts.insert(&o.text) || !values.insert(&o.value) {
                cx.key("options", |cx| {
                    cx.index(i, |cx| cx.error("this choice is there twice", None));
                });
                ok = false;
            }
        }
        let mut wrong = |cx: &mut Cx, key: &str, message: String, hint: Option<&str>| {
            cx.key(key, |cx| cx.error(message, hint.map(str::to_owned)));
            ok = false;
        };
        if let Some(value) = &self.value {
            let long = value.chars().count() > 10_000;
            let lines = value.chars().any(|c| c == '\n' || c == '\r');
            let odd = value
                .chars()
                .any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t'));
            match self.kind {
                K::Checkbox | K::Radio => wrong(
                    cx,
                    "value",
                    "a check box has no value".into(),
                    Some("write \"checked\": true"),
                ),
                K::Date if self.date().is_none() => wrong(
                    cx,
                    "value",
                    "the value of a date control is a date".into(),
                    Some("write \"2026-01-31\""),
                ),
                K::Choice if !self.options.iter().any(|o| &o.value == value) => wrong(
                    cx,
                    "value",
                    "the value is none of the choices".into(),
                    Some(
                        "write the value of one of the options, or use \"kind\": \"combo\", which also takes other text",
                    ),
                ),
                K::Text if lines && !self.multiline => wrong(
                    cx,
                    "value",
                    "the text has several lines".into(),
                    Some("add \"multiline\": true"),
                ),
                K::Combo if lines => {
                    wrong(cx, "value", "the text of a choice is one line".into(), None)
                }
                _ if long || odd => wrong(
                    cx,
                    "value",
                    "the value has at most 10000 characters and no control characters".into(),
                    None,
                ),
                _ => {}
            }
        }
        if self.checked && !self.kind.is_tick() {
            wrong(
                cx,
                "checked",
                "only a check box is ticked".into(),
                Some("add \"kind\": \"checkbox\""),
            );
        }
        if self.multiline && self.kind != K::Text {
            wrong(
                cx,
                "multiline",
                "only a text control has several lines".into(),
                None,
            );
        }
        if self.kind.is_tick() && self.placeholder.is_some() {
            wrong(
                cx,
                "placeholder",
                "a check box is never empty".into(),
                Some("remove \"placeholder\""),
            );
        }
        if let Some(format) = &self.format {
            if self.kind != K::Date {
                wrong(
                    cx,
                    "format",
                    "only a date control has a format".into(),
                    None,
                );
            } else if format.is_empty()
                || format.chars().count() > 40
                || format
                    .chars()
                    .any(|c| c.is_control() || matches!(c, '"' | '\\'))
                || format_date("2026-01-31", format, None).is_none()
            {
                wrong(
                    cx,
                    "format",
                    "a date format is made of the parts d, dd, ddd, dddd, M, MM, MMM, MMMM, yy and yyyy with signs between them".into(),
                    Some("write for example \"dd.MM.yyyy\" or \"d MMMM yyyy\"; words stand between single quotes: \"d 'de' MMMM\""),
                );
            }
        }
        ok
    }
}

/// Whether text holds nothing but words, spans, tabs and line breaks.
fn plain_only(items: &[Inl]) -> bool {
    items.iter().all(|item| match item {
        Inl::Text(_) | Inl::Linebreak | Inl::Tab => true,
        Inl::Span(s) => plain_only(&s.text.0),
        _ => false,
    })
}

/// Whether the look of a piece of this text was changed.
fn holds_was(items: &[Inl]) -> bool {
    items
        .iter()
        .any(|item| matches!(item, Inl::Span(s) if s.was.is_some() || holds_was(&s.text.0)))
}

/// Checks who signs a comment or a change, and when. The date is put
/// into the form Word stores.
fn check_signature(
    author: &Option<String>,
    initials: &Option<String>,
    date: &mut Option<String>,
    cx: &mut Cx,
) -> bool {
    let mut ok = true;
    for (key, text, most) in [("author", author, 255), ("initials", initials, 9)] {
        if text.as_ref().is_some_and(|t| {
            t.trim().is_empty()
                || t.chars().count() > most
                || t.chars().any(char::is_control)
                || !storable(t)
        }) {
            cx.key(key, |cx| {
                cx.error(format!("this has 1 to {most} characters on one line"), None);
            });
            ok = false;
        }
    }
    if let Some(given) = date {
        match normal_date(given) {
            Some(normal) => *date = Some(normal),
            None => {
                cx.key("date", |cx| {
                    cx.error_hint(
                        format!("\"{}\" is not a date", shorten(given)),
                        "write \"2026-01-31\" or \"2026-01-31T12:00:00Z\"",
                    );
                });
                ok = false;
            }
        }
    }
    ok
}

fn decode_comment(map: &Map<String, Value>, cx: &mut Cx) -> Option<Comment> {
    if cx.in_comment {
        cx.error_hint(
            "a comment cannot stand inside the text of another comment",
            "put the two side by side, or write the second as one of the \"replies\"",
        );
        return None;
    }
    if cx.in_note || in_margin(cx) {
        cx.error_hint(
            "a comment stands in the text of the document, not in a note, a header or a footer",
            "Word takes comments in the text only",
        );
        return None;
    }
    cx.in_comment = true;
    let mut comment: Comment = decode_map(map, cx, &["type"]);
    cx.in_comment = false;
    let mut ok = check_signature(&comment.author, &comment.initials, &mut comment.date, cx);
    let said = |text: &Inline, cx: &mut Cx| -> bool {
        if !plain_only(&text.0) {
            cx.error_hint(
                "a comment holds text only: words, spans, tabs and line breaks",
                "leave out links, notes, fields and pictures",
            );
            false
        } else if text.plain().trim().is_empty() {
            cx.error("a comment needs text", None);
            false
        } else {
            true
        }
    };
    if map.contains_key("comment") {
        ok &= cx.key("comment", |cx| said(&comment.comment, cx));
    }
    if comment.replies.len() > MAX_REPLIES {
        cx.key("replies", |cx| {
            cx.error(format!("a comment has at most {MAX_REPLIES} answers"), None);
        });
        ok = false;
    }
    for (i, reply) in comment.replies.iter_mut().enumerate().take(MAX_REPLIES) {
        ok &= cx.key("replies", |cx| {
            cx.index(i, |cx| {
                let signed = check_signature(&reply.author, &reply.initials, &mut reply.date, cx);
                cx.key("comment", |cx| said(&reply.comment, cx)) && signed
            })
        });
    }
    cx.comments += 1 + comment.replies.len();
    if cx.comments > MAX_COMMENTS {
        if cx.comments - 1 - comment.replies.len() <= MAX_COMMENTS {
            cx.error(
                format!("a document has at most {MAX_COMMENTS} comments and answers"),
                None,
            );
        }
        return None;
    }
    ok.then_some(comment)
}

/// The most comments a document has, answers included.
pub const MAX_COMMENTS: usize = 20_000;

object! {
    /// The heading that is current on a page, for headers and footers: the
    /// first heading that starts on the page, or else the last one before
    /// it. Word works it out page by page.
    pub struct RunningHeading {
        /// The level of heading looked for, 1 to 9.
        pub level: u8 = 1,
        /// Whether the number of the heading is shown with it, when headings are numbered.
        pub numbered: bool = true,
        /// Which heading: the "first" on the page or else the last before it, the "last" up to the end of the page, or the last one "before" the page, which is shown without its number.
        pub pick: crate::tally::RunningPick = crate::tally::RunningPick::First,
    }
    flatten(props: TextProps)
}

impl Field {
    fn check(&self, cx: &mut Cx) {
        let Some(name) = self.name else { return };
        match (&self.property, name == FieldName::Property) {
            (Some(property), true) => {
                let path = cx.key("property", |cx| cx.pointer());
                cx.property_fields.push((path, property.clone()));
            }
            (None, true) => cx.error_hint(
                "the field does not say which property it shows",
                "add \"property\" with a name from \"custom\" in \"info\"",
            ),
            (Some(_), false) => cx.key("property", |cx| {
                cx.error_hint(
                    "only the field \"property\" names a property",
                    "remove \"property\", or write \"name\": \"property\"",
                );
            }),
            (None, false) => {}
        }
        if name == FieldName::Merge && self.column.is_none() {
            cx.error_hint(
                "the field does not say which column it shows",
                "add \"column\" with the name of a column of the list",
            );
        }
        for (key, value) in [
            ("column", &self.column),
            ("before", &self.before),
            ("after", &self.after),
        ] {
            let Some(value) = value else { continue };
            cx.key(key, |cx| {
                if name != FieldName::Merge {
                    cx.error_hint(
                        format!("only the field \"merge\" has \"{key}\""),
                        &format!("remove \"{key}\", or write \"name\": \"merge\""),
                    );
                } else if value.trim().is_empty() && key == "column"
                    || value.chars().count() > 200
                    || value
                        .chars()
                        .any(|c| c.is_control() || hidden_sign(c) || "\"\\“”„{}".contains(c))
                {
                    cx.error(
                        "this is a text of 1 to 200 characters without quotes, braces and backslashes: it stands in the code of the field",
                        None,
                    );
                }
            });
        }
        if let Some(format) = &self.format {
            cx.key("format", |cx| {
                if !name.is_date() {
                    cx.error(
                        "only dates and times have a format",
                        Some("remove \"format\"".into()),
                    );
                } else if format.is_empty()
                    || format.chars().count() > 60
                    || !format
                        .chars()
                        .all(|c| c.is_alphanumeric() || " .,/-:;'()".contains(c))
                {
                    cx.error(
                        "a date format has 1 to 60 letters, digits, spaces and the signs . , / - : ; ' ( )",
                        Some("write for example \"d MMMM yyyy\" or \"yyyy-MM-dd HH:mm\"".into()),
                    );
                }
            });
        }
    }
}

keyword! {
    /// What a reference shows.
    pub enum RefForm {
        /// The number of a numbered heading, the text of another heading, the name and number of a figure, and the page for anything else.
        Normal = "normal" | "auto",
        /// The number alone: of a heading, a figure or an equation. Otherwise as "normal".
        Number = "number",
        /// The text of the element: the heading, the paragraph, or the name and number of a figure.
        Text = "text",
        /// The page the element is on.
        Page = "page",
    }
}

object! {
    /// A reference to a labelled element. It is a field: Word keeps it up
    /// to date when the document changes, and a click leads to the element.
    pub struct Ref {
        /// The label of the element.
        pub to: String,
        /// What is shown: "normal", "number", "text" or "page".
        pub form: RefForm,
        /// The word in front of what is shown, such as "Section"; for a figure or an equation in place of its own. An empty text leaves it out.
        pub supplement: Option<String>,
    }
    flatten(props: TextProps)
    required(to)
}

object! {
    /// A footnote or an endnote. Word numbers the notes and places them.
    pub struct Note {
        /// The note as blocks, for notes of several paragraphs.
        pub content: Content,
        /// The note as one paragraph of text, in place of "content".
        pub text: Option<Inline>,
        /// Without effect in Word: "footnotes" and "endnotes" of the document say how all notes are numbered.
        pub numbering: Option<String>,
        /// Without effect in Word: "restart" in "footnotes" says where the numbers start anew.
        pub within: Option<Within>,
    }
}

object! {
    /// A link to a web address or to a labelled element.
    pub struct Link {
        /// The target: an address starting with https:, http:, mailto: or tel:, or "#" and the label of an element in the document.
        pub to: String,
        /// The text shown. The target itself by default.
        pub text: Inline,
        /// A text shown when the pointer rests on the link.
        pub tooltip: Option<String>,
    }
    flatten(props: TextProps)
    required(to)
}

keyword! {
    /// What happens when the width and the height given do not match the shape of a picture.
    pub enum ImageFit {
        /// The picture fills the area; what is too much is cut off.
        Cover = "cover",
        /// All of the picture is shown, as large as fits.
        Contain = "contain",
        /// The picture is distorted to fill the area.
        Stretch = "stretch",
    }
}

keyword! {
    /// How the dots of a picture look when it is enlarged.
    pub enum ImageScaling {
        /// Their colours run into each other.
        Smooth = "smooth",
        /// They stay square, as for pixel art or a code.
        Pixelated = "pixelated",
    }
}

keyword! {
    /// How text meets a picture.
    pub enum Wrap {
        /// The picture stands in the line like a letter.
        Inline = "inline",
        /// Text flows around the box of the picture.
        Square = "square",
        /// Text flows close around the picture.
        Tight = "tight",
        /// Text stops above the picture and goes on below it.
        TopBottom = "top_bottom" | "topbottom" | "top_and_bottom",
        /// The picture lies behind the text.
        Behind = "behind",
        /// The picture lies in front of the text.
        Front = "front" | "in_front",
    }
}

keyword! {
    /// On which sides of a picture text flows.
    pub enum WrapSide {
        /// On both sides.
        Both = "both",
        /// On the left only.
        Left = "left",
        /// On the right only.
        Right = "right",
        /// On the side with more room.
        Largest = "largest",
    }
}

keyword! {
    /// What the horizontal place of a floating picture is measured from.
    pub enum XFrom {
        /// The column of text.
        Column = "column" | "text",
        /// The margins of the page.
        Margin = "margin",
        /// The edges of the paper.
        Page = "page",
    }
}

keyword! {
    /// What the vertical place of a floating picture is measured from.
    pub enum YFrom {
        /// The paragraph the picture belongs to.
        Paragraph = "paragraph",
        /// The line the picture belongs to.
        Line = "line",
        /// The margins of the page.
        Margin = "margin",
        /// The edges of the paper.
        Page = "page",
    }
}

/// Where a floating picture stands along one direction: at a distance, or
/// at the start, the middle or the end.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Place {
    /// At this distance from where the measure starts.
    Offset(Length),
    /// At the left or the top.
    Start,
    /// In the middle.
    Middle,
    /// At the right or the bottom.
    End,
}

impl Decode for Place {
    fn decode(v: &Value, cx: &mut Cx) -> Option<Self> {
        if let Value::String(s) = v {
            match s.trim().to_ascii_lowercase().as_str() {
                "left" | "top" | "start" => return Some(Self::Start),
                "center" | "centre" | "middle" => return Some(Self::Middle),
                "right" | "bottom" | "end" => return Some(Self::End),
                _ => {}
            }
        }
        Length::decode(v, cx).map(Self::Offset)
    }

    fn schema(_: &mut Defs) -> Value {
        json!({
            "description": "A place: a length such as \"2cm\", or \"left\", \"center\", \"right\" across and \"top\", \"middle\", \"bottom\" down.",
            "anyOf": [{ "type": "number" }, { "type": "string" }]
        })
    }
}

object! {
    /// How much of a picture is cut off at each side, in percent of its width or height.
    pub struct Crop {
        /// Cut off at the left.
        pub left: f64,
        /// Cut off at the right.
        pub right: f64,
        /// Cut off at the top.
        pub top: f64,
        /// Cut off at the bottom.
        pub bottom: f64,
    }
}

object! {
    /// How text meets a picture or a chart, and where it stands if it floats.
    pub struct Floating {
        /// How text meets it: "inline" (the default), or floating: "square", "tight", "top_bottom", "behind", "front".
        pub wrap: Option<Wrap>,
        /// If it floats: on which sides text flows: "both", "left", "right" or "largest".
        pub wrap_side: Option<WrapSide>,
        /// If it floats: the distance kept by the text around it.
        pub distance: Option<Size>,
        /// If it floats: its place across: a length, or "left", "center", "right".
        pub x: Option<Place>,
        /// If it floats: its place down: a length, or "top", "middle", "bottom".
        pub y: Option<Place>,
        /// What `x` is measured from: "column" (the default), "margin" or "page".
        pub x_from: Option<XFrom>,
        /// What `y` is measured from: "paragraph" (the default for a length), "line", "margin" (the default for a word) or "page".
        pub y_from: Option<YFrom>,
    }
}

impl Floating {
    /// Whether it floats: it is placed on the page and text flows around it.
    pub fn floats(&self) -> bool {
        self.wrap.is_some_and(|w| w != Wrap::Inline)
    }

    /// Checks the place of a picture or a chart (`what`), together with the
    /// properties of a block: `align`, `above` and `below`, as given.
    pub(crate) fn check(&self, what: &str, block: bool, given: [bool; 3], cx: &mut Cx) -> bool {
        let mut ok = true;
        let mut wrong = |cx: &mut Cx, key: &str, message: String, hint: &str| {
            cx.key(key, |cx| cx.error_hint(message, hint));
            ok = false;
        };
        if cx.in_group > 0 {
            for (key, given) in [
                ("wrap", self.wrap.is_some()),
                ("wrap_side", self.wrap_side.is_some()),
                ("distance", self.distance.is_some()),
                ("x_from", self.x_from.is_some()),
                ("y_from", self.y_from.is_some()),
                ("align", given[0]),
                ("above", given[1]),
                ("below", given[2]),
            ] {
                if given {
                    wrong(
                        cx,
                        key,
                        "this places a drawing in the document, but this one stands in a group"
                            .to_owned(),
                        "place it in the group with \"x\" and \"y\", and set this on the group",
                    );
                }
            }
            for (key, at) in [("x", self.x), ("y", self.y)] {
                if matches!(at, Some(Place::Start | Place::Middle | Place::End)) {
                    wrong(
                        cx,
                        key,
                        "in a group a place is a length".to_owned(),
                        "write the distance from the top left corner of the group",
                    );
                }
            }
            return ok;
        }
        if self.floats() {
            if cx.in_shape {
                wrong(
                    cx,
                    "wrap",
                    format!("a {what} in the text of a shape cannot float"),
                    "there it stands in the line; remove \"wrap\", or put both into a \"group\"",
                );
            }
        } else {
            for (key, given) in [
                ("x", self.x.is_some()),
                ("y", self.y.is_some()),
                ("x_from", self.x_from.is_some()),
                ("y_from", self.y_from.is_some()),
                ("wrap_side", self.wrap_side.is_some()),
                ("distance", self.distance.is_some()),
            ] {
                if given {
                    wrong(
                        cx,
                        key,
                        format!("this places a floating {what}, but the {what} stands in the line"),
                        &format!("say how text meets the {what}, for example \"wrap\": \"square\""),
                    );
                }
            }
        }
        for (key, given) in ["align", "above", "below"].into_iter().zip(given) {
            if !given {
                continue;
            }
            if !block {
                wrong(
                    cx,
                    key,
                    format!(
                        "this belongs to a {what} that stands as a block of its own, but this one stands in a line of text"
                    ),
                    &format!("set it on the paragraph, or make the {what} an entry of the content"),
                );
            } else if self.floats() {
                wrong(
                    cx,
                    key,
                    format!(
                        "this belongs to a {what} that stands in the text, but this one floats"
                    ),
                    &format!(
                        "place a floating {what} with \"x\" and \"y\", and keep text away with \"distance\""
                    ),
                );
            }
        }
        ok
    }

    /// The properties of the paragraph that holds a picture or a chart
    /// that is a block of its own.
    pub(crate) fn paragraph(
        &self,
        align: Option<HAlign>,
        above: Option<Size>,
        below: Option<Size>,
    ) -> ParProps {
        if self.floats() {
            // What floats hangs on a paragraph. As a block of its own it
            // gets one that takes next to no room.
            ParProps {
                above: Some(Size(Length::ZERO)),
                below: Some(Size(Length::ZERO)),
                line_spacing: Some(LineSpacing::Exact(Length::pt(1.0))),
                ..ParProps::default()
            }
        } else {
            ParProps {
                align,
                above,
                below,
                ..ParProps::default()
            }
        }
    }
}

object! {
    /// A picture: PNG, JPEG, GIF, BMP, SVG, WebP or TIFF, or a page of a PDF file.
    pub struct Image {
        /// The name of a file handed over by the caller, or a `data:` address with base64 content. Hieratic opens no files and no web addresses on its own.
        pub src: String,
        /// The page of a PDF file that is shown, counted from 1. By default the first. It becomes a PNG.
        pub page: Option<u32>,
        /// The width: a length, or a share of the width available such as "50%". By default the picture's own, at most the width available.
        pub width: Option<Width>,
        /// The height. By default it follows from the width.
        pub height: Option<Size>,
        /// What happens when width and height do not match the picture's shape: "cover" (the default) fills the area and cuts off the rest, "contain" shows all of it, "stretch" distorts.
        pub fit: Option<ImageFit>,
        /// How the picture is drawn when it is enlarged: "smooth" (the default), or "pixelated" to keep its dots square.
        pub scaling: Option<ImageScaling>,
        /// The name Word shows for the picture. In a group lines can lead to it by this name.
        pub name: Option<String>,
        /// A description for those who cannot see the picture.
        pub alt: Option<String>,
        /// Whether the picture is decoration only, and is passed over when the document is read aloud.
        pub decorative: bool,
        /// For a picture that stands as a block: where it stands if it is narrower than the space.
        pub align: Option<HAlign>,
        /// For a picture that stands as a block: the space above.
        pub above: Option<Size>,
        /// For a picture that stands as a block: the space below.
        pub below: Option<Size>,
        /// What is cut off at the sides, in percent.
        pub crop: Option<Crop>,
        /// A line around the picture.
        pub stroke: Stroke,
        /// A turn clockwise, in degrees.
        pub rotate: Option<f64>,
        /// How much of the picture shows, from 0 (nothing) to 1 (all of it, the default). Less lets what lies behind shine through.
        pub opacity: Option<f64>,
        /// Where a click on the picture leads: a web address, or "#" and a label of this document.
        pub link: Option<LinkTo>,
        /// For an SVG: a PNG or JPEG shown by programs that cannot show SVG. Named like `src`.
        pub fallback: Option<String>,
    }
    flatten(place: Floating)
    required(src)
}

/// A picture that was found and looked at: what the document says about
/// it, its bytes and its size.
#[derive(Debug, Clone, PartialEq)]
pub struct Picture {
    /// What the document says.
    pub image: Image,
    /// The bytes of the file.
    pub data: std::sync::Arc<[u8]>,
    /// The format and the size.
    pub info: crate::picture::Info,
    /// For an SVG: the bitmap for programs that cannot show it.
    pub fallback: Option<(std::sync::Arc<[u8]>, crate::picture::Info)>,
    /// How it is turned in space, if it is slanted or mirrored.
    pub tilt: Option<crate::shape::Tilt>,
    /// Whether left and right change places.
    pub mirror: bool,
}

/// The width and the height of a picture in points, and what is cut off at
/// the left, the top, the right and the bottom, as shares of it.
pub type Cut = ((f64, f64), [f64; 4]);

impl Picture {
    /// The size the picture is drawn with, where this much room is
    /// available.
    pub fn size(&self, avail: f64, page_height: f64) -> Cut {
        let image = &self.image;
        // What is cut off, as shares of the picture.
        let crop = image.crop.as_ref().map_or([0.0; 4], |c| {
            [
                c.left / 100.0,
                c.top / 100.0,
                c.right / 100.0,
                c.bottom / 100.0,
            ]
        });
        let (natural_w, natural_h) = self.info.size_pt();
        let own_w = (natural_w * (1.0 - crop[0] - crop[2])).max(0.01);
        let own_h = (natural_h * (1.0 - crop[1] - crop[3])).max(0.01);
        let wanted_w = match image.width {
            Some(Width::Fixed(l)) => Some(l.0),
            Some(Width::Ratio(r)) => Some(avail * r),
            _ => None,
        };
        let wanted_h = image.height.map(|h| h.0.0);
        let mut src = crop;
        let (w, h) = match (wanted_w, wanted_h) {
            (None, None) => {
                // Its own size, made smaller if it does not fit.
                let scale = (avail / own_w).min(page_height / own_h).min(1.0);
                (own_w * scale, own_h * scale)
            }
            (Some(w), None) => (w, w * own_h / own_w),
            (None, Some(h)) => (h * own_w / own_h, h),
            (Some(w), Some(h)) => match image.fit.unwrap_or(ImageFit::Cover) {
                ImageFit::Stretch => (w, h),
                ImageFit::Contain => {
                    let scale = (w / own_w).min(h / own_h);
                    (own_w * scale, own_h * scale)
                }
                ImageFit::Cover => {
                    // Cut off evenly what does not fit the shape.
                    let (shape, own) = (w / h, own_w / own_h);
                    if own > shape {
                        let cut = (1.0 - crop[0] - crop[2]) * (1.0 - shape / own) / 2.0;
                        src[0] += cut;
                        src[2] += cut;
                    } else {
                        let cut = (1.0 - crop[1] - crop[3]) * (1.0 - own / shape) / 2.0;
                        src[1] += cut;
                        src[3] += cut;
                    }
                    (w, h)
                }
            },
        };
        // Word takes drawings from next to nothing up to 22 inches. A
        // picture that is larger is made smaller as a whole, so that it
        // keeps its shape.
        let scale = (1584.0 / w.max(h)).min(1.0);
        (((w * scale).max(0.75), (h * scale).max(0.75)), src)
    }
}

/// Reports a word for a place that belongs to the other direction.
pub(crate) fn check_place_words(map: &Map<String, Value>, cx: &mut Cx) -> bool {
    let mut ok = true;
    for (key, others, own) in [
        ("x", ["top", "bottom"], "\"left\", \"center\" or \"right\""),
        ("y", ["left", "right"], "\"top\", \"middle\" or \"bottom\""),
    ] {
        let word = map
            .get(key)
            .and_then(Value::as_str)
            .map(|s| s.trim().to_ascii_lowercase());
        if word.is_some_and(|w| others.contains(&w.as_str())) {
            cx.key(key, |cx| {
                cx.error_hint(
                    "this word names a place in the other direction",
                    &format!("write a length, or {own}"),
                );
            });
            ok = false;
        }
    }
    ok
}

/// Counts a picture that is placed. Too many are reported once.
pub(crate) fn count_picture(cx: &mut Cx) -> bool {
    cx.pictures.count += 1;
    if cx.pictures.count == cx.pictures.max_count + 1 {
        cx.error(
            format!(
                "a document places at most {} pictures",
                cx.pictures.max_count
            ),
            None,
        );
    }
    cx.pictures.count <= cx.pictures.max_count
}

/// A picture that is placed as part of something else, such as a fill.
pub(crate) fn place_picture(
    src: &str,
    cx: &mut Cx,
) -> Option<(std::sync::Arc<[u8]>, crate::picture::Info)> {
    if !count_picture(cx) {
        return None;
    }
    find_picture(src, cx)
}

/// Finds the bytes a `src` names and looks at them.
fn find_picture(src: &str, cx: &mut Cx) -> Option<(std::sync::Arc<[u8]>, crate::picture::Info)> {
    let wanted = !cx.full();
    let found = look_up_picture(src, &mut cx.pictures, wanted);
    let here = cx.pointer();
    for told in &mut cx.pictures.mended {
        if told.path.is_empty() {
            told.path.clone_from(&here);
        }
    }
    match found {
        Ok(found) => Some(found),
        Err((message, hint)) => {
            cx.error(message, hint);
            None
        }
    }
}

/// Stands between the name of a file and the page of it that is meant.
const PAGE_OF: &str = "\0page ";

/// What a picture is looked up by: the name of its file, and its page.
pub(crate) fn page_of(src: &str, page: Option<u32>) -> std::borrow::Cow<'_, str> {
    match page {
        Some(page) if !src.contains(PAGE_OF) => format!("{src}{PAGE_OF}{page}").into(),
        _ => src.into(),
    }
}

/// Says what was left out of a page of a PDF file.
fn tell_notes(notes: Vec<String>, out: &mut Vec<crate::decode::Problem>) {
    for message in notes {
        if out.len() < 20 {
            out.push(crate::decode::Problem {
                path: String::new(),
                message,
                hint: None,
            });
        }
    }
}

/// Says what a picture lost on its way into the document.
fn tell_lost(name: &str, lost: &[&str], out: &mut Vec<crate::decode::Problem>) {
    if !lost.is_empty() && out.len() < 20 {
        out.push(crate::decode::Problem {
            path: String::new(),
            message: format!(
                "{name} is an SVG with things that do not go into a document; left out: {}",
                lost.join(", ")
            ),
            hint: Some("look at the picture in the document, or save it as plain SVG".into()),
        });
    }
}

/// The same for a name that does not stand in the request. Without `help`
/// no hint is worked out.
pub(crate) fn look_up_picture(
    src: &str,
    pictures: &mut crate::decode::Pictures,
    help: bool,
) -> Result<crate::decode::Found, (String, Option<String>)> {
    use crate::picture;
    // The same name with a page is another picture.
    let whole = src;
    let (src, page) = match src.split_once(PAGE_OF) {
        Some((src, page)) => (src, page.parse().ok()),
        None => (src, None),
    };
    let (max_bytes, max_side) = (pictures.max_bytes, pictures.max_side);
    let too_large = |n: usize| format!("the picture has {n} bytes; the limit is {max_bytes}");
    if src
        .get(..5)
        .is_some_and(|p| p.eq_ignore_ascii_case("data:"))
    {
        // Four characters of base64 make three bytes.
        if src.len() / 4 * 3 > max_bytes.saturating_add(1024) {
            return Err((too_large(src.len() / 4 * 3), None));
        }
        // The same address used again is not read again.
        if let Some(Ok(found)) = pictures.known.get(whole) {
            return Ok(found.clone());
        }
        let found = picture::data_address(src).and_then(|data| {
            if data.len() > max_bytes {
                return Err(too_large(data.len()));
            }
            let (data, notes) =
                crate::pdfpage::drawn(&data, page, &mut pictures.dots, pictures.until)?;
            tell_notes(notes, &mut pictures.mended);
            let ready = picture::ready(&data, max_side, &mut pictures.dots)?;
            tell_lost("the picture", &ready.lost, &mut pictures.mended);
            Ok((std::sync::Arc::<[u8]>::from(ready.data), ready.info))
        });
        if found.is_ok() && pictures.known.len() < picture::MAX_FILES {
            pictures.known.insert(whole.to_owned(), found.clone());
        }
        return found.map_err(|e| (e, None));
    }
    let lower = src.trim().to_ascii_lowercase();
    if ["http:", "https:", "ftp:", "file:", "//"]
        .iter()
        .any(|p| lower.starts_with(p))
    {
        return Err((
            "Hieratic opens no web addresses and no files by itself".into(),
            Some("hand the picture over under a name (--file on the command line, Files in the library) and write that name here, or use a \"data:\" address".into()),
        ));
    }
    let found = match pictures.known.get(whole) {
        Some(found) => found.clone(),
        None => {
            let found = match pictures.files.get(src) {
                None => Err(String::new()),
                Some(data) if data.len() > max_bytes => Err(too_large(data.len())),
                Some(data) if crate::pdfpage::is_pdf(data) => {
                    let dots = &mut pictures.dots;
                    let drawn = crate::pdfpage::drawn(data, page, dots, pictures.until);
                    drawn.and_then(|(png, notes)| {
                        tell_notes(notes, &mut pictures.mended);
                        let ready = picture::ready(&png, max_side, &mut pictures.dots)?;
                        Ok((ready.data.into_owned().into(), ready.info))
                    })
                }
                Some(data) => picture::ready(data, max_side, &mut pictures.dots).map(|ready| {
                    let name = format!("the picture \"{}\"", shorten(src));
                    tell_lost(&name, &ready.lost, &mut pictures.mended);
                    let data = match ready.data {
                        Cow::Borrowed(_) => data.clone(),
                        Cow::Owned(data) => data.into(),
                    };
                    (data, ready.info)
                }),
            };
            // Names come from the document: remember only as many as there
            // can be files, so that a flood of wrong names stores nothing.
            if found.is_ok() || pictures.known.len() < picture::MAX_FILES {
                pictures.known.insert(whole.to_owned(), found.clone());
            }
            found
        }
    };
    found.map_err(|why| {
        if !why.is_empty() {
            return (format!("\"{}\": {why}", shorten(src)), None);
        }
        let hint = help.then(|| {
            let names: Vec<&str> = pictures.files.names().take(2000).collect();
            match crate::decode::closest(src, names.iter().copied()) {
                Some(near) => format!("did you mean \"{}\"?", shorten(near)),
                None if names.is_empty() => "hand the picture over under this name: --file on the command line, Files in the library".into(),
                None => format!(
                    "the files handed over are: {}{}",
                    names.iter().take(8).map(|n| shorten(n)).collect::<Vec<_>>().join(", "),
                    if names.len() > 8 { ", …" } else { "" }
                ),
            }
        });
        (
            format!("no file named \"{}\" was handed over", shorten(src)),
            hint,
        )
    })
}

/// Reads an `image` element. As a block it also gives the properties of
/// the paragraph that holds it.
pub(crate) fn decode_image(
    map: &Map<String, Value>,
    cx: &mut Cx,
    block: bool,
) -> Option<(Picture, ParProps)> {
    let mut image: Image = decode_map(map, cx, &["type", "stroke"]);
    if let Some(stroke) = crate::values::drawn(map, cx) {
        image.stroke = stroke;
    }
    if !count_picture(cx) {
        return None;
    }
    if image.page.is_some()
        && let Some(file) = cx.pictures.files.get(&image.src)
        && !crate::pdfpage::is_pdf(file)
    {
        image.page = None;
        cx.key("page", |cx| {
            cx.warn(
                "has no effect: this picture is no PDF file and has no pages",
                None,
            );
        });
    }
    let mut ok = true;
    let before = cx.problem_count();
    crate::shape::check_stroke(&image.stroke, cx);
    if cx.grown != 1.0 {
        crate::shape::thicken(&mut image.stroke, "image", &None, cx.grown);
    }
    crate::shape::check_name(image.name.as_deref(), cx);
    if cx.in_group > 0 && matches!(image.width, Some(Width::Ratio(_))) {
        cx.key("width", |cx| {
            cx.error(
                "in a group sizes are lengths: there is nothing to take a share of",
                None,
            );
        });
    }
    if cx.problem_count() > before {
        ok = false;
    }
    let mut wrong = |cx: &mut Cx, key: &str, message: &str, hint: Option<&str>| {
        cx.key(key, |cx| cx.error(message, hint.map(str::to_owned)));
        ok = false;
    };
    match image.width {
        Some(Width::Auto | Width::Fraction(_)) => wrong(
            cx,
            "width",
            "the width of a picture is a length or a share such as \"50%\"",
            None,
        ),
        Some(Width::Fixed(l)) if l.0 <= 0.0 => {
            wrong(cx, "width", "a picture needs a width above zero", None)
        }
        Some(Width::Ratio(r)) if r <= 0.0 => {
            wrong(cx, "width", "a picture needs a width above zero", None)
        }
        _ => {}
    }
    if image.height.is_some_and(|h| h.0.0 <= 0.0) {
        wrong(cx, "height", "a picture needs a height above zero", None);
    }
    if image.rotate.is_some_and(|r| !(-360.0..=360.0).contains(&r)) {
        wrong(
            cx,
            "rotate",
            "a turn is a number of degrees from -360 to 360",
            None,
        );
    }
    if image.opacity.is_some_and(|o| !(0.0..=1.0).contains(&o)) {
        wrong(
            cx,
            "opacity",
            "how much of a picture shows is a number from 0 to 1",
            Some("write 0.5 for half"),
        );
    }
    if let Some(c) = &image.crop {
        let sides = [c.left, c.right, c.top, c.bottom];
        if sides.iter().any(|v| !(0.0..=99.0).contains(v))
            || c.left + c.right > 99.0
            || c.top + c.bottom > 99.0
        {
            wrong(
                cx,
                "crop",
                "what is cut off is given in percent from 0 to 99, and something must be left of the picture",
                Some("write for example {\"left\": 10, \"right\": 10}"),
            );
        }
    }
    if image.alt.as_ref().is_some_and(|a| a.chars().count() > 2000) {
        wrong(cx, "alt", "a description has at most 2000 characters", None);
    }
    if image.decorative && image.alt.as_ref().is_some_and(|a| !a.trim().is_empty()) {
        wrong(
            cx,
            "alt",
            "a picture that is decoration only has no description: it is passed over when the document is read aloud",
            Some("remove \"alt\", or remove \"decorative\""),
        );
    }
    if !check_place_words(map, cx) {
        ok = false;
    }
    let mut wrong = |cx: &mut Cx, key: &str, message: &str, hint: Option<&str>| {
        cx.key(key, |cx| cx.error(message, hint.map(str::to_owned)));
        ok = false;
    };
    for key in ["src", "fallback"] {
        if map.get(key).is_some_and(|v| !v.is_string() && !v.is_null()) {
            wrong(cx, key, "the name of a picture is a text", None);
        }
    }
    let given = [
        image.align.is_some(),
        image.above.is_some(),
        image.below.is_some(),
    ];
    if !image.place.check("picture", block, given, cx) {
        ok = false;
    }
    // A picture without a name was reported already.
    let found = if map.get("src").is_some_and(Value::is_string) {
        cx.key("src", |cx| {
            find_picture(&page_of(&image.src, image.page), cx)
        })
    } else {
        None
    };
    let fallback = match &image.fallback {
        None => None,
        Some(name) => cx.key("fallback", |cx| {
            let found = find_picture(name, cx)?;
            if !matches!(
                found.1.format,
                crate::picture::Format::Png | crate::picture::Format::Jpeg
            ) {
                cx.error("the fallback of an SVG is a PNG or a JPEG", None);
                return None;
            }
            Some(found)
        }),
    };
    if image.fallback.is_some() && fallback.is_none() {
        ok = false;
    }
    let (mut data, mut info) = found?;
    if image.scaling == Some(ImageScaling::Pixelated) && ok {
        let pictures = &mut cx.pictures;
        match pictures.pixels.of(&data, info, &mut pictures.dots) {
            Ok(new) => (data, info) = new,
            Err(why) => {
                cx.key("scaling", |cx| cx.error(why, None));
                ok = false;
            }
        }
    }
    if fallback.is_some() && info.format != crate::picture::Format::Svg {
        cx.key("fallback", |cx| {
            cx.error_hint(
                "only an SVG has a fallback",
                "remove \"fallback\"; this picture is shown by every program as it is",
            );
        });
        ok = false;
    }
    if !ok {
        return None;
    }
    let fallback = match info.format {
        crate::picture::Format::Svg if fallback.is_none() && !cx.full() => bitmap_of(&data, cx),
        _ => fallback,
    };
    let par = image.place.paragraph(image.align, image.above, image.below);
    Some((
        Picture {
            image,
            data,
            info,
            fallback,
            tilt: None,
            mirror: false,
        },
        par,
    ))
}

/// A bitmap of an SVG for programs that cannot show it, or a warning that
/// there is none.
fn bitmap_of(svg: &std::sync::Arc<[u8]>, cx: &mut Cx) -> Option<crate::decode::Found> {
    if cx.check_time() {
        return None;
    }
    let (drawn, first) = cx.pictures.bitmaps.of(svg);
    let ready = drawn.and_then(|data| {
        let info = crate::picture::probe(&data, u32::MAX)?;
        Ok((data, info))
    });
    match ready {
        Ok(found) => Some(found),
        Err(why) => {
            if first && cx.told.len() < 100 {
                let path = cx.pointer();
                cx.told.push(crate::Problem {
                    path,
                    message: format!(
                        "programs that cannot show an SVG show nothing in its place: no bitmap of it could be drawn: {why}"
                    ),
                    hint: Some("give a PNG of it as \"fallback\"".into()),
                });
            }
            None
        }
    }
}

/// The address schemes a link may use.
pub const LINK_SCHEMES: &[&str] = &["https:", "http:", "mailto:", "tel:"];

impl Link {
    /// The label this link points to, if it stays inside the document.
    pub fn internal(&self) -> Option<&str> {
        self.to.strip_prefix('#')
    }
}

/// Where something drawn leads to: a web address, or "#" and a label.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct LinkTo(pub String);

impl Decode for LinkTo {
    fn decode(v: &Value, cx: &mut Cx) -> Option<Self> {
        let Value::String(to) = v else {
            cx.expected("an address such as \"https://example.org\"", v);
            return None;
        };
        if let Some(label) = to.strip_prefix('#') {
            cx.refer(label);
            return Some(Self(to.clone()));
        }
        match link_address(to) {
            Ok(address) => Some(Self(address)),
            Err(_) if may_be_label(to) => {
                cx.refer_or_address(to);
                Some(Self(format!("#{to}")))
            }
            Err(hint) => {
                cx.error(
                    format!("\"{}\" cannot be the target of a link", shorten(to)),
                    Some(hint.into()),
                );
                None
            }
        }
    }

    fn schema(_: &mut Defs) -> Value {
        json!({ "type": "string" })
    }
}

/// Checks the address of a link and gives it back in the form it is
/// stored in: letters outside ASCII are written as bytes with "%".
pub(crate) fn link_address(to: &str) -> Result<String, &'static str> {
    const HINT: &str = "write an address that starts with https:, http:, mailto: or tel: and has no spaces, or \"#\" and a label of this document";
    let lower = to.to_ascii_lowercase();
    let Some(scheme) = LINK_SCHEMES.iter().find(|s| lower.starts_with(**s)) else {
        return Err(HINT);
    };
    let rest = &to[scheme.len()..];
    if to.len() > 2048 || to.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err(HINT);
    }
    if rest.trim_matches('/').is_empty() {
        return Err("the address ends after its first word; write all of it");
    }
    // Signs that turn text around or cannot be seen make an address look
    // like another one.
    if to.chars().any(hidden_sign) {
        return Err("the address holds signs that cannot be seen; remove them");
    }
    // A web address names a host, written in ASCII.
    if scheme.starts_with("http") {
        // What stands between "//" and the path, without a user name
        // in front and a port behind.
        let host = rest
            .strip_prefix("//")
            .map(|r| r.split(['/', '?', '#']).next().unwrap_or(""))
            .map(|h| h.rsplit('@').next().unwrap_or(h))
            .map(|h| match h.rsplit_once(':') {
                Some((name, port))
                    if !h.starts_with('[') && port.bytes().all(|b| b.is_ascii_digit()) =>
                {
                    name
                }
                _ => h,
            });
        match host {
            None | Some("") => {
                return Err("a web address names a host after \"//\": https://example.org/…");
            }
            Some(h) if !h.is_ascii() => {
                return Err(
                    "the host of the address has letters outside ASCII; write it in its \"xn--\" form, as a browser shows it when the address is copied",
                );
            }
            _ => {}
        }
    }
    if to.chars().any(|c| "\\\"<>^`{|}".contains(c)) {
        return Err("an address has no \\ \" < > ^ ` { | }; write them as % and two hex digits");
    }
    // "%" starts two hex digits.
    let bytes = to.as_bytes();
    for (i, b) in bytes.iter().enumerate() {
        if *b == b'%'
            && !(bytes.get(i + 1).is_some_and(u8::is_ascii_hexdigit)
                && bytes.get(i + 2).is_some_and(u8::is_ascii_hexdigit))
        {
            return Err(
                "in an address \"%\" is followed by two hex digits; write a plain % as %25",
            );
        }
    }
    // Square brackets only around an IPv6 host.
    if to.contains(['[', ']']) {
        let host = rest
            .strip_prefix("//")
            .map(|r| r.split(['/', '?', '#']).next().unwrap_or(""));
        let ok = host.is_some_and(|h| {
            let h = h.rsplit('@').next().unwrap_or(h);
            h.starts_with('[')
                && h.find(']').is_some_and(|end| {
                    h[1..end]
                        .chars()
                        .all(|c| c.is_ascii_hexdigit() || c == ':' || c == '.')
                        && h[1..end].contains(':')
                        && (h[end + 1..].is_empty() || h[end + 1..].starts_with(':'))
                })
                && to.matches('[').count() == 1
                && to.matches(']').count() == 1
        });
        if !ok {
            return Err(
                "square brackets stand only around an IPv6 address; write them as %5B and %5D elsewhere",
            );
        }
    }
    let mut out = String::with_capacity(to.len());
    for c in to.chars() {
        if c.is_ascii() {
            out.push(c);
        } else {
            let mut buf = [0u8; 4];
            for b in c.encode_utf8(&mut buf).bytes() {
                let _ = write!(out, "%{b:02X}");
            }
        }
    }
    if out.len() > 2048 {
        return Err(HINT);
    }
    Ok(out)
}

/// Whether the target of a link without "#" names an element of the document.
pub(crate) fn may_be_label(to: &str) -> bool {
    let word = to.split(':').next().unwrap_or(to).to_ascii_lowercase();
    !to.is_empty()
        && !to.starts_with("www.")
        && !to.contains(['/', '\\', '@', '(', '?', '%'])
        && !to.chars().any(|c| c.is_control() || c.is_whitespace())
        && ![
            "http",
            "https",
            "mailto",
            "tel",
            "ftp",
            "file",
            "data",
            "javascript",
            "vbscript",
        ]
        .contains(&word.as_str())
}

fn check_link(link: &mut Link, cx: &mut Cx) {
    let to = link.to.trim().to_owned();
    if let Some(label) = to.strip_prefix('#') {
        cx.key("to", |cx| cx.refer(label));
        link.to = to;
        return;
    }
    match link_address(&to) {
        // Without "#" it may be the label of an element as well.
        Err(_) if may_be_label(&to) => {
            cx.key("to", |cx| cx.refer_or_address(&to));
            link.to = format!("#{to}");
        }
        Ok(address) => {
            // The text shown stays as written.
            if link.text.0.is_empty() {
                link.text.0.push(Inl::Text(to));
            }
            link.to = address;
        }
        Err(hint) => {
            cx.key("to", |cx| {
                cx.error(
                    format!("\"{}\" cannot be the target of a link", shorten(&to)),
                    Some(hint.into()),
                );
            });
            link.to = to;
        }
    }
}

const INLINE_ALIASES: &[(&str, &str)] = &[
    ("block", "box"),
    ("text", "span"),
    ("bold", "strong"),
    ("b", "strong"),
    ("italic", "emph"),
    ("em", "emph"),
    ("i", "emph"),
    ("u", "underline"),
    ("superscript", "super"),
    ("sup", "super"),
    ("subscript", "sub"),
    ("strikethrough", "strike"),
    ("small_caps", "smallcaps"),
    ("br", "linebreak"),
    ("line_break", "linebreak"),
    ("a", "link"),
    ("hyperlink", "link"),
    ("pagenumber", "page_number"),
    ("pagecount", "page_count"),
    ("raw", "code"),
    ("reference", "ref"),
    ("img", "image"),
    ("picture", "image"),
    ("inline_math", "math"),
    ("text_box", "textbox"),
];

const INLINE_ONLY: &[(&str, &str)] = &[
    ("link", "A link."),
    ("linebreak", "A forced line break."),
    ("tab", "A tab."),
    (
        "repeat",
        "Dots or a line across the rest of the line; what follows stands at its end.",
    ),
    (
        "quote",
        "Words of others, between the quotation marks of the language.",
    ),
    (
        "box",
        "A box in the line: a size, a background and lines around content.",
    ),
    ("page_number", "The number of the current page."),
    ("page_count", "The number of pages."),
    ("counter", "A number that counts something of your own."),
    ("mark", "A text remembered for headers and footers."),
    ("running", "The text of a mark, in a header or a footer."),
    ("footnote", "A note at the bottom of the page."),
    ("endnote", "A note at the end of the document."),
    (
        "field",
        "A field that Word fills in: a date, the title, the name of the file.",
    ),
    (
        "running_heading",
        "The heading current on a page, for headers and footers.",
    ),
    ("ref", "A reference to a labelled element."),
    ("index_entry", "A mark for the index."),
    ("cite", "A citation of works of the bibliography."),
    ("image", "A picture."),
    ("chart", "A chart that stays a chart in Word."),
    (
        "diagram",
        "A diagram in the notation of Mermaid, whose shapes can be changed in Word.",
    ),
    ("math", "A formula in a line of text."),
    ("comment", "Text with a comment in the margin."),
    (
        "inserted",
        "Text marked as added: a tracked change the reader accepts or refuses.",
    ),
    (
        "deleted",
        "Text marked as taken out: a tracked change the reader accepts or refuses.",
    ),
    (
        "control",
        "A place the reader fills in: text, a choice, a date or a check box.",
    ),
];

const BLOCK_ELEMENTS: &[(&str, &str)] = &[
    ("paragraph", "A paragraph of text."),
    ("heading", "A section heading."),
    ("list", "A bulleted list."),
    ("enum", "A numbered list."),
    ("table", "A table."),
    ("grid", "A layout grid: a table without lines and padding."),
    (
        "block",
        "A box around blocks, with a size, a background, lines and padding.",
    ),
    ("pad", "Space around content."),
    ("stack", "Content one below the other, or side by side."),
    ("terms", "A list of terms, each with what it means."),
    (
        "pagebreak",
        "A page break, perhaps with another page setup from there on.",
    ),
    ("colbreak", "A column break."),
    ("columns", "Content set in columns."),
    ("title", "The title of the document, large and bold."),
    ("section", "A part of the document with its own page setup."),
    ("toc", "A table of contents."),
    ("index", "The index: the marked terms with their pages."),
    (
        "bibliography",
        "The list of the works that are cited, and where they come from.",
    ),
    ("quote", "A quotation set apart from the text."),
    ("code", "A block of code."),
    ("divider", "A horizontal line."),
    ("space", "Vertical space."),
    (
        "mark",
        "A text remembered for headers and footers, at the paragraph that follows.",
    ),
    ("figure", "Content with a numbered caption."),
    ("image", "A picture."),
    ("chart", "A chart that stays a chart in Word."),
    (
        "diagram",
        "A diagram in the notation of Mermaid, whose shapes can be changed in Word.",
    ),
    ("equation", "A formula on a line of its own."),
    (
        "control",
        "A control around blocks: a part that can be found, locked, filled in or repeated by the reader.",
    ),
    (
        "inserted",
        "Blocks marked as added: a tracked change the reader accepts or refuses.",
    ),
    (
        "deleted",
        "Blocks marked as taken out: a tracked change the reader accepts or refuses.",
    ),
];

const BLOCK_ALIASES: &[(&str, &str)] = &[
    ("par", "paragraph"),
    ("p", "paragraph"),
    ("h", "heading"),
    ("h1", "heading"),
    ("img", "image"),
    ("picture", "image"),
    ("bullet_list", "list"),
    ("bullets", "list"),
    ("numbered_list", "enum"),
    ("ordered_list", "enum"),
    ("page_break", "pagebreak"),
    ("column_break", "colbreak"),
    ("outline", "toc"),
    ("table_of_contents", "toc"),
    ("contents", "toc"),
    ("blockquote", "quote"),
    ("raw", "code"),
    ("hr", "divider"),
    ("rule", "divider"),
    ("vspace", "space"),
    ("v", "space"),
    ("formula", "equation"),
    ("display_math", "equation"),
    ("text_box", "textbox"),
    ("box", "block"),
    ("padding", "pad"),
    ("term_list", "terms"),
    ("description_list", "terms"),
];

/// The name of a block element, with other spellings resolved.
pub(crate) fn block_tag(s: &str) -> String {
    let tag = normal_tag(s);
    let of = BLOCK_ALIASES.iter().find(|(a, _)| *a == tag);
    of.map_or(tag, |(_, of)| (*of).to_owned())
}

fn normal_tag(s: &str) -> String {
    s.trim().to_ascii_lowercase().replace('-', "_")
}

/// The tag of an element object, with other spellings resolved.
fn tag_of(map: &Map<String, Value>, aliases: &[(&str, &str)], cx: &mut Cx) -> Option<String> {
    match map.get("type") {
        Some(Value::String(s)) => {
            let t = normal_tag(s);
            Some(
                aliases
                    .iter()
                    .find(|(a, _)| *a == t)
                    .map_or(t, |(_, to)| (*to).to_owned()),
            )
        }
        Some(other) => {
            cx.key("type", |cx| cx.expected("the name of an element", other));
            None
        }
        None => {
            cx.error(
                "an element needs the property \"type\"",
                Some("write for example {\"type\": \"paragraph\", \"text\": \"…\"}".into()),
            );
            None
        }
    }
}

/// Adds the schemas of the elements that are drawn.
fn drawn_schemas(defs: &mut Defs, options: &mut Vec<Value>) {
    for (tag, doc) in crate::shape::SHAPE_ELEMENTS {
        let body = crate::shape::shape_schema(tag, defs);
        options.push(holding_schema(tag, doc, body, defs));
    }
    options.push(element_schema(
        "group",
        "Shapes, lines and pictures that Word moves and sizes as one.",
        crate::shape::group_schema(defs),
    ));
    options.push(element_schema(
        "barcode",
        "A QR code or bar code.",
        crate::codes::Barcode::schema(defs),
    ));
    for (tag, doc) in crate::moved::ELEMENTS {
        let body = crate::moved::schema_of(tag, defs);
        options.push(element_schema(tag, doc, body));
    }
}

/// Whether an element is only text with a look.
pub(crate) fn is_span(tag: &str) -> bool {
    SPAN_KINDS.iter().any(|(k, _)| *k == tag)
}

fn is_inline_tag(tag: &str) -> bool {
    SPAN_KINDS.iter().any(|(k, _)| *k == tag)
        || INLINE_ONLY.iter().any(|(k, _)| *k == tag)
        || crate::shape::is_drawn(tag)
        || crate::moved::is_moved(tag)
}

fn is_block_tag(tag: &str) -> bool {
    BLOCK_ELEMENTS.iter().any(|(k, _)| *k == tag)
        || crate::shape::is_drawn(tag)
        || crate::moved::is_moved(tag)
}

/// The usual name of an element, with other spellings resolved.
pub(crate) fn usual_tag(map: &Map<String, Value>) -> String {
    let t = normal_tag(map.get("type").and_then(Value::as_str).unwrap_or_default());
    // A "block" in a line is a box, which is the same here.
    BLOCK_ALIASES
        .iter()
        .chain(INLINE_ALIASES.iter().filter(|(a, _)| *a != "block"))
        .find(|(a, _)| *a == t)
        .map_or(t, |(_, to)| (*to).to_owned())
}

/// Whether there is an element of this name.
pub(crate) fn is_element(tag: &str) -> bool {
    is_inline_tag(tag) || is_block_tag(tag) || tag == "barcode"
}

/// Whether an element is only a piece of text.
pub(crate) fn is_text(map: &Map<String, Value>) -> bool {
    is_inline_only(&json!({ "type": map.get("type") }))
}

fn unknown_element(tag: &str, inline: bool, cx: &mut Cx) {
    let mut names: Vec<&str> = Vec::new();
    if !inline {
        names.extend(BLOCK_ELEMENTS.iter().map(|(k, _)| *k));
    }
    for (k, _) in SPAN_KINDS.iter().chain(INLINE_ONLY) {
        if !names.contains(k) {
            names.push(k);
        }
    }
    names.extend(crate::shape::SHAPE_ELEMENTS.iter().map(|(k, _)| *k));
    names.extend(["group", "barcode"]);
    names.extend(crate::moved::ELEMENTS.iter().map(|(t, _)| *t));
    let hint = suggest(tag, &names);
    cx.key("type", |cx| {
        cx.error(format!("there is no element \"{}\"", shorten(tag)), hint);
    });
}

pub(crate) fn decode_inline_object(map: &Map<String, Value>, cx: &mut Cx) -> Option<Inl> {
    let tag = tag_of(map, INLINE_ALIASES, cx)?;
    if !cx.count_element() {
        return None;
    }
    let span = SPAN_KINDS.iter().any(|(k, _)| *k == tag);
    if !crate::track::allowed(&tag, span, cx) {
        return None;
    }
    crate::quoting::apart(&tag, cx, |cx| {
        // A quotation in a line is only words in it.
        let looks = if tag == "quote" { "span" } else { &tag };
        crate::adapt::around(looks, map, cx, |cx| decode_inline_tag(&tag, map, cx))
    })
}

object! {
    /// The end of a line.
    pub struct LineBreak {
        /// Whether the line it ends is stretched. Without effect in Word.
        pub justify: Option<bool>,
    }
}

/// Room in a line, in points: blanks as wide as the letters are high, drawn
/// wider or narrower.
fn blank(points: f64) -> Inl {
    const HEIGHT: f64 = 8.0;
    let signs = (points / (HEIGHT * 6.0)).ceil().max(1.0);
    let width = (points / (HEIGHT * signs) * 100.0)
        .round()
        .clamp(1.0, 600.0);
    Inl::Span(Span {
        text: Inline(vec![Inl::Text("\u{2003}".repeat(signs as usize))]),
        kind: "span".into(),
        props: TextProps {
            size: Some(Size(Length::pt(HEIGHT))),
            finer: crate::finer::Finer {
                font_width: Some(crate::finer::FontWidth(width as u16)),
                ..Default::default()
            },
            ..TextProps::default()
        },
        ..Span::default()
    })
}

/// Reads a piece of code in a line, with colours.
fn code_in_line(map: &Map<String, Value>, cx: &mut Cx) -> Inl {
    let code: Code = decode_map(map, cx, &["type"]);
    code.check(cx);
    let mut text = Vec::new();
    for (i, line) in code.lines().into_iter().enumerate() {
        if i > 0 {
            text.push(Inl::Linebreak);
        }
        for (piece, class) in line {
            let piece = Inl::Text(piece);
            text.push(match class.color() {
                Some(color) => Inl::Span(Span {
                    text: Inline(vec![piece]),
                    kind: "span".into(),
                    props: TextProps {
                        color: Some(color.into()),
                        ..TextProps::default()
                    },
                    ..Span::default()
                }),
                None => piece,
            });
        }
    }
    Inl::Span(Span {
        text: Inline(text),
        kind: "code".into(),
        props: code.props,
        ..Span::default()
    })
}

/// Reads an element in a line, by its name.
fn decode_inline_tag(tag: &str, map: &Map<String, Value>, cx: &mut Cx) -> Option<Inl> {
    if let Some(by) = crate::moved::enlarged_by(map) {
        return crate::moved::enlarged(map, by, cx, true).map(|(n, _)| n);
    }
    match tag {
        "quote" => crate::quoting::quote(map, cx),
        "code" if map.contains_key("language") || map.contains_key("tab") => {
            Some(code_in_line(map, cx))
        }
        "link" => {
            let mut link: Link = decode_map(map, cx, &["type"]);
            check_link(&mut link, cx);
            if link.text.0.is_empty() {
                link.text.0.push(Inl::Text(link.to.clone()));
            }
            Some(Inl::Link(link))
        }
        "space" => {
            if map
                .get("amount")
                .and_then(Value::as_str)
                .is_some_and(|s| s.trim().ends_with("fr"))
            {
                return Some(Inl::Repeat(Leader::None, Box::default()));
            }
            let s: Space = decode_map(map, cx, &["type"]);
            Some(blank(s.amount.0.0))
        }
        "linebreak" => {
            let b: LineBreak = decode_map(map, cx, &["type"]);
            if b.justify == Some(true) {
                cx.key("justify", |cx| {
                    cx.warn("has no effect: Word decides for the whole document whether lines before a break are stretched", None);
                });
            }
            Some(Inl::Linebreak)
        }
        "tab" => {
            decode_map::<Empty>(map, cx, &["type"]);
            Some(Inl::Tab)
        }
        "repeat" => crate::arrange::repeat(map, cx)
            .map(|(leader, props)| Inl::Repeat(leader, Box::new(props))),
        "page_number" => {
            let n: PageNo = decode_map(map, cx, &["type"]);
            Some(Inl::PageNumber(n.read(false, cx)))
        }
        "page_count" => {
            let n: PageNo = decode_map(map, cx, &["type"]);
            Some(Inl::PageCount(n.read(true, cx)))
        }
        "field" if crate::forms::is_form(map) => crate::forms::decode(map, cx),
        "field" => {
            if map.get("property").is_some_and(|v| !v.is_string()) {
                cx.key("property", |cx| {
                    cx.error_hint(
                        "the name of a property is a text",
                        "write the name as it stands under info.custom, in quotes",
                    );
                });
                return None;
            }
            let field: Field = decode_map(map, cx, &["type"]);
            field.check(cx);
            Some(Inl::Field(Box::new(field)))
        }
        "running_heading" => {
            let h: RunningHeading = decode_map(map, cx, &["type"]);
            if !(1..=9).contains(&h.level) {
                cx.key("level", |cx| {
                    cx.error("headings have the levels 1 to 9", None);
                });
            }
            if h.pick == crate::tally::RunningPick::Before && cx.headings_before.contains(&h.level)
            {
                return Some(Inl::Running(Box::new(crate::tally::Running {
                    name: crate::tally::heading_mark(h.level),
                    pick: h.pick,
                    prefix: None,
                    props: h.props,
                })));
            }
            Some(Inl::RunningHeading(Box::new(h)))
        }
        "counter" => crate::tally::Counter::read(map, cx).map(|c| Inl::Counter(Box::new(c))),
        "mark" => crate::tally::Mark::read(map, cx).map(|m| Inl::Mark(Box::new(m))),
        "running" => crate::tally::Running::read(map, cx).map(|r| Inl::Running(Box::new(r))),
        "cite" => {
            if in_margin(cx) {
                cx.error(
                    "a citation cannot stand in a header or a footer",
                    Some("move it into the text of the document".into()),
                );
                return None;
            }
            crate::literature::Cite::read(map, cx).map(|c| Inl::Cite(Box::new(c)))
        }
        "index_entry" => {
            if cx.in_shape || in_margin(cx) {
                cx.error_hint(
                    "a mark for the index stands in the text of the document",
                    "Word finds none in text boxes, headers and footers; put it into the paragraph next to them",
                );
                return None;
            }
            let before = cx.problem_count();
            let mut e: crate::index::IndexEntry = decode_map(map, cx, &["type"]);
            if cx.problem_count() > before || !e.settle(cx) {
                return None;
            }
            cx.indexed = true;
            Some(Inl::IndexEntry(Box::new(e)))
        }
        "ref" => {
            let r: Ref = decode_map(map, cx, &["type"]);
            let label = r.to.trim_start_matches('#').to_owned();
            // A missing "to" was reported already.
            if map.contains_key("to") {
                cx.key("to", |cx| cx.refer(&label));
            }
            if r.supplement.is_some() || r.form == RefForm::Number {
                cx.number_refs.insert(label.clone());
            }
            if let Some(word) = r.supplement.as_deref().filter(|w| !w.is_empty()) {
                check_supplement(Some(word), "Section", cx);
            }
            Some(Inl::Ref(Box::new(Ref { to: label, ..r })))
        }
        "image" => decode_image(map, cx, false).map(|(p, _)| Inl::Image(Box::new(p))),
        "chart" => crate::chart::decode_chart(map, cx, false).map(|(c, _)| Inl::Chart(Box::new(c))),
        "diagram" => {
            crate::diagram::decode_diagram(map, cx, false).map(|(d, _)| Inl::Diagram(Box::new(d)))
        }
        "group" => crate::shape::decode_group(map, cx, false).map(|(g, _)| Inl::Group(Box::new(g))),
        "barcode" => crate::codes::decode(map, cx, false).map(|(g, _)| Inl::Group(Box::new(g))),
        "box" => crate::inline_box::decode(map, cx),
        "place" | "flush" => {
            cx.error_hint(
                format!("\"{tag}\" stands between paragraphs, not in a line"),
                "make it an entry of the content of its own",
            );
            None
        }
        moved if crate::moved::is_moved(moved) => {
            match crate::moved::decode(moved, map, cx, true)? {
                crate::moved::Made::Inline(n) => Some(*n),
                crate::moved::Made::Block(b) => match *b {
                    Block::Par(p) => p.text.0.into_iter().next(),
                    _ => None,
                },
                _ => None,
            }
        }
        shape if crate::shape::is_drawn(shape) => {
            crate::shape::decode_shape(shape, map, cx, false).map(|(s, _)| Inl::Shape(Box::new(s)))
        }
        "math" => {
            let m: InlineMath = decode_map(map, cx, &["type"]);
            check_formula_alt(m.alt.as_deref(), cx);
            let formula = read_formula(&m.tex, &m.formula, map, cx)?;
            if formula
                .lines
                .iter()
                .any(|l| l.label.is_some() || l.tag.is_some())
            {
                cx.error_hint(
                    "a formula in a line of text has no label and no tag",
                    "use an \"equation\"",
                );
            }
            Some(Inl::Math(Box::new(m), Box::new(formula)))
        }
        "comment" => decode_comment(map, cx).map(|c| Inl::Comment(Box::new(c))),
        "inserted" | "deleted" if map.contains_key("content") => {
            cx.error_hint(
                "a tracked change with \"content\" holds blocks and cannot stand in a line of text",
                "put it beside the paragraph, or use \"text\" for words in the line",
            );
            None
        }
        "inserted" | "deleted" => {
            let mut change: Change = decode_map(map, cx, &["type"]);
            change.deleted = tag == "deleted";
            let mut ok = check_signature(&change.author, &None, &mut change.date, cx);
            if !plain_only(&change.text.0) {
                cx.key("text", |cx| {
                    cx.error_hint(
                        "a tracked change holds text only: words, spans, tabs and line breaks",
                        "put links, notes, fields and pictures next to the change, not into it",
                    );
                });
                ok = false;
            }
            if change.text.plain().is_empty() {
                cx.error_hint(
                    "a tracked change needs text",
                    "write for example {\"type\": \"inserted\", \"text\": \"new words\"}",
                );
                ok = false;
            }
            ok.then(|| Inl::Change(Box::new(change)))
        }
        "control" if crate::control::is_around_blocks(map) => {
            cx.error_hint(
                "a control with \"content\" or \"items\" holds blocks and cannot stand in a line of text",
                "put it beside the paragraph, or use \"value\" for a control in the line",
            );
            None
        }
        "control" => {
            let control: Control = decode_map(map, cx, &["type"]);
            control.finish(map, cx)
        }
        "footnote" | "endnote" => {
            let note = decode_note(map, cx)?;
            Some(if tag == "footnote" {
                Inl::Footnote(Box::new(note))
            } else {
                Inl::Endnote(Box::new(note))
            })
        }
        kind if SPAN_KINDS.iter().any(|(k, _)| *k == kind) => {
            if map.contains_key("kind") {
                cx.key("kind", |cx| {
                    cx.error(
                        "the kind of a piece of text is its \"type\"",
                        Some(format!("remove \"kind\"; this element is a \"{kind}\"")),
                    );
                });
            }
            let mut span: Span = decode_map(map, cx, &["type", "kind"]);
            span.kind = kind.to_owned();
            if let Some(was) = &mut span.was {
                cx.key("was", |cx| {
                    crate::track::check_signature(&was.author, &mut was.date, cx);
                    if cx.in_tracked.is_some() || holds_was(&span.text.0) {
                        crate::track::nested(cx);
                    } else if !plain_only(&span.text.0) {
                        cx.error_hint(
                            "a tracked change of the look is about text only: words, spans, tabs and line breaks",
                            "put links, notes, fields and pictures next to it",
                        );
                    }
                });
            }
            Some(Inl::Span(span))
        }
        other => {
            if is_block_tag(other) || BLOCK_ALIASES.iter().any(|(a, _)| *a == other) {
                cx.error(
                    format!("a {other} cannot stand inside a line of text"),
                    Some("put it next to the paragraph, not into its text".into()),
                );
            } else {
                unknown_element(other, true, cx);
            }
            None
        }
    }
}

/// The keys under "page" that hold headers and footers.
const MARGIN_KEYS: &[&str] = &[
    "/page/header/",
    "/page/footer/",
    "/page/first_header/",
    "/page/first_footer/",
    "/page/even_header/",
    "/page/even_footer/",
    "/page/background/",
];

/// Reads the text of a note.
fn read_note(map: &Map<String, Value>, cx: &mut Cx) -> Note {
    let mut note: Note = decode_map(map, cx, &["type", "text"]);
    if let Some(text) = map.get("text") {
        if map.contains_key("content") {
            cx.key("text", |cx| {
                cx.error(
                    "a note has \"text\" or \"content\", not both",
                    Some("remove one of them".into()),
                );
            });
        } else if let Some(inline) = cx.key("text", |cx| Inline::decode(text, cx)) {
            let par = crate::adapt::paragraph(cx);
            note.content = Content(vec![Block::Par(Par {
                text: inline,
                ..par
            })]);
        }
    }
    note
}

fn decode_note(map: &Map<String, Value>, cx: &mut Cx) -> Option<Note> {
    if cx.in_note {
        cx.error(
            "a note cannot stand inside another note",
            Some("put its text into the note it stands in".into()),
        );
        return None;
    }
    if cx.in_shape {
        cx.error(
            "a note cannot stand in the text of a shape",
            Some("Word does not allow it; put the note into the text around the shape".into()),
        );
        return None;
    }
    if in_margin(cx) {
        cx.error(
            "a note cannot stand in a header or a footer",
            Some("Word allows notes in the text of the document only".into()),
        );
        return None;
    }
    let end = map.get("type").and_then(Value::as_str) == Some("endnote");
    cx.note_events.push(crate::literature::Event::Note(end));
    cx.in_note = true;
    let style = if end { "endnote" } else { "footnote" };
    let note = crate::adapt::in_note(style, cx, |cx| read_note(map, cx));
    cx.in_note = false;
    for (key, given, hint) in [
        ("numbering", note.numbering.is_some(), "numbering"),
        ("within", note.within.is_some(), "restart"),
    ] {
        if given {
            cx.key(key, |cx| {
                cx.warn(
                    "has no effect: Word numbers all notes of a section in one way",
                    Some(format!(
                        "say it once for the document, with \"{hint}\" in \"footnotes\" or \"endnotes\""
                    )),
                );
            });
        }
    }
    let blank = |b: &Block| matches!(b, Block::Par(p) if p.text.0.iter().all(|i| matches!(i, Inl::Text(t) if t.trim().is_empty())));
    if note.content.0.iter().all(blank) {
        cx.error(
            "a note needs text",
            Some("write for example {\"type\": \"footnote\", \"text\": \"…\"}".into()),
        );
        return None;
    }
    Some(note)
}

fn decode_inline_into(v: &Value, cx: &mut Cx, out: &mut Vec<Inl>) {
    match v {
        // Every piece of text becomes a run in the file and counts.
        Value::String(s) => {
            if cx.count_element() {
                out.push(Inl::Text(s.clone()));
            }
        }
        Value::Number(n) => {
            if cx.count_element() {
                out.push(Inl::Text(n.to_string()));
            }
        }
        Value::Array(items) => {
            cx.nested(|cx| {
                for (i, item) in items.iter().enumerate() {
                    cx.index(i, |cx| decode_inline_into(item, cx, out));
                }
                Some(())
            });
        }
        Value::Object(map) => {
            if let Some(n) = cx.nested(|cx| decode_inline_object(map, cx)) {
                out.push(n);
            }
        }
        Value::Null => {}
        Value::Bool(_) => cx.expected("text", v),
    }
}

impl Decode for Inline {
    fn decode(v: &Value, cx: &mut Cx) -> Option<Self> {
        // The looks from around belong to the paragraph, not to its pieces.
        let handed = std::mem::take(&mut cx.handed);
        let out = crate::quoting::whole(cx, |cx, out| {
            decode_inline_into(v, cx, out);
        });
        cx.handed = handed;
        Some(Self(out))
    }

    fn schema(defs: &mut Defs) -> Value {
        defs.named("Inline", |defs| {
            let mut options = vec![json!({ "type": "string" }), json!({ "type": "number" })];
            for (kind, doc) in SPAN_KINDS {
                let span = Span::schema(defs);
                options.push(element_schema(kind, doc, span));
            }
            for (kind, doc) in INLINE_ONLY {
                let body = match *kind {
                    "link" => Link::schema(defs),
                    "repeat" => crate::arrange::Repeat::schema(defs),
                    "footnote" | "endnote" => Note::schema(defs),
                    "field" => {
                        let own = [Field::schema(defs), crate::forms::FormField::schema(defs)];
                        json!({ "anyOf": own })
                    }
                    "running_heading" => RunningHeading::schema(defs),
                    "page_number" | "page_count" => PageNo::schema(defs),
                    "quote" => crate::quoting::InlineQuote::schema(defs),
                    "box" => crate::inline_box::InlineBox::schema(defs),
                    "counter" => crate::tally::Counter::schema(defs),
                    "mark" => crate::tally::Mark::schema(defs),
                    "running" => crate::tally::Running::schema(defs),
                    "ref" => Ref::schema(defs),
                    "index_entry" => crate::index::IndexEntry::schema(defs),
                    "cite" => crate::literature::Cite::schema(defs),
                    "image" => Image::schema(defs),
                    "chart" => crate::chart::Chart::schema(defs),
                    "diagram" => crate::diagram::diagram_schema(defs),
                    "math" => InlineMath::schema(defs),
                    "comment" => Comment::schema(defs),
                    "inserted" | "deleted" => Change::schema(defs),
                    "control" => Control::schema(defs),
                    _ => Empty::schema(defs),
                };
                options.push(holding_schema(kind, doc, body, defs));
            }
            drawn_schemas(defs, &mut options);
            options.push(json!({ "type": "array", "items": { "$ref": "#/$defs/Inline" } }));
            json!({
                "description": "Text within a paragraph: a string, an element, or an array of these.",
                "anyOf": options
            })
        })
    }
}

/// The schema of an element: the schema of its properties and its tag.
fn element_schema(tag: &str, doc: &str, body: Value) -> Value {
    json!({
        "description": doc,
        "allOf": [body],
        "properties": { "type": { "const": tag } },
        "required": ["type"]
    })
}

/// The schema of an element, with the looks that go on from it to what is in
/// it.
fn holding_schema(tag: &str, doc: &str, body: Value, defs: &mut Defs) -> Value {
    let mut one = element_schema(tag, doc, body);
    if crate::adapt::gives(tag)
        && let handed = crate::adapt::handed_schema(defs)
        && let Some(all) = one["allOf"].as_array_mut()
    {
        all.push(handed);
    }
    one
}

object! {
    /// An element without properties.
    pub struct Empty {
    }
}

// ---------------------------------------------------------------------------
// Blocks
// ---------------------------------------------------------------------------

/// A block of a document.
#[derive(Debug, Clone, PartialEq)]
pub enum Block {
    /// A paragraph.
    Par(Par),
    /// A heading.
    Heading(Heading),
    /// A bulleted list.
    List(List),
    /// A numbered list.
    Enum(Enum),
    /// A table.
    Table(Box<Table>),
    /// A list of terms, each with what it means.
    Terms(Box<crate::arrange::Terms>),
    /// A page break.
    Pagebreak,
    /// A place from which the page is another one. It becomes a section.
    Turn(Box<crate::turns::Turn>),
    /// A column break.
    Colbreak,
    /// A part with its own page setup.
    Section(Box<Section>),
    /// A table of contents.
    Toc(Toc),
    /// The index.
    Index(crate::index::Index),
    /// The list of works.
    Bibliography(Box<crate::literature::BibliographyBlock>),
    /// A quotation.
    Quote(Quote),
    /// A block of code.
    Code(Code),
    /// A horizontal line.
    Divider(Divider),
    /// Vertical space.
    Space(Space),
    /// Content with a numbered caption.
    Figure(Box<Figure>),
    /// A formula on a line of its own, and what was read from its notation.
    Equation(Box<Equation>, Box<crate::math::Formula>),
    /// A control around blocks.
    Control(Box<crate::control::BlockControl>),
    /// Blocks that were added or taken out.
    Change(Box<crate::track::BlockChange>),
}

/// A sequence of blocks.
///
/// In JSON: a string (one paragraph), an element object, or an array. In an
/// array every entry is one block; a string is a paragraph, and a nested
/// array is one paragraph made of several runs of text.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Content(pub Vec<Block>);

/// How many lines a large first letter is high.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CapLines(pub u32);

impl Decode for CapLines {
    fn decode(v: &Value, cx: &mut Cx) -> Option<Self> {
        let n = u32::decode(v, cx)?;
        if !(2..=10).contains(&n) {
            cx.error("a large first letter is 2 to 10 lines high", None);
            return None;
        }
        Some(Self(n))
    }

    fn schema(_: &mut Defs) -> Value {
        json!({ "type": "integer", "minimum": 2, "maximum": 10 })
    }
}

object! {
    /// A large first letter.
    pub struct DropCapSpec {
        /// How many lines it is high, 2 to 10.
        pub lines: CapLines = CapLines(3),
        /// Whether it stands in the margin beside the text instead of in the text.
        pub margin: bool,
        /// The distance to the text.
        pub gap: Option<Size>,
        /// Its font. By default that of the paragraph.
        pub font: Option<FontName>,
        /// Its colour.
        pub color: Option<Color>,
        /// Whether it is bold.
        pub bold: Option<bool>,
    }
}

/// A large first letter, or none.
#[derive(Debug, Clone, PartialEq)]
pub struct DropCap(pub Option<DropCapSpec>);

impl Decode for DropCap {
    fn decode(v: &Value, cx: &mut Cx) -> Option<Self> {
        let spec = match v {
            Value::Null | Value::Bool(false) => return Some(Self(None)),
            Value::Bool(true) => return Some(Self(Some(DropCapSpec::default()))),
            Value::Number(_) => DropCapSpec {
                lines: CapLines::decode(v, cx)?,
                ..DropCapSpec::default()
            },
            Value::Object(map) => decode_map::<DropCapSpec>(map, cx, &[]),
            _ => {
                cx.expected("true, a number of lines or an object", v);
                return None;
            }
        };
        if let Some(gap) = spec.gap
            && gap.0.0 > 200.0
        {
            cx.key("gap", |cx| {
                cx.error("the distance to the text is at most 200 points", None);
            });
            return None;
        }
        Some(Self(Some(spec)))
    }

    fn schema(defs: &mut Defs) -> Value {
        json!({ "anyOf": [
            { "type": "boolean" },
            { "type": "integer", "minimum": 2, "maximum": 10 },
            DropCapSpec::schema(defs),
            { "type": "null" }
        ] })
    }
}

/// Whether a character is part of the letter before it: accents and vowel
/// signs that are characters of their own.
pub(crate) fn belongs(c: char) -> bool {
    match c {
        '\u{300}'..='\u{36F}'
        | '\u{483}'..='\u{489}'
        | '\u{591}'..='\u{5BD}'
        | '\u{5BF}'..='\u{5C7}'
        | '\u{64B}'..='\u{65F}'
        | '\u{670}'
        | '\u{200C}'
        | '\u{200D}'
        | '\u{1AB0}'..='\u{1AFF}'
        | '\u{1DC0}'..='\u{1DFF}'
        | '\u{20D0}'..='\u{20FF}'
        | '\u{3099}'
        | '\u{309A}'
        | '\u{FE00}'..='\u{FE0F}'
        | '\u{FE20}'..='\u{FE2F}' => true,
        // The scripts of India keep their signs at the same places of
        // their blocks.
        '\u{900}'..='\u{D7F}' => matches!(
            (c as u32 - 0x900) % 0x80,
            0x00..=0x03 | 0x3A..=0x3C | 0x3E..=0x4D | 0x51..=0x57 | 0x62..=0x63
        ),
        '\u{D81}'..='\u{D83}' | '\u{DCA}'..='\u{DDF}' => true,
        '\u{E31}' | '\u{E33}'..='\u{E3A}' | '\u{E47}'..='\u{E4E}' => true,
        '\u{EB1}' | '\u{EB3}'..='\u{EBC}' | '\u{EC8}'..='\u{ECE}' => true,
        '\u{102B}'..='\u{103E}' | '\u{1056}'..='\u{1059}' | '\u{17B4}'..='\u{17D3}' => true,
        _ => false,
    }
}

/// Whether the consonant after this sign is written into the same letter.
fn joins_next(c: char) -> bool {
    match c {
        '\u{900}'..='\u{D7F}' => (c as u32 - 0x900) % 0x80 == 0x4D,
        '\u{DCA}' | '\u{1039}' | '\u{17D2}' | '\u{200D}' => true,
        _ => false,
    }
}

/// The first letter of a line of text with the signs that belong to it,
/// such as a quotation mark before it and accents, and the look it has.
pub(crate) fn first_letter(text: &Inline) -> Option<(&str, &str, Option<&Span>)> {
    let (text, span) = match text.0.first()? {
        Inl::Text(t) => (t.as_str(), None),
        Inl::Span(s) => match &s.text.0[..] {
            [Inl::Text(t)] => (t.as_str(), Some(s)),
            _ => return None,
        },
        _ => return None,
    };
    let mut end = 0;
    let mut found = false;
    let mut joins = false;
    for (i, c) in text.char_indices() {
        if found {
            if std::mem::take(&mut joins) {
                // The other half of a letter of two consonants.
            } else if !belongs(c) {
                break;
            }
            joins = joins_next(c);
        } else if c.is_alphanumeric() {
            found = true;
            // Vowels that are written before the consonant.
            joins = matches!(c, '\u{E40}'..='\u{E44}' | '\u{EC0}'..='\u{EC4}');
        } else if c.is_whitespace() || c.is_control() || i > 12 {
            return None;
        }
        end = i + c.len_utf8();
    }
    found.then(|| (&text[..end], &text[end..], span))
}

/// Checks the large first letter of a paragraph.
fn check_drop_cap(p: &Par, cx: &mut Cx) {
    if !matches!(p.drop_cap, Some(DropCap(Some(_)))) {
        return;
    }
    let problem = if cx.in_shape || cx.in_cell || cx.in_note {
        Some((
            "a large first letter stands in the text of the document, its headers and footers only",
            "in tables, text boxes and notes Word puts the letter above the text",
        ))
    } else if first_letter(&p.text).is_none() {
        Some((
            "the paragraph does not begin with a letter",
            "a large first letter needs text at the beginning, without a blank, a link or a picture before it",
        ))
    } else {
        None
    };
    if let Some((message, hint)) = problem {
        cx.key("drop_cap", |cx| cx.error_hint(message, hint));
    }
}

/// Reports large first letters in the first paragraph of list entries: the
/// bullet stands there.
fn no_drop_cap(items: &[Content], cx: &mut Cx) {
    for (i, item) in items.iter().enumerate() {
        if let Some(Block::Par(p)) = item.0.first()
            && matches!(p.drop_cap, Some(DropCap(Some(_))))
        {
            cx.key("items", |cx| {
                cx.index(i, |cx| {
                    cx.error(
                        "an entry of a list cannot begin with a large letter",
                        Some("remove \"drop_cap\"".into()),
                    );
                });
            });
        }
    }
}

object! {
    /// A paragraph of text.
    pub struct Par {
        /// The text.
        pub text: Inline,
        /// A paragraph style.
        pub style: Option<StyleRef>,
        /// A name by which the paragraph can be referred to.
        pub label: Option<Label>,
        /// A large first letter that the first lines of the text run around: true for 3 lines, the number of lines, or an object with "lines", "margin", "gap", "font", "color" and "bold".
        pub drop_cap: Option<DropCap>,
        /// The look the paragraph had before, as an object with "style" and paragraph properties: marks its look as a tracked change. What is left out was as the style has it.
        pub was: Option<crate::track::ParWas>,
    }
    flatten(props: TextProps, par: ParProps)
}

object! {
    /// A section heading.
    pub struct Heading {
        /// The text of the heading.
        pub text: Inline,
        /// The level, 1 for the top, at most 9.
        pub level: u8 = 1,
        /// Whether the heading is numbered, if headings are numbered at all. Set "numbering" in the style "heading" to number headings.
        pub numbered: bool = true,
        /// How this heading is numbered, such as "1.1", or "none". Word counts all headings in one way: where the style "heading" does not say one, the longest pattern of a heading counts for all that have one.
        pub numbering: Option<String>,
        /// Whether the heading appears in the table of contents.
        pub outlined: bool = true,
        /// Whether the heading appears in the navigation pane of Word, and in the bookmarks of a PDF made from the file.
        pub bookmarked: bool = true,
        /// A name by which the heading can be referred to.
        pub label: Option<Label>,
        /// A paragraph style in place of the heading style of the level.
        pub style: Option<StyleRef>,
        /// The look the paragraph had before, as an object with "style" and paragraph properties: marks its look as a tracked change. What is left out was as the style has it.
        pub was: Option<crate::track::ParWas>,
    }
    flatten(props: TextProps, par: ParProps)
}

/// One entry of a list: its blocks.
pub type Item = Content;

/// Refuses what a list says next to a list style that says it already.
fn given_by_style(keys: &[(&str, bool)], cx: &mut Cx) {
    for (key, _) in keys.iter().filter(|(_, given)| *given) {
        cx.key(key, |cx| {
            cx.error_hint(
                "the list style gives the marks and the indents",
                "write it into \"levels\" of the list style, or leave \"style\" out",
            );
        });
    }
}

object! {
    /// A bulleted list. A list inside an item is the next level.
    pub struct List {
        /// The entries. Each is a string, an element, or an array of blocks.
        pub items: Vec<Item>,
        /// The bullet, or one for each level.
        pub marker: OneOrMany<String>,
        /// A list style, which gives the marks and indents of all levels.
        pub style: Option<ListStyleRef>,
        /// How far the bullets are indented.
        pub indent: Option<Size>,
        /// The distance from the bullet to the text.
        pub body_indent: Option<Size>,
        /// Whether the entries stand close together.
        pub tight: bool = true,
        /// The space between the entries, in place of that of the style.
        pub spacing: Option<Size>,
        /// The space above.
        pub above: Option<Size>,
        /// The space below.
        pub below: Option<Size>,
    }
    flatten(props: TextProps)
}

object! {
    /// A numbered list. A list inside an item is the next level.
    pub struct Enum {
        /// The entries. Each is a string, an element, or an array of blocks, or brings its number as {"number": 7, "content": …}; those after it count on.
        pub items: Entries,
        /// How the entries are numbered, for example "1.", "a)", "(i)" or "1.1"; "1." by default. The signs 1, a, A, i and I count; everything else is written as it is.
        pub numbering: Option<String>,
        /// A list style, which gives the marks and indents of all levels.
        pub style: Option<ListStyleRef>,
        /// The number of the first entry; 1 by default, or what the list style says.
        pub start: Option<u32>,
        /// Whether the numbers count down. They begin with how many entries there are, or with "start".
        pub reversed: bool,
        /// Whether an entry shows the numbers of the levels above it, as in 2.1.
        pub full: bool,
        /// How far the numbers are indented.
        pub indent: Option<Size>,
        /// The distance from the start of the number to the text.
        pub body_indent: Option<Size>,
        /// Whether the entries stand close together.
        pub tight: bool = true,
        /// The space between the entries, in place of that of the style.
        pub spacing: Option<Size>,
        /// The space above.
        pub above: Option<Size>,
        /// The space below.
        pub below: Option<Size>,
    }
    flatten(props: TextProps)
}

/// The entries of a numbered list, and the numbers some of them bring.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Entries {
    items: Vec<Item>,
    /// The numbers, by the place of the entry.
    pub numbers: BTreeMap<usize, u32>,
}

impl Entries {
    /// The entries, to be changed.
    pub(crate) fn all_mut(&mut self) -> &mut [Item] {
        &mut self.items
    }
}

impl std::ops::Deref for Entries {
    type Target = [Item];

    fn deref(&self) -> &[Item] {
        &self.items
    }
}

object! {
    /// An entry of a numbered list that brings its number.
    pub struct Entry {
        /// The number. The entries after it count on.
        pub number: Option<u32>,
        /// The entry.
        pub content: Content,
    }
    required(content)
}

impl Decode for Entries {
    fn decode(v: &Value, cx: &mut Cx) -> Option<Self> {
        let Value::Array(list) = v else {
            return Vec::<Item>::decode(v, cx).map(|items| Self {
                items,
                ..Self::default()
            });
        };
        let mut out = Self::default();
        for (i, v) in list.iter().enumerate() {
            let own = v
                .as_object()
                .filter(|m| m.contains_key("number") && !m.contains_key("type"));
            let item = cx.index(i, |cx| {
                let Some(map) = own else {
                    return Content::decode(v, cx);
                };
                let entry: Entry = decode_map(map, cx, &[]);
                match entry.number {
                    Some(n) if n > 32_767 => cx.key("number", |cx| {
                        cx.error("the highest number of a list in Word is 32767", None);
                    }),
                    Some(n) => {
                        out.numbers.insert(out.items.len(), n);
                    }
                    None => {}
                }
                Some(entry.content)
            });
            out.items.extend(item);
        }
        Some(out)
    }

    fn schema(defs: &mut Defs) -> Value {
        let options = [Content::schema(defs), Entry::schema(defs)];
        json!({ "type": "array", "items": { "anyOf": options } })
    }
}

/// The most sections a document may have.
pub const MAX_SECTIONS: usize = 1000;

/// The most tables of contents a document may have. Each lists every
/// heading, so their number is kept small.
pub const MAX_TOCS: usize = 16;

/// The most levels a list can have: Word knows nine.
pub const MAX_LIST_LEVELS: usize = 9;

object! {
    /// A table of contents, built by Word from the headings. Hieratic fills
    /// in the entries; Word adds the page numbers when the document is
    /// opened and its fields are updated.
    pub struct Toc {
        /// A title above the table.
        pub title: Option<String>,
        /// How many heading levels are listed.
        pub depth: u8 = 3,
        /// What is listed: "heading" by default, or the figures of one kind, such as "figure" or "table".
        pub target: Option<String>,
    }
}

keyword! {
    /// Where the caption of a figure stands.
    pub enum CaptionPosition {
        /// Under the content.
        Below = "bottom" | "below",
        /// Over the content.
        Above = "top" | "above",
    }
}

object! {
    /// Content with a numbered caption: a picture, a table, a piece of
    /// code. Word numbers the captions, and a list of figures collects them.
    pub struct Figure {
        /// What the figure shows.
        pub content: Content,
        /// The caption.
        pub caption: Option<Inline>,
        /// The kind, which is counted on its own: "figure", "table", or a word of your own such as "listing". A figure that holds only a table is a "table".
        pub kind: Option<String>,
        /// The word before the number, such as "Figure". By default the word for the kind in the language of the document.
        pub supplement: Option<String>,
        /// How the figure is numbered: "1" by default, "i", "I", "a" or "A"; "none" leaves the number out.
        pub numbering: Option<FigureNumbering>,
        /// How many levels of heading numbers stand before the number, which then starts anew with each of these headings: with 1 the figures of chapter 2 are 2.1, 2.2 and so on. By default what the style "figure" says.
        pub within: Option<Within>,
        /// Where the caption stands: "bottom", or "top", which is the default for tables.
        pub caption_position: Option<CaptionPosition>,
        /// A name by which the figure can be referred to.
        pub label: Option<Label>,
        /// The space between content and caption.
        pub gap: Option<Size>,
        /// Whether the figure appears in lists of figures.
        pub outlined: bool = true,
        /// Where it stands if the text goes on around it: at the "top" or the "bottom" of the page. By default it stands in the text.
        pub placement: Option<Placement>,
        /// What it spans then: its "column", or the "page" with all its columns.
        pub scope: crate::moved::Scope,
        /// The space to the text then, 1.5em by default.
        pub clearance: Option<Size>,
        /// The space above.
        pub above: Option<Size>,
        /// The space below.
        pub below: Option<Size>,
    }
    required(content)
}

keyword! {
    /// Where a figure stands that the text goes around.
    pub enum Placement {
        /// At the top of the page, as Word cannot choose.
        Auto = "auto",
        /// At the top of the page.
        Top = "top",
        /// At the bottom of the page.
        Bottom = "bottom",
        /// In the text.
        None = "none",
    }
}

keyword! {
    /// On which side pages are bound.
    pub enum Binding {
        /// At the left.
        Auto = "auto",
        /// At the left.
        Left = "left",
        /// At the right.
        Right = "right",
    }
}

object! {
    /// A formula in a line of text. Word keeps it as a formula, which can be
    /// changed there.
    pub struct InlineMath {
        /// The formula in the notation of LaTeX, such as "\\frac{a}{b}".
        pub tex: String,
        /// The formula put together from parts, instead of "tex".
        pub formula: Part,
        /// Another font for formulas. "Cambria Math" by default.
        pub font: Option<FontName>,
        /// The size of the formula. By default that of the text around.
        pub size: Option<Size>,
        /// The colour of the formula. By default that of the text around.
        pub color: Option<Color>,
        /// The formula in words, for those who cannot see it. Without it Word reads the formula itself aloud.
        pub alt: Option<String>,
    }
}

object! {
    /// A formula on a line of its own, with a number if it has one.
    pub struct Equation {
        /// The formula in the notation of LaTeX. "&" aligns several lines, "\\\\" ends a line.
        pub tex: String,
        /// The formula put together from parts, instead of "tex".
        pub formula: Part,
        /// Whether every line has a number of its own. "\\notag" leaves a line without one, "\\label{…}" names it and "\\tag{…}" says what stands there instead.
        pub number_lines: bool,
        /// Whether the lines may go on on the next page. A number of the whole then stands at the last line.
        pub breakable: bool,
        /// The numbering pattern, such as "(1)". An equation with a label is numbered unless this is "none".
        pub numbering: Option<String>,
        /// How many levels of heading numbers stand before the number, which then starts anew with each of these headings. By default what the style "equation" says.
        pub within: Option<Within>,
        /// The formula in words, for those who cannot see it. Without it Word reads the formula itself aloud.
        pub alt: Option<String>,
        /// A name by which the equation can be referred to.
        pub label: Option<Label>,
        /// The word in front of the number in references, such as "Equation". By default it follows from the language.
        pub supplement: Option<String>,
        /// Another font for formulas. "Cambria Math" by default.
        pub font: Option<FontName>,
        /// The size of the formula.
        pub size: Option<Size>,
        /// The colour of the formula.
        pub color: Option<Color>,
        /// The space above.
        pub above: Option<Size>,
        /// The space below.
        pub below: Option<Size>,
    }
}

/// Reads the formula of an element.
fn read_formula(
    tex: &str,
    parts: &Part,
    map: &Map<String, Value>,
    cx: &mut Cx,
) -> Option<crate::math::Formula> {
    match (map.contains_key("tex"), map.contains_key("formula")) {
        (true, true) => {
            cx.error(
                "a formula is given by \"tex\" or by \"formula\", not by both",
                None,
            );
            return None;
        }
        (false, false) => {
            cx.error("a formula needs \"tex\" or \"formula\"", None);
            return None;
        }
        (false, true) => {
            return cx.key("formula", |cx| {
                let formula = crate::math::json::formula(parts, cx)?;
                if let Some((message, hint)) = crate::docx::math::unsupported(&formula.body) {
                    cx.error_hint(message, hint);
                    return None;
                }
                Some(formula)
            });
        }
        (true, false) => {}
    }
    // A formula that is missing or no text was reported already.
    if !matches!(map.get("tex"), Some(Value::String(_) | Value::Number(_))) {
        return None;
    }
    // What is read takes many times the room of its text, so every few
    // letters count like an element.
    if !cx.count_elements(tex.len() / 4) {
        return None;
    }
    match crate::math::parse(tex) {
        Ok(formula) => match crate::docx::math::unsupported(&formula.body) {
            None => Some(formula),
            Some((message, hint)) => {
                cx.key("tex", |cx| cx.error_hint(message, hint));
                None
            }
        },
        Err((message, hint)) => {
            cx.key("tex", |cx| cx.error(message, hint));
            None
        }
    }
}

impl Equation {
    /// The description, if there is one.
    pub fn said(&self) -> Option<&str> {
        self.alt.as_deref().map(str::trim).filter(|a| !a.is_empty())
    }

    /// Whether it stands in a table without lines, which holds its number
    /// or its description.
    pub fn in_table(&self) -> bool {
        self.by_line() || self.pattern().is_some() || self.said().is_some()
    }

    /// The pattern of the number, or `None` for an equation without one.
    pub fn pattern(&self) -> Option<&str> {
        match self.numbering.as_deref().map(str::trim) {
            Some(p) if p.eq_ignore_ascii_case("none") => None,
            Some(p) => Some(p),
            None => (self.number_lines || self.label.is_some()).then_some("(1)"),
        }
    }

    /// Whether each line is a row of the table.
    pub fn by_line(&self) -> bool {
        self.number_lines || self.breakable
    }

    /// Checks what is said about the lines, and makes their labels known.
    fn check_lines(
        &mut self,
        formula: &crate::math::Formula,
        map: &Map<String, Value>,
        cx: &mut Cx,
    ) {
        // One line has nowhere to break.
        self.breakable &= formula.lines.len() > 1;
        let key = if map.contains_key("tex") {
            "tex"
        } else {
            "formula"
        };
        if !self.number_lines {
            if formula
                .lines
                .iter()
                .any(|l| l.label.is_some() || l.tag.is_some())
            {
                cx.key(key, |cx| {
                    cx.error_hint(
                        "labels and tags of lines need numbers of lines",
                        "set \"number_lines\": true; for the formula as a whole use \"label\" and \"numbering\" of the equation",
                    );
                });
            }
            return;
        }
        if self.label.is_some() {
            cx.key("label", |cx| {
                cx.error_hint(
                    "with \"number_lines\" every line has a label of its own",
                    "write \\label{…} in the line, or \"label\" beside its \"cells\"",
                );
            });
        }
        cx.key(key, |cx| {
            for label in formula.lines.iter().filter_map(|l| l.label.as_ref()) {
                Label::decode(&Value::String(label.clone()), cx);
            }
        });
    }

    /// The word before the number in references, for a document in the
    /// language `lang`.
    pub fn supplement(&self, lang: Option<&str>) -> String {
        self.supplement
            .clone()
            .unwrap_or_else(|| default_supplement("equation", lang))
    }

    fn check(&self, cx: &mut Cx) {
        if let Some(pattern) = self.pattern() {
            let problem = match crate::numbering::Pattern::parse(pattern) {
                Err(problem) => Some(problem),
                Ok(p) if p.signs() != 1 => {
                    Some("the number of an equation has one counting sign".to_owned())
                }
                Ok(p) => {
                    cx.key("numbering", |cx| fixed_number(p.counter(0), cx));
                    None
                }
            };
            if let Some(problem) = problem {
                cx.key("numbering", |cx| {
                    cx.error_hint(
                        problem,
                        "write \"(1)\", \"[1]\", \"(a)\", or \"none\" for no number",
                    );
                });
            }
            if in_margin(cx) {
                cx.error_hint(
                    "an equation in a header or a footer has no number",
                    "leave out \"numbering\" and \"label\"",
                );
            }
        }
        check_supplement(self.supplement.as_deref(), "Equation", cx);
        check_formula_alt(self.alt.as_deref(), cx);
    }
}

/// Checks the description of a formula. It becomes the title of the control
/// around it.
fn check_formula_alt(alt: Option<&str>, cx: &mut Cx) {
    if alt.is_some_and(|a| a.chars().any(char::is_control)) {
        cx.key("alt", |cx| {
            cx.error_hint(
                "the description of a formula stands in one line, without tabs or line breaks",
                "write it as one sentence",
            );
        });
    }
}

/// How many levels of headings a number is counted within: 0 to 9.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Within(pub u8);

impl Decode for Within {
    fn decode(v: &Value, cx: &mut Cx) -> Option<Self> {
        match v.as_u64() {
            Some(n @ 0..=9) => Some(Self(n as u8)),
            _ => {
                cx.expected("a level of headings from 0 to 9", v);
                None
            }
        }
    }

    fn schema(_: &mut Defs) -> Value {
        json!({ "type": "integer", "minimum": 0, "maximum": 9 })
    }
}

/// How a figure is numbered; `None` inside means not at all.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FigureNumbering(pub Option<PageNumbering>);

impl Decode for FigureNumbering {
    fn decode(v: &Value, cx: &mut Cx) -> Option<Self> {
        if let Value::String(s) = v
            && s.trim().eq_ignore_ascii_case("none")
        {
            return Some(Self(None));
        }
        let Some(n) = counter(v) else {
            cx.error_hint(
                "this is not a numbering for figures",
                "write \"1\", \"i\", \"I\", \"a\", \"A\", or \"none\" for no number",
            );
            return None;
        };
        fixed_number(n, cx);
        Some(Self(Some(n)))
    }

    fn schema(_: &mut Defs) -> Value {
        json!({ "type": ["string", "integer"], "description": format!("How figures are numbered: \"none\", \"001\", \"α\", \"Α\", {COUNTERS}.") })
    }
}

/// Word counts with a hidden field where it has no format for the number, and
/// the number itself is text. In a file that is changed it would have to be
/// known how many stand before it.
pub(crate) fn fixed_number(n: PageNumbering, cx: &mut Cx) {
    if cx.in_change && n.switch().is_none() {
        cx.error_hint(
            "Word has no field that counts this way",
            "in a file that is changed, count with \"1\", \"01\", \"a\", \"A\", \"i\" or \"I\"",
        );
    }
}

/// The words for figures, tables and equations in the languages Hieratic
/// knows.
const SUPPLEMENTS: &[(&str, &str, &str, &str)] = &[
    ("en", "Figure", "Table", "Equation"),
    ("de", "Abbildung", "Tabelle", "Gleichung"),
    ("fr", "Figure", "Tableau", "Équation"),
    ("es", "Figura", "Tabla", "Ecuación"),
    ("it", "Figura", "Tabella", "Equazione"),
    ("pt", "Figura", "Tabela", "Equação"),
    ("nl", "Figuur", "Tabel", "Vergelijking"),
    ("pl", "Rysunek", "Tabela", "Równanie"),
    ("sv", "Figur", "Tabell", "Ekvation"),
    ("da", "Figur", "Tabel", "Ligning"),
];

/// The word for a kind of figure in the language `lang`: "Figure",
/// "Tabelle", or the kind itself with a capital.
fn default_supplement(kind: &str, lang: Option<&str>) -> String {
    // The language is the first part of a tag such as "de-AT".
    let lang = lang.unwrap_or("en").to_ascii_lowercase();
    let lang = lang.split(['-', '_']).next().unwrap_or("en");
    let words = SUPPLEMENTS
        .iter()
        .find(|(l, ..)| *l == lang)
        .unwrap_or(&SUPPLEMENTS[0]);
    match kind {
        "figure" => words.1.to_owned(),
        "table" => words.2.to_owned(),
        "equation" => words.3.to_owned(),
        other => {
            let mut c = other.chars();
            c.next().map_or_else(String::new, |f| {
                f.to_uppercase()
                    .chain(c)
                    .collect::<String>()
                    .replace('_', " ")
            })
        }
    }
}

/// The name of the sequence Word counts the figures of a kind in. It
/// follows from the kind alone, so that all figures of a kind are counted
/// together whatever word stands before their numbers: the usual word for
/// the kind in the language of the document, which Word's own dialogs
/// recognise.
pub fn sequence_name(kind: &str, lang: Option<&str>) -> String {
    let name: String = default_supplement(kind, lang)
        .chars()
        .map(|c| if is_name_char(c) { c } else { '_' })
        .take(30)
        .collect();
    if name.chars().next().is_some_and(char::is_alphabetic) {
        name
    } else {
        kind.to_owned()
    }
}

impl Figure {
    /// The kind: given, or worked out from the content.
    pub fn kind(&self) -> &str {
        match &self.kind {
            Some(k) => k,
            None if matches!(self.content.0.as_slice(), [Block::Table(t)] if !t.role.plain) => {
                "table"
            }
            None => "figure",
        }
    }

    /// The word before the number, for a document in the language `lang`.
    pub fn supplement(&self, lang: Option<&str>) -> String {
        if let Some(s) = &self.supplement {
            return s.clone();
        }
        let kind = self.kind();
        default_supplement(kind, lang)
    }

    /// The format of the number, or `None` for a figure without a number.
    pub fn number_format(&self) -> Option<PageNumbering> {
        match self.numbering {
            Some(FigureNumbering(n)) => n,
            None => Some(PageNumbering::Decimal),
        }
    }

    /// Whether the caption stands above the content.
    pub fn caption_above(&self) -> bool {
        match self.caption_position {
            Some(p) => p == CaptionPosition::Above,
            None => self.kind() == "table",
        }
    }

    fn check(&self, cx: &mut Cx) {
        if self.content.0.is_empty() {
            cx.key("content", |cx| {
                cx.error("a figure needs content", None);
            });
        }
        if in_margin(cx) {
            cx.error(
                "a figure cannot stand in a header or a footer",
                Some("put the content there without a figure around it".into()),
            );
        }
        if let Some(kind) = &self.kind
            && matches!(kind.as_str(), "heading" | "headings")
        {
            cx.key("kind", |cx| {
                cx.error_hint(
                    "\"heading\" is taken: a list with that target lists the headings",
                    "use another word, such as \"figure\", \"table\" or \"listing\"",
                );
            });
        } else if let Some(kind) = &self.kind
            && !valid_kind(kind)
        {
            cx.key("kind", |cx| {
                cx.error_hint(
                    format!("\"{}\" cannot be the kind of a figure", shorten(kind)),
                    "use up to 30 small letters, digits or \"_\", starting with a letter, such as \"figure\", \"table\" or \"listing\"",
                );
            });
        }
        check_supplement(self.supplement.as_deref(), "Figure", cx);
        // A reference inside the caption it points at would refer to
        // itself.
        if let (Some(label), Some(caption)) = (&self.label, &self.caption)
            && refers_to(&caption.0, &label.0)
        {
            cx.key("caption", own_reference);
        }
    }
}

/// Checks the word before a number.
fn check_supplement(word: Option<&str>, usual: &str, cx: &mut Cx) {
    let Some(s) = word else { return };
    let problem = if s.trim().is_empty() {
        "the word before the number is empty"
    } else if s.chars().count() > 40 {
        "the word before the number has at most 40 characters"
    } else if s.chars().any(char::is_control) {
        "the word before the number stands in one line, without tabs or line breaks"
    } else {
        return;
    };
    cx.key("supplement", |cx| {
        cx.error_hint(
            problem,
            &format!(
                "write a word such as \"{usual}\", or leave it out for the usual word; \"numbering\": \"none\" leaves out word and number"
            ),
        );
    });
}

/// Whether a line of text holds a reference to `label`.
fn refers_to(items: &[Inl], label: &str) -> bool {
    items.iter().any(|item| match item {
        Inl::Ref(r) => r.to == label && r.form != RefForm::Page,
        Inl::Span(s) => refers_to(&s.text.0, label),
        Inl::Link(l) => refers_to(&l.text.0, label),
        Inl::Comment(c) => refers_to(&c.text.0, label),
        _ => false,
    })
}

fn own_reference(cx: &mut Cx) {
    cx.error_hint(
        "this text refers to the element it stands in",
        "a reference shows the text of its target, so it cannot be part of that text; remove it or point it elsewhere",
    );
}

/// Whether `kind` can name a kind of figure.
pub fn valid_kind(kind: &str) -> bool {
    kind.len() <= 30
        && kind.starts_with(|c: char| c.is_ascii_lowercase())
        && kind
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

object! {
    /// A quotation set apart from the text.
    pub struct Quote {
        /// The quoted blocks.
        pub content: Content,
        /// Who said it.
        pub attribution: Option<Inline>,
        /// Whether it is set apart, as a quotation between paragraphs is here anyway. With false it is a paragraph between quotation marks.
        pub block: bool = true,
        /// Whether the quotation marks of the language stand around it. By default not.
        pub quotes: Option<bool>,
        /// The space above.
        pub above: Option<Size>,
        /// The space below.
        pub below: Option<Size>,
    }
}

object! {
    /// The title of the document. It is no heading: it has no number and
    /// is not in the table of contents.
    pub struct Title {
        /// The text. By default the title in "info".
        pub text: Inline,
        /// A name by which the title can be referred to.
        pub label: Option<Label>,
    }
    flatten(props: TextProps, par: ParProps)
}

impl Code {
    fn check(&self, cx: &mut Cx) {
        if let Some(name) = &self.language
            && !crate::highlight::knows(name)
        {
            let hint = cx.suggest(name, &crate::highlight::names());
            cx.key("language", |cx| {
                cx.warn(
                    format!("there are no colours for code in \"{}\"", shorten(name)),
                    hint,
                );
            });
        }
        if !self.tab.is_none_or(|t| (1..=32).contains(&t)) {
            cx.key("tab", |cx| cx.error("a tab reaches 1 to 32 columns", None));
        }
        let last = self.first_line as usize + self.text.lines().count();
        if self.first_line > 32_767 {
            cx.key("first_line", |cx| {
                cx.error("the first number of a list in Word is at most 32767", None);
            });
        } else if let Some(n) = self
            .marked_lines
            .iter()
            .find(|n| **n < self.first_line || **n as usize >= last)
        {
            cx.key("marked_lines", |cx| {
                cx.warn(format!("has no effect: there is no line {n}"), None);
            });
        }
    }

    /// The lines of the code in coloured pieces.
    pub(crate) fn lines(&self) -> Vec<crate::highlight::Line> {
        let text = match self.tab {
            Some(tab) => crate::highlight::even_out(&self.text, tab.clamp(1, 32) as usize),
            None => self.text.replace("\r\n", "\n").replace('\r', "\n"),
        };
        // An end of line at the very end begins no further line.
        let text = text.strip_suffix('\n').unwrap_or(&text);
        crate::highlight::lines(text, self.language.as_deref())
    }
}

/// Reads the title: a paragraph with the style of titles.
fn title(map: &Map<String, Value>, cx: &mut Cx) -> Block {
    let t: Title = decode_map(map, cx, &["type"]);
    check_par_props(&t.par, cx);
    let mut text = t.text;
    if text.0.is_empty() {
        cx.titles.push(cx.pointer());
        text.0.push(Inl::Field(Box::new(Field {
            name: Some(FieldName::Title),
            ..Field::default()
        })));
    }
    Block::Par(Par {
        text,
        style: Some(StyleRef("title".into())),
        label: t.label,
        props: t.props,
        par: t.par,
        ..Par::default()
    })
}

object! {
    /// A block of code. Line breaks and spaces are kept.
    pub struct Code {
        /// The code.
        pub text: String,
        /// The language, for colours: "rust", "python", "json", "sql", "html" and others. Without it all has one colour.
        pub language: Option<String>,
        /// Whether the lines are numbered.
        pub line_numbers: bool,
        /// The number of the first line.
        pub first_line: u32 = 1,
        /// The numbers of the lines that are marked with a background.
        pub marked_lines: Vec<u32>,
        /// The background of marked lines, a light yellow by default.
        pub marked_fill: Option<Color>,
        /// Up to which column a tab reaches: a multiple of this number. Without it a tab stays a tab of Word.
        pub tab: Option<u32>,
    }
    flatten(props: TextProps, par: ParProps)
    required(text)
}

object! {
    /// A horizontal line across the text. With "length", "angle", "start" or "end" it is drawn as a "line".
    pub struct Divider {
        /// The line.
        pub stroke: Stroke,
        /// The space above.
        pub above: Option<Size>,
        /// The space below.
        pub below: Option<Size>,
    }
}

object! {
    /// Ends a column: the text goes on in the next one.
    pub struct ColumnBreak {
        /// Whether the break does nothing in a column that is still empty.
        pub weak: bool,
    }
}

object! {
    /// Vertical space.
    pub struct Space {
        /// How much.
        pub amount: Size = Size(Length::pt(12.0)),
        /// Whether the space goes away at the start and the end of the content, beside a page break, and beside larger space.
        pub weak: bool,
    }
}

// ---------------------------------------------------------------------------
// Tables
// ---------------------------------------------------------------------------

/// The most columns a table can have: Word stops at 63.
pub const MAX_COLUMNS: usize = 63;

/// The columns of a table: how many, or the width of each.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Columns(pub Vec<Width>);

impl Decode for Columns {
    fn decode(v: &Value, cx: &mut Cx) -> Option<Self> {
        let cols = match v {
            Value::Number(_) => {
                let n = u8::decode(v, cx)?;
                vec![Width::Auto; usize::from(n)]
            }
            _ => Vec::<Width>::decode(v, cx)?,
        };
        if cols.is_empty() || cols.len() > MAX_COLUMNS {
            cx.error(format!("a table has 1 to {MAX_COLUMNS} columns"), None);
            return None;
        }
        Some(Self(cols))
    }

    fn schema(defs: &mut Defs) -> Value {
        let width = Width::schema(defs);
        json!({
            "description": "The columns: how many, or an array with the width of each.",
            "anyOf": [{ "type": "integer", "minimum": 1, "maximum": MAX_COLUMNS }, { "type": "array", "items": width }]
        })
    }
}

object! {
    /// A cell of a table.
    pub struct Cell {
        /// What the cell holds.
        pub content: Content,
        /// How many columns the cell spans.
        pub colspan: u8 = 1,
        /// How many rows the cell spans.
        pub rowspan: u16 = 1,
        /// The column the cell begins in, counted from 1. Those after it go on from there.
        pub column: Option<u8>,
        /// The background colour.
        pub fill: Option<Color>,
        /// Lines around the cell.
        pub stroke: Option<Sides<Stroke>>,
        /// How the content is aligned from left to right.
        pub align: Option<HAlign>,
        /// How the content is aligned from top to bottom.
        pub valign: Option<VAlign>,
        /// The distance from the edge of the cell to its content.
        pub inset: Option<Sides<Size>>,
        /// Whether the cell may continue on the next page. In Word its whole row stays together then.
        pub breakable: Option<bool>,
        /// What the cell is a heading of. Without effect in Word: there header rows name columns, and "header_columns" name rows.
        pub heads: Option<Heads>,
    }
    flatten(props: TextProps)
}

keyword! {
    /// What a cell is a heading of.
    pub enum Heads {
        /// Nothing.
        None = "none",
        /// Its column.
        Column = "column",
        /// Its row.
        Row = "row",
        /// Both.
        Both = "both",
    }
}

/// A cell written in JSON: its content, or an object with "content" and
/// other properties.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct CellSpec(pub Cell);

impl CellSpec {
    fn read(v: &Value, cx: &mut Cx) -> Option<Self> {
        // Every cell counts, also an empty one.
        if !cx.count_element() {
            return None;
        }
        if let Value::Object(map) = v
            && is_cell(map)
        {
            let cell: Cell = decode_map(map, cx, &["type"]);
            if cell.colspan == 0 || usize::from(cell.colspan) > MAX_COLUMNS {
                cx.key("colspan", |cx| {
                    cx.error(format!("a cell spans 1 to {MAX_COLUMNS} columns"), None);
                });
                return None;
            }
            if cell.rowspan == 0 {
                cx.key("rowspan", |cx| {
                    cx.error("a cell spans at least 1 row", None)
                });
                return None;
            }
            if cell.heads.is_some() {
                cx.key("heads", |cx| {
                        cx.warn(
                            "has no effect: Word reads out the header rows as names of columns, and no single cell",
                            Some("put the names of the columns into \"header\", and say with \"header_columns\" how many columns name their rows".into()),
                        );
                    });
            }
            return Some(Self(cell));
        }
        Content::decode(v, cx).map(|content| {
            Self(Cell {
                content,
                ..Cell::default()
            })
        })
    }
}

/// Whether an object where a cell stands is one, and not an element in it.
fn is_cell(map: &Map<String, Value>) -> bool {
    match map.get("type") {
        Some(Value::String(t)) => t == "cell",
        Some(_) => false,
        None => true,
    }
}

impl Decode for CellSpec {
    fn decode(v: &Value, cx: &mut Cx) -> Option<Self> {
        let around = std::mem::replace(&mut cx.in_cell, true);
        let map = v.as_object().filter(|m| is_cell(m));
        let cell = crate::room::in_cell(map, cx, |cx| match map {
            Some(map) => crate::adapt::around("cell", map, cx, |cx| Self::read(v, cx)),
            None => Self::read(v, cx),
        });
        cx.in_cell = around;
        cell
    }

    fn schema(defs: &mut Defs) -> Value {
        let content = Content::schema(defs);
        let cell = Cell::schema(defs);
        json!({ "description": "A cell: its content, or an object with \"content\" and other properties.", "anyOf": [content, cell] })
    }
}

object! {
    /// A row of a table with properties of its own.
    pub struct Row {
        /// The cells.
        pub cells: Vec<CellSpec>,
        /// The least height of the row.
        pub height: Option<Size>,
        /// Whether the height is exact, so that content which does not fit is cut off.
        pub exact_height: bool,
        /// Whether the row may break across pages.
        pub breakable: Option<bool>,
        /// The background of all its cells.
        pub fill: Option<Color>,
        /// Makes the row a heading of those after it, at a level from 1 to 6: bold, and on the page of what follows.
        pub header: Option<u8>,
        /// Marks the row as a tracked change: "inserted", "deleted", or an object with "kind", "author" and "date".
        pub change: Option<crate::track::RowChanged>,
    }
    flatten(props: TextProps)
}

/// A row written in JSON: an array of cells, or an object with "cells".
#[derive(Debug, Clone, PartialEq, Default)]
pub struct RowSpec(pub Row);

impl Decode for RowSpec {
    fn decode(v: &Value, cx: &mut Cx) -> Option<Self> {
        // Every row counts, also an empty one.
        if !cx.count_element() {
            return None;
        }
        cx.grid.turn();
        match v {
            Value::Array(_) => Vec::<CellSpec>::decode(v, cx).map(|cells| {
                Self(Row {
                    cells,
                    ..Row::default()
                })
            }),
            Value::Object(map) => {
                let around = cx.in_tracked;
                if let Some(change) = map.get("change") {
                    if around.is_some() {
                        cx.key("change", crate::track::nested);
                        return None;
                    }
                    // What stands in the row goes or comes with it.
                    cx.in_tracked = crate::track::row_kind(change);
                }
                let row = crate::adapt::in_row(map, cx, |cx| decode_map(map, cx, &["type"]));
                cx.in_tracked = around;
                Some(Self(row))
            }
            _ => {
                cx.expected("a row: an array of cells", v);
                None
            }
        }
    }

    fn schema(defs: &mut Defs) -> Value {
        let cell = CellSpec::schema(defs);
        let row = Row::schema(defs);
        json!({ "description": "A row: an array of cells, or an object with \"cells\".", "anyOf": [{ "type": "array", "items": cell }, row] })
    }
}

object! {
    /// The lines of a table by where they are.
    pub struct TableLines {
        /// The frame around the table.
        pub outer: Stroke,
        /// The lines between rows.
        pub rows: Stroke,
        /// The lines between columns.
        pub columns: Stroke,
        /// The line under the header rows.
        pub header: Stroke,
        /// The line above the footer rows.
        pub footer: Stroke,
        /// The line at the top, if it differs from the frame.
        pub top: Stroke,
        /// The line at the bottom, if it differs from the frame.
        pub bottom: Stroke,
    }
}

/// The lines of a table: one line for all of them, or lines by place.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct TableStroke {
    /// The line everywhere that nothing else is said.
    pub all: Stroke,
    /// Lines by place.
    pub lines: TableLines,
}

impl Decode for TableStroke {
    fn decode(v: &Value, cx: &mut Cx) -> Option<Self> {
        let mut names = Vec::new();
        TableLines::field_names(&mut names);
        if let Value::Object(map) = v
            && (map.keys().any(|k| names.contains(&k.as_str())) || map.contains_key("all"))
        {
            let mut rest = map.clone();
            let all = match rest.remove("all") {
                Some(a) => cx.key("all", |cx| Stroke::decode(&a, cx))?,
                None => Stroke::Unset,
            };
            return Some(Self {
                all,
                lines: decode_map(&rest, cx, &[]),
            });
        }
        Stroke::decode(v, cx).map(|all| Self {
            all,
            lines: TableLines::default(),
        })
    }

    fn schema(defs: &mut Defs) -> Value {
        let stroke = Stroke::schema(defs);
        let lines = TableLines::schema(defs);
        json!({
            "description": "The lines of a table: one line for all of them, or an object with all, outer, rows, columns, header, footer, top and bottom.",
            "anyOf": [stroke, lines]
        })
    }
}

object! {
    /// The background of the cells of a table by where they are.
    pub struct CellFill {
        /// All cells.
        pub all: Option<Color>,
        /// Rows 1, 3, 5 and so on of the body.
        pub odd: Option<Color>,
        /// Rows 2, 4, 6 and so on of the body.
        pub even: Option<Color>,
        /// The header rows.
        pub header: Option<Color>,
        /// The footer rows.
        pub footer: Option<Color>,
    }
}

/// The background of a table: one colour, or colours by place.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct TableFill(pub CellFill);

impl Decode for TableFill {
    fn decode(v: &Value, cx: &mut Cx) -> Option<Self> {
        match v {
            Value::Object(_) => CellFill::decode(v, cx).map(Self),
            _ => Color::decode(v, cx).map(|c| {
                Self(CellFill {
                    all: Some(c),
                    ..CellFill::default()
                })
            }),
        }
    }

    fn schema(defs: &mut Defs) -> Value {
        let color = Color::schema(defs);
        let fill = CellFill::schema(defs);
        json!({ "description": "The background of the cells: one colour, or an object with all, odd, even, header and footer.", "anyOf": [color, fill] })
    }
}

object! {
    /// A table.
    pub struct Table {
        /// The columns: how many, or the width of each. Worked out from the rows by default.
        pub columns: Option<Columns>,
        /// The rows of the body. Each row is an array of cells.
        pub rows: Vec<RowSpec>,
        /// Header rows, shown in bold and repeated on every page the table runs over.
        pub header: Vec<RowSpec>,
        /// Rows at the end, such as a total. Word does not repeat them on other pages.
        pub footer: Vec<RowSpec>,
        /// How many of the first columns name their rows: they are bold, and read out as names.
        pub header_columns: Option<u8>,
        /// Lines at single places: [{"under": 1, "from": 2, "stroke": "0.5pt"}].
        pub rules: Vec<crate::rows::Rule>,
        /// Whether the header rows are repeated on every page: true or false, or "header". Word does not repeat a footer.
        pub repeat: crate::rows::HeaderRepeat = crate::rows::HeaderRepeat(true),
        /// The least height of each row, header rows first: an array of lengths and "auto", or one for all. The last one counts for all rows after it.
        pub row_heights: crate::rows::RowHeights,
        /// The lines. Thin grey lines by default.
        pub stroke: Option<TableStroke>,
        /// The background of the cells.
        pub fill: TableFill,
        /// The distance from the edge of a cell to its content.
        pub inset: Option<Sides<Size>>,
        /// The alignment of each column.
        pub column_align: Vec<HAlign>,
        /// The room between the columns of a grid.
        pub column_gutter: Option<Size>,
        /// The room between the rows of a grid.
        pub row_gutter: Option<Size>,
        /// The width of the table. With widths for the columns it is their sum by default, otherwise the table takes the full width.
        pub width: Option<Width>,
        /// Where the table stands between the margins.
        pub align: Option<HAlign>,
        /// Whether rows may break across pages.
        pub breakable: bool = true,
        /// A layout grid: no lines and no bold header.
        pub grid: bool,
        /// The space above the table.
        pub above: Option<Size>,
        /// The space below the table. A little by default.
        pub below: Option<Size>,
        /// A table style.
        pub style: Option<TableStyleRef>,
        /// Which parts of the style are shown: an object with "header", "last_row", "first_column", "last_column", "rows" and "columns".
        pub parts: Option<TableParts>,
        /// Whether the reader can repeat the rows of the body with a click: true, or an object with "title", "tag", "item_title", "adding" and "bind".
        pub repeat_rows: Option<crate::control::RowsRepeated>,
        /// A name by which the table can be referred to.
        pub label: Option<Label>,
    }
    flatten(props: TextProps, role: crate::arrange::Role)
}

/// What stands at one place of the grid of a table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Slot {
    /// The cell with this index in its row starts here.
    Start(u8),
    /// A cell from a row above continues here; it is this many columns wide.
    Continue(u8),
    /// Nothing was given for this place.
    Empty,
    /// Covered by the columns of the cell to the left.
    Covered,
}

impl Table {
    /// All rows: the header rows, then the body.
    pub fn all_rows(&self) -> impl Iterator<Item = &Row> {
        self.header.iter().chain(self.rows.iter()).map(|r| &r.0)
    }

    /// The part each row of the body belongs to when the rows repeat: rows
    /// that a cell spans are repeated together.
    pub fn row_parts(&self) -> Vec<usize> {
        let mut parts = Vec::with_capacity(self.rows.len());
        let (mut part, mut left) = (0, 0);
        for row in &self.rows {
            // The room below a row is repeated with it.
            if left == 0 && part > 0 && row.0.exact_height && row.0.cells.is_empty() {
                parts.push(part - 1);
                continue;
            }
            let high = row.0.cells.iter().map(|c| usize::from(c.0.rowspan)).max();
            left = left.max(high.unwrap_or(1).max(1));
            parts.push(part);
            left -= 1;
            if left == 0 {
                part += 1;
            }
        }
        parts
    }

    /// How the reader can repeat the rows, if so.
    pub fn repeated(&self) -> Option<&crate::control::RepeatRows> {
        self.repeat_rows.as_ref().map(|r| &r.0).filter(|r| r.on)
    }

    /// The number of columns.
    pub fn column_count(&self) -> usize {
        self.layout().1
    }

    /// Places the cells on the grid. Gives the slots of each row and the
    /// number of columns. Cells that would not fit are left out; `check`
    /// reports them.
    pub fn layout(&self) -> (Vec<Vec<Slot>>, usize) {
        let fixed = self.columns.as_ref().map(|c| c.0.len());
        let limit = fixed.unwrap_or(MAX_COLUMNS);
        let rows: Vec<&Row> = self.all_rows().collect();
        let mut grid: Vec<Vec<Slot>> = Vec::with_capacity(rows.len());
        // For each column: how many more rows a cell from above covers, and
        // how wide that cell is.
        let mut open: Vec<(u16, u8)> = vec![(0, 0); limit];
        // One past the last column a cell from above still covers.
        let mut open_end = 0;
        let mut width = fixed.unwrap_or(0);
        for row in &rows {
            // A row is as wide as what hangs into it from above and its
            // own cells need, never wider: the memory follows the table,
            // not the largest table there could be.
            let own = row.cells.iter().fold(0, |at: usize, c| {
                let first = c.0.column.map_or(0, |n| usize::from(n).saturating_sub(1));
                at.max(first) + usize::from(c.0.colspan)
            });
            let room = fixed.unwrap_or_else(|| (open_end + own).min(limit));
            let mut slots = vec![Slot::Empty; room];
            let mut col = 0;
            // Places taken by cells from above.
            let mut c = 0;
            let mut still_open = 0;
            while c < room.min(open_end) {
                if open[c].0 > 0 {
                    let w = usize::from(open[c].1).max(1);
                    slots[c] = Slot::Continue(open[c].1);
                    for s in slots.iter_mut().take((c + w).min(room)).skip(c + 1) {
                        *s = Slot::Covered;
                    }
                    for o in open.iter_mut().take((c + w).min(limit)).skip(c) {
                        o.0 -= 1;
                        if o.0 > 0 {
                            still_open = (c + w).min(limit);
                        }
                    }
                    c += w;
                } else {
                    c += 1;
                }
            }
            open_end = still_open;
            for (i, cell) in row.cells.iter().enumerate() {
                if let Some(n) = cell.0.column {
                    let first = usize::from(n).saturating_sub(1);
                    if n == 0 || first < col {
                        break;
                    }
                    col = first;
                }
                while col < room && slots[col] != Slot::Empty {
                    col += 1;
                }
                let span = usize::from(cell.0.colspan);
                if col + span > room || slots[col..col + span].iter().any(|s| *s != Slot::Empty) {
                    break;
                }
                // At most 63 cells fit, so the index fits a byte.
                slots[col] = Slot::Start(i as u8);
                for s in &mut slots[col + 1..col + span] {
                    *s = Slot::Covered;
                }
                if cell.0.rowspan > 1 {
                    open[col] = (cell.0.rowspan - 1, cell.0.colspan);
                    for o in &mut open[col + 1..col + span] {
                        *o = (cell.0.rowspan - 1, 0);
                    }
                    open_end = open_end.max(col + span);
                }
                col += span;
            }
            let used = slots
                .iter()
                .rposition(|s| *s != Slot::Empty)
                .map_or(0, |p| p + 1);
            width = width.max(used);
            grid.push(slots);
        }
        let width = width.max(1);
        for slots in &mut grid {
            slots.resize(width, Slot::Empty);
        }
        (grid, width)
    }

    fn check(&self, cx: &mut Cx) {
        let fixed = self.columns.as_ref().map(|c| c.0.len());
        let limit = fixed.unwrap_or(MAX_COLUMNS);
        if self.header.is_empty() && self.rows.is_empty() {
            cx.error(
                "a table needs at least one row",
                Some("add \"rows\": [[\"…\", \"…\"]]".into()),
            );
            return;
        }
        let (grid, columns) = self.layout();
        // Every place of the grid becomes a cell in the file, also those
        // the document leaves empty.
        let given: usize = self.all_rows().map(|r| r.cells.len()).sum();
        if !cx.count_elements((grid.len() * columns).saturating_sub(given)) {
            return;
        }
        let header_len = self.header.len();
        let total = grid.len();
        let all: Vec<&Row> = self.all_rows().collect();
        for (r, row) in self.all_rows().enumerate() {
            let placed = grid[r]
                .iter()
                .filter(|s| matches!(s, Slot::Start(_)))
                .count();
            let (key, index) = if r < header_len {
                ("header", r)
            } else if r >= total - self.role.footer {
                ("footer", r + self.role.footer - total)
            } else {
                ("rows", r - header_len)
            };
            if placed < row.cells.len() {
                // Either the row is full, or there is room but not side
                // by side, because cells from the rows above are in the way.
                let taken = grid[r].iter().filter(|s| **s != Slot::Empty).count();
                let wanted = usize::from(row.cells[placed].0.colspan);
                let full = taken + wanted > limit;
                let named = row.cells[placed].0.column;
                cx.key(key, |cx| {
                    cx.index(index, |cx| {
                        cx.index(placed, |cx| {
                            if let Some(n) = named {
                                cx.key("column", |cx| {
                                    cx.error_hint(
                                        format!("the cell cannot begin in column {n}: the table does not have it, or it is taken"),
                                        "columns are counted from 1, and cells stand in their order",
                                    );
                                });
                            } else if full {
                                cx.error(
                                    format!(
                                        "this cell does not fit: the row is full after {limit} columns"
                                    ),
                                    Some(if fixed.is_some() {
                                        "add a column to \"columns\", or remove the cell".into()
                                    } else {
                                        format!("a table has at most {MAX_COLUMNS} columns")
                                    }),
                                );
                            } else {
                                cx.error(
                                    "this cell does not fit: cells that span rows from above are in its way",
                                    Some("a cell that spans columns needs free places side by side; check \"colspan\" here and \"rowspan\" in the rows above".into()),
                                );
                            }
                        });
                    });
                });
            }
            for (i, cell) in row.cells.iter().enumerate().take(placed) {
                let span = usize::from(cell.0.rowspan);
                let end = if r < header_len {
                    header_len
                } else if r < total - self.role.footer {
                    total - self.role.footer
                } else {
                    total
                };
                let kind = |r: &Row| r.change.as_ref().map(|c| c.deleted);
                if span > 1
                    && all[r..end.min(r + span)]
                        .iter()
                        .any(|o| kind(o) != kind(row))
                {
                    cx.key(key, |cx| {
                        cx.index(index, |cx| {
                            cx.index(i, |cx| {
                                cx.error_hint(
                                    "the cell spans rows that do not go or come together",
                                    "give all rows it spans the same \"change\", or remove \"rowspan\"",
                                );
                            });
                        });
                    });
                }
                if r + span > end {
                    cx.key(key, |cx| {
                        cx.index(index, |cx| {
                            cx.index(i, |cx| {
                                cx.key("rowspan", |cx| {
                                    cx.error(
                                        format!(
                                            "the cell spans {span} rows, but only {} are left",
                                            end - r
                                        ),
                                        Some("a cell cannot reach beyond the last row, or from the header into the body".into()),
                                    );
                                });
                            });
                        });
                    });
                }
            }
        }
        if self.repeated().is_some() && self.rows.len() == self.role.footer {
            cx.key("repeat_rows", |cx| {
                cx.error_hint(
                    "there is no row that could be repeated",
                    "give one row that shows how they look, with empty controls in it",
                );
            });
        }
        if self.column_align.len() > MAX_COLUMNS {
            cx.key("column_align", |cx| {
                cx.error(format!("a table has at most {MAX_COLUMNS} columns"), None);
            });
        }
    }
}

// ---------------------------------------------------------------------------
// Pages
// ---------------------------------------------------------------------------

/// Paper sizes by name, in millimetres.
pub const PAPERS: &[(&str, f64, f64)] = &[
    ("a3", 297.0, 420.0),
    ("a4", 210.0, 297.0),
    ("a5", 148.0, 210.0),
    ("a6", 105.0, 148.0),
    ("b4", 250.0, 353.0),
    ("b5", 176.0, 250.0),
    ("letter", 215.9, 279.4),
    ("legal", 215.9, 355.6),
    ("tabloid", 279.4, 431.8),
    ("executive", 184.15, 266.7),
    ("c5", 162.0, 229.0),
    ("dl", 110.0, 220.0),
];

/// The name of a paper size.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Paper {
    /// The width in points.
    pub width: f64,
    /// The height in points.
    pub height: f64,
}

impl Decode for Paper {
    fn decode(v: &Value, cx: &mut Cx) -> Option<Self> {
        let Value::String(s) = v else {
            cx.expected("the name of a paper size", v);
            return None;
        };
        let t = s
            .trim()
            .to_ascii_lowercase()
            .replace("us-", "")
            .replace("us_", "");
        if let Some((_, w, h)) = PAPERS.iter().find(|(n, ..)| *n == t) {
            return Some(Self {
                width: Length::mm(*w).0,
                height: Length::mm(*h).0,
            });
        }
        let names: Vec<&str> = PAPERS.iter().map(|(n, ..)| *n).collect();
        cx.error(
            format!("\"{}\" is not a paper size", shorten(s)),
            suggest(&t, &names),
        );
        None
    }

    fn schema(_: &mut Defs) -> Value {
        let names: Vec<&str> = PAPERS.iter().map(|(n, ..)| *n).collect();
        json!({ "description": "A paper size by name.", "enum": names })
    }
}

/// How pages, figures and notes are numbered.
pub use crate::numbering::Counter as PageNumbering;

/// The signs for a number that stands alone, for the schema.
const COUNTERS: &str = "\"1\", \"01\", \"i\", \"I\", \"a\", \"A\", \"*\" for *, †, ‡, §, \"א\", \"أ\", \"१\", \"一\", \"壹\", \"ア\", \"イ\", \"ㄱ\", \"가\" or \"①\"";

/// A page numbering written in JSON. Unlike other words it keeps its case:
/// "i" and "I" differ.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PageNumberingSpec {
    /// How the pages are counted.
    pub counter: PageNumbering,
    /// The texts before the number and behind it, and, if the number of all
    /// pages follows, the text behind that.
    pub around: (String, String, Option<String>),
}

impl PageNumberingSpec {
    /// What stands in the footer that is made for it.
    pub(crate) fn line(&self) -> Inline {
        let (before, after, end) = &self.around;
        let text = |s: &String| (!s.is_empty()).then(|| Inl::Text(s.clone()));
        let mut line = vec![text(before), Some(Inl::PageNumber(None)), text(after)];
        if let Some(end) = end {
            line.extend([Some(Inl::PageCount(None)), text(end)]);
        }
        Inline(line.into_iter().flatten().collect())
    }
}

object! {
    /// The number of the page, or how many there are.
    pub struct PageNo {
        /// How it is written: "1", "i", "I", "a", "A", or a pattern such as "- 1 -"; for the number of the page also "1 / 1" with that of all pages. Without it the number is written as the page setup says.
        pub numbering: Option<String>,
    }
}

impl PageNo {
    /// The pattern it is written in.
    fn read(&self, all: bool, cx: &mut Cx) -> Option<Box<PageNumberingSpec>> {
        let text = self.numbering.as_ref()?;
        let read = crate::numbering::Pattern::parse(text).and_then(|p| p.of_pages());
        let problem = match read {
            Ok((_, (.., Some(_)))) if all => "the number of all pages is one number".to_owned(),
            Ok((counter, _)) if counter.switch().is_none() => {
                "Word has no field that writes the number of a page this way".to_owned()
            }
            Ok((counter, around)) => return Some(Box::new(PageNumberingSpec { counter, around })),
            Err(problem) => problem,
        };
        cx.key("numbering", |cx| {
            cx.error_hint(
                problem,
                "write \"1\", \"01\", \"i\", \"I\", \"a\", \"A\", or a pattern such as \"- 1 -\"",
            );
        });
        None
    }
}

/// A counter that stands alone.
fn counter(v: &Value) -> Option<PageNumbering> {
    match v {
        Value::String(s) => PageNumbering::parse(s.trim()),
        Value::Number(n) => PageNumbering::parse(&n.to_string()),
        _ => None,
    }
}

impl Decode for PageNumberingSpec {
    fn decode(v: &Value, cx: &mut Cx) -> Option<Self> {
        if !matches!(v, Value::String(_) | Value::Number(_)) {
            cx.expected("a page numbering", v);
            return None;
        }
        let text = v.as_str().map_or_else(|| v.to_string(), str::to_owned);
        let around = match counter(v) {
            Some(n) => Ok((n, Default::default())),
            None => crate::numbering::Pattern::parse(&text).and_then(|p| p.of_pages()),
        };
        match around {
            Ok((counter, around)) if counter.custom().is_none() => Some(Self { counter, around }),
            Ok(_) => {
                cx.error_hint(
                    "Word numbers no pages this way",
                    "Greek letters and three digits or more exist for headings, lists and captions; write \"1\", \"01\", \"i\", \"I\", \"a\" or \"A\"",
                );
                None
            }
            Err(message) => {
                cx.error_hint(
                    format!(
                        "\"{}\" is not a page numbering: {message}",
                        shorten(&text)
                    ),
                    "write \"1\", \"i\", \"I\", \"a\" or \"A\", or a pattern such as \"- 1 -\" or \"1 / 1\", where the second number is that of all pages",
                );
                None
            }
        }
    }

    fn schema(_: &mut Defs) -> Value {
        json!({ "type": ["string", "integer"], "description": format!("How pages are numbered: {COUNTERS}. Texts may stand around the number, as in \"- 1 -\"; a second number is that of all pages: \"1 / 1\".") })
    }
}

keyword! {
    /// Where a section starts.
    pub enum SectionStart {
        /// On a new page.
        Page = "page" | "next_page",
        /// On the same page.
        Continuous = "continuous",
        /// On the next even page.
        Even = "even" | "even_page",
        /// On the next odd page.
        Odd = "odd" | "odd_page",
        /// In the next column.
        Column = "column" | "next_column",
    }
}

impl SectionStart {
    /// The Word name.
    pub fn word_name(self) -> &'static str {
        match self {
            Self::Page => "nextPage",
            Self::Continuous => "continuous",
            Self::Even => "evenPage",
            Self::Odd => "oddPage",
            Self::Column => "nextColumn",
        }
    }
}

keyword! {
    /// When line numbers start again at one.
    pub enum LineNumberRestart {
        /// On every page.
        Page = "page",
        /// In every section.
        Section = "section",
        /// Never.
        Never = "never" | "continuous",
    }
}

object! {
    /// Numbers beside the lines of the text.
    pub struct LineNumbers {
        /// Every how many lines a number is shown.
        pub every: u16 = 1,
        /// The first number.
        pub start: u16 = 1,
        /// The distance from the text.
        pub distance: Option<Size>,
        /// When the numbers start again.
        pub restart: LineNumberRestart,
        /// From where lines are counted, in place of "restart": "document" or "page".
        pub count: Option<LineCount>,
        /// How the numbers look: the size, the colour and so on. It counts for the whole document.
        pub style: Option<Box<TextProps>>,
        /// The pattern of the numbers. Word writes plain numbers: "1".
        pub pattern: Option<String>,
        /// The side the numbers stand on. Word sets them before the text.
        pub side: Option<HAlign>,
        /// How the numbers are aligned. Word aligns them towards the text.
        pub align: Option<HAlign>,
    }
}

keyword! {
    /// From where the lines are counted.
    pub enum LineCount {
        /// Through the whole document.
        Document = "document",
        /// Anew on every page.
        Page = "page",
    }
}

/// Line numbers: true, false, or an object with details.
#[derive(Debug, Clone, PartialEq)]
pub struct LineNumbersSpec(pub Option<LineNumbers>);

/// Says that Word numbers lines with plain digits only.
fn plain_numbers(pattern: &str, cx: &mut Cx) {
    if pattern.trim() != "1" {
        cx.warn("has no effect: Word numbers lines 1, 2, 3 only", None);
    }
}

impl Decode for LineNumbersSpec {
    fn decode(v: &Value, cx: &mut Cx) -> Option<Self> {
        match v {
            Value::Bool(true) => Some(Self(Some(LineNumbers::default()))),
            Value::Bool(false) | Value::Null => Some(Self(None)),
            Value::String(pattern) => {
                plain_numbers(pattern, cx);
                Some(Self(Some(LineNumbers::default())))
            }
            _ => {
                let mut n = LineNumbers::decode(v, cx)?;
                if let Some(pattern) = &n.pattern {
                    cx.key("pattern", |cx| plain_numbers(pattern, cx));
                }
                for (key, given, usual) in [
                    ("side", n.side, [HAlign::Start, HAlign::Left]),
                    ("align", n.align, [HAlign::End, HAlign::Right]),
                ] {
                    if given.is_some_and(|g| !usual.contains(&g)) {
                        cx.key(key, |cx| {
                            cx.warn("has no effect: Word sets the numbers of lines before the text, aligned towards it", None);
                        });
                    }
                }
                n.restart = match n.count {
                    Some(LineCount::Document) => LineNumberRestart::Never,
                    Some(LineCount::Page) => LineNumberRestart::Page,
                    None => n.restart,
                };
                if n.every == 0 || n.every > 100 || n.start == 0 || n.start > 32767 {
                    cx.error(
                        "line numbers count from 1, and show every 1 to 100 lines",
                        None,
                    );
                    return None;
                }
                Some(Self(Some(n)))
            }
        }
    }

    fn schema(defs: &mut Defs) -> Value {
        let n = LineNumbers::schema(defs);
        json!({ "description": "Line numbers: true, false, or an object with every, start, distance, restart and style.", "anyOf": [{ "type": "boolean" }, { "type": "string" }, n] })
    }
}

/// The most text columns a page has in Word.
const MAX_PAGE_COLUMNS: u8 = 45;

/// The width of one text column.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ColumnWidth {
    /// A length.
    Fixed(Size),
    /// A share of what the lengths leave over.
    Share(f64),
}

/// The text columns of a page.
#[derive(Debug, Clone, PartialEq)]
pub struct PageColumns {
    /// How many there are.
    pub count: u8,
    /// How wide each is, if they are not all alike.
    pub widths: Vec<ColumnWidth>,
    /// The space behind each in twips, if a template has different ones.
    pub gaps: Vec<i32>,
}

impl PageColumns {
    /// Columns that are all alike.
    pub fn alike(count: u8) -> Self {
        Self {
            count,
            widths: Vec::new(),
            gaps: Vec::new(),
        }
    }
}

impl Decode for PageColumns {
    fn decode(v: &Value, cx: &mut Cx) -> Option<Self> {
        let Value::Array(list) = v else {
            return u8::decode(v, cx).map(Self::alike);
        };
        if list.is_empty() || list.len() > usize::from(MAX_PAGE_COLUMNS) {
            cx.error("a page has 1 to 45 columns", None);
            return None;
        }
        let mut widths = Vec::with_capacity(list.len());
        for (i, item) in list.iter().enumerate() {
            let share = item
                .as_str()
                .and_then(|s| s.trim().strip_suffix("fr"))
                .and_then(|n| n.trim().parse::<f64>().ok())
                .filter(|n| n.is_finite() && *n > 0.0 && *n <= 1000.0);
            widths.push(match share {
                Some(n) => ColumnWidth::Share(n),
                None => ColumnWidth::Fixed(cx.index(i, |cx| Size::decode(item, cx))?),
            });
        }
        Some(Self {
            count: list.len() as u8,
            widths,
            gaps: Vec::new(),
        })
    }

    fn schema(defs: &mut Defs) -> Value {
        let size = Size::schema(defs);
        json!({ "description": "The text columns: how many there are, or the width of each, as a length or a share such as \"1fr\".", "anyOf": [
            { "type": "integer", "minimum": 1, "maximum": MAX_PAGE_COLUMNS },
            { "type": "array", "minItems": 1, "maxItems": MAX_PAGE_COLUMNS, "items": { "anyOf": [size, { "type": "string", "pattern": "^\\s*[0-9.]+\\s*fr\\s*$" }] } }
        ] })
    }
}

object! {
    /// A text that lies behind the text of every page.
    pub struct WatermarkText {
        /// The text, such as "DRAFT".
        pub text: String,
        /// The font. By default the font of the text of the document.
        pub font: Option<FontName>,
        /// The height of the letters. By default as large as fits between the margins.
        pub size: Option<Size>,
        /// The colour. Silver by default.
        pub color: Option<Color>,
        /// How much of the watermark shows, from 0 to 1. 0.5 by default.
        pub opacity: Option<f64>,
        /// A turn clockwise, in degrees. -45 by default: the text rises to the right. 0 sets it level.
        pub rotate: Option<f64>,
        /// Whether the letters are bold.
        pub bold: bool,
        /// Whether the letters are italic.
        pub italic: bool,
    }
    required(text)
}

/// What lies behind the text of every page: a text or a picture.
#[derive(Debug, Clone, PartialEq)]
pub enum Watermark {
    /// No watermark: `false` in a section takes away that of the document.
    None,
    /// A text.
    Text(WatermarkText),
    /// A picture, centred between the margins.
    Picture(Box<Picture>),
}

/// The most characters a watermark has.
pub const MAX_WATERMARK_CHARS: usize = 200;

/// What a picture used as a watermark can say.
const WATERMARK_PICTURE_KEYS: &[&str] = &[
    "src", "width", "height", "fit", "opacity", "rotate", "crop", "fallback",
];

impl Decode for Watermark {
    fn decode(v: &Value, cx: &mut Cx) -> Option<Self> {
        let text = match v {
            Value::Bool(false) | Value::Null => return Some(Self::None),
            Value::String(s) => WatermarkText {
                text: s.clone(),
                ..WatermarkText::default()
            },
            Value::Object(map) if map.contains_key("src") => {
                if map.contains_key("text") {
                    cx.error_hint(
                        "a watermark is a text or a picture, not both",
                        "remove \"text\" or \"src\"",
                    );
                    return None;
                }
                let mut ok = true;
                for key in map.keys() {
                    if !WATERMARK_PICTURE_KEYS.contains(&key.as_str()) {
                        cx.key(key, |cx| {
                            cx.error(
                                "a picture used as a watermark does not know this",
                                Some(format!("it knows: {}", WATERMARK_PICTURE_KEYS.join(", "))),
                            );
                        });
                        ok = false;
                    }
                }
                if !ok {
                    return None;
                }
                // It lies behind the text in the middle of the page and is
                // passed over when the document is read aloud.
                let mut image = map.clone();
                for (key, word) in [
                    ("wrap", "behind"),
                    ("x", "center"),
                    ("y", "middle"),
                    ("x_from", "margin"),
                    ("y_from", "margin"),
                ] {
                    image.insert(key.into(), Value::String(word.into()));
                }
                image.insert("decorative".into(), Value::Bool(true));
                let (picture, _) = decode_image(&image, cx, false)?;
                return Some(Self::Picture(Box::new(picture)));
            }
            Value::Object(map) => {
                // One mistake, one message.
                if !map.contains_key("text") {
                    cx.error_hint(
                        "a watermark needs a \"text\" or, for a picture, a \"src\"",
                        "write for example {\"text\": \"DRAFT\"}; false takes the watermark away",
                    );
                    return None;
                }
                WatermarkText::decode(v, cx)?
            }
            _ => {
                cx.expected(
                    "a watermark: a text, an object with \"text\" or \"src\", or false",
                    v,
                );
                return None;
            }
        };
        let mut ok = true;
        let count = text.text.chars().count();
        if text.text.trim().is_empty()
            || count > MAX_WATERMARK_CHARS
            || !storable(&text.text)
            || text.text.chars().any(|c| c.is_control() || hidden_sign(c))
        {
            cx.error_hint(
                format!(
                    "a watermark has 1 to {MAX_WATERMARK_CHARS} characters on one line, all of them to be seen"
                ),
                "write a short word such as \"DRAFT\"; false takes the watermark away",
            );
            ok = false;
        }
        if text
            .font
            .as_ref()
            .is_some_and(|f| !storable(&f.0) || f.0.chars().any(hidden_sign))
        {
            cx.key("font", |cx| {
                cx.error("the name of a font has only signs that can be seen", None);
            });
            ok = false;
        }
        if text.opacity.is_some_and(|o| !(0.0..=1.0).contains(&o)) {
            cx.key("opacity", |cx| {
                cx.error(
                    "how much of a watermark shows is a number from 0 to 1",
                    Some("write 0.5 for half".into()),
                );
            });
            ok = false;
        }
        if text.rotate.is_some_and(|r| !(-360.0..=360.0).contains(&r)) {
            cx.key("rotate", |cx| {
                cx.error("a turn is a number of degrees from -360 to 360", None);
            });
            ok = false;
        }
        if text.size.is_some_and(|s| !(1.0..=1584.0).contains(&s.0.0)) {
            cx.key("size", |cx| {
                cx.error(
                    "the letters of a watermark are from 1 pt to 22 in high",
                    None,
                );
            });
            ok = false;
        }
        ok.then_some(Self::Text(text))
    }

    fn schema(defs: &mut Defs) -> Value {
        let text = WatermarkText::schema(defs);
        json!({
            "description": "What lies behind the text of every page: a text such as \"DRAFT\", an object with \"text\" and its looks, a picture as an object with \"src\" (and width, height, fit, opacity, rotate, crop, fallback), or false for none.",
            "anyOf": [
                { "type": "string", "minLength": 1, "maxLength": MAX_WATERMARK_CHARS },
                { "const": false },
                text,
                { "type": "object", "required": ["src"], "properties": {
                    "src": { "type": "string" },
                    "width": {}, "height": {}, "fit": {},
                    "opacity": { "type": "number", "minimum": 0, "maximum": 1 },
                    "rotate": { "type": "number", "minimum": -360, "maximum": 360 },
                    "crop": {}, "fallback": { "type": "string" }
                }, "additionalProperties": false }
            ]
        })
    }
}

/// What is drawn behind a page: nothing, or one paragraph that everything
/// hangs on.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Layer(pub Content);

impl Decode for Layer {
    fn decode(v: &Value, cx: &mut Cx) -> Option<Self> {
        let mut drawn = Vec::new();
        let mut text = Vec::new();
        let mut entry = |v: &Value, cx: &mut Cx| {
            let tag = v
                .get("type")
                .and_then(Value::as_str)
                .map(normal_tag)
                .map(|t| {
                    BLOCK_ALIASES
                        .iter()
                        .find(|(a, _)| *a == t)
                        .map_or(t, |(_, to)| (*to).to_owned())
                });
            match (v, tag) {
                (Value::Object(map), Some(tag))
                    if tag == "image" || crate::shape::is_drawn(&tag) =>
                {
                    drawn.extend(cx.nested(|cx| decode_behind(&tag, map, cx)));
                }
                _ => {
                    // Text stands in a box as large as the paper.
                    let around = std::mem::replace(&mut cx.in_shape, true);
                    text.extend(decode_block(v, cx));
                    cx.in_shape = around;
                }
            }
        };
        match v {
            Value::Null => {}
            Value::Array(items) => {
                for (i, item) in items.iter().enumerate() {
                    cx.index(i, |cx| entry(item, cx));
                }
            }
            _ => entry(v, cx),
        }
        if !text.is_empty() {
            drawn.push(Inl::Shape(Box::new(crate::shape::Shape::page_of_text(
                Content(text),
            ))));
        }
        Some(Self(Content(if drawn.is_empty() {
            Vec::new()
        } else {
            vec![Block::Par(Par {
                text: Inline(drawn),
                par: behind_the_page().paragraph(None, None, None),
                ..Par::default()
            })]
        })))
    }

    fn schema(defs: &mut Defs) -> Value {
        Content::schema(defs)
    }
}

/// The place of what lies behind a page, if nothing else is said.
pub(crate) fn behind_the_page() -> Floating {
    Floating {
        wrap: Some(Wrap::Behind),
        x: Some(Place::Offset(Length::ZERO)),
        y: Some(Place::Offset(Length::ZERO)),
        x_from: Some(XFrom::Page),
        y_from: Some(YFrom::Page),
        ..Floating::default()
    }
}

/// Reads something drawn behind the page.
fn decode_behind(tag: &str, map: &Map<String, Value>, cx: &mut Cx) -> Option<Inl> {
    if !cx.count_element() {
        return None;
    }
    let mut map = map.clone();
    for (key, value) in [
        ("wrap", json!("behind")),
        ("x", json!(0)),
        ("y", json!(0)),
        ("x_from", json!("page")),
        ("y_from", json!("page")),
    ] {
        if key == "wrap" && map.get(key).is_some_and(|given| *given != value) {
            cx.key(key, |cx| {
                cx.error_hint(
                    "what stands in the background lies behind the text",
                    "remove \"wrap\"; Word draws nothing that repeats on every page in front of the text",
                );
            });
            return None;
        }
        if !map.contains_key(key) && !map.contains_key(&key.replace('_', "-")) {
            map.insert(key.to_owned(), value);
        }
    }
    match tag {
        "image" => decode_image(&map, cx, false).map(|(p, _)| Inl::Image(Box::new(p))),
        "group" => {
            crate::shape::decode_group(&map, cx, false).map(|(g, _)| Inl::Group(Box::new(g)))
        }
        "barcode" => crate::codes::decode(&map, cx, false).map(|(g, _)| Inl::Group(Box::new(g))),
        _ => crate::shape::decode_shape(tag, &map, cx, false).map(|(s, _)| Inl::Shape(Box::new(s))),
    }
}

object! {
    /// The page setup. In a section, what is left out is taken from the
    /// page setup of the document.
    pub struct PageSetup {
        /// The paper size by name. A4 by default.
        pub paper: Option<Paper>,
        /// The width of the page, in place of a paper size.
        pub width: Option<Size>,
        /// The height of the page, in place of a paper size.
        pub height: Option<Size>,
        /// Whether the page lies on its long side.
        pub landscape: Option<bool>,
        /// The margins. 2.5 cm by default.
        pub margin: Option<Sides<Size>>,
        /// The distance of the header from the top edge of the page.
        pub header_distance: Option<Size>,
        /// The distance of the footer from the bottom edge of the page.
        pub footer_distance: Option<Size>,
        /// Extra space on the inner side for binding.
        pub gutter: Option<Size>,
        /// Whether left and right pages mirror each other: the left margin is the inner one.
        pub two_sided: Option<bool>,
        /// The text columns: how many there are, or the width of each, such as ["5cm", "1fr"].
        pub columns: Option<PageColumns>,
        /// The space between columns.
        pub column_gutter: Option<Size>,
        /// Whether a line is drawn between columns.
        pub column_rule: Option<bool>,
        /// The header of every page. An empty array removes it.
        pub header: Option<Content>,
        /// The footer of every page. An empty array removes it.
        pub footer: Option<Content>,
        /// A different header for the first page.
        pub first_header: Option<Content>,
        /// A different footer for the first page.
        pub first_footer: Option<Content>,
        /// A different header for even pages.
        pub even_header: Option<Content>,
        /// A different footer for even pages.
        pub even_footer: Option<Content>,
        /// How pages are numbered: "1", "i", "I", "a", "A", "- 1 -" or "1 / 1". Without a footer of its own, the page gets a footer with the page number.
        pub numbering: Option<PageNumberingSpec>,
        /// The number of the first page.
        pub number_start: Option<u32>,
        /// Where the page number stands in the footer made for it.
        pub number_align: Option<HAlign>,
        /// How the text is aligned from top to bottom of the page.
        pub valign: Option<VAlign>,
        /// Numbers beside the lines.
        pub line_numbers: Option<LineNumbersSpec>,
        /// A border around the page.
        pub stroke: Option<Sides<Stroke>>,
        /// The colour of the paper. That of the document is shown by Word on screen and printed only if told to; that of a section is drawn behind its pages and always printed.
        pub fill: Option<Fill>,
        /// What lies behind the text of every page: a text such as "DRAFT", an object with "text" or "src", or false for none.
        pub watermark: Option<Watermark>,
        /// What is drawn behind every page, the whole paper at hand: shapes, pictures and groups, placed with "x" and "y" from the top left corner of the paper, and text. An empty array removes it.
        pub background: Option<Layer>,
        /// The same as "background", drawn after it. Word keeps the text of the page above everything that repeats on every page.
        pub foreground: Option<Layer>,
        /// On which side the pages are bound: "left", "right", or "auto", which is left. With "right" the gutter lies there; of pages that mirror each other the first is bound there.
        pub binding: Option<Binding>,
        /// How far above the text the header ends, in place of "header_distance": a length or a share of the margin.
        pub header_ascent: Option<Width>,
        /// How far below the text the footer begins, in place of "footer_distance".
        pub footer_descent: Option<Width>,
        /// Where the section starts. Only for sections.
        pub start: Option<SectionStart>,
        /// The section of the template, counted from 1, whose page setup, headers and footers are used. The last one by default. Only with "template".
        pub template_section: Option<u32>,
    }
}

impl PageSetup {
    /// This setup with what `over` says on top.
    pub fn merged(&self, over: &Self) -> Self {
        macro_rules! pick {
            ($($f:ident),*) => { Self { $($f: over.$f.clone().or_else(|| self.$f.clone()),)* } };
        }
        let mut out = pick!(
            paper,
            width,
            height,
            landscape,
            margin,
            header_distance,
            footer_distance,
            gutter,
            two_sided,
            columns,
            column_gutter,
            column_rule,
            header,
            footer,
            first_header,
            first_footer,
            even_header,
            even_footer,
            numbering,
            number_start,
            number_align,
            valign,
            line_numbers,
            stroke,
            fill,
            watermark,
            background,
            foreground,
            binding,
            header_ascent,
            footer_descent,
            start,
            template_section
        );
        // A paper size in a section replaces a width and height from the
        // document, and the other way round.
        if over.paper.is_some() {
            out.width = over.width;
            out.height = over.height;
        }
        // These belong to one section only: a first page that differs is
        // the first page of the document, not of every section.
        out.start = over.start;
        out.number_start = over.number_start;
        out.first_header = over.first_header.clone();
        out.first_footer = over.first_footer.clone();
        out
    }

    /// The page of a template with what a document says on top. Word knows
    /// only the two sides, so one that is to stand upright is turned here.
    fn under(&self, over: &Self) -> Self {
        let mut page = self.merged(over);
        if over.landscape == Some(false)
            && (&over.width, &over.height, &over.paper) == (&None, &None, &None)
            && let (Some(w), Some(h)) = (page.width, page.height)
            && w.0.0 > h.0.0
        {
            (page.width, page.height) = (Some(h), Some(w));
        }
        page
    }

    /// The size of the page in twips: width, then height.
    pub fn size(&self) -> (i32, i32) {
        let paper = self.paper.unwrap_or(Paper {
            width: Length::mm(210.0).0,
            height: Length::mm(297.0).0,
        });
        let w = self.width.map_or(paper.width, |s| s.0.0);
        let h = self.height.map_or(paper.height, |s| s.0.0);
        let (w, h) = if self.landscape == Some(true) && w < h {
            (h, w)
        } else {
            (w, h)
        };
        (Length(w).twips(), Length(h).twips())
    }

    /// The margins where nothing is said.
    pub(crate) fn usual_margin() -> Sides<Size> {
        Sides::all(Size(Length::mm(25.0)))
    }

    /// The number of columns that is given, 1 without one.
    pub(crate) fn column_count_given(&self) -> u8 {
        self.columns.as_ref().map_or(1, |c| c.count)
    }

    /// The margins in twips.
    pub fn margins(&self) -> Sides<i32> {
        let m = self.margin.unwrap_or_else(Self::usual_margin);
        Sides {
            left: m.left.0.twips(),
            top: m.top.0.twips(),
            right: m.right.0.twips(),
            bottom: m.bottom.0.twips(),
        }
    }

    /// How far from the edge of the paper the header or the footer stands that
    /// keeps its distance from the text.
    pub(crate) fn edge_distance(&self, header: bool) -> Option<Size> {
        let m = self.margin.unwrap_or_else(Self::usual_margin);
        let (room, away, content) = if header {
            (m.top.0.0, self.header_ascent?, &self.header)
        } else {
            (m.bottom.0.0, self.footer_descent?, &self.footer)
        };
        let away = match away {
            Width::Fixed(l) => l.0,
            Width::Ratio(r) => r * room,
            _ => return None,
        };
        let width = f64::from(self.text_width()) / 20.0;
        let high = content
            .as_ref()
            .map_or(0.0, |c| crate::shape::content_height(&c.0, width))
            .max(13.8);
        Some(Size(Length::pt((room - away - high).max(0.0))))
    }

    /// The width of the text area in twips.
    pub fn text_width(&self) -> i32 {
        let (w, _) = self.size();
        let m = self.margins();
        let gutter = self.gutter.map_or(0, |g| g.0.twips());
        (w - m.left - m.right - gutter).max(720)
    }

    /// The height between the margins in twips.
    pub fn text_height(&self) -> i32 {
        let m = self.margins();
        (self.size().1 - m.top - m.bottom).max(720)
    }

    /// How many text columns the page has.
    pub fn column_count(&self) -> u8 {
        self.columns.as_ref().map_or(1, |c| c.count.max(1))
    }

    /// The space between text columns in twips.
    pub fn column_gap(&self) -> i32 {
        self.column_gutter
            .map_or(Length::mm(12.5).twips(), |g| g.0.twips())
    }

    /// The width of each text column in twips and the space behind it, if
    /// they are not all alike.
    pub fn uneven_columns(&self) -> Vec<(i32, i32)> {
        let Some(columns) = self.columns.as_ref().filter(|c| !c.widths.is_empty()) else {
            return Vec::new();
        };
        let last = columns.widths.len() - 1;
        let gaps: Vec<i32> = (0..=last)
            .map(|i| match columns.gaps.get(i) {
                _ if i == last => 0,
                Some(gap) => *gap,
                None => self.column_gap(),
            })
            .collect();
        let (mut fixed, mut shares) = (gaps.iter().copied().map(i64::from).sum::<i64>(), 0.0);
        for width in &columns.widths {
            match width {
                ColumnWidth::Fixed(size) => fixed += i64::from(size.0.twips()),
                ColumnWidth::Share(n) => shares += n,
            }
        }
        let rest = (i64::from(self.text_width()) - fixed).max(0) as f64;
        columns
            .widths
            .iter()
            .zip(gaps)
            .map(|(width, gap)| match width {
                ColumnWidth::Fixed(size) => (size.0.twips(), gap),
                ColumnWidth::Share(n) => ((rest * n / shares) as i32, gap),
            })
            .collect()
    }

    /// The width of one text column in twips; of columns that differ, that
    /// of the narrowest, so that what is measured by it fits into all.
    pub fn column_width(&self) -> i32 {
        if let Some(least) = self.uneven_columns().iter().map(|c| c.0).min() {
            return least.max(720);
        }
        let n = i32::from(self.column_count());
        ((self.text_width() - self.column_gap() * (n - 1)) / n).max(720)
    }

    /// Whether the page, as far as a template gives it, has room for
    /// text: the checks of [`Self::check`] that a template can fail.
    pub fn has_room(&self) -> bool {
        let (w, h) = self.size();
        let m = self.margins();
        let gutter = self.gutter.map_or(0, |g| g.0.twips());
        let n = i32::from(self.column_count());
        // Columns of a template that differ are as wide as it says.
        let gap = if self.uneven_columns().is_empty() {
            self.column_gutter.map_or(0, |g| g.0.twips())
        } else {
            0
        };
        (144..=31680).contains(&w)
            && (144..=31680).contains(&h)
            && m.left + m.right + gutter + 720 <= w
            && m.top + m.bottom + 720 <= h
            && self.text_width() - gap * (n - 1) >= n * 720
    }

    fn check(&self, cx: &mut Cx) {
        let (w, h) = self.size();
        // Word accepts pages from 0.1 in to 22 in.
        let range = 144..=31680;
        if !range.contains(&w) || !range.contains(&h) {
            cx.error(
                "a page is from 0.1 in to 22 in wide and high",
                Some("the largest page is 558.8 mm by 558.8 mm".into()),
            );
            return;
        }
        let m = self.margins();
        let gutter = self.gutter.map_or(0, |g| g.0.twips());
        if m.left + m.right + gutter + 720 > w || m.top + m.bottom + 720 > h {
            cx.key("margin", |cx| {
                cx.error(
                    "the margins leave less than half an inch for the text",
                    Some("make the margins smaller or the page larger".into()),
                );
            });
        }
        let uneven = self.uneven_columns();
        if !uneven.is_empty() {
            let wide: i64 = uneven.iter().map(|c| i64::from(c.0) + i64::from(c.1)).sum();
            cx.key("columns", |cx| {
                if uneven.iter().any(|c| c.0 < 720) {
                    cx.error("a column would be narrower than half an inch", None);
                } else if wide > i64::from(self.text_width()) + 20 {
                    cx.error_hint(
                        "the columns and the space between them are wider than the text",
                        "make one of them \"1fr\": it takes what is left over",
                    );
                }
            });
        } else if let Some(n) = self.columns.as_ref().map(|c| c.count) {
            if !(1..=MAX_PAGE_COLUMNS).contains(&n) {
                cx.key("columns", |cx| cx.error("a page has 1 to 45 columns", None));
            } else if self.text_width() < i32::from(n) * 720 {
                cx.key("columns", |cx| {
                    cx.error("the columns would be narrower than half an inch", None);
                });
            } else if let Some(gap) = self.column_gutter
                && self.text_width() - gap.0.twips() * (i32::from(n) - 1) < i32::from(n) * 720
            {
                cx.key("column_gutter", |cx| {
                    cx.error(
                        "with this much space between them the columns would be narrower than half an inch",
                        Some("make the space smaller, or use fewer columns".into()),
                    );
                });
            }
        }
        if let Some(n) = self.number_start
            && n > 32767
        {
            cx.key("number_start", |cx| {
                cx.error("the first page number is at most 32767", None);
            });
        }
    }
}

object! {
    /// A part of the document with its own page setup: paper, margins,
    /// columns, headers and footers. At the top level of the content, or in a control there.
    pub struct Section {
        /// The page setup. What is left out is taken from the document.
        pub page: PageSetup,
        /// Whether this is the cover of the document. Only for the first entry of the content. A cover has no header, footer, watermark and background but its own, and the pages after it begin with number 1. Word offers to take it away under "Cover Page".
        pub cover: bool,
        /// The content of the section.
        pub content: Content,
    }
    required(content)
}

// ---------------------------------------------------------------------------
// Decoding blocks
// ---------------------------------------------------------------------------

/// Puts marks that stood before it into a paragraph.
fn take_marks(text: &mut Inline, cx: &mut Cx) {
    if cx.marks.is_empty() || cx.in_shape || cx.in_note || cx.in_tracked.is_some() || in_margin(cx)
    {
        return;
    }
    let mut all = std::mem::take(&mut cx.marks);
    all.append(&mut text.0);
    text.0 = all;
}

fn par_of(text: Inline) -> Block {
    Block::Par(Par {
        text,
        ..Par::default()
    })
}

/// Whether an element with this place stands in the content of the document
/// itself, or of sections and controls in it. Says whether it is the first
/// entry of the document, and whether a section may stand there.
pub(crate) fn holder(path: &str, cx: &Cx) -> Option<(bool, bool)> {
    let (around, number) = match path.rsplit_once('/') {
        Some((around, last)) if last.bytes().all(|b| b.is_ascii_digit()) => (around, last),
        _ => (path, "0"),
    };
    let is_change = |outer: &str| {
        let number = outer.strip_prefix("/changes/");
        cx.in_change && number.is_some_and(|n| n.bytes().all(|b| b.is_ascii_digit()))
    };
    match around.strip_suffix("/content")? {
        "" => Some((number == "0", true)),
        // What is put into a file stands in it.
        outer if is_change(outer) => Some((false, true)),
        outer => cx.holders.get(outer).map(|control| (false, *control)),
    }
}

/// Checks what is said about the look of a paragraph before a change.
fn check_was(was: &mut Option<crate::track::ParWas>, cx: &mut Cx) {
    if let Some(was) = was {
        cx.key("was", |cx| {
            crate::track::check_signature(&was.author, &mut was.date, cx);
            check_par_props(&was.par, cx);
            if cx.in_tracked.is_some() {
                crate::track::nested(cx);
            }
        });
    }
}

/// A paragraph of one element, with the looks from around.
fn dressed_par(n: Inl, cx: &mut Cx) -> Block {
    Block::Par(Par {
        text: Inline(vec![n]),
        ..crate::adapt::paragraph(cx)
    })
}

fn decode_block_object(map: &Map<String, Value>, cx: &mut Cx) -> Option<Block> {
    let tag = tag_of(map, BLOCK_ALIASES, cx)?;
    let in_line = match tag.as_str() {
        "control" => !crate::control::is_around_blocks(map),
        "inserted" | "deleted" => !map.contains_key("content"),
        _ => false,
    };
    if in_line || !is_block_tag(&tag) {
        // An inline element where a block is expected is a paragraph of its own.
        let inline_tag = INLINE_ALIASES
            .iter()
            .find(|(a, _)| *a == tag)
            .map_or(tag.as_str(), |(_, to)| *to);
        if is_inline_tag(inline_tag) {
            let n = decode_inline_object(map, cx)?;
            return Some(dressed_par(n, cx));
        }
        unknown_element(&tag, false, cx);
        return None;
    }
    if !cx.count_element() {
        return None;
    }
    if !crate::track::allowed(&tag, false, cx) {
        return None;
    }
    // Word keeps these to the text of the document itself.
    if cx.in_note
        && matches!(
            tag.as_str(),
            "heading" | "toc" | "index" | "pagebreak" | "colbreak"
        )
    {
        let hint = match tag.as_str() {
            "heading" => "write a paragraph, with strong text if it should stand out",
            _ => "move it into the text of the document",
        };
        cx.error_hint(format!("a note cannot hold the element \"{tag}\""), hint);
        return None;
    }
    if cx.in_change
        && (in_margin(cx) || cx.in_cell)
        && matches!(tag.as_str(), "section" | "toc" | "index" | "bibliography")
    {
        cx.error_hint(
            format!("a cell, a header or a footer cannot hold the element \"{tag}\""),
            "put it into the text of the document: \"after\" names the block it goes behind",
        );
        return None;
    }
    if cx.in_shape && matches!(tag.as_str(), "toc" | "index" | "pagebreak" | "colbreak") {
        cx.error_hint(
            format!("the text of a shape cannot hold the element \"{tag}\""),
            "move it into the text of the document",
        );
        return None;
    }
    if cx.in_cell && matches!(tag.as_str(), "pagebreak" | "colbreak") {
        cx.error_hint(
            format!("the element \"{tag}\" has no place in a table, a block, a stack or a grid"),
            "Word breaks pages and columns only in the text around: end the table there, or start the next element on a new page with \"page_break_before\"",
        );
        return None;
    }
    let words = tag == "quote" && map.get("block") == Some(&Value::Bool(false));
    let looks = if words { "span" } else { &tag };
    crate::adapt::around(looks, map, cx, |cx| {
        crate::room::within(&tag, map, cx, |cx| decode_block_tag(&tag, map, cx))
    })
}

/// Reads an element that stands where it may.
fn decode_block_tag(tag: &str, map: &Map<String, Value>, cx: &mut Cx) -> Option<Block> {
    if let Some(by) = crate::moved::enlarged_by(map) {
        return read_larger(map, by, cx);
    }
    // Each kind has a function of its own: what they all need for themselves
    // would otherwise lie on the stack once more with every nested element.
    match tag {
        "paragraph" => read_paragraph(map, cx),
        "mark" => {
            let m = crate::tally::Mark::read(map, cx)?;
            cx.marks.push(Inl::Mark(Box::new(m)));
            None
        }
        "heading" => read_heading(map, cx),
        "list" => read_list(map, cx),
        "enum" => read_enum(map, cx),
        "block" if map.get("fill").is_some_and(crate::arrange::is_blend) => {
            crate::arrange::blended(map, cx)
        }
        "block" => read_framed(map, cx),
        "pad" => read_pad(map, cx),
        "stack" => read_stack(map, cx),
        "terms" => read_terms(map, cx),
        "table" | "grid" => read_table(tag, map, cx),
        "pagebreak" => crate::turns::page_break(map, cx),
        "columns" => crate::turns::columns(map, cx),
        "title" => Some(title(map, cx)),
        "colbreak" => {
            decode_map::<ColumnBreak>(map, cx, &["type"]);
            Some(Block::Colbreak)
        }
        "section" => read_section(map, cx),
        "bibliography" => read_bibliography(map, cx),
        "index" => read_index(map, cx),
        "toc" => read_toc(map, cx),
        "quote" if map.get("block") == Some(&Value::Bool(false)) => read_words_quoted(map, cx),
        "quote" => read_quote(map, cx),
        "code" => read_code(map, cx),
        "divider"
            if ["length", "angle", "start", "end"]
                .iter()
                .any(|k| map.contains_key(*k)) =>
        {
            read_divider_line(map, cx)
        }
        "divider" => read_divider(map, cx),
        "space" => read_space(map, cx),
        "figure" => read_figure(map, cx),
        "image" => read_image(map, cx),
        "diagram" => read_diagram(map, cx),
        "chart" => read_chart(map, cx),
        "group" | "barcode" => read_group(tag, map, cx),
        moved if crate::moved::is_moved(moved) => read_moved(moved, map, cx),
        shape if crate::shape::is_drawn(shape) => read_shape(shape, map, cx),
        "equation" => read_equation(map, cx),
        "inserted" | "deleted" => {
            let change = crate::track::decode_block_change(map, tag == "deleted", cx)?;
            Some(Block::Change(Box::new(change)))
        }
        "control" => {
            let control = crate::control::decode_block_control(map, cx)?;
            Some(Block::Control(Box::new(control)))
        }
        _ => None,
    }
}

/// Reads a drawing that is enlarged as a whole.
fn read_larger(map: &Map<String, Value>, by: f64, cx: &mut Cx) -> Option<Block> {
    let (n, par) = crate::moved::enlarged(map, by, cx, false)?;
    Some(Block::Par(Par {
        text: Inline(vec![n]),
        par,
        ..Par::default()
    }))
}

/// Reads a block with a frame or a ground.
fn read_framed(map: &Map<String, Value>, cx: &mut Cx) -> Option<Block> {
    Some(Block::Table(Box::new(crate::arrange::boxed(map, cx))))
}

/// Reads content with room around it.
fn read_pad(map: &Map<String, Value>, cx: &mut Cx) -> Option<Block> {
    Some(Block::Table(Box::new(crate::arrange::pad(map, cx))))
}

/// Reads content that stands side by side or one below the other.
fn read_stack(map: &Map<String, Value>, cx: &mut Cx) -> Option<Block> {
    Some(Block::Table(Box::new(crate::arrange::stack(map, cx)?)))
}

/// Reads a list of terms.
fn read_terms(map: &Map<String, Value>, cx: &mut Cx) -> Option<Block> {
    Some(Block::Terms(Box::new(crate::arrange::terms(map, cx)?)))
}

/// Reads a quotation that stays in the line.
fn read_words_quoted(map: &Map<String, Value>, cx: &mut Cx) -> Option<Block> {
    let n = crate::quoting::quote(map, cx)?;
    Some(dressed_par(n, cx))
}

/// Reads program code.
fn read_code(map: &Map<String, Value>, cx: &mut Cx) -> Option<Block> {
    let c: Code = decode_map(map, cx, &["type"]);
    check_par_props(&c.par, cx);
    c.check(cx);
    Some(Block::Code(c))
}

/// Reads free space.
fn read_space(map: &Map<String, Value>, cx: &mut Cx) -> Option<Block> {
    Some(Block::Space(decode_map(map, cx, &["type"])))
}

/// Reads a paragraph.
fn read_paragraph(map: &Map<String, Value>, cx: &mut Cx) -> Option<Block> {
    let skip = &["type"];
    let mut p: Par = decode_map(map, cx, skip);
    check_par_props(&p.par, cx);
    check_was(&mut p.was, cx);
    check_drop_cap(&p, cx);
    if let Some(label) = &p.label
        && refers_to(&p.text.0, &label.0)
    {
        cx.key("text", own_reference);
    }
    take_marks(&mut p.text, cx);
    Some(Block::Par(p))
}

/// Reads a heading.
fn read_heading(map: &Map<String, Value>, cx: &mut Cx) -> Option<Block> {
    let skip = &["type"];
    let mut h: Heading = decode_map(map, cx, skip);
    check_was(&mut h.was, cx);
    if !(1..=9).contains(&h.level) {
        cx.key("level", |cx| {
            cx.error("the level of a heading is a number from 1 to 9", None);
        });
        return None;
    }
    check_par_props(&h.par, cx);
    if !h.bookmarked {
        // One level below the deepest is that of plain text.
        h.par.outline_level = Some(10);
    }
    match h.numbering.as_deref() {
        Some("none") => h.numbered = false,
        Some(pattern) => {
            if let Err(msg) = crate::numbering::Pattern::parse(pattern) {
                cx.key("numbering", |cx| {
                    cx.error_hint(msg, "write a pattern such as \"1.1\" or \"1.a)\"");
                });
            } else if cx.template.is_some() || cx.in_change {
                cx.key("numbering", |cx| {
                    cx.warn(
                        "has no effect: the file that is there says how headings are numbered",
                        None,
                    );
                });
            }
        }
        None if cx.headings_count => h.numbered = false,
        None => {}
    }
    if let Some(label) = &h.label
        && refers_to(&h.text.0, &label.0)
    {
        cx.key("text", own_reference);
    }
    // A table of contents and a header repeat the text with all that
    // is in it. The paragraph that follows is on the same page.
    let mut kept = Vec::new();
    for item in std::mem::take(&mut h.text.0) {
        match item {
            Inl::Mark(_) => cx.marks.push(item),
            other => kept.push(other),
        }
    }
    h.text.0 = kept;
    let words = h.text.plain();
    if cx.headings_before.contains(&h.level)
        && !words.trim().is_empty()
        && !(cx.in_shape || cx.in_note || in_margin(cx))
    {
        let mark = crate::tally::Mark::of_heading(h.level, &words, cx);
        cx.marks.push(Inl::Mark(Box::new(mark)));
    }
    Some(Block::Heading(h))
}

/// Reads a list with bullets.
fn read_list(map: &Map<String, Value>, cx: &mut Cx) -> Option<Block> {
    let skip = &["type", crate::rough::QUOTED];
    let l: List = decode_map(map, cx, skip);
    if l.style.is_some() {
        given_by_style(
            &[
                ("marker", !l.marker.0.is_empty()),
                ("indent", l.indent.is_some()),
                ("body_indent", l.body_indent.is_some()),
            ],
            cx,
        );
    }
    if l.marker.0.len() > MAX_LIST_LEVELS {
        cx.key("marker", |cx| {
            cx.error(format!("a list has at most {MAX_LIST_LEVELS} levels"), None);
        });
    }
    for (i, m) in l.marker.0.iter().enumerate() {
        if m.chars().count() > 8 || m.chars().any(char::is_control) {
            cx.key("marker", |cx| {
                cx.index(i, |cx| cx.error("a bullet has at most 8 characters", None));
            });
        }
    }
    no_drop_cap(&l.items, cx);
    Some(Block::List(l))
}

/// Reads a numbered list.
fn read_enum(map: &Map<String, Value>, cx: &mut Cx) -> Option<Block> {
    let skip = &["type", crate::rough::QUOTED];
    let mut e: Enum = decode_map(map, cx, skip);
    if e.reversed {
        let count = e.items.len().min(32_767) as u32;
        let mut next = e.start.unwrap_or(count);
        for i in 0..e.items.len() {
            if next == 0 && !e.items.numbers.contains_key(&i) {
                cx.key("start", |cx| {
                    cx.error_hint(
                        "a reversed list cannot count down so far",
                        "start higher, or leave \"start\" out to begin with how many entries there are",
                    );
                });
                break;
            }
            let n = *e.items.numbers.entry(i).or_insert(next);
            next = n.saturating_sub(1);
        }
    }
    if e.style.is_some() {
        given_by_style(
            &[
                ("numbering", e.numbering.is_some()),
                ("full", e.full),
                ("indent", e.indent.is_some()),
                ("body_indent", e.body_indent.is_some()),
            ],
            cx,
        );
    }
    if let Some(Err(msg)) = e.numbering.as_deref().map(crate::numbering::Pattern::parse) {
        cx.key("numbering", |cx| {
            cx.error_hint(
                msg,
                "write a pattern such as \"1.\", \"a)\", \"(i)\" or \"1.1\"",
            );
        });
    }
    if e.start.is_some_and(|s| s > 32767) {
        cx.key("start", |cx| {
            cx.error("a list starts at 32767 at most", None)
        });
    }
    no_drop_cap(&e.items, cx);
    Some(Block::Enum(e))
}

/// Reads a table or a grid.
fn read_table(tag: &str, map: &Map<String, Value>, cx: &mut Cx) -> Option<Block> {
    let skip = &["type"];
    let before = cx.problem_count();
    let mut t: Table = decode_map(map, cx, skip);
    if tag == "grid" {
        t.grid = true;
        t.role.plain = t.style.is_none();
    }
    t.settle_rows(cx);
    t.check(cx);
    if cx.problem_count() == before {
        t.settle_places(cx);
    }
    if cx.problem_count() == before {
        t.settle_gutters(cx);
    }
    if let Some(bind) = t.repeated().and_then(|r| r.bind.as_ref()) {
        let inner = format!("{}/rows/", cx.pointer());
        let mut parts = t.row_parts();
        parts.truncate(t.rows.len() - t.role.footer);
        cx.binds.repeat(bind, inner, parts);
    }
    Some(Block::Table(Box::new(t)))
}

/// Reads a section.
fn read_section(map: &Map<String, Value>, cx: &mut Cx) -> Option<Block> {
    let skip = &["type"];
    // Sections are entries of the content of the document itself.
    let path = cx.pointer();
    let Some((first, true)) = holder(&path, cx) else {
        cx.error(
            "a section stands at the top level of the content, or in a control there",
            Some("move it out of the element it is in".into()),
        );
        return None;
    };
    cx.holders.insert(path.clone(), false);
    cx.section_places.push(path);
    cx.sections += 1;
    if cx.sections > MAX_SECTIONS {
        if cx.sections == MAX_SECTIONS + 1 {
            cx.error(
                format!("a document has at most {MAX_SECTIONS} sections"),
                None,
            );
        }
        return None;
    }
    let s: Section = decode_map(map, cx, skip);
    cx.key("page", |cx| s.page.check_partial(cx));
    if cx.in_change {
        cx.key("page", |cx| s.page.check_in_file(cx));
    }
    if s.cover && !first {
        cx.key("cover", |cx| {
            cx.error_hint(
                "only the first entry of the content can be the cover",
                "move the section to the front, or remove \"cover\"",
            );
        });
    }
    Some(Block::Section(Box::new(s)))
}

/// Reads the list of works.
fn read_bibliography(map: &Map<String, Value>, cx: &mut Cx) -> Option<Block> {
    let skip = &["type"];
    let path = cx.pointer();
    if holder(&path, cx).is_none() {
        cx.error(
            "a bibliography stands in the content of the document, of a section, or of a control there",
            Some("move it out of the element it is in".into()),
        );
        return None;
    }
    if cx.bibliography.is_some() {
        cx.error(
            "a document has one bibliography",
            Some("put all sources into the first one".into()),
        );
        return None;
    }
    cx.bibliography = Some(path);
    let spec: crate::literature::Bibliography = decode_map(map, cx, skip);
    if !(1..=9).contains(&spec.level) {
        cx.key("level", |cx| {
            cx.error("the level of a heading is a number from 1 to 9", None);
        });
    }
    Some(Block::Bibliography(Box::new(
        crate::literature::BibliographyBlock { spec, title: None },
    )))
}

/// Reads an index.
fn read_index(map: &Map<String, Value>, cx: &mut Cx) -> Option<Block> {
    let skip = &["type"];
    if in_margin(cx) {
        cx.error("an index stands in the text of the document", None);
        return None;
    }
    cx.index_places.push(cx.pointer());
    if cx.index_places.len() > 1 {
        cx.error(
            "a document has one index",
            Some("remove this one, or the other".into()),
        );
        return None;
    }
    Some(Block::Index(decode_map(map, cx, skip)))
}

/// Reads a table of contents.
fn read_toc(map: &Map<String, Value>, cx: &mut Cx) -> Option<Block> {
    let skip = &["type"];
    cx.tocs += 1;
    if cx.tocs > MAX_TOCS {
        if cx.tocs == MAX_TOCS + 1 {
            cx.error(
                format!("a document has at most {MAX_TOCS} tables of contents"),
                None,
            );
        }
        return None;
    }
    let t: Toc = decode_map(map, cx, skip);
    if let Some(kind) = &t.target
        && valid_kind(kind)
        && !matches!(kind.as_str(), "heading" | "headings")
    {
        let path = cx.key("target", |cx| cx.pointer());
        cx.figure_lists.push((path, kind.clone()));
    }
    if let Some(of) = &t.target
        && !valid_kind(of)
    {
        cx.key("target", |cx| {
            cx.error_hint(
                format!("\"{}\" is not a kind of figure", shorten(of)),
                "write \"figure\", \"table\", or the kind you gave your figures",
            );
        });
    }
    if !(1..=9).contains(&t.depth) {
        cx.key("depth", |cx| {
            cx.error("a table of contents lists 1 to 9 levels", None);
        });
    }
    Some(Block::Toc(t))
}

/// Reads a quotation.
fn read_quote(map: &Map<String, Value>, cx: &mut Cx) -> Option<Block> {
    // Read in the order it is written in: notes and citations are
    // counted.
    let mut q: Quote = decode_map(map, cx, &["type", "attribution", crate::rough::QUOTED]);
    if let Some(v) = map.get("attribution") {
        cx.key("attribution", |cx| q.set_field("attribution", v, cx));
        let said = q.attribution.take();
        let around = cx.handed.clone();
        if let Some(size) = cx.passed.get("size").cloned()
            && cx.passed_from == crate::decode::SizeFrom::GrownStyle
        {
            std::sync::Arc::make_mut(&mut cx.handed).insert("size".into(), size);
        }
        q.attribution = said.map(|a| crate::adapt::dressed(a, cx));
        cx.handed = around;
    }
    if q.quotes == Some(true) {
        let lang = map.get("lang").and_then(Value::as_str);
        crate::quoting::surround(&mut q.content.0, lang, cx);
    }
    Some(Block::Quote(q))
}

/// Reads a divider that is a drawn line.
fn read_divider_line(map: &Map<String, Value>, cx: &mut Cx) -> Option<Block> {
    let (shape, par) = crate::shape::decode_shape("line", map, cx, true)?;
    Some(Block::Par(Par {
        text: Inline(vec![Inl::Shape(Box::new(shape))]),
        par,
        ..Par::default()
    }))
}

/// Reads a divider that is the edge of a paragraph.
fn read_divider(map: &Map<String, Value>, cx: &mut Cx) -> Option<Block> {
    let mut d: Divider = decode_map(map, cx, &["type", "stroke"]);
    if let Some(stroke) = crate::values::drawn(map, cx) {
        d.stroke = stroke;
    }
    Some(match &d.stroke {
        // What borders do not have is drawn.
        Stroke::Line(line) if line.is_fine() && !in_margin(cx) => {
            let mut drawn = map.clone();
            drawn.insert("length".into(), "100%".into());
            let (shape, par) = crate::shape::decode_shape("line", &drawn, cx, true)?;
            Block::Par(Par {
                text: Inline(vec![Inl::Shape(Box::new(shape))]),
                par,
                ..Par::default()
            })
        }
        _ => Block::Divider(d),
    })
}

/// Reads a figure.
fn read_figure(map: &Map<String, Value>, cx: &mut Cx) -> Option<Block> {
    if cx.in_figure {
        cx.error(
            "a figure cannot stand inside another figure",
            Some("Word numbers captions in the order they stand in, which would put the inner figure first; set the figures one after the other".into()),
        );
        return None;
    }
    cx.in_figure = true;
    // Read in the order it is written in: notes and citations are
    // counted.
    let start = cx.note_events.len();
    let floats = matches!(map.get("placement"), Some(Value::String(s)) if s != "none");
    let cell = cx.in_cell;
    cx.in_cell |= floats;
    let mut f: Figure = decode_map(map, cx, &["type", "caption", crate::rough::CAPTION]);
    let middle = cx.note_events.len();
    if let Some(v) = map.get("caption") {
        let around = (cx.em, cx.handed.clone());
        let larger = map.get(crate::rough::CAPTION).and_then(Value::as_f64);
        if let Some(size) = larger {
            std::sync::Arc::make_mut(&mut cx.handed).insert("size".into(), json!(size));
        }
        let passed = cx
            .passed
            .get("size")
            .filter(|_| !crate::adapt::in_style(cx));
        let said = cx.handed.get("size").or(passed);
        let said = said.and_then(Value::as_f64);
        cx.em = said.unwrap_or_else(|| crate::rough::caption(&cx.style_sizes));
        cx.key("caption", |cx| f.set_field("caption", v, cx));
        f.caption = f.caption.take().map(|c| crate::adapt::dressed(c, cx));
        (cx.em, cx.handed) = around;
    }
    if f.caption_above() {
        cx.note_events[start..].rotate_left(middle - start);
    }
    cx.in_figure = false;
    cx.in_cell = cell;
    f.check(cx);
    if f.outlined && f.number_format().is_some() {
        cx.figure_kinds.insert(f.kind().to_owned());
    }
    let placement = f.placement.unwrap_or(Placement::None);
    if placement != Placement::None && (cell || cx.in_shape || cx.in_note || in_margin(cx)) {
        cx.key("placement", |cx| {
            cx.error_hint(
                "a figure floats in the text of the document only",
                "leave \"placement\" out, or put the figure beside the box it is in",
            );
        });
        return None;
    }
    let (page, clearance) = (f.scope == crate::moved::Scope::Page, f.clearance);
    let b = Block::Figure(Box::new(f));
    Some(if placement == Placement::None {
        b
    } else {
        crate::moved::afloat(b, placement == Placement::Bottom, page, clearance, cx)
    })
}

/// Reads a picture on a line of its own.
fn read_image(map: &Map<String, Value>, cx: &mut Cx) -> Option<Block> {
    // A picture as a block is a paragraph that holds it.
    let (picture, par) = decode_image(map, cx, true)?;
    Some(Block::Par(Par {
        text: Inline(vec![Inl::Image(Box::new(picture))]),
        par,
        ..Par::default()
    }))
}

/// Reads a diagram.
fn read_diagram(map: &Map<String, Value>, cx: &mut Cx) -> Option<Block> {
    let (diagram, par) = crate::diagram::decode_diagram(map, cx, true)?;
    Some(Block::Par(Par {
        text: Inline(vec![Inl::Diagram(Box::new(diagram))]),
        par,
        ..Par::default()
    }))
}

/// Reads a chart.
fn read_chart(map: &Map<String, Value>, cx: &mut Cx) -> Option<Block> {
    let (chart, par) = crate::chart::decode_chart(map, cx, true)?;
    Some(Block::Par(Par {
        text: Inline(vec![Inl::Chart(Box::new(chart))]),
        par,
        ..Par::default()
    }))
}

/// Reads a group of shapes or a code.
fn read_group(tag: &str, map: &Map<String, Value>, cx: &mut Cx) -> Option<Block> {
    let (group, par) = if tag == "barcode" {
        crate::codes::decode(map, cx, true)?
    } else {
        crate::shape::decode_group(map, cx, true)?
    };
    Some(Block::Par(Par {
        text: Inline(vec![Inl::Group(Box::new(group))]),
        par,
        ..Par::default()
    }))
}

/// Reads what is moved, turned or brought to a size.
fn read_moved(moved: &str, map: &Map<String, Value>, cx: &mut Cx) -> Option<Block> {
    Some(match crate::moved::decode(moved, map, cx, false)? {
        crate::moved::Made::Block(b) => *b,
        crate::moved::Made::Inline(n) => dressed_par(*n, cx),
        crate::moved::Made::Nothing => return None,
    })
}

/// Reads a shape.
fn read_shape(shape: &str, map: &Map<String, Value>, cx: &mut Cx) -> Option<Block> {
    let (shape, par) = crate::shape::decode_shape(shape, map, cx, true)?;
    Some(Block::Par(Par {
        text: Inline(vec![Inl::Shape(Box::new(shape))]),
        par,
        ..Par::default()
    }))
}

/// Reads a formula on a line of its own.
fn read_equation(map: &Map<String, Value>, cx: &mut Cx) -> Option<Block> {
    let mut e: Equation = decode_map(map, cx, &["type"]);
    let formula = read_formula(&e.tex, &e.formula, map, cx)?;
    e.check_lines(&formula, map, cx);
    e.check(cx);
    Some(Block::Equation(Box::new(e), Box::new(formula)))
}

impl PageSetup {
    /// Whether something stands behind the text that hangs on the header: a
    /// watermark, a background or a colour other than that of the `document`.
    pub(crate) fn has_behind(&self, document: Option<&Fill>) -> bool {
        matches!(&self.watermark, Some(w) if *w != Watermark::None)
            || self.background.as_ref().is_some_and(|b| !b.0.0.is_empty())
            || self.foreground.as_ref().is_some_and(|b| !b.0.0.is_empty())
            || self.own_fill(document).is_some()
    }

    /// The colour of the paper itself, if it has one.
    pub(crate) fn paper_color(&self) -> Option<Color> {
        match self.fill {
            Some(Fill::Color(c)) if c != Color::Auto => Some(c),
            _ => None,
        }
    }

    /// What its pages are filled with, if it is not that of the `document`.
    pub(crate) fn own_fill(&self, document: Option<&Fill>) -> Option<Fill> {
        let plain = |f: Option<&Fill>| {
            f.filter(|f| !matches!(f, Fill::None | Fill::Color(Color::Auto)))
                .cloned()
        };
        // What is more than a colour is drawn; the paper itself has only one.
        let is_drawn = |f: &Fill| !matches!(f, Fill::None | Fill::Color(_));
        if let Some(fill) = self.fill.as_ref().filter(|f| is_drawn(f)) {
            return Some(fill.clone());
        }
        if self.fill.is_none() || plain(self.fill.as_ref()) == plain(document) {
            return None;
        }
        Some(plain(self.fill.as_ref()).unwrap_or(Fill::Color(Color::hex(0x00FF_FFFF))))
    }

    /// Checks the setup of a section that goes into an existing file.
    fn check_in_file(&self, cx: &mut Cx) {
        let mut wrong = |key: &str, on: bool, message: &str, hint: &str| {
            if on {
                cx.key(key, |cx| cx.error_hint(message, hint));
            }
        };
        wrong(
            "template_section",
            self.template_section.is_some(),
            "there is no template to take a section from",
            "a new section takes over the page around it; say what is to be different",
        );
        let behind =
            "what lies behind the page hangs on its header, and the header of the file would go";
        wrong(
            "watermark",
            self.header.is_none() && matches!(&self.watermark, Some(w) if *w != Watermark::None),
            behind,
            "give the section a \"header\" of its own as well",
        );
        wrong(
            "background",
            self.header.is_none() && self.background.as_ref().is_some_and(|b| !b.0.0.is_empty()),
            behind,
            "give the section a \"header\" of its own as well",
        );
        wrong(
            "foreground",
            self.header.is_none() && self.foreground.as_ref().is_some_and(|b| !b.0.0.is_empty()),
            behind,
            "give the section a \"header\" of its own as well",
        );
        wrong(
            "fill",
            self.header.is_none() && self.fill.is_some(),
            behind,
            "give the section a \"header\" of its own as well",
        );
        wrong(
            "two_sided",
            self.two_sided.is_some(),
            "whether pages mirror each other holds for the whole file",
            "set it in Word, or leave it out",
        );
    }

    /// Checks a setup that may still take values from the document.
    pub(crate) fn check_partial(&self, cx: &mut Cx) {
        if let Some(n) = self.columns.as_ref().map(|c| c.count)
            && !(1..=45).contains(&n)
        {
            cx.key("columns", |cx| cx.error("a page has 1 to 45 columns", None));
        }
        if let Some(n) = self.number_start
            && n > 32767
        {
            cx.key("number_start", |cx| {
                cx.error("the first page number is at most 32767", None);
            });
        }
    }
}

/// Whether the value is an element that can only be text within a line.
fn is_inline_only(v: &Value) -> bool {
    let Some(Value::String(t)) = v.get("type") else {
        return false;
    };
    let t = normal_tag(t);
    if t == "control" {
        return !v.as_object().is_some_and(crate::control::is_around_blocks);
    }
    if is_block_tag(&t) || BLOCK_ALIASES.iter().any(|(a, _)| *a == t) {
        return false;
    }
    let t = INLINE_ALIASES
        .iter()
        .find(|(a, _)| *a == t)
        .map_or(t.as_str(), |(_, to)| *to);
    is_inline_tag(t)
}

fn decode_block(v: &Value, cx: &mut Cx) -> Option<Block> {
    match v {
        Value::String(_) | Value::Number(_) | Value::Array(_) => {
            // A plain string is one element; the pieces of an array are
            // counted one by one, and the paragraph they make as well.
            if v.is_array() && !cx.count_element() {
                return None;
            }
            let (par, text) = if v.is_array() {
                crate::adapt::pieces(cx, |cx| Inline::decode(v, cx))
            } else {
                (crate::adapt::paragraph(cx), Inline::decode(v, cx))
            };
            text.map(|mut text| {
                take_marks(&mut text, cx);
                Block::Par(Par { text, ..par })
            })
        }
        Value::Object(map) => cx.nested(|cx| decode_block_object(map, cx)),
        _ => {
            cx.expected("an element", v);
            None
        }
    }
}

/// Adds a block to the others, unless it is a weak space or a weak break that
/// has nothing to part there.
fn put_weakly(out: &mut Vec<Block>, block: Block, item: &Value) {
    let nothing = matches!(
        out.last(),
        None | Some(Block::Pagebreak | Block::Colbreak | Block::Turn(_))
    );
    let before = match out.last() {
        Some(Block::Space(s)) => Some((s.amount.0.0, s.weak)),
        _ => None,
    };
    match &block {
        Block::Space(s) if s.weak => {
            if nothing || before.is_some_and(|(b, weak)| !weak || b >= s.amount.0.0) {
                return;
            }
            if before.is_some() {
                out.pop();
            }
        }
        Block::Space(_) => {
            if before.is_some_and(|(_, weak)| weak) {
                out.pop();
            }
        }
        Block::Colbreak | Block::Pagebreak | Block::Turn(_) => {
            if before.is_some_and(|(_, weak)| weak) {
                out.pop();
            }
            let weak = item.get("weak") == Some(&Value::Bool(true));
            if weak
                && matches!(block, Block::Colbreak)
                && matches!(
                    out.last(),
                    None | Some(Block::Pagebreak | Block::Colbreak | Block::Turn(_))
                )
            {
                return;
            }
        }
        _ => {}
    }
    out.push(block);
}

impl Decode for Content {
    fn decode(v: &Value, cx: &mut Cx) -> Option<Self> {
        if let Some(name) = cx.enters_edge() {
            return crate::adapt::in_edge(name, cx, |cx| Self::read(v, cx));
        }
        Self::read(v, cx)
    }

    fn schema(defs: &mut Defs) -> Value {
        defs.named("Content", |defs| {
            let block = block_schema(defs);
            let inline = Inline::schema(defs);
            json!({
                "description": "Blocks: a string (one paragraph), an element, or an array in which every entry is one block. Inside the array a string is a paragraph and a nested array is one paragraph made of several runs.",
                "anyOf": [
                    { "type": "string" },
                    block,
                    { "type": "array", "items": { "anyOf": [{ "type": "string" }, block, inline] } },
                    { "type": "null" }
                ]
            })
        })
    }
}

impl Content {
    fn read(v: &Value, cx: &mut Cx) -> Option<Self> {
        match v {
            Value::Null => Some(Self(Vec::new())),
            Value::Array(items) => {
                let mut out = Vec::with_capacity(items.len().min(1024));
                for (i, item) in items.iter().enumerate() {
                    // Among several blocks, a piece of text such as
                    // {"type": "strong"} is most likely meant to be part of
                    // the paragraph around it. Saying so beats guessing.
                    if items.len() > 1 && is_inline_only(item) {
                        cx.index(i, |cx| {
                            cx.error_hint(
                                "this element is a piece of text, but stands where a block is expected",
                                "every entry of this array is a block of its own; to make one paragraph of several pieces, wrap them in an array: [[\"text \", {…}, \" more\"]]",
                            );
                        });
                        continue;
                    }
                    if let Some(n) = cx.index(i, |cx| decode_block(item, cx)) {
                        put_weakly(&mut out, n, item);
                    }
                }
                if matches!(out.last(), Some(Block::Space(s)) if s.weak) {
                    out.pop();
                }
                Some(Self(out))
            }
            _ => decode_block(v, cx).map(|n| Self(vec![n])),
        }
    }
}

fn block_schema(defs: &mut Defs) -> Value {
    defs.named("Block", |defs| {
        let mut options = Vec::new();
        for (tag, doc) in BLOCK_ELEMENTS {
            let body = match *tag {
                "paragraph" => Par::schema(defs),
                "heading" => Heading::schema(defs),
                "list" => List::schema(defs),
                "enum" => Enum::schema(defs),
                "table" | "grid" => Table::schema(defs),
                "block" => crate::arrange::Boxed::schema(defs),
                "pad" => crate::arrange::Pad::schema(defs),
                "stack" => crate::arrange::Stack::schema(defs),
                "terms" => crate::arrange::TermList::schema(defs),
                "pagebreak" => crate::turns::PageBreak::schema(defs),
                "columns" => crate::turns::Columns::schema(defs),
                "title" => Title::schema(defs),
                "section" => Section::schema(defs),
                "toc" => Toc::schema(defs),
                "index" => crate::index::Index::schema(defs),
                "bibliography" => crate::literature::Bibliography::schema(defs),
                "quote" => Quote::schema(defs),
                "code" => Code::schema(defs),
                "divider" => Divider::schema(defs),
                "space" => Space::schema(defs),
                "mark" => crate::tally::Mark::schema(defs),
                "figure" => Figure::schema(defs),
                "image" => Image::schema(defs),
                "equation" => Equation::schema(defs),
                "control" => crate::control::BlockControl::schema(defs),
                "inserted" | "deleted" => crate::track::BlockChange::schema(defs),
                "chart" => crate::chart::Chart::schema(defs),
                "diagram" => crate::diagram::diagram_schema(defs),
                "colbreak" => ColumnBreak::schema(defs),
                _ => Empty::schema(defs),
            };
            let mut one = holding_schema(tag, doc, body, defs);
            if *tag == "divider" {
                for (name, what) in [
                    ("length", "How long it is; a share is one of the width of the text."),
                    ("angle", "The angle it runs at, clockwise: degrees, or a text such as \"0.25turn\"."),
                    ("start", "Where it begins, as [x, y], instead of a length."),
                    ("end", "Where it ends, as [x, y]."),
                ] {
                    one["properties"][name] = json!({ "description": what });
                }
            }
            options.push(one);
        }
        drawn_schemas(defs, &mut options);
        json!({ "description": "An element that stands on its own: a paragraph, a table and so on.", "anyOf": options })
    })
}

// ---------------------------------------------------------------------------
// Styles, themes and the document
// ---------------------------------------------------------------------------

keyword! {
    /// What a style applies to.
    pub enum StyleKind {
        /// Whole paragraphs.
        Paragraph = "paragraph",
        /// Pieces of text within a paragraph.
        Character = "character" | "text",
        /// Tables.
        Table = "table",
        /// Lists: the marks of up to nine levels.
        List = "list" | "numbering",
    }
}

object! {
    /// How one part of a table looks in a table style.
    pub struct TablePart {
        /// The background.
        pub fill: Option<Color>,
        /// The lines around the part.
        pub stroke: Option<Sides<Stroke>>,
        /// Where text stands in the height of its cell.
        pub valign: Option<VAlign>,
        /// The alignment of the text.
        pub align: Option<HAlign>,
    }
    flatten(props: TextProps)
}

object! {
    /// What a table style says about tables.
    pub struct TableLook {
        /// The lines: one for all, or lines by place. Those of the style it extends by default.
        pub stroke: Option<TableStroke>,
        /// The background of all cells.
        pub fill: Option<Color>,
        /// The distance from the edge of a cell to its content.
        pub inset: Option<Sides<Size>>,
        /// The header rows.
        pub header: Option<TablePart>,
        /// The last row, such as a total.
        pub last_row: Option<TablePart>,
        /// The first column.
        pub first_column: Option<TablePart>,
        /// The last column.
        pub last_column: Option<TablePart>,
        /// Rows 1, 3, 5 and so on of the body.
        pub odd: Option<TablePart>,
        /// Rows 2, 4, 6 and so on of the body.
        pub even: Option<TablePart>,
        /// Columns 1, 3, 5 and so on.
        pub odd_columns: Option<TablePart>,
        /// Columns 2, 4, 6 and so on.
        pub even_columns: Option<TablePart>,
        /// How many rows make a stripe; 1 by default, or what the style it extends says.
        pub stripe: Option<u32>,
    }
}

impl TableLook {
    /// Whether no part of the table sets its text in the middle or at the
    /// other end.
    pub(crate) fn sets_text_at_the_start(&self) -> bool {
        let parts = [
            &self.header,
            &self.last_row,
            &self.first_column,
            &self.last_column,
            &self.odd,
            &self.even,
            &self.odd_columns,
            &self.even_columns,
        ];
        parts.into_iter().flatten().all(|p| {
            matches!(p.align, None | Some(HAlign::Left | HAlign::Start)) && p.props.dir.is_none()
        })
    }
}

object! {
    /// Which parts of its style a table shows. All that the style describes by default.
    pub struct TableParts {
        /// The look of the header rows.
        pub header: Option<bool>,
        /// The look of the last row.
        pub last_row: Option<bool>,
        /// The look of the first column.
        pub first_column: Option<bool>,
        /// The look of the last column.
        pub last_column: Option<bool>,
        /// The stripes of rows.
        pub rows: Option<bool>,
        /// The stripes of columns.
        pub columns: Option<bool>,
    }
}

object! {
    /// The mark of one level of a list style. Text properties give the look of the mark, not of the text after it.
    pub struct ListLevel {
        /// A bullet.
        pub marker: Option<String>,
        /// Or a number, for example "1.", "a)" or "1.1".
        pub numbering: Option<String>,
        /// The first number.
        pub start: u32 = 1,
        /// Whether the numbers of the levels above are shown, as in 2.1.
        pub full: bool,
        /// How far the mark is indented from the text of the level above.
        pub indent: Option<Size>,
        /// The distance from the start of the mark to the text.
        pub body_indent: Option<Size>,
    }
    flatten(props: TextProps)
}

object! {
    /// A style: a named set of properties, stored in the document as a real
    /// Word style that can be changed in Word afterwards.
    ///
    /// A style named like a built-in one changes it: normal, heading1 to
    /// heading9, title, subtitle, quote, code, caption, list, header, footer,
    /// footnote, toc1 to toc9, strong, emph, link. The style "heading"
    /// applies to all heading levels, "paragraph" is another name for
    /// "normal". Any other name makes a new style, used with "style" on an
    /// element.
    pub struct Style {
        /// What the style applies to. A paragraph by default.
        pub kind: Option<StyleKind>,
        /// The style this one is based on.
        pub extends: Option<String>,
        /// The style of the paragraph that follows when Enter is pressed in Word.
        pub next: Option<String>,
        /// For the style "heading": how headings are numbered, for example "1.1" or "1.a)".
        pub numbering: Option<String>,
        /// For the styles "figure" and "equation": how many levels of heading numbers stand before the number, which then starts anew with each of these headings.
        pub within: Option<Within>,
        /// For a table style: lines, backgrounds, stripes and the looks of the header, the last row and the outer columns.
        pub table: Option<TableLook>,
        /// For a list style: the marks of its levels, from the outside in. Levels that are not named repeat the last one.
        pub levels: Vec<ListLevel>,
    }
    flatten(props: TextProps, par: ParProps)
}

impl Style {
    /// Whether it says no more than how something is counted: then it is no
    /// style of Word.
    pub fn only_counts(&self) -> bool {
        let rest = Self {
            within: None,
            ..self.clone()
        };
        self.within.is_some() && rest == Self::default()
    }
}

object! {
    /// The colours and fonts of the theme. Text that uses a theme colour or
    /// font follows when the theme is changed in Word.
    pub struct Theme {
        /// The name of the theme.
        pub name: Option<String>,
        /// The font of headings.
        pub heading_font: Option<FontName>,
        /// The font of the text.
        pub body_font: Option<FontName>,
        /// The main dark colour, used for text.
        pub dark1: Option<Color>,
        /// The main light colour, used for the page.
        pub light1: Option<Color>,
        /// The second dark colour.
        pub dark2: Option<Color>,
        /// The second light colour.
        pub light2: Option<Color>,
        /// The first accent colour, used for headings.
        pub accent1: Option<Color>,
        /// The second accent colour.
        pub accent2: Option<Color>,
        /// The third accent colour.
        pub accent3: Option<Color>,
        /// The fourth accent colour.
        pub accent4: Option<Color>,
        /// The fifth accent colour.
        pub accent5: Option<Color>,
        /// The sixth accent colour.
        pub accent6: Option<Color>,
        /// The colour of links.
        pub hyperlink: Option<Color>,
        /// The colour of links that were followed.
        pub followed_hyperlink: Option<Color>,
    }
    flatten(inks: Inks)
}

/// What is known about the colours of text in the styles of a document.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Inks {
    /// Whether a style draws text in colours that go over into each other.
    /// One colour has to say then that it takes their place.
    pub blended: bool,
}

impl Object for Inks {
    const NAME: &'static str = "Inks";
    fn field_names(_: &mut Vec<&'static str>) {}
    fn set_field(&mut self, _: &str, _: &Value, _: &mut Cx) -> bool {
        false
    }
    fn field_schemas(_: &mut Defs, _: &mut Map<String, Value>) {}
}

impl Theme {
    /// The colour with this index into [`THEME_COLORS`], as red, green and
    /// blue.
    pub fn color(&self, index: u8) -> Color {
        const DEFAULTS: [u32; 12] = [
            0x000000, 0xFFFFFF, 0x1F2A44, 0xE7E6E6, 0x1F4E79, 0xC55A11, 0x7B7B7B, 0xBF8F00,
            0x2E75B6, 0x548235, 0x0563C1, 0x954F72,
        ];
        let set = match index {
            0 => self.dark1,
            1 => self.light1,
            2 => self.dark2,
            3 => self.light2,
            4 => self.accent1,
            5 => self.accent2,
            6 => self.accent3,
            7 => self.accent4,
            8 => self.accent5,
            9 => self.accent6,
            10 => self.hyperlink,
            _ => self.followed_hyperlink,
        };
        match set {
            Some(Color::Rgb(r, g, b)) => Color::Rgb(r, g, b),
            _ => Color::hex(DEFAULTS[usize::from(index.min(11))]),
        }
    }

    fn check(&self, cx: &mut Cx) {
        let colors = [
            self.dark1,
            self.light1,
            self.dark2,
            self.light2,
            self.accent1,
            self.accent2,
            self.accent3,
            self.accent4,
            self.accent5,
            self.accent6,
            self.hyperlink,
            self.followed_hyperlink,
        ];
        for (c, (key, _)) in colors.iter().zip(THEME_COLORS) {
            if matches!(c, Some(Color::Theme(_) | Color::Auto)) {
                cx.key(key, |cx| {
                    cx.error_hint(
                        "a colour of the theme is given as red, green and blue",
                        "write a colour such as \"#1f4e79\"",
                    );
                });
            }
        }
        if let Some(name) = &self.name
            && name.chars().count() > 64
        {
            cx.key("name", |cx| {
                cx.error("the name of a theme has at most 64 characters", None)
            });
        }
    }
}

object! {
    /// Information about the document, stored in the file.
    pub struct Info {
        /// The title.
        pub title: Option<String>,
        /// The authors.
        pub author: OneOrMany<String>,
        /// What the document is about.
        pub subject: Option<String>,
        /// Keywords.
        pub keywords: OneOrMany<String>,
        /// A description.
        pub description: Option<String>,
        /// A category.
        pub category: Option<String>,
        /// The company.
        pub company: Option<String>,
        /// The date as "2026-01-31" or "2026-01-31T12:00:00Z". No date is stored by default, so that the same input gives the same file.
        pub date: Option<String>,
        /// Properties of your own, by name: a text, a number, true or false, or a date as {"date": "2026-01-31"}. Word lists them under the properties of the file, and the field "property" shows one in the text.
        pub custom: BTreeMap<String, CustomValue>,
    }
}

/// The value of a property of the document's own.
#[derive(Debug, Clone, PartialEq)]
pub enum CustomValue {
    /// A text.
    Text(String),
    /// A whole number.
    Int(i32),
    /// Any other number.
    Number(f64),
    /// Yes or no.
    Bool(bool),
    /// A date and time, as Word stores it.
    Date(String),
}

impl CustomValue {
    /// The value as the text a field shows.
    pub fn shown(&self) -> String {
        match self {
            Self::Text(s) => s.clone(),
            Self::Int(n) => n.to_string(),
            Self::Number(n) => number_text(*n),
            Self::Bool(true) => "Y".into(),
            Self::Bool(false) => "N".into(),
            Self::Date(d) => d.get(..10).unwrap_or(d).to_owned(),
        }
    }
}

/// A number as text: written out where that is short, with an exponent
/// where it would run to hundreds of digits.
pub fn number_text(n: f64) -> String {
    if n == 0.0 {
        "0".to_owned()
    } else if (1e-6..1e15).contains(&n.abs()) {
        n.to_string()
    } else {
        format!("{n:e}")
    }
}

/// Whether a file can hold every character of a text. The few it cannot
/// hold would otherwise be left out without a word.
pub fn storable(s: &str) -> bool {
    s.chars().all(crate::xml::is_xml_char)
}

/// Whether a sign cannot be seen or turns the text around it, so that
/// a text looks like another one.
pub fn hidden_sign(c: char) -> bool {
    matches!(
        c,
        '\u{200B}'..='\u{200F}'
            | '\u{2028}'..='\u{202E}'
            | '\u{2060}'..='\u{2069}'
            | '\u{FEFF}'
            | '\u{00AD}'
            | '\u{061C}'
            | '\u{180B}'..='\u{180F}'
            | '\u{034F}'
            | '\u{115F}'
            | '\u{1160}'
            | '\u{3164}'
            | '\u{FFA0}'
            | '\u{FE00}'..='\u{FE0F}'
            | '\u{E0000}'..='\u{E0FFF}'
    )
}

/// The most properties of its own a document has.
pub const MAX_CUSTOM_PROPERTIES: usize = 200;

impl Decode for CustomValue {
    fn decode(v: &Value, cx: &mut Cx) -> Option<Self> {
        match v {
            Value::String(s) => {
                if s.chars().count() > 255
                    || s.chars().any(|c| c.is_control() && c != '\t')
                    || !storable(s)
                {
                    cx.error(
                        "the text of a property has at most 255 characters on one line, each of which a file can hold",
                        None,
                    );
                    return None;
                }
                Some(Self::Text(s.clone()))
            }
            Value::Bool(b) => Some(Self::Bool(*b)),
            Value::Number(n) => {
                if let Some(i) = n.as_i64().and_then(|i| i32::try_from(i).ok()) {
                    return Some(Self::Int(i));
                }
                match n.as_f64() {
                    Some(f) if f.is_finite() => Some(Self::Number(f)),
                    _ => {
                        cx.error("this number is too large for a property", None);
                        None
                    }
                }
            }
            Value::Object(map) if map.len() == 1 && map.contains_key("date") => {
                let date = map
                    .get("date")
                    .and_then(Value::as_str)
                    .and_then(normal_date);
                if date.is_none() {
                    cx.key("date", |cx| {
                        cx.error_hint(
                            "this is not a date",
                            "write \"2026-01-31\" or \"2026-01-31T12:00:00Z\"",
                        );
                    });
                }
                date.map(Self::Date)
            }
            _ => {
                cx.expected(
                    "the value of a property: a text, a number, true or false, or {\"date\": \"2026-01-31\"}",
                    v,
                );
                None
            }
        }
    }

    fn schema(_: &mut Defs) -> Value {
        json!({
            "description": "The value of a property: a text, a number, true or false, or a date as {\"date\": \"2026-01-31\"}.",
            "anyOf": [
                { "type": "string" },
                { "type": "number" },
                { "type": "boolean" },
                { "type": "object", "required": ["date"], "properties": { "date": { "type": "string" } }, "additionalProperties": false }
            ]
        })
    }
}

keyword! {
    /// What readers may still do in a protected document.
    pub enum Protect {
        /// Nothing: the document is read only.
        ReadOnly = "read_only",
        /// Add comments.
        Comments = "comments",
        /// Change the text, with every change tracked.
        TrackedChanges = "tracked_changes",
        /// Fill in form fields.
        Forms = "forms",
    }
}

object! {
    /// A protection that says more than what stays allowed.
    pub struct ProtectSetup {
        /// What readers may still do.
        pub allow: Option<Protect>,
        /// The password Word asks for before it ends the protection: 1 to 15 characters. It keeps nothing secret.
        pub password: Option<String>,
    }
}

/// What readers may still do, and who may change that.
#[derive(Clone, PartialEq, Eq)]
pub struct Protection {
    /// What readers may still do.
    pub allow: Protect,
    /// What Word asks for before it ends the protection.
    pub password: Option<String>,
}

// The password is not for logs.
impl std::fmt::Debug for Protection {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Protection")
            .field("allow", &self.allow)
            .field("password", &self.password.as_ref().map(|_| "…"))
            .finish()
    }
}

impl Decode for Protection {
    fn decode(v: &Value, cx: &mut Cx) -> Option<Self> {
        let Value::Object(map) = v else {
            return Protect::decode(v, cx).map(|allow| Self {
                allow,
                password: None,
            });
        };
        let setup: ProtectSetup = decode_map(map, cx, &[]);
        if let Some(password) = &setup.password {
            cx.key("password", |cx| {
                let most = crate::lock::MAX_PASSWORD;
                if !(1..=most).contains(&password.encode_utf16().count()) {
                    cx.error(
                        format!("the password of a protection has 1 to {most} characters: Word looks at no more"),
                        None,
                    );
                } else if password.chars().any(char::is_control) {
                    cx.error("the password holds a sign that nobody can type", None);
                }
            });
        }
        if map.get("allow").is_none_or(Value::is_null) {
            cx.error_hint(
                "the protection does not say what stays allowed",
                "write {\"allow\": \"read_only\", \"password\": \"…\"}",
            );
        }
        Some(Self {
            allow: setup.allow?,
            password: setup.password,
        })
    }

    fn schema(defs: &mut Defs) -> Value {
        let word = Protect::schema(defs);
        let setup = ProtectSetup::schema(defs);
        json!({ "anyOf": [word, setup] })
    }
}

/// A date and time as Word stores it: `2026-01-31T12:00:00Z`.
pub fn normal_date(s: &str) -> Option<String> {
    let b = s.as_bytes();
    let digits = |r: std::ops::Range<usize>| -> Option<u32> {
        let part = s.get(r)?;
        (part.bytes().all(|c| c.is_ascii_digit())).then(|| part.parse().ok())?
    };
    if b.len() < 10 || b[4] != b'-' || b[7] != b'-' {
        return None;
    }
    let (y, m, d) = (digits(0..4)?, digits(5..7)?, digits(8..10)?);
    let leap = y % 4 == 0 && (y % 100 != 0 || y % 400 == 0);
    let days = match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => return None,
    };
    if y < 1601 || d == 0 || d > days {
        return None;
    }
    if b.len() == 10 {
        return Some(format!("{s}T00:00:00Z"));
    }
    if b.len() != 20 || b[10] != b'T' || b[13] != b':' || b[16] != b':' || b[19] != b'Z' {
        return None;
    }
    let (h, mi, sec) = (digits(11..13)?, digits(14..16)?, digits(17..19)?);
    (h < 24 && mi < 60 && sec < 60).then(|| s.to_owned())
}

fn check_info(info: &Info, cx: &mut Cx) {
    if let Some(date) = &info.date
        && normal_date(date).is_none()
    {
        cx.key("date", |cx| {
            cx.error_hint(
                format!("\"{}\" is not a date", shorten(date)),
                "write \"2026-01-31\" or \"2026-01-31T12:00:00Z\"",
            );
        });
    }
    if info.custom.len() > MAX_CUSTOM_PROPERTIES {
        cx.key("custom", |cx| {
            cx.error(
                format!("a document has at most {MAX_CUSTOM_PROPERTIES} properties of its own"),
                None,
            );
        });
    }
    // Word tells the names apart without regard to capital letters.
    let mut seen: BTreeMap<String, &str> = BTreeMap::new();
    for name in info.custom.keys().take(MAX_CUSTOM_PROPERTIES) {
        cx.key("custom", |cx| {
            cx.key(name, |cx| {
                if name.trim().is_empty()
                    || name.trim() != name
                    || name.chars().count() > 255
                    || !storable(name)
                    || name
                        .chars()
                        .any(|c| c.is_control() || c == '"' || c == '\\')
                {
                    cx.error(
                        "the name of a property has 1 to 255 characters, without quotes and backslashes, and no spaces at its start or end",
                        None,
                    );
                } else if let Some(first) = seen.insert(name.to_lowercase(), name) {
                    cx.error(
                        format!("Word cannot tell this name from \"{}\"", shorten(first)),
                        Some("names that differ only in capital letters are one name to Word".into()),
                    );
                }
            });
        });
    }
    let long = |s: &Option<String>| s.as_ref().is_some_and(|s| s.chars().count() > 1024);
    if long(&info.title)
        || long(&info.subject)
        || long(&info.description)
        || long(&info.category)
        || long(&info.company)
        || info.author.0.len() > 64
        || info.keywords.0.len() > 256
        || info
            .author
            .0
            .iter()
            .chain(&info.keywords.0)
            .any(|s| s.chars().count() > 255)
    {
        cx.error(
            "the information about the document is too long",
            Some("a text has at most 1024 characters, a name or keyword 255".into()),
        );
    }
}

/// How notes are numbered: the name of the format in WordprocessingML.
/// Like a page numbering it keeps its case: "i" and "I" differ.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NoteNumbering(pub &'static str);

impl Decode for NoteNumbering {
    fn decode(v: &Value, cx: &mut Cx) -> Option<Self> {
        match counter(v).filter(|n| n.custom().is_none()) {
            Some(n) => Some(Self(n.fmt())),
            None => {
                cx.error_hint(
                    "this is not a numbering for notes",
                    "write \"1\", \"i\", \"I\", \"a\", \"A\", or \"*\" for the signs *, †, ‡, §",
                );
                None
            }
        }
    }

    fn schema(_: &mut Defs) -> Value {
        json!({ "type": ["string", "integer"], "description": format!("How notes are numbered: {COUNTERS}.") })
    }
}

keyword! {
    /// When the numbers of notes start again.
    pub enum NoteRestart {
        /// Never: the notes are numbered through the document.
        Never = "never" | "continuous",
        /// In every section.
        Section = "section",
        /// On every page. For footnotes only.
        Page = "page",
    }
}

keyword! {
    /// Where notes stand.
    pub enum NotePosition {
        /// Footnotes: at the bottom of the page.
        PageBottom = "page_bottom" | "bottom",
        /// Footnotes: right under the text.
        BeneathText = "beneath_text" | "text",
        /// Endnotes: at the end of the document.
        DocumentEnd = "document_end" | "document",
        /// Endnotes: at the end of each section.
        SectionEnd = "section_end" | "section",
    }
}

object! {
    /// How the footnotes or the endnotes of the document are numbered and
    /// where they stand. Word's own defaults apply to what is left out.
    pub struct NoteSetup {
        /// The numbers: "1", "i", "I", "a", "A" or "*" for the signs *, †, ‡, §.
        pub numbering: Option<NoteNumbering>,
        /// The number of the first note.
        pub start: Option<u32>,
        /// When the numbers start again: "never", "section" or, for footnotes, "page".
        pub restart: Option<NoteRestart>,
        /// Footnotes: "page_bottom" or "beneath_text". Endnotes: "document_end" or "section_end".
        pub position: Option<NotePosition>,
    }
}

impl NoteSetup {
    fn check(&self, endnotes: bool, cx: &mut Cx) {
        if self.start.is_some_and(|s| !(1..=16383).contains(&s)) {
            cx.key("start", |cx| {
                cx.error("the first note has a number from 1 to 16383", None);
            });
        }
        if endnotes && self.restart == Some(NoteRestart::Page) {
            cx.key("restart", |cx| {
                cx.error(
                    "endnotes cannot start again on every page",
                    Some("use \"section\" or \"never\"".into()),
                );
            });
        }
        let wrong = match self.position {
            Some(NotePosition::PageBottom | NotePosition::BeneathText) => endnotes,
            Some(NotePosition::DocumentEnd | NotePosition::SectionEnd) => !endnotes,
            None => false,
        };
        if wrong {
            cx.key("position", |cx| {
                cx.error(
                    if endnotes {
                        "endnotes stand at the end of the document or of the section"
                    } else {
                        "footnotes stand at the bottom of the page or beneath the text"
                    },
                    Some(
                        if endnotes {
                            "use \"document_end\" or \"section_end\""
                        } else {
                            "use \"page_bottom\" or \"beneath_text\""
                        }
                        .into(),
                    ),
                );
            });
        }
    }
}

object! {
    /// A document.
    pub struct Document {
        /// The version of the format. Must be 1.
        pub hieratic: u32,
        /// Information about the document.
        pub info: Info,
        /// The page setup.
        pub page: PageSetup,
        /// Numbers beside the lines: true, or an object as in "page".
        pub line_numbers: Option<LineNumbersSpec>,
        /// The colours and fonts of the theme.
        pub theme: Theme,
        /// Font files (TrueType) that travel inside the document, by the names they were handed over under, so that it looks the same where they are not installed. In the text a font is named by its family, as always.
        pub fonts: crate::font::Fonts,
        /// Styles by name.
        pub styles: BTreeMap<String, Style>,
        /// How footnotes are numbered and where they stand.
        pub footnotes: NoteSetup,
        /// How endnotes are numbered and where they stand.
        pub endnotes: NoteSetup,
        /// What readers may still do: "read_only", "comments", "tracked_changes" or "forms". {"allow": "read_only", "password": "…"} makes Word ask for a password before it ends the protection. It keeps readers from changing the document by accident; it is no encryption, and who knows how can take it out.
        pub protect: Option<Protection>,
        /// Whether Word tracks every change made from now on. With "edit": whether the changes of this request are shown as tracked, so that a reader can accept or reject them; {"author": "Ada Lovelace", "date": "2026-01-31"} says who made them, and when.
        pub track_changes: Option<TrackChanges>,
        /// A Word file to write the document into, by the name it was handed over under: its styles, theme, fonts, lists, page setup, headers and footers are taken over.
        pub template: Option<TemplateRef>,
        /// In place of "content": an existing Word file, by the name it was handed over under, that is changed as "changes" says. Everything else in the file stays as it is.
        pub edit: Option<EditRef>,
        /// Whether straight quotation marks in texts become those of the language: true, or "alternative" for the other ones some languages have. The marks of code stay as they are.
        pub smart_quotes: crate::quoting::SmartQuotes,
        /// What to change in the file named by "edit": a list of changes. {"fill": true} fills the placeholders that stand in the text of the file, such as {{ name }} or {{ total | currency:EUR }}, with the "data" of the request; {"replace": {"old": "new"}} exchanges texts.
        pub changes: Option<Changes>,
        /// The content.
        pub content: Content,
    }
    flatten(props: TextProps, par: ParProps, derived: Derived)
    required(hieratic)
}

/// What was worked out when the whole document had been read. It is not part
/// of the format.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Derived {
    /// The citations and the list of works.
    pub literature: Option<std::sync::Arc<crate::literature::Literature>>,
    /// For content that goes into an existing file: where each piece ends
    /// in the content, and the page around its place.
    pub pieces: Vec<(usize, crate::template::Room)>,
    /// For content that goes into an existing file: the bookmarks of the
    /// file it refers to, with the text in each.
    pub marks: BTreeMap<String, String>,
    /// The data that controls are bound to.
    pub store: Option<std::sync::Arc<crate::control::Store>>,
    /// The labels whose number alone is referred to.
    pub(crate) number_refs: std::collections::BTreeSet<String>,
    /// For a chart of a file that is drawn anew: the colours its parts have.
    pub(crate) kept: crate::tree::Kept,
    /// What the document says without any effect.
    pub warnings: Vec<crate::decode::Problem>,
}

impl Object for Derived {
    const NAME: &'static str = "Derived";
    fn field_names(_: &mut Vec<&'static str>) {}
    fn set_field(&mut self, _: &str, _: &Value, _: &mut Cx) -> bool {
        false
    }
    fn field_schemas(_: &mut Defs, _: &mut Map<String, Value>) {}
}

/// A template, by the name of its file.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct TemplateRef {
    /// The name the file was handed over under.
    pub name: String,
    /// What was read from the file.
    pub parts: Option<std::sync::Arc<crate::template::Template>>,
}

impl Decode for TemplateRef {
    fn decode(v: &Value, cx: &mut Cx) -> Option<Self> {
        let Value::String(name) = v else {
            cx.expected("the name of a template that was handed over", v);
            return None;
        };
        // The file was opened before anything else was read.
        Some(Self {
            name: name.clone(),
            parts: cx.template.clone(),
        })
    }

    fn schema(_: &mut Defs) -> Value {
        json!({ "type": "string", "minLength": 1 })
    }
}

/// An existing Word file to change, by the name of the file.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct EditRef {
    /// The name the file was handed over under.
    pub name: String,
    /// The file with the changes made.
    pub done: Option<std::sync::Arc<[u8]>>,
}

impl Decode for EditRef {
    fn decode(v: &Value, cx: &mut Cx) -> Option<Self> {
        let Value::String(name) = v else {
            cx.expected("the name of a Word file that was handed over", v);
            return None;
        };
        Some(Self {
            name: name.clone(),
            done: None,
        })
    }

    fn schema(_: &mut Defs) -> Value {
        json!({ "type": "string", "minLength": 1 })
    }
}

/// The most changes one request may hold.
pub const MAX_CHANGES: usize = 2000;
/// The most texts one change may exchange.
pub const MAX_REPLACE: usize = 500;
/// The most characters of a text that is looked for.
pub const MAX_REPLACE_OLD: usize = 1000;
/// The most characters of a text that is put in.
pub const MAX_REPLACE_NEW: usize = 10_000;

/// The most cells of a row that one change gives texts.
pub const MAX_CHANGE_CELLS: usize = 63;
/// The largest number of a block, a table or a row.
pub const MAX_PLACE: u64 = 1_000_000;

/// One change to a file.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct FileChange {
    /// Fill the placeholders of the file with the data.
    pub fill: bool,
    /// The list of the data the text is written for, once for each entry.
    pub records: Option<String>,
    /// Texts to exchange, old for new.
    pub replace: Vec<(String, String)>,
    /// A change at a place the file names or counts.
    pub place: Option<crate::places::Step>,
    /// New content for the place, written as in a new document.
    pub content: Option<Content>,
    /// The file for a picture that gets another one.
    pub image: Option<(crate::decode::Found, Option<crate::decode::Found>)>,
}

object! {
    /// Who makes the changes of a request, and when.
    pub struct Signature {
        /// Who. "Author" by default.
        pub author: Option<String>,
        /// When, as "2026-01-31" or "2026-01-31T12:00:00Z". No date by default.
        pub date: Option<String>,
    }
}

/// Whether changes are tracked: `true`, or who makes them.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct TrackChanges {
    /// Whether they are.
    pub on: bool,
    /// Who makes them, if that is said.
    pub by: Option<Signature>,
}

impl Decode for TrackChanges {
    fn decode(v: &Value, cx: &mut Cx) -> Option<Self> {
        match v {
            Value::Bool(on) => Some(Self { on: *on, by: None }),
            Value::Object(map) => {
                let mut by: Signature = decode_map(map, cx, &[]);
                crate::track::check_signature(&by.author, &mut by.date, cx);
                Some(Self {
                    on: true,
                    by: Some(by),
                })
            }
            _ => {
                cx.expected("true, or who makes the changes", v);
                None
            }
        }
    }

    fn schema(defs: &mut Defs) -> Value {
        let by = Signature::schema(defs);
        json!({ "anyOf": [{ "type": "boolean" }, by] })
    }
}

/// The changes to a file, in order.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Changes(pub Vec<FileChange>);

/// The keys of a change, for suggestions.
const CHANGE_KEYS: &[&str] = &[
    "fill",
    "records",
    "replace",
    "bookmark",
    "control",
    "table",
    "row",
    "after_row",
    "cells",
    "block",
    "after",
    "add",
    "text",
    "checked",
    "remove",
    "content",
    "accept",
    "reject",
    "author",
    "in",
    "cell",
    "image",
    "src",
    "alt",
    "fit",
    "fallback",
    "chart",
    "labels",
    "categories",
    "series",
    "tree",
    "totals",
    "title",
];

const CHANGE_FORMS: &str = "a change is one of: {\"fill\": true}, {\"replace\": {\"old\": \"new\"}}, {\"bookmark\": \"name\", \"text\": \"…\"}, {\"control\": \"tag\", \"text\": \"…\"}, {\"control\": \"tag\", \"checked\": true}, {\"table\": 1, \"row\": 2, \"cells\": [\"…\"]}, {\"table\": 1, \"row\": 2, \"remove\": true}, {\"table\": 1, \"after_row\": 2, \"add\": [[\"…\"]]}, {\"block\": 3, \"text\": \"…\"}, {\"block\": 3, \"remove\": true}, {\"after\": 3, \"add\": [\"…\"]}, {\"accept\": true} and {\"reject\": true} for the tracked changes of the file, with \"author\" or \"block\" for some of them, and {\"after\": 3, \"content\": […]} with \"block\", \"bookmark\" or \"control\" in place of \"after\" as well, or with \"table\", \"row\" and \"cell\"; \"in\": \"header 1\" beside a block, a table or \"after\" names a place in a header or a footer; {\"image\": \"Logo\", \"src\": \"new.png\"} puts another file into a picture; {\"chart\": 1, \"labels\": [\"…\"], \"series\": [{\"values\": [1, 2]}]} gives a chart other numbers";

/// A text that a change puts into the file: a line end in it is a line
/// break, a tab a tab.
fn change_text(v: &Value, cx: &mut Cx) -> Option<String> {
    // A lone placeholder keeps the kind of its value, so a number may
    // come where a text is meant.
    let number;
    let text = match v {
        Value::String(text) => text,
        Value::Number(n) => {
            number = n.to_string();
            &number
        }
        _ => {
            cx.expected("a text", v);
            return None;
        }
    };
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    if text.chars().count() > MAX_REPLACE_NEW {
        cx.error(
            format!("a new text has at most {MAX_REPLACE_NEW} characters"),
            None,
        );
        return None;
    }
    if text
        .chars()
        .any(|c| (c.is_control() && c != '\n' && c != '\t') || hidden_sign(c))
    {
        cx.error_hint(
            "the text holds a sign that cannot be seen",
            "leave such signs out; a line end and a tab are fine",
        );
        return None;
    }
    Some(text)
}

/// The name of a bookmark or a content control.
fn change_name(v: &Value, what: &str, cx: &mut Cx) -> Option<String> {
    match v {
        Value::String(name) if !name.is_empty() && name.chars().count() <= 255 => {
            Some(name.clone())
        }
        _ => {
            cx.expected(what, v);
            None
        }
    }
}

/// The number of a block, a table or a row.
fn change_number(v: &Value, least: u64, cx: &mut Cx) -> Option<usize> {
    match v.as_u64() {
        Some(n) if n >= least && n <= MAX_PLACE => usize::try_from(n).ok(),
        _ => {
            cx.expected(
                if least == 0 {
                    "a whole number from 0: the place to add behind, 0 for the start"
                } else {
                    "a whole number from 1, counted in the file as it was handed over"
                },
                v,
            );
            None
        }
    }
}

/// The texts of the cells of a row; `null` leaves a cell alone.
fn change_cells(v: &Value, cx: &mut Cx) -> Option<Vec<Option<String>>> {
    let Value::Array(items) = v else {
        cx.expected("a list of texts, one for each cell of the row", v);
        return None;
    };
    if items.len() > MAX_CHANGE_CELLS {
        cx.error(format!("a row has at most {MAX_CHANGE_CELLS} cells"), None);
        return None;
    }
    let mut out = Vec::with_capacity(items.len());
    let mut sound = true;
    for (i, item) in items.iter().enumerate() {
        cx.index(i, |cx| match item {
            Value::Null => out.push(None),
            other => match change_text(other, cx) {
                Some(text) => out.push(Some(text)),
                None => sound = false,
            },
        });
    }
    sound.then_some(out)
}

/// The most series, labels and numbers a chart of a file can get.
const MAX_CHART_SERIES: usize = 255;
const MAX_CHART_LABELS: usize = 4000;
const MAX_CHART_VALUES: usize = 20_000;

/// A text in a chart: one line, not long.
fn chart_text(v: &Value, what: &str, cx: &mut Cx) -> Option<String> {
    match v {
        Value::String(text) if text.chars().count() <= 255 => {
            if text.chars().any(|c| c.is_control() || hidden_sign(c)) {
                cx.error_hint(
                    "the text holds a line end, a tab or a sign that cannot be seen",
                    "texts in a chart stand on one line; leave such signs out",
                );
                return None;
            }
            Some(text.clone())
        }
        Value::String(_) => {
            cx.error("a text in a chart has at most 255 characters", None);
            None
        }
        _ => {
            cx.expected(what, v);
            None
        }
    }
}

/// A number of a chart; `null` leaves a gap.
#[allow(clippy::option_option)]
fn chart_number(v: &Value, cx: &mut Cx) -> Option<Option<f64>> {
    match v {
        Value::Null => Some(None),
        Value::Number(n) => match n.as_f64() {
            Some(n) if n.abs() <= 1e15 => Some(Some(n)),
            _ => {
                cx.error("a number in a chart lies between -1e15 and 1e15", None);
                None
            }
        },
        _ => {
            cx.expected("a number, or null for a gap", v);
            None
        }
    }
}

/// A list with at most `most` entries, each read by `read`.
fn chart_list<T>(
    v: &Value,
    what: &str,
    most: usize,
    cx: &mut Cx,
    read: &mut dyn FnMut(&Value, &mut Cx) -> Option<T>,
) -> Option<Vec<T>> {
    let Value::Array(items) = v else {
        cx.expected(what, v);
        return None;
    };
    if items.is_empty() {
        cx.error("the list is empty", None);
        return None;
    }
    if items.len() > most {
        cx.error(format!("there are at most {most} here"), None);
        return None;
    }
    if !cx.count_elements(items.len()) {
        return None;
    }
    let mut out = Vec::with_capacity(items.len());
    for (i, item) in items.iter().enumerate() {
        let one = cx.index(i, |cx| read(item, cx));
        out.extend(one);
    }
    (out.len() == items.len()).then_some(out)
}

/// How far error bars reach: a list for both sides, one for each side, or
/// `null` for none.
fn chart_reach(v: &Value, cx: &mut Cx) -> Option<crate::charting::Reach> {
    let list = |v: &Value, cx: &mut Cx| {
        let what = "a list of numbers";
        chart_list(v, what, MAX_CHART_LABELS, cx, &mut |v, cx| {
            let n = chart_number(v, cx)?;
            if n.is_some_and(|n| n < 0.0) {
                cx.error("an error bar has a length from zero on", None);
                return None;
            }
            Some(n)
        })
    };
    match v {
        Value::Null => Some(Default::default()),
        Value::Array(_) => list(v, cx).map(|l| (l.clone(), l)),
        Value::Object(map)
            if !map.is_empty() && map.keys().all(|k| k == "plus" || k == "minus") =>
        {
            let mut side = |key: &str| match map.get(key) {
                Some(v) => cx.key(key, |cx| list(v, cx)),
                None => Some(Vec::new()),
            };
            side("plus").zip(side("minus"))
        }
        _ => {
            cx.expected(
                "a list of numbers, {\"plus\": [1, 2], \"minus\": [1, 3]}, or null for no error bars",
                v,
            );
            None
        }
    }
}

/// The numbers of one series of a chart of the file.
fn chart_series(v: &Value, cx: &mut Cx) -> Option<crate::charting::Series> {
    const KEYS: &[&str] = &[
        "name",
        "values",
        "points",
        "x",
        "sizes",
        "errors",
        "x_errors",
        "label_texts",
        "samples",
    ];
    let map = match v {
        // Only numbers: the values of a series that keeps its name.
        Value::Array(_) => {
            let values = chart_list(v, "a list", MAX_CHART_LABELS, cx, &mut chart_number)?;
            return Some(crate::charting::Series {
                values,
                ..Default::default()
            });
        }
        Value::Object(map) => map,
        _ => {
            cx.expected("a series: {\"name\": \"…\", \"values\": [1, 2]}", v);
            return None;
        }
    };
    let mut sound = true;
    for key in map.keys().filter(|k| !KEYS.contains(&k.as_str())) {
        sound = false;
        cx.key(key, |cx| {
            let hint = cx.suggest(key, KEYS);
            cx.error(
                format!(
                    "a series of a chart of the file does not have the property \"{}\"",
                    shorten(key)
                ),
                hint.or_else(|| {
                    Some("it has \"name\" and \"values\" or \"points\"; how it looks stays".into())
                }),
            );
        });
    }
    let mut out = crate::charting::Series::default();
    if let Some(v) = map.get("name") {
        out.name = cx.key("name", |cx| chart_text(v, "the name of the series", cx));
        sound &= out.name.is_some();
    }
    if map.contains_key("points") {
        for key in ["values", "x", "sizes"] {
            if map.contains_key(key) {
                sound = false;
                cx.key(key, |cx| {
                    cx.error(format!("\"{key}\" does not go with \"points\""), None);
                });
            }
        }
    } else if map.contains_key("samples") {
        if map.contains_key("values") {
            sound = false;
            cx.key("values", |cx| {
                cx.error("\"values\" does not go with \"samples\"", None);
            });
        }
    } else if !map.contains_key("values") {
        sound = false;
        cx.error_hint(
            "the series has no numbers",
            "give it \"values\", or \"points\" for a chart of dots",
        );
    }
    let what = "a list of numbers";
    for (key, list) in [
        ("values", &mut out.values),
        ("x", &mut out.x),
        ("sizes", &mut out.sizes),
    ] {
        if let Some(v) = map.get(key) {
            let read = cx.key(key, |cx| {
                chart_list(v, what, MAX_CHART_LABELS, cx, &mut chart_number)
            });
            sound &= read.is_some();
            *list = read.unwrap_or_default();
        }
    }
    if let Some(v) = map.get("points") {
        let points = cx.key("points", |cx| {
            let what = "a list of points: [[1, 2], [3, 4]]";
            chart_list(v, what, MAX_CHART_LABELS, cx, &mut |v, cx| {
                let p = chart_list(v, "a point: [x, y]", 3, cx, &mut chart_number)?;
                if p.len() < 2 {
                    cx.error_hint("a point has two numbers", "write [x, y]");
                    return None;
                }
                Some(p)
            })
        });
        sound &= points.is_some();
        let points = points.unwrap_or_default();
        let sized = points.iter().filter(|p| p.len() == 3).count();
        if sized > 0 && sized < points.len() {
            sound = false;
            cx.error("some points have a size and some have none", None);
        }
        for p in points {
            out.x.push(p[0]);
            out.values.push(p[1]);
            out.sizes.extend(p.get(2));
        }
    }
    for (key, reach) in [("errors", &mut out.errors), ("x_errors", &mut out.x_errors)] {
        if let Some(v) = map.get(key) {
            *reach = cx.key(key, |cx| chart_reach(v, cx));
            sound &= reach.is_some();
        }
    }
    if let Some(v) = map.get("label_texts") {
        out.label_texts = cx.key("label_texts", |cx| {
            chart_list(
                v,
                "a list of texts",
                MAX_CHART_LABELS,
                cx,
                &mut |v, cx| match v {
                    Value::Null => Some(None),
                    v => chart_text(v, "a text, or null for no label", cx).map(Some),
                },
            )
        });
        sound &= out.label_texts.is_some();
    }
    if let Some(v) = map.get("samples") {
        let what = "a list for each label: [[1, 2, 3], [4, 5]]";
        out.samples = cx.key("samples", |cx| {
            chart_list(v, what, MAX_CHART_LABELS, cx, &mut |v, cx| {
                chart_list(
                    v,
                    "a list of numbers",
                    MAX_CHART_LABELS,
                    cx,
                    &mut chart_number,
                )
            })
        });
        sound &= out.samples.is_some();
    }
    sound.then_some(out)
}

/// Other numbers or texts for a chart of the file that is changed.
fn decode_rechart(
    map: &serde_json::Map<String, Value>,
    cx: &mut Cx,
) -> Option<crate::places::Step> {
    use crate::imagery::Which;
    let which = cx.key("chart", |cx| match map.get("chart") {
        Some(v @ Value::Number(_)) => change_number(v, 1, cx).map(Which::Number),
        v => change_name(
            v.unwrap_or(&Value::Null),
            "the number of a chart, or its title, alternative text or name",
            cx,
        )
        .map(Which::Name),
    });
    let key = if map.contains_key("labels") {
        "labels"
    } else {
        "categories"
    };
    if key == "labels" && map.contains_key("categories") {
        cx.key("categories", |cx| {
            cx.error("\"categories\" is another word for \"labels\"", None);
        });
    }
    let labels = map.get(key).and_then(|v| {
        cx.key(key, |cx| {
            chart_list(
                v,
                "a list of texts",
                MAX_CHART_LABELS,
                cx,
                &mut |v, cx| match v {
                    Value::Number(n) => Some(n.to_string()),
                    _ => chart_text(v, "a text", cx),
                },
            )
        })
    });
    let series = map.get("series").and_then(|v| {
        cx.key("series", |cx| {
            let what = "a list of series: [{\"name\": \"…\", \"values\": [1, 2]}]";
            let series = chart_list(v, what, MAX_CHART_SERIES, cx, &mut chart_series)?;
            let samples = |s: &crate::charting::Series| -> usize {
                s.samples.iter().flatten().map(Vec::len).sum()
            };
            let all: usize = series.iter().map(|s| s.values.len() + samples(s)).sum();
            if all > MAX_CHART_VALUES {
                cx.error(
                    format!("a chart holds at most {MAX_CHART_VALUES} values"),
                    None,
                );
                return None;
            }
            Some(series)
        })
    });
    let tree = map.get("tree").and_then(|v| {
        cx.key("tree", |cx| {
            let before = cx.problem_count();
            let tree = Vec::<crate::tree::TreeNode>::decode(v, cx)?;
            if cx.problem_count() == before {
                crate::tree::check_parts(&tree, cx);
            }
            (cx.problem_count() == before).then_some(tree)
        })
    });
    let totals = map.get("totals").and_then(|v| {
        cx.key("totals", |cx| match v {
            // An empty list: none of the labels is a sum.
            Value::Array(list) if list.is_empty() => Some(Vec::new()),
            v => chart_list(v, "a list of labels", MAX_CHART_LABELS, cx, &mut |v, cx| {
                chart_text(v, "a label", cx)
            }),
        })
    });
    let title = map
        .get("title")
        .and_then(|v| cx.key("title", |cx| chart_text(v, "the title, \"\" for none", cx)));
    let alt = map
        .get("alt")
        .and_then(|v| cx.key("alt", |cx| change_text(v, cx)))
        .map(|alt| alt.replace(['\n', '\t'], " "));
    if map.len() == 1 {
        cx.error_hint(
            "the change names a chart and nothing that is to change",
            "write {\"chart\": 1, \"labels\": [\"Jan\", \"Feb\"], \"series\": [{\"values\": [3, 4]}]}",
        );
    }
    if !cx.is_ok() {
        return None;
    }
    Some(crate::places::Step::Chart {
        which: which?,
        new: crate::charting::New {
            labels,
            series,
            tree,
            totals,
            title,
            alt,
        },
    })
}

/// Another file for a picture of the file that is changed.
#[allow(clippy::type_complexity)]
fn decode_exchange(
    map: &serde_json::Map<String, Value>,
    number: usize,
    cx: &mut Cx,
) -> (
    Option<crate::places::Step>,
    Option<(crate::decode::Found, Option<crate::decode::Found>)>,
) {
    use crate::imagery::{Fit, Which};
    let which = map.get("image").and_then(|v| {
        cx.key("image", |cx| match v {
            Value::Number(_) => change_number(v, 1, cx).map(Which::Number),
            _ => change_name(
                v,
                "the number of a picture, or its alternative text or name",
                cx,
            )
            .map(Which::Name),
        })
    });
    if !map.contains_key("src") {
        cx.error_hint(
            "the change names a picture and no file for it",
            "write {\"image\": 1, \"src\": \"new.png\"}",
        );
        return (None, None);
    }
    let fit = match map.get("fit") {
        None => Some(Fit::Contain),
        Some(v) => cx
            .key("fit", |cx| ImageFit::decode(v, cx))
            .map(|fit| match fit {
                ImageFit::Contain => Fit::Contain,
                ImageFit::Cover => Fit::Cover,
                ImageFit::Stretch => Fit::Stretch,
            }),
    };
    let alt = match map.get("alt") {
        None => Some(None),
        Some(v) => cx.key("alt", |cx| change_text(v, cx)).map(Some),
    };
    let mut picture = serde_json::Map::new();
    for key in ["src", "fallback"] {
        if let Some(v) = map.get(key) {
            picture.insert(key.into(), v.clone());
        }
    }
    let file = decode_image(&picture, cx, false).map(|(p, _)| ((p.data, p.info), p.fallback));
    let step = match (which, fit, alt) {
        (Some(which), Some(fit), Some(alt)) if file.is_some() => Some(crate::places::Step::Image {
            which,
            file: number,
            fit,
            alt: alt.map(|a| a.replace(['\n', '\t'], " ")),
        }),
        _ => None,
    };
    (step, file)
}

impl Decode for Changes {
    fn decode(v: &Value, cx: &mut Cx) -> Option<Self> {
        use crate::places::{Anchor, Step};
        let mut pieces = 0usize;
        let mut images = 0usize;
        let Value::Array(items) = v else {
            cx.expected("a list of changes", v);
            return None;
        };
        if items.len() > MAX_CHANGES {
            cx.error(
                format!("a request holds at most {MAX_CHANGES} changes"),
                None,
            );
            return None;
        }
        let mut out = Vec::with_capacity(items.len());
        for (i, item) in items.iter().enumerate() {
            cx.index(i, |cx| {
                let Value::Object(map) = item else {
                    cx.expected(
                        "a change: an object such as {\"fill\": true} or {\"replace\": {\"old\": \"new\"}}",
                        item,
                    );
                    return;
                };
                let mut change = FileChange::default();
                cx.note_events.push(crate::literature::Event::Change);
                for key in map.keys() {
                    if !CHANGE_KEYS.contains(&key.as_str()) {
                        cx.key(key, |cx| {
                            let hint = cx.suggest(key, CHANGE_KEYS);
                            cx.error(
                                format!(
                                    "a change does not have the property \"{}\"",
                                    shorten(key)
                                ),
                                hint.or_else(|| Some(CHANGE_FORMS.into())),
                            );
                        });
                    }
                }
                if let Some(value) = map.get("fill") {
                    cx.key("fill", |cx| match value {
                        Value::Bool(on) => change.fill = *on,
                        _ => cx.expected("true or false", value),
                    });
                }
                if let Some(value) = map.get("records") {
                    cx.key("records", |cx| match value {
                        Value::String(list) if !list.trim().is_empty() => {
                            change.records = Some(list.trim().to_owned());
                        }
                        _ => cx.expected("the name of a list in the data, such as \"people\"", value),
                    });
                    if !change.fill {
                        cx.error_hint(
                            "\"records\" says for which list the file is filled",
                            "write {\"fill\": true, \"records\": \"people\"}",
                        );
                    }
                }
                if let Some(value) = map.get("replace") {
                    cx.key("replace", |cx| {
                        let Value::Object(pairs) = value else {
                            cx.expected(
                                "an object of texts, old to new, such as {\"2026\": \"2027\"}",
                                value,
                            );
                            return;
                        };
                        if pairs.len() > MAX_REPLACE {
                            cx.error(
                                format!("one change exchanges at most {MAX_REPLACE} texts"),
                                Some("spread them over several changes".into()),
                            );
                            return;
                        }
                        for (old, new) in pairs {
                            cx.key(old, |cx| {
                                let Value::String(new) = new else {
                                    cx.expected("the new text", new);
                                    return;
                                };
                                let odd = |c: char| c.is_control() || hidden_sign(c);
                                if old.is_empty() {
                                    cx.error("the text to look for is empty", None);
                                } else if old.chars().count() > MAX_REPLACE_OLD {
                                    cx.error(
                                        format!(
                                            "a text to look for has at most {MAX_REPLACE_OLD} characters"
                                        ),
                                        None,
                                    );
                                } else if new.chars().count() > MAX_REPLACE_NEW {
                                    cx.error(
                                        format!(
                                            "a new text has at most {MAX_REPLACE_NEW} characters"
                                        ),
                                        None,
                                    );
                                } else if old.chars().any(odd) || new.chars().any(odd) {
                                    cx.error_hint(
                                        "the texts hold a line end, a tab or a sign that cannot be seen",
                                        "a text is exchanged within one line of one paragraph; leave such signs out",
                                    );
                                } else {
                                    change.replace.push((old.clone(), new.clone()));
                                }
                            });
                        }
                    });
                }

                // The changes that name a place.
                let read = |key: &str, cx: &mut Cx, f: &mut dyn FnMut(&Value, &mut Cx)| {
                    if let Some(value) = map.get(key) {
                        cx.key(key, |cx| f(value, cx));
                    }
                };
                let sound = cx.is_ok();
                let (mut bookmark, mut control) = (None, None);
                let (mut table, mut row, mut after_row) = (None, None, None);
                let (mut block, mut after) = (None, None);
                let (mut part, mut cell) = (None, None);
                let (mut text, mut checked, mut cells) = (None, None, None);
                let mut remove = false;
                read("bookmark", cx, &mut |v, cx| {
                    bookmark = change_name(v, "the name of a bookmark of the file", cx);
                });
                read("control", cx, &mut |v, cx| {
                    control = change_name(v, "the tag or the title of a content control of the file", cx);
                });
                read("table", cx, &mut |v, cx| table = change_number(v, 1, cx));
                read("row", cx, &mut |v, cx| row = change_number(v, 1, cx));
                read("after_row", cx, &mut |v, cx| after_row = change_number(v, 0, cx));
                read("block", cx, &mut |v, cx| block = change_number(v, 1, cx));
                read("after", cx, &mut |v, cx| after = change_number(v, 0, cx));
                read("cell", cx, &mut |v, cx| cell = change_number(v, 1, cx));
                read("in", cx, &mut |v, cx| match v.as_str() {
                    Some("document") => {}
                    Some(text) if crate::places::Part::parse(text).is_some() => {
                        part = crate::places::Part::parse(text);
                    }
                    _ => cx.expected(
                        "a part of the file: \"header 1\", \"footer 2\" or \"document\"",
                        v,
                    ),
                });
                read("text", cx, &mut |v, cx| text = change_text(v, cx));
                read("cells", cx, &mut |v, cx| cells = change_cells(v, cx));
                read("checked", cx, &mut |v, cx| match v {
                    Value::Bool(on) => checked = Some(*on),
                    _ => cx.expected("true or false", v),
                });
                read("remove", cx, &mut |v, cx| match v {
                    Value::Bool(true) => remove = true,
                    _ => cx.expected("true", v),
                });
                for key in ["accept", "reject"] {
                    read(key, cx, &mut |v, cx| {
                        if *v != Value::Bool(true) {
                            cx.expected("true", v);
                        }
                    });
                }
                let mut author = None;
                read("author", cx, &mut |v, cx| {
                    // Some changes do not say who made them.
                    author = if v.as_str() == Some("") {
                        Some(String::new())
                    } else {
                        change_name(v, "the name of somebody who changed the file", cx)
                    };
                });
                // Which of the forms it is, by the place it names, and
                // the keys that go with it.
                let has = |key: &str| map.contains_key(key);
                let form: Option<(&str, &[&str])> = if has("chart") {
                    Some((
                        "chart",
                        &[
                            "labels",
                            "categories",
                            "series",
                            "tree",
                            "totals",
                            "title",
                            "alt",
                            "in",
                        ],
                    ))
                } else if has("image") {
                    Some(("image", &["src", "alt", "fit", "fallback", "in"]))
                } else if has("accept") {
                    Some(("accept", &["author", "block", "in"]))
                } else if has("reject") {
                    Some(("reject", &["author", "block", "in"]))
                } else if has("bookmark") {
                    Some(("bookmark", &["text", "content"]))
                } else if has("control") {
                    Some(("control", &["text", "checked", "content"]))
                } else if has("table") {
                    Some((
                        "table",
                        &[
                            "row", "after_row", "cells", "remove", "add", "cell", "text",
                            "content", "in",
                        ],
                    ))
                } else if has("block") {
                    Some(("block", &["text", "remove", "content", "in"]))
                } else if has("content") {
                    Some(("content", &["after", "in"]))
                } else if has("add") || has("after") {
                    Some(("add", &["after", "in"]))
                } else {
                    None
                };
                let mut fits = true;
                for key in CHANGE_KEYS {
                    let place_key = !matches!(*key, "fill" | "records" | "replace");
                    let stray = match form {
                        Some((main, with)) => {
                            *key != main && !with.contains(key) && (place_key || has(main))
                        }
                        None => place_key,
                    };
                    if has(key) && stray {
                        fits = false;
                        cx.key(key, |cx| {
                            cx.error(
                                match form {
                                    Some((main, _)) => {
                                        format!("\"{key}\" does not go with \"{main}\" in one change")
                                    }
                                    None => format!(
                                        "\"{key}\" needs a place: the change names none"
                                    ),
                                },
                                Some(CHANGE_FORMS.into()),
                            );
                        });
                    }
                }
                let wrong = |cx: &mut Cx, message: &str, hint: &str| {
                    if cx.is_ok() {
                        cx.error_hint(message, hint);
                    }
                };
                if fits && has("content") {
                    // One change says one thing.
                    for key in ["text", "checked", "remove", "cells", "add", "after_row"] {
                        if has(key) {
                            cx.key(key, |cx| {
                                cx.error(
                                    format!("\"{key}\" does not go with \"content\" in one change"),
                                    Some("write two changes, or leave one of the two out".into()),
                                );
                            });
                        }
                    }
                    // The content is read in any case: all of its
                    // problems are named at once.
                    read("content", cx, &mut |v, cx| {
                        if v.is_null() {
                            cx.error("the new content is missing", None);
                            return;
                        }
                        let around = (cx.in_change, cx.in_margin, cx.in_cell);
                        cx.in_change = true;
                        cx.in_margin = part.is_some();
                        cx.in_cell = has("cell");
                        change.content = Content::decode(v, cx);
                        (cx.in_change, cx.in_margin, cx.in_cell) = around;
                    });
                    let anchor = match form {
                        Some(("bookmark", _)) => bookmark.take().map(Anchor::Bookmark),
                        Some(("control", _)) => control.take().map(Anchor::Control),
                        Some(("block", _)) => block.map(Anchor::Block),
                        Some(("table", _)) => match (table, row, cell) {
                            (Some(table), Some(row), Some(cell)) => {
                                Some(Anchor::Cell(table, row, cell))
                            }
                            _ => {
                                wrong(
                                    cx,
                                    "new content goes into one cell of the table, which the change does not name",
                                    "write {\"table\": 1, \"row\": 2, \"cell\": 3, \"content\": […]}",
                                );
                                None
                            }
                        },
                        // A wrong number was reported already.
                        _ if after.is_none() && has("after") => None,
                        _ => Some(Anchor::After(after)),
                    };
                    change.place = anchor.map(|anchor| Step::Insert {
                        anchor,
                        piece: pieces,
                    });
                    pieces += 1;
                } else if fits && sound && cx.is_ok() {
                    match form {
                        Some(("chart", _)) => change.place = decode_rechart(map, cx),
                        Some(("image", _)) => {
                            let (step, file) = decode_exchange(map, images, cx);
                            if file.is_some() {
                                images += 1;
                            }
                            change.place = step;
                            change.image = file;
                        }
                        Some((way @ ("accept" | "reject"), _)) => {
                            change.place = Some(Step::Settle(crate::revision::Settle {
                                accept: way == "accept",
                                author,
                                block,
                            }));
                        }
                        Some(("bookmark", _)) => match (bookmark, text) {
                            (Some(name), Some(text)) => {
                                change.place = Some(Step::Bookmark { name, text });
                            }
                            _ => wrong(
                                cx,
                                "the change names a bookmark and no text for it",
                                "write {\"bookmark\": \"name\", \"text\": \"…\"}",
                            ),
                        },
                        Some(("control", _)) => match (control, text, checked) {
                            (Some(name), Some(text), None) => {
                                change.place = Some(Step::Control {
                                    name,
                                    text: Some(text),
                                    checked: None,
                                });
                            }
                            (Some(name), None, Some(on)) => {
                                change.place = Some(Step::Control {
                                    name,
                                    text: None,
                                    checked: Some(on),
                                });
                            }
                            _ => wrong(
                                cx,
                                "the change names a content control and needs either a text or a tick for it",
                                "write {\"control\": \"tag\", \"text\": \"…\"} or {\"control\": \"tag\", \"checked\": true}",
                            ),
                        },
                        Some(("table", _)) => {
                            let rows = map.get("add").map(|v| {
                                let mut rows = Vec::new();
                                cx.key("add", |cx| match v {
                                    Value::Array(items) if items.len() <= MAX_REPLACE => {
                                        for (i, item) in items.iter().enumerate() {
                                            cx.index(i, |cx| {
                                                if let Some(cells) = change_cells(item, cx) {
                                                    rows.push(cells);
                                                }
                                            });
                                        }
                                    }
                                    Value::Array(_) => cx.error(
                                        format!("one change adds at most {MAX_REPLACE} rows"),
                                        Some("spread them over several changes".into()),
                                    ),
                                    _ => cx.expected(
                                        "a list of rows, each a list of texts, such as [[\"Desk\", \"320\"]]",
                                        v,
                                    ),
                                });
                                rows
                            });
                            // One cell, in place of a list with the others
                            // left alone.
                            let one = match (cell, text) {
                                (Some(cell), Some(text))
                                    if cells.is_none() && cell <= MAX_CHANGE_CELLS =>
                                {
                                    let mut all = vec![None; cell];
                                    all[cell - 1] = Some(text);
                                    Some(all)
                                }
                                _ => None,
                            };
                            let whole = !has("cell") && !has("text") || one.is_some();
                            let cells = one.or(cells);
                            match (table, row, cells, remove, rows) {
                                _ if !whole => wrong(
                                    cx,
                                    "\"cell\" goes with a text or with content for this cell",
                                    "write {\"table\": 1, \"row\": 2, \"cell\": 3, \"text\": \"…\"}, or \"content\" in place of \"text\"",
                                ),
                                (Some(table), Some(row), Some(cells), false, None)
                                    if after_row.is_none() =>
                                {
                                    change.place = Some(Step::Cells { table, row, cells });
                                }
                                (Some(table), Some(row), None, true, None) if after_row.is_none() => {
                                    change.place = Some(Step::RemoveRow { table, row });
                                }
                                (Some(table), None, None, false, Some(rows)) => {
                                    if cx.is_ok() {
                                        change.place = Some(Step::AddRows {
                                            table,
                                            after: after_row,
                                            rows,
                                        });
                                    }
                                }
                                _ => wrong(
                                    cx,
                                    "the change names a table and does not say one thing to do with it",
                                    "write {\"table\": 1, \"row\": 2, \"cells\": [\"…\"]}, {\"table\": 1, \"row\": 2, \"remove\": true} or {\"table\": 1, \"after_row\": 2, \"add\": [[\"…\"]]}",
                                ),
                            }
                        }
                        Some(("block", _)) => match (block, text, remove) {
                            (Some(block), Some(text), false) => {
                                change.place = Some(Step::BlockText { block, text });
                            }
                            (Some(block), None, true) => {
                                change.place = Some(Step::RemoveBlock { block });
                            }
                            _ => wrong(
                                cx,
                                "the change names a block and needs either a text for it or \"remove\"",
                                "write {\"block\": 3, \"text\": \"…\"} or {\"block\": 3, \"remove\": true}",
                            ),
                        },
                        Some(_) => {
                            let mut paragraphs = Vec::new();
                            match map.get("add") {
                                Some(Value::Array(items)) if items.len() <= MAX_REPLACE => {
                                    cx.key("add", |cx| {
                                        for (i, item) in items.iter().enumerate() {
                                            cx.index(i, |cx| match item {
                                                Value::Object(p) => {
                                                    let mut like = None;
                                                    let mut text = None;
                                                    for (key, value) in p {
                                                        cx.key(key, |cx| match key.as_str() {
                                                            "text" => text = change_text(value, cx),
                                                            "like" => {
                                                                like = change_number(value, 1, cx);
                                                            }
                                                            _ => cx.error(
                                                                format!(
                                                                    "a new paragraph does not have the property \"{}\"",
                                                                    shorten(key)
                                                                ),
                                                                Some("it has \"text\" and \"like\", the number of the block it is to look like".into()),
                                                            ),
                                                        });
                                                    }
                                                    match text {
                                                        Some(text) => paragraphs.push((text, like)),
                                                        None if cx.is_ok() => cx.error(
                                                            "the new paragraph has no text",
                                                            Some("write {\"text\": \"…\", \"like\": 3}".into()),
                                                        ),
                                                        None => {}
                                                    }
                                                }
                                                other => {
                                                    if let Some(text) = change_text(other, cx) {
                                                        paragraphs.push((text, None));
                                                    }
                                                }
                                            });
                                        }
                                    });
                                }
                                Some(Value::Array(_)) => cx.key("add", |cx| {
                                    cx.error(
                                        format!("one change adds at most {MAX_REPLACE} paragraphs"),
                                        Some("spread them over several changes".into()),
                                    );
                                }),
                                Some(other) => cx.key("add", |cx| {
                                    cx.expected(
                                        "a list of new paragraphs: texts, or {\"text\": \"…\", \"like\": 3}",
                                        other,
                                    );
                                }),
                                None => wrong(
                                    cx,
                                    "\"after\" says where to add, and nothing is added",
                                    "write {\"after\": 3, \"add\": [\"A new paragraph\"]}, or \"content\" with elements as in a new document",
                                ),
                            }
                            // The list may be empty: it can come from data.
                            if cx.is_ok() {
                                change.place = Some(Step::AddBlocks { after, paragraphs });
                            }
                        }
                        None => {}
                    }
                }
                if let Some(part) = part {
                    change.place = change.place.map(|step| Step::In(part, Box::new(step)));
                }
                if !change.fill && change.replace.is_empty() && change.place.is_none() && cx.is_ok()
                {
                    cx.error_hint("the change changes nothing", CHANGE_FORMS);
                }
                out.push(change);
            });
        }
        Some(Self(out))
    }

    fn schema(defs: &mut Defs) -> Value {
        let content = crate::decode::described(
            Content::schema(defs),
            "New content, written as in a new document: headings, lists, tables, pictures, charts, formulas and so on. With `after` it goes behind that block (0: the start; without it the end), with `block` in place of that block, with `bookmark` in place of the paragraphs the bookmark is around, with `control` into a rich text content control, with `table`, `row` and `cell` into that cell, and with `in` into a header or a footer. `styles` of the request adds styles for it.",
        );
        let text = json!({ "type": "string", "maxLength": MAX_REPLACE_NEW });
        let number = json!({ "type": "integer", "minimum": 1, "maximum": MAX_PLACE });
        let behind = json!({ "type": "integer", "minimum": 0, "maximum": MAX_PLACE });
        let numbers = json!({
            "type": "array", "minItems": 1, "maxItems": MAX_CHART_LABELS,
            "items": { "type": ["number", "null"] }
        });
        let labels = json!({
            "description": "With `chart`: what the numbers belong to, one label for each. `categories` is another word for it.",
            "type": "array", "minItems": 1, "maxItems": MAX_CHART_LABELS,
            "items": { "type": ["string", "number"], "maxLength": 255 }
        });
        let chart = json!({
            "description": "A chart of the file that is to show other numbers or texts: its number in the text, or its title, alternative text or name. Its form and colours stay. With `labels` and `series`, `title` or `alt`.",
            "anyOf": [
                { "type": "integer", "minimum": 1, "maximum": MAX_PLACE },
                { "type": "string", "minLength": 1, "maxLength": 255 }
            ]
        });
        let reach = json!({
            "description": "How far error bars reach from each value: a list for both sides, or `plus` and `minus`; null takes them out.",
            "anyOf": [
                numbers,
                {
                    "type": "object",
                    "properties": { "plus": numbers, "minus": numbers },
                    "additionalProperties": false
                },
                { "type": "null" }
            ]
        });
        let series = json!({
            "description": "With `chart`: all its series anew, in their order. Each keeps the look of the one in its place, and its name where none is given; more than there were look like the last one in another colour.",
            "type": "array", "minItems": 1, "maxItems": MAX_CHART_SERIES,
            "items": { "anyOf": [
                numbers,
                {
                    "type": "object",
                    "properties": {
                        "name": { "type": "string", "maxLength": 255 },
                        "values": numbers,
                        "points": {
                            "description": "For dots: [x, y] each, for circles [x, y, size].",
                            "type": "array", "minItems": 1, "maxItems": MAX_CHART_LABELS,
                            "items": {
                                "type": "array", "minItems": 2, "maxItems": 3,
                                "items": { "type": ["number", "null"] }
                            }
                        },
                        "x": numbers,
                        "sizes": numbers,
                        "errors": reach,
                        "x_errors": reach,
                        "label_texts": {
                            "description": "Where the labels show texts from cells: those texts, one for each value.",
                            "type": "array", "minItems": 1, "maxItems": MAX_CHART_LABELS,
                            "items": { "type": ["string", "null"], "maxLength": 255 }
                        },
                        "samples": {
                            "description": "For a box plot in place of `values`: a list of numbers for each label.",
                            "type": "array", "minItems": 1, "maxItems": MAX_CHART_LABELS,
                            "items": numbers
                        }
                    },
                    "additionalProperties": false
                }
            ] }
        });
        let mut tree = Vec::<crate::tree::TreeNode>::schema(defs);
        if let Some(tree) = tree.as_object_mut() {
            tree.insert(
                "description".into(),
                json!("With `chart`, for a sunburst or a treemap: its parts anew, each with a `name` and a `value`, or with `children`. Parts that stay keep their colour."),
            );
        }
        let totals = json!({
            "description": "With `chart`, for a waterfall: the labels that are sums. Without it those that were stay.",
            "type": "array", "maxItems": MAX_CHART_LABELS,
            "items": { "type": "string", "maxLength": 255 }
        });
        let title = json!({
            "description": "With `chart`: the title in the chart; empty takes it out.",
            "type": "string", "maxLength": 255
        });
        let cells = json!({
            "type": "array",
            "maxItems": MAX_CHANGE_CELLS,
            "items": { "type": ["string", "null"] }
        });
        json!({
            "type": "array",
            "maxItems": MAX_CHANGES,
            "items": {
                "type": "object",
                "description": "One thing to do with the file. Numbers of blocks, tables and rows count from 1 in the file as it was handed over; `hieratic inspect` lists them.",
                "properties": {
                    "fill": {
                        "type": "boolean",
                        "description": "Fills the placeholders that stand in the text of the file with the data of the request: {{ name }}, {{ total | currency:EUR }}; {{#each items as it}} … {{/each}} repeats text, table rows or whole paragraphs, {{#if test}} … {{/if}} keeps or leaves them out."
                    },
                    "records": {
                        "type": "string",
                        "description": "With `fill`: the list of the data the whole text is written for, once for each entry, such as \"people\": letters, each with pages of its own, or a sheet of labels where the fields NEXT go on to the next entry. Placeholders and mail merge fields name the values of the entry."
                    },
                    "replace": {
                        "type": "object",
                        "description": "Texts to exchange, old to new, wherever they stand in the text of the file. The format stays.",
                        "additionalProperties": { "type": "string" },
                        "maxProperties": MAX_REPLACE
                    },
                    "bookmark": {
                        "type": "string",
                        "description": "The name of a bookmark; with `text`, the new text between its two ends."
                    },
                    "control": {
                        "type": "string",
                        "description": "The tag, or else the title, of content controls; with `text` their new text (for a list, one of its choices), with `checked` the tick of a checkbox. Old form fields are named by their name."
                    },
                    "table": {
                        "description": "The number of a table; with `row` and `cells`, `row` and `remove`, or `add`.",
                        "type": "integer", "minimum": 1, "maximum": MAX_PLACE
                    },
                    "row": number,
                    "after_row": {
                        "description": "The row new rows go behind; 0 for the start, without it at the end.",
                        "type": "integer", "minimum": 0, "maximum": MAX_PLACE
                    },
                    "cells": cells,
                    "image": {
                        "description": "A picture of the file that is to show another file: its number in the text (or in the header or footer named by `in`), or its alternative text or name. Place, frame and effects stay. With `src`.",
                        "anyOf": [
                            { "type": "integer", "minimum": 1, "maximum": MAX_PLACE },
                            { "type": "string", "minLength": 1, "maxLength": 255 }
                        ]
                    },
                    "src": {
                        "description": "With `image`: the name of a file handed over by the caller, or a `data:` address.",
                        "type": "string"
                    },
                    "chart": chart,
                    "labels": labels,
                    "categories": labels,
                    "series": series,
                    "tree": tree,
                    "totals": totals,
                    "title": title,
                    "alt": {
                        "description": "With `image` or `chart`: the new alternative text. Without it the old one stays.",
                        "type": "string"
                    },
                    "fit": {
                        "description": "With `image`: \"contain\" (the default) shows all of it inside the old frame, \"cover\" fills the frame and cuts off the rest, \"stretch\" distorts.",
                        "enum": ["contain", "cover", "stretch"]
                    },
                    "fallback": {
                        "description": "With `image`, for an SVG: a PNG or JPEG for programs that cannot show SVG.",
                        "type": "string"
                    },
                    "cell": {
                        "description": "The number of a cell of the row; with `text`, or with `content` for anything a document can hold, in place of what stands in the cell.",
                        "type": "integer", "minimum": 1, "maximum": MAX_PLACE
                    },
                    "in": {
                        "description": "The header or footer the block, the table or `after` is in, such as \"header 1\"; its blocks are numbered on their own. `hieratic inspect` lists them with the pages they stand on. Without it the place is in the text of the document.",
                        "type": "string", "pattern": "^(document|(header|footer)( [1-9][0-9]*)?)$"
                    },
                    "block": {
                        "description": "The number of a paragraph or a table of the text; with `text` (a paragraph) or `remove`.",
                        "type": "integer", "minimum": 1, "maximum": MAX_PLACE
                    },
                    "after": behind,
                    "add": {
                        "description": "With `table`: new rows, each a list of texts. Otherwise new paragraphs: texts, or {\"text\": …, \"like\": n} for a paragraph that looks like block n.",
                        "type": "array",
                        "maxItems": MAX_REPLACE,
                        "items": {
                            "anyOf": [
                                { "type": "string", "maxLength": MAX_REPLACE_NEW },
                                {
                                    "type": "object",
                                    "properties": { "text": text, "like": number },
                                    "required": ["text"],
                                    "additionalProperties": false
                                },
                                cells
                            ]
                        }
                    },
                    "text": text,
                    "checked": { "type": "boolean" },
                    "remove": { "const": true },
                    "content": content
                },
                "additionalProperties": false
            }
        })
    }
}

/// The keys of a document that are not properties of text or paragraphs.
const DOCUMENT_KEYS: &[&str] = &[
    "hieratic",
    "info",
    "page",
    "theme",
    "fonts",
    "styles",
    "footnotes",
    "endnotes",
    "protect",
    "smart_quotes",
    "track_changes",
    "template",
    "edit",
    "changes",
    "content",
    "lang",
];

/// The sections of the template that are named anywhere in a document.
fn named_sections(document: &Value) -> std::collections::BTreeSet<u32> {
    let mut found = std::collections::BTreeSet::new();
    let mut stack = vec![document];
    while let Some(v) = stack.pop() {
        match v {
            Value::Array(list) => stack.extend(list),
            Value::Object(map) => {
                for (key, v) in map {
                    if key.replace('-', "_") == "template_section"
                        && let Some(n) = v.as_f64()
                        && (1.0..=1e6).contains(&n)
                    {
                        found.insert(n as u32);
                    } else {
                        stack.push(v);
                    }
                }
            }
            _ => {}
        }
    }
    found
}

/// The pattern that counts for all headings, where single headings say how
/// they are numbered and the style of headings does not: the longest.
fn heading_pattern(document: &Map<String, Value>) -> Option<String> {
    let style = document.get("styles").and_then(|s| s.get("heading"));
    if document.contains_key("template")
        || document.contains_key("edit")
        || style.is_some_and(|s| s.get("numbering").is_some())
    {
        return None;
    }
    let mut found: Option<&str> = None;
    let mut stack: Vec<&Value> = document.get("content").into_iter().collect();
    while let Some(v) = stack.pop() {
        match v {
            Value::Array(list) => stack.extend(list),
            Value::Object(map) => {
                if map.get("type").and_then(Value::as_str) == Some("heading")
                    && let Some(Value::String(pattern)) = map.get("numbering")
                    && pattern != "none"
                    && found.is_none_or(|f| pattern.len() >= f.len())
                {
                    found = Some(pattern);
                }
                stack.extend(map.values());
            }
            _ => {}
        }
    }
    found.map(str::to_owned)
}

/// The most styles a document may define.
pub const MAX_STYLES: usize = 500;

impl Document {
    /// Reads a document from parsed JSON, collecting every problem in `cx`.
    pub fn from_value(v: &Value, cx: &mut Cx) -> Option<Self> {
        let Value::Object(map) = v else {
            cx.expected("a document: an object with \"hieratic\" and \"content\"", v);
            return None;
        };
        // A template comes first: its styles can be named in the content.
        if let Some(Value::String(name)) = map.get("template") {
            cx.key("template", |cx| {
                let opened = match cx.pictures.files.get(name) {
                    None => Err((
                        format!("no file named \"{}\" was handed over", shorten(name)),
                        Some(
                            "hand the template over under this name: --file on the command line, Files in the library"
                                .to_owned(),
                        ),
                    )),
                    Some(data) => {
                        let wanted = named_sections(v);
                        crate::template::Template::open(data, &wanted, cx.deadline())
                            .map_err(|e| (e, None))
                    }
                };
                match opened {
                    Ok(template) => {
                        for (name, (_, kind)) in &template.style_names {
                            cx.style_names.insert(name.clone(), kind.word());
                        }
                        cx.template = Some(std::sync::Arc::new(template));
                    }
                    Err((message, hint)) => {
                        cx.template_failed = true;
                        cx.error(message, hint);
                    }
                }
            });
        }
        // So does a file that new content is written into.
        let ground = Self::open_ground(map, cx);
        let settled = crate::adapt::in_points(map, cx);
        let map = settled.as_ref().unwrap_or(map);
        cx.quoting = crate::quoting::Quoting::of(map);
        crate::adapt::prepare(map, cx);
        if let Some(Value::Object(page)) = map.get("page") {
            crate::room::page(page, cx, false);
        }
        // Style names are needed while the content is read.
        if let Some(Value::Object(styles)) = map.get("styles") {
            for (name, style) in styles.iter().take(MAX_STYLES) {
                let kind = style
                    .get("kind")
                    .and_then(Value::as_str)
                    .and_then(StyleKind::from_word)
                    .unwrap_or_default();
                cx.style_names.insert(name.clone(), kind.word());
            }
        }
        let pattern = heading_pattern(map);
        cx.headings_count = pattern.is_some();
        if !map.contains_key("edit") {
            cx.headings_before = crate::tally::levels_before(map);
        }
        let mut doc: Self = decode_map(map, cx, &[]);
        doc.page.line_numbers = doc.page.line_numbers.or(doc.line_numbers.take());
        if pattern.is_some() {
            doc.styles.entry("heading".into()).or_default().numbering = pattern;
        }
        if map.contains_key("edit") {
            doc.edit_file(map, ground, cx);
            return Some(doc);
        }
        if map.contains_key("changes") {
            cx.key("changes", |cx| {
                cx.error_hint(
                    "\"changes\" goes with \"edit\", which names the file to change",
                    "add \"edit\", or remove \"changes\"",
                );
            });
        }
        if map.get("content").is_none_or(Value::is_null) {
            cx.error_hint(
                "Document needs the property \"content\"",
                "give the content as \"content\": […], or name a file to change with \"edit\"",
            );
        }
        if let Some(template) = cx.template.clone() {
            doc.with_template(&template, map, cx);
        } else {
            cx.key("page", |cx| doc.check_template_section(&doc.page, cx));
        }
        if map.contains_key("hieratic") && doc.hieratic != FORMAT_VERSION {
            cx.key("hieratic", |cx| {
                cx.error(
                    format!("this build reads version {FORMAT_VERSION} of the format"),
                    Some(format!("write \"hieratic\": {FORMAT_VERSION}")),
                );
            });
        }
        if doc.track_changes.as_ref().is_some_and(|t| t.by.is_some()) {
            cx.key("track_changes", |cx| {
                cx.error_hint(
                    "who makes the changes is said with \"edit\" only",
                    "write true; Word signs what is changed from then on",
                );
            });
        }
        cx.key("info", |cx| check_info(&doc.info, cx));
        cx.key("page", |cx| doc.page.check(cx));
        cx.key("theme", |cx| doc.theme.check(cx));
        cx.key("footnotes", |cx| doc.footnotes.check(false, cx));
        cx.key("endnotes", |cx| doc.endnotes.check(true, cx));
        check_par_props(&doc.par, cx);
        cx.key("styles", |cx| doc.check_styles(cx));
        cx.key("content", |cx| doc.settle_turns(cx));
        cx.key("content", |cx| doc.check_sections(cx));
        cx.check_refs();
        doc.draw_diagrams(cx);
        // A template can name a font the document does not.
        if doc.template.is_none() {
            // Some are used without being named: the usual ones of the text
            // and of code, and that of formulas.
            let table = crate::docx::font_table(&doc);
            let usual: Vec<String> = table
                .elements()
                .filter_map(|e| e.attr("w:name"))
                .map(str::to_owned)
                .chain(["Cambria Math".to_owned()])
                .collect();
            for (path, families) in std::mem::take(&mut cx.brought_fonts) {
                let used = |family: &String| {
                    cx.named_fonts.contains(&family.to_lowercase())
                        || usual.iter().any(|u| crate::font::same(u, family))
                };
                let (kept, idle): (Vec<&String>, Vec<&String>) =
                    families.iter().partition(|f| used(f));
                // Of a collection only what is used goes into the document.
                if !kept.is_empty() {
                    doc.fonts.0.retain(|f| {
                        let name = f.long.as_ref().unwrap_or(&f.family);
                        !idle.iter().any(|i| crate::font::same(i, name))
                    });
                    continue;
                }
                let Some(family) = families.first() else {
                    continue;
                };
                cx.error_at(
                    path,
                    format!("no text uses the font \"{}\"", shorten(family)),
                    Some(format!(
                        "name it, for example \"theme\": {{\"body_font\": {}}}, or leave it out",
                        json!(family)
                    )),
                );
            }
        }
        if doc.fonts.0.len() > crate::font::MAX_FONTS {
            cx.key("fonts", |cx| {
                cx.error_hint(
                    format!(
                        "a document brings along at most {} fonts",
                        crate::font::MAX_FONTS
                    ),
                    "hand over single fonts in place of a collection",
                );
            });
        }
        // A field names a property that the document has.
        for (path, name) in std::mem::take(&mut cx.property_fields) {
            let lower = name.to_lowercase();
            if doc.info.custom.keys().any(|k| k.to_lowercase() == lower) {
                continue;
            }
            let names: Vec<&str> = doc.info.custom.keys().map(String::as_str).collect();
            let hint = suggest(&name, &names)
                .unwrap_or_else(|| "add it to \"custom\" in \"info\"".to_owned());
            cx.error_at(
                path,
                format!("the document has no property \"{}\"", shorten(&name)),
                Some(hint),
            );
        }
        // A title shows that of the document.
        if doc
            .info
            .title
            .as_deref()
            .is_none_or(|t| t.trim().is_empty())
            && let Some(path) = cx.titles.first().cloned()
        {
            cx.error_at(
                path,
                "the document has no title to show here",
                Some("write \"info\": {\"title\": \"…\"} at the document, or \"text\" here".into()),
            );
        }
        if !cx.indexed
            && let Some(path) = cx.index_places.first().cloned()
        {
            cx.error_at(
                path,
                "nothing is marked for the index",
                Some("mark terms in the text with {\"type\": \"index_entry\", \"text\": \"…\"}, or remove the index".into()),
            );
        }
        // Marks at the end stand in a paragraph of their own.
        let mut rest = Inline::default();
        take_marks(&mut rest, cx);
        if !rest.0.is_empty() {
            doc.content.0.push(par_of(rest));
        }
        doc.mark_styles(cx);
        doc.read_literature(cx);
        doc.theme.inks.blended = doc
            .styles
            .values()
            .any(|s| s.props.color.is_some_and(|c| c.blend.is_some()));
        doc.derived.number_refs = std::mem::take(&mut cx.number_refs);
        doc.derived.store = crate::control::settle(cx, None).map(std::sync::Arc::new);
        // A list of figures names a kind that the document has.
        let lists = std::mem::take(&mut cx.figure_lists);
        let lang = doc.props.lang.as_ref().map(|l| l.0.as_str());
        let sequences: std::collections::BTreeSet<String> = cx
            .figure_kinds
            .iter()
            .map(|k| sequence_name(k, lang))
            .collect();
        for (path, kind) in lists {
            if sequences.contains(&sequence_name(&kind, lang)) {
                continue;
            }
            let kinds: Vec<&str> = cx.figure_kinds.iter().take(8).map(String::as_str).collect();
            let hint = if kinds.is_empty() {
                "the document has no numbered figures; remove the list, or add figures".to_owned()
            } else {
                format!(
                    "the figures of this document are of the kinds: {}",
                    kinds.join(", ")
                )
            };
            cx.error_at(
                path,
                format!("no numbered figure is of the kind \"{}\"", shorten(&kind)),
                Some(hint),
            );
        }
        Some(doc)
    }

    /// Draws the diagrams in the colours of the theme.
    fn draw_diagrams(&self, cx: &mut Cx) {
        let of = |p: &PageSetup| (p.text_width(), p.text_height());
        let sections = self
            .sections()
            .into_iter()
            .map(|s| of(&self.section_page(s)));
        // New content for a file stands in its pages and cells.
        let pieces = self.derived.pieces.iter().map(|(_, r)| {
            let (w, h) = of(&r.page);
            (r.cell.unwrap_or(w), h)
        });
        let own = self.derived.pieces.is_empty().then(|| of(&self.page));
        let (w, h) = sections
            .chain(pieces)
            .chain(own)
            .fold((720, 720), |a, b| (a.0.max(b.0), a.1.max(b.1)));
        let room = (
            f64::from(w) / 20.0,
            crate::diagram::height_on(f64::from(h) / 20.0),
        );
        let size = self.props.size.map_or(11.0, |s| s.0.0);
        crate::diagram::settle(&self.theme, room, size, cx);
    }

    /// Reads the works and writes the citations and the list.
    fn read_literature(&mut self, cx: &mut Cx) {
        let Some(path) = cx.bibliography.clone() else {
            if let Some((path, _)) = cx.cited.first().cloned() {
                cx.error_at(
                    path,
                    "there is a citation, but no \"bibliography\" that names the sources",
                    Some("add {\"type\": \"bibliography\", \"sources\": […]} where the list is to stand".into()),
                );
            }
            return;
        };
        fn find(blocks: &mut [Block]) -> Option<&mut crate::literature::BibliographyBlock> {
            blocks.iter_mut().find_map(|b| match b {
                Block::Bibliography(b) => Some(&mut **b),
                Block::Section(s) => find(&mut s.content.0),
                Block::Control(c) if c.items.is_none() => find(&mut c.content.0),
                _ => None,
            })
        }
        // Without all of the document the citations would come out wrong.
        if !cx.is_ok() {
            return;
        }
        let lang = self.props.lang.as_ref().map(|l| l.0.clone());
        let starts = [&self.footnotes, &self.endnotes].map(|n| n.start.unwrap_or(1));
        if let Some(block) = find(&mut self.content.0) {
            self.derived.literature =
                crate::literature::Bibliography::settle(block, &path, lang.as_deref(), starts, cx)
                    .map(std::sync::Arc::new);
        }
    }

    /// The file that was changed, if the document is one made with "edit".
    pub fn edited(&self) -> Option<&[u8]> {
        self.edit.as_ref()?.done.as_deref()
    }

    /// Reads the file that new content is to be written into, if there is
    /// any: its styles can be named in the content. `Err` says why it
    /// cannot be read.
    fn open_ground(
        map: &serde_json::Map<String, Value>,
        cx: &mut Cx,
    ) -> Option<Result<crate::template::Ground, String>> {
        let Some(Value::String(name)) = map.get("edit") else {
            return None;
        };
        let wanted = map
            .get("changes")
            .and_then(Value::as_array)
            .is_some_and(|all| all.iter().any(|c| c.get("content").is_some()));
        let file = cx.pictures.files.get(name).filter(|_| wanted)?;
        Some(match crate::template::Template::of_file(file) {
            Ok((template, ground)) => {
                for (name, (_, kind)) in &template.style_names {
                    cx.style_names.insert(name.clone(), kind.word());
                }
                cx.template = Some(std::sync::Arc::new(template));
                Ok(ground)
            }
            Err(message) => {
                cx.template_failed = true;
                Err(message.replace("the template", "the file"))
            }
        })
    }

    /// Writes the new content of the changes as a document of its own,
    /// from which it is taken over into the file.
    fn new_content(
        &mut self,
        map: &serde_json::Map<String, Value>,
        ground: &crate::template::Ground,
        cx: &mut Cx,
    ) -> Option<Vec<u8>> {
        let template = cx.template.clone()?;
        let mut new = Self {
            hieratic: FORMAT_VERSION,
            styles: self.styles.clone(),
            info: ground.info.clone(),
            ..Self::default()
        };
        // Changes the new content brings are signed like the others.
        if let Some(track) = self.track_changes.as_ref().filter(|t| t.on) {
            let by = track.by.as_ref().and_then(|by| by.author.clone());
            new.info.author.0 = vec![by.unwrap_or_else(|| "Author".to_owned())];
        }
        new.props.lang = self
            .props
            .lang
            .clone()
            .or_else(|| template.language().map(Lang));
        new.template = Some(TemplateRef {
            name: String::new(),
            parts: Some(template.clone()),
        });
        new.with_template(&template, &serde_json::Map::new(), cx);
        cx.key("styles", |cx| new.check_styles(cx));
        // What has no label in the new content can be a bookmark of the file.
        let mut marks = BTreeMap::new();
        cx.refs.retain(|(_, label)| {
            let found = ground
                .marks
                .get(label)
                .filter(|_| !cx.labels.contains_key(label));
            if let Some(text) = found {
                marks.insert(label.clone(), text.clone());
            }
            found.is_none()
        });
        cx.check_refs();
        for (path, name) in std::mem::take(&mut cx.property_fields) {
            let lower = name.to_lowercase();
            let names: Vec<&str> = new.info.custom.keys().map(String::as_str).collect();
            if !names.iter().any(|k| k.to_lowercase() == lower) {
                let hint = suggest(&name, &names).unwrap_or_else(|| {
                    "Word lists them under the properties of the file, as \"custom\"".to_owned()
                });
                cx.error_at(
                    path,
                    format!("the file has no property \"{}\"", shorten(&name)),
                    Some(hint),
                );
            }
        }
        self.in_order_of_the_file(ground, cx);
        for change in self.changes.iter_mut().flat_map(|c| &mut c.0) {
            let Some(step) = change.place.as_ref().filter(|s| s.inserts()) else {
                continue;
            };
            let content = change.content.take().unwrap_or_default();
            new.content.0.extend(content.0);
            let end = new.content.0.len();
            new.derived.pieces.push((end, ground.room(step)));
        }
        // Marks at the end stand in a paragraph of their own.
        let mut rest = Inline::default();
        take_marks(&mut rest, cx);
        if !rest.0.is_empty() {
            new.content.0.push(par_of(rest));
        }
        new.mark_styles(cx);
        new.read_literature(cx);
        new.derived.number_refs = std::mem::take(&mut cx.number_refs);
        new.derived.store =
            crate::control::settle(cx, ground.data.as_ref()).map(std::sync::Arc::new);
        new.derived.marks = std::mem::take(&mut marks);
        new.draw_diagrams(cx);
        if !map.contains_key("edit") || !cx.is_ok() {
            return None;
        }
        match crate::docx::write(&new, cx.deadline(), cx.max_output) {
            Ok(bytes) => Some(bytes),
            Err(message) => {
                cx.error(message, None);
                None
            }
        }
    }

    /// Puts the citations of new content in the order they get in the file,
    /// between the notes it has, and lets their numbers go on.
    fn in_order_of_the_file(&self, ground: &crate::template::Ground, cx: &mut Cx) {
        use crate::literature::Event;
        cx.works_before = ground.works();
        let events = std::mem::take(&mut cx.note_events);
        let chunks = events.split(|e| *e == Event::Change).skip(1);
        let changes = self.changes.iter().flat_map(|c| &c.0);
        let mut placed: Vec<_> = changes
            .zip(chunks)
            .filter_map(|(change, events)| Some((ground.place(change.place.as_ref()?), events)))
            .collect();
        // Behind the same block the later change stands behind.
        placed.sort_by_key(|(at, _)| *at);
        for (at, events) in placed {
            cx.note_events.push(Event::Notes(ground.notes_before(at)));
            cx.note_events.extend(events);
        }
    }

    /// Changes the file named by "edit".
    fn edit_file(
        &mut self,
        map: &serde_json::Map<String, Value>,
        ground: Option<Result<crate::template::Ground, String>>,
        cx: &mut Cx,
    ) {
        // The file stays as it is: nothing else can be said about it.
        for key in map.keys() {
            // New content can bring styles along.
            if key == "styles" && ground.is_some() {
                continue;
            }
            if !matches!(
                key.as_str(),
                "hieratic" | "edit" | "changes" | "lang" | "track_changes"
            ) {
                cx.key(key, |cx| {
                    cx.error_hint(
                        "with \"edit\" the file stays as it is, but for what \"changes\" says",
                        "remove this (\"lang\" may stay: it says how numbers and dates are written), or write a document of your own with \"content\"",
                    );
                });
            }
        }
        if map.contains_key("hieratic") && self.hieratic != FORMAT_VERSION {
            cx.key("hieratic", |cx| {
                cx.error(
                    format!("this build reads version {FORMAT_VERSION} of the format"),
                    Some(format!("write \"hieratic\": {FORMAT_VERSION}")),
                );
            });
        }
        // "null" stands for "not given", and then there is no file or no
        // change: that must not end in an empty document.
        for (key, example) in [
            ("edit", "name the file to change: \"edit\": \"letter.docx\""),
            ("changes", "say what to do: \"changes\": [{\"fill\": true}]"),
        ] {
            if map.get(key).is_some_and(Value::is_null) {
                cx.key(key, |cx| {
                    cx.error_hint(format!("\"{key}\" holds nothing"), example);
                });
            }
        }
        let package = match &ground {
            Some(Ok(ground)) => self.new_content(map, ground, cx),
            _ => None,
        };
        let Some(edit) = &mut self.edit else {
            return;
        };
        let changes = match &self.changes {
            Some(changes) if !changes.0.is_empty() => &changes.0,
            Some(_) => {
                cx.key("changes", |cx| {
                    cx.error_hint(
                        "there are no changes",
                        "say what to do: {\"fill\": true} or {\"replace\": {\"old\": \"new\"}}",
                    );
                });
                return;
            }
            None => {
                if !map.contains_key("changes") {
                    cx.error_hint(
                        "\"edit\" needs \"changes\": what to do with the file",
                        "add \"changes\": [{\"fill\": true}] to fill its placeholders with \"data\"",
                    );
                }
                return;
            }
        };
        if !cx.is_ok() {
            return;
        }
        let Some(file) = cx.pictures.files.get(&edit.name).cloned() else {
            cx.key("edit", |cx| {
                cx.error_hint(
                    format!("no file named \"{}\" was handed over", shorten(&edit.name)),
                    "hand the file over under this name: --file on the command line, Files in the library",
                );
            });
            return;
        };
        let empty = std::sync::Arc::new(Value::Object(serde_json::Map::new()));
        let data = cx.data.clone().unwrap_or(empty);
        let limits = cx.data_limits;
        let lang = self.props.lang.as_ref().map_or("en", |l| l.0.as_str());
        let mut job = crate::edit::Job::default();
        for (i, change) in changes.iter().enumerate() {
            let path = format!("/changes/{i}");
            // Placeholders are filled once, however often it is asked.
            if change.fill && job.fill.is_none() {
                job.fill = Some((
                    crate::edit::Fill {
                        data: &data,
                        lang,
                        limits: &limits,
                        records: change.records.as_deref(),
                    },
                    format!("{path}/fill"),
                ));
            }
            if !change.replace.is_empty() {
                job.steps.push((
                    crate::places::Step::Replace(change.replace.clone()),
                    path.clone(),
                ));
            }
            if let Some(step) = &change.place {
                // Without the content there is nothing to put in.
                if package.is_none() && step.inserts() {
                    continue;
                }
                job.steps.push((step.clone(), path));
            }
            if let Some((file, fallback)) = &change.image {
                job.images.push(crate::imagery::New {
                    file: file.clone(),
                    fallback: fallback.clone(),
                });
            }
        }
        job.new = package.as_deref();
        if let Some(track) = self.track_changes.as_ref().filter(|t| t.on) {
            let by = track.by.clone().unwrap_or_default();
            job.track = Some((by.author.unwrap_or_else(|| "Author".to_owned()), by.date));
            let first = job.steps.iter().position(|(step, _)| !step.settles());
            if let Some((_, path)) =
                first.and_then(|i| job.steps[i..].iter().find(|(s, _)| s.settles()))
            {
                let path = path.clone();
                cx.error_at(
                    path,
                    "what is accepted or rejected comes before the changes that are tracked",
                    Some("put it first in \"changes\"".into()),
                );
                return;
            }
        }
        let bounds = crate::edit::EditLimits {
            max_nodes: 2_000_000,
            max_bytes: cx.max_output,
            max_replacements: 200_000,
            deadline: cx.deadline(),
        };
        // What is wrong with the file itself is told first.
        let done = crate::edit::edit(&file, &job, &bounds, &mut |name| {
            look_up_picture(name, &mut cx.pictures, true)
        });
        if let (Some(Err(message)), Ok(_)) = (&ground, &done) {
            cx.key("edit", |cx| cx.error(message.clone(), None));
            return;
        }
        match done {
            Ok((bytes, said)) => {
                edit.done = Some(bytes.into());
                for said in said {
                    let path = if said.path.is_empty() {
                        "/edit".to_owned()
                    } else {
                        said.path
                    };
                    cx.told.push(crate::Problem {
                        path,
                        message: said.message,
                        hint: said.hint,
                    });
                }
            }
            Err(troubles) => {
                for trouble in troubles {
                    let path = if trouble.path.is_empty() {
                        "/edit".to_owned()
                    } else {
                        trouble.path
                    };
                    cx.error_at(path, trouble.message, trouble.hint);
                }
            }
        }
    }

    /// The page setup of a section. One that names a section of the
    /// template has the page of that, and of the document what lies behind
    /// the text; the others have the page of the document.
    pub(crate) fn section_page(&self, s: &Section) -> PageSetup {
        let Some((number, template)) = s.page.template_section.zip(self.template()) else {
            return self.page.merged(&s.page);
        };
        let mut page = template.section(Some(number)).page.under(&s.page);
        if !s.cover {
            page.watermark = page.watermark.or_else(|| self.page.watermark.clone());
            page.background = page.background.or_else(|| self.page.background.clone());
        }
        page
    }

    /// Checks the number of a section of the template.
    fn check_template_section(&self, page: &PageSetup, cx: &mut Cx) {
        let Some(number) = page.template_section else {
            return;
        };
        cx.key("template_section", |cx| match self.template() {
            Some(template) => {
                if let Some(fault) = template.section_fault(number) {
                    cx.error(fault, None);
                }
            }
            None if cx.template_failed => {}
            None => cx.error_hint(
                "there is no template to take a section from",
                "name one with \"template\", or remove \"template_section\"",
            ),
        });
    }

    /// The template the document is written into.
    pub fn template(&self) -> Option<&crate::template::Template> {
        self.template.as_ref()?.parts.as_deref()
    }

    /// Takes the page and the theme from the template, and refuses what
    /// would change the looks the template was made to give.
    fn with_template(
        &mut self,
        template: &crate::template::Template,
        map: &serde_json::Map<String, Value>,
        cx: &mut Cx,
    ) {
        if map.contains_key("theme") {
            cx.key("theme", |cx| {
                cx.error_hint(
                    "the colours and fonts come from the template",
                    "remove \"theme\", or change the template",
                );
            });
        }
        let mut looks: Vec<&'static str> = Vec::new();
        <TextProps as crate::decode::Object>::field_names(&mut looks);
        <ParProps as crate::decode::Object>::field_names(&mut looks);
        for key in map.keys() {
            if !DOCUMENT_KEYS.contains(&key.as_str()) && looks.contains(&key.as_str()) {
                cx.key(key, |cx| {
                    cx.error_hint(
                        "how the text of the whole document looks comes from the template",
                        "remove it; set it on a paragraph or in a style of your own where it is needed",
                    );
                });
            }
        }
        for (name, style) in &self.styles {
            if style.only_counts() {
                continue;
            }
            let builtin = BUILTIN_STYLES.iter().find(|(k, ..)| k == name);
            let taken = match builtin {
                Some((_, id, ..)) => template.style_ids.contains(*id),
                None => template.lower_names.contains(&name.trim().to_lowercase()),
            };
            // With "edit" it is the file that is changed.
            let whole = if map.contains_key("template") {
                "template"
            } else {
                "file"
            };
            let message = if GROUP_STYLES.contains(&name.as_str()) {
                format!("\"{name}\" changes several styles of the {whole} at once")
            } else if taken {
                format!("the {whole} has the style \"{}\" already", shorten(name))
            } else {
                continue;
            };
            cx.key("styles", |cx| {
                cx.key(name, |cx| {
                    cx.error_hint(
                        message,
                        &format!("with a {whole}, \"styles\" only adds styles of your own; change the {whole}, or give the style a new name and build on the old one with \"extends\""),
                    );
                });
            });
        }
        cx.key("page", |cx| self.check_template_section(&self.page, cx));
        let page = &template.section(self.page.template_section).page;
        if page.has_room() {
            self.page = page.under(&self.page);
        } else {
            cx.key("template", |cx| {
                cx.error_hint(
                    "the page of the template is too small for its margins or columns",
                    "change the page setup of the template in Word",
                );
            });
        }
        self.theme = template.theme_model.clone();
    }

    fn check_styles(&self, cx: &mut Cx) {
        if self.styles.len() > MAX_STYLES {
            cx.error(
                format!("a document defines at most {MAX_STYLES} styles"),
                None,
            );
            return;
        }
        let template = cx.template.clone();
        let names: Vec<&str> = self
            .styles
            .keys()
            .map(String::as_str)
            .chain(BUILTIN_STYLES.iter().map(|(k, ..)| *k))
            .chain(
                template
                    .iter()
                    .flat_map(|t| t.style_names.keys().map(String::as_str)),
            )
            .collect();
        // The first style of each name, capital letters aside.
        let mut lowered: BTreeMap<String, &str> = BTreeMap::new();
        for name in self.styles.keys() {
            lowered.entry(name.trim().to_lowercase()).or_insert(name);
        }
        let limit = self.styles.len() + BUILTIN_STYLES.len() + 2;
        for (name, style) in &self.styles {
            cx.key(name, |cx| {
                let builtin = BUILTIN_STYLES.iter().find(|(k, ..)| k == name);
                if name.is_empty()
                    || name.chars().count() > 64
                    || name.chars().any(|c| c.is_control() || c == ',' || c == ';')
                {
                    cx.error(
                        "the name of a style has 1 to 64 characters, without \",\" and \";\"",
                        None,
                    );
                }
                if let (Some((.., kind)), Some(given)) = (builtin, style.kind)
                    && *kind != given {
                        cx.key("kind", |cx| {
                            cx.error(
                                format!("the built-in style \"{name}\" is a {} style", kind.word()),
                                Some("remove \"kind\", or choose another name".into()),
                            );
                        });
                    }
                if style.numbering.is_some() && name != "heading" {
                    cx.key("numbering", |cx| {
                        cx.error_hint(
                            "only the style \"heading\" has a numbering",
                            "set \"numbering\" in the style \"heading\"; lists take theirs from the element",
                        );
                    });
                }
                if style.within.is_some() && !matches!(name.as_str(), "figure" | "equation") {
                    cx.key("within", |cx| {
                        cx.error_hint(
                            "only the styles \"figure\" and \"equation\" count within headings",
                            "set \"within\" in one of them, or at the element",
                        );
                    });
                }
                if let Some(pattern) = &style.numbering
                    && let Err(msg) = crate::numbering::Pattern::parse(pattern) {
                        cx.key("numbering", |cx| {
                            cx.error_hint(msg, "write a pattern such as \"1.1\" or \"1.a)\"");
                        });
                    }
                let group = GROUP_STYLES.contains(&name.as_str());
                let own_kind = builtin.map_or(style.kind.unwrap_or_default(), |(.., k)| *k);
                // Word tells styles apart by name without regard to case,
                // and knows its built-in styles by their names.
                let lower = name.trim().to_lowercase();
                if name.trim().is_empty() || name.trim() != name {
                    cx.error(
                        "the name of a style has no spaces at its start or end and is not empty",
                        None,
                    );
                } else if builtin.is_none() && !group {
                    let word_name = BUILTIN_STYLES.iter().find(|(_, id, shown, _)| {
                        id.to_lowercase() == lower || shown.to_lowercase() == lower
                    });
                    let reserved = RESERVED_STYLE_NAMES.contains(&lower.as_str())
                        || (lower.starts_with("heading") && lower.ends_with("unlisted"));
                    if let Some((key, ..)) = word_name {
                        cx.error(
                            format!("\"{}\" is the name Word gives a built-in style", shorten(name)),
                            Some(format!("to change that style, name it \"{key}\"")),
                        );
                    } else if reserved {
                        cx.error(
                            format!("\"{}\" is a name Word keeps for itself", shorten(name)),
                            Some("choose another name".into()),
                        );
                    } else if lowered.get(&lower).is_some_and(|first| *first != name.as_str()) {
                        cx.error(
                            format!(
                                "the styles \"{}\" and \"{}\" differ only in capital letters",
                                shorten(lowered[&lower]),
                                shorten(name)
                            ),
                            Some("Word would take them for one style; rename one".into()),
                        );
                    }
                }
                for (key, target) in [("extends", &style.extends), ("next", &style.next)] {
                    let Some(target) = target else { continue };
                    let target = if target == "paragraph" { "normal" } else { target };
                    cx.key(key, |cx| {
                        if group && name != "paragraph" {
                            cx.error(
                                format!("\"{name}\" sets several styles at once and has no \"{key}\""),
                                Some(format!("set \"{key}\" in the styles themselves, such as \"{name}1\"")),
                            );
                        } else if key == "extends" && matches!(name.as_str(), "normal" | "paragraph") {
                            cx.error(
                                "every other paragraph style builds on \"normal\"; it cannot build on one of them",
                                Some("remove \"extends\"".into()),
                            );
                        } else if GROUP_STYLES.contains(&target) {
                            cx.error(
                                format!("\"{target}\" stands for several styles at once and cannot be used as one"),
                                Some(format!("name one of them, such as \"{target}1\"")),
                            );
                        } else if !names.contains(&target) {
                            let hint = cx.suggest(target, &names);
                            cx.error(format!("there is no style named \"{}\"", shorten(target)), hint);
                        } else if key == "next" && own_kind != StyleKind::Paragraph {
                            cx.error(
                                "only a paragraph style names the style that follows it",
                                Some("remove \"next\"".into()),
                            );
                        } else {
                            let target_kind = style_kind_of(target, cx).unwrap_or_default();
                            let want = if key == "next" { StyleKind::Paragraph } else { own_kind };
                            if target_kind != want {
                                cx.error(
                                    format!(
                                        "\"{}\" is a {} style; a {} style is needed here",
                                        shorten(target),
                                        target_kind.word(),
                                        want.word()
                                    ),
                                    None,
                                );
                            }
                        }
                    });
                }
                check_par_props(&style.par, cx);
                style.check_kind(own_kind, cx);
                // A chain of "extends" must end. The styles Word builds on
                // without being told count as well: every paragraph style
                // builds on "normal".
                if style.extends.is_some() && !matches!(name.as_str(), "normal" | "paragraph") {
                    let mut at = self.base_of(name);
                    let mut steps = 0;
                    while let Some(base) = at {
                        steps += 1;
                        if base == name || steps > limit {
                            cx.key("extends", |cx| {
                                cx.error(
                                    "the style extends itself by way of other styles",
                                    Some("break the circle".into()),
                                );
                            });
                            break;
                        }
                        at = self.base_of(base);
                    }
                }
            });
        }
    }

    /// The style `name` builds on: the one it names, or the one Word
    /// assumes.
    fn base_of<'a>(&'a self, name: &str) -> Option<&'a str> {
        let name = if name == "paragraph" { "normal" } else { name };
        let style = self.styles.get(name).or_else(|| {
            (name == "normal")
                .then(|| self.styles.get("paragraph"))
                .flatten()
        });
        if let Some(base) = style.and_then(|s| s.extends.as_deref()) {
            return Some(if base == "paragraph" { "normal" } else { base });
        }
        let builtin = BUILTIN_STYLES.iter().find(|(k, ..)| *k == name);
        let kind = builtin.map_or_else(
            || style.and_then(|s| s.kind).unwrap_or_default(),
            |(.., k)| *k,
        );
        match (name, kind) {
            ("normal", _) => None,
            ("toc_heading", _) => Some("heading1"),
            (_, StyleKind::Paragraph) => Some("normal"),
            (_, StyleKind::Table) if builtin.is_none() => Some("table"),
            _ => None,
        }
    }

    /// Which parts of a table the style describes, with those it extends:
    /// the last row, the first and the last column, stripes of columns.
    pub fn table_parts(&self, name: &str) -> [bool; 4] {
        let mut found = [false; 4];
        let mut at = Some(name);
        for _ in 0..=self.styles.len() {
            let Some(name) = at else { break };
            if let Some(t) = self.styles.get(name).and_then(|s| s.table.as_ref()) {
                found[0] |= t.last_row.is_some();
                found[1] |= t.first_column.is_some();
                found[2] |= t.last_column.is_some();
                found[3] |= t.odd_columns.is_some() || t.even_columns.is_some();
            }
            at = self.base_of(name);
        }
        found
    }

    /// The backgrounds of the header, the last row, the first and the last
    /// column of a table style, where it also gives their text a colour.
    /// Pages knows the colour of the text, but not this background, and
    /// would show white text on white.
    pub fn grounds_of_text(&self, name: &str) -> [Option<Color>; 4] {
        let mut found = [(None, None); 4];
        let mut at = Some(name);
        for _ in 0..=self.styles.len() {
            let Some(name) = at else { break };
            if let Some(t) = self.styles.get(name).and_then(|s| s.table.as_ref()) {
                let parts = [&t.header, &t.last_row, &t.first_column, &t.last_column];
                for ((fill, color), part) in found.iter_mut().zip(parts) {
                    if let Some(part) = part {
                        *fill = fill.or(part.fill);
                        *color = color.or(part.props.color);
                    }
                }
            }
            at = self.base_of(name);
        }
        found.map(|(fill, color)| color.and(fill))
    }

    /// The sections of the document, also those in controls.
    pub fn sections(&self) -> Vec<&Section> {
        fn walk<'b>(blocks: &'b [Block], out: &mut Vec<&'b Section>) {
            for block in blocks {
                match block {
                    Block::Section(s) => out.push(s),
                    Block::Control(c) if c.items.is_none() => walk(&c.content.0, out),
                    _ => {}
                }
            }
        }
        let mut out = Vec::new();
        walk(&self.content.0, &mut out);
        out
    }

    fn check_sections(&self, cx: &mut Cx) {
        // The place of each section in the JSON, which is not always its
        // place among the blocks: entries that were refused are missing.
        let places = std::mem::take(&mut cx.section_places);
        for (s, place) in self.sections().into_iter().zip(places) {
            cx.at(&place, |cx| {
                cx.key("page", |cx| {
                    self.check_template_section(&s.page, cx);
                    let own = s.page.template_section.zip(self.template());
                    if let Some((number, template)) = own
                        && !template.section(Some(number)).page.has_room()
                    {
                        cx.key("template_section", |cx| {
                            cx.error_hint(
                                "the page of this section of the template is too small for its margins or columns",
                                "change its page setup in Word, or name another section",
                            );
                        });
                        return;
                    }
                    self.section_page(s).check(cx);
                });
            });
        }
    }

    /// The JSON Schema of a document.
    pub fn json_schema() -> Value {
        let mut defs = Defs::default();
        let root = object_schema::<Self>(&mut defs, "A document for Hieratic.");
        let mut defs = defs.into_map();
        // The ranges of numbers that are checked when a document is read.
        for (name, property, least, most) in [
            ("Image", "rotate", -360.0, 360.0),
            ("Image", "opacity", 0.0, 1.0),
            ("Crop", "left", 0.0, 99.0),
            ("Crop", "right", 0.0, 99.0),
            ("Crop", "top", 0.0, 99.0),
            ("Crop", "bottom", 0.0, 99.0),
            ("WatermarkText", "rotate", -360.0, 360.0),
            ("WatermarkText", "opacity", 0.0, 1.0),
        ] {
            if let Some(Value::Object(schema)) = defs
                .get_mut(name)
                .and_then(|d| d.get_mut("properties"))
                .and_then(|p| p.get_mut(property))
            {
                schema.insert("minimum".into(), json!(least));
                schema.insert("maximum".into(), json!(most));
            }
        }
        // A document has content, or names a file to change.
        if let Some(Value::Object(document)) = defs.get_mut("Document") {
            document.insert(
                "anyOf".into(),
                json!([{ "required": ["content"] }, { "required": ["edit", "changes"] }]),
            );
            if let Some(Value::Object(props)) = document.get_mut("properties") {
                props.insert(
                    "data".into(),
                    json!({
                        "type": "object",
                        "description": "Named values for placeholders. A string may hold {{ name }}, {{ order.total | currency:EUR }}, {{ sum(items.*.price) }}. Anywhere in a list, {\"type\":\"each\",\"in\":\"items\",\"as\":\"item\",\"content\":[...]} repeats its content, {\"type\":\"if\",\"test\":\"total > 0\",\"content\":[...],\"else\":[...]} chooses, and {\"type\":\"use\",\"component\":\"name\",\"with\":{...}} inserts a component. With \"edit\", the values for the placeholders that stand in the file."
                    }),
                );
                props.insert(
                    "let".into(),
                    json!({
                        "type": "object",
                        "description": "Values that are calculated once from the data, by name: {\"net\": \"sum(items.*.price)\", \"total\": \"net * 1.2\"}.",
                        "additionalProperties": { "type": "string" }
                    }),
                );
                props.insert(
                    "components".into(),
                    json!({
                        "type": "object",
                        "description": "Reusable pieces by name.",
                        "additionalProperties": {
                            "type": "object",
                            "properties": {
                                "params": { "type": "object", "description": "Parameters with their default values." },
                                "content": { "description": "The content; it may use the parameters as {{ name }}." }
                            },
                            "additionalProperties": false
                        }
                    }),
                );
            }
        }
        // The counts and lengths that are checked as well.
        if let Some(Value::Object(custom)) = defs
            .get_mut("Info")
            .and_then(|d| d.get_mut("properties"))
            .and_then(|p| p.get_mut("custom"))
        {
            custom.insert("maxProperties".into(), json!(MAX_CUSTOM_PROPERTIES));
            custom.insert(
                "propertyNames".into(),
                json!({ "minLength": 1, "maxLength": 255 }),
            );
        }
        if let Some(Value::Object(text)) = defs
            .get_mut("WatermarkText")
            .and_then(|d| d.get_mut("properties"))
            .and_then(|p| p.get_mut("text"))
        {
            text.insert("minLength".into(), json!(1));
            text.insert("maxLength".into(), json!(MAX_WATERMARK_CHARS));
        }
        json!({
            "$schema": "https://json-schema.org/draft/2020-12/schema",
            "title": "Hieratic document",
            "description": "A Word document described as data. Version 1 of the format.",
            "allOf": [root],
            "$defs": Value::Object(defs)
        })
    }
}
