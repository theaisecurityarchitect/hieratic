//! The finer looks of text: the shape of digits, ligatures, the width and the
//! outline of letters, colours that go over into others, and lines and
//! highlights that say how they look.

use serde_json::{Value, json};

use crate::decode::{Cx, Decode, Defs, decode_map, shorten};
use crate::model::{TextProps, Theme};
use crate::shape::{Fill, Gradient, GradientKind};
use crate::values::{Color, Dash, Length, Line, Size, Stroke};
use crate::xml::Xml;
use crate::{keyword, object};

/// The namespace of what Word 2010 added.
const W14: &str = "http://schemas.microsoft.com/office/word/2010/wordml";

keyword! {
    /// The shape of digits.
    pub enum NumberType {
        /// All as high as capital letters.
        Lining = "lining",
        /// With parts above and below the line, like small letters.
        OldStyle = "old_style" | "oldstyle",
    }
}

keyword! {
    /// The width of digits.
    pub enum NumberWidth {
        /// Each as wide as it needs.
        Proportional = "proportional",
        /// All equally wide, for columns of numbers.
        Tabular = "tabular",
    }
}

/// Features of a font, as Word knows them.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Features {
    /// The stylistic sets, from 1 to 20.
    pub sets: Vec<u8>,
    /// Letters that change with what stands beside them.
    pub contextual: Option<bool>,
    /// Ligatures: usual, contextual, rare and historical ones.
    pub ligatures: [Option<bool>; 4],
}

impl Decode for Features {
    fn decode(v: &Value, cx: &mut Cx) -> Option<Self> {
        let mut out = Self::default();
        let mut set = |tag: &str, value: &Value, cx: &mut Cx| {
            let on = match value {
                Value::Bool(b) => *b,
                Value::Number(n) => n.as_u64() != Some(0),
                _ => {
                    cx.expected("true, false or a number", value);
                    return;
                }
            };
            let number = tag.strip_prefix("ss").and_then(|n| n.parse::<u8>().ok());
            match (tag, number) {
                (_, Some(n @ 1..=20)) if tag.len() == 4 => {
                    if on && !out.sets.contains(&n) {
                        out.sets.push(n);
                    }
                }
                ("calt", _) => out.contextual = Some(on),
                ("liga", _) => out.ligatures[0] = Some(on),
                ("clig", _) => out.ligatures[1] = Some(on),
                ("dlig", _) => out.ligatures[2] = Some(on),
                ("hlig", _) => out.ligatures[3] = Some(on),
                _ => cx.warn(
                    format!("has no effect: Word cannot switch the feature \"{}\"", shorten(tag)),
                    Some("it knows ss01 to ss20, calt, liga, clig, dlig and hlig; digits have \"number_type\" and \"number_width\"".into()),
                ),
            }
        };
        match v {
            Value::Object(map) if map.len() <= 64 => {
                for (tag, value) in map {
                    cx.key(tag, |cx| set(tag, value, cx));
                }
            }
            Value::Array(list) if list.len() <= 64 => {
                for (i, tag) in list.iter().enumerate() {
                    cx.index(i, |cx| match tag {
                        Value::String(tag) => set(tag, &Value::Bool(true), cx),
                        _ => cx.expected("the name of a feature such as \"ss01\"", tag),
                    });
                }
            }
            _ => {
                cx.expected("features such as {\"ss01\": 1}", v);
                return None;
            }
        }
        out.sets.sort_unstable();
        Some(out)
    }

    fn schema(_: &mut Defs) -> Value {
        json!({
            "description": "Features of the font by their tags, such as {\"ss01\": 1}. Word knows ss01 to ss20, calt, liga, clig, dlig and hlig.",
            "type": ["object", "array"]
        })
    }
}

/// How wide letters are drawn, in per cent of their own width.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FontWidth(pub u16);

impl Decode for FontWidth {
    fn decode(v: &Value, cx: &mut Cx) -> Option<Self> {
        let number = match v {
            Value::Number(n) => n.as_f64().map(|n| n * 100.0),
            Value::String(s) => s
                .trim()
                .strip_suffix('%')
                .and_then(|p| p.trim().parse().ok()),
            _ => None,
        };
        match number {
            Some(n) if (1.0..=600.0).contains(&n) => Some(Self(n.round() as u16)),
            _ => {
                cx.error_hint(
                    "the width of letters is a share of their own, from 1% to 600%",
                    "write for example \"90%\"",
                );
                None
            }
        }
    }

