//! The index: words marked in the text, and the list of them with the pages
//! they stand on, which Word puts together.

use serde_json::{Value, json};

use crate::decode::{Cx, Decode, Defs};
use crate::model::TextProps;
use crate::{keyword, object};

/// The levels of an index, as many as Word has styles for.
pub const MAX_LEVELS: usize = 9;

/// The longest term, in characters. Word cuts longer ones off.
const MAX_TERM: usize = 200;

/// A term of the index: its words from the main one to the last below it.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Term(pub Vec<String>);

impl Decode for Term {
    fn decode(v: &Value, cx: &mut Cx) -> Option<Self> {
        let one = |v: &Value, cx: &mut Cx| {
            let Value::String(s) = v else {
                cx.expected("a word or a few for the index", v);
                return None;
            };
            let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
            if let Some(problem) = trouble(&s) {
                cx.error(problem, None);
                return None;
            }
            Some(s)
        };
        match v {
            Value::Array(items) => {
                if !(1..=MAX_LEVELS).contains(&items.len()) {
                    cx.error(
                        format!("a term has 1 to {MAX_LEVELS} levels"),
                        Some("write for example [\"Server\", \"cooling\"]".into()),
                    );
                    return None;
                }
                let words: Vec<Option<String>> = items
                    .iter()
                    .enumerate()
                    .map(|(i, v)| cx.index(i, |cx| one(v, cx)))
                    .collect();
                words.into_iter().collect::<Option<Vec<_>>>().map(Self)
            }
            _ => one(v, cx).map(|s| Self(vec![s])),
        }
    }

    fn schema(_: &mut Defs) -> Value {
        let word = json!({ "type": "string", "minLength": 1, "maxLength": MAX_TERM });
        json!({ "anyOf": [word, { "type": "array", "items": word, "minItems": 1, "maxItems": MAX_LEVELS }] })
    }
}

/// What is wrong with a word for the index.
fn trouble(s: &str) -> Option<String> {
    if s.is_empty() {
        Some("a term of the index is not empty".into())
    } else if s.chars().count() > MAX_TERM {
        Some(format!(
            "a term of the index has at most {MAX_TERM} characters"
        ))
    } else if s.contains('\\') || s.chars().any(char::is_control) {
        // Word reads a backslash as the beginning of an instruction.
        Some("a term of the index has no backslash and no control characters".into())
    } else {
        None
    }
}

object! {
    /// A mark for the index: the page it stands on is listed under its term.
    pub struct IndexEntry {
        /// The text to show. Without it the mark cannot be seen.
        pub text: Option<String>,
        /// The term in the index: a text, or a list that leads from the main term to the one below, such as ["Server", "cooling"]. The shown text by default.
        pub term: Term,
        /// In place of a page: what to look up instead, such as "see Computer".
        pub see: Option<Term>,
        /// Whether this is the main place of the term: its page number is bold.
        pub main: bool,
    }
    flatten(props: TextProps)
}

impl IndexEntry {
    /// Fills in the term and checks the rest. Gives whether it can be used.
    pub(crate) fn settle(&mut self, cx: &mut Cx) -> bool {
        if self.term.0.is_empty() {
            let Some(text) = &self.text else {
                cx.error(
                    "a mark for the index needs a \"term\" or a \"text\"",
                    Some(
                        "write for example {\"type\": \"index_entry\", \"text\": \"Server\"}"
                            .into(),
                    ),
                );
                return false;
            };
            let term = Term::decode(&Value::String(text.clone()), cx);
            let Some(term) = cx.key("text", |_| term) else {
                return false;
            };
            self.term = term;
        }
        if let Some(see) = &self.see {
            if see.0.len() > 1 {
                cx.key("see", |cx| {
                    cx.error("what to look up is one text", None);
                });
                return false;
            }
            if self.main {
                cx.key("main", |cx| {
                    cx.error(
                        "a term that refers to another has no page of its own",
                        Some("remove \"main\", or remove \"see\"".into()),
                    );
                });
                return false;
            }
        }
        true
    }

    /// The code of the field that marks the term.
    pub fn code(&self) -> String {
        // Colons part the levels, and a semicolon begins a key for sorting.
        let quote = |s: &str| {
            let mut out = String::with_capacity(s.len());
            for c in s.chars() {
                if matches!(c, '"' | ':' | ';') {
                    out.push('\\');
                }
                out.push(c);
            }
            out
        };
        let terms: Vec<String> = self.term.0.iter().map(|s| quote(s)).collect();
        let mut code = format!("XE \"{}\"", terms.join(":"));
        if let Some(see) = self.see.as_ref().and_then(|s| s.0.first()) {
            code.push_str(&format!(" \\t \"{}\"", quote(see)));
        }
        if self.main {
            code.push_str(" \\b");
        }
        code
    }
}

