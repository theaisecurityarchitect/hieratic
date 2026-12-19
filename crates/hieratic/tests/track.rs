//! Tracked changes of whole blocks, rows of tables and of the look.

mod common;

use common::{problems, render_content, text_of};
use hieratic::xml::Element;

#[track_caller]
fn refused(content: &str, path: &str, piece: &str) {
    let found = problems(&format!(r#"{{"hieratic": 1, "content": {content}}}"#));
    assert!(
        found.len() == 1 && found[0].contains(path) && found[0].contains(piece),
        "expected only \"{path}\" with \"{piece}\" in {found:?}"
    );
}

/// Whether the end of a paragraph is marked, and every run in it.
fn marked(p: &Element, name: &str) -> bool {
    let end = p
        .child("w:pPr")
        .and_then(|pr| pr.child("w:rPr"))
        .and_then(|r| r.elements().next())
        .is_some_and(|e| e.name == name);
    let inside: usize = p
        .descendants(name)
        .iter()
        .map(|m| m.descendants("w:r").len())
        .sum();
    end && inside == p.descendants("w:r").len()
}

#[test]
fn blocks_are_marked() {
    let p = render_content(
        r#"[{"type": "toc"}, "same",
        {"type": "inserted", "author": "Ada", "date": "2026-12-01", "content": [
            {"type": "heading", "text": "New part"},
            ["With ", {"type": "link", "to": "https://example.org", "text": "a link"}, {"type": "footnote", "text": "n"}, {"type": "control", "value": "c"}],
            {"type": "list", "items": ["x"]},
            {"type": "table", "rows": [["y"]]}]},
        {"type": "deleted", "content": [{"type": "heading", "text": "Old part"}, {"type": "table", "rows": [["z"]]}]},
        {"type": "list", "items": [[{"type": "inserted", "content": ["item"]}]]}, "end"]"#,
    );
    let doc = p.document();
    let body: Vec<&Element> = doc.descendants("w:p");
    let of = |text: &str| {
        *body
            .iter()
            .rfind(|p| p.text().contains(text))
            .unwrap_or_else(|| panic!("{text}"))
    };
    for text in ["New part", "With ", "x", "y", "item"] {
        assert!(marked(of(text), "w:ins"), "{text}");
    }
    for text in ["Old part", "z"] {
        assert!(marked(of(text), "w:del"), "{text}");
        assert!(of(text).descendants("w:t").is_empty(), "{text}");
    }
    assert!(!of("item").descendants("w:numPr").is_empty());
    let rows: Vec<&str> = doc
        .descendants("w:trPr")
        .iter()
        .map(|r| r.elements().last().unwrap().name.as_str())
        .collect();
    assert_eq!(rows, ["w:ins", "w:del"]);
    let ins = of("New part").descendants("w:ins")[0];
    assert_eq!(ins.attr("w:author"), Some("Ada"));
    assert_eq!(ins.attr("w:date"), Some("2026-12-01T00:00:00Z"));
    // What was taken out is not listed.
    let text: String = doc.descendants("w:t").iter().map(|t| t.text()).collect();
    assert_eq!(text.matches("New part").count(), 2);
    assert!(!text.contains("Old part"));
}

#[test]
fn rows_are_marked() {
    let p = render_content(
        r#"[{"type": "table", "rows": [["a"], {"cells": ["b"], "height": "1cm", "change": "inserted"}, {"cells": ["c"], "change": {"kind": "deleted", "author": "Bo"}}]}]"#,
    );
    let doc = p.document();
    let rows = doc.descendants("w:tr");
    let names: Vec<Vec<&str>> = rows
        .iter()
        .map(|r| {
            r.child("w:trPr")
                .map(|p| p.elements().map(|e| e.name.as_str()).collect())
                .unwrap_or_default()
        })
        .collect();
    assert_eq!(names, [vec![], vec!["w:trHeight", "w:ins"], vec!["w:del"]]);
    assert_eq!(rows[2].descendants("w:delText")[0].text(), "c");
    assert_eq!(rows[2].descendants("w:del")[0].attr("w:author"), Some("Bo"));
}

#[test]
fn the_look_before_is_kept() {
    let p = render_content(
        r##"[["a ", {"type": "strong", "text": ["b", {"type": "emph", "text": "c"}], "was": {}},
              {"type": "span", "color": "#ff0000", "text": "d", "was": {"color": "#0000ff", "author": "Bo"}}],
            {"type": "paragraph", "align": "center", "above": "3pt", "was": {"align": "right"}, "text": "e"},
            {"type": "heading", "align": "center", "text": "f", "was": {"style": "quote"}}]"##,
    );
    let doc = p.document();
    let old: Vec<(String, Vec<String>)> = doc
        .descendants("w:r")
        .iter()
        .filter_map(|r| {
            let was = r.child("w:rPr")?.child("w:rPrChange")?.child("w:rPr")?;
            let names = was
                .elements()
                .map(|e| format!("{}{}", e.name, e.attr("w:val").unwrap_or_default()))
                .collect();
            Some((text_of(r), names))
        })
        .collect();
    let s = |t: &str, names: &[&str]| {
        (
            t.to_owned(),
            names.iter().map(|n| (*n).to_owned()).collect::<Vec<_>>(),
        )
    };
    assert_eq!(
        old,
        [
            s("b", &[]),
            s("c", &["w:i", "w:iCs"]),
            s("d", &["w:color0000FF"])
        ]
    );
    let pars = doc.descendants("w:pPrChange");
    assert_eq!(pars.len(), 2);
    let was = pars[0].child("w:pPr").unwrap();
    assert_eq!(was.child("w:jc").unwrap().attr("w:val"), Some("right"));
    assert!(was.child("w:spacing").is_none());
    let was = pars[1].child("w:pPr").unwrap();
    assert_eq!(was.child("w:pStyle").unwrap().attr("w:val"), Some("Quote"));
    assert!(was.child("w:jc").is_none());
}

