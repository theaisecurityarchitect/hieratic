//! Shapes, boxes of text and groups, as Word draws them since 2010.

use kheru_ooxml::drawing as dml;
use kheru_ooxml::units::Emu;
use kheru_ooxml::xml::XmlWriter;

use super::{
    BlockCx, Body, Frame, Rels, Said, drawing_end, drawing_start, ends_without_paragraph, said,
    tiny_par,
};
use crate::curve::{self, PathItem, Point};
use crate::glue::Hold;
use crate::model::{Block, Floating, TextProps, Theme, Wrap};
use crate::shape::{self, Fill, FillFit, Form, Group, Part, Room, Shape, Tip};
use crate::values::{Color, Dash, HAlign, Line, LineCap, LineJoin, VAlign};
use crate::xml::Xml;

/// The namespace of shapes.
pub const WPS: &str = "http://schemas.microsoft.com/office/word/2010/wordprocessingShape";
/// The namespace of groups.
pub const WPG: &str = "http://schemas.microsoft.com/office/word/2010/wordprocessingGroup";

/// The namespace of drawing canvases.
pub const WPC: &str = "http://schemas.microsoft.com/office/word/2010/wordprocessingCanvas";

/// What opens a canvas: it shows nothing of its own.
const CANVAS: &str = "<wpc:wpc><wpc:bg/><wpc:whole/>";

/// Points in EMU.
fn emu(pt: f64) -> i64 {
    (pt * 12700.0).round() as i64
}

/// A side of a drawing in EMU: Word takes up to 22 inches.
fn side(pt: f64) -> i64 {
    emu(pt.clamp(0.0, shape::MAX_SIDE))
}

/// A turn in sixty-thousandths of a degree, from zero to less than a full
/// one. Rounded first, so that next to a full turn is no turn.
pub(super) fn turn_of(degrees: Option<f64>) -> i64 {
    ((degrees.unwrap_or(0.0) * 60_000.0).round() as i64).rem_euclid(21_600_000)
}

/// The room around something drawn, across and down in EMU: what `grow`
/// asks for, and what a turn needs.
///
/// The size Word is told is that before the turn. Word itself lays out
/// what is turned onto its side as high as it was wide; whatever reaches
/// beyond that is named as room around it.
pub(super) fn room_around(size: (f64, f64), turn: i64, grow: i64) -> (String, String) {
    let (w, h) = size;
    let degrees = turn as f64 / 60_000.0;
    let (sin, cos) = degrees.to_radians().sin_cos();
    let on_its_side = (45.0..135.0).contains(&(degrees % 180.0));
    let (laid_w, laid_h) = if on_its_side { (h, w) } else { (w, h) };
    let over_w = (((w * cos).abs() + (h * sin).abs() - laid_w) / 2.0).max(0.0);
    let over_h = (((w * sin).abs() + (h * cos).abs() - laid_h) / 2.0).max(0.0);
    let room = |over: f64| (grow + emu(over)).to_string();
    (room(over_w), room(over_h))
}

/// A colour of the drawing layer. `auto` is what the place asks for.
fn ink(c: Color, auto: Color, shows: f64) -> kheru_ooxml::color::Color {
    crate::chart::paint(c)
        .or_else(|| crate::chart::paint(auto))
        .unwrap_or_else(|| kheru_ooxml::color::Color::rgb(0, 0, 0))
        .with_alpha(shows)
}

const WHITE: Color = Color::Rgb(255, 255, 255);

/// Writes what the shared layer knows how to write.
fn shared(x: &mut Xml, write: impl FnOnce(&mut XmlWriter)) {
    let mut w = XmlWriter::new();
    write(&mut w);
    x.raw(&w.finish());
}

/// Writes dashes of these lengths. Word counts them in thicknesses of the
/// line and begins with the first, so the pattern is turned to where it is to
/// begin.
fn own_dash(x: &mut Xml, lengths: &[Option<f64>], phase: f64, thick: f64) {
    let mut all: Vec<f64> = lengths.iter().map(|l| l.unwrap_or(thick)).collect();
    if all.len() % 2 == 1 {
        all.extend_from_within(..);
    }
    let whole: f64 = all.iter().sum();
    if whole <= 0.0 {
        return;
    }
    let mut left = phase.rem_euclid(whole);
    // The first pieces go to the end, the one that is cut in two parts.
    let mut pairs: Vec<(f64, f64)> = Vec::new();
    let mut moved: Vec<(f64, f64)> = Vec::new();
    for pair in all.as_chunks::<2>().0 {
        let (dash, gap) = (pair[0], pair[1]);
        if left <= 0.0 {
            pairs.push((dash, gap));
        } else if left < dash {
            pairs.push((dash - left, gap));
            moved.push((left, 0.0));
        } else if left < dash + gap {
            pairs.push((0.0, dash + gap - left));
            moved.push((dash, left - dash));
        } else {
            moved.push((dash, gap));
        }
        left = (left - dash - gap).max(0.0);
    }
    pairs.extend(moved);
    x.open("a:custDash", &[]);
    for (dash, gap) in pairs {
        let share = |v: f64| ((v / thick * 100_000.0).round().min(1.0e9) as i64).to_string();
        x.empty("a:ds", &[("d", &share(dash)), ("sp", &share(gap))]);
    }
    x.close("a:custDash");
}

