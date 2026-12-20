//! Boxes, space around content, stacks, grids and lists of terms.
//!
//! Word has no elements for these. It has tables without lines, and
//! paragraphs whose first line hangs out, and lays out both like any other
//! text: they run over pages, can be edited, and hold whatever a page holds.
//! So that is what these elements become when they are read.

use serde_json::{Map, Value, json};

use crate::decode::{Cx, Decode, Defs, Object, decode_map};
use crate::model::{
    Block, Cell, CellSpec, Columns, Content, DropCap, Inl, Inline, Leader, MAX_COLUMNS, Par, Row,
    RowSpec, Slot, Space, Span, Table, TableStroke, TextProps,
};
use crate::values::{Color, Corners, HAlign, Length, Sides, Size, Stroke, Width};
use crate::{keyword, object};

object! {
    /// A box around blocks: a size, a background, lines and a distance to the content.
    pub struct Boxed {
        /// What is inside.
        pub content: Content,
        /// The width. All there is by default.
        pub width: Width,
        /// The least height, or with "clip" the exact one. As high as the content by default.
        pub height: Width,
        /// The background.
        pub fill: Option<Color>,
        /// The lines: one for all sides, or one for each.
        pub stroke: Option<Sides<Stroke>>,
        /// The distance from the lines to the content.
        pub inset: Sides<Size>,
        /// How round the corners are, measured at the outer edge of the lines.
        pub radius: Corners<Size>,
        /// How far background and lines reach beyond the place of the box.
        pub outset: Sides<Size>,
        /// Whether the box may continue on the next page.
        pub breakable: bool = true,
        /// Whether what does not fit into the height is cut off.
        pub clip: bool,
        /// Whether the box stays on the page of what follows.
        pub sticky: bool,
        /// Where the box stands between the margins, and how its content is aligned.
        pub align: Option<HAlign>,
        /// The space above.
        pub above: Option<Size>,
        /// The space below.
        pub below: Option<Size>,
        /// The space between the blocks inside, in place of that of their styles.
        pub spacing: Option<Size>,
    }
    flatten(props: TextProps)
}

object! {
    /// Space around content.
    pub struct Pad {
        /// What is inside.
        pub content: Content,
        /// The space on each side.
        pub padding: Sides<Size>,
        /// How the content is aligned.
        pub align: Option<HAlign>,
        /// The space above.
        pub above: Option<Size>,
        /// The space below.
        pub below: Option<Size>,
    }
    flatten(props: TextProps)
}

keyword! {
    /// The direction of a stack.
    pub enum StackDir {
        /// Downwards.
        Down = "ttb" | "down",
        /// Upwards.
        Up = "btt" | "up",
        /// From left to right.
        Right = "ltr" | "right",
        /// From right to left.
        Left = "rtl" | "left",
    }
}

object! {
    /// Content one below the other, or side by side.
    pub struct Stack {
        /// The entries. Each is a string, an element, or an array of blocks. The element "space" between two entries takes the place of "spacing" there.
        pub items: Vec<Item>,
        /// The direction: "ttb" (down, the default), "btt", "ltr" or "rtl".
        pub dir: StackDir,
        /// The space between the entries: a length or, for entries side by side, a share of the room that is left, such as "1fr".
        pub spacing: Option<Width>,
        /// How the content of the entries is aligned.
        pub align: Option<HAlign>,
        /// The space above.
        pub above: Option<Size>,
        /// The space below.
        pub below: Option<Size>,
    }
    flatten(props: TextProps)
}

/// An entry of a stack. They are read by [`stack`], in the order they stand
/// in the file.
#[derive(Debug, Clone, PartialEq)]
pub struct Item;

impl Decode for Item {
    fn decode(_: &Value, _: &mut Cx) -> Option<Self> {
        Some(Self)
    }

    fn schema(defs: &mut Defs) -> Value {
        let content = Content::schema(defs);
        let amount = Width::schema(defs);
        json!({ "anyOf": [content, {
            "type": "object",
            "description": "Space between two entries. Side by side also a share of the room that is left, such as \"1fr\".",
            "properties": { "type": { "const": "space" }, "amount": amount },
            "required": ["type", "amount"],
            "additionalProperties": false
        }] })
    }
}

