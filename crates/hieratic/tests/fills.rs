//! Fills and lines in all their forms, and forms to fill in.

mod common;

use common::{problems, render_content};
use hieratic::Options;

fn xml(content: &str) -> String {
    let p = render_content(&format!("[{content}]"));
    p.assert_sound();
    p.raw("word/document.xml")
}

fn warnings(content: &str) -> Vec<String> {
    let json = format!(r#"{{"hieratic": 1, "content": [{content}]}}"#);
    hieratic::examine(json.as_bytes(), &Options::default())
        .unwrap()
        .iter()
        .map(ToString::to_string)
        .collect()
}

#[track_caller]
fn refused(content: &str, piece: &str) {
    let json = format!(r#"{{"hieratic": 1, "content": [{content}]}}"#);
    let found = problems(&json);
    assert!(
        found.iter().any(|p| p.contains(piece)),
        "{content}: {found:?}"
    );
}

fn rect(fill: &str) -> String {
    format!(r#"{{"type": "rect", "width": "2cm", "height": "1cm", "fill": {fill}}}"#)
}

#[test]
fn word_draws_what_it_can_itself() {
    let x = xml(&rect(
        r#"{"gradient": "linear", "stops": ["red", "blue"], "steps": 2}"#,
    ));
    assert!(x.contains("<a:gradFill") && !x.contains("<a:blipFill"));
    // Each step begins where the one before it ends.
    assert!(x.matches(r#"pos="50000""#).count() == 2, "{x}");
    let x = xml(&rect(r#"{"pattern": "grid", "color": "navy"}"#));
    assert!(x.contains("<a:pattFill"));
}

#[test]
fn what_word_cannot_draw_becomes_a_picture() {
    for fill in [
        r#"{"gradient": "conic", "stops": ["red", "blue"]}"#,
        r#"{"gradient": "radial", "stops": ["red", "blue"], "focus": ["30%", "30%"]}"#,
        r#"{"pattern": "dots", "color": "navy", "gap": "3mm"}"#,
        r#"{"tile": [{"type": "circle", "radius": "2mm", "fill": "teal"}], "gap": "1mm"}"#,
    ] {
        let p = render_content(&format!("[{}]", rect(fill)));
        p.assert_sound();
        assert!(p.raw("word/document.xml").contains("<a:blipFill"), "{fill}");
        assert!(p.parts.keys().any(|n| n.ends_with(".png")), "{fill}");
    }
}

#[test]
fn boxes_and_pages_go_over_into_colours() {
    let x = xml(
        r#"{"type": "block", "fill": {"gradient": "linear", "stops": ["red", "blue"]}, "content": ["Inside", {"type": "list", "items": ["a"]}]}"#,
    );
    assert!(x.contains("<a:gradFill") && x.contains("Inside"));
    let json = r#"{"hieratic": 1, "page": {"fill": {"gradient": "linear", "stops": ["red", "blue"]}}, "content": ["x"]}"#;
    let p = common::render(json);
    p.assert_sound();
    assert!(
        p.parts
            .keys()
            .filter(|n| n.contains("header"))
            .any(|n| p.raw(n).contains("<a:gradFill"))
    );
}

#[test]
fn lines_have_dashes_ends_and_corners() {
    let x = xml(
        r#"{"type": "rect", "width": "2cm", "height": "1cm", "stroke": {"thickness": "2pt", "cap": "round", "join": "bevel", "dash": ["4pt", "2pt"]}}"#,
    );
    assert!(x.contains(r#"cap="rnd""#) && x.contains("<a:bevel"));
    assert!(x.contains(r#"<a:ds d="200000" sp="100000"/>"#), "{x}");
    let x = xml(r#"{"type": "divider", "stroke": {"dash": "loosely-dotted"}}"#);
    assert!(x.contains("<a:custDash>"));
}

#[test]
fn one_colour_stands_for_many_where_word_has_one() {
    let found = warnings(
        r#"{"type": "table", "rows": [[{"content": "x", "fill": {"gradient": "linear", "stops": ["red", "blue"]}}]]}"#,
    );
    assert!(found.iter().any(|w| w.contains("colour")), "{found:?}");
}

#[test]
fn fills_keep_their_limits() {
    for (fill, piece) in [
        (r#"{"gradient": "linear", "stops": ["red"]}"#, "stops"),
        (
            r#"{"gradient": "linear", "stops": ["red", "blue"], "steps": 1}"#,
            "steps",
        ),
        (
            r#"{"gradient": "linear", "stops": ["red", "blue"], "focus": ["1%", "1%"]}"#,
            "focus",
        ),
        (r#"{"tile": []}"#, "tile"),
    ] {
        refused(&rect(fill), piece);
    }
    // Pictures as large as the paper, many times: there is an end to it.
    let one = r#"{"type": "rect", "width": "16cm", "height": "20cm", "fill": {"gradient": "conic", "stops": ["red", "blue"]}}"#;
    let begin = std::time::Instant::now();
    let json = format!(
        r#"{{"hieratic": 1, "content": [{}]}}"#,
        vec![one; 300].join(",")
    );
    let _ = hieratic::render(json.as_bytes(), &Options::default());
    assert!(begin.elapsed().as_secs() < 60, "{:?}", begin.elapsed());
}

#[test]
fn forms_are_filled_in() {
    let x = xml(
        r#"["Name: ", {"type": "field", "name": "name", "description": "Your name"}],
        [{"type": "field", "name": "name", "width": "5cm"}],
        [{"type": "field", "name": "news", "kind": "checkbox", "checked": true}],
        [{"type": "field", "name": "pay", "kind": "radio", "value": "card", "checked": true}],
        [{"type": "field", "name": "land", "kind": "choice", "options": ["DE", {"value": "fr", "text": "France"}], "value": "fr", "read_only": true}],
        [{"type": "field", "name": "note", "lines": 3, "value": "First"}],
        [{"type": "field", "name": "sign", "kind": "signature"}],
        [{"type": "field", "name": "date"}]"#,
    );
    assert_eq!(x.matches(r#"<w:tag w:val="name"/>"#).count(), 2);
    // The same name is the same value.
    assert_eq!(x.matches("ns0:name[1]").count(), 2);
    assert!(x.contains(r#"<w:alias w:val="Your name"/>"#));
    assert!(x.contains(r#"<w:tag w:val="pay=card"/>"#) && x.contains('\u{25CF}'));
    assert!(x.contains(r#"<w:lock w:val="contentLocked"/>"#) && x.contains("France"));
    assert!(x.contains(r#"w:multiLine="1""#));
    assert!(x.contains("DATE"), "a field of Word stays one");
}

#[test]
fn forms_say_what_is_wrong_and_what_word_lacks() {
    for (props, piece) in [
        (r#""name": "a", "kind": "radio""#, "value"),
        (r#""name": "a", "options": ["x"]"#, "options"),
        (r#""name": "a/b", "kind": "text""#, "letters"),
        (r#""name": "a", "password": true, "value": "x""#, "password"),
        (r#""name": "a", "kind": "choice""#, "options"),
        (r#""name": "a", "kind": "text", "checked": true"#, "checked"),
        (r#""name": "a", "lines": 900"#, "lines"),
        (r#""kind": "text""#, "name"),
    ] {
        refused(&format!(r#"[{{"type": "field", {props}}}]"#), piece);
    }
    for (props, piece) in [
        (r#""required": true"#, "filled in"),
        (r#""max_length": 5"#, "count"),
        (r#""comb": true"#, "place of its own"),
        (r#""password": true"#, "password"),
        (r#""kind": "radio", "value": "x""#, "lets go"),
        (r#""kind": "list", "options": ["x"]"#, "folds out"),
    ] {
        let found = warnings(&format!(r#"[{{"type": "field", "name": "a", {props}}}]"#));
        assert!(
            found.iter().any(|w| w.contains(piece)),
            "{props}: {found:?}"
        );
    }
}
