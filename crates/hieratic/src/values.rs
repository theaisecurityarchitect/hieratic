//! Small values used all over the model: lengths, colours, alignment, sides
//! and lines.

use serde_json::{Value, json};

use crate::decode::{Cx, Decode, Defs, Object, decode_map, shorten, suggest};
use crate::{keyword, object};

/// The longest length accepted, in points. Word itself stops at 22 inches
/// (1584 pt) for a page; nothing in a document needs more.
pub const MAX_LENGTH_PT: f64 = 1584.0;

const LENGTH_HINT: &str =
    "write a number of points or a string such as \"12pt\", \"2.5cm\", \"10mm\" or \"1in\"";

/// A length. Stored in points.
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd, Default)]
pub struct Length(pub f64);

impl Length {
    /// Zero.
    pub const ZERO: Self = Self(0.0);

    /// A length in points.
    pub const fn pt(v: f64) -> Self {
        Self(v)
    }

    /// A length in millimetres.
    pub fn mm(v: f64) -> Self {
        Self(v * 72.0 / 25.4)
    }

    /// Twentieths of a point, the unit of most Word measures.
    pub fn twips(self) -> i32 {
        (self.0 * 20.0).round() as i32
    }

    /// Half points, the unit of font sizes.
    pub fn half_points(self) -> i32 {
        (self.0 * 2.0).round() as i32
    }

    /// Eighths of a point, the unit of line widths.
    pub fn eighths(self) -> i32 {
        (self.0 * 8.0).round() as i32
    }

    /// English Metric Units, the unit of drawings: 12700 to the point.
    pub fn emu(self) -> i64 {
        (self.0 * 12700.0).round() as i64
    }

    /// Reads a length such as `1.2em`, where `em` is the size of the text
    /// around, as far as the document says it.
    fn relative(s: &str, em: f64) -> Option<Result<Self, String>> {
        let number = s.trim().strip_suffix("em")?.trim();
        // It was checked to be a number, and a point is the usual unit.
        let plain = number.ends_with(|c: char| c.is_ascii_digit() || c == '.');
        plain.then(|| {
            let length = Self::parse(number)?;
            let v = length.0 * em;
            if v.abs() > MAX_LENGTH_PT {
                return Err(format!(
                    "the length is too large; the most is {MAX_LENGTH_PT} pt (22 in)"
                ));
            }
            Ok(Self(v))
        })
    }

    /// Parses a length such as `12pt`, `2.5cm` or `-3mm`.
    pub fn parse(s: &str) -> Result<Self, String> {
        let t = s.trim();
        let split = t
            .find(|c: char| !(c.is_ascii_digit() || matches!(c, '.' | '-' | '+')))
            .unwrap_or(t.len());
        let (num, unit) = t.split_at(split);
        let unit = unit.trim().to_ascii_lowercase();
        if num.is_empty() || num.len() > 24 {
            return Err(format!("\"{}\" is not a length", shorten(s)));
        }
        let v: f64 = num
            .parse()
            .map_err(|_| format!("\"{}\" is not a length", shorten(s)))?;
        let pt = match unit.as_str() {
            "" | "pt" => v,
            "mm" => v * 72.0 / 25.4,
            "cm" => v * 72.0 / 2.54,
            "in" => v * 72.0,
            "px" => v * 0.75,
            "em" | "%" | "fr" => {
                return Err(format!(
                    "the unit \"{unit}\" cannot be used for this length; Word needs a fixed measure"
                ));
            }
            _ => return Err(format!("\"{}\" is not a unit of length", shorten(&unit))),
        };
        if !pt.is_finite() || pt.abs() > MAX_LENGTH_PT {
            return Err(format!(
                "the length is too large; the most is {MAX_LENGTH_PT} pt (22 in)"
            ));
        }
        Ok(Self(pt))
    }
}

impl Decode for Length {
    fn decode(v: &Value, cx: &mut Cx) -> Option<Self> {
        match v {
            Value::Number(n) => match n.as_f64() {
                Some(f) if f.is_finite() && f.abs() <= MAX_LENGTH_PT => Some(Self(f)),
                _ => {
                    cx.error(
                        format!("the length is too large; the most is {MAX_LENGTH_PT} pt (22 in)"),
                        None,
                    );
                    None
                }
            },
            Value::String(s) => match Self::relative(s, cx.em).unwrap_or_else(|| Self::parse(s)) {
                Ok(l) => Some(l),
                Err(e) => {
                    cx.error_hint(e, LENGTH_HINT);
                    None
                }
            },
            _ => {
                cx.expected("a length", v);
                None
            }
        }
    }

