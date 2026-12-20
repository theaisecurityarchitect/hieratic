//! Charts of the kinds Word has had since 2016, in files that are there
//! already: waterfalls, funnels, histograms, Pareto charts, box plots,
//! sunbursts, treemaps and maps.
//!
//! They are written in another language than the older ones. What changes
//! are their names and numbers, the title and the workbook; how they look
//! stays. For programs that do not know these kinds a picture stands beside
//! each in the file, which is drawn anew.

use std::collections::{BTreeMap, BTreeSet};

use kheru_ooxml::chartex::NS_CX;
use kheru_ooxml::color as ink;
use serde_json::{Value, json};

use crate::chart::{
    Chart, ChartKind, ChartSeries, LabelPlace, Labels, MarkLabels, SeriesLabels, ValueFormat,
};
use crate::charting::{Cell, Column, Made, New, child, node, number_of, shown, too_much, words_in};
use crate::edit::{Trouble, shorten};
use crate::graft::Graft;
use crate::model::{Block, Document, FontName, Inl, Inline, Lang, Par, Theme};
use crate::places::{child_mut, cut, el, el_mut, listed, set_attr};
use crate::template::each_mut;
use crate::tree::{Kept, MAX_LEVELS, TreeNode};
use crate::values::{Color, Length, Size, Width};
use crate::xml::{self, Element, Node};

const A: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";
const R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
/// The kind of the relationship that leads to such a chart, and what the
/// file says the part is.
pub(crate) use kheru_ooxml::chartex::{CT as PART, REL as RELATIONSHIP};
/// The most rows that are read.
const MOST: usize = 20_000;
/// The most numbers of all series together.
const MOST_IN_ALL: usize = 200_000;
/// The most parts `inspect` shows of a tree, and rows of the others.
const LISTED: usize = 200;
const ROWS: usize = 50;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Waterfall,
    Funnel,
    Histogram,
    Pareto,
    Boxes,
    Map,
}

impl Kind {
    fn word(self) -> &'static str {
        match self {
            Self::Waterfall => "waterfall",
            Self::Funnel => "funnel",
            Self::Histogram => "histogram",
            Self::Pareto => "pareto",
            Self::Boxes => "box_plot",
            Self::Map => "map",
        }
    }
}

/// One series that is seen.
#[derive(Debug, Clone)]
struct One {
    name: Option<String>,
    values: Vec<Option<f64>>,
    /// The number of its data.
    id: String,
    /// What its numbers are for, and how they are written.
    meaning: String,
    format: String,
}

/// A chart that shows rows of numbers.
#[derive(Debug, Clone)]
struct Rows {
    kind: Kind,
    /// The names of the rows on each level, the innermost first.
    levels: Vec<Vec<Option<String>>>,
    series: Vec<One>,
    /// The rows of a waterfall that are sums.
    totals: Vec<usize>,
}

/// A chart that shows parts made of parts.
#[derive(Debug, Clone)]
struct Tree {
    kind: ChartKind,
    tree: Vec<TreeNode>,
    /// What it measures.
    name: Option<String>,
    /// The way to each part, in the order Word counts them.
    parts: Vec<Vec<String>>,
}

enum Held {
    Rows(Rows),
    Tree(Tree),
}

/// Whether this is a chart of these kinds, as Word writes it.
pub(crate) fn is_newer(root: &Element) -> bool {
    root.name == "cx:chartSpace" && root.attr("xmlns:cx") == Some(NS_CX)
}

fn unread() -> Trouble {
    Trouble::hint(
        "the chart is written in a way Hieratic does not know",
        "open the file in Word and save it again",
    )
}

// ---------------------------------------------------------------------------
// Reading
// ---------------------------------------------------------------------------

fn region(root: &Element) -> Option<&Element> {
    child(root, &["cx:chart", "cx:plotArea", "cx:plotAreaRegion"])
}

fn region_mut(root: &mut Element) -> Option<&mut Element> {
    let area = child_mut(child_mut(root, "cx:chart")?, "cx:plotArea")?;
    child_mut(area, "cx:plotAreaRegion")
}

fn is_on(e: &Element, key: &str) -> bool {
    matches!(e.attr(key), Some("1" | "true"))
}

/// Whether a series has numbers of its own and is seen.
fn counts(series: &Element) -> bool {
    series.name == "cx:series" && !is_on(series, "hidden") && series.child("cx:dataId").is_some()
}

fn data_of<'a>(root: &'a Element, id: &str) -> Option<&'a Element> {
    root.child("cx:chartData")?
        .elements()
        .find(|d| d.name == "cx:data" && d.attr("id") == Some(id))
}

/// The texts of a level by their places.
fn points(level: &Element) -> Result<Vec<Option<String>>, Trouble> {
    let number = |e: &Element, key: &str| {
        let n = e.attr(key).and_then(|v| v.trim().parse::<usize>().ok());
        n.filter(|n| *n <= MOST).ok_or_else(too_much)
    };
    let mut out = vec![None; number(level, "ptCount")?];
    for pt in level.elements().filter(|p| p.name == "cx:pt") {
        let i = number(pt, "idx")?;
        if let Some(slot) = out.get_mut(i) {
            *slot = Some(pt.text()).filter(|t| !t.trim().is_empty());
        }
    }
    Ok(out)
}

/// The names of the rows, level by level.
fn levels_of(data: &Element) -> Result<Vec<Vec<Option<String>>>, Trouble> {
    let names = data
        .elements()
        .find(|d| d.name == "cx:strDim" && matches!(d.attr("type"), Some("cat")));
    let mut out = Vec::new();
    for level in names.into_iter().flat_map(Element::elements) {
        if level.name != "cx:lvl" {
            continue;
        }
        if out.len() >= MAX_LEVELS + 2 {
            return Err(too_much());
        }
        out.push(points(level)?);
    }
    Ok(out)
}

/// The numbers: what they are for, the numbers, and how they are written.
fn numbers_of(data: &Element) -> Result<(String, Vec<Option<f64>>, String), Trouble> {
    let Some(held) = data.elements().find(|d| d.name == "cx:numDim") else {
        return Ok(("val".into(), Vec::new(), "General".into()));
    };
    let meaning = held.attr("type").unwrap_or("val").to_owned();
    let Some(level) = held.child("cx:lvl") else {
        return Ok((meaning, Vec::new(), "General".into()));
    };
    let values = points(level)?
        .iter()
        .map(|v| v.as_deref().and_then(number_of))
        .collect();
    let format = level.attr("formatCode").unwrap_or("General");
    Ok((meaning, values, format.to_owned()))
}

fn name_of(series: &Element) -> Option<String> {
    let name = child(series, &["cx:tx", "cx:txData", "cx:v"])?.text();
    (!name.trim().is_empty()).then_some(name)
}

/// Reads what the chart holds.
fn held(root: &Element) -> Result<Held, Trouble> {
    if !is_newer(root) {
        return Err(unread());
    }
    let seen: Vec<&Element> = region(root)
        .ok_or_else(unread)?
        .elements()
        .filter(|s| counts(s))
        .collect();
    let first = seen
        .first()
        .ok_or_else(|| Trouble::new("the chart holds nothing that can be changed"))?;
    let layout = |name: &str| child(first, &["cx:layoutPr", name]);
    let line = region(root)
        .into_iter()
        .flat_map(Element::elements)
        .any(|s| s.attr("layoutId") == Some("paretoLine"));
    let kind = match first.attr("layoutId") {
        Some("sunburst") => return tree_of(root, first, ChartKind::Sunburst).map(Held::Tree),
        Some("treemap") => return tree_of(root, first, ChartKind::Treemap).map(Held::Tree),
        Some("waterfall") => Kind::Waterfall,
        Some("funnel") => Kind::Funnel,
        Some("boxWhisker") => Kind::Boxes,
        Some("clusteredColumn") if line && layout("cx:binning").is_none() => Kind::Pareto,
        Some("clusteredColumn") => Kind::Histogram,
        Some("regionMap") => Kind::Map,
        _ => {
            return Err(Trouble::hint(
                "the chart is of a kind that did not exist when Hieratic was written",
                "change it in Word",
            ));
        }
    };
    let mut levels = Vec::new();
    let mut series = Vec::new();
    let mut in_all = 0;
    for one in seen {
        let id = one.child("cx:dataId").and_then(|d| d.attr("val"));
        let id = id.unwrap_or("0").to_owned();
        let data = data_of(root, &id).ok_or_else(unread)?;
        if levels.is_empty() {
            levels = levels_of(data)?;
        }
        let (meaning, values, format) = numbers_of(data)?;
        in_all += values.len();
        if in_all > MOST_IN_ALL {
            return Err(too_much());
        }
        series.push(One {
            name: name_of(one),
            values,
            id,
            meaning,
            format,
        });
    }
    let totals = layout("cx:subtotals")
        .into_iter()
        .flat_map(Element::elements)
        .filter_map(|i| i.attr("val")?.trim().parse().ok())
        .collect();
    Ok(Held::Rows(Rows {
        kind,
        levels,
        series,
        totals,
    }))
}

