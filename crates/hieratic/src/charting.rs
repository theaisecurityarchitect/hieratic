//! Other numbers and texts in the charts a file has, and placeholders in
//! its charts and diagrams.
//!
//! A chart keeps its place, its form and its colours; what changes are the
//! names and numbers it shows, its title, and the small workbook with the
//! same numbers that Word opens for "Edit data". The changed chart is
//! written as a part of its own, so that a tracked change can show the old
//! one beside it.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Value, json};

use crate::chart::ChartKind;
use crate::edit::{Filler, Kind, Trouble, find_tags, shorten};
use crate::graft::Graft;
use crate::imagery::Which;
use crate::newer;
use crate::places::{at, at_mut, child_mut, cut, el, el_mut, listed, set_attr};
use crate::template::{each_mut, resolve};
use crate::xml::{self, Element, Node};

/// The number of a chart, on the chart.
const CHART: &str = "\u{1}chart";
const SPACE: &str = "http://schemas.openxmlformats.org/drawingml/2006/chart";
const CHART_TYPE: &str = "application/vnd.openxmlformats-officedocument.drawingml.chart+xml";
const PACKAGE_KIND: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/package";
const SHEET: &str = "Sheet1";
/// The most labels and numbers that are read from a chart.
const MOST: usize = 20_000;
/// The most labels and numbers of all series of a chart together.
const MOST_IN_ALL: usize = 200_000;

/// What a chart is to show.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct New {
    /// What the numbers belong to.
    pub labels: Option<Vec<String>>,
    /// The numbers, all series of them.
    pub series: Option<Vec<Series>>,
    /// The parts of a sunburst or a treemap.
    pub tree: Option<Vec<crate::tree::TreeNode>>,
    /// The labels of a waterfall that are sums.
    pub totals: Option<Vec<String>>,
    /// The title in the chart; empty takes it out.
    pub title: Option<String>,
    /// What is said for those who cannot see it.
    pub alt: Option<String>,
}

/// The numbers of one series.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Series {
    /// The name; none keeps the one there is.
    pub name: Option<String>,
    /// The numbers; for dots the second of each.
    pub values: Vec<Option<f64>>,
    /// For dots the first number of each.
    pub x: Vec<Option<f64>>,
    /// For circles their sizes.
    pub sizes: Vec<Option<f64>>,
    /// How far the error bars reach; an empty pair takes them out.
    pub errors: Option<Reach>,
    /// The same for those that lie.
    pub x_errors: Option<Reach>,
    /// The texts of the labels, where they stand in cells.
    pub label_texts: Option<Vec<Option<String>>>,
    /// For a box plot in place of `values`: a list for each label.
    pub samples: Option<Vec<Vec<Option<f64>>>>,
}

/// How far error bars reach upwards and downwards from each value.
pub type Reach = (Vec<Option<f64>>, Vec<Option<f64>>);

/// Where a chart stands.
struct Site {
    path: Vec<usize>,
    /// How long the way to the drawing around it is.
    frame: Option<usize>,
    /// Whether it is one of the newer kinds, such as a waterfall.
    newer: bool,
}

/// The charts below an element, in order.
fn sites(root: &Element) -> Vec<Site> {
    fn walk(e: &Element, frame: Option<usize>, path: &mut Vec<usize>, out: &mut Vec<Site>) {
        for (i, child) in e.children.iter().enumerate() {
            let Some(child) = el(child) else { continue };
            let mut inner = frame;
            match child.name.as_str() {
                "w:del" | "w:moveFrom" | "mc:Fallback" | "ve:Fallback" | "w:object" => continue,
                "wp:inline" | "wp:anchor" => inner = Some(path.len() + 1),
                "w:txbxContent" => inner = None,
                _ => {}
            }
            path.push(i);
            if e.name == "a:graphicData" && child.name.ends_with(":chart") {
                out.push(Site {
                    path: path.clone(),
                    frame,
                    newer: child.name != "c:chart",
                });
            }
            walk(child, inner, path, out);
            path.pop();
        }
    }
    let mut out = Vec::new();
    walk(root, None, &mut Vec::new(), &mut out);
    out
}

/// Numbers the charts of a part.
pub(crate) fn mark(root: &mut Element) {
    for (i, site) in sites(root).iter().enumerate() {
        if let Some(e) = at_mut(root, &site.path) {
            set_attr(e, CHART, (i + 1).to_string());
        }
    }
}

fn about<'a>(root: &'a Element, site: &Site) -> Option<&'a Element> {
    at(root, &site.path[..site.frame?])?.child("wp:docPr")
}

/// What says how a chart is called: its alternative text, its title and
/// its name in the text.
fn words<'a>(root: &'a Element, site: &Site) -> [Option<&'a str>; 3] {
    let about = about(root, site);
    ["descr", "title", "name"]
        .map(|key| about.and_then(|a| a.attr(key)))
        .map(|v| v.filter(|v| !v.trim().is_empty()))
}

fn id_of<'a>(root: &'a Element, site: &Site) -> Option<&'a str> {
    at(root, &site.path)?.attr("r:id")
}

// ---------------------------------------------------------------------------
// Reading a chart
// ---------------------------------------------------------------------------

/// The names the numbers belong to.
#[derive(Debug, Clone, PartialEq)]
enum Labels {
    Text(Vec<String>),
    /// Texts on several levels, the innermost first.
    Levels(Vec<Vec<Option<String>>>),
    /// Numbers or days, and how they are written.
    Numbers(Vec<Option<f64>>, Option<String>),
}

impl Labels {
    fn len(&self) -> usize {
        match self {
            Self::Text(t) => t.len(),
            Self::Levels(l) => l.iter().map(Vec::len).max().unwrap_or(0),
            Self::Numbers(n, _) => n.len(),
        }
    }
}

/// What a chart holds of one list: its texts by their places, and how
/// numbers are written.
type Cached = (Vec<Option<String>>, Option<String>);

/// The values below `c:cat`, `c:val` and the like. `None` where they stand
/// on several levels or there are none.
fn cached(e: &Element) -> Result<Option<Cached>, Trouble> {
    let held = e.elements().find_map(|r| match r.name.as_str() {
        "c:strRef" => r.child("c:strCache"),
        "c:numRef" => r.child("c:numCache"),
        "c:strLit" | "c:numLit" => Some(r),
        _ => None,
    });
    let Some(held) = held else { return Ok(None) };
    let count = held.child("c:ptCount").map_or(Ok(0), |c| count(c, "val"))?;
    let format = held.child("c:formatCode").map(Element::text);
    Ok(Some((listed_points(held, count)?, format)))
}

fn count(e: &Element, key: &str) -> Result<usize, Trouble> {
    e.attr(key)
        .and_then(|v| v.trim().parse::<usize>().ok())
        .filter(|n| *n <= MOST)
        .ok_or_else(too_much)
}

pub(crate) fn too_much() -> Trouble {
    Trouble::hint("the chart holds more than can be read", "change it in Word")
}

/// The texts of the points below an element, by their places.
fn listed_points(e: &Element, len: usize) -> Result<Vec<Option<String>>, Trouble> {
    let mut out = vec![None; len];
    for pt in e.elements().filter(|p| p.name == "c:pt") {
        let i = count(pt, "idx")?;
        if let Some(slot) = out.get_mut(i) {
            *slot = pt.child("c:v").map(Element::text);
        }
    }
    Ok(out)
}

/// The labels on several levels, if they stand so.
fn levels(cat: &Element) -> Result<Option<Labels>, Trouble> {
    let Some(held) = cat
        .child("c:multiLvlStrRef")
        .and_then(|r| r.child("c:multiLvlStrCache"))
    else {
        return Ok(None);
    };
    let len = held.child("c:ptCount").map_or(Ok(0), |c| count(c, "val"))?;
    let mut out = Vec::new();
    for level in held.elements().filter(|l| l.name == "c:lvl") {
        if out.len() >= 10 {
            return Err(too_much());
        }
        out.push(listed_points(level, len)?);
    }
    Ok((!out.is_empty()).then_some(Labels::Levels(out)))
}

/// A number as it is written in a file.
pub(crate) fn number_of(text: &str) -> Option<f64> {
    text.trim().parse::<f64>().ok().filter(|v| v.is_finite())
}

fn numbers(list: &[Option<String>]) -> Vec<Option<f64>> {
    list.iter().map(|v| number_of(v.as_deref()?)).collect()
}

/// What stands at the end of a way of names.
pub(crate) fn child<'a>(root: &'a Element, way: &[&str]) -> Option<&'a Element> {
    way.iter().try_fold(root, |e, name| e.child(name))
}

/// One series with the group it stands in.
struct Line {
    group: usize,
    order: usize,
    e: Element,
    new: Series,
    /// How its numbers are written, in the order `x`, `values`, `sizes`.
    formats: [Option<String>; 3],
    /// For dots that have texts in the place of their first numbers.
    words: Option<Vec<Option<String>>>,
    /// Whether its marks are placed by two numbers, and whether these are
    /// circles.
    dots: bool,
    circles: bool,
}

fn val_of(e: &Element, child: &str) -> Option<usize> {
    e.child(child)?.attr("val")?.trim().parse().ok()
}

/// Whether the series of a group are dots by two numbers.
fn by_points(group: &str) -> bool {
    matches!(group, "c:scatterChart" | "c:bubbleChart")
}

/// Whether this is a chart as Word writes it.
fn known(root: &Element) -> Result<(), Trouble> {
    if root.name != "c:chartSpace" || root.attr("xmlns:c") != Some(SPACE) {
        return Err(Trouble::hint(
            "the chart is written in a way Hieratic does not know",
            "open the file in Word and save it again",
        ));
    }
    Ok(())
}

/// What Hieratic made of columns and bars that are calculated.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Made {
    pub kind: ChartKind,
    pub labels: Vec<String>,
    /// What was given; nothing for a box plot, which does not keep it.
    pub values: Option<Vec<Option<f64>>>,
    pub totals: Vec<String>,
    /// Whether the numbers stand at the bars.
    pub labelled: bool,
}

/// Reads a waterfall, a funnel or a box plot that Hieratic made.
pub(crate) fn calculated(root: &Element) -> Option<Made> {
    let lines = held(root);
    let of = |name: &str| -> Option<&Vec<Option<f64>>> {
        let line = lines.iter().find(|l| l.1.name.as_deref() == Some(name))?;
        Some(&line.1.values)
    };
    if lines.first()?.1.name.as_deref() != Some("Base") {
        return None;
    }
    let labels = match lines.first()?.0.clone()? {
        Labels::Text(labels) => labels,
        _ => return None,
    };
    let at = |list: Option<&Vec<Option<f64>>>, i: usize| -> f64 {
        list.and_then(|l| *l.get(i)?).unwrap_or(0.0)
    };
    let mut out = Made {
        kind: ChartKind::Waterfall,
        values: None,
        totals: Vec::new(),
        labelled: of("Labels").is_some(),
        labels,
    };
    match lines.get(1)?.1.name.as_deref()? {
        "Increase" => {
            let sums = of("Total");
            let mut values = Vec::new();
            for (i, name) in out.labels.iter().enumerate() {
                let parts = ["Increase", "Increase below zero"];
                let up: f64 = parts.iter().map(|n| at(of(n), i).abs()).sum();
                let parts = ["Decrease", "Decrease below zero"];
                let down: f64 = parts.iter().map(|n| at(of(n), i).abs()).sum();
                let sum = at(sums, i);
                if sum != 0.0 {
                    out.totals.push(name.clone());
                }
                // Without the dust that calculating leaves behind.
                let value = format!("{:.11e}", up - down + sum).parse().ok();
                values.push(value);
            }
            out.values = Some(values);
        }
        "Bar" => {
            out.kind = ChartKind::Funnel;
            out.labelled = !root.descendants("c:dLbls").is_empty();
            out.values = of("Bar").cloned();
        }
        "To the median" => out.kind = ChartKind::BoxPlot,
        _ => return None,
    }
    Some(out)
}