    fn schema(defs: &mut Defs) -> Value {
        defs.named("Length", |_| {
            json!({
                "description": "A length: a number of points, or a string with a unit: pt, mm, cm, in, px, or em for the size of the text.",
                "anyOf": [{ "type": "number" }, { "type": "string" }]
            })
        })
    }
}

/// A length that may not be negative.
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd, Default)]
pub struct Size(pub Length);

impl Decode for Size {
    fn decode(v: &Value, cx: &mut Cx) -> Option<Self> {
        let l = Length::decode(v, cx)?;
        if l.0 < 0.0 {
            cx.error("this length cannot be negative", None);
            return None;
        }
        Some(Self(l))
    }

    fn schema(defs: &mut Defs) -> Value {
        Length::schema(defs)
    }
}

/// The colours of a theme that a document may refer to by name.
pub const THEME_COLORS: &[(&str, &str)] = &[
    ("dark1", "dark1"),
    ("light1", "light1"),
    ("dark2", "dark2"),
    ("light2", "light2"),
    ("accent1", "accent1"),
    ("accent2", "accent2"),
    ("accent3", "accent3"),
    ("accent4", "accent4"),
    ("accent5", "accent5"),
    ("accent6", "accent6"),
    ("hyperlink", "hyperlink"),
    ("followed_hyperlink", "followedHyperlink"),
];

const NAMED_COLORS: &[(&str, u32)] = &[
    ("black", 0x000000),
    ("gray", 0xaaaaaa),
    ("grey", 0xaaaaaa),
    ("silver", 0xdddddd),
    ("white", 0xffffff),
    ("navy", 0x001f3f),
    ("blue", 0x0074d9),
    ("aqua", 0x7fdbff),
    ("teal", 0x239dad),
    ("eastern", 0x239dad),
    ("purple", 0xb10dc9),
    ("fuchsia", 0xf012be),
    ("maroon", 0x85144b),
    ("red", 0xff4136),
    ("orange", 0xff851b),
    ("yellow", 0xffdc00),
    ("olive", 0x3d9970),
    ("green", 0x2ecc40),
    ("lime", 0x01ff70),
];

/// A colour.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Color {
    /// Chosen by Word: black on light, white on dark.
    #[default]
    Auto,
    /// Red, green and blue.
    Rgb(u8, u8, u8),
    /// A colour of the theme, by index into [`THEME_COLORS`]. It follows the
    /// theme when that is changed in Word.
    Theme(u8),
}

impl Color {
    /// Black.
    pub const BLACK: Self = Self::Rgb(0, 0, 0);

    /// A colour from `0xRRGGBB`.
    pub const fn hex(v: u32) -> Self {
        Self::Rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
    }

    /// Six hexadecimal digits, or `auto`. A theme colour gives the given
    /// fallback, which Word replaces with the colour of the theme.
    pub fn hex_string(self, theme: &crate::model::Theme) -> String {
        match self {
            Self::Auto => "auto".into(),
            Self::Rgb(r, g, b) => format!("{r:02X}{g:02X}{b:02X}"),
            Self::Theme(i) => theme.color(i).hex_string(theme),
        }
    }

    /// The Word name of the theme colour, if this is one.
    pub fn theme_name(self) -> Option<&'static str> {
        match self {
            Self::Theme(i) => THEME_COLORS.get(usize::from(i)).map(|(_, w)| *w),
            _ => None,
        }
    }

    /// Parses a colour.
    pub fn parse(s: &str) -> Result<Self, Option<String>> {
        let t = s.trim().to_ascii_lowercase().replace('-', "_");
        if t == "auto" {
            return Ok(Self::Auto);
        }
        if let Some(hex) = t.strip_prefix('#') {
            let digits: Vec<u32> = hex.chars().map_while(|c| c.to_digit(16)).collect();
            if digits.len() != hex.chars().count() {
                return Err(None);
            }
            return match digits.len() {
                3 => Ok(Self::Rgb(
                    (digits[0] * 17) as u8,
                    (digits[1] * 17) as u8,
                    (digits[2] * 17) as u8,
                )),
                6 => Ok(Self::Rgb(
                    (digits[0] * 16 + digits[1]) as u8,
                    (digits[2] * 16 + digits[3]) as u8,
                    (digits[4] * 16 + digits[5]) as u8,
                )),
                _ => Err(None),
            };
        }
        if t.ends_with(')') {
            return crate::color::function(&t).map_err(|e| Some(e.to_owned()));
        }
        if let Some((_, v)) = NAMED_COLORS.iter().find(|(n, _)| *n == t) {
            return Ok(Self::hex(*v));
        }
        if let Some(i) = THEME_COLORS.iter().position(|(n, _)| *n == t) {
            return Ok(Self::Theme(i as u8));
        }
        let mut names: Vec<&str> = NAMED_COLORS.iter().map(|(n, _)| *n).collect();
        names.extend(THEME_COLORS.iter().map(|(n, _)| *n));
        names.push("auto");
        Err(suggest(&t, &names))
    }
}

