//! Gradients, patterns and tiles beyond what Office draws by itself.
//!
//! Office knows gradients along a line and from the middle of a shape, and
//! patterns of one size. Other ones are drawn here, dot by dot, at the size
//! of the shape, and fill it as a picture.

use std::collections::HashMap;
use std::sync::Arc;

use iteru::geom::{Color as Dot, Point as Spot};
use iteru::scene::{Anchor, Geom, Item, Scene, Seg, TextLine, TextRun};
use serde_json::{Value, json};

use crate::chart::rgb;
use crate::convert::Dots;
use crate::curve::{PathItem, Point};
use crate::decode::{Cx, Decode, Defs, describe};
use crate::keyword;
use crate::model::{Block, Content, Inl, Theme};
use crate::shape::{Fill, Form, Gradient, GradientKind, Pattern, PatternKind, Room, Shape};
use crate::values::Color;

/// The most dots of one drawn fill, and of all in a document.
const ONE: f64 = 2_000_000.0;
const ALL: u64 = 80_000_000;
/// The most blocks in a tile.
const MOST_IN_TILE: usize = 50;

keyword! {
    /// Where the colours of a gradient are mixed.
    pub enum MixSpace {
        /// Even to the eye.
        Oklab = "oklab",
        /// Around the circle of hues, even to the eye.
        Oklch = "oklch",
        /// As the numbers of the colours say.
        Rgb = "rgb" | "srgb" | "cmyk",
        /// As light adds up.
        LinearRgb = "linear_rgb",
        /// Around the circle of hues.
        Hsl = "hsl",
    }
}

/// A share of a whole: a number from 0 to 1 or a percentage.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Share(pub f64);

impl Decode for Share {
    fn decode(v: &Value, cx: &mut Cx) -> Option<Self> {
        let share = match v {
            Value::Number(n) => n.as_f64(),
            Value::String(s) => s
                .trim()
                .strip_suffix('%')
                .and_then(|s| s.trim().parse::<f64>().ok())
                .map(|p| p / 100.0),
            _ => None,
        };
        match share {
            Some(s) if s.is_finite() && s.abs() <= 100.0 => Some(Self(s)),
            _ => {
                cx.error_hint(
                    format!("expected a share, found {}", describe(v)),
                    "write a percentage such as \"50%\", or a number from 0 to 1",
                );
                None
            }
        }
    }

    fn schema(_: &mut Defs) -> Value {
        json!({
            "description": "A share: a percentage such as \"50%\", or a number from 0 to 1.",
            "anyOf": [{ "type": "number" }, { "type": "string" }]
        })
    }
}

/// A point given as shares of the width and height.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SharePoint(pub f64, pub f64);

impl Decode for SharePoint {
    fn decode(v: &Value, cx: &mut Cx) -> Option<Self> {
        match v {
            Value::Array(a) if a.len() == 2 => {
                let x = cx.index(0, |cx| Share::decode(&a[0], cx));
                let y = cx.index(1, |cx| Share::decode(&a[1], cx));
                Some(Self(x?.0, y?.0))
            }
            _ => {
                cx.expected("a point as [x, y]", v);
                None
            }
        }
    }

    fn schema(defs: &mut Defs) -> Value {
        json!({ "type": "array", "items": Share::schema(defs), "minItems": 2, "maxItems": 2 })
    }
}

// ---------------------------------------------------------------------------
// Colours of a gradient
// ---------------------------------------------------------------------------

impl Gradient {
    /// Checks what is said beside the colours.
    pub(crate) fn check(&self, cx: &mut Cx) {
        if !(1..=32).contains(&self.repeat) {
            cx.key("repeat", |cx| {
                cx.error("a gradient is repeated 1 to 32 times", None);
            });
        }
        if self.steps.is_some_and(|s| !(2..=64).contains(&s)) {
            cx.key("steps", |cx| cx.error("there can be 2 to 64 steps", None));
        }
        if self.steps.unwrap_or(self.stops.len() as u32) * self.repeat.min(32) > 256 {
            cx.error(
                "the gradient has too many colours, steps and repetitions together",
                None,
            );
        }
        if self.focus.is_some() && self.gradient != GradientKind::Radial {
            cx.key("focus", |cx| {
                cx.error("\"focus\" is for a radial gradient", None);
            });
        }
        if self.gradient == GradientKind::Radial {
            let focus = self.focus.unwrap_or(self.center);
            let far = (focus.0 - self.center.0).hypot(focus.1 - self.center.1);
            let inner = self.focus_radius.0;
            if !(self.radius.0 > 0.0 && inner >= 0.0 && far + inner < self.radius.0) {
                cx.error(
                    "the focus of a radial gradient has to lie within its radius",
                    None,
                );
            }
        }
    }

