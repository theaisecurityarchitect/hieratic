//! Diagrams in the notation of Mermaid. Iteru, the sister project for
//! diagrams, reads them and lays them out; here what it drew becomes shapes
//! Word can change: a node is a shape with its text in it, a connection a
//! line with its arrows, and all of it one group.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, OnceLock};

use iteru::geom::Color as Dot;
use iteru::scene::{Anchor as Aligned, Geom, Item, Role, Scene, Seg, TextLine};
use serde_json::{Map, Value, json};

use crate::curve::{PathItem, Point};
use crate::decode::{Cx, Decode, Defs, decode_map, object_schema};
use crate::glue::{Anchor, Glue, Hold, far};
use crate::model::{
    Block, Content, Floating, Inl, Inline, Link, LinkTo, Par, ParProps, Place, Span, TextProps,
    Theme,
};
use crate::object;
use crate::shape::{
    Fill, FillFit, Flip, Form, Group, GroupSpec, LineEnd, Part, Parts, Shape, ShapeSpec, Side, Tip,
};
use crate::values::{
    Color, Dash, HAlign, Length, Line, LineSpacing, Sides, Size, Stroke, VAlign, Width,
};

/// The size of normal text in a diagram, in the units of Iteru.
const TEXT: f64 = 16.0;
/// The smallest letters that can still be read on paper, in points.
const LEAST: f64 = 4.5;
/// The most shapes and lines of text of one diagram.
const MOST: usize = 10_000;

/// Red, green and blue.
type Rgb = [u8; 3];

/// What a diagram is made from: the notation of Mermaid, or the JSON of
/// Iteru, as text.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Source(pub String);

impl Decode for Source {
    fn decode(v: &Value, cx: &mut Cx) -> Option<Self> {
        match v {
            Value::String(s) => Some(Self(s.clone())),
            Value::Object(map) => {
                // Inside a document the version need not be said again.
                let mut map = map.clone();
                map.entry("iteru").or_insert(json!(1));
                Some(Self(Value::Object(map).to_string()))
            }
            other => {
                cx.expected(
                    "a diagram: text in the notation of Mermaid, or an object",
                    other,
                );
                None
            }
        }
    }

    fn schema(defs: &mut Defs) -> Value {
        defs.named("DiagramSource", |_| {
            json!({
                "description": "A diagram in the notation of Mermaid, such as \"flowchart LR\\n  A[Order] --> B{In stock?}\", or as the JSON of Iteru.",
                "type": ["string", "object"]
            })
        })
    }
}

object! {
    /// A diagram that stays shapes in Word.
    pub struct DiagramSpec {
        /// The diagram: text in the notation of Mermaid, or an object in the JSON of Iteru.
        pub source: Source,
        /// The width. By default as wide as its letters, of the size of the text around, make it, and at most the width available.
        pub width: Option<Width>,
        /// The height. With a width as well it is made as large as fits into both.
        pub height: Option<Size>,
        /// The name Word shows for the diagram.
        pub name: Option<String>,
        /// A description for those who cannot see the diagram. By default what its source says with "accTitle" and "accDescr".
        pub alt: Option<String>,
        /// Whether the diagram is decoration only, and is passed over when the document is read aloud.
        pub decorative: bool,
        /// For a diagram that stands as a block: where it stands if it is narrower than the space.
        pub align: Option<HAlign>,
        /// For a diagram that stands as a block: the space above.
        pub above: Option<Size>,
        /// For a diagram that stands as a block: the space below.
        pub below: Option<Size>,
    }
    flatten(place: Floating)
    required(source)
}

/// A diagram, read and checked.
#[derive(Debug, Clone)]
pub struct Diagram {
    /// What the document says.
    pub spec: DiagramSpec,
    held: Arc<Held>,
}

impl PartialEq for Diagram {
    fn eq(&self, other: &Self) -> bool {
        self.spec == other.spec
    }
}

/// The diagram itself. It is drawn when the whole document is read: its
/// colours are those of the theme.
#[derive(Debug)]
pub struct Held {
    document: iteru::Document,
    named: BTreeSet<Rgb>,
    drawn: OnceLock<(Scene, Palette)>,
}

/// The schema of a diagram.
pub fn diagram_schema(defs: &mut Defs) -> Value {
    object_schema::<DiagramSpec>(defs, "")
}

fn limits(cx: &Cx) -> iteru::Limits {
    let usual = iteru::Limits::default();
    let left = cx.deadline().map_or(usual.max_time, |end| {
        end.saturating_duration_since(std::time::Instant::now())
    });
    iteru::Limits {
        max_scene_items: MOST,
        max_picture_bytes: usual.max_picture_bytes.min(cx.pictures.max_bytes),
        max_time: usual.max_time.min(left),
        ..usual
    }
}

/// Reports what Iteru finds wrong, at the place in the document.
fn report(e: iteru::Error, path: &str, cx: &mut Cx) {
    match e {
        iteru::Error::Input(problems) => {
            for p in problems {
                let place = if p.line > 0 {
                    format!("line {}, column {}: ", p.line, p.column)
                } else {
                    String::new()
                };
                cx.error_at(
                    format!("{path}{}", p.path),
                    format!("{place}{}", p.message),
                    p.hint,
                );
            }
        }
        other => cx.error_at(
            path.to_owned(),
            format!("the diagram cannot be drawn: {other}"),
            Some("make it smaller, or split it".into()),
        ),
    }
}

/// Whether the time for the document is up, which is then said once.
fn out_of_time(path: &str, cx: &mut Cx) -> bool {
    let known = cx.timed_out();
    if cx.check_time() && !known {
        cx.error_at(
            path.to_owned(),
            "reading the document takes too long",
            Some("split the document, or draw fewer diagrams".into()),
        );
    }
    cx.timed_out()
}

/// Whether all links of a diagram can be links. Iteru leaves out those it
/// does not trust, so they are looked for before it draws.
fn links_hold(document: &iteru::Document, path: &str, cx: &mut Cx) -> bool {
    let Ok(all) = serde_json::from_str::<Value>(&document.to_json()) else {
        return true;
    };
    let mut open = vec![&all];
    while let Some(v) = open.pop() {
        match v {
            Value::Array(items) => open.extend(items),
            Value::Object(map) => {
                for (key, v) in map {
                    let Value::String(to) = v else {
                        open.push(v);
                        continue;
                    };
                    let hint = match key.as_str() {
                        "link" => link_fault(to.trim()),
                        _ => None,
                    };
                    if let Some(hint) = hint {
                        cx.error_at(
                            path.to_owned(),
                            format!(
                                "\"{}\" cannot be the target of a link in a diagram",
                                crate::decode::shorten(to)
                            ),
                            Some(hint.into()),
                        );
                        return false;
                    }
                }
            }
            _ => {}
        }
    }
    true
}

fn link_fault(to: &str) -> Option<&'static str> {
    let lower = to.to_ascii_lowercase();
    if !["http:", "https:", "mailto:"]
        .iter()
        .any(|s| lower.starts_with(s))
    {
        return Some("write an address that starts with https:, http: or mailto:");
    }
    if to.contains('\'') {
        return Some("write \"'\" as %27");
    }
    crate::model::link_address(to).err()
}

/// Reads a diagram. As a block it also gives the properties of the
/// paragraph that holds it.
pub(crate) fn decode_diagram(
    map: &Map<String, Value>,
    cx: &mut Cx,
    block: bool,
) -> Option<(Diagram, ParProps)> {
    crate::shape::no_words_in_note("diagram", cx);
    if !crate::shape::stands_here("diagram", cx) {
        return None;
    }
    let before = cx.problem_count();
    let spec: DiagramSpec = decode_map(map, cx, &["type"]);
    let given = [
        spec.align.is_some(),
        spec.above.is_some(),
        spec.below.is_some(),
    ];
    spec.place.check("diagram", block, given, cx);
    crate::model::check_place_words(map, cx);
    crate::shape::check_look(
        spec.name.as_deref(),
        spec.alt.as_deref(),
        spec.decorative,
        None,
        cx,
    );
    crate::shape::check_size(
        spec.width,
        spec.height.map(|h| Width::Fixed(h.0)),
        &spec.place,
        cx,
    );
    if cx.problem_count() > before {
        return None;
    }
    let path = format!("{}/source", cx.pointer());
    let document = match iteru::read(&spec.source.0, &limits(cx)) {
        Ok(document) => document,
        Err(e) => {
            if !out_of_time(&path, cx) {
                report(e, &path, cx);
            }
            return None;
        }
    };
    if !links_hold(&document, &path, cx) {
        return None;
    }
    let held = Arc::new(Held {
        named: named_colors(&spec.source.0),
        document,
        drawn: OnceLock::new(),
    });
    cx.diagrams.push(Waiting {
        path,
        sized: spec.width.is_some() || spec.height.is_some(),
        held: held.clone(),
    });
    let par = spec.place.paragraph(spec.align, spec.above, spec.below);
    Some((Diagram { spec, held }, par))
}

