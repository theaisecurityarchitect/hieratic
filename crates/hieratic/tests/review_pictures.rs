//! What the third review found in pictures, each with the case that
//! showed it.

mod common;

use common::Package;
use hieratic::picture::solid_png;
use hieratic::{Files, Options};

fn options() -> Options {
    let mut files = Files::new();
    files.insert("wide.png", solid_png(200, 100, [10, 90, 160, 255]));
    files.insert("strip.png", solid_png(4000, 10, [10, 90, 160, 255]));
    files.insert("tall.png", solid_png(100, 2000, [10, 90, 160, 255]));
    files.insert("square.png", solid_png(100, 100, [10, 90, 160, 255]));
    files.insert("anim.gif", b"GIF89a\x01\x00\x01\x00\x00\x00\x00;".to_vec());
    files.insert(
        "mark.svg",
        br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 9 9"/>"#.to_vec(),
    );
    Options {
        files,
        ..Options::default()
    }
}

fn render_doc(json: &str) -> Package {
    let bytes = hieratic::render(json.as_bytes(), &options()).unwrap_or_else(|e| panic!("{e}"));
    let p = Package::open(&bytes);
    p.assert_sound();
    p
}

fn render(content: &str) -> Package {
    render_doc(&format!("{{\"hieratic\": 1, \"content\": {content}}}"))
}

fn problems(content: &str) -> Vec<String> {
    let json = format!("{{\"hieratic\": 1, \"content\": {content}}}");
    match hieratic::render(json.as_bytes(), &options()) {
        Ok(_) => Vec::new(),
        Err(e) => e.problems().iter().map(ToString::to_string).collect(),
    }
}

fn refused(content: &str, piece: &str) {
    let found = problems(content);
    assert!(
        found.iter().any(|p| p.contains(piece)),
        "expected \"{piece}\" in {found:?}"
    );
}

fn sizes(p: &Package, part: &str) -> Vec<(f64, f64)> {
    p.xml(part)
        .descendants("wp:extent")
        .iter()
        .map(|e| {
            let n = |k| e.attr(k).unwrap().parse::<f64>().unwrap() / 12700.0;
            (n("cx"), n("cy"))
        })
        .collect()
}

#[test]
fn something_of_a_picture_is_always_left() {
    let p = render(
        r#"[
        {"type": "image", "src": "strip.png", "width": "1pt", "height": "1000pt"},
        {"type": "image", "src": "square.png", "width": "1000pt", "height": "1pt"}
    ]"#,
    );
    let doc = p.document();
    let cuts = doc.descendants("a:srcRect");
    assert_eq!(cuts.len(), 2);
    for cut in cuts {
        let n = |k| cut.attr(k).map_or(0, |v| v.parse::<i64>().unwrap());
        assert!(n("l") + n("r") <= 99_000, "{cut:?}");
        assert!(n("t") + n("b") <= 99_000, "{cut:?}");
    }
}

#[test]
fn a_picture_fits_the_page_of_its_section() {
    let p = render(
        r#"[
        {"type": "image", "src": "tall.png"},
        {"type": "section", "page": {"landscape": true}, "content": [
            {"type": "image", "src": "tall.png"}]},
        {"type": "section", "page": {"width": "10cm", "height": "8cm", "margin": "1cm"}, "content": [
            {"type": "image", "src": "tall.png"}]}
    ]"#,
    );
    let found = sizes(&p, "word/document.xml");
    // A4 with margins of 2.5 cm: 247 mm of text upright, 160 mm on its side.
    assert!((found[0].1 - 700.2).abs() < 0.5, "{found:?}");
    assert!((found[1].1 - 453.5).abs() < 0.5, "{found:?}");
    assert!((found[2].1 - 170.1).abs() < 0.5, "{found:?}");
    // The shape is kept.
    for (w, h) in found {
        assert!((h / w - 20.0).abs() < 0.01);
    }
}

#[test]
fn shares_of_the_width_know_indents_quotes_and_columns() {
    let p = render(
        r#"[
        {"type": "paragraph", "indent": "5cm", "indent_end": "5cm",
         "text": [{"type": "image", "src": "wide.png", "width": "100%"}]},
        {"type": "quote", "content": [{"type": "image", "src": "wide.png", "width": "100%"}]},
        {"type": "section", "page": {"landscape": true, "columns": 3}, "content": [
            {"type": "paragraph", "text": ["Text", {"type": "footnote", "content": [
                {"type": "image", "src": "wide.png", "width": "100%"}]}]}]}
    ]"#,
    );
    let found = sizes(&p, "word/document.xml");
    // 160 mm of text, less 10 cm and less the 2 cm a quote keeps free.
    assert!((found[0].0 - 170.1).abs() < 0.5, "{found:?}");
    assert!((found[1].0 - 396.85).abs() < 0.5, "{found:?}");
    let note = sizes(&p, "word/footnotes.xml");
    // Three columns on 247 mm with 12.5 mm between them.
    assert!((note[0].0 - 209.75).abs() < 0.5, "{note:?}");
}

