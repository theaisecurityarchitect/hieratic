//! Numbers that count something of one's own, and texts that are remembered
//! for headers and footers.

use serde_json::{Map, Value};

use crate::decode::{Cx, decode_map};
use crate::model::{Inl, Inline, Label, StyleKind, TextProps, Within, in_margin, is_name_char};
use crate::numbering::Pattern;
use crate::{keyword, object};

/// How many levels a number of one's own has.
pub const LEVELS: u8 = 6;

/// The longest text that is remembered.
const LONGEST: usize = 500;

object! {
    /// Counts something of your own, such as exhibits, and shows the number.
    pub struct Counter {
        /// What is counted. "figure", "table" and "equation" are the counters of these elements, and a kind of figure is that of its figures.
        pub name: String,
        /// By how much it counts on before it is shown. With 0 it only shows the number.
        pub step: u32 = 1,
        /// The number it gets instead of counting on.
        pub set: Option<u32>,
        /// Which level of the number is counted, 1 to 6. Deeper levels start anew.
        pub level: u8 = 1,
        /// The numbering pattern, such as "1", "A.1" or "'Exhibit' 1". What stands between two apostrophes does not count.
        pub numbering: Option<String>,
        /// How many levels of headings the number is counted within: it begins anew with each of these headings, whose number stands before it.
        pub within: Option<Within>,
        /// Whether it only counts and shows nothing.
        pub hidden: bool,
        /// Whether the number at the end of the document is shown, as in "1 of 7". It does not count then.
        pub total: bool,
        /// A name by which the number can be referred to.
        pub label: Option<Label>,
        /// The word in front of the number in references.
        pub supplement: Option<String>,
    }
    flatten(props: TextProps)
    required(name)
}

impl Counter {
    /// The pattern of the number.
    pub fn pattern(&self) -> Option<Pattern> {
        Pattern::parse(self.numbering.as_deref().unwrap_or("1")).ok()
    }

    /// Whether it counts, and does not only show a number.
    pub fn counts(&self) -> bool {
        !self.total && (self.step > 0 || self.set.is_some())
    }

    pub(crate) fn read(map: &Map<String, Value>, cx: &mut Cx) -> Option<Self> {
        let before = cx.problem_count();
        let c: Self = decode_map(map, cx, &["type"]);
        if cx.problem_count() > before {
            return None;
        }
        if cx.in_shape || cx.in_note || in_margin(cx) {
            cx.error_hint(
                "a counter stands in the text of the document",
                "Word counts through the text alone; a \"mark\" in the text can bring the number into a header",
            );
            return None;
        }
        check_name(&c.name, cx);
        cx.key("name", |cx| {
            let hint = match c.name.as_str() {
                "page" | "pages" => {
                    "\"page_number\" shows the number of the page, \"page_count\" how many there are, and \"number_start\" of the page sets it"
                }
                "heading" | "footnote" | "endnote" => {
                    "Word counts these itself: \"start\" in \"footnotes\" and \"endnotes\" sets the first number, and a \"ref\" or a \"running_heading\" shows that of a heading"
                }
                _ => return,
            };
            cx.error_hint(format!("\"{}\" is not counted this way", c.name), hint);
        });
        if !(1..=LEVELS).contains(&c.level) {
            cx.key("level", |cx| {
                cx.error("the level of a counter is from 1 to 6", None);
            });
        }
        if c.set.is_some_and(|n| n > 32_767) || c.step > 32_767 {
            cx.error(
                "a counter is set to 32767 at most, and counts on by no more",
                None,
            );
        }
        if c.total && (c.set.is_some() || c.label.is_some() || c.hidden) {
            cx.error_hint(
                "a total neither counts nor has a label",
                "remove \"set\", \"hidden\" and \"label\"",
            );
        }
        if let Some(pattern) = &c.numbering {
            cx.key("numbering", |cx| match Pattern::parse(pattern) {
                Err(problem) => cx.error_hint(
                    problem,
                    "write a pattern such as \"1\", \"A.1\" or \"'Exhibit' 1\"",
                ),
                Ok(p) => {
                    for level in 0..usize::from(c.level.clamp(1, LEVELS)) {
                        crate::model::fixed_number(p.counter(level), cx);
                    }
                }
            });
        }
        // How far the file has counted is known only when it is put together.
        if cx.in_change && (c.total || c.level > 1 || c.step > 1) {
            cx.error_hint(
                "a counter in a file that is changed counts on by one, or shows the number",
                "leave out \"total\" and \"level\", and write no \"step\" beyond 1; \"set\" gives it a number",
            );
        }
        (cx.problem_count() == before).then_some(c)
    }
}

