//! Content that is placed, moved, turned, scaled, slanted, hidden, blacked
//! out, or made to fit. Word knows none of these by name. They become
//! drawings, floating tables, or plain content with other sizes.

use std::collections::BTreeMap;

use serde_json::{Map, Value, json};

use crate::arrange::Afloat;
use crate::curve::Point;
use crate::decode::{Cx, Decode, Defs, Object, SizeFrom, decode_map, describe};
use crate::model::{Block, Content, Floating, Inl, Inline, Par, TextProps};
use crate::rough::{self, Rough};
use crate::shape::{Group, GroupSpec, Lines, Part, Parts, Tilt};
use crate::values::{Color, Length, Size, Width};
use crate::{keyword, object};

/// The elements and what they are.
pub(crate) const ELEMENTS: &[(&str, &str)] = &[
    (
        "place",
        "Content placed over the page without taking up room.",
    ),
    (
        "move",
        "Content drawn a little away from its place, which it keeps.",
    ),
    ("rotate", "Content turned by an angle."),
    ("scale", "Content made larger or smaller."),
    ("skew", "Content slanted along one or both axes."),
    ("hide", "Content that keeps its room but is not there."),
    ("redact", "Something blacked out, which is not in the file."),
    ("fit", "Content made smaller until it fits."),
    ("choose", "The first of several versions that fits."),
    (
        "flush",
        "Placed content comes before what follows. In Word it always does.",
    ),
];

/// Whether an element belongs here.
pub(crate) fn is_moved(tag: &str) -> bool {
    ELEMENTS.iter().any(|(t, _)| *t == tag)
}

/// An angle in degrees, clockwise.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Angle(pub f64);

impl Decode for Angle {
    fn decode(v: &Value, cx: &mut Cx) -> Option<Self> {
        let of = |s: &str, by: f64| s.trim().parse::<f64>().ok().map(|v| v * by);
        let degrees = match v {
            Value::Number(n) => n.as_f64(),
            Value::String(s) => {
                let s = s.trim();
                if let Some(s) = s.strip_suffix("deg") {
                    of(s, 1.0)
                } else if let Some(s) = s.strip_suffix("rad") {
                    of(s, 1f64.to_degrees())
                } else if let Some(s) = s.strip_suffix("turn") {
                    of(s, 360.0)
                } else {
                    of(s, 1.0)
                }
            }
            _ => None,
        };
        match degrees {
            Some(d) if d.is_finite() && d.abs() <= 1.0e6 => Some(Self(d % 360.0)),
            _ => {
                cx.error_hint(
                    format!("expected an angle, found {}", describe(v)),
                    "write degrees as a number, or a string such as \"90deg\", \"1.5rad\" or \"0.25turn\"",
                );
                None
            }
        }
    }

    fn schema(defs: &mut Defs) -> Value {
        defs.named("Angle", |_| {
            json!({
                "description": "An angle, clockwise: a number of degrees, or a string such as \"90deg\", \"1.5rad\" or \"0.25turn\".",
                "anyOf": [{ "type": "number" }, { "type": "string" }]
            })
        })
    }
}

/// A place by words: across and down, each from 0 to 1.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Spot {
    /// Across.
    pub x: Option<f64>,
    /// Down.
    pub y: Option<f64>,
}

impl Decode for Spot {
    fn decode(v: &Value, cx: &mut Cx) -> Option<Self> {
        let mut out = Self::default();
        let mut ok = v.is_string();
        let text = v.as_str().unwrap_or_default().to_ascii_lowercase();
        let words: Vec<&str> = text
            .split(|c: char| c.is_whitespace() || matches!(c, '+' | '-' | '_'))
            .filter(|w| !w.is_empty())
            .collect();
        for word in &words {
            let (side, at) = match *word {
                "left" | "start" => (&mut out.x, 0.0),
                "right" | "end" => (&mut out.x, 1.0),
                "center" | "centre" => (&mut out.x, 0.5),
                "top" => (&mut out.y, 0.0),
                "bottom" => (&mut out.y, 1.0),
                "middle" | "horizon" => (&mut out.y, 0.5),
                _ => {
                    ok = false;
                    continue;
                }
            };
            ok &= side.replace(at).is_none();
        }
        if !ok || words.is_empty() {
            cx.error_hint(
                format!("expected a place, found {}", describe(v)),
                "write for example \"top right\", \"bottom\" or \"center middle\"",
            );
            return None;
        }
        Some(out)
    }

    fn schema(defs: &mut Defs) -> Value {
        defs.named("Spot", |_| {
            json!({
                "description": "A place by words: one or both of left, center, right and top, middle, bottom, such as \"top right\".",
                "type": "string"
            })
        })
    }
}

/// A factor such as "150%", or a length to reach.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Factor {
    /// A share of the own size.
    Times(f64),
    /// A length in points.
    To(f64),
}

impl Decode for Factor {
    fn decode(v: &Value, cx: &mut Cx) -> Option<Self> {
        let out = match v {
            Value::String(s) if s.trim().ends_with('%') => {
                let n = s.trim().trim_end_matches('%').trim().parse::<f64>().ok();
                n.map(|n| Self::Times(n / 100.0))
            }
            _ => return Length::decode(v, cx).map(|l| Self::To(l.0)),
        };
        match out {
            Some(Self::Times(f)) if (0.01..=100.0).contains(&f.abs()) => out,
            _ => {
                cx.error_hint(
                    "a factor is 1% to 10000%",
                    "write for example \"150%\", or a length to reach such as \"4cm\"",
                );
                None
            }
        }
    }

    fn schema(defs: &mut Defs) -> Value {
        defs.named("Factor", |_| {
            json!({
                "description": "A factor such as \"150%\", or a length to reach such as \"4cm\". Negative values mirror.",
                "anyOf": [{ "type": "number" }, { "type": "string" }]
            })
        })
    }
}

keyword! {
    /// What placed content that floats spans.
    pub enum Scope {
        /// The column of text it stands in.
        Column = "column" | "parent",
        /// The page with all its columns.
        Page = "page",
    }
}

object! {
    /// Content placed over the page without taking up room. What follows stands as if it were not there.
    pub struct Place {
        /// What is placed.
        pub content: Content,
        /// Where it stands between the margins of the page. With a vertical part such as "bottom right" it is placed on the page as a whole; without one at the height where the text has come to.
        pub align: Option<Spot>,
        /// How far it is moved to the right.
        pub dx: Option<Length>,
        /// How far it is moved down.
        pub dy: Option<Length>,
        /// Whether the text makes room for it: it stands at the top or bottom of the page, whichever `align` names.
        pub float: bool,
        /// Whether floating content spans its column or the page with all its columns.
        pub scope: Scope,
        /// The space between floating content and the text, 1.5em by default.
        pub clearance: Option<Size>,
        /// Whether it lies behind the text.
        pub behind: bool,
    }
    flatten(props: TextProps)
}

object! {
    /// Content drawn away from its place, which it keeps.
    pub struct Move {
        /// What is moved.
        pub content: Content,
        /// How far to the right.
        pub dx: Option<Length>,
        /// How far down.
        pub dy: Option<Length>,
    }
    flatten(props: TextProps)
}

object! {
    /// Content turned around a point.
    pub struct Rotate {
        /// What is turned.
        pub content: Content,
        /// The angle; positive turns clockwise.
        pub angle: Angle,
        /// The point that stays in place: the centre by default, or for example "top left".
        pub origin: Option<Spot>,
        /// Whether the turned content takes the room it covers. By default it keeps the room it would have unturned.
        pub reflow: bool,
    }
    flatten(props: TextProps)
}

object! {
    /// Content made larger or smaller.
    pub struct Scale {
        /// What is scaled.
        pub content: Content,
        /// The horizontal scale such as "150%", or the width to reach, such as "4cm". Negative values mirror. By default the same as y.
        pub x: Option<Factor>,
        /// The vertical scale such as "150%", or the height to reach. By default the same as x.
        pub y: Option<Factor>,
        /// The point that stays in place: the centre by default.
        pub origin: Option<Spot>,
        /// Whether the scaled content takes the room it covers.
        pub reflow: bool,
    }
    flatten(props: TextProps)
}

object! {
    /// Content slanted along one or both axes.
    pub struct Skew {
        /// What is slanted.
        pub content: Content,
        /// The horizontal angle.
        pub ax: Angle,
        /// The vertical angle.
        pub ay: Angle,
        /// The point that stays in place: the centre by default.
        pub origin: Option<Spot>,
        /// Whether the slanted content takes the room it covers.
        pub reflow: bool,
    }
    flatten(props: TextProps)
}

object! {
    /// Content that keeps its room but is not shown. It is not written to the file at all.
    pub struct Hide {
        /// What is hidden.
        pub content: Content,
    }
    flatten(props: TextProps)
}

object! {
    /// Something blacked out. What is hidden is dropped before anything is written, so it is nowhere in the file.
    pub struct Redact {
        /// The words that are blacked out.
        pub text: Option<Inline>,
        /// Whole blocks that are blacked out, instead of text.
        pub content: Option<Content>,
        /// Why, shown on the bar, such as a section of a law.
        pub reason: Option<String>,
        /// How long the bar is, in words. By default it grows with the text in coarse steps, so that its length does not give the words away.
        pub words: Option<u32>,
        /// The height of the box that takes the place of blocks. By default 4cm.
        pub height: Option<Size>,
        /// The colour of the bar. Black by default.
        pub fill: Option<Color>,
        /// Whether to show what is hidden after all, for the copy of those who may read it.
        pub shown: bool,
    }
    flatten(props: TextProps)
}