impl Decode for Color {
    fn decode(v: &Value, cx: &mut Cx) -> Option<Self> {
        let Value::String(s) = v else {
            // Where Word has one colour only.
            if let Value::Object(map) = v
                && ["gradient", "pattern", "tile"]
                    .iter()
                    .any(|k| map.contains_key(*k))
            {
                let color = crate::shape::Fill::decode(v, cx)?.one_color();
                cx.warn(
                    "Word has one colour here; the middle one is taken",
                    Some("shapes, a \"block\" and the page take gradients and patterns".into()),
                );
                return Some(color.unwrap_or(Self::Auto));
            }
            cx.expected("a colour", v);
            return None;
        };
        match Self::parse(s) {
            Ok(c) => Some(c),
            Err(hint) => {
                cx.error(
                    format!("\"{}\" is not a colour", shorten(s)),
                    hint.or_else(|| {
                        Some("write \"#rrggbb\", a name such as \"navy\", \"rgb(20, 40, 60)\", a theme colour such as \"accent1\", or \"auto\"".into())
                    }),
                );
                None
            }
        }
    }

    fn schema(defs: &mut Defs) -> Value {
        defs.named("Color", |_| {
            json!({
                "description": "A colour: \"#rgb\", \"#rrggbb\", a name such as \"navy\", rgb(), luma(), cmyk(), oklab(), oklch(), hsl(), hsv() or linear-rgb(), a theme colour (dark1, light1, dark2, light2, accent1 to accent6, hyperlink), or \"auto\".",
                "type": "string"
            })
        })
    }
}

keyword! {
    /// How text is aligned between the margins.
    pub enum HAlign {
        /// At the start of the line: left in left-to-right text.
        Start = "start",
        /// Left.
        Left = "left",
        /// Centred.
        Center = "center" | "centre",
        /// Right.
        Right = "right",
        /// At the end of the line.
        End = "end",
        /// Both margins.
        Justify = "justify" | "both",
    }
}

impl HAlign {
    /// The value of `w:jc`.
    pub fn jc(self) -> &'static str {
        match self {
            Self::Start => "start",
            Self::Left => "left",
            Self::Center => "center",
            Self::Right => "right",
            Self::End => "end",
            Self::Justify => "both",
        }
    }
}

keyword! {
    /// How content is aligned from top to bottom.
    pub enum VAlign {
        /// At the top.
        Top = "top",
        /// In the middle.
        Horizon = "horizon" | "middle" | "center" | "centre",
        /// At the bottom.
        Bottom = "bottom",
    }
}

impl VAlign {
    /// The value of `w:vAlign`.
    pub fn valign(self) -> &'static str {
        match self {
            Self::Top => "top",
            Self::Horizon => "center",
            Self::Bottom => "bottom",
        }
    }
}

keyword! {
    /// The direction of text.
    pub enum Dir {
        /// Left to right.
        Ltr = "ltr",
        /// Right to left, as in Arabic and Hebrew.
        Rtl = "rtl",
    }
}

/// Four values, one for each side.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Sides<T> {
    /// The left side.
    pub left: T,
    /// The top side.
    pub top: T,
    /// The right side.
    pub right: T,
    /// The bottom side.
    pub bottom: T,
}

impl<T: Clone> Sides<T> {
    /// The same value on all sides.
    pub fn all(v: T) -> Self {
        Self {
            left: v.clone(),
            top: v.clone(),
            right: v.clone(),
            bottom: v,
        }
    }
}

const SIDE_KEYS: &[&str] = &["left", "top", "right", "bottom", "x", "y", "rest"];

