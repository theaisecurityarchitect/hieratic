//! Shapes: rectangles, ellipses, lines, outlines of the author's own, boxes
//! of text, and groups of them. The names are those of Medu and Kheru.

use std::sync::Arc;

use serde_json::{Map, Value, json};

use crate::curve::{self, CurvePath, PathItem, Point, RelPoint};
use crate::decode::{Cx, Decode, Defs, Object, decode_map, object_schema, shorten, suggest};
use crate::glue::{self, Anchor, Glue, Hold};
use crate::model::{
    Block, Content, Floating, Inl, LinkTo, ParProps, Picture, Place, Theme, XFrom, YFrom,
    decode_image, storable,
};
pub use crate::paint::{MixSpace, Share, SharePoint, Tile};
use crate::values::{Color, HAlign, Length, Sides, Size, Stroke, VAlign, Width};
use crate::{keyword, object};

/// The most levels of groups inside groups.
pub(crate) const MAX_GROUP_DEPTH: usize = 8;

/// The longest side of a drawing, in points: 22 inches, as in Word.
pub const MAX_SIDE: f64 = 1584.0;

/// How far an outline may lead out of the area it was drawn in, in sizes
/// of that area.
const MAX_REACH: f64 = 10.0;

/// The distance from the edge of a shape to its text, if nothing is said.
pub(crate) const INSET: f64 = 5.0;

/// The elements that are shapes, and what each is.
pub const SHAPE_ELEMENTS: &[(&str, &str)] = &[
    (
        "rect",
        "A rectangle, with content inside if it has any. \"radius\" rounds its corners.",
    ),
    ("ellipse", "An ellipse, with content inside if it has any."),
    ("circle", "A circle, with content inside if it has any."),
    (
        "textbox",
        "A box of text without a line around it, which can float and stand anywhere on the page.",
    ),
    (
        "shape",
        "A shape by its name, such as \"star\" or \"arrow_right\", with content inside if it has any.",
    ),
    (
        "line",
        "A line or an arrow, between two points or two elements of a group.",
    ),
    (
        "polygon",
        "A closed outline with straight sides, through points or with equal sides.",
    ),
    (
        "curve",
        "An outline of your own, in steps or in the notation of SVG paths.",
    ),
];

/// What every shape that covers an area takes.
const AREA: &[&str] = &[
    "fill", "rotate", "flip", "content", "inset", "valign", "color",
];
/// What every shape takes.
const COMMON: &[&str] = &[
    "stroke",
    "opacity",
    "shadow",
    "name",
    "alt",
    "link",
    "decorative",
    "align",
    "above",
    "below",
    "wrap",
    "wrap_side",
    "distance",
    "x",
    "y",
    "x_from",
    "y_from",
];

/// Whether an element takes a property.
pub(crate) fn takes(tag: &str, key: &str) -> bool {
    let own: &[&str] = match tag {
        "rect" | "textbox" => &["width", "height", "radius", "outset"],
        "ellipse" => &["width", "height", "radius"],
        "circle" => &["radius", "width"],
        "shape" => &["width", "height", "shape", "radius", "tip"],
        "line" => &["length", "angle", "from", "to", "start", "end", "route"],
        "polygon" => &["width", "height", "points", "sides", "size", "fill_rule"],
        "curve" => &["width", "height", "path", "view", "fill_rule"],
        _ => &[],
    };
    own.contains(&key) || COMMON.contains(&key) || (tag != "line" && AREA.contains(&key))
}

// ---------------------------------------------------------------------------
// Fills
// ---------------------------------------------------------------------------

keyword! {
    /// What is filled where an outline crosses itself.
    pub enum FillRule {
        /// All that it goes around.
        NonZero = "non_zero",
        /// What it goes around once, but not twice.
        EvenOdd = "even_odd",
    }
}

keyword! {
    /// How the colours of a gradient follow each other.
    pub enum GradientKind {
        /// Along a line.
        Linear = "linear",
        /// From the middle outwards.
        Radial = "radial",
        /// Around a point.
        Conic = "conic",
    }
}

keyword! {
    /// The pattern of a fill.
    pub enum PatternKind {
        /// Slanted lines.
        Stripes = "stripes",
        /// Lines across and down.
        Grid = "grid",
        /// Dots.
        Dots = "dots",
        /// A chess board.
        Checks = "checks",
    }
}

keyword! {
    /// How a picture fills a shape.
    pub enum FillFit {
        /// It covers the shape; what does not fit is cut off.
        Cover = "cover",
        /// It is stretched to the size of the shape.
        Stretch = "stretch",
    }
}

/// A colour of a gradient and where it stands, from 0 to 1.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Stop {
    /// The colour.
    pub color: Color,
    /// Where it stands.
    pub at: Option<f64>,
}

impl Decode for Stop {
    fn decode(v: &Value, cx: &mut Cx) -> Option<Self> {
        let Value::Object(map) = v else {
            return Color::decode(v, cx).map(|color| Self { color, at: None });
        };
        let spec: StopSpec = decode_map(map, cx, &[]);
        let at = match spec.at {
            None => None,
            Some(Width::Ratio(r)) => Some(r),
            Some(Width::Fixed(l)) if (0.0..=1.0).contains(&l.0) => Some(l.0),
            Some(_) => {
                cx.key("at", |cx| {
                    cx.error_hint(
                        "the place of a colour is a share of the way",
                        "write for example \"25%\"",
                    );
                });
                return None;
            }
        };
        map.contains_key("color").then_some(Self {
            color: spec.color,
            at,
        })
    }

    fn schema(defs: &mut Defs) -> Value {
        json!({ "anyOf": [Color::schema(defs), StopSpec::schema(defs)] })
    }
}

object! {
    /// A colour of a gradient and where it stands.
    pub struct StopSpec {
        /// The colour.
        pub color: Color,
        /// Where it stands on the way, such as "25%".
        pub at: Option<Width>,
    }
    required(color)
}

object! {
    /// A fill that goes over from one colour to others.
    pub struct Gradient {
        /// "linear", "radial" (from the middle outwards) or "conic" (around a point).
        pub gradient: GradientKind,
        /// 2 to 32 colours, each alone or as an object with "color" and "at".
        pub stops: Vec<Stop>,
        /// The direction of a linear gradient in degrees, or where a conic one starts: 0 to the right, 90 down.
        pub angle: f64,
        /// The middle of a radial or conic gradient, as shares of the width and the height.
        pub center: SharePoint = SharePoint(0.5, 0.5),
        /// The radius of a radial gradient, as a share of the width and the height.
        pub radius: Share = Share(0.5),
        /// The point a radial gradient starts from. By default its middle.
        pub focus: Option<SharePoint>,
        /// The radius a radial gradient starts with.
        pub focus_radius: Share,
        /// Where the colours are mixed: "oklab" (even to the eye), "oklch", "rgb", "linear_rgb" or "hsl". By default as Word does.
        pub space: Option<MixSpace>,
        /// The number of even bands the gradient is cut into, instead of a smooth change.
        pub steps: Option<u32>,
        /// How many times the gradient is repeated.
        pub repeat: u32 = 1,
        /// Whether every other repetition runs backwards.
        pub mirror: bool,
        /// What the gradient is fitted to: "self", the shape, or "page", which Word does not know.
        pub relative: Option<PaintBase>,
    }
    required(gradient, stops)
}

object! {
    /// A fill with a pattern. Word draws patterns with a fixed size; with "gap", "thickness" or "angle" it is drawn as a picture.
    pub struct Pattern {
        /// "stripes", "grid", "dots" or "checks".
        pub pattern: PatternKind,
        /// The colour of the lines or dots.
        pub color: Color,
        /// The colour behind them, white by default.
        pub background: Option<Color>,
        /// The distance from one line or dot to the next, or the side of a square. 6pt by default.
        pub gap: Option<Size>,
        /// The width of the lines or dots. 1pt by default.
        pub thickness: Option<Size>,
        /// How far the pattern is turned, in degrees. Stripes run from left to right at 0.
        pub angle: f64,
        /// What the pattern is fitted to: "self", the shape, or "page", which Word does not know.
        pub relative: Option<PaintBase>,
    }
    required(pattern)
}

object! {
    /// Content that is repeated over a shape, such as a word or a logo.
    pub struct TileSpec {
        /// What is repeated: text, pictures and shapes, as an array of blocks.
        pub tile: Content,
        /// The width of the content. By default it is as wide as it needs to be.
        pub width: Option<Size>,
        /// The height of the content. By default it is as high as it needs to be.
        pub height: Option<Size>,
        /// The space between repetitions.
        pub gap: Size,
        /// How far the whole is turned, in degrees.
        pub angle: f64,
        /// What the tiles are fitted to: "self", the shape, or "page", which Word does not know.
        pub relative: Option<PaintBase>,
    }
    required(tile)
}

keyword! {
    /// What a gradient or a pattern is fitted to.
    pub enum PaintBase {
        /// The shape.
        Own = "self",
        /// The page.
        Page = "page",
    }
}

object! {
    /// A picture that fills a shape.
    pub struct PictureFill {
        /// The name of a file handed over, or a `data:` address.
        pub image: String,
        /// "cover" (the default) cuts off what does not fit, "stretch" distorts.
        pub fit: FillFit,
    }
    required(image)
}

/// What a shape is filled with.
#[derive(Debug, Clone, PartialEq)]
pub enum Fill {
    /// Nothing.
    None,
    /// One colour.
    Color(Color),
    /// Colours that go over into each other.
    Gradient(Gradient),
    /// A pattern.
    Pattern(Pattern),
    /// A picture: its bytes, what was read from them, and how it fits.
    Picture(Arc<[u8]>, crate::picture::Info, FillFit),
    /// Content that is repeated.
    Tile(Box<Tile>),
}

impl Decode for Fill {
    fn decode(v: &Value, cx: &mut Cx) -> Option<Self> {
        let map = match v {
            Value::Null | Value::Bool(false) => return Some(Self::None),
            Value::String(s) if s.trim().eq_ignore_ascii_case("none") => return Some(Self::None),
            Value::Object(map) => map,
            _ => return Color::decode(v, cx).map(Self::Color),
        };
        let before = cx.problem_count();
        let fill = if map.contains_key("gradient") {
            let g: Gradient = decode_map(map, cx, &[]);
            if !(2..=32).contains(&g.stops.len()) && cx.problem_count() == before {
                cx.key("stops", |cx| {
                    cx.error_hint(
                        "a gradient has 2 to 32 colours",
                        "write for example \"stops\": [\"white\", \"accent1\"]",
                    );
                });
            }
            let mut last = 0.0;
            for (i, at) in g
                .stops
                .iter()
                .enumerate()
                .filter_map(|(i, s)| Some((i, s.at?)))
            {
                if at < last {
                    cx.key("stops", |cx| {
                        cx.index(i, |cx| {
                            cx.error("this colour stands before the one listed before it", None);
                        });
                    });
                }
                last = at;
            }
            if !(-360.0..=360.0).contains(&g.angle) {
                cx.key("angle", |cx| {
                    cx.error("a direction is a number of degrees from -360 to 360", None);
                });
            } else if g.gradient == GradientKind::Radial && map.contains_key("angle") {
                cx.key("angle", |cx| {
                    cx.error_hint(
                        "a gradient from the middle outwards has no direction",
                        "remove \"angle\"",
                    );
                });
            }
            if cx.problem_count() == before {
                g.check(cx);
            }
            own_place(g.relative, cx);
            Self::Gradient(g)
        } else if map.contains_key("pattern") {
            let p: Pattern = decode_map(map, cx, &[]);
            let gap = p.gap.map_or(6.0, |g| g.0.0);
            if !(1.0..=2000.0).contains(&gap) {
                wrong(cx, "gap", "the gap has to be between 1pt and 2000pt", None);
            }
            let thick = p.thickness.map_or(1.0, |t| t.0.0);
            if p.pattern != PatternKind::Checks && !(thick > 0.0 && thick <= gap) {
                let message = "the thickness has to be above 0 and at most the gap";
                wrong(cx, "thickness", message, None);
            }
            own_place(p.relative, cx);
            Self::Pattern(p)
        } else if map.contains_key("tile") {
            // It is a picture of its own, not text in the shape.
            let shape = std::mem::replace(&mut cx.in_shape, false);
            let group = std::mem::replace(&mut cx.in_group, 0);
            let t: TileSpec = decode_map(map, cx, &[]);
            cx.in_shape = shape;
            cx.in_group = group;
            if cx.problem_count() == before {
                cx.key("tile", |cx| crate::paint::check_tile(&t.tile, cx));
            }
            for (key, side, least) in [
                ("width", t.width, 0.5),
                ("height", t.height, 0.5),
                ("gap", Some(t.gap), 0.0),
            ] {
                if side.is_some_and(|s| !(least..=2000.0).contains(&s.0.0)) {
                    let message = format!("this has to be between {least}pt and 2000pt");
                    wrong(cx, key, message, None);
                }
            }
            own_place(t.relative, cx);
            Self::Tile(Box::new(Tile {
                content: t.tile,
                size: (t.width.map(|w| w.0.0), t.height.map(|h| h.0.0)),
                gap: t.gap.0.0,
                angle: t.angle,
            }))
        } else if map.contains_key("image") {
            let p: PictureFill = decode_map(map, cx, &[]);
            if cx.problem_count() > before {
                return None;
            }
            let (data, info) = cx.key("image", |cx| crate::model::place_picture(&p.image, cx))?;
            if info.format == crate::picture::Format::Svg {
                cx.key("image", |cx| {
                    cx.error_hint(
                        "an SVG cannot fill a shape",
                        "use a PNG or a JPEG, or place the SVG as an \"image\" behind the text",
                    );
                });
            }
            Self::Picture(data, info, p.fit)
        } else {
            cx.error_hint(
                "a fill as an object is a gradient, a pattern, a picture or a tile",
                "write {\"gradient\": \"linear\", \"stops\": [\"white\", \"accent1\"]}, {\"pattern\": \"dots\", \"color\": \"gray\"}, {\"image\": \"name.png\"} or {\"tile\": [\"DRAFT\"], \"gap\": \"4mm\"}",
            );
            return None;
        };
        (cx.problem_count() == before).then_some(fill)
    }