object! {
    /// Content made smaller until it fits, as far as that can be told without Word.
    pub struct Fit {
        /// What has to fit.
        pub content: Content,
        /// The width it may take. By default all there is.
        pub width: Option<Width>,
        /// The height it may take. By default that between the margins of the page.
        pub height: Option<Width>,
        /// Whether smaller content is made larger to fill the room.
        pub grow: bool,
    }
    flatten(props: TextProps)
}

object! {
    /// The first of several versions that fits the room there is, as far as that can be told without Word.
    pub struct Choose {
        /// The versions, the one wanted most first. The last is taken if none fits.
        pub options: Vec<Content>,
        /// The width there has to be room for. By default all there is.
        pub width: Option<Width>,
        /// The height there has to be room for. By default that between the margins of the page.
        pub height: Option<Width>,
    }
    flatten(props: TextProps)
}

object! {
    /// Placed content comes before what follows.
    pub struct Flush {
    }
}

/// The schema of one of the elements.
pub(crate) fn schema_of(tag: &str, defs: &mut Defs) -> Value {
    match tag {
        "place" => Place::schema(defs),
        "move" => Move::schema(defs),
        "rotate" => Rotate::schema(defs),
        "scale" => Scale::schema(defs),
        "skew" => Skew::schema(defs),
        "hide" => Hide::schema(defs),
        "redact" => Redact::schema(defs),
        "fit" => Fit::schema(defs),
        "choose" => Choose::schema(defs),
        _ => Flush::schema(defs),
    }
}

/// What an element becomes.
pub(crate) enum Made {
    Block(Box<Block>),
    Inline(Box<Inl>),
    /// Nothing at all.
    Nothing,
}

impl Made {
    fn block(b: Block) -> Self {
        Self::Block(Box::new(b))
    }

    fn inline(n: Inl) -> Self {
        Self::Inline(Box::new(n))
    }
}

/// The sizes of the pictures that content names.
#[derive(Default)]
struct Sizes(BTreeMap<String, (f64, f64)>);

impl Sizes {
    fn of(v: &Value, cx: &mut Cx) -> Self {
        fn walk(v: &Value, out: &mut Sizes, cx: &mut Cx, deep: usize) {
            if deep > 64 {
                return;
            }
            match v {
                Value::Array(a) => a.iter().for_each(|v| walk(v, out, cx, deep + 1)),
                Value::Object(m) => {
                    if let Some(Value::String(src)) = m.get("src").or_else(|| m.get("source"))
                        && let page = m.get("page").and_then(Value::as_u64)
                        && let name = crate::model::page_of(
                            src,
                            page.map(|p| u32::try_from(p).unwrap_or(u32::MAX)),
                        )
                        && !out.0.contains_key(src)
                        && let Ok((_, info)) =
                            crate::model::look_up_picture(&name, &mut cx.pictures, false)
                    {
                        out.0.insert(src.clone(), info.size_pt());
                    }
                    m.values().for_each(|v| walk(v, out, cx, deep + 1));
                }
                _ => {}
            }
        }
        let mut out = Self::default();
        walk(v, &mut out, cx, 0);
        out
    }

    fn get(&self, src: &str) -> Option<(f64, f64)> {
        self.0.get(src).copied()
    }
}

/// Content as a list of blocks.
fn children(map: &Map<String, Value>) -> Vec<Value> {
    match map.get("content").or_else(|| map.get("text")) {
        Some(Value::Array(a)) => a.clone(),
        Some(v) => vec![v.clone()],
        None => Vec::new(),
    }
}

fn tag_of(m: &Map<String, Value>) -> String {
    crate::model::usual_tag(m)
}

/// What a box does nothing but hold, if it is one of the elements here.
pub(crate) fn alone(map: &Map<String, Value>) -> Option<&Map<String, Value>> {
    if map.keys().any(|k| k != "type" && k != "content") {
        return None;
    }
    let only = match map.get("content")? {
        Value::Array(a) if a.len() == 1 => a.first()?,
        v => v,
    };
    only.as_object()
        .filter(|m| is_moved(&tag_of(m)) && tag_of(m) != "place")
}

/// The only thing content holds, if that is drawn.
fn drawn_alone(all: &[Value]) -> Option<&Map<String, Value>> {
    match all {
        [Value::Object(m)] if crate::shape::is_drawn(&tag_of(m)) || tag_of(m) == "image" => Some(m),
        _ => None,
    }
}

/// The only thing content holds, if that becomes a drawing here.
fn moved_alone(all: &[Value]) -> Option<&Map<String, Value>> {
    match all {
        [Value::Object(m)]
            if matches!(tag_of(m).as_str(), "move" | "rotate" | "scale" | "skew") =>
        {
            Some(m)
        }
        _ => None,
    }
}

/// Whether content is one thing that is drawn and no text.
fn is_drawing(all: &[Value]) -> bool {
    drawn_alone(all).is_some() || moved_alone(all).is_some()
}

/// Shares of the width and the height, as lengths: a drawing in another has
/// no column it could take them of.
fn no_shares(all: &mut [Value], room: (f64, f64)) {
    let [Value::Object(m)] = all else { return };
    for (key, of) in [("width", room.0), ("height", room.1), ("length", room.0)] {
        if let Some(Value::String(s)) = m.get(key)
            && s.trim().ends_with('%')
            && let Some(v) = rough::length(&m[key], 11.0, Some(of))
        {
            m.insert(key.into(), json!(v));
        }
    }
    if tag_of(m) == "line" && !m.contains_key("length") && !rough::has_end(m) {
        m.insert("length".into(), json!(room.0));
    }
}

/// The height a shape needs for its words, where it has none: in a group it
/// does not fit itself to them.
fn with_height(all: &mut [Value], em: f64, rough: &Rough) {
    let [Value::Object(m)] = all else { return };
    if !matches!(tag_of(m).as_str(), "rect" | "textbox" | "ellipse" | "shape")
        || !m.contains_key("content")
    {
        return;
    }
    let none = |v: Option<&Value>| v.is_none_or(|v| v.is_null() || v.as_str() == Some("auto"));
    if none(m.get("width")) {
        m.insert("width".into(), json!(rough.room));
    }
    if none(m.get("height")) {
        let (_, high) = rough.drawn(m, em, Some(rough.room));
        m.insert(
            "height".into(),
            json!(high.clamp(20.0, crate::shape::MAX_SIDE)),
        );
    }
}

/// How large a drawing is, which is told by reading it once.
fn natural(all: &[Value], whole: bool, cx: &mut Cx) -> Option<(f64, f64)> {
    let size = cx.trial(|cx| read_body(all, whole, cx, (1.0, 1.0)).map(|b| b.size));
    // What is wrong with it is said now.
    size.or_else(|| read_body(all, whole, cx, (1.0, 1.0)).map(|b| b.size))
}

/// A width and a height.
type Extent = (f64, f64);

/// What is drawn, and the room it takes before anything is done to it.
struct Body {
    part: Part,
    size: (f64, f64),
}

/// Reads the content of an element as something drawn. A problem in it has
/// the place it stands at.
fn read_body(all: &[Value], whole: bool, cx: &mut Cx, sizes: (f64, f64)) -> Option<Body> {
    let before = cx.problem_count();
    if cx.in_group >= crate::shape::MAX_GROUP_DEPTH {
        cx.error(
            format!(
                "drawings lie in each other up to {} deep",
                crate::shape::MAX_GROUP_DEPTH
            ),
            None,
        );
        return None;
    }
    let part = {
        cx.in_group += 1;
        let part = match drawn_alone(all).or(moved_alone(all)) {
            Some(m) => cx.key("content", |cx| {
                if whole {
                    cx.index(0, |cx| one_part(m, cx))
                } else {
                    one_part(m, cx)
                }
            }),
            None => {
                let mut room = Map::new();
                let pt = |v: f64| json!(format!("{v:.3}pt"));
                room.insert("type".into(), json!("textbox"));
                room.insert("width".into(), pt(sizes.0));
                room.insert("height".into(), pt(sizes.1));
                room.insert("inset".into(), json!(0));
                room.insert("fill".into(), json!("none"));
                room.insert("stroke".into(), json!("none"));
                room.insert("valign".into(), json!("top"));
                let content = match all {
                    [one] if !whole => one.clone(),
                    all => Value::Array(all.to_vec()),
                };
                room.insert("content".into(), content);
                let listed = crate::adapt::in_style(cx).then(|| crate::adapt::plain_size(cx));
                cx.box_plain = listed;
                let part = crate::shape::decode_part(&room, cx);
                cx.box_plain = None;
                part
            }
        };
        cx.in_group -= 1;
        part
    }?;
    if cx.problem_count() > before {
        return None;
    }
    let size = part.area().1;
    let mut part = part;
    if !is_drawing(all)
        && let Part::Shape(s) = &mut part
    {
        s.flow.loose = true;
    }
    Some(Body { part, size })
}

