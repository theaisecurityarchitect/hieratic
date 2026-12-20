//! Charts: what a document says about them, and the chart of the shared
//! layer that is made from it. A chart stays a chart in Word: its numbers
//! travel with the document in a small workbook and can be changed there.

use kheru_ooxml::chart as drawn;
use kheru_ooxml::color as ink;
use kheru_ooxml::drawing::Fill;
use kheru_ooxml::units::Emu;
use serde_json::{Map, Value, json};

use crate::decode::{Cx, Decode, Defs, decode_map, shorten, suggest};
use crate::format::{Decimal, Locale};
use crate::model::{Floating, FontName, ParProps, Theme, storable};
use crate::tree::TreeNode;
use crate::values::{Color, HAlign, Length, Size, Width};
use crate::{keyword, object};

/// The most values of one chart, all series together.
pub const MAX_VALUES: usize = 20_000;
/// The most characters of a title or of the name of a series or a label.
const MAX_NAME: usize = 255;
/// Larger numbers are no longer exact.
pub(crate) const LARGEST: f64 = 1e15;
/// The most characters of a description made from the numbers.
pub(crate) const MAX_ALT: usize = 2000;

keyword! {
    /// The form of a chart.
    pub enum ChartKind {
        /// Standing bars.
        Column = "column" | "columns",
        /// Lying bars, good for long names.
        Bar = "bar" | "bars",
        /// Lines.
        Line = "line" | "lines",
        /// Filled areas.
        Area = "area",
        /// A pie.
        Pie = "pie",
        /// A ring.
        Donut = "donut" | "doughnut" | "ring",
        /// Dots by two numbers.
        Scatter = "scatter",
        /// Circles by two numbers, with a third for their size.
        Bubble = "bubble",
        /// A net with one corner for each label.
        Radar = "radar" | "spider",
        /// Steps that lead from one total to the next.
        Waterfall = "waterfall",
        /// Stages that become fewer, the first at the top.
        Funnel = "funnel",
        /// How many of the values fall into each range.
        Histogram = "histogram",
        /// How the values of each label spread: the middle half as a box, and the ends.
        BoxPlot = "box_plot" | "boxplot" | "box",
        /// Columns from the largest to the smallest, with a line that adds them up.
        Pareto = "pareto",
        /// Parts that are made of parts, as rings: the first level inside.
        Sunburst = "sunburst",
        /// Parts that are made of parts, as rectangles.
        Treemap = "treemap",
    }
}

impl ChartKind {
    fn round(self) -> bool {
        matches!(self, Self::Pie | Self::Donut)
    }

    /// Whether it is made of other forms: see [`crate::spread`].
    pub(crate) fn is_made(self) -> bool {
        matches!(
            self,
            Self::Waterfall | Self::Funnel | Self::Histogram | Self::BoxPlot | Self::Pareto
        )
    }

    /// Whether it shows parts that are made of parts: see [`crate::tree`].
    pub(crate) fn is_tree(self) -> bool {
        matches!(self, Self::Sunburst | Self::Treemap)
    }

    /// Whether its bars lie, so that the labels stand at the side.
    fn lies(self) -> bool {
        matches!(self, Self::Bar | Self::Funnel)
    }

    fn by_points(self) -> bool {
        matches!(self, Self::Scatter | Self::Bubble)
    }

    /// Whether a value is shown by a length that starts at zero.
    fn begins_at_zero(self) -> bool {
        matches!(self, Self::Column | Self::Bar | Self::Area)
    }
}

keyword! {
    /// How the series of a chart share the space.
    pub enum Stacking {
        /// Next to each other.
        None = "none",
        /// On each other.
        Stacked = "stacked",
        /// On each other, as shares of 100 percent.
        Percent = "percent",
    }
}

keyword! {
    /// Where the names of the series stand.
    pub enum LegendPlace {
        /// At the bottom, or at the right of a pie, as soon as there is something to tell apart.
        Auto = "auto",
        /// Nowhere.
        None = "none",
        /// Above.
        Top = "top",
        /// Below.
        Bottom = "bottom",
        /// At the left.
        Left = "left",
        /// At the right.
        Right = "right",
    }
}

keyword! {
    /// The axis the values of a series are read from.
    pub enum ValueScale {
        /// The first one.
        Primary = "primary" | "first",
        /// One of its own, on the other side.
        Secondary = "secondary" | "second",
    }
}

keyword! {
    /// The form of a trend line.
    pub enum Trend {
        /// A straight line.
        Linear = "linear",
        /// Growth by the same factor.
        Exponential = "exponential",
        /// Growth that slows down.
        Logarithmic = "logarithmic",
        /// The mean of each value and the one before it.
        MovingAverage = "moving_average",
    }
}

keyword! {
    /// Where the number at a mark stands.
    pub enum LabelPlace {
        /// Where it can be read best.
        Auto = "auto",
        /// Beyond the end of a bar or the edge of a pie.
        Outside = "outside",
        /// Inside, at the end.
        Inside = "inside",
        /// In the middle.
        Center = "center" | "centre",
        /// Above a point.
        Above = "above" | "top",
        /// Below a point.
        Below = "below" | "bottom",
        /// To the left of a point.
        Left = "left",
        /// To the right of a point.
        Right = "right",
    }
}

impl LabelPlace {
    /// The name in the file, if marks of this kind can have it.
    fn name(self, kind: ChartKind, stacked: bool) -> Option<&'static str> {
        use ChartKind as K;
        Some(match (self, kind) {
            (Self::Outside, K::Column | K::Bar) if !stacked => "outEnd",
            (Self::Outside, K::Pie) => "outEnd",
            (Self::Inside, K::Column | K::Bar | K::Pie) => "inEnd",
            (Self::Center, K::Column | K::Bar | K::Pie | K::Line | K::Scatter | K::Bubble) => "ctr",
            (Self::Above, K::Line | K::Scatter | K::Bubble) => "t",
            (Self::Below, K::Line | K::Scatter | K::Bubble) => "b",
            (Self::Left, K::Line | K::Scatter | K::Bubble) => "l",
            (Self::Right, K::Line | K::Scatter | K::Bubble) => "r",
            // On stacked bars the middle is the only place that never
            // meets the next part.
            (Self::Auto, K::Column | K::Bar) => {
                if stacked {
                    "ctr"
                } else {
                    "outEnd"
                }
            }
            (Self::Auto, K::Pie) => "outEnd",
            (Self::Auto, K::Line) => "t",
            (Self::Auto, K::Scatter | K::Bubble) => "r",
            _ => return None,
        })
    }
}

/// How numbers are written: in words, as in placeholders (`number:1`,
/// `percent`, `currency:EUR`), or as a number format of Word and Excel.
#[derive(Debug, Clone, PartialEq)]
pub enum ValueFormat {
    /// A number, with this many decimal places.
    Number(Option<u32>),
    /// A share, 0.25 as 25 %.
    Percent(Option<u32>),
    /// An amount of money in this currency.
    Currency(String, Option<u32>),
    /// A number format, as Word and Excel write it.
    Code(String),
}

impl ValueFormat {
    fn parse(s: &str) -> Result<Self, (String, Option<String>)> {
        const WAYS: &str = "write \"number:1\", \"percent\", \"currency:EUR\", or a number format of Excel such as \"#,##0.0\"";
        let t = s.trim();
        let mut parts = t.split(':');
        let name = parts.next().unwrap_or_default().trim().to_ascii_lowercase();
        let args: Vec<&str> = parts.map(str::trim).collect();
        let places = |arg: Option<&&str>| -> Result<Option<u32>, (String, Option<String>)> {
            match arg {
                None => Ok(None),
                Some(a) => match a.parse::<u32>() {
                    Ok(n) if n <= 10 => Ok(Some(n)),
                    _ => Err((
                        format!("\"{}\" is not a count of decimal places", shorten(a)),
                        Some("write a whole number from 0 to 10, as in \"number:1\"".into()),
                    )),
                },
            }
        };
        let too_many = || {
            Err((
                format!("\"{}\" says too much", shorten(s)),
                Some(WAYS.to_owned()),
            ))
        };
        match name.as_str() {
            "number" if args.len() <= 1 => Ok(Self::Number(places(args.first())?)),
            "percent" if args.len() <= 1 => Ok(Self::Percent(places(args.first())?)),
            "currency" if args.len() <= 2 => {
                let code = args.first().copied().unwrap_or_default();
                if !Locale::is_currency(code) {
                    return Err((
                        "a currency needs its code".into(),
                        Some("write \"currency:EUR\"".into()),
                    ));
                }
                Ok(Self::Currency(code.to_owned(), places(args.get(1))?))
            }
            "number" | "percent" | "currency" => too_many(),
            _ if is_number_code(t) => Ok(Self::Code(t.to_owned())),
            _ => Err((
                format!("\"{}\" is not a way to write numbers", shorten(s)),
                suggest(&name, &["number", "percent", "currency"]).or(Some(WAYS.to_owned())),
            )),
        }
    }

