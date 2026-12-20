//! Sunbursts and treemaps: parts that are made of parts.
//!
//! Word has had these charts since 2016, in a part of another form than the
//! older ones. A program that does not know them shows the same picture,
//! drawn with shapes, which stands beside the chart in the file.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::f64::consts::PI;

use iteru::geom::{Color as Dot, Point as Spot};
use iteru::scene::{Anchor, Geom, Item, Scene, Seg, Shape, Stroke, TextLine, TextRun};
use kheru_ooxml::chartex::{Node, TreeChart, TreeKind};
use kheru_ooxml::color as ink;
use kheru_ooxml::drawing::{Fill, Line};
use kheru_ooxml::text::RunProps;
use kheru_ooxml::units::Emu;

use crate::chart::{Chart, ChartKind, LabelPlace, Labels, LegendPlace, ValueFormat, rgb, wrong};
use crate::decode::{Cx, shorten};
use crate::format::Locale;
use crate::model::Theme;
use crate::object;
use crate::values::{Color, Width};

pub(crate) use kheru_ooxml::chartex::MAX_LEVELS;
/// The most parts of one chart: more than that nobody can tell apart.
const MAX_PARTS: usize = 500;
/// How many parts are named in one message.
const TOLD: usize = 5;
/// The contrast labels have at least.
const READS: f64 = 4.5;
const LIGHT: [u8; 3] = [255, 255, 255];
const DARK: [u8; 3] = [17, 24, 39];
/// The room between a label and the edge of its part, in points.
const EDGE: f64 = 4.0;
/// The smallest labels, in points.
const LEAST: f64 = 6.0;

object! {
    /// A part of a sunburst or a treemap.
    pub struct TreeNode {
        /// The name.
        pub name: String,
        /// How large it is, above zero. Left out where there are `children`: it is their sum.
        pub value: Option<f64>,
        /// The parts it is made of.
        pub children: Vec<TreeNode>,
        /// The colour, also of the parts below it, which are lighter.
        pub color: Option<Color>,
    }
    required(name)
}

/// The colours parts of a chart have already, by the names that lead to them.
pub(crate) type Kept = BTreeMap<Vec<String>, ink::Color>;

/// How many parts there are below some, themselves with them.
pub(crate) fn count(nodes: &[TreeNode]) -> usize {
    nodes.iter().map(|n| 1 + count(&n.children)).sum()
}

#[derive(Debug, Clone, Copy, Default)]
struct Room {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
}

/// A part, with what was worked out for it.
struct Part {
    level: usize,
    name: String,
    /// What the author gave a part that is not made of others.
    value: Option<f64>,
    /// Its size, also if it is made of others.
    sum: f64,
    /// The colour the author gave it or a part above it, and on which level.
    own: Option<(ink::Color, usize)>,
    /// Whether that is the colour it had before, which stays.
    exact: bool,
    /// Which of the first level it belongs to.
    branch: usize,
    parent: Option<usize>,
    color: ink::Color,
    /// Its colour and that of its label on paper.
    shown: [u8; 3],
    letters: [u8; 3],
    /// Where a treemap draws it, and where a sunburst does.
    place: Room,
    angles: (f64, f64),
    /// Whether its label is shown.
    labelled: bool,
}

/// A colour between one of the palette and white.
fn paler(c: ink::Color, by: f64) -> ink::Color {
    let full = 100_000.0;
    let keep = f64::from(c.lum_mod.unwrap_or(100_000)) / full;
    let add = f64::from(c.lum_off.unwrap_or(0)) / full;
    let share = |v: f64| (v.clamp(0.0, 1.0) * full).round() as u32;
    ink::Color {
        lum_mod: Some(share(keep * (1.0 - by))),
        lum_off: Some(share(add * (1.0 - by) + by)),
        ..c
    }
}

/// What a colour of a chart looks like with the colours of a theme.
pub(crate) fn on_paper(c: &ink::Color, theme: &Theme) -> [u8; 3] {
    c.resolve(|slot| {
        use ink::SchemeColor as S;
        let place = match slot {
            S::Accent(n) => 3 + n.clamp(1, 6),
            S::Lt1 | S::Bg1 => 1,
            S::Dk2 | S::Tx2 => 2,
            S::Lt2 | S::Bg2 => 3,
            S::Hlink => 10,
            S::FolHlink => 11,
            _ => 0,
        };
        rgb(Color::Theme(place), theme)
    })
}