/// A diagram that waits to be drawn.
#[derive(Debug)]
pub struct Waiting {
    path: String,
    /// Whether the document says how large it is.
    sized: bool,
    held: Arc<Held>,
}

/// Draws the diagrams of a document, now that its theme is known. `room` is
/// the widest and the highest text of its pages and `size` that of its
/// letters, in points.
pub(crate) fn settle(theme: &Theme, room: (f64, f64), size: f64, cx: &mut Cx) {
    for Waiting { path, sized, held } in std::mem::take(&mut cx.diagrams) {
        if out_of_time(&path, cx) {
            return;
        }
        let limits = limits(cx);
        let mut doc = held.document.clone();
        let palette = dress(&mut doc, theme, &held.named);
        let drawn = match iteru::render_with(&doc, &[], &limits) {
            Ok(drawn) => drawn,
            Err(e) => {
                if out_of_time(&path, cx) {
                    return;
                }
                report(e, &path, cx);
                continue;
            }
        };
        if let Some(name) = drawn.missing.first() {
            cx.error_at(
                path,
                format!(
                    "the diagram asks for the icon \"{}\", which Iteru does not know",
                    crate::decode::shorten(name)
                ),
                Some("leave it out, or write a word in its place".into()),
            );
            continue;
        }
        let mut scene = drawn.scene;
        if let Err((to, hint)) = check_links(&mut scene.items) {
            cx.error_at(
                path,
                format!(
                    "\"{}\" cannot be the target of a link",
                    crate::decode::shorten(&to)
                ),
                Some(hint.into()),
            );
            continue;
        }
        if !cx.count_elements(count(&scene.items)) {
            return;
        }
        for _ in 0..pictures(&scene.items) {
            if !cx.at(&path, crate::model::count_picture) {
                return;
            }
        }
        let zoom = zoom(&scene, size, room.0, room.1);
        if !sized && TEXT * zoom < LEAST {
            let wide = scene.width / room.0 > scene.height / room.1;
            let (what, hint) = if wide {
                (
                    "wide",
                    "let it run the other way (TB in place of LR), or split it; with \"width\" it is drawn as it is",
                )
            } else {
                (
                    "high",
                    "let it run the other way (LR in place of TB), or split it; with \"height\" it is drawn as it is",
                )
            };
            cx.error_at(
                path,
                format!(
                    "the diagram is so {what} that its letters would be {:.1} points high",
                    TEXT * zoom
                ),
                Some(hint.into()),
            );
            continue;
        }
        // It is drawn once.
        let _ = held.drawn.set((scene, palette));
    }
}

/// The height a diagram may take of a page with this much text on it. A line
/// is left for its caption.
pub(crate) fn height_on(text: f64) -> f64 {
    (text - 40.0).clamp(100.0, crate::shape::MAX_SIDE)
}

/// How large a diagram is drawn: with letters as large as the text around,
/// or smaller if it does not fit.
fn zoom(scene: &Scene, size: f64, width: f64, height: f64) -> f64 {
    (size.clamp(6.0, 40.0) / TEXT)
        .min(width / scene.width.max(1.0))
        .min(height / scene.height.max(1.0))
}

/// How many pictures stand in a drawing.
fn pictures(items: &[Item]) -> usize {
    let mut sum = 0;
    let mut open = vec![items];
    while let Some(items) = open.pop() {
        for item in items {
            match item {
                Item::Shape(s) => sum += usize::from(s.picture.is_some()),
                Item::Group(g) => open.push(&g.items),
                Item::Text(_) => {}
            }
        }
    }
    sum
}

/// The links in a diagram keep the rules of all links.
fn check_links(items: &mut [Item]) -> Result<(), (String, &'static str)> {
    let mut open = vec![items];
    while let Some(items) = open.pop() {
        for item in items {
            if let Item::Group(g) = item {
                if let Some(to) = &mut g.link {
                    *to = crate::model::link_address(to).map_err(|hint| (to.clone(), hint))?;
                }
                open.push(&mut g.items);
            }
        }
    }
    Ok(())
}

fn count(items: &[Item]) -> usize {
    let mut sum = 0;
    let mut open = vec![items];
    while let Some(items) = open.pop() {
        sum += items.len();
        open.extend(items.iter().filter_map(|i| match i {
            Item::Group(g) => Some(&g.items[..]),
            _ => None,
        }));
    }
    sum
}

/// The colours a diagram names in its source, as far as they are written
/// the usual ways: `#f80`, `#ff8800`, by name and as `rgb(…)` or `hsl(…)`.
fn named_colors(source: &str) -> BTreeSet<Rgb> {
    let calls = source.match_indices('(').filter_map(|(at, _)| {
        let name = source[..at]
            .bytes()
            .rev()
            .take(4)
            .take_while(u8::is_ascii_alphabetic);
        let start = at - name.count();
        let len = source[at..].bytes().take(60).position(|b| b == b')')?;
        Dot::parse(&source[start..=at + len])
    });
    source
        .split(|c: char| !(c.is_ascii_alphanumeric() || c == '#'))
        .filter(|w| w.len() <= 24)
        .filter_map(|w| Dot::parse(w.get(w.rfind('#').unwrap_or(0)..)?))
        .chain(calls)
        .map(|c| [c.r, c.g, c.b])
        .collect()
}

// ---------------------------------------------------------------------------
// Colours
// ---------------------------------------------------------------------------

/// Which colour of the theme a colour of the drawing stands for.
#[derive(Debug, Default)]
struct Palette(Vec<(Rgb, Color)>);

impl Palette {
    fn find(&self, c: Dot) -> Color {
        let own = Color::Rgb(c.r, c.g, c.b);
        let known = self.0.iter().find(|(rgb, _)| *rgb == [c.r, c.g, c.b]);
        known.map_or(own, |(_, color)| *color)
    }

    /// What a colour of the drawing looks like on the page.
    fn shown(&self, c: Dot, theme: &Theme) -> Rgb {
        match self.find(c) {
            Color::Rgb(r, g, b) => [r, g, b],
            Color::Theme(i) => rgb_of(theme, i),
            Color::Auto => rgb_of(theme, 0),
        }
    }
}

fn rgb_of(theme: &Theme, index: u8) -> Rgb {
    let mut color = theme.color(index);
    for _ in 0..4 {
        match color {
            Color::Rgb(r, g, b) => return [r, g, b],
            Color::Theme(i) => color = theme.color(i),
            Color::Auto => break,
        }
    }
    [0, 0, 0]
}

/// How well one colour can be read on another, from 1 to 21.
fn contrast(a: Rgb, b: Rgb) -> f64 {
    let hex = |[r, g, b]: Rgb| format!("{r:02X}{g:02X}{b:02X}");
    crate::access::contrast(&hex(a), &hex(b)).unwrap_or(0.0)
}

/// A colour mixed with another: `share` of the first.
fn mix(a: Rgb, b: Rgb, share: f64) -> Rgb {
    std::array::from_fn(|i| {
        (f64::from(a[i]) * share + f64::from(b[i]) * (1.0 - share)).round() as u8
    })
}

/// The colours of a theme that others follow: each with those that are worked
/// out from it when they are not named.
const GENERAL: &[(&str, &[&str])] = &[
    (
        "primaryColor",
        &[
            "mainBkg",
            "actorBkg",
            "labelBoxBkgColor",
            "taskBkgColor",
            "primaryBorderColor",
            "nodeBorder",
            "actorBorder",
            "labelBoxBorderColor",
            "taskBorderColor",
            "cScale*",
            "pie*",
            "git*",
            "fillType*",
        ],
    ),
    (
        "primaryBorderColor",
        &[
            "nodeBorder",
            "actorBorder",
            "labelBoxBorderColor",
            "taskBorderColor",
        ],
    ),
    (
        "primaryTextColor",
        &[
            "textColor",
            "titleColor",
            "nodeTextColor",
            "actorTextColor",
            "signalTextColor",
            "labelTextColor",
            "loopTextColor",
            "taskTextColor",
            "taskTextDarkColor",
            "taskTextOutsideColor",
            "pieTitleTextColor",
            "pieLegendTextColor",
        ],
    ),
    (
        "textColor",
        &["titleColor", "signalTextColor", "loopTextColor"],
    ),
    (
        "lineColor",
        &["signalColor", "actorLineColor", "vertLineColor"],
    ),
    (
        "secondaryColor",
        &[
            "activationBkgColor",
            "activeTaskBkgColor",
            "secondaryBorderColor",
            "activationBorderColor",
            "activeTaskBorderColor",
            "secondaryTextColor",
        ],
    ),
    (
        "tertiaryColor",
        &[
            "clusterBkg",
            "attributeBackgroundColorEven",
            "sectionBkgColor",
            "sectionBkgColor2",
            "clusterBorder",
            "tertiaryBorderColor",
            "tertiaryTextColor",
        ],
    ),
];