/// Cuts a chart loose from a pivot table. Says whether there was one.
fn no_pivot(root: &mut Element) -> bool {
    let before = root.children.len();
    root.children
        .retain(|n| el(n).is_none_or(|e| e.name != "c:pivotSource"));
    if root.children.len() == before {
        return false;
    }
    each_mut(root, &mut |e| {
        e.children.retain(|n| {
            el(n).is_none_or(|c| {
                c.name != "c:pivotFmts"
                    && (c.name != "c:ext" || !speaks_of(c, &|name| name.contains(":pivot")))
            })
        });
    });
    true
}

/// Writes texts that labels took from single cells of the old workbook into
/// the chart.
fn typed_labels(root: &mut Element) {
    each_mut(root, &mut |e| {
        if e.name == "a:fld" && matches!(e.attr("type"), Some("TXLINK" | "CELLREF")) {
            e.name = "a:r".into();
            e.attrs.clear();
            e.children
                .retain(|n| el(n).is_none_or(|c| matches!(c.name.as_str(), "a:rPr" | "a:t")));
        }
        if e.name == "c15:dlblFieldTable" {
            e.children.clear();
        }
        let linked = (e.name == "c:dLbl")
            .then(|| e.child("c:tx")?.child("c:strRef"))
            .flatten()
            .map(|r| {
                r.descendants("c:v")
                    .into_iter()
                    .map(Element::text)
                    .collect()
            });
        if let Some(text) = linked
            && let Some(tx) = child_mut(e, "c:tx")
        {
            let text: String = text;
            let p = node(
                "a:p",
                &[],
                vec![node("a:r", &[], vec![words_in("a:t", &text)])],
            );
            let rich = vec![
                node("a:bodyPr", &[], Vec::new()),
                node("a:lstStyle", &[], Vec::new()),
                p,
            ];
            tx.children = vec![node("c:rich", &[], rich)];
        }
    });
}

/// The texts in cells that the labels of a series show.
fn cell_texts(ser: &Element) -> Result<Option<Vec<Option<String>>>, Trouble> {
    let Some(held) = ser
        .descendants("c15:datalabelsRange")
        .first()
        .and_then(|r| r.child("c15:dlblRangeCache"))
    else {
        return Ok(None);
    };
    let len = held.child("c:ptCount").map_or(Ok(0), |c| count(c, "val"))?;
    listed_points(held, len).map(Some)
}

/// Says which cells hold the texts of the labels now, or takes the labels out
/// that show them.
fn put_cell_texts(ser: &mut Element, cells: Option<(String, &[Option<String>])>) {
    if let Some((place, texts)) = cells {
        // A mark that had no label is given one like the others.
        let model = child_mut(ser, "c:dLbls").and_then(|l| {
            let labels = || l.elements().filter(|e| e.name == "c:dLbl");
            let model = labels().find(|e| speaks_of_cells(e))?.clone();
            let there: BTreeSet<usize> = labels().filter_map(|e| val_of(e, "c:idx")).collect();
            let model = (model, there);
            Some((l, model))
        });
        if let Some((labels, (model, there))) = model {
            let mut more: Vec<Element> = Vec::new();
            for i in (0..texts.len()).filter(|i| !there.contains(i)) {
                let mut own = model.clone();
                if let Some(idx) = child_mut(&mut own, "c:idx") {
                    set_attr(idx, "val", i.to_string());
                }
                each_mut(&mut own, &mut |e| {
                    e.children
                        .retain(|n| el(n).is_none_or(|c| !c.name.ends_with(":uniqueId")));
                });
                more.push(own);
            }
            let mut all: Vec<Element> = Vec::new();
            labels.children.retain_mut(|n| match el_mut(n) {
                Some(e) if e.name == "c:dLbl" => {
                    all.push(std::mem::take(e));
                    false
                }
                _ => true,
            });
            all.extend(more);
            all.sort_by_key(|e| val_of(e, "c:idx").unwrap_or(usize::MAX));
            labels
                .children
                .splice(0..0, all.into_iter().map(Node::Element));
        }
        each_mut(ser, &mut |e| {
            if e.name == "c15:datalabelsRange" {
                e.children = vec![
                    words_in("c15:f", &place),
                    node("c15:dlblRangeCache", &[], points(texts.iter().cloned())),
                ];
            }
        });
        return;
    }
    each_mut(ser, &mut |e| {
        e.children.retain(|n| {
            el(n).is_none_or(|c| {
                !(c.name == "c:dLbl" && speaks_of_cells(c)
                    || c.name == "c:ext" && speaks_of(c, &|n| n == "c15:datalabelsRange"))
            })
        });
        if e.name == "c15:showDataLabelsRange" {
            set_attr(e, "val", "0".into());
        }
    });
}

fn speaks_of_cells(label: &Element) -> bool {
    label
        .descendants("a:fld")
        .iter()
        .any(|f| f.attr("type") == Some("CELLRANGE"))
}

/// Which way error bars go, and how far in numbers of their own.
fn reach_of(bars: &Element) -> Result<Option<Reach>, Trouble> {
    let side = |name: &str| -> Result<Option<Vec<Option<f64>>>, Trouble> {
        let found = bars.child(name).map(cached).transpose()?.flatten();
        Ok(found.map(|(v, _)| numbers(&v)))
    };
    let (plus, minus) = (side("c:plus")?, side("c:minus")?);
    Ok((plus.is_some() || minus.is_some())
        .then(|| (plus.unwrap_or_default(), minus.unwrap_or_default())))
}

fn lies(bars: &Element) -> bool {
    bars.child("c:errDir").and_then(|d| d.attr("val")) == Some("x")
}

/// The error bars of a series that have numbers of their own: those that
/// stand, then those that lie.
fn reaches(ser: &Element) -> Result<[Option<Reach>; 2], Trouble> {
    let mut out = [None, None];
    for bars in ser.elements().filter(|e| e.name == "c:errBars") {
        out[usize::from(lies(bars))] = reach_of(bars)?;
    }
    Ok(out)
}

/// Writes how far the error bars of a series reach, or takes them out.
fn put_errors(ser: &mut Element, x: bool, reach: &Reach, columns: &mut Vec<Column>, dots: bool) {
    let here = |n: &Node| el(n).is_some_and(|e| e.name == "c:errBars" && lies(e) == x);
    if reach.0.is_empty() && reach.1.is_empty() {
        ser.children.retain(|n| !here(n));
        return;
    }
    if !ser.children.iter().any(here) {
        let mut new = Vec::new();
        if dots {
            new.push(node(
                "c:errDir",
                &[("val", if x { "x" } else { "y" })],
                Vec::new(),
            ));
        }
        new.push(node("c:errBarType", &[("val", "both")], Vec::new()));
        new.push(node("c:errValType", &[("val", "cust")], Vec::new()));
        new.push(node("c:noEndCap", &[("val", "0")], Vec::new()));
        let others: Vec<Node> = ser
            .children
            .extract_if(.., |n| el(n).is_some_and(|e| e.name == "c:errBars"))
            .collect();
        put(ser, "c:errBars", Node::Text(String::new()));
        if let Some(at) = ser
            .children
            .iter()
            .position(|n| el(n).is_some_and(|e| e.name == "c:errBars"))
        {
            ser.children[at] = node("c:errBars", &[], new);
            ser.children.splice(at..at, others);
        }
    }
    let Some(bars) = ser.children.iter_mut().find(|n| here(n)).and_then(el_mut) else {
        return;
    };
    let both = !reach.0.is_empty() && !reach.1.is_empty();
    for (name, value) in [
        ("c:errValType", Some("cust")),
        ("c:errBarType", both.then_some("both")),
    ] {
        if let (Some(e), Some(value)) = (child_mut(bars, name), value) {
            set_attr(e, "val", value.into());
        }
    }
    bars.children.retain(|n| {
        el(n).is_none_or(|e| !matches!(e.name.as_str(), "c:plus" | "c:minus" | "c:val"))
    });
    let at = bars
        .children
        .iter()
        .position(|n| el(n).is_some_and(|e| matches!(e.name.as_str(), "c:spPr" | "c:extLst")))
        .unwrap_or(bars.children.len());
    let mut sides = Vec::new();
    for (name, head, list) in [("c:plus", "+", &reach.0), ("c:minus", "-", &reach.1)] {
        if !list.is_empty() {
            let there = number_reference(columns, head, list, None);
            sides.push(node(name, &[], vec![there]));
        }
    }
    bars.children.splice(at..at, sides);
}

fn plot(root: &mut Element) -> Option<&mut Element> {
    child_mut(child_mut(root, "c:chart")?, "c:plotArea")
}

/// Takes the series out of their groups, in the order in which they are
/// drawn.
fn take_lines(plot: &mut Element) -> Result<Vec<Line>, Trouble> {
    let mut out = Vec::new();
    // All that is said to be there, before room is made for it.
    let mut in_all = 0;
    for e in plot.descendants("c:ser") {
        for said in e.descendants("c:ptCount") {
            in_all += count(said, "val")?;
            if in_all > MOST_IN_ALL {
                return Err(too_much());
            }
        }
    }
    for (group, g) in plot.children.iter_mut().enumerate() {
        let Some(g) = el_mut(g) else { continue };
        let dots = by_points(&g.name);
        let circles = g.name == "c:bubbleChart";
        for node in &mut g.children {
            let Some(e) = el_mut(node).filter(|e| e.name == "c:ser") else {
                continue;
            };
            let list = |name: &str| -> Result<(Vec<Option<f64>>, Option<String>), Trouble> {
                let found = e.child(name).map(cached).transpose()?.flatten();
                Ok(found.map_or((Vec::new(), None), |(v, f)| (numbers(&v), f)))
            };
            let (x, values, sizes) = if dots {
                (list("c:xVal")?, list("c:yVal")?, list("c:bubbleSize")?)
            } else {
                (Default::default(), list("c:val")?, Default::default())
            };
            let words = match e.child("c:xVal") {
                Some(x)
                    if dots && (x.child("c:strRef").is_some() || x.child("c:strLit").is_some()) =>
                {
                    cached(x)?.map(|(v, _)| v)
                }
                _ => None,
            };
            let name = match e.child("c:tx") {
                Some(tx) => match tx.child("c:v") {
                    Some(v) => Some(v.text()),
                    None => cached(tx)?.and_then(|(v, _)| v.into_iter().next().flatten()),
                },
                None => None,
            };
            out.push(Line {
                dots,
                circles,
                group,
                order: val_of(e, "c:order").unwrap_or(usize::MAX),
                new: Series {
                    name,
                    values: values.0,
                    x: x.0,
                    sizes: sizes.0,
                    ..Series::default()
                },
                formats: [x.1, values.1, sizes.1],
                words,
                e: std::mem::take(e),
            });
        }
        // An element without a name is what was taken out.
        g.children
            .retain(|n| el(n).is_none_or(|e| !e.name.is_empty()));
    }
    out.sort_by_key(|l| l.order);
    Ok(out)
}