    fn schema(defs: &mut Defs) -> Value {
        let options = [
            Color::schema(defs),
            Gradient::schema(defs),
            Pattern::schema(defs),
            PictureFill::schema(defs),
            TileSpec::schema(defs),
            json!({ "type": "null" }),
            json!({ "const": false }),
        ];
        defs.named("Fill", |_| {
            json!({
                "description": "What fills a shape: a colour, \"none\", a gradient, a pattern, a picture or a tile.",
                "anyOf": options
            })
        })
    }
}

/// Says that a fill is fitted to the shape, whatever was asked for.
fn own_place(relative: Option<PaintBase>, cx: &mut Cx) {
    if relative == Some(PaintBase::Page) {
        cx.key("relative", |cx| {
            cx.warn("Word fits every fill to its own shape", None);
        });
    }
}

impl Gradient {
    /// The colours with their places, from 0 to 1. Those without one are
    /// spread evenly between their neighbours.
    pub fn places(&self) -> Vec<(f64, Color)> {
        let n = self.stops.len();
        let mut at: Vec<Option<f64>> = self.stops.iter().map(|s| s.at).collect();
        if let Some(first) = at.first_mut() {
            first.get_or_insert(0.0);
        }
        if let Some(last) = at.last_mut() {
            last.get_or_insert(1.0);
        }
        let mut i = 0;
        while i < n {
            // From one known place to the next.
            let next = (i + 1..n).find(|j| at[*j].is_some());
            let (Some(next), Some(a)) = (next, at[i]) else {
                break;
            };
            let b = at[next].unwrap_or(1.0).max(a);
            for (k, place) in at.iter_mut().enumerate().take(next).skip(i + 1) {
                *place = Some(a + (b - a) * (k - i) as f64 / (next - i) as f64);
            }
            i = next;
        }
        self.stops
            .iter()
            .zip(at)
            .map(|(s, at)| (at.unwrap_or(1.0), s.color))
            .collect()
    }
}

// ---------------------------------------------------------------------------
// Shadows, lines
// ---------------------------------------------------------------------------

object! {
    /// The shadow of a shape.
    pub struct ShadowSpec {
        /// The colour, black by default.
        pub paint: Option<Color>,
        /// How much of it shows, from 0 to 1. 0.3 by default.
        pub opacity: f64 = 0.3,
        /// How soft its edge is, up to 100 points.
        pub blur: Size = Size(Length::pt(6.0)),
        /// How far it falls, up to 200 points.
        pub distance: Size = Size(Length::pt(3.0)),
        /// Where it falls: 0 to the right, 90 down.
        pub angle: f64 = 45.0,
    }
}

/// A shadow, or none.
#[derive(Debug, Clone, PartialEq)]
pub struct Shadow(pub Option<ShadowSpec>);

impl Decode for Shadow {
    fn decode(v: &Value, cx: &mut Cx) -> Option<Self> {
        match v {
            Value::Null | Value::Bool(false) => Some(Self(None)),
            Value::Bool(true) => Some(Self(Some(ShadowSpec::default()))),
            Value::Object(map) => {
                let s: ShadowSpec = decode_map(map, cx, &[]);
                let mut ok = true;
                for (key, wrong, message) in [
                    (
                        "opacity",
                        !(0.0..=1.0).contains(&s.opacity),
                        "how much of a shadow shows is a number from 0 to 1",
                    ),
                    (
                        "blur",
                        s.blur.0.0 > 100.0,
                        "a shadow has a soft edge of at most 100 points",
                    ),
                    (
                        "distance",
                        s.distance.0.0 > 200.0,
                        "a shadow falls at most 200 points far",
                    ),
                    (
                        "angle",
                        !(-360.0..=360.0).contains(&s.angle),
                        "a direction is a number of degrees from -360 to 360",
                    ),
                ] {
                    if wrong {
                        cx.key(key, |cx| cx.error(message, None));
                        ok = false;
                    }
                }
                ok.then_some(Self(Some(s)))
            }
            _ => {
                cx.expected("true, false or a shadow", v);
                None
            }
        }
    }

    fn schema(defs: &mut Defs) -> Value {
        json!({ "anyOf": [{ "type": "boolean" }, ShadowSpec::schema(defs), { "type": "null" }] })
    }
}

keyword! {
    /// What stands at the end of a line.
    pub enum Tip {
        /// Nothing.
        None = "none",
        /// An open arrow head.
        Arrow = "arrow",
        /// A filled arrow head.
        Triangle = "triangle",
        /// A filled arrow head with a notch.
        Stealth = "stealth",
        /// A dot.
        Circle = "circle" | "oval",
        /// A diamond.
        Diamond = "diamond",
    }
}

/// What the document says about an end of a line: what stands there. Medu
/// names the points themselves this way, which are taken for `from` and `to`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct LineEnd(pub Tip);

impl Decode for LineEnd {
    fn decode(v: &Value, cx: &mut Cx) -> Option<Self> {
        if v.is_array() {
            cx.error_hint(
                "where this line begins or ends is said twice",
                "\"start\" and \"end\" as points are the same as \"from\" and \"to\"; use one of them",
            );
            return None;
        }
        Tip::decode(v, cx).map(Self)
    }

    fn schema(defs: &mut Defs) -> Value {
        json!({ "anyOf": [Tip::schema(defs), RelPoint::schema(defs)] })
    }
}

impl Tip {
    /// Its name in the file.
    pub fn name(self) -> Option<&'static str> {
        Some(match self {
            Self::None => return None,
            Self::Arrow => "arrow",
            Self::Triangle => "triangle",
            Self::Stealth => "stealth",
            Self::Circle => "oval",
            Self::Diamond => "diamond",
        })
    }
}

keyword! {
    /// The way a line takes.
    pub enum Route {
        /// Straight.
        Straight = "straight",
        /// With right angles.
        Elbow = "elbow",
        /// With a bend.
        Curved = "curved",
    }
}

keyword! {
    /// A side of an element.
    pub enum Side {
        /// The top.
        Top = "top",
        /// The right.
        Right = "right",
        /// The bottom.
        Bottom = "bottom",
        /// The left.
        Left = "left",
    }
}

object! {
    /// An element of the same group, and the side a line meets it at.
    pub struct AtSide {
        /// The name of the element.
        pub shape: String,
        /// The side. By default the one that faces the other end.
        pub side: Option<Side>,
    }
    required(shape)
}

/// Where a line begins or ends.
#[derive(Debug, Clone, PartialEq)]
pub enum End {
    /// At a point.
    At(RelPoint),
    /// At an element of the same group.
    Named(AtSide),
}

impl Decode for End {
    fn decode(v: &Value, cx: &mut Cx) -> Option<Self> {
        match v {
            Value::String(s) => Some(Self::Named(AtSide {
                shape: s.clone(),
                side: None,
            })),
            Value::Object(_) => AtSide::decode(v, cx).map(Self::Named),
            Value::Array(_) => RelPoint::decode(v, cx).map(Self::At),
            _ => {
                cx.expected("a point as [x, y] or the name of an element", v);
                None
            }
        }
    }

    fn schema(defs: &mut Defs) -> Value {
        json!({ "anyOf": [RelPoint::schema(defs), { "type": "string" }, AtSide::schema(defs)] })
    }
}

keyword! {
    /// Mirrored along which direction.
    pub enum Flip {
        /// Left and right change places.
        Horizontal = "horizontal",
        /// Top and bottom change places.
        Vertical = "vertical",
        /// Both.
        Both = "both",
    }
}

// ---------------------------------------------------------------------------
// Shapes
// ---------------------------------------------------------------------------

object! {
    /// A shape.
    pub struct ShapeSpec {
        /// The name of the shape: "rounded", "pill", "triangle", "diamond", "arrow_right", "arrow_left", "arrow_up", "arrow_down", "chevron", "pentagon", "tag", "star", "hexagon", "cloud", "callout", "heart", "plus", or one of DrawingML such as "flowChartDecision".
        pub shape: String,
        /// What the shape holds.
        pub content: Content,
        /// The width: a length, or a share of the width available such as "50%". With content it is all of it by default.
        pub width: Option<Width>,
        /// The height. Left out, a shape with content is as high as that needs. For one that floats and is measured from the page or its margins ("y_from") also a share such as "100%".
        pub height: Option<Width>,
        /// How far corners are rounded; for a circle half its width.
        pub radius: Option<Size>,
        /// For a callout: the point it points at, seen from its top left corner.
        pub tip: Option<RelPoint>,
        /// The length of a line: a length, or a share such as "100%".
        pub length: Option<Width>,
        /// The direction of a line with a length: degrees, or a text such as "0.25turn"; 0 to the right, 90 down.
        pub angle: Option<crate::moved::Angle>,
        /// Where a line begins: a point [x, y], or in a group the name of an element.
        pub from: Option<End>,
        /// Where a line ends.
        pub to: Option<End>,
        /// What stands at the beginning of a line: "arrow", "triangle", "stealth", "circle" or "diamond".
        pub start: LineEnd,
        /// What stands at the end of a line.
        pub end: LineEnd,
        /// The way a line takes: "straight", "elbow" (with right angles) or "curved".
        pub route: Route,
        /// The corners of a polygon, each as [x, y].
        pub points: Vec<RelPoint>,
        /// Instead of points: how many equal sides a polygon has, 3 to 100.
        pub sides: Option<u32>,
        /// With sides: the width of the circle around the polygon.
        pub size: Option<Size>,
        /// The outline of a curve: steps, or a string in the notation of SVG paths.
        pub path: CurvePath,
        /// The width and height of the area a curve was drawn in, such as [24, 24] for an icon.
        pub view: Option<RelPoint>,
        /// What fills the shape: a colour, "none", a gradient, a pattern or a picture.
        pub fill: Option<Fill>,
        /// What is filled where the outline of a polygon or a curve crosses itself: "non_zero" (all it goes around, the default) or "even_odd" (what it goes around twice stays empty).
        pub fill_rule: FillRule,
        /// The line around the shape. By default a thin one if nothing fills the shape.
        pub stroke: Stroke,
        /// How much of the fill and the line shows, from 0 (nothing) to 1.
        pub opacity: Option<f64>,
        /// Whether the shape throws a shadow, or how it looks.
        pub shadow: Option<Shadow>,
        /// A turn clockwise, in degrees. The content turns with the shape.
        pub rotate: Option<f64>,
        /// Mirrored: "horizontal", "vertical" or "both".
        pub flip: Option<Flip>,
        /// The distance from the edge to the content, 5 points by default.
        pub inset: Option<Sides<Size>>,
        /// How far a rectangle reaches beyond its size on each side.
        pub outset: Option<Sides<Size>>,
        /// Where content stands that is less high than the shape.
        pub valign: Option<VAlign>,
        /// The colour of the text. By default white on a dark fill.
        pub color: Option<Color>,
        /// The name Word shows for the shape. In a group lines find it by this name.
        pub name: Option<String>,
        /// A description for those who cannot see the shape.
        pub alt: Option<String>,
        /// Where a click on the shape leads: a web address, or "#" and a label of this document.
        pub link: Option<LinkTo>,
        /// Whether the shape is decoration only, and is passed over when the document is read aloud.
        pub decorative: bool,
        /// For a shape that stands as a block: where it stands if it is narrower than the space.
        pub align: Option<HAlign>,
        /// For a shape that stands as a block: the space above.
        pub above: Option<Size>,
        /// For a shape that stands as a block: the space below.
        pub below: Option<Size>,
    }
    flatten(place: Floating)
}