/// Puts rectangles of the given sizes into a room, as close to squares as
/// they can be. The sizes fall from the first to the last.
fn squares(sizes: &[f64], room: Room) -> Vec<Room> {
    let total: f64 = sizes.iter().sum();
    let mut out = Vec::with_capacity(sizes.len());
    if total <= 0.0 || room.w <= 0.0 || room.h <= 0.0 {
        return vec![
            Room {
                w: 0.0,
                h: 0.0,
                ..room
            };
            sizes.len()
        ];
    }
    let scale = room.w * room.h / total;
    let mut left = room;
    let mut at = 0;
    while at < sizes.len() {
        let short = left.w.min(left.h).max(1e-9);
        // A row grows as long as its worst part becomes better.
        let worst = |sum: f64, most: f64, least: f64| {
            let deep = sum / short;
            let (long, thin) = (most / deep, (least / deep).max(1e-9));
            (long / deep)
                .max(deep / long)
                .max(thin / deep)
                .max(deep / thin)
        };
        let first = sizes[at] * scale;
        let (mut sum, mut end) = (first, at + 1);
        while end < sizes.len() {
            let next = sizes[end] * scale;
            if worst(sum + next, first, next) > worst(sum, first, sizes[end - 1] * scale) {
                break;
            }
            sum += next;
            end += 1;
        }
        let deep = sum / short;
        let upright = left.w >= left.h;
        let mut along = 0.0;
        for size in &sizes[at..end] {
            let long = size * scale / deep.max(1e-9);
            let (x, y) = (left.x, left.y);
            out.push(if upright {
                Room {
                    x,
                    y: y + along,
                    w: deep,
                    h: long,
                }
            } else {
                Room {
                    x: x + along,
                    y,
                    w: long,
                    h: deep,
                }
            });
            along += long;
        }
        if upright {
            left.x += deep;
            left.w = (left.w - deep).max(0.0);
        } else {
            left.y += deep;
            left.h = (left.h - deep).max(0.0);
        }
        at = end;
    }
    out
}

/// A piece of a ring around `middle`, from one angle to another, clockwise
/// from the top.
fn wedge(middle: (f64, f64), (inner, outer): (f64, f64), (from, to): (f64, f64)) -> Geom {
    let at = |r: f64, a: f64| Spot::new(middle.0 + r * a.sin(), middle.1 - r * a.cos());
    // Curves of up to an eighth of the circle follow it closely.
    let steps = ((to - from) / (PI / 4.0)).ceil().max(1.0) as usize;
    let arc = |r: f64, a: f64, b: f64| -> Vec<Seg> {
        let swing = (b - a) / steps as f64;
        let pull = 4.0 / 3.0 * (swing / 4.0).tan() * r;
        (0..steps)
            .map(|i| {
                let (s, e) = (a + swing * i as f64, a + swing * (i + 1) as f64);
                let (p, q) = (at(r, s), at(r, e));
                let c = Spot::new(p.x + pull * s.cos(), p.y + pull * s.sin());
                let d = Spot::new(q.x - pull * e.cos(), q.y - pull * e.sin());
                Seg::Cubic(c, d, q)
            })
            .collect()
    };
    let mut segments = vec![Seg::Move(at(outer, from))];
    segments.extend(arc(outer, from, to));
    segments.push(Seg::Line(at(inner, to)));
    segments.extend(arc(inner, to, from));
    segments.push(Seg::Close);
    Geom::Path { segments }
}

/// Breaks a text into lines of a width, or gives nothing if a word is wider.
fn lines(text: &str, width: f64, measure: &dyn Fn(&str) -> f64) -> Option<Vec<String>> {
    let mut out: Vec<String> = Vec::new();
    for word in text.split_whitespace() {
        if measure(word) > width {
            return None;
        }
        match out.last_mut() {
            Some(line) if measure(line) + measure(" ") + measure(word) <= width => {
                line.push(' ');
                line.push_str(word);
            }
            _ => out.push(word.to_owned()),
        }
    }
    Some(out)
}

