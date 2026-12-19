//! What the ninth review found in shapes, groups, covers and large first
//! letters: each finding, and that it is fixed. What it found in the
//! workbooks of charts is in `charts.rs`.

mod common;

use std::time::Instant;

use common::{Package, problems, render, render_content};
use hieratic::xml::Element;
use serde_json::{Map, Value, json};

#[track_caller]
fn one_problem(content: &Value, path: &str, piece: &str) {
    let found = problems(&json!({"hieratic": 1, "content": content}).to_string());
    assert!(
        found.len() == 1 && found[0].contains(path) && found[0].contains(piece),
        "expected only \"{path}\" with \"{piece}\" in {found:?}"
    );
}

fn drawn(content: &Value) -> Element {
    let p = render_content(&content.to_string());
    p.document()
}

fn number(e: &Element, key: &str) -> i64 {
    e.attr(key).unwrap().parse().unwrap()
}

#[test]
fn floods_of_mistakes_end_in_time() {
    let start = Instant::now();
    // Lines that lead nowhere.
    let mut parts: Vec<Value> = (0..4000)
        .map(|i| json!({"type": "rect", "width": 5, "height": 5, "name": format!("shape number {i}")}))
        .collect();
    parts.extend((0..4000).map(
        |i| json!({"type": "line", "from": format!("shapq numbr {i}"), "to": "shape number 1"}),
    ));
    let found = problems(
        &json!({"hieratic": 1, "content": [{"type": "group", "elements": parts}]}).to_string(),
    );
    assert!(found.len() >= 100 && found[0].contains("did you mean"));
    // Properties nobody knows.
    let mut rect = Map::new();
    rect.insert("type".into(), "rect".into());
    for i in 0..100_000 {
        rect.insert(format!("zz{i}"), 1.into());
    }
    let found = problems(&json!({"hieratic": 1, "content": [rect]}).to_string());
    assert!(found.len() >= 100);
    assert!(start.elapsed().as_secs() < 20, "{:?}", start.elapsed());
}

type Section = (Vec<(String, String)>, Option<String>, Option<String>);

/// The sections of a document: the kinds of headers and footers they name
/// with their text, the type and the first page number.
fn sections(p: &Package) -> Vec<Section> {
    let rels = p.xml("word/_rels/document.xml.rels");
    p.document()
        .descendants("w:sectPr")
        .iter()
        .map(|s| {
            let margins = s
                .elements()
                .filter(|e| e.name.ends_with("Reference"))
                .map(|e| {
                    let id = e.attr("r:id").unwrap();
                    let target = rels
                        .elements()
                        .find(|r| r.attr("Id") == Some(id))
                        .and_then(|r| r.attr("Target"))
                        .unwrap()
                        .to_owned();
                    let kind = format!("{} {}", &e.name[2..8], e.attr("w:type").unwrap());
                    let part = p.xml(&format!("word/{target}"));
                    let fields = part.descendants("w:instrText").len();
                    (
                        kind,
                        format!("{}{}", common::text_of(&part), "#".repeat(fields)),
                    )
                })
                .collect();
            let value =
                |name: &str, key: &str| s.child(name).and_then(|e| e.attr(key)).map(str::to_owned);
            (
                margins,
                value("w:type", "w:val"),
                value("w:pgNumType", "w:start"),
            )
        })
        .collect()
}

#[test]
fn a_section_after_the_cover_begins_the_document() {
    let p = render(
        &json!({"hieratic": 1,
            "page": {"header": "usual", "first_header": "first", "columns": 2, "valign": "middle"},
            "content": [
                {"type": "section", "cover": true, "page": {"numbering": "i"}, "content": ["c"]},
                {"type": "section", "page": {"start": "odd"}, "content": ["a"]},
                {"type": "section", "page": {"start": "even"}, "content": ["b"]}
        ]})
        .to_string(),
    );
    let s = sections(&p);
    assert_eq!(s.len(), 3);
    assert!(
        s[1].0.contains(&("header first".into(), "first".into())),
        "{s:?}"
    );
    assert_eq!(
        (s[1].1.as_deref(), s[1].2.as_deref()),
        (Some("oddPage"), Some("1"))
    );
    assert!(
        !s[2]
            .0
            .iter()
            .any(|(k, t)| k == "header first" && t == "first")
    );
    assert_eq!(
        (s[2].1.as_deref(), s[2].2.as_deref()),
        (Some("evenPage"), None)
    );
    // The cover shows the number it asks for, and has one column.
    assert!(
        s[0].0
            .iter()
            .any(|(k, t)| k == "footer default" && t.ends_with('#')),
        "{s:?}"
    );
    let doc = p.document();
    let sects = doc.descendants("w:sectPr");
    assert!(sects[0].child("w:vAlign").is_none());
    assert!(
        sects[0]
            .child("w:cols")
            .is_none_or(|c| c.attr("w:num").is_none_or(|n| n == "1"))
    );
    assert_eq!(sects[1].child("w:cols").unwrap().attr("w:num"), Some("2"));
}