/// A gradient or a pattern as Word draws it.
fn native(fill: &Fill, shows: f64, theme: &Theme) -> dml::Fill {
    match fill {
        Fill::None | Fill::Picture(..) | Fill::Tile(_) => dml::Fill::None,
        Fill::Color(c) => dml::Fill::Solid(ink(*c, WHITE, shows)),
        Fill::Gradient(g) => {
            let stops = match g.gradient {
                shape::GradientKind::Radial => g.to_corners(theme),
                _ => g.colors(theme),
            };
            dml::Fill::Gradient(dml::Gradient {
                stops: stops
                    .into_iter()
                    .map(|(at, c)| ((at * 100_000.0).round() as u32, ink(c, WHITE, shows)))
                    .collect(),
                kind: match g.gradient {
                    shape::GradientKind::Radial => dml::GradientKind::Radial,
                    _ => dml::GradientKind::Linear(turn_of(Some(g.angle)) as i32),
                },
            })
        }
        Fill::Pattern(p) => dml::Fill::Pattern(
            match p.pattern {
                shape::PatternKind::Stripes => match p.angle.rem_euclid(180.0) {
                    a if a < 22.5 || a > 157.5 => "ltHorz",
                    a if a < 67.5 => "wdDnDiag",
                    a if a < 112.5 => "ltVert",
                    _ => "wdUpDiag",
                },
                shape::PatternKind::Grid => "lgGrid",
                shape::PatternKind::Dots => "pct20",
                shape::PatternKind::Checks => "lgCheck",
            },
            ink(p.color, Color::BLACK, shows),
            ink(p.background.unwrap_or(WHITE), WHITE, shows),
        ),
    }
}

/// Writes the line of something drawn.
pub(super) fn outline(x: &mut Xml, line: Option<&Line>, shows: f64, tips: [Tip; 2], theme: &Theme) {
    let Some(l) = line else {
        x.open("a:ln", &[]).empty("a:noFill", &[]).close("a:ln");
        return;
    };
    // Drawn lines are not bound to the widths of borders.
    let mut width = l.thickness.map_or(0.5, |t| t.0.0).clamp(0.1, 1584.0);
    if l.dash == Dash::Thick && l.thickness.is_none() {
        width = 2.25;
    }
    let thick = width;
    let width = emu(width).to_string();
    let mut attrs = vec![("w", width.as_str())];
    match l.cap {
        Some(LineCap::Round) => attrs.push(("cap", "rnd")),
        Some(LineCap::Square) => attrs.push(("cap", "sq")),
        Some(LineCap::Butt) => attrs.push(("cap", "flat")),
        None => {}
    }
    match l.dash {
        Dash::Double => attrs.push(("cmpd", "dbl")),
        Dash::Triple => attrs.push(("cmpd", "tri")),
        _ => {}
    }
    x.open("a:ln", &attrs);
    match &l.finest.blend {
        Some(fill) => {
            let drawn = native(fill, shows, theme);
            shared(x, |w| drawn.write(w));
        }
        None => {
            let color = ink(l.paint.unwrap_or(Color::Auto), Color::BLACK, shows);
            shared(x, |w| color.write_solid(w));
        }
    }
    let lengths = if l.finest.lengths.is_empty() {
        l.dash.lengths()
    } else {
        &l.finest.lengths
    };
    if lengths.is_empty() {
        let dash = match l.dash {
            Dash::Dotted => Some("sysDot"),
            Dash::Dashed => Some("dash"),
            Dash::DashDotted => Some("dashDot"),
            _ => None,
        };
        if let Some(dash) = dash {
            x.empty("a:prstDash", &[("val", dash)]);
        }
    } else {
        own_dash(x, lengths, l.finest.phase, thick);
    }
    match l.join {
        Some(LineJoin::Round) => x.empty("a:round", &[]),
        Some(LineJoin::Bevel) => x.empty("a:bevel", &[]),
        Some(LineJoin::Miter) => {
            let limit = l.miter_limit.unwrap_or(4.0).clamp(1.0, 100.0);
            let limit = ((limit * 100_000.0).round() as i64).to_string();
            x.empty("a:miter", &[("lim", &limit)])
        }
        None => x,
    };
    for (name, tip) in [("a:headEnd", tips[0]), ("a:tailEnd", tips[1])] {
        if let Some(kind) = tip.name() {
            x.empty(name, &[("type", kind), ("w", "med"), ("len", "med")]);
        }
    }
    x.close("a:ln");
}

/// How far a line reaches beyond what it goes around, in EMU.
pub(super) fn reach(line: Option<&Line>, tips: bool) -> i64 {
    line.map_or(0, |l| {
        let half = l.thickness.map_or(0.5, |t| t.0.0) / 2.0;
        // The head of an arrow is three lines wide.
        emu(if tips { (half * 4.0).max(3.0) } else { half })
    })
}

