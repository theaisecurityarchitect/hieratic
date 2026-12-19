//! New content in table cells, headers and footers of an existing file,
//! and changes there by number.

mod common;

use common::{Package, text_of};
use hieratic::xml::Element;
use hieratic::{Files, Limits, Options};

const PNG: &[u8] = include_bytes!("../../../examples/assets/logo.png");

const BASE: &str = r##"{"hieratic": 1, "lang": "en-GB",
  "page": {"width": "200mm", "margin": {"left": "20mm", "right": "20mm"},
    "header": ["Head one", {"type": "table", "columns": ["40mm", "1fr"], "rows": [["logo", "address"]]}, "Head end"],
    "first_header": ["First head"],
    "footer": ["Foot"]},
  "content": [
    "Start.",
    {"type": "table", "columns": ["50mm", "1fr"], "header": [["Item", "Price"]],
     "rows": [["Desk", "320"], [{"rowspan": 2, "content": "Chair"}, "140"], ["150"]]},
    "End."]}"##;

fn base() -> Vec<u8> {
    hieratic::render(BASE.as_bytes(), &Options::default()).unwrap_or_else(|e| panic!("{e}"))
}

fn try_edit(file: &[u8], rest: &str) -> Result<Vec<u8>, Vec<String>> {
    let mut files = Files::new();
    files.insert("f.docx", file.to_vec());
    files.insert("logo.png", PNG.to_vec());
    let options = Options {
        files,
        ..Options::default()
    };
    let json = format!(r#"{{"hieratic": 1, "edit": "f.docx", {rest}}}"#);
    hieratic::render(json.as_bytes(), &options)
        .map_err(|e| e.problems().iter().map(ToString::to_string).collect())
}

fn edit(file: &[u8], rest: &str) -> Package {
    let p = Package::open(&try_edit(file, rest).unwrap_or_else(|e| panic!("{e:?}")));
    p.assert_sound();
    for (name, data) in &p.parts {
        assert!(!data.contains(&1u8) || !name.ends_with(".xml"), "{name}");
    }
    p
}

fn one_problem(file: &[u8], changes: &str, piece: &str) {
    let found = try_edit(file, &format!(r#""changes": [{changes}]"#)).expect_err(piece);
    assert!(
        found.len() == 1 && found[0].contains(piece),
        "expected only \"{piece}\" in {found:?}"
    );
}

/// The root of the header or footer that holds this text.
fn part(p: &Package, text: &str) -> (String, Element) {
    p.parts
        .keys()
        .filter(|n| n.starts_with("word/header") || n.starts_with("word/footer"))
        .map(|n| (n.clone(), p.xml(n)))
        .find(|(_, root)| all_text(root).contains(text))
        .unwrap_or_else(|| panic!("no part holds {text}"))
}

fn all_text(e: &Element) -> String {
    text_of(e)
}

fn cell(table: &Element, row: usize, cell: usize) -> &Element {
    let rows: Vec<&Element> = table.elements().filter(|e| e.name == "w:tr").collect();
    rows[row - 1]
        .elements()
        .filter(|e| e.name == "w:tc")
        .nth(cell - 1)
        .unwrap()
}

#[test]
fn inspect_names_headers_and_footers() {
    let found = hieratic::inspect(&base(), &Limits::default()).unwrap();
    let headers = found["headers"].as_array().unwrap();
    assert_eq!(headers.len(), 2);
    let usual = headers
        .iter()
        .find(|h| h["pages"][0] == "section 1")
        .unwrap();
    assert_eq!(usual["blocks"].as_array().unwrap().len(), 3);
    assert_eq!(usual["tables"][0]["cells"][0][0], "logo");
    let first = headers
        .iter()
        .find(|h| h["pages"][0] == "first page of section 1")
        .unwrap();
    assert_eq!(first["blocks"][0]["text"], "First head");
    assert!(found["footers"][0]["in"] == "footer 1");
}

/// The name under which a header is called.
fn named(file: &[u8], pages: &str) -> String {
    let found = hieratic::inspect(file, &Limits::default()).unwrap();
    found["headers"]
        .as_array()
        .unwrap()
        .iter()
        .find(|h| h["pages"][0] == pages)
        .unwrap()["in"]
        .as_str()
        .unwrap()
        .to_owned()
}

#[test]
fn a_cell_takes_content() {
    let p = edit(
        &base(),
        r#""changes": [
          {"table": 1, "row": 2, "cell": 1, "content": [
            {"type": "image", "src": "logo.png", "alt": "Logo", "width": "100%"},
            {"type": "list", "items": ["one", "two"]},
            {"type": "table", "rows": [["in"]]}]},
          {"table": 1, "row": 2, "cell": 2, "text": "330"},
          {"table": 1, "row": 3, "cell": 1, "content": []}]"#,
    );
    let document = p.document();
    let table = document.child("w:body").unwrap().child("w:tbl").unwrap();
    let first = cell(table, 2, 1);
    assert_eq!(first.descendants("w:drawing").len(), 1);
    assert_eq!(first.descendants("w:numPr").len(), 2);
    assert_eq!(first.descendants("w:tbl").len(), 1);
    // The cell ends with a paragraph, and the picture is as wide as it.
    assert_eq!(first.elements().last().unwrap().name, "w:p");
    let wide: f64 = first.descendants("wp:extent")[0]
        .attr("cx")
        .unwrap()
        .parse()
        .unwrap();
    assert!(wide / 36_000.0 <= 50.0 && wide / 36_000.0 > 40.0, "{wide}");
    assert_eq!(all_text(cell(table, 2, 2)), "330");
    assert_eq!(all_text(cell(table, 3, 1)), "");
    assert_eq!(all_text(cell(table, 3, 2)), "140");
}

#[test]
fn headers_take_content_and_changes_by_number() {
    let file = base();
    let usual = named(&file, "section 1");
    let first = named(&file, "first page of section 1");
    let p = edit(
        &file,
        &format!(
            r#""changes": [
          {{"in": "{usual}", "table": 1, "row": 1, "cell": 1, "content":
            {{"type": "image", "src": "logo.png", "alt": "Logo", "height": "8mm"}}}},
          {{"in": "{usual}", "block": 3, "text": "New end"}},
          {{"in": "{usual}", "after": 1, "add": ["Added"]}},
          {{"in": "{first}", "block": 1, "content": [["See ", {{"type": "link", "to": "https://example.org", "text": "us"}}]]}},
          {{"in": "footer", "content": [{{"type": "table", "rows": [["a", "b"]]}}]}},
          {{"block": 1, "content": {{"type": "image", "src": "logo.png", "alt": "Logo", "height": "8mm"}}}}]"#
        ),
    );
    let (name, root) = part(&p, "Head one");
    let names: Vec<String> = root.elements().map(all_text).collect();
    assert_eq!(names, ["Head one", "Added", "address", "New end"]);
    let picture = root.descendants("a:blip")[0]
        .attr("r:embed")
        .unwrap()
        .to_owned();
    let rels = |name: &str| {
        let file = name.rsplit('/').next().unwrap();
        p.xml(&format!("word/_rels/{file}.rels"))
    };
    let target = |name: &str, id: &str| {
        rels(name)
            .elements()
            .find(|r| r.attr("Id") == Some(id))
            .and_then(|r| r.attr("Target").map(str::to_owned))
            .unwrap()
    };
    let there = target(&name, &picture);
    assert!(there.starts_with("media/"), "{there}");
    // The picture is in the file once, and the document uses it too.
    let document = p.document();
    let own = document.descendants("a:blip")[0].attr("r:embed").unwrap();
    assert_eq!(target("word/document.xml", own), there);
    let (name, root) = part(&p, "See us");
    let link = root.descendants("w:hyperlink")[0].attr("r:id").unwrap();
    assert_eq!(target(&name, link), "https://example.org");
    let (_, foot) = part(&p, "Foot");
    assert_eq!(foot.elements().last().unwrap().name, "w:p");
    assert_eq!(foot.descendants("w:tbl").len(), 1);
}

#[test]
fn bookmarks_and_controls_there_take_content() {
    let json = r#"{"hieratic": 1, "page": {"header": [
        {"type": "control", "tag": "head", "content": ["old"]}]},
      "content": [{"type": "table", "rows": [[{"content": [{"type": "paragraph", "label": "spot", "text": "PLACE"}]}, "b"],
        [{"content": [{"type": "control", "tag": "cell", "content": ["old"]}]}, "d"]]}, "End"]}"#;
    let file =
        hieratic::render(json.as_bytes(), &Options::default()).unwrap_or_else(|e| panic!("{e}"));
    let image = r#"{"type": "image", "src": "logo.png", "alt": "Logo", "width": "100%"}"#;
    let p = edit(
        &file,
        &format!(
            r#""changes": [{{"control": "head", "content": [{image}, {{"type": "table", "rows": [["x"]]}}]}},
              {{"control": "cell", "content": [{{"type": "table", "rows": [["y"]]}}]}},
              {{"bookmark": "spot", "content": [{image}, "Text"]}}]"#
        ),
    );
    let document = p.document();
    let table = document.child("w:body").unwrap().child("w:tbl").unwrap();
    assert_eq!(all_text(cell(table, 1, 1)), "Text");
    assert_eq!(cell(table, 1, 1).descendants("w:drawing").len(), 1);
    assert_eq!(all_text(cell(table, 2, 1)), "y");
    let (_, head) = part(&p, "x");
    let wide = |e: &Element| -> f64 {
        e.descendants("wp:extent")[0]
            .attr("cx")
            .unwrap()
            .parse::<f64>()
            .unwrap()
            / 36_000.0
    };
    // As wide as the cell, and as wide as the page.
    assert!(wide(cell(table, 1, 1)) < 80.0);
    assert!(wide(&head) > 150.0);
}