    /// The number format of Word and Excel. `places` is used where none
    /// are given; without it numbers are written as they are.
    pub(crate) fn code(&self, locale: &Locale, places: Option<u32>) -> String {
        let digits = |n: u32| {
            if n == 0 {
                String::from("#,##0")
            } else {
                format!("#,##0.{}", "0".repeat(n as usize))
            }
        };
        // What the language puts around a number: taken from a number
        // written out.
        let around = |shown: String, digits: String| -> String {
            let (before, after) = shown.split_once('1').unwrap_or(("", ""));
            let quoted = |s: &str| {
                if s.is_empty() {
                    String::new()
                } else {
                    format!("\"{s}\"")
                }
            };
            format!("{}{digits}{}", quoted(before), quoted(after))
        };
        match self {
            Self::Number(given) => given.or(places).map_or("General".into(), digits),
            Self::Percent(given) => {
                let n = given.or(places).unwrap_or(0);
                let whole = if n == 0 {
                    String::from("0")
                } else {
                    format!("0.{}", "0".repeat(n as usize))
                };
                let gap = locale
                    .percent(Decimal::from_int(1), 0)
                    .is_ok_and(|s| s.contains('\u{a0}'));
                // The sign itself must not be quoted: it makes the share
                // a percentage.
                if gap {
                    format!("{whole}\"\u{a0}\"%")
                } else {
                    format!("{whole}%")
                }
            }
            Self::Currency(code, given) => {
                let n = given.or(places).unwrap_or_else(|| {
                    let shown = locale.currency(Decimal::from_int(0), code, None);
                    let zeros = shown.chars().filter(|c| *c == '0').count();
                    u32::try_from(zeros.saturating_sub(1)).unwrap_or(2)
                });
                around(
                    locale.currency(Decimal::from_int(1), code, Some(0)),
                    digits(n),
                )
            }
            Self::Code(code) => code.clone(),
        }
    }

    /// A value as text, for the description.
    pub(crate) fn shown(&self, v: f64, locale: &Locale) -> String {
        let Ok(d) = Decimal::from_f64(v) else {
            return v.to_string();
        };
        match self {
            Self::Number(Some(n)) => locale.number(d, *n),
            Self::Percent(n) => locale
                .percent(d, n.unwrap_or(0))
                .unwrap_or_else(|_| v.to_string()),
            Self::Currency(code, n) => locale.currency(d, code, *n),
            Self::Number(None) | Self::Code(_) => locale.number_auto(d, 6),
        }
    }
}

/// A number of a chart as text, as its number format of Excel writes it as
/// far as that is understood.
pub(crate) fn shown(v: f64, code: Option<&str>, locale: &Locale) -> String {
    let code = code.unwrap_or("General");
    // The places behind the sign in front of them, as in `0.00`.
    let first = code.split(';').next().unwrap_or(code);
    let places = first.split_once('.').map_or(0, |(_, rest)| {
        rest.chars().take_while(|c| matches!(c, '0' | '#')).count() as u32
    });
    let format = if first.contains('%') {
        ValueFormat::Percent(Some(places.min(10)))
    } else if first.contains('0') {
        ValueFormat::Number(Some(places.min(10)))
    } else {
        ValueFormat::Number(None)
    };
    format.shown(v, locale)
}

impl Decode for ValueFormat {
    fn decode(v: &Value, cx: &mut Cx) -> Option<Self> {
        let Value::String(s) = v else {
            cx.expected("a way to write numbers, such as \"number:1\"", v);
            return None;
        };
        match Self::parse(s) {
            Ok(f) => Some(f),
            Err((message, hint)) => {
                cx.error(message, hint);
                None
            }
        }
    }

    fn schema(_: &mut Defs) -> Value {
        json!({
            "description": "How numbers are written: \"number:1\" (with one decimal place), \"percent\", \"currency:EUR\", or a number format of Excel such as \"#,##0.0\".",
            "type": "string"
        })
    }
}

/// Whether this is a number format as Word and Excel write it: places for
/// digits, with words only in quotes or brackets.
fn is_number_code(s: &str) -> bool {
    if s.eq_ignore_ascii_case("general") {
        return true;
    }
    if s.is_empty() || s.chars().count() > 64 || s.chars().any(char::is_control) || !storable(s) {
        return false;
    }
    // Every section without its words, in which only signs that stand for
    // something are left.
    let mut sections = vec![String::new()];
    let mut conditions = 0;
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        let Some(section) = sections.last_mut() else {
            return false;
        };
        match c {
            '"' => {
                if !chars.any(|c| c == '"') {
                    return false;
                }
            }
            '\\' | '_' | '*' => {
                if chars.next().is_none() {
                    return false;
                }
            }
            '[' => {
                // A colour, a condition, or a currency.
                let mut inside = String::new();
                loop {
                    match chars.next() {
                        None | Some('[') => return false,
                        Some(']') => break,
                        Some(c) => inside.push(c),
                    }
                }
                let word = inside.to_ascii_lowercase();
                let colour = [
                    "black", "blue", "cyan", "green", "magenta", "red", "white", "yellow",
                ]
                .contains(&word.as_str());
                let currency = word.strip_prefix('$').is_some_and(|c| !c.is_empty());
                let condition = ["<=", ">=", "<>", "<", ">", "="]
                    .iter()
                    .find_map(|sign| word.strip_prefix(sign))
                    .is_some_and(|n| {
                        n.parse::<f64>().is_ok_and(f64::is_finite)
                            && n.chars()
                                .all(|c| c.is_ascii_digit() || matches!(c, '.' | '-'))
                    });
                conditions += usize::from(condition);
                if !(colour || currency || condition) {
                    return false;
                }
            }
            ';' => sections.push(String::new()),
            '0' | '#' | '?' | 'E' | '1'..='9' | '.' | ',' | '%' | '+' | '-' | '/' => {
                section.push(c);
            }
            ' ' | '\u{a0}' | '(' | ')' | '$' | '€' | '£' | '¥' | '°' => {}
            _ => return false,
        }
    }
    let place = |c: char| matches!(c, '0' | '#' | '?');
    let sound = |s: &String| {
        let (number, power) = match s.split_once('E') {
            Some((n, p)) => (n, Some(p)),
            None => (s.as_str(), None),
        };
        // A power has a sign and places, such as "E+00".
        let power = power.is_none_or(|p| {
            p.strip_prefix(['+', '-'])
                .is_some_and(|d| !d.is_empty() && d.chars().all(place))
        });
        // A fraction has places on both sides, or a number below.
        let fraction = match number.split_once('/') {
            None => true,
            Some((above, below)) => {
                !number.contains('.')
                    && above.ends_with(place)
                    && !below.is_empty()
                    && (below.chars().all(place) || below.chars().all(|c| c.is_ascii_digit()))
            }
        };
        power && fraction && number.matches('.').count() <= 1
    };
    sections.len() <= 4
        && conditions <= 2
        && sections.iter().any(|s| s.contains(place))
        && sections.iter().all(sound)
}

object! {
    /// What stands at the marks of a chart.
    pub struct MarkLabels {
        /// Whether the value is shown. It is, unless the share is.
        pub value: Option<bool>,
        /// Whether the label the value belongs to is shown.
        pub category: bool,
        /// For a pie or a ring: whether the share of the whole is shown.
        pub percent: bool,
        /// Where it stands: "outside", "inside" or "center" for bars and pies; "above", "below", "left", "right" or "center" for lines and dots.
        pub position: LabelPlace,
        /// How the numbers are written.
        pub format: Option<ValueFormat>,
    }
}

keyword! {
    /// The pattern of a line in a chart.
    pub enum LinePattern {
        /// An unbroken line.
        Solid = "solid",
        /// Dots.
        Dotted = "dotted",
        /// Dashes.
        Dashed = "dashed",
        /// Dashes and dots in turn.
        DashDotted = "dash_dotted" | "dot_dash",
    }
}

impl LinePattern {
    /// Its name in the file.
    fn name(self) -> &'static str {
        match self {
            Self::Solid => "solid",
            Self::Dotted => "sysDot",
            Self::Dashed => "dash",
            Self::DashDotted => "dashDot",
        }
    }
}

/// The names along the axis of a chart, as an array.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Names(pub Vec<String>);

impl Decode for Names {
    fn decode(v: &Value, cx: &mut Cx) -> Option<Self> {
        Vec::<String>::decode(v, cx).map(Self)
    }

    fn schema(_: &mut Defs) -> Value {
        json!({ "type": "array", "items": { "type": ["string", "number"] } })
    }
}

/// `labels` of a series: what stands at its marks.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SeriesLabels(pub Labels);