/// Reads the parts of a sunburst or a treemap.
fn tree_of(root: &Element, series: &Element, kind: ChartKind) -> Result<Tree, Trouble> {
    /// Puts a value where a way leads.
    fn put(nodes: &mut Vec<TreeNode>, way: &[String], value: Option<f64>) {
        let Some((name, rest)) = way.split_first() else {
            return;
        };
        if nodes.last().is_none_or(|n| n.name != *name) {
            nodes.push(TreeNode {
                name: name.clone(),
                ..TreeNode::default()
            });
        }
        let Some(node) = nodes.last_mut() else { return };
        if rest.is_empty() {
            if let Some(v) = value {
                node.value = Some(node.value.unwrap_or(0.0) + v);
            }
        } else {
            put(&mut node.children, rest, value);
        }
    }
    let id = series.child("cx:dataId").and_then(|d| d.attr("val"));
    let data = data_of(root, id.unwrap_or("0")).ok_or_else(unread)?;
    let levels = levels_of(data)?;
    let (_, values, _) = numbers_of(data)?;
    let rows = levels.iter().map(Vec::len).max().unwrap_or(0);
    let mut tree = Vec::new();
    let mut parts: Vec<Vec<String>> = Vec::new();
    let mut last: Vec<String> = Vec::new();
    for row in 0..rows {
        let cells: Vec<Option<&String>> = levels
            .iter()
            .rev()
            .map(|l| l.get(row).and_then(Option::as_ref))
            .collect();
        let Some(deepest) = cells.iter().rposition(Option::is_some) else {
            continue;
        };
        // A name that is left out is that of the row above.
        let way: Vec<String> = cells[..=deepest]
            .iter()
            .enumerate()
            .map(|(i, c)| (*c).or(last.get(i)).cloned().unwrap_or_default())
            .collect();
        let same = way.iter().zip(&last).take_while(|(a, b)| a == b).count();
        parts.extend((same..way.len()).map(|depth| way[..=depth].to_vec()));
        put(&mut tree, &way, values.get(row).copied().flatten());
        last = way;
    }
    Ok(Tree {
        kind,
        tree,
        name: name_of(series),
        parts,
    })
}

/// The title somebody wrote.
pub(crate) fn title_of(root: &Element) -> Option<String> {
    let tx = child(root, &["cx:chart", "cx:title", "cx:tx"])?;
    let mut text: String = tx.descendants("a:t").iter().map(|t| t.text()).collect();
    if text.trim().is_empty() {
        text = tx.descendants("cx:v").iter().map(|t| t.text()).collect();
    }
    let text = text.trim().to_owned();
    (!text.is_empty()).then_some(text)
}

/// A colour as it is written below an element.
fn color_in(fill: &Element) -> Option<ink::Color> {
    let mut text = format!("<x xmlns:a=\"{A}\">");
    fill.write(&mut text);
    text.push_str("</x>");
    let limits = kheru_ooxml::Limits::default();
    let x = kheru_ooxml::xml::parse(text.as_bytes(), &limits).ok()?;
    ink::Color::parse_child(x.elements().next()?)
}

fn fill_of(e: &Element) -> Option<ink::Color> {
    color_in(child(e, &["cx:spPr", "a:solidFill"])?)
}

fn place_of(point: &Element) -> Option<usize> {
    let key = if point.name == "cx:idx" { "val" } else { "idx" };
    point.attr(key)?.trim().parse().ok()
}

fn first_series(root: &Element) -> Option<&Element> {
    region(root)?.elements().find(|s| counts(s))
}

/// The colours the parts have of their own, by the ways that lead to them.
fn colors_of(root: &Element, tree: &Tree) -> Kept {
    let mut out = Kept::new();
    for point in first_series(root).into_iter().flat_map(Element::elements) {
        if point.name == "cx:dataPt"
            && let Some(way) = place_of(point).and_then(|i| tree.parts.get(i))
            && let Some(color) = fill_of(point)
        {
            out.insert(way.clone(), color);
        }
    }
    out
}

impl Rows {
    /// The name of a row: with that of the levels around it, if it has some.
    fn label(&self, row: usize) -> String {
        let cell = |level: &Vec<Option<String>>| {
            // Outer names stand once, at the first of their rows.
            let up = level.get(..=row).unwrap_or(level);
            up.iter().rev().flatten().next().cloned()
        };
        let inner = self.levels.first().and_then(|l| l.get(row)?.clone());
        let around = self.levels.iter().skip(1).filter_map(cell);
        let all: Vec<String> = inner.into_iter().chain(around).collect();
        all.join(", ")
    }

    fn labels(&self) -> Vec<String> {
        let count = self.levels.iter().map(Vec::len).max().unwrap_or(0);
        if self.levels.len() == 1 {
            let texts = self.levels[0].iter();
            return texts.map(|t| t.clone().unwrap_or_default()).collect();
        }
        (0..count).map(|i| self.label(i)).collect()
    }

    fn len(&self) -> usize {
        let values = self.series.iter().map(|s| s.values.len());
        values
            .chain(self.levels.iter().map(Vec::len))
            .max()
            .unwrap_or(0)
    }

    /// The names of the boxes, and the rows of each.
    fn groups(&self) -> (Vec<String>, Vec<Vec<usize>>) {
        let mut places: BTreeMap<String, usize> = BTreeMap::new();
        let (mut names, mut rows) = (Vec::new(), Vec::<Vec<usize>>::new());
        for (row, name) in self.labels().into_iter().enumerate() {
            let at = *places.entry(name.clone()).or_insert_with(|| {
                names.push(name);
                rows.push(Vec::new());
                rows.len() - 1
            });
            rows[at].push(row);
        }
        (names, rows)
    }

    fn samples(&self, series: &One) -> Vec<Vec<Option<f64>>> {
        let (_, rows) = self.groups();
        rows.iter()
            .map(|rows| {
                rows.iter()
                    .map(|r| series.values.get(*r).copied().flatten())
                    .filter(Option::is_some)
                    .collect()
            })
            .collect()
    }