object! {
    /// A list of terms, each with what it means.
    pub struct TermList {
        /// The entries: objects with "term" and "description".
        pub items: Vec<TermEntry>,
        /// What stands between a term and its description, such as ": ". A wide space by default.
        pub separator: Option<String>,
        /// How far the list is indented.
        pub indent: Size,
        /// How far everything after the first line of an entry is indented; 22pt by default.
        pub hanging_indent: Size = Size(Length::pt(22.0)),
        /// Whether the entries stand close together.
        pub tight: bool = true,
        /// The space between the entries, in place of that of the style.
        pub spacing: Option<Size>,
        /// The space above.
        pub above: Option<Size>,
        /// The space below.
        pub below: Option<Size>,
    }
    flatten(props: TextProps)
    required(items)
}

object! {
    /// An entry of a list of terms.
    pub struct TermItem {
        /// The term. It is bold.
        pub term: Inline,
        /// What it means.
        pub description: Content,
    }
    required(term)
}

/// An entry of a list of terms, read in the order it is shown in: notes and
/// citations are counted.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct TermEntry(pub TermItem);

impl Decode for TermEntry {
    fn decode(v: &Value, cx: &mut Cx) -> Option<Self> {
        let Value::Object(map) = v else {
            cx.expected("an entry with \"term\" and \"description\"", v);
            return None;
        };
        if !cx.count_element() {
            return None;
        }
        let mut item: TermItem = decode_map(map, cx, &["description"]);
        if let Some(v) = map.get("description") {
            cx.key("description", |cx| {
                item.set_field("description", v, cx);
                if let Some(Block::Par(p)) = item.description.0.first() {
                    first_of_terms(p, cx);
                }
            });
        }
        Some(Self(item))
    }

    fn schema(defs: &mut Defs) -> Value {
        TermItem::schema(defs)
    }
}

/// Reports what the first paragraph of a description cannot have, because it
/// goes on in the line of its term.
fn first_of_terms(p: &Par, cx: &mut Cx) {
    let indented = p.par.first_line_indent.is_some_and(|i| i.0.0 != 0.0);
    for (key, there, hint) in [
        (
            "drop_cap",
            matches!(p.drop_cap, Some(DropCap(Some(_)))),
            "remove \"drop_cap\"",
        ),
        (
            "first_line_indent",
            indented,
            "remove \"first_line_indent\"; \"indent\" and \"hanging_indent\" of the list say where its lines begin",
        ),
    ] {
        if there {
            cx.error_hint(
                format!(
                    "the description begins in the line of its term, where \"{key}\" has no place"
                ),
                hint,
            );
        }
    }
}

/// A list of terms as it is written: each entry starts with a paragraph
/// that holds the term.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Terms {
    /// The entries.
    pub items: Vec<Content>,
    /// How far the first line of an entry is indented.
    pub indent: Length,
    /// How much further the other lines are.
    pub hanging: Length,
    /// Whether the entries stand close together.
    pub tight: bool,
    /// The space between the entries.
    pub spacing: Option<Size>,
    /// The space above.
    pub above: Option<Size>,
    /// The space below.
    pub below: Option<Size>,
    /// How the text looks.
    pub props: TextProps,
}

object! {
    /// A sign repeated across the rest of a line.
    pub struct Repeat {
        /// What is repeated: ".", "·", "-", "_", or a space for nothing.
        pub content: String,
    }
    flatten(props: TextProps)
    required(content)
}

/// What a table stands for that was not written as one. It is not part of
/// the format.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Role {
    /// Whether the paragraphs in the cells stand apart as in the text
    /// around, and the cells have no distance of their own.
    pub plain: bool,
    /// Whether the content stays on the page of what follows.
    pub sticky: bool,
    /// The space between the blocks of a cell.
    pub gap: Option<Size>,
    /// The room all empty columns between the others take, in twips.
    pub room: i32,
    /// How many of the last rows are its footer.
    pub footer: usize,
    /// How far it reaches beyond its place at the left and the right, in
    /// twips.
    pub reach: (i32, i32),
    /// The corners, if they are round. Then the first row, the last one or
    /// both are strips that are drawn.
    pub round: Option<Box<Round>>,
    /// Whether it stands at an edge of the page, with the text around it.
    pub afloat: Option<Afloat>,
}

/// Where a table stands that is not in the text.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Afloat {
    /// At the bottom rather than at the top.
    pub bottom: bool,
    /// As wide as the page with all its columns.
    pub page: bool,
    /// The distance to the text, in points.
    pub clearance: f64,
}

