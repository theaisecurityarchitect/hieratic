//! What a document says without any effect. It is valid and can be written,
//! but whoever wrote it, often a program, expects something to happen that
//! does not.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Map, Value};

use crate::decode::Problem;
use crate::model::Document;
use crate::xml::Element;

/// The most warnings that are given.
const MOST: usize = 50;

/// Looks for such things in a document that was read from `json`.
pub(crate) fn of(doc: &Document, json: &Value) -> Vec<Problem> {
    let mut out = Vec::new();
    // The file that is changed may have what is missing here.
    if doc.edit.is_some() {
        if let Some(changes) = json.get("changes") {
            crate::marks::look_at_changes(changes, MOST, &mut out);
            let mut found = Found::default();
            found.walk(changes, "/changes".to_owned());
            // Whether a list stays empty is seen when the file is changed.
            let lists = found.contents.drain(..).map(|(path, _)| path);
            let mut notes: Vec<Problem> = lists
                .collect::<Vec<_>>()
                .into_iter()
                .map(unnumbered)
                .collect();
            notes.extend(found.numbers.drain(..).map(unnumbered));
            notes.extend(found.pages());
            notes.sort_by(|a, b| a.path.cmp(&b.path));
            out.extend(notes);
            out.truncate(MOST);
        }
        return out;
    }
    let mut found = Found {
        listed: listed_styles(doc),
        template: doc.template().is_some(),
        ..Found::default()
    };
    // All plain paragraphs may be listed.
    if ["normal", "paragraph"]
        .iter()
        .any(|s| found.listed.contains(*s))
    {
        found.top = Some(1);
    }
    // A single element can stand in place of the list.
    let content = json.get("content");
    for key in ["content", "page", "footnotes", "endnotes"] {
        if let Some(value) = json.get(key) {
            found.in_text = key == "content";
            found.walk(value, format!("/{key}"));
        }
    }
    let pages = found.pages();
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
    // What is told of every document that has such a thing comes last.
    let mut notes = Vec::new();
    notes.extend(pages);
    for path in found.numbers {
        notes.push(unnumbered(path));
    }
    for (path, depth) in found.contents {
        if found.top.is_none_or(|top| top > depth) {
            out.push(Problem {
                path,
                message: match found.top {
                    None => "stays empty: the document has no headings it could list".into(),
                    Some(top) => {
                        format!("stays empty: the highest heading is of level {top}, and it lists levels up to {depth}")
                    }
                },
                hint: Some("write chapters as {\"type\": \"heading\", \"level\": 1, \"text\": \"…\"}".into()),
            });
        } else {
            notes.push(unnumbered(path));
        }
    }
    notes.sort_by(|a, b| a.path.cmp(&b.path));
    // The pages: that of the document, and those of its sections.
    let blocks: Vec<(String, &Value)> = match content {
        Some(Value::Array(list)) => {
            let place = |(i, block)| (format!("/content/{i}/page"), block);
            list.iter().enumerate().map(place).collect()
        }
        Some(block) => vec![("/content/page".to_owned(), block)],
        None => Vec::new(),
    };
    let pages: Vec<(String, &Map<String, Value>, bool)> = blocks
        .into_iter()
        .filter_map(|(path, block)| {
            let cover = block.get("cover") == Some(&Value::Bool(true));
            Some((path, block.get("page")?.as_object()?, cover))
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
            "has no effect: it is for the page number that \"numbering\" writes where there is no footer",
            "add \"numbering\": \"1\" without a \"footer\", or set \"align\" in the footer",
        ),
    ] {
        // Columns can come from the template.
        if template && needs == "columns" {
            continue;
        }
        // A section takes over what it does not say, but a cover does not.
        let has = |page: &Map<String, Value>, cover: bool| {
            let said = |key| {
                let of = |page| get(page, key).map(|(_, v)| v).filter(|v| !v.is_null());
                let around = of_document.filter(|_| !cover);
                of(page).or_else(|| around.and_then(of))
            };
            said(needs).is_some_and(|v| *v != 1 && *v != "none")
                && !(needs == "numbering" && said("footer").is_some())
        };
        let mut look = |path: &str, page: &Map<String, Value>| {
            for key in keys {
                if let Some((key, v)) = get(page, key)
                    && !v.is_null()
                    && *v != false
                {
                    out.push(Problem {
                        path: format!("{path}/{key}"),
                        message: message.into(),
                        hint: Some(hint.into()),
                    });
                }
            }
        };
        if let Some(page) = of_document
            && !has(page, false)
            && !pages.iter().any(|(_, page, cover)| has(page, *cover))
        {
            look("/page", page);
        }
        for (path, page, cover) in &pages {
            if !has(page, *cover) {
                look(path, page);
            }
        }
    }
    for key in ["content", "page"] {
        if let Some(value) = json.get(key) {
            crate::marks::look(value, format!("/{key}"), MOST, &mut out);
        }
    }
    out.extend(notes);
    out.truncate(MOST);
    out
}