impl<T: Decode + Clone + Default> Decode for Sides<T> {
    fn decode(v: &Value, cx: &mut Cx) -> Option<Self> {
        let Value::Object(map) = v else {
            return T::decode(v, cx).map(Self::all);
        };
        // An object that has none of the side keys is one value for all
        // sides, for example a line written as an object.
        if !map.is_empty() && !map.keys().any(|k| SIDE_KEYS.contains(&k.as_str())) {
            return T::decode(v, cx).map(Self::all);
        }
        let mut out = Self::default();
        let get = |key: &str, cx: &mut Cx| -> Option<T> {
            let fv = map.get(key)?;
            cx.key(key, |cx| T::decode(fv, cx))
        };
        if let Some(rest) = get("rest", cx) {
            out = Self::all(rest);
        }
        if let Some(x) = get("x", cx) {
            out.left = x.clone();
            out.right = x;
        }
        if let Some(y) = get("y", cx) {
            out.top = y.clone();
            out.bottom = y;
        }
        if let Some(s) = get("left", cx) {
            out.left = s;
        }
        if let Some(s) = get("top", cx) {
            out.top = s;
        }
        if let Some(s) = get("right", cx) {
            out.right = s;
        }
        if let Some(s) = get("bottom", cx) {
            out.bottom = s;
        }
        for key in map.keys() {
            if !SIDE_KEYS.contains(&key.as_str()) {
                cx.key(key, |cx| {
                    cx.error(
                        format!("unknown side \"{}\"", shorten(key)),
                        suggest(key, SIDE_KEYS),
                    );
                });
            }
        }
        Some(out)
    }

    fn schema(defs: &mut Defs) -> Value {
        let one = T::schema(defs);
        json!({
            "description": "One value for all four sides, or an object with left, top, right, bottom, x (left and right), y (top and bottom) and rest.",
            "anyOf": [one, {
                "type": "object",
                "properties": {
                    "left": one, "top": one, "right": one, "bottom": one,
                    "x": one, "y": one, "rest": one
                }
            }]
        })
    }
}

/// A value for each corner.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Corners<T> {
    pub top_left: T,
    pub top_right: T,
    pub bottom_right: T,
    pub bottom_left: T,
}

impl<T> Corners<T> {
    /// Applies a function to every corner.
    pub fn map<U>(self, mut f: impl FnMut(T) -> U) -> Corners<U> {
        Corners {
            top_left: f(self.top_left),
            top_right: f(self.top_right),
            bottom_right: f(self.bottom_right),
            bottom_left: f(self.bottom_left),
        }
    }
}

/// The keys of corners, the general ones first: one named later wins.
const CORNER_KEYS: &[&str] = &[
    "rest",
    "top",
    "bottom",
    "left",
    "right",
    "top_left",
    "top_right",
    "bottom_right",
    "bottom_left",
];

impl<T: Decode + Clone + Default> Decode for Corners<T> {
    fn decode(v: &Value, cx: &mut Cx) -> Option<Self> {
        let same = |x: T| Self {
            top_left: x.clone(),
            top_right: x.clone(),
            bottom_right: x.clone(),
            bottom_left: x,
        };
        let Value::Object(map) = v else {
            return T::decode(v, cx).map(same);
        };
        for key in map.keys() {
            if !CORNER_KEYS.contains(&key.replace('-', "_").as_str()) {
                cx.key(key, |cx| {
                    cx.error(
                        format!("unknown corner \"{}\"", shorten(key)),
                        suggest(key, CORNER_KEYS),
                    );
                });
            }
        }
        let mut out = Self::default();
        for key in CORNER_KEYS {
            let dashed = key.replace('_', "-");
            let Some((key, value)) = map
                .get_key_value(*key)
                .or_else(|| map.get_key_value(&dashed))
            else {
                continue;
            };
            let Some(x) = cx.key(key, |cx| T::decode(value, cx)) else {
                continue;
            };
            let place = key.replace('-', "_");
            let all = place == "rest";
            if all || matches!(place.as_str(), "top" | "left" | "top_left") {
                out.top_left = x.clone();
            }
            if all || matches!(place.as_str(), "top" | "right" | "top_right") {
                out.top_right = x.clone();
            }
            if all || matches!(place.as_str(), "bottom" | "right" | "bottom_right") {
                out.bottom_right = x.clone();
            }
            if all || matches!(place.as_str(), "bottom" | "left" | "bottom_left") {
                out.bottom_left = x;
            }
        }
        Some(out)
    }

    fn schema(defs: &mut Defs) -> Value {
        let one = T::schema(defs);
        let keys: serde_json::Map<String, Value> = CORNER_KEYS
            .iter()
            .map(|k| ((*k).to_owned(), one.clone()))
            .collect();
        json!({
            "description": "One value for all four corners, or an object with top_left, top_right, bottom_right, bottom_left, top, bottom, left, right and rest.",
            "anyOf": [one, { "type": "object", "properties": keys, "additionalProperties": false }]
        })
    }
}