    /// Lays the new names and numbers over the old. Gives for each old row
    /// the one it is now.
    fn update(&mut self, new: &New) -> Result<Vec<Option<usize>>, Trouble> {
        let word = self.kind.word();
        let old = self.labels();
        let had = self.len();
        let boxes = self.kind == Kind::Boxes;
        if new.labels.is_some() && self.levels.is_empty() {
            return Err(Trouble::hint(
                match self.kind {
                    Kind::Histogram => "a histogram has no labels: it counts its values",
                    _ => "the chart has no labels",
                },
                "give only \"series\"",
            ));
        }
        if self.levels.len() > 1
            && new.labels.is_none()
            && let Some(series) = &new.series
            && boxes
            && !series.is_empty()
        {
            return Err(Trouble::hint(
                "the labels of the chart stand on several levels",
                "give \"labels\" as well: they are then on one level",
            ));
        }
        if let Some(given) = &new.series {
            for (i, s) in given.iter().enumerate() {
                let called = match &s.name {
                    Some(name) => format!("the series \"{}\"", shorten(name)),
                    None => format!("series {}", i + 1),
                };
                if !s.x.is_empty()
                    || !s.sizes.is_empty()
                    || s.errors.is_some()
                    || s.x_errors.is_some()
                    || s.label_texts.is_some()
                {
                    return Err(Trouble::hint(
                        format!(
                            "a chart of the kind \"{word}\" takes only numbers, and {called} has more"
                        ),
                        if boxes {
                            "write {\"samples\": [[1, 2, 3], [4, 5, 6]]}, a list for each label"
                        } else {
                            "write {\"values\": [1, 2, 3]}"
                        },
                    ));
                }
                let samples = s.samples.is_some();
                if samples && !boxes {
                    return Err(Trouble::hint(
                        format!("a chart of the kind \"{word}\" has no \"samples\""),
                        "write {\"values\": [1, 2, 3]}",
                    ));
                }
                if boxes && !samples && !self.levels.is_empty() {
                    return Err(Trouble::hint(
                        format!(
                            "{called} has \"values\", and the chart shows how many numbers spread for each label"
                        ),
                        "write {\"samples\": [[1, 2, 3], [4, 5, 6]]}, a list for each label",
                    ));
                }
            }
            let most = self.series.len();
            if given.len() != most && !boxes {
                return Err(Trouble::hint(
                    format!(
                        "a chart of the kind \"{word}\" shows {most} series, and {} are given",
                        given.len()
                    ),
                    "give as many series as it has",
                ));
            }
        }
        if boxes {
            self.update_boxes(new)?;
        } else {
            if let Some(labels) = &new.labels {
                self.levels = vec![labels.iter().cloned().map(Some).collect()];
            }
            for (one, given) in self.series.iter_mut().zip(new.series.iter().flatten()) {
                if given.name.is_some() {
                    one.name.clone_from(&given.name);
                }
                one.values.clone_from(&given.values);
            }
            let rows = self.levels.iter().map(Vec::len).max();
            for s in &self.series {
                if let Some(rows) = rows
                    && rows != s.values.len()
                {
                    return Err(Trouble::hint(
                        format!("the chart has {rows} labels and {} values", s.values.len()),
                        "give one value for each label, null where there is none; new \"labels\" need new \"series\" if there are more or fewer of them",
                    ));
                }
            }
        }
        if self
            .series
            .iter()
            .any(|s| s.values.iter().all(Option::is_none))
        {
            return Err(Trouble::new("a series of the chart has no number"));
        }

        // A row keeps its look as long as its name stays, or its place if it
        // only has another name.
        let names = self.labels();
        let now = self.len();
        let mut place: BTreeMap<&str, usize> = BTreeMap::new();
        for (i, name) in names.iter().enumerate() {
            place.entry(name).or_insert(i);
        }
        let before: BTreeSet<&str> = old.iter().map(String::as_str).collect();
        let moved: Vec<Option<usize>> = (0..had)
            .map(|i| {
                let Some(name) = old.get(i) else {
                    return (i < now).then_some(i);
                };
                if let Some(at) = place.get(name.as_str()) {
                    // Several may have the same name.
                    return Some(if names.get(i) == Some(name) { i } else { *at });
                }
                let renamed = now == had && !names.get(i).is_some_and(|n| before.contains(&**n));
                renamed.then_some(i)
            })
            .collect();
        match &new.totals {
            Some(totals) => {
                let mut rows = Vec::new();
                for total in totals {
                    let there = names.iter().position(|n| n.trim() == total.trim());
                    rows.push(there.ok_or_else(|| {
                        Trouble::hint(
                            format!("\"{}\" is none of the labels", shorten(total)),
                            format!("the labels are: {}", listed(&names)),
                        )
                    })?);
                }
                self.totals = rows;
            }
            None => {
                let rows = self.totals.iter();
                self.totals = rows.filter_map(|i| *moved.get(*i)?).collect();
            }
        }
        self.totals.sort_unstable();
        self.totals.dedup();
        Ok(moved)
    }

    fn update_boxes(&mut self, new: &New) -> Result<(), Trouble> {
        let (had, rows) = self.groups();
        let names = new.labels.clone().unwrap_or_else(|| had.clone());
        let Some(given) = &new.series else {
            if names.len() != had.len() {
                return Err(Trouble::hint(
                    format!(
                        "the chart has {} labels, and {} are given",
                        had.len(),
                        names.len()
                    ),
                    "give as many, or \"series\" with \"samples\" as well",
                ));
            }
            let mut level = vec![None; self.len()];
            for (name, rows) in names.iter().zip(rows) {
                for row in rows {
                    level[row] = Some(name.clone());
                }
            }
            self.levels = vec![level];
            return Ok(());
        };
        let flat = self.levels.is_empty();
        let mut lists: Vec<Vec<Vec<Option<f64>>>> = Vec::new();
        for (i, s) in given.iter().enumerate() {
            let list = s.samples.clone().unwrap_or_else(|| vec![s.values.clone()]);
            let wanted = if flat { 1 } else { names.len() };
            if list.len() != wanted {
                return Err(Trouble::hint(
                    format!(
                        "series {} has {} lists of samples, and there are {wanted} labels",
                        i + 1,
                        list.len()
                    ),
                    "give a list of numbers for each label",
                ));
            }
            lists.push(list);
        }
        // Each label has as many rows as its longest list.
        let groups = if flat { 1 } else { names.len() };
        let long: Vec<usize> = (0..groups)
            .map(|g| lists.iter().map(|l| l[g].len()).max().unwrap_or(0).max(1))
            .collect();
        let all: usize = long.iter().sum();
        if all > MOST || all.saturating_mul(lists.len()) > MOST_IN_ALL {
            return Err(Trouble::hint(
                "the chart would have more numbers than can be written",
                format!("give at most {MOST} numbers in a series"),
            ));
        }
        if !flat {
            let level = names.iter().zip(&long);
            self.levels = vec![
                level
                    .flat_map(|(name, n)| std::iter::repeat_n(Some(name.clone()), *n))
                    .collect(),
            ];
        }
        let free = |series: &[One]| {
            let used = series.iter().filter_map(|s| s.id.parse::<u32>().ok());
            used.max().map_or(0, |n| n.saturating_add(1)).to_string()
        };
        for (i, (s, list)) in given.iter().zip(lists).enumerate() {
            let values: Vec<Option<f64>> = list
                .into_iter()
                .zip(&long)
                .flat_map(|(l, n)| {
                    let gaps = n - l.len().min(*n);
                    l.into_iter().chain(std::iter::repeat_n(None, gaps))
                })
                .collect();
            if let Some(one) = self.series.get_mut(i) {
                if s.name.is_some() {
                    one.name.clone_from(&s.name);
                }
                one.values = values;
                continue;
            }
            if s.name.is_none() {
                return Err(Trouble::hint(
                    format!("the new series at place {} has no name", i + 1),
                    "give it a \"name\"",
                ));
            }
            let Some(last) = self.series.last() else {
                break;
            };
            let one = One {
                name: s.name.clone(),
                values,
                id: free(&self.series),
                ..last.clone()
            };
            self.series.push(one);
        }
        self.series.truncate(given.len());
        Ok(())
    }

