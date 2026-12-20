//! Waterfall, funnel, histogram, box plot and Pareto chart.
//!
//! Newer versions of Word have kinds of their own for them that no other
//! program draws. Here they are made of columns, bars and lines, some of
//! which nobody sees, so that every program shows them. The workbook holds
//! what the author gave and formulas for the rest: a number that is changed
//! there moves the bars and their labels.

use crate::format::Locale;
use kheru_ooxml::chart::{
    self as drawn, DataLabels, ErrorBars, Plot, PlotKind, PointLabel, Series, SourceColumn,
};
use kheru_ooxml::color as ink;
use kheru_ooxml::drawing::Fill;
use kheru_ooxml::text::RunProps;
use kheru_ooxml::workbook::CellValue;

use crate::chart::{
    Chart, ChartAxis, ChartKind, ChartSeries, LabelPlace, Labels, LegendPlace, MarkLabels, Names,
    SeriesLabels, Stacking, ValueFormat, ValueScale, paint, places_for, rgb, wrong,
};
use crate::decode::Cx;
use crate::model::Theme;
use crate::values::{Color, Width};

/// The most ranges somebody may ask for, and the most that are made unasked.
const MAX_BINS: usize = 100;
const USUAL_BINS: f64 = 30.0;
/// The most values beyond the whiskers that are drawn for one category.
const MAX_OUTLIERS: usize = 12;

/// What a waterfall adds, what it takes away, and its totals.
const GAIN: Color = Color::Rgb(0x2E, 0x7D, 0x32);
const LOSS: Color = Color::Rgb(0xC6, 0x28, 0x28);
const ACCENT: Color = Color::Theme(4);

/// The number a step of an axis should have: without the dust that
/// calculating leaves behind.
fn clean(v: f64) -> f64 {
    format!("{v:.11e}").parse().unwrap_or(v)
}

/// The smallest step of this list, times a power of ten, that is at least
/// `raw`.
fn nice(raw: f64, steps: &[f64]) -> f64 {
    let power = 10f64.powi(raw.log10().floor() as i32);
    for s in steps {
        if s * power >= raw * (1.0 - 1e-9) {
            return clean(s * power);
        }
    }
    clean(10.0 * power)
}

/// A value at a share of the sorted ones, counted as `QUARTILE.EXC` of Excel
/// does. With very few values it is the first or the last.
fn quantile(sorted: &[f64], share: f64) -> f64 {
    let Some(last) = sorted.len().checked_sub(1) else {
        return 0.0;
    };
    let at = (share * (last as f64 + 2.0) - 1.0).clamp(0.0, last as f64);
    let i = at.floor() as usize;
    let (a, b) = (sorted[i], sorted[(i + 1).min(last)]);
    a + (b - a) * at.fract()
}

/// A number as a formula has it. One below zero stands in brackets.
fn number(v: f64) -> String {
    if v < 0.0 {
        format!("({v})")
    } else {
        v.to_string()
    }
}

fn made(formula: String, value: f64, format: &str) -> CellValue {
    CellValue::Made {
        formula: (!formula.is_empty()).then_some(formula),
        value,
        format: format.to_owned(),
    }
}

fn name_or(given: &str, usual: &str) -> String {
    let given = given.trim();
    if given.is_empty() { usual } else { given }.to_owned()
}

/// Whether text reads better in white on this colour.
fn white_on(c: [u8; 3]) -> bool {
    ink::contrast([255; 3], c) >= ink::contrast([0; 3], c)
}

fn bold(color: Option<ink::Color>) -> RunProps {
    RunProps {
        fill: color.map(Fill::Solid),
        bold: Some(true),
        ..RunProps::default()
    }
}

/// A bar of a waterfall: where it starts and where it ends.
#[derive(Clone, Copy)]
struct Step {
    from: f64,
    to: f64,
    /// What the author gave, or what was worked out for a total. Not the
    /// difference of the two, which is not exactly the same.
    value: Option<f64>,
    total: bool,
}

impl Step {
    fn low(self) -> f64 {
        self.from.min(self.to)
    }
    fn high(self) -> f64 {
        self.from.max(self.to)
    }
    /// What lies above zero, and what lies below it as a number less than
    /// zero.
    fn above(self) -> f64 {
        self.high().max(0.0) - self.low().max(0.0)
    }
    fn below(self) -> f64 {
        self.low().min(0.0) - self.high().min(0.0)
    }
    /// What holds it in place.
    fn base(self) -> f64 {
        self.low().max(0.0) + self.high().min(0.0)
    }
}

/// The ranges of a histogram.
struct Bins {
    /// Where each begins, and at the end where the last one ends.
    edges: Vec<f64>,
    /// Whether all values are whole numbers and the ranges as well. Then a
    /// range is named by the first and the last number in it.
    whole: bool,
}

impl Bins {
    /// Ranges of one width that begin at multiples of it.
    fn of_width(low: f64, high: f64, width: f64, all_whole: bool) -> Option<Self> {
        let whole = all_whole && width.fract() == 0.0 && width >= 1.0;
        // A value that is a multiple is one, whatever the division leaves.
        let place = |v: f64| {
            let q = v / width;
            if (q - q.round()).abs() <= 1e-9 * q.abs().max(1.0) {
                q.round()
            } else {
                q
            }
        };
        let first = place(low).floor();
        let count = if whole {
            place(high).floor() - first + 1.0
        } else {
            (place(high).ceil() - first).max(1.0)
        };
        // Numbers so large that a step no longer changes them have no ranges.
        if !(1.0..=MAX_BINS as f64).contains(&count) || first.abs() > 1e11 {
            return None;
        }
        let edges = (0..=count as usize).map(|i| clean((first + i as f64) * width));
        Some(Self {
            edges: edges.collect(),
            whole,
        })
    }

    /// As many ranges as asked for. Their ends are round numbers if that is
    /// possible without empty ranges at the ends.
    fn of_count(low: f64, high: f64, count: usize, all_whole: bool) -> Option<Self> {
        let raw = (high - low) / count as f64;
        if raw > 0.0 {
            const FINE: [f64; 14] = [
                1.0, 1.2, 1.25, 1.5, 2.0, 2.5, 3.0, 4.0, 5.0, 6.0, 7.0, 7.5, 8.0, 10.0,
            ];
            let mut width = nice(raw, &FINE);
            for _ in 0..4 {
                if let Some(b) = Self::of_width(low, high, width, all_whole)
                    && b.len() == count
                {
                    return Some(b);
                }
                width = nice(width * 1.001, &FINE);
            }
        }
        let raw = if raw > 0.0 { raw } else { 1.0 / count as f64 };
        // No more digits than a workbook keeps when it compares.
        let digits = |v: f64| format!("{v:.14e}").parse().unwrap_or(v);
        let mut edges: Vec<f64> = (0..=count).map(|i| digits(low + raw * i as f64)).collect();
        if high > low {
            edges[count] = high;
        }
        edges.windows(2).all(|w| w[0] < w[1]).then_some(Self {
            edges,
            whole: false,
        })
    }