/// What the reader does to get the numbers of pages.
pub(crate) const FILL_IN: &str = "tell the reader: to get the page numbers, open the file in Word and answer Yes when it asks whether to update the fields, or later select all (Ctrl+A, on a Mac Cmd+A) and press F9, and update the entire table if Word asks";

/// A list of pages whose numbers are not known before Word lays them out.
fn unnumbered(path: String) -> Problem {
    Problem {
        path,
        message: "has no page numbers until Word fills them in: Hieratic does not lay out pages"
            .into(),
        hint: Some(FILL_IN.into()),
    }
}

/// A property and its name as it is written, which can be with "-".
fn get<'v>(map: &'v Map<String, Value>, key: &str) -> Option<(&'v String, &'v Value)> {
    map.get_key_value(key)
        .or_else(|| map.get_key_value(&key.replace('_', "-")))
}

/// A name as a step of a JSON Pointer.
pub(crate) fn pointer(key: &str) -> String {
    key.replace('~', "~0").replace('/', "~1")
}

#[derive(Default)]
struct Found {
    /// The styles whose paragraphs a table of contents lists.
    listed: BTreeSet<String>,
    /// There is a template, whose styles may do so as well.
    template: bool,
    /// The text is looked at, and not a header or a note.
    in_text: bool,
    /// Where "numbered": true stands.
    numbered: Vec<String>,
    /// Where tables of contents stand, and how many levels they list.
    contents: Vec<(String, u64)>,
    /// Where lists of figures and indexes stand.
    numbers: Vec<String>,
    /// The highest level of a heading.
    top: Option<u64>,
    /// References: where each stands, its label and its form.
    refs: Vec<(String, String, String)>,
    /// The labels of what has no name: tables and bare figures (`false`), and paragraphs
    /// (`true`), which have a text.
    nameless: BTreeMap<String, bool>,
}

