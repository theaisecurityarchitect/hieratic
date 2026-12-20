//! What content roughly takes, worked out from the JSON. Word alone knows
//! where its lines end; this is a guess from the usual width of letters, for
//! what has to have a size before Word sees it. Also here: content made
//! larger or smaller, and content that only keeps its room.

use serde_json::{Map, Value, json};

use crate::values::Length;

/// How deep content is followed.
const DEEPEST: usize = 64;
/// The height of a line, in sizes of its letters.
pub(crate) const LINE: f64 = 1.22 * 1.15;
/// The space below a paragraph.
pub(crate) const BELOW: f64 = 8.0;
/// The sizes of headings by their level.
pub(crate) const HEADINGS: [f64; 9] = [16.0, 13.0, 12.0, 11.0, 11.0, 11.0, 10.0, 10.0, 10.0];

/// The width of a sign, in sizes of the letters.
fn sign(c: char) -> f64 {
    match c {
        'i' | 'j' | 'l' | 'I' | '.' | ',' | ';' | ':' | '\'' | '|' | '!' | ' ' | '\u{a0}' => 0.25,
        'f' | 't' | 'r' | '(' | ')' | '[' | ']' | '-' | '/' | '"' => 0.34,
        'm' | 'w' | 'M' | 'W' | '%' | '@' | '\u{2014}' => 0.84,
        'A'..='Z' => 0.6,
        // Scripts whose signs fill a square.
        '\u{1100}'..='\u{11ff}' | '\u{2e80}'..='\u{d7ff}' | '\u{f900}'..='\u{faff}' => 1.0,
        '\u{fe30}'..='\u{fe6f}' | '\u{ff00}'..='\u{ff60}' | '\u{1f300}'..='\u{3ffff}' => 1.0,
        '\u{300}'..='\u{36f}' | '\u{200b}'..='\u{200f}' => 0.0,
        _ => 0.52,
    }
}

/// How wide a text is in one line, in points.
pub(crate) fn wide(text: &str, size: f64) -> f64 {
    text.chars().map(sign).sum::<f64>() * size
}

/// A length as it is written, if it is one that does not depend on what is
/// around; a share of `room`, if that is given.
pub(crate) fn length(v: &Value, em: f64, room: Option<f64>) -> Option<f64> {
    match v {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => {
            let t = s.trim();
            if let Some(n) = t.strip_suffix("em") {
                n.trim().parse::<f64>().ok().map(|n| n * em)
            } else if let Some(n) = t.strip_suffix('%') {
                Some(n.trim().parse::<f64>().ok()? / 100.0 * room?)
            } else {
                Length::parse(t).ok().map(|l| l.0)
            }
        }
        _ => None,
    }
    .filter(|v| v.is_finite())
}

/// A property by its name, also with a hyphen.
fn get<'v>(m: &'v Map<String, Value>, key: &str) -> Option<&'v Value> {
    m.get(key).or_else(|| m.get(&key.replace('_', "-")))
}

fn tag(m: &Map<String, Value>) -> String {
    crate::model::usual_tag(m)
}

/// The sizes of letters that styles set.
pub(crate) type Styles = std::collections::BTreeMap<String, f64>;

/// The size of the letters of an element that its style or its kind sets, if
/// it is not that of the text around.
pub(crate) fn usual(tag: &str, m: &Map<String, Value>, styles: &Styles) -> Option<f64> {
    let named = |n: &str| styles.get(n).copied();
    if let Some(size) = m.get(QUOTED).and_then(Value::as_f64) {
        return Some(size);
    }
    if let Some(size) = m.get("style").and_then(Value::as_str).and_then(named) {
        return Some(size);
    }
    match tag {
        "paragraph" => named("normal"),
        "heading" => {
            let level = m.get("level").and_then(Value::as_u64).unwrap_or(1);
            let own = named(&format!("heading{level}")).or_else(|| named("heading"));
            own.or(Some(HEADINGS[(level.clamp(1, 9) - 1) as usize]))
        }
        "title" => named("title").or(Some(26.0)),
        "quote" if m.get("block") != Some(&Value::Bool(false)) => named("quote"),
        "list" | "enum" | "terms" => named("list"),
        "code" => named("code").or(Some(9.5)),
        _ => None,
    }
}

/// What knows how large pictures are.
pub(crate) type Pictures<'p> = &'p dyn Fn(&str) -> Option<(f64, f64)>;

/// What the size of a heading comes from: only from the box it is in, if that
/// says one.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Head {
    /// From its own style.
    No,
    /// From a box around all that is made larger, which has this size.
    Around(f64),
    /// From a box that is made larger itself.
    Within,
}

impl Head {
    pub(crate) fn of(cx: &crate::decode::Cx) -> Self {
        cx.head_size.map_or(Self::No, Self::Around)
    }
}

/// The key under which a quotation says the size its style has, made larger.
/// No document can hold it.
pub(crate) const QUOTED: &str = "\u{0}quoted";

/// The key under which a figure says the size of its caption, made larger.
pub(crate) const CAPTION: &str = "\u{0}caption";

/// The size a style of Word has here if nobody says one.
pub(crate) fn built_in(style: &str) -> Option<f64> {
    Some(match style {
        "title" => 26.0,
        "subtitle" => 14.0,
        "toc_heading" => HEADINGS[0],
        "code" => 9.5,
        "caption" | "header" | "footer" | "footnote" | "endnote" => 9.0,
        _ => {
            let level = style.strip_prefix("heading")?.parse::<usize>().ok()?;
            *HEADINGS.get(level.checked_sub(1)?)?
        }
    })
}