    /// Writes the rows into the chart and gives its new workbook.
    fn put(&self, root: &mut Element, moved: &[Option<usize>]) -> Result<Vec<u8>, Trouble> {
        let mut columns = Vec::new();
        let rows = self.len();
        for level in self.levels.iter().rev() {
            columns.push(Column {
                head: String::new(),
                cells: (0..rows)
                    .map(|i| level.get(i).cloned().flatten())
                    .map(|t| t.map_or(Cell::Empty, Cell::Text))
                    .collect(),
                format: None,
            });
        }
        let shift = columns.len();
        let place = |from: usize, to: usize| {
            let letter = kheru_ooxml::workbook::column_name;
            let end = rows.max(1) + 1;
            format!("Sheet1!${}$2:${}${end}", letter(from), letter(to))
        };
        let pts = |values: &mut dyn Iterator<Item = Option<String>>| -> Vec<Node> {
            values
                .enumerate()
                .filter_map(|(i, v)| {
                    let text = vec![Node::Text(v?)];
                    Some(node("cx:pt", &[("idx", &i.to_string())], text))
                })
                .collect()
        };
        let count = rows.to_string();
        let mut data = Vec::new();
        for (i, s) in self.series.iter().enumerate() {
            let mut dims = Vec::new();
            if shift > 0 {
                let mut inner = vec![words_in("cx:f", &place(0, shift - 1))];
                for level in &self.levels {
                    let texts = &mut level.iter().cloned();
                    inner.push(node("cx:lvl", &[("ptCount", &count)], pts(texts)));
                }
                dims.push(node("cx:strDim", &[("type", "cat")], inner));
            }
            let mut texts = s
                .values
                .iter()
                .map(|v| v.map(kheru_ooxml::workbook::number));
            let level = node(
                "cx:lvl",
                &[("ptCount", &count), ("formatCode", &s.format)],
                pts(&mut texts),
            );
            let inner = vec![words_in("cx:f", &place(shift + i, shift + i)), level];
            dims.push(node("cx:numDim", &[("type", &s.meaning)], inner));
            data.push(node("cx:data", &[("id", &s.id)], dims));
            columns.push(Column {
                head: s.name.clone().unwrap_or_default(),
                cells: s
                    .values
                    .iter()
                    .map(|v| v.map_or(Cell::Empty, Cell::Number))
                    .collect(),
                format: Some(s.format.clone()).filter(|f| f != "General"),
            });
        }
        set_data(root, data)?;

        let region = region_mut(root).ok_or_else(unread)?;
        // Series nobody sees would keep the old numbers.
        region
            .children
            .retain(|n| el(n).is_none_or(|e| e.name != "cx:series" || !is_on(e, "hidden")));
        let places: Vec<usize> = region
            .children
            .iter()
            .enumerate()
            .filter(|(_, n)| el(n).is_some_and(counts))
            .map(|(i, _)| i)
            .collect();
        for at in places.iter().skip(self.series.len()).rev() {
            region.children.remove(*at);
        }
        if let Some(last) = places.last().copied()
            && places.len() < self.series.len()
            && let Some(model) = region.children.get(last).and_then(el).cloned()
        {
            let all = |key: &str| -> BTreeSet<String> {
                let series = region.elements().filter_map(|s| s.attr(key));
                series.map(str::to_owned).collect()
            };
            let (mut ids, formats) = (all("uniqueId"), all("formatIdx"));
            let mut format = formats.iter().filter_map(|f| f.parse::<u32>().ok()).max();
            let mut more = Vec::new();
            for n in places.len()..self.series.len() {
                let mut e = model.clone();
                e.children.retain(|n| {
                    el(n).is_none_or(|e| !matches!(e.name.as_str(), "cx:dataPt" | "cx:spPr"))
                });
                let mut tail = n;
                let id = loop {
                    let id = format!("{{00000000-7E17-4EDD-98BD-{tail:012X}}}");
                    if ids.insert(id.clone()) {
                        break id;
                    }
                    tail += 1;
                };
                set_attr(&mut e, "uniqueId", id);
                if let Some(format) = &mut format {
                    *format = format.saturating_add(1);
                    set_attr(&mut e, "formatIdx", format.to_string());
                }
                more.push(Node::Element(e));
            }
            region.children.splice(last + 1..last + 1, more);
        }
        let names = matches!(self.kind, Kind::Waterfall | Kind::Funnel | Kind::Map);
        let held = region.children.iter_mut().filter_map(el_mut);
        for (i, (e, s)) in held.filter(|e| counts(e)).zip(&self.series).enumerate() {
            let cell = format!(
                "Sheet1!${}$1",
                kheru_ooxml::workbook::column_name(shift + i)
            );
            if let Some(id) = child_mut(e, "cx:dataId") {
                set_attr(id, "val", s.id.clone());
            }
            set_name(e, s.name.as_deref(), &cell);
            follow(e, 0, &|i| match moved.get(i) {
                Some(to) if names => *to,
                // Boxes, columns and ranges are counted otherwise.
                _ => (i < rows).then_some(i),
            });
            if self.kind == Kind::Waterfall {
                put_totals(e, &self.totals);
            }
        }
        self.widen(root);
        crate::charting::workbook(&columns)
    }

    /// Takes the ends off the axes that the new numbers go beyond.
    fn widen(&self, root: &mut Element) {
        let values = || self.series.iter().flat_map(|s| s.values.iter().flatten());
        let ends = |list: &mut dyn Iterator<Item = f64>| {
            list.fold((0.0f64, 0.0f64), |(a, b), v| (a.min(v), b.max(v)))
        };
        let (low, high) = match self.kind {
            Kind::Waterfall => {
                let mut sum = 0.0;
                let series = self.series.first();
                let steps = series.into_iter().flat_map(|s| s.values.iter().enumerate());
                let mut sums = steps.map(|(i, v)| {
                    let v = v.unwrap_or(0.0);
                    sum = if self.totals.contains(&i) { v } else { sum + v };
                    sum
                });
                ends(&mut sums)
            }
            Kind::Boxes => {
                let all = values().copied();
                all.fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), v| {
                    (a.min(v), b.max(v))
                })
            }
            Kind::Pareto => {
                let mut sums: BTreeMap<String, f64> = BTreeMap::new();
                let names = self.labels();
                for s in &self.series {
                    for (name, v) in names.iter().zip(&s.values) {
                        *sums.entry(name.clone()).or_default() += v.unwrap_or(0.0);
                    }
                }
                ends(&mut sums.into_values())
            }
            // How high its columns are depends on ranges Word chooses.
            Kind::Histogram => (0.0, f64::INFINITY),
            Kind::Funnel | Kind::Map => return,
        };
        let area = child_mut(root, "cx:chart").and_then(|c| child_mut(c, "cx:plotArea"));
        let axes = area.into_iter().flat_map(|a| a.children.iter_mut());
        for axis in axes.filter_map(el_mut).filter(|e| e.name == "cx:axis") {
            let shares = axis
                .child("cx:units")
                .is_some_and(|u| u.attr("unit") == Some("percentage"));
            let Some(scaling) = child_mut(axis, "cx:valScaling").filter(|_| !shares) else {
                continue;
            };
            let end = |key: &str| scaling.attr(key).and_then(number_of);
            let (bottom, top) = (end("min"), end("max"));
            if bottom.is_some_and(|v| low < v) {
                set_attr(scaling, "min", "auto".into());
            }
            if top.is_some_and(|v| high > v) {
                set_attr(scaling, "max", "auto".into());
            }
        }
    }

    /// A chart of the older kinds that shows the same.
    fn chart(&self, theme: &Theme, root: &Element) -> Chart {
        let labels = self.labels();
        let first = first_series(root);
        let color = first
            .and_then(fill_of)
            .map(|c| crate::tree::on_paper(&c, theme))
            .map(|[r, g, b]| Color::Rgb(r, g, b));
        let one = |s: &One| ChartSeries {
            name: s.name.clone().unwrap_or_default(),
            values: s.values.clone(),
            color,
            ..ChartSeries::default()
        };
        let mut out = Chart {
            labels: Labels::Names(labels.clone()),
            series: self.series.iter().take(1).map(one).collect(),
            ..Chart::default()
        };
        let values = || self.series.iter().flat_map(|s| s.values.iter().flatten());
        let below = values().any(|v| *v < 0.0);
        let above = values().any(|v| *v > 0.0);
        let layout = |name: &str| child(first?, &["cx:layoutPr", "cx:binning", name]);
        out.kind = match self.kind {
            Kind::Waterfall => {
                let totals = self.totals.iter().filter_map(|i| labels.get(*i));
                out.totals = totals.cloned().collect();
                // Its steps have colours of their own.
                out.series[0].color = None;
                ChartKind::Waterfall
            }
            Kind::Funnel if !below && above => ChartKind::Funnel,
            Kind::Pareto if !below && above => {
                let (names, rows) = self.groups();
                let sums = |s: &One| -> Vec<Option<f64>> {
                    let sum = |rows: &Vec<usize>| {
                        let all = rows.iter().filter_map(|r| s.values.get(*r)?.as_ref());
                        Some(all.sum())
                    };
                    rows.iter().map(sum).collect()
                };
                out.series[0].values = self.series.first().map(sums).unwrap_or_default();
                out.labels = Labels::Names(names);
                ChartKind::Pareto
            }
            Kind::Histogram => {
                out.labels = Labels::Unset;
                let (low, high) = values().fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), v| {
                    (a.min(*v), b.max(*v))
                });
                let given = |name: &str| layout(name)?.attr("val").and_then(number_of);
                let wide = given("cx:binSize").filter(|w| *w > 0.0 && (high - low) / w < 90.0);
                out.bin_width = wide;
                let count = given("cx:binCount").filter(|n| *n >= 1.0 && *n <= 100.0);
                out.bins = count.filter(|_| wide.is_none()).map(|n| n as u32);
                ChartKind::Histogram
            }
            Kind::Boxes => {
                let (names, _) = self.groups();
                let mut samples = Vec::new();
                let mut all = Vec::new();
                for s in &self.series {
                    let name = s.name.clone().unwrap_or_default();
                    if names.is_empty() {
                        all.push(name);
                        samples.push(s.values.iter().copied().filter(Option::is_some).collect());
                        continue;
                    }
                    all.extend(names.iter().map(|n| match self.series.len() {
                        1 => n.clone(),
                        _ => format!("{n}, {name}"),
                    }));
                    samples.extend(self.samples(s));
                }
                out.labels = Labels::Names(all);
                out.series[0].values = Vec::new();
                out.series[0].samples = samples;
                ChartKind::BoxPlot
            }
            Kind::Map => ChartKind::Bar,
            Kind::Funnel | Kind::Pareto => ChartKind::Column,
        };
        out
    }
}