/// A box with round corners.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Round {
    /// In points.
    pub radius: Corners<f64>,
    /// The background.
    pub fill: Option<Color>,
    /// The lines.
    pub stroke: Sides<Stroke>,
}

impl Round {
    /// The height of the corners above.
    pub fn top(&self) -> f64 {
        self.radius.top_left.max(self.radius.top_right)
    }

    /// The height of the corners below.
    pub fn bottom(&self) -> f64 {
        self.radius.bottom_left.max(self.radius.bottom_right)
    }
}

impl Object for Role {
    const NAME: &'static str = "Role";
    fn field_names(_: &mut Vec<&'static str>) {}
    fn set_field(&mut self, _: &str, _: &Value, _: &mut Cx) -> bool {
        false
    }
    fn field_schemas(_: &mut Defs, _: &mut Map<String, Value>) {}
}

/// A table without lines for blocks that are arranged.
fn plain() -> Table {
    Table {
        grid: true,
        inset: Some(Sides::default()),
        role: Role {
            plain: true,
            ..Role::default()
        },
        ..Table::default()
    }
}

/// Reads with the rules for what stands in a cell.
fn in_cell<T>(cx: &mut Cx, read: impl FnOnce(&mut Cx) -> T) -> T {
    let around = std::mem::replace(&mut cx.in_cell, true);
    let out = read(cx);
    cx.in_cell = around;
    out
}

/// Whether a value says no more than that there is nothing.
fn is_zero(v: &Value) -> bool {
    match v {
        Value::Null => true,
        Value::Number(n) => n.as_f64() == Some(0.0),
        Value::String(s) => Length::parse(s).is_ok_and(|l| l.0 == 0.0),
        _ => false,
    }
}

/// The least height of a corner that is drawn round, in points: that of the
/// lowest row Word knows.
const LEAST_CORNER: f64 = 1.0;

/// Whether a fill is more than one colour, which only a drawing can have.
pub(crate) fn is_blend(v: &Value) -> bool {
    let keys = ["gradient", "pattern", "tile", "image"];
    v.as_object()
        .is_some_and(|m| keys.iter().any(|k| m.contains_key(*k)))
}

/// Reads a `block` with a gradient, a pattern, a tile or a picture behind
/// its content: a shape that is as high as it needs to be, and in it a box
/// without background and lines.
pub(crate) fn blended(map: &Map<String, Value>, cx: &mut Cx) -> Option<crate::model::Block> {
    const OUTER: [&str; 8] = [
        "fill", "stroke", "radius", "width", "height", "align", "above", "below",
    ];
    let (mut outer, mut inner) = (Map::new(), Map::new());
    for (key, v) in map {
        let is_outer = OUTER.contains(&key.replace('-', "_").as_str());
        if is_outer {
            outer.insert(key.clone(), v.clone());
        }
        if !is_outer || key == "align" {
            inner.insert(key.clone(), v.clone());
        }
    }
    let (mut shape, par) = crate::shape::decode_shape("rect", &outer, cx, true)?;
    let around = std::mem::replace(&mut cx.in_shape, true);
    let table = boxed(&inner, cx);
    cx.in_shape = around;
    crate::shape::no_words_in_note("block", cx);
    shape.spec.content = Content(vec![crate::model::Block::Table(Box::new(table))]);
    shape.spec.inset = Some(Sides::default());
    Some(crate::model::Block::Par(crate::model::Par {
        text: crate::model::Inline(vec![crate::model::Inl::Shape(Box::new(shape))]),
        par,
        ..crate::model::Par::default()
    }))
}

/// Reads a `block`.
pub fn boxed(map: &Map<String, Value>, cx: &mut Cx) -> Table {
    let b: Boxed = in_cell(cx, |cx| decode_map(map, cx, &["type"]));
    let radius = b.radius.map(|r| {
        let r = r.0.0.clamp(0.0, 500.0);
        if r < LEAST_CORNER { 0.0 } else { r }
    });
    let round = Round {
        radius,
        fill: b.fill,
        stroke: b.stroke.clone().unwrap_or_default(),
    };
    let (top, bottom) = (round.top(), round.bottom());
    let is_round = top > 0.0 || bottom > 0.0;
    if is_round && cx.in_shape {
        cx.key("radius", |cx| {
            cx.error_hint(
                "inside a drawing a block has no round corners: Word draws nothing within the text of a shape",
                "give the shape itself a \"radius\"",
            );
        });
    }
    let height = match b.height {
        Width::Auto => None,
        Width::Fixed(l) => Some(Size(l)),
        _ => {
            cx.key("height", |cx| {
                cx.error_hint(
                    "the height of a block is a length",
                    "write for example \"4cm\"; the height of a page is not known while Word fills it",
                );
            });
            None
        }
    };
    // The corners take of the distance to the content, and of the height.
    let less = |s: Size, by: f64| Size(Length::pt((s.0.0 - by).max(0.0)));
    let more = |a: Size, b: Size| Size(Length::pt(a.0.0 + b.0.0.clamp(0.0, MOST_SPACE)));
    let mut inset = Sides {
        left: more(b.inset.left, b.outset.left),
        right: more(b.inset.right, b.outset.right),
        top: more(b.inset.top, b.outset.top),
        bottom: more(b.inset.bottom, b.outset.bottom),
    };
    inset.top = less(inset.top, top);
    inset.bottom = less(inset.bottom, bottom);
    let high = b.outset.top.0.0.max(0.0) + b.outset.bottom.0.0.max(0.0);
    let height = height.map(|h| Size(Length::pt((h.0.0 + high - top - bottom).max(1.0))));
    let mut stroke = b.stroke;
    if let Some(stroke) = &mut stroke {
        if top > 0.0 {
            stroke.top = Stroke::None;
        }
        if bottom > 0.0 {
            stroke.bottom = Stroke::None;
        }
    }
    let cell = Cell {
        content: b.content,
        fill: b.fill,
        stroke,
        align: b.align,
        ..Cell::default()
    };
    let mut table = plain();
    table.columns = Some(Columns(vec![match b.width {
        Width::Auto => Width::Fraction(1.0),
        w => w,
    }]));
    table.rows = vec![RowSpec(Row {
        cells: vec![CellSpec(cell)],
        height,
        exact_height: b.clip && height.is_some(),
        ..Row::default()
    })];
    let strip = |high: f64| {
        RowSpec(Row {
            cells: vec![CellSpec(Cell {
                inset: Some(Sides::default()),
                ..Cell::default()
            })],
            height: Some(Size(Length::pt(high))),
            exact_height: true,
            ..Row::default()
        })
    };
    if top > 0.0 {
        table.rows.insert(0, strip(top));
    }
    if bottom > 0.0 {
        table.rows.push(strip(bottom));
    }
    table.role.round = is_round.then(|| Box::new(round));
    table.role.reach = (
        b.outset.left.0.twips().max(0),
        b.outset.right.0.twips().max(0),
    );
    table.inset = Some(inset);
    table.breakable = b.breakable;
    table.align = b.align;
    table.above = b.above.map(|s| less(s, b.outset.top.0.0));
    // A little space is usual below a box.
    table.below = match b.below {
        None if b.outset.bottom.0.0 > 0.0 => Some(less(Size(Length::pt(8.0)), b.outset.bottom.0.0)),
        below => below.map(|s| less(s, b.outset.bottom.0.0)),
    };
    table.props = b.props;
    table.role.sticky = b.sticky;
    table.role.gap = b.spacing;
    table
}

/// Reads a `pad`.
pub fn pad(map: &Map<String, Value>, cx: &mut Cx) -> Table {
    let p: Pad = in_cell(cx, |cx| decode_map(map, cx, &["type"]));
    let cell = Cell {
        content: p.content,
        align: p.align,
        ..Cell::default()
    };
    Table {
        columns: Some(Columns(vec![Width::Fraction(1.0)])),
        rows: vec![row(vec![CellSpec(cell)])],
        inset: Some(p.padding),
        above: p.above,
        below: p.below,
        props: p.props,
        ..plain()
    }
}

/// Blocks held together by nothing that is seen.
pub(crate) fn held(content: Content) -> Table {
    let cell = Cell {
        content,
        ..Cell::default()
    };
    Table {
        columns: Some(Columns(vec![Width::Fraction(1.0)])),
        rows: vec![row(vec![CellSpec(cell)])],
        inset: Some(Sides::all(Size(Length::ZERO))),
        ..plain()
    }
}

fn row(cells: Vec<CellSpec>) -> RowSpec {
    RowSpec(Row {
        cells,
        ..Row::default()
    })
}

/// Reads a `stack`.
pub fn stack(map: &Map<String, Value>, cx: &mut Cx) -> Option<Table> {
    let before = cx.problem_count();
    let s: Stack = decode_map(map, cx, &["type"]);
    let given = match map.get("items") {
        Some(Value::Array(items)) => items.as_slice(),
        _ => &[],
    };
    let sideways = matches!(s.dir, StackDir::Right | StackDir::Left);
    // Where they stand in the file, so that notes are counted in the order
    // the reader finds them.
    let mut order: Vec<usize> = (0..given.len()).collect();
    if matches!(s.dir, StackDir::Up | StackDir::Left) {
        order.reverse();
    }
    let mut cells: Vec<Cell> = Vec::new();
    // The room that takes shares of the line: in front of which cell, and
    // how many shares.
    let mut flexible: Vec<(usize, f64)> = Vec::new();
    let usual = match s.spacing {
        None => Gap::default(),
        Some(w) => cx.key("spacing", |cx| Gap::of(w, sideways, cx)),
    };
    let mut extra: Option<Gap> = None;
    for i in order {
        let item = &given[i];
        let space = item
            .as_object()
            .filter(|m| m.get("type").and_then(Value::as_str) == Some("space"));
        let read = |cx: &mut Cx| {
            cx.key("items", |cx| {
                cx.index(i, |cx| entry(item, space, sideways, cx))
            })
        };
        match in_cell(cx, read) {
            Some(Entry::Space(amount)) => {
                let sum = extra.get_or_insert_default();
                sum.fixed += amount.fixed;
                sum.shares += amount.shares;
            }
            Some(Entry::Content(content)) => {
                let usual = if cells.is_empty() {
                    Gap::default()
                } else {
                    usual
                };
                let between = extra.take().unwrap_or(usual);
                if between.shares > 0.0 {
                    flexible.push((cells.len(), between.shares));
                }
                let gap = between.size();
                let mut inset = Sides::<Size>::default();
                if sideways {
                    inset.left = gap;
                } else {
                    inset.top = gap;
                }
                cells.push(Cell {
                    content,
                    align: s.align,
                    inset: Some(inset),
                    ..Cell::default()
                });
            }
            None => {}
        }
    }
    if let Some(gap) = extra
        && let Some(inset) = cells.last_mut().and_then(|c| c.inset.as_mut())
    {
        if sideways {
            inset.right = gap.size();
        } else {
            inset.bottom = gap.size();
        }
        if gap.shares > 0.0 {
            flexible.push((cells.len(), gap.shares));
        }
    }
    if cells.is_empty() {
        if cx.problem_count() == before {
            cx.error_hint(
                "a stack needs at least one entry",
                "add \"items\": [\"…\", \"…\"]",
            );
        }
        return None;
    }
    let mut table = plain();
    if sideways {
        if cells.len() + flexible.len() > MAX_COLUMNS {
            cx.key("items", |cx| {
                cx.error(
                    format!("at most {MAX_COLUMNS} entries stand side by side"),
                    None,
                );
            });
            return None;
        }
        // As wide as their content, unless the room between them grows.
        table.width = flexible.is_empty().then_some(Width::Auto);
        // What stands at the right end reaches it, however wide its column
        // turns out.
        if flexible.last().is_some_and(|(at, _)| *at < cells.len())
            && let Some(last) = cells.last_mut()
            && matches!(last.content.0.as_slice(), [Block::Par(_)])
        {
            last.align.get_or_insert(HAlign::Right);
        }
        let mut columns = vec![Width::Auto; cells.len()];
        for (at, shares) in flexible.into_iter().rev() {
            columns.insert(at, Width::Fraction(shares));
            cells.insert(at, empty_cell());
        }
        table.columns = Some(Columns(columns));
        table.rows = vec![row(cells.into_iter().map(CellSpec).collect())];
    } else {
        table.columns = Some(Columns(vec![Width::Fraction(1.0)]));
        table.rows = cells.into_iter().map(|c| row(vec![CellSpec(c)])).collect();
    }
    table.above = s.above;
    table.below = s.below;
    table.props = s.props;
    Some(table)
}

/// The most space Word puts between two things: 22 inches.
const MOST_SPACE: f64 = 1584.0;

/// The room between two entries of a stack.
#[derive(Debug, Clone, Copy, Default)]
struct Gap {
    /// In points.
    fixed: f64,
    /// Shares of the room that is left.
    shares: f64,
}

impl Gap {
    fn of(w: Width, sideways: bool, cx: &mut Cx) -> Self {
        match w {
            Width::Fixed(l) => Self {
                fixed: l.0.max(0.0),
                shares: 0.0,
            },
            Width::Fraction(f) if sideways => Self {
                fixed: 0.0,
                shares: f,
            },
            Width::Fraction(_) => {
                cx.error_hint(
                    "one below the other, entries have fixed room between them: Word does not know how much is left on the page",
                    "write a length such as \"1cm\"; \"valign\" of the page or of a cell with a height moves content down",
                );
                Self::default()
            }
            _ => {
                cx.error_hint(
                    "the room between entries is a length, or a share of what is left",
                    "write for example \"1cm\" or \"1fr\"",
                );
                Self::default()
            }
        }
    }

