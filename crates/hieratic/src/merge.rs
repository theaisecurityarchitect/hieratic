//! The mail merge fields of a file, filled from the data.
//!
//! A merge field names a column of a list. Where the data has a value of
//! that name the field becomes a placeholder, and is filled like one.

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
        match part.to_ascii_lowercase().as_str() {
            "\\b" => out.before = parts.next().unwrap_or_default(),
            "\\f" => out.after = parts.next().unwrap_or_default(),
            "\\*" => {
                let how = parts.next().unwrap_or_default();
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

/// The codes of all merge fields of a part, however they are put together.
pub(crate) fn codes(root: &Element, out: &mut Vec<String>) {
    for field in crate::template::field_codes(root).unwrap_or_default() {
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

/// The name in the data that a column means: a value of the data itself, or
/// a way to one, such as `item.price` in a part that the data repeats.
pub(crate) fn name_for(column: &str, data: &Value) -> Option<String> {
    let plain_column = plain(column);
    let own = data
        .as_object()?
        .keys()
        .find(|k| plain(k) == plain_column && crate::data::is_a_name(k));
    if let Some(key) = own {
        return Some(key.clone());
    }
    let column = column.trim();
    let way = column.contains('.') && column.split('.').all(crate::data::is_a_name);
    way.then(|| column.to_owned())
}

/// Makes placeholders of the merge fields of a part. Gives whether there was
/// any.
pub(crate) fn open(root: &mut Element, data: &Value, troubles: &mut Vec<Trouble>) -> bool {
    let mut any = false;
    for found in fields(root).into_iter().rev() {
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
        let Some(key) = name_for(&field.column, data) else {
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
            format!(
                "{{{{#if {key}}}}}{}{{{{ {key} }}}}{}{{{{/if}}}}",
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
        root.children.splice(found.from..=found.to, [run]);
        any = true;
    }
    for child in root.children.iter_mut().filter_map(el_mut) {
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