// ---------------------------------------------------------------------------
// Writing
// ---------------------------------------------------------------------------

/// Exchanges the data of a chart; what leads to the workbook stays.
fn set_data(root: &mut Element, data: Vec<Node>) -> Result<(), Trouble> {
    let held = child_mut(root, "cx:chartData").ok_or_else(unread)?;
    held.children
        .retain(|n| el(n).is_none_or(|e| e.name != "cx:data"));
    let at = held
        .children
        .iter()
        .position(|n| el(n).is_some_and(|e| e.name == "cx:extLst"))
        .unwrap_or(held.children.len());
    held.children.splice(at..at, data);
    Ok(())
}

/// Writes the name of a series and the cell it stands in.
fn set_name(series: &mut Element, name: Option<&str>, cell: &str) {
    let Some(name) = name else {
        series
            .children
            .retain(|n| el(n).is_none_or(|e| e.name != "cx:tx"));
        return;
    };
    let inner = vec![words_in("cx:f", cell), words_in("cx:v", name)];
    let tx = node("cx:tx", &[], vec![node("cx:txData", &[], inner)]);
    let there = series
        .children
        .iter()
        .position(|n| el(n).is_some_and(|e| e.name == "cx:tx"));
    match there {
        Some(i) => series.children[i] = tx,
        None => series.children.insert(0, tx),
    }
}

/// Lets what is said about single points follow them to their new places.
fn follow(e: &mut Element, depth: usize, to: &dyn Fn(usize) -> Option<usize>) {
    if depth > 3 {
        return;
    }
    let mut seen = BTreeSet::new();
    e.children.retain_mut(|n| {
        let Some(c) = el_mut(n) else { return true };
        let key = match c.name.as_str() {
            "cx:dataPt" | "cx:dataLabel" | "cx:dataLabelHidden" => "idx",
            "cx:idx" => "val",
            _ => return true,
        };
        let Some(new) = place_of(c).and_then(to) else {
            return false;
        };
        set_attr(c, key, new.to_string());
        seen.insert((c.name.clone(), new))
    });
    for inner in e.children.iter_mut().filter_map(el_mut) {
        follow(inner, depth + 1, to);
    }
}

/// Says which rows of a waterfall are sums.
fn put_totals(series: &mut Element, totals: &[usize]) {
    let rows: Vec<Node> = totals
        .iter()
        .map(|i| node("cx:idx", &[("val", &i.to_string())], Vec::new()))
        .collect();
    let layout = child_mut(series, "cx:layoutPr");
    let Some(layout) = layout else {
        if rows.is_empty() {
            return;
        }
        let new = vec![node("cx:subtotals", &[], rows)];
        let at = series
            .children
            .iter()
            .position(|n| el(n).is_some_and(|e| matches!(&*e.name, "cx:axisId" | "cx:extLst")))
            .unwrap_or(series.children.len());
        series.children.insert(at, node("cx:layoutPr", &[], new));
        return;
    };
    let at = layout
        .children
        .iter()
        .position(|n| el(n).is_some_and(|e| e.name == "cx:subtotals"));
    match at {
        Some(i) => layout.children[i] = node("cx:subtotals", &[], rows),
        None if rows.is_empty() => {}
        None => {
            let at = layout
                .children
                .iter()
                .position(|n| el(n).is_some_and(|e| e.name == "cx:extLst"))
                .unwrap_or(layout.children.len());
            layout.children.insert(at, node("cx:subtotals", &[], rows));
        }
    }
}

fn set_title(root: &mut Element, text: &str) -> Result<(), Trouble> {
    let chart = child_mut(root, "cx:chart").ok_or_else(unread)?;
    if text.trim().is_empty() {
        chart
            .children
            .retain(|n| el(n).is_none_or(|e| e.name != "cx:title"));
        return Ok(());
    }
    if chart.child("cx:title").is_none() {
        let place = [("pos", "t"), ("align", "ctr"), ("overlay", "0")];
        chart
            .children
            .insert(0, node("cx:title", &place, Vec::new()));
    }
    let title = child_mut(chart, "cx:title").ok_or_else(unread)?;
    crate::charting::write_title(title, text, "cx");
    if root.attr("xmlns:a").is_none() {
        set_attr(root, "xmlns:a", A.into());
    }
    Ok(())
}

/// Whether a chart shows names and values at its parts.
fn labels_shown(series: &Element) -> (bool, bool) {
    let shown = child(series, &["cx:dataLabels", "cx:visibility"]);
    let says = |key: &str| shown.is_some_and(|v| is_on(v, key));
    (says("categoryName"), says("value"))
}

/// The sunburst or the treemap as if it was asked for anew.
fn tree_chart(tree: &Tree, root: &Element) -> Chart {
    let series = first_series(root);
    let (names, values) = series.map_or((true, false), labels_shown);
    let labels = series.and_then(|s| s.child("cx:dataLabels"));
    let format = labels
        .and_then(|l| l.child("cx:numFmt"))
        .and_then(|f| f.attr("formatCode"))
        .filter(|f| *f != "General");
    let look = labels.and_then(|l| {
        let all = l.descendants("a:defRPr");
        all.first().copied().cloned()
    });
    let look = look.as_ref();
    let font = look
        .and_then(|l| l.child("a:latin")?.attr("typeface"))
        .filter(|f| !f.starts_with('+') && !f.trim().is_empty());
    let size = look.and_then(|l| l.attr("sz")).and_then(number_of);
    Chart {
        kind: tree.kind,
        tree: tree.tree.clone(),
        labels: if names || values {
            Labels::Marks(MarkLabels {
                value: Some(values),
                position: LabelPlace::Auto,
                format: format.map(|f| ValueFormat::Code(f.to_owned())),
                ..MarkLabels::default()
            })
        } else {
            Labels::Off
        },
        font: font.map(|f| FontName(f.to_owned())),
        size: size
            .filter(|s| (400.0..=7200.0).contains(s))
            .map(|s| Size(Length::pt(s / 100.0))),
        ..Chart::default()
    }
}