/// One drawing, also one that was moved itself.
fn one_part(m: &Map<String, Value>, cx: &mut Cx) -> Option<Part> {
    let tag = tag_of(m);
    if !is_moved(&tag) {
        return crate::shape::decode_part(m, cx);
    }
    let around = std::mem::replace(&mut cx.as_drawing, true);
    let made = cx.nested(|cx| crate::adapt::around(&tag, m, cx, |cx| decode(&tag, m, cx, false)));
    cx.as_drawing = around;
    match made? {
        Made::Block(b) => match *b {
            Block::Par(p) => match p.text.0.into_iter().next() {
                Some(Inl::Group(g)) => Some(Part::Group(g)),
                Some(Inl::Shape(s)) => Some(Part::Shape(s)),
                _ => None,
            },
            _ => None,
        },
        _ => None,
    }
}

/// The words of content, and what is said of the pictures in it.
fn spoken_in(content: &Content) -> String {
    fn line(text: &Inline, out: &mut Vec<String>) {
        for n in &text.0 {
            match n {
                Inl::Image(p) => out.extend(p.image.alt.clone()),
                Inl::Span(s) => line(&s.text, out),
                n => out.push(Inline(vec![n.clone()]).plain()),
            }
        }
    }
    fn blocks(content: &Content, out: &mut Vec<String>, deep: usize) {
        for b in &content.0 {
            match b {
                Block::Par(p) => line(&p.text, out),
                Block::Heading(h) => line(&h.text, out),
                Block::Table(t) if deep < 16 => {
                    for row in &t.rows {
                        row.0
                            .cells
                            .iter()
                            .for_each(|c| blocks(&c.0.content, out, deep + 1));
                    }
                }
                Block::List(l) if deep < 16 => {
                    l.items.iter().for_each(|i| blocks(i, out, deep + 1));
                }
                Block::Enum(l) if deep < 16 => {
                    l.items.iter().for_each(|i| blocks(i, out, deep + 1));
                }
                _ => {}
            }
        }
    }
    let mut out = Vec::new();
    blocks(content, &mut out, 0);
    let words = out.join(" ");
    words.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// What a drawing says to those who cannot see it.
fn description(part: &Part) -> Option<String> {
    let cut = |s: String| s.chars().take(250).collect::<String>();
    match part {
        Part::Shape(s) if s.tag == "textbox" => Some(cut(spoken_in(&s.spec.content))),
        Part::Shape(s) => s.spec.alt.clone(),
        Part::Picture(p) => p.image.alt.clone(),
        Part::Group(g) => g.spec.alt.clone(),
    }
    .filter(|s| !s.trim().is_empty())
}

/// Takes the description from a drawing in another that has it now.
fn hush(part: &mut Part) {
    match part {
        Part::Shape(s) if s.tag != "textbox" => (s.spec.alt, s.spec.decorative) = (None, true),
        Part::Shape(_) => {}
        Part::Picture(p) => (p.image.alt, p.image.decorative) = (None, true),
        Part::Group(g) => (g.spec.alt, g.spec.decorative) = (None, true),
    }
}

/// A drawing in the place of content: what is drawn at `at`, in a room of a
/// size, whatever reaches beyond it. `em` is the size of the text if it
/// stands in a line.
fn drawing(
    mut part: Part,
    at: Point,
    room: (f64, f64),
    em: Option<f64>,
    cx: &mut Cx,
) -> Option<Made> {
    let room = (room.0.max(1.0), room.1.max(1.0));
    part.put(at);
    let words = matches!(&part, Part::Shape(s) if s.tag == "textbox");
    let (_, (w, h)) = part.area();
    let inside = at.x > -0.5 && at.y > -0.5 && at.x + w < room.0 + 0.5 && at.y + h < room.1 + 0.5;
    // Some programs bring a group to the size of what is in it: the room is
    // there as a shape that is not seen. Words that reach beyond it would be
    // cut off there; without that shape they stand in their old place.
    let empty = json!({
        "type": "rect", "width": room.0, "height": room.1,
        "fill": "none", "stroke": "none", "decorative": true,
    });
    let alt = description(&part);
    if alt.is_some() {
        hush(&mut part);
    }
    let mut parts = Vec::new();
    if inside || !words {
        cx.in_group += 1;
        parts.extend(crate::shape::decode_part(empty.as_object()?, cx));
        cx.in_group -= 1;
    }
    parts.push(part);
    let inl = Inl::Group(Box::new(Group {
        spec: GroupSpec {
            elements: Parts(parts),
            decorative: alt.is_none(),
            alt,
            ..GroupSpec::default()
        },
        area: (Point::ZERO, room),
        // A drawing stands on the line; words reach below it.
        stands_for: Some(em.filter(|_| words).map_or(0.0, |em| 0.45 * em)),
    }));
    Some(alone_in(inl, em.is_some()))
}

/// What is drawn, as a paragraph of its own or in the line.
fn alone_in(n: Inl, inline: bool) -> Made {
    if inline {
        return Made::inline(n);
    }
    Made::block(Block::Par(Par {
        text: Inline(vec![n]),
        par: Floating::default().paragraph(None, None, None),
        ..Par::default()
    }))
}

/// Two by two numbers that take a point to another.
#[derive(Debug, Clone, Copy)]
struct Matrix([f64; 4]);

impl Matrix {
    fn turn(degrees: f64) -> Self {
        let (s, c) = degrees.to_radians().sin_cos();
        Self([c, -s, s, c])
    }

    /// What comes of `other` first and this then.
    fn times(self, other: Self) -> Self {
        let ([a, b, c, d], [e, f, g, h]) = (self.0, other.0);
        Self([a * e + b * g, a * f + b * h, c * e + d * g, c * f + d * h])
    }

    fn at(self, x: f64, y: f64) -> (f64, f64) {
        let [a, b, c, d] = self.0;
        (a * x + b * y, c * x + d * y)
    }

    /// The box around what covered a box of a size, and its corner.
    fn around(self, (w, h): (f64, f64)) -> ((f64, f64), (f64, f64)) {
        let all = [(0.0, 0.0), (w, 0.0), (w, h), (0.0, h)].map(|(x, y)| self.at(x, y));
        let least = |f: fn(f64, f64) -> f64, of: fn(&(f64, f64)) -> f64| {
            all.iter().map(of).reduce(f).unwrap_or_default()
        };
        let (l, t) = (least(f64::min, |p| p.0), least(f64::min, |p| p.1));
        let (r, b) = (least(f64::max, |p| p.0), least(f64::max, |p| p.1));
        ((l, t), (r - l, b - t))
    }

    /// How much longer the longest way through it becomes, and how a shape
    /// that was made so much larger has to be turned in space to look like
    /// what becomes of it.
    fn tilt(self) -> (f64, Tilt) {
        let [a, b, c, d] = self.0;
        let (e, f, g, h) = ((a + d) / 2.0, (a - d) / 2.0, (c + b) / 2.0, (c - b) / 2.0);
        let long = e.hypot(h) + f.hypot(g);
        // Upwards counts as more from here on.
        let first = (a / long, -c / long);
        let second = (-b / long, d / long);
        let rev = (-second.0).atan2(second.1);
        let (sin, cos) = rev.sin_cos();
        let first = (cos * first.0 + sin * first.1, cos * first.1 - sin * first.0);
        let lat = second.0.hypot(second.1).min(1.0).acos();
        let lon = if lat.sin() > 1.0e-6 {
            -(first.1 / lat.sin()).atan2(first.0)
        } else {
            first.0.clamp(-1.0, 1.0).acos()
        };
        let tilt = Tilt {
            lon: lon.to_degrees(),
            lat: lat.to_degrees(),
            rev: rev.to_degrees(),
            of: self.0.map(|v| v / long),
        };
        (long, tilt)
    }
}

/// Where the middle of the content lies afterwards, and the room there is.
fn settled(m: Matrix, size: (f64, f64), origin: Option<Spot>, reflow: bool) -> (Point, (f64, f64)) {
    let (w, h) = size;
    let (cx, cy) = m.at(w / 2.0, h / 2.0);
    if reflow {
        let ((l, t), room) = m.around(size);
        return (Point::new(cx - l, cy - t), room);
    }
    // The point that stays.
    let origin = origin.unwrap_or_default();
    let (ox, oy) = (origin.x.unwrap_or(0.5) * w, origin.y.unwrap_or(0.5) * h);
    let (mx, my) = m.at(ox, oy);
    (Point::new(cx + ox - mx, cy + oy - my), size)
}

/// Reads one of the elements. `inline` says that it stands in a line.
pub(crate) fn decode(
    tag: &str,
    map: &Map<String, Value>,
    cx: &mut Cx,
    inline: bool,
) -> Option<Made> {
    let from = (cx.problem_count(), cx.told.len());
    let grown = cx.grown;
    let made = read_one(tag, map, cx, inline);
    cx.grown = grown;
    if tag != "redact" && !map.contains_key("content") && map.contains_key("text") {
        cx.moved_to(from, "/content", "/text");
    }
    made
}

fn read_one(tag: &str, map: &Map<String, Value>, cx: &mut Cx, inline: bool) -> Option<Made> {
    let before = cx.problem_count();
    if inline {
        crate::adapt::settle_line(cx);
    }
    // Content is read once, when it is known what becomes of it.
    let later: &[&str] = match tag {
        "choose" => &["type", "options"],
        "redact" => &["type", "content", "text"],
        _ if map.contains_key("content") => &["type", "content"],
        _ => &["type", "text"],
    };
    if tag == "flush" {
        decode_map::<Flush>(map, cx, &["type"]);
        return Some(Made::Nothing);
    }
    let holds = match tag {
        "choose" => "options",
        "redact" if map.contains_key("text") => "text",
        _ => "content",
    };
    if tag != "redact" && !map.contains_key(holds) && (tag == "choose" || !map.contains_key("text"))
    {
        cx.error(format!("a \"{tag}\" needs \"{holds}\""), None);
        return None;
    }
    let given = map.get("content").or_else(|| map.get("text"));
    let whole = matches!(given, Some(Value::Array(_)));
    let all = children(map);
    // It is a drawing in another one only here.
    let as_drawing = std::mem::take(&mut cx.as_drawing);
    let em = cx.em;
    if std::mem::take(&mut cx.has_size)
        && matches!(tag, "move" | "rotate" | "scale" | "skew" | "place")
    {
        // What is drawn does not take the size of the text around.
        let mut looks = (*cx.handed).clone();
        looks.entry("size").or_insert(json!(em));
        cx.handed = std::sync::Arc::new(looks);
    }
    let mut it = One {
        map,
        later,
        before,
        all,
        whole,
        inline,
        as_drawing,
        em,
        room: cx.room,
        in_par: false,
        from: (0, 0),
        sizes: Sizes::default(),
        styles: cx.style_sizes.clone(),
        said: size_said(cx),
        head: rough::Head::of(cx),
        quoted: crate::adapt::in_style(cx),
        plain: crate::adapt::plain_size(cx),
    };
    if tag == "redact" {
        let r: Redact = it.read(cx)?;
        return r.made(map, cx, inline);
    }
    it.prepare(tag, map.get(holds).or(given), cx);
    let standing = it.standing(tag, cx);
    let made = match tag {
        "hide" => it.hide(cx),
        "fit" => it.fit(cx),
        "choose" => it.choose(cx),
        "place" => it.place(cx),
        "move" => it.shift(cx),
        "rotate" => it.rotate(cx),
        "scale" => it.scale(cx),
        "skew" => it.skew(cx),
        _ => None,
    };
    match standing {
        Some(standing) => it.stood(made?, &standing, cx),
        None => made,
    }
}

/// Takes out of a drawing what says where it stands, also if it is turned or
/// brought to a size in between.
fn lifted(all: &mut [Value], deep: usize) -> Map<String, Value> {
    let [Value::Object(m)] = all else {
        return Map::new();
    };
    if deep < crate::shape::MAX_GROUP_DEPTH
        && matches!(tag_of(m).as_str(), "move" | "rotate" | "scale" | "skew")
    {
        let holds = if m.contains_key("content") {
            "content"
        } else {
            "text"
        };
        return match m.get_mut(holds) {
            Some(Value::Array(a)) => lifted(a, deep + 1),
            Some(v) => lifted(std::slice::from_mut(v), deep + 1),
            None => Map::new(),
        };
    }
    let mut out = Map::new();
    let by = enlarged_by(m);
    if crate::shape::is_drawn(&tag_of(m)) || tag_of(m) == "image" {
        for (key, mut v) in std::mem::take(m) {
            let places = PLACES.contains(&key.replace('-', "_").as_str());
            if places {
                if let Some(by) = by {
                    rough::longer(&mut v, by, 0);
                }
                out.insert(key, v);
            } else {
                m.insert(key, v);
            }
        }
    }
    out
}

/// What is needed to measure the content of an element.
macro_rules! rough {
    ($it:expr) => {
        Rough {
            pictures: &|src| $it.sizes.get(src),
            styles: &$it.styles,
            said: $it.said,
            em: $it.em,
            plain: $it.plain,
            head: $it.head,
            quoted: $it.quoted,
            line: false,
            room: $it.room.0,
            blanks: std::cell::Cell::new(rough::MOST_BLANKS),
        }
    };
}

/// One of the elements while it is read.
struct One<'a> {
    map: &'a Map<String, Value>,
    /// The properties that are read later.
    later: &'a [&'a str],
    before: usize,
    /// The content, and whether it was a list.
    all: Vec<Value>,
    whole: bool,
    inline: bool,
    as_drawing: bool,
    em: f64,
    room: Extent,
    /// Whether the pieces of a line were made a paragraph.
    in_par: bool,
    from: (usize, usize),
    sizes: Sizes,
    styles: std::sync::Arc<rough::Styles>,
    /// Whether an element around says a size.
    said: bool,
    /// What headings have from the box they are in.
    head: rough::Head,
    /// Whether the style of what is around counts.
    quoted: bool,
    /// The size of text that no style around counts for.
    plain: f64,
}