    fn schema(_: &mut Defs) -> Value {
        json!({ "type": ["string", "number"] })
    }
}

object! {
    /// The finer looks of text.
    pub struct Finer {
        /// The shape of digits: "lining" or "old_style", where the font has both.
        pub number_type: Option<NumberType>,
        /// The width of digits: "proportional" or "tabular", where the font has both.
        pub number_width: Option<NumberWidth>,
        /// Whether pairs of letters move closer where that looks better.
        pub kerning: Option<bool>,
        /// Whether letters such as "fi" are joined where the font can.
        pub ligatures: Option<bool>,
        /// Features of the font by their tags, such as {"ss01": 1}.
        pub features: Option<Features>,
        /// How wide the letters are drawn: "90%" is narrower. Word stretches the letters of the font.
        pub font_width: Option<FontWidth>,
        /// An outline around the letters.
        pub text_stroke: Option<Stroke>,
        /// A line over the text: true, or an object with its stroke. Word draws it as a small formula around each word.
        pub overline: Option<Overline>,
        /// The width of the space between words: a share of the usual one such as "150%", or a length that is added to it.
        pub word_spacing: Option<WordSpacing>,
    }
}

impl Finer {
    /// These properties with those of `over` on top.
    pub fn merged(&self, over: &Self) -> Self {
        macro_rules! pick {
            ($($f:ident),*) => { Self { $($f: over.$f.clone().or_else(|| self.$f.clone()),)* } };
        }
        pick!(
            number_type,
            number_width,
            kerning,
            ligatures,
            features,
            font_width,
            text_stroke,
            overline,
            word_spacing
        )
    }
}

/// The most colours Word draws text with.
const MOST: usize = 10;

/// Colours that go over into each other, in letters.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Blend {
    /// The colours and where they stand, in per cent.
    stops: [(Color, u8); MOST],
    count: u8,
    /// Degrees, clockwise.
    angle: u16,
    radial: bool,
}

/// The colour of text: one, or several that go over into each other.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ink {
    /// The colour, or the first of them.
    pub flat: Color,
    /// All of them.
    pub blend: Option<Blend>,
}

impl From<Color> for Ink {
    fn from(flat: Color) -> Self {
        Self { flat, blend: None }
    }
}

/// Colours that Word can hold in letters: where colours between others were
/// written out for an even change, some are left out again.
fn few(mut all: Vec<(f64, Color)>) -> Vec<(f64, Color)> {
    while all.len() > MOST {
        // The colour that is missed least: between two others, and nearest
        // to them.
        let inner = (1..all.len() - 1).filter(|i| {
            let (a, b, c) = (all[i - 1].0, all[*i].0, all[i + 1].0);
            b > a && c > b
        });
        let Some(i) = inner.min_by(|i, j| {
            let room = |i: usize| all[i + 1].0 - all[i - 1].0;
            room(*i).total_cmp(&room(*j))
        }) else {
            break;
        };
        all.remove(i);
    }
    all
}

impl Decode for Ink {
    fn decode(v: &Value, cx: &mut Cx) -> Option<Self> {
        if !v.is_object() {
            return Color::decode(v, cx).map(Self::from);
        }
        if v.get("pattern").is_some() || v.get("tile").is_some() {
            // Word has no patterns in letters; one colour is taken.
            return Color::decode(v, cx).map(Self::from);
        }
        if v.get("gradient").is_none() {
            cx.error_hint(
                "text has a colour or a gradient",
                "write \"#1f5fa8\", or {\"gradient\": \"linear\", \"stops\": [\"navy\", \"teal\"]}",
            );
            return None;
        }
        let before = cx.problem_count();
        let Fill::Gradient(gradient) = Fill::decode(v, cx)? else {
            return None;
        };
        if gradient.gradient == GradientKind::Conic || !gradient.is_usual() {
            cx.warn(
                "Word draws gradients in letters along a line or from the middle",
                None,
            );
        }
        let placed = if gradient.mixes() || gradient.repeat > 1 {
            if gradient.mixes()
                && gradient
                    .stops
                    .iter()
                    .any(|s| !matches!(s.color, Color::Rgb(..)))
            {
                cx.error_hint(
                    "\"steps\" and \"space\" in letters need colours that do not follow the theme",
                    "write the colours as \"#rrggbb\"",
                );
            }
            few(gradient.colors(&Theme::default()))
        } else {
            gradient.places()
        };
        if placed.len() > MOST {
            cx.key("stops", |cx| {
                cx.error(format!("text takes at most {MOST} colours"), None);
            });
        }
        if cx.problem_count() > before {
            return None;
        }
        let mut stops = [(Color::Auto, 0); MOST];
        for (to, (at, color)) in stops.iter_mut().zip(&placed) {
            *to = (*color, (at * 100.0).round().clamp(0.0, 100.0) as u8);
        }
        Some(Self {
            flat: placed.first()?.1,
            blend: Some(Blend {
                stops,
                count: placed.len() as u8,
                angle: gradient.angle.rem_euclid(360.0) as u16,
                radial: gradient.gradient == GradientKind::Radial,
            }),
        })
    }