    fn size(self) -> Size {
        Size(Length::pt(self.fixed.min(MOST_SPACE)))
    }
}

/// A cell that only keeps room.
fn empty_cell() -> Cell {
    Cell {
        content: Content(vec![Block::Space(Space {
            amount: Size(Length::pt(1.0)),
            weak: false,
        })]),
        inset: Some(Sides::default()),
        ..Cell::default()
    }
}

enum Entry {
    Space(Gap),
    Content(Content),
}

fn entry(
    v: &Value,
    space: Option<&Map<String, Value>>,
    sideways: bool,
    cx: &mut Cx,
) -> Option<Entry> {
    if !cx.count_element() {
        return None;
    }
    if let Some(map) = space {
        if let Some(Value::String(amount)) = map.get("amount")
            && amount.trim().ends_with("fr")
        {
            decode_map::<Space>(map, cx, &["type", "amount"]);
            let gap = cx.key("amount", |cx| {
                Width::decode(&map["amount"], cx).map(|w| Gap::of(w, sideways, cx))
            });
            return gap.map(Entry::Space);
        }
        let s: Space = decode_map(map, cx, &["type"]);
        return Some(Entry::Space(Gap {
            fixed: s.amount.0.0,
            shares: 0.0,
        }));
    }
    Content::decode(v, cx).map(Entry::Content)
}

/// Reads a list of `terms`.
pub fn terms(map: &Map<String, Value>, cx: &mut Cx) -> Option<Terms> {
    let before = cx.problem_count();
    let list: TermList = decode_map(map, cx, &["type", crate::rough::QUOTED]);
    if list.items.is_empty() {
        if cx.problem_count() == before {
            cx.error_hint(
                "a list of terms needs at least one entry",
                "add \"items\": [{\"term\": \"…\", \"description\": \"…\"}]",
            );
        }
        return None;
    }
    let separator = list.separator.unwrap_or_else(|| "\u{2002}".into());
    let hanging = list.hanging_indent;
    // A term without a paragraph to go with has the looks from around.
    let alone = crate::adapt::paragraph(cx);
    let items = list.items.into_iter().map(|TermEntry(item)| {
        let mut blocks = item.description.0;
        let mut line = vec![
            Inl::Span(Span {
                kind: "strong".into(),
                text: item.term,
                ..Span::default()
            }),
            Inl::Text(separator.clone()),
        ];
        // The description goes on in the line of the term, unless its first
        // paragraph is more than text.
        let joins = matches!(blocks.first(), Some(Block::Par(p)) if p.drop_cap.is_none() && p.was.is_none());
        let mut first = match blocks.first_mut() {
            Some(Block::Par(p)) if joins => std::mem::take(p),
            _ => alone.clone(),
        };
        line.append(&mut first.text.0);
        first.text = Inline(line);
        first.par.first_line_indent = None;
        first.par.hanging_indent.get_or_insert(hanging);
        let own = first.par.indent.map_or(0.0, |l| l.0);
        first.par.indent = Some(Length::pt(own - hanging.0.0));
        if joins {
            blocks[0] = Block::Par(first);
        } else {
            blocks.insert(0, Block::Par(first));
        }
        Content(blocks)
    });
    Some(Terms {
        items: items.collect(),
        indent: list.indent.0,
        hanging: hanging.0,
        tight: list.tight,
        spacing: list.spacing,
        above: list.above,
        below: list.below,
        props: list.props,
    })
}

/// Reads a `repeat`.
pub fn repeat(map: &Map<String, Value>, cx: &mut Cx) -> Option<(Leader, TextProps)> {
    if map.get("gap").is_some_and(|v| !is_zero(v)) {
        cx.key("gap", |cx| {
            cx.warn(
                "has no effect: Word sets the distance between repeated signs itself",
                None,
            );
        });
    }
    let r: Repeat = decode_map(map, cx, &["type", "gap"]);
    let leader = match r.content.trim() {
        "" => Leader::None,
        "." | "…" | "..." => Leader::Dots,
        "·" | "•" | "⋅" => Leader::MiddleDots,
        "-" | "–" | "‐" => Leader::Dashes,
        "_" | "—" => Leader::Line,
        _ => {
            cx.key("content", |cx| {
                cx.error_hint(
                    "Word cannot fill a line with this",
                    "it repeats \".\", \"·\", \"-\" and \"_\", or leaves the room empty for \" \"",
                );
            });
            return None;
        }
    };
    Some((leader, r.props))
}

impl Table {
    /// The room between the columns and between the rows, in twips.
    pub fn gutters(&self) -> (i32, i32) {
        let twips = |s: Option<Size>| s.map_or(0, |s| s.0.twips().max(0));
        (twips(self.column_gutter), twips(self.row_gutter))
    }