    /// Ranges that suit the values: the narrower ones of the rules of
    /// Freedman and Diaconis and of Sturges, with round numbers as ends.
    fn usual(sorted: &[f64], all_whole: bool) -> Option<Self> {
        let (low, high) = (*sorted.first()?, *sorted.last()?);
        let n = sorted.len() as f64;
        let range = high - low;
        let mut raw = range / (n.log2().ceil() + 1.0);
        let middle = quantile(sorted, 0.75) - quantile(sorted, 0.25);
        if middle > 0.0 {
            raw = raw.min(2.0 * middle / n.cbrt());
        }
        raw = raw.max(range / USUAL_BINS);
        if raw <= 0.0 {
            raw = if all_whole || low == 0.0 {
                1.0
            } else {
                low.abs() / 10.0
            };
        }
        let width = if all_whole {
            nice(raw.max(1.0), &[1.0, 2.0, 5.0])
        } else {
            nice(raw, &[1.0, 2.0, 2.5, 5.0])
        };
        Self::of_width(low, high, width, all_whole)
    }

    fn len(&self) -> usize {
        self.edges.len() - 1
    }

    /// Into which range a value falls. One at an end belongs to the range
    /// that begins there; only the last range keeps both of its ends.
    fn place(&self, v: f64) -> usize {
        let before = self.edges.partition_point(|e| *e <= v);
        before.saturating_sub(1).min(self.len() - 1)
    }

    /// The format that tells the ends apart.
    fn format(&self) -> ValueFormat {
        let width = self.edges[1] - self.edges[0];
        let fits = |dust: f64| {
            (0..=6).find(|p| {
                let by = 10f64.powi(*p);
                let off = |e: &f64| ((e * by).round() / by - e).abs() <= width * dust;
                self.edges.iter().all(off)
            })
        };
        let places = fits(1e-6).or_else(|| fits(0.02));
        ValueFormat::Number(places.map(i32::cast_unsigned))
    }

    fn names(&self, format: &ValueFormat, locale: &Locale) -> Vec<String> {
        let between = if self.edges[0] < 0.0 {
            " \u{2013} "
        } else {
            "\u{2013}"
        };
        self.edges
            .windows(2)
            .map(|w| {
                let end = if self.whole { w[1] - 1.0 } else { w[1] };
                if end <= w[0] {
                    format.shown(w[0], locale)
                } else {
                    format!(
                        "{}{between}{}",
                        format.shown(w[0], locale),
                        format.shown(end, locale)
                    )
                }
            })
            .collect()
    }
}

/// What a box shows.
struct Spread {
    count: usize,
    /// The ends of the whiskers.
    low: f64,
    high: f64,
    /// The quarters.
    q1: f64,
    median: f64,
    q3: f64,
    /// What lies beyond the whiskers, the farthest first.
    outside: Vec<f64>,
}

impl Spread {
    fn of(values: &[Option<f64>]) -> Option<Self> {
        let mut v: Vec<f64> = values.iter().flatten().copied().collect();
        v.sort_by(f64::total_cmp);
        let (q1, median, q3) = (quantile(&v, 0.25), quantile(&v, 0.5), quantile(&v, 0.75));
        let reach = (q3 - q1) * 1.5;
        let within = |x: &&f64| (q1 - reach..=q3 + reach).contains(*x);
        // A whisker never ends inside the box.
        let low = v.iter().find(within)?.min(q1);
        let high = v.iter().rev().find(within)?.max(q3);
        let mut outside: Vec<f64> = v.iter().copied().filter(|x| !within(&x)).collect();
        outside.dedup();
        outside.sort_by(|a, b| (b - median).abs().total_cmp(&(a - median).abs()));
        Some(Self {
            count: v.len(),
            low,
            high,
            q1,
            median,
            q3,
            outside,
        })
    }
}

/// The part of a bar between two values that lies above zero, and the one
/// that lies below it.
fn above(a: f64, b: f64) -> f64 {
    b.max(0.0) - a.max(0.0)
}
fn below(a: f64, b: f64) -> f64 {
    a.min(0.0) - b.min(0.0)
}

impl Chart {
    /// The only series of such a chart.
    fn one(&self) -> Option<&ChartSeries> {
        self.series.first()
    }

    /// What stands at the marks, if anything does.
    fn shown_labels(&self) -> Option<MarkLabels> {
        let own = self.one().map(|s| &s.labels.0);
        match (own, &self.labels) {
            (Some(Labels::Off), _) => None,
            (Some(Labels::Marks(m)), _) => Some(m.clone()),
            (_, Labels::Off) => None,
            (_, Labels::Marks(m)) => Some(m.clone()),
            _ => Some(MarkLabels::default()),
        }
    }