impl One<'_> {
    /// Reads what the element says about itself.
    fn read<T: Object>(&self, cx: &mut Cx) -> Option<T> {
        let it = decode_map(self.map, cx, self.later);
        (cx.problem_count() <= self.before).then_some(it)
    }

    /// Makes content ready to be drawn, and learns how large its pictures
    /// are.
    fn prepare(&mut self, tag: &str, content: Option<&Value>, cx: &mut Cx) {
        let drawn = matches!(tag, "move" | "rotate" | "scale" | "skew");
        if self.inline && drawn && !is_drawing(&self.all) {
            // In a line it is one paragraph without any space of its own.
            let all = std::mem::take(&mut self.all);
            let text: Vec<Value> = all.into_iter().map(as_text).collect();
            self.all = vec![json!({
                "type": "paragraph", "text": text, "size": self.em, "above": 0, "below": 0, "line_spacing": 1,
            })];
            self.in_par = true;
        }
        if let Some(v) = content {
            self.sizes = Sizes::of(v, cx);
        }
        self.from = (cx.problem_count(), cx.told.len());
        if drawn && is_drawing(&self.all) {
            let mut all = std::mem::take(&mut self.all);
            no_shares(&mut all, self.room);
            self.with_rough(|rough| with_height(&mut all, self.em, rough));
            self.all = all;
        }
    }

    /// Where the drawing in the element says that it stands: what is made of
    /// it stands there.
    fn standing(&mut self, tag: &str, cx: &Cx) -> Option<Map<String, Value>> {
        let drawn = matches!(tag, "move" | "rotate" | "scale" | "skew");
        if !drawn || cx.in_group > 0 || !is_drawing(&self.all) {
            return None;
        }
        Some(lifted(&mut self.all, 0)).filter(|m| !m.is_empty())
    }

    /// Puts what was made where the drawing in it said.
    fn stood(&self, made: Made, standing: &Map<String, Value>, cx: &mut Cx) -> Option<Made> {
        let before = cx.problem_count();
        let inline = self.inline;
        let read = |cx: &mut Cx| {
            let mut map = standing.clone();
            map.insert("elements".into(), json!([]));
            let spec: GroupSpec = decode_map(&map, cx, &[]);
            let given = [
                spec.align.is_some(),
                spec.above.is_some(),
                spec.below.is_some(),
            ];
            spec.place.check("drawing", !inline, given, cx);
            spec
        };
        let spec = cx.key("content", |cx| {
            if self.whole {
                cx.index(0, read)
            } else {
                read(cx)
            }
        });
        if cx.problem_count() > before {
            return None;
        }
        let stands = |n: &mut Inl| {
            if let Inl::Group(g) = n {
                g.spec.place = spec.place.clone();
            }
        };
        Some(match made {
            Made::Inline(mut n) => {
                stands(&mut n);
                Made::Inline(n)
            }
            Made::Block(mut b) => {
                if let Block::Par(p) = &mut *b {
                    p.text.0.iter_mut().for_each(stands);
                    p.par = spec.place.paragraph(spec.align, spec.above, spec.below);
                }
                Made::Block(b)
            }
            Made::Nothing => Made::Nothing,
        })
    }

    /// Measures content.
    fn with_rough<T>(&self, of: impl FnOnce(&Rough) -> T) -> T {
        of(&rough!(self))
    }

    /// The size of the text if it stands in a line.
    fn line(&self) -> Option<f64> {
        self.inline.then_some(self.em)
    }

    /// Corrects where problems stand in a line that was made a paragraph.
    fn placed(&self, cx: &mut Cx) {
        if self.in_par {
            let old = if self.whole {
                "/content/0/text"
            } else {
                "/content/text/0"
            };
            cx.moved_to(self.from, old, "/content");
        }
    }

    /// The width content likes to have, and the height it takes then.
    fn measured(&self, all: &[Value]) -> Extent {
        let v = Value::Array(all.to_vec());
        self.with_rough(|rough| {
            let (w, _) = rough.blocks(&v, self.em, self.room.0, 0);
            let w = (w * 1.05 + 4.0).min(self.room.0);
            // The space below the last paragraph is no part of it.
            let h = rough.blocks(&v, self.em, w, 0).1 - rough::BELOW;
            let high = if self.inline {
                self.em * 1.22
            } else {
                h.max(self.em * rough::LINE)
            };
            (w, high)
        })
    }

    fn hide(&mut self, cx: &mut Cx) -> Option<Made> {
        let (whole, inline) = (self.whole, self.inline);
        let all = std::mem::take(&mut self.all);
        let rough = rough!(self);
        self.read::<Hide>(cx)?;
        if let Some(what) = rough::unknown(&Value::Array(all.clone()), 0) {
            let what = crate::decode::shorten(&what);
            cx.key("content", |cx| {
                cx.error(format!("there is no element \"{what}\""), None);
            });
            return None;
        }
        let wrong = cx.problem_count();
        cx.rehearse(|cx| {
            cx.hidden = true;
            flow(all.clone(), whole, cx, inline)
        });
        if cx.problem_count() > wrong {
            return None;
        }
        let v = match rough::blank(&Value::Array(all), &rough, 0, inline) {
            Value::Array(v) => v,
            _ => Vec::new(),
        };
        if rough.blanks.get() == 0 {
            cx.error(
                "this hides more than some hundred pages",
                Some("leave it out".into()),
            );
            return None;
        }
        flow(v, whole, cx, inline)
    }

    fn fit(&mut self, cx: &mut Cx) -> Option<Made> {
        let (whole, inline, em) = (self.whole, self.inline, self.em);
        let mut all = std::mem::take(&mut self.all);
        let rough = rough!(self);
        let f: Fit = self.read(cx)?;
        let (w, h) = bounds(f.width, f.height, self.room, cx)?;
        let mut v = Value::Array(all.clone());
        sizes_known(&mut v, cx, 0);
        let holds = |by: f64| {
            let mut v = v.clone();
            rough::grow(&mut v, by, &rough, 0);
            let em = em * by;
            rough.least(&v, em, 0) <= w && rough.blocks(&v, em, w, 0).1 - rough::BELOW <= h
        };
        let fits = holds(1.0);
        let (mut low, mut high) = if fits { (1.0, 8.0) } else { (0.1, 1.0) };
        let rounds = if fits && !f.grow { 0 } else { 12 };
        if !fits && !holds(low) {
            cx.warn(
                "this does not fit, not even at a tenth of its size; it is left as it is",
                None,
            );
            return boxed(all, f.width, whole, cx, inline);
        }
        for _ in 0..rounds {
            if cx.check_time() {
                return None;
            }
            let middle = (low + high) / 2.0;
            if holds(middle) {
                low = middle
            } else {
                high = middle
            }
        }
        if rounds > 0 {
            sized(&mut all, low, em, cx);
        }
        boxed(all, f.width, whole, cx, inline)
    }

    fn choose(&mut self, cx: &mut Cx) -> Option<Made> {
        let (map, inline, room, em) = (self.map, self.inline, self.room, self.em);
        let rough = rough!(self);
        let c: Choose = self.read(cx)?;
        let (w, h) = bounds(c.width, c.height, room, cx)?;
        let Some(Value::Array(options)) = map.get("options") else {
            cx.key("options", |cx| {
                cx.error("\"options\" is a list of versions", None)
            });
            return None;
        };
        if options.is_empty() {
            cx.key("options", |cx| {
                cx.error("there has to be at least one version", None)
            });
            return None;
        }
        let at = options
            .iter()
            .position(|v| {
                rough.least(v, em, 0) <= w && rough.blocks(v, em, w, 0).1 - rough::BELOW <= h
            })
            .unwrap_or(options.len() - 1);
        let whole = options[at].is_array();
        let all = match &options[at] {
            Value::Array(a) => a.clone(),
            v => vec![v.clone()],
        };
        // What is wrong with the others would show only one day.
        let wrong = cx.problem_count();
        for (i, v) in options.iter().enumerate().filter(|(i, _)| *i != at) {
            let whole = v.is_array();
            let all = match v {
                Value::Array(a) => a.clone(),
                v => vec![v.clone()],
            };
            cx.key("options", |cx| {
                cx.index(i, |cx| {
                    cx.rehearse(|cx| flow_here(all, whole, cx, inline));
                });
            });
        }
        if cx.problem_count() > wrong {
            return None;
        }
        cx.key("options", |cx| {
            cx.index(at, |cx| flow_here(all, whole, cx, inline))
        })
    }

    fn place(&mut self, cx: &mut Cx) -> Option<Made> {
        let whole = self.whole;
        let all = std::mem::take(&mut self.all);
        let p: Place = self.read(cx)?;
        p.made(all, whole, cx)
    }

    fn shift(&mut self, cx: &mut Cx) -> Option<Made> {
        let whole = self.whole;
        let mut all = std::mem::take(&mut self.all);
        let m: Move = self.read(cx)?;
        let (dx, dy) = (m.dx.map_or(0.0, |l| l.0), m.dy.map_or(0.0, |l| l.0));
        let size = self.measured(&all);
        settled_sizes(&mut all, self.em, cx);
        let body = read_body(&all, whole, cx, size);
        self.placed(cx);
        let body = body?;
        drawing(body.part, Point::new(dx, dy), body.size, self.line(), cx)
    }

    fn rotate(&mut self, cx: &mut Cx) -> Option<Made> {
        let (whole, inline) = (self.whole, self.inline);
        let mut all = std::mem::take(&mut self.all);
        let r: Rotate = self.read(cx)?;
        let m = Matrix::turn(r.angle.0);
        let quarter = !is_drawing(&all) && (r.angle.0.rem_euclid(180.0) - 90.0).abs() < 0.01;
        let size = self.measured(&all);
        let (mut w, mut h) = size;
        if quarter {
            // The lines run up or down in a shape that stands upright.
            (w, h) = (h, w);
        }
        settled_sizes(&mut all, self.em, cx);
        let body = read_body(&all, whole, cx, (w, h));
        self.placed(cx);
        let mut body = body?;
        if quarter && let Part::Shape(s) = &mut body.part {
            s.flow.lines = if r.angle.0.rem_euclid(360.0) > 180.0 {
                Lines::Up
            } else {
                Lines::Down
            };
            if r.reflow {
                return Some(alone_in(Inl::Shape(s.clone()), inline));
            }
        } else {
            (w, h) = body.size;
            body.part.turn_by(r.angle.0);
        }
        let size = if quarter { size } else { (w, h) };
        let (middle, room) = settled(m, size, r.origin, r.reflow);
        let at = Point::new(middle.x - w / 2.0, middle.y - h / 2.0);
        drawing(body.part, at, room, self.line(), cx)
    }

    fn scale(&mut self, cx: &mut Cx) -> Option<Made> {
        let (whole, inline, em) = (self.whole, self.inline, self.em);
        let all = std::mem::take(&mut self.all);
        let s: Scale = self.read(cx)?;
        let alone = is_drawing(&all);
        let reach = [s.x, s.y].iter().any(|f| matches!(f, Some(Factor::To(_))));
        let size = match (alone, reach) {
            (true, true) => natural(&all, whole, cx)?,
            // It is told when it is read.
            (true, false) => (1.0, 1.0),
            (false, _) => self.measured(&all),
        };
        let of = |f: Option<Factor>, own: f64| {
            f.map(|f| match f {
                Factor::Times(f) => f,
                Factor::To(l) => l / own.max(0.1),
            })
        };
        let (x, y) = (of(s.x, size.0), of(s.y, size.1));
        if x.is_none() && y.is_none() {
            cx.error_hint(
                "a \"scale\" needs \"x\" or \"y\"",
                "write for example \"x\": \"150%\"",
            );
            return None;
        }
        let x = x.or(y.map(f64::abs)).unwrap_or(1.0);
        let y = y.unwrap_or(x.abs());
        if !(0.01..=100.0).contains(&x.abs()) || !(0.01..=100.0).contains(&y.abs()) {
            cx.error(
                "content is made a hundred times larger or smaller at most",
                None,
            );
            return None;
        }
        let (fx, fy) = (x.abs(), y.abs());
        let plain = x > 0.0 && y > 0.0;
        let mut grown = all;
        if !alone {
            sized(&mut grown, fy, em, cx);
            if (fx / fy - 1.0).abs() > 0.005 {
                let share = format!("{}%", (fx / fy * 100.0).round().clamp(1.0, 600.0));
                let mut looks = (*cx.handed).clone();
                looks.entry("font_width").or_insert(json!(share));
                cx.handed = std::sync::Arc::new(looks);
            }
            if plain && (s.reflow || inline) && !self.as_drawing {
                if self.in_par
                    && let Some(Value::Object(m)) = grown.first_mut()
                {
                    // What was made one paragraph above is a line again.
                    if let Some(Value::Array(text)) = m.remove("text") {
                        grown = text;
                    }
                }
                return flow(grown, whole, cx, inline);
            }
        }
        let large = (size.0 * fx, size.1 * fy);
        let (mut body, size, large) = if alone {
            larger(&grown, whole, (fx, fy), cx)?
        } else {
            let body = read_body(&grown, whole, cx, large);
            self.placed(cx);
            (body?, size, large)
        };
        if !plain {
            // Across and down at once is half a turn.
            if x * y < 0.0 {
                let m = Matrix([x.signum(), 0.0, 0.0, y.signum()]);
                slant(&mut body.part, m, (1.0, 1.0), "mirrored", cx)?;
            } else {
                body.part.turn_by(180.0);
            }
        }
        let (middle, room) = settled(Matrix([x, 0.0, 0.0, y]), size, s.origin, s.reflow);
        let at = Point::new(middle.x - large.0 / 2.0, middle.y - large.1 / 2.0);
        drawing(body.part, at, room, self.line(), cx)
    }

    fn skew(&mut self, cx: &mut Cx) -> Option<Made> {
        let (whole, em) = (self.whole, self.em);
        let all = std::mem::take(&mut self.all);
        let s: Skew = self.read(cx)?;
        let steep = |a: f64| (80.0..=100.0).contains(&a.rem_euclid(180.0));
        if steep(s.ax.0) || steep(s.ay.0) {
            cx.error("content is slanted by less than 80 degrees", None);
            return None;
        }
        let m = Matrix([
            1.0,
            s.ax.0.to_radians().tan(),
            s.ay.0.to_radians().tan(),
            1.0,
        ]);
        let [a, b, c, d] = m.0;
        if (a * d - b * c).abs() < 0.02 {
            cx.error("with these angles nothing but a line would be seen", None);
            return None;
        }
        let long = m.tilt().0;
        let mut grown = all;
        let (mut body, size, large) = if is_drawing(&grown) {
            larger(&grown, whole, (long, long), cx)?
        } else {
            let size = self.measured(&grown);
            sized(&mut grown, long, em, cx);
            let large = (size.0 * long, size.1 * long);
            let body = read_body(&grown, whole, cx, large);
            self.placed(cx);
            (body?, size, large)
        };
        let flat = Matrix(m.0.map(|v| v / long));
        slant(&mut body.part, flat, (1.0, 1.0), "slanted", cx)?;

        let (middle, room) = settled(m, size, s.origin, s.reflow);
        let at = Point::new(middle.x - large.0 / 2.0, middle.y - large.1 / 2.0);
        drawing(body.part, at, room, self.line(), cx)
    }
}