#[test]
fn headers_end_with_their_section() {
    for cover in [true, false] {
        let p = render(
            &json!({"hieratic": 1, "content": [
                {"type": "section", "cover": cover, "page": {"header": "H", "footer": "F"}, "content": ["c"]},
                "a"
            ]})
            .to_string(),
        );
        let s = sections(&p);
        let want = |kind: &str| (kind.to_owned(), String::new());
        assert!(
            s[1].0.contains(&want("header default")) && s[1].0.contains(&want("footer default")),
            "{s:?}"
        );
    }
}

#[test]
fn parts_of_a_group_need_a_size() {
    let group = |part: Value| json!([{"type": "group", "elements": [part]}]);
    one_problem(
        &group(json!({"type": "rect", "height": 40, "content": "x"})),
        "/content/0/elements/0/width",
        "needs a width",
    );
    one_problem(
        &group(json!({"type": "line", "angle": 30})),
        "/content/0/elements/0/angle",
        "needs a length",
    );
}

#[test]
fn a_group_has_room_for_what_it_holds() {
    // A part turned onto its side: from the corner of the group to its far
    // edge, and above the corner.
    let doc = drawn(&json!([{"type": "group", "elements": [
        {"type": "rect", "width": 100, "height": 20, "rotate": 90}]}]));
    let ext = doc.descendants("wp:extent")[0].clone();
    assert_eq!(
        (number(&ext, "cx"), number(&ext, "cy")),
        (762_000, 1_270_000)
    );
    let room = doc.descendants("wp:effectExtent")[0].clone();
    assert!(number(&room, "l") > 0, "room for the line around it");
    // A part that is larger than Word draws keeps its form: the group is
    // brought to size, not the part.
    let doc = drawn(&json!([{"type": "group", "width": 300, "elements": [
        {"type": "circle", "radius": 1000}]}]));
    let shape = doc.descendants("wps:wsp")[0].descendants("a:ext")[0].clone();
    assert_eq!(
        (number(&shape, "cx"), number(&shape, "cy")),
        (25_400_000, 25_400_000)
    );
}

#[test]
fn outlines_stay_within_what_office_counts() {
    let doc = drawn(&json!([{"type": "polygon", "width": 100,
        "points": [[0, 0], [100_000, 0], [0, 50_000]]}]));
    for e in doc.descendants("a:path") {
        assert!(number(e, "w") < i64::from(i32::MAX) && number(e, "w") == 2 * number(e, "h"));
    }
    for e in doc.descendants("a:pt") {
        assert!(number(e, "x").abs() < i64::from(i32::MAX));
    }
    // A straight line has no width that could be brought to size.
    let doc = drawn(&json!([{"type": "curve", "path": "M 0 0 L 0 100", "width": 50}]));
    let ext = doc.descendants("wp:extent")[0].clone();
    assert_eq!((number(&ext, "cx"), number(&ext, "cy")), (0, 1_270_000));
}

#[test]
fn lines_meet_the_outline() {
    let starts_at = |part: Value| {
        let doc = drawn(&json!([{"type": "group", "elements": [
            part,
            {"type": "rect", "name": "b", "x": 200, "width": 100, "height": 100},
            {"type": "line", "from": "a", "to": "b"}]}]));
        let shapes = doc.descendants("wps:wsp");
        number(shapes.last().unwrap().descendants("a:off")[0], "x") / 12_700
    };
    assert_eq!(
        starts_at(
            json!({"type": "shape", "shape": "triangle", "name": "a", "width": 100, "height": 100})
        ),
        75
    );
    let points = json!([[0, 0], [100, 0], [0, 100]]);
    assert_eq!(
        starts_at(json!({"type": "polygon", "name": "a", "points": points})),
        50
    );
    assert_eq!(
        starts_at(json!({"type": "polygon", "name": "a", "points": points, "flip": "horizontal"})),
        100
    );
    // A picture has a name as well; a line is nothing to lead to.
    let dot = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";
    assert_eq!(
        starts_at(
            json!({"type": "image", "src": dot, "name": "a", "width": 60, "height": 100, "fit": "stretch", "decorative": true})
        ),
        60
    );
    one_problem(
        &json!([{"type": "group", "elements": [
            {"type": "line", "name": "a", "from": [0, 0], "to": [10, 10]},
            {"type": "line", "from": "a", "to": [50, 50]}]}]),
        "/content/0/elements/1/from",
        "cannot lead to another line",
    );
}

