//! What the fourth review found: watermarks that showed through into
//! other sections, texts that changed on their way into the file, and
//! messages that came twice.

mod common;

use common::Package;
use hieratic::picture::solid_png;
use hieratic::{Files, Options};

fn options() -> Options {
    let mut files = Files::new();
    files.insert("logo.png", solid_png(200, 100, [10, 90, 160, 255]));
    Options {
        files,
        ..Options::default()
    }
}

fn render(json: &str) -> Package {
    let bytes = hieratic::render(json.as_bytes(), &options()).unwrap_or_else(|e| panic!("{e}"));
    let p = Package::open(&bytes);
    p.assert_sound();
    p
}

fn problems(json: &str) -> Vec<String> {
    match hieratic::render(json.as_bytes(), &options()) {
        Ok(_) => Vec::new(),
        Err(e) => e.problems().iter().map(ToString::to_string).collect(),
    }
}

fn one_problem(json: &str, piece: &str) {
    let found = problems(json);
    assert!(
        found.len() == 1 && found[0].contains(piece),
        "expected only \"{piece}\" in {found:?}"
    );
}

/// For every section in turn: whether the header of its usual pages
/// carries a watermark. `None` where the section names no header and so
/// takes the one of the section before.
fn marked_sections(p: &Package) -> Vec<Option<bool>> {
    let rels = p.xml("word/_rels/document.xml.rels");
    let document = p.document();
    document
        .descendants("w:sectPr")
        .iter()
        .map(|section| {
            let reference = section
                .descendants("w:headerReference")
                .into_iter()
                .find(|r| r.attr("w:type") == Some("default"))?;
            let id = reference.attr("r:id").unwrap();
            let target = rels
                .descendants("Relationship")
                .into_iter()
                .find(|r| r.attr("Id") == Some(id))
                .unwrap()
                .attr("Target")
                .unwrap()
                .to_owned();
            let header = p.xml(&format!("word/{target}"));
            Some(
                !header.descendants("v:shape").is_empty()
                    || !header.descendants("wp:anchor").is_empty(),
            )
        })
        .collect()
}

#[test]
fn a_watermark_stays_in_its_section() {
    // No header anywhere: the section without a watermark would take the
    // header of the one before, and the watermark with it.
    let p = render(
        r#"{"hieratic": 1, "page": {"watermark": "DRAFT"},
        "content": [
            {"type": "paragraph", "text": "a"},
            {"type": "section", "page": {"watermark": false}, "content": [{"type": "paragraph", "text": "b"}]},
            {"type": "section", "content": [{"type": "paragraph", "text": "c"}]}
        ]}"#,
    );
    assert_eq!(
        marked_sections(&p),
        [Some(true), Some(false), Some(true)],
        "{}",
        p.document().descendants("w:sectPr").len()
    );
    // The other way round: only the second section has one.
    let p = render(
        r#"{"hieratic": 1,
        "content": [
            {"type": "paragraph", "text": "a"},
            {"type": "section", "page": {"watermark": {"src": "logo.png"}}, "content": [{"type": "paragraph", "text": "b"}]},
            {"type": "section", "page": {"watermark": false}, "content": [{"type": "paragraph", "text": "c"}]},
            {"type": "paragraph", "text": "d"}
        ]}"#,
    );
    let found = marked_sections(&p);
    assert_eq!(found.iter().filter(|m| **m == Some(true)).count(), 1);
    assert!(found.iter().all(Option::is_some), "{found:?}");
    assert_eq!(found[1], Some(true), "{found:?}");
    // A document without any watermark gets no headers for it.
    let p = render(
        r#"{"hieratic": 1, "content": [{"type": "paragraph", "text": "a"},
        {"type": "section", "content": [{"type": "paragraph", "text": "b"}]}]}"#,
    );
    assert!(!p.parts.keys().any(|n| n.starts_with("word/header")));
}

#[test]
fn a_watermark_says_what_was_written() {
    // Words the writer once used for itself stay as they are.
    for text in ["WATERMARKNUMBER", "NUMBER 1", "a <b> & \"c\"", "watermark"] {
        let json = serde_json::json!({"hieratic": 1, "page": {"watermark": {"text": text, "font": "A \"B\" <C>"}},
            "content": [{"type": "paragraph", "text": "WATERMARKNUMBER"}]})
        .to_string();
        let p = render(&json);
        let header = p
            .parts
            .keys()
            .find(|n| n.starts_with("word/header") && n.ends_with(".xml"))
            .unwrap()
            .clone();
        let xml = p.xml(&header);
        let path = &xml.descendants("v:textpath")[1];
        assert_eq!(path.attr("string"), Some(text));
        let shape = &xml.descendants("v:shape")[0];
        let id = shape.attr("id").unwrap();
        assert!(
            id.strip_prefix("PowerPlusWaterMarkObject")
                .is_some_and(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit())),
            "{id}"
        );
        assert!(p.text().contains("WATERMARKNUMBER"));
    }
}