    fn schema(defs: &mut Defs) -> Value {
        json!({ "anyOf": [Color::schema(defs), Gradient::schema(defs)] })
    }
}

/// An underline: which, and its colour if that is not the colour of the text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Underline {
    /// The Word name of its kind. Nothing switches it off.
    pub kind: Option<&'static str>,
    /// Its colour.
    pub color: Option<Color>,
}

impl Underline {
    /// One plain line, or none.
    pub fn plain(on: bool) -> Self {
        Self {
            kind: on.then_some("single"),
            color: None,
        }
    }
}

const UNDERLINES: &[(&str, &str)] = &[
    ("single", "single"),
    ("solid", "single"),
    ("double", "double"),
    ("dotted", "dotted"),
    ("dashed", "dash"),
    ("dash_dotted", "dotDash"),
    ("thick", "thick"),
    ("wavy", "wave"),
    ("words", "words"),
];

/// What Word does not know. It is said in a warning.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ignored;

impl Decode for Ignored {
    fn decode(_: &Value, _: &mut Cx) -> Option<Self> {
        Some(Self)
    }

    fn schema(_: &mut Defs) -> Value {
        json!({})
    }
}

object! {
    /// How a line at text looks. Word decides where it stands.
    pub struct TextLine {
        /// The line.
        pub stroke: Stroke,
        /// Its distance from the letters. Without effect in Word.
        pub offset: Option<Size>,
        /// How far it reaches beyond the text. Without effect in Word.
        pub extent: Option<Ignored>,
        /// Whether it leaves gaps where letters cross it. Without effect in Word.
        pub evade: Option<bool>,
        /// Whether it lies behind the letters. Without effect in Word.
        pub background: Option<bool>,
    }
}

/// Says which properties of a line or a highlight Word does not know.
fn without_effect(v: &Value, keys: &[&str], why: &str, cx: &mut Cx) {
    for (key, value) in v.as_object().into_iter().flatten() {
        if keys.contains(&key.replace('-', "_").as_str()) && !value.is_null() {
            cx.key(key, |cx| cx.warn(format!("has no effect: {why}"), None));
        }
    }
}

impl TextLine {
    fn read(v: &Value, cx: &mut Cx) -> Option<Self> {
        let Value::Object(map) = v else { return None };
        let before = cx.problem_count();
        let line: Self = decode_map(map, cx, &[]);
        without_effect(
            v,
            &["offset", "extent", "evade", "background"],
            "Word sets the place of a line at text by itself",
            cx,
        );
        (cx.problem_count() == before).then_some(line)
    }
}

