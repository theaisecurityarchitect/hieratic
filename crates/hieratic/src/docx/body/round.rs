//! The round corners of a `block`. A table has none in Word, so a strip is
//! drawn above and below the cell with the content: as high as its corners,
//! in a row of that height, with the lines and the background of the box.
//! The box can still grow, hold everything and go on over the page.

use super::{Body, gap_par_with};
use crate::arrange::Round;
use crate::curve::PathItem;
use crate::curve::Point;
use crate::docx::Rels;
use crate::model::{Floating, Place, Wrap, XFrom, YFrom};
use crate::shape::{Fill, Form, Group, GroupSpec, Part, Parts, Shape, ShapeSpec};
use crate::values::{Length, Stroke, Width};
use crate::xml::Xml;

/// How far a strip reaches under the cell next to it, in points, so that no
/// gap shows between the two.
const UNDER: f64 = 1.0;

/// A quarter of a circle is nearly this curve.
const ARC: f64 = 0.552_284_75;

/// Half of a round corner, as a curve from one point to another. `quarter` is
/// the curve of the whole corner.
fn halves(quarter: [Point; 4]) -> [[Point; 4]; 2] {
    let mid = |a: Point, b: Point| Point::new((a.x + b.x) / 2.0, (a.y + b.y) / 2.0);
    let [a, b, c, d] = quarter;
    let (ab, bc, cd) = (mid(a, b), mid(b, c), mid(c, d));
    let (abc, bcd) = (mid(ab, bc), mid(bc, cd));
    let m = mid(abc, bcd);
    [[a, ab, abc, m], [m, bcd, cd, d]]
}

/// A strip above the content, seen with its straight edge below: the outline
/// of the fill and those of the lines at the left, the top and the right.
struct Strip {
    /// Up the left side, over the top and down the right side.
    left: Vec<[Point; 4]>,
    top: Vec<[Point; 4]>,
    right: Vec<[Point; 4]>,
}

/// A straight piece, written as a curve.
fn straight(a: Point, b: Point) -> [Point; 4] {
    [a, a, b, b]
}

impl Strip {
    /// `width` and `height` of the strip, the part `under` the cell included,
    /// and the radius of both corners.
    fn new(width: f64, height: f64, left: f64, right: f64) -> Self {
        let p = Point::new;
        let corner = |from: Point, corner: Point, to: Point| {
            let near = |a: Point| p(a.x + (corner.x - a.x) * ARC, a.y + (corner.y - a.y) * ARC);
            halves([from, near(from), near(to), to])
        };
        let [l1, l2] = corner(p(0.0, left), p(0.0, 0.0), p(left, 0.0));
        let [r1, r2] = corner(p(width - right, 0.0), p(width, 0.0), p(width, right));
        Self {
            left: vec![straight(p(0.0, height), p(0.0, left)), l1],
            top: vec![l2, straight(p(left, 0.0), p(width - right, 0.0)), r1],
            right: vec![r2, straight(p(width, right), p(width, height))],
        }
    }
}

/// Puts curves that follow on each other into one outline. `flip` turns it
/// upside down in a strip of that height.
fn outline(parts: &[&[[Point; 4]]], flip: Option<f64>) -> Vec<PathItem> {
    let at = |p: Point| match flip {
        Some(h) => Point::new(p.x, h - p.y),
        None => p,
    };
    let mut out = Vec::new();
    for [a, b, c, d] in parts.iter().copied().flatten().copied() {
        if out.is_empty() {
            out.push(PathItem::Move(at(a)));
        }
        if a == d {
            continue;
        }
        out.push(if a == b && c == d {
            PathItem::Line(at(d))
        } else {
            PathItem::Cubic(at(b), at(c), at(d))
        });
    }
    out
}

fn thick(s: &Stroke) -> f64 {
    match s {
        Stroke::Line(l) => l.thickness.map_or(1.0, |t| t.0.0),
        _ => 0.0,
    }
}

impl Round {
    /// Half of the thickest line, in points: Word keeps that much room around
    /// a drawing in a line of text.
    fn half(&self) -> f64 {
        let s = &self.stroke;
        let all = [&s.left, &s.top, &s.right, &s.bottom];
        all.into_iter().map(thick).fold(0.0, f64::max) / 2.0
    }

    /// The same in twips.
    pub(super) fn margin(&self) -> i32 {
        Length::pt(self.half()).twips()
    }
}