/// The size of captions, if nothing around them counts for more.
pub(crate) fn caption(styles: &Styles) -> f64 {
    styles.get("caption").copied().unwrap_or(9.0)
}

/// The style that plain paragraphs in an element have.
pub(crate) fn styled(tag: &str) -> Option<&'static str> {
    match tag {
        "quote" => Some("quote"),
        "list" | "enum" | "terms" => Some("list"),
        _ => None,
    }
}

/// Measures content.
pub(crate) struct Rough<'p> {
    pub pictures: Pictures<'p>,
    pub styles: &'p Styles,
    /// The width there is.
    pub room: f64,
    /// Whether an element around says a size, which counts for more than that
    /// of a style.
    pub said: bool,
    /// The size of the text around, in points.
    pub em: f64,
    /// The size of text that no style around counts for: lists do not take
    /// that of the quotation or the header they stand in.
    pub plain: f64,
    /// What the size of headings comes from.
    pub head: Head,
    /// Whether this is what stands right in a quotation, whose style then
    /// counts for plain paragraphs.
    pub quoted: bool,
    /// Whether this stands in a line of text, where no style of paragraphs
    /// counts.
    pub line: bool,
    /// How many pieces of blanks may still be written.
    pub blanks: std::cell::Cell<usize>,
}

/// The most pieces of blanks in the place of one hidden content: some
/// hundred pages.
pub(crate) const MOST_BLANKS: usize = 400_000;

/// Whether an element says how large the text in it is and hands that on to
/// headings: boxes, lists, tables and their rows.
fn is_box(tag: &str) -> bool {
    matches!(
        tag,
        "" | "list"
            | "enum"
            | "table"
            | "grid"
            | "cell"
            | "block"
            | "pad"
            | "stack"
            | "terms"
            | "figure"
            | "columns"
    )
}

fn is_shape(tag: &str) -> bool {
    crate::shape::is_drawn(tag) && !matches!(tag, "group" | "barcode")
}