    /// Takes care of the room between the cells, once the table is known to
    /// be right. Where nothing is drawn, the cells simply keep more distance
    /// when they are written. Lines and backgrounds need real room between
    /// them: empty columns and rows.
    pub(crate) fn settle_gutters(&mut self, cx: &mut Cx) {
        let (across, down) = self.gutters();
        if across == 0 && down == 0 {
            return;
        }
        let key = if self.column_gutter.is_some() {
            "column_gutter"
        } else {
            "row_gutter"
        };
        if !self.grid || self.style.is_some() {
            cx.key(key, |cx| {
                cx.error_hint(
                    "Word has no room between the cells of a table with a style",
                    "use the element \"grid\" without \"style\", and give it \"stroke\", \"fill\" and \"inset\"",
                );
            });
            return;
        }
        let drawn = |s: &Option<Sides<Stroke>>| {
            s.as_ref().is_some_and(|s| {
                [&s.left, &s.top, &s.right, &s.bottom]
                    .iter()
                    .any(|s| matches!(s, Stroke::Line(_)))
            })
        };
        let fill = &self.fill.0;
        let any = self.stroke.is_some()
            || [fill.all, fill.odd, fill.even, fill.header]
                .iter()
                .any(Option::is_some)
            || self
                .all_rows()
                .flat_map(|r| &r.cells)
                .any(|c| c.0.fill.is_some() || drawn(&c.0.stroke));
        if any {
            self.spread(across, down, key, cx);
        }
    }