keyword! {
    /// The pattern of a line.
    pub enum Dash {
        /// An unbroken line.
        Solid = "solid" | "single",
        /// Dots.
        Dotted = "dotted",
        /// Dashes.
        Dashed = "dashed",
        /// Dashes and dots in turn.
        DashDotted = "dash_dotted" | "dot_dash",
        /// Two lines.
        Double = "double",
        /// Three lines.
        Triple = "triple",
        /// A thick line.
        Thick = "thick",
        /// A wave.
        Wavy = "wavy" | "wave",
        /// Dots close to each other.
        DenselyDotted = "densely_dotted",
        /// Dots far from each other.
        LooselyDotted = "loosely_dotted",
        /// Dashes close to each other.
        DenselyDashed = "densely_dashed",
        /// Dashes far from each other.
        LooselyDashed = "loosely_dashed",
        /// Dashes and dots close to each other.
        DenselyDashDotted = "densely_dash_dotted",
        /// Dashes and dots far from each other.
        LooselyDashDotted = "loosely_dash_dotted",
    }
}

keyword! {
    /// The shape of the ends of a line.
    pub enum LineCap {
        /// Cut off where the line ends.
        Butt = "butt" | "flat",
        /// Round.
        Round = "round",
        /// Half a thickness beyond the end.
        Square = "square",
    }
}

keyword! {
    /// The shape of the corners of a line.
    pub enum LineJoin {
        /// Sharp.
        Miter = "miter",
        /// Round.
        Round = "round",
        /// Cut off.
        Bevel = "bevel",
    }
}

impl Dash {
    /// The Word name of a border with this pattern.
    pub fn border(self) -> &'static str {
        match self {
            Self::Solid => "single",
            Self::Dotted | Self::DenselyDotted | Self::LooselyDotted => "dotted",
            Self::Dashed | Self::LooselyDashed => "dashed",
            Self::DenselyDashed => "dashSmallGap",
            Self::DashDotted | Self::DenselyDashDotted | Self::LooselyDashDotted => "dotDash",
            Self::Double => "double",
            Self::Triple => "triple",
            Self::Thick => "thick",
            Self::Wavy => "wave",
        }
    }

    /// The same without saying how close its parts stand.
    pub fn plain(self) -> Self {
        match self {
            Self::DenselyDotted | Self::LooselyDotted => Self::Dotted,
            Self::DenselyDashed | Self::LooselyDashed => Self::Dashed,
            Self::DenselyDashDotted | Self::LooselyDashDotted => Self::DashDotted,
            other => other,
        }
    }

    /// The lengths of its dashes and gaps in points, `None` for a dot, where
    /// Office has no name for it.
    pub fn lengths(self) -> &'static [Option<f64>] {
        const DOT: Option<f64> = None;
        match self {
            Self::DenselyDotted => &[DOT, Some(1.0)],
            Self::LooselyDotted => &[DOT, Some(4.0)],
            Self::DenselyDashed => &[Some(3.0), Some(2.0)],
            Self::LooselyDashed => &[Some(3.0), Some(6.0)],
            Self::DenselyDashDotted => &[Some(3.0), Some(1.0), DOT, Some(1.0)],
            Self::LooselyDashDotted => &[Some(3.0), Some(4.0), DOT, Some(4.0)],
            _ => &[],
        }
    }
}

/// What a drawn line can have beyond a line around text.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Finest {
    /// A gradient or a pattern in place of the colour.
    pub blend: Option<Box<crate::shape::Fill>>,
    /// The lengths of dashes and gaps in points; `None` is a dot, as long
    /// as the line is thick.
    pub lengths: Vec<Option<f64>>,
    /// The point of the pattern where the line begins.
    pub phase: f64,
}