/// The labels the chart has now.
fn labels_of(lines: &[Line]) -> Result<Option<Labels>, Trouble> {
    for line in lines {
        let Some(cat) = line.e.child("c:cat") else {
            continue;
        };
        let words = cat
            .elements()
            .any(|e| matches!(e.name.as_str(), "c:strRef" | "c:strLit"));
        return Ok(match cached(cat)? {
            Some((v, _)) if words => Some(Labels::Text(
                v.into_iter().map(Option::unwrap_or_default).collect(),
            )),
            Some((v, format)) => Some(Labels::Numbers(numbers(&v), format)),
            None => levels(cat)?,
        });
    }
    Ok(None)
}

// ---------------------------------------------------------------------------
// Writing a chart
// ---------------------------------------------------------------------------

fn elem(name: &str, attrs: &[(&str, &str)], children: Vec<Node>) -> Element {
    Element {
        name: name.into(),
        attrs: attrs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect(),
        children,
    }
}

pub(crate) fn node(name: &str, attrs: &[(&str, &str)], children: Vec<Node>) -> Node {
    Node::Element(elem(name, attrs, children))
}

pub(crate) fn words_in(name: &str, text: &str) -> Node {
    node(name, &[], vec![Node::Text(text.to_owned())])
}

fn points(values: impl ExactSizeIterator<Item = Option<String>>) -> Vec<Node> {
    let mut out = vec![node(
        "c:ptCount",
        &[("val", &values.len().to_string())],
        Vec::new(),
    )];
    for (i, v) in values.enumerate() {
        if let Some(v) = v {
            out.push(node(
                "c:pt",
                &[("idx", &i.to_string())],
                vec![words_in("c:v", &v)],
            ));
        }
    }
    out
}

/// A column of the workbook.
pub(crate) struct Column {
    pub head: String,
    pub cells: Vec<Cell>,
    pub format: Option<String>,
}

pub(crate) enum Cell {
    Empty,
    Number(f64),
    Text(String),
}

/// The cells of a column, as a chart names them.
fn place(column: usize, from: usize, to: usize) -> String {
    let letter = kheru_ooxml::workbook::column_name(column);
    if from == to {
        format!("{SHEET}!${letter}${from}")
    } else {
        format!("{SHEET}!${letter}${from}:${letter}${to}")
    }
}

fn reference(place: String, name: &str, cache: Vec<Node>) -> Node {
    node(
        &format!("c:{name}Ref"),
        &[],
        vec![
            words_in("c:f", &place),
            node(&format!("c:{name}Cache"), &[], cache),
        ],
    )
}

fn number_reference(
    columns: &mut Vec<Column>,
    head: &str,
    values: &[Option<f64>],
    format: Option<&String>,
) -> Node {
    let mut cache = vec![words_in(
        "c:formatCode",
        format.map_or("General", String::as_str),
    )];
    cache.extend(points(
        values.iter().map(|v| v.map(kheru_ooxml::workbook::number)),
    ));
    let at = place(columns.len(), 2, values.len().max(1) + 1);
    columns.push(Column {
        head: head.to_owned(),
        cells: values
            .iter()
            .map(|v| v.map_or(Cell::Empty, Cell::Number))
            .collect(),
        format: format.cloned(),
    });
    reference(at, "num", cache)
}

/// Puts a child of a series in its place, or in place of the one there is.
fn put(ser: &mut Element, name: &str, child: Node) {
    const ORDER: [&str; 24] = [
        "c:idx",
        "c:order",
        "c:tx",
        "c:spPr",
        "c:invertIfNegative",
        "c:pictureOptions",
        "c:marker",
        "c:explosion",
        "c:dPt",
        "c:dLbls",
        "c:trendline",
        "c:errBars",
        "c:cat",
        "c:val",
        "c:xVal",
        "c:yVal",
        "c:bubbleSize",
        "c:smooth",
        "c:shape",
        "c:bubble3D",
        "c:extLst",
        "",
        "",
        "",
    ];
    let new = node(name, &[], vec![child]);
    if let Some(i) = ser
        .children
        .iter()
        .position(|n| el(n).is_some_and(|e| e.name == name))
    {
        ser.children[i] = new;
        return;
    }
    let rank = |n: &str| ORDER.iter().position(|o| *o == n).unwrap_or(ORDER.len());
    let own = rank(name);
    let to = ser
        .children
        .iter()
        .position(|n| el(n).is_some_and(|e| rank(&e.name) > own))
        .unwrap_or(ser.children.len());
    ser.children.insert(to, new);
}

/// The days from the first of January 1970 to a date such as 2026-01-31.
fn day(text: &str) -> Option<i64> {
    let text = crate::model::normal_date(text.trim())?;
    let mut parts = text.get(..10)?.split('-').map(|p| p.parse::<i64>().ok());
    let (y, m, d) = (parts.next()??, parts.next()??, parts.next()??);
    // Counted in years that begin in March, so that the odd day is the
    // last one.
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let of_era = y.rem_euclid(400);
    let of_year = (153 * ((m + 9) % 12) + 2) / 5 + d - 1;
    Some(era * 146_097 + of_era * 365 + of_era / 4 - of_era / 100 + of_year - 719_468)
}

/// The date of a day counted from the first of January 1970.
fn date(day: i64) -> String {
    let z = day + 719_468;
    let era = z.div_euclid(146_097);
    let of_era = z.rem_euclid(146_097);
    let year = (of_era - of_era / 1460 + of_era / 36_524 - of_era / 146_096) / 365;
    let of_year = of_era - (365 * year + year / 4 - year / 100);
    let m = (5 * of_year + 2) / 153;
    let d = of_year - (153 * m + 2) / 5 + 1;
    let m = if m < 10 { m + 3 } else { m - 9 };
    let y = year + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}")
}

/// The number of the first of January 1970 in the workbook of a chart that
/// has days as labels.
fn first_day(root: &Element) -> Option<i64> {
    let shifted = root
        .child("c:date1904")
        .is_some_and(|d| !matches!(d.attr("val"), Some("0" | "false")));
    (!root.descendants("c:dateAx").is_empty()).then_some(if shifted { 24_107 } else { 25_569 })
}

/// A label that is a number, as it can be given again.
fn label(v: f64, first_day: Option<i64>) -> String {
    match first_day {
        Some(first) if v.fract() == 0.0 && v.abs() < 3_000_000.0 => date(v as i64 - first),
        _ => kheru_ooxml::workbook::number(v),
    }
}

/// Another colour of the theme for a series that looked like the one before.
fn recolor(ser: &mut Element, number: usize) {
    let accent = format!("accent{}", number % 6 + 1);
    for part in ser
        .children
        .iter_mut()
        .filter_map(el_mut)
        .filter(|e| matches!(e.name.as_str(), "c:spPr" | "c:marker"))
    {
        each_mut(part, &mut |fill| {
            if fill.name != "a:solidFill" {
                return;
            }
            for color in fill.children.iter_mut().filter_map(el_mut) {
                let own = color.name == "a:srgbClr"
                    || color.name == "a:schemeClr"
                        && color.attr("val").is_some_and(|v| v.starts_with("accent"));
                if own {
                    color.name = "a:schemeClr".into();
                    color.attrs = vec![("val".into(), accent.clone())];
                    color.children.clear();
                }
            }
        });
    }
}

/// Writes other names, numbers and another title into a chart, and gives its
/// new workbook if the old one does not fit any more.
fn renewed(
    root: &mut Element,
    new: &New,
    said: &mut Vec<Trouble>,
) -> Result<Option<Vec<u8>>, Trouble> {
    known(root)?;
    for (key, given) in [
        ("tree", new.tree.is_some()),
        ("totals", new.totals.is_some()),
    ] {
        if given {
            return Err(Trouble::hint(
                format!("the chart has no \"{key}\""),
                "give it \"labels\" and \"series\"",
            ));
        }
    }
    if new.series.iter().flatten().any(|s| s.samples.is_some()) {
        return Err(Trouble::hint(
            "only a box plot of Word takes \"samples\"",
            "write {\"values\": [1, 2, 3]}",
        ));
    }
    if let Some(title) = &new.title {
        set_title(root, title)?;
    }
    if new.labels.is_none() && new.series.is_none() {
        return Ok(None);
    }
    rewrite(root, new, said).map(Some)
}

