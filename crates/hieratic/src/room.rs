//! How much room there is where content stands: between the margins of its
//! page, in a column, a cell or a box. Content that is made to fit asks for
//! it while the document is read. Where Word alone knows, as for a table that
//! shares its width out by what is in it, all get the same.

use std::sync::Arc;

use serde_json::{Map, Value, json};

use crate::decode::{Cx, Decode, decode_map};
use crate::model::PageSetup;
use crate::rough::length;
use crate::values::Width;

/// The columns of a table while its cells are read.
#[derive(Debug, Clone, Default)]
pub(crate) struct Grid {
    widths: Arc<Vec<f64>>,
    /// The rows so far, and up to which of them a cell from above takes each
    /// column.
    row: usize,
    taken: Vec<usize>,
    next: usize,
}

/// What a cell keeps free at its left and its right together.
const BESIDE: f64 = 10.8;
/// The least room anything is said to have.
const LEAST: f64 = 12.0;

/// What says how large the pages are.
const SIZES: [&str; 8] = [
    "paper",
    "width",
    "height",
    "landscape",
    "margin",
    "gutter",
    "columns",
    "column_gutter",
];

fn get<'m>(map: &'m Map<String, Value>, key: &str) -> Option<&'m Value> {
    map.get(key)
        .or_else(|| map.get(&key.replace('_', "-")))
        .filter(|v| !v.is_null())
}

/// The setup of the pages that `map` describes. What is wrong with it is said
/// when the page itself is read.
fn setup(map: &Map<String, Value>) -> PageSetup {
    decode_map(map, &mut Cx::new(8, 64), &[])
}

/// Takes over what a page says about its size, over that of the pages before.
/// With `keeps` the margins that are not named stay.
pub(crate) fn page(map: &Map<String, Value>, cx: &mut Cx, keeps: bool) {
    let mut paper = cx.paper.clone();
    if get(map, "paper").is_some() {
        paper.remove("width");
        paper.remove("height");
    }
    let before = setup(&paper).margins();
    for key in SIZES {
        if let Some(v) = get(map, key) {
            paper.insert(key.into(), v.clone());
        }
    }
    if let Some(Value::Object(sides)) = get(map, "margin").filter(|_| keeps) {
        let now = setup(&paper).margins();
        let side = |own: &str, pair: &str, before: i32, now: i32| {
            let named = [own, pair, "rest"].iter().any(|k| sides.contains_key(*k));
            json!(f64::from(if named { now } else { before }) / 20.0)
        };
        let all = json!({
            "left": side("left", "x", before.left, now.left),
            "right": side("right", "x", before.right, now.right),
            "top": side("top", "y", before.top, now.top),
            "bottom": side("bottom", "y", before.bottom, now.bottom),
        });
        paper.insert("margin".into(), all);
    }
    let setup = setup(&paper);
    cx.paper = paper;
    let wide = f64::from(setup.text_width()) / 20.0;
    let high = (f64::from(setup.text_height()) / 20.0).max(LEAST);
    cx.sheet = (wide, high);
    cx.room = (
        match &setup.columns {
            Some(c) => {
                let gap = setup.column_gutter.map_or(35.0, |s| s.0.0);
                narrowest(wide, gap, c)
            }
            None => wide,
        },
        high,
    );
    cx.below_text = f64::from(setup.margins().bottom) / 20.0;
}

/// The width of the narrowest text column.
fn narrowest(wide: f64, gap: f64, columns: &crate::model::PageColumns) -> f64 {
    use crate::model::ColumnWidth::{Fixed, Share};
    let count = f64::from(columns.count.max(1));
    let free = wide - gap * (count - 1.0);
    if columns.widths.is_empty() {
        return (free / count).max(LEAST);
    }
    let (mut fixed, mut shares) = (0.0, 0.0);
    for w in &columns.widths {
        match w {
            Fixed(s) => fixed += s.0.0,
            Share(n) => shares += n,
        }
    }
    let one = (free - fixed).max(0.0) / f64::max(shares, 0.001);
    let widths = columns.widths.iter().map(|w| match w {
        Fixed(s) => s.0.0,
        Share(n) => n * one,
    });
    widths.fold(wide, f64::min).max(LEAST)
}