    /// Puts empty columns and rows between the cells.
    fn spread(&mut self, across: i32, down: i32, key: &str, cx: &mut Cx) {
        let line = match self.stroke.take() {
            None => Stroke::None,
            Some(TableStroke { all, lines }) if lines == Default::default() => all,
            Some(_) => {
                cx.key("stroke", |cx| {
                    cx.error_hint(
                        "with room between the cells, each has a frame of its own",
                        "write one line for all of them, or \"stroke\" at single cells",
                    );
                });
                return;
            }
        };
        // What the reader repeats brings the room below it along.
        let repeats = self.repeated().is_some();
        let (grid, columns) = self.layout();
        let wide = if across > 0 { 2 * columns - 1 } else { columns };
        if wide > MAX_COLUMNS {
            cx.key(key, |cx| {
                cx.error(
                    format!(
                        "with room between coloured or framed cells, a grid has at most {} columns",
                        MAX_COLUMNS.div_ceil(2)
                    ),
                    None,
                );
            });
            return;
        }
        let high = if down > 0 { 2 * grid.len() } else { grid.len() };
        if !cx.count_elements((high * wide).saturating_sub(grid.len() * columns)) {
            return;
        }
        let gap = |t: i32| Size(Length::pt(f64::from(t) / 20.0));
        let empty = || CellSpec(empty_cell());
        let fills = std::mem::take(&mut self.fill.0);
        let aligns = std::mem::take(&mut self.column_align);
        let heads = self.header.len();
        let mut at = 0;
        // Whether a row is left in front once all changes are accepted, or
        // rejected, and the last change there was.
        let mut left = [false; 2];
        let mut before: Option<crate::track::RowChanged> = None;
        // The room below the header is part of it, and repeated with it.
        let mut below_header = None;
        for (rows, is_head) in [(&mut self.header, true), (&mut self.rows, false)] {
            let mut out = Vec::with_capacity(rows.len() * 2);
            for (n, RowSpec(mut row)) in std::mem::take(rows).into_iter().enumerate() {
                let slots = &grid[at];
                at += 1;
                let usual = if is_head {
                    fills.header
                } else if n % 2 == 0 {
                    fills.odd
                } else {
                    fills.even
                }
                .or(fills.all);
                let mut given: Vec<Option<Cell>> = row.cells.drain(..).map(|c| Some(c.0)).collect();
                for (c, slot) in slots.iter().enumerate() {
                    if across > 0 && c > 0 && *slot != Slot::Covered {
                        row.cells.push(empty());
                    }
                    let mut cell = match slot {
                        Slot::Start(i) => given
                            .get_mut(usize::from(*i))
                            .and_then(Option::take)
                            .unwrap_or_default(),
                        Slot::Empty => Cell::default(),
                        Slot::Continue(_) | Slot::Covered => continue,
                    };
                    cell.fill = cell.fill.or(usual);
                    cell.align = cell.align.or(aligns.get(c).copied());
                    let own = cell.stroke.take().unwrap_or_default();
                    let pick = |s: Stroke| if s.is_unset() { line.clone() } else { s };
                    cell.stroke = Some(Sides {
                        left: pick(own.left),
                        top: pick(own.top),
                        right: pick(own.right),
                        bottom: pick(own.bottom),
                    });
                    // The room inside a wide cell is its own.
                    if across > 0 {
                        cell.colspan = cell.colspan.saturating_mul(2).saturating_sub(1);
                    }
                    if down > 0 {
                        cell.rowspan = cell.rowspan.saturating_mul(2).saturating_sub(1);
                    }
                    row.cells.push(CellSpec(cell));
                }
                // The room between two rows is there when both of them are.
                let stays = match &row.change {
                    None => [true; 2],
                    Some(c) => [!c.deleted, c.deleted],
                };
                let wanted = [left[0] && stays[0], left[1] && stays[1]];
                let spanned = slots.iter().any(|s| matches!(s, Slot::Continue(_)));
                let change = match wanted {
                    [true, true] => Some(None),
                    // A cell that reaches over it counts it.
                    [false, false] => spanned.then(|| row.change.clone()),
                    [accepted, _] => {
                        let one = row.change.as_ref().or(before.as_ref());
                        one.map(|c| {
                            Some(crate::track::RowChanged {
                                deleted: !accepted,
                                by: c.by.clone(),
                            })
                        })
                    }
                };
                left = [left[0] || stays[0], left[1] || stays[1]];
                if row.change.is_some() {
                    before.clone_from(&row.change);
                }
                let between = |change| {
                    RowSpec(Row {
                        height: Some(gap(down)),
                        exact_height: true,
                        breakable: Some(false),
                        change,
                        ..Row::default()
                    })
                };
                if down > 0 && repeats && !is_head && n > 0 {
                    // It stands already.
                } else if down > 0
                    && (n > 0 || (!is_head && heads > 0))
                    && let Some(change) = change
                {
                    if n > 0 {
                        out.push(between(change));
                    } else {
                        below_header = Some(between(change));
                    }
                }
                let below = (down > 0 && repeats && !is_head).then(|| between(row.change.clone()));
                out.push(RowSpec(row));
                out.extend(below);
            }
            *rows = out;
        }
        self.header.extend(below_header);
        if across > 0 {
            self.role.room = across * (columns as i32 - 1);
            let given = self.columns.take().map(|c| c.0).unwrap_or_default();
            let mut all = Vec::with_capacity(wide);
            for c in 0..columns {
                if c > 0 {
                    all.push(Width::Fixed(gap(across).0));
                }
                all.push(given.get(c).copied().unwrap_or(Width::Auto));
            }
            self.columns = Some(Columns(all));
        }
        if down > 0 && repeats {
            self.role.footer *= 2;
        }
        self.column_gutter = None;
        self.row_gutter = None;
    }
}
