//! What is told about a document that is good: signs of Markdown, and lists
//! of pages without their numbers. And what the language says to Word.

mod common;

use common::Package;
use hieratic::{Files, Options};

fn told_with(json: &str, options: &Options) -> Vec<String> {
    hieratic::examine(json.as_bytes(), options)
        .unwrap_or_else(|e| panic!("{e}"))
        .iter()
        .map(ToString::to_string)
        .collect()
}

fn told(content: &str) -> Vec<String> {
    let json = format!(r#"{{"hieratic": 1, "content": {content}}}"#);
    told_with(&json, &Options::default())
}

#[test]
fn markdown_is_told_with_its_place() {
    let found = told(r##"["# Report", "- **bold** point"]"##);
    assert_eq!(found.len(), 3, "{found:?}");
    assert!(found[0].starts_with("/content/0: \"#\" is printed as it stands"));
    assert!(
        found[1].starts_with("/content/1: \"-\" ") && found[2].starts_with("/content/1: \"**\" ")
    );
    for (content, path) in [
        (
            r#"[{"type": "paragraph", "text": "a **b** c"}]"#,
            "/content/0/text",
        ),
        (
            r###"[{"type": "heading", "text": "## A"}]"###,
            "/content/0/text",
        ),
        (
            r#"[["a ", {"type": "emph", "text": "**b**"}]]"#,
            "/content/0/1/text",
        ),
        (
            r#"[{"type": "list", "items": ["a", "- b"]}]"#,
            "/content/0/items/1",
        ),
        (
            r#"[{"type": "table", "rows": [["a", {"content": "**b**"}]]}]"#,
            "/content/0/rows/0/1/content",
        ),
        (r#""**all**""#, "/content"),
    ] {
        let found = told(content);
        assert!(
            found.len() == 1 && found[0].starts_with(&format!("{path}: ")),
            "{content}: {found:?}"
        );
    }
    let page = r#"{"hieratic": 1, "page": {"footer": "**x**"}, "content": ["a"]}"#;
    assert!(told_with(page, &Options::default())[0].starts_with("/page/footer: "));
    // A flood of them is bounded.
    let many = format!("[{}\"a\"]", "\"**a**\",".repeat(1000));
    assert_eq!(told(&many).len(), 50);
}

#[test]
fn sources_and_cells_are_no_markdown() {
    for content in [
        r##"[{"type": "code", "text": "# a\n**b** `c`"}]"##,
        r##"[["Call ", {"type": "code", "text": "**kwargs**"}]]"##,
        r##"[{"type": "table", "header": [["# of items"]], "rows": [["- none"]]}]"##,
        r##"[["Item ", "# 5", {"type": "strong", "text": "- so"}]]"##,
        r##"[{"type": "barcode", "kind": "qr", "value": "**a**"}]"##,
    ] {
        let found = told(content);
        assert!(found.is_empty(), "{content}: {found:?}");
    }
}

#[test]
fn markdown_in_changes_is_told() {
    let letter = br#"{"hieratic": 1, "content": ["Old", "Dear **Ada**", {"type": "table", "rows": [["a"]]}]}"#;
    let letter = hieratic::render(letter, &Options::default()).unwrap();
    let mut files = Files::new();
    files.insert("a.docx", letter);
    let options = Options {
        files,
        ..Options::default()
    };
    let found = told_with(
        r##"{"hieratic": 1, "edit": "a.docx", "changes": [
            {"block": 1, "text": "# New"},
            {"replace": {"**Ada**": "Bob", "Dear": "**Dear**"}},
            {"table": 1, "row": 1, "cells": ["**a**"]},
            {"table": 1, "add": [["# of a"], ["**b**"]]},
            {"after": 2, "content": ["fine", "- b"]}
        ]}"##,
        &options,
    );
    let paths: Vec<&str> = found
        .iter()
        .map(|f| f.split(": ").next().unwrap())
        .collect();
    let wanted = [
        "/changes/0/text",
        "/changes/1/replace/Dear",
        "/changes/2/cells/0",
        "/changes/3/add/1/0",
        "/changes/4/content/1",
    ];
    assert_eq!(paths, wanted, "{found:?}");
}

#[test]
fn lists_of_pages_tell_that_word_fills_in_the_numbers() {
    let found = told(
        r#"[{"type": "toc"}, {"type": "toc", "target": "figure"}, {"type": "heading", "text": "A"},
            [{"type": "index_entry", "text": "b"}], {"type": "index"},
            {"type": "figure", "caption": "C", "content": "d"}]"#,
    );
    assert_eq!(found.len(), 3, "{found:?}");
    for (found, path) in found.iter().zip(["/content/0", "/content/1", "/content/4"]) {
        assert!(
            found.starts_with(&format!("{path}: has no page numbers until Word")),
            "{found}"
        );
    }
    // One that stays empty has something else to be told.
    let found = told(r#"[{"type": "toc"}, "a"]"#);
    assert!(
        found.len() == 1 && found[0].contains("stays empty"),
        "{found:?}"
    );
    // What has no effect comes first.
    let found = told(r#"[{"type": "toc"}, {"type": "heading", "text": "A", "numbered": true}]"#);
    assert!(
        found.len() == 2 && found[0].contains("no effect"),
        "{found:?}"
    );
}

#[test]
fn the_language_says_the_signs_of_numbers_and_lists() {
    for (lang, decimal, list) in [
        (r#""lang": "de-DE","#, ",", ";"),
        (r#""lang": "de","#, ",", ";"),
        (r#""lang": "de-AT","#, ",", ";"),
        (r#""lang": "de-CH","#, ".", ";"),
        (r#""lang": "de", "region": "CH","#, ".", ";"),
        (r#""lang": "fr-FR","#, ",", ";"),
        (r#""lang": "en-GB","#, ".", ","),
        (r#""lang": "ja","#, ".", ","),
        ("", ".", ","),
    ] {
        let json = format!(r#"{{"hieratic": 1, {lang} "content": ["a"]}}"#);
        let file = hieratic::render(json.as_bytes(), &Options::default()).unwrap();
        let settings = Package::open(&file).raw("word/settings.xml");
        for (name, sign) in [("decimalSymbol", decimal), ("listSeparator", list)] {
            let wanted = format!("<w:{name} w:val=\"{sign}\"/>");
            assert!(settings.contains(&wanted), "{lang} {wanted}");
        }
    }
}