#[test]
fn tracked_changes_there() {
    let file = base();
    let usual = named(&file, "section 1");
    let changes = format!(
        r#"[{{"in": "{usual}", "after": 1, "content": ["New in the head"]}},
            {{"table": 1, "row": 2, "cell": 1, "content": ["Table", "of oak"]}}]"#
    );
    let tracked = try_edit(
        &file,
        &format!(r#""track_changes": true, "changes": {changes}"#),
    )
    .unwrap();
    let p = Package::open(&tracked);
    p.assert_sound();
    let (_, head) = part(&p, "New in the head");
    assert!(!head.descendants("w:ins").is_empty());
    // Rejected in the header only, the cell keeps its changes.
    let p = edit(
        &tracked,
        &format!(r#""changes": [{{"reject": true, "in": "{usual}"}}]"#),
    );
    let (_, head) = part(&p, "Head one");
    assert!(head.descendants("w:ins").is_empty());
    assert!(!all_text(&head).contains("New in"));
    assert!(!p.document().descendants("w:ins").is_empty());
    let p = edit(&tracked, r#""changes": [{"accept": true}]"#);
    assert!(all_text(&p.document()).contains("Tableof oak"));
    let p = edit(
        &tracked,
        &format!(r#""changes": [{{"accept": true, "in": "{usual}", "block": 2}}]"#),
    );
    let (_, head) = part(&p, "New in the head");
    assert!(head.descendants("w:ins").is_empty());
}

#[test]
fn mistakes_there_are_told() {
    let file = base();
    for (changes, piece) in [
        (
            r#"{"in": "header", "block": 1, "text": "x"}"#,
            "has 2 headers",
        ),
        (
            r#"{"in": "header 3", "block": 1, "text": "x"}"#,
            "there is no header 3",
        ),
        (r#"{"in": "footer", "block": 9, "text": "x"}"#, "no block 9"),
        (
            r#"{"in": "margin", "block": 1, "text": "x"}"#,
            "a part of the file",
        ),
        (r#"{"in": "footer", "replace": {"a": "b"}}"#, "\"in\""),
        (
            r#"{"in": "footer", "content": [["a", {"type": "footnote", "content": "n"}]]}"#,
            "a note cannot stand",
        ),
        (
            r#"{"table": 1, "row": 2, "cell": 3, "content": ["x"]}"#,
            "no cell 3",
        ),
        (
            r#"{"table": 1, "row": 4, "cell": 1, "content": ["x"]}"#,
            "joined with the cell above",
        ),
        (
            r#"{"table": 1, "row": 2, "content": ["x"]}"#,
            "goes into one cell",
        ),
        (r#"{"table": 1, "row": 2, "cell": 1}"#, "goes with a text"),
        (
            r#"{"table": 1, "row": 2, "cell": 1, "text": "x", "content": ["x"]}"#,
            "does not go with",
        ),
        (
            r#"{"table": 1, "row": 2, "cell": 1, "cells": ["x"]}"#,
            "goes with a text",
        ),
        (r#"{"table": 1, "row": 2, "text": "x"}"#, "goes with a text"),
    ] {
        one_problem(&file, changes, piece);
    }
    let marked = r#"{"hieratic": 1, "page": {"header": [
        {"type": "control", "tag": "head", "content": ["old"]}]}, "content": ["a"]}"#;
    let file = hieratic::render(marked.as_bytes(), &Options::default()).unwrap();
    one_problem(
        &file,
        r#"{"control": "head", "content": [["a", {"type": "footnote", "content": "n"}]]}"#,
        "cannot hold a note",
    );
}