/// The chart that shows the same as one of the file.
fn chart_of(held: &Held, root: &Element, theme: &Theme) -> (Chart, Kept) {
    let (mut chart, kept) = match held {
        Held::Rows(rows) => (rows.chart(theme, root), Kept::new()),
        Held::Tree(tree) => (tree_chart(tree, root), colors_of(root, tree)),
    };
    chart.title = title_of(root);
    (chart, kept)
}

/// Writes a document that holds one chart.
fn document(
    graft: &Graft,
    chart: Chart,
    kept: Kept,
    (w, h): (f64, f64),
) -> Result<Vec<u8>, Trouble> {
    let mut doc = Document {
        hieratic: 1,
        theme: graft.theme(),
        ..Document::default()
    };
    doc.props.lang = graft.language().map(Lang);
    doc.derived.kept = kept;
    let chart = Chart {
        width: Some(Width::Fixed(Length::pt(w))),
        height: Some(Width::Fixed(Length::pt(h))),
        ..chart
    };
    doc.content.0.push(Block::Par(Par {
        text: Inline(vec![Inl::Chart(Box::new(chart))]),
        ..Par::default()
    }));
    crate::docx::write(&doc, graft.deadline, 64 << 20).map_err(Trouble::new)
}

/// What another program reads of a package that was just written.
fn parts(package: &[u8]) -> Result<BTreeMap<String, Vec<u8>>, Trouble> {
    let limits = crate::zip::ZipLimits {
        max_entries: 1000,
        max_entry_bytes: 64 << 20,
        max_total_bytes: 128 << 20,
    };
    let all = crate::zip::read(package, limits).map_err(Trouble::new)?;
    Ok(all.into_iter().map(|e| (e.name, e.data)).collect())
}

/// Puts another tree into a chart and gives its new workbook.
fn put_tree(
    graft: &Graft,
    root: &mut Element,
    old: &Tree,
    tree: &[TreeNode],
    size: (f64, f64),
) -> Result<Vec<u8>, Trouble> {
    fn colored(nodes: &[TreeNode]) -> bool {
        nodes
            .iter()
            .any(|n| n.color.is_some() || colored(&n.children))
    }
    let kept = colors_of(root, old);
    // Word's own charts leave the colours to their style.
    let each = colored(tree) || !old.parts.is_empty() && kept.len() == old.parts.len();
    let wanted = Tree {
        tree: tree.to_vec(),
        ..old.clone()
    };
    let mut chart = tree_chart(&wanted, root);
    chart.title = title_of(root);
    let mut made = parts(&document(graft, chart, kept, size)?)?;
    let missing = || Trouble::new("the new chart cannot be read");
    let fresh = made
        .get("word/charts/chartEx1.xml")
        .and_then(|data| xml::parse_bytes(data, crate::edit::limits()).ok())
        .ok_or_else(missing)?;
    let book = made
        .keys()
        .find(|n| n.ends_with(".xlsx"))
        .cloned()
        .and_then(|n| made.remove(&n))
        .ok_or_else(missing)?;
    let Held::Tree(new) = held(&fresh)? else {
        return Err(missing());
    };

    let series = first_series(&fresh).ok_or_else(missing)?.clone();
    let id = series.child("cx:dataId").and_then(|d| d.attr("val"));
    let data = data_of(&fresh, id.unwrap_or("0")).ok_or_else(missing)?;
    set_data(root, vec![Node::Element(data.clone())])?;

    let region = region_mut(root).ok_or_else(unread)?;
    let mut there = false;
    region.children.retain(|n| {
        el(n).is_none_or(|e| {
            let first = counts(e) && !there;
            there |= first;
            first || e.name != "cx:series"
        })
    });
    let one = region
        .children
        .iter_mut()
        .filter_map(el_mut)
        .find(|e| counts(e))
        .ok_or_else(unread)?;
    if let Some(e) = child_mut(one, "cx:dataId") {
        set_attr(e, "val", id.unwrap_or("0").to_owned());
    }
    let cell = child(&series, &["cx:tx", "cx:txData", "cx:f"]).map(Element::text);
    let name = old.name.clone().or_else(|| name_of(&series));
    set_name(one, name.as_deref(), &cell.unwrap_or_default());
    if each {
        let mine = |n: &Node| el(n).is_some_and(|e| e.name == "cx:dataPt");
        one.children.retain(|n| !mine(n));
        let at = one
            .children
            .iter()
            .position(|n| {
                el(n).is_some_and(|e| {
                    !matches!(
                        &*e.name,
                        "cx:tx" | "cx:spPr" | "cx:valueColors" | "cx:valueColorPositions"
                    )
                })
            })
            .unwrap_or(one.children.len());
        let points = series.children.iter().filter(|n| mine(n)).cloned();
        one.children.splice(at..at, points);
        if let (Some(labels), Some(new)) = (
            child_mut(one, "cx:dataLabels"),
            series.child("cx:dataLabels"),
        ) {
            *labels = new.clone();
        }
    } else {
        let places: BTreeMap<&Vec<String>, usize> =
            new.parts.iter().enumerate().map(|(i, w)| (w, i)).collect();
        follow(one, 0, &|i| places.get(old.parts.get(i)?).copied());
    }
    Ok(book)
}

/// Writes other names, numbers and another title into a chart, and gives its
/// new workbook if the old one does not fit any more.
pub(crate) fn renew(
    graft: &mut Graft,
    root: &mut Element,
    new: &New,
    size: (f64, f64),
) -> Result<Option<Vec<u8>>, Trouble> {
    let held = held(root)?;
    if let Some(title) = &new.title {
        set_title(root, title)?;
    }
    match held {
        Held::Tree(old) => {
            let word = if old.kind == ChartKind::Sunburst {
                "a sunburst"
            } else {
                "a treemap"
            };
            for (key, given) in [
                ("labels", new.labels.is_some()),
                ("series", new.series.is_some()),
                ("totals", new.totals.is_some()),
            ] {
                if given {
                    return Err(Trouble::hint(
                        format!("the chart is {word}, which has no \"{key}\""),
                        "write \"tree\": [{\"name\": \"…\", \"children\": [{\"name\": \"…\", \"value\": 3}]}]",
                    ));
                }
            }
            let Some(tree) = &new.tree else {
                return Ok(None);
            };
            put_tree(graft, root, &old, tree, size).map(Some)
        }
        Held::Rows(mut rows) => {
            if new.tree.is_some() {
                return Err(Trouble::hint(
                    format!(
                        "a chart of the kind \"{}\" has no \"tree\"",
                        rows.kind.word()
                    ),
                    "give it \"labels\" and \"series\"",
                ));
            }
            if new.totals.is_some() && rows.kind != Kind::Waterfall {
                return Err(Trouble::hint(
                    "only a waterfall has \"totals\"",
                    "leave them out",
                ));
            }
            if new.labels.is_none() && new.series.is_none() && new.totals.is_none() {
                return Ok(None);
            }
            let moved = rows.update(new)?;
            if rows.kind == Kind::Map && new.labels.is_some() {
                graft.work.said.push(Trouble::hint(
                    "Word looks places it does not know yet up on the web when the file is opened",
                    "write the names of countries and regions as they stand on a map",
                ));
            }
            rows.put(root, &moved).map(Some)
        }
    }
}

/// Writes the names and numbers again as they are, after placeholders in
/// them were filled, and gives the workbook that goes with them.
pub(crate) fn settle(root: &mut Element) -> Result<Vec<u8>, Trouble> {
    match held(root)? {
        Held::Rows(rows) => {
            let same: Vec<Option<usize>> = (0..rows.len()).map(Some).collect();
            rows.put(root, &same)
        }
        Held::Tree(tree) => {
            // Nothing moves: the sheet holds the same rows.
            let id = first_series(root)
                .and_then(|s| s.child("cx:dataId")?.attr("val"))
                .unwrap_or("0");
            let data = data_of(root, id).ok_or_else(unread)?;
            let rows = Rows {
                kind: Kind::Funnel,
                levels: levels_of(data)?,
                series: vec![{
                    let (meaning, values, format) = numbers_of(data)?;
                    One {
                        name: tree.name,
                        values,
                        id: id.to_owned(),
                        meaning,
                        format,
                    }
                }],
                totals: Vec::new(),
            };
            let same: Vec<Option<usize>> =
                (0..tree.parts.len().max(rows.len())).map(Some).collect();
            rows.put(root, &same)
        }
    }
}