    /// Checks one of these charts. What it has no use for would be passed
    /// over without a word.
    pub(crate) fn check_spread(&self, cx: &mut Cx) {
        use ChartKind as K;
        let kind = self.kind;
        let word = match kind {
            K::Waterfall => "a waterfall",
            K::Funnel => "a funnel",
            K::Histogram => "a histogram",
            K::Pareto => "a Pareto chart",
            _ => "a box plot",
        };
        let on = |kinds: &[ChartKind]| kinds.contains(&kind);
        let wrong_here = |cx: &mut Cx, key: &str| {
            wrong(
                cx,
                key,
                format!("{word} does not use this"),
                Some("remove it"),
            );
        };
        for (key, given) in [
            ("totals", !self.totals.is_empty() && kind != K::Waterfall),
            ("bins", self.bins.is_some() && kind != K::Histogram),
            (
                "bin_width",
                self.bin_width.is_some() && kind != K::Histogram,
            ),
            ("stacked", self.stacked),
            (
                "stacking",
                self.stacking.is_some_and(|s| s != Stacking::None),
            ),
            (
                "legend",
                !matches!(self.legend, LegendPlace::Auto | LegendPlace::None) && kind != K::Pareto,
            ),
            ("smooth", self.smooth),
            ("markers", self.markers.is_some()),
            ("lines", self.lines),
            ("hole", self.hole.is_some()),
            ("filled", self.filled),
            ("y2_axis", self.y2_axis.is_some() && kind != K::Pareto),
            (
                "categories",
                self.categories.is_some() && kind == K::Histogram,
            ),
            (
                "labels",
                matches!(self.labels, Labels::Names(_)) && kind == K::Histogram
                    || matches!(self.labels, Labels::Marks(_)) && kind == K::BoxPlot,
            ),
            ("show_values", self.show_values && kind == K::BoxPlot),
        ] {
            if given {
                wrong_here(cx, key);
            }
        }
        let [series] = self.series.as_slice() else {
            wrong(
                cx,
                "series",
                format!("{word} shows one series"),
                match kind {
                    K::Histogram => Some("to compare groups take a \"box_plot\""),
                    K::BoxPlot => {
                        Some("give each group a label and a list in \"samples\" of its own")
                    }
                    _ => None,
                },
            );
            return;
        };
        cx.key("series", |cx| {
            cx.index(0, |cx| {
                for (key, given) in [
                    ("samples", !series.samples.is_empty() && kind != K::BoxPlot),
                    ("values", !series.values.is_empty() && kind == K::BoxPlot),
                    ("points", !series.points.is_empty()),
                    ("x", !series.x.is_empty()),
                    ("sizes", !series.sizes.is_empty()),
                    ("kind", series.kind.is_some()),
                    ("axis", series.axis != ValueScale::Primary),
                    ("dash", series.dash.is_some() && kind != K::Pareto),
                    ("trendline", series.trendline.is_some()),
                    (
                        "labels",
                        kind == K::BoxPlot && matches!(series.labels.0, Labels::Marks(_)),
                    ),
                ] {
                    if given {
                        wrong_here(cx, key);
                    }
                }
            });
        });
        let marks = match (&series.labels.0, &self.labels) {
            (Labels::Marks(m), _) => Some((m, true)),
            (_, Labels::Marks(m)) => Some((m, false)),
            _ => None,
        };
        if let Some((m, own)) = marks.filter(|_| on(&[K::Waterfall, K::Funnel])) {
            let look = |cx: &mut Cx| {
                cx.key("labels", |cx| {
                    for (key, given) in [
                        ("position", m.position != LabelPlace::Auto),
                        ("category", m.category),
                        ("percent", m.percent && kind == K::Waterfall),
                    ] {
                        if given {
                            wrong_here(cx, key);
                        }
                    }
                    if m.percent && m.value == Some(true) {
                        wrong(
                            cx,
                            "percent",
                            "a mark shows the value or its share, not both",
                            Some("remove \"value\""),
                        );
                    }
                });
            };
            if own {
                cx.key("series", |cx| cx.index(0, look));
            } else {
                look(cx);
            }
        }
        let names = self.names();
        if kind == K::Histogram {
            self.check_bins(series, cx);
        } else if !self.check_lengths(series, names, cx) {
            return;
        }
        let at_values = |cx: &mut Cx, i: usize, message: &str, hint: Option<&str>| {
            let key = if kind == K::BoxPlot {
                "samples"
            } else {
                "values"
            };
            cx.key("series", |cx| {
                cx.index(0, |cx| {
                    cx.key(key, |cx| {
                        cx.index(i, |cx| cx.error(message, hint.map(str::to_owned)));
                    });
                });
            });
        };
        match kind {
            K::Waterfall => {
                for (i, name) in self.totals.iter().enumerate() {
                    if !names.contains(name) {
                        let near = crate::decode::closest(name, names.iter().map(String::as_str));
                        let hint = near.map(|n| format!("did you mean \"{n}\"?"));
                        cx.key("totals", |cx| {
                            cx.index(i, |cx| cx.error("no label has this name", hint));
                        });
                    }
                }
                for (i, (name, v)) in names.iter().zip(&series.values).enumerate() {
                    if v.is_none() && !self.totals.contains(name) {
                        at_values(
                            cx,
                            i,
                            "this step has no value",
                            Some("a sum is worked out for the labels named in \"totals\""),
                        );
                    }
                }
                let (steps, off) = self.steps();
                if let Some((i, leads)) = off.first() {
                    let here = format!(
                        "the total \"{}\" is {}, but the steps before it lead to {}",
                        names[*i],
                        series.values[*i].unwrap_or_default(),
                        clean(*leads)
                    );
                    cx.key("series", |cx| {
                        cx.index(0, |cx| {
                            cx.key("values", |cx| {
                                cx.index(*i, |cx| {
                                    cx.warn(here, Some("write null to have it worked out".into()));
                                });
                            });
                        });
                    });
                }
                if steps.iter().any(|s| s.to.abs() > 1e15) {
                    wrong(cx, "series", "the sum of the steps is too large", None);
                }
            }
            K::Funnel | K::Pareto => {
                for (i, v) in series.values.iter().enumerate() {
                    match v {
                        Some(v) if *v >= 0.0 => {}
                        Some(_) => at_values(
                            cx,
                            i,
                            "this chart shows no values below zero",
                            Some("a \"waterfall\" shows what adds and what takes away"),
                        ),
                        None => at_values(cx, i, "this stage has no value", Some("write 0")),
                    }
                }
                if series.values.iter().flatten().all(|v| *v <= 0.0) {
                    wrong(
                        cx,
                        "series",
                        format!("{word} needs a value above zero"),
                        None,
                    );
                }
            }
            K::BoxPlot => {
                for (i, list) in series.samples.iter().enumerate() {
                    match list.iter().flatten().count() {
                        0 => at_values(cx, i, "there are no values", None),
                        n @ 1..5 => cx.key("series", |cx| {
                            cx.index(0, |cx| {
                                cx.key("samples", |cx| {
                                    cx.index(i, |cx| {
                                        cx.warn(
                                            format!(
                                                "a box of only {n} values says more than is known"
                                            ),
                                            Some("show so few values themselves, as a \"scatter\" chart".into()),
                                        );
                                    });
                                });
                            });
                        }),
                        _ => {}
                    }
                    let spread = Spread::of(list);
                    if let Some(s) = spread.filter(|s| s.outside.len() > MAX_OUTLIERS) {
                        cx.warn(
                            format!(
                                "of {} values of \"{}\" beyond the whiskers the {MAX_OUTLIERS} farthest are drawn",
                                s.outside.len(),
                                names[i]
                            ),
                            None,
                        );
                    }
                }
            }
            _ => {}
        }
        self.check_spread_axes(cx);
    }

    /// Whether there is one value, or one list of them, for each label.
    fn check_lengths(&self, series: &ChartSeries, names: &[String], cx: &mut Cx) -> bool {
        if names.is_empty() {
            wrong(
                cx,
                "labels",
                "a chart needs labels, one for each value",
                Some("write them as an array, such as [\"Q1\", \"Q2\"]"),
            );
            return false;
        }
        let (key, count, what) = if self.kind == ChartKind::BoxPlot {
            ("samples", series.samples.len(), "lists of values")
        } else {
            ("values", series.values.len(), "values")
        };
        if count == names.len() && series.colors.len() <= count {
            return true;
        }
        // That the values stand in the wrong place was said before.
        if key == "samples" && count == 0 && !series.values.is_empty() {
            return false;
        }
        cx.key("series", |cx| {
            cx.index(0, |cx| {
                if count == names.len() {
                    wrong(cx, "colors", "there are more colours than values", None);
                } else {
                    wrong(
                        cx,
                        key,
                        format!("there are {} labels but {count} {what}", names.len()),
                        Some("give one for each label"),
                    );
                }
            });
        });
        false
    }

    fn check_spread_axes(&self, cx: &mut Cx) {
        self.check_twice(cx);
        let (values, key) = self.values_on();
        if let Some(axis) = values {
            cx.key(key, |cx| {
                if axis.log.is_some() {
                    wrong(
                        cx,
                        "log",
                        "this chart has no scale that multiplies",
                        Some("remove it"),
                    );
                } else if self.kind == ChartKind::Funnel {
                    cx.error(
                        "a funnel has no axis for its values: they stand at the bars",
                        None,
                    );
                } else {
                    axis.check(true, None, cx);
                }
            });
        }
        let (labels, key) = self.labels_on();
        if let Some(axis) = labels {
            // The names of ranges are numbers, whose format can be said.
            let mut axis = axis.clone();
            if self.kind == ChartKind::Histogram {
                axis.format = None;
            }
            cx.key(key, |cx| axis.check(false, None, cx));
        }
        if let Some(axis) = &self.y2_axis {
            cx.key("y2_axis", |cx| axis.check(true, Some(0.0), cx));
        }
    }

