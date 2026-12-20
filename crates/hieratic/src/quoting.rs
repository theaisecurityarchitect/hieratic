//! Quotation marks: those around a `quote` in a line of text, and those that
//! straight ones become if the document asks for it.
//!
//! Which mark a straight one becomes is decided as Medu does it, so that the
//! same text has the same marks in both.

use serde_json::{Map, Value, json};

use crate::bib::quotes::Quotes;
use crate::decode::{Cx, Decode, Defs, decode_map};
use crate::model::{Inl, Inline, Span, TextProps};
use crate::object;

object! {
    /// Words of others in a line of text, between the quotation marks of the language.
    pub struct InlineQuote {
        /// The words.
        pub content: Inline,
        /// Another name for "content".
        pub text: Option<Inline>,
    }
    flatten(props: TextProps)
}

/// Whether straight quotation marks are replaced by those of the language.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SmartQuotes {
    /// They stay as they are.
    #[default]
    Off,
    /// The usual marks of the language.
    On,
    /// The other marks of the language, if it has some.
    Alternative,
}

impl Decode for SmartQuotes {
    fn decode(v: &Value, cx: &mut Cx) -> Option<Self> {
        match v {
            Value::Bool(true) => Some(Self::On),
            Value::Bool(false) => Some(Self::Off),
            Value::String(s) if s == "alternative" => Some(Self::Alternative),
            _ => {
                cx.expected("true, false or \"alternative\"", v);
                None
            }
        }
    }

    fn schema(_: &mut Defs) -> Value {
        json!({ "anyOf": [{ "type": "boolean" }, { "const": "alternative" }] })
    }
}

/// What is known about quotation marks while a document is read.
#[derive(Debug, Clone)]
pub struct Quoting {
    lang: String,
    smart: SmartQuotes,
    /// How many quotations in a line are open.
    open: usize,
    /// Whether what is read is a piece of a text, not a whole one.
    piece: bool,
}

impl Default for Quoting {
    fn default() -> Self {
        Self {
            lang: "en".into(),
            smart: SmartQuotes::Off,
            open: 0,
            piece: false,
        }
    }
}

impl Quoting {
    /// Reads what the document says, before its content is read.
    pub fn of(map: &Map<String, Value>) -> Self {
        let lang = map.get("lang").and_then(Value::as_str).unwrap_or("en");
        Self {
            lang: lang.to_owned(),
            smart: match map.get("smart_quotes").or(map.get("smart-quotes")) {
                Some(Value::Bool(true)) => SmartQuotes::On,
                Some(Value::String(s)) if s == "alternative" => SmartQuotes::Alternative,
                _ => SmartQuotes::Off,
            },
            ..Self::default()
        }
    }

    fn marks(&self, lang: Option<&str>) -> Quotes {
        let lang = lang.unwrap_or(&self.lang);
        let (lang, region) = match lang.split_once(['-', '_']) {
            Some((lang, rest)) => (lang, rest.rsplit(['-', '_']).next()),
            None => (lang, None),
        };
        Quotes::of(lang, region, self.smart == SmartQuotes::Alternative)
    }
}

/// Reads a `quote` in a line of text.
pub(crate) fn quote(map: &Map<String, Value>, cx: &mut Cx) -> Option<Inl> {
    let before = cx.problem_count();
    if map.contains_key("attribution") || map.get("block") == Some(&Value::Bool(true)) {
        cx.error_hint(
            "a quote that is set apart cannot stand in a line of text",
            "put it beside the paragraph, or leave out \"block\" and \"attribution\"",
        );
        return None;
    }
    cx.quoting.open += 1;
    let q: InlineQuote = decode_map(map, cx, &["type", "block"]);
    cx.quoting.open -= 1;
    if cx.problem_count() > before {
        return None;
    }
    let words = match q.text {
        Some(text) if q.content.0.is_empty() => text.0,
        Some(_) => {
            cx.error_hint(
                "\"text\" and \"content\" are the same here",
                "remove one of them",
            );
            return None;
        }
        None => q.content.0,
    };
    if words.is_empty() {
        cx.error_hint("a quote needs words", "add \"content\": \"…\"");
        return None;
    }
    let marks = cx
        .quoting
        .marks(q.props.lang.as_ref().map(|l| l.0.as_str()));
    let double = cx.quoting.open.is_multiple_of(2);
    let mut text = vec![Inl::Text(opening(&marks, double).into())];
    text.extend(words);
    text.push(Inl::Text(closing(&marks, double).into()));
    Some(Inl::Span(Span {
        text: Inline(text),
        kind: "span".into(),
        props: q.props,
        ..Span::default()
    }))
}