/// What a chart becomes: one of Word, and the same picture.
pub(crate) struct Drawn {
    pub chart: TreeChart,
    pub scene: Scene,
    /// The colours of its letters, which stay as they are.
    pub letters: BTreeSet<[u8; 3]>,
    /// The parts whose names found no room.
    pub silent: Vec<String>,
}

impl Chart {
    /// Checks a sunburst or a treemap.
    pub(crate) fn check_tree(&self, cx: &mut Cx) {
        let word = if self.kind == ChartKind::Sunburst {
            "a sunburst"
        } else {
            "a treemap"
        };
        let marks = match &self.labels {
            Labels::Marks(m) => Some(m),
            _ => None,
        };
        for (key, given) in [
            ("series", !self.series.is_empty()),
            ("categories", self.categories.is_some()),
            ("labels", matches!(self.labels, Labels::Names(_))),
            ("totals", !self.totals.is_empty()),
            ("bins", self.bins.is_some()),
            ("bin_width", self.bin_width.is_some()),
            ("stacked", self.stacked),
            ("stacking", self.stacking.is_some()),
            (
                "legend",
                !matches!(self.legend, LegendPlace::Auto | LegendPlace::None),
            ),
            ("value_axis", self.value_axis.is_some()),
            ("label_axis", self.label_axis.is_some()),
            ("x_axis", self.x_axis.is_some()),
            ("y_axis", self.y_axis.is_some()),
            ("y2_axis", self.y2_axis.is_some()),
            ("smooth", self.smooth),
            ("markers", self.markers.is_some()),
            ("lines", self.lines),
            ("gap", self.gap.is_some()),
            ("hole", self.hole.is_some()),
            ("filled", self.filled),
        ] {
            if given {
                let hint = if matches!(key, "series" | "categories" | "labels") {
                    "its parts stand in \"tree\""
                } else {
                    "remove it"
                };
                wrong(cx, key, format!("{word} does not use this"), Some(hint));
            }
        }
        if let Some(m) = marks {
            for (key, given) in [
                ("percent", m.percent),
                ("position", m.position != LabelPlace::Auto),
            ] {
                if given {
                    cx.key("labels", |cx| {
                        wrong(
                            cx,
                            key,
                            format!("{word} does not use this"),
                            Some("remove it"),
                        );
                    });
                }
            }
        }
        if self.tree.is_empty() {
            cx.error_hint(
                format!("{word} needs its parts in \"tree\""),
                "for example \"tree\": [{\"name\": \"Europe\", \"children\": [{\"name\": \"Spain\", \"value\": 6}]}]",
            );
            return;
        }
        let before = cx.problem_count();
        cx.key("tree", |cx| check_parts(&self.tree, cx));
        if cx.problem_count() > before {
            return;
        }
        let format = marks
            .and_then(|m| m.format.as_ref())
            .or(self.format.as_ref());
        let code = format.map(|f| f.code(&crate::data::locale_of_lang("en"), None));
        if self.tree_values() && code.is_some_and(|c| c.contains('.')) {
            cx.key("format", |cx| {
                cx.warn(
                    format!("Word shows the numbers of {word} as they are: it reads the point of a format differently on every computer"),
                    Some("give values that are rounded, and leave the places out of the format".into()),
                );
            });
        }
        // How wide it is in the end is known when the document is written.
        let wide = match self.width {
            Some(Width::Ratio(r)) => 450.0 * r,
            _ => 450.0,
        };
        let drawn = self.draw_tree(
            &Theme::default(),
            None,
            self.extent(wide, 700.0),
            "Calibri",
            &Kept::new(),
        );
        if !drawn.silent.is_empty() {
            let named: Vec<String> = drawn
                .silent
                .iter()
                .take(TOLD)
                .map(|n| format!("\"{}\"", shorten(n)))
                .collect();
            let more = match drawn.silent.len() - named.len() {
                0 => String::new(),
                n => format!(" and {n} more"),
            };
            cx.warn(
                format!("there is no room for the names of {}{more}", named.join(", ")),
                Some("shorten the names, make the chart larger, put small parts together, or show fewer levels".into()),
            );
        }
    }