/// Gives a diagram the colours of the theme, unless it names a theme of its
/// own. Single colours it names win in any case.
fn dress(doc: &mut iteru::Document, theme: &Theme, named: &BTreeSet<Rgb>) -> Palette {
    let config = &mut doc.meta.config;
    // A plan is wide and made smaller to fit. With the small letters meant
    // for a screen it could not be read on paper.
    if matches!(doc.diagram, iteru::Diagram::Gantt(_))
        && let Value::Object(gantt) = config
            .entry("gantt")
            .or_insert_with(|| Value::Object(Map::new()))
    {
        for (key, value) in [
            ("fontSize", 16),
            ("sectionFontSize", 16),
            ("barHeight", 32),
            ("barGap", 8),
        ] {
            gantt.entry(key).or_insert(json!(value));
        }
    }
    let mut known: Vec<(Rgb, Color)> = Vec::new();
    if config.contains_key("theme") {
        return Palette(known);
    }
    let (ink, paper) = (rgb_of(theme, 0), rgb_of(theme, 1));
    let accent = |i: usize| rgb_of(theme, (i % 6) as u8 + 4);
    let pale = |c: Rgb| mix(c, paper, 0.18);
    let mut vars = Map::new();
    let mut set = |names: &[&str], mut rgb: Rgb, stands_for: Option<u8>| {
        if let Some(i) = stands_for {
            // A colour the diagram names itself stays when the theme
            // changes: by a hair they are told apart.
            let blue = rgb[2];
            for by in 1..=u8::MAX {
                if !named.contains(&rgb) {
                    break;
                }
                rgb[2] = blue ^ by;
            }
            if !known.iter().any(|(k, _)| *k == rgb) {
                known.push((rgb, Color::Theme(i)));
            }
        }
        let [r, g, b] = rgb;
        for name in names {
            vars.insert((*name).to_owned(), json!(format!("#{r:02x}{g:02x}{b:02x}")));
        }
    };
    set(
        &[
            "primaryTextColor",
            "textColor",
            "titleColor",
            "nodeTextColor",
            "secondaryTextColor",
            "tertiaryTextColor",
            "noteTextColor",
            "actorTextColor",
            "signalTextColor",
            "labelTextColor",
            "loopTextColor",
            "taskTextDarkColor",
            "taskTextOutsideColor",
            "taskTextColor",
            "pieTitleTextColor",
            "pieLegendTextColor",
        ],
        ink,
        Some(0),
    );
    set(
        &[
            "background",
            "edgeLabelBackground",
            "attributeBackgroundColorOdd",
            "altSectionBkgColor",
            "pieStrokeColor",
            "pieOuterStrokeColor",
            "sequenceNumberColor",
        ],
        paper,
        Some(1),
    );
    set(
        &[
            "lineColor",
            "signalColor",
            "actorLineColor",
            "vertLineColor",
        ],
        mix(ink, paper, 0.65),
        None,
    );
    set(
        &[
            "primaryColor",
            "mainBkg",
            "actorBkg",
            "labelBoxBkgColor",
            "taskBkgColor",
        ],
        pale(accent(0)),
        None,
    );
    set(
        &[
            "primaryBorderColor",
            "nodeBorder",
            "actorBorder",
            "labelBoxBorderColor",
            "taskBorderColor",
        ],
        accent(0),
        Some(4),
    );
    set(
        &[
            "tertiaryColor",
            "clusterBkg",
            "attributeBackgroundColorEven",
            "sectionBkgColor",
            "sectionBkgColor2",
        ],
        mix(ink, paper, 0.05),
        None,
    );
    set(
        &[
            "clusterBorder",
            "tertiaryBorderColor",
            "gridColor",
            "doneTaskBorderColor",
        ],
        mix(ink, paper, 0.35),
        None,
    );
    set(
        &["secondaryColor", "activationBkgColor", "activeTaskBkgColor"],
        pale(accent(1)),
        None,
    );
    set(
        &[
            "secondaryBorderColor",
            "activationBorderColor",
            "activeTaskBorderColor",
        ],
        accent(1),
        Some(5),
    );
    set(&["noteBkgColor"], pale(accent(3)), None);
    set(&["noteBorderColor"], accent(3), Some(7));
    let bad = [0xB9, 0x1C, 0x1C];
    set(&["todayLineColor", "critBorderColor"], bad, None);
    set(&["critBkgColor"], pale(bad), None);
    set(&["doneTaskBkgColor"], mix(ink, paper, 0.12), None);
    set(&["excludeBkgColor"], mix(ink, paper, 0.08), None);
    // Slices and branches show by their colour alone; other parts carry
    // text.
    let strong = matches!(
        doc.diagram,
        iteru::Diagram::Pie(_) | iteru::Diagram::GitGraph(_)
    );
    for i in 0..12usize {
        let full = strong == (i < 6);
        let base = accent(i);
        let names = [
            format!("pie{}", i + 1),
            format!("cScale{i}"),
            format!("git{i}"),
            format!("fillType{i}"),
        ];
        set(
            &names.each_ref().map(String::as_str),
            if full { base } else { pale(base) },
            full.then_some((i % 6) as u8 + 4),
        );
    }
    vars.insert("darkMode".into(), json!(false));
    // See-through slices mix with the page until no text reads well.
    vars.insert("pieOpacity".into(), json!(1));
    // The series of charts have strong colours of their own in Iteru.
    let usual = iteru::theme::Theme::resolve("base", &Map::new());
    let dot = |[r, g, b]: Rgb| Dot::rgb(r, g, b);
    let mut series = |from: Dot, to: Color| {
        let rgb = [from.r, from.g, from.b];
        if !named.contains(&rgb) && !known.iter().any(|(k, _)| *k == rgb) {
            known.push((rgb, to));
        }
    };
    let plain = |c: Dot| Color::Rgb(c.r, c.g, c.b);
    let strong: Vec<(Dot, Dot, Color)> = (0..10)
        .map(|i| {
            let theme = Color::Theme((i % 6) as u8 + 4);
            (usual.series_colour(i), dot(accent(i)), theme)
        })
        .collect();
    for (from, _, theme) in &strong {
        series(*from, *theme);
    }
    for (from, to, theme) in &strong {
        // Iteru makes them darker until white letters can be read on them,
        // and mixes them with the paper or with each other.
        let mut dark = *from;
        for _ in 0..12 {
            dark = dark.darken(4.0);
            series(dark, *theme);
            series(dark.darken(18.0), plain(to.darken(18.0)));
        }
        series(from.darken(18.0), plain(to.darken(18.0)));
        for share in [0.35, 0.75, 0.8, 0.82] {
            series(
                from.mix(dot(paper), share),
                plain(to.mix(dot(paper), share)),
            );
        }
        for (other, other_to, _) in &strong {
            series(from.mix(*other, 0.5), plain(to.mix(*other_to, 0.5)));
        }
    }
    if let Some(Value::Object(own)) = config.remove("themeVariables") {
        // A general colour of the diagram's own goes before the special ones
        // made from that of the theme.
        for (general, special) in GENERAL {
            if own.contains_key(*general) {
                vars.retain(|name, _| {
                    !special.iter().any(|s| {
                        name == s
                            || s.strip_suffix('*').is_some_and(|start| {
                                name.strip_prefix(start)
                                    .is_some_and(|n| n.bytes().all(|b| b.is_ascii_digit()))
                            })
                    })
                });
            }
        }
        vars.extend(own);
    }
    config.insert("theme".into(), json!("base"));
    config.insert("themeVariables".into(), Value::Object(vars));
    Palette(known)
}

// ---------------------------------------------------------------------------
// Shapes
// ---------------------------------------------------------------------------

/// A box in points.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Frame {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
}

impl Frame {
    fn around(points: impl Iterator<Item = Point>) -> Option<Self> {
        points
            .map(|p| (p, p))
            .reduce(|(a, b), (c, d)| {
                (
                    Point::new(a.x.min(c.x), a.y.min(c.y)),
                    Point::new(b.x.max(d.x), b.y.max(d.y)),
                )
            })
            .map(|(a, b)| Self {
                x: a.x,
                y: a.y,
                w: b.x - a.x,
                h: b.y - a.y,
            })
    }

    fn area(self) -> f64 {
        self.w * self.h
    }

    fn middle(self) -> Point {
        Point::new(self.x + self.w / 2.0, self.y + self.h / 2.0)
    }

