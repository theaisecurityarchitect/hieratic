//! A bitmap of an SVG, for programs that cannot show one. Iteru reads and
//! paints it, as it does icons.

use std::sync::Arc;
use std::time::{Duration, Instant};

use iteru::geom;
use iteru::scene::{Geom, Scene, Seg, Shape, Stroke};

use crate::curve::{PathItem, Point, parse_svg_path};

/// How many pixels the longer side of a bitmap has.
const SIDE: f64 = 1600.0;

/// How long all bitmaps of a document may take together.
const ALL: Duration = Duration::from_secs(15);

/// How many dashes the lines of a picture may have together. Each takes its
/// time, and nothing stops the drawing within a line.
const DASHES: f64 = 20_000.0;

/// The bytes of a picture, shared.
type Bytes = Arc<[u8]>;

/// What was drawn so far. A picture used a thousand times is drawn once.
#[derive(Debug, Default)]
pub struct Bitmaps {
    /// By their places in memory: the pictures, kept so that no other gets
    /// the place, each with its bitmap or why there is none.
    drawn: std::collections::BTreeMap<usize, (Bytes, Result<Bytes, String>)>,
    spent: Duration,
}

impl Bitmaps {
    /// The bitmap of an SVG as a PNG, and whether it was asked for the first
    /// time.
    pub(crate) fn of(&mut self, svg: &Bytes) -> (Result<Bytes, String>, bool) {
        let key = Arc::as_ptr(svg).cast::<u8>() as usize;
        if let Some((_, found)) = self.drawn.get(&key) {
            return (found.clone(), false);
        }
        let found = if self.spent >= ALL {
            Err("drawing the pictures before it took too long".to_owned())
        } else {
            let begun = Instant::now();
            let found = draw(svg).map(Arc::from);
            self.spent += begun.elapsed();
            found
        };
        self.drawn.insert(key, (svg.clone(), found.clone()));
        (found, true)
    }
}

/// How long a way is at most.
fn length(way: &[PathItem]) -> f64 {
    let (mut sum, mut start, mut last) = (0.0, Point::ZERO, Point::ZERO);
    let mut to = |from: &mut Point, p: Point| {
        sum += (p.x - from.x).hypot(p.y - from.y);
        *from = p;
    };
    for item in way {
        match *item {
            PathItem::Move(p) => (start, last) = (p, p),
            PathItem::Line(p) => to(&mut last, p),
            PathItem::Cubic(a, b, c) => [a, b, c].into_iter().for_each(|p| to(&mut last, p)),
            PathItem::Close => to(&mut last, start),
        }
    }
    sum
}

/// Draws an SVG.
fn draw(svg: &[u8]) -> Result<Vec<u8>, String> {
    let text = std::str::from_utf8(svg).map_err(|_| "it is not written in UTF-8".to_owned())?;
    let why = |e: iteru::error::Error| {
        let said = e.to_string();
        let said = said
            .split_once("cannot be used: ")
            .map_or(said.as_str(), |(_, why)| why);
        said.lines().next().unwrap_or_default().to_owned()
    };
    let icon = iteru::icons::from_svg("picture", text).map_err(why)?;
    if let Some(painted) = &icon.picture {
        return Ok(painted.data().to_vec());
    }
    let [w, h] = icon.view;
    if !(w > 0.0 && h > 0.0 && w.is_finite() && h.is_finite()) {
        return Err("it has no size".into());
    }
    // Its lines are drawn as they are, at the size of the bitmap.
    let k = SIDE / w.max(h);
    let ink = geom::Color::hex(0);
    let one = iteru::icons::IconShape {
        path: icon.path.clone().unwrap_or_default(),
        fill: icon.fill,
        stroke: icon.stroke.clone(),
        ..Default::default()
    };
    let only = icon.path.is_some().then_some(&one);
    let mut items = Vec::new();
    let mut dashes = 0.0;
    for s in only.into_iter().chain(&icon.shapes) {
        let shows = s.opacity.unwrap_or(1.0).clamp(0.0, 1.0);
        let seen = |c: geom::Color| c.with_alpha(c.alpha() * shows);
        let fill = match (s.fill, &s.stroke) {
            (None, None) => Some(ink),
            (fill, _) => fill,
        };
        let stroke = s.stroke.as_ref().map(|l| Stroke {
            dash: l.dash.iter().flatten().map(|d| d * k).collect(),
            round: s.round.unwrap_or(true),
            ..Stroke::new(seen(l.paint.unwrap_or(ink)), l.thickness.unwrap_or(2.0) * k)
        });
        let at = |p: Point| geom::Point::new(p.x * k, p.y * k);
        let way = parse_svg_path(&s.path)?;
        if let Some(line) = &stroke {
            let pattern = line.pattern().iter().sum::<f64>();
            if pattern > 0.0 {
                dashes += length(&way) * k / pattern;
            }
            if dashes > DASHES {
                return Err("its lines have too many dashes".into());
            }
        }
        let segments = way
            .into_iter()
            .map(|item| match item {
                PathItem::Move(p) => Seg::Move(at(p)),
                PathItem::Line(p) => Seg::Line(at(p)),
                PathItem::Cubic(a, b, c) => Seg::Cubic(at(a), at(b), at(c)),
                PathItem::Close => Seg::Close,
            })
            .collect();
        items.push(iteru::scene::Item::Shape(Shape::new(
            Geom::Path { segments },
            fill.map(seen),
            stroke,
        )));
    }
    let scene = Scene {
        width: (w * k).round().max(1.0),
        height: (h * k).round().max(1.0),
        background: None,
        kind: "picture".into(),
        title: None,
        description: None,
        items,
    };
    let limits = iteru::limits::Limits {
        max_time: Duration::from_secs(5),
        ..Default::default()
    };
    iteru::png::to_png(&scene, 1.0, &limits).map_err(why)
}