impl Object for Finest {
    const NAME: &'static str = "Finest";
    fn field_names(_: &mut Vec<&'static str>) {}
    fn set_field(&mut self, _: &str, _: &Value, _: &mut Cx) -> bool {
        false
    }
    fn field_schemas(_: &mut Defs, _: &mut serde_json::Map<String, Value>) {}
}

/// Reads the `stroke` of something drawn, which can have more than the lines
/// around text.
pub(crate) fn drawn<T: Decode>(map: &serde_json::Map<String, Value>, cx: &mut Cx) -> Option<T> {
    let v = map.get("stroke")?;
    let around = std::mem::replace(&mut cx.drawn, true);
    let out = cx.key("stroke", |cx| T::decode(v, cx));
    cx.drawn = around;
    out
}

object! {
    /// The parts of a line.
    pub struct Line {
        /// The colour. Black by default.
        pub paint: Option<Color>,
        /// How thick the line is. Half a point by default; Word draws lines from a quarter of a point to 12 pt.
        pub thickness: Option<Size>,
        /// The pattern.
        pub dash: Dash,
        /// The shape of the ends of a drawn line: "butt", "round" or "square".
        pub cap: Option<LineCap>,
        /// The shape of the corners of a drawn line: "miter", "round" or "bevel".
        pub join: Option<LineJoin>,
        /// The limit for sharp corners, in thicknesses.
        pub miter_limit: Option<f64>,
    }
    flatten(finest: Finest)
}

impl Line {
    /// Whether only a drawing shows it as it is.
    pub fn is_fine(&self) -> bool {
        self.finest != Finest::default()
            || !self.dash.lengths().is_empty()
            || self.cap.is_some_and(|c| c != LineCap::Butt)
    }

    /// Reads what the simple properties cannot hold: the lengths of dashes,
    /// and a gradient or a pattern for the colour.
    fn fine(map: &mut serde_json::Map<String, Value>, cx: &mut Cx) -> Option<Finest> {
        let mut out = Finest::default();
        if map.get("paint").is_some_and(Value::is_object)
            && let Some(v) = map.remove("paint")
        {
            let fill = cx.key("paint", |cx| crate::shape::Fill::decode(&v, cx))?;
            if matches!(
                fill,
                crate::shape::Fill::Picture(..) | crate::shape::Fill::Tile(_)
            ) {
                cx.key("paint", |cx| {
                    cx.error_hint(
                        "a line has a colour, a gradient or a pattern",
                        "put a picture into the \"fill\"",
                    );
                });
                return None;
            }
            out.blend = Some(Box::new(fill));
        }
        let (array, phase) = match map.get("dash") {
            Some(Value::Array(_)) => (map.remove("dash"), None),
            Some(Value::Object(_)) => {
                let Some(Value::Object(mut parts)) = map.remove("dash") else {
                    return None;
                };
                let of = (parts.remove("array"), parts.remove("phase"));
                if let Some(key) = parts.keys().next() {
                    cx.key("dash", |cx| {
                        cx.error_hint(
                            format!("unknown property \"{}\" in a dash", shorten(key)),
                            "write {\"array\": [\"6pt\", \"2pt\"], \"phase\": \"3pt\"}",
                        );
                    });
                    return None;
                }
                of
            }
            _ => return Some(out),
        };
        cx.key("dash", |cx| {
            match array {
                Some(Value::Array(items)) => {
                    if items.len() > 16 {
                        cx.error("a dash pattern has at most 16 entries", None);
                        return None;
                    }
                    for (i, item) in items.iter().enumerate() {
                        out.lengths.push(if item.as_str() == Some("dot") {
                            None
                        } else {
                            Some(cx.index(i, |cx| Size::decode(item, cx))?.0.0)
                        });
                    }
                }
                Some(name @ Value::String(_)) => {
                    map.insert("dash".into(), name);
                }
                Some(other) => {
                    cx.expected("a list of lengths", &other);
                    return None;
                }
                None => {}
            }
            if let Some(v) = phase {
                out.phase = cx.key("phase", |cx| Length::decode(&v, cx))?.0;
            }
            // A pattern without any length is a solid line.
            let is_long = |l: &Option<f64>| l.is_none_or(|l| l > 0.0);
            if !out.lengths.iter().any(is_long) {
                out.lengths.clear();
            }
            Some(())
        })?;
        Some(out)
    }
}

impl Line {
    /// The line as the place can have it. Around text Word has borders, of
    /// which the nearest is taken.
    fn told(mut self, cx: &mut Cx) -> Self {
        if cx.drawn || !(self.is_fine() || self.join.is_some()) {
            return self;
        }
        cx.warn(
            "Word draws lines around text in its own way; the nearest one is taken",
            Some(
                "gradients, lengths of dashes, caps and joins work for shapes and \"divider\""
                    .into(),
            ),
        );
        if let Some(fill) = &self.finest.blend {
            self.paint = fill.one_color();
        }
        if !self.finest.lengths.is_empty() {
            let dots = self.finest.lengths.iter().step_by(2);
            let dots = dots.filter(|l| l.is_none()).count();
            self.dash = match dots * 2 {
                0 => Dash::Dashed,
                n if n >= self.finest.lengths.len() => Dash::Dotted,
                _ => Dash::DashDotted,
            };
        }
        self.finest = Finest::default();
        (self.cap, self.join, self.miter_limit) = (None, None, None);
        self
    }
}

impl Line {
    /// The thickness in eighths of a point, within what Word accepts.
    pub fn eighths(&self) -> i32 {
        self.thickness.map_or(4, |t| t.0.eighths()).clamp(2, 96)
    }
}

/// A line around or between things, which may be set, left alone or
/// switched off.
#[derive(Debug, Clone, PartialEq, Default)]
pub enum Stroke {
    /// Not said: the default applies.
    #[default]
    Unset,
    /// No line.
    None,
    /// This line.
    Line(Line),
}

impl Stroke {
    /// Whether nothing was said.
    pub fn is_unset(&self) -> bool {
        matches!(self, Self::Unset)
    }
}

impl Decode for Stroke {
    fn decode(v: &Value, cx: &mut Cx) -> Option<Self> {
        match v {
            Value::Null | Value::Bool(false) => Some(Self::None),
            Value::Bool(true) => Some(Self::Line(Line::default())),
            Value::Number(_) => Size::decode(v, cx).map(|t| {
                Self::Line(Line {
                    thickness: Some(t),
                    ..Line::default()
                })
            }),
            Value::String(s) if s.trim() == "none" => Some(Self::None),
            Value::String(s) => {
                let mut line = Line::default();
                let mut words = 0;
                for word in crate::color::words(s).filter(|w| *w != "+") {
                    words += 1;
                    if words > 4 {
                        cx.error("a line has a thickness, a colour and a pattern", None);
                        return None;
                    }
                    if word.starts_with(|c: char| c.is_ascii_digit() || c == '.') {
                        line.thickness = Some(Size::decode(&Value::String(word.into()), cx)?);
                    } else if let Some(d) = Dash::from_word(word) {
                        line.dash = d;
                    } else {
                        line.paint = Some(Color::decode(&Value::String(word.into()), cx)?);
                    }
                }
                Some(Self::Line(line.told(cx)))
            }
            Value::Object(map) => {
                let mut map = map.clone();
                // "color" is accepted for "paint".
                if let Some(c) = map.remove("color") {
                    map.entry("paint").or_insert(c);
                }
                let finest = Line::fine(&mut map, cx)?;
                let line = Line {
                    finest,
                    ..decode_map::<Line>(&map, cx, &[])
                };
                Some(Self::Line(line.told(cx)))
            }
            Value::Array(_) => {
                cx.expected("a line", v);
                None
            }
        }
    }

