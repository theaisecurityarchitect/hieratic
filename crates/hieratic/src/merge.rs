//! The mail merge fields of a file, filled from the data.
//!
//! A merge field names a column of a list. Where the data has a value of
//! that name the field becomes a placeholder, and is filled like one.

use std::collections::{BTreeSet, HashMap};

use serde_json::Value;

use crate::edit::{Trouble, new_text, shorten};
use crate::places::{el, el_mut};
use crate::xml::{Element, Node};

/// The parts of the code of a field: words, and texts in quotes.
fn parts(code: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut signs = code.chars().peekable();
    while let Some(c) = signs.next() {
        if c.is_whitespace() {
            continue;
        }
        let quoted = matches!(c, '"' | '\u{201C}' | '\u{201D}' | '\u{201E}');
        let mut word = String::new();
        let mut next = if quoted { signs.next() } else { Some(c) };
        while let Some(c) = next {
            if quoted && matches!(c, '"' | '\u{201C}' | '\u{201D}') {
                break;
            }
            // A backslash begins a switch, and in quotes keeps the sign
            // behind it.
            if quoted && c == '\\' {
                word.extend(signs.next());
            } else {
                word.push(c);
            }
            if !quoted && signs.peek().is_none_or(|c| c.is_whitespace() || *c == '"') {
                break;
            }
            next = signs.next();
        }
        out.push(word);
    }
    out
}

/// A merge field: the column it shows, and what stands before and behind it
/// if it is not empty.
#[derive(Debug, PartialEq, Default)]
struct Field {
    column: String,
    before: String,
    after: String,
    /// A switch that asks for a look Hieratic does not give.
    odd: Option<String>,
}

fn field(code: &str) -> Option<Field> {
    let mut parts = parts(code).into_iter();
    if !parts.next()?.eq_ignore_ascii_case("MERGEFIELD") {
        return None;
    }
    let mut out = Field {
        column: parts.next()?,
        ..Field::default()
    };
    while let Some(part) = parts.next() {
        // Word also reads a look without a space in front of it.
        let (part, stuck) = match part.strip_prefix("\\*") {
            Some(how) if !how.is_empty() => ("\\*".to_owned(), Some(how.to_owned())),
            _ => (part, None),
        };
        match part.to_ascii_lowercase().as_str() {
            "\\b" => out.before = parts.next().unwrap_or_default(),
            "\\f" => out.after = parts.next().unwrap_or_default(),
            "\\*" => {
                let how = stuck.or_else(|| parts.next()).unwrap_or_default();
                if !how.eq_ignore_ascii_case("MERGEFORMAT")
                    && !how.eq_ignore_ascii_case("CHARFORMAT")
                {
                    out.odd = Some(format!("\\* {how}"));
                }
            }
            // For addresses in East Asian order, which changes no text.
            "\\m" | "\\v" => {}
            _ => {
                let more = parts.next().unwrap_or_default();
                out.odd = Some(format!("{part} {more}"));
            }
        }
    }
    Some(out)
}

/// How two names are compared: Word writes `First_Name` for `First Name`.
fn plain(name: &str) -> String {
    name.trim()
        .chars()
        .map(|c| if c.is_whitespace() { '_' } else { c })
        .collect::<String>()
        .to_lowercase()
}

/// A field among the children of an element: from where to where, its code,
/// and the look of its text.
struct Found {
    from: usize,
    to: usize,
    code: String,
    look: Option<Element>,
    /// Whether another field is in its code.
    holds: bool,
}