#[test]
fn an_unknown_name_gets_one_plain_hint() {
    let found = problems(r#"[{"type": "image", "src": "wide.pgn"}]"#);
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].matches("did you mean").count(), 1, "{found:?}");
    assert!(found[0].contains("did you mean \"wide.png\"?"), "{found:?}");
    let found = problems(r#"[{"type": "image", "src": "zzzzzzzzzzzzzzzz"}]"#);
    assert!(
        found[0].contains("the files handed over are: anim.gif, mark.svg"),
        "{found:?}"
    );
    assert!(!found[0].contains("did you mean"), "{found:?}");
}

#[test]
fn what_would_be_passed_over_is_said() {
    refused(
        r#"[{"type": "image", "src": "wide.png", "decorative": true, "alt": "A bar"}]"#,
        "decoration only has no description",
    );
    refused(
        r#"[{"type": "image", "src": "wide.png", "wrap": "square", "align": "center"}]"#,
        "but this one floats",
    );
    refused(
        r#"[{"type": "image", "src": "wide.png", "wrap": "square", "x": "top"}]"#,
        "other direction",
    );
    refused(
        r#"[{"type": "image", "src": "wide.png", "wrap": "square", "y": "left"}]"#,
        "other direction",
    );
    refused(r#"[{"type": "image", "src": 5}]"#, "is a text");
    refused(
        r#"[{"type": "image", "src": "mark.svg", "fallback": "anim.gif"}]"#,
        "a PNG or a JPEG",
    );
    // A picture without a name is one problem, not two.
    let found = problems(r#"[{"type": "image"}]"#);
    assert_eq!(found.len(), 1, "{found:?}");
}

#[test]
fn a_floating_picture_in_a_list_keeps_the_line_of_its_bullet() {
    let p = render(
        r#"[{"type": "list", "items": [
            [{"type": "image", "src": "wide.png", "wrap": "square"}], "b"]}]"#,
    );
    let doc = p.document();
    for par in doc.descendants("w:p") {
        let numbered = !par.descendants("w:numPr").is_empty();
        let tiny = par
            .descendants("w:spacing")
            .iter()
            .any(|s| s.attr("w:lineRule") == Some("exact"));
        assert!(!(numbered && tiny), "a numbered paragraph one point high");
    }
}

#[test]
fn too_large_pictures_keep_their_shape_and_turns_are_rounded() {
    let p = render(
        r#"[
        {"type": "image", "src": "strip.png", "height": "100pt"},
        {"type": "image", "src": "wide.png", "rotate": -1e-20},
        {"type": "image", "src": "wide.png", "rotate": 359.9999999},
        {"type": "image", "src": "wide.png", "rotate": 90}
    ]"#,
    );
    let found = sizes(&p, "word/document.xml");
    assert!((found[0].0 - 1584.0).abs() < 0.01, "{found:?}");
    assert!((found[0].0 / found[0].1 - 400.0).abs() < 1.0, "{found:?}");
    let doc = p.document();
    let turns: Vec<Option<&str>> = doc
        .descendants("a:xfrm")
        .iter()
        .map(|x| x.attr("rot"))
        .collect();
    assert_eq!(turns, [None, None, None, Some("5400000")]);
}

#[test]
fn the_same_data_address_is_read_once_and_stored_once() {
    let png = solid_png(3, 3, [1, 2, 3, 255]);
    let address = format!("data:image/png;base64,{}", base64(&png));
    let items: Vec<String> = (0..50)
        .map(|_| format!(r#"{{"type": "image", "src": "{address}"}}"#))
        .collect();
    let p = render(&format!("[{}]", items.join(",")));
    let media = p
        .parts
        .keys()
        .filter(|n| n.starts_with("word/media/"))
        .count();
    assert_eq!(media, 1);
}

fn base64(data: &[u8]) -> String {
    const ABC: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in data.chunks(3) {
        let n = chunk
            .iter()
            .enumerate()
            .fold(0u32, |n, (i, b)| n | u32::from(*b) << (16 - 8 * i));
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(ABC[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

#[test]
fn the_schema_says_what_pictures_take() {
    let schema = hieratic::schema();
    let image = &schema["$defs"]["Image"]["properties"];
    let width = image["width"].to_string();
    assert!(!width.contains("1fr"), "{width}");
    assert_eq!(image["rotate"]["minimum"], -360.0);
    assert_eq!(image["opacity"]["maximum"], 1.0);
    assert_eq!(
        schema["$defs"]["Crop"]["properties"]["left"]["maximum"],
        99.0
    );
}
