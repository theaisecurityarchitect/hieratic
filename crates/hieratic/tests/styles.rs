//! Table styles and list styles.

mod common;

use common::{problems, render, text_of};
use hieratic::xml::Element;

const TABLE: &str = r##""figures": {"kind": "table", "size": 9, "table": {
    "stroke": {"all": "none", "bottom": "1pt red", "header": "2pt blue"}, "inset": "4pt", "fill": "#fefefe",
    "header": {"fill": "navy", "color": "white", "valign": "middle"}, "even": {"fill": "#eeeeee"},
    "last_row": {"bold": true, "stroke": {"top": "1pt red"}}, "last_column": {"align": "right"}}}"##;

fn with(styles: &str, content: &str) -> String {
    format!(r#"{{"hieratic": 1, "styles": {{{styles}}}, "content": {content}}}"#)
}

fn named<'a>(styles: &'a Element, name: &str) -> &'a Element {
    styles
        .elements()
        .find(|s| s.child("w:name").and_then(|n| n.attr("w:val")) == Some(name))
        .unwrap_or_else(|| panic!("no style {name}"))
}

fn val<'a>(e: &'a Element, name: &str) -> Option<&'a str> {
    e.descendants(name).first().and_then(|c| c.attr("w:val"))
}

#[test]
fn a_table_style_describes_its_parts() {
    let p = render(&with(
        &format!(
            r#"{TABLE}, "wide": {{"kind": "table", "extends": "figures", "table": {{"stripe": 2, "odd_columns": {{"fill": "yellow"}}}}}}"#
        ),
        r#"[{"type": "table", "style": "figures", "header": [["a", "b"]], "rows": [["1", "2"]]},
            {"type": "table", "style": "figures", "parts": {"last_row": false, "last_column": false, "rows": false}, "rows": [["1", "2"]]},
            {"type": "table", "style": "wide", "rows": [["1", "2"]]},
            {"type": "table", "header": [["a"]], "rows": [["1"]]}]"#,
    ));
    let styles = p.xml("word/styles.xml");
    let style = named(&styles, "figures");
    let parts: Vec<&str> = style
        .elements()
        .filter(|e| e.name == "w:tblStylePr")
        .map(|e| e.attr("w:type").unwrap())
        .collect();
    assert_eq!(parts, ["firstRow", "lastRow", "lastCol", "band2Horz"]);
    // Without this Word draws no stripes.
    assert_eq!(val(style, "w:tblStyleRowBandSize"), Some("1"));
    let edges = style
        .child("w:tblPr")
        .unwrap()
        .child("w:tblBorders")
        .unwrap();
    assert_eq!(val(edges, "w:insideH"), Some("nil"));
    assert_eq!(val(edges, "w:bottom"), Some("single"));
    let header = style.elements().find(|e| e.name == "w:tblStylePr").unwrap();
    assert_eq!(
        header.descendants("w:bottom")[0].attr("w:sz"),
        Some("16"),
        "the line below the header"
    );
    // A style that extends another one only says what is different.
    let wide = named(&styles, "wide");
    assert!(wide.descendants("w:tblBorders").is_empty());
    assert_eq!(val(wide, "w:tblStyleColBandSize"), Some("1"));
    let looks: Vec<String> = p
        .document()
        .descendants("w:tblLook")
        .iter()
        .map(|l| l.attr("w:val").unwrap().to_owned())
        .collect();
    assert_eq!(looks, ["0560", "0600", "0140", "0420"]);
}

