//! What an outline that crosses itself fills. Word leaves out what is
//! enclosed twice; by the usual rule of drawing programs it is filled. Such
//! an outline is brought to the edge of what is filled, so that Word has
//! nothing left to decide.

use std::collections::HashMap;

use crate::curve::{PathItem, Point};

/// The most straight pieces that are looked at.
const MOST: usize = 1200;
/// The most places where they cross.
const CROSSINGS: usize = 4000;
/// Into how many straight pieces a curve is cut.
const PIECES: usize = 24;

type Edge = (Point, Point);
/// A place as whole numbers, to find it again.
type Spot = (i64, i64);

/// The straight pieces of an outline, each part of it closed.
fn pieces(items: &[PathItem]) -> Vec<Edge> {
    let mut out = Vec::new();
    let (mut first, mut last) = (Point::ZERO, Point::ZERO);
    let mut add = |a: Point, b: Point| {
        if a != b {
            out.push((a, b));
        }
    };
    for item in items {
        match *item {
            PathItem::Move(p) => {
                add(last, first);
                (first, last) = (p, p);
            }
            PathItem::Line(p) => {
                add(last, p);
                last = p;
            }
            PathItem::Cubic(a, b, c) => {
                let from = last;
                for i in 1..=PIECES {
                    let t = i as f64 / PIECES as f64;
                    let u = 1.0 - t;
                    let mix = |f: fn(Point) -> f64| {
                        f(from) * u * u * u
                            + f(a) * 3.0 * u * u * t
                            + f(b) * 3.0 * u * t * t
                            + f(c) * t * t * t
                    };
                    let p = Point::new(mix(|p| p.x), mix(|p| p.y));
                    add(last, p);
                    last = p;
                }
            }
            PathItem::Close => {
                add(last, first);
                last = first;
            }
        }
    }
    add(last, first);
    out
}

/// How many pieces the outline has, for what looking at it costs.
pub(crate) fn count(items: &[PathItem]) -> usize {
    let of = |i: &PathItem| match i {
        PathItem::Cubic(..) => PIECES,
        _ => 1,
    };
    items.iter().map(of).sum()
}

/// Whether an outline with so many pieces can be looked at.
pub(crate) fn can(count: usize) -> bool {
    count <= MOST
}

/// How often the outline goes around a point.
fn turns(edges: &[Edge], p: Point) -> i32 {
    let mut n = 0;
    for (a, b) in edges {
        let side = (b.x - a.x) * (p.y - a.y) - (b.y - a.y) * (p.x - a.x);
        if a.y <= p.y && b.y > p.y && side > 0.0 {
            n += 1;
        } else if a.y > p.y && b.y <= p.y && side < 0.0 {
            n -= 1;
        }
    }
    n
}