impl Decode for Underline {
    fn decode(v: &Value, cx: &mut Cx) -> Option<Self> {
        match v {
            Value::Bool(on) => Some(Self::plain(*on)),
            Value::Null => Some(Self::plain(false)),
            Value::String(s) => {
                let t = s.trim().to_ascii_lowercase().replace('-', "_");
                if t == "none" {
                    return Some(Self::plain(false));
                }
                if let Some((_, w)) = UNDERLINES.iter().find(|(n, _)| *n == t) {
                    return Some(Self {
                        kind: Some(w),
                        color: None,
                    });
                }
                let names: Vec<&str> = UNDERLINES.iter().map(|(n, _)| *n).collect();
                cx.error(
                    format!("\"{}\" is not a kind of underline", shorten(s)),
                    crate::decode::suggest(&t, &names),
                );
                None
            }
            Value::Object(_) => Some(match TextLine::read(v, cx)?.stroke {
                Stroke::Unset => Self::plain(true),
                Stroke::None => Self::plain(false),
                Stroke::Line(line) => {
                    let thick = line.thickness.is_some_and(|t| t.0.0 >= 1.25);
                    Self {
                        kind: Some(match (line.dash.plain(), thick) {
                            (Dash::Solid, false) => "single",
                            (Dash::Solid, true) | (Dash::Thick, _) => "thick",
                            (Dash::Dotted, false) => "dotted",
                            (Dash::Dotted, true) => "dottedHeavy",
                            (Dash::Dashed, false) => "dash",
                            (Dash::Dashed, true) => "dashedHeavy",
                            (Dash::DashDotted, false) => "dotDash",
                            (Dash::DashDotted, true) => "dashDotHeavy",
                            (Dash::Double | Dash::Triple, _) => "double",
                            (Dash::Wavy, false) => "wave",
                            (Dash::Wavy, true) => "wavyHeavy",
                            // Said plainly, the other ones are among these.
                            (_, _) => "single",
                        }),
                        color: line.paint,
                    }
                }
            }),
            _ => {
                cx.expected("true, false or a kind of underline", v);
                None
            }
        }
    }

    fn schema(defs: &mut Defs) -> Value {
        json!({
            "description": "An underline: true, false, or single, double, dotted, dashed, dash_dotted, thick, wavy, words, or an object with its stroke.",
            "anyOf": [{ "type": "boolean" }, { "type": "string" }, TextLine::schema(defs)]
        })
    }
}

/// A line through text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Strike(pub bool);

impl Decode for Strike {
    fn decode(v: &Value, cx: &mut Cx) -> Option<Self> {
        match v {
            Value::Bool(on) => Some(Self(*on)),
            Value::Null => Some(Self(false)),
            Value::Object(_) => match TextLine::read(v, cx)?.stroke {
                Stroke::Unset => Some(Self(true)),
                Stroke::None => Some(Self(false)),
                Stroke::Line(line) => {
                    if line != Line::default() {
                        cx.key("stroke", |cx| {
                            cx.warn(
                                "has no effect: in Word a line through text is thin and has the colour of the text",
                                None,
                            );
                        });
                    }
                    Some(Self(true))
                }
            },
            _ => {
                cx.expected("true or false", v);
                None
            }
        }
    }

    fn schema(defs: &mut Defs) -> Value {
        json!({ "anyOf": [{ "type": "boolean" }, TextLine::schema(defs)] })
    }
}

/// A line over text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Overline(pub bool);

impl Decode for Overline {
    fn decode(v: &Value, cx: &mut Cx) -> Option<Self> {
        Strike::decode(v, cx).map(|s| Self(s.0))
    }

    fn schema(defs: &mut Defs) -> Value {
        Strike::schema(defs)
    }
}

/// The room between words.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WordSpacing {
    /// A share of the usual room.
    pub share: f64,
    /// What is added, in points.
    pub more: f64,
    /// What a space has in points where nothing else is known.
    space: f64,
}

/// How wide a space is, in heights of the letters: so in most fonts.
const SPACE: f64 = 0.25;

impl WordSpacing {
    /// What each space gets more than usual, in points.
    pub(crate) fn extra(&self, size: Option<f64>) -> f64 {
        let space = size.map_or(self.space, |s| s * SPACE);
        let extra = (self.share - 1.0) * space + self.more;
        // It never goes back over the letters.
        extra.clamp(-space, 1000.0)
    }
}