/// What a shape looks like.
#[derive(Debug, Clone, PartialEq)]
pub enum Form {
    /// One of the shapes Word knows by name.
    Preset(&'static str),
    /// A line, with the way it takes if both its ends are known.
    Line(Option<Vec<PathItem>>),
    /// An outline, and the area it was drawn in: its corner and its size.
    Outline(Vec<PathItem>, Point, (f64, f64)),
}

/// A shape, read and checked.
#[derive(Debug, Clone, PartialEq)]
pub struct Shape {
    /// The name of the element.
    pub tag: &'static str,
    /// What the document says.
    pub spec: ShapeSpec,
    /// What it looks like.
    pub form: Form,
    /// For a line that holds on to what it joins: how it does.
    pub glue: Option<Box<Glue>>,
    /// The number lines of the same drawing know it by.
    pub mark: Option<u32>,
    /// For a box in a line of text: how it stands there.
    pub in_line: Option<Box<crate::inline_box::InLine>>,
    /// How it is turned in space, if it is slanted or mirrored.
    pub tilt: Option<Tilt>,
    /// Whether left and right change places, beside what the document says.
    pub mirror: bool,
    /// How its text runs.
    pub flow: TextFlow,
}

/// How the text of a shape runs where that is not as usual.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct TextFlow {
    /// The direction of its lines. Programs that turn no text with a shape
    /// can show lines that run up or down.
    pub lines: Lines,
    /// Whether the shape may grow with its text though it has a height: that
    /// was a guess.
    pub loose: bool,
}

/// The direction of lines.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum Lines {
    /// As usual.
    #[default]
    Level,
    /// From top to bottom.
    Down,
    /// From bottom to top.
    Up,
}

/// Three turns in space that slant a shape or mirror it, in degrees, in the
/// order Word takes them: around the upright axis, around the level one, and
/// in the plane of the page, against the clock.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tilt {
    /// Around the upright axis.
    pub lon: f64,
    /// Around the level axis.
    pub lat: f64,
    /// In the plane of the page.
    pub rev: f64,
    /// What becomes of a point through all three: two rows of two numbers.
    pub of: [f64; 4],
}

/// The room a drawing can take shares of, in points.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Room {
    /// The width.
    pub width: f64,
    /// The height, or zero if there is none to take a share of.
    pub height: f64,
}

/// The words for shapes, and their names in the file.
const WORDS: &[(&str, &str)] = &[
    ("rounded", "roundRect"),
    ("pill", "roundRect"),
    ("triangle", "triangle"),
    ("diamond", "diamond"),
    ("arrow_right", "rightArrow"),
    ("arrow_left", "leftArrow"),
    ("arrow_up", "upArrow"),
    ("arrow_down", "downArrow"),
    ("chevron", "chevron"),
    ("pentagon", "pentagon"),
    ("tag", "homePlate"),
    ("star", "star5"),
    ("hexagon", "hexagon"),
    ("cloud", "cloud"),
    ("callout", "wedgeRoundRectCallout"),
    ("heart", "heart"),
    ("plus", "plus"),
    ("rect", "rect"),
    ("ellipse", "ellipse"),
    ("circle", "ellipse"),
];

/// The shapes that point at something, which `tip` names.
const CALLOUTS: &[&str] = &[
    "wedgeRectCallout",
    "wedgeRoundRectCallout",
    "wedgeEllipseCallout",
    "cloudCallout",
];

fn preset_of(word: &str) -> Option<&'static str> {
    let t = word.trim();
    let short = t.to_ascii_lowercase().replace(['-', ' '], "_");
    WORDS
        .iter()
        .find(|(w, _)| *w == short)
        .map(|(_, name)| *name)
        .or_else(|| kheru_ooxml::drawing::preset(t))
}

/// Reports a problem with a property.
fn wrong(cx: &mut Cx, key: &str, message: impl Into<String>, hint: Option<&str>) {
    cx.key(key, |cx| cx.error(message, hint.map(str::to_owned)));
}

/// Checks the name of something drawn.
pub(crate) fn check_name(name: Option<&str>, cx: &mut Cx) {
    if let Some(n) = name
        && (n.trim().is_empty()
            || n.chars().count() > 200
            || n.chars().any(char::is_control)
            || !storable(n))
    {
        wrong(
            cx,
            "name",
            "a name has 1 to 200 characters, on one line",
            None,
        );
    }
}

/// Checks what shapes, lines and groups say about themselves.
pub(crate) fn check_look(
    name: Option<&str>,
    alt: Option<&str>,
    decorative: bool,
    rotate: Option<f64>,
    cx: &mut Cx,
) {
    check_name(name, cx);
    if alt.is_some_and(|a| a.chars().count() > 2000) {
        wrong(cx, "alt", "a description has at most 2000 characters", None);
    }
    if decorative && alt.is_some_and(|a| !a.trim().is_empty()) {
        wrong(
            cx,
            "alt",
            "a drawing that is decoration only has no description: it is passed over when the document is read aloud",
            Some("remove \"alt\", or remove \"decorative\""),
        );
    }
    if rotate.is_some_and(|r| !(-360.0..=360.0).contains(&r)) {
        wrong(
            cx,
            "rotate",
            "a turn is a number of degrees from -360 to 360",
            None,
        );
    }
}

/// Checks the width and the height of something drawn.
pub(crate) fn check_size(
    width: Option<Width>,
    height: Option<Width>,
    place: &Floating,
    cx: &mut Cx,
) {
    let in_group = cx.in_group > 0;
    for (key, v) in [("width", width), ("height", height)] {
        let message = match v {
            None => continue,
            Some(Width::Auto) if key == "height" => continue,
            Some(Width::Auto | Width::Fraction(_)) => {
                format!("the {key} of a drawing is a length or a share such as \"50%\"")
            }
            Some(Width::Fixed(l)) if l.0 <= 0.0 => format!("a drawing needs a {key} above zero"),
            Some(Width::Ratio(_)) if in_group => {
                "in a group sizes are lengths: there is nothing to take a share of".to_owned()
            }
            Some(Width::Ratio(r)) if r <= 0.0 => format!("a drawing needs a {key} above zero"),
            Some(Width::Ratio(_))
                if key == "height"
                    && !(place.floats()
                        && matches!(place.y_from, Some(YFrom::Page | YFrom::Margin))) =>
            {
                cx.key(key, |cx| {
                    cx.error_hint(
                        "a share of the height is one of the page or its margins",
                        "let the drawing float (\"wrap\": \"front\" or \"behind\") and set \"y_from\" to \"page\" or \"margin\"",
                    );
                });
                continue;
            }
            Some(_) => continue,
        };
        wrong(cx, key, message, None);
    }
}

/// Reports a line that drawings cannot have.
pub(crate) fn check_stroke(stroke: &Stroke, cx: &mut Cx) {
    if matches!(stroke, Stroke::Line(l) if l.dash == crate::values::Dash::Wavy) {
        wrong(
            cx,
            "stroke",
            "a line that is drawn cannot be a wave",
            Some("use \"dotted\", \"dashed\" or \"dash_dotted\""),
        );
    }
}

/// Whether the element is a shape or a group.
pub fn is_drawn(tag: &str) -> bool {
    matches!(tag, "group" | "barcode") || SHAPE_ELEMENTS.iter().any(|(t, _)| *t == tag)
}

/// The schema of a shape: the properties this element takes.
pub fn shape_schema(tag: &str, defs: &mut Defs) -> Value {
    defs.named(&format!("Shape_{tag}"), |defs| {
        let mut props = Map::new();
        ShapeSpec::field_schemas(defs, &mut props);
        props.retain(|key, _| takes(tag, key));
        json!({ "type": "object", "properties": props })
    })
}

/// How wide a text is, in heights of its letters. A rough measure: the
/// shape of the watermark is cut to it, and Word fits the letters in.
pub(crate) fn rough_width(text: &str) -> f64 {
    text.chars()
        .map(|c| match c {
            ' ' | 'i' | 'j' | 'l' | 'I' | '.' | ',' | ':' | ';' | '\'' | '!' | '|' => 0.28,
            'f' | 't' | 'r' | '(' | ')' | '-' | '/' | '"' => 0.36,
            'm' | 'w' | 'M' | 'W' | '@' | '%' => 0.88,
            c if c.is_ascii_uppercase() => 0.66,
            c if c.is_ascii() => 0.53,
            // Letters of other scripts; those of East Asia are square.
            c if (c as u32) >= 0x2E80 => 1.0,
            c if c.is_uppercase() => 0.66,
            _ => 0.55,
        })
        .sum::<f64>()
        .max(0.3)
}

/// Reports a drawing with text in a note. Word shows drawings there, but
/// ends when it opens a file in which one of them has text.
pub(crate) fn no_words_in_note(what: &str, cx: &mut Cx) {
    if cx.in_note {
        cx.error_hint(
            format!("a {what} with text cannot stand in a note"),
            "Word cannot open such a file; place it in the text of the document, or write its text beside it",
        );
    }
}

/// Whether drawings can stand here: not in the text of each other.
pub(crate) fn stands_here(what: &str, cx: &mut Cx) -> bool {
    if cx.in_shape {
        cx.error_hint(
            format!("a {what} cannot stand inside the text of a shape"),
            "Word does not allow it; put both into a \"group\", one on top of the other",
        );
        return false;
    }
    true
}