impl Rough<'_> {
    /// The size an element has from its style or its kind, if nothing around
    /// it counts for more.
    fn usual(&self, tag: &str, m: &Map<String, Value>) -> Option<f64> {
        if self.line {
            let style = m.get("style").and_then(Value::as_str);
            return style
                .filter(|_| !self.said)
                .and_then(|s| self.styles.get(s).copied());
        }
        if matches!(tag, "heading" | "title") {
            return match self.head {
                Head::No => usual(tag, m, self.styles),
                Head::Around(size) => Some(size),
                Head::Within => None,
            };
        }
        let plain = tag == "paragraph" && !m.contains_key("style");
        if self.said || (self.quoted && plain) {
            return None;
        }
        usual(tag, m, self.styles)
    }

    /// The size of what is in an element that says none itself.
    fn taken(&self, tag: &str, m: &Map<String, Value>) -> Option<f64> {
        let plain = self.quoted && !self.said && is_box(tag) && !matches!(tag, "" | "figure");
        let plain = plain.then_some(self.plain);
        self.usual(tag, m).or(plain)
    }

    /// What measures the content of an element.
    fn inside(&self, tag: &str, m: &Map<String, Value>) -> Rough<'_> {
        let sized = get(m, "size").is_some();
        let text = matches!(tag, "paragraph" | "heading" | "title");
        let plain = self.quoted && !self.said && is_box(tag) && styled(tag).is_none();
        let plain = plain && !matches!(tag, "" | "figure");
        Rough {
            pictures: self.pictures,
            styles: self.styles,
            room: self.room,
            em: get(m, "size")
                .and_then(|v| {
                    // In a box the style around does not count.
                    let around = if plain { self.plain } else { self.em };
                    length(v, around, Some(around))
                })
                .or_else(|| self.taken(tag, m))
                .unwrap_or(self.em),
            plain: self.plain,
            said: self.said
                || sized
                || (is_shape(tag) && self.quoted)
                || (text && (self.quoted || usual(tag, m, self.styles).is_some())),
            head: if is_shape(tag) {
                Head::No
            } else if (sized || self.said) && is_box(tag) {
                Head::Within
            } else {
                self.head
            },
            quoted: if crate::moved::is_moved(tag) || matches!(tag, "" | "figure") {
                self.quoted
            } else {
                styled(tag).is_some()
                    && !self.said
                    && !sized
                    && usual(tag, m, self.styles).is_some()
            },
            line: self.line && !is_shape(tag),
            blanks: std::cell::Cell::new(self.blanks.get()),
        }
    }

    /// The same in a line of text.
    fn in_line(&self) -> Rough<'_> {
        Rough {
            line: true,
            blanks: std::cell::Cell::new(self.blanks.get()),
            ..*self
        }
    }

    /// Adds the width of what stands in a line; the last entry is the line
    /// that is open.
    fn line(&self, v: &Value, em: f64, deep: usize, out: &mut Vec<(f64, f64)>) {
        if deep > DEEPEST {
            return;
        }
        let mut add = |w: f64, h: f64| {
            if let Some(last) = out.last_mut() {
                *last = (last.0 + w, last.1.max(h));
            }
        };
        match v {
            Value::String(s) => {
                let mut parts = s.split('\n');
                add(wide(parts.next().unwrap_or_default(), em), em * LINE);
                out.extend(parts.map(|s| (wide(s, em), em * LINE)));
            }
            Value::Number(n) => add(wide(&n.to_string(), em), em * LINE),
            Value::Array(a) => a.iter().for_each(|v| self.line(v, em, deep + 1, out)),
            Value::Object(m) => {
                let own = get(m, "size")
                    .and_then(|v| length(v, em, None))
                    .unwrap_or(em);
                match tag(m).as_str() {
                    "linebreak" | "br" | "line_break" => out.push((0.0, em * LINE)),
                    "tab" => add(36.0, em * LINE),
                    "footnote" | "endnote" | "mark" | "index_entry" => {}
                    "image" | "picture" | "img" | "rect" | "circle" | "ellipse" | "shape"
                    | "polygon" | "curve" | "textbox" | "barcode" | "group" | "line" => {
                        let (w, h) = self.drawn(m, em, None);
                        add(w, h);
                    }
                    _ => {
                        for key in ["text", "content", "value", "tex"] {
                            if let Some(v) = m.get(key) {
                                return self.line(v, own, deep + 1, out);
                            }
                        }
                        add(2.0 * em, em * LINE);
                    }
                }
            }
            _ => {}
        }
    }

    /// The size of a picture or a shape.
    pub(crate) fn drawn(&self, m: &Map<String, Value>, em: f64, room: Option<f64>) -> (f64, f64) {
        // Nothing larger is drawn.
        let fit = |v: f64| v.clamp(0.0, crate::shape::MAX_SIDE);
        let by = m.get(LARGER).and_then(Value::as_f64).unwrap_or(1.0);
        // The text around is larger already.
        let (w, h) = self.drawn_freely(m, em / by, room);
        let (w, h) = (w * by, h * by);
        (fit(w), fit(h))
    }

    fn drawn_freely(&self, m: &Map<String, Value>, em: f64, room: Option<f64>) -> (f64, f64) {
        let em = match get(m, "size").and_then(|v| length(v, em, Some(em))) {
            Some(size) if size > 0.0 && tag(m) != "polygon" => size,
            _ => em,
        };
        let read = |key: &str| get(m, key).and_then(|v| length(v, em, room));
        let round = matches!(tag(m).as_str(), "circle" | "ellipse");
        if let Some(r) = read("radius").filter(|_| round) {
            return (2.0 * r, 2.0 * r);
        }
        if let Some(w) = read("width").filter(|_| tag(m) == "circle") {
            return (w, w);
        }
        let size = read("size").filter(|_| tag(m) == "polygon");
        let (w, h) = (read("width").or(size), read("height").or(size));
        let own = get(m, "src")
            .or_else(|| get(m, "source"))
            .and_then(Value::as_str)
            .and_then(|s| (self.pictures)(s));
        let usual = match tag(m).as_str() {
            "barcode" => (95.0, 60.0),
            "line" => (read("length").unwrap_or(room.unwrap_or(72.0)), 1.0),
            _ => (room.unwrap_or(72.0), 0.6 * room.unwrap_or(72.0)),
        };
        let (ow, oh) = own.unwrap_or(usual);
        match (w, h) {
            (Some(w), Some(h)) => (w, h),
            (Some(w), None) if own.is_some() || !m.contains_key("content") => {
                (w, w * oh / ow.max(0.1))
            }
            (Some(w), None) => {
                let (across, down) = crate::room::sides(get(m, "inset"), em, crate::shape::INSET);
                // The largest box in something round.
                let share = if round {
                    std::f64::consts::FRAC_1_SQRT_2
                } else {
                    1.0
                };
                let (_, high) = self.blocks(&m["content"], em, w * share - across, 1);
                (w, (high + down) / share)
            }
            (None, Some(h)) => (h * ow / oh.max(0.1), h),
            (None, None) => {
                let much = room.map_or(1.0, |r| (r / ow.max(0.1)).min(1.0));
                (ow * much, oh * much)
            }
        }
    }

    /// A paragraph: its width in one line, and its height in a column.
    fn par(&self, v: &Value, em: f64, room: f64) -> (f64, f64) {
        let mut lines = vec![(0.0, em * LINE)];
        self.line(v, em, 0, &mut lines);
        let wide = lines.iter().map(|l| l.0).fold(0.0, f64::max);
        // Some room is lost where a word goes to the next line.
        let room = (room - em).max(em);
        let high = lines
            .iter()
            .map(|(w, h)| {
                let rows = if *w <= room + em {
                    1.0
                } else {
                    (w / room).ceil()
                };
                rows * h
            })
            .sum();
        (wide, high)
    }

    /// Blocks: the width they would like, and the height they need in a
    /// column of the width `room`.
    pub(crate) fn blocks(&self, v: &Value, em: f64, room: f64, deep: usize) -> (f64, f64) {
        if deep > DEEPEST {
            return (0.0, 0.0);
        }
        let room = room.max(em);
        match v {
            Value::Array(all) => {
                let mut sum: (f64, f64) = (0.0, 0.0);
                for v in all {
                    let (w, h) = self.block(v, em, room, deep + 1);
                    sum = (sum.0.max(w), sum.1 + h);
                }
                sum
            }
            v => self.block(v, em, room, deep + 1),
        }
    }

    /// The width content needs at least: that of the longest word, and of what
    /// has a width of its own.
    pub(crate) fn least(&self, v: &Value, em: f64, deep: usize) -> f64 {
        if deep > DEEPEST {
            return 0.0;
        }
        match v {
            Value::String(s) => s
                .split_whitespace()
                .map(|w| wide(w, em))
                .fold(0.0, f64::max),
            Value::Array(a) => a
                .iter()
                .map(|v| self.least(v, em, deep + 1))
                .fold(0.0, f64::max),
            Value::Object(m) => {
                let fixed = get(m, "width").and_then(|v| length(v, em, None));
                if let Some(w) = fixed {
                    return w;
                }
                let em = get(m, "size")
                    .and_then(|v| length(v, em, None))
                    .or_else(|| self.taken(&tag(m), m))
                    .unwrap_or(em);
                let inner = self.inside(&tag(m), m);
                m.iter()
                    .filter(|(k, _)| HOLDS.contains(&k.as_str()))
                    .map(|(_, v)| inner.least(v, em, deep + 1))
                    .fold(0.0, f64::max)
            }
            _ => 0.0,
        }
    }

    fn block(&self, v: &Value, em: f64, room: f64, deep: usize) -> (f64, f64) {
        let Value::Object(m) = v else {
            let (w, h) = self.par(v, em, room);
            return (w, h + BELOW);
        };
        let own = get(m, "size").and_then(|v| length(v, em, None));
        let size = own.or_else(|| self.taken(&tag(m), m)).unwrap_or(em);
        self.inside(&tag(m), m).element(m, (em, size), room, deep)
    }

    /// The same for an element in text of the size `em` whose own is `size`.
    fn element(
        &self,
        m: &Map<String, Value>,
        (em, size): (f64, f64),
        room: f64,
        deep: usize,
    ) -> (f64, f64) {
        let read = |key: &str| get(m, key).and_then(|v| length(v, em, Some(room)));
        let space = |usual: f64| read("above").unwrap_or(0.0) + read("below").unwrap_or(usual);
        let text = || {
            m.get("text")
                .or_else(|| m.get("content"))
                .unwrap_or(&Value::Null)
        };
        let null = Value::Null;
        match tag(m).as_str() {
            "heading" | "title" => {
                let (w, h) = self.par(text(), size, room);
                (w * 1.06, h + space(6.0) + 12.0)
            }
            "list" | "enum" | "terms" => {
                let items = m.get("items").unwrap_or(&null);
                let mut sum: (f64, f64) = (0.0, space(BELOW));
                // The sign hangs out to the left of the words; a term stands
                // in their first line.
                let own = |key: &str| get(m, key).and_then(|v| length(v, size, Some(room)));
                let terms = tag(m) == "terms";
                let at = if terms {
                    let hanging = own("hanging_indent").or(own("hanging"));
                    own("indent").unwrap_or(0.0).max(0.0) + hanging.unwrap_or(22.0).max(0.0)
                } else {
                    own("indent").unwrap_or(18.0).max(0.0)
                        + own("body_indent").unwrap_or(18.0).max(3.0)
                };
                for item in items.as_array().into_iter().flatten() {
                    let term = item.get("term").filter(|_| terms);
                    let term = term.map_or(0.0, |t| self.par(t, size, room).0 * 1.1 + size);
                    let item = match item {
                        Value::Object(i) if !i.contains_key("type") => i
                            .get("content")
                            .or_else(|| i.get("text"))
                            .or_else(|| i.get("description")),
                        other => Some(other),
                    };
                    let (w, h) = self.blocks(item.unwrap_or(&null), size, room - at, deep + 1);
                    sum = (
                        sum.0.max(w + at.max(term)),
                        sum.1 + (h - BELOW).max(size * LINE),
                    );
                }
                sum
            }
            "table" | "grid" => {
                let rows = ["header", "rows", "footer"].map(|k| m.get(k).and_then(Value::as_array));
                let rows: Vec<&Value> = rows.into_iter().flatten().flatten().collect();
                let cells = |row: &&Value| -> Vec<Value> {
                    let row = match row {
                        Value::Object(r) => r.get("cells").unwrap_or(&null),
                        other => other,
                    };
                    row.as_array().cloned().unwrap_or_default()
                };
                let count = rows
                    .iter()
                    .map(|r| cells(r).len())
                    .max()
                    .unwrap_or(1)
                    .max(1);
                let column = room / count as f64 - 11.0;
                let mut widths = vec![0.0f64; count];
                let mut high = space(0.0);
                for row in &rows {
                    let mut most = size * LINE;
                    for (i, cell) in cells(row).iter().enumerate() {
                        let cell = match cell {
                            Value::Object(c) if !c.contains_key("type") => {
                                c.get("content").unwrap_or(&null)
                            }
                            other => other,
                        };
                        let (w, h) = self.blocks(cell, size, column, deep + 1);
                        widths[i] = widths[i].max(w + 11.0);
                        most = most.max(h - BELOW);
                    }
                    high += most + 2.0;
                }
                (read("width").unwrap_or(widths.iter().sum()), high)
            }
            "image" | "picture" | "img" | "rect" | "circle" | "ellipse" | "shape" | "polygon"
            | "curve" | "textbox" | "barcode" | "group" | "line" | "chart" | "diagram" => {
                let (w, h) = self.drawn(m, size, Some(room));
                (w, h + space(BELOW))
            }
            "space" => (0.0, read("amount").unwrap_or(12.0)),
            // Entries below each other, or side by side.
            "stack" => {
                let items = m.get("items").and_then(Value::as_array);
                let items = items.map_or(&[][..], Vec::as_slice);
                let gap = read("spacing").unwrap_or(0.0);
                let dir = get(m, "dir").and_then(Value::as_str).unwrap_or("ttb");
                let between = gap * items.len().saturating_sub(1) as f64;
                let mut sum: (f64, f64) = (0.0, 0.0);
                if matches!(dir, "ltr" | "rtl" | "left" | "right") {
                    for v in items {
                        let (w, h) = self.blocks(v, size, room, deep + 1);
                        sum = (sum.0 + w, sum.1.max(h));
                    }
                    sum.0 += between;
                } else {
                    for v in items {
                        let (w, h) = self.blocks(v, size, room, deep + 1);
                        sum = (sum.0.max(w), sum.1 + (h - BELOW).max(0.0));
                    }
                    sum.1 += between + BELOW;
                }
                (sum.0, sum.1 + space(0.0))
            }
            // Columns share the height of what is in them.
            "columns" => {
                let count = ["count", "columns"]
                    .iter()
                    .find_map(|k| m.get(*k)?.as_u64());
                let count = count.unwrap_or(2).clamp(1, 45) as f64;
                let column = (room - 20.0 * (count - 1.0)) / count;
                let (_, h) = self.blocks(text(), size, column, deep + 1);
                (room, h / count + em * LINE + space(0.0))
            }
            "figure" => {
                let (w, h) = self.blocks(text(), size, room, deep + 1);
                let caption = m.get("caption").map(|c| self.par(c, size, room));
                let (cw, ch) = caption.unwrap_or_default();
                (w.max(cw), h + ch + BELOW + space(0.0))
            }
            "divider" => (0.0, 10.0),
            "pagebreak" | "colbreak" | "flush" | "mark" => (0.0, 0.0),
            // The version that will be taken.
            "choose" => {
                let options = m.get("options").and_then(Value::as_array);
                let options = options.map_or(&[][..], Vec::as_slice);
                let wide = read("width").unwrap_or(room);
                let high = get(m, "height").and_then(|v| length(v, size, None));
                let mut last = (0.0, 0.0);
                for v in options {
                    last = self.blocks(v, size, wide, deep + 1);
                    if high.is_none_or(|h| last.1 - BELOW <= h) && self.least(v, size, deep) <= wide
                    {
                        break;
                    }
                }
                last
            }
            "fit" => {
                let wide = read("width").unwrap_or(room);
                let (w, h) = self.blocks(text(), size, wide, deep + 1);
                let high = get(m, "height").and_then(|v| length(v, size, None));
                (w, high.map_or(h, |high| h.min(high + BELOW)))
            }
            "redact" if m.contains_key("content") => {
                let high = get(m, "height").and_then(|v| length(v, size, None));
                (room, high.unwrap_or(113.4) + BELOW)
            }
            "quote" if m.get("block") != Some(&Value::Bool(false)) => {
                // Its style indents it by a centimetre on both sides.
                let aside = 57.0;
                let (w, h) = self.blocks(text(), size, room - aside, deep + 1);
                let who = m.get("attribution").map_or((0.0, 0.0), |who| {
                    let (w, h) = self.par(who, size, room - aside);
                    (w + 2.0 * size, h + BELOW + 6.0)
                });
                (w.max(who.0) + aside, h + who.1 + 6.0)
            }
            "place" if m.get("float") != Some(&Value::Bool(true)) => (0.0, 0.0),
            _ => {
                let inset = match get(m, "inset") {
                    Some(Value::Object(i)) => {
                        let most = i.values().filter_map(|v| length(v, size, None));
                        most.fold(0.0, f64::max)
                    }
                    Some(v) => length(v, size, None).unwrap_or(0.0),
                    None => 0.0,
                };
                let wide = read("width").unwrap_or(room) - 2.0 * inset;
                let inner = text();
                let (w, h) = if m.contains_key("content") {
                    self.blocks(inner, size, wide, deep + 1)
                } else {
                    let (w, h) = self.par(inner, size, wide);
                    (w, h + BELOW)
                };
                let w = read("width").unwrap_or(w + 2.0 * inset);
                let h = read("height").map_or(h, |least| h.max(least));
                (w, h + 2.0 * inset + space(0.0))
            }
        }
    }
}

