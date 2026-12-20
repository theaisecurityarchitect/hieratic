//! Lines that hold on to what they join: the connectors of Word.
//!
//! In a drawing canvas Word leads such a line anew as soon as one of the
//! elements it joins is moved. How it runs is told by the name of a shape,
//! its box, a quarter turn and by what is mirrored.

use crate::curve::{PathItem, Point};
use crate::shape::{Route, Side};

/// What an end of a line holds on to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hold {
    /// The shape with this mark, wherever it lies in the drawing.
    Mark(u32),
    /// The element with this number in the same group.
    Sibling(usize),
}

/// A line as a connector.
#[derive(Debug, Clone, PartialEq)]
pub struct Glue {
    /// The name of the shape of the connector.
    pub preset: &'static str,
    /// The corner and the size of its box, before the turn.
    pub frame: (Point, (f64, f64)),
    /// Whether it is turned by a quarter, clockwise.
    pub turned: bool,
    /// Whether left and right, and top and bottom, change places.
    pub flip: (bool, bool),
    /// Where the way turns, in hundred-thousandths of the box, if not in
    /// its middle.
    pub bend: Option<i64>,
    /// What its ends hold on to, and at which side.
    pub ends: [Option<(Hold, Side)>; 2],
}

/// An end of a line to be led.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Anchor {
    pub at: Point,
    /// The side the line leaves from, as it looks on the page.
    pub side: Option<Side>,
}

/// How far a line goes out before it turns back.
pub(crate) const OUT: f64 = 14.0;

/// The way a side looks.
fn outward(side: Side) -> (f64, f64) {
    match side {
        Side::Top => (0.0, -1.0),
        Side::Bottom => (0.0, 1.0),
        Side::Left => (-1.0, 0.0),
        Side::Right => (1.0, 0.0),
    }
}

/// Whether a line leaves level from an end.
pub(crate) fn level(side: Option<Side>, a: Point, b: Point) -> bool {
    match side {
        Some(Side::Left | Side::Right) => true,
        Some(Side::Top | Side::Bottom) => false,
        None => (b.x - a.x).abs() >= (b.y - a.y).abs(),
    }
}

/// The side of the page a side looks to once the element is turned.
pub(crate) fn turned(side: Side, degrees: f64) -> Side {
    const ROUND: [Side; 4] = [Side::Top, Side::Right, Side::Bottom, Side::Left];
    let quarters = (degrees / 90.0).round().rem_euclid(4.0) as usize;
    ROUND[(side as usize + quarters) % 4]
}

/// The connector that runs from `a` to `b`. `share` is where the way turns
/// if not in the middle.
pub(crate) fn lead(a: Anchor, b: Anchor, route: Route, share: Option<f64>) -> Glue {
    let (dx, dy) = (b.at.x - a.at.x, b.at.y - a.at.y);
    let corner = Point::new(a.at.x.min(b.at.x), a.at.y.min(b.at.y));
    if route == Route::Straight {
        return Glue {
            preset: "straightConnector1",
            frame: (corner, (dx.abs(), dy.abs())),
            turned: false,
            flip: (dx < 0.0, dy < 0.0),
            bend: None,
            ends: [None; 2],
        };
    }
    let start = level(a.side, a.at, b.at);
    let end = level(b.side, a.at, b.at);
    let preset = match (route, start == end) {
        (Route::Curved, true) => "curvedConnector3",
        (Route::Curved, false) => "curvedConnector2",
        (_, true) => "bentConnector3",
        (_, false) => "bentConnector2",
    };
    // The way along the direction the line leaves in.
    let along = if start { dx } else { dy };
    // Two sides that look the same way: the line goes out beyond both of
    // them and comes back.
    let back = match (a.side, b.side) {
        (Some(s), Some(e)) if s == e => {
            let (x, y) = outward(s);
            Some(x + y)
        }
        _ => None,
    };
    // The turn is a share of the box, which must not be empty then.
    let length = if back.is_some() {
        along.abs().max(0.5)
    } else {
        along.abs()
    };
    let bend = match (back, share) {
        (Some(way), _) => {
            let sign = if along < 0.0 { -1.0 } else { 1.0 };
            let turn = if way > 0.0 {
                along.max(0.0) + OUT
            } else {
                along.min(0.0) - OUT
            };
            Some((turn * sign / length * 100_000.0).round() as i64)
        }
        (None, Some(share)) if start == end => Some((share * 100_000.0).round() as i64),
        _ => None,
    };
    if start {
        Glue {
            preset,
            frame: (corner, (length, dy.abs())),
            turned: false,
            flip: (dx < 0.0, dy < 0.0),
            bend,
            ends: [None; 2],
        }
    } else {
        // A connector leaves to the right; turned by a quarter it leaves
        // downwards. Its box is then as wide as the way is high.
        let middle = Point::new(corner.x + dx.abs() / 2.0, corner.y + length / 2.0);
        Glue {
            preset,
            frame: (
                Point::new(middle.x - length / 2.0, middle.y - dx.abs() / 2.0),
                (length, dx.abs()),
            ),
            turned: true,
            flip: (dy < 0.0, dx > 0.0),
            bend,
            ends: [None; 2],
        }
    }
}

