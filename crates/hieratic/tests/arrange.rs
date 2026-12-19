//! Boxes, space around content, stacks, grids, lists of terms and leaders.

mod common;

use common::{Package, problems};
use hieratic::{Files, Options};

const DOCUMENT: &str = "word/document.xml";

#[track_caller]
fn package(content: &str) -> Package {
    let json = format!(r#"{{"hieratic": 1, "content": [{content}]}}"#);
    let file =
        hieratic::render(json.as_bytes(), &Options::default()).unwrap_or_else(|e| panic!("{e}"));
    let package = Package::open(&file);
    package.assert_sound();
    package
}

fn part(package: &Package, name: &str) -> String {
    String::from_utf8(package.parts[name].clone()).unwrap()
}

#[track_caller]
fn document(content: &str) -> String {
    part(&package(content), DOCUMENT)
}

#[track_caller]
fn refused(content: &str, path: &str, message: &str) {
    let json = format!(r#"{{"hieratic": 1, "content": [{content}]}}"#);
    let all = problems(&json);
    assert!(
        all.iter()
            .any(|p| p.starts_with(&format!("{path}: ")) && p.contains(message)),
        "{all:?}"
    );
}

fn count(text: &str, what: &str) -> usize {
    text.matches(what).count()
}

#[test]
fn a_block_is_a_cell_with_its_look() {
    let x = document(
        r##"{"type": "block", "fill": "#eef4fb", "stroke": {"left": "3pt #1f5fa8"},
            "inset": "10pt", "breakable": false, "content": ["one", "two"]}"##,
    );
    assert_eq!(count(&x, "<w:tc>"), 1);
    assert!(x.contains(r#"w:fill="EEF4FB""#));
    assert!(x.contains(r#"<w:tblCellMar><w:top w:w="200""#), "{x}");
    assert!(x.contains("<w:cantSplit/>"));
    // Its paragraphs look like those around it, so no table style.
    assert!(!x.contains("w:tblStyle"));
    // The last one leaves no extra room at the bottom.
    let last = x.find("two").unwrap();
    let start = x[..last].rfind("<w:p>").unwrap();
    assert!(x[start..last].contains(r#"w:after="0""#));
    let first = x.find("one").unwrap();
    assert!(!x[..first].contains("w:after="));
}

#[test]
fn a_block_has_a_size() {
    let x = document(
        r#"{"type": "block", "width": "50%", "height": "2cm", "clip": true, "align": "center", "content": "x"},
           {"type": "box", "height": "auto", "width": "auto", "content": "y"}"#,
    );
    // A4 with margins of 2.5 cm leaves 9071 twips.
    assert!(
        x.contains(r#"<w:tblW w:w="4536" w:type="dxa"/>"#) || x.contains(r#"<w:tblW w:w="4535""#),
        "{x}"
    );
    assert!(x.contains(r#"<w:trHeight w:val="1134" w:hRule="exact"/>"#));
    assert!(x.contains(r#"<w:jc w:val="center"/>"#));
    let at = "/content/0";
    refused(
        r#"{"type": "block", "height": "50%", "content": "x"}"#,
        &format!("{at}/height"),
        "is a length",
    );
    refused(
        r#"{"type": "block", "radius": "3pt", "content": "x"}"#,
        &format!("{at}/radius"),
        "radius",
    );
    refused(
        r#"{"type": "block", "outset": "3pt", "content": "x"}"#,
        &format!("{at}/outset"),
        "outset",
    );
    document(r#"{"type": "block", "radius": 0, "outset": "0pt", "content": "x"}"#);
}

#[test]
fn a_pad_keeps_its_distance() {
    let x = document(r#"{"type": "pad", "padding": {"x": "1cm"}, "content": "x"}"#);
    assert!(x.contains(r#"<w:left w:w="567" w:type="dxa"/>"#));
    assert!(x.contains(r#"<w:top w:w="0" w:type="dxa"/>"#));
}

#[test]
fn a_stack_sets_one_thing_after_the_other() {
    let x = document(
        r#"{"type": "stack", "spacing": "5pt", "items": ["a", "b", {"type": "space", "amount": "20pt"}, "c"]}"#,
    );
    assert_eq!(count(&x, "<w:tr>"), 3);
    assert!(x.contains(r#"<w:tcMar><w:top w:w="100""#));
    // The space takes the place of the spacing.
    assert!(x.contains(r#"<w:tcMar><w:top w:w="400""#));

    let x = document(r#"{"type": "stack", "dir": "ltr", "items": ["a", "b"]}"#);
    assert_eq!((count(&x, "<w:tr>"), count(&x, "<w:tc>")), (1, 2));
    assert!(x.contains(r#"<w:tcW w:w="0" w:type="auto"/>"#));

    refused(
        r#"{"type": "stack", "items": []}"#,
        "/content/0",
        "at least one entry",
    );
    let many = vec![r#""x""#; 64].join(",");
    refused(
        &format!(r#"{{"type": "stack", "dir": "ltr", "items": [{many}]}}"#),
        "/content/0/items",
        "at most 63",
    );
}

#[test]
fn notes_in_a_stack_that_goes_up_count_from_the_top() {
    let p = package(
        r#"{"type": "stack", "dir": "btt", "items": [
            [["low", {"type": "footnote", "text": "second"}]],
            [["high", {"type": "footnote", "text": "first"}]]]}"#,
    );
    let x = part(&p, DOCUMENT);
    assert!(x.find("high").unwrap() < x.find("low").unwrap());
    let notes = part(&p, "word/footnotes.xml");
    assert!(notes.find("first").unwrap() < notes.find("second").unwrap());
}

#[test]
fn a_grid_without_colours_keeps_its_room_in_the_cells() {
    let x = document(
        r#"{"type": "grid", "columns": 2, "column_gutter": "1cm", "row_gutter": "10pt",
            "rows": [["a", "b"], ["c", "d"]]}"#,
    );
    assert_eq!((count(&x, "<w:tr>"), count(&x, "<w:tc>")), (2, 4));
    assert!(
        x.contains(r#"<w:right w:w="284" w:type="dxa"/>"#) || x.contains(r#"<w:right w:w="283""#),
        "{x}"
    );
    assert!(x.contains(r#"<w:bottom w:w="100" w:type="dxa"/>"#));
}

#[test]
fn a_grid_with_colours_gets_empty_columns_and_rows() {
    let x = document(
        r##"{"type": "grid", "columns": 3, "column_gutter": "3pt", "row_gutter": "10pt",
            "fill": "#e9f2e4", "stroke": "1pt",
            "rows": [[{"content": "tall", "rowspan": 2}, "b", "c"], [{"content": "wide", "colspan": 2}], ["x"]]}"##,
    );
    assert_eq!(count(&x, "<w:tr>"), 5);
    assert_eq!(count(&x, "<w:gridCol "), 5);
    assert_eq!(count(&x, r#"<w:gridCol w:w="60"/>"#), 2);
    assert!(x.contains(r#"<w:gridSpan w:val="3"/>"#));
    // Each part of the tall cell has its sides.
    assert_eq!(count(&x, "<w:vMerge/>"), 2);
    let part = &x[x.rfind("<w:vMerge/>").unwrap()..];
    let part = &part[..part.find("</w:tcPr>").unwrap()];
    assert!(part.contains("<w:left ") && part.contains("<w:bottom ") && part.contains("E9F2E4"));
    assert!(!part.contains("<w:top "));
}

#[test]
fn room_between_cells_has_its_limits() {
    refused(
        r#"{"type": "table", "column_gutter": "1cm", "rows": [["a", "b"]]}"#,
        "/content/0/column_gutter",
        "no room between",
    );
    refused(
        r#"{"type": "grid", "row_gutter": "1cm", "stroke": {"outer": "1pt"}, "rows": [["a"], ["b"]]}"#,
        "/content/0/stroke",
        "a frame of its own",
    );
    refused(
        r##"{"type": "grid", "columns": 33, "column_gutter": "1pt", "fill": "#eee", "rows": [["a"]]}"##,
        "/content/0/column_gutter",
        "at most 32",
    );
    document(
        r##"{"type": "grid", "columns": 32, "column_gutter": "1pt", "fill": "#eee", "rows": [["a"]]}"##,
    );
    document(r#"{"type": "grid", "columns": 63, "column_gutter": "1pt", "rows": [["a"]]}"#);
}

#[test]
fn the_room_goes_with_a_row_that_goes() {
    let x = document(
        r#"{"type": "grid", "row_gutter": "10pt", "stroke": "1pt", "rows": [
            {"cells": ["a"], "change": "deleted"}, ["b"],
            {"cells": ["c"], "change": "inserted"}, ["d"]]}"#,
    );
    let marks: Vec<&str> = x
        .split("<w:tr>")
        .skip(1)
        .map(|r| {
            let head = &r[..r.find("<w:tc>").unwrap()];
            match (head.contains("<w:del "), head.contains("<w:ins ")) {
                (true, _) => "-",
                (_, true) => "+",
                _ => "=",
            }
        })
        .collect();
    assert_eq!(marks.concat(), "--=++==");
}

#[test]
fn terms_hang_out() {
    let x = document(
        r#"{"type": "terms", "separator": ": ", "hanging_indent": "1cm", "items": [
            {"term": "A", "description": ["one", "more"]},
            {"term": "B", "description": {"type": "list", "items": ["x"]}},
            {"term": "C"}]}, "after""#,
    );
    assert!(x.contains(r#"w:hanging="567""#), "{x}");
    let more = x.find("more").unwrap();
    let start = x[..more].rfind("<w:p>").unwrap();
    assert!(x[start..more].contains(r#"w:left="567""#));
    let a = x.find(">A<").unwrap();
    assert!(
        x[..a].ends_with(r#"<w:b/><w:bCs/></w:rPr><w:t xml:space="preserve""#)
            || x[..a].contains("<w:b/>")
    );
    refused(
        r#"{"type": "terms", "items": []}"#,
        "/content/0",
        "at least one entry",
    );
    refused(
        r#"{"type": "terms", "items": ["x"]}"#,
        "/content/0/items/0",
        "term",
    );
}

#[test]
fn a_leader_fills_the_line() {
    let x = document(
        r#"["Soup", {"type": "repeat", "content": "."}, "4.50"], ["x", {"type": "repeat", "content": " "}, "y"]"#,
    );
    // An ordinary tab, which every program knows.
    assert!(x.contains(r#"<w:tab w:val="right" w:leader="dot" w:pos="9072"/>"#));
    assert!(x.contains(r#"<w:tab w:val="right" w:pos="9072"/>"#));
    assert!(x.matches("<w:r><w:tab/></w:r>").count() == 2 && !x.contains("w:ptab"));
    let x = document(
        r#"{"type": "table", "columns": ["4cm", "3cm"], "rows": [[[["a", {"type": "repeat", "content": "."}, "b"]], "c"]]}"#,
    );
    assert!(
        x.contains(r#"<w:tab w:val="right" w:leader="dot" w:pos="2052"/>"#),
        "{x}"
    );
    // Where that would stand elsewhere, the one Word aligns to the margin.
    let dots = r#"{"type": "repeat", "content": "."}"#;
    for odd in [
        format!(r#"{{"type": "paragraph", "indent": "1cm", "text": ["a", {dots}, "b"]}}"#),
        format!(r#"{{"type": "paragraph", "align": "center", "text": ["a", {dots}, "b"]}}"#),
        format!(r#"["a", {dots}, "b", {dots}, "c"]"#),
        format!(r#"["a", {{"type": "tab"}}, "b", {dots}, "c"]"#),
        format!(r#"{{"type": "list", "items": [[["a", {dots}, "b"]]]}}"#),
        format!(
            r#"{{"type": "table", "columns": ["auto", "auto"], "width": "auto", "rows": [[[["a", {dots}, "b"]], "c"]]}}"#
        ),
    ] {
        let x = document(&odd);
        assert!(
            x.contains(r#"<w:ptab w:relativeTo="margin" w:alignment="right" w:leader="dot"/>"#),
            "{odd}"
        );
    }
    refused(
        r#"["a", {"type": "repeat", "content": "ab"}]"#,
        "/content/0/1/content",
        "cannot fill",
    );
    refused(
        r#"["a", {"type": "repeat", "content": ".", "gap": "2pt"}]"#,
        "/content/0/1/gap",
        "itself",
    );
}

#[test]
fn a_box_in_a_figure_is_a_figure() {
    let x = document(
        r#"{"type": "figure", "caption": "c", "content": {"type": "block", "content": "x"}}"#,
    );
    assert!(x.contains("SEQ Figure"), "{x}");
}

#[test]
fn tables_in_a_row_keep_the_space_between_them() {
    let x = document(
        r#"{"type": "table", "below": "20pt", "rows": [["a"]]}, {"type": "table", "rows": [["b"]]}"#,
    );
    assert!(x.contains(r#"w:line="400" w:lineRule="exact""#));
}

#[test]
fn columns_in_percent_are_parts_of_the_text() {
    let x = document(r#"{"type": "table", "columns": ["20%", "30%"], "rows": [["a", "b"]]}"#);
    assert!(
        x.contains(r#"<w:gridCol w:w="1814"/><w:gridCol w:w="2722"/>"#),
        "{x}"
    );
}

#[test]
fn arranged_blocks_go_into_a_file() {
    let file =
        hieratic::render(br#"{"hieratic": 1, "content": ["x"]}"#, &Options::default()).unwrap();
    let mut files = Files::new();
    files.insert("f.docx", file);
    let options = Options {
        files,
        ..Options::default()
    };
    let json = r#"{"hieratic": 1, "edit": "f.docx", "track_changes": {"author": "Me"}, "changes": [
        {"after": 1, "content": [
            {"type": "block", "stroke": "1pt", "content": "boxed"},
            {"type": "terms", "items": [{"term": "T", "description": "d"}]}]}]}"#;
    let out = hieratic::render(json.as_bytes(), &options).unwrap_or_else(|e| panic!("{e}"));
    let package = Package::open(&out);
    package.assert_sound();
    assert!(part(&package, DOCUMENT).contains("boxed"));
}

#[test]
fn a_grid_is_no_table_without_a_header() {
    let json = r#"{"hieratic": 1, "lang": "en-GB", "info": {"title": "t"}, "content": [
        {"type": "grid", "rows": [["a", "b"], ["c", "d"]]},
        {"type": "table", "rows": [["a", "b"], ["c", "d"]]}]}"#;
    let file = hieratic::render(json.as_bytes(), &Options::default()).unwrap();
    let found = hieratic::accessibility(&file, &Default::default()).unwrap();
    assert_eq!(
        found.to_string().matches("which row is its header").count(),
        1
    );
}