#[test]
fn text_needs_room_in_round_shapes_too() {
    for (shape, path, piece) in [
        (
            json!({"type": "ellipse", "width": 100, "height": 15, "content": "x"}),
            "height",
            "too low",
        ),
        (
            json!({"type": "circle", "radius": 8, "content": "x"}),
            "radius",
            "too low",
        ),
        (
            json!({"type": "rect", "width": 9, "height": 100, "content": "x"}),
            "width",
            "too narrow",
        ),
    ] {
        one_problem(&json!([shape]), &format!("/content/0/{path}"), piece);
    }
    assert!(
        problems(r#"{"hieratic": 1, "content": [{"type": "circle", "radius": 8, "inset": 0, "content": "x"}]}"#)
            .is_empty()
    );
}

#[test]
fn large_letters_fit_what_is_around_them() {
    let text = "Once there was a letter larger than the others.";
    // Word has none in tables.
    one_problem(
        &json!([{"type": "table", "rows": [[{"type": "paragraph", "drop_cap": true, "text": text}]]}]),
        "/drop_cap",
        "in the text of the document only",
    );
    // The page break of a style happens once.
    let p = render(
        &json!({"hieratic": 1, "styles": {"chapter": {"page_break_before": true}},
            "content": ["x", {"type": "paragraph", "style": "chapter", "drop_cap": true, "text": text, "fill": "yellow", "inset": 4, "stroke": "1pt red"}]})
        .to_string(),
    );
    let doc = p.document();
    let pars = doc.descendants("w:p");
    let breaks = |p: &Element| {
        p.descendants("w:pageBreakBefore")
            .first()
            .map(|b| b.attr("w:val").unwrap_or("1").to_owned())
    };
    assert_eq!(breaks(pars[1]), None);
    assert_eq!(breaks(pars[2]).as_deref(), Some("0"));
    // The letter stands on the same ground as the text.
    for name in ["w:shd", "w:pBdr"] {
        assert_eq!(pars[1].descendants(name).len(), 1, "{name}");
    }
    // Nothing beyond what Word takes.
    let doc = drawn(&json!([{"type": "paragraph", "drop_cap": 10, "size": 1000, "text": text}]));
    for s in doc.descendants("w:spacing") {
        assert!(
            s.attr("w:line")
                .is_none_or(|l| l.parse::<i64>().unwrap() <= 31_680)
        );
    }
    // A letter stays whole in scripts that write vowels as signs.
    for (text, letter) in [
        ("किताब", "कि"),
        ("क्षमा", "क्ष"),
        ("เกม", "เก"),
        ("\u{201E}Öl", "\u{201E}Ö"),
    ] {
        let doc = drawn(&json!([{"type": "paragraph", "drop_cap": true, "text": text}]));
        assert_eq!(common::text_of(doc.descendants("w:p")[0]), letter);
    }
}

#[test]
fn the_background_lies_below_the_watermark() {
    let p = render(
        &json!({"hieratic": 1, "page": {"watermark": "DRAFT", "background": [
            {"type": "rect", "width": "100%", "height": "100%", "fill": "red"}]}, "content": ["a"]})
        .to_string(),
    );
    let header = p.xml("word/header1.xml");
    let at = number(header.descendants("wp:anchor")[0], "relativeHeight");
    // Word counts the older drawings below the text from here.
    assert!(at < 503_316_480 - 251_658_752, "{at}");
}

#[test]
fn the_schema_says_what_is_taken() {
    let schema = serde_json::to_string(&hieratic::schema()).unwrap();
    let lines = r#""maximum":10,"minimum":2"#;
    assert!(
        schema.matches(lines).count() >= 2,
        "{}",
        schema.matches(lines).count()
    );
    assert!(schema.contains(r#"{"const":false}"#));
    assert!(
        problems(r#"{"hieratic": 1, "content": [{"type": "line", "start": [0, 0], "end": [50, 50]}, {"type": "rect", "fill": false}]}"#)
            .is_empty()
    );
    one_problem(
        &json!([{"type": "line", "start": [0, 0], "to": [5, 5], "end": [50, 50]}]),
        "/content/0/end",
        "said twice",
    );
}