    fn schema(defs: &mut Defs) -> Value {
        let line = Line::schema(defs);
        defs.named("Stroke", |_| {
            json!({
                "description": "A line: true, false or \"none\", a thickness, a string such as \"1pt navy dashed\", or an object with paint, thickness and dash.",
                "anyOf": [{ "type": "boolean" }, { "type": "number" }, { "type": "string" }, line, { "type": "null" }]
            })
        })
    }
}

/// A font weight from 100 (thin) to 900 (black). Word knows regular and
/// bold: 600 and more is bold.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Weight(pub u16);

impl Weight {
    /// Whether Word shows this weight as bold.
    pub fn is_bold(self) -> bool {
        self.0 >= 600
    }
}

const WEIGHTS: &[(&str, u16)] = &[
    ("thin", 100),
    ("extralight", 200),
    ("light", 300),
    ("regular", 400),
    ("normal", 400),
    ("medium", 500),
    ("semibold", 600),
    ("bold", 700),
    ("extrabold", 800),
    ("black", 900),
];

impl Decode for Weight {
    fn decode(v: &Value, cx: &mut Cx) -> Option<Self> {
        match v {
            Value::Number(n) => match n.as_u64() {
                Some(w @ 1..=1000) => Some(Self(w as u16)),
                _ => {
                    cx.error("a font weight is a number from 1 to 1000", None);
                    None
                }
            },
            Value::String(s) => {
                let lower = s.to_ascii_lowercase().replace(['-', '_', ' '], "");
                if let Some((_, w)) = WEIGHTS.iter().find(|(n, _)| *n == lower) {
                    return Some(Self(*w));
                }
                let names: Vec<&str> = WEIGHTS.iter().map(|(n, _)| *n).collect();
                cx.error(
                    format!("\"{}\" is not a font weight", shorten(s)),
                    suggest(&lower, &names),
                );
                None
            }
            _ => {
                cx.expected("a font weight", v);
                None
            }
        }
    }

