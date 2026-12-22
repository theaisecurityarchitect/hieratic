//! The format in pieces: the schema of one element and a small document that
//! shows it. The whole schema is too long to be read at once by many who
//! write documents.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Map, Value, json};

use crate::model::Document;

/// What is no element but has a schema of its own: the name, the schema it
/// stands for, and what it is.
const OTHERS: &[(&str, &str, &str)] = &[
    (
        "document",
        "Document",
        "The document itself: what stands beside \"content\".",
    ),
    (
        "page",
        "PageSetup",
        "The page setup, as \"page\" of the document or of a section.",
    ),
    (
        "style",
        "Style",
        "A style of one's own, under its name in \"styles\" of the document.",
    ),
    (
        "theme",
        "Theme",
        "The fonts and colours, as \"theme\" of the document.",
    ),
    (
        "info",
        "Info",
        "Title, author and so on, as \"info\" of the document.",
    ),
    (
        "source",
        "Work",
        "A work that is cited, in \"sources\" of a bibliography.",
    ),
    (
        CHANGES,
        "",
        "What to change in a Word file, as \"changes\" beside \"edit\".",
    ),
];

const CHANGES: &str = "changes";

/// A document for every part, so that one sees how it is written.
const EXAMPLES: &str = include_str!("parts.txt");

/// How much of a name that is none is repeated.
const SHOWN: usize = 40;

/// What to say about a name that is none. It may come from anywhere, so it is
/// cut, and what could steer a terminal is left out.
pub(crate) fn unknown(name: &str) -> String {
    let parts = names();
    let names: Vec<&str> = parts.iter().map(|(name, _)| name.as_str()).collect();
    let name: String = name
        .chars()
        .filter(|c| !crate::decode::steers(*c))
        .take(SHOWN)
        .collect();
    let near = match crate::decode::closest(&name, names.iter().copied()) {
        Some(near) => format!(" Did you mean \"{near}\"?"),
        None => String::new(),
    };
    format!(
        "there is no part \"{name}\".{near} The parts are: {}",
        names.join(", ")
    )
}

/// What is told in a few words inside the schema of another part, because
/// nearly everything can stand in it.
const OPEN: &[(&str, &str)] = &[
    (
        "Content",
        "Content: a text (one paragraph), an element {\"type\": …}, or a list of these, each entry a paragraph or element of its own. A list inside the list is one paragraph made of several pieces.",
    ),
    (
        "Block",
        "An element that stands on its own: {\"type\": \"paragraph\", …}, \"heading\", \"list\", \"table\", \"image\" and so on.",
    ),
    (
        "Inline",
        "Text in the line: a text, a number, an element such as {\"type\": \"strong\", \"text\": …}, or a list of these.",
    ),
];

/// The names of all parts, each with what it is.
pub fn names() -> Vec<(String, String)> {
    let whole = Document::json_schema();
    let mut out: Vec<(String, String)> = Vec::new();
    for (name, _, what) in OTHERS {
        out.push(((*name).to_owned(), (*what).to_owned()));
    }
    for (name, options) in elements(&whole) {
        let what = options[0]["description"].as_str().unwrap_or_default();
        out.push((name, what.to_owned()));
    }
    out
}

/// The elements in the order of the schema, each with its one or two forms:
/// on its own, and in the line of a text.
fn elements(whole: &Value) -> Vec<(String, Vec<&Value>)> {
    let mut out: Vec<(String, Vec<&Value>)> = Vec::new();
    for kind in ["Block", "Inline"] {
        let options = whole["$defs"][kind]["anyOf"].as_array();
        for option in options.into_iter().flatten() {
            let Some(name) = option["properties"]["type"]["const"].as_str() else {
                continue;
            };
            match out.iter_mut().find(|(n, _)| n == name) {
                Some((_, forms)) if forms.contains(&option) => {}
                Some((_, forms)) => forms.push(option),
                None => out.push((name.to_owned(), vec![option])),
            }
        }
    }
    out
}

/// The JSON Schema of one part. What can hold any content is described in a
/// few words there, and parts that have a schema of their own by their name.
pub fn schema_of(name: &str) -> Option<Value> {
    let whole = Document::json_schema();
    let mut one = if name == CHANGES {
        whole["$defs"]["Document"]["properties"][CHANGES].clone()
    } else if let Some((_, def, _)) = OTHERS.iter().find(|(n, ..)| *n == name) {
        whole["$defs"][*def].clone()
    } else {
        let all = elements(&whole);
        let (_, forms) = all.iter().find(|(n, _)| n == name)?;
        match forms[..] {
            [one] => one.clone(),
            _ => json!({ "anyOf": forms }),
        }
    };
    let Value::Object(mut defs) = whole["$defs"].clone() else {
        return None;
    };
    for (def, what) in OPEN {
        defs.insert((*def).to_owned(), json!({ "description": what }));
    }
    for (other, def, what) in OTHERS {
        let what = format!("{what} See the schema of \"{other}\".");
        if *other == CHANGES {
            if name == "document" {
                one["properties"][CHANGES] = json!({ "type": "array", "description": what });
            }
        } else if *other != name {
            defs.insert(
                (*def).to_owned(),
                json!({ "type": "object", "description": what }),
            );
        }
    }
    let needed = needed(&one, &defs);
    defs.retain(|name, _| needed.contains(name));
    let Value::Object(one) = one else { return None };
    let mut out = Map::new();
    out.insert("$schema".into(), whole["$schema"].clone());
    out.extend(one);
    if !defs.is_empty() {
        out.insert("$defs".into(), Value::Object(defs));
    }
    Some(Value::Object(out))
}

/// The names of the schemas that one names, and that these name in turn.
fn needed(one: &Value, defs: &Map<String, Value>) -> BTreeSet<String> {
    let mut needed = BTreeSet::new();
    let mut look = vec![one];
    while let Some(v) = look.pop() {
        match v {
            Value::Object(map) => {
                let named = map.get("$ref").and_then(Value::as_str);
                if let Some(name) = named.and_then(|r| r.strip_prefix("#/$defs/"))
                    && needed.insert(name.to_owned())
                {
                    look.extend(defs.get(name));
                }
                look.extend(map.values());
            }
            Value::Array(list) => look.extend(list),
            _ => {}
        }
    }
    needed
}

/// A small whole document that shows a part.
pub fn example_of(name: &str) -> Option<&'static str> {
    examples().get(name).copied()
}

/// The examples by the names of their parts. In the file each begins with
/// a line `# name`, or several names.
fn examples() -> BTreeMap<&'static str, &'static str> {
    let mut out = BTreeMap::new();
    for piece in EXAMPLES.split("\n# ") {
        let piece = piece.strip_prefix("# ").unwrap_or(piece);
        if let Some((names, json)) = piece.split_once('\n') {
            out.extend(names.split_whitespace().map(|name| (name, json.trim())));
        }
    }
    out
}