/// Writes other names and numbers into a chart and gives its new workbook.
fn rewrite(root: &mut Element, new: &New, said: &mut Vec<Trouble>) -> Result<Vec<u8>, Trouble> {
    known(root)?;
    if no_pivot(root) {
        said.push(Trouble::new(
            "the chart took its numbers from a pivot table; now it has numbers of its own",
        ));
    }
    typed_labels(root);
    let days = first_day(root);
    let lost = || Trouble::new("the chart holds nothing that can be changed");
    let area = plot(root).ok_or_else(lost)?;
    let mut lines = take_lines(area)?;
    if lines.is_empty() {
        return Err(lost());
    }
    // Without new numbers everything stays as it is.
    let kept = new.series.is_none();
    let all_dots = lines.iter().all(|l| l.dots);

    // The labels.
    let old_labels = labels_of(&lines)?;
    let labels = match (&new.labels, old_labels) {
        (Some(_), _) if all_dots => {
            return Err(Trouble::hint(
                "a chart of dots has no labels: each dot has two numbers",
                "give \"points\" as [[x, y], …] in \"series\"",
            ));
        }
        (Some(names), old) => {
            let was_number = match &old {
                Some(Labels::Numbers(_, format)) => Some(format.clone()),
                _ => None,
            };
            match was_number {
                Some(format) if days.is_some() => {
                    let start = days.unwrap_or_default();
                    let mut list = Vec::new();
                    for name in names {
                        let day = day(name).ok_or_else(|| {
                            Trouble::hint(
                                format!(
                                    "the chart has days as labels, and \"{}\" is none",
                                    shorten(name)
                                ),
                                "write days as \"2026-01-31\"",
                            )
                        })?;
                        list.push(Some((day + start) as f64));
                    }
                    Some(Labels::Numbers(list, format))
                }
                Some(format) => {
                    let list: Vec<Option<f64>> =
                        numbers(&names.iter().cloned().map(Some).collect::<Vec<_>>());
                    if list.iter().all(Option::is_some) {
                        Some(Labels::Numbers(list, format))
                    } else {
                        Some(Labels::Text(names.clone()))
                    }
                }
                None => Some(Labels::Text(names.clone())),
            }
        }
        (None, old) => old,
    };

    // The series: as many as are given, each with the look of the one that
    // stood in its place.
    if let Some(series) = &new.series {
        let had = lines.len();
        for (i, given) in series.iter().enumerate() {
            if let Some(line) = lines.get_mut(i) {
                let name = given.name.clone().or(line.new.name.take());
                line.words = None;
                line.new = Series {
                    name,
                    ..given.clone()
                };
                continue;
            }
            if given.name.is_none() {
                return Err(Trouble::hint(
                    format!(
                        "the chart has {had} series, and the new one at place {} has no name",
                        i + 1
                    ),
                    "give it a \"name\"",
                ));
            }
            let next = |lines: &[Line], key: &str| {
                let largest = lines.iter().filter_map(|l| val_of(&l.e, key)).max();
                largest.map_or(0, |n| n.saturating_add(1))
            };
            let (idx, order) = (next(&lines, "c:idx"), next(&lines, "c:order"));
            let Some(last) = lines.last() else { break };
            let mut e = last.e.clone();
            e.children
                .retain(|n| el(n).is_none_or(|c| !matches!(c.name.as_str(), "c:dPt" | "c:extLst")));
            recolor(&mut e, idx);
            for (key, value) in [("c:idx", idx), ("c:order", order)] {
                if let Some(c) = child_mut(&mut e, key) {
                    set_attr(c, "val", value.to_string());
                }
            }
            let (group, formats) = (last.group, last.formats.clone());
            let (dots, circles) = (last.dots, last.circles);
            lines.push(Line {
                dots,
                circles,
                group,
                order,
                e,
                new: given.clone(),
                formats,
                words: None,
            });
        }
        let groups: BTreeSet<usize> = lines.iter().map(|l| l.group).collect();
        lines.truncate(series.len());
        let left: BTreeSet<usize> = lines.iter().map(|l| l.group).collect();
        if left != groups {
            return Err(Trouble::hint(
                format!(
                    "the chart has {had} series in several forms, and none would be left for one of them"
                ),
                "give as many series as it has",
            ));
        }
    }

    let each = labels.as_ref().map_or(0, Labels::len);
    let in_all: usize = lines
        .iter()
        .map(|l| {
            let s = &l.new;
            let reach = |r: &Option<Reach>| r.as_ref().map_or(0, |r| r.0.len() + r.1.len());
            each + s.values.len()
                + s.x.len()
                + s.sizes.len()
                + s.label_texts.as_ref().map_or(0, Vec::len)
                + reach(&s.errors)
                + reach(&s.x_errors)
        })
        .sum();
    if in_all > MOST_IN_ALL {
        return Err(Trouble::hint(
            format!(
                "the chart would have {in_all} labels and numbers in all its series; {MOST_IN_ALL} can be written"
            ),
            "give it fewer series or fewer numbers",
        ));
    }

    // All lists of numbers are as long as they have to be.
    for (i, line) in lines.iter().enumerate() {
        let s = &line.new;
        let (dots, circles) = (line.dots, line.circles);
        let called = match &s.name {
            Some(name) => format!("the series \"{}\"", shorten(name)),
            None => format!("series {}", i + 1),
        };
        if dots && new.series.is_none() {
            // They stay as they are: some have texts or nothing for the
            // first number.
        } else if dots {
            if s.x.len() != s.values.len() || circles && s.sizes.len() != s.values.len() {
                return Err(Trouble::hint(
                    format!(
                        "{called} needs {} numbers for each dot",
                        if circles { "three" } else { "two" }
                    ),
                    if circles {
                        "write \"points\": [[x, y, size], …]"
                    } else {
                        "write \"points\": [[x, y], …]"
                    },
                ));
            }
            if !circles && !s.sizes.is_empty() {
                return Err(Trouble::hint(
                    format!("{called} has sizes, and the dots of the chart have none"),
                    "write \"points\": [[x, y], …]",
                ));
            }
        } else {
            if !s.x.is_empty() || !s.sizes.is_empty() {
                return Err(Trouble::hint(
                    format!("{called} has \"points\", and the chart has labels"),
                    "give \"values\", one for each label",
                ));
            }
            if let Some(labels) = &labels
                && (new.labels.is_some() || new.series.is_some())
                && labels.len() != s.values.len()
            {
                return Err(Trouble::hint(
                    format!(
                        "{called} has {} value{}, and {}",
                        s.values.len(),
                        if s.values.len() == 1 { "" } else { "s" },
                        match labels.len() {
                            1 => "there is one label".to_owned(),
                            n => format!("the labels are {n}"),
                        }
                    ),
                    "give one value for each label, null where there is none; new \"labels\" need new \"series\" if there are more or fewer of them",
                ));
            }
        }
        let reach = |r: &Option<Reach>| {
            r.as_ref()
                .map_or([0; 2], |r| [r.0.len(), r.1.len()])
                .into_iter()
                .find(|n| *n != 0 && *n != s.values.len())
        };
        for (word, count) in [
            ("errors", reach(&s.errors)),
            ("x_errors", reach(&s.x_errors)),
            (
                "label_texts",
                s.label_texts
                    .as_ref()
                    .map(Vec::len)
                    .filter(|n| *n != s.values.len()),
            ),
        ] {
            if let Some(n) = count {
                return Err(Trouble::hint(
                    format!("{called} has {} values and {n} \"{word}\"", s.values.len()),
                    "give one for each value, null where there is none",
                ));
            }
        }
        if s.x_errors.is_some() && !dots {
            return Err(Trouble::hint(
                format!("{called} has \"x_errors\", and its marks stand at labels"),
                "give \"errors\"",
            ));
        }
        if s.label_texts.is_some() && cell_texts(&line.e)?.is_none() {
            return Err(Trouble::hint(
                format!("{called} has \"label_texts\", and its labels show no texts from cells"),
                "leave \"label_texts\" out: the labels show the new values by themselves",
            ));
        }
    }

    // The columns of the workbook, and where each list stands in it.
    let mut columns: Vec<Column> = Vec::new();
    let mut cat = None;
    if !all_dots {
        match &labels {
            Some(Labels::Numbers(list, format)) => {
                cat = Some(number_reference(&mut columns, "", list, format.as_ref()));
            }
            Some(Labels::Text(list)) => {
                cat = Some(reference(
                    place(0, 2, list.len().max(1) + 1),
                    "str",
                    points(list.iter().map(|t| Some(t.clone()))),
                ));
                columns.push(Column {
                    head: String::new(),
                    cells: list.iter().cloned().map(Cell::Text).collect(),
                    format: None,
                });
            }
            Some(Labels::Levels(levels)) => {
                // The outermost level stands in the first column.
                let rows = labels.as_ref().map_or(0, Labels::len);
                let last = kheru_ooxml::workbook::column_name(levels.len() - 1);
                let place = format!("{SHEET}!$A$2:${last}${}", rows.max(1) + 1);
                let mut cache = vec![node("c:ptCount", &[("val", &rows.to_string())], Vec::new())];
                for level in levels {
                    let mut points = points(level.iter().cloned());
                    points.remove(0);
                    cache.push(node("c:lvl", &[], points));
                }
                cat = Some(node(
                    "c:multiLvlStrRef",
                    &[],
                    vec![
                        words_in("c:f", &place),
                        node("c:multiLvlStrCache", &[], cache),
                    ],
                ));
                for level in levels.iter().rev() {
                    columns.push(Column {
                        head: String::new(),
                        cells: level
                            .iter()
                            .map(|t| t.clone().map_or(Cell::Empty, Cell::Text))
                            .collect(),
                        format: None,
                    });
                }
            }
            None => columns.push(Column {
                head: String::new(),
                cells: Vec::new(),
                format: None,
            }),
        }
    }
    for line in &mut lines {
        let (dots, circles) = (line.dots, line.circles);
        let old_reach = reaches(&line.e)?;
        let old_texts = cell_texts(&line.e)?;
        let s = &line.new;
        let name = s.name.clone().unwrap_or_default();
        if let Some(words) = line.words.as_ref().filter(|_| dots) {
            let x = reference(
                place(columns.len(), 2, words.len().max(1) + 1),
                "str",
                points(words.iter().cloned()),
            );
            put(&mut line.e, "c:xVal", x);
            columns.push(Column {
                head: "x".into(),
                cells: words
                    .iter()
                    .map(|t| t.clone().map_or(Cell::Empty, Cell::Text))
                    .collect(),
                format: None,
            });
        } else if dots && (new.series.is_some() || !s.x.is_empty()) {
            let x = number_reference(&mut columns, "x", &s.x, line.formats[0].as_ref());
            put(&mut line.e, "c:xVal", x);
        }
        if s.name.is_some() {
            let tx = reference(
                place(columns.len(), 1, 1),
                "str",
                points(std::iter::once(Some(name.clone()))),
            );
            put(&mut line.e, "c:tx", tx);
        }
        let values = number_reference(&mut columns, &name, &s.values, line.formats[1].as_ref());
        put(&mut line.e, if dots { "c:yVal" } else { "c:val" }, values);
        if circles && (new.series.is_some() || !s.sizes.is_empty()) {
            let sizes = number_reference(&mut columns, "size", &s.sizes, line.formats[2].as_ref());
            put(&mut line.e, "c:bubbleSize", sizes);
        }
        if let Some(cat) = cat.as_ref().filter(|_| !dots) {
            put(&mut line.e, "c:cat", cat.clone());
        }
        let called = shorten(&name);
        let wanted = [&s.errors, &s.x_errors];
        for ((x, old), given) in [false, true].into_iter().zip(old_reach).zip(wanted) {
            match (given, old) {
                (Some(given), _) => put_errors(&mut line.e, x, given, &mut columns, dots),
                (None, Some(old)) if kept => put_errors(&mut line.e, x, &old, &mut columns, dots),
                (None, Some(_)) => {
                    put_errors(&mut line.e, x, &Reach::default(), &mut columns, dots);
                    let word = if x { "x_errors" } else { "errors" };
                    said.push(Trouble::hint(
                        format!("the error bars of the series \"{called}\" belonged to the old numbers and are gone"),
                        format!("give the series \"{word}\", one for each value"),
                    ));
                }
                (None, None) => {}
            }
        }
        let texts = match (&s.label_texts, old_texts) {
            (Some(new), _) => Some(new.clone()),
            (None, Some(old)) if kept => Some(old),
            (None, Some(_)) => {
                put_cell_texts(&mut line.e, None);
                said.push(Trouble::hint(
                    format!("the labels of the series \"{called}\" showed texts that belonged to the old numbers and are gone"),
                    "give the series \"label_texts\", one for each value",
                ));
                None
            }
            (None, None) => None,
        };
        if let Some(texts) = texts {
            let at = place(columns.len(), 2, texts.len().max(1) + 1);
            put_cell_texts(&mut line.e, Some((at, &texts)));
            columns.push(Column {
                head: "Labels".into(),
                cells: texts
                    .into_iter()
                    .map(|t| t.map_or(Cell::Empty, Cell::Text))
                    .collect(),
                format: None,
            });
        }
        // Marks and labels of points that are no longer there.
        let count = s.values.len();
        each_mut(&mut line.e, &mut |e| {
            e.children.retain(|n| {
                el(n).is_none_or(|c| {
                    !matches!(c.name.as_str(), "c:dPt" | "c:dLbl")
                        || val_of(c, "c:idx").is_none_or(|i| i < count)
                })
            });
        });
    }
    widen_axes(area, &lines);
    // An axis that was cut off on purpose stays so while the days do.
    if new.labels.is_some()
        && let Some(Labels::Numbers(list, _)) = &labels
    {
        widen_days(area, list);
    }
    // The series go back into their groups, behind what says how the group
    // is drawn.
    for line in lines.into_iter().rev() {
        let Some(group) = area.children.get_mut(line.group).and_then(el_mut) else {
            continue;
        };
        let to = group
            .children
            .iter()
            .position(|n| {
                el(n).is_some_and(|e| {
                    !matches!(
                        e.name.as_str(),
                        "c:barDir"
                            | "c:grouping"
                            | "c:varyColors"
                            | "c:scatterStyle"
                            | "c:radarStyle"
                            | "c:wireframe"
                            | "c:ofPieType"
                    )
                })
            })
            .unwrap_or(group.children.len());
        group.children.insert(to, Node::Element(line.e));
    }
    // What was hidden in the old workbook is not in the new one.
    each_mut(area, &mut |e| {
        e.children.retain(|n| {
            el(n).is_none_or(|c| {
                c.name != "c:ext" || !speaks_of(c, &|name| name.starts_with("c15:filtered"))
            })
        });
    });
    // A title that stands in a cell of the old workbook stands in the
    // chart from now on.
    let mut linked = false;
    each_mut(root, &mut |e| {
        let text = (e.name == "c:title")
            .then(|| Some(e.child("c:tx")?.child("c:strRef")?.descendants("c:v")))
            .flatten()
            .map(|v| v.into_iter().map(Element::text).collect::<String>());
        if let Some(text) = text {
            write_title(e, &text, "c");
            linked = true;
        }
    });
    if linked {
        name_drawing(root);
    }
    workbook(&columns)
}

