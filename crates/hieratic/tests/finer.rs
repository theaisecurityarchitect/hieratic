//! The finer looks of text, colours as functions, and links to labels.

mod common;

use common::{Package, problems};
use hieratic::Options;

fn parts(json: &str) -> Package {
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
fn run(props: &str) -> String {
    let json =
        format!(r#"{{"hieratic": 1, "content": [[{{"type": "span", {props}, "text": "x"}}]]}}"#);
    let x = part(&parts(&json), "word/document.xml");
    let start = x.find("<w:rPr>").expect("no look") + 7;
    let x = x[start..x.find("</w:rPr>").unwrap()].to_owned();
    x.replace(
        r#" xmlns:w14="http://schemas.microsoft.com/office/word/2010/wordml""#,
        "",
    )
}

fn warnings(props: &str) -> Vec<String> {
    let json =
        format!(r#"{{"hieratic": 1, "content": [[{{"type": "span", {props}, "text": "x"}}]]}}"#);
    hieratic::examine(json.as_bytes(), &Options::default())
        .unwrap()
        .iter()
        .map(ToString::to_string)
        .collect()
}

#[test]
fn digits_letters_and_features_are_named() {
    assert_eq!(
        run(r#""number_type": "old-style""#),
        r#"<w14:numForm w14:val="oldStyle"/>"#
    );
    assert_eq!(
        run(r#""number_width": "tabular""#),
        r#"<w14:numSpacing w14:val="tabular"/>"#
    );
    assert_eq!(run(r#""kerning": true"#), r#"<w:kern w:val="2"/>"#);
    assert_eq!(run(r#""font_width": "90%""#), r#"<w:w w:val="90"/>"#);
    assert_eq!(
        run(r#""ligatures": true"#),
        r#"<w14:ligatures w14:val="standardContextual"/>"#
    );
    assert_eq!(
        run(r#""ligatures": false"#),
        r#"<w14:ligatures w14:val="none"/>"#
    );
    assert_eq!(
        run(
            r#""ligatures": true, "features": {"dlig": 1, "hlig": true, "ss12": 1, "ss02": 1, "calt": 0}"#
        ),
        concat!(
            r#"<w14:ligatures w14:val="all"/><w14:stylisticSets><w14:styleSet w14:id="2"/>"#,
            r#"<w14:styleSet w14:id="12"/></w14:stylisticSets><w14:cntxtAlts w14:val="0"/>"#
        )
    );
    assert!(warnings(r#""features": ["smcp"]"#)[0].contains("smcp"));
}

#[test]
fn colours_go_over_into_each_other_in_letters() {
    let x = run(
        r##""color": {"gradient": "linear", "stops": ["#ff0000", {"color": "navy", "at": "25%"}, "#00ff00"], "angle": 90}"##,
    );
    assert!(x.starts_with(r#"<w:color w:val="FF0000"/>"#), "{x}");
    assert!(x.contains(r#"<w14:gs w14:pos="25000">"#) && x.contains(r#"w14:ang="5400000""#));
    let x = run(r##""text_stroke": "1pt #112233""##);
    assert!(x.contains(r#"w14:w="12700""#) && x.contains("112233"));
    // One colour within a style that has several takes their place.
    let p = parts(
        r#"{"hieratic": 1, "styles": {"heading": {"color": {"gradient": "radial", "stops": ["red", "blue"]}}},
            "content": [{"type": "heading", "text": [{"type": "span", "color": "green", "text": "x"}]}]}"#,
    );
    assert!(part(&p, "word/styles.xml").contains("w14:gradFill"));
    assert!(part(&p, "word/document.xml").contains("<w14:solidFill>"));
    let many = format!(
        r#"{{"hieratic": 1, "color": {{"gradient": "linear", "stops": [{}]}}, "content": []}}"#,
        ["\"red\""; 11].join(",")
    );
    assert!(problems(&many)[0].contains("at most 10"));
    // Letters have one colour where Word has nothing finer.
    let found = warnings(r#""color": {"pattern": "dots", "color": "navy"}"#);
    assert!(found.iter().any(|w| w.contains("colour")), "{found:?}");
}

#[test]
fn lines_at_text_and_highlights_say_how_they_look() {
    assert_eq!(
        run(r##""underline": {"stroke": "2pt #cc3333 dotted"}"##),
        r#"<w:u w:val="dottedHeavy" w:color="CC3333"/>"#
    );
    assert_eq!(run(r#""underline": {}"#), r#"<w:u w:val="single"/>"#);
    assert_eq!(run(r#""strike": {}"#), "<w:strike/>");
    let x = run(r##""highlight": {"fill": "#ddffdd", "stroke": "0.5pt #339933"}"##);
    assert!(
        x.contains("<w:bdr ") && x.contains(r#"w:fill="DDFFDD""#),
        "{x}"
    );
    assert_eq!(
        warnings(r#""underline": {"offset": "2pt"}, "overline": true, "costs": {"runt": "0%"}"#)
            .len(),
        3
    );
    assert!(warnings(r#""highlight": {"fill": "red"}"#).is_empty());
}

#[test]
fn colours_are_written_as_functions() {
    assert_eq!(
        run(r#""color": "rgb(20, 40, 60)""#),
        r#"<w:color w:val="14283C"/>"#
    );
    assert_eq!(
        run(r#""color": "linear-rgb(1 0 0)""#),
        r#"<w:color w:val="FF0000"/>"#
    );
    let bad = |c: &str| {
        problems(&format!(
            r#"{{"hieratic": 1, "color": "{c}", "content": []}}"#
        ))[0]
            .clone()
    };
    assert!(bad("rgb(1, 2)").contains("numbers are wrong"));
    assert!(bad("rgb(1, 2, 3, 50%)").contains("cover"));
    let x = part(
        &parts(
            r#"{"hieratic": 1, "content": [{"type": "divider", "stroke": "2pt + rgb(200, 0, 100) dashed"}]}"#,
        ),
        "word/document.xml",
    );
    assert!(x.contains("C80064") && x.contains(r#"w:val="dashed""#));
}

#[test]
fn a_link_names_a_label_without_a_sign() {
    let json = |to: &str| {
        format!(
            r#"{{"hieratic": 1, "content": [{{"type": "heading", "text": "A", "label": "fig:a"}}, [{{"type": "link", "to": "{to}", "text": "x"}}]]}}"#
        )
    };
    let x = part(&parts(&json("fig:a")), "word/document.xml");
    assert!(x.contains("<w:hyperlink w:anchor="));
    assert!(problems(&json("nowhere"))[0].contains("no element with the label"));
    assert!(problems(&json("example.com"))[0].contains("starts with https:"));
    for to in ["javascript:alert", "file:x", "www.example.com", "a b"] {
        assert!(
            problems(&json(to))[0].contains("cannot be the target"),
            "{to}"
        );
    }
}