impl Decode for SeriesLabels {
    fn decode(v: &Value, cx: &mut Cx) -> Option<Self> {
        if v.is_array() {
            cx.error_hint(
                "the labels belong to the chart, not to a series",
                "write them as \"labels\" of the chart",
            );
            return None;
        }
        Labels::decode(v, cx).map(Self)
    }

    fn schema(defs: &mut Defs) -> Value {
        json!({ "anyOf": [{ "type": "boolean" }, MarkLabels::schema(defs)] })
    }
}

/// `labels` of a chart: the names along its axis, as an array, or what
/// stands at its marks.
#[derive(Debug, Clone, PartialEq, Default)]
pub enum Labels {
    /// Not given.
    #[default]
    Unset,
    /// What the numbers belong to.
    Names(Vec<String>),
    /// Nothing at the marks.
    Off,
    /// This at the marks.
    Marks(MarkLabels),
}

impl Decode for Labels {
    fn decode(v: &Value, cx: &mut Cx) -> Option<Self> {
        match v {
            Value::Null => Some(Self::Unset),
            Value::Array(_) => Vec::<String>::decode(v, cx).map(Self::Names),
            Value::Bool(false) => Some(Self::Off),
            Value::Bool(true) => Some(Self::Marks(MarkLabels::default())),
            Value::Object(_) => MarkLabels::decode(v, cx).map(Self::Marks),
            _ => {
                cx.expected("the labels as an array, or true", v);
                None
            }
        }
    }

    fn schema(defs: &mut Defs) -> Value {
        json!({ "anyOf": [
            { "type": "array", "items": { "type": ["string", "number"] } },
            { "type": "boolean" },
            MarkLabels::schema(defs)
        ] })
    }
}

object! {
    /// One series of numbers.
    pub struct ChartSeries {
        /// The name, shown in the legend.
        pub name: String,
        /// The numbers, one for each label; `null` where there is none. For dots and circles the second number of each.
        pub values: Vec<Option<f64>>,
        /// For "box_plot", in place of `values`: one list of measured numbers for each label.
        pub samples: Vec<Vec<Option<f64>>>,
        /// For "scatter" and "bubble": the dots, each as [x, y] or, for a bubble, [x, y, size].
        pub points: Vec<Vec<f64>>,
        /// For "scatter" and "bubble", in place of `points`: the first number of each dot, next to `values`.
        pub x: Vec<Option<f64>>,
        /// For "bubble", in place of `points`: the sizes, next to `x` and `values`.
        pub sizes: Vec<Option<f64>>,
        /// The colour. By default the accent colours of the theme in their order.
        pub color: Option<Color>,
        /// Colours of single marks in their order; `null` keeps that of the series.
        pub colors: Vec<Option<Color>>,
        /// Another form than the chart: "column", "line" and "area" go together.
        pub kind: Option<ChartKind>,
        /// "secondary" reads the values from an axis of their own on the other side.
        pub axis: ValueScale,
        /// The pattern of a line: "solid", "dotted", "dashed" or "dash_dotted".
        pub dash: Option<LinePattern>,
        /// What stands at the marks of this series: `true`, `false` or an object.
        pub labels: SeriesLabels,
        /// A trend line: "linear", "exponential", "logarithmic" or "moving_average".
        pub trendline: Option<Trend>,
    }
}

object! {
    /// An axis of a chart.
    pub struct ChartAxis {
        /// What the axis shows.
        pub title: Option<String>,
        /// Where the axis begins.
        pub min: Option<f64>,
        /// Where the axis ends.
        pub max: Option<f64>,
        /// The distance between two numbers.
        pub step: Option<f64>,
        /// How the numbers are written.
        pub format: Option<ValueFormat>,
        /// Whether lines run across the chart. By default at the values only.
        pub grid: Option<bool>,
        /// The same as `grid`.
        pub gridlines: Option<bool>,
        /// A scale on which each step multiplies by this number, 2 to 1000.
        pub log: Option<f64>,
        /// Whether the axis runs the other way.
        pub reversed: bool,
        /// Whether the axis is left out.
        pub hidden: bool,
    }
}

object! {
    /// A chart. It stays a chart in Word, with its numbers in it.
    pub struct Chart {
        /// The form: "column", "bar", "line", "area", "pie", "donut", "scatter", "bubble", "radar", "waterfall", "funnel", "histogram", "box_plot", "pareto", "sunburst" or "treemap".
        pub kind: ChartKind,
        /// A title inside the chart. A caption is better given by a figure around it.
        pub title: Option<String>,
        /// What the numbers belong to: months, products, parts. All series share them. `true` or an object instead says what stands at the marks; the names are then given as `categories`.
        pub labels: Labels,
        /// The same as `labels` as an array.
        pub categories: Option<Names>,
        /// The numbers. All forms but "sunburst" and "treemap" have them.
        pub series: Vec<ChartSeries>,
        /// For "sunburst" and "treemap": the parts, each with a `name` and a `value`, or with `children`.
        pub tree: Vec<TreeNode>,
        /// Whether columns, bars, lines or areas of several series stand on each other.
        pub stacked: bool,
        /// The same in more words: "none", "stacked" or "percent" for shares of 100 percent.
        pub stacking: Option<Stacking>,
        /// The axis of the numbers.
        pub value_axis: Option<ChartAxis>,
        /// The axis of the labels; for dots and circles that of their first number.
        pub label_axis: Option<ChartAxis>,
        /// The axis that lies: that of the labels, but of the numbers in a "bar" chart.
        pub x_axis: Option<ChartAxis>,
        /// The axis that stands: that of the numbers, but of the labels in a "bar" chart.
        pub y_axis: Option<ChartAxis>,
        /// The axis of series with "axis": "secondary".
        pub y2_axis: Option<ChartAxis>,
        /// Where the names of the series stand. By default below as soon as there is more than one, and at the right of a pie.
        pub legend: LegendPlace,
        /// Whether the numbers stand at their marks.
        pub show_values: bool,
        /// How numbers are written: "number:1", "percent", "currency:EUR", or a number format of Excel.
        pub format: Option<ValueFormat>,
        /// For "waterfall": the labels that are totals. Their value can be `null`: it is worked out.
        pub totals: Vec<String>,
        /// For "histogram": how many ranges there are, 1 to 100.
        pub bins: Option<u32>,
        /// For "histogram": how wide each range is, in place of `bins`.
        pub bin_width: Option<f64>,
        /// Colours for the series or slices, in their order. In a waterfall those of what is added, what is taken away, and totals.
        pub colors: Vec<Color>,
        /// Whether lines are curved.
        pub smooth: bool,
        /// Whether points have marks. By default if there are at most 12.
        pub markers: Option<bool>,
        /// For "scatter": whether the dots are joined by a line.
        pub lines: bool,
        /// The gap between groups of bars, in percent of a bar's width, 0 to 500.
        pub gap: Option<f64>,
        /// The hole of a ring in percent, 10 to 90.
        pub hole: Option<f64>,
        /// Whether a radar chart is filled.
        pub filled: bool,
        /// The font of the text in the chart. By default that of the theme.
        pub font: Option<FontName>,
        /// The size of the text in the chart, 9pt by default.
        pub size: Option<Size>,
        /// The colour of the text in the chart.
        pub color: Option<Color>,
        /// The width: a length, or a share of the width available such as "50%". All of it by default.
        pub width: Option<Width>,
        /// The height with everything around the plot, 6cm by default. A share is one of the width available.
        pub height: Option<Width>,
        /// A description for those who cannot see it. By default all its numbers.
        pub alt: Option<String>,
        /// For a chart that stands as a block: where it stands if it is narrower than the space.
        pub align: Option<HAlign>,
        /// For a chart that stands as a block: the space above.
        pub above: Option<Size>,
        /// For a chart that stands as a block: the space below.
        pub below: Option<Size>,
    }
    flatten(place: Floating)
    required()
}

/// Reads a `chart` element. As a block it also gives the properties of
/// the paragraph that holds it.
pub(crate) fn decode_chart(
    map: &Map<String, Value>,
    cx: &mut Cx,
    block: bool,
) -> Option<(Chart, ParProps)> {
    let before = cx.problem_count();
    let mut chart: Chart = decode_map(map, cx, &["type"]);
    let given = [
        chart.align.is_some(),
        chart.above.is_some(),
        chart.below.is_some(),
    ];
    chart.place.check("chart", block, given, cx);
    if cx.problem_count() > before {
        return None;
    }
    let marks: usize = chart.series.iter().map(ChartSeries::len).sum();
    let marks = marks.saturating_add(crate::tree::count(&chart.tree));
    if !cx.count_elements(marks.saturating_add(20)) {
        return None;
    }
    chart.check(cx);
    if cx.problem_count() > before {
        return None;
    }
    // What the shared layer still finds wrong.
    if !chart.kind.is_tree()
        && let Err(e) = chart.build(&Theme::default(), None).check()
    {
        cx.error(format!("the chart cannot be drawn: {e}"), None);
        return None;
    }
    let par = chart.place.paragraph(chart.align, chart.above, chart.below);
    Some((chart, par))
}