fn speaks_of(e: &Element, is: &dyn Fn(&str) -> bool) -> bool {
    is(&e.name) || e.elements().any(|c| speaks_of(c, is))
}

/// Takes the ends off the axes that the new numbers go beyond, so that
/// nothing is cut off.
fn widen_axes(area: &mut Element, lines: &[Line]) {
    // The lowest and the highest number on each axis.
    let mut ends: BTreeMap<String, (f64, f64)> = BTreeMap::new();
    for (at, group) in area.children.iter().enumerate() {
        let Some(group) = el(group) else { continue };
        let axes: Vec<&str> = group
            .elements()
            .filter(|e| e.name == "c:axId")
            .filter_map(|e| e.attr("val"))
            .collect();
        let stacking = group.child("c:grouping").and_then(|g| g.attr("val"));
        if axes.is_empty() || stacking == Some("percentStacked") {
            continue;
        }
        let dots = by_points(&group.name);
        let own: Vec<&Line> = lines.iter().filter(|l| l.group == at).collect();
        let mut add = |axis: &str, v: f64| {
            let e = ends.entry(axis.to_owned()).or_insert((v, v));
            *e = (e.0.min(v), e.1.max(v));
        };
        if dots {
            // Which of the two axes lies is said at the axis.
            for (key, list) in [("x", 0), ("y", 1)] {
                for line in &own {
                    let list = if list == 0 {
                        &line.new.x
                    } else {
                        &line.new.values
                    };
                    for v in list.iter().flatten() {
                        for axis in &axes {
                            add(&format!("{key}{axis}"), *v);
                        }
                    }
                }
            }
        } else if stacking == Some("stacked") {
            let longest = own.iter().map(|l| l.new.values.len()).max().unwrap_or(0);
            for i in 0..longest {
                let there = own
                    .iter()
                    .filter_map(|l| l.new.values.get(i).copied().flatten());
                let (mut low, mut high) = (0.0, 0.0);
                for v in there {
                    if v < 0.0 {
                        low += v;
                    } else {
                        high += v;
                    }
                }
                for axis in &axes {
                    add(axis, low);
                    add(axis, high);
                }
            }
        } else {
            for v in own.iter().flat_map(|l| l.new.values.iter().flatten()) {
                for axis in &axes {
                    add(axis, *v);
                }
            }
        }
    }
    for axis in area.children.iter_mut().filter_map(el_mut) {
        if axis.name != "c:valAx" {
            continue;
        }
        let id = axis
            .child("c:axId")
            .and_then(|a| a.attr("val"))
            .unwrap_or_default()
            .to_owned();
        let lies = axis
            .child("c:axPos")
            .and_then(|p| p.attr("val"))
            .is_some_and(|p| matches!(p, "b" | "t"));
        // Dots and columns can share an axis.
        let both = [id.clone(), format!("{}{id}", if lies { "x" } else { "y" })];
        let found = both
            .iter()
            .filter_map(|key| ends.get(key).copied())
            .reduce(|a, b| (a.0.min(b.0), a.1.max(b.1)));
        let Some((low, high)) = found else {
            continue;
        };
        if widen(axis, low, high) {
            axis.children.retain(|n| {
                el(n).is_none_or(|e| !matches!(e.name.as_str(), "c:majorUnit" | "c:minorUnit"))
            });
        }
    }
}

/// Takes the ends off an axis that two numbers go beyond, and says whether
/// there was one.
fn widen(axis: &mut Element, low: f64, high: f64) -> bool {
    let mut free = false;
    if let Some(scaling) = child_mut(axis, "c:scaling") {
        scaling.children.retain(|n| {
            let Some(e) = el(n) else { return true };
            let end = e.attr("val").and_then(|v| v.trim().parse::<f64>().ok());
            let beyond = match (e.name.as_str(), end) {
                ("c:max", Some(end)) => high > end,
                ("c:min", Some(end)) => low < end,
                _ => false,
            };
            free |= beyond;
            !beyond
        });
    }
    free
}

/// The same for the axes that count in days.
fn widen_days(area: &mut Element, days: &[Option<f64>]) {
    let there = || days.iter().copied().flatten();
    let (low, high) = (
        there().fold(f64::INFINITY, f64::min),
        there().fold(f64::NEG_INFINITY, f64::max),
    );
    for axis in area.children.iter_mut().filter_map(el_mut) {
        if axis.name == "c:dateAx" {
            widen(axis, low, high);
        }
    }
}

/// Writes the title of a chart, with the look of the one there is.
fn set_title(root: &mut Element, text: &str) -> Result<(), Trouble> {
    let lost = || Trouble::new("the chart holds nothing that can be changed");
    let chart = child_mut(root, "c:chart").ok_or_else(lost)?;
    let deleted = |chart: &mut Element, value: &str| {
        if let Some(e) = child_mut(chart, "c:autoTitleDeleted") {
            set_attr(e, "val", value.into());
            return;
        }
        let to = usize::from(chart.child("c:title").is_some());
        chart.children.insert(
            to,
            node("c:autoTitleDeleted", &[("val", value)], Vec::new()),
        );
    };
    if text.trim().is_empty() {
        chart
            .children
            .retain(|n| el(n).is_none_or(|e| e.name != "c:title"));
        deleted(chart, "1");
        return Ok(());
    }
    if chart.child("c:title").is_none() {
        chart.children.insert(
            0,
            node(
                "c:title",
                &[],
                vec![node("c:overlay", &[("val", "0")], Vec::new())],
            ),
        );
    }
    deleted(chart, "0");
    write_title(child_mut(chart, "c:title").ok_or_else(lost)?, text, "c");
    name_drawing(root);
    Ok(())
}

/// Says which language the texts of a chart are in.
fn name_drawing(root: &mut Element) {
    if root.attr("xmlns:a").is_none() {
        set_attr(
            root,
            "xmlns:a",
            "http://schemas.openxmlformats.org/drawingml/2006/main".into(),
        );
    }
}

/// Writes the words of a title with the look of those there are.
///
/// `short` is the short name of the language the chart is written in.
pub(crate) fn write_title(title: &mut Element, text: &str, short: &str) {
    let [tx, rich, all] = ["tx", "rich", "txPr"].map(|n| format!("{short}:{n}"));
    // The look of the words: of the first ones, or that of the title.
    let old = title
        .child(&tx)
        .and_then(|t| t.child(&rich))
        .or(title.child(&all));
    let piece = |name: &str| old.and_then(|o| o.child(name)).cloned();
    let p = old.and_then(|o| o.child("a:p"));
    let props = p.and_then(|p| p.child("a:pPr")).cloned();
    let look = p
        .and_then(|p| p.child("a:r"))
        .and_then(|r| r.child("a:rPr"))
        .cloned()
        .or_else(|| {
            let mut look = props.as_ref()?.child("a:defRPr")?.clone();
            look.name = "a:rPr".into();
            Some(look)
        });
    // Word gives titles of the newer kinds no look of their own.
    let look = look.or_else(|| {
        let font = node("a:latin", &[("typeface", "+mn-lt")], Vec::new());
        (short == "cx").then(|| elem("a:rPr", &[("sz", "1400"), ("b", "0")], vec![font]))
    });
    let mut run: Vec<Node> = look.into_iter().map(Node::Element).collect();
    run.push(words_in("a:t", text));
    let mut p: Vec<Node> = props.into_iter().map(Node::Element).collect();
    p.push(node("a:r", &[], run));
    let words = vec![
        Node::Element(piece("a:bodyPr").unwrap_or_else(|| elem("a:bodyPr", &[], Vec::new()))),
        Node::Element(piece("a:lstStyle").unwrap_or_else(|| elem("a:lstStyle", &[], Vec::new()))),
        node("a:p", &[], p),
    ];
    title
        .children
        .retain(|n| el(n).is_none_or(|e| e.name != tx && e.name != all));
    let words = vec![node(&rich, &[], words)];
    title.children.insert(0, node(&tx, &[], words));
}

/// The workbook with the numbers of a chart.
pub(crate) fn workbook(columns: &[Column]) -> Result<Vec<u8>, Trouble> {
    const MAIN: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
    const RELS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
    const PACKAGE: &str = "http://schemas.openxmlformats.org/package/2006";
    const KIND: &str = "application/vnd.openxmlformats-officedocument.spreadsheetml";
    // Each way of writing numbers is a style of its own.
    let mut formats: Vec<&str> = Vec::new();
    let mut styles: Vec<String> = Vec::new();
    for column in columns {
        let style = match column.format.as_deref().filter(|f| *f != "General") {
            None => 0,
            Some(f) => match formats.iter().position(|o| *o == f) {
                Some(i) => i + 1,
                None => {
                    formats.push(f);
                    formats.len()
                }
            },
        };
        styles.push(style.to_string());
    }
    let mut rows = Vec::new();
    let longest = columns.iter().map(|c| c.cells.len()).max().unwrap_or(0);
    let text = |at: &str, text: &str| {
        let t = node(
            "t",
            &[("xml:space", "preserve")],
            vec![Node::Text(text.to_owned())],
        );
        node(
            "c",
            &[("r", at), ("t", "inlineStr")],
            vec![node("is", &[], vec![t])],
        )
    };
    for r in 0..=longest {
        let mut cells = Vec::new();
        for (c, column) in columns.iter().enumerate() {
            let at = format!("{}{}", kheru_ooxml::workbook::column_name(c), r + 1);
            let cell = match r.checked_sub(1) {
                None if column.head.is_empty() => continue,
                None => text(&at, &column.head),
                Some(r) => match column.cells.get(r) {
                    Some(Cell::Number(v)) => node(
                        "c",
                        &[("r", &at), ("s", &styles[c])],
                        vec![words_in("v", &kheru_ooxml::workbook::number(*v))],
                    ),
                    Some(Cell::Text(t)) => text(&at, t),
                    _ => continue,
                },
            };
            cells.push(cell);
        }
        rows.push(node("row", &[("r", &(r + 1).to_string())], cells));
    }
    let sheet = elem(
        "worksheet",
        &[("xmlns", MAIN)],
        vec![node("sheetData", &[], rows)],
    );
    let book = elem(
        "workbook",
        &[("xmlns", MAIN), ("xmlns:r", RELS)],
        vec![node(
            "sheets",
            &[],
            vec![node(
                "sheet",
                &[("name", SHEET), ("sheetId", "1"), ("r:id", "rId1")],
                Vec::new(),
            )],
        )],
    );
    let mut looks = Vec::new();
    if !formats.is_empty() {
        let list = formats
            .iter()
            .enumerate()
            .map(|(i, code)| {
                let id = (164 + i).to_string();
                node(
                    "numFmt",
                    &[("numFmtId", &id), ("formatCode", code)],
                    Vec::new(),
                )
            })
            .collect();
        looks.push(node(
            "numFmts",
            &[("count", &formats.len().to_string())],
            list,
        ));
    }
    let fill = |kind: &str| {
        node(
            "fill",
            &[],
            vec![node("patternFill", &[("patternType", kind)], Vec::new())],
        )
    };
    let font = vec![
        node("sz", &[("val", "11")], Vec::new()),
        node("name", &[("val", "Calibri")], Vec::new()),
    ];
    let edges = ["left", "right", "top", "bottom", "diagonal"]
        .iter()
        .map(|side| node(side, &[], Vec::new()))
        .collect();
    let plain = [
        ("numFmtId", "0"),
        ("fontId", "0"),
        ("fillId", "0"),
        ("borderId", "0"),
    ];
    let mut uses = vec![node(
        "xf",
        &[&plain[..], &[("xfId", "0")]].concat(),
        Vec::new(),
    )];
    for i in 0..formats.len() {
        let id = (164 + i).to_string();
        uses.push(node(
            "xf",
            &[
                ("numFmtId", &id),
                ("fontId", "0"),
                ("fillId", "0"),
                ("borderId", "0"),
                ("xfId", "0"),
                ("applyNumberFormat", "1"),
            ],
            Vec::new(),
        ));
    }
    let count = uses.len().to_string();
    looks.extend([
        node("fonts", &[("count", "1")], vec![node("font", &[], font)]),
        node(
            "fills",
            &[("count", "2")],
            vec![fill("none"), fill("gray125")],
        ),
        node(
            "borders",
            &[("count", "1")],
            vec![node("border", &[], edges)],
        ),
        node(
            "cellStyleXfs",
            &[("count", "1")],
            vec![node("xf", &plain, Vec::new())],
        ),
        node("cellXfs", &[("count", &count)], uses),
    ]);
    let styles = elem("styleSheet", &[("xmlns", MAIN)], looks);
    let relations = |list: &[(&str, &str)]| {
        let list = list
            .iter()
            .enumerate()
            .map(|(i, (kind, target))| {
                node(
                    "Relationship",
                    &[
                        ("Id", &format!("rId{}", i + 1)),
                        ("Type", &format!("{RELS}/{kind}")),
                        ("Target", target),
                    ],
                    Vec::new(),
                )
            })
            .collect();
        elem(
            "Relationships",
            &[("xmlns", &format!("{PACKAGE}/relationships"))],
            list,
        )
    };
    let ending = |name: &str, kind: &str| {
        node(
            "Default",
            &[("Extension", name), ("ContentType", kind)],
            Vec::new(),
        )
    };
    let is = |name: &str, kind: &str| {
        node(
            "Override",
            &[
                ("PartName", name),
                ("ContentType", &format!("{KIND}.{kind}+xml")),
            ],
            Vec::new(),
        )
    };
    let types = elem(
        "Types",
        &[("xmlns", &format!("{PACKAGE}/content-types"))],
        vec![
            ending(
                "rels",
                "application/vnd.openxmlformats-package.relationships+xml",
            ),
            ending("xml", "application/xml"),
            is("/xl/workbook.xml", "sheet.main"),
            is("/xl/worksheets/sheet1.xml", "worksheet"),
            is("/xl/styles.xml", "styles"),
        ],
    );
    let mut zip = crate::zip::ZipWriter::new();
    for (name, root) in [
        ("[Content_Types].xml", types),
        (
            "_rels/.rels",
            relations(&[("officeDocument", "xl/workbook.xml")]),
        ),
        ("xl/workbook.xml", book),
        (
            "xl/_rels/workbook.xml.rels",
            relations(&[
                ("worksheet", "worksheets/sheet1.xml"),
                ("styles", "styles.xml"),
            ]),
        ),
        ("xl/worksheets/sheet1.xml", sheet),
        ("xl/styles.xml", styles),
    ] {
        let mut text = String::from(xml::DECLARATION);
        root.write(&mut text);
        zip.add(name, text.as_bytes()).map_err(Trouble::new)?;
    }
    zip.finish().map_err(Trouble::new)
}