#[test]
fn one_mistake_one_message() {
    let doc = |mark: &str| {
        format!(r#"{{"hieratic": 1, "page": {{"watermark": {mark}}}, "content": []}}"#)
    };
    one_problem(&doc("{}"), "needs a \"text\"");
    one_problem(&doc(r#"{"color": "red"}"#), "needs a \"text\"");
    one_problem(&doc("true"), "a watermark");
    one_problem(&doc(r#""""#), "1 to 200 characters");
    // Signs that cannot be seen, or that turn the text around.
    for hidden in [
        "\\u202E", "\\u2028", "\\u2029", "\\u200B", "\\uFEFF", "\\uFFFE",
    ] {
        one_problem(&doc(&format!(r#""DRA{hidden}FT""#)), "to be seen");
        one_problem(
            &doc(&format!(r#"{{"text": "DRAFT", "font": "Ari{hidden}al"}}"#)),
            "name of a font",
        );
    }
    one_problem(
        r#"{"hieratic": 1, "info": {"custom": {"a": "x"}}, "content": [
            {"type": "paragraph", "text": [{"type": "field", "name": "property", "property": 7}]}]}"#,
        "the name of a property is a text",
    );
}

#[test]
fn words_that_were_never_written_down_are_gone() {
    // Each thing has one word.
    let found = problems(
        r#"{"hieratic": 1, "info": {"custom": {"a": "x"}}, "content": [
            {"type": "paragraph", "text": [{"type": "field", "name": "custom", "property": "a"}]}]}"#,
    );
    assert_eq!(found.len(), 1, "{found:?}");
    let found = problems(r#"{"hieratic": 1, "protect": "readonly", "content": []}"#);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].contains("read_only"), "{found:?}");
}

#[test]
fn what_a_file_cannot_hold_is_refused() {
    let doc = |custom: &str| {
        format!(r#"{{"hieratic": 1, "info": {{"custom": {custom}}}, "content": []}}"#)
    };
    one_problem(&doc(r#"{"a\uFFFEb": "x"}"#), "the name of a property");
    one_problem(&doc(r#"{"a": "x\uFFFFy"}"#), "the text of a property");
    one_problem(
        r#"{"hieratic": 1, "content": [{"type": "paragraph", "text": [
            {"type": "control", "kind": "choice", "options": ["a\uFFFEb"]}]}]}"#,
        "a choice has",
    );
    one_problem(
        r#"{"hieratic": 1, "content": [{"type": "paragraph", "text": [
            {"type": "control", "title": "a\uFFFEb"}]}]}"#,
        "characters on one line",
    );
}

#[test]
fn numbers_are_written_short() {
    let p = render(
        r#"{"hieratic": 1, "info": {"custom": {"big": 1e300, "small": 1.5e-200, "nought": -0.0,
            "plain": 2.5, "long": 123456789012.25, "whole": 7, "wide": 4000000000}},
        "content": [{"type": "paragraph", "text": [
            {"type": "field", "name": "property", "property": "big"}, " ",
            {"type": "field", "name": "property", "property": "nought"}]}]}"#,
    );
    let custom = p.xml("docProps/custom.xml");
    let mut found = std::collections::BTreeMap::new();
    for property in custom.descendants("property") {
        let value = property.text();
        assert!(value.len() <= 24, "{value}");
        found.insert(property.attr("name").unwrap().to_owned(), value);
    }
    assert_eq!(found["big"], "1e300");
    assert_eq!(found["small"], "1.5e-200");
    assert_eq!(found["nought"], "0");
    assert_eq!(found["plain"], "2.5");
    assert_eq!(found["long"], "123456789012.25");
    assert_eq!(found["whole"], "7");
    assert_eq!(found["wide"], "4000000000");
    assert!(p.text().contains("1e300 0"), "{}", p.text());
}

#[test]
fn the_schema_says_what_is_checked() {
    let schema = hieratic::Document::json_schema();
    let defs = &schema["$defs"];
    let mark = defs["Watermark"]["anyOf"]
        .as_array()
        .or_else(|| defs["PageSetup"]["properties"]["watermark"]["anyOf"].as_array())
        .expect("the watermark in the schema");
    assert!(mark.iter().any(|m| m["const"] == false));
    assert!(!mark.iter().any(|m| m["type"] == "boolean"));
    assert!(
        mark.iter()
            .any(|m| m["type"] == "string" && m["maxLength"] == 200)
    );
    let picture = mark
        .iter()
        .find(|m| m["required"][0] == "src")
        .expect("the picture");
    assert_eq!(picture["properties"]["opacity"]["maximum"], 1);
    assert_eq!(picture["properties"]["rotate"]["minimum"], -360);
    assert_eq!(defs["Info"]["properties"]["custom"]["maxProperties"], 200);
    assert_eq!(
        defs["WatermarkText"]["properties"]["text"]["maxLength"],
        200
    );
    let text = schema.to_string();
    assert!(!text.contains("readonly"));
}

#[test]
fn a_watermark_never_names_the_size_word_reads_as_another() {
    // Named 1 pt, Word for the Mac sets the text at 36 pt and breaks it.
    for text in ["DRAFT", "WATERMARKNUMBER and more words", &"M".repeat(200)] {
        let json = serde_json::json!({"hieratic": 1, "page": {"watermark": text}, "content": []})
            .to_string();
        let p = render(&json);
        let xml = p.xml("word/header1.xml");
        let style = xml.descendants("v:textpath")[1]
            .attr("style")
            .unwrap()
            .to_owned();
        let size: f64 = style
            .rsplit_once("font-size:")
            .and_then(|(_, s)| s.split("pt").next())
            .and_then(|s| s.parse().ok())
            .unwrap();
        assert!((2.0..=36.0).contains(&size), "{style}");
    }
}
