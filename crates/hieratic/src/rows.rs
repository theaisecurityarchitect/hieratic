//! What a table says about whole rows, single places and lines: footers,
//! headings between the rows, names in the first columns, and rules. All of
//! it ends up at the cells, which is where Word keeps it.

use serde_json::{Value, json};

use crate::decode::{Cx, Decode, Defs};
use crate::model::{Cell, CellSpec, RowSpec, Slot, Table, TextProps};
use crate::object;
use crate::values::{Length, Sides, Size, Stroke, Width};

object! {
    /// A line at one place of a table. It replaces what "stroke" says there.
    pub struct Rule {
        /// Below this row, counted from 1 over the whole table. 0 is the top, -1 the last row.
        pub under: Option<i32>,
        /// After this column, counted from 1. 0 is the side where the table begins, -1 the last column.
        pub after: Option<i32>,
        /// Where the line begins: the first column, or for "after" the first row.
        pub from: Option<u32>,
        /// Where it ends: the last column, or for "after" the last row.
        pub to: Option<u32>,
        /// The line, or "none".
        pub stroke: Stroke,
    }
}

/// The deepest level of a heading between the rows.
const LEVELS: u8 = 6;

fn bold(text: &mut TextProps) {
    if text.is_bold().is_none() {
        text.bold = Some(true);
    }
}

/// Whether the header rows are repeated on every page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct HeaderRepeat(pub bool);

impl Decode for HeaderRepeat {
    fn decode(v: &Value, cx: &mut Cx) -> Option<Self> {
        match v {
            Value::Bool(on) => Some(Self(*on)),
            Value::String(s) if s == "header" => Some(Self(true)),
            Value::String(s) if s == "footer" => {
                cx.warn(
                    "Word repeats header rows only: the footer stands at the end of the table",
                    Some(
                        "what is to stand on every page belongs into \"footer\" of the page".into(),
                    ),
                );
                Some(Self(false))
            }
            _ => {
                cx.expected("true, false or \"header\"", v);
                None
            }
        }
    }

    fn schema(_: &mut Defs) -> Value {
        json!({ "enum": [true, false, "header", "footer"] })
    }
}

/// The least heights of the rows of a table, the last one for all the others.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct RowHeights(pub Vec<Option<Size>>);

impl RowHeights {
    fn one(v: &Value, cx: &mut Cx) -> Option<Option<Size>> {
        Some(match Width::decode(v, cx)? {
            Width::Auto => None,
            Width::Fixed(l) if l.0 >= 0.0 => Some(Size(l)),
            Width::Ratio(r) => Some(Size(Length::pt(cx.room.1 * r))),
            Width::Fraction(_) => {
                cx.warn(
                    "has no effect: how much room is left on a page is known only to Word",
                    Some("write a length such as \"2cm\"".into()),
                );
                None
            }
            Width::Fixed(_) => {
                cx.error("a row has no negative height", None);
                return None;
            }
        })
    }
}

impl Decode for RowHeights {
    fn decode(v: &Value, cx: &mut Cx) -> Option<Self> {
        match v {
            Value::Null => Some(Self::default()),
            Value::Array(list) => {
                let mut out = Vec::new();
                for (i, v) in list.iter().enumerate() {
                    out.push(cx.index(i, |cx| Self::one(v, cx))?);
                }
                Some(Self(out))
            }
            // The sibling takes a number as how many rows there are.
            Value::Number(_) => Some(Self::default()),
            _ => Self::one(v, cx).map(|h| Self(vec![h])),
        }
    }

    fn schema(defs: &mut Defs) -> Value {
        let one = Width::schema(defs);
        json!({ "anyOf": [{ "type": "array", "items": one }, one, { "type": "integer", "minimum": 1 }] })
    }
}