/// How far the lines in a group reach beyond it at most, in EMU.
fn group_reach(g: &Group) -> i64 {
    g.spec
        .elements
        .0
        .iter()
        .map(|part| match part {
            Part::Shape(s) => reach(s.line_around().as_ref(), s.has_tips()),
            Part::Picture(_) => 0,
            Part::Group(inner) => group_reach(inner),
        })
        .max()
        .unwrap_or(0)
}

/// An outline for the file: its area is the corner and the size it was
/// drawn in, which Word stretches to the size of the shape.
fn path(items: &[PathItem], corner: Point, size: (f64, f64), filled: bool) -> dml::Path {
    // Office keeps these numbers in 32 bits. Only how they relate counts.
    let reach = curve::bounds(items).map_or(0.0, |(a, b)| {
        [
            a.x - corner.x,
            a.y - corner.y,
            b.x - corner.x,
            b.y - corner.y,
        ]
        .iter()
        .fold(size.0.max(size.1), |m, v| m.max(v.abs()))
    });
    // The points that bend a curve lie further out.
    let scale = (40_000.0 / reach.max(1.0)).min(1.0);
    let emu = |pt: f64| (pt * scale * 12700.0).round().clamp(-2.0e9, 2.0e9) as i64;
    let at = |p: Point| (emu(p.x - corner.x), emu(p.y - corner.y));
    let commands = items
        .iter()
        .map(|item| match *item {
            PathItem::Move(p) => {
                let (x, y) = at(p);
                dml::PathCommand::MoveTo(x, y)
            }
            PathItem::Line(p) => {
                let (x, y) = at(p);
                dml::PathCommand::LineTo(x, y)
            }
            PathItem::Cubic(a, b, c) => {
                let ((x1, y1), (x2, y2), (x, y)) = (at(a), at(b), at(c));
                dml::PathCommand::CubicTo(x1, y1, x2, y2, x, y)
            }
            PathItem::Close => dml::PathCommand::Close,
        })
        .collect();
    dml::Path {
        w: emu(size.0),
        h: emu(size.1),
        fill: filled,
        stroke: true,
        commands,
    }
}

/// How rounded the corners of a rectangle are, in the measure of Word: the
/// radius as a share of the shorter side, up to a half.
fn rounding(shape: &Shape, size: (f64, f64)) -> i64 {
    let short = size.0.min(size.1).max(0.1);
    match shape.spec.radius {
        Some(r) => ((r.0.0 / short).min(0.5) * 100_000.0).round() as i64,
        None if shape.spec.shape.trim().eq_ignore_ascii_case("pill") => 50_000,
        None => 16_667,
    }
}

/// Where something drawn stands in what surrounds it, in EMU.
#[derive(Clone, Copy)]
pub(super) struct At {
    pub x: i64,
    pub y: i64,
    /// Whether that is a group.
    pub in_group: bool,
    /// How much larger it is drawn, across and down.
    pub scale: (f64, f64),
}

/// Where the only thing in a frame stands.
pub(super) const ALONE: At = At {
    x: 0,
    y: 0,
    in_group: false,
    scale: (1.0, 1.0),
};

/// What lines hold on to, while a drawing is written: the number of the
/// shape in the file and those of its points, by its mark.
pub(super) type Marks = std::collections::BTreeMap<u32, (String, [Option<u8>; 4])>;

/// Whether lines of the group itself hold on to something.
fn has_glue(g: &Group) -> bool {
    g.spec.elements.0.iter().any(|p| {
        matches!(p, Part::Shape(s) if s.glue.as_ref().is_some_and(|g| g.ends.iter().any(Option::is_some)))
    })
}

/// A corner of a polygon around a shape, for text that keeps close to it,
/// in shares of the width and the height.
type Hull = Vec<(f64, f64)>;

/// The outline text keeps to, if the shape is not simply a box. Word
/// mirrors it together with the shape.
fn hull(shape: &Shape) -> Option<Hull> {
    match &shape.form {
        Form::Preset("ellipse") => Some(
            (0..24)
                .map(|i| {
                    let (sin, cos) = (f64::from(i) * std::f64::consts::TAU / 24.0).sin_cos();
                    (0.5 + cos / 2.0, 0.5 + sin / 2.0)
                })
                .collect(),
        ),
        Form::Preset("diamond") => Some(vec![(0.5, 0.0), (1.0, 0.5), (0.5, 1.0), (0.0, 0.5)]),
        Form::Preset("triangle") => Some(vec![(0.5, 0.0), (1.0, 1.0), (0.0, 1.0)]),
        Form::Outline(items, corner, (w, h)) if *w > 0.0 && *h > 0.0 => {
            curve::hull(items).map(|points| {
                points
                    .into_iter()
                    .map(|p| ((p.x - corner.x) / w, (p.y - corner.y) / h))
                    .collect()
            })
        }
        _ => None,
    }
}