    fn check_bins(&self, series: &ChartSeries, cx: &mut Cx) {
        let mut sorted: Vec<f64> = series.values.iter().flatten().copied().collect();
        sorted.sort_by(f64::total_cmp);
        if sorted.is_empty() {
            wrong(cx, "series", "a histogram needs values", None);
            return;
        }
        if self.bins.is_some() && self.bin_width.is_some() {
            wrong(
                cx,
                "bin_width",
                "a histogram takes \"bins\" or \"bin_width\", not both",
                Some("remove one of them"),
            );
            return;
        }
        if self
            .bins
            .is_some_and(|n| !(1..=MAX_BINS as u32).contains(&n))
        {
            wrong(
                cx,
                "bins",
                format!("a histogram has 1 to {MAX_BINS} ranges"),
                None,
            );
            return;
        }
        if self.bin_width.is_some_and(|w| w <= 0.0) {
            wrong(cx, "bin_width", "the width of a range is above zero", None);
            return;
        }
        if self.bins_of(series).is_none() {
            let key = if self.bin_width.is_some() {
                "bin_width"
            } else {
                "series"
            };
            wrong(
                cx,
                key,
                format!("the values cannot be parted into at most {MAX_BINS} ranges"),
                Some("choose wider ranges; or the values differ too little for their size"),
            );
        }
    }

    /// The ranges of a histogram.
    fn bins_of(&self, series: &ChartSeries) -> Option<Bins> {
        let mut sorted: Vec<f64> = series.values.iter().flatten().copied().collect();
        sorted.sort_by(f64::total_cmp);
        let (low, high) = (*sorted.first()?, *sorted.last()?);
        let all_whole = sorted.iter().all(|v| v.fract() == 0.0 && v.abs() < 1e11);
        match (self.bins, self.bin_width) {
            (Some(n), _) => {
                let n = (n as usize).clamp(1, MAX_BINS);
                Bins::of_count(low, high, n, all_whole)
            }
            (None, Some(w)) => Bins::of_width(low, high, w, all_whole),
            (None, None) => Bins::usual(&sorted, all_whole),
        }
    }

    /// The steps of a waterfall, and the totals that are given but not what
    /// the steps lead to, with what that would be.
    fn steps(&self) -> (Vec<Step>, Vec<(usize, f64)>) {
        let Some(series) = self.one() else {
            return Default::default();
        };
        let mut level = 0.0f64;
        let mut off = Vec::new();
        let mut steps = Vec::new();
        for (i, name) in self.names().iter().enumerate() {
            let value = series.values.get(i).copied().flatten();
            let total = self.totals.contains(name);
            let step = match (total, value) {
                (true, None) => Step {
                    from: 0.0,
                    to: level,
                    value: Some(level),
                    total,
                },
                (true, Some(v)) => {
                    // What was rounded for print does not count.
                    let most = v.abs().max(level.abs()).max(1e-9);
                    if i > 0 && (v - level).abs() > 1e-6 * most {
                        off.push((i, level));
                    }
                    Step {
                        from: 0.0,
                        to: v,
                        value,
                        total,
                    }
                }
                (false, v) => Step {
                    from: level,
                    to: level + v.unwrap_or(0.0),
                    value,
                    total,
                },
            };
            level = step.to;
            steps.push(step);
        }
        (steps, off)
    }

    /// The chart for the file.
    pub(crate) fn build_spread(
        &self,
        theme: &Theme,
        lang: Option<&str>,
        locale: &Locale,
    ) -> drawn::Chart {
        match self.kind {
            ChartKind::Waterfall => self.waterfall(lang, locale),
            ChartKind::Funnel => self.funnel(theme, lang, locale),
            ChartKind::BoxPlot => self.boxes(lang, locale),
            _ => {
                let plain = self.as_columns(locale);
                let mut chart = plain.build(theme, lang);
                self.count_in_the_workbook(&mut chart, theme);
                chart
            }
        }
    }

    /// The format of the values: the one asked for, or one that suits them.
    fn format_for(&self, asked: Option<&ValueFormat>, values: &[f64]) -> ValueFormat {
        let chosen = asked.or(self.format.as_ref());
        chosen
            .cloned()
            .unwrap_or_else(|| ValueFormat::Number(Some(places_for(values.iter().copied()))))
    }

    /// An axis for the values of such a chart.
    fn values_axis(&self, grid: bool, format: &ValueFormat, locale: &Locale) -> drawn::Axis {
        let given = self.values_on().0;
        let own = given.and_then(|a| a.format.as_ref()).unwrap_or(format);
        let mut axis = Self::axis(given, grid, false, Some(own.code(locale, None)));
        axis.log_base = None;
        axis
    }

    fn made_chart(
        &self,
        plots: Vec<Plot>,
        source: Vec<SourceColumn>,
        (category_axis, value_axis): (drawn::Axis, drawn::Axis),
        lang: Option<&str>,
    ) -> drawn::Chart {
        drawn::Chart {
            title: self.title.clone().filter(|t| !t.trim().is_empty()),
            categories: self.names().to_vec(),
            plots,
            legend: None,
            category_axis,
            value_axis,
            secondary_axis: drawn::Axis::default(),
            source,
            plot_area: None,
            style: self.style(lang),
        }
    }

    fn gap_or(&self, usual: f64) -> u16 {
        self.gap.unwrap_or(usual).clamp(0.0, 500.0).round() as u16
    }

