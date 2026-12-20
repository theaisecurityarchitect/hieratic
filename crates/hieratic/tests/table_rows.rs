//! Footers, headings between rows, names in columns, places and rules of tables.

mod common;

use common::{Package, problems};
use hieratic::Options;

#[track_caller]
fn document(content: &str) -> String {
    let json = format!(r#"{{"hieratic": 1, "content": [{content}]}}"#);
    let file =
        hieratic::render(json.as_bytes(), &Options::default()).unwrap_or_else(|e| panic!("{e}"));
    let package = Package::open(&file);
    package.assert_sound();
    String::from_utf8(package.parts["word/document.xml"].clone()).unwrap()
}

#[track_caller]
fn refused(content: &str, path: &str, message: &str) {
    let all = problems(&format!(r#"{{"hieratic": 1, "content": [{content}]}}"#));
    assert!(
        all.iter()
            .any(|p| p.starts_with(&format!("{path}: ")) && p.contains(message)),
        "{all:?}"
    );
}

/// The cells of a document, row by row.
fn rows(x: &str) -> Vec<Vec<&str>> {
    x.split("<w:tr>")
        .skip(1)
        .map(|r| r.split("<w:tc>").skip(1).collect())
        .collect()
}

#[test]
fn a_footer_stands_at_the_end_with_its_line_and_colour() {
    let x = document(
        r##"{"type": "table", "columns": 2, "header": [["a", "b"]], "rows": [["1", "2"], ["3", "4"], ["5", "6"]],
            "footer": [{"bold": true, "cells": ["sum", "12"]}],
            "fill": {"odd": "#eeeeee", "footer": "#ffcc00"}, "stroke": {"footer": "2pt red"}}"##,
    );
    let rows = rows(&x);
    assert_eq!(rows.len(), 5);
    assert!(rows[1][0].contains(r#"w:fill="EEEEEE""#));
    assert!(!rows[2][0].contains("EEEEEE"));
    for cell in &rows[4] {
        assert!(cell.contains(r#"w:fill="FFCC00""#) && cell.contains("<w:b/>"));
        assert!(
            cell.contains(r#"<w:top w:val="single" w:sz="16""#),
            "{cell}"
        );
    }
    assert!(rows[3][1].contains(r#"<w:bottom w:val="single" w:sz="16""#));
    // Only the head comes back on each page.
    assert_eq!(x.matches("<w:tblHeader/>").count(), 1);
}

#[test]
fn a_heading_between_rows_is_bold_and_stays_with_what_follows() {
    let x = document(
        r##"{"type": "table", "columns": 2, "header_columns": 1, "fill": {"even": "#eeeeee"}, "rows": [
            ["a", "b"],
            {"header": 2, "fill": "#112233", "color": "white", "cells": [{"colspan": 2, "content": "Part"}]},
            ["c", "d"], ["e", "f"]]}"##,
    );
    let rows = rows(&x);
    assert!(rows[1][0].contains("<w:keepNext/>") && rows[1][0].contains("<w:b/>"));
    assert!(rows[1][0].contains("112233") && rows[1][0].contains("FFFFFF"));
    assert!(!rows[2][0].contains("EEEEEE") && rows[3][0].contains("EEEEEE"));
    assert!(rows[2][0].contains("<w:b/>") && !rows[2][1].contains("<w:b/>"));
    assert!(x.contains(r#"w:firstColumn="1""#));
}

#[test]
fn a_cell_begins_in_its_column() {
    let x = document(
        r#"{"type": "table", "rows": [[{"column": 3, "content": "third"}, "fourth"],
            [{"rowspan": 2, "content": "two"}, {"column": 4, "content": "end"}], [{"column": 3, "content": "below"}]]}"#,
    );
    let rows = rows(&x);
    assert!(rows.iter().all(|r| r.len() == 4));
    assert!(rows[0][2].contains("third") && rows[0][3].contains("fourth"));
    assert!(rows[1][3].contains("end") && rows[2][2].contains("below"));
    let wrong =
        r#"{"type": "table", "columns": 2, "rows": [["a", {"column": 1, "content": "b"}]]}"#;
    refused(
        wrong,
        "/content/0/rows/0/1/column",
        "cannot begin in column 1",
    );
    let wrong = r#"{"type": "table", "columns": 2, "rows": [[{"column": 0, "content": "b"}]]}"#;
    refused(
        wrong,
        "/content/0/rows/0/0/column",
        "cannot begin in column 0",
    );
    let wrong = r#"{"type": "table", "columns": 2, "rows": [[{"column": 200, "content": "b"}]]}"#;
    refused(
        wrong,
        "/content/0/rows/0/0/column",
        "cannot begin in column 200",
    );
    // Without a number of columns the table is as wide as the place asks.
    refused(
        r#"{"type": "table", "rows": [[{"column": 64, "content": "b"}]]}"#,
        "/content/0/rows/0/0/column",
        "cannot begin in column 64",
    );
}

#[test]
fn rules_stand_at_both_sides_and_not_in_merged_cells() {
    let x = document(
        r##"{"type": "table", "columns": 3, "rows": [
            [{"rowspan": 2, "content": "tall"}, "b", "c"], ["e", "f"], ["g", "h", "i"]],
            "rules": [{"under": 1, "stroke": "3pt red"}, {"after": -2, "from": 2, "to": 2, "stroke": "2pt blue"},
                      {"under": -1, "stroke": "none"}]}"##,
    );
    let rows = rows(&x);
    let red = r#"w:val="single" w:sz="24""#;
    let blue = r#"w:val="single" w:sz="16""#;
    assert!(!rows[0][0].contains(red) && !rows[1][0].contains(red));
    assert!(rows[0][1].contains(&format!("<w:bottom {red}")));
    assert!(rows[1][2].contains(&format!("<w:top {red}")));
    assert!(rows[1][1].contains(blue) && rows[1][2].contains(blue));
    assert_eq!(x.matches(blue).count(), 2);
    assert!(
        rows[2][0].contains(r#"<w:bottom w:val="nil""#),
        "{}",
        rows[2][0]
    );
}

#[test]
fn what_is_wrong_is_named() {
    let table = |more: &str| format!(r#"{{"type": "table", "rows": [["a", "b"]], {more}}}"#);
    refused(
        &table(r#""rules": [{"under": 2, "stroke": "1pt"}]"#),
        "/content/0/rules/0",
        "no such place",
    );
    refused(
        &table(r#""rules": [{"after": -4, "stroke": "1pt"}]"#),
        "/content/0/rules/0",
        "no such place",
    );
    refused(
        &table(r#""rules": [{"stroke": "1pt"}]"#),
        "/content/0/rules/0",
        "below a row",
    );
    refused(
        &table(r#""rules": [{"under": -2147483648, "stroke": "1pt"}]"#),
        "/content/0/rules/0",
        "no such place",
    );
    refused(
        &table(r#""header_columns": 2"#),
        "/content/0/header_columns",
        "not every column",
    );
    refused(
        &table(r#""footer": [{"header": 1, "cells": ["x"]}]"#),
        "/content/0/footer/0/header",
        "body",
    );
    let deep = r#"{"type": "table", "rows": [{"header": 7, "cells": ["a"]}]}"#;
    refused(deep, "/content/0/rows/0/header", "level from 1 to 6");
}

#[test]
fn a_footer_works_with_gaps_and_repeated_rows() {
    let x = document(
        r##"{"type": "grid", "columns": 2, "row_gutter": "4mm", "fill": "#eeeeee",
            "rows": [["a", "b"], ["c", "d"]], "footer": [["e", "f"]]}"##,
    );
    assert_eq!(rows(&x).len(), 5);
}