    fn holds(self, o: Self) -> bool {
        self.x <= o.x + 1.0
            && self.y <= o.y + 1.0
            && self.x + self.w >= o.x + o.w - 1.0
            && self.y + self.h >= o.y + o.h - 1.0
    }
}

/// How wide the letters of a font are, next to those Iteru measures with.
pub(crate) fn breadth(font: &str) -> f64 {
    match font.trim().to_lowercase().as_str() {
        "arial" | "helvetica" | "helvetica neue" | "liberation sans" | "arimo" | "segoe ui"
        | "roboto" | "trebuchet ms" | "aptos" => 1.0,
        "calibri"
        | "calibri light"
        | "carlito"
        | "cambria"
        | "times new roman"
        | "garamond"
        | "book antiqua"
        | "palatino linotype"
        | "lato"
        | "source sans pro"
        | "gill sans mt"
        | "franklin gothic book"
        | "corbel"
        | "candara" => 0.97,
        "verdana" | "dejavu sans" | "montserrat" => 1.18,
        "courier new" | "consolas" | "courier" => 1.25,
        "century gothic" => 1.12,
        // The names of fonts whose letters are all equally wide, or very
        // wide, mostly say so.
        name if ["mono", "console", "code", "typewriter", "black", "wide"]
            .iter()
            .any(|w| name.contains(w)) =>
        {
            1.3
        }
        _ => 1.06,
    }
}

/// What turns the things of a scene into shapes.
struct Drawing<'a> {
    theme: &'a Theme,
    /// The colours the diagram names itself.
    named: &'a BTreeSet<Rgb>,
    /// What was drawn so far with a fill, for the colour of text on it.
    grounds: Vec<Ground>,
    /// How many steps may still be spent on finding out what lies behind.
    steps: usize,
    /// Points for each unit of the scene.
    zoom: f64,
    /// What the letters are made smaller by, so that a wider font fits.
    squeeze: f64,
    colors: &'a Palette,
    /// The nodes lines can hold on to, by their names.
    nodes: BTreeMap<String, Node>,
    /// What is joined by a line already.
    joined: BTreeSet<(u32, u32)>,
}

/// A node lines can hold on to.
struct Node {
    /// The number its shape is known by.
    mark: u32,
    frame: Frame,
    /// Where lines meet it, in the order of [`Side`].
    holds: [Point; 4],
    /// Whether its shape was drawn already.
    met: bool,
}

/// How far a line that holds on to its nodes may run beside the one Iteru
/// drew, in the units of the scene.
const STRAY: f64 = 22.0;

/// A shape on its way into the group, and where it stands.
struct Made {
    shape: Shape,
    frame: Frame,
}

fn fixed(pt: f64) -> Option<Width> {
    Some(Width::Fixed(Length::pt(pt)))
}

/// From one line of text to the next, in the units of the scene.
fn step(lines: &[&TextLine]) -> f64 {
    match lines {
        [a, b, ..] => b.y - a.y,
        _ => lines.first().map_or(TEXT, |l| l.size) * 1.2,
    }
}

/// Where something stands in a group.
fn standing(x: f64, y: f64) -> Floating {
    Floating {
        x: Some(Place::Offset(Length::pt(x))),
        y: Some(Place::Offset(Length::pt(y))),
        ..Floating::default()
    }
}

fn between(a: Point, b: Point, t: f64) -> Point {
    Point::new(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t)
}

/// All points an outline names.
fn points_of(items: &[PathItem]) -> impl Iterator<Item = Point> + '_ {
    items.iter().flat_map(|i| {
        let named = match *i {
            PathItem::Move(p) | PathItem::Line(p) => [Some(p), None, None],
            PathItem::Cubic(a, b, c) => [Some(a), Some(b), Some(c)],
            PathItem::Close => [None; 3],
        };
        named.into_iter().flatten()
    })
}

/// Whether an outline goes once from a beginning to another end.
fn is_open(items: &[PathItem]) -> bool {
    let mut points = points_of(items);
    let (first, last) = (points.next(), points_of(items).last());
    let begins = items
        .iter()
        .filter(|i| matches!(i, PathItem::Move(_)))
        .count();
    !items.contains(&PathItem::Close)
        && begins == 1
        && matches!((first, last), (Some(a), Some(b)) if items.len() == 2 || far(a, b) > 0.5)
}