    /// Whether the labels hold the values.
    fn tree_values(&self) -> bool {
        self.show_values || matches!(&self.labels, Labels::Marks(m) if m.value != Some(false))
    }

    /// Lists the parts, each before those it is made of, the largest first,
    /// as Word sorts them as well.
    ///
    /// `way` leads to the part they are in, and `kept` are the colours some
    /// had before.
    fn gather(
        nodes: &[TreeNode],
        above: Option<&Part>,
        way: &mut Vec<String>,
        kept: &Kept,
    ) -> Vec<Part> {
        let level = above.map_or(0, |a| a.level + 1);
        // A new part looks like those that were beside it.
        let beside = (level > 0 && !kept.is_empty())
            .then(|| {
                let all = kept.range(way.clone()..);
                let inside = all.take_while(|(w, _)| w.starts_with(way));
                inside
                    .filter(|(w, _)| w.len() == level + 1)
                    .map(|k| *k.1)
                    .next()
            })
            .flatten();
        let mut made: Vec<Vec<Part>> = nodes
            .iter()
            .map(|node| {
                let own = node.color.and_then(crate::chart::paint).map(|c| (c, level));
                way.push(node.name.trim().to_owned());
                let before = kept.get(way.as_slice()).filter(|_| own.is_none());
                let own = own
                    .or(before.or(beside.as_ref()).map(|c| (*c, level)))
                    .or_else(|| above.and_then(|a| a.own));
                let mut part = Part {
                    level,
                    name: node.name.trim().to_owned(),
                    value: None,
                    sum: 0.0,
                    own,
                    exact: before.is_some(),
                    branch: 0,
                    parent: None,
                    color: ink::Color::rgb(0, 0, 0),
                    shown: [0; 3],
                    letters: LIGHT,
                    place: Room::default(),
                    angles: (0.0, 0.0),
                    labelled: false,
                };
                let inner = if node.children.is_empty() || level + 1 >= MAX_LEVELS {
                    part.value = Some(node.value.unwrap_or(0.0));
                    part.sum = node.value.unwrap_or(0.0);
                    Vec::new()
                } else {
                    Self::gather(&node.children, Some(&part), way, kept)
                };
                part.sum += inner
                    .iter()
                    .filter(|p| p.level == level + 1)
                    .map(|p| p.sum)
                    .sum::<f64>();
                way.pop();
                let mut all = vec![part];
                for mut p in inner {
                    p.parent = Some(p.parent.map_or(0, |i| i + 1));
                    all.push(p);
                }
                all
            })
            .collect();
        made.sort_by(|a, b| b[0].sum.total_cmp(&a[0].sum));
        let mut out: Vec<Part> = Vec::new();
        for sub in made {
            let shift = out.len();
            out.extend(sub.into_iter().map(|mut p| {
                p.parent = p.parent.map(|i| i + shift);
                p
            }));
        }
        out
    }

