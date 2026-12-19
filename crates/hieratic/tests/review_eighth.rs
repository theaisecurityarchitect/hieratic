//! What the eighth review found in charts, formulas and tables: each
//! finding, and that it is fixed. What it found in the workbooks of charts
//! is in `charts.rs`.

mod common;

use common::{problems, render_content, text_of};
use hieratic::xml::Element;

fn equation(tex: &str) -> String {
    serde_json::json!({"type": "equation", "tex": tex}).to_string()
}

fn refused(element: &str) -> Vec<String> {
    problems(&format!(r#"{{"hieratic": 1, "content": [{element}]}}"#))
}

#[track_caller]
fn one_problem(element: &str, piece: &str) {
    let found = refused(element);
    assert!(
        found.len() == 1 && found[0].contains(piece),
        "expected only \"{piece}\" in {found:?}"
    );
}

fn formula(tex: &str) -> Element {
    let p = render_content(&equation(tex));
    p.assert_sound();
    p.document().descendants("m:oMath")[0].clone()
}

#[test]
fn a_matrix_cannot_grow_without_end() {
    // Named columns count, also where no row uses them.
    let wide = format!(
        "\\begin{{array}}{{{}}} {} \\end{{array}}",
        "c|".repeat(2000),
        "x\\\\".repeat(1500)
    );
    one_problem(&equation(&wide), "64 columns");
    let long = format!(
        "\\begin{{array}}{{{}}} {} \\end{{array}}",
        "c|".repeat(64),
        "x\\\\".repeat(1500)
    );
    one_problem(&equation(&long), "10000 cells");
    // What is written twice to keep rows beside each other has an end.
    let heavy = format!(
        "\\begin{{array}}{{{}}} {} \\end{{array}}",
        "c|".repeat(60),
        format!("{}\\\\", "x+".repeat(95)).repeat(160)
    );
    let p = render_content(&equation(&heavy));
    assert!(p.parts["word/document.xml"].len() < 40_000_000);
}

#[test]
fn the_text_of_formulas_counts() {
    let json = serde_json::json!({
        "hieratic": 1,
        "data": {"rows": vec![0; 600]},
        "content": [{"type": "each", "in": "rows", "as": "i", "content": [{"type": "equation", "tex": "x".repeat(99_000)}]}]
    });
    let found = problems(&json.to_string());
    assert!(found.iter().any(|p| p.contains("elements")), "{found:?}");
}

#[test]
fn nothing_stands_between_two_tables_and_they_stay_apart() {
    let table = r#"{"type": "table", "rows": [["a"]]}"#;
    let numbered = r#"{"type": "equation", "tex": "a", "numbering": "(1)"}"#;
    for empty in [
        r#"{"type": "list", "items": []}"#,
        r#"{"type": "enum", "items": []}"#,
        r#"{"type": "quote", "content": []}"#,
    ] {
        for thing in [table, numbered] {
            let row = format!("{thing}, {empty}, {thing}");
            for content in [
                row.clone(),
                format!(r#"{{"type": "quote", "content": [{row}]}}"#),
                format!(r#"{{"type": "list", "items": [[{row}]]}}"#),
                format!(r#"{{"type": "table", "rows": [[{{"content": [{row}]}}]]}}"#),
                format!(r#"{{"type": "textbox", "content": [{row}]}}"#),
            ] {
                assert!(refused(&content).is_empty(), "{content}");
                let p = render_content(&format!("[{content}]"));
                let text = String::from_utf8(p.parts["word/document.xml"].clone()).unwrap();
                assert!(!text.contains("</w:tbl><w:tbl>"), "{content}");
            }
        }
    }
}

#[test]
fn limits_under_nothing_show_no_box() {
    for tex in [r"\underset{x}{}", r"\overset{x}{}", r"\underset{x}{\big.}"] {
        let m = formula(tex);
        for e in m.descendants("m:e") {
            assert!(!text_of_math(e).is_empty(), "{tex}");
        }
    }
}

fn text_of_math(e: &Element) -> String {
    e.descendants("m:t").iter().map(|t| t.text()).collect()
}

/// What the first function or sum of a formula applies to.
fn held(tex: &str, name: &str) -> String {
    let m = formula(tex);
    let head = m.descendants(name)[0].clone();
    let e = head.elements().find(|e| e.name == "m:e").unwrap().clone();
    text_of_math(&e)
}

#[test]
fn bars_and_factorials_stay_whole() {
    assert_eq!(held(r"\ln|x+1| + 2", "m:func"), "|x+1|");
    assert_eq!(held(r"\sum_i |a_i+b_i| \cdot 2 = 4", "m:nary"), "|ai+bi|⋅2");
    assert_eq!(held(r"\sin n! + 1", "m:func"), "n!");
    assert_eq!(held(r"\int \sin x\,dx", "m:func"), "x");
    assert_eq!(held(r"\ln a|b", "m:func"), "a|b");
    // A limit set under a function by hand.
    assert_eq!(held(r"\underset{x}{\max} f", "m:func"), "f");
}

const SERIES: &str = r#""labels": ["a", "b"], "series": [{"name": "n", "values": [1, 2]}]"#;

#[test]
fn number_formats_are_whole() {
    for bad in [
        "0[red",
        "0[$abc",
        "[<]0",
        "[<>=]0",
        "0E",
        "0E0",
        "0//",
        "0/",
        "/0",
        "0.0.0.0",
        "[>1][>2][>3]0",
        "0[]",
        "0[$]",
        "0E+",
        ";;",
        "0;0;0;0;0",
    ] {
        let chart = format!(r#"{{"type": "chart", "format": {bad:?}, {SERIES}}}"#);
        assert_eq!(refused(&chart).len(), 1, "{bad}");
    }
    for good in [
        "0",
        "#,##0.00",
        "[red]0;[<=-1.5]0",
        "0.0E+00",
        "# ?/?",
        "# ??/16",
        "0.0\" km\"",
        "[$€-407] #,##0",
        "0%;;",
        "\\x0",
        "_-0",
        "* 0",
        "+0;-0",
    ] {
        let chart = format!(r#"{{"type": "chart", "format": {good:?}, {SERIES}}}"#);
        assert!(refused(&chart).is_empty(), "{good}: {:?}", refused(&chart));
    }
}

#[test]
fn what_a_chart_would_not_show_is_reported() {
    for (chart, piece) in [
        (
            r#""kind": "radar", "filled": true, "labels": ["a","b","c"], "series": [{"values": [1,2,3], "dash": "dotted"}]"#,
            "draws none",
        ),
        (
            r#""kind": "radar", "filled": true, "markers": true, "labels": ["a","b","c"], "series": [{"values": [1,2,3]}]"#,
            "belongs to lines",
        ),
        (
            r#""kind": "scatter", "series": [{"points": [[1,2]], "dash": "dotted"}]"#,
            "draws none",
        ),
        (
            r#""kind": "pie", "labels": ["a"], "series": [{"values": [1], "color": "red"}]"#,
            "colour of its own",
        ),
        (
            r#""y_axis": {"hidden": true, "title": "t"}, "labels": ["a"], "series": [{"values": [1]}]"#,
            "shows no title",
        ),
        (
            r#""y_axis": {"log": 10, "max": -5}, "labels": ["a"], "series": [{"values": [1]}]"#,
            "no place for zero",
        ),
        (
            r#""kind": "scatter", "series": [{"x": [null, null], "values": [1, 2]}]"#,
            "none of the dots",
        ),
        (
            r#""kind": "scatter", "series": [{"x": [1, null], "values": [null, 2]}]"#,
            "none of the dots",
        ),
        (
            r#""labels": ["a"], "series": [{"values": [1], "labels": ["a"]}]"#,
            "belong to the chart",
        ),
    ] {
        one_problem(&format!(r#"{{"type": "chart", {chart}}}"#), piece);
    }
}

#[test]
fn small_numbers_and_shares_are_readable() {
    let chart = |inner: &str| {
        let p = render_content(&format!(r#"{{"type": "chart", {inner}}}"#));
        String::from_utf8(p.parts["word/charts/chart1.xml"].clone()).unwrap()
    };
    let xml = chart(
        r#""show_values": true, "labels": ["a", "b"], "series": [{"values": [0.00001, 0.00002]}]"#,
    );
    assert!(xml.contains("#,##0.00000\""), "{xml}");
    let xml = chart(
        r#""stacking": "percent", "labels": ["a"], "series": [
            {"name": "a", "values": [1]}, {"name": "b", "values": [2]},
            {"name": "c", "values": [1], "axis": "secondary"},
            {"name": "d", "values": [2], "axis": "secondary"}]"#,
    );
    let axes: Vec<&str> = xml.split("<c:valAx>").skip(1).collect();
    assert_eq!(axes.len(), 2);
    assert!(
        axes.iter().all(|a| a.contains(r#"formatCode="0%""#)),
        "{xml}"
    );
    // The description is cut by letters, not by bytes.
    let names: Vec<String> = (0..400).map(|i| format!("Μεγάλη τιμή {i}")).collect();
    let json =
        serde_json::json!({"type": "chart", "labels": names, "series": [{"values": vec![1; 400]}]});
    let p = render_content(&json.to_string());
    let alt = p.document().descendants("wp:docPr")[0]
        .attr("descr")
        .unwrap()
        .chars()
        .count();
    assert!((1900..=2000).contains(&alt), "{alt}");
}

#[test]
fn the_schema_of_charts_says_what_is_taken() {
    let schema = hieratic::schema();
    let series = &schema["$defs"]["ChartSeries"]["properties"];
    let null = serde_json::json!({"type": "null"});
    for key in ["values", "x", "sizes", "colors"] {
        let options = series[key]["items"]["anyOf"].as_array().unwrap();
        assert!(options.contains(&null), "{key}");
    }
    let text = series["dash"].to_string();
    assert!(!text.contains("wavy") && !text.contains("double"), "{text}");
    assert!(!series["labels"].to_string().contains("\"array\""));
}

#[test]
fn a_link_around_a_formula_keeps_it_in_the_line() {
    let p = render_content(
        r#"[{"type": "link", "to": "https://example.org", "text": [{"type": "math", "tex": "x"}]}]"#,
    );
    assert_eq!(text_of(p.document().descendants("w:p")[0]), "\u{200b}");
}