impl Glue {
    /// The way the connector takes.
    pub(crate) fn way(&self) -> Vec<PathItem> {
        let (corner, (w, h)) = self.frame;
        let middle = Point::new(corner.x + w / 2.0, corner.y + h / 2.0);
        let at = |x: f64, y: f64| {
            let x = if self.flip.0 { 1.0 - x } else { x };
            let y = if self.flip.1 { 1.0 - y } else { y };
            let (x, y) = ((x - 0.5) * w, (y - 0.5) * h);
            let (x, y) = if self.turned { (-y, x) } else { (x, y) };
            Point::new(middle.x + x, middle.y + y)
        };
        let bend = self.bend.map_or(0.5, |b| b as f64 / 100_000.0);
        let mut items = vec![PathItem::Move(at(0.0, 0.0))];
        match self.preset {
            "bentConnector2" => items.push(PathItem::Line(at(1.0, 0.0))),
            "bentConnector3" => {
                items.push(PathItem::Line(at(bend, 0.0)));
                items.push(PathItem::Line(at(bend, 1.0)));
            }
            "curvedConnector2" => {
                items.push(PathItem::Cubic(at(0.5, 0.0), at(1.0, 0.5), at(1.0, 1.0)));
                return items;
            }
            "curvedConnector3" => {
                items.push(PathItem::Cubic(
                    at(bend / 2.0, 0.0),
                    at(bend, 0.25),
                    at(bend, 0.5),
                ));
                items.push(PathItem::Cubic(
                    at(bend, 0.75),
                    at(f64::midpoint(1.0, bend), 1.0),
                    at(1.0, 1.0),
                ));
                return items;
            }
            _ => {}
        }
        items.push(PathItem::Line(at(1.0, 1.0)));
        items
    }

    /// Whether the line keeps clear of what it joins: it leaves and arrives
    /// from outside.
    pub(crate) fn clear(&self, a: Anchor, b: Anchor) -> bool {
        let way = dense(&self.way());
        let (Some(first), Some(last)) = (
            way.iter().find(|p| far(**p, a.at) > 1.0),
            way.iter().rev().find(|p| far(**p, b.at) > 1.0),
        ) else {
            return false;
        };
        let looks = |from: Anchor, p: Point| {
            from.side.is_none_or(|s| {
                let (x, y) = outward(s);
                let (dx, dy) = (p.x - from.at.x, p.y - from.at.y);
                // A straight line may come in at a slant.
                x * dx + y * dy >= -0.01 - 0.5 * dx.hypot(dy)
            })
        };
        looks(a, *first) && looks(b, *last)
    }
}

pub(crate) fn far(a: Point, b: Point) -> f64 {
    (a.x - b.x).hypot(a.y - b.y)
}

fn between(a: Point, b: Point, t: f64) -> Point {
    Point::new(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t)
}

/// Points along a way, close enough to tell how it runs.
pub(crate) fn dense(items: &[PathItem]) -> Vec<Point> {
    let mut out: Vec<Point> = Vec::new();
    for item in items {
        match *item {
            PathItem::Move(p) => out.push(p),
            PathItem::Line(p) => {
                let from = out.last().copied().unwrap_or(p);
                out.extend((1..=8).map(|i| between(from, p, f64::from(i) / 8.0)));
            }
            PathItem::Cubic(a, b, c) => {
                let from = out.last().copied().unwrap_or(a);
                for i in 1..=8 {
                    let t = f64::from(i) / 8.0;
                    let (p, q, r) = (between(from, a, t), between(a, b, t), between(b, c, t));
                    out.push(between(between(p, q, t), between(q, r, t), t));
                }
            }
            PathItem::Close => {}
        }
    }
    out
}

/// How far a point lies from a line through points.
fn distance(p: Point, way: &[Point]) -> f64 {
    way.windows(2)
        .map(|w| {
            let (dx, dy) = (w[1].x - w[0].x, w[1].y - w[0].y);
            let long = dx * dx + dy * dy;
            let t = if long > 0.0 {
                (((p.x - w[0].x) * dx + (p.y - w[0].y) * dy) / long).clamp(0.0, 1.0)
            } else {
                0.0
            };
            far(p, between(w[0], w[1], t))
        })
        .fold(f64::INFINITY, f64::min)
}

/// How far two ways lie from each other at most.
pub(crate) fn apart(a: &[Point], b: &[Point]) -> f64 {
    let most = |from: &[Point], to: &[Point]| {
        from.iter()
            .map(|p| distance(*p, to))
            .fold(0.0_f64, f64::max)
    };
    most(a, b).max(most(b, a))
}