/// The outermost fields among the children of an element whose pieces all
/// stand there.
fn fields(e: &Element) -> Vec<Found> {
    let mut out = Vec::new();
    let mut depth = 0usize;
    let mut begun: Option<Found> = None;
    let mut shows = false;
    for (i, child) in e.children.iter().enumerate() {
        let Some(run) = el(child) else { continue };
        if run.name == "w:fldSimple" && depth == 0 {
            out.push(Found {
                from: i,
                to: i,
                code: run.attr("w:instr").unwrap_or_default().to_owned(),
                look: run.child("w:r").and_then(|r| r.child("w:rPr")).cloned(),
                holds: false,
            });
        }
        if run.name != "w:r" {
            continue;
        }
        for part in run.elements() {
            match (part.name.as_str(), part.attr("w:fldCharType")) {
                ("w:fldChar", Some("begin")) => {
                    depth += 1;
                    if depth == 1 {
                        shows = false;
                        begun = Some(Found {
                            from: i,
                            to: i,
                            code: String::new(),
                            look: run.child("w:rPr").cloned(),
                            holds: false,
                        });
                    } else if let Some(found) = begun.as_mut().filter(|_| !shows) {
                        found.holds = true;
                    }
                }
                ("w:fldChar", Some("separate")) if depth == 1 => shows = true,
                ("w:fldChar", Some("end")) => {
                    depth = depth.saturating_sub(1);
                    if depth == 0
                        && let Some(mut found) = begun.take()
                    {
                        found.to = i;
                        out.push(found);
                    }
                }
                ("w:instrText", _) if depth == 1 && !shows => {
                    if let Some(found) = &mut begun {
                        found.code.push_str(&part.text());
                    }
                }
                ("w:t", _) if depth == 1 && shows => {
                    if let Some(found) = &mut begun
                        && let Some(look) = run.child("w:rPr")
                    {
                        found.look = Some(look.clone());
                    }
                }
                _ => {}
            }
        }
    }
    out
}

/// The columns the merge fields of a part name.
pub(crate) fn columns(root: &Element, out: &mut Vec<String>) {
    let mut all = Vec::new();
    codes(root, &mut all);
    for field in all.iter().filter_map(|code| field(code)) {
        if !out.contains(&field.column) {
            out.push(field.column);
        }
    }
}

/// The codes of all merge fields of a part, however they are put together,
/// but for those that were deleted or moved away.
pub(crate) fn codes(root: &Element, out: &mut Vec<String>) {
    let all = crate::template::field_codes(root).unwrap_or_default();
    for field in all.into_iter().filter(|f| !f.gone) {
        for code in field.readings() {
            if code
                .trim_start()
                .to_ascii_uppercase()
                .starts_with("MERGEFIELD")
            {
                out.push(code.trim().to_owned());
            }
        }
    }
}

/// The names of the data, as columns are compared with them.
///
/// The second are the names the file gives to the entries of its repeated
/// parts.
pub(crate) struct Names<'a>(HashMap<String, String>, BTreeSet<String>, &'a Value);

impl<'a> Names<'a> {
    pub fn new(data: &'a Value, repeated: BTreeSet<String>) -> Self {
        let mut names = HashMap::new();
        for key in data.as_object().into_iter().flat_map(|o| o.keys()) {
            if crate::data::is_a_name(key) {
                names.entry(plain(key)).or_insert_with(|| key.clone());
            }
        }
        Self(names, repeated, data)
    }

    /// The name a column means: a value of the data itself, or a way to
    /// one, such as `item.price` in a part that the data repeats.
    fn find(&self, column: &str) -> Option<String> {
        if let Some(key) = self.0.get(&plain(column)) {
            return Some(key.clone());
        }
        let column = column.trim();
        let way = column.contains('.') && column.split('.').all(crate::data::is_a_name);
        if !way {
            return None;
        }
        let (first, rest) = column.split_once('.')?;
        let Some(key) = self.0.get(&plain(first)) else {
            return Some(column.to_owned());
        };
        if self.1.contains(first) {
            return Some(column.to_owned());
        }
        // Each step is compared like a whole name. One that is not there
        // stays as it is written, for the message.
        let mut out = key.clone();
        let mut at = self.2.get(key);
        for step in rest.split('.') {
            let there = at.and_then(Value::as_object).and_then(|o| {
                let like = |(k, _): &(&String, &Value)| {
                    crate::data::is_a_name(k) && plain(k) == plain(step)
                };
                o.get_key_value(step).or_else(|| o.iter().find(like))
            });
            out.push('.');
            out.push_str(there.map_or(step, |(k, _)| k));
            at = there.map(|(_, v)| v);
        }
        Some(out)
    }