    fn waterfall(&self, lang: Option<&str>, locale: &Locale) -> drawn::Chart {
        let none = ChartSeries::default();
        let spec = self.one().unwrap_or(&none);
        let (steps, _) = self.steps();
        let marks = self.shown_labels().filter(|m| m.value != Some(false));
        let sizes: Vec<f64> = steps.iter().filter_map(|s| s.value).collect();
        let format = self.format_for(marks.as_ref().and_then(|m| m.format.as_ref()), &sizes);
        let plain = format.code(locale, None);
        // With a sign before what is added and what is taken away. A format
        // that has parts of its own stays as it is.
        let parted = plain.contains([';', '[', '+', '-']);
        let change = if parted {
            plain.clone()
        } else {
            format!("+{plain};-{plain};{plain}")
        };
        let text = |s: &Step| {
            let Some(v) = s.value else {
                return String::new();
            };
            let sign = if s.total || parted || v <= 0.0 {
                ""
            } else {
                "+"
            };
            format!("{sign}{}", format.shown(v, locale))
        };

        // The workbook: A the names, B what each step changes, C the level
        // it leads to, then the bars. The first step starts at zero.
        let before_of = |i: usize| {
            if i == 0 {
                "0".to_owned()
            } else {
                format!("C{}", i + 1)
            }
        };
        let rows = |f: &dyn Fn(&Step, String, String) -> (String, f64)| -> (Vec<String>, Vec<Option<f64>>) {
            steps
                .iter()
                .enumerate()
                .map(|(i, s)| {
                    let before = if s.total { "0".to_owned() } else { before_of(i) };
                    let (formula, value) = f(s, before, format!("C{}", i + 2));
                    (formula, Some(value))
                })
                .unzip()
        };
        let mut given = Vec::new();
        let mut levels = Vec::new();
        for (i, s) in steps.iter().enumerate() {
            let row = i + 2;
            given.push(s.value.map_or(CellValue::Empty, |v| {
                // A total that was left out is the level before it.
                let formula = match spec.values.get(i).copied().flatten() {
                    Some(_) => String::new(),
                    None => before_of(i),
                };
                made(formula, v, if s.total { &plain } else { &change })
            }));
            let formula = if s.total {
                format!("B{row}")
            } else {
                format!("{}+B{row}", before_of(i))
            };
            levels.push(made(formula, s.to, &plain));
        }

        let points: Vec<Option<ink::Color>> =
            spec.colors.iter().map(|c| c.and_then(paint)).collect();
        let mut bars: Vec<Series> = Vec::new();
        let mut add = |name: &str,
                       color: Option<ink::Color>,
                       (formulas, values): (Vec<String>, Vec<Option<f64>>)| {
            bars.push(Series {
                name: name.to_owned(),
                values,
                formulas,
                color,
                hidden: color.is_none(),
                point_colors: if color.is_some() {
                    points.clone()
                } else {
                    Vec::new()
                },
                ..Series::default()
            });
        };
        add(
            "Base",
            None,
            rows(&|s, p, n| (format!("MAX(0,MIN({p},{n}))+MIN(0,MAX({p},{n}))"), s.base())),
        );
        let color = |i: usize, usual: Color| {
            let given = self.colors.get(i).copied().and_then(paint);
            given.or_else(|| paint(usual))
        };
        let up = |p: &str, n: &str| format!("MAX(0,{p},{n})-MAX(0,MIN({p},{n}))");
        let down = |p: &str, n: &str| format!("MIN(0,{p},{n})-MIN(0,MAX({p},{n}))");
        for (i, name, usual, wanted) in [(0, "Increase", GAIN, 1.0), (1, "Decrease", LOSS, -1.0)] {
            let fits = move |s: &Step| !s.total && (s.to - s.from) * wanted > 0.0;
            let sign = if wanted > 0.0 { '>' } else { '<' };
            // A bar that crosses zero is two that meet there. Both are always
            // there: a number changed in the workbook may make a bar cross.
            for upper in [true, false] {
                let name = if upper {
                    name.to_owned()
                } else {
                    format!("{name} below zero")
                };
                add(
                    &name,
                    color(i, usual),
                    rows(&|s, p, n| {
                        // Totals have no step.
                        if s.total {
                            return ("0".into(), 0.0);
                        }
                        let (sum, value) = if upper {
                            (up(&p, &n), s.above())
                        } else {
                            (down(&p, &n), s.below())
                        };
                        let value = if fits(s) { value } else { 0.0 };
                        (format!("IF({n}{sign}{p},{sum},0)"), value)
                    }),
                );
            }
        }
        add(
            "Total",
            color(2, spec.color.unwrap_or(ACCENT)),
            rows(&|s, _, n| {
                if s.total {
                    (n, s.to)
                } else {
                    ("0".into(), 0.0)
                }
            }),
        );
        let mut plots = vec![Plot {
            kind: PlotKind::Bar {
                horizontal: false,
                grouping: drawn::Grouping::Stacked,
                gap_width: self.gap_or(40.0),
            },
            series: bars,
            secondary: false,
            labels: None,
        }];
        if marks.is_some() {
            // The labels hang on a line nobody sees, along the tops.
            let (formulas, values) = rows(&|s, p, n| (format!("MAX({p},{n})"), s.high()));
            plots.push(Plot {
                kind: PlotKind::Line {
                    grouping: drawn::Grouping::Standard,
                    smooth: false,
                    markers: false,
                },
                series: vec![Series {
                    name: "Labels".into(),
                    values,
                    formulas,
                    hidden: true,
                    labels: Some(DataLabels {
                        position: Some("t"),
                        text: Some(bold(None)),
                        ..DataLabels::default()
                    }),
                    point_labels: steps
                        .iter()
                        .map(|s| PointLabel {
                            text: text(s),
                            ..PointLabel::default()
                        })
                        .collect(),
                    label_column: Some(0),
                    ..Series::default()
                }],
                secondary: false,
                labels: None,
            });
        }
        let category_axis = Self::axis(self.labels_on().0, false, true, None);
        let mut value_axis = self.values_axis(marks.is_none(), &format, locale);
        // With the numbers at the bars there is no need to read them off.
        value_axis.hidden |= marks.is_some() && self.values_on().0.is_none();
        let source = vec![
            SourceColumn {
                name: name_or(&spec.name, "Change"),
                cells: given,
            },
            SourceColumn {
                name: "Level".into(),
                cells: levels,
            },
        ];
        self.made_chart(plots, source, (category_axis, value_axis), lang)
    }