    /// Whether colours are mixed here rather than by Word.
    pub(crate) fn mixes(&self) -> bool {
        self.steps.is_some() || self.space.is_some()
    }

    /// Whether Word can draw it by itself.
    pub(crate) fn is_usual(&self) -> bool {
        let middle = SharePoint(0.5, 0.5);
        match self.gradient {
            GradientKind::Linear => true,
            GradientKind::Conic => false,
            GradientKind::Radial => self.center == middle && self.focus.is_none_or(|f| f == middle),
        }
    }

    /// The colours with their places, from 0 to 1, with steps and
    /// repetitions written out.
    pub(crate) fn colors(&self, theme: &Theme) -> Vec<(f64, Color)> {
        let given = self.places();
        let mix = |a: Color, b: Color, t: f64| {
            let space = self.space.unwrap_or(MixSpace::Oklab);
            mixed(rgb(a, theme), rgb(b, theme), t, space)
        };
        let at = |t: f64| {
            let after = given.partition_point(|s| s.0 <= t);
            match (after.checked_sub(1), given.get(after)) {
                (Some(i), Some((b, next))) if given[i].0 < t => {
                    let (a, before) = given[i];
                    mix(before, *next, (t - a) / (b - a))
                }
                (Some(i), _) => given[i].1,
                (None, Some((_, first))) => *first,
                (None, None) => Color::Auto,
            }
        };
        let mut once: Vec<(f64, Color)> = Vec::new();
        if let Some(n) = self.steps {
            let n = n.max(2);
            for i in 0..n {
                let c = at(f64::from(i) / f64::from(n - 1));
                once.push((f64::from(i) / f64::from(n), c));
                once.push((f64::from(i + 1) / f64::from(n), c));
            }
        } else if self.space.is_some() {
            // Word mixes as the numbers say; with more colours in between
            // the way is the one that was asked for.
            let parts = (64 / (self.repeat.max(1) as usize * given.len())).clamp(1, 8);
            once.extend(given.first());
            for w in given.windows(2) {
                let ((a, ca), (b, cb)) = (w[0], w[1]);
                for k in 1..parts {
                    let t = k as f64 / parts as f64;
                    once.push((a + (b - a) * t, mix(ca, cb, t)));
                }
                once.push((b, cb));
            }
        } else {
            once.clone_from(&given);
        }
        let n = f64::from(self.repeat.max(1));
        let mut out = Vec::with_capacity(once.len() * self.repeat as usize);
        for i in 0..self.repeat.max(1) {
            let place = |p: f64| ((f64::from(i) + p) / n).clamp(0.0, 1.0);
            if self.mirror && i % 2 == 1 {
                out.extend(once.iter().rev().map(|(p, c)| (place(1.0 - p), *c)));
            } else {
                out.extend(once.iter().map(|(p, c)| (place(*p), *c)));
            }
        }
        out
    }

    /// The colours of a radial gradient as Word counts their places: up to
    /// the corners of the shape, while here the sides are half of the whole
    /// away from the middle.
    pub(crate) fn to_corners(&self, theme: &Theme) -> Vec<(f64, Color)> {
        let reach = std::f64::consts::FRAC_1_SQRT_2;
        let (inner, outer) = (self.focus_radius.0, self.radius.0);
        let mut out: Vec<(f64, Color)> = Vec::new();
        for (at, color) in self.colors(theme) {
            let place = (inner + at * (outer - inner)) / reach;
            if place > 1.0
                && let Some(&(before, from)) = out.last()
            {
                // Cut off at the corner.
                if before < 1.0 {
                    let t = (1.0 - before) / (place - before);
                    let space = self.space.unwrap_or(MixSpace::Rgb);
                    out.push((1.0, mixed(rgb(from, theme), rgb(color, theme), t, space)));
                }
                break;
            }
            out.push((place.min(1.0), color));
        }
        out
    }

    /// The colour in the middle of the way, for places that have one only.
    pub(crate) fn middle(&self) -> Color {
        let places = self.places();
        let near = |p: &(f64, Color)| ((p.0 - 0.5).abs() * 1.0e6) as i64;
        places
            .iter()
            .min_by_key(|p| near(p))
            .map_or(Color::Auto, |p| p.1)
    }
}

impl Fill {
    /// The colour that stands for the fill where there can only be one.
    pub(crate) fn one_color(&self) -> Option<Color> {
        match self {
            Self::Color(c) => Some(*c),
            Self::Gradient(g) => Some(g.middle()),
            Self::Pattern(p) => Some(p.background.unwrap_or(p.color)),
            Self::None | Self::Picture(..) | Self::Tile(_) => None,
        }
    }
}