    /// Whether the data has a value for a column.
    pub fn knows(&self, column: &str) -> bool {
        self.0.contains_key(&plain(column))
            || column.trim().split_once('.').is_some_and(|(first, _)| {
                self.0.contains_key(&plain(first)) || self.1.contains(first)
            })
    }
}

/// The names a part gives to the entries of what it repeats:
/// `{{#each items as it}}`.
pub(crate) fn repeated(root: &Element, out: &mut BTreeSet<String>) {
    let text: String = root.descendants("w:t").iter().map(|t| t.text()).collect();
    for tag in text.split("{{").filter(|t| t.contains("#each")) {
        let tag = tag.split("}}").next().unwrap_or_default();
        let mut words = tag.split_whitespace().skip_while(|w| *w != "as").skip(1);
        out.insert(words.next().unwrap_or("item").to_owned());
    }
}

/// Puts the beginning and the end of each field into runs of their own, so
/// that what else stands in these runs is not part of the field.
fn part_runs(e: &mut Element) {
    let mark = |n: &Node, kind: &str| {
        el(n).is_some_and(|p| p.name == "w:fldChar" && p.attr("w:fldCharType") == Some(kind))
    };
    let mut out = Vec::with_capacity(e.children.len());
    for node in std::mem::take(&mut e.children) {
        let Node::Element(mut run) = node else {
            out.push(node);
            continue;
        };
        let marks = run
            .children
            .iter()
            .any(|n| mark(n, "begin") || mark(n, "end"));
        if run.name != "w:r" || !marks {
            out.push(Node::Element(run));
            continue;
        }
        let look = run.child("w:rPr").cloned();
        let mut piece: Vec<Node> = Vec::new();
        let mut close = |piece: &mut Vec<Node>| {
            if !piece.is_empty() {
                let mut children: Vec<Node> = look.iter().cloned().map(Node::Element).collect();
                children.append(piece);
                out.push(Node::Element(Element {
                    name: "w:r".into(),
                    attrs: run.attrs.clone(),
                    children,
                }));
            }
        };
        for part in std::mem::take(&mut run.children) {
            if el(&part).is_some_and(|p| p.name == "w:rPr") {
                continue;
            }
            if mark(&part, "begin") {
                close(&mut piece);
            }
            let ends = mark(&part, "end");
            piece.push(part);
            if ends {
                close(&mut piece);
            }
        }
        close(&mut piece);
    }
    e.children = out;
}

/// What stands in a field without being shown by it, and goes on when the
/// field is filled: marks such as those of a bookmark or a comment. Gives
/// what begins there, and what ends there.
fn marks_in(nodes: &[Node]) -> (Vec<Node>, Vec<Node>) {
    let (mut begin, mut end) = (Vec::new(), Vec::new());
    let mut stack: Vec<&Element> = nodes.iter().rev().filter_map(el).collect();
    while let Some(e) = stack.pop() {
        match e.name.as_str() {
            "w:bookmarkStart" | "w:commentRangeStart" | "w:permStart" => {
                begin.push(Node::Element(e.clone()));
            }
            "w:bookmarkEnd" | "w:commentRangeEnd" | "w:permEnd" => {
                end.push(Node::Element(e.clone()));
            }
            "w:r" if e.child("w:commentReference").is_some() => {
                let mut run = e.clone();
                run.children.retain(|n| {
                    el(n).is_some_and(|p| matches!(p.name.as_str(), "w:rPr" | "w:commentReference"))
                });
                end.push(Node::Element(run));
            }
            _ => {
                let inner: Vec<&Element> = e.elements().collect();
                stack.extend(inner.into_iter().rev());
            }
        }
    }
    (begin, end)
}