keyword! {
    /// Where the page numbers of an index stand.
    pub enum IndexPages {
        /// Behind the term.
        Inline = "inline",
        /// At the right margin, led there by dots.
        Right = "right",
    }
}

object! {
    /// The index: the terms marked with "index_entry", sorted, with their
    /// pages. Word works it out when the document is opened and its fields
    /// are updated.
    pub struct Index {
        /// A title above the index.
        pub title: Option<String>,
        /// Whether each letter of the alphabet has a heading.
        pub letters: bool = true,
        /// Where the page numbers stand: "inline" behind the term, or "right" at the margin.
        pub pages: IndexPages,
    }
}

impl Index {
    /// The code of its field.
    pub fn code(&self) -> String {
        let mut code = "INDEX".to_owned();
        match self.pages {
            IndexPages::Inline => code.push_str(" \\e \", \""),
            IndexPages::Right => code.push_str(" \\e \"\t\""),
        }
        if self.letters {
            code.push_str(" \\h \"A\"");
        }
        code
    }
}

/// The letter with marks such as the dots of an umlaut taken away.
fn plain(c: char) -> char {
    match c {
        'à'..='å' | 'ā' | 'ă' | 'ą' => 'a',
        'ç' | 'ć' | 'ĉ' | 'ċ' | 'č' => 'c',
        'ď' | 'đ' => 'd',
        'è'..='ë' | 'ē' | 'ĕ' | 'ė' | 'ę' | 'ě' => 'e',
        'ĝ' | 'ğ' | 'ġ' | 'ģ' => 'g',
        'ì'..='ï' | 'ĩ' | 'ī' | 'ĭ' | 'į' | 'ı' => 'i',
        'ł' | 'ĺ' | 'ļ' | 'ľ' => 'l',
        'ñ' | 'ń' | 'ņ' | 'ň' => 'n',
        'ò'..='ö' | 'ø' | 'ō' | 'ŏ' | 'ő' => 'o',
        'ŕ' | 'ŗ' | 'ř' => 'r',
        'ś' | 'ŝ' | 'ş' | 'š' | 'ß' => 's',
        'ţ' | 'ť' | 'ŧ' => 't',
        'ù'..='ü' | 'ũ' | 'ū' | 'ŭ' | 'ů' | 'ű' | 'ų' => 'u',
        'ý' | 'ÿ' => 'y',
        'ź' | 'ż' | 'ž' => 'z',
        c => c,
    }
}

/// What a term is sorted by: without regard to case and marks.
fn key(s: &str) -> String {
    s.chars().flat_map(char::to_lowercase).map(plain).collect()
}

/// A line of the index as it is written before Word works it out.
#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    /// The level, from 0.
    pub level: usize,
    /// The term.
    pub term: String,
    /// What to look up instead.
    pub see: Option<String>,
    /// The letter whose heading stands before it.
    pub letter: Option<char>,
}

/// The terms of an entry, from the main one down, each behind the key it is
/// sorted by, and what to look up instead.
type Sorted<'a> = (Vec<(String, &'a str)>, Option<&'a str>);

/// The lines of the index: every term once, under the terms above it.
pub fn lines<'a>(entries: impl Iterator<Item = &'a IndexEntry>) -> Vec<Line> {
    // Sorted by the keys of all levels, so that what lies below a term
    // follows it.
    let mut sorted: Vec<Sorted> = entries
        .map(|e| {
            (
                e.term.0.iter().map(|s| (key(s), s.as_str())).collect(),
                e.see.as_ref().and_then(|s| s.0.first()).map(String::as_str),
            )
        })
        .collect();
    sorted.sort();
    sorted.dedup();
    let mut out: Vec<Line> = Vec::new();
    let mut open: Vec<&str> = Vec::new();
    let mut last = None;
    for (terms, see) in &sorted {
        let same = open
            .iter()
            .zip(terms)
            .take_while(|(a, (_, b))| **a == *b)
            .count();
        if same == terms.len() && same == open.len() && see.is_none() {
            continue;
        }
        open.truncate(same);
        // A term that is there already, and refers to another as well.
        let from = if same == terms.len() { same - 1 } else { same };
        for (level, (key, term)) in terms.iter().enumerate().skip(from) {
            let first = key.chars().next().filter(|c| c.is_alphabetic());
            let letter = (level == 0 && first.is_some() && first != last)
                .then_some(first)
                .flatten();
            if level == 0 {
                last = first;
            }
            out.push(Line {
                level,
                term: (*term).to_owned(),
                see: see.filter(|_| level + 1 == terms.len()).map(str::to_owned),
                letter: letter.and_then(|c| c.to_uppercase().next()),
            });
            if level >= open.len() {
                open.push(term);
            }
        }
    }
    out
}