/// What is a length that grows with the content.
const LENGTHS: &[&str] = &[
    "size",
    "width",
    "height",
    "radius",
    "inset",
    "outset",
    "gap",
    "above",
    "below",
    "gutter",
    "column_gutter",
    "row_gutter",
    "indent",
    "indent_end",
    "first_line_indent",
    "hanging_indent",
    "thickness",
    "tracking",
    "baseline_shift",
    "length",
    "columns",
    "rows_height",
    "leading",
    "points",
    "x",
    "y",
    "dx",
    "dy",
    "distance",
    "amount",
    "spacing",
    "padding",
    "row_heights",
];

/// How wide a column of text is taken to be where nothing tells it.
const WIDE: f64 = 450.0;

/// What holds further content.
const HOLDS: &[&str] = &[
    "content",
    "text",
    "items",
    "rows",
    "header",
    "footer",
    "cells",
    "elements",
    "caption",
    "term",
    "description",
    "title",
    "options",
    "attribution",
];

/// Makes lengths larger. A share or a number of columns stays.
pub(crate) fn longer(v: &mut Value, by: f64, deep: usize) {
    if deep > DEEPEST {
        return;
    }
    match v {
        Value::Number(n) => {
            // What is too large for a number stays, and is refused.
            if let Some(f) = n.as_f64()
                && (f * by).is_finite()
            {
                *v = json!(f * by);
            }
        }
        Value::String(s) => {
            if let Ok(l) = Length::parse(s) {
                *v = json!(format!("{:.4}pt", l.0 * by));
            }
        }
        Value::Array(a) => a.iter_mut().for_each(|v| longer(v, by, deep + 1)),
        Value::Object(m) => m.values_mut().for_each(|v| longer(v, by, deep + 1)),
        _ => {}
    }
}