impl Table {
    /// Puts the footer below the rows, and what a row says into its cells.
    pub(crate) fn settle_rows(&mut self, cx: &mut Cx) {
        for (i, row) in self.rows.iter().enumerate() {
            if row.0.header.is_some_and(|n| !(1..=LEVELS).contains(&n)) {
                cx.key("rows", |cx| {
                    cx.index(i, |cx| {
                        cx.key("header", |cx| {
                            cx.error(format!("a heading has a level from 1 to {LEVELS}"), None);
                        });
                    });
                });
            }
        }
        for (key, rows) in [("header", &self.header), ("footer", &self.footer)] {
            for (i, row) in rows.iter().enumerate() {
                if row.0.header.is_some() {
                    cx.key(key, |cx| {
                        cx.index(i, |cx| {
                            cx.key("header", |cx| {
                                cx.error_hint(
                                    "only the rows of the body have headings between them",
                                    "remove it here",
                                );
                            });
                        });
                    });
                }
            }
        }
        self.role.footer = self.footer.len();
        self.rows.append(&mut self.footer);
        let heights = std::mem::take(&mut self.row_heights.0);
        for (i, RowSpec(row)) in self.header.iter_mut().chain(&mut self.rows).enumerate() {
            if let Some(height) = heights.get(i).or(heights.last()) {
                row.height = row.height.or(*height);
            }
            if row.cells.iter().any(|c| c.0.breakable == Some(false)) {
                row.breakable.get_or_insert(false);
            }
            let of_row = std::mem::take(&mut row.props);
            let fill = row.fill.take();
            if row.header.is_some() {
                row.breakable.get_or_insert(false);
            }
            for CellSpec(cell) in &mut row.cells {
                cell.props = of_row.merged(&cell.props);
                cell.fill = cell.fill.or(fill);
                if row.header.is_some() {
                    bold(&mut cell.props);
                }
            }
        }
    }

    /// Writes what belongs to single places at the cells there. The table is
    /// known to be right.
    pub(crate) fn settle_places(&mut self, cx: &mut Cx) {
        let (grid, columns) = self.layout();
        let (heads, footer) = (self.header.len(), self.role.footer);
        let body = grid.len() - footer;
        let named = self
            .all_rows()
            .any(|r| r.cells.iter().any(|c| c.0.column.is_some()));
        let line = self.stroke.as_ref().map(|s| s.lines.footer.clone());
        let line = line.unwrap_or_default();
        if named || !self.rules.is_empty() || footer > 0 {
            self.fill_up(&grid);
        }
        let names = usize::from(self.header_columns.unwrap_or(0));
        if names > 0 {
            if names >= columns.max(2) {
                cx.key("header_columns", |cx| {
                    cx.error_hint(
                        "not every column can name its rows",
                        "give how many of the first columns do, usually 1",
                    );
                });
                return;
            }
            let parts = self.parts.get_or_insert_default();
            parts.first_column.get_or_insert(true);
        }
        // Stripes begin anew below each heading.
        let headed = self.rows.iter().any(|r| r.0.header.is_some());
        let fill = self.fill.0.clone();
        let mut stripe = 0;
        for (r, RowSpec(row)) in self.rows.iter_mut().enumerate() {
            let in_footer = heads + r >= body;
            let usual = if in_footer {
                fill.footer.or(fill.all)
            } else if row.header.is_some() {
                stripe = 0;
                fill.all
            } else {
                stripe += 1;
                if stripe % 2 == 1 { fill.odd } else { fill.even }.or(fill.all)
            };
            let slots = &grid[heads + r];
            let starts = (0..columns).filter(|c| matches!(slots[*c], Slot::Start(_) | Slot::Empty));
            for (CellSpec(cell), c) in row.cells.iter_mut().zip(starts) {
                if headed || footer > 0 {
                    cell.fill = cell.fill.or(usual);
                }
                if c < names && !in_footer {
                    bold(&mut cell.props);
                }
            }
        }
        // The stripes are at the cells now, and not counted again.
        if headed || footer > 0 {
            (self.fill.0.odd, self.fill.0.even) = (None, None);
        }
        if footer > 0 && !line.is_unset() {
            self.across(&grid, body, 0..columns, &line);
        }
        for (i, rule) in std::mem::take(&mut self.rules).into_iter().enumerate() {
            let place = |at: i32, count: usize| {
                let count = count as i32;
                let at = if at < 0 { count + 1 + at } else { at };
                (0..=count).contains(&at).then_some(at as usize)
            };
            let range = |count: usize| {
                let from = rule.from.unwrap_or(1).max(1) as usize - 1;
                let to = rule.to.map_or(count, |t| (t as usize).min(count));
                from.min(to)..to
            };
            let there = match (rule.under, rule.after) {
                (Some(under), None) => place(under, grid.len()).map(|at| {
                    self.across(&grid, at, range(columns), &rule.stroke);
                }),
                (None, Some(after)) => place(after, columns).map(|at| {
                    self.down(&grid, at, range(grid.len()), &rule.stroke);
                }),
                _ => {
                    cx.key("rules", |cx| {
                        cx.index(i, |cx| {
                            cx.error_hint(
                                "a rule stands below a row or after a column",
                                "write \"under\": 1 or \"after\": 1, and \"stroke\"",
                            );
                        });
                    });
                    return;
                }
            };
            if there.is_none() {
                cx.key("rules", |cx| {
                    cx.index(i, |cx| {
                        cx.error_hint(
                            format!(
                                "there is no such place: the table has {} rows and {columns} columns",
                                grid.len()
                            ),
                            "0 is the top or the side where it begins, -1 the end",
                        );
                    });
                });
            }
        }
    }