impl Found {
    /// The references that show a page, told once at the first of them.
    fn pages(&self) -> Option<Problem> {
        let mut paths = self.refs.iter().filter(|(_, to, form)| {
            form == "page"
                || self
                    .nameless
                    .get(to)
                    .is_some_and(|has_text| !(*has_text && form == "text"))
        });
        let path = paths.next()?.0.clone();
        let more = match paths.count() {
            0 => String::new(),
            1 => ", and so does another reference".to_owned(),
            n => format!(", and so do {n} other references"),
        };
        Some(Problem {
            path,
            message: format!(
                "shows the name of what it refers to, or \"…\", in place of the page until Word fills in the number{more}: Hieratic does not lay out pages"
            ),
            hint: Some(FILL_IN.into()),
        })
    }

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
                self.element(map, &path);
                let in_text = self.in_text;
                for (key, value) in map {
                    if value.is_array() || value.is_object() {
                        // The headers of a section are no text.
                        self.in_text = in_text && key != "page";
                        self.walk(value, format!("{path}/{}", pointer(key)));
                    }
                }
                self.in_text = in_text;
            }
            _ => {}
        }
    }

    fn element(&mut self, map: &Map<String, Value>, path: &str) {
        let number = |key: &str, usual: u64| {
            let given = get(map, key).and_then(|(_, v)| v.as_f64());
            given.map_or(usual, |n| n as u64)
        };
        let given = |key: &str| get(map, key).is_some_and(|(_, v)| !v.is_null());
        let style = map.get("style").and_then(Value::as_str);
        let tag = map.get("type").and_then(Value::as_str);
        let tag = tag.map(crate::model::block_tag);
        let tag = tag.as_deref();
        let mut level = None;
        match tag {
            Some("heading") if map.get("outlined") != Some(&Value::Bool(false)) => {
                level = Some(number("level", 1));
            }
            Some("toc") if !given("target") && self.contents.len() < MOST => {
                self.contents.push((path.to_owned(), number("depth", 3)));
            }
            Some("toc" | "index") if self.numbers.len() < MOST => {
                self.numbers.push(path.to_owned());
            }
            Some("ref") => {
                let said = |key| get(map, key).and_then(|(_, v)| v.as_str());
                if let Some(to) = said("to") {
                    let to = to.trim_start_matches('#').to_owned();
                    let form = said("form").unwrap_or_default().trim().to_lowercase();
                    self.refs.push((path.to_owned(), to, form));
                }
            }
            Some("table" | "paragraph") => {
                if let Some(label) = map.get("label").and_then(Value::as_str) {
                    let has_text = tag != Some("table");
                    self.nameless.insert(label.to_owned(), has_text);
                }
            }
            // A figure without number and caption.
            Some("figure")
                if !given("caption")
                    && map.get("numbering").and_then(Value::as_str) == Some("none") =>
            {
                if let Some(label) = map.get("label").and_then(Value::as_str) {
                    self.nameless.insert(label.to_owned(), false);
                }
            }
            _ => {}
        }
        if given("outline_level") {
            level = Some(number("outline_level", 1));
        }
        // How high it stands is left open.
        if tag != Some("heading") && style.is_some_and(|s| self.template || self.listed.contains(s))
        {
            level = Some(1);
        }
        if self.in_text
            && let Some(level) = level
        {
            self.top = Some(self.top.map_or(level, |top| top.min(level)));
        }
        // A style of a template can have a number of its own.
        if map.get("numbered") == Some(&Value::Bool(true))
            && !(self.template && style.is_some())
            && self.numbered.len() < MOST
        {
            self.numbered.push(format!("{path}/numbered"));
        }
    }
}

/// The styles of the document, and those of headings, whose paragraphs are
/// listed in a table of contents.
fn listed_styles(doc: &Document) -> BTreeSet<String> {
    let heading = |name: &str| {
        name.strip_prefix("heading")
            .is_some_and(|n| n.is_empty() || n.parse::<u8>().is_ok())
    };
    let mut out: BTreeSet<String> = (1..=9).map(|n| format!("heading{n}")).collect();
    for name in doc.styles.keys() {
        let mut at = Some(name);
        for _ in 0..=doc.styles.len() {
            let Some(name_at) = at else { break };
            let style = doc.styles.get(name_at);
            if heading(name_at) || style.is_some_and(|s| s.par.outline_level.is_some()) {
                out.insert(name.clone());
                break;
            }
            at = style.and_then(|s| s.extends.as_ref());
        }
    }
    out
}

/// Whether the document or its template numbers the headings.
fn headings_numbered(doc: &Document) -> bool {
    if doc
        .styles
        .get("heading")
        .is_some_and(|s| s.numbering.is_some())
    {
        return true;
    }
    let Some(styles) = doc.template().and_then(|t| t.styles.as_ref()) else {
        return false;
    };
    let value = |e: &Element, name: &str| e.child(name)?.attr("w:val").map(str::to_owned);
    let known: BTreeMap<&str, &Element> = styles
        .elements()
        .filter_map(|e| Some((e.attr("w:styleId")?, e)))
        .collect();
    let is_heading = |e: &Element| {
        value(e, "w:name").is_some_and(|n| n.to_ascii_lowercase().starts_with("heading"))
    };
    known.values().filter(|e| is_heading(e)).any(|style| {
        let mut at = Some(*style);
        for _ in 0..50 {
            let Some(e) = at else { break };
            if e.child("w:pPr")
                .is_some_and(|p| p.child("w:numPr").is_some())
            {
                return true;
            }
            at = value(e, "w:basedOn").and_then(|id| known.get(id.as_str()).copied());
        }
        false
    })
}