fn to_light(v: u8) -> f64 {
    let v = f64::from(v) / 255.0;
    if v <= 0.040_45 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

fn from_light(v: f64) -> u8 {
    let v = v.clamp(0.0, 1.0);
    let v = if v <= 0.003_130_8 {
        v * 12.92
    } else {
        1.055 * v.powf(1.0 / 2.4) - 0.055
    };
    (v * 255.0).round() as u8
}

fn oklab(c: [u8; 3]) -> [f64; 3] {
    let [r, g, b] = c.map(to_light);
    let l = (0.412_221_470_8 * r + 0.536_332_536_3 * g + 0.051_445_992_9 * b).cbrt();
    let m = (0.211_903_498_2 * r + 0.680_699_545_1 * g + 0.107_396_956_6 * b).cbrt();
    let s = (0.088_302_461_9 * r + 0.281_718_837_6 * g + 0.629_978_700_5 * b).cbrt();
    [
        0.210_454_255_3 * l + 0.793_617_785_0 * m - 0.004_072_046_8 * s,
        1.977_998_495_1 * l - 2.428_592_205_0 * m + 0.450_593_709_9 * s,
        0.025_904_037_1 * l + 0.782_771_766_2 * m - 0.808_675_766_0 * s,
    ]
}

fn hsl(c: [u8; 3]) -> [f64; 3] {
    let [r, g, b] = c.map(|v| f64::from(v) / 255.0);
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let d = max - min;
    let l = (max + min) / 2.0;
    if d <= 0.0 {
        return [0.0, 0.0, l];
    }
    let s = d / (1.0 - (2.0 * l - 1.0).abs()).max(1.0e-9);
    let h = if max == r {
        ((g - b) / d).rem_euclid(6.0)
    } else if max == g {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    };
    [h * 60.0, s.min(1.0), l]
}

/// A hue between two others, the shorter way round. Greys have none and take
/// on the one of the other colour.
fn hue_between(a: f64, b: f64, a_grey: bool, b_grey: bool, t: f64) -> f64 {
    match (a_grey, b_grey) {
        (true, _) => b,
        (_, true) => a,
        _ => {
            let d = (b - a + 180.0).rem_euclid(360.0) - 180.0;
            (a + d * t).rem_euclid(360.0)
        }
    }
}

/// Two colours mixed; `t` is the share of the second.
fn mixed(a: [u8; 3], b: [u8; 3], t: f64, space: MixSpace) -> Color {
    let line = |x: f64, y: f64| x + (y - x) * t;
    match space {
        MixSpace::Rgb => {
            let [r, g, b] = [0, 1, 2].map(|i| {
                line(f64::from(a[i]), f64::from(b[i]))
                    .round()
                    .clamp(0.0, 255.0) as u8
            });
            Color::Rgb(r, g, b)
        }
        MixSpace::LinearRgb => {
            let [r, g, b] = [0, 1, 2].map(|i| from_light(line(to_light(a[i]), to_light(b[i]))));
            Color::Rgb(r, g, b)
        }
        MixSpace::Oklab => {
            let (u, v) = (oklab(a), oklab(b));
            crate::color::oklab(line(u[0], v[0]), line(u[1], v[1]), line(u[2], v[2]))
        }
        MixSpace::Oklch => {
            let polar = |c: [f64; 3]| (c[0], c[1].hypot(c[2]), c[2].atan2(c[1]).to_degrees());
            let (u, v) = (polar(oklab(a)), polar(oklab(b)));
            let h = hue_between(u.2, v.2, u.1 < 1.0e-3, v.1 < 1.0e-3, t).to_radians();
            let c = line(u.1, v.1);
            crate::color::oklab(line(u.0, v.0), c * h.cos(), c * h.sin())
        }
        MixSpace::Hsl => {
            let (u, v) = (hsl(a), hsl(b));
            let h = hue_between(u[0], v[0], u[1] < 1.0e-6, v[1] < 1.0e-6, t);
            let (s, l) = (line(u[1], v[1]), line(u[2], v[2]));
            let reach = s * l.min(1.0 - l);
            let part = |n: f64| {
                let k = (n + h / 30.0).rem_euclid(12.0);
                let v = l - reach * (k - 3.0).min(9.0 - k).clamp(-1.0, 1.0);
                (v * 255.0).round().clamp(0.0, 255.0) as u8
            };
            Color::Rgb(part(0.0), part(8.0), part(4.0))
        }
    }
}

// ---------------------------------------------------------------------------
// Tiles
// ---------------------------------------------------------------------------

/// Content that is repeated over an area.
#[derive(Debug, Clone, PartialEq)]
pub struct Tile {
    /// What is repeated.
    pub content: Content,
    /// The width and the height, if they are said.
    pub size: (Option<f64>, Option<f64>),
    /// The space between repetitions.
    pub gap: f64,
    /// How far the whole is turned, in degrees.
    pub angle: f64,
}

/// Whether a tile can hold these blocks, or what it cannot hold.
pub(crate) fn check_tile(content: &Content, cx: &mut Cx) {
    fn plain(items: &[Inl]) -> bool {
        items.iter().all(|i| match i {
            Inl::Text(_) | Inl::Linebreak | Inl::Image(_) => true,
            Inl::Shape(s) => s.spec.content.0.is_empty(),
            Inl::Span(s) => plain(&s.text.0),
            _ => false,
        })
    }
    if content.0.is_empty() || content.0.len() > MOST_IN_TILE {
        cx.error(format!("a tile holds 1 to {MOST_IN_TILE} blocks"), None);
    }
    for (i, block) in content.0.iter().enumerate() {
        if !matches!(block, Block::Par(p) if plain(&p.text.0)) {
            cx.index(i, |cx| {
                cx.error_hint(
                    "a tile holds text, pictures and shapes without content",
                    "write a string, or a \"paragraph\", an \"image\", a \"rect\", a \"circle\" and the like",
                );
            });
        }
    }
}

/// What is drawn of a tile, one thing after the other.
enum Piece {
    Scene(Item),
    /// A picture with its place and size.
    Picture(Dots, [f64; 4]),
}

/// Lays out the content of a tile. Gives the pieces and how wide and high
/// they are.
fn laid_out(tile: &Tile, theme: &Theme, left: &mut u64) -> (Vec<Piece>, (f64, f64)) {
    struct Run {
        text: String,
        size: f64,
        bold: bool,
        italic: bool,
        color: [u8; 3],
    }
    enum Bit<'a> {
        Run(Run),
        Shape(&'a Shape),
        Picture(&'a crate::model::Picture),
        Break,
    }
    fn bits<'a>(
        items: &'a [Inl],
        props: &crate::model::TextProps,
        theme: &Theme,
        out: &mut Vec<Bit<'a>>,
    ) {
        for item in items {
            match item {
                Inl::Text(t) => out.push(Bit::Run(Run {
                    text: t.clone(),
                    size: props.size.map_or(11.0, |s| s.0.0).clamp(1.0, 400.0),
                    bold: props.is_bold() == Some(true),
                    italic: props.italic == Some(true),
                    color: props.color.map_or([0; 3], |c| rgb(c.flat, theme)),
                })),
                Inl::Span(s) => bits(&s.text.0, &props.merged(&s.props), theme, out),
                Inl::Linebreak => out.push(Bit::Break),
                Inl::Shape(s) => out.push(Bit::Shape(s)),
                Inl::Image(p) => out.push(Bit::Picture(p)),
                _ => {}
            }
        }
    }
    let fonts = iteru::font::Fonts::get();
    let room = Room {
        width: tile.size.0.unwrap_or(200.0),
        height: 0.0,
    };
    let mut out = Vec::new();
    let (mut y, mut wide) = (0.0f64, 0.0f64);
    for block in &tile.content.0 {
        let Block::Par(p) = block else { continue };
        let mut all = Vec::new();
        bits(&p.text.0, &p.props, theme, &mut all);
        for line in all.split(|b| matches!(b, Bit::Break)) {
            let high = line.iter().map(|b| match b {
                Bit::Run(r) => r.size * 1.2,
                Bit::Shape(s) => s.size(room).1,
                Bit::Picture(p) => p.size(room.width, 1000.0).0.1,
                Bit::Break => 0.0,
            });
            let high = high.fold(0.0, f64::max);
            let mut x = 0.0;
            for bit in line {
                match bit {
                    Bit::Run(r) => {
                        let width = fonts.width(&r.text, r.size, r.bold);
                        out.push(Piece::Scene(Item::Text(TextLine {
                            x,
                            y: y + high - r.size * 0.27,
                            anchor: Anchor::Start,
                            size: r.size,
                            width,
                            rotate: 0.0,
                            runs: vec![TextRun {
                                text: r.text.clone(),
                                color: Dot::rgb(r.color[0], r.color[1], r.color[2]),
                                bold: r.bold,
                                italic: r.italic,
                                underline: false,
                                strike: false,
                                width,
                            }],
                        })));
                        x += width;
                    }
                    Bit::Shape(s) => {
                        let (w, h, _) = s.size(room);
                        out.push(Piece::Scene(drawn(s, (x, y + high - h), (w, h), theme)));
                        x += w;
                    }
                    Bit::Picture(p) => {
                        let ((w, h), _) = p.size(room.width, 1000.0);
                        let (data, info) = p
                            .fallback
                            .as_ref()
                            .map_or((&p.data, p.info), |f| (&f.0, f.1));
                        if let Ok(dots) = crate::pixels::dots(data, info, left) {
                            out.push(Piece::Picture(dots, [x, y + high - h, w, h]));
                        }
                        x += w;
                    }
                    Bit::Break => {}
                }
            }
            wide = wide.max(x);
            y += high;
        }
    }
    (
        out,
        (
            tile.size.0.unwrap_or(wide).clamp(0.5, 2000.0),
            tile.size.1.unwrap_or(y).clamp(0.5, 2000.0),
        ),
    )
}

/// A shape as Iteru draws it.
fn drawn(s: &Shape, (x, y): (f64, f64), (w, h): (f64, f64), theme: &Theme) -> Item {
    let dot = |c: Color| {
        let [r, g, b] = rgb(c, theme);
        Dot::rgb(r, g, b)
    };
    let geom = match &s.form {
        Form::Outline(items, corner, own) => {
            let share = |now: f64, own: f64| if own > 0.0 { now / own } else { 1.0 };
            let k = (share(w, own.0), share(h, own.1));
            let at = |p: Point| Spot::new(x + (p.x - corner.x) * k.0, y + (p.y - corner.y) * k.1);
            let segments = items.iter().map(|i| match *i {
                PathItem::Move(p) => Seg::Move(at(p)),
                PathItem::Line(p) => Seg::Line(at(p)),
                PathItem::Cubic(a, b, c) => Seg::Cubic(at(a), at(b), at(c)),
                PathItem::Close => Seg::Close,
            });
            Geom::Path {
                segments: segments.collect(),
            }
        }
        Form::Line(_) => Geom::Path {
            segments: vec![
                Seg::Move(Spot::new(x, y)),
                Seg::Line(Spot::new(x + w, y + h)),
            ],
        },
        Form::Preset("ellipse") => Geom::Ellipse {
            center: Spot::new(x + w / 2.0, y + h / 2.0),
            rx: w / 2.0,
            ry: h / 2.0,
        },
        Form::Preset(_) => Geom::Rect {
            x,
            y,
            width: w,
            height: h,
            radius: s.spec.radius.map_or(0.0, |r| r.0.0.min(w.min(h) / 2.0)),
        },
    };
    let fill = match &s.spec.fill {
        None | Some(Fill::None | Fill::Picture(..) | Fill::Tile(_)) => None,
        Some(Fill::Color(c)) => Some(dot(*c)),
        Some(Fill::Gradient(g)) => Some(dot(g.middle())),
        Some(Fill::Pattern(p)) => Some(dot(p.color)),
    };
    let stroke = s.line_around().map(|l| {
        iteru::scene::Stroke::new(
            dot(l.paint.unwrap_or_default()),
            l.thickness.map_or(0.5, |t| t.0.0),
        )
    });
    Item::Shape(iteru::scene::Shape::new(geom, fill, stroke))
}

/// A tile as dots, this many to a point.
fn finished(tile: &Tile, theme: &Theme, k: f64, left: &mut u64) -> Option<(Dots, (f64, f64))> {
    let (pieces, (w, h)) = laid_out(tile, theme, left);
    let (columns, rows) = ((w * k).ceil().max(1.0), (h * k).ceil().max(1.0));
    if columns * rows > ONE {
        return None;
    }
    let (columns, rows) = (columns as usize, rows as usize);
    let mut out = Dots {
        width: columns,
        height: rows,
        size: 4,
        data: vec![0; columns * rows * 4],
        profile: None,
        dpi: None,
    };
    let mut over = |dots: &Dots, [x, y, w, h]: [f64; 4]| {
        for row in 0..rows {
            for column in 0..columns {
                let at = (
                    ((column as f64 + 0.5) / k - x) / w.max(0.01),
                    ((row as f64 + 0.5) / k - y) / h.max(0.01),
                );
                if !(0.0..1.0).contains(&at.0) || !(0.0..1.0).contains(&at.1) {
                    continue;
                }
                let [r, g, b, a] =
                    smooth(dots, at.0 * dots.width as f64, at.1 * dots.height as f64);
                let i = (row * columns + column) * 4;
                let under = &mut out.data[i..i + 4];
                let below = f64::from(under[3]) / 255.0 * (1.0 - a);
                let all = a + below;
                for (u, c) in under.iter_mut().zip([r, g, b]) {
                    *u = ((c * a + f64::from(*u) * below) / all.max(1.0e-9)).round() as u8;
                }
                under[3] = (all * 255.0).round() as u8;
            }
        }
    };
    let mut items = Vec::new();
    let mut paint = |items: &mut Vec<Item>, over: &mut dyn FnMut(&Dots, [f64; 4])| {
        if items.is_empty() {
            return;
        }
        let scene = Scene {
            width: w,
            height: h,
            background: None,
            kind: "tile".into(),
            title: None,
            description: None,
            items: std::mem::take(items),
        };
        let limits = iteru::limits::Limits {
            max_time: std::time::Duration::from_secs(2),
            ..Default::default()
        };
        let Ok(data) = iteru::png::to_png(&scene, k, &limits) else {
            return;
        };
        let Ok(info) = crate::picture::probe(&data, 20_000) else {
            return;
        };
        if let Ok(dots) = crate::pixels::dots(&data, info, left) {
            over(&dots, [0.0, 0.0, w, h]);
        }
    };
    for piece in pieces {
        match piece {
            Piece::Scene(item) => items.push(item),
            Piece::Picture(dots, place) => {
                paint(&mut items, &mut over);
                over(&dots, place);
            }
        }
    }
    paint(&mut items, &mut over);
    Some((out, (w, h)))
}

/// The colour between the dots of a picture, and how much of it covers.
fn smooth(d: &Dots, x: f64, y: f64) -> [f64; 4] {
    let dot = |x: f64, y: f64| -> [f64; 4] {
        let x = (x.max(0.0) as usize).min(d.width - 1);
        let y = (y.max(0.0) as usize).min(d.height - 1);
        let i = (y * d.width + x) * d.size;
        let Some(p) = d.data.get(i..i + d.size) else {
            return [0.0; 4];
        };
        let v = |i: usize| f64::from(p[i]);
        match d.size {
            1 => [v(0), v(0), v(0), 1.0],
            2 => [v(0), v(0), v(0), v(1) / 255.0],
            3 => [v(0), v(1), v(2), 1.0],
            _ => [v(0), v(1), v(2), v(3) / 255.0],
        }
    };
    let (x, y) = (x - 0.5, y - 0.5);
    let (fx, fy) = (x - x.floor(), y - y.floor());
    let corners = [
        (dot(x.floor(), y.floor()), (1.0 - fx) * (1.0 - fy)),
        (dot(x.floor() + 1.0, y.floor()), fx * (1.0 - fy)),
        (dot(x.floor(), y.floor() + 1.0), (1.0 - fx) * fy),
        (dot(x.floor() + 1.0, y.floor() + 1.0), fx * fy),
    ];
    let a: f64 = corners.iter().map(|(c, k)| c[3] * k).sum();
    let mut out = [0.0, 0.0, 0.0, a];
    for (c, k) in corners {
        for i in 0..3 {
            out[i] += c[i] * c[3] * k / a.max(1.0e-9);
        }
    }
    out
}

// ---------------------------------------------------------------------------
// Drawing
// ---------------------------------------------------------------------------

/// The fills drawn so far. One that is used often is drawn once.
#[derive(Debug)]
pub struct Painter {
    made: HashMap<String, Option<Arc<[u8]>>>,
    left: u64,
}

impl Default for Painter {
    fn default() -> Self {
        Self {
            made: HashMap::new(),
            left: ALL,
        }
    }
}

impl Painter {
    /// The fill as a picture for a shape of this size in points, if Word
    /// cannot draw it.
    pub(crate) fn picture(
        &mut self,
        fill: &Fill,
        size: (f64, f64),
        theme: &Theme,
    ) -> Option<Arc<[u8]>> {
        let wanted = match fill {
            Fill::Gradient(g) => !g.is_usual(),
            Fill::Pattern(p) => !p.is_usual(),
            Fill::Tile(_) => true,
            _ => false,
        };
        if !wanted || size.0 <= 0.0 || size.1 <= 0.0 {
            return None;
        }
        // Nearly the same size looks the same.
        let size = (size.0.clamp(1.0, 2000.0), size.1.clamp(1.0, 2000.0));
        let what = match fill {
            // It may hold pictures. Each place it is written at is drawn.
            Fill::Tile(t) => format!("{:p}", &raw const **t),
            other => format!("{other:?}"),
        };
        let key = format!("{:.0} {:.0} {what}", size.0, size.1);
        if let Some(found) = self.made.get(&key) {
            return found.clone();
        }
        let made = self.draw(fill, size, theme).map(Arc::from);
        self.made.insert(key, made.clone());
        made
    }

    fn draw(&mut self, fill: &Fill, (w, h): (f64, f64), theme: &Theme) -> Option<Vec<u8>> {
        // A change of colours needs few dots, an edge many.
        let (fine, most) = match fill {
            Fill::Gradient(g) if g.steps.is_none() && g.gradient != GradientKind::Conic => {
                (1.5, 160_000.0)
            }
            Fill::Gradient(_) => (2.5, 800_000.0),
            _ => (200.0 / 72.0, ONE),
        };
        let k = f64::min(fine, (most / (w * h)).sqrt());
        let (columns, rows) = ((w * k).round().max(2.0), (h * k).round().max(2.0));
        let dots = (columns * rows) as u64;
        self.left = self.left.checked_sub(dots)?;
        let (columns, rows) = (columns as usize, rows as usize);
        // Where the middle of a dot is, in points.
        let at = |column: usize, row: usize| {
            Point::new(
                (column as f64 + 0.5) * w / columns as f64,
                (row as f64 + 0.5) * h / rows as f64,
            )
        };
        let mut data = Vec::with_capacity(columns * rows * 4);
        match fill {
            Fill::Gradient(g) => {
                let stops = g.colors(theme);
                let stops: Vec<(f64, [f64; 3])> = stops
                    .into_iter()
                    .map(|(p, c)| (p, rgb(c, theme).map(f64::from)))
                    .collect();
                let place = placed(g, (w, h));
                for row in 0..rows {
                    for column in 0..columns {
                        let c = color_at(&stops, place(at(column, row)));
                        data.extend(c.map(|v| v.round() as u8));
                    }
                }
            }
            Fill::Pattern(p) => {
                let ink = rgb(p.color, theme).map(f64::from);
                let paper = p.background.map(|c| rgb(c, theme).map(f64::from));
                let (sin, cos) = p.angle.to_radians().sin_cos();
                for row in 0..rows {
                    for column in 0..columns {
                        let q = at(column, row);
                        let q = Point::new(q.x * cos + q.y * sin, q.y * cos - q.x * sin);
                        let a = p.covers(q, k);
                        match paper {
                            Some(paper) => {
                                data.extend(
                                    [0, 1, 2]
                                        .map(|i| (ink[i] * a + paper[i] * (1.0 - a)).round() as u8),
                                );
                                data.push(255);
                            }
                            None => {
                                data.extend(ink.map(|v| v as u8));
                                data.push((a * 255.0).round() as u8);
                            }
                        }
                    }
                }
            }
            Fill::Tile(tile) => {
                let mut room = self.left;
                let (one, (tw, th)) = finished(tile, theme, k * 1.5, &mut room)?;
                self.left = self.left.saturating_sub((one.width * one.height) as u64);
                let (sin, cos) = tile.angle.to_radians().sin_cos();
                for row in 0..rows {
                    for column in 0..columns {
                        let q = at(column, row);
                        let q = Point::new(q.x * cos + q.y * sin, q.y * cos - q.x * sin);
                        let (x, y) = (q.x.rem_euclid(tw + tile.gap), q.y.rem_euclid(th + tile.gap));
                        if x >= tw || y >= th {
                            data.extend([0; 4]);
                            continue;
                        }
                        let [r, g, b, a] =
                            smooth(&one, x / tw * one.width as f64, y / th * one.height as f64);
                        data.extend([r, g, b, a * 255.0].map(|v| v.round() as u8));
                    }
                }
            }
            _ => return None,
        }
        let size = data.len() / (columns * rows);
        Some(crate::convert::png(&Dots {
            width: columns,
            height: rows,
            size,
            data,
            profile: None,
            dpi: Some((72.0 * columns as f64 / w, 72.0 * rows as f64 / h)),
        }))
    }
}

/// Where on its way a gradient is at a point of the shape.
fn placed(g: &Gradient, (w, h): (f64, f64)) -> Box<dyn Fn(Point) -> f64> {
    let (cx, cy) = (g.center.0, g.center.1);
    if g.gradient == GradientKind::Conic {
        let start = g.angle / 360.0;
        return Box::new(move |p| {
            let turn = (p.y - cy * h).atan2(p.x - cx * w) / std::f64::consts::TAU;
            (turn - start).rem_euclid(1.0)
        });
    }
    let focus = g.focus.unwrap_or(g.center);
    let (r, from) = (g.radius.0, g.focus_radius.0);
    let (dx, dy, dr) = (cx - focus.0, cy - focus.1, r - from);
    // The largest circle between the two that a point lies on. The focus
    // lies within, so there is always one.
    let a = dx * dx + dy * dy - dr * dr;
    Box::new(move |p| {
        let (ex, ey) = (p.x / w - focus.0, p.y / h - focus.1);
        let b = ex * dx + ey * dy + from * dr;
        let c = ex * ex + ey * ey - from * from;
        let root = (b * b - a * c).max(0.0).sqrt();
        let (one, two) = ((b + root) / a, (b - root) / a);
        one.max(two)
    })
}

fn color_at(stops: &[(f64, [f64; 3])], t: f64) -> [f64; 3] {
    let after = stops.partition_point(|s| s.0 <= t);
    let Some(next) = stops.get(after) else {
        return stops.last().map_or([0.0; 3], |s| s.1);
    };
    let Some(before) = after.checked_sub(1).and_then(|i| stops.get(i)) else {
        return next.1;
    };
    let k = (t - before.0) / (next.0 - before.0);
    [0, 1, 2].map(|i| before.1[i] + (next.1[i] - before.1[i]) * k)
}

impl Pattern {
    /// Whether it is one of those Word draws, of a size of its own.
    pub(crate) fn is_usual(&self) -> bool {
        self.gap.is_none() && self.thickness.is_none() && self.angle == 0.0
    }

    /// How much of a dot is covered, `k` dots to a point.
    fn covers(&self, at: Point, k: f64) -> f64 {
        let gap = self.gap.map_or(6.0, |g| g.0.0);
        let half = self.thickness.map_or(1.0, |t| t.0.0) / 2.0;
        let soft = |over: f64| (0.5 - over * k).clamp(0.0, 1.0);
        let from_middle = |v: f64| v.rem_euclid(gap) - gap / 2.0;
        let line = |v: f64| soft(from_middle(v).abs() - half);
        match self.pattern {
            PatternKind::Stripes => line(at.y),
            PatternKind::Grid => line(at.x).max(line(at.y)),
            PatternKind::Dots => soft(from_middle(at.x).hypot(from_middle(at.y)) - half),
            PatternKind::Checks => {
                let side = |v: f64| {
                    let v = v.rem_euclid(2.0 * gap) - gap;
                    // Below zero in the first half; the edge is also where
                    // it begins again.
                    let edge = if v.abs() > gap / 2.0 {
                        gap * v.signum() - v
                    } else {
                        v
                    };
                    soft(edge)
                };
                let (a, b) = (side(at.x), side(at.y));
                a * b + (1.0 - a) * (1.0 - b)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fill(v: Value) -> Fill {
        let mut cx = Cx::new(16, 10_000);
        let out = Fill::decode(&v, &mut cx);
        assert_eq!(cx.problem_count(), 0, "{v}");
        out.expect("a fill")
    }

    #[test]
    fn colours_mix_in_their_space() {
        let (red, blue) = ([255, 0, 0], [0, 0, 255]);
        assert_eq!(
            mixed(red, blue, 0.5, MixSpace::Rgb),
            Color::Rgb(128, 0, 128)
        );
        assert_eq!(
            mixed(red, blue, 0.5, MixSpace::Hsl),
            Color::Rgb(255, 0, 255)
        );
        assert_eq!(
            mixed(red, blue, 0.5, MixSpace::LinearRgb),
            Color::Rgb(188, 0, 188)
        );
        assert_eq!(
            mixed(red, blue, 0.5, MixSpace::Oklab),
            Color::Rgb(140, 83, 162)
        );
        for space in [
            MixSpace::Oklab,
            MixSpace::Oklch,
            MixSpace::Hsl,
            MixSpace::LinearRgb,
        ] {
            for (c, t) in [(red, 0.0), (blue, 1.0)] {
                let Color::Rgb(r, g, b) = mixed(red, blue, t, space) else {
                    panic!("no numbers");
                };
                let far = [r, g, b].iter().zip(c).map(|(a, b)| a.abs_diff(b)).max();
                assert!(far <= Some(2), "{space:?} {t}");
            }
        }
    }

    #[test]
    fn steps_and_repetitions_are_written_out() {
        let Fill::Gradient(g) = fill(json!({"gradient": "linear", "stops": ["#000", "#fff"],
            "steps": 2, "repeat": 2, "mirror": true}))
        else {
            panic!("no gradient");
        };
        let all = g.colors(&Theme::default());
        let black: Vec<bool> = all.iter().map(|s| s.1 == Color::Rgb(0, 0, 0)).collect();
        assert_eq!(black, [true, true, false, false, false, false, true, true]);
        assert_eq!(all[2].0, 0.25);
        assert_eq!(all[7].0, 1.0);
    }

    #[test]
    fn every_kind_is_drawn() {
        let mut painter = Painter::default();
        let theme = Theme::default();
        for v in [
            json!({"gradient": "conic", "stops": ["red", "blue", "red"], "angle": 90}),
            json!({"gradient": "radial", "stops": ["white", "navy"], "focus": ["35%", "35%"]}),
            json!({"pattern": "stripes", "color": "navy", "angle": 45}),
            json!({"pattern": "checks", "gap": "3pt", "background": "white"}),
            json!({"pattern": "dots", "thickness": "2pt"}),
            json!({"pattern": "grid", "angle": 30}),
        ] {
            let f = fill(v.clone());
            let made = painter
                .picture(&f, (60.0, 30.0), &theme)
                .expect("a picture");
            let info = crate::picture::probe(&made, 10_000).expect("a PNG");
            assert!(info.width >= 60 && info.height >= 30, "{v}");
            assert!(Arc::ptr_eq(
                &made,
                &painter.picture(&f, (60.0, 30.0), &theme).unwrap()
            ));
        }
        let usual = fill(json!({"pattern": "dots", "color": "gray"}));
        assert!(painter.picture(&usual, (60.0, 30.0), &theme).is_none());
    }
}