    /// Gives every place that is empty a cell, so that each has one.
    fn fill_up(&mut self, grid: &[Vec<Slot>]) {
        let rows = self.header.iter_mut().chain(&mut self.rows);
        for (RowSpec(row), slots) in rows.zip(grid) {
            let mut given = std::mem::take(&mut row.cells).into_iter();
            for slot in slots {
                match slot {
                    Slot::Start(_) => row.cells.extend(given.next().map(|mut c| {
                        c.0.column = None;
                        c
                    })),
                    Slot::Empty => row.cells.push(CellSpec(Cell::default())),
                    Slot::Continue(_) | Slot::Covered => {}
                }
            }
        }
    }

    /// The cell that stands at a place, also if it begins above or to the
    /// left, and the columns it covers.
    fn cell_at(
        &mut self,
        grid: &[Vec<Slot>],
        mut r: usize,
        c: usize,
    ) -> Option<(&mut Cell, std::ops::Range<usize>)> {
        let mut first = c;
        while first > 0 && grid[r][first] == Slot::Covered {
            first -= 1;
        }
        while r > 0 && matches!(grid[r][first], Slot::Continue(_)) {
            r -= 1;
        }
        // Where it stands among the cells of its row.
        let n = grid[r][..first]
            .iter()
            .filter(|s| matches!(s, Slot::Start(_) | Slot::Empty))
            .count();
        let heads = self.header.len();
        let row = if r < heads {
            &mut self.header[r]
        } else {
            &mut self.rows[r - heads]
        };
        let cell = &mut row.0.cells.get_mut(n)?.0;
        let end = first + usize::from(cell.colspan);
        Some((cell, first..end))
    }

    /// Draws a line between two rows.
    fn across(
        &mut self,
        grid: &[Vec<Slot>],
        at: usize,
        columns: std::ops::Range<usize>,
        line: &Stroke,
    ) {
        for c in columns.clone() {
            // Not through a cell that reaches over the line.
            let mut first = c;
            while at < grid.len() && first > 0 && grid[at][first] == Slot::Covered {
                first -= 1;
            }
            if at < grid.len() && matches!(grid[at][first], Slot::Continue(_)) {
                continue;
            }
            let inside =
                |r: &std::ops::Range<usize>| r.start >= columns.start && r.end <= columns.end;
            if at > 0
                && let Some((cell, wide)) = self.cell_at(grid, at - 1, c)
                && inside(&wide)
            {
                sides(cell).bottom = line.clone();
            }
            if at < grid.len()
                && let Some((cell, wide)) = self.cell_at(grid, at, c)
                && inside(&wide)
            {
                sides(cell).top = line.clone();
            }
        }
    }

    /// Draws a line between two columns.
    fn down(&mut self, grid: &[Vec<Slot>], at: usize, rows: std::ops::Range<usize>, line: &Stroke) {
        let columns = grid.first().map_or(0, Vec::len);
        for r in rows {
            if at < columns && grid[r][at] == Slot::Covered {
                continue;
            }
            if at > 0
                && let Some((cell, _)) = self.cell_at(grid, r, at - 1)
            {
                sides(cell).right = line.clone();
            }
            if at < columns
                && let Some((cell, _)) = self.cell_at(grid, r, at)
            {
                sides(cell).left = line.clone();
            }
        }
    }
}

fn sides(cell: &mut Cell) -> &mut Sides<Stroke> {
    cell.stroke.get_or_insert_default()
}