/// The room at the left and right, and at the top and bottom, that `v` keeps
/// free.
pub(crate) fn sides(v: Option<&Value>, em: f64, usual: f64) -> (f64, f64) {
    let Some(v) = v else {
        return (2.0 * usual, 2.0 * usual);
    };
    if let Value::Object(m) = v {
        let of = |own: &str, pair: &str| {
            [own, pair, "rest"]
                .iter()
                .find_map(|k| length(m.get(*k)?, em, None))
                .unwrap_or(0.0)
        };
        return (
            of("left", "x") + of("right", "x"),
            of("top", "y") + of("bottom", "y"),
        );
    }
    let all = length(v, em, None).unwrap_or(usual);
    (2.0 * all, 2.0 * all)
}

/// The widths of the columns of a table.
fn grid(map: &Map<String, Value>, cx: &Cx) -> Grid {
    let all = get(map, "width")
        .and_then(|v| length(v, cx.em, Some(cx.room.0)))
        .unwrap_or(cx.room.0);
    let cells = |row: &Value| -> usize {
        let cells = match row {
            Value::Object(r) => r.get("cells").and_then(Value::as_array),
            row => row.as_array(),
        };
        let spans = cells.into_iter().flatten().map(|c| {
            let span = c.get("colspan").and_then(Value::as_u64).unwrap_or(1);
            span.clamp(1, 63) as usize
        });
        spans.sum()
    };
    let columns: Vec<Width> = match get(map, "columns") {
        Some(Value::Number(n)) => {
            vec![Width::Auto; n.as_u64().unwrap_or(1).clamp(1, 63) as usize]
        }
        Some(Value::Array(a)) => a
            .iter()
            .take(63)
            .map(|v| Width::decode(v, &mut Cx::new(4, 4)).unwrap_or(Width::Auto))
            .collect(),
        _ => {
            let rows = ["header", "rows", "footer"];
            let rows = rows.iter().filter_map(|k| map.get(*k)?.as_array()?.first());
            vec![Width::Auto; rows.map(cells).max().unwrap_or(1).clamp(1, 63)]
        }
    };
    let gutter = get(map, "column_gutter")
        .or_else(|| get(map, "gutter"))
        .and_then(|v| length(v, cx.em, Some(all)))
        .unwrap_or(0.0);
    let all = all - gutter * (columns.len() as f64 - 1.0);
    let (mut fixed, mut shares, mut autos) = (0.0, 0.0, 0.0);
    for w in &columns {
        match w {
            Width::Fixed(l) => fixed += l.0,
            Width::Ratio(r) => fixed += r * all,
            Width::Fraction(f) => shares += f,
            Width::Auto => autos += 1.0,
        }
    }
    let left = (all - fixed).max(0.0);
    let widths = columns.iter().map(|w| match w {
        Width::Fixed(l) => l.0,
        Width::Ratio(r) => r * all,
        // What is in the others is not known yet.
        Width::Fraction(f) => f / (shares + autos) * left,
        Width::Auto => left / (shares + autos),
    });
    Grid {
        widths: Arc::new(widths.collect()),
        ..Grid::default()
    }
}

impl Grid {
    /// A row begins.
    pub(crate) fn turn(&mut self) {
        self.row += 1;
        self.next = 0;
    }

    /// The width of the next cell.
    fn cell(&mut self, map: Option<&Map<String, Value>>) -> Option<f64> {
        let number = |key: &str| map.and_then(|m| m.get(key)).and_then(Value::as_u64);
        self.taken.resize(self.widths.len(), 0);
        match number("column") {
            Some(n) => self.next = (n.clamp(1, 63) - 1) as usize,
            None => {
                while self.taken.get(self.next).is_some_and(|to| *to >= self.row) {
                    self.next += 1;
                }
            }
        }
        let span = number("colspan").unwrap_or(1).clamp(1, 63) as usize;
        let down = number("rowspan").unwrap_or(1).clamp(1, 65_535) as usize;
        let end = (self.next + span).min(self.widths.len());
        let from = std::mem::replace(&mut self.next, end);
        for to in self.taken.get_mut(from..end)? {
            *to = self.row + down - 1;
        }
        let widths = self.widths.get(from..end).filter(|w| !w.is_empty())?;
        Some(widths.iter().sum())
    }
}