/// The edge of what is filled where also that counts which is enclosed more
/// than once. `None` if Word fills the same, or if there is too much to look
/// at.
pub(crate) fn solid(items: &[PathItem]) -> Option<Vec<PathItem>> {
    if !can(count(items)) {
        return None;
    }
    let edges = pieces(items);
    let (low, high) = crate::curve::bounds(items)?;
    let reach = (high.x - low.x).max(high.y - low.y);
    if reach <= 0.0 || !reach.is_finite() {
        return None;
    }
    let near = reach * 1e-9;
    // Where each piece is crossed, as a share of its way.
    let mut cuts: Vec<Vec<f64>> = vec![vec![0.0, 1.0]; edges.len()];
    let mut crossings = 0;
    for (i, (a, b)) in edges.iter().enumerate() {
        for (j, (c, d)) in edges.iter().enumerate().skip(i + 1) {
            if a.x.max(b.x) < c.x.min(d.x) - near
                || c.x.max(d.x) < a.x.min(b.x) - near
                || a.y.max(b.y) < c.y.min(d.y) - near
                || c.y.max(d.y) < a.y.min(b.y) - near
            {
                continue;
            }
            let (r, s) = (*b - *a, *d - *c);
            let cross = r.x * s.y - r.y * s.x;
            let q = *c - *a;
            let mut found = Vec::new();
            if cross.abs() > 1e-12 * reach * reach {
                let t = (q.x * s.y - q.y * s.x) / cross;
                let u = (q.x * r.y - q.y * r.x) / cross;
                found.push((t, u));
            } else if (q.x * r.y - q.y * r.x).abs() <= near * reach {
                // They lie on one line: the ends of each cut the other.
                let on = |p: Point, (from, way): (Point, Point)| {
                    let v = p - from;
                    (v.x * way.x + v.y * way.y) / (way.x * way.x + way.y * way.y)
                };
                found.push((on(*c, (*a, r)), 0.0));
                found.push((on(*d, (*a, r)), 1.0));
                found.push((0.0, on(*a, (*c, s))));
                found.push((1.0, on(*b, (*c, s))));
            }
            for (t, u) in found {
                let inside = |v: f64| (-1e-9..=1.0 + 1e-9).contains(&v);
                if inside(t) && inside(u) {
                    cuts[i].push(t.clamp(0.0, 1.0));
                    cuts[j].push(u.clamp(0.0, 1.0));
                    crossings += usize::from(t > 1e-9 && t < 1.0 - 1e-9);
                }
            }
            if crossings > CROSSINGS {
                return None;
            }
        }
    }
    // Points that are the same but for a rounding get one name.
    let grid = reach * 1e-7;
    let name = |p: Point| ((p.x / grid).round() as i64, (p.y / grid).round() as i64);
    let mut kept: HashMap<[(i64, i64); 2], (Edge, bool)> = HashMap::new();
    let mut differs = false;
    for ((a, b), cuts) in edges.iter().zip(&mut cuts) {
        cuts.sort_by(f64::total_cmp);
        let at = |t: f64| Point::new(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t);
        for pair in cuts.windows(2) {
            let (from, to) = (at(pair[0]), at(pair[1]));
            let (n, m) = (name(from), name(to));
            if n == m {
                continue;
            }
            let way = to - from;
            let long = way.x.hypot(way.y);
            let off = (long * 0.01).min(reach * 1e-5);
            let mid = Point::new((from.x + to.x) / 2.0, (from.y + to.y) / 2.0);
            let beside = |s: f64| Point::new(mid.x - way.y / long * s, mid.y + way.x / long * s);
            let (left, right) = (turns(&edges, beside(off)), turns(&edges, beside(-off)));
            differs |= [left, right].iter().any(|n| (*n != 0) != (n % 2 != 0));
            if (left != 0) != (right != 0) {
                let (key, edge) = if left != 0 {
                    ([n, m], (from, to))
                } else {
                    ([m, n], (to, from))
                };
                kept.insert(key, (edge, false));
            }
        }
    }
    if !differs {
        return None;
    }
    let mut from: HashMap<Spot, Vec<[Spot; 2]>> = HashMap::new();
    let mut order: Vec<[Spot; 2]> = kept.keys().copied().collect();
    order.sort_unstable();
    for key in &order {
        from.entry(key[0]).or_default().push(*key);
    }
    let mut out = Vec::new();
    for first in &order {
        let mut next = Some(*first);
        let mut begun = false;
        while let Some(key) = next {
            let Some((edge, used)) = kept.get_mut(&key) else {
                break;
            };
            if std::mem::replace(used, true) {
                break;
            }
            let (a, b) = *edge;
            if !begun {
                out.push(PathItem::Move(a));
                begun = true;
            }
            out.push(PathItem::Line(b));
            let free = from.get(&key[1]).into_iter().flatten();
            next = free
                .copied()
                .find(|k| kept.get(k).is_some_and(|(_, used)| !used));
        }
        if begun {
            out.push(PathItem::Close);
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn closed(points: &[(f64, f64)]) -> Vec<PathItem> {
        crate::curve::closed(points.iter().map(|p| Point::new(p.0, p.1)))
    }

    fn filled(items: &[PathItem], x: f64, y: f64) -> bool {
        turns(&pieces(items), Point::new(x, y)) % 2 != 0
    }

    #[test]
    fn a_star_in_one_line_is_filled_in_the_middle() {
        let star = closed(&[
            (50.0, 0.0),
            (79.0, 90.0),
            (2.0, 35.0),
            (98.0, 35.0),
            (21.0, 90.0),
        ]);
        assert!(!filled(&star, 50.0, 50.0));
        let whole = solid(&star).expect("it crosses itself");
        assert!(filled(&whole, 50.0, 50.0));
        assert!(filled(&whole, 50.0, 10.0));
        assert!(!filled(&whole, 10.0, 10.0));
        // Ten corners, and nothing in the middle.
        let lines = whole.iter().filter(|i| matches!(i, PathItem::Line(_)));
        assert_eq!(lines.count(), 10);
    }

    #[test]
    fn a_hole_stays_a_hole_and_a_lid_closes() {
        let frame = |inner: &[(f64, f64)]| {
            let mut all = closed(&[(0.0, 0.0), (30.0, 0.0), (30.0, 30.0), (0.0, 30.0)]);
            all.extend(closed(inner));
            all
        };
        let other_way = [(10.0, 10.0), (10.0, 20.0), (20.0, 20.0), (20.0, 10.0)];
        assert!(solid(&frame(&other_way)).is_none());
        let same_way = [(10.0, 10.0), (20.0, 10.0), (20.0, 20.0), (10.0, 20.0)];
        let whole = solid(&frame(&same_way)).expect("the inner one is filled as well");
        assert!(filled(&whole, 15.0, 15.0) && filled(&whole, 5.0, 5.0));
    }

    #[test]
    fn plain_and_vast_outlines_stay() {
        assert!(solid(&closed(&[(0.0, 0.0), (9.0, 0.0), (9.0, 9.0)])).is_none());
        assert!(solid(&[]).is_none());
        assert!(solid(&closed(&[(1.0, 1.0); 5])).is_none());
        let many: Vec<(f64, f64)> = (0..3000)
            .map(|i| (f64::from(i * 7919 % 997), f64::from(i * 104_729 % 991)))
            .collect();
        assert!(solid(&closed(&many)).is_none());
        // Too many crossings, although the pieces are few enough.
        assert!(solid(&closed(&many[..1000])).is_none());
    }
}