/// Reports a problem with a property.
pub(crate) fn wrong(cx: &mut Cx, key: &str, message: impl Into<String>, hint: Option<&str>) {
    cx.key(key, |cx| cx.error(message, hint.map(str::to_owned)));
}

/// Checks a title or a name.
pub(crate) fn check_name(cx: &mut Cx, text: &str) {
    if text.chars().count() > MAX_NAME || text.chars().any(char::is_control) || !storable(text) {
        cx.error(
            format!("this has at most {MAX_NAME} characters, on one line"),
            None,
        );
    }
}

fn check_number(cx: &mut Cx, v: f64) {
    if v.abs() > LARGEST {
        cx.error_hint(
            "the number is too large to be exact in a chart",
            "give it in thousands or millions, and say so in the title of the axis",
        );
    }
}

impl ChartSeries {
    fn len(&self) -> usize {
        self.values
            .len()
            .max(self.points.len())
            .max(self.x.len())
            .max(self.sizes.len())
            .max(self.colors.len())
            .max(self.samples.iter().map(Vec::len).sum())
            .max(self.samples.len())
    }
}

impl MarkLabels {
    fn check(&self, kind: ChartKind, stacked: bool, cx: &mut Cx) {
        if self.percent && !kind.round() {
            wrong(
                cx,
                "percent",
                "only the parts of a pie or a ring are shares of a whole",
                Some("write the values as shares and set \"format\": \"percent\""),
            );
        }
        if self.percent && self.value == Some(true) {
            wrong(
                cx,
                "percent",
                "a mark shows the value or its share, not both",
                Some("remove \"value\""),
            );
        }
        if self.position != LabelPlace::Auto && self.position.name(kind, stacked).is_none() {
            wrong(
                cx,
                "position",
                format!(
                    "marks of this form have no place \"{}\"",
                    self.position.word()
                ),
                Some(match kind {
                    ChartKind::Column | ChartKind::Bar if stacked => "use \"center\" or \"inside\"",
                    ChartKind::Column | ChartKind::Bar | ChartKind::Pie => {
                        "use \"outside\", \"inside\" or \"center\""
                    }
                    ChartKind::Line | ChartKind::Scatter | ChartKind::Bubble => {
                        "use \"above\", \"below\", \"left\", \"right\" or \"center\""
                    }
                    _ => "remove \"position\"",
                }),
            );
        }
    }
}

impl ChartAxis {
    /// Checks an axis. `numbers` tells whether it has numbers on it.
    pub(crate) fn check(&self, numbers: bool, lowest: Option<f64>, cx: &mut Cx) {
        if let Some(t) = &self.title {
            cx.key("title", |cx| check_name(cx, t));
        }
        if self.hidden && self.title.as_ref().is_some_and(|t| !t.trim().is_empty()) {
            wrong(
                cx,
                "title",
                "an axis that is left out shows no title",
                Some("remove \"title\" or \"hidden\""),
            );
        }
        if self.grid.is_some() && self.gridlines.is_some() {
            wrong(
                cx,
                "gridlines",
                "this is the same as \"grid\"",
                Some("remove one of them"),
            );
        }
        if !numbers {
            for (key, given) in [
                ("min", self.min.is_some()),
                ("max", self.max.is_some()),
                ("step", self.step.is_some()),
                ("log", self.log.is_some()),
                ("format", self.format.is_some()),
            ] {
                if given {
                    wrong(
                        cx,
                        key,
                        "this axis has names on it, not numbers",
                        Some("set it on the axis of the values"),
                    );
                }
            }
            return;
        }
        for (key, v) in [("min", self.min), ("max", self.max), ("step", self.step)] {
            if let Some(v) = v {
                cx.key(key, |cx| check_number(cx, v));
            }
        }
        if let (Some(a), Some(b)) = (self.min, self.max)
            && a >= b
        {
            wrong(cx, "min", "an axis begins below its end", None);
        }
        if self.step.is_some_and(|s| s <= 0.0) {
            wrong(cx, "step", "a step is larger than zero", None);
        }
        if let Some(base) = self.log {
            if !(2.0..=1000.0).contains(&base) {
                wrong(
                    cx,
                    "log",
                    "each step multiplies by a number from 2 to 1000",
                    Some("write 10"),
                );
            }
            let low = [self.min, self.max].iter().flatten().any(|m| *m <= 0.0)
                || lowest.is_some_and(|m| m <= 0.0);
            if low {
                wrong(
                    cx,
                    "log",
                    "a scale that multiplies has no place for zero and numbers below it",
                    Some("remove \"log\""),
                );
            }
        }
    }
}

/// The smallest and the largest of some numbers.
fn ends(values: impl Iterator<Item = f64>) -> Option<(f64, f64)> {
    values.fold(None, |found, v| {
        Some(found.map_or((v, v), |(a, b): (f64, f64)| (a.min(v), b.max(v))))
    })
}

impl Chart {
    /// The names of the labels, if the chart has some.
    pub(crate) fn names(&self) -> &[String] {
        match (&self.categories, &self.labels) {
            (Some(Names(names)), _) | (None, Labels::Names(names)) => names,
            _ => &[],
        }
    }

    fn stacking(&self) -> Stacking {
        self.stacking.unwrap_or(if self.stacked {
            Stacking::Stacked
        } else {
            Stacking::None
        })
    }

    /// The axis of the values and the key it was given under.
    pub(crate) fn values_on(&self) -> (Option<&ChartAxis>, &'static str) {
        let (other, key) = if self.kind.lies() {
            (&self.x_axis, "x_axis")
        } else {
            (&self.y_axis, "y_axis")
        };
        match &self.value_axis {
            Some(a) => (Some(a), "value_axis"),
            None => (other.as_ref(), key),
        }
    }

    /// The axis of the labels and the key it was given under.
    pub(crate) fn labels_on(&self) -> (Option<&ChartAxis>, &'static str) {
        let (other, key) = if self.kind.lies() {
            (&self.y_axis, "y_axis")
        } else {
            (&self.x_axis, "x_axis")
        };
        match &self.label_axis {
            Some(a) => (Some(a), "label_axis"),
            None => (other.as_ref(), key),
        }
    }

    /// The form a series is drawn in.
    fn kind_of(&self, s: &ChartSeries) -> ChartKind {
        s.kind.unwrap_or(self.kind)
    }

    /// Whether the marks of a series stand on those of another. A line
    /// over stacked columns is not stacked itself.
    fn stacks(&self, kind: ChartKind) -> bool {
        self.stacking() != Stacking::None && (kind == self.kind || kind != ChartKind::Line)
    }

    /// The values read from one of the two axes.
    fn on_scale(&self, scale: ValueScale) -> impl Iterator<Item = f64> {
        self.series
            .iter()
            .filter(move |s| s.axis == scale)
            .flat_map(|s| s.values.iter().copied().flatten())
    }