/// Word names a style after it, and a sequence.
fn check_name(name: &str, cx: &mut Cx) {
    let fine = (1..=30).contains(&name.chars().count())
        && name.chars().next().is_some_and(char::is_alphabetic)
        && name.chars().all(|c| is_name_char(c) || c == '-');
    if !fine {
        cx.key("name", |cx| {
            cx.error_hint(
                "this is not a name for something that is counted or remembered",
                "write a letter, then up to 29 letters, digits, \"_\" or \"-\"",
            );
        });
    }
}

object! {
    /// Remembers a text at its place, without showing it, so that headers and footers can show the one of their page with "running".
    pub struct Mark {
        /// What the text is remembered as.
        pub name: String,
        /// The text. It may hold counters.
        pub text: Inline,
    }
    required(name, text)
}

impl Mark {
    pub(crate) fn read(map: &Map<String, Value>, cx: &mut Cx) -> Option<Self> {
        let before = cx.problem_count();
        if cx.in_shape || cx.in_note || in_margin(cx) {
            cx.error_hint(
                "a mark stands in the text of the document",
                "put it into the text beside this place; \"running\" shows it in headers and footers",
            );
            return None;
        }
        let m: Self = decode_map(map, cx, &["type"]);
        if cx.problem_count() > before {
            return None;
        }
        check_name(&m.name, cx);
        cx.key("text", |cx| {
            if !words_only(&m.text.0) {
                cx.error_hint(
                    "a mark remembers words and counters only",
                    "leave out links, notes, pictures and the like",
                );
            } else if cx.in_change && holds_counter(&m.text.0) {
                cx.error_hint(
                    "a mark that goes into an existing file remembers words only",
                    "how far the file has counted is known only when it is put together; write the number as text",
                );
            } else if m.text.plain().trim().is_empty() && !holds_counter(&m.text.0) {
                cx.error_hint("a mark needs a text", "write what the header is to show");
            } else if m.text.plain().chars().count() > LONGEST {
                cx.error(format!("a mark has at most {LONGEST} characters"), None);
            }
        });
        if cx.problem_count() > before {
            return None;
        }
        cx.mark_names.insert(m.name.clone());
        Some(m)
    }
}

/// What headings of a level are remembered as.
pub(crate) fn heading_mark(level: u8) -> String {
    format!("heading-{level}")
}

impl Mark {
    /// Remembers a heading for the headers of the pages after it.
    pub(crate) fn of_heading(level: u8, words: &str, cx: &mut Cx) -> Self {
        let name = heading_mark(level);
        cx.mark_names.insert(name.clone());
        Self {
            name,
            text: Inline(vec![Inl::Text(
                words.trim().chars().take(LONGEST).collect(),
            )]),
        }
    }
}

/// The levels of headings that a header shows the last one before its page
/// of, as far as the document has such headings.
pub(crate) fn levels_before(document: &Map<String, Value>) -> std::collections::BTreeSet<u8> {
    let (mut wanted, mut there) = (std::collections::BTreeSet::new(), [false; 10]);
    let mut stack: Vec<&Value> = document.values().collect();
    while let Some(v) = stack.pop() {
        match v {
            Value::Array(list) => stack.extend(list),
            Value::Object(map) => {
                let level = map.get("level").map_or(Some(1), Value::as_u64);
                let level = level.filter(|l| (1..=9).contains(l)).unwrap_or(1) as u8;
                match map.get("type").and_then(Value::as_str) {
                    Some("heading") => there[usize::from(level)] = true,
                    Some("running_heading" | "running-heading")
                        if map.get("pick").and_then(Value::as_str) == Some("before") =>
                    {
                        wanted.insert(level);
                    }
                    _ => {}
                }
                stack.extend(map.values());
            }
            _ => {}
        }
    }
    wanted.retain(|l| there[usize::from(*l)]);
    wanted
}

fn words_only(items: &[Inl]) -> bool {
    items.iter().all(|item| match item {
        Inl::Text(_) | Inl::Linebreak | Inl::Tab | Inl::Counter(_) => true,
        Inl::Span(s) => words_only(&s.text.0),
        _ => false,
    })
}

fn holds_counter(items: &[Inl]) -> bool {
    let mut found = Vec::new();
    counters(items, &mut found);
    !found.is_empty()
}

/// The counters in a line of text and in the marks in it, in their order.
pub(crate) fn counters<'d>(items: &'d [Inl], out: &mut Vec<&'d Counter>) {
    for item in items {
        match item {
            Inl::Counter(c) => out.push(c),
            Inl::Mark(m) => counters(&m.text.0, out),
            Inl::Span(s) => counters(&s.text.0, out),
            Inl::Link(l) => counters(&l.text.0, out),
            Inl::Comment(c) => counters(&c.text.0, out),
            _ => {}
        }
    }
}