// ---------------------------------------------------------------------------
// Charts in a file
// ---------------------------------------------------------------------------

/// The relationship by which a chart names its workbook.
fn data_id(root: &Element) -> Option<&str> {
    if newer::is_newer(root) {
        return newer::data_id(root);
    }
    root.child("c:externalData")?.attr("r:id")
}

/// The title a chart shows, if somebody wrote one.
pub(crate) fn title_of(root: &Element) -> Option<String> {
    if newer::is_newer(root) {
        return newer::title_of(root);
    }
    let title = root.child("c:chart")?.child("c:title")?.child("c:tx")?;
    let text: String = title
        .descendants("a:t")
        .into_iter()
        .chain(title.descendants("c:v"))
        .map(Element::text)
        .collect();
    let text = text.trim().to_owned();
    (!text.is_empty()).then_some(text)
}

/// Gives a chart other names, numbers or another title: in one part, or
/// wherever it stands if it is called by a name.
pub(crate) fn exchange(
    graft: &mut Graft,
    which: &Which,
    part: Option<usize>,
    new: &New,
) -> Result<(), Trouble> {
    let live = *graft.live;
    let parts: Vec<usize> = match (part, which) {
        (Some(part), _) => vec![part],
        (None, Which::Number(_)) => vec![0],
        (None, Which::Name(_)) => (0..live).collect(),
    };
    let all: Vec<(usize, Site)> = parts
        .into_iter()
        .flat_map(|p| {
            sites(&graft.stories[p].root)
                .into_iter()
                .map(move |s| (p, s))
        })
        .collect();
    let total = all.len();
    if total == 0 {
        let names = crate::places::story_names(&graft.stories[..live]);
        let elsewhere = graft
            .stories
            .iter()
            .zip(&names)
            .find(|(s, _)| !sites(&s.root).is_empty());
        if let Some((_, name)) = elsewhere {
            return Err(Trouble::hint(
                format!("there is no chart here; there is one in \"{name}\""),
                if name.ends_with("notes") {
                    "call it by its title, its alternative text or its name".to_owned()
                } else {
                    format!("say where it stands: \"in\": \"{name}\"")
                },
            ));
        }
        return Err(Trouble::hint(
            "the file has no chart",
            "put one in as new content: {\"after\": 1, \"content\": {\"type\": \"chart\", …}}",
        ));
    }
    let read = |graft: &mut Graft,
                story: usize,
                site: &Site|
     -> Result<Option<(String, Element)>, Trouble> {
        let Some(id) = id_of(&graft.stories[story].root, site).map(str::to_owned) else {
            return Ok(None);
        };
        let Some(part) = graft.leads_to(story, &id)? else {
            return Ok(None);
        };
        let root = graft
            .bytes(&part)
            .and_then(|data| xml::parse_bytes(data, crate::edit::limits()).ok());
        Ok(root.map(|root| (part, root)))
    };
    let (story, site) = match which {
        Which::Number(number) => {
            let shown = number.to_string();
            let stories = &graft.stories;
            let mut there = all.into_iter().filter(|(story, site)| {
                at(&stories[*story].root, &site.path).and_then(|e| e.attr(CHART))
                    == Some(shown.as_str())
            });
            let Some(site) = there.next() else {
                return Err(Trouble::hint(
                    format!("there is no chart {number}: {total} stand there"),
                    "\"hieratic inspect\" lists the charts; they count from 1 in the file as it was handed over, in each header and footer on their own",
                ));
            };
            if there.next().is_some() {
                return Err(Trouble::hint(
                    format!("chart {number} is there several times: the placeholders repeat it"),
                    "fill the file first, then change its charts in a second request",
                ));
            }
            site
        }
        Which::Name(name) => {
            let mut found = Vec::new();
            let mut names: Vec<String> = Vec::new();
            for (story, site) in all {
                let title = read(graft, story, &site)?.and_then(|(_, root)| title_of(&root));
                let [alt, said, own] = words(&graft.stories[story].root, &site);
                let all = [title.as_deref(), alt, said, own];
                let fits = all
                    .iter()
                    .position(|w| w.is_some_and(|w| w.trim() == name.trim()));
                if let Some(word) = all.into_iter().flatten().next() {
                    names.push(word.to_owned());
                }
                if let Some(how) = fits {
                    found.push((how, story, site));
                }
            }
            // What is written in a chart counts before what only Word
            // knows.
            found.sort_by_key(|(how, ..)| *how);
            if found.len() > 1 && found[0].0 == found[1].0 {
                return Err(Trouble::hint(
                    format!("several charts are called \"{}\"", shorten(name)),
                    "name it by its number, and with \"in\" if it stands in a header or a footer: \"hieratic inspect\" lists the charts",
                ));
            }
            let Some((_, story, site)) = found.into_iter().next() else {
                return Err(Trouble::hint(
                    format!("the file has no chart \"{}\"", shorten(name)),
                    format!(
                        "a chart is called by its title, its alternative text or its name; there are: {}",
                        listed(&names)
                    ),
                ));
            };
            (story, site)
        }
    };
    crate::imagery::unlocked(&mut graft.stories[story].root, &site.path, true, "chart")?;
    let (part, mut root) =
        read(graft, story, &site)?.ok_or_else(|| Trouble::new("the chart cannot be read"))?;
    let before = root.clone();
    let mut said = Vec::new();
    let text = &graft.stories[story].root;
    let frame = site.frame.and_then(|n| at(text, &site.path[..n]));
    let size = frame.map_or((450.0, 200.0), newer::size_of);
    let old = about(text, &site).and_then(|a| a.attr("descr"));
    let old = old.map(str::to_owned);
    let mut new = new.clone();
    let data = new.labels.is_some() || new.series.is_some() || new.totals.is_some();
    let workbook = if site.newer {
        newer::renew(graft, &mut root, &new, size)?
    } else if let Some(made) = calculated(&root).filter(|_| data && new.tree.is_none()) {
        let (fresh, workbook, told) = newer::remade(graft, &root, &made, &new, size)?;
        root = fresh;
        if let Some(title) = &new.title {
            set_title(&mut root, title)?;
        }
        // A description that told the numbers tells the new ones.
        let tells = |alt: &String| newer::tells_names(alt, &made.labels);
        if new.alt.is_none() && old.as_ref().is_some_and(tells) {
            new.alt = Some(told);
        }
        Some(workbook)
    } else {
        renewed(&mut root, &new, &mut said)?
    };
    let new = &new;
    graft.work.said.extend(said);
    // One that these changes brought is written over: nobody has seen it.
    let own = !graft.files.contains_key(&part);

    // The chart becomes a part of its own, with all it leads to.
    let data = data_id(&root).map(str::to_owned);
    if own {
        let book = graft
            .leads(&part)?
            .into_iter()
            .find(|r| Some(&r.id) == data.as_ref() && !r.external)
            .and_then(|r| resolve(&part, &r.target));
        if let (Some(book), Some(workbook)) = (book, workbook) {
            graft.store(&book, workbook);
        }
        graft.store(&part, crate::graft::written(&root));
        renew_words(graft, story, &site, new, &before, &root);
        redraw(graft, story, &site, &root);
        return Ok(());
    }
    let (stem, kind, leads) = if site.newer {
        ("charts/chartEx", newer::PART, newer::RELATIONSHIP)
    } else {
        (
            "charts/chart",
            CHART_TYPE,
            "http://schemas.openxmlformats.org/officeDocument/2006/relationships/chart",
        )
    };
    let name = graft.fresh(stem, "xml")?;
    let mut ids: BTreeMap<String, String> = BTreeMap::new();
    for rel in graft.leads(&part)? {
        let fresh = workbook.as_ref().filter(|_| Some(&rel.id) == data.as_ref());
        // A workbook elsewhere does not have the new numbers; they come
        // along in one of their own.
        let target = if let Some(workbook) = fresh {
            let to = graft.add_part(
                "embeddings/Workbook",
                "xlsx",
                crate::docx::WORKBOOK,
                workbook.clone(),
            )?;
            let id = graft.relate(
                &name,
                PACKAGE_KIND,
                &crate::graft::target(&name, &to),
                false,
            )?;
            ids.insert(rel.id, id);
            continue;
        } else if rel.external {
            rel.target.clone()
        } else {
            let Some(to) = resolve(&part, &rel.target) else {
                continue;
            };
            let to = graft.copy_small(&to)?;
            crate::graft::target(&name, &to)
        };
        let id = graft.relate(&name, &rel.kind, &target, rel.external)?;
        ids.insert(rel.id, id);
    }
    each_mut(&mut root, &mut |e| {
        for (_, v) in e.attrs.iter_mut().filter(|(k, _)| k.starts_with("r:")) {
            if let Some(new) = ids.get(v) {
                v.clone_from(new);
            }
        }
    });
    if site.newer
        && let Some(workbook) = workbook.filter(|_| data.is_none())
    {
        let to = graft.add_part(
            "embeddings/Workbook",
            "xlsx",
            crate::docx::WORKBOOK,
            workbook,
        )?;
        let to = crate::graft::target(&name, &to);
        let id = graft.relate(&name, PACKAGE_KIND, &to, false)?;
        newer::set_data_id(&mut root, id);
    }
    graft.declare(&name, kind)?;
    graft.store(&name, crate::graft::written(&root));
    let main = graft.stories[story].name.clone();
    let to = crate::graft::target(&main, &name);
    let id = graft.relate(&main, leads, &to, false)?;

    let old = id_of(&graft.stories[story].root, &site).map(str::to_owned);
    for site in copies(&graft.stories[story].root, &site, old.as_deref())
        .iter()
        .chain([&site])
    {
        if let Some(e) = at_mut(&mut graft.stories[story].root, &site.path) {
            set_attr(e, "r:id", id.clone());
        }
        renew_words(graft, story, site, new, &before, &root);
        redraw(graft, story, site, &root);
    }
    Ok(())
}