    /// Checks what the document says, and puts `points` into the form of
    /// `x`, `values` and `sizes`.
    fn check(&mut self, cx: &mut Cx) {
        let kind = self.kind;
        // What belongs to other forms would be passed over without a word.
        let column = matches!(kind, ChartKind::Column | ChartKind::Bar)
            || self
                .series
                .iter()
                .any(|s| s.kind == Some(ChartKind::Column));
        let lines = matches!(kind, ChartKind::Line | ChartKind::Scatter)
            || self.series.iter().any(|s| s.kind == Some(ChartKind::Line));
        for (key, given, fits, whose) in [
            ("totals", !self.totals.is_empty(), false, "a \"waterfall\""),
            ("bins", self.bins.is_some(), false, "a \"histogram\""),
            (
                "bin_width",
                self.bin_width.is_some(),
                false,
                "a \"histogram\"",
            ),
            ("gap", self.gap.is_some(), column, "columns and bars"),
            (
                "hole",
                self.hole.is_some(),
                kind == ChartKind::Donut,
                "a \"donut\"",
            ),
            (
                "filled",
                self.filled,
                kind == ChartKind::Radar,
                "a \"radar\" chart",
            ),
            ("smooth", self.smooth, lines, "lines"),
            (
                "lines",
                self.lines,
                kind == ChartKind::Scatter,
                "a \"scatter\" chart",
            ),
            (
                "markers",
                self.markers.is_some(),
                lines && kind != ChartKind::Scatter
                    || kind == ChartKind::Radar && !self.filled
                    || kind == ChartKind::Scatter && self.lines,
                "lines",
            ),
        ] {
            if given && !fits && !kind.is_made() && !kind.is_tree() {
                wrong(
                    cx,
                    key,
                    format!("this belongs to {whose}"),
                    Some("remove it"),
                );
            }
        }
        if self.gap.is_some_and(|g| !(0.0..=500.0).contains(&g)) {
            wrong(
                cx,
                "gap",
                "a gap is a number of percent from 0 to 500",
                None,
            );
        }
        if self.hole.is_some_and(|h| !(10.0..=90.0).contains(&h)) {
            wrong(
                cx,
                "hole",
                "a hole is a number of percent from 10 to 90",
                None,
            );
        }
        if kind.is_tree() {
            self.check_looks(cx);
            self.check_tree(cx);
            return;
        }
        if !self.tree.is_empty() {
            wrong(
                cx,
                "tree",
                "this belongs to a \"sunburst\" or a \"treemap\"",
                Some("give the numbers in \"series\""),
            );
        }
        if kind.is_made() {
            self.check_looks(cx);
            self.check_made(cx);
            return;
        }
        if self.stacked && self.stacking == Some(Stacking::None) {
            wrong(
                cx,
                "stacking",
                "this contradicts \"stacked\"",
                Some("remove one of them"),
            );
        }
        if self.stacking() != Stacking::None
            && !matches!(
                kind,
                ChartKind::Column | ChartKind::Bar | ChartKind::Area | ChartKind::Line
            )
        {
            let key = if self.stacking.is_some() {
                "stacking"
            } else {
                "stacked"
            };
            wrong(
                cx,
                key,
                "only columns, bars, areas and lines stand on each other",
                Some("remove it"),
            );
        }
        self.check_looks(cx);
        self.check_series(cx);
        self.check_axes(cx);
        for (marks, kind, path) in [(&self.labels, kind, None)]
            .into_iter()
            .chain(
                self.series
                    .iter()
                    .enumerate()
                    .map(|(i, s)| (&s.labels.0, self.kind_of(s), Some(i))),
            )
            .collect::<Vec<_>>()
        {
            if let Labels::Marks(m) = marks {
                let stacked = self.stacks(kind);
                let look = |cx: &mut Cx| cx.key("labels", |cx| m.check(kind, stacked, cx));
                match path {
                    None => look(cx),
                    Some(i) => cx.key("series", |cx| cx.index(i, look)),
                }
            }
        }
    }

    /// Checks one of the forms that are made of others.
    fn check_made(&self, cx: &mut Cx) {
        if self.too_many(cx) {
            return;
        }
        if self.categories.is_some() && matches!(self.labels, Labels::Names(_)) {
            wrong(
                cx,
                "categories",
                "this is the same as \"labels\"",
                Some("remove one of them"),
            );
            return;
        }
        let key = if self.categories.is_some() {
            "categories"
        } else {
            "labels"
        };
        for (i, name) in self.names().iter().enumerate() {
            cx.key(key, |cx| cx.index(i, |cx| check_name(cx, name)));
        }
        for (i, s) in self.series.iter().enumerate() {
            cx.key("series", |cx| {
                cx.index(i, |cx| {
                    cx.key("name", |cx| check_name(cx, &s.name));
                    let lists = s.samples.iter().flatten();
                    for v in s.values.iter().chain(lists).flatten() {
                        if v.abs() > LARGEST {
                            check_number(cx, *v);
                            return;
                        }
                    }
                });
            });
        }
        self.check_spread(cx);
    }

    /// Checks the size, the title and the description.
    fn check_looks(&self, cx: &mut Cx) {
        if let Some(t) = &self.title {
            cx.key("title", |cx| check_name(cx, t));
        }
        if self
            .alt
            .as_ref()
            .is_some_and(|a| a.chars().count() > MAX_ALT)
        {
            wrong(
                cx,
                "alt",
                format!("a description has at most {MAX_ALT} characters"),
                None,
            );
        }
        if let Some(size) = self.size
            && !(4.0..=72.0).contains(&size.0.0)
        {
            wrong(
                cx,
                "size",
                "text in a chart has a size from 4pt to 72pt",
                None,
            );
        }
        for (key, side) in [("width", self.width), ("height", self.height)] {
            let fine = match side {
                None => true,
                Some(Width::Fixed(l)) => l.0 >= 36.0,
                Some(Width::Ratio(r)) => r >= 0.05,
                Some(Width::Auto | Width::Fraction(_)) => false,
            };
            if !fine {
                wrong(
                    cx,
                    key,
                    format!(
                        "the {key} of a chart is a length of at least half an inch, or a share such as \"50%\""
                    ),
                    None,
                );
            }
        }
    }

    /// Reports a chart without series, or with more than fits.
    fn too_many(&self, cx: &mut Cx) -> bool {
        let total: usize = self.series.iter().map(ChartSeries::len).sum();
        if self.series.is_empty() {
            wrong(
                cx,
                "series",
                "a chart needs at least one series of numbers",
                None,
            );
            return true;
        }
        if self.series.len() > drawn::MAX_SERIES
            || total > MAX_VALUES
            || self.names().len() > drawn::MAX_POINTS
            || self.series.iter().any(|s| s.len() > drawn::MAX_POINTS)
        {
            wrong(
                cx,
                "series",
                format!(
                    "a chart holds at most {} series, {} labels and {MAX_VALUES} values",
                    drawn::MAX_SERIES,
                    drawn::MAX_POINTS
                ),
                Some("show less at once, or put the numbers into a table"),
            );
            return true;
        }
        false
    }

    fn check_series(&mut self, cx: &mut Cx) {
        let kind = self.kind;
        if self.too_many(cx) {
            return;
        }
        if self.categories.is_some() && matches!(self.labels, Labels::Names(_)) {
            wrong(
                cx,
                "categories",
                "this is the same as \"labels\"",
                Some("remove one of them"),
            );
            return;
        }
        let key = if self.categories.is_some() {
            "categories"
        } else {
            "labels"
        };
        let names = self.names();
        if kind.by_points() {
            if !names.is_empty() {
                wrong(
                    cx,
                    key,
                    "dots and circles have no labels; their first number says where they stand",
                    Some("remove them"),
                );
            }
        } else if names.is_empty() {
            wrong(
                cx,
                key,
                "a chart needs labels, one for each value",
                Some("write them as an array, such as [\"Q1\", \"Q2\"]"),
            );
            return;
        }
        for (i, name) in names.iter().enumerate() {
            cx.key(key, |cx| cx.index(i, |cx| check_name(cx, name)));
        }
        let count = names.len();
        let several = self.series.len() > 1;
        let legend = several && self.legend != LegendPlace::None;
        if kind == ChartKind::Pie && several {
            wrong(
                cx,
                "series",
                "a pie shows one series",
                Some("use columns or a \"donut\" to compare several"),
            );
        }
        let stacking = self.stacking();
        let (lines, filled) = (self.lines, self.filled);
        let (second, first) = (
            self.series.iter().any(|s| s.axis == ValueScale::Secondary),
            self.series.iter().any(|s| s.axis == ValueScale::Primary),
        );
        if second && !first {
            wrong(
                cx,
                "series",
                "every series uses the second axis",
                Some("leave at least one on the first"),
            );
        }
        let combines =
            |k: ChartKind| matches!(k, ChartKind::Column | ChartKind::Line | ChartKind::Area);
        for (i, s) in self.series.iter_mut().enumerate() {
            cx.key("series", |cx| {
                cx.index(i, |cx| {
                    cx.key("name", |cx| {
                        check_name(cx, &s.name);
                        if legend && s.name.trim().is_empty() {
                            cx.error_hint(
                                "several series need names to tell them apart",
                                "give the series a \"name\", or set \"legend\": \"none\"",
                            );
                        }
                    });
                    let form = s.kind.unwrap_or(kind);
                    if form != kind && !(combines(form) && combines(kind)) {
                        wrong(
                            cx,
                            "kind",
                            "only columns, lines and areas go together in one chart",
                            None,
                        );
                    }
                    if s.axis == ValueScale::Secondary && !combines(kind) {
                        wrong(
                            cx,
                            "axis",
                            "only charts of columns, lines and areas have a second axis",
                            None,
                        );
                    }
                    if s.dash.is_some()
                        && !(form == ChartKind::Line
                            || form == ChartKind::Scatter && lines
                            || form == ChartKind::Radar && !filled)
                    {
                        wrong(
                            cx,
                            "dash",
                            "this belongs to lines, and this chart draws none",
                            Some("remove it"),
                        );
                    }
                    if s.color.is_some() && form.round() {
                        wrong(
                            cx,
                            "color",
                            "every part of a pie or a ring has a colour of its own",
                            Some("write \"colors\", one for each value"),
                        );
                    }
                    if s.trendline.is_some()
                        && (stacking != Stacking::None
                            || form.round()
                            || form == ChartKind::Radar)
                    {
                        wrong(
                            cx,
                            "trendline",
                            "a trend line belongs to series that stand on their own, not to pies, radar charts or stacked series",
                            None,
                        );
                    }
                    if kind.by_points() {
                        s.take_points(kind, cx);
                    } else {
                        for (key, given) in [
                            ("samples", !s.samples.is_empty()),
                            ("points", !s.points.is_empty()),
                            ("x", !s.x.is_empty()),
                            ("sizes", !s.sizes.is_empty()),
                        ] {
                            if given {
                                wrong(
                                    cx,
                                    key,
                                    "this belongs to dots and circles",
                                    Some("give one number for each label in \"values\""),
                                );
                            }
                        }
                        if s.values.len() != count {
                            wrong(
                                cx,
                                "values",
                                format!(
                                    "there are {count} labels but {} values",
                                    s.values.len()
                                ),
                                Some("give one number for each label, and null where there is none"),
                            );
                        }
                    }
                    if s.colors.len() > s.values.len() {
                        wrong(cx, "colors", "there are more colours than values", None);
                    }
                    let numbers = [("x", &s.x), ("values", &s.values), ("sizes", &s.sizes)];
                    for (key, list) in numbers {
                        for (n, v) in list.iter().enumerate() {
                            if let Some(v) = v
                                && v.abs() > LARGEST
                            {
                                cx.key(key, |cx| cx.index(n, |cx| check_number(cx, *v)));
                            }
                        }
                    }
                    let values = || s.values.iter().copied().flatten();
                    if values().next().is_none() && !s.values.is_empty() {
                        wrong(cx, "values", "a series needs at least one number", None);
                    }
                    if form.round() {
                        if values().any(|v| v < 0.0) {
                            wrong(cx, "values", "a part of a whole is never below zero", None);
                        } else if values().all(|v| v == 0.0) {
                            wrong(cx, "values", "a whole is larger than zero", None);
                        }
                    }
                    if s.trendline == Some(Trend::Exponential) && values().any(|v| v <= 0.0) {
                        wrong(
                            cx,
                            "trendline",
                            "an exponential trend needs values above zero",
                            None,
                        );
                    }
                });
            });
        }
    }

