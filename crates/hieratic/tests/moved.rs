//! Content that is placed, moved, turned, hidden, blacked out or fitted.

mod common;

use common::{problems, render, render_content};

fn xml(content: &str) -> String {
    let p = render_content(&format!("[{content}]"));
    p.assert_sound();
    p.raw("word/document.xml")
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

#[test]
fn nothing_hidden_is_anywhere_in_the_file() {
    for secret in [
        r#"{"type": "redact", "content": ["Jane Example", {"type": "table", "rows": [["Jane Example"]]}]}"#,
        r#"["by ", {"type": "redact", "text": "Jane Example", "reason": "Section 7"}]"#,
        r#"["by ", {"type": "redact", "text": ["Jane ", {"type": "strong", "text": "Example"}]}]"#,
        r#"{"type": "hide", "content": ["Jane Example"]}"#,
        r#"["by ", {"type": "hide", "content": "Jane Example"}]"#,
        r#"{"type": "hide", "content": [{"type": "heading", "text": "Jane Example", "label": "j"}]}"#,
        r#"{"type": "redact", "content": [{"type": "barcode", "value": "Jane Example"}]}"#,
        r#"{"type": "choose", "height": "1cm", "options": [["Jane Example", {"type": "space", "amount": "9cm"}], ["short"]]}"#,
    ] {
        let p = render_content(&format!(
            r#"["before", {{"type": "toc"}}, {secret}, "after"]"#
        ));
        p.assert_sound();
        for (name, part) in &p.parts {
            let text = String::from_utf8_lossy(part);
            assert!(
                !text.contains("Jane") && !text.contains("Example"),
                "{secret}: {name}"
            );
        }
    }
    let x = xml(r#"["by ", {"type": "redact", "text": "Jane", "shown": true}]"#);
    assert!(x.contains("Jane"));
}

#[test]
fn anything_can_be_hidden() {
    let x = xml(
        r#"{"type": "hide", "content": [["x", {"type": "footnote", "text": "Jane"}, {"type": "math", "tex": "x^2"}], {"type": "quote", "content": ["Jane"]}, {"type": "figure", "caption": "Jane", "content": ["Jane"]}, {"type": "chart", "kind": "bar", "labels": ["Jane"], "series": [{"name": "Jane", "values": [1]}]}, {"type": "stack", "dir": "ltr", "items": ["Jane", "Jane"]}, {"type": "code", "text": "a\nb\nc"}]}"#,
    );
    assert!(!x.contains("Jane") && !x.contains("footnote"), "{x}");
    refused(
        r#"{"type": "hide", "content": [["x", {"type": "strng", "text": "y"}]]}"#,
        "there is no element",
    );
}

#[test]
fn the_length_of_a_bar_gives_nothing_away() {
    let bar = |text: &str| {
        xml(&format!(
            r#"["by ", {{"type": "redact", "text": "{text}"}}]"#
        ))
    };
    assert_eq!(bar("Ann Lee"), bar("Bob Orr"));
    assert_eq!(bar("Ann"), bar("Maria"));
}

#[test]
fn content_is_turned_scaled_and_slanted() {
    let x = xml(r#"{"type": "rotate", "angle": -10, "content": ["Turned"]}"#);
    assert!(x.contains("rot=\"21000000\""), "{x}");
    let x = xml(r#"{"type": "rotate", "angle": "0.25turn", "reflow": true, "content": ["Up"]}"#);
    assert!(
        x.contains("vert=\"vert\"") || x.contains("rot=\"5400000\""),
        "{x}"
    );
    let x = xml(r#"{"type": "scale", "x": "200%", "content": ["Larger"], "size": 10}"#);
    assert!(x.contains("<w:sz w:val=\"40\"/>"), "{x}");
    let x = xml(r#"{"type": "scale", "x": "-100%", "y": "100%", "content": ["Mirror"]}"#);
    assert!(x.contains("<a:scene3d>"), "{x}");
    let x = xml(r#"{"type": "skew", "ax": -12, "content": ["Slanted"]}"#);
    assert!(x.contains("<a:scene3d>"), "{x}");
    refused(
        r#"{"type": "rotate", "angle": "much", "content": ["x"]}"#,
        "an angle",
    );
    refused(
        r#"{"type": "scale", "x": "0%", "content": ["x"]}"#,
        "a factor",
    );
}

#[test]
fn placed_content_takes_no_room() {
    let x = xml(r#"["Text", {"type": "x"}]"#.replace(r#", {"type": "x"}"#, "").as_str());
    assert!(!x.contains("<wp:anchor"));
    let x = xml(r#"{"type": "place", "align": "top right", "content": ["DRAFT"]}"#);
    assert!(x.contains("<wp:anchor") && x.contains("DRAFT"), "{x}");
    let x = xml(r#"{"type": "place", "align": "top", "float": true, "content": ["At the top"]}"#);
    assert!(x.contains("w:tblpYSpec=\"top\""), "{x}");
}

#[test]
fn figures_float_to_an_edge_of_the_page() {
    let x = xml(
        r#"{"type": "figure", "placement": "bottom", "caption": "Below", "content": ["x"], "label": "f"}, ["See ", {"type": "ref", "to": "f"}]"#,
    );
    assert!(x.contains("w:tblpYSpec=\"bottom\"") && x.contains("Below"));
    refused(
        r#"{"type": "table", "rows": [[{"type": "figure", "placement": "top", "content": ["x"]}]]}"#,
        "floats in the text",
    );
}

#[test]
fn content_is_made_to_fit() {
    let long = "The text gets smaller until it fits. ".repeat(30);
    let x = xml(&format!(
        r#"{{"type": "fit", "width": "5cm", "height": "3cm", "content": ["{long}"]}}"#
    ));
    let sizes: Vec<u32> = x
        .split("<w:sz w:val=\"")
        .skip(1)
        .filter_map(|s| s.split('"').next()?.parse().ok())
        .collect();
    assert!(sizes.iter().any(|s| *s < 22), "{sizes:?}");
    let x = xml(&format!(
        r#"{{"type": "choose", "height": "2cm", "width": "5cm", "options": [["{long}"], ["Short"]]}}"#
    ));
    assert!(x.contains("Short") && !x.contains("smaller"));
    refused(r#"{"type": "choose", "options": []}"#, "/content/0");
}

#[test]
fn they_stand_in_headers_and_cells() {
    let p = render(
        r#"{"hieratic": 1, "page": {"header": [{"type": "rotate", "angle": 10, "content": ["x"]}]},
            "content": [{"type": "table", "rows": [[{"type": "rotate", "angle": 90, "content": ["y"]}]]}]}"#,
    );
    p.assert_sound();
}

#[test]
fn deep_and_many_end_at_the_limits() {
    let mut inner = "\"x\"".to_owned();
    for _ in 0..40 {
        inner = format!(r#"{{"type": "rotate", "angle": 3, "content": [{inner}]}}"#);
    }
    let begin = std::time::Instant::now();
    let json = format!(r#"{{"hieratic": 1, "content": [{inner}]}}"#);
    let _ = hieratic::render(json.as_bytes(), &hieratic::Options::default());
    let words = "word ".repeat(2000);
    let one = format!(r#"{{"type": "fit", "height": "3cm", "content": ["{words}"]}}"#);
    let json = format!(
        r#"{{"hieratic": 1, "content": [{}]}}"#,
        vec![one; 300].join(",")
    );
    let _ = hieratic::render(json.as_bytes(), &hieratic::Options::default());
    assert!(begin.elapsed().as_secs() < 60, "{:?}", begin.elapsed());
}

#[test]
fn pictures_and_groups_are_slanted_and_mirrored() {
    let group = r#"{"type": "group", "alt": "g", "elements": [{"type": "rect", "width": 60, "height": 40, "fill": "blue"}, {"type": "circle", "radius": 10, "x": 80}]}"#;
    let x = xml(&format!(
        r#"{{"type": "skew", "ax": 20, "content": {group}}}"#
    ));
    assert_eq!(x.matches("<a:scene3d>").count(), 2, "{x}");
    // What has no words is mirrored by the program itself.
    let x = xml(&format!(
        r#"{{"type": "scale", "x": "-100%", "y": "100%", "content": {group}}}"#
    ));
    assert!(!x.contains("<a:scene3d>"), "{x}");
    assert_eq!(x.matches("flipH=\"1\"").count(), 2, "{x}");
    // Twice is not at all, but for the room nobody sees.
    let x = xml(&format!(
        r#"{{"type": "scale", "x": "-100%", "y": "100%", "content": {{"type": "scale", "x": "-100%", "y": "100%", "content": {group}}}}}"#
    ));
    assert!(
        x.matches("flipH").count() == 1 && !x.contains("<a:scene3d>"),
        "{x}"
    );
    let x = xml(r#"{"type": "scale", "x": "-100%", "y": "100%", "content": "words"}"#);
    assert!(x.contains("<a:scene3d>"), "{x}");
    refused(
        r#"{"type": "skew", "ax": 20, "content": {"type": "skew", "ax": -40, "content": "x"}}"#,
        "once more",
    );
}

#[test]
fn moved_content_is_moved_again() {
    let x = xml(
        r#"{"type": "rotate", "angle": 15, "content": {"type": "rotate", "angle": 15, "content": "x"}}"#,
    );
    assert_eq!(x.matches("rot=\"900000\"").count(), 2, "{x}");
    // Placed at the right: the page is 160 mm wide between its margins.
    let x = xml(
        r#"{"type": "place", "align": "top right", "dx": -10, "content": {"type": "rotate", "angle": 45, "content": {"type": "rect", "width": 100, "height": 100}}}"#,
    );
    let at: f64 = 160.0 * 360.0 / 127.0 - 110.0;
    let found = x.split("<wp:posOffset>").nth(1).unwrap();
    let found: f64 = found.split('<').next().unwrap().parse().unwrap();
    assert!((found / 12_700.0 - at).abs() < 0.01, "{found}: {x}");
}

#[test]
fn sizes_grow_with_what_is_around() {
    let of = |content: &str| xml(content).contains("<w:sz w:val=\"30\"/>");
    assert!(of(
        r#"{"type": "scale", "x": "150%", "reflow": true, "content": {"type": "paragraph", "size": 10, "text": "x"}}"#
    ));
    assert!(of(
        r#"{"type": "block", "size": 10, "content": {"type": "scale", "x": "150%", "reflow": true, "content": "x"}}"#
    ));
    assert!(of(
        r#"{"type": "scale", "x": "150%", "reflow": true, "size": 10, "content": [{"type": "p", "text": "x"}]}"#
    ));
    assert!(of(
        r#"{"type": "paragraph", "size": 10, "text": ["a ", {"type": "scale", "x": "150%", "content": "x"}]}"#
    ));
    // Other names of elements and those without text are no paragraphs.
    let x = xml(
        r#"{"type": "scale", "x": "200%", "reflow": true, "content": [{"type": "h1", "text": "One"}, {"type": "divider"}]}"#,
    );
    assert!(
        x.contains("<w:pStyle w:val=\"Heading1\"/>") && x.contains("<w:sz w:val=\"64\"/>"),
        "{x}"
    );
}

#[test]
fn a_drawing_is_scaled_by_its_own_size() {
    for (content, wide, high) in [
        (
            r#"{"type": "rect", "width": 100, "height": 50}"#,
            200.0,
            25.0,
        ),
        (
            r#"{"type": "ellipse", "width": "50%", "height": 50}"#,
            160.0 * 360.0 / 127.0,
            25.0,
        ),
    ] {
        let x = xml(&format!(
            r#"{{"type": "scale", "x": "200%", "y": "50%", "reflow": true, "content": {content}}}"#
        ));
        let size = x.split("<wp:extent cx=\"").nth(1).unwrap();
        let cx: f64 = size.split('"').next().unwrap().parse().unwrap();
        let cy: f64 = size.split('"').nth(2).unwrap().parse().unwrap();
        assert!((cx / 12_700.0 - wide).abs() < 0.2, "{content}: {cx}");
        assert!((cy / 12_700.0 - high).abs() < 0.2, "{content}: {cy}");
    }
    // What is wrong with it is said, and once.
    let json = r#"{"hieratic": 1, "content": [{"type": "scale", "x": "200%", "content": {"type": "image", "src": "gone.png"}}]}"#;
    assert_eq!(problems(json).len(), 1, "{:?}", problems(json));
}

#[test]
fn content_fits_where_it_stands() {
    let fit = r#"{"type": "fit", "content": {"type": "paragraph", "size": 20, "text": "Donaudampfschifffahrt"}}"#;
    let shrinks = |json: &str| {
        !render(json)
            .raw("word/document.xml")
            .contains("<w:sz w:val=\"40\"/>")
    };
    let doc = |content: &str| format!(r#"{{"hieratic": 1, "content": [{content}]}}"#);
    assert!(!shrinks(&doc(fit)));
    assert!(shrinks(&doc(&format!(
        r#"{{"type": "table", "columns": ["4cm", "1fr"], "rows": [[{fit}, "x"]]}}"#
    ))));
    assert!(!shrinks(&doc(&format!(
        r#"{{"type": "table", "columns": ["4cm", "1fr"], "rows": [["x", {fit}]]}}"#
    ))));
    // The cell from above takes the first column.
    assert!(!shrinks(&doc(&format!(
        r#"{{"type": "table", "columns": ["4cm", "1fr"], "rows": [[{{"rowspan": 2, "content": "x"}}, "x"], [{fit}]]}}"#
    ))));
    assert!(shrinks(&doc(&format!(
        r#"{{"type": "rect", "width": "4cm", "height": "4cm", "content": {fit}}}"#
    ))));
    assert!(shrinks(&doc(&format!(
        r#"{{"type": "columns", "count": 3, "content": [{fit}]}}"#
    ))));
    assert!(shrinks(&doc(&format!(
        r#"{{"type": "section", "page": {{"columns": 3}}, "content": [{fit}]}}"#
    ))));
    assert!(!shrinks(&doc(&format!(
        r#"{{"type": "section", "page": {{"columns": 3}}, "content": ["x"]}}, {fit}"#
    ))));
    assert!(shrinks(&doc(&format!(
        r#"{{"type": "pagebreak", "page": {{"width": "9cm"}}}}, {fit}"#
    ))));
    assert!(shrinks(&doc(&format!(
        r#"{{"type": "pad", "padding": {{"left": "12cm"}}, "content": [{fit}]}}"#
    ))));
}

#[test]
fn what_floats_stands_in_the_text() {
    let float = r#"{"type": "place", "float": true, "align": "top", "content": "x"}"#;
    xml(float);
    for around in [
        format!(r#"{{"type": "table", "rows": [[{float}]]}}"#),
        format!(r#"{{"type": "block", "content": [{float}]}}"#),
    ] {
        refused(&around, "floats in the text of the document only");
    }
}

#[test]
fn looks_reach_into_drawings() {
    for content in [
        r##"{"type": "block", "color": "#123456", "content": [{"type": "rotate", "angle": 10, "content": "x"}]}"##,
        r##"{"type": "table", "rows": [{"color": "#123456", "cells": [{"type": "rect", "width": 50, "height": 30, "content": "x"}]}]}"##,
        r##"{"type": "paragraph", "color": "#123456", "text": ["", {"type": "rect", "width": 50, "height": 30, "content": "x"}]}"##,
    ] {
        let x = xml(content);
        let inside = x.split("<w:txbxContent>").nth(1).unwrap_or_default();
        let inside = inside.split("</w:txbxContent>").next().unwrap_or_default();
        assert!(
            inside.contains("<w:color w:val=\"123456\"/>"),
            "{content}: {x}"
        );
    }
}

#[test]
fn words_in_drawings_are_read_out() {
    let x = xml(r#"{"type": "rotate", "angle": 10, "content": "Read me"}"#);
    assert!(x.contains("descr=\"Read me\""), "{x}");
    let x = xml(r#"{"type": "place", "align": "top", "content": "Read me"}"#);
    assert!(!x.contains("decorative val=\"1\""), "{x}");
}

#[test]
fn unknown_words_are_told() {
    refused(
        r#"{"type": "move", "dx": 1, "content": "x", "text": "y"}"#,
        "text",
    );
    refused(
        r#"{"type": "move", "dx": 1, "content": "x", "options": []}"#,
        "options",
    );
}

#[test]
fn hidden_words_do_not_tell_their_lengths() {
    let of = |s: &str| xml(&format!(r#"{{"type": "hide", "content": ["{s}"]}}"#));
    assert_eq!(of("Jane Example"), of("Anna Exempel"));
}

/// The sizes of letters and the extents in a part.
fn numbers(x: &str, before: &str) -> Vec<f64> {
    let found = x.split(before).skip(1);
    found
        .map(|s| s.split('"').next().unwrap().parse().unwrap())
        .collect()
}

#[test]
fn deep_scales_end_soon() {
    let nest = |n: usize, x: &str| {
        let mut v = r#"{"type": "rect", "width": 10, "height": 10}"#.to_owned();
        for _ in 0..n {
            v = format!(r#"{{"type": "scale", "x": {x}, "content": [{v}]}}"#);
        }
        v
    };
    let start = std::time::Instant::now();
    xml(&nest(6, "\"101%\""));
    xml(&nest(6, "20"));
    refused(&nest(28, "\"101%\""), "deep");
    refused(&nest(28, "20"), "deep");
    assert!(start.elapsed().as_secs() < 10);
}

#[test]
fn hidden_drawings_take_no_more_than_a_page() {
    let x = xml(
        r#"{"type": "hide", "content": [["a", {"type": "span", "text": [{"type": "rect", "width": 1500, "height": 1}]}]]}"#,
    );
    assert!(x.len() < 10_000, "{}", x.len());
    let json = r#"{"hieratic": 1, "content": [{"type": "hide", "content": [[{"type": "span", "text": [{"type": "rect", "width": 9e9, "height": 1}]}]]}]}"#;
    assert!(!problems(json).is_empty());
}

#[test]
fn a_line_keeps_its_size() {
    for content in [
        r#"{"type": "heading", "text": ["a", {"type": "choose", "options": [["CH"]]}]}"#,
        r#"{"type": "heading", "text": ["a", {"type": "hide", "content": "CH"}]}"#,
        r#"{"type": "title", "text": ["a", {"type": "fit", "content": "CH"}]}"#,
        r#"["a", {"type": "footnote", "text": ["b", {"type": "choose", "options": [["CH"]]}]}]"#,
    ] {
        let x = xml(content);
        assert!(!x.contains("<w:sz "), "{content}: {x}");
    }
    let x = xml(
        r#"{"type": "heading", "text": ["a", {"type": "scale", "x": "200%", "content": "b"}]}"#,
    );
    assert!(x.contains("<w:sz w:val=\"64\"/>"), "{x}");
    let x = xml(
        r#"["a", {"type": "span", "size": 20, "text": [{"type": "scale", "x": "200%", "content": "b"}]}]"#,
    );
    assert!(x.contains("<w:sz w:val=\"80\"/>"), "{x}");
}

#[test]
fn a_group_stays_together() {
    // The form is changed by the group around it, and nothing inside.
    let x = xml(
        r#"{"type": "scale", "x": "200%", "content": [{"type": "group", "elements": [{"type": "rect", "width": 100, "height": 50, "content": {"type": "paragraph", "size": 10, "text": "x"}}, {"type": "line", "from": [0, 60], "to": [100, 60]}]}]}"#,
    );
    assert!(x.contains("<a:ext cx=\"2540000\" cy=\"1524000\"/><a:chOff x=\"0\" y=\"0\"/><a:chExt cx=\"1270000\" cy=\"762000\"/>"), "{x}");
    // Words and lines grow by themselves.
    assert!(
        x.contains("<w:sz w:val=\"40\"/>") && x.contains("<a:ln w=\"25400\""),
        "{x}"
    );
    let tip =
        r#"{"type": "shape", "shape": "callout", "width": 100, "height": 50, "tip": [50, 80]}"#;
    let of = |x: &str| x.split("<a:gd name=\"adj2\"").nth(1).unwrap()[..30].to_owned();
    let large = format!(r#"{{"type": "scale", "x": "200%", "content": {tip}}}"#);
    assert_eq!(of(&xml(tip)), of(&xml(&large)));
}

#[test]
fn what_has_a_size_of_its_own_is_made_to_fit() {
    let code = r#"{"type": "barcode", "kind": "qr", "value": "HELLO"}"#;
    let x = xml(&format!(
        r#"{{"type": "fit", "height": "1.2cm", "content": [{code}, "hello"]}}"#
    ));
    let wide = numbers(&x, "<wp:extent cx=\"")[0] / 12_700.0;
    let size = numbers(&x, "<w:sz w:val=\"").pop().unwrap() / 2.0;
    assert!(
        (8.0..24.0).contains(&wide) && (3.0..10.0).contains(&size),
        "{wide} {size}: {x}"
    );
}

#[test]
fn hidden_tables_keep_their_columns() {
    let x = xml(
        r#"{"type": "hide", "content": [{"type": "table", "columns": 3, "rows": [["aaaaaaaaaaaaaaaa", "bbbbbbbbbbbbbbbb", ["cccccccccccccccc"]], [{"colspan": 2, "content": "d"}, "e"]]}]}"#,
    );
    assert_eq!(x.matches("<w:tc>").count(), 5, "{x}");
    assert!(x.contains("<w:gridSpan w:val=\"2\"/>"), "{x}");
}

#[test]
fn looks_of_pieces_of_a_line_reach_turned_words() {
    let x = xml(
        r#"["a", {"type": "span", "color": "red", "text": [{"type": "strong", "text": [{"type": "rotate", "angle": 5, "content": ["IN"]}]}]}]"#,
    );
    let inside = x.split("<w:txbxContent>").nth(1).unwrap();
    assert!(
        inside.contains("<w:b/>") && inside.contains("<w:color "),
        "{x}"
    );
}

#[test]
fn the_origin_stays_when_mirrored() {
    let x = xml(
        r#"{"type": "scale", "x": "-100%", "origin": "left", "content": [{"type": "rect", "width": 100, "height": 50}]}"#,
    );
    assert!(x.contains("<a:off x=\"-1270000\" y=\"0\"/>"), "{x}");
}

#[test]
fn mistakes_are_told_where_they_are() {
    for (content, path) in [
        (
            r#"{"type": "choose", "options": [["ok"], [{"type": "strng"}]]}"#,
            "/content/0/options/1/0/type",
        ),
        (
            r#"{"type": "hide", "content": [{"type": "paragraph", "text": "b", "colr": 1}]}"#,
            "/content/0/content/0/colr",
        ),
        (
            r#"{"type": "rotate", "angle": 5, "content": ["a", {"type": "paragraph", "text": "b", "colr": 1}]}"#,
            "/content/0/content/1/colr",
        ),
        (
            r#"["x", {"type": "rotate", "angle": 5, "text": ["a", {"type": "span", "text": "b", "colr": 1}]}]"#,
            "/content/0/1/text/1/colr",
        ),
        (
            r#"["x", {"type": "rotate", "angle": 5, "content": {"type": "span", "text": "b", "colr": 1}}]"#,
            "/content/0/1/content/colr",
        ),
        (
            r#"["x", {"type": "scale", "x": "200%", "content": [{"type": "span", "text": "b", "colr": 1}]}]"#,
            "/content/0/1/content/0/colr",
        ),
    ] {
        let found = problems(&format!(r#"{{"hieratic": 1, "content": [{content}]}}"#));
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].starts_with(path), "{path}: {found:?}");
    }
}

#[test]
fn what_spans_the_page_has_its_width() {
    for place in [
        r#""float": true, "scope": "page", "align": "top""#,
        r#""align": "top""#,
    ] {
        let x = render(&format!(
            r#"{{"hieratic": 1, "page": {{"columns": 2}}, "content": [{{"type": "place", {place}, "content": [{{"type": "rotate", "angle": 1, "content": [{{"type": "rect", "width": "100%", "height": 10}}]}}]}}]}}"#
        ))
        .raw("word/document.xml");
        let wide = numbers(&x, "<wp:extent cx=\"")[0] / 12_700.0;
        assert!((wide - 453.5).abs() < 1.0, "{place}: {wide}");
    }
}

#[test]
fn drawings_among_text_are_brought_to_size() {
    for drawn in [
        r#"{"type": "group", "align": "center", "elements": [{"type": "rect", "width": 100, "height": 50}, {"type": "rect", "y": 60, "width": 100, "height": 40}]}"#,
        r#"{"type": "barcode", "kind": "qr", "width": 100, "value": "abc", "align": "center"}"#,
        r#"{"type": "rect", "width": 100, "height": 100, "align": "center", "below": 4}"#,
    ] {
        let x = xml(&format!(
            r#"{{"type": "scale", "x": "50%", "reflow": true, "content": ["t", {drawn}]}}"#
        ));
        let wide = numbers(&x, "<wp:extent cx=\"")[0] / 12_700.0;
        assert!((wide - 50.0).abs() < 0.2, "{drawn}: {wide}");
        assert!(x.contains("<w:jc w:val=\"center\"/>"), "{drawn}: {x}");
    }
    for content in [
        r#"["t", {"type": "textbox", "width": 200, "content": ["box words"]}]"#,
        r#"["t", {"type": "line", "end": "arrow"}]"#,
        r#"[{"type": "line", "end": "arrow"}]"#,
        r#"[{"type": "textbox", "width": 200, "content": ["box words"]}]"#,
        r#"["t", {"type": "scale", "x": "50%", "content": {"type": "rect", "width": 50, "height": 50}}]"#,
    ] {
        xml(&format!(
            r#"{{"type": "scale", "x": "50%", "reflow": true, "content": {content}}}"#
        ));
    }
    let words = "word ".repeat(400);
    let mut v = format!(r#"["{words}", {{"type": "rect", "width": 100, "height": 50}}]"#);
    for high in 0..10 {
        v = format!(
            r#"{{"type": "fit", "height": {}, "content": {v}}}"#,
            120 + 20 * high
        );
    }
    xml(&v);
}

#[test]
fn sizes_of_styles_count() {
    let x = render(
        r#"{"hieratic": 1, "styles": {"normal": {"size": 20}, "quote": {"size": 16}}, "content": [["a", {"type": "scale", "x": "200%", "content": ["b"]}], {"type": "quote", "content": [["a", {"type": "scale", "x": "200%", "content": ["b"]}]]}]}"#,
    )
    .raw("word/document.xml");
    assert_eq!(numbers(&x, "<w:sz w:val=\""), [80.0, 64.0], "{x}");
}

#[test]
fn boxes_in_quotations_have_the_size_of_the_words_beside() {
    let words = r#"["qq", {"type": "textbox", "width": 200, "height": 200, "content": ["IN"]}]"#;
    for (quote, wanted) in [
        (
            format!(r#"{{"type": "quote", "size": 32, "content": [{words}]}}"#),
            64.0,
        ),
        (
            format!(
                r#"{{"type": "block", "size": 30, "content": [{{"type": "quote", "content": [{words}]}}]}}"#
            ),
            60.0,
        ),
    ] {
        let x = render(&format!(
            r#"{{"hieratic": 1, "styles": {{"quote": {{"size": 16}}}}, "content": ["a", {quote}]}}"#
        ))
        .raw("word/document.xml");
        let found = numbers(&x, "<w:sz w:val=\"");
        assert!(
            found.len() >= 2 && found.iter().all(|s| *s == wanted),
            "{found:?}: {x}"
        );
    }
}

#[test]
fn shapes_in_drawings_keep_their_looks() {
    let x = xml(
        r#"{"type": "scale", "x": "200%", "content": [{"type": "textbox", "width": 100, "height": 50, "size": 20, "bold": true, "content": ["IN"]}]}"#,
    );
    assert!(
        x.contains("<w:sz w:val=\"80\"/>") && x.contains("<w:b/>"),
        "{x}"
    );
}

#[test]
fn columns_can_be_hidden_and_blanks_have_an_end() {
    xml(r#"{"type": "hide", "content": [{"type": "columns", "content": ["a"]}]}"#);
    let line = r#"[{"type": "span", "text": [{"type": "rect", "width": 1584, "height": 1}]}]"#;
    let all = vec![line; 15_000].join(",");
    refused(
        &format!(r#"{{"type": "hide", "content": [{all}]}}"#),
        "hundred pages",
    );
}

#[test]
fn a_moved_drawing_stands_where_it_says() {
    for drawn in [
        r#"{"type": "rect", "width": 30, "height": 10, "align": "right", "above": 30}"#,
        r#"{"type": "barcode", "kind": "qr", "width": 100, "value": "abc", "align": "right", "above": 30}"#,
        r#"{"type": "scale", "x": "50%", "content": [{"type": "rect", "width": 30, "height": 10, "align": "right", "above": 30}]}"#,
    ] {
        for how in [
            r#""type": "rotate", "angle": 10"#,
            r#""type": "scale", "x": "150%""#,
            r#""type": "skew", "ax": 10"#,
            r#""type": "move", "dx": 10"#,
        ] {
            let x = xml(&format!(r#"{{{how}, "content": {drawn}}}"#));
            assert!(
                x.contains("<w:jc w:val=\"right\"/>") && x.contains("w:before=\"600\""),
                "{x}"
            );
        }
    }
    let x = xml(
        r#"["a", {"type": "rotate", "angle": 10, "content": {"type": "rect", "width": 30, "height": 10, "wrap": "square", "x": 50}}]"#,
    );
    assert!(
        x.contains("<wp:anchor") && x.contains("<wp:wrapSquare"),
        "{x}"
    );
    refused(
        r#"{"type": "rotate", "angle": 10, "content": [{"type": "rect", "width": 30, "height": 10, "align": "up"}]}"#,
        "/content/0/content/0/align",
    );
    // How it stands does not hide how large it is.
    let x = xml(
        r#"{"type": "fit", "width": 50, "height": 50, "content": {"type": "barcode", "kind": "qr", "width": 100, "value": "abc", "align": "center"}}"#,
    );
    let wide = numbers(&x, "<wp:extent cx=\"")[0] / 12_700.0;
    assert!((40.0..50.1).contains(&wide), "{wide}");
}

#[test]
fn deep_nests_do_not_need_much_of_the_stack() {
    let mut v = "[\"a\"]".to_owned();
    for i in 0..22 {
        let tag = ["fit", "box", "hide", "block"][i % 4];
        let more = if tag == "fit" {
            ", \"height\": 300"
        } else {
            ""
        };
        v = format!(r#"[{{"type": "{tag}"{more}, "content": {v}}}]"#);
    }
    xml(v.trim_start_matches('[').trim_end_matches(']'));
}

#[test]
fn drawings_in_larger_text_grow_once() {
    let size = |content: &str, style: &str| {
        let x = render(&format!(
            r#"{{"hieratic": 1, "styles": {{{style}}}, "content": [{content}]}}"#
        ))
        .raw("word/document.xml");
        (
            numbers(&x, "<w:sz w:val=\""),
            numbers(&x, "<wp:extent cx=\""),
            x,
        )
    };
    let scaled = |drawn: &str| {
        format!(r#"{{"type": "scale", "x": "200%", "reflow": true, "content": ["t", {drawn}]}}"#)
    };
    let words = r#"{"type": "textbox", "width": 200, "height": 200, "content": ["IN"]}"#;
    for (content, style, wanted) in [
        (scaled(words), "", 44.0),
        (scaled(words), r#""normal": {"size": 20}"#, 80.0),
        (format!("[{}]", scaled(words)), "", 44.0),
        (
            scaled(&format!(r#"{{"type": "group", "elements": [{words}]}}"#)),
            "",
            44.0,
        ),
        (
            scaled(&format!(
                r#"{{"type": "block", "size": "2em", "content": ["p", {words}]}}"#
            )),
            "",
            88.0,
        ),
        (
            scaled(&format!(
                r#"{{"type": "list", "size": "2em", "items": [["p", {words}]]}}"#
            )),
            "",
            88.0,
        ),
        (
            scaled(&format!(
                r#"{{"type": "quote", "content": ["q", ["qq", {words}]]}}"#
            )),
            r#""quote": {"size": 16}, "normal": {"size": 20}"#,
            64.0,
        ),
        (
            scaled(&words.replace("\"width\"", "\"size\": \"2em\", \"width\"")),
            "",
            88.0,
        ),
        (
            scaled(&words.replace("\"width\"", "\"size\": 20, \"width\"")),
            "",
            80.0,
        ),
    ] {
        let (sizes, _, x) = size(&content, style);
        assert_eq!(sizes.last(), Some(&wanted), "{content}: {x}");
    }
    for (drawn, wide) in [
        (
            r#"{"type": "rect", "width": "10em", "height": "2em"}"#,
            220.0,
        ),
        (r#"{"type": "circle", "radius": "3em"}"#, 132.0),
        (r#"{"type": "line", "length": "10em"}"#, 220.0),
        (
            r#"{"type": "barcode", "kind": "qr", "value": "a", "width": "5em"}"#,
            110.0,
        ),
    ] {
        let found = size(&scaled(drawn), "").1[0] / 12_700.0;
        assert!((found - wide).abs() < 1.5, "{drawn}: {found}");
    }
    let x = size(
        &scaled(r#"{"type": "rect", "width": 100, "height": 50, "above": "1em"}"#),
        "",
    )
    .2;
    assert!(x.contains("w:before=\"440\""), "{x}");
    // What is high enough for its words stays so.
    let low = r#"{"type": "rect", "width": 100, "height": 20, "content": ["IN"]}"#;
    for by in ["50%", "200%"] {
        xml(&format!(
            r#"{{"type": "scale", "x": "{by}", "content": [{low}]}}"#
        ));
        xml(&format!(
            r#"{{"type": "scale", "x": "{by}", "reflow": true, "content": ["w", {low}]}}"#
        ));
    }
    xml(&format!(
        r#"{{"type": "fit", "height": 30, "content": ["w", {low}]}}"#
    ));
    // Also if it is turned.
    let x = size(
        &scaled(
            r#"{"type": "rotate", "angle": 10, "content": [{"type": "rect", "width": 100, "height": 50, "above": 20}]}"#,
        ),
        "",
    )
    .2;
    assert!(x.contains("w:before=\"800\""), "{x}");
}

#[test]
fn turned_boxes_have_room_for_their_words() {
    let words = "many words here to fill ".repeat(8);
    let high = |more: &str, tag: &str| {
        let x = xml(&format!(
            r#"{{"type": "rotate", "angle": 0.01, "content": [{{"type": "{tag}", "width": 200, {more} "content": ["{words}"]}}]}}"#
        ));
        numbers(&x, "cy=\"")[0] / 12_700.0
    };
    let plain = high("", "textbox");
    assert!(high("\"size\": 30,", "textbox") > 4.0 * plain);
    assert!(high("\"inset\": 40,", "textbox") > 1.5 * plain);
    assert!(high("", "ellipse") > 1.5 * plain);
}

#[test]
fn a_place_says_where_a_turned_drawing_stands() {
    for more in [r#""align": "center""#, r#""wrap": "square", "x": 5"#] {
        for holds in ["content", "text"] {
            let x = xml(&format!(
                r#"{{"type": "place", "align": "top right", "content": [{{"type": "rotate", "angle": 5, "{holds}": [{{"type": "rect", "width": 100, "height": 50, {more}}}]}}]}}"#
            ));
            assert!(x.contains("<wp:align>right</wp:align>"), "{x}");
        }
    }
    xml(
        r#"{"type": "rotate", "angle": 10, "content": [{"type": "scale", "x": "50%", "text": [{"type": "rect", "width": 100, "height": 50, "align": "center"}]}]}"#,
    );
    // Nobody can set what is used inside.
    refused(
        r#"{"type": "rect", "width": 100, "height": 50, "\u0000larger": 2}"#,
        "U+0000",
    );
}

#[test]
fn words_in_groups_are_kept_after_a_table_at_the_start() {
    let group = r#"{"type": "group", "elements": [{"type": "textbox", "width": 120, "height": 40, "content": ["IN"]}]}"#;
    let table = |more: &str| format!(r#"{{"type": "table", "rows": [["x"]]{more}}}"#);
    let thin = "<w:spacing w:before=\"0\" w:after=\"0\" w:line=\"1\" w:lineRule=\"exact\"/>";
    let has = |content: &str| xml(content).contains(thin);
    let broken = render(&format!(
        r#"{{"hieratic": 1, "styles": {{"normal": {{"page_break_before": true}}}}, "content": [{}, {group}]}}"#,
        table("")
    ));
    assert!(!broken.raw("word/document.xml").contains(thin));
    let heading = render(&format!(
        r#"{{"hieratic": 1, "styles": {{"heading1": {{"page_break_before": true}}, "big": {{"size": 30}}}}, "content": [{{"type": "table", "rows": [[[{{"type": "paragraph", "style": "big", "text": "x"}}]]]}}, {group}]}}"#
    ));
    assert!(heading.raw("word/document.xml").contains(thin));
    let x = xml(&format!("{}, {group}", table("")));
    assert!(
        x.contains("<w:suppressLineNumbers/><w:pBdr><w:top w:val=\"nil\"/>"),
        "{x}"
    );
    assert!(has(&format!("{}, {group}", table(""))));
    assert!(!has(&format!(r#""a", {}, {group}"#, table(""))));
    assert!(!has(&table("")));
    assert!(!has(&format!(
        r#"{}, {{"type": "group", "elements": [{{"type": "rect", "width": 9, "height": 9}}]}}"#,
        table("")
    )));
}

#[test]
fn text_is_twice_as_large_whatever_gave_it_its_size() {
    let sizes = |styles: &str, content: &str| -> Vec<f64> {
        let x = render(&format!(
            r#"{{"hieratic": 1, "styles": {{{styles}}}, "content": [{content}]}}"#
        ));
        let (x, all) = (x.raw("word/document.xml"), x.raw("word/styles.xml"));
        let named = |id: &str| {
            let at = all.find(&format!("w:styleId=\"{id}\""))?;
            let one = all[at..].split("</w:style>").next()?;
            numbers(one, "<w:sz w:val=\"").first().copied()
        };
        let of = |piece: &str| {
            let (before, _) = piece.rsplit_once("<w:t")?;
            let run = before.rsplit_once("<w:r>").map_or("", |r| r.1);
            let par = before.rsplit_once("<w:p>").map_or("", |r| r.1);
            let style = par
                .split_once("<w:pStyle w:val=\"")
                .and_then(|s| s.1.split('"').next())
                .unwrap_or("Normal");
            numbers(run, "<w:sz w:val=\"")
                .first()
                .copied()
                .or_else(|| named(style))
                .or_else(|| named("Normal"))
                .or_else(|| {
                    let usual = all.split("</w:docDefaults>").next()?;
                    numbers(usual, "<w:sz w:val=\"").first().copied()
                })
                .or(Some(22.0))
        };
        x.split("</w:t>").filter_map(of).collect()
    };
    let pieces = [
        r#""a""#,
        r#"{"type": "paragraph", "text": "a"}"#,
        r#"{"type": "paragraph", "style": "big", "text": "a"}"#,
        r#"{"type": "paragraph", "size": "2em", "text": "a"}"#,
        r#"{"type": "heading", "level": 2, "text": "a"}"#,
        r#"{"type": "title", "text": "a"}"#,
        r#"{"type": "code", "text": "a"}"#,
        r#"{"type": "quote", "content": ["a", {"type": "paragraph", "text": "b"}]}"#,
        r#"{"type": "quote", "size": "2em", "content": ["a"]}"#,
        r#"{"type": "rect", "width": 150, "height": 90, "content": [{"type": "code", "text": "a"}]}"#,
        r#"{"type": "rect", "content": [{"type": "heading", "level": 2, "text": "a"}]}"#,
        r#"{"type": "list", "items": ["a", {"type": "code", "text": "b"}]}"#,
        r#"["a ", {"type": "span", "size": "2em", "text": "b"}]"#,
    ];
    let mut wrong = Vec::new();
    for styles in [
        "",
        r#""normal": {"size": 12}"#,
        r#""big": {"size": 30}, "quote": {"size": 16}, "heading2": {"size": 19}"#,
        r#""big": {"size": 30}, "quote": {"size": 16}, "normal": {"size": 12}"#,
    ] {
        for piece in pieces {
            if piece.contains("big") && !styles.contains("big") {
                continue;
            }
            for around in [
                "@",
                r#"{"type": "block", "content": [@]}"#,
                r#"{"type": "block", "size": 20, "content": [@]}"#,
                r#"{"type": "table", "rows": [{"size": 20, "cells": [[@]]}]}"#,
                r#"{"type": "quote", "content": [@]}"#,
                r#"{"type": "table", "size": 20, "rows": [[[@]]]}"#,
                r#"{"type": "list", "size": "2em", "items": [[@]]}"#,
            ] {
                let content = around.replace('@', piece);
                let plain = sizes(styles, &content);
                let larger = sizes(
                    styles,
                    &format!(
                        r#"{{"type": "scale", "x": "200%", "reflow": true, "content": [{content}]}}"#
                    ),
                );
                let inside = sizes(
                    styles,
                    &around.replace(
                        '@',
                        &format!(
                            r#"{{"type": "scale", "x": "200%", "reflow": true, "content": [{piece}]}}"#
                        ),
                    ),
                );
                let wanted: Vec<f64> = plain.iter().map(|s| 2.0 * s).collect();
                if larger != wanted || inside != wanted {
                    wrong.push(format!(
                        "{styles} {content}: {wanted:?}, not {larger:?} {inside:?}"
                    ));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn lists_keep_their_size_in_moved_content_of_headers_and_quotations() {
    let list = r#"{"type": "list", "items": ["a", "b"]}"#;
    let twice = format!(
        r#"{{"type": "scale", "x": "200%", "reflow": true, "content": [{{"type": "scale", "x": "50%", "content": [{list}]}}]}}"#
    );
    let turned = format!(r#"{{"type": "rotate", "angle": 5, "content": [{list}]}}"#);
    for moved in [twice, turned] {
        let x = render(&format!(
            r#"{{"hieratic": 1, "styles": {{"normal": {{"size": 12}}, "quote": {{"size": 16}}, "header": {{"size": 8}}}},
                "page": {{"header": [{moved}]}},
                "content": [{{"type": "quote", "content": ["q", {moved}]}}]}}"#
        ));
        for part in ["word/document.xml", "word/header1.xml"] {
            let sizes = numbers(&x.raw(part), "<w:sz w:val=\"");
            assert!(sizes.len() >= 2, "{part}: {sizes:?}");
            assert!(sizes.iter().all(|s| *s == 24.0), "{part}: {sizes:?}");
        }
    }
}

#[test]
fn the_dash_before_who_said_it_and_the_number_of_a_figure_grow_as_well() {
    let x = render(
        r#"{"hieratic": 1, "content": [{"type": "scale", "x": "200%", "reflow": true, "content": [
            {"type": "quote", "content": ["q"], "attribution": {"type": "span", "size": 9, "text": "Anna"}},
            {"type": "figure", "content": ["f"], "caption": "c"}]}]}"#,
    );
    let x = x.raw("word/document.xml");
    let run = |words: &str| {
        let (before, _) = x.split_once(words).expect("the words");
        numbers(
            before.rsplit_once("<w:r>").expect("a run").1,
            "<w:sz w:val=\"",
        )
    };
    assert_eq!(run("\u{2014}"), [44.0]);
    assert_eq!(run(">Anna<"), [36.0]);
    assert_eq!(run("Figure "), [36.0]);
    assert_eq!(run(">c<"), [36.0]);
}

#[test]
fn a_turned_list_has_room_for_its_signs() {
    let wide = |content: &str| {
        let x = render(&format!(
            r#"{{"hieratic": 1, "content": [{{"type": "rotate", "angle": 0, "content": [{content}]}}]}}"#
        ));
        numbers(&x.raw("word/document.xml"), "<wp:extent cx=\"")[0] / 12_700.0
    };
    let text = wide(r#""eins""#);
    let list = wide(r#"{"type": "list", "items": ["eins"]}"#);
    let far = wide(r#"{"type": "list", "indent": 60, "items": ["eins"]}"#);
    assert!(list - text >= 36.0, "{text} {list}");
    assert!(far - list >= 42.0, "{list} {far}");
}

#[test]
fn notes_and_words_in_a_line_keep_the_size_they_have() {
    let x = render(
        r#"{"hieratic": 1, "styles": {"quote": {"size": 16}}, "content": [{"type": "scale", "x": "200%", "reflow": true, "content": [
            ["a ", {"type": "code", "text": "b"}, {"type": "quote", "size": "2em", "text": "c"}, {"type": "quote", "text": "d"},
             {"type": "footnote", "text": ["n", {"type": "span", "size": "2em", "text": "m"}]}]]}]}"#,
    );
    let sizes = |part: &str, words: &str| {
        let x = x.raw(part);
        let (before, _) = x.split_once(words).expect("the words");
        numbers(
            before.rsplit_once("<w:r>").expect("a run").1,
            "<w:sz w:val=\"",
        )
    };
    assert_eq!(sizes("word/document.xml", ">b<"), [44.0]);
    assert_eq!(sizes("word/document.xml", ">c<"), [88.0]);
    // A note stands at the end of the page, in the size of its style.
    assert_eq!(sizes("word/footnotes.xml", ">n<"), [0.0; 0]);
    assert_eq!(sizes("word/footnotes.xml", ">m<"), [36.0]);
}

#[test]
fn the_sizes_of_a_template_count() {
    let write = |json: &str, files: hieratic::Files| {
        let options = hieratic::Options {
            files,
            ..hieratic::Options::default()
        };
        hieratic::render(json.as_bytes(), &options).expect("a document")
    };
    let old = write(
        r#"{"hieratic": 1, "styles": {"normal": {"size": 13}, "header": {"size": 14}, "heading2": {"size": 25}}, "content": ["a"]}"#,
        hieratic::Files::new(),
    );
    let mut files = hieratic::Files::new();
    files.insert("t.docx", old);
    let new = write(
        r#"{"hieratic": 1, "template": "t.docx",
            "page": {"header": [{"type": "scale", "x": "200%", "reflow": true, "content": ["h"]}]},
            "content": [{"type": "scale", "x": "200%", "reflow": true, "content": ["a", {"type": "heading", "level": 2, "text": "b"}]}]}"#,
        files,
    );
    let x = common::Package::open(&new);
    let sizes = |part: &str| numbers(&x.raw(part), "<w:sz w:val=\"");
    assert!(sizes("word/header1.xml").iter().all(|s| *s == 56.0));
    let text = sizes("word/document.xml");
    assert!(text.contains(&52.0) && text.contains(&100.0), "{text:?}");
    assert!(text.iter().all(|s| [52.0, 100.0].contains(s)), "{text:?}");
}

#[test]
fn a_template_may_say_larger_letters_than_a_document() {
    let old = hieratic::render(
        br#"{"hieratic": 1, "styles": {"big": {"size": 20}}, "content": ["a"]}"#,
        &hieratic::Options::default(),
    )
    .expect("a document");
    // Word takes 1638 pt, more than a document can say.
    let old = common::in_part(&old, "word/styles.xml", |s| {
        s.replace("w:val=\"40\"", "w:val=\"3276\"")
    });
    let write = |how: &str| {
        let mut files = hieratic::Files::new();
        files.insert("t.docx", old.clone());
        let options = hieratic::Options {
            files,
            ..hieratic::Options::default()
        };
        let json = format!(r#"{{"hieratic": 1, "template": "t.docx", "content": [{how}]}}"#);
        hieratic::render(json.as_bytes(), &options)
    };
    let said = |bytes: Vec<u8>| {
        let x = common::Package::open(&bytes);
        numbers(&x.raw("word/document.xml"), "<w:sz w:val=\"")
    };
    let p = r#"{"type": "paragraph", "style": "big", "text": "x"}"#;
    assert!(said(write(p).expect("plain")).is_empty());
    // A document says 1584 pt at most, so moved text keeps no more.
    let kept = write(&format!(
        r#"{{"type": "scale", "x": "100%", "reflow": true, "content": [{p}]}}"#
    ));
    assert_eq!(said(kept.expect("kept")), vec![3168.0, 3168.0]);
    let half = write(&format!(
        r#"{{"type": "scale", "x": "50%", "reflow": true, "content": [{p}]}}"#
    ));
    assert_eq!(said(half.expect("half")), vec![1584.0, 1584.0]);
}