/// Reads a shape. As a block it also gives the properties of the paragraph
/// that holds it.
pub(crate) fn decode_shape(
    tag: &str,
    map: &Map<String, Value>,
    cx: &mut Cx,
    block: bool,
) -> Option<(Shape, ParProps)> {
    let tag = SHAPE_ELEMENTS.iter().find(|(t, _)| *t == tag)?.0;
    if !stands_here(tag, cx) {
        return None;
    }
    let before = cx.problem_count();
    // What belongs to another shape is told apart from what is unknown.
    let mut names = Vec::new();
    ShapeSpec::field_names(&mut names);
    let mut unknown = std::collections::HashSet::new();
    let given_keys: Vec<String> = map.keys().cloned().collect();
    for key in &given_keys {
        let k = key.replace('-', "_");
        if k == "type" || takes(tag, &k) {
            continue;
        }
        unknown.insert(key.as_str());
        // Looks of text go on to the words in it.
        if matches!(crate::adapt::passes("Boxed", &k), Some(None)) {
            if !takes(tag, "content") {
                cx.key(key, |cx| {
                    cx.warn("has no effect: there are no words in it", None)
                });
            }
            continue;
        }
        let owners: Vec<&str> = SHAPE_ELEMENTS
            .iter()
            .map(|(t, _)| *t)
            .filter(|t| takes(t, &k))
            .collect();
        cx.key(key, |cx| {
            if owners.is_empty() {
                let own: Vec<&str> = names.iter().copied().filter(|n| takes(tag, n)).collect();
                let hint = cx.suggest(&k, &own);
                cx.error(
                    format!("unknown property \"{}\" in {tag}", shorten(key)),
                    hint,
                );
            } else {
                cx.error(
                    format!("a {tag} has no \"{}\"", shorten(key)),
                    Some(format!("that belongs to: {}", owners.join(", "))),
                );
            }
        });
    }
    // Medu names the ends of a line "start" and "end"; as points they are
    // taken for "from" and "to".
    let mut map = std::borrow::Cow::Borrowed(map);
    if !unknown.is_empty() {
        map = std::borrow::Cow::Owned(
            map.iter()
                .filter(|(k, _)| !unknown.contains(k.as_str()))
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect(),
        );
    }
    if tag == "line" {
        for (old, new) in [("start", "from"), ("end", "to")] {
            if map.get(old).is_some_and(Value::is_array)
                && !map.contains_key(new)
                && let Some(v) = map.to_mut().remove(old)
            {
                map.to_mut().insert(new.into(), v);
            }
        }
    }
    let map = map.as_ref();
    // A point can be a share of the shape, or of the room on the page if the
    // shape has no size of its own.
    let side = |key: &str, all: f64| {
        map.get(key)
            .and_then(|v| Width::decode(v, &mut Cx::new(4, 4)))
            .and_then(|w| match w {
                Width::Fixed(l) => Some(l.0),
                Width::Ratio(r) => Some(r * all),
                _ => None,
            })
            .unwrap_or(all)
    };
    cx.outline = (side("width", cx.room.0), side("height", cx.room.1));
    // What stands in the text of a shape has no place in the group around
    // it.
    let around = std::mem::replace(&mut cx.in_group, 0);
    cx.in_shape = true;
    let mut spec: ShapeSpec = decode_map(map, cx, &["type", "stroke", "content"]);
    if let Some(content) = map.get("content") {
        spec.content = words_in(tag, map, content, cx);
    }
    cx.in_shape = false;
    if let Some(stroke) = crate::values::drawn(map, cx) {
        spec.stroke = stroke;
    }
    cx.in_group = around;
    spec.settle_size(tag, cx);
    let grown = cx.grown;
    if grown != 1.0 {
        // The group makes its form larger, and Word nothing else.
        let mut inset = spec.inset.unwrap_or(Sides::all(Size(Length::pt(INSET))));
        for side in [
            &mut inset.left,
            &mut inset.right,
            &mut inset.top,
            &mut inset.bottom,
        ] {
            side.0.0 *= grown;
        }
        spec.inset = Some(inset);
        thicken(&mut spec.stroke, tag, &spec.fill, grown);
    }
    let given = [
        spec.align.is_some(),
        spec.above.is_some(),
        spec.below.is_some(),
    ];
    spec.place.check(tag, block, given, cx);
    crate::model::check_place_words(map, cx);
    check_look(
        spec.name.as_deref(),
        spec.alt.as_deref(),
        spec.decorative,
        spec.rotate,
        cx,
    );
    check_size(spec.width, spec.height, &spec.place, cx);
    check_stroke(&spec.stroke, cx);
    if spec.opacity.is_some_and(|o| !(0.0..=1.0).contains(&o)) {
        wrong(
            cx,
            "opacity",
            "how much of a shape shows is a number from 0 to 1",
            Some("write 0.5 for half"),
        );
    }
    if cx.in_group > 0
        && !spec.content.0.is_empty()
        && tag != "circle"
        && spec.width.is_none()
        && !matches!(tag, "polygon" | "curve")
    {
        wrong(
            cx,
            "width",
            "in a group a shape with content needs a width",
            Some("there is no column it could be as wide as"),
        );
    }
    if cx.in_group > 0
        && !spec.content.0.is_empty()
        && tag != "circle"
        && !matches!(spec.height, Some(Width::Fixed(_)))
        && !matches!(tag, "polygon" | "curve")
    {
        wrong(
            cx,
            "height",
            "in a group a shape with content needs a height",
            Some("Word does not fit the height of a shape in a group to its text"),
        );
    }
    if !spec.content.0.is_empty() {
        no_words_in_note(tag, cx);
    }
    if let Some(first) = spec.content.0.first() {
        // The text of something round stands in the largest box inside it.
        let (w, h, share) = match tag {
            "rect" | "textbox" => (spec.width, spec.height, 1.0),
            "ellipse" => (spec.width, spec.height, std::f64::consts::FRAC_1_SQRT_2),
            "circle" => {
                let side = Width::Fixed(Length::pt(spec.radius.map_or(30.0, |r| r.0.0 * 2.0)));
                (Some(side), Some(side), std::f64::consts::FRAC_1_SQRT_2)
            }
            _ => (None, None, 1.0),
        };
        // Word shows nothing of a line that does not fit at all. Text
        // smaller than this is set on purpose, and says so.
        let line = match first {
            Block::Par(p) if p.text.plain().trim().is_empty() => 0.0,
            Block::Par(p) => match p.props.size {
                Some(s) if says_size(map) => s.0.0,
                // Nobody asked for more than that some of it is seen.
                Some(s) => s.0.0 * 6.0 / 11.0,
                None => 6.0 * grown.min(1.0),
            },
            _ => 0.0,
        };
        let edges = spec.inset.map_or([2.0 * INSET; 2], |s| {
            [s.left.0.0 + s.right.0.0, s.top.0.0 + s.bottom.0.0]
        });
        let key = if tag == "circle" { "radius" } else { "height" };
        if let Some(Width::Fixed(h)) = h
            && h.0 > 0.0
            && h.0 * grown * share - edges[1] < line
        {
            wrong(
                cx,
                key,
                "this is too low for a line of text: Word would show none of it",
                Some(if tag == "circle" {
                    "make it larger, or set \"inset\" to 0"
                } else {
                    "make it higher, set \"inset\" to 0, or leave out \"height\""
                }),
            );
        } else if let Some(Width::Fixed(w)) = w
            && w.0 > 0.0
            && w.0 * grown * share - edges[0] < line.min(6.0)
        {
            wrong(
                cx,
                if tag == "circle" { "radius" } else { "width" },
                "this is too narrow for text",
                Some("make it wider, or set \"inset\" to 0"),
            );
        }
    }
    // What could not be read is not missing as well.
    if matches!(tag, "polygon" | "curve") && cx.problem_count() > before {
        return None;
    }
    let form = form_of(tag, &spec, cx);
    if cx.problem_count() > before {
        return None;
    }
    let par = spec.place.paragraph(spec.align, spec.above, spec.below);
    Some((
        Shape {
            tag,
            spec,
            form: form?,
            glue: None,
            tilt: None,
            mirror: false,
            flow: crate::shape::TextFlow::default(),
            mark: None,
            in_line: None,
        },
        par,
    ))
}

/// Whether a shape or the first thing in it says how large its words are.
fn says_size(map: &Map<String, Value>) -> bool {
    let first = match map.get("content") {
        Some(Value::Array(a)) => a.first(),
        v => v,
    };
    let inner = first.and_then(Value::as_object);
    map.contains_key("size") || inner.is_some_and(|m| m.contains_key("size"))
}

/// Reads the words of a shape, larger if a group makes the shape larger.
fn words_in(tag: &str, map: &Map<String, Value>, content: &Value, cx: &mut Cx) -> Content {
    let (room, em, grown) = (cx.room, cx.em, cx.grown);
    let handed = cx.handed.clone();
    cx.room = crate::room::in_shape(tag, map, cx);
    cx.grown = 1.0;
    let larger;
    let mut content = content;
    if grown != 1.0 || cx.size_from == crate::decode::SizeFrom::Grown {
        let (mut all, whole) = match content {
            Value::Array(all) => (all.clone(), true),
            one => (vec![one.clone()], false),
        };
        crate::moved::sized(&mut all, grown, em, cx);
        larger = match all.pop() {
            Some(one) if !whole => one,
            last => Value::Array(all.into_iter().chain(last).collect()),
        };
        content = &larger;
    }
    let out = cx.key("content", |cx| Content::decode(content, cx));
    (cx.room, cx.em, cx.grown, cx.handed) = (room, em, grown, handed);
    out.unwrap_or_default()
}

/// Makes the line around a drawing thicker.
pub(crate) fn thicken(stroke: &mut Stroke, tag: &str, fill: &Option<Fill>, by: f64) {
    let line = match stroke {
        Stroke::Line(l) => l,
        Stroke::None => return,
        Stroke::Unset => {
            let filled = !matches!(fill, None | Some(Fill::None));
            if tag != "line" && (filled || tag == "textbox" || tag == "image") {
                return;
            }
            *stroke = Stroke::Line(crate::values::Line::default());
            let Stroke::Line(l) = stroke else { return };
            l
        }
    };
    let now = line.thickness.map_or(1.0, |t| t.0.0);
    line.thickness = Some(Size(Length::pt((now * by).min(MAX_SIDE))));
}

impl ShapeSpec {
    /// Brings the ways to say how large something is to one: a circle by its
    /// width, an ellipse by its radius, a rectangle that reaches further.
    fn settle_size(&mut self, tag: &str, cx: &mut Cx) {
        let points = |s: f64| Size(Length::pt(s));
        match tag {
            "circle" => {
                let width = self.width.take();
                if width.is_some() && self.radius.is_some() {
                    wrong(
                        cx,
                        "width",
                        "a circle has a radius or a width, not both",
                        Some("remove one of them"),
                    );
                    return;
                }
                match width {
                    None | Some(Width::Auto) => {}
                    Some(Width::Fixed(l)) => self.radius = Some(points(l.0 / 2.0)),
                    Some(Width::Ratio(r)) if cx.in_group == 0 => {
                        self.radius = Some(points(cx.room.0 * r / 2.0));
                    }
                    Some(_) => wrong(
                        cx,
                        "width",
                        "the width of a circle is a length",
                        Some("write for example \"3cm\""),
                    ),
                }
            }
            "ellipse" => {
                if let Some(r) = self.radius.take() {
                    let both = Width::Fixed(Length::pt(r.0.0 * 2.0));
                    self.width.get_or_insert(both);
                    self.height.get_or_insert(both);
                }
            }
            _ => {}
        }
        let Some(out) = self.outset.take() else {
            return;
        };
        let all = [out.left, out.right, out.top, out.bottom].map(|s| s.0.0);
        if all.iter().any(|v| !(0.0..=500.0).contains(v)) {
            wrong(
                cx,
                "outset",
                "a shape reaches from 0 to 500 points beyond its size",
                None,
            );
            return;
        }
        let [left, right, top, bottom] = all;
        let wider = matches!(self.width, Some(Width::Fixed(_)));
        let higher = !matches!(self.height, Some(Width::Ratio(_)));
        match &mut self.width {
            Some(Width::Fixed(w)) => w.0 += left + right,
            _ if left + right > 0.0 => cx.key("outset", |cx| {
                cx.warn(
                    "has no effect on the width: the shape is as wide as the room for it",
                    Some("give it a \"width\" that is a length".into()),
                );
            }),
            _ => {}
        }
        if let Some(Width::Fixed(h)) = &mut self.height {
            h.0 += top + bottom;
        }
        // Where it has a place, that is the place of what it reaches beyond.
        for (at, more) in [
            (&mut self.place.x, if wider { left } else { 0.0 }),
            (&mut self.place.y, if higher { top } else { 0.0 }),
        ] {
            match at {
                Some(Place::Offset(l)) => l.0 -= more,
                None if cx.in_group > 0 && more > 0.0 => {
                    *at = Some(Place::Offset(Length::pt(-more)));
                }
                _ => {}
            }
        }
        // The content stays where it is, and so does the shape around it.
        let mut inset = self.inset.unwrap_or(Sides::all(points(INSET)));
        for (side, more) in [
            (&mut inset.left, left),
            (&mut inset.right, right),
            (&mut inset.top, top),
            (&mut inset.bottom, bottom),
        ] {
            side.0.0 += more;
        }
        self.inset = Some(inset);
    }
}