/// The connector that runs nearly as a way that was drawn, if one lies no
/// further from it than `stray`.
pub(crate) fn alike(a: Anchor, b: Anchor, drawn: &[PathItem], stray: f64) -> Option<Glue> {
    // Ways of thousands of corners are no connectors.
    if drawn.len() > 400 {
        return None;
    }
    let way = dense(drawn);
    let (first, last) = (*way.first()?, *way.last()?);
    let (mut square, mut whole) = (0.0, 0.0);
    for w in way.windows(2) {
        let step = far(w[0], w[1]);
        whole += step;
        let (dx, dy) = ((w[0].x - w[1].x).abs(), (w[0].y - w[1].y).abs());
        if dx.min(dy) <= 0.02 * step {
            square += step;
        }
    }
    if whole <= 0.0 {
        return None;
    }
    let kinds: &[Route] = if apart(&way, &[first, last]) < stray * 0.14 {
        &[Route::Straight]
    } else if square > 0.75 * whole {
        &[Route::Elbow]
    } else {
        &[Route::Curved, Route::Straight]
    };
    // Where the way is half across.
    let share = {
        let along = level(a.side, a.at, b.at);
        let split = |p: Point| if along { (p.x, p.y) } else { (p.y, p.x) };
        let ((a1, a2), (b1, b2)) = (split(a.at), split(b.at));
        let half = f64::midpoint(a2, b2);
        way.iter()
            .map(|p| split(*p))
            .min_by(|p, q| (p.1 - half).abs().total_cmp(&(q.1 - half).abs()))
            .map(|p| (p.0 - a1) / (b1 - a1))
            .filter(|s| (0.05..=0.95).contains(s) && (s - 0.5).abs() > 0.02)
    };
    kinds
        .iter()
        .flat_map(|kind| {
            let tries: &[Option<f64>] = if *kind == Route::Straight || share.is_none() {
                &[None]
            } else {
                &[None, share]
            };
            tries
                .iter()
                .map(|s| lead(a, b, *kind, *s))
                .collect::<Vec<_>>()
        })
        .filter(|g| g.clear(a, b))
        .map(|g| (apart(&way, &dense(&g.way())), g))
        .filter(|(far, _)| *far < stray)
        .min_by(|p, q| p.0.total_cmp(&q.0))
        .map(|(_, g)| g)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIDES: [Side; 4] = [Side::Top, Side::Right, Side::Bottom, Side::Left];

    #[test]
    fn a_connector_runs_from_one_end_to_the_other() {
        let points = [
            (10.0, 20.0),
            (90.0, 45.0),
            (-30.0, 80.0),
            (10.0, -40.0),
            (70.0, 20.0),
        ];
        for route in [Route::Straight, Route::Elbow, Route::Curved] {
            for (x, y) in points {
                for (s, e) in SIDES.iter().flat_map(|s| SIDES.map(|e| (*s, e))) {
                    let a = Anchor {
                        at: Point::new(10.0, 20.0),
                        side: Some(s),
                    };
                    let b = Anchor {
                        at: Point::new(x, y),
                        side: Some(e),
                    };
                    let way = dense(&lead(a, b, route, None).way());
                    let ends = (way[0], way[way.len() - 1]);
                    // A box that must not be empty moves an end by a little.
                    assert!(far(ends.0, a.at) < 0.6, "{route:?} {s:?} {e:?} {ends:?}");
                    assert!(far(ends.1, b.at) < 0.6, "{route:?} {s:?} {e:?} {ends:?}");
                }
            }
        }
    }

    #[test]
    fn a_way_with_corners_becomes_a_connector_with_corners() {
        let p = Point::new;
        let a = Anchor {
            at: p(0.0, 0.0),
            side: Some(Side::Bottom),
        };
        let b = Anchor {
            at: p(80.0, 100.0),
            side: Some(Side::Top),
        };
        let way = [
            PathItem::Move(p(0.0, 0.0)),
            PathItem::Line(p(0.0, 30.0)),
            PathItem::Line(p(80.0, 30.0)),
            PathItem::Line(p(80.0, 100.0)),
        ];
        let found = alike(a, b, &way, 10.0).expect("a connector");
        assert_eq!(found.preset, "bentConnector3");
        assert_eq!(found.bend, Some(30_000));
        assert!(found.turned);
        // One that goes far around has none.
        let way = [
            PathItem::Move(p(0.0, 0.0)),
            PathItem::Line(p(-200.0, 0.0)),
            PathItem::Line(p(-200.0, 100.0)),
            PathItem::Line(p(80.0, 100.0)),
        ];
        assert!(alike(a, b, &way, 10.0).is_none());
    }
}
