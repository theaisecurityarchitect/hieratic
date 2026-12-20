//! Boxes in a line of text.
//!
//! Word has no such thing as a frame around a few words that also takes a
//! size, round corners and lines on single sides. What it has is a text box
//! that stands in the line like a letter. Let down by what lies below the
//! text in it, its text stands on the line of the words around it.

use serde_json::{Map, Value};

use crate::curve::{PathItem, Point};
use crate::decode::{Cx, decode_map};
use crate::model::{Block, Content, Inl, Leader, TextProps};
use crate::object;
use crate::shape::{Fill, Form, Shape, ShapeSpec, no_words_in_note, stands_here};
use crate::values::{Corners, Dash, Length, Line, LineSpacing, Sides, Size, Stroke, VAlign, Width};

object! {
    /// A box in a line of text: a size, a background, lines and a distance to the content.
    pub struct InlineBox {
        /// What is inside: a string, or blocks.
        pub content: Content,
        /// The width: a length, or a share of the line such as "50%". As wide as the text by default. "1fr" is for a line to fill in: an empty box that takes the rest of the line.
        pub width: Width,
        /// The height, a length. As high as the content by default.
        pub height: Width,
        /// How far the box is raised above the line; negative values lower it.
        pub baseline: Option<Length>,
        /// The background: a colour, a gradient, a pattern or a picture.
        pub fill: Option<Fill>,
        /// The lines: one for all sides, or one for some of them.
        pub stroke: Option<Sides<Stroke>>,
        /// How round the corners are.
        pub radius: Corners<Size>,
        /// The distance from the edge to the content.
        pub inset: Sides<Size>,
        /// How much larger background and lines are than the box.
        pub outset: Sides<Size>,
        /// Whether what does not fit into the height is cut off, which Word always does.
        pub clip: bool,
    }
    flatten(props: TextProps)
}

/// What a shape that is a box in a line has to say besides its look.
#[derive(Debug, Clone, PartialEq)]
pub struct InLine {
    /// How its text looks.
    pub props: TextProps,
    /// How far it is raised, in points.
    pub raised: f64,
    /// Which sides have a line: left, top, right, bottom.
    pub sides: [bool; 4],
    /// The corners: from the top left one clockwise.
    pub corners: [f64; 4],
    /// Whether the text in it stands on the line around, or the box itself.
    pub text: bool,
}

/// The height of an empty box of which none is said, in points.
const EMPTY: f64 = 10.0;

/// The most a box reaches beyond its content on a side, in points.
const MOST: f64 = 500.0;