/// What a shape looks like, if it says enough.
fn form_of(tag: &str, spec: &ShapeSpec, cx: &mut Cx) -> Option<Form> {
    match tag {
        "rect" | "textbox" => Some(Form::Preset(if spec.radius.is_some_and(|r| r.0.0 > 0.0) {
            "roundRect"
        } else {
            "rect"
        })),
        "ellipse" | "circle" => {
            if tag == "circle" && spec.radius.is_some_and(|r| r.0.0 <= 0.0) {
                wrong(cx, "radius", "a circle needs a radius above zero", None);
            }
            Some(Form::Preset("ellipse"))
        }
        "shape" => {
            let Some(name) = preset_of(&spec.shape) else {
                let names: Vec<&str> = WORDS.iter().map(|(w, _)| *w).collect();
                if spec.shape.is_empty() {
                    cx.error_hint(
                        "a shape needs the property \"shape\": its name",
                        "write for example \"shape\": \"star\"",
                    );
                } else {
                    let hint = suggest(&spec.shape.to_ascii_lowercase(), &names)
                        .or_else(|| suggest(&spec.shape, kheru_ooxml::drawing::PRESETS))
                        .or_else(|| Some(format!("use one of: {}", names.join(", "))));
                    cx.key("shape", |cx| {
                        cx.error(
                            format!("there is no shape \"{}\"", shorten(&spec.shape)),
                            hint,
                        );
                    });
                }
                return None;
            };
            if spec.radius.is_some() && name != "roundRect" {
                wrong(
                    cx,
                    "radius",
                    "only \"rounded\" has corners to round",
                    Some("remove \"radius\""),
                );
            }
            if spec.tip.is_some() && !CALLOUTS.contains(&name) {
                wrong(
                    cx,
                    "tip",
                    "only a callout points at something",
                    Some(
                        "use \"callout\", \"wedgeRectCallout\", \"wedgeEllipseCallout\" or \"cloudCallout\"",
                    ),
                );
            }
            Some(Form::Preset(name))
        }
        "line" => line_form(spec, cx),
        "polygon" => {
            let items = match (spec.points.is_empty(), spec.sides) {
                (false, None) => {
                    if !(3..=curve::MAX_STEPS).contains(&spec.points.len()) {
                        wrong(
                            cx,
                            "points",
                            format!("a polygon has 3 to {} corners", curve::MAX_STEPS),
                            None,
                        );
                        return None;
                    }
                    if spec.size.is_some() {
                        wrong(
                            cx,
                            "size",
                            "this belongs to a polygon with equal sides",
                            Some("use \"width\" and \"height\" with points"),
                        );
                    }
                    curve::closed(spec.points.iter().map(|p| Point::new(p.0, p.1)))
                }
                (true, Some(n)) => {
                    if !(3..=100).contains(&n) {
                        wrong(cx, "sides", "a polygon has 3 to 100 equal sides", None);
                        return None;
                    }
                    let size = spec.size.map_or(72.0, |s| s.0.0);
                    if size <= 0.0 {
                        wrong(cx, "size", "a polygon needs a size above zero", None);
                        return None;
                    }
                    curve::regular_polygon(n, size)
                }
                _ => {
                    cx.error_hint(
                        "a polygon has \"points\" or \"sides\"",
                        "write \"points\": [[0, 0], [60, 0], [30, 50]] or \"sides\": 6",
                    );
                    return None;
                }
            };
            outline("points", items, None, spec, cx)
        }
        "curve" => {
            let items = spec.path.build();
            outline("path", items, spec.view, spec, cx)
        }
        _ => None,
    }
}

/// An outline and the area it was drawn in.
fn outline(
    key: &str,
    items: Vec<PathItem>,
    view: Option<RelPoint>,
    spec: &ShapeSpec,
    cx: &mut Cx,
) -> Option<Form> {
    if items.len() > curve::MAX_STEPS + 1 {
        wrong(
            cx,
            key,
            format!("an outline has at most {} pieces", curve::MAX_STEPS),
            None,
        );
        return None;
    }
    if !cx.count_elements(items.len() / 4) {
        return None;
    }
    if spec.fill_rule == FillRule::NonZero && items.len() > 4 {
        // Every piece is held against every other one.
        let n = crate::winding::count(&items);
        if !crate::winding::can(n) {
            if spec.fill.as_ref().is_some_and(|f| *f != Fill::None) {
                cx.key(key, |cx| {
                    cx.warn(
                        "the outline has many pieces: where it crosses itself, what it goes around twice stays empty",
                        None,
                    );
                });
            }
        } else if !cx.count_elements(n * n / 2000) {
            return None;
        }
    }
    let Some((min, max)) = curve::bounds(&items) else {
        wrong(
            cx,
            key,
            "this outline draws nothing",
            Some("write for example \"path\": \"M 0 0 L 100 50\""),
        );
        return None;
    };
    let (corner, size) = match view {
        Some(v) => {
            if v.0 <= 0.0 || v.1 <= 0.0 {
                wrong(
                    cx,
                    "view",
                    "the area a curve was drawn in is larger than zero",
                    None,
                );
                return None;
            }
            if min.x < -MAX_REACH * v.0
                || min.y < -MAX_REACH * v.1
                || max.x > MAX_REACH * v.0
                || max.y > MAX_REACH * v.1
            {
                wrong(
                    cx,
                    "view",
                    "the outline leads far beyond the area it was drawn in",
                    Some("give the width and the height of the whole drawing, such as [24, 24]"),
                );
                return None;
            }
            (Point::ZERO, (v.0, v.1))
        }
        None => (min, (max.x - min.x, max.y - min.y)),
    };
    let sized = [spec.width, spec.height]
        .iter()
        .any(|v| matches!(v, Some(Width::Fixed(_) | Width::Ratio(_))));
    if !sized && (size.0 > MAX_SIDE || size.1 > MAX_SIDE) {
        wrong(
            cx,
            key,
            "a drawing is at most 1584 points (22 inches) wide and high",
            Some("set \"width\" to bring the outline to size"),
        );
        return None;
    }
    if !(size.0 / size.1.max(1.0e-6) < 1.0e6 && size.1 / size.0.max(1.0e-6) < 1.0e6)
        && sized
        && !(size.0 == 0.0 || size.1 == 0.0)
    {
        wrong(
            cx,
            key,
            "this outline is too thin to be brought to size",
            None,
        );
        return None;
    }
    Some(Form::Outline(items, corner, size))
}

/// The way of a line whose ends are points. Ends at elements are found
/// when the whole group is known.
fn line_form(spec: &ShapeSpec, cx: &mut Cx) -> Option<Form> {
    if spec.length.is_some() || spec.angle.is_some() {
        if spec.to.is_some() {
            wrong(
                cx,
                "to",
                "a line has an end, or a length and a direction, not both",
                Some("remove \"to\", or remove \"length\" and \"angle\""),
            );
            return None;
        }
        match spec.length {
            None if cx.in_group > 0 => {
                wrong(
                    cx,
                    "angle",
                    "in a group a line with a direction needs a length",
                    Some("add \"length\": there is no column it could be as long as"),
                );
            }
            Some(Width::Auto | Width::Fraction(_)) => {
                wrong(
                    cx,
                    "length",
                    "the length of a line is a length or a share such as \"50%\"",
                    None,
                );
            }
            Some(Width::Ratio(_)) if cx.in_group > 0 => {
                wrong(
                    cx,
                    "length",
                    "in a group sizes are lengths: there is nothing to take a share of",
                    None,
                );
            }
            Some(Width::Fixed(l)) if l.0 <= 0.0 => {
                wrong(cx, "length", "a line needs a length above zero", None);
            }
            Some(Width::Ratio(r)) if r <= 0.0 => {
                wrong(cx, "length", "a line needs a length above zero", None);
            }
            _ => {}
        }
        if spec.route != Route::Straight {
            wrong(
                cx,
                "route",
                "a line with a length and a direction is straight",
                Some("give the ends with \"from\" and \"to\""),
            );
        }
        if cx.in_group > 0
            && let (Some(End::At(p)), Some(Width::Fixed(l))) = (&spec.from, spec.length)
        {
            let (sin, cos) = spec.angle.map_or(0.0, |a| a.0).to_radians().sin_cos();
            let from = Point::new(p.0, p.1);
            return Some(Form::Line(Some(vec![
                PathItem::Move(from),
                PathItem::Line(Point::new(p.0 + cos * l.0, p.1 + sin * l.0)),
            ])));
        }
        if spec.from.is_some() && cx.in_group == 0 {
            wrong(
                cx,
                "from",
                "a line with a length begins where it stands",
                Some("remove \"from\", or give \"to\" instead of \"length\""),
            );
        }
        return Some(Form::Line(None));
    }
    for (key, end) in [("from", &spec.from), ("to", &spec.to)] {
        if matches!(end, Some(End::Named(_))) && cx.in_group == 0 {
            wrong(
                cx,
                key,
                "only a line in a group can lead to an element",
                Some(
                    "put the line and the elements into the \"elements\" of a \"group\", or give a point [x, y]",
                ),
            );
            return None;
        }
    }
    let at = |end: &Option<End>| match end {
        Some(End::At(p)) => Some(Point::new(p.0, p.1)),
        None => Some(Point::ZERO),
        Some(End::Named(_)) => None,
    };
    match (&spec.from, &spec.to) {
        (None, None) if cx.in_group > 0 => {
            cx.error_hint(
                "a line in a group needs its ends",
                "write \"from\" and \"to\", each a point [x, y] or the name of an element",
            );
            None
        }
        (None, None) => Some(Form::Line(None)),
        (Some(_), None) => {
            cx.error("a line that begins somewhere needs \"to\" as well", None);
            None
        }
        (from, to) => match (at(from), at(to)) {
            (Some(a), Some(b)) => {
                if a == b {
                    wrong(cx, "to", "this line ends where it begins", None);
                    return None;
                }
                if (a.x - b.x).abs() > MAX_SIDE || (a.y - b.y).abs() > MAX_SIDE {
                    wrong(
                        cx,
                        "to",
                        "a drawing is at most 1584 points (22 inches) wide and high",
                        None,
                    );
                    return None;
                }
                Some(Form::Line(Some(way(a, None, b, None, spec.route))))
            }
            // Found when the group is read.
            _ => Some(Form::Line(None)),
        },
    }
}

/// The way of a line from one point to another. A side says in which
/// direction the line leaves.
fn way(a: Point, from: Option<Side>, b: Point, to: Option<Side>, route: Route) -> Vec<PathItem> {
    let (level_a, level_b) = (glue::level(from, a, b), glue::level(to, a, b));
    let mut items = vec![PathItem::Move(a)];
    match route {
        Route::Straight => items.push(PathItem::Line(b)),
        Route::Elbow => {
            let mut bends = Vec::new();
            if level_a != level_b {
                bends.push(if level_a {
                    Point::new(b.x, a.y)
                } else {
                    Point::new(a.x, b.y)
                });
            } else if level_a {
                let x = match (from, to) {
                    (Some(Side::Right), Some(Side::Right)) => a.x.max(b.x) + glue::OUT,
                    (Some(Side::Left), Some(Side::Left)) => a.x.min(b.x) - glue::OUT,
                    _ => f64::midpoint(a.x, b.x),
                };
                bends.extend([Point::new(x, a.y), Point::new(x, b.y)]);
            } else {
                let y = match (from, to) {
                    (Some(Side::Bottom), Some(Side::Bottom)) => a.y.max(b.y) + glue::OUT,
                    (Some(Side::Top), Some(Side::Top)) => a.y.min(b.y) - glue::OUT,
                    _ => f64::midpoint(a.y, b.y),
                };
                bends.extend([Point::new(a.x, y), Point::new(b.x, y)]);
            }
            let mut last = a;
            for p in bends.into_iter().chain([b]) {
                if p != last {
                    items.push(PathItem::Line(p));
                    last = p;
                }
            }
        }
        Route::Curved => {
            let reach = (b.x - a.x).hypot(b.y - a.y) / 2.0;
            let out = |p: Point, side: Option<Side>, level: bool, other: Point| {
                let (dx, dy) = match side {
                    Some(Side::Right) => (1.0, 0.0),
                    Some(Side::Left) => (-1.0, 0.0),
                    Some(Side::Top) => (0.0, -1.0),
                    Some(Side::Bottom) => (0.0, 1.0),
                    None if level => ((other.x - p.x).signum(), 0.0),
                    None => (0.0, (other.y - p.y).signum()),
                };
                Point::new(p.x + dx * reach, p.y + dy * reach)
            };
            items.push(PathItem::Cubic(
                out(a, from, level_a, b),
                out(b, to, level_b, a),
                b,
            ));
        }
    }
    items
}