impl Drawing<'_> {
    /// Remembers what was drawn, for the text that will lie on it.
    fn ground(&mut self, s: &iteru::scene::Shape, made: &Made) {
        let Some(c) = s.fill.filter(|c| c.a > 0) else {
            return;
        };
        let below = self
            .behind(made.frame.middle())
            .unwrap_or_else(|| rgb_of(self.theme, 1));
        let outline = match &made.shape.form {
            Form::Outline(items, ..) => corners_of(items),
            _ => Vec::new(),
        };
        self.grounds.push(Ground {
            frame: made.frame,
            outline,
            color: mix(
                self.colors.shown(c, self.theme),
                below,
                f64::from(c.a) / 255.0,
            ),
        });
    }

    /// The colour that lies behind a point, if something was drawn there.
    fn behind(&mut self, p: Point) -> Option<Rgb> {
        let mut left = self.steps;
        let found = self.grounds.iter().rev().find(|g| {
            left = left.saturating_sub(1 + g.outline.len());
            left > 0 && g.holds(p)
        });
        self.steps = left;
        found.map(|g| g.color)
    }

    /// The colour of letters at a place: dark or light, whatever reads
    /// better, unless the diagram names one or it reads well.
    fn letters(&self, c: Dot, behind: Rgb) -> Color {
        let color = self.colors.find(c);
        if self.named.contains(&[c.r, c.g, c.b]) {
            return color;
        }
        let rgb = self.colors.shown(c, self.theme);
        let reads = |c: Rgb| contrast(c, behind);
        if reads(rgb) >= 4.5 {
            return color;
        }
        let (ink, paper) = (rgb_of(self.theme, 0), rgb_of(self.theme, 1));
        let best = if reads(ink) >= reads(paper) { 0 } else { 1 };
        if reads(rgb_of(self.theme, best)) > reads(rgb) {
            Color::Theme(best)
        } else {
            color
        }
    }

    fn at(&self, p: iteru::geom::Point) -> Point {
        Point::new(p.x * self.zoom, p.y * self.zoom)
    }

    fn frame(&self, r: iteru::geom::Rect) -> Frame {
        Frame {
            x: r.x * self.zoom,
            y: r.y * self.zoom,
            w: r.w * self.zoom,
            h: r.h * self.zoom,
        }
    }

    fn stroke(&self, s: Option<&iteru::scene::Stroke>) -> Stroke {
        let Some(s) = s.filter(|s| s.thickness > 0.0 && s.paint.a > 0) else {
            return Stroke::None;
        };
        let dash = match s.pattern().first().map(|on| on / s.thickness.max(0.1)) {
            None => Dash::Solid,
            Some(long) if long <= 1.5 => Dash::Dotted,
            Some(_) => Dash::Dashed,
        };
        Stroke::Line(Line {
            paint: Some(self.colors.find(s.paint)),
            // A hairline does not print.
            thickness: Some(Size(Length::pt((s.thickness * self.zoom).clamp(0.5, 50.0)))),
            dash,
            ..Line::default()
        })
    }

    /// An outline in points.
    fn items(&self, geom: &Geom) -> Vec<PathItem> {
        let corners = |points: &[iteru::geom::Point]| -> Vec<PathItem> {
            let points = points.iter().map(|p| self.at(*p)).enumerate();
            points
                .map(|(i, p)| {
                    if i == 0 {
                        PathItem::Move(p)
                    } else {
                        PathItem::Line(p)
                    }
                })
                .collect()
        };
        match geom {
            Geom::Line { from, to } => corners(&[*from, *to]),
            Geom::Polyline { points } => corners(points),
            Geom::Polygon { points } => {
                let mut out = corners(points);
                out.push(PathItem::Close);
                out
            }
            Geom::Path { segments } => {
                let mut last = Point::ZERO;
                let mut begin = Point::ZERO;
                let mut out = Vec::with_capacity(segments.len());
                for s in segments {
                    let (item, end) = match *s {
                        Seg::Move(p) => {
                            begin = self.at(p);
                            (PathItem::Move(begin), begin)
                        }
                        Seg::Line(p) => (PathItem::Line(self.at(p)), self.at(p)),
                        Seg::Quad(c, p) => {
                            let (c, p) = (self.at(c), self.at(p));
                            let bend = 2.0 / 3.0;
                            (
                                PathItem::Cubic(between(last, c, bend), between(p, c, bend), p),
                                p,
                            )
                        }
                        Seg::Cubic(a, b, p) => (
                            PathItem::Cubic(self.at(a), self.at(b), self.at(p)),
                            self.at(p),
                        ),
                        Seg::Close => (PathItem::Close, begin),
                    };
                    out.push(item);
                    last = end;
                }
                out
            }
            Geom::Rect { .. } | Geom::Ellipse { .. } => Vec::new(),
        }
    }

    /// A shape as Word has it, without text.
    fn shape(&self, s: &iteru::scene::Shape) -> Option<Made> {
        let fill = s
            .fill
            .filter(|c| c.a > 0)
            .map(|c| Fill::Color(self.colors.find(c)));
        let stroke = self.stroke(s.stroke.as_ref());
        if fill.is_none() && stroke == Stroke::None {
            return None;
        }
        let shows = s
            .fill
            .filter(|c| c.a > 0)
            .or(s.stroke.as_ref().map(|l| l.paint))
            .map_or(255, |c| c.a);
        let spec = ShapeSpec {
            fill: Some(fill.unwrap_or(Fill::None)),
            stroke,
            opacity: (shows < 255).then(|| f64::from(shows) / 255.0),
            ..empty_spec()
        };
        match &s.geom {
            Geom::Rect {
                x,
                y,
                width,
                height,
                radius,
            } => {
                let frame = self.frame(iteru::geom::Rect::new(*x, *y, *width, *height));
                let round = *radius > 0.0;
                let spec = ShapeSpec {
                    radius: round.then(|| Size(Length::pt(radius * self.zoom))),
                    ..spec
                };
                Some(boxed(if round { "roundRect" } else { "rect" }, spec, frame))
            }
            Geom::Ellipse { center, rx, ry } => {
                let corner =
                    iteru::geom::Rect::new(center.x - rx, center.y - ry, rx * 2.0, ry * 2.0);
                Some(boxed("ellipse", spec, self.frame(corner)))
            }
            other => outlined(self.items(other), spec),
        }
    }

    /// The picture that fills a box, stretched to it.
    fn picture(&self, s: &iteru::scene::Shape) -> Option<Made> {
        let picture = s.picture.as_ref()?;
        let Geom::Rect {
            x,
            y,
            width,
            height,
            ..
        } = &s.geom
        else {
            return None;
        };
        // Iteru has looked at it, but what is written is looked at here.
        let info = crate::picture::probe(picture.data(), u32::MAX).ok()?;
        let data =
            crate::notes::without_notes(picture.data()).unwrap_or_else(|| picture.data().to_vec());
        let mut frame = self.frame(iteru::geom::Rect::new(*x, *y, *width, *height));
        // Word does not turn a photo that lies on its side by itself.
        let (flip, turn) = match picture.turn() {
            2 => (Some(Flip::Horizontal), 0.0),
            3 => (None, 180.0),
            4 => (Some(Flip::Vertical), 0.0),
            5 => (Some(Flip::Horizontal), 270.0),
            6 => (None, 90.0),
            7 => (Some(Flip::Horizontal), 90.0),
            8 => (None, 270.0),
            _ => (None, 0.0),
        };
        if picture.turn() >= 5 {
            let m = frame.middle();
            frame = Frame {
                x: m.x - frame.h / 2.0,
                y: m.y - frame.w / 2.0,
                w: frame.h,
                h: frame.w,
            };
        }
        let spec = ShapeSpec {
            fill: Some(Fill::Picture(data.into(), info, FillFit::Stretch)),
            stroke: Stroke::None,
            rotate: (turn != 0.0).then_some(turn),
            flip,
            ..empty_spec()
        };
        Some(boxed("rect", spec, frame))
    }

    /// Lines of text that stand below each other, as paragraphs.
    fn paragraphs(&mut self, lines: &[&TextLine], link: Option<&Leads>) -> Content {
        let place = lines.first().map(|l| {
            let b = l.bounds();
            self.at(iteru::geom::Point::new(b.x + b.w / 2.0, b.y + b.h / 2.0))
        });
        let behind = place
            .and_then(|p| self.behind(p))
            .unwrap_or_else(|| rgb_of(self.theme, 1));
        let step = step(lines);
        let pars = lines.iter().map(|l| {
            let size = l.size * self.zoom * self.squeeze;
            let size = Size(Length::pt((size * 2.0).floor().max(2.0) / 2.0));
            let runs = l.runs.iter().filter(|r| !r.text.is_empty()).map(|r| {
                let props = TextProps {
                    size: Some(size),
                    color: Some(self.letters(r.color, behind).into()),
                    bold: Some(r.bold),
                    italic: Some(r.italic),
                    underline: Some(crate::finer::Underline::plain(r.underline)),
                    strike: Some(crate::finer::Strike(r.strike)),
                    // What the text around has is not for a diagram.
                    double_strike: Some(false),
                    highlight: Some(crate::finer::Highlight::None),
                    smallcaps: Some(false),
                    case: Some(crate::model::Case::Normal),
                    script: Some(crate::model::Script::Normal),
                    tracking: Some(Length::ZERO),
                    baseline_shift: Some(Length::ZERO),
                    hidden: Some(false),
                    ..TextProps::default()
                };
                let text = Inline(vec![Inl::Text(clean(&r.text))]);
                match link {
                    None => Inl::Span(Span {
                        text,
                        props,
                        ..Span::default()
                    }),
                    Some(link) => Inl::Link(Link {
                        to: link.to.clone(),
                        tooltip: link.tip.clone(),
                        text,
                        props,
                    }),
                }
            });
            Block::Par(Par {
                text: Inline(runs.collect()),
                par: ParProps {
                    align: Some(match l.anchor {
                        Aligned::Start => HAlign::Left,
                        Aligned::Middle => HAlign::Center,
                        Aligned::End => HAlign::Right,
                    }),
                    above: Some(Size(Length::ZERO)),
                    below: Some(Size(Length::ZERO)),
                    indent: Some(Length::ZERO),
                    indent_end: Some(Length::ZERO),
                    stroke: Some(Sides::all(Stroke::None)),
                    fill: Some(Color::Auto),
                    sticky: Some(false),
                    page_break_before: Some(false),
                    first_line_indent: Some(Size(Length::ZERO)),
                    line_spacing: Some(LineSpacing::Exact(Length::pt(
                        (step * self.zoom).clamp(1.0, 1000.0),
                    ))),
                    hyphenate: Some(false),
                    ..ParProps::default()
                },
                ..Par::default()
            })
        });
        Content(pars.collect())
    }

    /// Text that stands by itself.
    fn text_box(&mut self, lines: &[&TextLine], link: Option<&Leads>) -> Option<Made> {
        let first = lines.first()?;
        let mut frame = self.block(lines)?;
        // Room for letters a little wider than those that were measured.
        let more = frame.w * 0.1 + 4.0;
        match first.anchor {
            Aligned::Start => frame.w += more,
            Aligned::Middle => {
                frame.x -= more;
                frame.w += 2.0 * more;
            }
            Aligned::End => {
                frame.x -= more;
                frame.w += more;
            }
        }
        // Word cuts off a line that does not fit. The text stays in the
        // middle, so there is as much more above as below.
        let high = first.size * self.zoom;
        frame.y -= high + self.sink(lines);
        frame.h += 2.0 * high;
        if first.rotate != 0.0 {
            // It turns around its anchor, a shape around its middle.
            let pivot = self.at(iteru::geom::Point::new(first.x, first.y));
            let (sin, cos) = first.rotate.to_radians().sin_cos();
            let m = frame.middle();
            let (dx, dy) = (m.x - pivot.x, m.y - pivot.y);
            frame.x = pivot.x + dx * cos - dy * sin - frame.w / 2.0;
            frame.y = pivot.y + dx * sin + dy * cos - frame.h / 2.0;
        }
        let spec = ShapeSpec {
            fill: Some(Fill::None),
            stroke: Stroke::None,
            rotate: (first.rotate != 0.0).then_some(first.rotate),
            ..empty_spec()
        };
        let mut made = boxed("rect", spec, frame);
        made.shape.tag = "textbox";
        self.put(&mut made, lines, link);
        Some(made)
    }

    /// The box lines of text take, before they are turned.
    fn block(&self, lines: &[&TextLine]) -> Option<Frame> {
        lines
            .iter()
            .map(|l| {
                let mut upright = (*l).clone();
                upright.rotate = 0.0;
                upright.bounds()
            })
            .reduce(|a, b| a.union(&b))
            .map(|r| self.frame(r))
    }

    /// How much too low Word sets lines of a fixed height: what is more
    /// than the letters need goes above them, not around them.
    fn sink(&self, lines: &[&TextLine]) -> f64 {
        let size = lines.first().map_or(TEXT, |l| l.size);
        ((step(lines) - size) * 0.3 * self.zoom).max(0.0)
    }

    /// Puts text into a shape, which is then read aloud.
    fn put(&mut self, made: &mut Made, lines: &[&TextLine], link: Option<&Leads>) {
        let spec = &mut made.shape.spec;
        spec.content = self.paragraphs(lines, link);
        spec.decorative = false;
        let words: Vec<String> = lines
            .iter()
            .flat_map(|l| &l.runs)
            .flat_map(|r| r.text.split_whitespace())
            .map(clean)
            .collect();
        let name: String = words.join(" ").chars().take(60).collect();
        spec.name = (!name.is_empty()).then_some(name);
    }

    /// Lines of text: into the shape they stand in the middle of, or into
    /// boxes of their own.
    fn texts(&mut self, texts: &[&TextLine], link: Option<&Leads>, out: &mut Vec<Made>) {
        let texts: Vec<&TextLine> = texts
            .iter()
            .copied()
            .filter(|t| t.runs.iter().any(|r| !r.text.trim().is_empty()))
            .collect();
        let mut rest = &texts[..];
        while let Some(first) = rest.first() {
            let goes_on = |w: &[&TextLine]| {
                let step = w[1].y - w[0].y;
                w[0].rotate == 0.0
                    && w[1].rotate == 0.0
                    && w[0].anchor == w[1].anchor
                    && (w[0].x - w[1].x).abs() < 0.5
                    && (w[0].size - w[1].size).abs() < 0.1
                    && step > 0.0
                    && step < first.size * 1.9
            };
            let same = rest.windows(2).take_while(|w| goes_on(w)).count() + 1;
            let (block, after) = rest.split_at(same);
            rest = after;
            if first.anchor == Aligned::Middle
                && first.rotate == 0.0
                && let Some(area) = self.block(block)
            {
                // The shape drawn last is the one the text lies on.
                let host = out.iter_mut().rev().find(|m| {
                    matches!(m.shape.form, Form::Preset(_) | Form::Outline(..))
                        && m.shape.spec.content.0.is_empty()
                        && m.shape.spec.rotate.is_none()
                        && m.shape.tag != "line"
                        && m.frame.holds(area)
                });
                if let Some(host) = host {
                    let (a, b) = (area.middle(), host.frame.middle());
                    let lower = a.y - b.y;
                    // Near the middle it is the text of the shape. Far from
                    // it, like the title of a frame, it stands by itself.
                    if (a.x - b.x).abs() < 1.0 && lower.abs() < host.frame.h * 0.2 {
                        // As much as there is room for, or Word cuts off.
                        let high = step(block) * block.len() as f64 * self.zoom;
                        let free = (host.frame.h - high - lower.abs() * 2.0 - 0.5).max(0.0);
                        let lower = lower - self.sink(block).min(free / 2.0);
                        host.make_room(area.w, high);
                        self.put(host, block, link);
                        host.shape.spec.inset = Some(Sides {
                            top: Size(Length::pt((lower * 2.0).max(0.0))),
                            bottom: Size(Length::pt((-lower * 2.0).max(0.0))),
                            ..Sides::default()
                        });
                        continue;
                    }
                }
            }
            out.extend(self.text_box(block, link));
        }
    }

    /// The things of a group that is no connection.
    fn members(&mut self, items: &[Item], link: Option<&Leads>, out: &mut Vec<Part>) {
        let mut made: Vec<Made> = Vec::new();
        let mut texts: Vec<&TextLine> = Vec::new();
        for item in items {
            match item {
                Item::Text(t) => texts.push(t),
                Item::Shape(s) => {
                    // Text that came before lies below what follows.
                    self.texts(&std::mem::take(&mut texts), link, &mut made);
                    // Word has one see-through for a shape. Where its line and
                    // its inside differ, they become two.
                    let parts = match (s.fill, &s.stroke) {
                        (Some(f), Some(l)) if f.a > 0 && l.paint.a > 0 && f.a != l.paint.a => {
                            let (mut inside, mut line) = (s.clone(), s.clone());
                            inside.stroke = None;
                            line.fill = None;
                            vec![inside, line]
                        }
                        _ => vec![s.clone()],
                    };
                    for s in &parts {
                        if let Some(one) = self.shape(s) {
                            self.ground(s, &one);
                            made.push(one);
                        }
                    }
                    made.extend(self.picture(s));
                }
                Item::Group(g) => {
                    self.texts(&std::mem::take(&mut texts), link, &mut made);
                    out.extend(std::mem::take(&mut made).into_iter().map(Made::part));
                    self.group(g, out);
                }
            }
        }
        self.texts(&texts, link, &mut made);
        // A thing that leads somewhere and has no text leads there itself.
        if let Some(link) = link
            && made.iter().all(|m| m.shape.spec.content.0.is_empty())
            && let Some(first) = made.first_mut()
        {
            first.shape.spec.link = Some(LinkTo(link.to.clone()));
        }
        out.extend(made.into_iter().map(Made::part));
    }

    /// Finds the nodes before anything is drawn: lines come first.
    fn scout(&mut self, items: &[Item]) {
        for item in items {
            let Item::Group(g) = item else { continue };
            if g.role == Role::Edge {
                continue;
            }
            if g.role == Role::Node
                && let Some(id) = &g.id
                && !self.nodes.contains_key(id)
                && let Some(host) = g
                    .items
                    .iter()
                    .filter_map(|i| match i {
                        Item::Shape(s) => self.shape(s),
                        _ => None,
                    })
                    .filter(|m| !matches!(m.shape.form, Form::Line(_)))
                    .reduce(|a, b| {
                        if b.frame.area() > a.frame.area() {
                            b
                        } else {
                            a
                        }
                    })
            {
                let frame = host.frame;
                let holds = host.part().sides();
                let mark = self.nodes.len() as u32;
                let node = Node {
                    mark,
                    frame,
                    holds,
                    met: false,
                };
                self.nodes.insert(id.clone(), node);
            }
            self.scout(&g.items);
        }
    }

    /// Gives the shape of a node the number lines know it by.
    fn known(&mut self, g: &iteru::scene::Group, inner: &mut [Part]) {
        if g.role != Role::Node {
            return;
        }
        let Some(node) = g.id.as_ref().and_then(|id| self.nodes.get_mut(id)) else {
            return;
        };
        if std::mem::replace(&mut node.met, true) {
            return;
        }
        let at = node.frame;
        let host = inner.iter_mut().find_map(|p| match p {
            Part::Shape(s) if !matches!(s.form, Form::Line(_)) && s.mark.is_none() => {
                let (corner, (w, h)) = Part::Shape(s.clone()).area();
                let same = [corner.x - at.x, corner.y - at.y, w - at.w, h - at.h];
                same.iter().all(|d| d.abs() < 0.1).then_some(s)
            }
            _ => None,
        });
        if let Some(host) = host {
            host.mark = Some(node.mark);
        }
    }

    /// The connector between the two nodes of a line, if one takes nearly
    /// the way Iteru found.
    fn attached(&mut self, g: &iteru::scene::Group, way: &[PathItem]) -> Option<Glue> {
        let (from, to) = (g.from.as_ref()?, g.to.as_ref()?);
        if from == to {
            return None;
        }
        let nodes = [self.nodes.get(from)?, self.nodes.get(to)?];
        let key = (
            nodes[0].mark.min(nodes[1].mark),
            nodes[0].mark.max(nodes[1].mark),
        );
        // A second line between the same two would lie on the first.
        if self.joined.contains(&key) {
            return None;
        }
        let tips = [points_of(way).next()?, points_of(way).last()?];
        const SIDES: [Side; 4] = [Side::Top, Side::Right, Side::Bottom, Side::Left];
        let mut ends = Vec::with_capacity(2);
        for (n, tip) in nodes.iter().zip(tips) {
            let (side, at) = SIDES
                .into_iter()
                .zip(n.holds)
                .min_by(|a, b| far(a.1, tip).total_cmp(&far(b.1, tip)))?;
            // A line that runs to the middle of a node, as in a git graph,
            // does not end at its side.
            if far(n.frame.middle(), tip) <= far(at, tip) {
                return None;
            }
            ends.push((
                Anchor {
                    at,
                    side: Some(side),
                },
                (Hold::Mark(n.mark), side),
            ));
        }
        let [(a, from), (b, to)] = ends[..] else {
            return None;
        };
        let found = crate::glue::alike(a, b, way, STRAY * self.zoom)?;
        self.joined.insert(key);
        Some(Glue {
            ends: [Some(from), Some(to)],
            ..found
        })
    }

    fn group(&mut self, g: &iteru::scene::Group, out: &mut Vec<Part>) {
        if g.role == Role::Edge && self.edge(g, out) {
            return;
        }
        let link = g.link.as_ref().map(|to| Leads {
            to: to.clone(),
            tip: g
                .tooltip
                .as_ref()
                .map(|t| clean(t))
                .filter(|t| !t.is_empty()),
        });
        let mut inner = Vec::new();
        self.members(&g.items, link.as_ref(), &mut inner);
        self.known(g, &mut inner);
        if inner.len() > 1 && matches!(g.role, Role::Node | Role::Note) {
            let name = inner.iter().find_map(|p| match p {
                Part::Shape(s) => s.spec.name.clone(),
                _ => None,
            });
            out.push(together(inner, name));
        } else {
            out.append(&mut inner);
        }
    }

    /// A connection that is one line with at most an arrowhead at each end
    /// becomes a line with arrows, which holds on to both nodes if a
    /// connector of Word runs nearly as it does. Anything else is drawn as
    /// it is.
    fn edge(&mut self, g: &iteru::scene::Group, out: &mut Vec<Part>) -> bool {
        let mut way = None;
        let mut heads = Vec::new();
        for item in &g.items {
            let Item::Shape(s) = item else { return false };
            let items = self.items(&s.geom);
            let unfilled = s.fill.is_none_or(|c| c.a == 0);
            if s.stroke.is_some() && unfilled && is_open(&items) {
                if way.replace((items, s)).is_some() {
                    return false;
                }
            } else {
                heads.push(s);
            }
        }
        let Some((mut items, s)) = way.filter(|_| heads.len() <= 2) else {
            return false;
        };
        let mut tips = [None; 2];
        for head in heads {
            match self.arrow(head, &items) {
                Some((end, tip)) if tips[end].is_none() => tips[end] = Some(tip),
                _ => return false,
            }
        }
        // The line goes on to the tip of the arrow, which Word draws there.
        if let (Some(tip), Some(PathItem::Move(p))) = (tips[0], items.first().copied()) {
            items[0] = PathItem::Move(tip);
            items.insert(1, PathItem::Line(p));
        }
        if let Some(tip) = tips[1] {
            items.push(PathItem::Line(tip));
        }
        let end = |tip: Option<Point>| {
            LineEnd(if tip.is_some() {
                Tip::Triangle
            } else {
                Tip::None
            })
        };
        let opacity = s.stroke.as_ref().map_or(255, |l| l.paint.a);
        let spec = ShapeSpec {
            stroke: self.stroke(s.stroke.as_ref()),
            start: end(tips[0]),
            end: end(tips[1]),
            opacity: (opacity < 255).then(|| f64::from(opacity) / 255.0),
            ..empty_spec()
        };
        let glue = self.attached(g, &items).map(Box::new);
        let items = glue.as_ref().map_or(items, |g| g.way());
        out.push(Part::Shape(Box::new(Shape {
            glue,
            ..line(items, spec)
        })));
        true
    }

    /// If a shape is a plain arrowhead at an end of a line: which end, and
    /// where its tip is.
    fn arrow(&self, s: &iteru::scene::Shape, way: &[PathItem]) -> Option<(usize, Point)> {
        let Geom::Polygon { points } = &s.geom else {
            return None;
        };
        let fill = s.fill?;
        if points.len() != 3 || s.stroke.as_ref().is_some_and(|l| l.paint != fill) {
            return None;
        }
        let corners: Vec<Point> = points.iter().map(|p| self.at(*p)).collect();
        let middle = Point::new(
            corners.iter().map(|p| p.x).sum::<f64>() / 3.0,
            corners.iter().map(|p| p.y).sum::<f64>() / 3.0,
        );
        let points: Vec<Point> = points_of(way).collect();
        let (first, last) = (*points.first()?, *points.last()?);
        let (end, at, inner) = if far(middle, first) < far(middle, last) {
            (0, first, *points.iter().find(|p| far(**p, first) > 0.01)?)
        } else {
            (
                1,
                last,
                *points.iter().rev().find(|p| far(**p, last) > 0.01)?,
            )
        };
        // The tip is the corner furthest along the way of the line.
        let (dx, dy) = (at.x - inner.x, at.y - inner.y);
        let along = |p: &Point| p.x * dx + p.y * dy;
        let tip = corners
            .into_iter()
            .max_by(|a, b| along(a).total_cmp(&along(b)))?;
        (far(tip, at) < TEXT * self.zoom).then_some((end, tip))
    }
}