#[test]
fn mistakes_are_told() {
    for (content, path, piece) in [
        (
            r#"[["a", {"type": "inserted", "content": ["b"]}]]"#,
            "/content/0/1",
            "in a line",
        ),
        (
            r#"[{"type": "inserted", "content": [{"type": "deleted", "content": ["b"]}]}]"#,
            "/content/0/content/0",
            "in another one",
        ),
        (
            r#"[{"type": "inserted", "content": [["a", {"type": "deleted", "text": "b"}]]}]"#,
            "/content/0/content/0/1",
            "in another one",
        ),
        (
            r#"[{"type": "inserted", "content": [{"type": "toc"}]}]"#,
            "/content/0/content/0",
            "\"toc\"",
        ),
        (
            r#"[{"type": "deleted", "content": [["a", {"type": "footnote", "text": "b"}]]}]"#,
            "/content/0/content/0/1",
            "\"footnote\"",
        ),
        (
            r#"[{"type": "deleted", "content": [{"type": "paragraph", "label": "x", "text": "a"}]}]"#,
            "/content/0/content/0/label",
            "referred to",
        ),
        (
            r#"[{"type": "deleted", "content": []}]"#,
            "/content/0/content",
            "needs content",
        ),
        (
            r#"[{"type": "inserted", "content": ["a"], "text": "b"}]"#,
            "/content/0/text",
            "not both",
        ),
        (
            r#"[{"type": "table", "rows": [{"cells": ["a"], "change": "moved"}]}]"#,
            "/content/0/rows/0/change",
            "\"inserted\" or \"deleted\"",
        ),
        (
            r#"[{"type": "table", "rows": [{"cells": ["a"], "change": {"kind": "inserted", "date": "soon"}}]}]"#,
            "/content/0/rows/0/change/date",
            "not a date",
        ),
        (
            r#"[[{"type": "strong", "was": {}, "text": ["a", {"type": "emph", "was": {}, "text": "b"}]}]]"#,
            "/content/0/0/was",
            "in another one",
        ),
        (
            r#"[[{"type": "strong", "was": {}, "text": ["a", {"type": "footnote", "text": "b"}]}]]"#,
            "/content/0/0/was",
            "text only",
        ),
        (
            r#"[{"type": "inserted", "content": [{"type": "paragraph", "was": {}, "text": "a"}]}]"#,
            "/content/0/content/0/was",
            "in another one",
        ),
    ] {
        refused(content, path, piece);
    }
}