impl Shape {
    /// A box of text as large as the paper, behind the page.
    pub(crate) fn page_of_text(content: Content) -> Self {
        Self {
            tag: "textbox",
            spec: ShapeSpec {
                content,
                width: Some(Width::Ratio(1.0)),
                height: Some(Width::Ratio(1.0)),
                inset: Some(Sides::all(Size(Length::ZERO))),
                place: crate::model::behind_the_page(),
                ..ShapeSpec::default()
            },
            form: Form::Preset("rect"),
            glue: None,
            tilt: None,
            mirror: false,
            flow: crate::shape::TextFlow::default(),
            mark: None,
            in_line: None,
        }
    }

    /// The width and the height in points, and whether the height follows
    /// the content.
    pub fn size(&self, room: Room) -> (f64, f64, bool) {
        let s = &self.spec;
        let length = |v: Option<Width>, all: f64| match v {
            Some(Width::Fixed(l)) => Some(l.0),
            Some(Width::Ratio(r)) => Some(r * all),
            _ => None,
        };
        let w = length(s.width, room.width);
        let h = length(s.height, room.height);
        let has_content = !s.content.0.is_empty();
        match &self.form {
            Form::Preset(_) if self.tag == "circle" => {
                let side = s.radius.map_or(30.0, |r| r.0.0 * 2.0);
                (side, side, false)
            }
            Form::Preset(_) if has_content => {
                let w = w.unwrap_or(room.width).max(1.0);
                match h {
                    Some(h) => (w, h, false),
                    None => (w, self.rough_height(w), true),
                }
            }
            Form::Preset(_) if self.tag == "shape" => {
                let w2 = w.or(h).unwrap_or(72.0);
                (w2, h.unwrap_or(w2), false)
            }
            Form::Preset(_) => (w.unwrap_or(45.0), h.unwrap_or(30.0), false),
            Form::Line(_) => {
                let (a, b) = self.line_box(room);
                (b.x - a.x, b.y - a.y, false)
            }
            Form::Outline(_, _, (own_w, own_h)) => {
                let ratio = |a: f64, b: f64| if b > 0.0 { a / b } else { 0.0 };
                let (w, h) = match (w, h) {
                    // A straight line has no width or no height to bring
                    // to size.
                    (Some(_), None) if *own_w <= 0.0 => (*own_w, *own_h),
                    (None, Some(_)) if *own_h <= 0.0 => (*own_w, *own_h),
                    (None, None) => (*own_w, *own_h),
                    (Some(w), None) => (w, w * ratio(*own_h, *own_w)),
                    (None, Some(h)) => (h * ratio(*own_w, *own_h), h),
                    (Some(w), Some(h)) => (w, h),
                };
                (w, h, false)
            }
        }
    }

    /// Whether the shape is as wide as its text.
    pub(crate) fn hugs(&self) -> bool {
        self.in_line.is_some() && self.spec.width.is_none()
    }

    /// The size of the letters in the shape, where those around have that
    /// of `around`.
    pub(crate) fn letters(&self, around: f64) -> f64 {
        let own = self.in_line.as_ref().and_then(|b| b.props.size);
        own.map_or(around, |s| s.0.0)
    }

    /// The width and the height where it stands, in points. A box in a line
    /// of text is as large as its text with `letters` of this size; Word
    /// fits it again when it opens the file.
    pub(crate) fn size_in_line(&self, room: Room, letters: f64) -> (f64, f64) {
        let (w, h, grows) = self.size(room);
        if self.in_line.is_none() || self.spec.content.0.is_empty() {
            return (w, h);
        }
        let [l, t, r, b] = self.inset();
        let mut wide: f64 = 0.0;
        for block in &self.spec.content.0 {
            if let Block::Par(p) = block {
                let size = p.props.size.map_or(letters, |s| s.0.0);
                for line in p.text.plain().split('\n') {
                    wide = wide.max(rough_width(line) * size);
                }
            }
        }
        let w = if self.hugs() {
            (wide + l + r).min(room.width.max(1.0))
        } else {
            w
        };
        if !grows {
            return (w, h);
        }
        let only_text = self.in_line.as_ref().is_some_and(|b| b.text);
        let inner = (w - l - r).max(1.0);
        if self.hugs() || (only_text && wide <= inner) {
            return (w, self.spec.content.0.len() as f64 * letters * 1.22 + t + b);
        }
        (w, self.rough_height(w))
    }

    /// The way of a line: what was worked out, or its length and direction.
    pub fn line(&self, room: Room) -> Vec<PathItem> {
        if let Form::Line(Some(items)) = &self.form {
            return items.clone();
        }
        let l = match self.spec.length {
            Some(Width::Fixed(l)) => l.0,
            Some(Width::Ratio(r)) => room.width * r,
            _ => room.width,
        };
        let (sin, cos) = self.spec.angle.map_or(0.0, |a| a.0).to_radians().sin_cos();
        // What rounding leaves of a right angle is no slant.
        let part = |v: f64| if v.abs() < 1.0e-9 { 0.0 } else { v * l };
        vec![
            PathItem::Move(Point::ZERO),
            PathItem::Line(Point::new(part(cos), part(sin))),
        ]
    }

    fn line_box(&self, room: Room) -> (Point, Point) {
        curve::bounds(&self.line(room)).unwrap_or_default()
    }

    /// Where the shape stands in a group: its place, or where its points
    /// lie.
    fn corner(&self) -> Point {
        let room = Room {
            width: 0.0,
            height: 0.0,
        };
        let own = match &self.form {
            Form::Line(_) => self.line_box(room).0,
            Form::Outline(_, corner, _)
                if self.spec.width.is_none() && self.spec.height.is_none() =>
            {
                *corner
            }
            _ => Point::ZERO,
        };
        corner(&self.spec.place, own)
    }

    /// The distance from the edge to the content: left, top, right, bottom.
    pub fn inset(&self) -> [f64; 4] {
        self.spec.inset.map_or([INSET; 4], |s| {
            [s.left.0.0, s.top.0.0, s.right.0.0, s.bottom.0.0]
        })
    }

    /// Whether something stands at the ends of the line.
    pub fn has_tips(&self) -> bool {
        self.spec.start.0 != Tip::None || self.spec.end.0 != Tip::None
    }

    /// Whether left and right, and top and bottom, change places.
    pub fn mirrored(&self) -> (bool, bool) {
        let (across, down) = match self.spec.flip {
            None => (false, false),
            Some(Flip::Horizontal) => (true, false),
            Some(Flip::Vertical) => (false, true),
            Some(Flip::Both) => (true, true),
        };
        (across != self.mirror, down)
    }

    /// Whether text stands in the middle if nothing is said.
    pub fn centred(&self) -> bool {
        !matches!(self.tag, "rect" | "textbox")
    }

    /// The line around the shape.
    pub fn line_around(&self) -> Option<crate::values::Line> {
        match &self.spec.stroke {
            Stroke::Line(l) => Some(l.clone()),
            Stroke::None => None,
            Stroke::Unset => {
                let filled = !matches!(self.spec.fill, None | Some(Fill::None));
                (self.tag == "line" || (!filled && self.tag != "textbox")).then(|| {
                    crate::values::Line {
                        thickness: Some(Size(Length::pt(1.0))),
                        ..crate::values::Line::default()
                    }
                })
            }
        }
    }

    /// The colour of the text, if the shape has a say in it: what the
    /// document says, or white on a dark fill.
    pub fn text_color(&self, theme: &Theme) -> Option<Color> {
        if self.spec.color.is_some() {
            return self.spec.color;
        }
        let light = |c: Color| match crate::chart::rgb(c, theme) {
            _ if c == Color::Auto => 1.0,
            [r, g, b] => {
                (0.299 * f64::from(r) + 0.587 * f64::from(g) + 0.114 * f64::from(b)) / 255.0
            }
        };
        let behind = match self.spec.fill.as_ref()? {
            Fill::None | Fill::Picture(..) | Fill::Tile(_) => return None,
            Fill::Color(c) => light(*c),
            Fill::Gradient(g) => {
                g.stops.iter().map(|s| light(s.color)).sum::<f64>() / g.stops.len().max(1) as f64
            }
            Fill::Pattern(p) => p.background.map_or(1.0, light),
        };
        // What shines through is the paper.
        let shows = self.spec.opacity.unwrap_or(1.0);
        (behind * shows + (1.0 - shows) < 0.5).then_some(Color::Rgb(255, 255, 255))
    }

    /// The height the content takes, roughly. Word works it out again as
    /// soon as it lays the text out; other programs take it as it is.
    fn rough_height(&self, width: f64) -> f64 {
        let [l, t, r, b] = self.inset();
        content_height(&self.spec.content.0, (width - l - r).max(10.0)) + t + b
    }
}

/// How high a table comes out, roughly, in points.
fn table_height(t: &crate::model::Table, width: f64) -> f64 {
    use crate::model::Slot;
    let (grid, columns) = t.layout();
    let (widths, _) = crate::docx::body::column_widths(t, columns, (width * 20.0) as i32);
    // The usual style keeps a little room in each cell.
    let side = |l: f64, t: f64| Sides {
        left: Size(Length::pt(l)),
        top: Size(Length::pt(t)),
        right: Size(Length::pt(l)),
        bottom: Size(Length::pt(t)),
    };
    let usual = t.inset.unwrap_or(if t.role.plain {
        side(0.0, 0.0)
    } else {
        side(5.4, 2.0)
    });
    let between = f64::from(t.gutters().1) / 20.0;
    let mut sum: f64 = 0.0;
    for (row, slots) in t.all_rows().zip(&grid) {
        let least = row.height.map_or(0.0, |h| h.0.0);
        let mut high: f64 = if row.cells.is_empty() { 0.0 } else { 14.0 };
        for (c, slot) in slots.iter().enumerate() {
            let Slot::Start(i) = slot else { continue };
            let cell = &row.cells[usize::from(*i)].0;
            let inset = cell.inset.unwrap_or(usual);
            let wide: i32 = widths.iter().skip(c).take(usize::from(cell.colspan)).sum();
            let wide = f64::from(wide) / 20.0 - inset.left.0.0 - inset.right.0.0;
            let content = content_height(&cell.content.0, wide.max(10.0));
            let own = content + inset.top.0.0 + inset.bottom.0.0;
            // A cell over several rows is shared by them.
            high = high.max(own / f64::from(cell.rowspan.max(1)));
        }
        sum += if row.exact_height {
            least
        } else {
            high.max(least)
        } + between;
    }
    (sum - between).max(0.0)
}

/// How high blocks come out, roughly, in points.
pub(crate) fn content_height(blocks: &[Block], width: f64) -> f64 {
    let lines = |text: &str, size: f64| {
        let per_line = (width / (size * 0.5)).max(1.0);
        text.split('\n')
            .map(|l| (l.chars().count() as f64 / per_line).ceil().max(1.0))
            .sum::<f64>()
            * size
            * 1.25
    };
    let mut sum: f64 = 0.0;
    for block in blocks {
        sum += match block {
            Block::Par(p) => {
                let size = p.props.size.map_or(11.0, |s| s.0.0);
                let drawn: f64 = p
                    .text
                    .0
                    .iter()
                    .map(|i| match i {
                        Inl::Image(i) => match (i.image.height, i.info.size_pt()) {
                            (Some(h), _) => h.0.0,
                            (None, (w, h)) => h * (width / w.max(0.1)).min(1.0),
                        },
                        _ => 0.0,
                    })
                    .fold(0.0, f64::max);
                lines(&p.text.plain(), size).max(drawn) + p.par.below.map_or(6.0, |b| b.0.0)
            }
            Block::Heading(h) => lines(&h.text.plain(), 15.0) + 10.0,
            Block::List(l) => l
                .items
                .iter()
                .map(|i| content_height(&i.0, width - 18.0))
                .sum(),
            Block::Enum(l) => l
                .items
                .iter()
                .map(|i| content_height(&i.0, width - 18.0))
                .sum(),
            Block::Terms(t) => {
                let narrow = width - t.indent.0 - t.hanging.0;
                t.items.iter().map(|i| content_height(&i.0, narrow)).sum()
            }
            Block::Table(t) => table_height(t, width),
            Block::Space(s) => s.amount.0.0,
            Block::Quote(q) => content_height(&q.content.0, width - 36.0),
            Block::Figure(f) => content_height(&f.content.0, width) + 18.0,
            Block::Change(c) => content_height(&c.content.0, width),
            Block::Control(c) => c.parts().map(|p| content_height(&p.0, width)).sum(),
            Block::Code(c) => c.text.lines().count().max(1) as f64 * 13.0,
            _ => 20.0,
        };
    }
    sum.clamp(12.0, MAX_SIDE)
}