    /// Reports an axis that is given twice.
    pub(crate) fn check_twice(&self, cx: &mut Cx) {
        for (key, one, other) in [
            (
                if self.kind.lies() { "x_axis" } else { "y_axis" },
                &self.value_axis,
                if self.kind.lies() {
                    &self.x_axis
                } else {
                    &self.y_axis
                },
            ),
            (
                if self.kind.lies() { "y_axis" } else { "x_axis" },
                &self.label_axis,
                if self.kind.lies() {
                    &self.y_axis
                } else {
                    &self.x_axis
                },
            ),
        ] {
            if one.is_some() && other.is_some() {
                wrong(
                    cx,
                    key,
                    "this axis is given twice, also by what it shows (\"value_axis\" or \"label_axis\")",
                    Some("remove one of them"),
                );
            }
        }
    }

    fn check_axes(&self, cx: &mut Cx) {
        self.check_twice(cx);
        if self.kind.round() {
            for (key, axis) in [
                ("value_axis", &self.value_axis),
                ("label_axis", &self.label_axis),
                ("x_axis", &self.x_axis),
                ("y_axis", &self.y_axis),
                ("y2_axis", &self.y2_axis),
            ] {
                if axis.is_some() {
                    wrong(cx, key, "a pie or a ring has no axes", Some("remove it"));
                }
            }
            return;
        }
        let low = |scale| ends(self.on_scale(scale)).map(|(low, _)| low);
        if let (Some(axis), key) = self.values_on() {
            cx.key(key, |cx| axis.check(true, low(ValueScale::Primary), cx));
        }
        if let (Some(axis), key) = self.labels_on() {
            let first = ends(
                self.series
                    .iter()
                    .flat_map(|s| s.x.iter().copied().flatten()),
            );
            cx.key(key, |cx| {
                axis.check(self.kind.by_points(), first.map(|(low, _)| low), cx);
            });
        }
        if let Some(axis) = &self.y2_axis {
            if self.series.iter().all(|s| s.axis == ValueScale::Primary) {
                wrong(
                    cx,
                    "y2_axis",
                    "no series uses the second axis",
                    Some("set \"axis\": \"secondary\" on a series"),
                );
            }
            cx.key("y2_axis", |cx| {
                axis.check(true, low(ValueScale::Secondary), cx);
            });
        }
    }

    /// An axis for the file.
    pub(crate) fn axis(
        given: Option<&ChartAxis>,
        grid: bool,
        line: bool,
        number_format: Option<String>,
    ) -> drawn::Axis {
        let none = ChartAxis::default();
        let a = given.unwrap_or(&none);
        drawn::Axis {
            title: a.title.clone().filter(|t| !t.trim().is_empty()),
            min: a.min,
            max: a.max,
            major_unit: a.step,
            number_format,
            gridlines: a.grid.or(a.gridlines).unwrap_or(grid),
            hidden: a.hidden,
            reversed: a.reversed,
            log_base: a.log,
            line,
        }
    }

    /// The decimal places of the numbers on an axis whose author does not
    /// say: none where the axis is long enough for whole steps.
    fn axis_places(
        axis: &ChartAxis,
        shown: Option<(f64, f64)>,
        format: &ValueFormat,
    ) -> Option<u32> {
        if let Some(step) = axis.step {
            let step = if matches!(format, ValueFormat::Percent(_)) {
                step * 100.0
            } else {
                step
            };
            return Some(places_of(step));
        }
        let (low, high) = shown?;
        let length = axis.max.unwrap_or(high) - axis.min.unwrap_or(low);
        match format {
            ValueFormat::Percent(_) => Some(if length >= 0.05 { 0 } else { 1 }),
            _ => (length >= 100.0).then_some(0),
        }
    }

    /// The chart for the file and the workbook with its numbers, which the
    /// chart names by the relationship `data`.
    pub(crate) fn write(
        &self,
        theme: &Theme,
        lang: Option<&str>,
        data: &str,
    ) -> Result<(String, Vec<u8>), String> {
        let chart = self.build(theme, lang);
        let (mut xml, workbook) = chart.to_parts(data).map_err(|e| e.to_string())?;
        if self.kind.lies() && chart.category_axis.reversed {
            // The names run from top to bottom. The axis of the values
            // stays below: at the last name, not at the first.
            const FIRST: &str = "<c:crosses val=\"autoZero\"/>";
            if let Some(axis) = xml.find("<c:valAx>")
                && let Some(at) = xml[axis..].find(FIRST)
            {
                let at = axis + at;
                xml.replace_range(at..at + FIRST.len(), "<c:crosses val=\"max\"/>");
            }
        }
        Ok((xml, workbook))
    }