    /// Gives the parts their colours and those of their labels; returns that
    /// of most labels.
    fn color_parts(&self, parts: &mut [Part], palette: &[ink::Color], theme: &Theme) -> [u8; 3] {
        // New branches take what those that stay left over.
        let taken: Vec<ink::Color> = parts
            .iter()
            .filter(|p| p.level == 0 && p.exact)
            .filter_map(|p| Some(p.own?.0))
            .collect();
        let free = |c: &ink::Color| !taken.iter().any(|t| t.base == c.base);
        let left: Vec<ink::Color> = palette.iter().copied().filter(free).collect();
        let palette = if left.is_empty() { palette } else { &left[..] };
        let mut branch = 0;
        for i in 0..parts.len() {
            if parts[i].level == 0 {
                parts[i].branch = branch;
                branch += usize::from(!parts[i].exact);
            } else if let Some(p) = parts[i].parent {
                parts[i].branch = parts[p].branch;
            }
        }
        let sunburst = self.kind == ChartKind::Sunburst;
        // Further out a ring is paler; rectangles keep the colour of their
        // branch.
        let pale = |depth: usize| match sunburst {
            true => 1.0 - 0.76f64.powi(depth as i32),
            false => 0.0,
        };
        let reads =
            |letters: [u8; 3], c: &ink::Color| ink::contrast(letters, on_paper(c, theme)) >= READS;
        // The colour of a part for letters of a colour, and how far it had to
        // move for them.
        let wish = |p: &Part, letters: [u8; 3]| -> (ink::Color, f64) {
            let usual = match p.own {
                Some((c, from)) => paler(c, pale(p.level - from)),
                None => paler(palette[p.branch % palette.len()], pale(p.level)),
            };
            if let Some((c, _)) = p.own.filter(|_| p.exact) {
                return (c, if reads(letters, &c) { 0.0 } else { 1.0 });
            }
            let light = letters == LIGHT;
            // The heading of a branch is told apart from its parts.
            let usual = match (!sunburst && p.level == 0 && p.value.is_none(), light) {
                (false, _) => usual,
                (true, true) => ink::Color {
                    shade: Some(80_000),
                    ..usual
                },
                (true, false) => paler(usual, 0.35),
            };
            if reads(letters, &usual) {
                return (usual, 0.0);
            }
            // What the author chose stays as it is.
            if p.own.is_some_and(|o| o.1 == p.level) {
                return (usual, 1.0);
            }
            for step in 1..=16 {
                let by = f64::from(step) * 0.05;
                let moved = if light {
                    let full = f64::from(usual.shade.unwrap_or(100_000));
                    ink::Color {
                        shade: Some((full * (1.0 - by)).round() as u32),
                        ..usual
                    }
                } else {
                    paler(usual, by)
                };
                if reads(letters, &moved) {
                    return (moved, by);
                }
            }
            (usual, 1.0)
        };
        // One colour for all labels, as Word has trouble with more: the one
        // for which the colours of the parts move the least.
        let cost = |letters| -> f64 { parts.iter().map(|p| wish(p, letters).1).sum() };
        let (all, other) = if cost(LIGHT) <= cost(DARK) {
            (LIGHT, DARK)
        } else {
            (DARK, LIGHT)
        };
        for part in parts {
            let (color, _) = wish(part, all);
            let on = on_paper(&color, theme);
            // Only on a colour of the author's the other one may read better.
            let turn =
                ink::contrast(all, on) < READS && ink::contrast(other, on) > ink::contrast(all, on);
            part.color = color;
            part.shown = on;
            part.letters = if turn { other } else { all };
        }
        all
    }