/// Draws the picture anew that programs show which do not know the kind.
/// It is what goes into the run beside the chart.
pub(crate) fn picture(
    graft: &mut Graft,
    story: usize,
    root: &Element,
    frame: &Element,
) -> Result<Vec<Node>, Trouble> {
    let held = held(root)?;
    let (chart, kept) = chart_of(&held, root, &graft.theme());
    let size = size_of(frame);
    let package = document(graft, chart, kept, size)?;
    let mut run = graft.take_run(&package, story)?;
    // A tree stands there twice itself; only its picture is wanted.
    if let Some(both) = run
        .children
        .iter()
        .filter_map(el)
        .find(|e| e.name == "mc:AlternateContent")
        && let Some(drawn) = both.child("mc:Fallback")
    {
        run.children = drawn.children.clone();
    }
    run.children
        .retain(|n| el(n).is_some_and(|e| matches!(&*e.name, "w:drawing" | "mc:AlternateContent")));
    if run.children.is_empty() {
        return Err(Trouble::new("the picture of the chart cannot be drawn"));
    }
    // It stands as the chart does.
    each_mut(&mut run, &mut |e| {
        if e.name != "w:drawing" {
            return;
        }
        let Some(own) = e
            .children
            .iter_mut()
            .filter_map(el_mut)
            .find(|e| matches!(&*e.name, "wp:inline" | "wp:anchor"))
        else {
            return;
        };
        let Some(graphic) = own.child("a:graphic").cloned() else {
            return;
        };
        let id = own.child("wp:docPr").and_then(|d| d.attr("id"));
        let id = id.map(str::to_owned);
        let mut new = frame.clone();
        new.attrs.retain(|(k, _)| !k.starts_with("wp14:"));
        if let (Some(about), Some(id)) = (child_mut(&mut new, "wp:docPr"), id) {
            set_attr(about, "id", id);
        }
        let there = new
            .children
            .iter_mut()
            .filter_map(el_mut)
            .find(|e| e.name == "a:graphic");
        if let Some(there) = there {
            *there = graphic;
            *own = new;
        }
    });
    Ok(run.children)
}

/// How large a drawing is, in points.
pub(crate) fn size_of(frame: &Element) -> (f64, f64) {
    let side = |key: &str| {
        let v = frame.child("wp:extent")?.attr(key).and_then(number_of)?;
        Some((v / 12_700.0).clamp(36.0, 1584.0))
    };
    (side("cx").unwrap_or(450.0), side("cy").unwrap_or(200.0))
}

// ---------------------------------------------------------------------------
// Charts Hieratic made of columns and bars
// ---------------------------------------------------------------------------

/// A colour of a chart in the words of the format.
fn plain(c: &ink::Color, theme: &Theme) -> Color {
    let whole = ink::Color {
        base: c.base,
        ..ink::Color::rgb(0, 0, 0)
    };
    match c.base {
        ink::ColorBase::Scheme(ink::SchemeColor::Accent(n)) if *c == whole => {
            Color::Theme(3 + n.clamp(1, 6))
        }
        _ => {
            let [r, g, b] = crate::tree::on_paper(c, theme);
            Color::Rgb(r, g, b)
        }
    }
}

/// A waterfall, a funnel or a box plot of Hieratic with other numbers: the
/// chart, its workbook, and what it tells.
pub(crate) fn remade(
    graft: &Graft,
    root: &Element,
    made: &Made,
    new: &New,
    size: (f64, f64),
) -> Result<(Element, Vec<u8>, String), Trouble> {
    let boxes = made.kind == ChartKind::BoxPlot;
    let word = match made.kind {
        ChartKind::Waterfall => "waterfall",
        ChartKind::Funnel => "funnel",
        _ => "box_plot",
    };
    if new.totals.is_some() && made.kind != ChartKind::Waterfall {
        return Err(Trouble::hint(
            "only a waterfall has \"totals\"",
            "leave them out",
        ));
    }
    let labels = new.labels.clone().unwrap_or_else(|| made.labels.clone());
    let mut series = ChartSeries::default();
    match new.series.as_deref() {
        Some([one]) if one.samples.is_some() == boxes && one.x.is_empty() => {
            series.name = one.name.clone().unwrap_or_default();
            series.values.clone_from(&one.values);
            series.samples = one.samples.clone().unwrap_or_default();
        }
        Some(_) => {
            return Err(Trouble::hint(
                format!("a chart of the kind \"{word}\" shows one series"),
                if boxes {
                    "write \"series\": [{\"samples\": [[1, 2, 3], [4, 5, 6]]}], a list for each label"
                } else {
                    "write \"series\": [{\"values\": [1, 2, 3]}]"
                },
            ));
        }
        None => match &made.values {
            Some(values) => series.values.clone_from(values),
            None => {
                return Err(Trouble::hint(
                    "a box plot that Hieratic made does not keep the numbers it was made from",
                    "give \"series\": [{\"samples\": [[1, 2, 3], [4, 5, 6]]}] as well",
                ));
            }
        },
    }
    let count = if boxes {
        series.samples.len()
    } else {
        series.values.len()
    };
    if count != labels.len() {
        return Err(Trouble::hint(
            format!("the chart has {} labels and {count} values", labels.len()),
            "give one for each label",
        ));
    }
    let totals = match &new.totals {
        Some(totals) => {
            if let Some(odd) = totals.iter().find(|t| !labels.contains(t)) {
                return Err(Trouble::hint(
                    format!("\"{}\" is none of the labels", shorten(odd)),
                    format!("the labels are: {}", listed(&labels)),
                ));
            }
            totals.clone()
        }
        // One that has another name now is still the same row.
        None => made
            .totals
            .iter()
            .filter_map(|t| {
                let at = made.labels.iter().position(|l| l == t)?;
                let same = labels.len() == made.labels.len();
                let there = labels.iter().find(|l| *l == t);
                there.or_else(|| labels.get(at).filter(|_| same)).cloned()
            })
            .collect(),
    };
    for (i, (name, v)) in labels.iter().zip(&series.values).enumerate() {
        let what = match v {
            None if !totals.contains(name) => "has no value",
            Some(v) if *v < 0.0 && made.kind == ChartKind::Funnel => "is below zero",
            _ => continue,
        };
        return Err(Trouble::hint(
            format!(
                "value {} of the {word}, \"{}\", {what}",
                i + 1,
                shorten(name)
            ),
            "give a number for each label",
        ));
    }
    if made.kind == ChartKind::Funnel && series.values.iter().flatten().all(|v| *v == 0.0) {
        return Err(Trouble::new("all values of the funnel are zero"));
    }
    if boxes && series.samples.iter().any(|s| s.iter().all(Option::is_none)) {
        return Err(Trouble::hint(
            "a label of the box plot has no numbers",
            "give a list of numbers for each label",
        ));
    }

    // How it looks is read from the old one.
    let theme = graft.theme();
    let color = |name: &str| -> Option<Color> {
        let all = root.descendants("c:ser");
        let one = all.iter().find(|s| {
            let names = s.child("c:tx").map(|t| t.descendants("c:v"));
            names.is_some_and(|n| n.first().is_some_and(|n| n.text() == name))
        })?;
        let fill = child(one, &["c:spPr", "a:solidFill"])?;
        Some(plain(&color_in(fill)?, &theme))
    };
    let colors: Vec<Color> = match made.kind {
        ChartKind::Waterfall => vec!["Increase", "Decrease", "Total"],
        ChartKind::Funnel => vec!["Bar"],
        _ => vec!["To the median", "From the median"],
    }
    .into_iter()
    .filter_map(color)
    .collect();
    if !boxes && !made.labelled {
        series.labels = SeriesLabels(Labels::Off);
    }
    let gap = root.descendants("c:gapWidth");
    let chart = Chart {
        kind: made.kind,
        title: Some("x".into()),
        labels: Labels::Names(labels),
        series: vec![series],
        totals,
        colors,
        gap: gap.first().and_then(|g| number_of(g.attr("val")?)),
        ..Chart::default()
    };
    let told = Chart {
        title: match &new.title {
            Some(title) => Some(title.clone()).filter(|t| !t.trim().is_empty()),
            None => crate::charting::title_of(root),
        },
        ..chart.clone()
    };
    let told = told.description(graft.language().as_deref());
    let mut all = parts(&document(graft, chart, Kept::new(), size)?)?;
    let missing = || Trouble::new("the new chart cannot be read");
    let mut fresh = all
        .get("word/charts/chart1.xml")
        .and_then(|data| xml::parse_bytes(data, crate::edit::limits()).ok())
        .ok_or_else(missing)?;
    let book = all.keys().find(|n| n.ends_with(".xlsx")).cloned();
    let book = book.and_then(|n| all.remove(&n)).ok_or_else(missing)?;
    // The title and the letters stay as they are.
    let old = root.child("c:chart");
    if let Some(new) = child_mut(&mut fresh, "c:chart") {
        for name in ["c:title", "c:autoTitleDeleted"] {
            let was = old.and_then(|o| o.child(name)).cloned();
            let at = new
                .children
                .iter()
                .position(|n| el(n).is_some_and(|e| e.name == name));
            match (at, was) {
                (Some(i), Some(was)) => new.children[i] = Node::Element(was),
                (Some(i), None) => {
                    new.children.remove(i);
                }
                _ => {}
            }
        }
    }
    if let (Some(to), Some(was)) = (child_mut(&mut fresh, "c:txPr"), root.child("c:txPr")) {
        *to = was.clone();
    }
    let id = child(root, &["c:externalData"]).and_then(|d| d.attr("r:id"));
    if let (Some(data), Some(id)) = (child_mut(&mut fresh, "c:externalData"), id) {
        set_attr(data, "r:id", id.to_owned());
    }
    Ok((fresh, book, told))
}