/// Reads a drawing and makes it larger: a group changes its form, and its
/// words and lines are read larger. Also its size before and after.
fn larger(
    all: &[Value],
    whole: bool,
    by: (f64, f64),
    cx: &mut Cx,
) -> Option<(Body, Extent, Extent)> {
    let grown = cx.grown;
    cx.grown *= by.1;
    let body = read_body(all, whole, cx, (1.0, 1.0));
    cx.grown = grown;
    let mut body = body?;
    let size = body.size;
    let large = (size.0 * by.0, size.1 * by.1);
    if large.0.max(large.1) > crate::shape::MAX_SIDE {
        cx.error("Word draws nothing larger than 22 inches", None);
        return None;
    }
    body.part = brought_to(body.part, large);
    Some((body, size, large))
}

/// What places a drawing on the page or among blocks.
const PLACES: [&str; 10] = [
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

/// How much larger a drawing is made as a whole, if it is.
pub(crate) fn enlarged_by(map: &Map<String, Value>) -> Option<f64> {
    let by = map.get(rough::LARGER)?.as_f64()?;
    (by > 0.0 && by.is_finite()).then_some(by)
}

/// Reads a drawing that says how much larger it is as a whole, in the size
/// the text around it had before.
pub(crate) fn enlarged(
    map: &Map<String, Value>,
    by: f64,
    cx: &mut Cx,
    inline: bool,
) -> Option<Alone> {
    let (places, own): (Map<_, _>, Map<_, _>) = map
        .clone()
        .into_iter()
        .filter(|(k, _)| k != rough::LARGER)
        .partition(|(k, _)| PLACES.contains(&k.replace('-', "_").as_str()));
    let before = cx.problem_count();
    let mut places = places;
    places.insert("elements".into(), json!([]));
    let mut spec: GroupSpec = decode_map(&places, cx, &[]);
    let given = [
        spec.align.is_some(),
        spec.above.is_some(),
        spec.below.is_some(),
    ];
    spec.place.check("drawing", !inline, given, cx);
    let grown = cx.grown;
    cx.grown *= by;
    cx.in_group += 1;
    let part = crate::shape::read_part(&own, cx, true);
    cx.in_group -= 1;
    cx.grown = grown;
    let part = part?;
    if cx.problem_count() > before {
        return None;
    }
    let (w, h) = part.area().1;
    if (w * by).max(h * by) > crate::shape::MAX_SIDE {
        cx.error("Word draws nothing larger than 22 inches", None);
        return None;
    }
    let mut part = part;
    let alt = description(&part);
    if alt.is_some() {
        hush(&mut part);
    }
    part.put(Point::ZERO);
    let longer = |l: &mut Length| l.0 *= by;
    for place in [&mut spec.place.x, &mut spec.place.y] {
        if let Some(crate::model::Place::Offset(l)) = place {
            longer(l);
        }
    }
    for space in [&mut spec.above, &mut spec.below, &mut spec.place.distance]
        .into_iter()
        .flatten()
    {
        longer(&mut space.0);
    }
    let par = spec.place.paragraph(spec.align, spec.above, spec.below);
    let fixed = |v: f64| Some(Width::Fixed(Length::pt((v * by).max(0.01))));
    let group = Group {
        spec: GroupSpec {
            width: fixed(w),
            height: fixed(h),
            elements: Parts(vec![part]),
            decorative: alt.is_none(),
            alt,
            ..spec
        },
        area: (Point::ZERO, (w.max(0.01), h.max(0.01))),
        stands_for: None,
    };
    Some((Inl::Group(Box::new(group)), par))
}

/// A piece of a line, and what it says about a paragraph of its own.
type Alone = (Inl, crate::model::ParProps);

/// Puts boxes in the place of drawings whose size only reading them tells.
fn sizes_known(v: &mut Value, cx: &mut Cx, deep: usize) {
    if deep > 32 {
        return;
    }
    match v {
        Value::Array(a) => a.iter_mut().for_each(|v| sizes_known(v, cx, deep + 1)),
        Value::Object(m) if rough::is_whole(m) => {
            // Where it stands does not change how large it is.
            let mut one = [Value::Object(m.clone())];
            lifted(&mut one, 0);
            let size = cx.trial(|cx| read_body(&one, false, cx, (1.0, 1.0)).map(|b| b.size));
            if let Some((w, h)) = size {
                *v = json!({"type": "image", "src": "", "width": w, "height": h});
            }
        }
        Value::Object(m) => {
            for key in [
                "content", "text", "items", "rows", "cells", "header", "footer", "options",
            ] {
                if let Some(v) = m.get_mut(key) {
                    sizes_known(v, cx, deep + 1);
                }
            }
        }
        _ => {}
    }
}

/// A drawing brought to another size.
fn brought_to(part: Part, (w, h): (f64, f64)) -> Part {
    let (_, (now_w, now_h)) = part.area();
    if (now_w - w).abs() < 0.05 && (now_h - h).abs() < 0.05 {
        return part;
    }
    let mut part = part;
    part.put(Point::ZERO);
    let fixed = |v: f64| Some(Width::Fixed(Length::pt(v)));
    Part::Group(Box::new(Group {
        spec: GroupSpec {
            width: fixed(w),
            height: fixed(h),
            elements: Parts(vec![part]),
            decorative: true,
            ..GroupSpec::default()
        },
        area: (Point::ZERO, (now_w.max(0.01), now_h.max(0.01))),
        stands_for: None,
    }))
}

/// Slants or mirrors a drawing: each shape and picture in it changes its form
/// around its middle, and the middle moves. `scale` is how much larger the
/// groups around it make it.
fn slant(part: &mut Part, m: Matrix, scale: (f64, f64), how: &str, cx: &mut Cx) -> Option<()> {
    let turn = Matrix::turn(part.turn());
    let (tilt, mirror, words) = match part {
        Part::Shape(s) => (&mut s.tilt, &mut s.mirror, !s.spec.content.0.is_empty()),
        Part::Picture(p) => (&mut p.tilt, &mut p.mirror, false),
        Part::Group(g) => {
            let turned = m.times(turn);
            g.spec.rotate = None;
            let (corner, own) = g.area;
            let shown = match (g.spec.width, g.spec.height) {
                (Some(Width::Fixed(w)), Some(Width::Fixed(h))) => (w.0, h.0),
                _ => own,
            };
            let share = |now: f64, own: f64| if own > 0.0 { now / own } else { 1.0 };
            let scale = (
                scale.0 * share(shown.0, own.0),
                scale.1 * share(shown.1, own.1),
            );
            let middle = (corner.x + own.0 / 2.0, corner.y + own.1 / 2.0);
            for part in &mut g.spec.elements.0 {
                let (at, (w, h)) = part.area();
                let (dx, dy) = (at.x + w / 2.0 - middle.0, at.y + h / 2.0 - middle.1);
                let (x, y) = turned.at(dx * scale.0, dy * scale.1);
                slant(part, turned, scale, how, cx)?;
                // It may have become smaller.
                let (w, h) = part.area().1;
                part.put(Point::new(
                    middle.0 + x / scale.0 - w / 2.0,
                    middle.1 + y / scale.1 - h / 2.0,
                ));
            }
            return Some(());
        }
    };
    let mut all = m.times(turn);
    if let Some(before) = *tilt {
        all = all.times(Matrix(before.of));
        // Its size is settled already. A group can bring it to another one,
        // but for its words.
        let long = all.tilt().0;
        if (long - 1.0).abs() > 0.01 && !words && long > 0.001 {
            let (_, (w, h)) = part.area();
            match part {
                Part::Shape(s) => s.tilt = None,
                Part::Picture(p) => p.tilt = None,
                Part::Group(_) => {}
            }
            part.turn_by(-part.turn());
            let mut group = brought_to(part.clone(), (w * long, h * long));
            let flat = Matrix(all.0.map(|v| v / long));
            slant(&mut group, flat, scale, how, cx)?;
            *part = group;
            return Some(());
        }
        if (long - 1.0).abs() > 0.01 {
            cx.key("content", |cx| {
                cx.error_hint(
                    format!("what is slanted cannot be {how} once more"),
                    "give one element both angles",
                );
            });
            return None;
        }
    }
    // Programs mirror what has no words by themselves, and then show its
    // colours as they are.
    if !words && all.0[0] * all.0[3] < all.0[1] * all.0[2] {
        *mirror = !*mirror;
        all = all.times(Matrix([-1.0, 0.0, 0.0, 1.0]));
    }
    let [a, b, c, d] = all.0;
    let only_turned =
        (a - d).abs() < 1.0e-6 && (b + c).abs() < 1.0e-6 && (a.hypot(c) - 1.0).abs() < 1.0e-6;
    let turn = if only_turned {
        *tilt = None;
        Some(c.atan2(a).to_degrees()).filter(|t| t.abs() > 1.0e-6)
    } else {
        *tilt = Some(all.tilt().1);
        None
    };
    match part {
        Part::Shape(s) => {
            s.spec.rotate = turn;
            // It can no longer be led anew.
            s.glue = None;
        }
        Part::Picture(p) => p.image.rotate = turn,
        Part::Group(_) => {}
    }
    Some(())
}

/// Makes content larger, also what has the size of the text around, which
/// was `em`.
pub(crate) fn sized(all: &mut Vec<Value>, by: f64, em: f64, cx: &mut Cx) {
    let mut sizes = Sizes::default();
    for v in all.iter() {
        sizes.0.extend(Sizes::of(v, cx).0);
    }
    let said = size_said(cx);
    let styles = cx.style_sizes.clone();
    let rough = Rough {
        pictures: &|src| sizes.get(src),
        styles: &styles,
        said,
        em,
        plain: crate::adapt::plain_size(cx),
        head: rough::Head::of(cx),
        quoted: crate::adapt::in_style(cx),
        line: false,
        room: cx.room.0,
        blanks: Default::default(),
    };
    let mut whole = Value::Array(std::mem::take(all));
    rough::grow(&mut whole, by, &rough, 0);
    if let Value::Array(grown) = whole {
        *all = grown;
    }
    crate::adapt::larger(by, em, said, cx);
}

/// Lets text that is drawn say the size it has where it stands: a drawing
/// does not know the styles around it.
fn settled_sizes(all: &mut Vec<Value>, em: f64, cx: &mut Cx) {
    if !is_drawing(all) {
        sized(all, 1.0, em, cx);
    }
}

/// Whether an element around says how large the text is.
fn size_said(cx: &Cx) -> bool {
    cx.size_from == SizeFrom::Said
}

/// The room content has to fit in.
fn bounds(
    width: Option<Width>,
    height: Option<Width>,
    room: (f64, f64),
    cx: &mut Cx,
) -> Option<(f64, f64)> {
    let mut of = |key: &str, w: Option<Width>, all: f64| match w {
        None | Some(Width::Auto | Width::Fraction(_)) => Some(all),
        Some(Width::Fixed(l)) if l.0 > 0.0 => Some(l.0),
        Some(Width::Ratio(r)) if r > 0.0 => Some(r * all),
        Some(_) => {
            cx.key(key, |cx| cx.error("there has to be some room", None));
            None
        }
    };
    Some((of("width", width, room.0)?, of("height", height, room.1)?))
}

/// Content that stays content, read at its place.
fn flow(all: Vec<Value>, whole: bool, cx: &mut Cx, inline: bool) -> Option<Made> {
    cx.key("content", |cx| flow_here(all, whole, cx, inline))
}

/// A paragraph as a piece of a line.
fn as_text(mut v: Value) -> Value {
    if let Value::Object(m) = &mut v
        && tag_of(m) == "paragraph"
    {
        m.insert("type".into(), json!("span"));
    }
    v
}

fn flow_here(mut all: Vec<Value>, whole: bool, cx: &mut Cx, inline: bool) -> Option<Made> {
    if inline {
        // In a line, paragraphs are only what they say.
        all = all.into_iter().map(as_text).collect();
        let text = match &all[..] {
            [one] if !whole => Inline::decode(one, cx)?,
            _ => Inline::decode(&Value::Array(all), cx)?,
        };
        let text = crate::adapt::dressed(text, cx);
        return Some(Made::inline(Inl::Span(crate::model::Span {
            text,
            kind: "span".into(),
            ..Default::default()
        })));
    }
    if whole && all.len() > 1 && crate::adapt::in_style(cx) {
        // They are held together by a table, where that style does not count.
        sized(&mut all, 1.0, cx.em, cx);
    }
    let content = if whole {
        Content::decode(&Value::Array(all), cx)?
    } else {
        Content::decode(all.first().unwrap_or(&Value::Null), cx)?
    };
    let mut blocks = content.0;
    Some(match blocks.len() {
        0 => Made::Nothing,
        1 => Made::block(blocks.remove(0)),
        _ => Made::block(Block::Table(Box::new(crate::arrange::held(Content(
            blocks,
        ))))),
    })
}

/// Content that may be given a width.
fn boxed(
    all: Vec<Value>,
    width: Option<Width>,
    whole: bool,
    cx: &mut Cx,
    inline: bool,
) -> Option<Made> {
    let made = flow(all, whole, cx, inline)?;
    let wide = matches!(width, Some(Width::Fixed(_) | Width::Ratio(_)));
    Some(match made {
        Made::Block(b) if wide => {
            let mut t = crate::arrange::held(Content(vec![*b]));
            t.width = width;
            Made::block(Block::Table(Box::new(t)))
        }
        made => made,
    })
}

impl Place {
    fn made(&self, all: Vec<Value>, whole: bool, cx: &mut Cx) -> Option<Made> {
        let at = self.align.unwrap_or_default();
        if (self.float && self.scope == Scope::Page) || (!self.float && at.y.is_some()) {
            // It stands across all columns of the page.
            let room = std::mem::replace(&mut cx.room.0, cx.sheet.0);
            let made = self.made_here(at, all, whole, cx);
            cx.room.0 = room;
            return made;
        }
        self.made_here(at, all, whole, cx)
    }

    fn made_here(&self, at: Spot, all: Vec<Value>, whole: bool, cx: &mut Cx) -> Option<Made> {
        let (dx, dy) = (self.dx.map_or(0.0, |l| l.0), self.dy.map_or(0.0, |l| l.0));
        if self.float {
            if cx.in_cell || cx.in_shape || cx.in_note || crate::model::in_margin(cx) {
                cx.key("float", |cx| {
                    cx.error_hint(
                        "content floats in the text of the document only",
                        "leave \"float\" out, or put it beside the box it is in",
                    );
                });
                return None;
            }
            if at.y == Some(0.5) {
                cx.key("align", |cx| {
                    cx.error(
                        "floating content stands at the \"top\" or the \"bottom\"",
                        None,
                    );
                });
                return None;
            }
            for (key, given) in [("dx", dx), ("dy", dy)] {
                if given != 0.0 {
                    cx.key(key, |cx| {
                        cx.warn(
                            "has no effect: floating content keeps to the edge of the text",
                            None,
                        );
                    });
                }
            }
            let around = std::mem::replace(&mut cx.in_cell, true);
            let made = flow(all, whole, cx, false);
            cx.in_cell = around;
            let Made::Block(b) = made? else {
                return Some(Made::Nothing);
            };
            return Some(Made::block(afloat(
                *b,
                at.y == Some(1.0),
                self.scope == Scope::Page,
                self.clearance,
                cx,
            )));
        }
        // A box as wide as the text in front of it; what is in it stands at
        // the side that is named.
        let side = match at.x {
            Some(x) if x > 0.75 => "right",
            Some(x) if x > 0.25 => "center",
            _ => "left",
        };
        let mut m = Map::new();
        let pt = |v: f64| json!(format!("{v:.3}pt"));
        m.insert("type".into(), json!("textbox"));
        m.insert(
            "wrap".into(),
            json!(if self.behind { "behind" } else { "front" }),
        );
        m.insert("width".into(), json!("100%"));
        m.insert("fill".into(), json!("none"));
        m.insert("stroke".into(), json!("none"));
        m.insert("x".into(), pt(dx));
        let mut inset = json!({ "left": 0, "right": 0, "top": 0, "bottom": 0 });
        match at.y {
            None => {
                m.insert("x_from".into(), json!("column"));
                m.insert("y".into(), pt(dy));
                m.insert("y_from".into(), json!("paragraph"));
            }
            Some(y) => {
                m.insert("x_from".into(), json!("margin"));
                m.insert("y_from".into(), json!("margin"));
                let word = if y < 0.25 {
                    "top"
                } else if y < 0.75 {
                    "middle"
                } else {
                    "bottom"
                };
                // Word takes a word or a distance. The rest of the way is
                // room within the box.
                match word {
                    "top" => {
                        m.insert("y".into(), pt(dy));
                    }
                    "middle" => {
                        m.insert("y".into(), json!(word));
                        let side = if dy > 0.0 { "top" } else { "bottom" };
                        inset[side] = pt(2.0 * dy.abs());
                    }
                    _ if dy > 0.0 => {
                        m.insert("y".into(), json!(word));
                        m.insert("y_from".into(), json!("page"));
                        inset["bottom"] = pt((cx.below_text - dy).max(0.0));
                    }
                    _ => {
                        m.insert("y".into(), json!(word));
                        inset["bottom"] = pt(-dy);
                    }
                }
            }
        }
        m.insert("inset".into(), inset);
        // Shapes and charts cannot lie in the text of a shape: they float by
        // themselves.
        let alone = match &all[..] {
            [Value::Object(o)]
                if is_drawing(&all) || matches!(tag_of(o).as_str(), "chart" | "diagram") =>
            {
                Some(o.clone())
            }
            _ => None,
        };
        if let Some(mut own) = alone {
            let moved = moved_alone(&all).is_some();
            let mut group = None;
            // This element says where it stands, whatever it says itself.
            let mut bare = all.clone();
            lifted(&mut bare, 0);
            if let [Value::Object(m)] = &bare[..]
                && moved
            {
                own = m.clone();
            }
            let size = if moved {
                let part = cx.key("content", |cx| {
                    cx.in_group += 1;
                    let part = if whole {
                        cx.index(0, |cx| one_part(&own, cx))
                    } else {
                        one_part(&own, cx)
                    };
                    cx.in_group -= 1;
                    part
                })?;
                let size = part.area().1;
                group = Some(part);
                size
            } else {
                let mut all = bare;
                no_shares(&mut all, cx.room);
                let known = is_drawing(&all)
                    .then(|| cx.trial(|cx| read_body(&all, whole, cx, (1.0, 1.0))))
                    .flatten()
                    .map(|b| b.size);
                known.unwrap_or_else(|| {
                    let rough = Rough {
                        pictures: &|_| None,
                        styles: &cx.style_sizes,
                        said: false,
                        em: cx.em,
                        plain: cx.em,
                        head: rough::Head::No,
                        quoted: false,
                        line: false,
                        room: cx.room.0,
                        blanks: Default::default(),
                    };
                    rough.drawn(&own, cx.em, Some(cx.room.0))
                })
            };
            let within = match at.y {
                None => (cx.room.0, 0.0),
                Some(_) => cx.sheet,
            };
            // A word where it says all, otherwise the distance.
            let x = if dx == 0.0 {
                json!(side)
            } else {
                pt(at.x.unwrap_or(0.0) * (within.0 - size.0) + dx)
            };
            let y = match at.y {
                None => pt(dy),
                Some(y) if dy != 0.0 => pt(y * (within.1 - size.1) + dy),
                Some(y) if y < 0.25 => json!("top"),
                Some(y) if y < 0.75 => json!("middle"),
                Some(_) => json!("bottom"),
            };
            let from = if at.y.is_none() {
                ("column", "paragraph")
            } else {
                ("margin", "margin")
            };
            let wrap = m["wrap"].clone();
            let place = [
                ("wrap", wrap),
                ("x", x),
                ("y", y),
                ("x_from", json!(from.0)),
                ("y_from", json!(from.1)),
            ];
            if let Some(part) = group {
                let place = place.into_iter().map(|(k, v)| (k.to_owned(), v)).collect();
                let place: Floating = decode_map(&place, cx, &[]);
                let par = place.paragraph(None, None, None);
                let inl = match part {
                    Part::Group(mut g) => {
                        g.spec.place = place;
                        Inl::Group(g)
                    }
                    Part::Shape(mut s) => {
                        s.spec.place = place;
                        Inl::Shape(s)
                    }
                    Part::Picture(_) => return None,
                };
                return Some(Made::block(Block::Par(Par {
                    text: Inline(vec![inl]),
                    par,
                    ..Par::default()
                })));
            }
            own.extend(place.into_iter().map(|(k, v)| (k.to_owned(), v)));
            own.remove("align");
            let v = Value::Object(own);
            return cx.key("content", |cx| {
                let content = if whole {
                    cx.index(0, |cx| Content::decode(&v, cx))
                } else {
                    Content::decode(&v, cx)
                };
                content?.0.pop().map(Made::block)
            });
        }
        let mut all = all;
        settled_sizes(&mut all, cx.em, cx);
        // What does not say where it stands goes to that side.
        let mut looks = (*cx.handed).clone();
        looks.insert("align".into(), json!(side));
        cx.handed = std::sync::Arc::new(looks);
        m.insert(
            "content".into(),
            if whole {
                Value::Array(all)
            } else {
                all.into_iter().next().unwrap_or(Value::Null)
            },
        );
        let (mut shape, par) = crate::shape::decode_shape("textbox", &m, cx, true)?;
        shape.spec.decorative = spoken_in(&shape.spec.content).is_empty();
        Some(Made::block(Block::Par(Par {
            text: Inline(vec![Inl::Shape(Box::new(shape))]),
            par,
            ..Par::default()
        })))
    }
}

/// A block that stands at the top or bottom of the page, with the text
/// around it.
pub(crate) fn afloat(
    block: Block,
    bottom: bool,
    page: bool,
    clearance: Option<Size>,
    cx: &Cx,
) -> Block {
    let mut t = crate::arrange::held(Content(vec![block]));
    t.role.afloat = Some(Afloat {
        bottom,
        page,
        clearance: clearance.map_or(1.5 * cx.em, |s| s.0.0),
    });
    Block::Table(Box::new(t))
}

/// The word that stands under a bar, for those who have the text read out.
fn redacted_word(lang: Option<&str>) -> &'static str {
    match lang.unwrap_or("en").split(['-', '_']).next() {
        Some("de") => "geschwärzt",
        Some("fr") => "caviardé",
        Some("es") => "tachado",
        Some("it") => "oscurato",
        Some("nl") => "zwartgelakt",
        Some("pt") => "rasurado",
        Some("pl") => "zaczerniono",
        _ => "redacted",
    }
}