    /// Draws the chart into `w` by `h` points, with letters of a font.
    pub(crate) fn draw_tree(
        &self,
        theme: &Theme,
        lang: Option<&str>,
        (w, h): (f64, f64),
        font: &str,
        kept: &Kept,
    ) -> Drawn {
        let sunburst = self.kind == ChartKind::Sunburst;
        let locale: Locale = crate::data::locale_of_lang(lang.unwrap_or("en"));
        let style = self.style(lang);
        let mut parts = Self::gather(&self.tree, None, &mut Vec::new(), kept);
        let common = self.color_parts(&mut parts, &style.palette, theme);
        let total: f64 = parts.iter().filter(|p| p.level == 0).map(|p| p.sum).sum();

        let names = !matches!(self.labels, Labels::Off);
        let values = names && self.tree_values();
        let marks = match &self.labels {
            Labels::Marks(m) => m.format.as_ref(),
            _ => None,
        };
        let given = parts.iter().filter_map(|p| p.value);
        let format = marks
            .or(self.format.as_ref())
            .cloned()
            .unwrap_or_else(|| ValueFormat::Number(Some(crate::chart::places_for(given.clone()))));

        let font = self.font.as_ref().map_or(font, |f| f.0.as_str());
        let broad = crate::diagram::breadth(font);
        let fonts = iteru::font::Fonts::get();
        let width = |text: &str, size: f64| fonts.width(text, size, true) * broad;
        let points = |look: &RunProps| f64::from(look.size.unwrap_or(900)) / 100.0;
        let base = points(&style.text);
        let title_size = points(&style.title);
        let title = self
            .title
            .as_deref()
            .map(str::trim)
            .filter(|t| !t.is_empty());
        let above = title.map_or(0.0, |_| title_size * 2.0);
        let room = Room {
            x: 0.0,
            y: above,
            w,
            h: (h - above).max(1.0),
        };
        let levels = parts.iter().map(|p| p.level + 1).max().unwrap_or(1);
        let ring = room.w.min(room.h) / 2.0 / (levels + 1) as f64;
        let middle = (room.x + room.w / 2.0, room.y + room.h / 2.0);
        let banner = if levels > 1 && !sunburst {
            base * 1.9
        } else {
            0.0
        };

        // Where everything goes. The parts of a part follow it.
        let mut open = vec![None];
        while let Some(of) = open.pop() {
            let inner: Vec<usize> = (0..parts.len())
                .filter(|i| parts[*i].parent == of)
                .collect();
            if sunburst {
                let mut at = of.map_or(0.0, |o: usize| parts[o].angles.0);
                for i in &inner {
                    let swing = parts[*i].sum / total * 2.0 * PI;
                    parts[*i].angles = (at, at + swing);
                    at += swing;
                }
            } else {
                let mut space = of.map_or(room, |o| parts[o].place);
                if of.is_some_and(|o| parts[o].level == 0) {
                    let head = banner.min(space.h * 0.5);
                    space.y += head;
                    space.h -= head;
                }
                let sizes: Vec<f64> = inner.iter().map(|i| parts[*i].sum).collect();
                for (i, place) in inner.iter().zip(squares(&sizes, space)) {
                    parts[*i].place = place;
                }
            }
            open.extend(
                inner
                    .into_iter()
                    .filter(|i| parts[*i].value.is_none())
                    .map(Some),
            );
        }

        // The labels: as large as usual if all that can be shown fit, or
        // else a little smaller.
        let told = |p: &Part| {
            let v = p.value.filter(|_| values)?;
            Some(format.shown(v, &locale))
        };
        let holds = |p: &Part, size: f64| -> Option<Vec<String>> {
            let measure = |t: &str| width(t, size);
            let (wide, high) = if sunburst {
                let near = ring * (p.level + 1) as f64 + EDGE;
                let across = 2.0 * near * ((p.angles.1 - p.angles.0).min(PI) / 2.0).sin();
                (ring - 2.0 * EDGE, across - 1.0)
            } else if p.value.is_some() {
                (p.place.w - 2.0 * EDGE, p.place.h - 1.5 * EDGE)
            } else {
                // A heading stays on one line; what lies between it and the
                // rectangles has none.
                let fits = p.level == 0 && measure(&p.name) <= p.place.w - 2.0 * EDGE;
                return fits.then(|| vec![p.name.clone()]);
            };
            let mut out = lines(&p.name, wide, &measure)?;
            if let Some(v) = told(p) {
                if measure(&v) > wide {
                    return None;
                }
                out.push(v);
            }
            (out.len() as f64 * size * 1.2 <= high).then_some(out)
        };
        let mut size = base;
        let mut silent = Vec::new();
        if names {
            let least = LEAST.min(base);
            let fit: Vec<bool> = parts.iter().map(|p| holds(p, least).is_some()).collect();
            while size > least
                && !parts
                    .iter()
                    .zip(&fit)
                    .all(|(p, fit)| !fit || holds(p, size).is_some())
            {
                size = (size - 0.5).max(least);
            }
            for (p, fit) in parts.iter_mut().zip(fit) {
                p.labelled = fit;
                if !fit && (sunburst || p.level == 0 || p.value.is_some()) {
                    silent.push(p.name.clone());
                }
            }
        }

        // The picture.
        let dot = |c: [u8; 3]| Dot::rgb(c[0], c[1], c[2]);
        let paper = rgb(Color::Theme(1), theme);
        let ink_of = |look: &RunProps| match &look.fill {
            Some(Fill::Solid(c)) => on_paper(c, theme),
            _ => rgb(Color::Theme(0), theme),
        };
        let line = |text: &str, size: f64, color: [u8; 3]| {
            let wide = width(text, size);
            TextLine {
                x: 0.0,
                y: 0.0,
                anchor: Anchor::Middle,
                size,
                width: wide,
                rotate: 0.0,
                runs: vec![TextRun {
                    text: text.to_owned(),
                    color: dot(color),
                    bold: true,
                    italic: false,
                    underline: false,
                    strike: false,
                    width: wide,
                }],
            }
        };
        let mut items: Vec<Item> = Vec::new();
        let mut letters: BTreeSet<[u8; 3]> = parts.iter().map(|p| p.letters).collect();
        if let Some(title) = title {
            let color = ink_of(&style.title);
            letters.insert(color);
            items.push(Item::Text(TextLine {
                x: w / 2.0,
                y: title_size * 1.2,
                ..line(title, title_size, color)
            }));
        }
        for p in &parts {
            let heading = !sunburst && p.value.is_none();
            if heading && p.level > 0 {
                continue;
            }
            let mut place = p.place;
            if heading {
                place.h = banner.min(place.h * 0.5);
            }
            let geom = if sunburst {
                let near = ring * (p.level + 1) as f64;
                wedge(middle, (near, near + ring), p.angles)
            } else {
                Geom::Rect {
                    x: place.x,
                    y: place.y,
                    width: place.w,
                    height: place.h,
                    radius: 0.0,
                }
            };
            items.push(Item::Shape(Shape {
                geom,
                fill: Some(dot(p.shown)),
                stroke: Some(Stroke {
                    paint: dot(paper),
                    thickness: 1.0,
                    dash: Vec::new(),
                    round: false,
                }),
                picture: None,
            }));
            let Some(text) = holds(p, size).filter(|_| p.labelled) else {
                continue;
            };
            let count = text.len() as f64;
            for (i, text) in text.iter().enumerate() {
                let mut line = line(text, size, p.letters);
                // How far its base lies below the middle of all lines.
                let low = (i as f64 - (count - 1.0) / 2.0) * size * 1.2 + size * 0.35;
                if sunburst {
                    // Along the ray, never upside down.
                    let mid = (p.angles.0 + p.angles.1) / 2.0;
                    let r = ring * (p.level as f64 + 1.5);
                    let turn = mid + if mid < PI { -PI / 2.0 } else { PI / 2.0 };
                    line.x = middle.0 + r * mid.sin() - low * turn.sin();
                    line.y = middle.1 - r * mid.cos() + low * turn.cos();
                    line.rotate = turn.to_degrees().rem_euclid(360.0);
                } else {
                    line.anchor = Anchor::Start;
                    line.x = place.x + EDGE;
                    line.y = if heading {
                        place.y + place.h / 2.0 + low
                    } else {
                        place.y + EDGE / 2.0 + size * (0.95 + 1.2 * i as f64)
                    };
                }
                items.push(Item::Text(line));
            }
        }
        let scene = Scene {
            width: w,
            height: h,
            background: None,
            kind: String::new(),
            title: None,
            description: None,
            items,
        };

        let look = |c: [u8; 3]| RunProps {
            size: Some((size * 100.0).round() as i32),
            bold: Some(true),
            fill: Some(Fill::Solid(ink::Color::rgb(c[0], c[1], c[2]))),
            ..style.text.clone()
        };
        let chart = TreeChart {
            kind: if sunburst {
                TreeKind::Sunburst
            } else {
                TreeKind::Treemap
            },
            title: title.map(str::to_owned),
            title_look: style.title.clone(),
            value_name: "Value".into(),
            nodes: parts
                .iter()
                .map(|p| Node {
                    level: p.level,
                    name: p.name.clone(),
                    value: p.value,
                    color: p.color,
                    label: p.labelled,
                    look: (p.letters != common).then(|| look(p.letters)),
                })
                .collect(),
            names,
            values,
            number_format: Some(format.code(&locale, None)),
            text: look(common),
            separator: Line::solid(ink::Color::scheme(ink::SchemeColor::Bg1), Emu(12_700)),
        };
        Drawn {
            chart,
            scene,
            letters,
            silent,
        }
    }