/// Something filled that text may lie on.
struct Ground {
    frame: Frame,
    /// Its corners, unless it fills its box.
    outline: Vec<Point>,
    color: Rgb,
}

impl Ground {
    /// Whether a point lies on it: a ray from it crosses the outline an odd
    /// number of times.
    fn holds(&self, p: Point) -> bool {
        let f = self.frame;
        let inside = f.x <= p.x && p.x <= f.x + f.w && f.y <= p.y && p.y <= f.y + f.h;
        if !inside || self.outline.is_empty() {
            return inside;
        }
        let n = self.outline.len();
        let crossed = (0..n).filter(|i| {
            let (a, b) = (self.outline[*i], self.outline[(i + 1) % n]);
            (a.y > p.y) != (b.y > p.y) && p.x < a.x + (b.x - a.x) * (p.y - a.y) / (b.y - a.y)
        });
        crossed.count() % 2 == 1
    }
}

/// The corners of an outline, with its curves cut into pieces.
fn corners_of(items: &[PathItem]) -> Vec<Point> {
    let mut out: Vec<Point> = Vec::new();
    for item in items {
        match *item {
            PathItem::Move(p) | PathItem::Line(p) => out.push(p),
            PathItem::Cubic(a, b, c) => {
                let from = out.last().copied().unwrap_or(a);
                for i in 1..=6 {
                    let t = f64::from(i) / 6.0;
                    let (p, q, r) = (between(from, a, t), between(a, b, t), between(b, c, t));
                    out.push(between(between(p, q, t), between(q, r, t), t));
                }
            }
            PathItem::Close => {}
        }
    }
    out
}