#[test]
fn a_list_style_gives_the_marks() {
    let p = render(&with(
        r#""steps": {"kind": "list", "levels": [{"numbering": "1.", "bold": true, "start": 2}, {"marker": "+", "color": "red"}]}"#,
        r#"[{"type": "enum", "style": "steps", "items": ["a", ["b", {"type": "enum", "items": ["c", {"type": "list", "marker": "*", "items": ["d"]}]}]]},
            {"type": "list", "style": "steps", "items": ["e"]},
            {"type": "enum", "style": "steps", "start": 7, "items": ["f"]}]"#,
    ));
    let styles = p.xml("word/styles.xml");
    let style = named(&styles, "steps");
    assert_eq!(style.attr("w:type"), Some("numbering"));
    let numbering = p.xml("word/numbering.xml");
    let shape_of = |num: &str| {
        let n = numbering
            .elements()
            .find(|e| e.name == "w:num" && e.attr("w:numId") == Some(num))
            .unwrap();
        let id = val(n, "w:abstractNumId").unwrap().to_owned();
        let shape = numbering
            .elements()
            .find(|e| e.name == "w:abstractNum" && e.attr("w:abstractNumId") == Some(&id))
            .unwrap();
        (n.clone(), shape.clone())
    };
    let (_, shape) = shape_of(val(style, "w:numId").unwrap());
    assert_eq!(val(&shape, "w:styleLink"), style.attr("w:styleId"));
    let levels = shape.descendants("w:lvl");
    assert_eq!(levels.len(), 9);
    assert_eq!(val(levels[0], "w:lvlText"), Some("%1."));
    assert!(!levels[0].descendants("w:b").is_empty());
    assert_eq!(val(levels[8], "w:lvlText"), Some("+"));
    let of = |text: &str| {
        let doc = p.document();
        let par = doc
            .descendants("w:p")
            .into_iter()
            .find(|p| text_of(p) == text)
            .unwrap()
            .clone();
        (
            val(&par, "w:numId").unwrap().to_owned(),
            val(&par, "w:ilvl").unwrap().to_owned(),
        )
    };
    // A list inside is the next level; one with a mark of its own brings
    // it along, and the lists around it count on.
    assert_eq!(of("c"), (of("a").0, "1".into()));
    let (own, around) = shape_of(&of("d").0);
    assert_eq!(val(&around, "w:styleLink"), style.attr("w:styleId"));
    let own = own.descendants("w:lvl");
    assert_eq!(own.len(), 1);
    assert_eq!(own[0].attr("w:ilvl"), Some("2"));
    assert_eq!(val(own[0], "w:lvlText"), Some("*"));
    // Every list begins anew, at its own number if it names one.
    let start = |text: &str| val(&shape_of(&of(text).0).0, "w:startOverride").map(str::to_owned);
    assert_ne!(of("a").0, of("e").0);
    assert_eq!(start("e").as_deref(), Some("2"));
    assert_eq!(start("f").as_deref(), Some("7"));
}

#[test]
fn mistakes_in_styles_are_told() {
    for (style, path, piece) in [
        (
            r#"{"table": {}}"#,
            "/styles/s/table",
            "add \"kind\": \"table\"",
        ),
        (
            r#"{"levels": [{"marker": "x"}]}"#,
            "/styles/s/levels",
            "add \"kind\": \"list\"",
        ),
        (
            r#"{"kind": "table", "fill": "red"}"#,
            "/styles/s/fill",
            "belongs to the table",
        ),
        (
            r#"{"kind": "table", "table": {"stripe": 0}}"#,
            "/styles/s/table/stripe",
            "1 to 100",
        ),
        (r#"{"kind": "list"}"#, "/styles/s/levels", "1 to 9 levels"),
        (
            r#"{"kind": "list", "levels": [{}]}"#,
            "/styles/s/levels/0",
            "either",
        ),
        (
            r#"{"kind": "list", "levels": [{"marker": "a", "numbering": "1."}]}"#,
            "/styles/s/levels/0",
            "either",
        ),
        (
            r#"{"kind": "list", "levels": [{"marker": "%1"}]}"#,
            "/styles/s/levels/0/marker",
            "without",
        ),
        (
            r#"{"kind": "list", "levels": [{"numbering": "x"}]}"#,
            "/styles/s/levels/0/numbering",
            "",
        ),
        (
            r#"{"kind": "list", "size": 9, "levels": [{"marker": "x"}]}"#,
            "/styles/s",
            "levels only",
        ),
    ] {
        let found = problems(&with(&format!(r#""s": {style}"#), "[]"));
        assert!(
            found.len() == 1 && found[0].starts_with(path) && found[0].contains(piece),
            "{style}: {found:?}"
        );
    }
    let found = problems(&with(
        r#""s": {"kind": "table"}"#,
        r#"[{"type": "list", "style": "s", "items": ["a"]}]"#,
    ));
    assert!(
        found.len() == 1 && found[0].contains("list style"),
        "{found:?}"
    );
}