/// The drawing of a canvas once more, with a group in its place. What is
/// replaced are elements: text has no signs that open one.
fn as_group(run: &str, (cx, cy): (i64, i64)) -> String {
    let from = run.find("<w:drawing>").unwrap_or(0);
    let to = run.rfind("</mc:Choice>").unwrap_or(run.len());
    let open = format!(
        "<wpg:wgp><wpg:cNvGrpSpPr/><wpg:grpSpPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"{cx}\" cy=\"{cy}\"/><a:chOff x=\"0\" y=\"0\"/><a:chExt cx=\"{cx}\" cy=\"{cy}\"/></a:xfrm></wpg:grpSpPr>"
    );
    run[from..to]
        .replace("<wpg:wgp>", "<wpg:grpSp>")
        .replace("</wpg:wgp>", "</wpg:grpSp>")
        .replacen(WPC, WPG, 1)
        .replacen(CANVAS, &open, 1)
        .replace("</wpc:wpc>", "</wpg:wgp>")
}

impl Body<'_> {
    /// The number of a part in the file.
    fn number(&mut self, part: &Part) -> String {
        let known = match part {
            Part::Shape(s) => s.mark.and_then(|m| self.marks.get(&m)),
            _ => None,
        };
        match known {
            Some((id, _)) => id.clone(),
            None => self.id().to_string(),
        }
    }

    /// The room a drawing takes shares of.
    pub(super) fn room(&self, place: &Floating) -> Room {
        shape::room_of(
            place,
            self.avail,
            (self.section.text, self.section.height),
            self.section.paper,
        )
    }

    /// Writes a shape: in the line, or floating with text around it.
    pub(super) fn shape(&mut self, x: &mut Xml, rels: &mut Rels, s: &Shape, letters: f64) {
        let room = self.room(&s.spec.place);
        let letters = s.letters(letters);
        let (w, h) = s.size_in_line(room, letters);
        // What is larger than Word draws is made smaller as a whole.
        let scale = (shape::MAX_SIDE / w.max(h).max(0.1)).min(1.0);
        let (w, h) = (w * scale, h * scale);
        let line = s.line_around();
        let tips = s.has_tips();
        let turn = turn_of(s.spec.rotate);
        let (room_w, room_h) = room_around((w, h), turn, reach(line.as_ref(), tips));
        let id = self.id().to_string();
        let usual = match s.tag {
            "textbox" => "Text Box",
            "line" => "Line",
            _ => "Shape",
        };
        let name = s
            .spec
            .name
            .clone()
            .unwrap_or_else(|| format!("{usual} {id}"));
        let hull = (s.spec.place.wrap == Some(Wrap::Tight) && turn == 0)
            .then(|| hull(s))
            .flatten();
        let link = self.leads_to(rels, s.spec.link.as_ref());
        let outer = drawing_start(
            x,
            &s.spec.place,
            &Frame {
                id: &id,
                name: &name,
                alt: s.spec.alt.as_deref().unwrap_or(""),
                decorative: s.spec.decorative,
                link: link.as_deref(),
                size: (side(w), side(h)),
                room: (&room_w, &room_h),
                keeps_shape: false,
                needs: Some("wps"),
                hull: hull.as_deref(),
                drop: s
                    .in_line
                    .as_ref()
                    .map_or(0, |b| (b.lowered(&s.spec, h, letters) * 2.0).round() as i64)
                    .clamp(-3168, 3168),
            },
        );
        x.open("a:graphic", &[("xmlns:a", super::A)]);
        x.open("a:graphicData", &[("uri", WPS)]);
        x.open("wps:wsp", &[]);
        self.shape_body(x, rels, s, ALONE, (w, h), [None; 2]);
        x.close("wps:wsp").close("a:graphicData").close("a:graphic");
        drawing_end(x, outer, true);
    }

    /// Writes what is in a shape: its look and its text.
    /// `holds` names what a line holds on to: the number in the file and
    /// that of the point.
    fn shape_body(
        &mut self,
        x: &mut Xml,
        rels: &mut Rels,
        s: &Shape,
        at: At,
        size: (f64, f64),
        holds: [Option<(&str, u8)>; 2],
    ) {
        let spec = &s.spec;
        let (w, h) = size;
        // In a group the group is brought to size, not its parts.
        let (cx, cy) = if at.in_group {
            (emu(w * at.scale.0), emu(h * at.scale.1))
        } else {
            (side(w), side(h))
        };
        let grows = !spec.content.0.is_empty()
            && !matches!(
                spec.height,
                Some(crate::values::Width::Fixed(_) | crate::values::Width::Ratio(_))
            )
            && matches!(s.form, Form::Preset(_))
            && s.tag != "circle";
        if s.glue.is_some() {
            x.open("wps:cNvCnPr", &[]);
            for (name, hold) in ["a:stCxn", "a:endCxn"].into_iter().zip(holds) {
                if let Some((id, point)) = hold {
                    x.empty(name, &[("id", id), ("idx", &point.to_string())]);
                }
            }
            x.close("wps:cNvCnPr");
        } else if s.tag == "textbox" {
            x.empty("wps:cNvSpPr", &[("txBox", "1")]);
        } else {
            x.empty("wps:cNvSpPr", &[]);
        }
        x.open("wps:spPr", &[]);
        let (flip_h, flip_v) = s.mirrored();
        let (rot, flip_h, flip_v) = match &s.glue {
            Some(g) => (if g.turned { 5_400_000 } else { 0 }, g.flip.0, g.flip.1),
            None => (turn_of(spec.rotate) as i32, flip_h, flip_v),
        };
        let transform = dml::Transform {
            rot,
            flip_h,
            flip_v,
            ..dml::Transform::new(Emu(at.x), Emu(at.y), Emu(cx), Emu(cy))
        };
        let unfilled = matches!(spec.fill, None | Some(Fill::None));
        let geometry = match &s.form {
            Form::Line(_) if let Some(g) = &s.glue => {
                let bend = g.bend.map(|b| ("adj1", b));
                dml::Geometry::Preset(g.preset, bend.into_iter().collect())
            }
            Form::Preset(_) if let Some(b) = s.in_line.as_ref().filter(|b| b.is_own()) => {
                let (area, lines) = b.outline(size);
                let mut area = path(&area, Point::ZERO, size, true);
                area.stroke = false;
                dml::Geometry::Custom(
                    vec![area, path(&lines, Point::ZERO, size, false)],
                    dml::MID_SITES,
                )
            }
            Form::Preset(name) => {
                let mut adjust = Vec::new();
                if *name == "roundRect" {
                    adjust.push(("adj", rounding(s, size)));
                }
                if let Some(tip) = spec.tip {
                    let share = |v: f64, side: f64| {
                        (((v - side / 2.0) / side.max(0.1)).clamp(-100.0, 100.0) * 100_000.0)
                            .round() as i64
                    };
                    adjust.push(("adj1", share(tip.0, w)));
                    adjust.push(("adj2", share(tip.1, h)));
                    if *name == "wedgeRoundRectCallout" {
                        adjust.push(("adj3", 16_667));
                    }
                }
                dml::Geometry::Preset(name, adjust)
            }
            Form::Line(_) => {
                let items = s.line(Room {
                    width: w.max(0.0).hypot(h),
                    height: 0.0,
                });
                let items = match &s.form {
                    Form::Line(Some(_)) => items,
                    // Its length is that of the drawing, whatever the
                    // share was taken of.
                    _ => {
                        let (a, b) = curve::bounds(&items).unwrap_or_default();
                        let (sx, sy) = (
                            if b.x > a.x { w / (b.x - a.x) } else { 1.0 },
                            if b.y > a.y { h / (b.y - a.y) } else { 1.0 },
                        );
                        items
                            .into_iter()
                            .map(|i| match i {
                                PathItem::Move(p) => PathItem::Move(Point::new(p.x * sx, p.y * sy)),
                                PathItem::Line(p) => PathItem::Line(Point::new(p.x * sx, p.y * sy)),
                                other => other,
                            })
                            .collect()
                    }
                };
                let (a, b) = curve::bounds(&items).unwrap_or_default();
                dml::Geometry::Custom(
                    vec![path(&items, a, (b.x - a.x, b.y - a.y), false)],
                    dml::MID_SITES,
                )
            }
            Form::Outline(items, corner, own) => {
                let share = |v: f64| (v.clamp(0.0, 1.0) * 100_000.0).round() as u32;
                let whole = (!unfilled && spec.fill_rule == shape::FillRule::NonZero)
                    .then(|| crate::winding::solid(items))
                    .flatten();
                dml::Geometry::Custom(
                    match whole {
                        Some(whole) => {
                            let mut area = path(&whole, *corner, *own, true);
                            area.stroke = false;
                            vec![area, path(items, *corner, *own, false)]
                        }
                        None => vec![path(items, *corner, *own, !unfilled)],
                    },
                    curve::holds(items, *corner, *own).map(|(x, y)| (share(x), share(y))),
                )
            }
        };
        shared(x, |w| {
            transform.write(w, "a:xfrm");
            geometry.write(w);
        });
        let shows = spec.opacity.unwrap_or(1.0);
        self.fill(x, rels, spec.fill.as_ref(), shows, size);
        let line = s.line_around();
        let tips = [spec.start.0, spec.end.0];
        outline(x, line.as_ref(), shows, tips, &self.doc.theme);
        if let Some(shape::Shadow(Some(shadow))) = &spec.shadow {
            let effects = dml::Effects {
                shadow: Some(dml::Shadow {
                    color: ink(
                        shadow.paint.unwrap_or(Color::BLACK),
                        Color::BLACK,
                        shadow.opacity,
                    ),
                    blur: Emu(emu(shadow.blur.0.0)),
                    distance: Emu(emu(shadow.distance.0.0)),
                    direction: turn_of(Some(shadow.angle)) as i32,
                    inner: false,
                }),
                ..dml::Effects::default()
            };
            shared(x, |w| effects.write(w));
        }
        if let Some(t) = s.tilt {
            in_space(x, t);
        }
        x.close("wps:spPr");
        if !spec.content.0.is_empty() {
            x.open("wps:txbx", &[]).open("w:txbxContent", &[]);
            let [l, _, r, _] = s.inset();
            self.shape_text(x, rels, s, w - l - r);
            x.close("w:txbxContent").close("wps:txbx");
        }
        let [l, t, r, b] = s.inset().map(|v| emu(v).to_string());
        let anchor = match spec.valign {
            Some(VAlign::Top) => "t",
            Some(VAlign::Horizon) => "ctr",
            Some(VAlign::Bottom) => "b",
            None if s.centred() => "ctr",
            None => "t",
        };
        x.open(
            "wps:bodyPr",
            &[
                ("rot", "0"),
                (
                    "vert",
                    match s.flow.lines {
                        shape::Lines::Level => "horz",
                        shape::Lines::Down => "vert",
                        shape::Lines::Up => "vert270",
                    },
                ),
                (
                    "wrap",
                    if s.hugs() || s.flow.loose {
                        "none"
                    } else {
                        "square"
                    },
                ),
                ("lIns", &l),
                ("tIns", &t),
                ("rIns", &r),
                ("bIns", &b),
                ("anchor", anchor),
                ("anchorCtr", "0"),
            ],
        );
        x.empty(
            if grows || s.flow.loose {
                "a:spAutoFit"
            } else {
                "a:noAutofit"
            },
            &[],
        );
        x.close("wps:bodyPr");
    }

    /// Writes the text of a shape, `width` points wide.
    fn shape_text(&mut self, x: &mut Xml, rels: &mut Rels, s: &Shape, width: f64) {
        let blocks: &[Block] = &s.spec.content.0;
        let inner = BlockCx {
            text: TextProps {
                color: s.text_color(&self.doc.theme).map(Into::into),
                ..s.in_line
                    .as_ref()
                    .map(|b| b.props.clone())
                    .unwrap_or_default()
            },
            align: s.centred().then_some(HAlign::Center),
            avail: ((width * 20.0) as i32).max(20),
            flush_end: true,
            ..BlockCx::default()
        };
        // What is pending in the text around does not belong in here.
        let breaks = (self.page_break, self.col_break);
        (self.page_break, self.col_break) = (false, false);
        let after_table = self.after_table.take();
        let bare = std::mem::take(&mut self.bare);
        let mark = self.note_mark.take();
        let avail = self.avail;
        self.blocks(x, rels, blocks, &inner, None);
        self.flush_breaks(x);
        if ends_without_paragraph(blocks) {
            tiny_par(x);
        }
        self.avail = avail;
        self.note_mark = mark;
        self.after_table = after_table;
        self.bare = bare;
        (self.page_break, self.col_break) = breaks;
    }

    /// Writes what fills a shape.
    fn fill(
        &mut self,
        x: &mut Xml,
        rels: &mut Rels,
        fill: Option<&Fill>,
        shows: f64,
        (w, h): (f64, f64),
    ) {
        let made = fill.and_then(|f| self.painter.picture(f, (w, h), &self.doc.theme));
        if let Some(made) = made {
            let drawn = dml::Fill::Picture(dml::PictureFill {
                rel_id: self.media(rels, &made, crate::picture::Format::Png),
                alpha: (shows < 1.0).then(|| (shows * 100_000.0).round() as u32),
                ..dml::PictureFill::default()
            });
            return shared(x, |w| drawn.write(w));
        }
        let drawn = match fill {
            None => dml::Fill::None,
            Some(Fill::Picture(data, info, fit)) => {
                let part = self.media(rels, data, info.format);
                let mut crop = [0; 4];
                let (own_w, own_h) = info.size_pt();
                if *fit == FillFit::Cover && w > 0.0 && h > 0.0 && own_w > 0.0 && own_h > 0.0 {
                    let (wanted, own) = (w / h, own_w / own_h);
                    let cut = |v: f64| ((v / 2.0).clamp(0.0, 0.499) * 100_000.0).round() as i32;
                    if own > wanted {
                        crop = [cut(1.0 - wanted / own), 0, cut(1.0 - wanted / own), 0];
                    } else {
                        crop = [0, cut(1.0 - own / wanted), 0, cut(1.0 - own / wanted)];
                    }
                }
                dml::Fill::Picture(dml::PictureFill {
                    rel_id: part,
                    crop,
                    alpha: (shows < 1.0).then(|| (shows * 100_000.0).round() as u32),
                    ..dml::PictureFill::default()
                })
            }
            Some(fill) => native(fill, shows, &self.doc.theme),
        };
        shared(x, |w| drawn.write(w));
    }

    /// Writes a group: in the line, or floating with text around it.
    pub(super) fn group(&mut self, x: &mut Xml, rels: &mut Rels, g: &Group) {
        let room = self.room(&g.spec.place);
        let (w, h) = g.size(room);
        let scale = (shape::MAX_SIDE / w.max(h).max(0.1)).min(1.0);
        let size = (w * scale, h * scale);
        let turn = turn_of(g.spec.rotate);
        let (room_w, room_h) = room_around(
            size,
            turn,
            if g.stands_for.is_some() {
                Default::default()
            } else {
                group_reach(g)
            },
        );
        // Word leads lines anew only in a canvas, and that cannot be turned.
        let canvas = turn == 0 && has_glue(g);
        let before = std::mem::take(&mut self.marks);
        self.give_numbers(&g.spec.elements.0);
        let start = x.len();
        let id = self.id().to_string();
        let name = g.spec.name.clone().unwrap_or_else(|| format!("Group {id}"));
        let link = self.leads_to(rels, g.spec.link.as_ref());
        let outer = drawing_start(
            x,
            &g.spec.place,
            &Frame {
                id: &id,
                name: &name,
                alt: g.spec.alt.as_deref().unwrap_or(""),
                decorative: g.spec.decorative,
                link: link.as_deref(),
                size: (side(size.0), side(size.1)),
                room: (&room_w, &room_h),
                keeps_shape: false,
                needs: Some(if canvas { "wpc" } else { "wpg" }),
                hull: None,
                drop: g
                    .stands_for
                    .map_or(0, |d| (d * 2.0).round() as i64)
                    .clamp(-3168, 3168),
            },
        );
        x.open("a:graphic", &[("xmlns:a", super::A)]);
        if canvas {
            x.open("a:graphicData", &[("uri", WPC)]).raw(CANVAS);
            let (corner, own) = g.area;
            let share = |now: f64, own: f64| if own > 0.0 { now / own } else { 1.0 };
            let scale = (share(size.0, own.0), share(size.1, own.1));
            self.parts(x, rels, g, Some((corner, scale)));
            x.close("wpc:wpc").close("a:graphicData").close("a:graphic");
            x.close(outer).close("w:drawing").close("mc:Choice");
            // Not all programs know a canvas. For them the same is there as
            // a group.
            let size = (side(size.0), side(size.1));
            let copy = as_group(x.since(start), size);
            x.open("mc:Fallback", &[]).raw(&copy).close("mc:Fallback");
            x.close("mc:AlternateContent").close("w:r");
        } else {
            x.open("a:graphicData", &[("uri", WPG)]);
            x.open("wpg:wgp", &[]);
            x.empty("wpg:cNvGrpSpPr", &[]);
            self.group_body(x, rels, g, ALONE, size);
            x.close("wpg:wgp").close("a:graphicData").close("a:graphic");
            drawing_end(x, outer, true);
        }
        self.marks = before;
    }

    /// Gives the shapes that lines hold on to their numbers: a line may be
    /// written before them.
    fn give_numbers(&mut self, parts: &[Part]) {
        for part in parts {
            match part {
                Part::Shape(s) => {
                    if let Some(mark) = s.mark {
                        let id = self.id().to_string();
                        self.marks.insert(mark, (id, part.sites()));
                    }
                }
                Part::Group(g) => self.give_numbers(&g.spec.elements.0),
                Part::Picture(_) => {}
            }
        }
    }

    /// Writes a diagram, as a group of shapes.
    pub(super) fn diagram(&mut self, x: &mut Xml, rels: &mut Rels, d: &crate::diagram::Diagram) {
        let room = self.room(&d.spec.place);
        let template = self.doc.template().and_then(|t| t.styles.as_ref());
        let (size, _, font) = self.styles.letters("Normal", template);
        let font = font.or_else(|| self.doc.theme.body_font.as_ref().map(|f| f.0.clone()));
        let height = crate::diagram::height_on(f64::from(self.section.height) / 20.0);
        let group = d.shapes(
            &self.doc.theme,
            (room.width, height),
            size.unwrap_or(11.0),
            font.as_deref().unwrap_or("Calibri"),
            self.ground
                .or_else(|| self.doc.page.fill.as_ref()?.one_color()),
        );
        if let Some(group) = group {
            self.group(x, rels, &group);
        }
    }

    /// Writes where a group stands and what is in it.
    fn group_body(&mut self, x: &mut Xml, rels: &mut Rels, g: &Group, at: At, size: (f64, f64)) {
        let (corner, own) = g.area;
        x.open("wpg:grpSpPr", &[]);
        let turn = turn_of(g.spec.rotate).to_string();
        if turn == "0" {
            x.open("a:xfrm", &[]);
        } else {
            x.open("a:xfrm", &[("rot", &turn)]);
        }
        for (name, keys, values) in [
            ("a:off", ["x", "y"], [at.x, at.y]),
            (
                "a:ext",
                ["cx", "cy"],
                if at.in_group {
                    [emu(size.0), emu(size.1)]
                } else {
                    [side(size.0), side(size.1)]
                },
            ),
            ("a:chOff", ["x", "y"], [emu(corner.x), emu(corner.y)]),
            ("a:chExt", ["cx", "cy"], [emu(own.0), emu(own.1)]),
        ] {
            x.empty(
                name,
                &[
                    (keys[0], &values[0].to_string()),
                    (keys[1], &values[1].to_string()),
                ],
            );
        }
        x.close("a:xfrm").close("wpg:grpSpPr");
        self.parts(x, rels, g, None);
    }

    /// Writes what is in a group. In a canvas, which cannot bring it to
    /// size, the corner and the scale of the whole are given.
    fn parts(
        &mut self,
        x: &mut Xml,
        rels: &mut Rels,
        g: &Group,
        canvas: Option<(Point, (f64, f64))>,
    ) {
        let parts = &g.spec.elements.0;
        // A line names the numbers of what comes after it, too.
        let mut ids: Vec<String> = Vec::new();
        if has_glue(g) {
            ids = parts.iter().map(|p| self.number(p)).collect();
        }
        for (i, part) in parts.iter().enumerate() {
            if self.tick(x) {
                return;
            }
            let (corner, size) = part.frame();
            let (origin, (sx, sy)) = canvas.unwrap_or((Point::ZERO, (1.0, 1.0)));
            // What lies on its side is stretched across where it is high.
            let scale = if part.lies() { (sy, sx) } else { (sx, sy) };
            let middle = (
                (corner.x + size.0 / 2.0 - origin.x) * sx,
                (corner.y + size.1 / 2.0 - origin.y) * sy,
            );
            let at = if canvas.is_some() {
                At {
                    x: emu(middle.0 - size.0 * scale.0 / 2.0),
                    y: emu(middle.1 - size.1 * scale.1 / 2.0),
                    in_group: true,
                    scale,
                }
            } else {
                At {
                    x: emu(corner.x),
                    y: emu(corner.y),
                    in_group: true,
                    scale,
                }
            };
            let id = match ids.get(i) {
                Some(id) => id.clone(),
                None => self.number(part),
            };
            match part {
                Part::Shape(s) => {
                    x.open("wps:wsp", &[]);
                    let link = self.leads_to(rels, s.spec.link.as_ref());
                    said(
                        x,
                        "wps:cNvPr",
                        &Said {
                            id: &id,
                            name: s.spec.name.as_ref().unwrap_or(&format!("Shape {id}")),
                            alt: s.spec.alt.as_deref().unwrap_or(""),
                            decorative: s.spec.decorative,
                            link: link.as_deref(),
                        },
                    );
                    let marks = std::mem::take(&mut self.marks);
                    let holds = s.glue.as_ref().map_or([None; 2], |g| {
                        g.ends.map(|end| match end? {
                            (Hold::Mark(m), side) => {
                                let (id, points) = marks.get(&m)?;
                                Some((id.as_str(), points[side as usize]?))
                            }
                            (Hold::Sibling(n), side) => {
                                Some((ids.get(n)?.as_str(), parts.get(n)?.sites()[side as usize]?))
                            }
                        })
                    });
                    self.shape_body(x, rels, s, at, size, holds);
                    self.marks = marks;
                    x.close("wps:wsp");
                }
                Part::Picture(p) => self.picture_body(
                    x,
                    rels,
                    p,
                    &id,
                    at,
                    p.size(shape::MAX_SIDE, shape::MAX_SIDE),
                ),
                Part::Group(inner) => {
                    // In a canvas a group is one of its own.
                    let name = if canvas.is_some() {
                        "wpg:wgp"
                    } else {
                        "wpg:grpSp"
                    };
                    x.open(name, &[]);
                    let link = self.leads_to(rels, inner.spec.link.as_ref());
                    said(
                        x,
                        "wpg:cNvPr",
                        &Said {
                            id: &id,
                            name: inner.spec.name.as_ref().unwrap_or(&format!("Group {id}")),
                            alt: inner.spec.alt.as_deref().unwrap_or(""),
                            decorative: inner.spec.decorative,
                            link: link.as_deref(),
                        },
                    );
                    x.empty("wpg:cNvGrpSpPr", &[]);
                    let size = (size.0 * scale.0, size.1 * scale.1);
                    self.group_body(x, rels, inner, at, size);
                    x.close(name);
                }
            }
        }
    }
}

/// Turns what is drawn in space, seen without any perspective.
pub(super) fn in_space(x: &mut Xml, t: shape::Tilt) {
    let turn = |v: f64| ((v.rem_euclid(360.0) * 60_000.0).round() as i64 % 21_600_000).to_string();
    x.open("a:scene3d", &[]);
    x.open("a:camera", &[("prst", "orthographicFront")]);
    x.empty(
        "a:rot",
        &[
            ("lat", &turn(t.lat)),
            ("lon", &turn(t.lon)),
            ("rev", &turn(t.rev)),
        ],
    );
    x.close("a:camera");
    x.empty("a:lightRig", &[("rig", "threePt"), ("dir", "t")]);
    x.close("a:scene3d");
}