impl Body<'_> {
    /// Writes the paragraph with the strip above (`top`) or below the content
    /// of a box with round corners. `width` is that of the box in twips.
    /// Inside a note Word lets nothing float.
    pub(super) fn strip(
        &mut self,
        x: &mut Xml,
        rels: &mut Rels,
        round: &Round,
        top: bool,
        width: i32,
        in_line: bool,
    ) {
        let w = f64::from(width) / 20.0;
        let own = if top { round.top() } else { round.bottom() };
        let under = if in_line { 0.0 } else { UNDER };
        let h = own + under;
        let (left, right) = if top {
            (round.radius.top_left, round.radius.top_right)
        } else {
            (round.radius.bottom_left, round.radius.bottom_right)
        };
        // Two corners next to each other share the width.
        let most = w / 2.0;
        let edge = if top {
            &round.stroke.top
        } else {
            &round.stroke.bottom
        };
        // The radius is that of the outer edge, the line runs in the middle.
        let inner = |r: f64, side: &Stroke| {
            let line = thick(edge).max(thick(side));
            (r.min(most) - line / 2.0).max(0.0)
        };
        let strip = Strip::new(
            w,
            h,
            inner(left, &round.stroke.left),
            inner(right, &round.stroke.right),
        );
        let flip = (!top).then_some(h);
        let mut parts = Vec::new();
        let mut add = |items: Vec<PathItem>, fill: Option<Fill>, stroke: Stroke| {
            parts.push(Part::Shape(Box::new(Shape {
                tag: "shape",
                spec: ShapeSpec {
                    width: Some(Width::Fixed(Length::pt(w))),
                    height: Some(Width::Fixed(Length::pt(h))),
                    fill: Some(fill.unwrap_or(Fill::None)),
                    stroke,
                    ..ShapeSpec::default()
                },
                form: Form::Outline(items, Point::new(0.0, 0.0), (w, h)),
                glue: None,
                tilt: None,
                mirror: false,
                flow: crate::shape::TextFlow::default(),
                mark: None,
                in_line: None,
            })));
        };
        if let Some(fill) = round.fill {
            let mut items = outline(&[&strip.left, &strip.top, &strip.right], flip);
            items.push(PathItem::Close);
            add(items, Some(Fill::Color(fill)), Stroke::None);
        }
        let sides = [&round.stroke.left, edge, &round.stroke.right];
        let pieces: [&[[Point; 4]]; 3] = [&strip.left, &strip.top, &strip.right];
        // Sides that look alike are one line, so that it meets itself at the
        // corners.
        let mut from = 0;
        while from < 3 {
            let alike = (from..3).take_while(|i| sides[*i] == sides[from]).count();
            if matches!(sides[from], Stroke::Line(_)) {
                let items = outline(&pieces[from..from + alike], flip);
                add(items, None, sides[from].clone());
            }
            from += alike;
        }
        if parts.is_empty() {
            gap_par_with(x, 1.0, top, |_| {});
            return;
        }
        let offset = |v: f64| Some(Place::Offset(Length::pt(v)));
        let place = if in_line {
            Floating::default()
        } else {
            Floating {
                wrap: Some(Wrap::Behind),
                x: offset(0.0),
                y: offset(if top { 0.0 } else { -under }),
                x_from: Some(XFrom::Column),
                y_from: Some(YFrom::Paragraph),
                ..Floating::default()
            }
        };
        let id = self.next_id;
        let group = Group {
            stands_for: None,
            spec: GroupSpec {
                elements: Parts(parts),
                name: Some(format!("Corners {id}")),
                decorative: true,
                place,
                ..GroupSpec::default()
            },
            area: (Point::new(0.0, 0.0), (w, h)),
        };
        if !in_line {
            gap_par_with(x, 1.0, top, |x| self.group(x, rels, &group));
            return;
        }
        let half = round.half();
        // Above the content the line is as high as the drawing, which is let
        // down to the cell; letters as small as can be add nothing to it.
        // Below, the drawing fills a line of its own height.
        let (line, rule, down) = if top {
            ("240".to_owned(), "auto", (half * 2.0).round().max(1.0))
        } else {
            (Length::pt(own).twips().to_string(), "exact", 0.0)
        };
        let small = format!("<w:rPr><w:position w:val=\"-{down}\"/><w:sz w:val=\"2\"/></w:rPr>");
        x.open("w:p", &[]).open("w:pPr", &[]);
        if top {
            x.empty("w:keepNext", &[]);
        }
        let spacing = [
            ("w:before", "0"),
            ("w:after", "0"),
            ("w:line", line.as_str()),
            ("w:lineRule", rule),
        ];
        x.empty("w:spacing", &spacing);
        x.raw(&small).close("w:pPr");
        let mut run = Xml::fragment();
        self.group(&mut run, rels, &group);
        x.raw(&run.finish().replacen("<w:r>", &format!("<w:r>{small}"), 1));
        x.close("w:p");
    }
}