/// The key under which an element says how much larger it is drawn as a whole.
/// No key in a document can be taken for it: it is read only where it was set.
pub(crate) const LARGER: &str = "\u{0}larger";

/// Whether an element is drawn and has a size of its own, so that a group can
/// make it larger as a whole.
pub(crate) fn is_whole(m: &Map<String, Value>) -> bool {
    let share = |key: &str| {
        let v = get(m, key).and_then(Value::as_str);
        v.is_some_and(|s| s.trim().ends_with('%'))
    };
    let tag = tag(m);
    let fixed = |key: &str| get(m, key).is_some_and(|v| v.as_str() != Some("auto"));
    let sized = match tag.as_str() {
        "group" | "barcode" | "curve" | "polygon" | "circle" => true,
        // A group does not fit a shape to its words.
        "rect" | "textbox" | "ellipse" | "shape" => {
            fixed("width") && (fixed("height") || !m.contains_key("content"))
        }
        "line" => has_end(m) || fixed("length"),
        _ => false,
    };
    sized && !share("width") && !share("length")
}

/// Whether a line says where it ends. "end" can also be what stands there.
pub(crate) fn has_end(m: &Map<String, Value>) -> bool {
    get(m, "to").is_some() || get(m, "end").is_some_and(Value::is_array)
}