/// Draws the picture beside a chart of the newer kinds anew, which other
/// programs show in its place.
fn redraw(graft: &mut Graft, story: usize, site: &Site, root: &Element) {
    let Some(frame) = site.frame.filter(|n| site.newer && *n > 3) else {
        return;
    };
    let both = &site.path[..frame - 3];
    let text = &graft.stories[story].root;
    if at(text, both).is_none_or(|e| e.name != "mc:AlternateContent") {
        return;
    }
    let Some(drawing) = at(text, &site.path[..frame]).cloned() else {
        return;
    };
    let new = newer::picture(graft, story, root, &drawing).unwrap_or_else(|_| {
        graft.work.said.push(Trouble::new(
            "programs that do not know this kind of chart show nothing in its place",
        ));
        Vec::new()
    });
    let Some(both) = at_mut(&mut graft.stories[story].root, both) else {
        return;
    };
    let others = both.children.iter_mut().filter_map(el_mut);
    if let Some(other) = others.into_iter().find(|e| e.name == "mc:Fallback") {
        other.children = new;
    } else {
        both.children.push(node("mc:Fallback", &[], new));
    }
}

/// The copies of a chart for older programs, in the other version of the
/// text box it stands in.
fn copies(root: &Element, site: &Site, id: Option<&str>) -> Vec<Site> {
    let around = (1..site.path.len())
        .find(|n| at(root, &site.path[..*n]).is_some_and(|e| e.name == "mc:AlternateContent"));
    let Some(whole) = around.and_then(|n| at(root, &site.path[..n])) else {
        return Vec::new();
    };
    let start = &site.path[..around.unwrap_or(0)];
    let mut out = Vec::new();
    for (i, copy) in whole.children.iter().enumerate() {
        let Some(copy) = el(copy).filter(|e| e.name == "mc:Fallback") else {
            continue;
        };
        for inner in sites(copy) {
            let before = [start, &[i]].concat();
            let found = Site {
                path: [&before[..], &inner.path].concat(),
                frame: inner.frame.map(|n| n + before.len()),
                newer: inner.newer,
            };
            if id_of(root, &found) == id {
                out.push(found);
            }
        }
    }
    out
}

/// Writes the alternative text of a changed chart: the one that is given, or
/// its numbers where it told them before.
fn renew_words(
    graft: &mut Graft,
    story: usize,
    site: &Site,
    new: &New,
    before: &Element,
    after: &Element,
) {
    let alt = match &new.alt {
        Some(alt) => Some(alt.clone()),
        None => about(&graft.stories[story].root, site)
            .and_then(|a| a.attr("descr"))
            .filter(|old| tells(old, before))
            .map(|_| tell(after, graft.language().as_deref())),
    };
    let story = &mut graft.stories[story];
    story.touched = true;
    if let Some(alt) = alt
        && let Some(frame) = site.frame
        && let Some(about) =
            at_mut(&mut story.root, &site.path[..frame]).and_then(|f| child_mut(f, "wp:docPr"))
    {
        set_attr(about, "descr", alt);
    }
}

/// The names, numbers and ways of writing them in a chart.
fn held(root: &Element) -> Vec<(Option<Labels>, Series, [Option<String>; 3])> {
    let mut root = root.clone();
    let lines = plot(&mut root).and_then(|p| take_lines(p).ok());
    lines
        .unwrap_or_default()
        .into_iter()
        .map(|l| {
            let labels = labels_of(std::slice::from_ref(&l));
            let labels = labels.ok().flatten();
            let mut new = l.new;
            let [errors, x_errors] = reaches(&l.e).unwrap_or_default();
            (new.errors, new.x_errors) = (errors, x_errors);
            new.label_texts = cell_texts(&l.e).ok().flatten();
            (labels, new, l.formats)
        })
        .collect()
}

/// Whether a description tells the numbers of a chart, as the one does that
/// Hieratic writes where nobody gave one.
fn tells(alt: &str, root: &Element) -> bool {
    if newer::is_newer(root) {
        return newer::tells(alt, root);
    }
    let lines = held(root);
    let Some((labels, first, _)) = lines.first() else {
        return false;
    };
    let name = first.name.as_deref().unwrap_or_default().trim();
    let begins = match labels {
        Some(Labels::Levels(_)) => return false,
        Some(Labels::Text(names)) => names
            .iter()
            .zip(&first.values)
            .find(|(_, v)| v.is_some())
            .map(|(name, _)| format!("{} ", name.trim())),
        _ => Some(String::new()),
    };
    let start = match (name.is_empty(), begins) {
        (_, None) => return false,
        (false, Some(label)) => format!("{name}: {label}"),
        (true, Some(label)) if !label.trim().is_empty() => label,
        (true, Some(_)) => return false,
    };
    let title = title_of(root).map_or(String::new(), |t| format!("{t}. "));
    alt.strip_prefix(title.as_str())
        .is_some_and(|rest| rest.starts_with(&start) && rest.contains("; "))
}

/// The title and all numbers of a chart as a description.
fn tell(root: &Element, lang: Option<&str>) -> String {
    if newer::is_newer(root) {
        return newer::tell(root, lang).unwrap_or_default();
    }
    let locale = crate::data::locale_of_lang(lang.unwrap_or("en"));
    let first = first_day(root);
    let mut out = String::new();
    if let Some(title) = title_of(root) {
        out.push_str(&title);
        out.push_str(". ");
    }
    for (labels, s, formats) in held(root) {
        if let Some(name) = s.name.as_deref().map(str::trim).filter(|n| !n.is_empty()) {
            out.push_str(name);
            out.push_str(": ");
        }
        let mut parts = Vec::new();
        for (i, v) in s.values.iter().enumerate() {
            let Some(v) = v else { continue };
            let mut part = match &labels {
                Some(Labels::Text(names)) => format!("{} ", names.get(i).map_or("", |n| n.trim())),
                Some(Labels::Numbers(n, _)) => n
                    .get(i)
                    .copied()
                    .flatten()
                    .map_or(String::new(), |v| format!("{} ", label(v, first))),
                _ => String::new(),
            };
            let shown = |v: f64, format: &Option<String>| {
                crate::chart::shown(v, format.as_deref(), &locale)
            };
            if let Some(Some(x)) = s.x.get(i) {
                part.push_str(&shown(*x, &formats[0]));
                part.push_str(" / ");
            }
            part.push_str(&shown(*v, &formats[1]));
            if let Some(Some(size)) = s.sizes.get(i) {
                part.push_str(" / ");
                part.push_str(&shown(*size, &formats[2]));
            }
            parts.push(part);
        }
        out.push_str(&parts.join("; "));
        out.push_str(". ");
    }
    let out = out.trim_end();
    if out.chars().count() > crate::chart::MAX_ALT {
        let cut: String = out.chars().take(crate::chart::MAX_ALT - 1).collect();
        return format!("{}\u{2026}", cut.trim_end());
    }
    out.to_owned()
}

/// The charts of a file, for `inspect`. `part` gives what a relationship of
/// the text leads to.
pub(crate) fn describe(
    root: &Element,
    story: &str,
    part: &dyn Fn(&str) -> Option<Element>,
    block_of: &dyn Fn(&[usize]) -> Option<usize>,
    most: usize,
    deadline: Option<std::time::Instant>,
) -> Option<Vec<Value>> {
    let mut out = Vec::new();
    for (i, site) in sites(root).iter().enumerate().take(most) {
        if deadline.is_some_and(|d| std::time::Instant::now() >= d) {
            return None;
        }
        let mut entry = serde_json::Map::new();
        // Those in notes are named by their texts only.
        if !story.ends_with("notes") {
            entry.insert("chart".into(), json!(i + 1));
        }
        if story != "document" {
            entry.insert("in".into(), json!(story));
        }
        if let Some(block) = block_of(&site.path) {
            entry.insert("block".into(), json!(block));
        }
        let chart = id_of(root, site).and_then(part);
        if let Some(title) = chart.as_ref().and_then(title_of) {
            entry.insert("title".into(), json!(cut(&title)));
        }
        let [alt, said, name] = words(root, site);
        for (key, value) in [("alt", alt.or(said)), ("name", name)] {
            if let Some(value) = value {
                entry.insert(key.into(), json!(cut(value)));
            }
        }
        let Some(mut chart) = chart else {
            entry.insert("kind".into(), json!("other"));
            out.push(Value::Object(entry));
            continue;
        };
        if site.newer {
            newer::describe(&chart, &mut entry);
            out.push(Value::Object(entry));
            continue;
        }
        if let Some(made) = calculated(&chart) {
            newer::describe_made(&made, &mut entry);
            out.push(Value::Object(entry));
            continue;
        }
        let kinds: BTreeSet<&str> = plot(&mut chart)
            .iter()
            .flat_map(|p| p.elements())
            .filter(|g| g.child("c:ser").is_some())
            .map(kind_of)
            .collect();
        entry.insert(
            "kind".into(),
            json!(kinds.into_iter().collect::<Vec<_>>().join(" and ")),
        );
        let lines = held(&chart);
        let first = first_day(&chart);
        let labels = lines.iter().find_map(|(l, ..)| l.as_ref());
        let few = |n: usize| n.min(50);
        if let Some(labels) = labels {
            let shown: Vec<Value> = match labels {
                Labels::Text(t) => t[..few(t.len())].iter().map(|t| json!(cut(t))).collect(),
                Labels::Levels(levels) => {
                    entry.insert("label_levels".into(), json!(levels.len()));
                    levels[0][..few(levels[0].len())]
                        .iter()
                        .map(|t| t.as_ref().map_or(Value::Null, |t| json!(cut(t))))
                        .collect()
                }
                Labels::Numbers(n, _) => n[..few(n.len())]
                    .iter()
                    .map(|n| n.map_or(Value::Null, |n| json!(label(n, first))))
                    .collect(),
            };
            entry.insert("labels".into(), Value::Array(shown));
            if labels.len() > few(labels.len()) {
                entry.insert("labels_in_all".into(), json!(labels.len()));
            }
        }
        let series: Vec<Value> = lines
            .iter()
            .take(20)
            .map(|(_, s, _)| {
                let mut one = serde_json::Map::new();
                if let Some(name) = &s.name {
                    one.insert("name".into(), json!(cut(name)));
                }
                let n = few(s.values.len());
                if s.x.is_empty() {
                    one.insert(
                        "values".into(),
                        Value::Array(s.values[..n].iter().copied().map(shown).collect()),
                    );
                } else {
                    let points: Vec<Value> = (0..n)
                        .map(|i| {
                            let mut p = vec![s.x.get(i).copied().flatten(), s.values[i]];
                            p.extend(s.sizes.get(i).copied());
                            Value::Array(p.into_iter().map(shown).collect())
                        })
                        .collect();
                    one.insert("points".into(), Value::Array(points));
                }
                for (key, reach) in [("errors", &s.errors), ("x_errors", &s.x_errors)] {
                    if let Some((plus, minus)) = reach {
                        let side = |list: &[Option<f64>]| {
                            Value::Array(list.iter().take(n).copied().map(shown).collect())
                        };
                        let value = if plus == minus {
                            side(plus)
                        } else {
                            json!({"plus": side(plus), "minus": side(minus)})
                        };
                        one.insert(key.into(), value);
                    }
                }
                if let Some(texts) = &s.label_texts {
                    let texts = texts.iter().take(n);
                    one.insert(
                        "label_texts".into(),
                        texts
                            .map(|t| t.as_ref().map_or(Value::Null, |t| json!(cut(t))))
                            .collect(),
                    );
                }
                if s.values.len() > n {
                    one.insert("values_in_all".into(), json!(s.values.len()));
                }
                Value::Object(one)
            })
            .collect();
        entry.insert("series".into(), Value::Array(series));
        if lines.len() > 20 {
            entry.insert("series_in_all".into(), json!(lines.len()));
        }
        out.push(Value::Object(entry));
    }
    Some(out)
}