/// What `inspect` says of such a chart.
pub(crate) fn describe_made(made: &Made, entry: &mut serde_json::Map<String, Value>) {
    let kind = match made.kind {
        ChartKind::Waterfall => "waterfall",
        ChartKind::Funnel => "funnel",
        _ => "box_plot",
    };
    entry.insert("kind".into(), json!(kind));
    let few = |list: &[String]| -> Vec<String> { list.iter().take(ROWS).map(|l| cut(l)).collect() };
    entry.insert("labels".into(), json!(few(&made.labels)));
    if made.labels.len() > ROWS {
        entry.insert("labels_in_all".into(), json!(made.labels.len()));
    }
    if !made.totals.is_empty() {
        entry.insert("totals".into(), json!(few(&made.totals)));
    }
    if let Some(values) = &made.values {
        let values: Value = values.iter().take(ROWS).copied().map(shown).collect();
        entry.insert("series".into(), json!([{ "values": values }]));
    }
}

// ---------------------------------------------------------------------------
// Telling
// ---------------------------------------------------------------------------

/// Whether a description tells the numbers of the chart.
pub(crate) fn tells(alt: &str, root: &Element) -> bool {
    let names: Vec<String> = match held(root) {
        Ok(Held::Tree(t)) => t.tree.into_iter().map(|n| n.name).collect(),
        Ok(Held::Rows(rows)) => rows.labels(),
        Err(_) => return false,
    };
    tells_names(alt, &names)
}

/// Whether a description has a number behind each of some names.
pub(crate) fn tells_names(alt: &str, names: &[String]) -> bool {
    let number = |c: char| c.is_ascii_digit() || "-\u{2212}".contains(c) || c == 'M';
    names.len() > 1
        && names.iter().take(20).all(|name| {
            let rest = alt.split_once(&format!("{} ", name.trim()));
            let rest = rest.or_else(|| alt.split_once(&format!("{}: ", name.trim())));
            rest.is_some_and(|(_, rest)| rest.starts_with(number))
        })
}

/// The title and the numbers of the chart as a description.
pub(crate) fn tell(root: &Element, lang: Option<&str>) -> Option<String> {
    let held = held(root).ok()?;
    let (chart, _) = chart_of(&held, root, &Theme::default());
    Some(chart.description(lang))
}

/// What `inspect` says of a chart.
pub(crate) fn describe(root: &Element, entry: &mut serde_json::Map<String, Value>) {
    /// The parts, as `tree` has them, and how many may still be shown.
    fn branches(nodes: &[TreeNode], left: &mut usize) -> Vec<Value> {
        let mut out = Vec::new();
        for n in nodes {
            if *left == 0 {
                break;
            }
            *left -= 1;
            let mut one = serde_json::Map::new();
            one.insert("name".into(), json!(cut(&n.name)));
            if n.children.is_empty() {
                one.insert("value".into(), shown(n.value));
            } else {
                one.insert("children".into(), json!(branches(&n.children, left)));
            }
            out.push(Value::Object(one));
        }
        out
    }
    let rows = match held(root) {
        Ok(Held::Rows(rows)) => rows,
        Ok(Held::Tree(tree)) => {
            let kind = if tree.kind == ChartKind::Sunburst {
                "sunburst"
            } else {
                "treemap"
            };
            entry.insert("kind".into(), json!(kind));
            let mut left = LISTED;
            entry.insert("tree".into(), json!(branches(&tree.tree, &mut left)));
            if tree.parts.len() > LISTED {
                entry.insert("parts_in_all".into(), json!(tree.parts.len()));
            }
            return;
        }
        Err(_) => {
            entry.insert("kind".into(), json!("newer"));
            return;
        }
    };
    entry.insert("kind".into(), json!(rows.kind.word()));
    let boxes = rows.kind == Kind::Boxes;
    let labels = if boxes {
        rows.groups().0
    } else {
        rows.labels()
    };
    if !labels.is_empty() {
        let few: Vec<String> = labels.iter().take(ROWS).map(|l| cut(l)).collect();
        entry.insert("labels".into(), json!(few));
        if labels.len() > ROWS {
            entry.insert("labels_in_all".into(), json!(labels.len()));
        }
    }
    if !rows.totals.is_empty() {
        let all = rows.labels();
        let totals = rows.totals.iter().take(ROWS).filter_map(|i| all.get(*i));
        let totals: Vec<String> = totals.map(|t| cut(t)).collect();
        entry.insert("totals".into(), json!(totals));
    }
    let numbers =
        |list: &[Option<f64>]| -> Value { list.iter().take(ROWS).copied().map(shown).collect() };
    let series: Vec<Value> = rows
        .series
        .iter()
        .take(20)
        .map(|s| {
            let mut one = serde_json::Map::new();
            if let Some(name) = &s.name {
                one.insert("name".into(), json!(cut(name)));
            }
            if boxes && !labels.is_empty() {
                let samples = rows.samples(s);
                let few = samples.iter().take(ROWS).map(|l| numbers(l));
                one.insert("samples".into(), few.collect());
            } else {
                one.insert("values".into(), numbers(&s.values));
            }
            if s.values.len() > ROWS {
                one.insert("values_in_all".into(), json!(s.values.len()));
            }
            Value::Object(one)
        })
        .collect();
    entry.insert("series".into(), Value::Array(series));
}

/// The relationship by which a chart names its workbook.
pub(crate) fn data_id(root: &Element) -> Option<&str> {
    child(root, &["cx:chartData", "cx:externalData"])?.attr("r:id")
}

/// Says by which relationship a chart that had no workbook finds it.
pub(crate) fn set_data_id(root: &mut Element, id: String) {
    if root.attr("xmlns:r").is_none() {
        set_attr(root, "xmlns:r", R.into());
    }
    let Some(data) = child_mut(root, "cx:chartData") else {
        return;
    };
    if let Some(e) = child_mut(data, "cx:externalData") {
        set_attr(e, "r:id", id);
        return;
    }
    let new = node(
        "cx:externalData",
        &[("r:id", &id), ("cx:autoUpdate", "0")],
        Vec::new(),
    );
    data.children.insert(0, new);
}