/// Makes content larger or smaller. What has a size of its own from its
/// style or by its nature says it then.
pub(crate) fn grow(v: &mut Value, by: f64, rough: &Rough, deep: usize) {
    if deep > DEEPEST {
        return;
    }
    match v {
        // A list among blocks is a paragraph.
        Value::Array(a) => a.iter_mut().for_each(|v| {
            if v.is_array() {
                grow(v, by, &rough.in_line(), deep + 1);
            } else {
                grow(v, by, rough, deep + 1);
            }
        }),
        // Notes stand at the end of the page in a size of their own.
        Value::Object(m) if matches!(tag(m).as_str(), "footnote" | "endnote") => {}
        Value::Object(m) if is_whole(m) => {
            let before = m.get(LARGER).and_then(Value::as_f64).unwrap_or(1.0);
            m.insert(LARGER.into(), json!(before * by));
        }
        // Its width is a share, and what is in it follows.
        Value::Object(m) if tag(m) == "group" => {}
        Value::Object(m) => {
            let tag = tag(m);
            let own = rough.usual(&tag, m);
            let inner = rough.inside(&tag, m);
            if let Some(size) = m.get(QUOTED).and_then(Value::as_f64) {
                m.insert(QUOTED.into(), json!(size * by));
            } else if styled(&tag).is_some()
                && !rough.line
                && !rough.said
                && get(m, "size").is_none()
                && let Some(size) = usual(&tag, m, rough.styles)
            {
                m.insert(QUOTED.into(), json!(size * by));
            }
            if tag == "figure"
                && let Some(v) = m.get_mut("caption")
            {
                let usual = if inner.said {
                    inner.em
                } else {
                    caption(rough.styles)
                };
                let within = Rough {
                    em: usual,
                    said: true,
                    line: true,
                    ..rough.inside("", &Map::new())
                };
                grow(v, by, &within, deep + 1);
                let before = m.get(CAPTION).and_then(Value::as_f64).unwrap_or(usual);
                m.insert(CAPTION.into(), json!(before * by));
            }
            let rough = &inner;
            if tag == "image" && get(m, "width").is_none() && get(m, "height").is_none() {
                let (w, _) = rough.drawn(m, 11.0, Some(rough.room));
                m.insert("width".into(), json!(w));
            }
            for (key, v) in m.iter_mut() {
                let key = key.replace('-', "_");
                if tag == "figure" && key == "caption" {
                    continue;
                }
                // A number of columns is no length.
                let count = key == "columns" && v.is_number();
                // Where `x` and `y` are words or data, they stay.
                if matches!(tag.as_str(), "chart" | "diagram")
                    && !matches!(&*key, "width" | "height" | "size")
                {
                    continue;
                }
                if LENGTHS.contains(&&*key) && !count {
                    longer(v, by, deep + 1);
                } else if HOLDS.contains(&&*key) {
                    let words = matches!(&*key, "text" | "term" | "attribution");
                    if words && !crate::moved::is_moved(&tag) {
                        grow(v, by, &rough.in_line(), deep + 1);
                    } else {
                        grow_in(v, by, rough, listed(&key), deep + 1);
                    }
                }
            }
            if !m.contains_key("size")
                && styled(&tag).is_none()
                && let Some(size) = own
            {
                m.insert("size".into(), json!(size * by));
            }
        }
        _ => {}
    }
}

/// How many lists stand around the blocks in what has this name: the entries
/// of a list, the rows of a table and the cells in them.
fn listed(key: &str) -> usize {
    match key {
        "rows" | "header" | "footer" => 2,
        "items" | "cells" | "options" => 1,
        _ => 0,
    }
}

/// Makes the blocks in some lists larger.
fn grow_in(v: &mut Value, by: f64, rough: &Rough, lists: usize, deep: usize) {
    match v {
        Value::Array(a) if lists > 0 && deep < DEEPEST => {
            a.iter_mut()
                .for_each(|v| grow_in(v, by, rough, lists - 1, deep + 1));
        }
        v => grow(v, by, rough, deep),
    }
}

/// What is kept of content that only keeps its room: how large it is and how
/// it is arranged. Everything else, such as names, links and descriptions,
/// would tell what is hidden.
const KEPT: &[&str] = &[
    "type",
    "size",
    "weight",
    "width",
    "height",
    "radius",
    "inset",
    "gap",
    "above",
    "below",
    "align",
    "justify",
    "columns",
    "column_gutter",
    "row_gutter",
    "indent",
    "indent_end",
    "first_line_indent",
    "hanging_indent",
    "line_spacing",
    "tracking",
    "colspan",
    "rowspan",
    "level",
    "tight",
    "breakable",
    "direction",
    "dir",
    "spacing",
    "padding",
    "amount",
    "row_heights",
];