/// How wide blocks are if no line of them is broken, roughly, in points.
/// `size` is that of their letters.
pub(crate) fn content_width(blocks: &[Block], size: f64) -> f64 {
    const ALL: f64 = 1584.0;
    let lines = |text: &str, size: f64| {
        text.split('\n')
            .map(|l| {
                if l.is_empty() {
                    0.0
                } else {
                    rough_width(l) * size
                }
            })
            .fold(0.0, f64::max)
    };
    let within = |items: &[Content], by: f64| {
        items
            .iter()
            .map(|i| content_width(&i.0, size) + by)
            .fold(0.0, f64::max)
    };
    let wide = |block: &Block| match block {
        Block::Par(p) => {
            let room = Room {
                width: ALL,
                height: 0.0,
            };
            let drawn: f64 = p
                .text
                .0
                .iter()
                .map(|i| match i {
                    Inl::Image(i) => match (i.image.width, i.image.height) {
                        (Some(Width::Fixed(w)), _) => w.0,
                        (_, None) => i.info.size_pt().0,
                        (_, Some(h)) => {
                            let (w, own) = i.info.size_pt();
                            w * h.0.0 / own.max(0.1)
                        }
                    },
                    Inl::Shape(s) => s.size_in_line(room, size).0,
                    Inl::Chart(_) | Inl::Diagram(_) | Inl::Group(_) | Inl::Repeat(..) => ALL,
                    _ => 0.0,
                })
                .sum();
            let bold = if p.props.is_bold() == Some(true) {
                1.06
            } else {
                1.0
            };
            let indent = p.par.indent.map_or(0.0, |l| l.0.max(0.0));
            lines(&p.text.plain(), p.props.size.map_or(size, |s| s.0.0)) * bold + drawn + indent
        }
        Block::Heading(h) => lines(&h.text.plain(), 18.0),
        Block::Space(_) => 0.0,
        Block::List(l) => within(&l.items, 18.0),
        Block::Enum(l) => within(&l.items, 18.0),
        Block::Code(c) => lines(&c.text, size * 1.1),
        _ => ALL,
    };
    blocks.iter().map(wide).fold(0.0, f64::max).min(ALL)
}

// ---------------------------------------------------------------------------
// Groups
// ---------------------------------------------------------------------------

/// Something drawn in a group.
#[derive(Debug, Clone, PartialEq)]
pub enum Part {
    /// A shape or a line.
    Shape(Box<Shape>),
    /// A picture.
    Picture(Box<Picture>),
    /// A group in a group.
    Group(Box<Group>),
}

/// What a group holds.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Parts(pub Vec<Part>);

impl Decode for Parts {
    fn decode(v: &Value, cx: &mut Cx) -> Option<Self> {
        let Value::Array(items) = v else {
            cx.expected("an array of shapes, lines and pictures", v);
            return None;
        };
        let mut out = Vec::new();
        for (i, item) in items.iter().enumerate() {
            cx.index(i, |cx| match item {
                Value::Object(map) => {
                    let part = cx.nested(|cx| decode_part(map, cx));
                    out.extend(part);
                }
                _ => cx.expected("a shape, a line, a picture or a group", item),
            });
        }
        Some(Self(out))
    }

    fn schema(defs: &mut Defs) -> Value {
        // The elements are described where they stand in the text.
        let _ = defs;
        let mut names: Vec<&str> = SHAPE_ELEMENTS.iter().map(|(t, _)| *t).collect();
        names.extend(["image", "group", "barcode"]);
        json!({
            "type": "array",
            "items": {
                "type": "object",
                "properties": { "type": { "enum": names } },
                "required": ["type"]
            }
        })
    }
}

pub(crate) fn decode_part(map: &Map<String, Value>, cx: &mut Cx) -> Option<Part> {
    if let Some(by) = crate::moved::enlarged_by(map) {
        let tag = crate::model::usual_tag(map);
        let made = crate::adapt::around(&tag, map, cx, |cx| {
            crate::moved::enlarged(map, by, cx, true)
        });
        return match made?.0 {
            Inl::Group(g) => Some(Part::Group(g)),
            _ => None,
        };
    }
    read_part(map, cx, false)
}

/// Reads what is drawn. `dressed` says that the looks around it are sorted
/// out already.
pub(crate) fn read_part(map: &Map<String, Value>, cx: &mut Cx, dressed: bool) -> Option<Part> {
    if !cx.count_element() {
        return None;
    }
    let tag = match map.get("type") {
        Some(Value::String(s)) => s.trim().to_ascii_lowercase().replace('-', "_"),
        Some(other) => {
            cx.key("type", |cx| cx.expected("the name of an element", other));
            return None;
        }
        None => {
            cx.error("an element needs the property \"type\"", None);
            return None;
        }
    };
    let tag = match tag.as_str() {
        "picture" | "img" => "image",
        "text_box" => "textbox",
        "text" => "textbox",
        t => t,
    };
    match tag {
        "image" => {
            let (p, _) = decode_image(map, cx, false)?;
            Some(Part::Picture(Box::new(p)))
        }
        "group" => decode_group(map, cx, false).map(|(g, _)| Part::Group(Box::new(g))),
        "barcode" => crate::codes::decode(map, cx, false).map(|(g, _)| Part::Group(Box::new(g))),
        t if is_drawn(t) => {
            let (s, _) = if dressed {
                decode_shape(t, map, cx, false)
            } else {
                crate::adapt::around(t, map, cx, |cx| decode_shape(t, map, cx, false))
            }?;
            Some(Part::Shape(Box::new(s)))
        }
        other => {
            cx.key("type", |cx| {
                cx.error_hint(
                    format!("a group cannot hold the element \"{}\"", shorten(other)),
                    "it holds shapes, lines, pictures, codes and groups; put text into a \"textbox\"",
                );
            });
            None
        }
    }
}

object! {
    /// Shapes, lines and pictures that Word moves and sizes as one.
    pub struct GroupSpec {
        /// What is drawn, the first at the back. `x` and `y` place each element in the group, from its top left corner.
        pub elements: Parts,
        /// The width the whole group is brought to. Text keeps its size. By default the group is as large as its elements reach.
        pub width: Option<Width>,
        /// The height the whole group is brought to.
        pub height: Option<Width>,
        /// A turn clockwise, in degrees.
        pub rotate: Option<f64>,
        /// The name Word shows for the group.
        pub name: Option<String>,
        /// A description for those who cannot see the group.
        pub alt: Option<String>,
        /// Where a click on the group leads: a web address, or "#" and a label of this document.
        pub link: Option<LinkTo>,
        /// Whether the group is decoration only, and is passed over when the document is read aloud.
        pub decorative: bool,
        /// For a group that stands as a block: where it stands if it is narrower than the space.
        pub align: Option<HAlign>,
        /// For a group that stands as a block: the space above.
        pub above: Option<Size>,
        /// For a group that stands as a block: the space below.
        pub below: Option<Size>,
    }
    flatten(place: Floating)
    required(elements)
}

/// A group, read and checked.
#[derive(Debug, Clone, PartialEq)]
pub struct Group {
    /// What the document says.
    pub spec: GroupSpec,
    /// The area its elements take: the corner and the size. The corner
    /// is the origin unless an element reaches beyond it.
    pub area: (Point, (f64, f64)),
    /// For a group that stands for content which was turned or moved: how
    /// far it is lowered in its line. What reaches beyond its area takes no
    /// room then.
    pub stands_for: Option<f64>,
}

fn corner(place: &Floating, own: Point) -> Point {
    let at = |p: Option<Place>, own: f64| match p {
        Some(Place::Offset(l)) => l.0,
        _ => own,
    };
    Point::new(at(place.x, own.x), at(place.y, own.y))
}

impl Part {
    /// Its name, if it has one.
    fn name(&self) -> Option<&str> {
        match self {
            Self::Shape(s) => s.spec.name.as_deref(),
            Self::Group(g) => g.spec.name.as_deref(),
            Self::Picture(p) => p.image.name.as_deref(),
        }
    }

    /// Where it stands in its group: the corner and the size.
    pub fn area(&self) -> (Point, (f64, f64)) {
        let room = Room {
            width: 0.0,
            height: 0.0,
        };
        match self {
            Self::Shape(s) => {
                let (w, h, _) = s.size(room);
                (s.corner(), (w, h))
            }
            Self::Picture(p) => {
                let (w, h) = p.size(MAX_SIDE, MAX_SIDE).0;
                (corner(&p.image.place, Point::ZERO), (w, h))
            }
            Self::Group(g) => (corner(&g.spec.place, Point::ZERO), g.size(room)),
        }
    }

    /// Puts it somewhere else in the group.
    pub(crate) fn put(&mut self, at: Point) {
        let place = match self {
            Self::Shape(s) => &mut s.spec.place,
            Self::Picture(p) => &mut p.image.place,
            Self::Group(g) => &mut g.spec.place,
        };
        place.x = Some(Place::Offset(Length::pt(at.x)));
        place.y = Some(Place::Offset(Length::pt(at.y)));
    }

    /// Turns it further around its middle.
    pub(crate) fn turn_by(&mut self, degrees: f64) {
        let turn = match self {
            Self::Shape(s) => &mut s.spec.rotate,
            Self::Picture(p) => &mut p.image.rotate,
            Self::Group(g) => &mut g.spec.rotate,
        };
        *turn = Some((turn.unwrap_or(0.0) + degrees) % 360.0);
    }

    /// The turn in degrees.
    pub(crate) fn turn(&self) -> f64 {
        match self {
            Self::Shape(s) => s.spec.rotate,
            Self::Picture(p) => p.image.rotate,
            Self::Group(g) => g.spec.rotate,
        }
        .unwrap_or(0.0)
    }

    /// Where it is drawn: for a line that holds on to something the box of
    /// the connector, before it is turned.
    pub fn frame(&self) -> (Point, (f64, f64)) {
        match self {
            Self::Shape(s) if s.glue.is_some() => s.glue.as_ref().map(|g| g.frame),
            _ => None,
        }
        .unwrap_or_else(|| self.area())
    }

    /// Whether it is drawn lying on its side.
    pub(crate) fn lies(&self) -> bool {
        match self {
            Self::Shape(s) if s.glue.is_some() => s.glue.as_ref().is_some_and(|g| g.turned),
            _ => (45.0..135.0).contains(&self.turn().rem_euclid(180.0)),
        }
    }

    /// The numbers of the points lines hold on to, in the order of
    /// [`Side`].
    pub(crate) fn sites(&self) -> [Option<u8>; 4] {
        const BOX: [Option<u8>; 4] = [Some(0), Some(3), Some(2), Some(1)];
        match self {
            Self::Shape(s) => {
                let mut sites = match &s.form {
                    Form::Preset(name) => crate::sites::of(name),
                    Form::Outline(..) => BOX,
                    Form::Line(_) => [None; 4],
                };
                let (across, down) = s.mirrored();
                if across {
                    sites.swap(1, 3);
                }
                if down {
                    sites.swap(0, 2);
                }
                sites
            }
            Self::Picture(_) => BOX,
            // Word joins what is in a group, not the group.
            Self::Group(_) => [None; 4],
        }
    }