impl Decode for WordSpacing {
    fn decode(v: &Value, cx: &mut Cx) -> Option<Self> {
        let space = cx.em * SPACE;
        let length = |more: f64| Self {
            share: 1.0,
            more,
            space,
        };
        let Value::String(s) = v else {
            return Length::decode(v, cx).map(|l| length(l.0));
        };
        let Some((share, rest)) = s.split_once('%') else {
            return Length::decode(v, cx).map(|l| length(l.0));
        };
        let share = share.trim().parse::<f64>().ok();
        let share = share.filter(|s| (0.0..=1000.0).contains(s));
        let rest = rest.replace(' ', "");
        let more = if rest.is_empty() {
            Some(0.0)
        } else if rest.starts_with(['+', '-']) {
            Length::decode(&Value::String(rest.trim_start_matches('+').into()), cx).map(|l| l.0)
        } else {
            None
        };
        let Some((share, more)) = share.zip(more) else {
            cx.error_hint(
                format!("\"{}\" is not a width of a space", shorten(s)),
                "write a share from 0% to 1000% such as \"150%\", or a length such as \"2pt\"",
            );
            return None;
        };
        Some(Self {
            share: share / 100.0,
            more,
            space,
        })
    }

    fn schema(_: &mut Defs) -> Value {
        json!({ "type": ["string", "number"] })
    }
}

object! {
    /// A highlight behind text, with a line around it. Word draws it with
    /// square corners, as high as the line.
    pub struct HighlightSpec {
        /// The colour behind the text.
        pub fill: Option<Color>,
        /// A line around the text.
        pub stroke: Stroke,
        /// Round corners. Without effect in Word.
        pub radius: Option<Ignored>,
        /// How far it reaches beyond the text. Without effect in Word.
        pub extent: Option<Ignored>,
        /// Where it begins at the top. Without effect in Word.
        pub top_edge: Option<Ignored>,
        /// Where it ends at the bottom. Without effect in Word.
        pub bottom_edge: Option<Ignored>,
    }
}

/// A highlight behind text: one of Word's marker colours, any colour as
/// shading, or a frame around the text.
#[derive(Debug, Clone, PartialEq)]
pub enum Highlight {
    /// Switched off.
    None,
    /// One of the sixteen marker colours of Word, by its Word name.
    Marker(&'static str),
    /// Any other colour, written as shading behind the text.
    Shade(Color),
    /// A line around the text, and perhaps a colour behind it.
    Framed(Option<Color>, Line),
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
            Value::Object(map) => {
                let before = cx.problem_count();
                let spec: HighlightSpec = decode_map(map, cx, &[]);
                without_effect(
                    v,
                    &["radius", "extent", "top_edge", "bottom_edge"],
                    "Word draws a highlight with square corners, as high as the line",
                    cx,
                );
                if cx.problem_count() > before {
                    return None;
                }
                Some(match (spec.fill, spec.stroke) {
                    (fill, Stroke::Line(line)) => Self::Framed(fill, line),
                    (Some(fill), _) => Self::Shade(fill),
                    (None, _) => Self::Marker("yellow"),
                })
            }
            _ => {
                cx.expected("true, false or a colour", v);
                None
            }
        }
    }

    fn schema(defs: &mut Defs) -> Value {
        json!({
            "description": "A highlight: true (yellow), false, a marker colour of Word (yellow, green, cyan, magenta, blue, red, dark_blue, dark_cyan, dark_green, dark_magenta, dark_red, dark_yellow, dark_gray, light_gray), any colour such as \"#ffe9a8\", or an object with fill and stroke.",
            "anyOf": [{ "type": "boolean" }, { "type": "string" }, HighlightSpec::schema(defs)]
        })
    }
}

/// Why Word lacks a property of text that the sibling for PDF knows.
pub(crate) fn unknown_to_word(key: &str) -> Option<&'static str> {
    Some(match key {
        "justification_limits" => "Word sets the room between words by itself",
        "costs" | "linebreaks" => {
            "Word breaks lines by its own rules; \"hyphenate\" and \"widow_control\" are there"
        }
        "cjk_latin_spacing" | "overhang" => "Word decides this by the language of the text",
        "variations" => "Word shows the named styles of a font only",
        "pdf" => "it is about PDF files, which Word writes by its own settings",
        "top_edge" | "bottom_edge" => "Word measures a line by its font; see \"line_spacing\"",
        _ => return None,
    })
}