/// Makes placeholders of the merge fields of a part. Gives whether there was
/// any.
pub(crate) fn open(root: &mut Element, data: &Names<'_>, troubles: &mut Vec<Trouble>) -> bool {
    let mut any = false;
    let mut all = fields(root);
    if all.iter().any(|f| field(&f.code).is_some()) {
        part_runs(root);
        all = fields(root);
    }
    let mut filled = Vec::new();
    for found in all {
        let name = found.code.trim_start();
        let first = parts(name).into_iter().next().unwrap_or_default();
        if matches!(
            first.to_ascii_uppercase().as_str(),
            "ADDRESSBLOCK"
                | "GREETINGLINE"
                | "NEXT"
                | "NEXTIF"
                | "SKIPIF"
                | "MERGEREC"
                | "MERGESEQ"
        ) {
            troubles.push(Trouble::hint(
                format!(
                    "the file has the mail merge field {}, which is not filled",
                    first.to_ascii_uppercase()
                ),
                "put merge fields or placeholders for the single values in its place, in Word",
            ));
            continue;
        }
        if found.holds && holds_merge(root, &found) {
            troubles.push(Trouble::hint(
                format!(
                    "a mail merge field stands inside the field \"{}\", where it is not filled",
                    shorten(&first)
                ),
                "write {{#if …}} … {{/if}} in its place, in Word",
            ));
            continue;
        }
        let Some(field) = field(name) else { continue };
        if let Some(odd) = field.odd {
            troubles.push(Trouble::hint(
                format!("the mail merge field \"{}\" asks for the look \"{}\", which is not known", shorten(&field.column), shorten(&odd)),
                "write a placeholder with a format in its place, such as {{ price | currency:EUR }}, in Word",
            ));
            continue;
        }
        let Some(key) = data.find(&field.column) else {
            troubles.push(Trouble::hint(
                format!(
                    "the data has no value for the mail merge field \"{}\"",
                    shorten(&field.column)
                ),
                "give a value of this name in the data; spaces may be written as _",
            ));
            continue;
        };
        let text = if field.before.is_empty() && field.after.is_empty() {
            format!("{{{{ {key} }}}}")
        } else {
            // Left out with an empty value, but not with the number 0.
            format!(
                "{{{{#if {key} == 0 or {key} == false or {key}}}}}{}{{{{ {key} }}}}{}{{{{/if}}}}",
                field.before, field.after
            )
        };
        let mut children: Vec<Node> = found.look.into_iter().map(Node::Element).collect();
        children.push(new_text(&text));
        let run = Node::Element(Element {
            name: "w:r".into(),
            attrs: Vec::new(),
            children,
        });
        filled.push((found.from, found.to, run));
        any = true;
    }
    if !filled.is_empty() {
        let mut out = Vec::with_capacity(root.children.len());
        let mut rest = std::mem::take(&mut root.children).into_iter();
        let mut at = 0;
        for (from, to, run) in filled {
            out.extend(rest.by_ref().take(from - at));
            let gone: Vec<Node> = rest.by_ref().take(to + 1 - from).collect();
            let (begin, end) = marks_in(&gone);
            out.extend(begin);
            out.push(run);
            out.extend(end);
            at = to + 1;
        }
        out.extend(rest);
        root.children = out;
    }
    let there = |e: &&mut Element| !matches!(e.name.as_str(), "w:del" | "w:moveFrom");
    for child in root.children.iter_mut().filter_map(el_mut).filter(there) {
        any |= open(child, data, troubles);
    }
    any
}

/// Whether the code of a field has a merge field in it.
fn holds_merge(root: &Element, found: &Found) -> bool {
    root.children[found.from..=found.to]
        .iter()
        .filter_map(el)
        .flat_map(|run| run.descendants("w:instrText"))
        .any(|t| t.text().to_ascii_uppercase().contains("MERGEFIELD"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_are_read() {
        let read = |code: &str| field(code).unwrap();
        assert_eq!(read(" MERGEFIELD Name ").column, "Name");
        assert_eq!(
            read(r#"mergefield "First Name" \* MERGEFORMAT"#).column,
            "First Name"
        );
        let f = read(r#"MERGEFIELD Title \b "Dr. \"x\" " \f ", ""#);
        assert_eq!(
            (f.before.as_str(), f.after.as_str(), f.odd),
            ("Dr. \"x\" ", ", ", None)
        );
        assert!(read(r#"MERGEFIELD Price \# "0,00""#).odd.is_some());
        assert_eq!(field("PAGE"), None);
        assert_eq!(field("MERGEFIELD"), None);
    }
}