    fn funnel(&self, theme: &Theme, lang: Option<&str>, locale: &Locale) -> drawn::Chart {
        let none = ChartSeries::default();
        let spec = self.one().unwrap_or(&none);
        let values: Vec<f64> = spec.values.iter().map(|v| v.unwrap_or(0.0)).collect();
        let last = values.len() + 1;
        let most = values
            .iter()
            .copied()
            .fold(0.0, f64::max)
            .max(f64::MIN_POSITIVE);
        let first = values.first().copied().unwrap_or(0.0);
        let marks = self
            .shown_labels()
            .filter(|m| m.percent || m.value != Some(false));
        // As in a pie, the share takes the place of the value.
        let percent = marks.as_ref().is_some_and(|m| m.percent);
        let asked = marks.as_ref().and_then(|m| m.format.as_ref());
        let format = self.format_for(asked.filter(|_| !percent), &values);
        let share_as = asked.cloned().unwrap_or(ValueFormat::Percent(None));
        let (plain, share_code) = (format.code(locale, None), share_as.code(locale, None));
        let shares: Vec<f64> = values
            .iter()
            .map(|v| if first > 0.0 { v / first } else { 0.0 })
            .collect();
        let mut source = vec![SourceColumn {
            name: name_or(&spec.name, "Value"),
            cells: values
                .iter()
                .map(|v| made(String::new(), *v, &plain))
                .collect(),
        }];
        if percent {
            let cells = shares.iter().enumerate();
            source.push(SourceColumn {
                name: "Share".into(),
                cells: cells
                    .map(|(i, s)| made(format!("IF(B$2>0,B{}/B$2,0)", i + 2), *s, &share_code))
                    .collect(),
            });
        }
        // A number stands on its bar where it fits, and to the right of it
        // where it does not.
        let color = spec.color.or(self.colors.first().copied());
        let color = color.filter(|c| *c != Color::Auto).unwrap_or(ACCENT);
        let size = self.size.map_or(9.0, |s| s.0.0);
        let wide = match self.width {
            Some(Width::Fixed(l)) => l.0,
            Some(Width::Ratio(r)) => 450.0 * r,
            _ => 450.0,
        } * 0.65;
        let (on_bar, beside): (Vec<PointLabel>, Vec<PointLabel>) = values
            .iter()
            .enumerate()
            .map(|(i, v)| {
                let text = if percent {
                    share_as.shown(shares[i], locale)
                } else {
                    format.shown(*v, locale)
                };
                let fits = v / most * wide > (text.chars().count() as f64 + 1.0) * size * 0.6;
                let label = |look| PointLabel {
                    text,
                    look: Some(look),
                    ..PointLabel::default()
                };
                if !fits {
                    return (
                        PointLabel::default(),
                        label(bold(self.color.and_then(paint))),
                    );
                }
                let own = spec.colors.get(i).copied().flatten().unwrap_or(color);
                let [r, g, b] = if white_on(rgb(own, theme)) {
                    [255; 3]
                } else {
                    [0; 3]
                };
                (
                    label(bold(Some(ink::Color::rgb(r, g, b)))),
                    PointLabel::default(),
                )
            })
            .unzip();
        let column = marks.is_some().then_some(usize::from(percent));
        let base = Series {
            name: "Base".into(),
            values: values.iter().map(|v| Some((most - v) / 2.0)).collect(),
            formulas: (2..=last)
                .map(|r| format!("(MAX(B$2:B${last})-B{r})/2"))
                .collect(),
            hidden: true,
            ..Series::default()
        };
        // What is left to the right of each bar carries the numbers beside it.
        let rest = Series {
            name: "Rest".into(),
            labels: Some(DataLabels {
                position: Some("inBase"),
                ..DataLabels::default()
            }),
            point_labels: beside,
            label_column: column,
            ..base.clone()
        };
        let spread = rest.point_labels.iter().any(|l| !l.text.is_empty());
        let bars = Series {
            name: "Bar".into(),
            values: values.iter().copied().map(Some).collect(),
            formulas: (2..=last).map(|r| format!("B{r}")).collect(),
            color: paint(color),
            point_colors: spec.colors.iter().map(|c| c.and_then(paint)).collect(),
            labels: marks.is_some().then(|| DataLabels {
                position: Some("ctr"),
                // For programs that read no texts from the workbook.
                value: !percent,
                number_format: (!percent).then(|| plain.clone()),
                // LibreOffice gives all labels the look of the series.
                text: on_bar.iter().find_map(|l| l.look.clone()),
                ..DataLabels::default()
            }),
            point_labels: if marks.is_some() { on_bar } else { Vec::new() },
            label_column: column,
            ..Series::default()
        };
        let mut category_axis = Self::axis(self.labels_on().0, false, false, None);
        // The first stage stands at the top.
        category_axis.reversed ^= true;
        // Lengths are read from the numbers: the bars do not start at zero.
        let value_axis = drawn::Axis {
            hidden: true,
            min: Some(0.0),
            max: Some(most),
            ..drawn::Axis::default()
        };
        let plots = vec![Plot {
            kind: PlotKind::Bar {
                horizontal: true,
                grouping: drawn::Grouping::Stacked,
                gap_width: self.gap_or(12.0),
            },
            series: if marks.is_some() && spread {
                vec![base, bars, rest]
            } else {
                vec![base, bars]
            },
            secondary: false,
            labels: None,
        }];
        self.made_chart(plots, source, (category_axis, value_axis), lang)
    }

    /// The order of the bars of a Pareto chart: the places of the values
    /// from the largest to the smallest.
    fn ranks(&self) -> Vec<(usize, f64)> {
        let values = self.one().map_or(&[][..], |s| &s.values);
        let mut order: Vec<(usize, f64)> = values
            .iter()
            .enumerate()
            .map(|(i, v)| (i, v.unwrap_or(0.0)))
            .collect();
        order.sort_by(|a, b| b.1.total_cmp(&a.1));
        order
    }

    /// A histogram or a Pareto chart as the plain chart of columns, and of a
    /// line, that it is drawn as.
    pub(crate) fn as_columns(&self, locale: &Locale) -> Self {
        let none = ChartSeries::default();
        let spec = self.one().unwrap_or(&none);
        let mut value_axis = self.values_on().0.cloned();
        let label_axis = self.labels_on().0.cloned();
        let mut plain = Self {
            kind: ChartKind::Column,
            bins: None,
            bin_width: None,
            categories: None,
            x_axis: None,
            y_axis: None,
            ..self.clone()
        };
        if let Labels::Names(_) = plain.labels {
            plain.labels = Labels::Unset;
        }
        if self.kind == ChartKind::Histogram {
            let Some(bins) = self.bins_of(spec) else {
                return plain;
            };
            let mut counts = vec![0u32; bins.len()];
            for v in spec.values.iter().flatten() {
                counts[bins.place(*v)] += 1;
            }
            let asked = label_axis.as_ref().and_then(|a| a.format.clone());
            let names = bins.names(&asked.unwrap_or_else(|| bins.format()), locale);
            plain.categories = Some(Names(names));
            plain.gap = Some(self.gap.unwrap_or(4.0));
            plain.series = vec![ChartSeries {
                name: spec.name.clone(),
                values: counts.iter().map(|n| Some(f64::from(*n))).collect(),
                color: spec.color,
                colors: spec.colors.iter().take(counts.len()).copied().collect(),
                labels: spec.labels.clone(),
                ..ChartSeries::default()
            }];
            // Nobody counts in halves.
            if counts.iter().all(|n| *n <= 5) {
                let axis = value_axis.get_or_insert_default();
                axis.step = axis.step.or(Some(1.0));
            }
            // A range with nothing in it needs no number that says so.
            let quiet = |l: &mut Labels| {
                if let Labels::Marks(m) = l
                    && m.format.is_none()
                    && self.format.is_none()
                {
                    m.format = Some(ValueFormat::Code("#,##0;;".into()));
                }
            };
            quiet(&mut plain.labels);
            quiet(&mut plain.series[0].labels.0);
        } else {
            let order = self.ranks();
            let total: f64 = order.iter().map(|o| o.1).sum();
            let mut sum = 0.0;
            let shares = order.iter().map(|o| {
                sum += o.1;
                Some((sum / total.max(f64::MIN_POSITIVE)).min(1.0))
            });
            let shares: Vec<Option<f64>> = shares.collect();
            let names = self.names();
            let named = order.iter().filter_map(|o| names.get(o.0).cloned());
            plain.categories = Some(Names(named.collect()));
            plain.gap = Some(self.gap.unwrap_or(30.0));
            if self.legend == LegendPlace::Auto {
                plain.legend = LegendPlace::None;
            }
            let marks = self.shown_labels();
            let axis = value_axis.get_or_insert_with(|| ChartAxis {
                hidden: marks.is_some(),
                grid: marks.is_some().then_some(false),
                ..ChartAxis::default()
            });
            // Both axes end at the whole, so that the line starts at the top
            // of the first bar and can be read against the bars.
            axis.min = axis.min.or(Some(0.0));
            axis.max = axis.max.or(Some(total));
            plain.labels = Labels::Unset;
            plain.show_values = false;
            let second = plain.y2_axis.get_or_insert_default();
            second.min = second.min.or(Some(0.0));
            second.max = second.max.or(Some(1.0));
            second.step = second.step.or(Some(0.2));
            if second.format.is_none() {
                second.format = Some(ValueFormat::Percent(None));
            }
            plain.series = vec![
                ChartSeries {
                    name: name_or(&spec.name, "Value"),
                    values: order.iter().map(|o| Some(o.1)).collect(),
                    color: spec.color,
                    colors: order
                        .iter()
                        .map(|o| spec.colors.get(o.0).copied().flatten())
                        .collect(),
                    labels: SeriesLabels(marks.map_or(Labels::Off, Labels::Marks)),
                    ..ChartSeries::default()
                },
                ChartSeries {
                    name: "\u{3a3} %".into(),
                    values: shares,
                    kind: Some(ChartKind::Line),
                    axis: ValueScale::Secondary,
                    dash: spec.dash,
                    ..ChartSeries::default()
                },
            ];
        }
        plain.value_axis = value_axis;
        plain.label_axis = label_axis.map(|a| ChartAxis { format: None, ..a });
        plain
    }