/// Writes what Word 2010 added to the looks of text. It stands after all
/// older properties. The names are declared on the spot, since styles and
/// lists of a template may not know them.
pub(crate) fn write(x: &mut Xml, p: &TextProps, theme: &Theme) {
    let f = &p.finer;
    let ns = ("xmlns:w14", W14);
    let color = |x: &mut Xml, c: Color| {
        let hex = match c {
            Color::Auto => "000000".to_owned(),
            c => c.hex_string(theme),
        };
        x.empty("w14:srgbClr", &[("w14:val", &hex)]);
    };
    match &f.text_stroke {
        Some(Stroke::Line(line)) => {
            let w = line
                .thickness
                .map_or(6350, |t| t.0.emu())
                .clamp(1, 1_000_000);
            x.open(
                "w14:textOutline",
                &[
                    ns,
                    ("w14:w", &w.to_string()),
                    ("w14:cap", "flat"),
                    ("w14:cmpd", "sng"),
                    ("w14:algn", "ctr"),
                ],
            );
            x.open("w14:solidFill", &[]);
            color(x, line.paint.unwrap_or_default());
            x.close("w14:solidFill");
            let dash = match line.dash.plain() {
                Dash::Dotted => "sysDot",
                Dash::Dashed => "dash",
                Dash::DashDotted => "dashDot",
                _ => "solid",
            };
            x.empty("w14:prstDash", &[("w14:val", dash)]);
            x.empty("w14:round", &[]).close("w14:textOutline");
        }
        Some(Stroke::None) => {
            x.open("w14:textOutline", &[ns])
                .empty("w14:noFill", &[])
                .close("w14:textOutline");
        }
        _ => {}
    }
    match p.color {
        Some(Ink { blend: Some(b), .. }) => {
            x.open("w14:textFill", &[ns]).open("w14:gradFill", &[]);
            x.open("w14:gsLst", &[]);
            for (c, at) in &b.stops[..usize::from(b.count)] {
                x.open(
                    "w14:gs",
                    &[("w14:pos", &(u32::from(*at) * 1000).to_string())],
                );
                color(x, *c);
                x.close("w14:gs");
            }
            x.close("w14:gsLst");
            if b.radial {
                x.open("w14:path", &[("w14:path", "circle")]);
                let half = ["w14:l", "w14:t", "w14:r", "w14:b"].map(|s| (s, "50000"));
                x.empty("w14:fillToRect", &half).close("w14:path");
            } else {
                let angle = (u32::from(b.angle) * 60_000).to_string();
                x.empty("w14:lin", &[("w14:ang", &angle), ("w14:scaled", "0")]);
            }
            x.close("w14:gradFill").close("w14:textFill");
        }
        Some(Ink { flat, .. }) if theme.inks.blended && flat != Color::Auto => {
            x.open("w14:textFill", &[ns]).open("w14:solidFill", &[]);
            color(x, flat);
            x.close("w14:solidFill").close("w14:textFill");
        }
        _ => {}
    }
    let features = f.features.clone().unwrap_or_default();
    if f.ligatures.is_some() || features.ligatures.iter().any(Option::is_some) {
        let [usual, contextual, rare, historical] = features.ligatures;
        let on = f.ligatures.unwrap_or(false);
        let mut name = String::new();
        for (word, there) in [
            ("standard", usual.unwrap_or(on)),
            ("contextual", contextual.unwrap_or(on)),
            ("historical", historical.unwrap_or(false)),
            ("discretional", rare.unwrap_or(false)),
        ] {
            if there && name.is_empty() {
                name.push_str(word);
            } else if there {
                name.push_str(&word[..1].to_ascii_uppercase());
                name.push_str(&word[1..]);
            }
        }
        let name = match name.as_str() {
            "" => "none",
            "standardContextualHistoricalDiscretional" => "all",
            n => n,
        };
        x.empty("w14:ligatures", &[ns, ("w14:val", name)]);
    }
    if let Some(n) = f.number_type {
        let word = match n {
            NumberType::Lining => "lining",
            NumberType::OldStyle => "oldStyle",
        };
        x.empty("w14:numForm", &[ns, ("w14:val", word)]);
    }
    if let Some(n) = f.number_width {
        x.empty("w14:numSpacing", &[ns, ("w14:val", n.word())]);
    }
    if !features.sets.is_empty() {
        x.open("w14:stylisticSets", &[ns]);
        for n in &features.sets {
            x.empty("w14:styleSet", &[("w14:id", &n.to_string())]);
        }
        x.close("w14:stylisticSets");
    }
    if let Some(on) = features.contextual {
        x.empty(
            "w14:cntxtAlts",
            &[ns, ("w14:val", if on { "1" } else { "0" })],
        );
    }
}