/// Reads a `box` in a line of text.
pub(crate) fn decode(map: &Map<String, Value>, cx: &mut Cx) -> Option<Inl> {
    if !stands_here("box", cx) {
        return None;
    }
    if let Some(only) = crate::moved::alone(map) {
        // A box that does nothing but hold what is turned or slanted.
        let path = map.get("content").is_some_and(Value::is_array);
        return cx.key("content", |cx| {
            if path {
                cx.index(0, |cx| crate::model::decode_inline_object(only, cx))
            } else {
                crate::model::decode_inline_object(only, cx)
            }
        });
    }
    let before = cx.problem_count();
    let around = std::mem::replace(&mut cx.in_group, 0);
    cx.in_shape = true;
    let mut b: InlineBox = decode_map(map, cx, &["type", "stroke"]);
    cx.in_shape = false;
    b.stroke = crate::values::drawn(map, cx);
    cx.in_group = around;
    let empty = b.content.0.is_empty();
    let strokes = b.stroke.clone().unwrap_or_default();
    let strokes = [strokes.left, strokes.top, strokes.right, strokes.bottom];
    let sides = [0, 1, 2, 3].map(|i| matches!(strokes[i], Stroke::Line(_)));
    let mut lines = strokes.iter().filter_map(|s| match s {
        Stroke::Line(l) => Some(l),
        _ => None,
    });
    let line = lines.next().cloned();
    if lines.any(|l| Some(l) != line.as_ref()) {
        fault(
            cx,
            "stroke",
            "the lines of a box in a line of text all look the same",
            "write one line and \"none\" for the sides without it, such as {\"rest\": \"1pt\", \"top\": \"none\"}",
        );
    }
    if let Width::Fraction(_) = b.width {
        let bare = matches!(b.fill, None | Some(Fill::None));
        if !empty || !bare || sides[0] || sides[1] || sides[2] {
            fault(
                cx,
                "width",
                "a box that takes the rest of the line is empty and has at most a line below",
                "give it a length such as \"4cm\", or a share such as \"50%\"",
            );
        }
        return (cx.problem_count() == before).then(|| rest_of_line(line, b.props));
    }
    if !matches!(b.height, Width::Auto | Width::Fixed(_)) {
        fault(
            cx,
            "height",
            "the height of a box in a line of text is a length",
            "write for example \"1cm\"",
        );
    }
    if empty && b.width == Width::Auto {
        cx.error_hint(
            "an empty box needs a width",
            "add for example \"width\": \"3cm\", or \"content\"",
        );
    }
    let only_text = b.content.0.iter().all(|b| matches!(b, Block::Par(_)));
    if !only_text && b.width == Width::Auto {
        fault(
            cx,
            "width",
            "a box in a line of text needs a width if it holds more than text",
            "add for example \"width\": \"5cm\"",
        );
    }
    // What a style adds between lines would stand below the last one, where
    // it pushes the text out of the middle.
    for block in &mut b.content.0 {
        if let Block::Par(p) = block {
            p.par.line_spacing.get_or_insert(LineSpacing::Multiple(1.0));
        }
    }
    if !empty {
        no_words_in_note("box", cx);
    }
    if cx.problem_count() > before {
        return None;
    }
    let add = |a: Size, b: Size| a.0.0.clamp(0.0, MOST) + b.0.0.clamp(0.0, MOST);
    let inset = [
        add(b.inset.left, b.outset.left),
        add(b.inset.top, b.outset.top),
        add(b.inset.right, b.outset.right),
        add(b.inset.bottom, b.outset.bottom),
    ];
    let out = |s: Size| s.0.0.clamp(0.0, MOST);
    let more = |w: Width, by: f64| match w {
        Width::Fixed(l) => Some(Width::Fixed(Length::pt((l.0 + by).max(0.0)))),
        Width::Auto => None,
        w => Some(w),
    };
    let width = more(b.width, out(b.outset.left) + out(b.outset.right));
    let mut height = more(b.height, out(b.outset.top) + out(b.outset.bottom));
    if empty && height.is_none() {
        height = Some(Width::Fixed(Length::pt(EMPTY.max(inset[1] + inset[3]))));
    }
    let r = b.radius;
    let corners =
        [r.top_left, r.top_right, r.bottom_right, r.bottom_left].map(|r| r.0.0.clamp(0.0, MOST));
    let size = |v: f64| Size(Length::pt(v));
    let spec = ShapeSpec {
        width,
        height,
        fill: b.fill,
        stroke: line.map_or(Stroke::None, Stroke::Line),
        inset: Some(Sides {
            left: size(inset[0]),
            top: size(inset[1]),
            right: size(inset[2]),
            bottom: size(inset[3]),
        }),
        valign: Some(VAlign::Top),
        color: b.props.color.map(|c| c.flat),
        decorative: empty,
        content: b.content,
        ..ShapeSpec::default()
    };
    let in_line = InLine {
        props: b.props,
        raised: b.baseline.map_or(0.0, |l| l.0.clamp(-1584.0, 1584.0)),
        sides,
        corners,
        text: only_text && !empty,
    };
    Some(Inl::Shape(Box::new(Shape {
        tag: "textbox",
        spec,
        form: Form::Preset("rect"),
        glue: None,
        tilt: None,
        mirror: false,
        flow: crate::shape::TextFlow::default(),
        mark: None,
        in_line: Some(Box::new(in_line)),
    })))
}

