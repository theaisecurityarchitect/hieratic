//! The document model: what a document written in JSON may contain.

use std::collections::BTreeMap;

use serde_json::{Map, Value, json};

use crate::decode::{
    Cx, Decode, Defs, Object, OneOrMany, decode_map, object_schema, shorten, suggest,
};
use crate::values::{
    Color, Dir, HAlign, Length, LineSpacing, Sides, Size, Stroke, THEME_COLORS, Underline, VAlign,
    Weight, Width,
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
        Some(Self(t.to_owned()))
    }

    fn schema(_: &mut Defs) -> Value {
        json!({ "type": "string", "description": "The family name of a font, such as \"Arial\". The font must be installed where the document is opened; Word substitutes another one otherwise." })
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
    ("strong", "Strong", "Strong", StyleKind::Character),
    ("emph", "Emphasis", "Emphasis", StyleKind::Character),
    ("link", "Hyperlink", "Hyperlink", StyleKind::Character),
    ("code_inline", "CodeChar", "Code Char", StyleKind::Character),
    ("table", "TableGrid", "Table Grid", StyleKind::Table),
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
    match style_kind_of(name, cx) {
        Some(kind) if kind == want => Some(name.to_owned()),
        Some(kind) => {
            let hint = suggest(name, &names);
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
            let hint = suggest(name, &names);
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

/// A name by which an element can be referred to.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Label(pub String);

impl Decode for Label {
    fn decode(v: &Value, cx: &mut Cx) -> Option<Self> {
        let Value::String(s) = v else {
            cx.expected("a label", v);
            return None;
        };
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
    }
}

/// A highlight behind text: one of Word's marker colours, or any colour as
/// shading.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Highlight {
    /// Switched off.
    None,
    /// One of the sixteen marker colours of Word, by its Word name.
    Marker(&'static str),
    /// Any other colour, written as shading behind the text.
    Shade(Color),
}

const MARKERS: &[(&str, &str)] = &[
    ("yellow", "yellow"),
    ("green", "green"),
    ("cyan", "cyan"),
    ("magenta", "magenta"),
    ("blue", "blue"),
    ("red", "red"),
    ("dark_blue", "darkBlue"),
    ("dark_cyan", "darkCyan"),
    ("dark_green", "darkGreen"),
    ("dark_magenta", "darkMagenta"),
    ("dark_red", "darkRed"),
    ("dark_yellow", "darkYellow"),
    ("dark_gray", "darkGray"),
    ("light_gray", "lightGray"),
];

impl Decode for Highlight {
    fn decode(v: &Value, cx: &mut Cx) -> Option<Self> {
        match v {
            Value::Bool(true) => Some(Self::Marker("yellow")),
            Value::Bool(false) | Value::Null => Some(Self::None),
            Value::String(s) => {
                let t = s.trim().to_ascii_lowercase().replace('-', "_");
                if t == "none" {
                    return Some(Self::None);
                }
                if let Some((_, w)) = MARKERS.iter().find(|(n, _)| *n == t) {
                    return Some(Self::Marker(w));
                }
                Color::decode(v, cx).map(Self::Shade)
            }
            _ => {
                cx.expected("true, false or a colour", v);
                None
            }
        }
    }

    fn schema(_: &mut Defs) -> Value {
        json!({
            "description": "A highlight: true (yellow), false, a marker colour of Word (yellow, green, cyan, magenta, blue, red, dark_blue, dark_cyan, dark_green, dark_magenta, dark_red, dark_yellow, dark_gray, light_gray), or any colour such as \"#ffe9a8\".",
            "anyOf": [{ "type": "boolean" }, { "type": "string" }]
        })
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
        /// The colour of the text.
        pub color: Option<Color>,
        /// An underline.
        pub underline: Option<Underline>,
        /// A line through the text.
        pub strike: Option<bool>,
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
            ($($f:ident),*) => { Self { $($f: over.$f.clone().or_else(|| self.$f.clone()),)* } };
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
    /// The number of the current page.
    PageNumber,
    /// The number of pages.
    PageCount,
}

/// A run of text within a paragraph.
///
/// In JSON: a string, an element object such as `{"type": "strong", ...}`, or
/// an array of these.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Inline(pub Vec<Inl>);

impl Inline {
    /// The text without any formatting, for tables of contents and titles.
    pub fn plain(&self) -> String {
        fn walk(items: &[Inl], out: &mut String) {
            for item in items {
                match item {
                    Inl::Text(t) => out.push_str(t),
                    Inl::Span(s) => walk(&s.text.0, out),
                    Inl::Link(l) => walk(&l.text.0, out),
                    Inl::Linebreak | Inl::Tab => out.push(' '),
                    Inl::PageNumber | Inl::PageCount => {}
                }
            }
        }
        let mut out = String::new();
        walk(&self.0, &mut out);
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
    ("code", "A piece of code within a line."),
];

object! {
    /// Text with its own look. The element names strong, emph, underline,
    /// strike, highlight, sub, super, smallcaps, upper and code are spans
    /// with a preset look.
    pub struct Span {
        /// The text.
        pub text: Inline,
        /// Set by the element name.
        pub kind: String,
        /// A character style.
        pub style: Option<CharStyleRef>,
    }
    flatten(props: TextProps)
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

/// The address schemes a link may use.
pub const LINK_SCHEMES: &[&str] = &["https:", "http:", "mailto:", "tel:"];

impl Link {
    /// The label this link points to, if it stays inside the document.
    pub fn internal(&self) -> Option<&str> {
        self.to.strip_prefix('#')
    }
}

fn check_link(link: &mut Link, cx: &mut Cx) {
    let to = link.to.trim().to_owned();
    if let Some(label) = to.strip_prefix('#') {
        cx.key("to", |cx| cx.refer(label));
    } else {
        let lower = to.to_ascii_lowercase();
        let allowed = LINK_SCHEMES.iter().any(|s| lower.starts_with(s));
        if !allowed || to.len() > 2048 || to.chars().any(|c| c.is_control() || c.is_whitespace()) {
            cx.key("to", |cx| {
                cx.error(
                    format!("\"{}\" cannot be the target of a link", shorten(&to)),
                    Some("write an address that starts with https:, http:, mailto: or tel: and has no spaces, or \"#\" and a label of this document".into()),
                );
            });
        }
    }
    link.to = to;
}

const INLINE_ALIASES: &[(&str, &str)] = &[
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
];

const INLINE_ONLY: &[(&str, &str)] = &[
    ("link", "A link."),
    ("linebreak", "A forced line break."),
    ("tab", "A tab."),
    ("page_number", "The number of the current page."),
    ("page_count", "The number of pages."),
];

const BLOCK_ELEMENTS: &[(&str, &str)] = &[
    ("paragraph", "A paragraph of text."),
    ("heading", "A section heading."),
    ("list", "A bulleted list."),
    ("enum", "A numbered list."),
    ("table", "A table."),
    ("pagebreak", "A page break."),
    ("colbreak", "A column break."),
    ("section", "A part of the document with its own page setup."),
    ("toc", "A table of contents."),
    ("quote", "A quotation set apart from the text."),
    ("code", "A block of code."),
    ("divider", "A horizontal line."),
    ("space", "Vertical space."),
];

const BLOCK_ALIASES: &[(&str, &str)] = &[
    ("par", "paragraph"),
    ("p", "paragraph"),
    ("h", "heading"),
    ("bullet_list", "list"),
    ("bullets", "list"),
    ("numbered_list", "enum"),
    ("ordered_list", "enum"),
    ("page_break", "pagebreak"),
    ("column_break", "colbreak"),
    ("outline", "toc"),
    ("table_of_contents", "toc"),
    ("blockquote", "quote"),
    ("raw", "code"),
    ("hr", "divider"),
    ("rule", "divider"),
    ("vspace", "space"),
    ("v", "space"),
];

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

fn is_inline_tag(tag: &str) -> bool {
    SPAN_KINDS.iter().any(|(k, _)| *k == tag) || INLINE_ONLY.iter().any(|(k, _)| *k == tag)
}

fn is_block_tag(tag: &str) -> bool {
    BLOCK_ELEMENTS.iter().any(|(k, _)| *k == tag)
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
    let hint = suggest(tag, &names);
    cx.key("type", |cx| {
        cx.error(format!("there is no element \"{}\"", shorten(tag)), hint);
    });
}

fn decode_inline_object(map: &Map<String, Value>, cx: &mut Cx) -> Option<Inl> {
    let tag = tag_of(map, INLINE_ALIASES, cx)?;
    if !cx.count_element() {
        return None;
    }
    match tag.as_str() {
        "link" => {
            let mut link: Link = decode_map(map, cx, &["type"]);
            check_link(&mut link, cx);
            if link.text.0.is_empty() {
                link.text.0.push(Inl::Text(link.to.clone()));
            }
            Some(Inl::Link(link))
        }
        "linebreak" => {
            decode_map::<Empty>(map, cx, &["type"]);
            Some(Inl::Linebreak)
        }
        "tab" => {
            decode_map::<Empty>(map, cx, &["type"]);
            Some(Inl::Tab)
        }
        "page_number" => {
            decode_map::<Empty>(map, cx, &["type"]);
            Some(Inl::PageNumber)
        }
        "page_count" => {
            decode_map::<Empty>(map, cx, &["type"]);
            Some(Inl::PageCount)
        }
        kind if SPAN_KINDS.iter().any(|(k, _)| *k == kind) => {
            let mut span: Span = decode_map(map, cx, &["type", "kind"]);
            span.kind = kind.to_owned();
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

fn decode_inline_into(v: &Value, cx: &mut Cx, out: &mut Vec<Inl>) {
    match v {
        Value::String(s) => out.push(Inl::Text(s.clone())),
        Value::Number(n) => out.push(Inl::Text(n.to_string())),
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
        let mut out = Vec::new();
        decode_inline_into(v, cx, &mut out);
        Some(Self(out))
    }

    fn schema(defs: &mut Defs) -> Value {
        defs.named("Inline", |defs| {
            let mut options = vec![json!({ "type": "string" }), json!({ "type": "number" })];
            for (kind, doc) in SPAN_KINDS {
                let span = Span::schema(defs);
                options.push(element_schema(kind, doc, span));
            }
            options.push(element_schema("link", "A link.", Link::schema(defs)));
            for (kind, doc) in &INLINE_ONLY[1..] {
                options.push(element_schema(kind, doc, Empty::schema(defs)));
            }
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
    /// A page break.
    Pagebreak,
    /// A column break.
    Colbreak,
    /// A part with its own page setup.
    Section(Box<Section>),
    /// A table of contents.
    Toc(Toc),
    /// A quotation.
    Quote(Quote),
    /// A block of code.
    Code(Code),
    /// A horizontal line.
    Divider(Divider),
    /// Vertical space.
    Space(Space),
}

/// A sequence of blocks.
///
/// In JSON: a string (one paragraph), an element object, or an array. In an
/// array every entry is one block; a string is a paragraph, and a nested
/// array is one paragraph made of several runs of text.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Content(pub Vec<Block>);

object! {
    /// A paragraph of text.
    pub struct Par {
        /// The text.
        pub text: Inline,
        /// A paragraph style.
        pub style: Option<StyleRef>,
        /// A name by which the paragraph can be referred to.
        pub label: Option<Label>,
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
        /// Whether the heading appears in the table of contents.
        pub outlined: bool = true,
        /// A name by which the heading can be referred to.
        pub label: Option<Label>,
        /// A paragraph style in place of the heading style of the level.
        pub style: Option<StyleRef>,
    }
    flatten(props: TextProps, par: ParProps)
}

/// One entry of a list: its blocks.
pub type Item = Content;

object! {
    /// A bulleted list. A list inside an item is the next level.
    pub struct List {
        /// The entries. Each is a string, an element, or an array of blocks.
        pub items: Vec<Item>,
        /// The bullet, or one for each level.
        pub marker: OneOrMany<String>,
        /// How far the bullets are indented.
        pub indent: Option<Size>,
        /// The distance from the bullet to the text.
        pub body_indent: Option<Size>,
        /// Whether the entries stand close together.
        pub tight: bool = true,
        /// The space between the entries, in place of that of the style.
        pub spacing: Option<Size>,
    }
    flatten(props: TextProps)
}

object! {
    /// A numbered list. A list inside an item is the next level.
    pub struct Enum {
        /// The entries. Each is a string, an element, or an array of blocks.
        pub items: Vec<Item>,
        /// How the entries are numbered, for example "1.", "a)", "(i)" or "1.1". The signs 1, a, A, i and I count; everything else is written as it is.
        pub numbering: String = "1.".to_owned(),
        /// The number of the first entry.
        pub start: u32 = 1,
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
    }
    flatten(props: TextProps)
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
    }
}

object! {
    /// A quotation set apart from the text.
    pub struct Quote {
        /// The quoted blocks.
        pub content: Content,
        /// Who said it.
        pub attribution: Option<Inline>,
    }
}

object! {
    /// A block of code. Line breaks and spaces are kept.
    pub struct Code {
        /// The code.
        pub text: String,
    }
    flatten(props: TextProps, par: ParProps)
    required(text)
}

object! {
    /// A horizontal line across the text.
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
    /// Vertical space.
    pub struct Space {
        /// How much.
        pub amount: Size = Size(Length::pt(12.0)),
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
    }
    flatten(props: TextProps)
}

/// A cell written in JSON: its content, or an object with "content" and
/// other properties.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct CellSpec(pub Cell);

impl Decode for CellSpec {
    fn decode(v: &Value, cx: &mut Cx) -> Option<Self> {
        if let Value::Object(map) = v {
            let is_cell = match map.get("type") {
                Some(Value::String(t)) => t == "cell",
                Some(_) => false,
                None => true,
            };
            if is_cell {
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
                return Some(Self(cell));
            }
        }
        Content::decode(v, cx).map(|content| {
            Self(Cell {
                content,
                ..Cell::default()
            })
        })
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
    }
}

/// A row written in JSON: an array of cells, or an object with "cells".
#[derive(Debug, Clone, PartialEq, Default)]
pub struct RowSpec(pub Row);

impl Decode for RowSpec {
    fn decode(v: &Value, cx: &mut Cx) -> Option<Self> {
        match v {
            Value::Array(_) => Vec::<CellSpec>::decode(v, cx).map(|cells| {
                Self(Row {
                    cells,
                    ..Row::default()
                })
            }),
            Value::Object(map) => Some(Self(decode_map(map, cx, &["type"]))),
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
            "description": "The lines of a table: one line for all of them, or an object with all, outer, rows, columns, header, top and bottom.",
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
        json!({ "description": "The background of the cells: one colour, or an object with all, odd, even and header.", "anyOf": [color, fill] })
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
        /// Whether the header rows are repeated on every page.
        pub repeat: bool = true,
        /// The lines. Thin grey lines by default.
        pub stroke: Option<TableStroke>,
        /// The background of the cells.
        pub fill: TableFill,
        /// The distance from the edge of a cell to its content.
        pub inset: Option<Sides<Size>>,
        /// The alignment of each column.
        pub column_align: Vec<HAlign>,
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
        /// A name by which the table can be referred to.
        pub label: Option<Label>,
    }
    flatten(props: TextProps)
}

/// What stands at one place of the grid of a table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Slot {
    /// The cell with this index in its row starts here.
    Start(usize),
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
        let mut width = fixed.unwrap_or(0);
        for row in &rows {
            let mut slots = vec![Slot::Empty; limit];
            let mut col = 0;
            // Places taken by cells from above.
            let mut c = 0;
            while c < limit {
                if open[c].0 > 0 {
                    let w = usize::from(open[c].1).max(1);
                    slots[c] = Slot::Continue(open[c].1);
                    for s in slots.iter_mut().take((c + w).min(limit)).skip(c + 1) {
                        *s = Slot::Covered;
                    }
                    for o in open.iter_mut().take((c + w).min(limit)).skip(c) {
                        o.0 -= 1;
                    }
                    c += w;
                } else {
                    c += 1;
                }
            }
            for (i, cell) in row.cells.iter().enumerate() {
                while col < limit && slots[col] != Slot::Empty {
                    col += 1;
                }
                let span = usize::from(cell.0.colspan);
                if col + span > limit || slots[col..col + span].iter().any(|s| *s != Slot::Empty) {
                    break;
                }
                slots[col] = Slot::Start(i);
                for s in &mut slots[col + 1..col + span] {
                    *s = Slot::Covered;
                }
                if cell.0.rowspan > 1 {
                    open[col] = (cell.0.rowspan - 1, cell.0.colspan);
                    for o in &mut open[col + 1..col + span] {
                        *o = (cell.0.rowspan - 1, 0);
                    }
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
            slots.truncate(width);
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
        for (r, row) in self.all_rows().enumerate() {
            let placed = grid[r]
                .iter()
                .filter(|s| matches!(s, Slot::Start(_)))
                .count();
            let (key, index) = if r < header_len {
                ("header", r)
            } else {
                ("rows", r - header_len)
            };
            if placed < row.cells.len() {
                cx.key(key, |cx| {
                    cx.index(index, |cx| {
                        cx.index(placed, |cx| {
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
                        });
                    });
                });
            }
            for (i, cell) in row.cells.iter().enumerate().take(placed) {
                let span = usize::from(cell.0.rowspan);
                let end = if r < header_len { header_len } else { total };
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

keyword! {
    /// How pages are numbered.
    pub enum PageNumbering {
        /// 1, 2, 3.
        Decimal = "1" | "decimal" | "arabic",
        /// i, ii, iii.
        LowerRoman = "i" | "lower_roman" | "roman",
        /// I, II, III.
        UpperRoman = "I" | "upper_roman",
        /// a, b, c.
        LowerLetter = "a" | "lower_letter",
        /// A, B, C.
        UpperLetter = "A" | "upper_letter",
    }
}

impl PageNumbering {
    /// The Word name of the format.
    pub fn fmt(self) -> &'static str {
        match self {
            Self::Decimal => "decimal",
            Self::LowerRoman => "lowerRoman",
            Self::UpperRoman => "upperRoman",
            Self::LowerLetter => "lowerLetter",
            Self::UpperLetter => "upperLetter",
        }
    }
}

/// A page numbering written in JSON. Unlike other words it keeps its case:
/// "i" and "I" differ.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PageNumberingSpec(pub PageNumbering);

impl Decode for PageNumberingSpec {
    fn decode(v: &Value, cx: &mut Cx) -> Option<Self> {
        let s = match v {
            Value::String(s) => s.trim().to_owned(),
            Value::Number(n) => n.to_string(),
            _ => {
                cx.expected("a page numbering", v);
                return None;
            }
        };
        let n = match s.as_str() {
            "1" => PageNumbering::Decimal,
            "i" => PageNumbering::LowerRoman,
            "I" => PageNumbering::UpperRoman,
            "a" => PageNumbering::LowerLetter,
            "A" => PageNumbering::UpperLetter,
            other => match PageNumbering::from_word(other) {
                Some(n) => n,
                None => {
                    cx.error_hint(
                        format!("\"{}\" is not a page numbering", shorten(other)),
                        "write \"1\", \"i\", \"I\", \"a\" or \"A\"",
                    );
                    return None;
                }
            },
        };
        Some(Self(n))
    }

    fn schema(_: &mut Defs) -> Value {
        json!({ "description": "How pages are numbered: \"1\", \"i\", \"I\", \"a\" or \"A\".", "enum": ["1", "i", "I", "a", "A"] })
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
    }
}

/// Line numbers: true, false, or an object with details.
#[derive(Debug, Clone, PartialEq)]
pub struct LineNumbersSpec(pub Option<LineNumbers>);

impl Decode for LineNumbersSpec {
    fn decode(v: &Value, cx: &mut Cx) -> Option<Self> {
        match v {
            Value::Bool(true) => Some(Self(Some(LineNumbers::default()))),
            Value::Bool(false) | Value::Null => Some(Self(None)),
            _ => {
                let n = LineNumbers::decode(v, cx)?;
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
        json!({ "description": "Line numbers: true, false, or an object with every, start, distance and restart.", "anyOf": [{ "type": "boolean" }, n] })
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
        /// The number of text columns.
        pub columns: Option<u8>,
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
        /// How pages are numbered: "1", "i", "I", "a" or "A". Without a footer of its own, the page gets a footer with the page number.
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
        /// Where the section starts. Only for sections.
        pub start: Option<SectionStart>,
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
            start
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

    /// The margins in twips.
    pub fn margins(&self) -> Sides<i32> {
        let m = self
            .margin
            .unwrap_or_else(|| Sides::all(Size(Length::mm(25.0))));
        Sides {
            left: m.left.0.twips(),
            top: m.top.0.twips(),
            right: m.right.0.twips(),
            bottom: m.bottom.0.twips(),
        }
    }

    /// The width of the text area in twips.
    pub fn text_width(&self) -> i32 {
        let (w, _) = self.size();
        let m = self.margins();
        let gutter = self.gutter.map_or(0, |g| g.0.twips());
        (w - m.left - m.right - gutter).max(720)
    }

    /// The width of one text column in twips.
    pub fn column_width(&self) -> i32 {
        let n = i32::from(self.columns.unwrap_or(1).max(1));
        let gap = self
            .column_gutter
            .map_or(Length::mm(12.5).twips(), |g| g.0.twips());
        ((self.text_width() - gap * (n - 1)) / n).max(720)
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
        if let Some(n) = self.columns {
            if !(1..=45).contains(&n) {
                cx.key("columns", |cx| cx.error("a page has 1 to 45 columns", None));
            } else if self.text_width() < i32::from(n) * 720 {
                cx.key("columns", |cx| {
                    cx.error("the columns would be narrower than half an inch", None);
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
    /// columns, headers and footers. Only at the top level of the content.
    pub struct Section {
        /// The page setup. What is left out is taken from the document.
        pub page: PageSetup,
        /// The content of the section.
        pub content: Content,
    }
    required(content)
}

// ---------------------------------------------------------------------------
// Decoding blocks
// ---------------------------------------------------------------------------

fn par_of(text: Inline) -> Block {
    Block::Par(Par {
        text,
        ..Par::default()
    })
}

fn decode_block_object(map: &Map<String, Value>, cx: &mut Cx) -> Option<Block> {
    let tag = tag_of(map, BLOCK_ALIASES, cx)?;
    if !is_block_tag(&tag) {
        // An inline element where a block is expected is a paragraph of its own.
        let inline_tag = INLINE_ALIASES
            .iter()
            .find(|(a, _)| *a == tag)
            .map_or(tag.as_str(), |(_, to)| *to);
        if is_inline_tag(inline_tag) {
            return decode_inline_object(map, cx).map(|n| par_of(Inline(vec![n])));
        }
        unknown_element(&tag, false, cx);
        return None;
    }
    if !cx.count_element() {
        return None;
    }
    let skip = &["type"];
    Some(match tag.as_str() {
        "paragraph" => {
            let p: Par = decode_map(map, cx, skip);
            check_par_props(&p.par, cx);
            Block::Par(p)
        }
        "heading" => {
            let h: Heading = decode_map(map, cx, skip);
            if !(1..=9).contains(&h.level) {
                cx.key("level", |cx| {
                    cx.error("the level of a heading is a number from 1 to 9", None);
                });
                return None;
            }
            check_par_props(&h.par, cx);
            Block::Heading(h)
        }
        "list" => {
            let l: List = decode_map(map, cx, skip);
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
            Block::List(l)
        }
        "enum" => {
            let e: Enum = decode_map(map, cx, skip);
            if let Err(msg) = crate::numbering::Pattern::parse(&e.numbering) {
                cx.key("numbering", |cx| {
                    cx.error_hint(
                        msg,
                        "write a pattern such as \"1.\", \"a)\", \"(i)\" or \"1.1\"",
                    );
                });
            }
            if e.start > 32767 {
                cx.key("start", |cx| {
                    cx.error("a list starts at 32767 at most", None)
                });
            }
            Block::Enum(e)
        }
        "table" => {
            let t: Table = decode_map(map, cx, skip);
            t.check(cx);
            Block::Table(Box::new(t))
        }
        "pagebreak" => {
            decode_map::<Empty>(map, cx, skip);
            Block::Pagebreak
        }
        "colbreak" => {
            decode_map::<Empty>(map, cx, skip);
            Block::Colbreak
        }
        "section" => {
            // Sections are entries of the content of the document itself.
            let path = cx.pointer();
            let top = path
                .strip_prefix("/content/")
                .is_some_and(|rest| !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit()));
            if !top {
                cx.error(
                    "a section stands at the top level of the content",
                    Some("move it out of the element it is in".into()),
                );
                return None;
            }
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
            Block::Section(Box::new(s))
        }
        "toc" => {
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
            if !(1..=9).contains(&t.depth) {
                cx.key("depth", |cx| {
                    cx.error("a table of contents lists 1 to 9 levels", None);
                });
            }
            Block::Toc(t)
        }
        "quote" => Block::Quote(decode_map(map, cx, skip)),
        "code" => {
            let c: Code = decode_map(map, cx, skip);
            check_par_props(&c.par, cx);
            Block::Code(c)
        }
        "divider" => Block::Divider(decode_map(map, cx, skip)),
        "space" => Block::Space(decode_map(map, cx, skip)),
        _ => return None,
    })
}

impl PageSetup {
    /// Checks a setup that may still take values from the document.
    fn check_partial(&self, cx: &mut Cx) {
        if let Some(n) = self.columns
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
            if !cx.count_element() {
                return None;
            }
            Inline::decode(v, cx).map(par_of)
        }
        Value::Object(map) => cx.nested(|cx| decode_block_object(map, cx)),
        _ => {
            cx.expected("an element", v);
            None
        }
    }
}

impl Decode for Content {
    fn decode(v: &Value, cx: &mut Cx) -> Option<Self> {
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
                        out.push(n);
                    }
                }
                Some(Self(out))
            }
            _ => decode_block(v, cx).map(|n| Self(vec![n])),
        }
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

fn block_schema(defs: &mut Defs) -> Value {
    defs.named("Block", |defs| {
        let mut options = Vec::new();
        for (tag, doc) in BLOCK_ELEMENTS {
            let body = match *tag {
                "paragraph" => Par::schema(defs),
                "heading" => Heading::schema(defs),
                "list" => List::schema(defs),
                "enum" => Enum::schema(defs),
                "table" => Table::schema(defs),
                "section" => Section::schema(defs),
                "toc" => Toc::schema(defs),
                "quote" => Quote::schema(defs),
                "code" => Code::schema(defs),
                "divider" => Divider::schema(defs),
                "space" => Space::schema(defs),
                _ => Empty::schema(defs),
            };
            options.push(element_schema(tag, doc, body));
        }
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
    }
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
    }
    flatten(props: TextProps, par: ParProps)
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

object! {
    /// A document.
    pub struct Document {
        /// The version of the format. Must be 1.
        pub hieratic: u32,
        /// Information about the document.
        pub info: Info,
        /// The page setup.
        pub page: PageSetup,
        /// The colours and fonts of the theme.
        pub theme: Theme,
        /// Styles by name.
        pub styles: BTreeMap<String, Style>,
        /// The content.
        pub content: Content,
    }
    flatten(props: TextProps, par: ParProps)
    required(hieratic, content)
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
        let doc: Self = decode_map(map, cx, &[]);
        if map.contains_key("hieratic") && doc.hieratic != FORMAT_VERSION {
            cx.key("hieratic", |cx| {
                cx.error(
                    format!("this build reads version {FORMAT_VERSION} of the format"),
                    Some(format!("write \"hieratic\": {FORMAT_VERSION}")),
                );
            });
        }
        cx.key("info", |cx| check_info(&doc.info, cx));
        cx.key("page", |cx| doc.page.check(cx));
        cx.key("theme", |cx| doc.theme.check(cx));
        check_par_props(&doc.par, cx);
        cx.key("styles", |cx| doc.check_styles(cx));
        cx.key("content", |cx| doc.check_sections(cx));
        cx.check_refs();
        Some(doc)
    }

    fn check_styles(&self, cx: &mut Cx) {
        if self.styles.len() > MAX_STYLES {
            cx.error(
                format!("a document defines at most {MAX_STYLES} styles"),
                None,
            );
            return;
        }
        let names: Vec<&str> = self
            .styles
            .keys()
            .map(String::as_str)
            .chain(BUILTIN_STYLES.iter().map(|(k, ..)| *k))
            .collect();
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
                if let Some(pattern) = &style.numbering
                    && let Err(msg) = crate::numbering::Pattern::parse(pattern) {
                        cx.key("numbering", |cx| {
                            cx.error_hint(msg, "write a pattern such as \"1.1\" or \"1.a)\"");
                        });
                    }
                for (key, target) in [("extends", &style.extends), ("next", &style.next)] {
                    let Some(target) = target else { continue };
                    let target = if target == "paragraph" { "normal" } else { target };
                    if !names.contains(&target) {
                        cx.key(key, |cx| {
                            cx.error(
                                format!("there is no style named \"{}\"", shorten(target)),
                                suggest(target, &names),
                            );
                        });
                    }
                }
                check_par_props(&style.par, cx);
                // A chain of "extends" must end.
                let mut seen = vec![name.as_str()];
                let mut at = style.extends.as_deref();
                while let Some(base) = at {
                    if seen.contains(&base) {
                        cx.key("extends", |cx| {
                            cx.error(
                                "the style extends itself by way of other styles",
                                Some("break the circle".into()),
                            );
                        });
                        break;
                    }
                    seen.push(base);
                    at = self.styles.get(base).and_then(|s| s.extends.as_deref());
                }
            });
        }
    }

    fn check_sections(&self, cx: &mut Cx) {
        for (i, block) in self.content.0.iter().enumerate() {
            if let Block::Section(s) = block {
                cx.index(i, |cx| {
                    cx.key("page", |cx| self.page.merged(&s.page).check(cx))
                });
            }
        }
    }

    /// The JSON Schema of a document.
    pub fn json_schema() -> Value {
        let mut defs = Defs::default();
        let root = object_schema::<Self>(&mut defs, "A document for Hieratic.");
        json!({
            "$schema": "https://json-schema.org/draft/2020-12/schema",
            "title": "Hieratic document",
            "description": "A Word document described as data. Version 1 of the format.",
            "allOf": [root],
            "$defs": Value::Object(defs.into_map())
        })
    }
}
