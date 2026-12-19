//! What opens a document and a text: covers, backgrounds, large first
//! letters.

mod common;

use common::{Package, problems, render_content, text_of};
use hieratic::xml::Element;

fn render_files(json: &str, given: &[(&str, &[u8])]) -> Package {
    let mut files = hieratic::Files::new();
    for (name, bytes) in given {
        assert!(files.insert(*name, bytes.to_vec()));
    }
    let options = hieratic::Options {
        files,
        ..hieratic::Options::default()
    };
    Package::open(&hieratic::render(json.as_bytes(), &options).unwrap())
}

#[track_caller]
fn refused_with(json: &str, path: &str, piece: &str) {
    let found = problems(json);
    assert!(
        found.len() == 1 && found[0].contains(path) && found[0].contains(piece),
        "expected only \"{path}\" with \"{piece}\" in {found:?}"
    );
}

/// The headers of the file.
fn headers(p: &Package) -> Vec<Element> {
    p.parts
        .keys()
        .filter(|n| n.starts_with("word/header"))
        .map(|n| p.xml(n))
        .collect()
}

/// The text of the headers and footers of a section.
fn margins(p: &Package, section: usize) -> String {
    let rels = p.xml("word/_rels/document.xml.rels");
    let doc = p.document();
    let sect = &doc.descendants("w:sectPr")[section];
    sect.elements()
        .filter_map(|e| e.attr("r:id"))
        .map(|id| {
            let rel = rels.elements().find(|r| r.attr("Id") == Some(id)).unwrap();
            text_of(&p.xml(&format!("word/{}", rel.attr("Target").unwrap())))
        })
        .collect()
}

const BOX: &str = r#"{"type": "rect", "width": "100%", "height": "100%", "fill": "navy"}"#;

#[test]
fn a_background_lies_behind_every_page() {
    let p = render_files(
        &format!(
            r#"{{"hieratic": 1, "page": {{"header": ["Head"], "first_header": ["First"],
            "background": [{BOX}, "words", {{"type": "paragraph", "text": "more"}}]}},
            "content": ["a", {{"type": "section", "page": {{"background": []}}, "content": ["b"]}}]}}"#
        ),
        &[],
    );
    p.assert_sound();
    // The usual and the first header; the section without one has the same
    // text and nothing behind it.
    let heads: Vec<_> = headers(&p);
    let with: Vec<_> = heads
        .iter()
        .filter(|h| !h.descendants("wp:anchor").is_empty())
        .collect();
    assert_eq!(with.len(), 2);
    assert_eq!(heads.len(), 3);
    for h in with {
        let anchors = h.descendants("wp:anchor");
        // The box, and one box for all the text.
        assert_eq!(anchors.len(), 2);
        for a in &anchors {
            assert_eq!(a.attr("behindDoc"), Some("1"));
            for at in ["wp:positionH", "wp:positionV"] {
                assert_eq!(a.descendants(at)[0].attr("relativeFrom"), Some("page"));
            }
            let e = &a.descendants("wp:extent")[0];
            assert_eq!(
                (e.attr("cx"), e.attr("cy")),
                (Some("7560310"), Some("10692130"))
            );
        }
        assert_eq!(text_of(anchors[1]), "wordsmore");
    }
}