fn fault(cx: &mut Cx, key: &str, what: &str, hint: &str) {
    cx.key(key, |cx| cx.error_hint(what, hint));
}

/// A line to fill in, up to the margin or to what follows.
fn rest_of_line(line: Option<Line>, mut props: TextProps) -> Inl {
    let leader = match &line {
        None => Leader::None,
        Some(l) => match l.dash.plain() {
            Dash::Dotted => Leader::Dots,
            Dash::Dashed | Dash::DashDotted => Leader::Dashes,
            _ => Leader::Line,
        },
    };
    if let Some(paint) = line.and_then(|l| l.paint) {
        props.color = Some(paint.into());
    }
    Inl::Repeat(leader, Box::new(props))
}

/// How far the control points of a quarter of a circle lie from its ends, as
/// a share of the radius.
const ROUND: f64 = 0.552_284_75;

impl InLine {
    /// Whether the box is more than a plain rectangle. The round one Word
    /// knows by name takes room from the text when it is fitted to it.
    pub(crate) fn is_own(&self) -> bool {
        self.sides.iter().any(|s| *s != self.sides[0]) || self.corners.iter().any(|c| *c > 0.0)
    }

    /// The outline of the box, which is filled, and the lines around it.
    pub(crate) fn outline(&self, (w, h): (f64, f64)) -> (Vec<PathItem>, Vec<PathItem>) {
        let most = (w.min(h) / 2.0).max(0.0);
        let [tl, tr, br, bl] = self.corners.map(|r| r.min(most));
        let at = Point::new;
        // Clockwise from the left end of the upper side: each side, and the
        // corner after it.
        let runs = [
            (1, at(tl, 0.0), at(w - tr, 0.0), at(w, 0.0), at(w, tr)),
            (2, at(w, tr), at(w, h - br), at(w, h), at(w - br, h)),
            (3, at(w - br, h), at(bl, h), at(0.0, h), at(0.0, h - bl)),
            (0, at(0.0, h - bl), at(0.0, tl), at(0.0, 0.0), at(tl, 0.0)),
        ];
        let bend = |from: Point, corner: Point, to: Point| {
            let near = |p: Point| {
                at(
                    p.x + (corner.x - p.x) * ROUND,
                    p.y + (corner.y - p.y) * ROUND,
                )
            };
            (from != to).then(|| PathItem::Cubic(near(from), near(to), to))
        };
        let mut area = vec![PathItem::Move(runs[0].1)];
        for (_, _, end, corner, next) in runs {
            area.push(PathItem::Line(end));
            area.extend(bend(end, corner, next));
        }
        area.push(PathItem::Close);
        let shown = |i: usize| self.sides[runs[i % 4].0];
        if (0..4).all(shown) {
            return (area.clone(), area);
        }
        // Each row of sides that have a line begins after one that has none.
        let first = (0..4).find(|i| !shown(*i)).unwrap_or(0);
        let mut lines = Vec::new();
        for i in first + 1..first + 4 {
            if !shown(i) {
                continue;
            }
            let (_, start, end, corner, next) = runs[i % 4];
            if !shown(i + 3) {
                lines.push(PathItem::Move(start));
            }
            lines.push(PathItem::Line(end));
            if shown(i + 1) {
                lines.extend(bend(end, corner, next));
            }
        }
        (area, lines)
    }

    /// How far the box stands below the line of the text, in points:
    /// `size` is that of its letters, `high` the height of the box.
    pub(crate) fn lowered(&self, spec: &ShapeSpec, high: f64, size: f64) -> f64 {
        if !self.text {
            return -self.raised;
        }
        let edges = spec.inset.unwrap_or_default();
        let below = match spec.height {
            // The text stands at the top.
            Some(Width::Fixed(_)) => high - edges.top.0.0 - UP * size,
            _ => edges.bottom.0.0 + DOWN * size,
        };
        below.max(0.0) - self.raised
    }
}

/// How far a line of text reaches above and below the line the letters stand
/// on, as a share of their size; what the common fonts have.
const UP: f64 = 0.95;
const DOWN: f64 = 0.25;