    /// The chart for the file, in the colours of `theme` and the language
    /// `lang`.
    pub(crate) fn build(&self, theme: &Theme, lang: Option<&str>) -> drawn::Chart {
        let locale = crate::data::locale_of_lang(lang.unwrap_or("en"));
        if self.kind.is_made() {
            return self.build_spread(theme, lang, &locale);
        }
        let plain = ValueFormat::Number(None);
        let kind = self.kind;
        let stacking = self.stacking();
        let grouping = |k: ChartKind| match stacking {
            _ if !self.stacks(k) => drawn::Grouping::Standard,
            Stacking::None => drawn::Grouping::Standard,
            Stacking::Stacked => drawn::Grouping::Stacked,
            Stacking::Percent => drawn::Grouping::PercentStacked,
        };
        let longest = self
            .series
            .iter()
            .map(|s| s.values.len())
            .max()
            .unwrap_or(0);
        let markers = self.markers.unwrap_or(longest <= 12);
        let form = |k: ChartKind| match k {
            // Those that are made of others do not come here.
            ChartKind::Sunburst
            | ChartKind::Treemap
            | ChartKind::Waterfall
            | ChartKind::Funnel
            | ChartKind::Histogram
            | ChartKind::BoxPlot
            | ChartKind::Pareto
            | ChartKind::Column
            | ChartKind::Bar => drawn::PlotKind::Bar {
                horizontal: k == ChartKind::Bar,
                grouping: grouping(k),
                gap_width: self.gap.unwrap_or(60.0).clamp(0.0, 500.0).round() as u16,
            },
            ChartKind::Line => drawn::PlotKind::Line {
                grouping: grouping(k),
                smooth: self.smooth,
                markers,
            },
            ChartKind::Area => drawn::PlotKind::Area {
                grouping: grouping(k),
            },
            ChartKind::Pie => drawn::PlotKind::Pie,
            ChartKind::Donut => drawn::PlotKind::Doughnut {
                hole: self.hole.unwrap_or(60.0).clamp(10.0, 90.0).round() as u8,
            },
            ChartKind::Scatter => drawn::PlotKind::Scatter {
                lines: self.lines,
                smooth: self.smooth,
                markers: !self.lines || markers,
            },
            ChartKind::Bubble => drawn::PlotKind::Bubble,
            ChartKind::Radar => drawn::PlotKind::Radar {
                filled: self.filled,
                markers,
            },
        };

        let style = self.style(lang);
        // The colour of a mark: of the one mark, of its series, or the
        // next of the palette.
        let mark = |series: usize, point: usize| -> [u8; 3] {
            let s = &self.series[series];
            let at = if kind.round() { point } else { series };
            let own = s.colors.get(point).copied().flatten();
            let whole = s.color.filter(|_| !kind.round());
            match own.or(whole).filter(|c| *c != Color::Auto) {
                Some(c) => rgb(c, theme),
                None => crate::tree::on_paper(&style.palette[at % style.palette.len()], theme),
            }
        };

        let labels = |index: usize, s: &ChartSeries| -> Option<drawn::DataLabels> {
            let given = match (&s.labels.0, &self.labels) {
                (Labels::Off, _) => return None,
                (Labels::Marks(m), _) | (_, Labels::Marks(m)) => m.clone(),
                _ if self.show_values => MarkLabels::default(),
                _ => return None,
            };
            let k = self.kind_of(s);
            let value = given.value.unwrap_or(!given.percent);
            let own_scale = match s.axis {
                ValueScale::Primary => self.format.as_ref(),
                ValueScale::Secondary => self.y2_axis.as_ref().and_then(|a| a.format.as_ref()),
            };
            let format = match &given.format {
                Some(f) => f.clone(),
                None if given.percent => ValueFormat::Percent(None),
                None => own_scale.unwrap_or(&plain).clone(),
            };
            let code = format.code(
                &locale,
                match &format {
                    ValueFormat::Number(None) => {
                        Some(places_for(s.values.iter().copied().flatten()))
                    }
                    _ => None,
                },
            );
            let position = given
                .position
                .name(k, self.stacks(k))
                .or_else(|| LabelPlace::Auto.name(k, self.stacks(k)));
            // Text on a mark is light or dark, whichever reads better on
            // the colours it stands on.
            let on_mark = match position {
                Some("inEnd") => true,
                Some("ctr") => matches!(k, ChartKind::Column | ChartKind::Bar | ChartKind::Pie),
                None => k == ChartKind::Donut,
                _ => false,
            };
            let text = on_mark.then(|| {
                let shown = if kind.round() {
                    s.values.len().min(48)
                } else {
                    1
                };
                let worst = |text: [u8; 3]| {
                    (0..shown.max(1))
                        .map(|p| kheru_ooxml::color::contrast(text, mark(index, p)))
                        .fold(f64::INFINITY, f64::min)
                };
                let (light, dark) = ([255, 255, 255], [0, 0, 0]);
                let [r, g, b] = if worst(light) >= worst(dark) {
                    light
                } else {
                    dark
                };
                kheru_ooxml::text::RunProps::colored(kheru_ooxml::color::Color::rgb(r, g, b))
            });
            Some(drawn::DataLabels {
                value,
                category: given.category,
                percent: given.percent,
                series_name: false,
                position,
                number_format: Some(code),
                text,
            })
        };

        // Series of another form or on the other axis are plots of their
        // own.
        let mut plots: Vec<(ChartKind, drawn::Plot)> = Vec::new();
        for (i, s) in self.series.iter().enumerate() {
            let k = self.kind_of(s);
            let secondary = s.axis == ValueScale::Secondary;
            let series = drawn::Series {
                name: self.name_of(s),
                values: s.values.clone(),
                x_values: s.x.clone(),
                sizes: s.sizes.clone(),
                color: s.color.and_then(paint),
                point_colors: s.colors.iter().map(|c| c.and_then(paint)).collect(),
                line_width: None,
                dash: s.dash.map(LinePattern::name),
                labels: labels(i, s),
                trendline: s.trendline.map(|t| match t {
                    Trend::Linear => "linear",
                    Trend::Exponential => "exp",
                    Trend::Logarithmic => "log",
                    Trend::MovingAverage => "movingAvg",
                }),
                ..drawn::Series::default()
            };
            match plots
                .iter_mut()
                .find(|(other, p)| *other == k && p.secondary == secondary)
            {
                Some((_, p)) => p.series.push(series),
                None => plots.push((
                    k,
                    drawn::Plot {
                        kind: form(k),
                        series: vec![series],
                        secondary,
                        labels: None,
                    },
                )),
            }
        }
        // Areas lie behind columns, and both behind lines.
        plots.sort_by_key(|(k, _)| match k {
            ChartKind::Area => 0,
            ChartKind::Column | ChartKind::Bar => 1,
            _ => 2,
        });

        // The axes of the values.
        let none = ChartAxis::default();
        let values_axis = |given: Option<&ChartAxis>, scale: ValueScale, grid: bool| {
            let a = given.unwrap_or(&none);
            let from_zero = self
                .series
                .iter()
                .any(|s| s.axis == scale && self.kind_of(s).begins_at_zero());
            let shown = ends(self.on_scale(scale)).map(|(low, high)| {
                if from_zero {
                    (low.min(0.0), high.max(0.0))
                } else {
                    (low, high)
                }
            });
            let percent = stacking == Stacking::Percent
                && self
                    .series
                    .iter()
                    .any(|s| s.axis == scale && self.stacks(self.kind_of(s)));
            let chosen = match scale {
                ValueScale::Primary if !percent => self.format.as_ref(),
                _ => None,
            };
            let code = match a.format.as_ref().or(chosen) {
                Some(f) => Some(f.code(&locale, Self::axis_places(a, shown, f))),
                None if percent => Some(ValueFormat::Percent(None).code(&locale, None)),
                None => Some(plain.code(&locale, Self::axis_places(a, shown, &plain))),
            };
            let mut axis = Self::axis(given, grid, false, code);
            // Columns, bars and areas show a value by their length, so
            // they begin at zero unless the author says otherwise.
            if from_zero
                && axis.log_base.is_none()
                && !percent
                && let Some((low, high)) = shown
            {
                if low >= 0.0 && axis.min.is_none() && axis.max.is_none_or(|m| m > 0.0) {
                    axis.min = Some(0.0);
                } else if high <= 0.0 && axis.max.is_none() && axis.min.is_none_or(|m| m < 0.0) {
                    axis.max = Some(0.0);
                }
            }
            axis
        };
        let names_on = self.labels_on().0;
        let category_axis = if kind.by_points() {
            let a = names_on.unwrap_or(&none);
            let shown = ends(
                self.series
                    .iter()
                    .flat_map(|s| s.x.iter().copied().flatten()),
            );
            let f = a.format.as_ref().unwrap_or(&plain);
            let code = f.code(&locale, Self::axis_places(a, shown, f));
            Self::axis(names_on, true, true, Some(code))
        } else {
            let mut axis = Self::axis(names_on, false, true, None);
            // The first name of lying bars stands at the top, where
            // reading begins. The file counts from below.
            axis.reversed ^= kind == ChartKind::Bar;
            axis
        };

        let legend = match self.legend {
            LegendPlace::None => None,
            LegendPlace::Top => Some("t"),
            LegendPlace::Bottom => Some("b"),
            LegendPlace::Left => Some("l"),
            LegendPlace::Right => Some("r"),
            LegendPlace::Auto => {
                let named = matches!(&self.labels, Labels::Marks(m) if m.category);
                if kind.round() {
                    (!named).then_some("r")
                } else {
                    (self.series.len() > 1).then_some("b")
                }
            }
        };
        drawn::Chart {
            title: self.title.clone().filter(|t| !t.trim().is_empty()),
            categories: self.names().to_vec(),
            plots: plots.into_iter().map(|(_, p)| p).collect(),
            legend: legend.map(|position| drawn::Legend {
                position,
                overlay: false,
            }),
            category_axis,
            value_axis: values_axis(self.values_on().0, ValueScale::Primary, true),
            secondary_axis: values_axis(self.y2_axis.as_ref(), ValueScale::Secondary, false),
            source: Vec::new(),
            plot_area: None,
            style,
        }
    }

    /// The name of a series for the file. One that has none stands alone,
    /// and is named by what the chart shows.
    fn name_of(&self, s: &ChartSeries) -> String {
        let axis = self.values_on().0.and_then(|a| a.title.as_ref());
        [Some(&s.name), self.title.as_ref(), axis]
            .into_iter()
            .flatten()
            .find(|t| !t.trim().is_empty())
            .cloned()
            .unwrap_or_else(|| "Values".into())
    }