#[test]
fn what_a_background_cannot_hold_is_said() {
    let page =
        |b: &str| format!(r#"{{"hieratic": 1, "page": {{"background": {b}}}, "content": ["a"]}}"#);
    refused_with(
        &page(r#"[{"type": "rect", "wrap": "front"}]"#),
        "/page/background/0/wrap",
        "behind the text",
    );
    refused_with(
        &page(r#"[[{"type": "footnote", "text": "n"}]]"#),
        "/page/background/0/0",
        "note",
    );
    refused_with(
        &page(r#"{"type": "paragraph", "label": "x", "text": "a"}"#),
        "/page/background/label",
        "label",
    );
    refused_with(
        &page(r#"[{"type": "section", "content": []}]"#),
        "/page/background/0",
        "top level",
    );
}

#[test]
fn a_cover_has_only_what_it_says() {
    let p = render_files(
        &format!(
            r#"{{"hieratic": 1, "page": {{"header": ["Head"], "footer": ["Foot"], "first_header": ["First"], "watermark": "DRAFT", "numbering": "1"}},
            "content": [{{"type": "section", "cover": true, "page": {{"background": {BOX}}}, "content": ["Title"]}}, "a", {{"type": "section", "content": ["b"]}}]}}"#
        ),
        &[],
    );
    p.assert_sound();
    let doc = p.document();
    let sdt = &doc.descendants("w:sdt")[0];
    assert_eq!(
        sdt.descendants("w:docPartGallery")[0].attr("w:val"),
        Some("Cover Pages")
    );
    assert_eq!(text_of(sdt), "Title");
    // The cover ends with its section, inside what Word takes away.
    assert_eq!(sdt.descendants("w:sectPr").len(), 1);
    let sections = doc.descendants("w:sectPr");
    assert_eq!(sections.len(), 3);
    assert!(sections[0].child("w:titlePg").is_none());
    assert!(sections[1].child("w:titlePg").is_some());
    assert!(sections[2].child("w:titlePg").is_none());
    let start = |i: usize| {
        sections[i]
            .child("w:pgNumType")
            .and_then(|n| n.attr("w:start").map(str::to_owned))
    };
    assert_eq!(
        [start(0), start(1), start(2)],
        [None, Some("1".into()), None]
    );
    for text in ["Head", "First", "Foot"] {
        assert!(!margins(&p, 0).contains(text), "{text}");
    }
    assert!(margins(&p, 1).contains("First"));
    // All of the document may be the cover.
    render_files(
        r#"{"hieratic": 1, "content": [{"type": "section", "cover": true, "content": [{"type": "table", "rows": [["a"]]}]}]}"#,
        &[],
    )
    .assert_sound();
    refused_with(
        r#"{"hieratic": 1, "content": ["a", {"type": "section", "cover": true, "content": ["b"]}]}"#,
        "/content/1/cover",
        "first entry",
    );
}

#[test]
fn a_large_first_letter_is_a_frame_before_the_text() {
    let p = render_content(
        r#"[{"type": "paragraph", "label": "l", "above": 12, "page_break_before": true, "drop_cap": {"lines": 2, "gap": 5, "color": "red"},
            "text": [{"type": "strong", "text": "„Äpfel"}, " und ", {"type": "ref", "to": "l", "form": "page"}]}, "b"]"#,
    );
    p.assert_sound();
    let doc = p.document();
    let pars = doc.descendants("w:p");
    assert_eq!(pars.len(), 3);
    assert_eq!(text_of(pars[0]), "„Ä");
    assert!(text_of(pars[1]).starts_with("pfel und "));
    let frame = &pars[0].descendants("w:framePr")[0];
    assert_eq!(frame.attr("w:dropCap"), Some("drop"));
    assert_eq!(frame.attr("w:lines"), Some("2"));
    assert_eq!(frame.attr("w:hSpace"), Some("100"));
    assert_eq!(pars[0].descendants("w:pageBreakBefore").len(), 1);
    let again = &pars[1].descendants("w:pageBreakBefore");
    assert_eq!(again[0].attr("w:val"), Some("0"));
    // Both parts keep the look of the span.
    assert_eq!(pars[0].descendants("w:r")[0].descendants("w:b").len(), 1);
    assert_eq!(pars[1].descendants("w:r")[0].descendants("w:b").len(), 1);
    assert_eq!(pars[1].descendants("w:bookmarkStart").len(), 1);
    // As high as its lines: at 11 pt and 1.15 lines three of them are
    // 46 pt, and the letter is bigger than that.
    let p = render_content(r#"[{"type": "paragraph", "drop_cap": true, "text": "House"}]"#);
    let size: f64 = p.document().descendants("w:p")[0].descendants("w:r")[0].descendants("w:sz")[0]
        .attr("w:val")
        .unwrap()
        .parse()
        .unwrap();
    assert!((110.0..130.0).contains(&size), "{size}");
}

#[test]
fn where_a_large_first_letter_cannot_stand() {
    let doc = |c: &str| format!(r#"{{"hieratic": 1, "content": [{c}]}}"#);
    let cap = r#"{"type": "paragraph", "drop_cap": true, "text": "a"}"#;
    for (content, path, words) in [
        (
            r#"{"type": "paragraph", "drop_cap": true, "text": " a"}"#.to_owned(),
            "/content/0/drop_cap",
            "does not begin with a letter",
        ),
        (
            r#"{"type": "paragraph", "drop_cap": true, "text": ""}"#.to_owned(),
            "/content/0/drop_cap",
            "does not begin with a letter",
        ),
        (
            r#"{"type": "paragraph", "drop_cap": 11, "text": "a"}"#.to_owned(),
            "/content/0/drop_cap",
            "2 to 10",
        ),
        (
            r#"{"type": "paragraph", "drop_cap": {"lines": 1}, "text": "a"}"#.to_owned(),
            "/content/0/drop_cap/lines",
            "2 to 10",
        ),
        (
            format!(r#"{{"type": "textbox", "content": [{cap}]}}"#),
            "/content/0/content/0/drop_cap",
            "text of the document only",
        ),
        (
            format!(r#"{{"type": "list", "items": ["x", [{cap}]]}}"#),
            "/content/0/items/1",
            "list",
        ),
    ] {
        refused_with(&doc(&content), path, words);
    }
}

#[test]
fn shares_of_the_page_hold_for_pictures_too() {
    let logo = std::fs::read(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../examples/assets/logo.png"
    ))
    .unwrap();
    let p = render_files(
        r#"{"hieratic": 1, "content": [{"type": "image", "src": "logo.png", "wrap": "behind", "x": 0, "x_from": "page", "width": "100%", "height": "3cm"}]}"#,
        &[("logo.png", &logo)],
    );
    assert_eq!(
        p.document().descendants("wp:extent")[0].attr("cx"),
        Some("7560310")
    );
}