keyword! {
    /// Which mark a header shows.
    pub enum RunningPick {
        /// The first on the page, or else the last one before it.
        First = "first",
        /// The last one up to the end of the page.
        Last = "last",
        /// The last one before the page.
        Before = "before",
    }
}

object! {
    /// The text of a "mark", for headers and footers. Word finds it page by page.
    pub struct Running {
        /// The name of the marks.
        pub name: String,
        /// Which mark: the "first" on the page or else the last before it, the "last" up to the end of the page, or the last one "before" the page.
        pub pick: RunningPick = RunningPick::First,
        /// Text before it, shown only if there is a mark.
        pub prefix: Option<String>,
    }
    flatten(props: TextProps)
    required(name)
}

impl Running {
    pub(crate) fn read(map: &Map<String, Value>, cx: &mut Cx) -> Option<Self> {
        let before = cx.problem_count();
        let r: Self = decode_map(map, cx, &["type"]);
        if cx.problem_count() > before {
            return None;
        }
        if !in_margin(cx) {
            cx.error_hint(
                "\"running\" stands in a header or a footer",
                "in the text, write what it is to say",
            );
            return None;
        }
        check_name(&r.name, cx);
        if let Some(prefix) = &r.prefix
            && (prefix.chars().count() > 100
                || prefix
                    .chars()
                    .any(|c| c.is_control() || matches!(c, '"' | '\\' | '“' | '”' | '„')))
        {
            cx.key("prefix", |cx| {
                cx.error_hint(
                    "the text before a mark has at most 100 characters, without quotation marks and backslashes",
                    "write what else is to stand there beside the element",
                );
            });
        }
        if cx.problem_count() > before {
            return None;
        }
        let path = cx.pointer();
        cx.running.push((path, r.name.clone()));
        Some(r)
    }
}

/// One sign without ink and two. Programs that know no conditions in fields
/// show them, so they are no letters; and no spaces, since Word takes those
/// for nothing.
pub(crate) const OFF: &str = "\u{2800}\u{2800}";
pub(crate) const ON: &str = "\u{2800}";

/// What a style that marks a text is there for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Role {
    /// The text itself: the first on a page, or the last.
    Text,
    /// The text of the mark before, and then its own: the first on a page is
    /// the last before it, and after the last mark its own text remains.
    Before,
    /// [`OFF`] ahead of the first mark, [`ON`] from there on.
    On,
}

impl Role {
    pub const ALL: [Self; 3] = [Self::Text, Self::Before, Self::On];

    /// The name of the character style for the marks of a name.
    pub fn style(self, name: &str) -> String {
        match self {
            Self::Text => format!("Mark {name}"),
            Self::Before => format!("Mark {name} before"),
            Self::On => format!("Mark {name} on"),
        }
    }

    /// The name of the marks and the role of a style.
    pub fn of(style: &str) -> Option<(&str, Self)> {
        let rest = style.strip_prefix("Mark ")?;
        let (name, role) = match rest.split_once(' ') {
            None => (rest, Self::Text),
            Some((name, "before")) => (name, Self::Before),
            Some((name, "on")) => (name, Self::On),
            _ => return None,
        };
        (!name.is_empty()).then_some((name, role))
    }
}

impl crate::model::Document {
    /// Adds the styles the marks are found by, unless the file that is
    /// changed has them.
    pub(crate) fn mark_styles(&mut self, cx: &mut Cx) {
        let running = std::mem::take(&mut cx.running);
        let mut names = std::mem::take(&mut cx.mark_names);
        let template = cx.template.clone();
        let known = |name: &str| {
            let of = template.as_ref();
            of.is_some_and(|t| t.style_names.contains_key(&Role::Text.style(name)))
        };
        for (path, name) in running {
            if !names.contains(&name) && !known(&name) {
                let names: Vec<&str> = names.iter().map(String::as_str).collect();
                let hint = crate::decode::suggest(&name, &names).unwrap_or_else(|| {
                    "put {\"type\": \"mark\", \"name\": \"…\", \"text\": \"…\"} into the text"
                        .to_owned()
                });
                cx.error_at(path, format!("nothing is marked as \"{name}\""), Some(hint));
            }
        }
        names.retain(|name| !known(name));
        for style in names
            .iter()
            .flat_map(|n| Role::ALL.map(|role| role.style(n)))
        {
            self.styles.entry(style).or_insert(crate::model::Style {
                kind: Some(StyleKind::Character),
                ..crate::model::Style::default()
            });
        }
    }
}