/// Makes the room in a cell known while `read` runs.
pub(crate) fn in_cell<T>(
    map: Option<&Map<String, Value>>,
    cx: &mut Cx,
    read: impl FnOnce(&mut Cx) -> T,
) -> T {
    let room = cx.room;
    if let Some(wide) = cx.grid.cell(map) {
        let inset = map.and_then(|m| get(m, "inset"));
        let beside = inset.map_or(BESIDE, |v| sides(Some(v), cx.em, 0.0).0);
        cx.room.0 = (wide - beside).max(LEAST);
    }
    let out = read(cx);
    cx.room = room;
    out
}

/// The room for the text in a shape.
pub(crate) fn in_shape(tag: &str, map: &Map<String, Value>, cx: &Cx) -> (f64, f64) {
    let (wide, high) = cx.outline;
    let em = cx.em;
    let (wide, high) = match get(map, "radius").and_then(|v| length(v, em, None)) {
        Some(r) if matches!(tag, "circle" | "ellipse") => (2.0 * r, 2.0 * r),
        _ if tag == "circle" => (wide, wide),
        _ => (wide, high),
    };
    // The largest box in something round.
    let share = if matches!(tag, "circle" | "ellipse") {
        std::f64::consts::FRAC_1_SQRT_2
    } else {
        1.0
    };
    let (across, down) = sides(get(map, "inset"), em, crate::shape::INSET);
    (
        ((wide * share - across) * cx.grown).max(LEAST),
        ((high * share - down) * cx.grown).max(LEAST),
    )
}

/// Makes the room in the element with this tag known while `read` runs.
pub(crate) fn within<T>(
    tag: &str,
    map: &Map<String, Value>,
    cx: &mut Cx,
    read: impl FnOnce(&mut Cx) -> T,
) -> T {
    let (wide, high) = cx.room;
    let em = cx.em;
    let own = |key: &str, all: f64| get(map, key).and_then(|v| length(v, em, Some(all)));
    let narrow = match tag {
        "section" => {
            let around = (cx.paper.clone(), cx.sheet, cx.room, cx.below_text);
            if let Some(Value::Object(p)) = map.get("page") {
                page(p, cx, false);
            }
            let out = read(cx);
            (cx.paper, cx.sheet, cx.room, cx.below_text) = around;
            return out;
        }
        "table" | "grid" => {
            let of_this = grid(map, cx);
            let around = std::mem::replace(&mut cx.grid, of_this);
            let out = read(cx);
            cx.grid = around;
            return out;
        }
        "block" | "pad" => {
            let key = if tag == "pad" { "padding" } else { "inset" };
            let (across, down) = sides(get(map, key), em, 0.0);
            let high = own("height", high).map_or(high, |h| h - down);
            (own("width", wide).unwrap_or(wide) - across, high)
        }
        "quote" => (wide - 2.0 * 28.35, high),
        "list" | "enum" => {
            let indent = own("indent", wide).unwrap_or(0.0);
            (
                wide - indent - own("body_indent", wide).unwrap_or(18.0),
                high,
            )
        }
        "terms" => (wide - 18.0, high),
        "columns" => {
            let count = get(map, "count").map(|v| {
                let read = crate::model::PageColumns::decode(v, &mut Cx::new(4, 64));
                read.unwrap_or_else(|| crate::model::PageColumns::alike(1))
            });
            let count = count.unwrap_or_else(|| crate::model::PageColumns::alike(2));
            let gap = own("gutter", wide).unwrap_or(35.0);
            (narrowest(cx.sheet.0, gap, &count), high)
        }
        "stack" => {
            let beside = matches!(
                map.get("dir").and_then(Value::as_str),
                Some("ltr" | "rtl" | "left" | "right")
            );
            let count = map
                .get("items")
                .and_then(Value::as_array)
                .map_or(1, Vec::len);
            let gap = own("spacing", wide).unwrap_or(0.0);
            let count = if beside { count.max(1) as f64 } else { 1.0 };
            ((wide - gap * (count - 1.0)) / count, high)
        }
        // It stands across all columns of the page.
        "figure" if map.get("scope").and_then(Value::as_str) == Some("page") => (cx.sheet.0, high),
        _ => return read(cx),
    };
    cx.room = (narrow.0.max(LEAST), narrow.1.max(LEAST));
    let out = read(cx);
    cx.room = (wide, high);
    out
}