/// How many signs a text has, however it is put together.
fn signs(v: &Value, deep: usize) -> usize {
    match v {
        _ if deep > 64 => 0,
        Value::String(s) => s.chars().count(),
        Value::Array(a) => a.iter().map(|v| signs(v, deep + 1)).sum(),
        Value::Object(m) => ["text", "content", "tex"]
            .iter()
            .filter_map(|k| m.get(*k))
            .map(|v| signs(v, deep + 1))
            .sum(),
        _ => 0,
    }
}

impl Redact {
    fn made(&self, map: &Map<String, Value>, cx: &mut Cx, inline: bool) -> Option<Made> {
        let (text, content) = (map.get("text"), map.get("content"));
        if text.is_some() == content.is_some() {
            cx.error("\"redact\" needs either \"text\" or \"content\"", None);
            return None;
        }
        if self.words.is_some_and(|n| !(1..=1000).contains(&n)) {
            cx.key("words", |cx| {
                cx.error("a bar is 1 to 1000 words long", None)
            });
            return None;
        }
        // The properties of the text that stays, as they were written.
        let mut names = Vec::new();
        TextProps::field_names(&mut names);
        let mut props: Map<String, Value> = map
            .iter()
            .filter(|(k, _)| names.contains(&k.replace('-', "_").as_str()))
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        if self.shown {
            let key = if text.is_some() { "text" } else { "content" };
            if let (Some(v), false) = (content, inline) {
                let whole = v.is_array();
                let mut looks = (*cx.handed).clone();
                looks.extend(props.iter().map(|(k, v)| (k.replace('-', "_"), v.clone())));
                cx.handed = std::sync::Arc::new(looks);
                return cx.key(key, |cx| flow_here(children(map), whole, cx, false));
            }
            props.insert("type".into(), json!("span"));
            props.insert(
                "text".into(),
                text.or(content).cloned().unwrap_or(Value::Null),
            );
            return crate::model::decode_inline_object(&props, cx).map(Made::inline);
        }
        let reason = self
            .reason
            .as_deref()
            .map(str::trim)
            .filter(|r| !r.is_empty());
        let fill = map.get("fill").cloned().unwrap_or_else(|| json!("black"));
        match reason {
            None => {
                props.insert("color".into(), fill.clone());
            }
            Some(_) => {
                props.entry("color").or_insert_with(|| json!("white"));
            }
        }
        let word = redacted_word(Some(cx.quoting.lang()));
        let words = match (self.words, text) {
            (Some(n), _) => n as usize,
            (None, Some(t)) => 3 * signs(t, 0).div_ceil(30).clamp(1, 333),
            (None, None) => 1,
        };
        let says = match reason {
            Some(reason) => format!("\u{a0}{reason}\u{a0}"),
            None => vec![word; words].join(" "),
        };
        props.insert("type".into(), json!("span"));
        props.insert("text".into(), json!(says));
        if content.is_some() && !inline {
            let mut m = Map::new();
            m.insert("type".into(), json!("block"));
            m.insert("fill".into(), fill);
            m.insert("inset".into(), json!("0.4em"));
            m.insert(
                "height".into(),
                map.get("height").cloned().unwrap_or_else(|| json!("4cm")),
            );
            m.insert("clip".into(), json!(true));
            m.insert("content".into(), json!([[Value::Object(props)]]));
            return Some(Made::block(Block::Table(Box::new(crate::arrange::boxed(
                &m, cx,
            )))));
        }
        props.insert("highlight".into(), fill);
        crate::model::decode_inline_object(&props, cx).map(Made::inline)
    }
}
