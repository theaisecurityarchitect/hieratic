//! Boxes in a line of text, lines to fill in, and columns that share the
//! room others leave.

mod common;

use common::{Package, problems};
use hieratic::Options;

fn document(content: &str) -> String {
    let json = format!(r#"{{"hieratic": 1, "content": [{content}]}}"#);
    let bytes = hieratic::render(json.as_bytes(), &Options::default()).expect(content);
    let package = Package::open(&bytes);
    package.assert_sound();
    package.raw("word/document.xml")
}

fn refused(content: &str, place: &str, piece: &str) {
    let found = problems(&format!(r#"{{"hieratic": 1, "content": [{content}]}}"#));
    assert!(
        found.iter().any(|p| p.contains(place) && p.contains(piece)),
        "{content}: \"{piece}\" at {place} is not in {found:?}"
    );
}

fn in_line(props: &str) -> String {
    document(&format!(r#"["a ", {{"type": "box", {props}}}, " b"]"#))
}

#[test]
fn a_box_in_a_line_is_as_wide_as_its_text() {
    let x = in_line(r#""content": "key", "stroke": "1pt", "inset": "2pt", "bold": true"#);
    assert!(x.contains(r#"wrap="none""#) && x.contains("<a:spAutoFit/>"));
    assert!(x.contains("<wp:inline ") && x.contains("<w:b/>"));
    // Its text stands on the line: 2pt of inset and what hangs below it.
    assert!(x.contains(r#"<w:position w:val="-10"/>"#), "{x}");
    let up = in_line(r#""content": "key", "inset": "2pt", "baseline": "5pt""#);
    assert!(up.contains(r#"<w:position w:val="1"/>"#), "{up}");
    // The other name of it.
    let same = document(r#"["a ", {"type": "block", "content": "key"}]"#);
    assert!(same.contains("<wp:inline "));
}

#[test]
fn a_box_has_lines_on_single_sides() {
    let x = in_line(r#""content": "x", "stroke": {"bottom": "1pt", "left": "1pt"}, "fill": "red""#);
    // The area without a line, and one line around the corner.
    assert!(x.contains("<a:custGeom>") && x.contains(r#"stroke="0""#));
    assert_eq!(x.matches("<a:moveTo>").count(), 2);
    let round = in_line(r#""content": "x", "stroke": "1pt", "radius": {"top_left": "4pt"}"#);
    assert_eq!(round.matches("<a:cubicBezTo>").count(), 2);
    let empty = in_line(r#""width": "3cm", "stroke": {"bottom": "1pt"}"#);
    assert!(empty.contains(r#"cx="1080000""#) && !empty.contains("w:txbxContent"));
}

#[test]
fn boxes_that_take_the_rest_are_lines_to_fill_in() {
    let fill = r#"{"type": "box", "width": "1fr", "stroke": {"bottom": "0.5pt"}}"#;
    let one = document(&format!(r#"["Name: ", {fill}]"#));
    assert!(one.contains(r#"<w:tab w:val="right" w:leader="underscore" w:pos="9072"/>"#));
    let two = document(&format!(r#"["Name: ", {fill}, " Date: ", {fill}]"#));
    assert!(
        two.contains(r#"<w:tab w:val="left" w:leader="underscore" "#),
        "{two}"
    );
    assert_eq!(two.matches("<w:r><w:tab/></w:r>").count(), 2);
}

#[test]
fn what_a_box_in_a_line_cannot_be_is_said() {
    for (props, key, piece) in [
        (
            r#""width": "1fr", "content": "x""#,
            "width",
            "rest of the line",
        ),
        (
            r#""width": "1fr", "stroke": "1pt""#,
            "width",
            "rest of the line",
        ),
        (r#""fill": "red""#, "/content/0/1", "needs a width"),
        (
            r#""content": [{"type": "list", "items": ["a"]}]"#,
            "width",
            "more than text",
        ),
        (
            r#""content": "x", "stroke": {"top": "1pt", "bottom": "2pt"}"#,
            "stroke",
            "look the same",
        ),
        (r#""content": "x", "height": "50%""#, "height", "a length"),
    ] {
        refused(&format!(r#"["a", {{"type": "box", {props}}}]"#), key, piece);
    }
    refused(
        r#"["a", {"type": "footnote", "content": [["b", {"type": "box", "content": "x"}]]}]"#,
        "/content/0/1",
        "cannot stand in a note",
    );
    refused(
        r#"["a", {"type": "box", "content": [["b", {"type": "box", "content": "x"}]]}]"#,
        "content",
        "cannot stand inside",
    );
}

/// The widths of the columns of the first table.
fn columns(x: &str) -> Vec<i32> {
    let grid = &x[x.find("<w:tblGrid>").expect("a table")..x.find("</w:tblGrid>").unwrap()];
    grid.split("w:w=\"")
        .skip(1)
        .map(|p| p.split('"').next().unwrap().parse().unwrap())
        .collect()
}

#[test]
fn a_stack_reaches_from_margin_to_margin() {
    let x = document(
        r#"{"type": "stack", "dir": "ltr", "spacing": "1fr", "items": ["Left", "Middle", "Right"]}"#,
    );
    let wide = columns(&x);
    assert_eq!((wide.len(), wide.iter().sum::<i32>()), (5, 9072));
    assert!(
        wide[1] > 3000 && (wide[1] - wide[3]).abs() < 5 && wide[0] < 700,
        "{wide:?}"
    );
    assert!(x.contains(r#"<w:jc w:val="right"/>"#) || x.contains(r#"<w:jc w:val="end"/>"#));
    let x = document(
        r#"{"type": "stack", "dir": "ltr", "items": [{"type": "space", "amount": "1fr"}, "a", {"type": "space", "amount": "2fr"}]}"#,
    );
    let wide = columns(&x);
    assert!((wide[2] - 2 * wide[0]).abs() < 5, "{wide:?}");
    refused(
        r#"{"type": "stack", "spacing": "1fr", "items": ["a", "b"]}"#,
        "spacing",
        "fixed room",
    );
    refused(
        r#"{"type": "stack", "items": ["a", {"type": "space", "amount": "1fr"}, "b"]}"#,
        "/items/1/amount",
        "fixed room",
    );
}

#[test]
fn automatic_columns_beside_shares_hold_their_content() {
    let x = document(
        r#"{"type": "table", "columns": ["1fr", "auto"], "rows": [["What", "Price"], ["More", "1,200.00"]]}"#,
    );
    let wide = columns(&x);
    assert!(wide[1] > 800 && wide[1] < 1600, "{wide:?}");
    assert_eq!(wide.iter().sum::<i32>(), 9072);
    // However much stands in them, the shares keep some room.
    let long = "word ".repeat(200);
    let x = document(&format!(
        r#"{{"type": "table", "columns": ["1fr", "auto", "auto"], "rows": [["a", "{long}", "{long}"]]}}"#
    ));
    let wide = columns(&x);
    assert!(wide[0] > 900 && wide[1] > 3000, "{wide:?}");
    // Without shares they part the room evenly.
    let x =
        document(r#"{"type": "table", "columns": ["auto", "auto"], "rows": [["a", "longer"]]}"#);
    assert_eq!(columns(&x), [4536, 4536]);
}

#[test]
fn rows_with_room_between_them_can_be_repeated() {
    let x = document(
        r##"{"type": "grid", "columns": 2, "row_gutter": "8pt", "fill": "#ddeeff", "repeat_rows": true,
            "rows": [["a", "1"], [{"content": "b", "rowspan": 2}, "2"], ["3"]]}"##,
    );
    // Two parts, and each ends with the room below it.
    assert_eq!(x.matches("<w15:repeatingSectionItem/>").count(), 2);
    assert_eq!(x.matches("</w:tr></w:sdtContent>").count(), 2);
    assert_eq!(x.matches(r#"w:hRule="exact""#).count(), 3);
}

#[test]
fn lines_count_only_where_they_should() {
    let x = document(
        r#""a", {"type": "section", "page": {"line_numbers": true}, "content": ["b"]}, {"type": "section", "page": {"line_numbers": false}, "content": ["c"]}"#,
    );
    // LibreOffice would number all of them otherwise.
    assert_eq!(x.matches("<w:suppressLineNumbers/>").count(), 2);
    assert!(!document(r#""a", "b""#).contains("suppressLineNumbers"));
}

#[test]
fn a_tick_that_is_bound_is_a_tick_everywhere() {
    let json = r#"{"hieratic": 1, "data": {"ok": true}, "content": [["x ", {"type": "control", "kind": "checkbox", "bind": "ok"}]]}"#;
    let x = Package::open(&hieratic::render(json.as_bytes(), &Options::default()).expect("a file"))
        .raw("word/document.xml");
    assert!(x.contains("<w15:dataBinding ") && !x.contains("<w:dataBinding "));
}