    fn schema(_: &mut Defs) -> Value {
        json!({
            "description": "A font weight: a number from 100 to 900, or thin, light, regular, medium, semibold, bold, extrabold, black. Word shows 600 and more as bold.",
            "anyOf": [{ "type": "integer", "minimum": 1, "maximum": 1000 }, { "type": "string" }]
        })
    }
}

/// The distance from one line of a paragraph to the next.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum LineSpacing {
    /// A multiple of the natural line height: 1 is single, 1.5 one and a half.
    Multiple(f64),
    /// Exactly this much.
    Exact(Length),
    /// This much or more, if the text needs it.
    AtLeast(Length),
}

impl Decode for LineSpacing {
    fn decode(v: &Value, cx: &mut Cx) -> Option<Self> {
        match v {
            Value::Number(n) => match n.as_f64() {
                Some(f) if (0.25..=10.0).contains(&f) => Some(Self::Multiple(f)),
                _ => {
                    cx.error_hint(
                        "a line spacing as a number is a multiple from 0.25 to 10",
                        "write 1 for single, 1.5 for one and a half, or a length such as \"14pt\"",
                    );
                    None
                }
            },
            Value::String(_) => {
                let s = Size::decode(v, cx)?;
                if s.0.0 < 1.0 {
                    cx.error("an exact line spacing is at least 1 pt", None);
                    return None;
                }
                Some(Self::Exact(s.0))
            }
            Value::Object(map) => {
                let Some(al) = map.get("at_least").or_else(|| map.get("at-least")) else {
                    cx.error_hint(
                        "a line spacing object has the property \"at_least\"",
                        "write {\"at_least\": \"14pt\"}",
                    );
                    return None;
                };
                cx.key("at_least", |cx| Size::decode(al, cx))
                    .map(|s| Self::AtLeast(s.0))
            }
            _ => {
                cx.expected("a line spacing", v);
                None
            }
        }
    }

    fn schema(_: &mut Defs) -> Value {
        json!({
            "description": "The distance between lines: a number is a multiple (1 single, 1.5 one and a half), a length such as \"14pt\" is exact, {\"at_least\": \"14pt\"} is a minimum.",
            "anyOf": [{ "type": "number" }, { "type": "string" }, { "type": "object" }]
        })
    }
}

/// The width of a table or of a column.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum Width {
    /// As wide as the content needs.
    #[default]
    Auto,
    /// A fixed width.
    Fixed(Length),
    /// A share of the width available, from 0 to 1.
    Ratio(f64),
    /// A share of the space that fixed columns leave over.
    Fraction(f64),
}

impl Decode for Width {
    fn decode(v: &Value, cx: &mut Cx) -> Option<Self> {
        if let Value::String(s) = v {
            let t = s.trim();
            if t == "auto" {
                return Some(Self::Auto);
            }
            let number = |digits: &str, max: f64, cx: &mut Cx| -> Option<f64> {
                match digits.trim().parse::<f64>() {
                    Ok(f) if f.is_finite() && f >= 0.0 && f <= max => Some(f),
                    _ => {
                        cx.error(format!("\"{}\" is not a width", shorten(s)), None);
                        None
                    }
                }
            };
            if let Some(p) = t.strip_suffix('%') {
                return number(p, 100.0, cx).map(|f| Self::Ratio(f / 100.0));
            }
            if let Some(p) = t.strip_suffix("fr") {
                return number(p, 1000.0, cx).map(Self::Fraction);
            }
        }
        Size::decode(v, cx).map(|s| Self::Fixed(s.0))
    }

    fn schema(_: &mut Defs) -> Value {
        json!({
            "description": "A width: \"auto\", a length such as \"4cm\", a share of the available width such as \"50%\", or a share of the space left over such as \"1fr\".",
            "anyOf": [{ "type": "number" }, { "type": "string" }]
        })
    }
}

/// Decodes the entries of a JSON object into `T`, renaming keys first.
pub fn decode_renamed<T: Object>(
    map: &serde_json::Map<String, Value>,
    renames: &[(&str, &str)],
    cx: &mut Cx,
) -> T {
    let mut map = map.clone();
    for (from, to) in renames {
        if let Some(v) = map.remove(*from) {
            map.entry(*to).or_insert(v);
        }
    }
    decode_map(&map, cx, &["type"])
}
