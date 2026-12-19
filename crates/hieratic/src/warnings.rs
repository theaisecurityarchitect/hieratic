//! What a document says without any effect. It is valid and can be written,
//! but whoever wrote it, often a program, expects something to happen that
//! does not.

use serde_json::{Map, Value};

use crate::decode::Problem;
use crate::model::Document;

/// The most warnings that are given.
const MOST: usize = 50;

/// Looks for such things in a document that was read from `json`.
pub(crate) fn of(doc: &Document, json: &Value) -> Vec<Problem> {
    let mut out = Vec::new();
    // The file that is changed may have what is missing here.
    if doc.edit.is_some() {
        return out;
    }
    let mut found = Found::default();
    let content = json.get("content");
    for (key, value) in json.as_object().into_iter().flatten() {
        if matches!(key.as_str(), "content" | "page" | "footnotes" | "endnotes") {
            found.walk(value, format!("/{}", pointer(key)));
        }
    }
    if !found.numbered.is_empty() && !headings_numbered(doc) {
        for path in found.numbered {
            out.push(Problem {
                path,
                message: "has no effect: the headings of this document are not numbered".into(),
                hint: Some(match doc.template() {
                    None => {
                        "write \"styles\": {\"heading\": {\"numbering\": \"1.1\"}} at the document, or remove it"
                            .into()
                    }
                    Some(_) => "number the headings in the template, or remove it".into(),
                }),
            });
        }
    }
    if found.headings == 0 {
        for path in found.contents {
            out.push(Problem {
                path,
                message: "stays empty: the document has no headings".into(),
                hint: Some("write chapters as {\"type\": \"heading\", \"text\": \"…\"}".into()),
            });
        }
    }
    // The pages: that of the document, and those of its sections.
    let pages: Vec<(String, &Map<String, Value>)> = content
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .enumerate()
        .filter_map(|(i, block)| {
            Some((
                format!("/content/{i}/page"),
                block.get("page")?.as_object()?,
            ))
        })
        .collect();
    let of_document = json.get("page").and_then(Value::as_object);
    let template = doc.template().is_some();
    for (needs, keys, message, hint) in [
        (
            "columns",
            &["column_gutter", "column_rule"][..],
            "has no effect: the page has one column",
            "add \"columns\", such as 2, or remove it",
        ),
        (
            "numbering",
            &["number_align"][..],
            "has no effect: it is for the page number that \"numbering\" writes",
            "add \"numbering\": \"1\", or remove it",
        ),
    ] {
        // Columns can come from the template.
        if template && needs == "columns" {
            continue;
        }
        let has = |page: &Map<String, Value>| {
            get(page, needs).is_some_and(|v| *v != 1 && !v.is_null() && *v != "none")
        };
        let given = of_document.is_some_and(has);
        let mut look = |path: &str, page: &Map<String, Value>| {
            for key in keys {
                if get(page, key).is_some_and(|v| !v.is_null() && *v != false) {
                    out.push(Problem {
                        path: format!("{path}/{key}"),
                        message: message.into(),
                        hint: Some(hint.into()),
                    });
                }
            }
        };
        if let Some(page) = of_document
            && !given
            && !pages.iter().any(|(_, page)| has(page))
        {
            look("/page", page);
        }
        for (path, page) in &pages {
            let own = get(page, needs).is_some();
            if !has(page) && (own || !given) {
                look(path, page);
            }
        }
    }
    out.truncate(MOST);
    out
}

/// A property, also if it is written with "-".
fn get<'v>(map: &'v Map<String, Value>, key: &str) -> Option<&'v Value> {
    map.get(key).or_else(|| map.get(&key.replace('_', "-")))
}

/// A name as a step of a JSON Pointer.
fn pointer(key: &str) -> String {
    key.replace('~', "~0").replace('/', "~1")
}

#[derive(Default)]
struct Found {
    /// Where "numbered": true stands.
    numbered: Vec<String>,
    /// Where tables of contents stand.
    contents: Vec<String>,
    headings: usize,
}

impl Found {
    /// Looks through the elements. How deep they are nested was bounded when
    /// the JSON was read.
    fn walk(&mut self, value: &Value, path: String) {
        match value {
            Value::Array(list) => {
                for (i, value) in list.iter().enumerate() {
                    if value.is_array() || value.is_object() {
                        self.walk(value, format!("{path}/{i}"));
                    }
                }
            }
            Value::Object(map) => {
                let tag = map.get("type").and_then(Value::as_str);
                match tag.map(crate::model::block_tag).as_deref() {
                    Some("heading") => self.headings += 1,
                    Some("toc") if !map.contains_key("target") && self.contents.len() < MOST => {
                        self.contents.push(path.clone());
                    }
                    _ => {}
                }
                if map.get("numbered") == Some(&Value::Bool(true)) && self.numbered.len() < MOST {
                    self.numbered.push(format!("{path}/numbered"));
                }
                for (key, value) in map {
                    if value.is_array() || value.is_object() {
                        self.walk(value, format!("{path}/{}", pointer(key)));
                    }
                }
            }
            _ => {}
        }
    }
}

/// Whether the document or its template numbers the headings.
fn headings_numbered(doc: &Document) -> bool {
    let own = doc.styles.get("heading").and_then(|s| s.numbering.as_ref());
    let styles = doc.template().and_then(|t| t.styles.as_ref());
    own.is_some()
        || styles.into_iter().flat_map(|s| s.elements()).any(|style| {
            let name = style.child("w:name").and_then(|n| n.attr("w:val"));
            name.is_some_and(|n| n.to_ascii_lowercase().starts_with("heading"))
                && style
                    .child("w:pPr")
                    .is_some_and(|p| p.child("w:numPr").is_some())
        })
}