/// The first name in content that is no element.
pub(crate) fn unknown(v: &Value, deep: usize) -> Option<String> {
    if deep > DEEPEST {
        return None;
    }
    match v {
        Value::Array(a) => a.iter().find_map(|v| unknown(v, deep + 1)),
        Value::Object(m) => {
            let tag = tag(m);
            if !tag.is_empty() && !crate::model::is_element(&tag) {
                return Some(tag);
            }
            let within = m.iter().filter(|(k, _)| HOLDS.contains(&k.as_str()));
            within
                .filter(|(_, v)| v.is_array() || v.is_object())
                .find_map(|(_, v)| unknown(v, deep + 1))
        }
        _ => None,
    }
}

/// Blanks as wide as `points`, in text of the size `em`. They come in pieces
/// of two sizes, so that they do not tell how long single words are.
fn blanks(points: f64, em: f64, rough: &Rough) -> Value {
    if points <= 0.0 {
        return json!("");
    }
    // A blank is about a quarter of the size wide.
    let count = (points / em / 2.0).ceil().clamp(1.0, 20_000.0) as usize;
    let left = rough.blanks.get();
    let count = count.min(left);
    rough.blanks.set(left - count);
    json!(vec!["\u{a0}".repeat(8); count].join(" "))
}

/// Room for what stands in a line: blanks, line breaks, and what is drawn.
fn blank_line(v: &Value, rough: &Rough, out: &mut Vec<Value>, deep: usize) {
    let around = rough.em.max(1.0);
    let drawn = |v: &Value| matches!(v, Value::Object(m) if DRAWN.contains(&tag(m).as_str()));
    let mut lines = vec![(0.0, 0.0)];
    let flush = |lines: &mut Vec<(f64, f64)>, out: &mut Vec<Value>| {
        for (i, (w, h)) in lines.iter().enumerate() {
            if i > 0 {
                out.push(json!({ "type": "linebreak" }));
            }
            // Something drawn can be lower than any text.
            let em = (h / LINE).max(5.0);
            if *w > 0.0 && (em - around).abs() < 0.5 {
                out.push(blanks(*w, em, rough));
            } else if *w > 0.0 {
                let size = format!("{:.2}em", em / around);
                out.push(json!({ "type": "span", "size": size, "text": blanks(*w, em, rough) }));
            }
        }
        *lines = vec![(0.0, 0.0)];
    };
    match v {
        Value::Array(a) if a.iter().any(drawn) && deep < DEEPEST => {
            for v in a {
                if drawn(v) {
                    flush(&mut lines, out);
                    out.push(blank(v, rough, deep + 1, true));
                } else {
                    rough.line(v, around, deep + 1, &mut lines);
                }
            }
        }
        v => rough.line(v, around, deep, &mut lines),
    }
    flush(&mut lines, out);
}

/// The rows of a table without what stands in them.
fn blank_rows(v: &Value, rough: &Rough, deep: usize) -> Value {
    let Value::Array(rows) = v else {
        return blank(v, rough, deep, false);
    };
    let cells = |cells: &Vec<Value>| -> Value {
        let cell = |v: &Value| blank(v, rough, deep + 1, false);
        cells.iter().map(cell).collect()
    };
    rows.iter()
        .map(|row| match row {
            Value::Array(a) => cells(a),
            Value::Object(m) => {
                let mut out = Map::new();
                for (key, v) in m {
                    if let (true, Value::Array(a)) = (key == "cells", v) {
                        out.insert(key.clone(), cells(a));
                    } else if KEPT.contains(&key.as_str()) {
                        out.insert(key.clone(), v.clone());
                    }
                }
                Value::Object(out)
            }
            _ => Value::Null,
        })
        .collect()
}

const DRAWN: &[&str] = &[
    "rect", "circle", "ellipse", "shape", "polygon", "curve", "textbox", "line", "barcode",
    "image", "chart", "diagram", "group",
];