/// Reads a text, and gives it the marks of its language once it is whole.
pub(crate) fn whole(cx: &mut Cx, read: impl FnOnce(&mut Cx, &mut Vec<Inl>)) -> Vec<Inl> {
    let mut out = Vec::new();
    let inside = std::mem::replace(&mut cx.quoting.piece, true);
    read(cx, &mut out);
    cx.quoting.piece = inside;
    if !inside && cx.quoting.smart != SmartQuotes::Off {
        let marks = cx.quoting.marks(None);
        Quoter::default().walk(&mut out, &marks);
    }
    out
}

/// Reads an element in a line. Only what is a piece of the text around it
/// belongs to its quotations.
pub(crate) fn apart<T>(tag: &str, cx: &mut Cx, read: impl FnOnce(&mut Cx) -> T) -> T {
    let piece = cx.quoting.piece && (tag == "link" || tag == "quote" || crate::model::is_span(tag));
    let outer = std::mem::replace(&mut cx.quoting.piece, piece);
    let open = if piece {
        cx.quoting.open
    } else {
        std::mem::take(&mut cx.quoting.open)
    };
    let out = read(cx);
    if !piece {
        cx.quoting.open = open;
    }
    cx.quoting.piece = outer;
    out
}

fn opening(m: &Quotes, double: bool) -> &'static str {
    if double { m.double_open } else { m.single_open }
}

fn closing(m: &Quotes, double: bool) -> &'static str {
    if double {
        m.double_close
    } else {
        m.single_close
    }
}

/// Decides, mark after mark, what a straight one becomes.
#[derive(Debug, Default)]
struct Quoter {
    /// The open quotations, the innermost last: `true` for double marks.
    open: Vec<bool>,
    /// The sign before what comes next.
    before: Option<char>,
}

/// Deeper nesting than this is not followed.
const MAX_OPEN: usize = 32;
/// Stands for something that is no text.
const THING: char = '\u{fffc}';

impl Quoter {
    fn walk(&mut self, items: &mut [Inl], marks: &Quotes) {
        for item in items {
            match item {
                Inl::Text(t) if t.contains(['"', '\'']) => *t = self.text(t, marks),
                Inl::Text(t) => self.before = t.chars().next_back().or(self.before),
                Inl::Span(s) if s.kind != "code" => self.walk(&mut s.text.0, marks),
                // An address shown as it is stays as it is.
                Inl::Link(l) if l.text.plain() != l.to => self.walk(&mut l.text.0, marks),
                Inl::Linebreak | Inl::Tab | Inl::Repeat(..) => self.before = Some(' '),
                _ => self.before = Some(THING),
            }
        }
    }

    fn text(&mut self, text: &str, marks: &Quotes) -> String {
        let mut out = String::with_capacity(text.len() + 8);
        for c in text.chars() {
            match c {
                '"' | '\'' => out.push_str(self.mark(marks, c == '"')),
                c => out.push(c),
            }
            self.before = Some(c);
        }
        out
    }

    fn mark(&mut self, marks: &Quotes, double: bool) -> &'static str {
        let open = self.open.last().copied();
        let before = self.before.unwrap_or(' ');
        // After a digit: feet and inches, minutes and seconds.
        if before.is_numeric() && open != Some(double) {
            return if double { "\u{2033}" } else { "\u{2032}" };
        }
        // In or after a word: an apostrophe.
        if !double && open != Some(false) && (before.is_alphabetic() || before == THING) {
            return "\u{2019}";
        }
        // Something stands before it: it ends the innermost quotation.
        if open == Some(double) && !before.is_whitespace() && !matches!(before, '(' | '[' | '{') {
            self.open.pop();
            return closing(marks, double);
        }
        if self.open.len() < MAX_OPEN {
            self.open.push(double);
        }
        opening(marks, double)
    }
}