/// Where a thing in a diagram leads.
struct Leads {
    to: String,
    tip: Option<String>,
}

/// Text without signs a Word file cannot hold.
fn clean(text: &str) -> String {
    text.chars()
        .map(|c| match c {
            '\n' | '\r' | '\t' => ' ',
            c => c,
        })
        .filter(|c| crate::xml::is_xml_char(*c))
        .collect()
}

/// What all shapes of a diagram have in common.
fn empty_spec() -> ShapeSpec {
    ShapeSpec {
        inset: Some(Sides::default()),
        valign: Some(VAlign::Horizon),
        // Without text it only belongs to the whole.
        decorative: true,
        ..ShapeSpec::default()
    }
}

/// A shape that Word knows by name, in its box.
fn boxed(name: &'static str, spec: ShapeSpec, frame: Frame) -> Made {
    let spec = ShapeSpec {
        width: fixed(frame.w.max(0.05)),
        height: fixed(frame.h.max(0.05)),
        place: standing(frame.x, frame.y),
        ..spec
    };
    Made {
        shape: Shape {
            tag: "shape",
            spec,
            form: Form::Preset(name),
            glue: None,
            tilt: None,
            mirror: false,
            flow: crate::shape::TextFlow::default(),
            mark: None,
            in_line: None,
        },
        frame,
    }
}

/// A line along a way.
fn line(items: Vec<PathItem>, spec: ShapeSpec) -> Shape {
    Shape {
        tag: "line",
        spec,
        form: Form::Line(Some(items)),
        glue: None,
        tilt: None,
        mirror: false,
        flow: crate::shape::TextFlow::default(),
        mark: None,
        in_line: None,
    }
}

/// An outline of its own, or the shape Word has for it.
fn outlined(items: Vec<PathItem>, spec: ShapeSpec) -> Option<Made> {
    let frame = Frame::around(points_of(&items))?;
    if is_open(&items) && spec.fill == Some(Fill::None) {
        let spec = ShapeSpec { fill: None, ..spec };
        return Some(Made {
            shape: line(items, spec),
            frame,
        });
    }
    let corners: Vec<Point> = points_of(&items).collect();
    let m = frame.middle();
    let tops = [
        Point::new(m.x, frame.y),
        Point::new(frame.x + frame.w, m.y),
        Point::new(m.x, frame.y + frame.h),
        Point::new(frame.x, m.y),
    ];
    let spec = ShapeSpec {
        fill_rule: crate::shape::FillRule::EvenOdd,
        ..spec
    };
    let straight = !items.iter().any(|i| matches!(i, PathItem::Cubic(..)));
    if straight
        && corners.len() == 4
        && tops
            .iter()
            .all(|t| corners.iter().any(|c| far(*t, *c) < 0.5))
    {
        return Some(boxed("diamond", spec, frame));
    }
    Some(Made {
        shape: Shape {
            tag: "shape",
            spec,
            form: Form::Outline(items, Point::new(frame.x, frame.y), (frame.w, frame.h)),
            glue: None,
            tilt: None,
            mirror: false,
            flow: crate::shape::TextFlow::default(),
            mark: None,
            in_line: None,
        },
        frame,
    })
}