    /// Lets the workbook of a histogram hold the values and count them, and
    /// that of a Pareto chart add them up.
    fn count_in_the_workbook(&self, chart: &mut drawn::Chart, theme: &Theme) {
        let none = ChartSeries::default();
        let spec = self.one().unwrap_or(&none);
        if self.kind == ChartKind::Pareto {
            let last = spec.values.len() + 1;
            // The line starts at the top of the first bar, where its label
            // would be.
            if let Some(s) = chart.plots.first_mut().and_then(|p| p.series.first_mut())
                && s.labels
                    .as_ref()
                    .is_some_and(|l| l.position == Some("outEnd"))
            {
                let first = self.ranks().first().map_or(0, |o| o.0);
                let own = spec.colors.get(first).copied().flatten().or(spec.color);
                let own = own.or(self.colors.first().copied()).unwrap_or(ACCENT);
                let [r, g, b] = if white_on(rgb(own, theme)) {
                    [255; 3]
                } else {
                    [0; 3]
                };
                s.point_labels = vec![PointLabel {
                    position: Some("inEnd"),
                    look: Some(RunProps::colored(ink::Color::rgb(r, g, b))),
                    ..PointLabel::default()
                }];
            }
            let line = chart.plots.iter_mut().flat_map(|p| &mut p.series).nth(1);
            if let Some(s) = line {
                s.formulas = (2..=last)
                    .map(|r| format!("SUM(B$2:B{r})/SUM(B$2:B${last})"))
                    .collect();
            }
            return;
        }
        let Some(bins) = self.bins_of(spec) else {
            return;
        };
        let all = format!("B$2:B${}", spec.values.len() + 1);
        // The outer ranges take whatever lies beyond them, as `place` does
        // with what is off by a trace.
        let last = bins.len() - 1;
        let formulas = bins.edges.windows(2).enumerate().map(|(i, w)| {
            let from = (i > 0).then(|| format!("{all},\">=\"&{}", number(w[0])));
            let to = (i < last).then(|| format!("{all},\"<\"&{}", number(w[1])));
            match (from, to) {
                (None, None) => format!("COUNT({all})"),
                (Some(one), None) | (None, Some(one)) => format!("COUNTIF({one})"),
                (Some(from), Some(to)) => format!("COUNTIFS({from},{to})"),
            }
        });
        if let Some(s) = chart.plots.first_mut().and_then(|p| p.series.first_mut()) {
            s.formulas = formulas.collect();
        }
        chart.source = vec![SourceColumn {
            name: "Values".into(),
            cells: spec
                .values
                .iter()
                .map(|v| v.map_or(CellValue::Empty, CellValue::Number))
                .collect(),
        }];
    }