    /// What the parts are and how large, for those who cannot see them.
    pub(crate) fn told_tree(&self, locale: &Locale) -> String {
        fn tell(nodes: &[TreeNode], say: &dyn Fn(f64) -> String, out: &mut String) {
            for (i, n) in nodes.iter().enumerate() {
                if i > 0 {
                    out.push_str("; ");
                }
                out.push_str(n.name.trim());
                out.push(' ');
                out.push_str(&say(sum(n)));
                if !n.children.is_empty() {
                    out.push_str(" (");
                    tell(&n.children, say, out);
                    out.push(')');
                }
            }
        }
        let plain = ValueFormat::Number(None);
        let format = self.format.as_ref().unwrap_or(&plain);
        let mut out = String::new();
        tell(&self.tree, &|v| format.shown(v, locale), &mut out);
        out.push('.');
        out
    }
}

/// The size of a part.
fn sum(n: &TreeNode) -> f64 {
    if n.children.is_empty() {
        n.value.unwrap_or(0.0)
    } else {
        n.children.iter().map(sum).sum()
    }
}

/// Checks the parts of a chart.
pub(crate) fn check_parts(tree: &[TreeNode], cx: &mut Cx) {
    if tree.is_empty() {
        cx.error("the list is empty", None);
    } else if count(tree) > MAX_PARTS {
        cx.error(
            format!("a chart has at most {MAX_PARTS} parts in all"),
            Some("put the small ones together".into()),
        );
    } else {
        check_nodes(tree, 0, cx);
    }
}