impl Made {
    /// Word lets text into a round or a slanted shape only as far as a box
    /// inside it reaches, and cuts off the rest. Where the text needs more,
    /// the shape is drawn as an outline, which takes text everywhere.
    fn make_room(&mut self, width: f64, height: f64) {
        let Form::Preset(name) = self.shape.form else {
            return;
        };
        let Frame { x, y, w, h } = self.frame;
        let (inner, rx, ry) = match name {
            "ellipse" => ((w * 0.7, h * 0.7), w / 2.0, h / 2.0),
            "diamond" => ((w * 0.5, h * 0.5), 0.0, 0.0),
            "roundRect" => {
                let r = self.shape.spec.radius.map_or(0.0, |r| r.0.0);
                let r = r.min(w / 2.0).min(h / 2.0);
                ((w - r * 0.6, h - r * 0.6), r, r)
            }
            _ => return,
        };
        if width * 1.04 <= inner.0 && height <= inner.1 {
            return;
        }
        let p = Point::new;
        let items = if name == "diamond" {
            vec![
                PathItem::Move(p(x + w / 2.0, y)),
                PathItem::Line(p(x + w, y + h / 2.0)),
                PathItem::Line(p(x + w / 2.0, y + h)),
                PathItem::Line(p(x, y + h / 2.0)),
                PathItem::Close,
            ]
        } else {
            // A quarter of a circle as one curve: how far its ends pull.
            let (kx, ky) = (rx * 0.447_715, ry * 0.447_715);
            let (r, b) = (x + w, y + h);
            vec![
                PathItem::Move(p(x + rx, y)),
                PathItem::Line(p(r - rx, y)),
                PathItem::Cubic(p(r - kx, y), p(r, y + ky), p(r, y + ry)),
                PathItem::Line(p(r, b - ry)),
                PathItem::Cubic(p(r, b - ky), p(r - kx, b), p(r - rx, b)),
                PathItem::Line(p(x + rx, b)),
                PathItem::Cubic(p(x + kx, b), p(x, b - ky), p(x, b - ry)),
                PathItem::Line(p(x, y + ry)),
                PathItem::Cubic(p(x, y + ky), p(x + kx, y), p(x + rx, y)),
                PathItem::Close,
            ]
        };
        self.shape.spec.radius = None;
        self.shape.form = Form::Outline(items, p(x, y), (w, h));
    }

    fn part(self) -> Part {
        Part::Shape(Box::new(self.shape))
    }
}

/// Parts that move as one.
fn together(parts: Vec<Part>, name: Option<String>) -> Part {
    let frame = Frame::around(parts.iter().flat_map(|p| {
        let (at, (w, h)) = p.area();
        [at, Point::new(at.x + w, at.y + h)]
    }));
    let frame = frame.unwrap_or(Frame {
        x: 0.0,
        y: 0.0,
        w: 1.0,
        h: 1.0,
    });
    Part::Group(Box::new(Group {
        stands_for: None,
        spec: GroupSpec {
            elements: Parts(parts),
            name,
            place: standing(frame.x, frame.y),
            ..GroupSpec::default()
        },
        area: (Point::new(frame.x, frame.y), (frame.w, frame.h)),
    }))
}

/// A drawing as a group of shapes, in points as it is. `letters` are the
/// colours of text that stay whatever they stand on.
pub(crate) fn drawn(
    scene: &Scene,
    theme: &Theme,
    letters: &BTreeSet<Rgb>,
    spec: GroupSpec,
) -> Group {
    let mut drawing = Drawing {
        theme,
        named: letters,
        grounds: Vec::new(),
        steps: 5_000_000,
        zoom: 1.0,
        // It was measured for this font.
        squeeze: 1.0,
        colors: &Palette::default(),
        nodes: BTreeMap::new(),
        joined: BTreeSet::new(),
    };
    // What keeps the size of the whole where the drawing does not fill it.
    let whole = Frame {
        x: 0.0,
        y: 0.0,
        w: scene.width,
        h: scene.height,
    };
    let clear = ShapeSpec {
        fill: Some(Fill::None),
        stroke: Stroke::None,
        ..empty_spec()
    };
    let mut parts = vec![boxed("rect", clear, whole).part()];
    drawing.scout(&scene.items);
    drawing.members(&scene.items, None, &mut parts);
    Group {
        stands_for: None,
        spec: GroupSpec {
            elements: Parts(parts),
            ..spec
        },
        area: (Point::ZERO, (scene.width, scene.height)),
    }
}

impl Diagram {
    /// The diagram as a group of shapes. `room` is the width and the height
    /// there is and `size` the size of the text around, in points; `font` is
    /// the font of the document, and `ground` the colour the diagram stands on.
    pub(crate) fn shapes(
        &self,
        theme: &Theme,
        room: (f64, f64),
        size: f64,
        font: &str,
        ground: Option<Color>,
    ) -> Option<Group> {
        let drawn = self.held.drawn.get();
        debug_assert!(drawn.is_some(), "a diagram was never drawn");
        let (scene, colors) = drawn?;
        let spec = &self.spec;
        let width = match spec.width {
            Some(Width::Fixed(l)) => Some(l.0),
            Some(Width::Ratio(r)) => Some(room.0 * r),
            _ => None,
        };
        let by = |wanted: f64, own: f64| wanted / own.max(1.0);
        let zoom = match (width, spec.height.map(|h| h.0.0)) {
            (None, None) => zoom(scene, size, room.0, room.1),
            // The other side does not leave the page.
            (Some(w), None) => by(w, scene.width).min(by(room.1, scene.height)),
            (None, Some(h)) => by(h, scene.height).min(by(room.0, scene.width)),
            (Some(w), Some(h)) => by(w, scene.width).min(by(h, scene.height)),
        };
        // Word draws nothing larger than this.
        let zoom = zoom.min(crate::shape::MAX_SIDE / scene.width.max(scene.height).max(1.0));
        if !(zoom.is_finite() && zoom > 0.0) {
            return None;
        }
        let mut drawing = Drawing {
            theme,
            named: &self.held.named,
            grounds: Vec::new(),
            steps: 5_000_000,
            zoom,
            squeeze: (1.0 / breadth(font)).min(1.0),
            colors,
            nodes: BTreeMap::new(),
            joined: BTreeSet::new(),
        };
        let (w, h) = (scene.width * zoom, scene.height * zoom);
        let mut parts = Vec::new();
        // A diagram with a theme of its own brings its background along:
        // its colours were chosen for that.
        let own = scene.background.filter(|c| c.a > 0);
        let own = own
            .map(|c| (colors.find(c), colors.shown(c, theme)))
            .filter(|(c, _)| ![Color::Theme(1), Color::Rgb(255, 255, 255)].contains(c));
        // So does one that stands on a colour its letters cannot be read on.
        let dark = ground.is_some_and(|g| {
            let g = match g {
                Color::Rgb(r, g, b) => [r, g, b],
                Color::Theme(i) => rgb_of(theme, i),
                Color::Auto => return false,
            };
            contrast(rgb_of(theme, 0), g) < 4.5
        });
        let panel = own.or_else(|| dark.then(|| (Color::Theme(1), rgb_of(theme, 1))));
        if let Some((color, rgb)) = panel {
            let spec = ShapeSpec {
                fill: Some(Fill::Color(color)),
                stroke: Stroke::None,
                name: Some("Background".into()),
                ..empty_spec()
            };
            let all = Frame {
                x: 0.0,
                y: 0.0,
                w,
                h,
            };
            parts.push(boxed("rect", spec, all).part());
            drawing.grounds.push(Ground {
                frame: all,
                outline: Vec::new(),
                color: rgb,
            });
        }
        drawing.scout(&scene.items);
        drawing.members(&scene.items, None, &mut parts);
        let said: Vec<&str> = [&scene.title, &scene.description]
            .into_iter()
            .flatten()
            .map(|t| t.trim())
            .filter(|t| !t.is_empty())
            .collect();
        let alt = spec
            .alt
            .clone()
            .or_else(|| (!said.is_empty()).then(|| clean(&said.join(". "))));
        Some(Group {
            stands_for: None,
            spec: GroupSpec {
                elements: Parts(parts),
                name: spec.name.clone(),
                alt: alt.filter(|_| !spec.decorative),
                decorative: spec.decorative,
                place: spec.place.clone(),
                ..GroupSpec::default()
            },
            area: (Point::ZERO, (w, h)),
        })
    }
}