    fn boxes(&self, lang: Option<&str>, locale: &Locale) -> drawn::Chart {
        let none = ChartSeries::default();
        let spec = self.one().unwrap_or(&none);
        let all: Vec<Option<Spread>> = spec
            .samples
            .iter()
            .map(|list| {
                let mut s = Spread::of(list)?;
                s.outside.truncate(MAX_OUTLIERS);
                Some(s)
            })
            .collect();
        let (low, high) = all
            .iter()
            .flatten()
            .flat_map(|s| s.outside.iter().copied().chain([s.low, s.high]))
            .fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), v| {
                (a.min(v), b.max(v))
            });
        // As exact as what was measured.
        let shown: Vec<f64> = spec.samples.iter().flatten().flatten().copied().collect();
        let format = self.format_for(None, &shown);
        let plain = format.code(locale, None);

        // The workbook: A the names, B how many values there are, C to G the
        // ends and the quarters, H and I how far the whiskers reach.
        let source_column =
            |name: &str, format: &str, f: &dyn Fn(&Spread, usize) -> (String, f64)| SourceColumn {
                name: name.to_owned(),
                cells: all
                    .iter()
                    .enumerate()
                    .map(|(i, s)| {
                        s.as_ref().map_or(CellValue::Empty, |s| {
                            let (formula, value) = f(s, i + 2);
                            made(formula, value, format)
                        })
                    })
                    .collect(),
            };
        let given = |v: f64| (String::new(), v);
        let source = vec![
            source_column(&name_or(&spec.name, "Values"), "#,##0", &|s, _| {
                given(s.count as f64)
            }),
            source_column("Lower end", &plain, &|s, _| given(s.low)),
            source_column("First quarter", &plain, &|s, _| given(s.q1)),
            source_column("Median", &plain, &|s, _| given(s.median)),
            source_column("Third quarter", &plain, &|s, _| given(s.q3)),
            source_column("Upper end", &plain, &|s, _| given(s.high)),
            source_column("Down", &plain, &|s, r| (format!("D{r}-C{r}"), s.q1 - s.low)),
            source_column("Up", &plain, &|s, r| (format!("G{r}-F{r}"), s.high - s.q3)),
        ];
        let rows = |f: &dyn Fn(&Spread, usize) -> (String, f64)| {
            all.iter()
                .enumerate()
                .map(|(i, s)| match s {
                    Some(s) => {
                        let (formula, value) = f(s, i + 2);
                        (formula, Some(value))
                    }
                    None => (String::new(), None),
                })
                .unzip::<String, Option<f64>, Vec<_>, Vec<_>>()
        };

        let color = spec.color.or(self.colors.first().copied());
        let color = color
            .and_then(paint)
            .or_else(|| paint(ACCENT))
            .unwrap_or_else(|| ink::Color::rgb(0, 0, 0));
        let second = self.colors.get(1).copied().and_then(paint);
        let points: Vec<Option<ink::Color>> =
            spec.colors.iter().map(|c| c.and_then(paint)).collect();
        let mut bars: Vec<Series> = Vec::new();
        let mut add = |name: &str,
                       color: Option<(ink::Color, bool)>,
                       (formulas, values): (Vec<String>, Vec<Option<f64>>)| {
            let own = |light: bool| {
                points
                    .iter()
                    .map(|p| p.map(|p| if light { p.lighter(0.5) } else { p }))
                    .collect()
            };
            bars.push(Series {
                name: name.to_owned(),
                values,
                formulas,
                color: color.map(|c| c.0),
                hidden: color.is_none(),
                point_colors: color.map_or_else(Vec::new, |c| own(c.1)),
                ..Series::default()
            });
        };
        add(
            "Base",
            None,
            rows(&|s, r| {
                let value = s.q1.max(0.0) + s.q3.min(0.0);
                (format!("MAX(0,D{r})+MIN(0,F{r})"), value)
            }),
        );
        // The two halves meet at the median. One that crosses zero is two
        // bars that meet there; those below zero are stacked downwards.
        let lower = Some((color, false));
        let upper = Some((second.unwrap_or_else(|| color.lighter(0.5)), true));
        let up = |a: char, b: char, r: usize| format!("MAX(0,{b}{r})-MAX(0,{a}{r})");
        let down = |a: char, b: char, r: usize| format!("MIN(0,{a}{r})-MIN(0,{b}{r})");
        add(
            "To the median",
            lower,
            rows(&|s, r| (up('D', 'E', r), above(s.q1, s.median))),
        );
        add(
            "From the median",
            upper,
            rows(&|s, r| (up('E', 'F', r), above(s.median, s.q3))),
        );
        add(
            "From the median, below zero",
            upper,
            rows(&|s, r| (down('E', 'F', r), below(s.median, s.q3))),
        );
        add(
            "To the median, below zero",
            lower,
            rows(&|s, r| (down('D', 'E', r), below(s.q1, s.median))),
        );

        // The whiskers hang on lines nobody sees.
        let whisker = if points.iter().any(Option::is_some) {
            self.color
                .and_then(paint)
                .unwrap_or(ink::Color::scheme(ink::SchemeColor::Tx1))
        } else {
            color
        };
        let hung = |name: &str, up: bool| {
            let (formulas, values) = rows(&|s, r| {
                if up {
                    (format!("F{r}"), s.q3)
                } else {
                    (format!("D{r}"), s.q1)
                }
            });
            // One without length would leave its cap on the box.
            let reach = |s: &Spread| {
                let long = if up { s.high - s.q3 } else { s.q1 - s.low };
                (long > 0.0).then_some(long)
            };
            Series {
                name: name.to_owned(),
                values,
                formulas,
                hidden: true,
                error_bars: Some(ErrorBars {
                    up,
                    lengths: all.iter().map(|s| s.as_ref().and_then(reach)).collect(),
                    column: if up { 7 } else { 6 },
                    color: whisker,
                }),
                ..Series::default()
            }
        };
        let mut lines = vec![hung("Lower whisker", false), hung("Upper whisker", true)];
        let dots = |name: String, values: Vec<Option<f64>>| Series {
            name,
            values,
            color: Some(color),
            point_colors: points.clone(),
            points_only: true,
            ..Series::default()
        };
        // A box without height cannot be seen: a point stands for it.
        let flat = |s: &Option<Spread>| s.as_ref().filter(|s| s.q1 == s.q3).map(|s| s.median);
        let flats: Vec<Option<f64>> = all.iter().map(flat).collect();
        if flats.iter().any(Option::is_some) {
            lines.push(dots("Without a box".into(), flats));
        }
        let most = all.iter().flatten().map(|s| s.outside.len()).max();
        for k in 0..most.unwrap_or(0) {
            let value = |s: &Option<Spread>| s.as_ref()?.outside.get(k).copied();
            lines.push(dots(
                format!("Beyond {}", k + 1),
                all.iter().map(value).collect(),
            ));
        }
        let category_axis = Self::axis(self.labels_on().0, false, true, None);
        let mut value_axis = self.values_axis(true, &format, locale);
        // The bars would draw the axis to zero, however far away that is, and
        // not every program leaves room for the whiskers. Here the length
        // from zero says nothing, so the axis has zero only if it is near.
        let range = high - low;
        if range > 0.0 && range.is_finite() {
            let near = |v: f64| if v.abs() <= range * 0.5 { 0.0 } else { v };
            let (low, high) = if low > 0.0 {
                (near(low), high)
            } else if high < 0.0 {
                (low, near(high))
            } else {
                (low, high)
            };
            let step = nice((high - low) / 5.0, &[1.0, 2.0, 2.5, 5.0]);
            let (a, b) = ((low / step).floor() * step, (high / step).ceil() * step);
            if a.abs().max(b.abs()) / step < 1e9 {
                value_axis.min = value_axis.min.or(Some(clean(a)));
                value_axis.max = value_axis.max.or(Some(clean(b)));
            }
        }
        let plot = |kind, series| Plot {
            kind,
            series,
            secondary: false,
            labels: None,
        };
        let plots = vec![
            plot(
                PlotKind::Bar {
                    horizontal: false,
                    grouping: drawn::Grouping::Stacked,
                    gap_width: self.gap_or(100.0),
                },
                bars,
            ),
            plot(
                PlotKind::Line {
                    grouping: drawn::Grouping::Standard,
                    smooth: false,
                    markers: false,
                },
                lines,
            ),
        ];
        self.made_chart(plots, source, (category_axis, value_axis), lang)
    }

    /// What such a chart shows, in the form of a chart whose numbers can be
    /// told one by one.
    pub(crate) fn told(&self, locale: &Locale) -> Option<Self> {
        match self.kind {
            ChartKind::Histogram => Some(self.as_columns(locale)),
            ChartKind::Pareto => {
                let mut plain = self.as_columns(locale);
                plain.series.truncate(1);
                Some(plain)
            }
            ChartKind::Waterfall => {
                let mut plain = self.clone();
                plain.kind = ChartKind::Column;
                let (steps, _) = self.steps();
                if let Some(s) = plain.series.first_mut() {
                    s.values = steps.iter().map(|s| s.value).collect();
                }
                Some(plain)
            }
            _ => None,
        }
    }

    /// What a box plot shows: the median of each label, then the middle half
    /// and the ends.
    pub(crate) fn told_boxes(&self, locale: &Locale) -> String {
        let none = ChartSeries::default();
        let spec = self.one().unwrap_or(&none);
        let shown: Vec<f64> = spec.samples.iter().flatten().flatten().copied().collect();
        // What lies between two values needs one more place than they have.
        let fine = 10f64.powi(places_for(shown.iter().copied()) as i32 + 1);
        let say = |v: f64| match &self.format {
            Some(f) => f.shown(v, locale),
            None => ValueFormat::Number(None).shown((v * fine).round() / fine, locale),
        };
        let one = |(name, list): (&String, &Vec<Option<f64>>)| {
            let s = Spread::of(list)?;
            Some(format!(
                "{}: Median {} ({} \u{2013} {}; {} \u{2013} {})",
                name.trim(),
                say(s.median),
                say(s.q1),
                say(s.q3),
                say(s.low),
                say(s.high)
            ))
        };
        let all: Vec<String> = self
            .names()
            .iter()
            .zip(&spec.samples)
            .filter_map(one)
            .collect();
        let name = match spec.name.trim() {
            "" => String::new(),
            name => format!("{name}. "),
        };
        format!("{name}{}.", all.join("; "))
    }
}