/// Checks parts that stand beside each other, and those they are made of.
fn check_nodes(nodes: &[TreeNode], level: usize, cx: &mut Cx) {
    if level >= MAX_LEVELS {
        cx.error(
            format!("the parts go more than {MAX_LEVELS} levels deep"),
            None,
        );
        return;
    }
    let mut names = HashSet::new();
    for (i, node) in nodes.iter().enumerate() {
        cx.index(i, |cx| {
            let name = node.name.trim();
            cx.key("name", |cx| {
                if name.is_empty() {
                    cx.error("the part has no name", None);
                } else if !names.insert(name) {
                    cx.error_hint(
                        "another part beside it has the same name",
                        "put them together, or give each a name of its own",
                    );
                } else {
                    crate::chart::check_name(cx, name);
                }
            });
            if node.children.is_empty() {
                match node.value {
                    Some(v) if v > 0.0 && v <= crate::chart::LARGEST => {}
                    Some(_) => wrong(
                        cx,
                        "value",
                        "the size of a part is a number above zero, up to 1e15",
                        Some("leave out what is zero; what is below zero shows in a \"bar\" chart"),
                    ),
                    None => cx.error_hint(
                        "the part has no size",
                        "give it a \"value\", or \"children\" it is made of",
                    ),
                }
                return;
            }
            let inner: f64 = node.children.iter().map(sum).sum();
            if let Some(v) = node.value
                && (v - inner).abs() > inner.abs() * 1e-9
            {
                wrong(
                    cx,
                    "value",
                    format!("the part is given as {v}, but its children add up to {inner}"),
                    Some("leave out \"value\" where there are \"children\""),
                );
            }
            cx.key("children", |cx| check_nodes(&node.children, level + 1, cx));
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn squares_fill_the_room() {
        let room = Room {
            x: 10.0,
            y: 20.0,
            w: 300.0,
            h: 200.0,
        };
        let sizes = [6.0, 6.0, 4.0, 3.0, 2.0, 2.0, 1.0];
        let all = squares(&sizes, room);
        for (r, size) in all.iter().zip(sizes) {
            assert!((r.w * r.h - size * 2500.0).abs() < 0.01);
            assert!(r.x > 9.99 && r.y > 19.99);
            assert!(r.x + r.w < 310.01 && r.y + r.h < 220.01);
            assert!((r.w / r.h).max(r.h / r.w) < 4.0);
        }
        assert_eq!(squares(&[1.0, 1.0], Room::default()).len(), 2);
    }

    #[test]
    fn names_break_at_spaces() {
        let measure = |t: &str| t.len() as f64;
        assert_eq!(
            lines("one two three", 7.0, &measure).unwrap(),
            ["one two", "three"]
        );
        assert!(lines("one two three", 4.0, &measure).is_none());
    }
}