    /// The look of the text, the lines and the marks.
    pub(crate) fn style(&self, lang: Option<&str>) -> drawn::ChartStyle {
        let mut style = drawn::ChartStyle::default();
        let size = (self.size.map_or(9.0, |s| s.0.0) * 100.0).round() as i32;
        style.text.size = Some(size);
        style.text.lang = lang.map(str::to_owned);
        // Word takes the font of the theme by itself; Pages would take
        // Times, and then misjudge the room for the bars.
        let font = self.font.as_ref().map_or("+mn-lt", |f| f.0.as_str());
        style.text.latin = Some(font.to_owned());
        style.title.size = Some(size * 13 / 10);
        if let Some(c) = self.color.and_then(paint) {
            style.text.fill = Some(Fill::Solid(c));
            style.title.fill = Some(Fill::Solid(c));
        }
        style.line_width = Emu(22_225);
        let own: Vec<ink::Color> = self.colors.iter().copied().filter_map(paint).collect();
        if own.is_empty() {
            // The six colours of the theme, then the same darker and
            // lighter, so that eighteen can be told apart.
            let six = style.palette.clone();
            style.palette.extend(six.iter().map(|c| c.darker(0.4)));
            style.palette.extend(six.iter().map(|c| c.lighter(0.5)));
        } else {
            style.palette = own;
        }
        style
    }

    /// The width and the height in points, where `avail` is the width
    /// there is and `most` the height of the page.
    pub(crate) fn extent(&self, avail: f64, most: f64) -> (f64, f64) {
        let side = |w: Option<Width>, default: f64| match w {
            Some(Width::Fixed(l)) => l.0,
            Some(Width::Ratio(r)) => avail * r,
            _ => default,
        };
        let w = side(self.width, avail).clamp(36.0, 1584.0);
        // Rings need the height; their names stand along the rays.
        let usual = match self.kind {
            ChartKind::Sunburst => 100.0,
            _ => 60.0,
        };
        let h = side(self.height, Length::mm(usual).0).clamp(36.0, most.clamp(36.0, 1584.0));
        (w, h)
    }

    /// What the chart shows, for those who cannot see it: the text of the
    /// author, or all its numbers.
    pub(crate) fn description(&self, lang: Option<&str>) -> String {
        if let Some(alt) = self.alt.as_ref().filter(|a| !a.trim().is_empty()) {
            return alt.clone();
        }
        let locale = crate::data::locale_of_lang(lang.unwrap_or("en"));
        let plain = ValueFormat::Number(None);
        if let Some(told) = self.told(&locale) {
            return told.description(lang);
        }
        let mut out = String::new();
        if let Some(t) = self.title.as_ref().filter(|t| !t.trim().is_empty()) {
            out.push_str(t.trim());
            out.push_str(". ");
        }
        if self.kind.is_tree() {
            out.push_str(&self.told_tree(&locale));
            return out.chars().take(MAX_ALT).collect();
        }
        if self.kind == ChartKind::BoxPlot {
            out.push_str(&self.told_boxes(&locale));
            return out.chars().take(MAX_ALT).collect();
        }
        for s in &self.series {
            let format = match s.axis {
                ValueScale::Primary => self
                    .format
                    .as_ref()
                    .or(self.values_on().0.and_then(|a| a.format.as_ref())),
                ValueScale::Secondary => self.y2_axis.as_ref().and_then(|a| a.format.as_ref()),
            }
            .unwrap_or(&plain);
            if !s.name.trim().is_empty() {
                out.push_str(s.name.trim());
                out.push_str(": ");
            }
            let mut first = true;
            for (i, v) in s.values.iter().enumerate() {
                let Some(v) = v else { continue };
                if !first {
                    out.push_str("; ");
                }
                first = false;
                let name = self.names().get(i);
                if let Some(name) = name {
                    out.push_str(name.trim());
                    out.push(' ');
                } else if let Some(Some(x)) = s.x.get(i) {
                    out.push_str(&plain.shown(*x, &locale));
                    out.push_str(" / ");
                }
                out.push_str(&format.shown(*v, &locale));
                if let Some(Some(size)) = s.sizes.get(i) {
                    out.push_str(" / ");
                    out.push_str(&plain.shown(*size, &locale));
                }
                if out.len() > MAX_ALT && out.chars().count() > MAX_ALT {
                    let cut: String = out.chars().take(MAX_ALT - 1).collect();
                    return format!("{}\u{2026}", cut.trim_end());
                }
            }
            out.push_str(". ");
        }
        out.trim_end().to_owned()
    }
}

impl ChartSeries {
    /// Puts the dots of a series into the form of the file.
    fn take_points(&mut self, kind: ChartKind, cx: &mut Cx) {
        let bubble = kind == ChartKind::Bubble;
        let wanted = if bubble { 3 } else { 2 };
        let shape = if bubble { "[x, y, size]" } else { "[x, y]" };
        if self.points.is_empty() {
            if self.values.is_empty() {
                wrong(
                    cx,
                    "points",
                    format!("the series needs \"points\", each as {shape}"),
                    None,
                );
                return;
            }
            if self.x.len() != self.values.len() {
                wrong(
                    cx,
                    "x",
                    "there must be one \"x\" for each of the \"values\"",
                    None,
                );
            }
            if bubble && self.sizes.len() != self.values.len() {
                wrong(
                    cx,
                    "sizes",
                    "there must be one size for each of the \"values\"",
                    None,
                );
            }
            if !bubble && !self.sizes.is_empty() {
                wrong(cx, "sizes", "only circles (\"bubble\") have sizes", None);
            }
        } else {
            if !(self.values.is_empty() && self.x.is_empty() && self.sizes.is_empty()) {
                wrong(
                    cx,
                    "points",
                    "the dots are given twice, also by \"x\", \"values\" or \"sizes\"",
                    Some("remove one of them"),
                );
                return;
            }
            for (i, p) in self.points.iter().enumerate() {
                if p.len() != wanted {
                    cx.key("points", |cx| {
                        cx.index(i, |cx| {
                            cx.error(format!("a point is written as {shape}"), None);
                        });
                    });
                    return;
                }
            }
            let column = |at: usize| -> Vec<Option<f64>> {
                self.points.iter().map(|p| p.get(at).copied()).collect()
            };
            let (x, y) = (column(0), column(1));
            let sizes = if bubble { column(2) } else { Vec::new() };
            (self.x, self.values, self.sizes) = (x, y, sizes);
            self.points = Vec::new();
        }
        // A dot that lacks a number is not drawn; Word makes numbers up
        // if all of them lack one.
        let whole = (0..self.values.len()).any(|i| {
            let there = |list: &[Option<f64>]| list.get(i).is_some_and(Option::is_some);
            there(&self.x) && there(&self.values) && (!bubble || there(&self.sizes))
        });
        if !whole && self.x.len() == self.values.len() {
            wrong(
                cx,
                "values",
                "none of the dots has all its numbers",
                Some("give \"x\" and \"values\" for at least one of them"),
            );
        }
        if self.sizes.iter().flatten().any(|s| *s <= 0.0) {
            wrong(cx, "sizes", "a size is larger than zero", None);
        }
    }
}

/// The decimal places a number is written with, at most 10.
fn places_of(v: f64) -> u32 {
    let text = format!("{:.10}", v.abs());
    let (_, after) = text.split_once('.').unwrap_or((&text, ""));
    after.trim_end_matches('0').len() as u32
}

/// The decimal places that show all of some numbers: two at most, or where
/// all are below one four, and more if the smallest would look like zero.
pub(crate) fn places_for(values: impl Iterator<Item = f64> + Clone) -> u32 {
    let most = if values.clone().any(|v| v.abs() >= 1.0) {
        2
    } else {
        let smallest = values
            .clone()
            .map(f64::abs)
            .filter(|v| *v > 0.0)
            .fold(1.0, f64::min);
        ((1.0 - smallest.log10().floor()) as u32).clamp(4, 10)
    };
    values.map(places_of).max().unwrap_or(0).min(most)
}

/// A colour for the file; `auto` leaves the choice to the palette.
pub(crate) fn paint(c: Color) -> Option<ink::Color> {
    use ink::SchemeColor as S;
    Some(match c {
        Color::Auto => return None,
        Color::Rgb(r, g, b) => ink::Color::rgb(r, g, b),
        Color::Theme(i) => ink::Color::scheme(match i {
            0 => S::Tx1,
            1 => S::Bg1,
            2 => S::Tx2,
            3 => S::Bg2,
            4..=9 => S::Accent(i - 3),
            10 => S::Hlink,
            _ => S::FolHlink,
        }),
    })
}

/// A colour as red, green and blue.
pub(crate) fn rgb(c: Color, theme: &Theme) -> [u8; 3] {
    match c {
        Color::Rgb(r, g, b) => [r, g, b],
        Color::Theme(i) => match theme.color(i) {
            Color::Rgb(r, g, b) => [r, g, b],
            _ => [0, 0, 0],
        },
        Color::Auto => [0, 0, 0],
    }
}