/// Takes what can be read out of content, and leaves as much room. With
/// `inline` it stands in a line.
pub(crate) fn blank(v: &Value, rough: &Rough, deep: usize, inline: bool) -> Value {
    let around = rough.em;
    if deep > DEEPEST {
        return Value::Null;
    }
    let line = |v: &Value| {
        let mut out = Vec::new();
        blank_line(v, rough, &mut out, deep);
        Value::Array(out)
    };
    match v {
        Value::String(_) | Value::Number(_) | Value::Bool(_) => line(v),
        // A list among blocks is a paragraph.
        Value::Array(_) if inline => line(v),
        Value::Array(a) => a
            .iter()
            .map(|v| blank(v, rough, deep + 1, v.is_array()))
            .collect(),
        Value::Object(m) => {
            let tag = tag(m);
            if DRAWN.contains(&tag.as_str()) {
                let (w, h) = rough.drawn(m, around, None);
                return json!({
                    "type": "rect", "width": w, "height": h,
                    "fill": "none", "stroke": "none", "decorative": true,
                });
            }
            if inline && !tag.is_empty() {
                return line(v);
            }
            let known = matches!(
                tag.as_str(),
                "" | "paragraph"
                    | "heading"
                    | "list"
                    | "enum"
                    | "table"
                    | "grid"
                    | "block"
                    | "pad"
                    | "stack"
                    | "terms"
                    | "space"
                    | "cell"
            );
            if !known && crate::model::is_text(m) {
                return line(v);
            }
            if !known {
                // A figure, a quotation, a formula: as high as it may be.
                let (_, h) = rough.block(v, around, WIDE, deep);
                return json!({"type": "space", "amount": h.clamp(0.0, 1400.0)});
            }
            let mut out = Map::new();
            let own = rough.usual(&tag, m);
            let outer = rough;
            let inner = outer.inside(&tag, m);
            let rough = &inner;
            for (key, v) in m {
                let k = key.replace('-', "_");
                if KEPT.contains(&&*k) {
                    out.insert(key.clone(), v.clone());
                } else if matches!(&*k, "rows" | "header" | "footer") {
                    out.insert(key.clone(), blank_rows(v, rough, deep + 1));
                } else if HOLDS.contains(&&*k) {
                    let line = inline
                        || matches!(&*k, "text" | "caption" | "term" | "title" | "attribution");
                    out.insert(key.clone(), blank(v, rough, deep + 1, line));
                }
            }
            outer.blanks.set(inner.blanks.get());
            match tag.as_str() {
                // It would stand in the table of contents.
                "heading" => {
                    out.remove("level");
                    out.insert("type".into(), json!("paragraph"));
                    if let Some(size) = own {
                        out.entry("size").or_insert(json!(size));
                    }
                    out.entry("above").or_insert(json!(12));
                }
                "paragraph" => {
                    if let Some(size) = own {
                        out.entry("size").or_insert(json!(size));
                    }
                }
                "terms" => {
                    if let Some(size) = m.get(QUOTED) {
                        out.insert(QUOTED.into(), size.clone());
                    }
                }
                // Lines of a table would show.
                "table" => {
                    out.insert("stroke".into(), json!("none"));
                }
                // Neither would the signs of a list be gone.
                "list" | "enum" => {
                    let items = out.remove("items").unwrap_or(Value::Null);
                    let mut rows = Vec::new();
                    for item in items.as_array().into_iter().flatten() {
                        let item = match item {
                            Value::Object(i) if !i.contains_key("type") => i
                                .get("content")
                                .or_else(|| i.get("text"))
                                .cloned()
                                .unwrap_or(Value::Null),
                            other => other.clone(),
                        };
                        // A line is made of these alone.
                        let words = |v: &Value| {
                            let m = v.as_object();
                            !v.is_array() && m.is_none_or(crate::model::is_text)
                        };
                        let item = match item {
                            Value::Array(a) if !a.iter().all(words) => a,
                            other => vec![json!({"type": "paragraph", "text": other, "below": 0})],
                        };
                        rows.extend(item);
                    }
                    let mut list = json!({"type": "pad", "padding": {"left": 18}, "content": rows});
                    if let Some(size) = out.remove("size") {
                        list["size"] = size;
                    }
                    return list;
                }
                _ => {}
            }
            Value::Object(out)
        }
        _ => Value::Null,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    static STYLES: Styles = Styles::new();

    fn rough() -> Rough<'static> {
        Rough {
            said: false,
            em: 11.0,
            plain: 11.0,
            head: Head::No,
            quoted: false,
            line: false,
            pictures: &|_| None,
            styles: &STYLES,
            room: 450.0,
            blanks: std::cell::Cell::new(MOST_BLANKS),
        }
    }

    #[test]
    fn more_text_is_larger() {
        let r = rough();
        let one = r.blocks(&json!(["word"]), 11.0, 400.0, 0);
        let more = r.blocks(&json!(["word ".repeat(100)]), 11.0, 400.0, 0);
        assert!(more.1 > 4.0 * one.1 && more.0 > 10.0 * one.0);
        assert!((20.0..30.0).contains(&one.0), "{one:?}");
    }

    #[test]
    fn lengths_grow_and_shares_stay() {
        let mut v = json!([{"type": "block", "width": "1cm", "height": "50%"}, "x", {"type": "heading", "text": "a"}, {"type": "barcode", "value": "1"}]);
        grow(&mut v, 2.0, &rough(), 0);
        assert_eq!(v[0]["width"], json!("56.6929pt"));
        assert_eq!(v[0]["height"], json!("50%"));
        // What has a size of its own is made larger as a whole.
        assert_eq!(v[3][LARGER], json!(2.0));
        assert_eq!(v[2]["size"], json!(32.0));
    }

    #[test]
    fn nothing_is_left_of_what_is_hidden() {
        let v = json!([{"type": "heading", "label": "secret", "text": "Secret"}, ["of ", {"type": "link", "to": "https://secret.example", "text": "secrets"}], {"type": "list", "items": ["Secret"]}, {"type": "image", "src": "secret.png", "alt": "Secret"}]);
        let out = blank(&v, &rough(), 0, false).to_string().to_lowercase();
        assert!(!out.contains("secret") && !out.contains("heading"), "{out}");
        // What has no blank of its own leaves as much room.
        let quote = json!([{"type": "quote", "content": ["Secret ".repeat(200)]}]);
        let out = blank(&quote, &rough(), 0, false);
        assert_eq!(out[0]["type"], "space");
        assert!(out[0]["amount"].as_f64().is_some_and(|h| h > 60.0), "{out}");
        let line = json!(["a", {"type": "math", "tex": "secret"}]);
        assert!(
            !blank(&line, &rough(), 0, true)
                .to_string()
                .contains("secret")
        );
        assert_eq!(
            unknown(&json!([["a", {"type": "strng"}]]), 0),
            Some("strng".into())
        );
    }
}