    /// The middles of the four sides, in the order of [`Side`]. Those of
    /// an outline lie where it is met.
    pub(crate) fn sides(&self) -> [Point; 4] {
        let (at, (w, h)) = self.area();
        let holds = match self {
            Self::Shape(s) => match &s.form {
                Form::Outline(items, corner, size) => curve::holds(items, *corner, *size),
                Form::Preset(name) => preset_sides(name, w, h),
                Form::Line(_) => MIDDLES,
            },
            _ => MIDDLES,
        };
        let (across, down) = match self {
            Self::Shape(s) => s.mirrored(),
            _ => (false, false),
        };
        let mut holds = holds.map(|(x, y)| {
            (
                if across { 1.0 - x } else { x },
                if down { 1.0 - y } else { y },
            )
        });
        if across {
            holds.swap(1, 3);
        }
        if down {
            holds.swap(0, 2);
        }
        let middle = Point::new(at.x + w / 2.0, at.y + h / 2.0);
        let (sin, cos) = self.turn().to_radians().sin_cos();
        // `holds` gives the top, the left, the bottom and the right.
        [0, 3, 2, 1].map(|i| {
            let (x, y) = (
                at.x + holds[i].0 * w - middle.x,
                at.y + holds[i].1 * h - middle.y,
            );
            Point::new(middle.x + cos * x - sin * y, middle.y + sin * x + cos * y)
        })
    }
}

/// The middles of the sides of a box: top, left, bottom, right.
const MIDDLES: [(f64, f64); 4] = [(0.5, 0.0), (0.0, 0.5), (0.5, 1.0), (1.0, 0.5)];

/// Where a line meets the sides of a named shape that does not reach the
/// middles of its box, in the order of [`MIDDLES`].
fn preset_sides(name: &str, w: f64, h: f64) -> [(f64, f64); 4] {
    let short = w.min(h);
    let (w, h) = (w.max(0.1), h.max(0.1));
    let level = |left: f64, right: f64| [(0.5, 0.0), (left, 0.5), (0.5, 1.0), (right, 0.5)];
    let slim = |on: bool| if on { 0.25 } else { 0.0 };
    match name {
        "triangle" | "flowChartExtract" | "flowChartMerge" => level(0.25, 0.75),
        "rtTriangle" => [(0.5, 0.5), (0.0, 0.5), (0.5, 1.0), (0.5, 0.5)],
        "pentagon" => level(0.036, 0.964),
        "star5" => [(0.5, 0.0), (0.154, 0.5), (0.5, 0.764), (0.846, 0.5)],
        "heart" => [(0.5, 0.25), (0.046, 0.5), (0.5, 1.0), (0.954, 0.5)],
        "chevron" => level((short / 2.0 / w).min(0.5), 1.0),
        "parallelogram" | "trapezoid" => {
            let cut = short / 8.0 / w;
            level(cut, 1.0 - cut)
        }
        "flowChartInputOutput" | "flowChartManualOperation" => level(0.1, 0.9),
        // The shaft of an arrow is half as thick as its head.
        "rightArrow" | "leftArrow" => {
            let cut = slim(w > h);
            [(0.5, cut), (0.0, 0.5), (0.5, 1.0 - cut), (1.0, 0.5)]
        }
        "upArrow" | "downArrow" => {
            let cut = slim(h > w);
            level(cut, 1.0 - cut)
        }
        _ => MIDDLES,
    }
}

/// The side that looks in this direction.
fn looks(dx: f64, dy: f64) -> Side {
    if dx.abs() >= dy.abs() {
        if dx >= 0.0 { Side::Right } else { Side::Left }
    } else if dy >= 0.0 {
        Side::Bottom
    } else {
        Side::Top
    }
}

impl Group {
    /// The width and the height it is drawn with.
    pub fn size(&self, room: Room) -> (f64, f64) {
        let (own_w, own_h) = self.area.1;
        let length = |v: Option<Width>, all: f64| match v {
            Some(Width::Fixed(l)) => Some(l.0),
            Some(Width::Ratio(r)) => Some(r * all),
            _ => None,
        };
        let ratio = |a: f64, b: f64| if b > 0.0 { a / b } else { 0.0 };
        match (
            length(self.spec.width, room.width),
            length(self.spec.height, room.height),
        ) {
            (None, None) => (own_w, own_h),
            (Some(w), None) => (w, w * ratio(own_h, own_w)),
            (None, Some(h)) => (h * ratio(own_w, own_h), h),
            (Some(w), Some(h)) => (w, h),
        }
    }
}

/// Reads a group. As a block it also gives the properties of the paragraph
/// that holds it.
pub(crate) fn decode_group(
    map: &Map<String, Value>,
    cx: &mut Cx,
    block: bool,
) -> Option<(Group, ParProps)> {
    if !stands_here("group", cx) {
        return None;
    }
    if cx.in_group >= MAX_GROUP_DEPTH {
        cx.error(
            format!("groups lie in groups up to {MAX_GROUP_DEPTH} deep"),
            None,
        );
        return None;
    }
    let before = cx.problem_count();
    cx.in_group += 1;
    let mut spec: GroupSpec = decode_map(map, cx, &["type"]);
    cx.in_group -= 1;
    let given = [
        spec.align.is_some(),
        spec.above.is_some(),
        spec.below.is_some(),
    ];
    spec.place.check("group", block, given, cx);
    crate::model::check_place_words(map, cx);
    check_look(
        spec.name.as_deref(),
        spec.alt.as_deref(),
        spec.decorative,
        spec.rotate,
        cx,
    );
    check_size(spec.width, spec.height, &spec.place, cx);
    if cx.problem_count() > before {
        return None;
    }
    if spec.elements.0.is_empty() {
        wrong(
            cx,
            "elements",
            "a group needs elements",
            Some(
                "write for example \"elements\": [{\"type\": \"rect\", \"width\": 80, \"height\": 40}]",
            ),
        );
        return None;
    }
    cx.key("elements", |cx| join(&mut spec.elements.0, cx));
    if cx.problem_count() > before {
        return None;
    }
    let mut min = Point::ZERO;
    let mut max = Point::ZERO;
    for part in &spec.elements.0 {
        let (at, (w, h)) = part.area();
        // What is turned takes another box, around the same middle.
        let (sin, cos) = part.turn().to_radians().sin_cos();
        let near = |v: f64| if v.abs() < 1.0e-9 { 0.0 } else { v.abs() };
        let wide = w * near(cos) + h * near(sin);
        let high = w * near(sin) + h * near(cos);
        let (left, top) = (at.x + (w - wide) / 2.0, at.y + (h - high) / 2.0);
        min = Point::new(min.x.min(left), min.y.min(top));
        max = Point::new(max.x.max(left + wide), max.y.max(top + high));
    }
    let size = (max.x - min.x, max.y - min.y);
    if size.0 > 10.0 * MAX_SIDE
        || size.1 > 10.0 * MAX_SIDE
        || (spec.width.is_none()
            && spec.height.is_none()
            && (size.0 > MAX_SIDE || size.1 > MAX_SIDE))
    {
        wrong(
            cx,
            "elements",
            "a drawing is at most 1584 points (22 inches) wide and high",
            Some("set \"width\" to bring the group to size"),
        );
        return None;
    }
    let par = spec.place.paragraph(spec.align, spec.above, spec.below);
    Some((
        Group {
            spec,
            area: (min, size),
            stands_for: None,
        },
        par,
    ))
}

/// Leads the lines of a group to the elements they name.
fn join(parts: &mut [Part], cx: &mut Cx) {
    /// An element lines can lead to: its number, its sides and its turn.
    type Known = (usize, [Point; 4], f64);
    /// An end: what it was led to, the middle of that, and the side named.
    type Found = (Option<Known>, Point, Option<Side>);
    let mut known: std::collections::BTreeMap<String, Option<Known>> = Default::default();
    let mut lines = std::collections::BTreeSet::new();
    for (i, part) in parts.iter().enumerate() {
        if let Some(name) = part.name() {
            if matches!(part, Part::Shape(s) if s.tag == "line") {
                lines.insert(name.to_owned());
                continue;
            }
            // Two of a name cannot be told apart.
            known
                .entry(name.to_owned())
                .and_modify(|e| *e = None)
                .or_insert_with(|| Some((i, part.sides(), part.turn())));
        }
    }
    for (i, part) in parts.iter_mut().enumerate() {
        // More problems are not shown, and each costs a look at all names.
        if cx.full() || cx.check_time() {
            return;
        }
        let Part::Shape(line) = part else { continue };
        if line.tag != "line" {
            continue;
        }
        let spec = &line.spec;
        if !matches!(spec.from, Some(End::Named(_))) && !matches!(spec.to, Some(End::Named(_))) {
            continue;
        }
        let mut found = |key: &str, end: &Option<End>| -> Option<Found> {
            match end {
                None => Some((None, Point::ZERO, None)),
                Some(End::At(p)) => Some((None, Point::new(p.0, p.1), None)),
                Some(End::Named(at)) => match known.get(&at.shape) {
                    Some(Some(one)) => {
                        let sides = &one.1;
                        let middle = Point::new(
                            sides.iter().map(|p| p.x).sum::<f64>() / 4.0,
                            sides.iter().map(|p| p.y).sum::<f64>() / 4.0,
                        );
                        Some((Some(*one), middle, at.side))
                    }
                    other => {
                        let names: Vec<&str> =
                            known.keys().take(1000).map(String::as_str).collect();
                        let hint = if lines.contains(&at.shape) {
                            Some("a line cannot lead to another line".into())
                        } else {
                            suggest(&at.shape, &names).or_else(|| {
                                Some("give the element a \"name\" in the same group".into())
                            })
                        };
                        let twice = other.is_some();
                        cx.index(i, |cx| {
                            cx.key(key, |cx| {
                                if twice {
                                    cx.error(
                                        format!(
                                            "more than one element of this group is named \"{}\"",
                                            shorten(&at.shape)
                                        ),
                                        Some("give each element a name of its own".into()),
                                    );
                                } else {
                                    cx.error(
                                        format!(
                                            "no element of this group is named \"{}\"",
                                            shorten(&at.shape)
                                        ),
                                        hint,
                                    );
                                }
                            });
                        });
                        None
                    }
                },
            }
        };
        let (Some(a), Some(b)) = (found("from", &spec.from), found("to", &spec.to)) else {
            continue;
        };
        let pick = |own: &Found, other: Point| match own.0 {
            None => (own.1, None, None),
            Some((number, sides, turn)) => {
                let side = own.2.unwrap_or_else(|| {
                    // The directions are weighed by the shape of the
                    // element, so that a line leaves a wide one upwards.
                    let w = (sides[1].x - sides[3].x).abs().max(1.0);
                    let h = (sides[2].y - sides[0].y).abs().max(1.0);
                    looks((other.x - own.1.x) / w, (other.y - own.1.y) / h)
                });
                (
                    sides[side as usize],
                    // As it looks on the page.
                    Some(glue::turned(side, turn)),
                    Some((Hold::Sibling(number), side)),
                )
            }
        };
        let (from, from_side, from_hold) = pick(&a, b.1);
        let (to, to_side, to_hold) = pick(&b, a.1);
        if from == to {
            cx.index(i, |cx| {
                cx.error("this line ends where it begins", None);
            });
            continue;
        }
        // Mirrored or turned the line no longer ends where it was led to.
        if spec.flip.is_none() && spec.rotate.is_none_or(|r| r == 0.0) {
            let ends = [(from, from_side), (to, to_side)].map(|(at, side)| Anchor { at, side });
            line.glue = Some(Box::new(Glue {
                ends: [from_hold, to_hold],
                ..glue::lead(ends[0], ends[1], spec.route, None)
            }));
        }
        line.form = Form::Line(Some(way(from, from_side, to, to_side, spec.route)));
    }
}

/// The room a floating drawing takes shares of, by what it is measured
/// from: the column, the margins or the paper. All in twips.
pub(crate) fn room_of(place: &Floating, column: i32, text: (i32, i32), paper: (i32, i32)) -> Room {
    let pt = |v: i32| f64::from(v.max(20)) / 20.0;
    let width = match place.x_from {
        Some(XFrom::Page) if place.floats() => paper.0,
        Some(XFrom::Margin) if place.floats() => text.0,
        _ => column,
    };
    let height = match place.y_from {
        Some(YFrom::Page) => paper.1,
        _ => text.1,
    };
    Room {
        width: pt(width),
        height: pt(height),
    }
}

/// The schema of a group.
pub fn group_schema(defs: &mut Defs) -> Value {
    object_schema::<GroupSpec>(defs, "")
}