/// A number as it would be written by hand: whole ones without a point.
pub(crate) fn shown(v: Option<f64>) -> Value {
    match v {
        Some(v) if v.fract() == 0.0 && v.abs() < 1e15 => json!(v as i64),
        v => json!(v),
    }
}

/// The word for the form of a group of series.
fn kind_of(group: &Element) -> &'static str {
    let lies = group.child("c:barDir").and_then(|d| d.attr("val")) == Some("bar");
    match group.name.as_str() {
        "c:barChart" | "c:bar3DChart" if lies => "bar",
        "c:barChart" | "c:bar3DChart" => "column",
        "c:lineChart" | "c:line3DChart" => "line",
        "c:areaChart" | "c:area3DChart" => "area",
        "c:pieChart" | "c:pie3DChart" | "c:ofPieChart" => "pie",
        "c:doughnutChart" => "donut",
        "c:scatterChart" => "scatter",
        "c:bubbleChart" => "bubble",
        "c:radarChart" => "radar",
        "c:stockChart" => "stock",
        "c:surfaceChart" | "c:surface3DChart" => "surface",
        _ => "other",
    }
}

// ---------------------------------------------------------------------------
// Placeholders in charts and diagrams
// ---------------------------------------------------------------------------

/// Whether an element holds one name or number of a chart.
fn is_cell(e: &Element) -> bool {
    e.name.ends_with(":v") || e.name == "cx:pt"
}

/// Runs `f` with the texts that belong together: those of a paragraph of a
/// drawing, or one name a chart holds. `f` says whether it changed any.
fn each_text(e: &mut Element, f: &mut dyn FnMut(&mut [&mut Element]) -> bool) -> bool {
    fn gather<'e>(e: &'e mut Element, out: &mut Vec<&'e mut Element>) {
        for child in e.children.iter_mut().filter_map(el_mut) {
            if child.name.ends_with(":t") {
                out.push(child);
            } else {
                gather(child, out);
            }
        }
    }
    if e.name.ends_with(":p") {
        let mut texts = Vec::new();
        gather(e, &mut texts);
        return f(&mut texts);
    }
    if is_cell(e) {
        return f(&mut [e]);
    }
    let mut any = false;
    for child in e.children.iter_mut().filter_map(el_mut) {
        any |= each_text(child, f);
    }
    any
}

/// The placeholders of a chart or a diagram, as they are written.
pub(crate) fn placeholders(root: &Element) -> Vec<String> {
    let mut out = Vec::new();
    each_text(&mut root.clone(), &mut |texts| {
        let text: String = texts.iter().map(|t| t.text()).collect();
        if text.contains("{{") {
            out.extend(
                find_tags(&text)
                    .into_iter()
                    .filter_map(|(_, tag)| tag)
                    .filter(|tag| tag.kind != Kind::Braces)
                    .map(|tag| tag.shown()),
            );
        }
        false
    });
    out
}

/// Fills the placeholders in a chart or a diagram.
///
/// `shared` are the workbooks that several charts use.
pub(crate) fn fill(
    graft: &mut Graft,
    part: &str,
    filler: &mut Filler,
    shared: &BTreeSet<String>,
) -> Result<(), Trouble> {
    let Some(mut root) = graft
        .bytes(part)
        .and_then(|data| xml::parse_bytes(data, crate::edit::limits()).ok())
    else {
        return Err(Trouble::new("a chart or a diagram cannot be read"));
    };
    let newer = newer::is_newer(&root);
    let chart = newer || root.name == "c:chartSpace";
    let diagram = matches!(
        root.name.as_str(),
        "dgm:dataModel" | "dsp:drawing" | "c:userShapes"
    );
    if !chart && !diagram {
        let shown = placeholders(&root).into_iter().next().unwrap_or_default();
        return Err(Trouble::hint(
            format!("the file has the placeholder {shown} where it is not filled"),
            "write it into the text, a chart or a diagram",
        ));
    }
    filler.place = if chart {
        " (in a chart)"
    } else {
        " (in a diagram)"
    };
    let mut in_numbers = false;
    let mut written: Vec<(String, String)> = Vec::new();
    let changed = each_text(&mut root, &mut |texts| {
        let mut own: Vec<String> = texts.iter().map(|t| t.text()).collect();
        let whole = own.concat();
        if !whole.contains("{{") {
            return false;
        }
        in_numbers |= texts.iter().any(|t| is_cell(t));
        // From the last to the first, so that the places stay.
        for (range, tag) in find_tags(&whole).into_iter().rev() {
            let Some(tag) = tag else { continue };
            let value = match tag.kind {
                Kind::Value => filler.value_text(&tag).replace(['\n', '\t'], " "),
                Kind::Braces => "{{".to_owned(),
                _ => {
                    filler.trouble(Trouble::hint(
                        format!(
                            "{} stands in a chart or a diagram, which holds values only",
                            tag.shown()
                        ),
                        "give a chart its numbers with {\"chart\": 1, \"labels\": […], \"series\": […]}",
                    ));
                    String::new()
                }
            };
            let mut start = 0;
            let mut first = true;
            for text in &mut own {
                let end = start + text.len();
                let (from, to) = (range.start.max(start), range.end.min(end));
                if from < to {
                    let new = if first { value.as_str() } else { "" };
                    first = false;
                    text.replace_range(from - start..to - start, new);
                }
                start = end;
            }
        }
        if let ([only], [text]) = (&*texts, &own[..])
            && is_cell(only)
        {
            written.push((whole, text.clone()));
        }
        for (e, text) in texts.iter_mut().zip(own) {
            crate::edit::set_text(e, text);
            e.attrs.retain(|(k, _)| k != "xml:space");
        }
        true
    });
    if !changed || !filler.troubles.is_empty() {
        return Ok(());
    }
    if chart && let Some((tag, text)) = no_number(&root, &written) {
        return Err(Trouble::hint(
            format!(
                "\"{}\" stands for a number of a chart, and gives \"{}\"",
                shorten(&tag),
                shorten(&text)
            ),
            "give a number in the data, and no format in the placeholder; an empty text leaves a gap",
        ));
    }
    if chart && in_numbers {
        // The workbook says the same as the chart.
        let mut said = Vec::new();
        let workbook = if newer {
            newer::settle(&mut root)?
        } else {
            rewrite(&mut root, &New::default(), &mut said)?
        };
        graft.work.said.extend(said);
        if let Some(id) = data_id(&root) {
            let data = graft.leads(part)?.into_iter().find(|r| r.id == id);
            let to = data.and_then(|r| resolve(part, &r.target));
            match to {
                Some(to) if shared.contains(&to) => {
                    // The other charts keep it.
                    let own = graft.add_part(
                        "embeddings/Workbook",
                        "xlsx",
                        crate::docx::WORKBOOK,
                        workbook,
                    )?;
                    let to = crate::graft::target(part, &own);
                    let id = graft.relate(part, PACKAGE_KIND, &to, false)?;
                    if newer {
                        newer::set_data_id(&mut root, id);
                    } else if let Some(data) = child_mut(&mut root, "c:externalData") {
                        set_attr(data, "r:id", id);
                    }
                }
                Some(to) => graft.store(&to, workbook),
                None => {}
            }
        }
    }
    graft.store(part, crate::graft::written(&root));
    if newer {
        for story in 0..*graft.live {
            for site in sites(&graft.stories[story].root) {
                let id = id_of(&graft.stories[story].root, &site).map(str::to_owned);
                let Some(id) = id.filter(|_| site.newer) else {
                    continue;
                };
                if graft.leads_to(story, &id)?.as_deref() == Some(part) {
                    graft.stories[story].touched = true;
                    redraw(graft, story, &site, &root);
                }
            }
        }
    }
    Ok(())
}

/// A placeholder in the place of a number that gave something else, with what
/// it gave. `written` holds what was filled in, with what stood there.
fn no_number(root: &Element, written: &[(String, String)]) -> Option<(String, String)> {
    let wrong: BTreeMap<&str, &str> = written
        .iter()
        .filter(|(_, text)| !text.trim().is_empty())
        .filter(|(_, text)| numbers(&[Some(text.clone())])[0].is_none())
        .map(|(tag, text)| (text.as_str(), tag.as_str()))
        .collect();
    if wrong.is_empty() {
        return None;
    }
    for name in ["c:numCache", "c:numLit", "cx:numDim"] {
        for list in root.descendants(name) {
            let pts = list.descendants("c:pt").into_iter();
            for pt in pts.chain(list.descendants("cx:pt")) {
                let text = pt.child("c:v").unwrap_or(pt).text();
                if let Some(tag) = wrong.get(text.as_str()) {
                    return Some(((*tag).to_owned(), text));
                }
            }
        }
    }
    None
}

/// The workbooks in a file that several parts name.
pub(crate) fn shared_books(files: &BTreeMap<String, Vec<u8>>) -> BTreeSet<String> {
    let (mut seen, mut out) = (BTreeSet::new(), BTreeSet::new());
    for name in files.keys() {
        let Some((folder, file)) = name
            .strip_suffix(".rels")
            .and_then(|n| n.split_once("_rels/"))
        else {
            continue;
        };
        let part = format!("{folder}{file}");
        for rel in crate::template::rels_of(files, &part).unwrap_or_default() {
            if rel.kind.ends_with("/package")
                && !rel.external
                && let Some(to) = resolve(&part, &rel.target)
                && !seen.insert(to.clone())
            {
                out.insert(to);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn days_are_counted() {
        assert_eq!(day("1970-01-01"), Some(0));
        assert_eq!(day("1969-12-31"), Some(-1));
        assert_eq!(day("2000-02-29"), Some(11_016));
        assert_eq!(day("2026-01-01").map(|d| d + 25_569), Some(46_023));
        assert_eq!(day("soon"), None);
        for text in ["1904-02-29", "1969-12-31", "2000-03-01", "2026-12-31"] {
            assert_eq!(day(text).map(date).as_deref(), Some(text));
        }
    }
}
