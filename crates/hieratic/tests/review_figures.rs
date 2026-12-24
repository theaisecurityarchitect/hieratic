//! One test for each finding of the second independent review, which
//! looked at notes, fields, references and figures.

mod common;

use common::{problems, render, render_content};
use hieratic::{Limits, Options};

fn doc(content: &str) -> String {
    format!("{{\"hieratic\": 1, \"content\": {content}}}")
}

fn refused(content: &str, piece: &str) {
    let found = problems(&doc(content));
    assert!(
        found.iter().any(|p| p.contains(piece)),
        "expected \"{piece}\" in {found:?}"
    );
}

fn codes(p: &common::Package, part: &str) -> Vec<String> {
    p.xml(part)
        .descendants("w:instrText")
        .iter()
        .map(|e| e.text().trim().to_owned())
        .collect()
}

#[test]
fn a_figure_that_ends_in_a_table_is_followed_by_a_paragraph() {
    // In a cell, in a note, between tables and at the end of the document.
    let p = render_content(
        r#"[
        {"type": "table", "rows": [[{"type": "figure", "caption": "Inner", "content": {"type": "table", "rows": [["a"]]}}]]},
        ["x", {"type": "footnote", "content": [{"type": "figure", "numbering": "none", "content": {"type": "table", "rows": [["n"]]}}]}],
        {"type": "figure", "caption": "Top", "content": {"type": "table", "rows": [["a"]]}},
        {"type": "table", "rows": [["b"]]},
        {"type": "figure", "numbering": "none", "content": {"type": "table", "rows": [["c"]]}}
        ]"#,
    );
    p.assert_sound();
    refused(
        r#"[{"type": "figure", "numbering": "none", "content": []}]"#,
        "a figure needs content",
    );
}

#[test]
fn a_figure_cannot_stand_in_a_header() {
    let found = problems(
        r#"{"hieratic": 1, "page": {"header": [{"type": "figure", "caption": "c", "content": "x"}]}, "content": ["body"]}"#,
    );
    assert!(
        found[0].contains("/page/header") && found[0].contains("header or a footer"),
        "{found:?}"
    );
}

#[test]
fn a_figure_in_a_note_of_an_attribution_is_written() {
    let p = render_content(
        r#"[{"type": "toc", "target": "figure"},
        {"type": "quote", "content": "q", "attribution": ["who", {"type": "footnote", "content": [
            {"type": "figure", "label": "nf", "caption": "NoteFig", "content": "figure body in note"}]}]},
        ["r ", {"type": "ref", "to": "nf"}]]"#,
    );
    p.assert_sound();
    let notes = common::text_of(&p.xml("word/footnotes.xml"));
    assert!(
        notes.contains("figure body in note") && notes.contains("Figure 1: NoteFig"),
        "{notes}"
    );
}

#[test]
fn headers_with_the_same_text_keep_their_own_links() {
    let p = render(
        r#"{"hieratic": 1, "page": {"header": [[{"type": "link", "to": "https://one.example/", "text": "Home"}]]},
        "content": ["a", {"type": "section", "page": {"header": [[{"type": "link", "to": "https://two.example/", "text": "Home"}]]}, "content": ["sec"]}]}"#,
    );
    p.assert_sound();
    let rels: String = ["word/_rels/header1.xml.rels", "word/_rels/header2.xml.rels"]
        .iter()
        .map(|n| String::from_utf8(p.parts[*n].clone()).unwrap())
        .collect();
    assert!(rels.contains("one.example") && rels.contains("two.example"));
}

#[test]
fn figures_without_a_number_are_in_no_list_and_are_referred_to_by_their_caption() {
    let p = render_content(
        r#"[{"type": "toc", "target": "figure"},
        {"type": "figure", "label": "f0", "caption": "Counted", "content": "x"},
        {"type": "figure", "label": "f1", "numbering": "none", "content": "x"},
        {"type": "figure", "label": "f2", "numbering": "none", "caption": "Cap only", "content": "x"},
        [{"type": "ref", "to": "f1"}, "|", {"type": "ref", "to": "f2"}, "|", {"type": "ref", "to": "f0"}]]"#,
    );
    p.assert_sound();
    let paragraphs = p.paragraphs();
    // One entry in the list: the numbered figure.
    assert_eq!(
        paragraphs
            .iter()
            .filter(|t| t.starts_with("Figure 1: Counted"))
            .count(),
        2
    );
    assert!(
        paragraphs.iter().any(|t| t == "…|Cap only|Figure 1"),
        "{paragraphs:?}"
    );
    assert_eq!(
        codes(&p, "word/document.xml")
            .iter()
            .filter(|c| c.contains("f1") || c.contains("f2") || c.contains("f0"))
            .collect::<Vec<_>>(),
        ["PAGEREF f1 \\h", "REF f2 \\h", "REF f0 \\h"]
    );
}

#[test]
fn a_long_text_shown_by_many_fields_costs_little() {
    // A heading of 2 MiB, referred to sixty times and listed in contents.
    let title = "x".repeat(2 << 20);
    let mut content = format!(
        "[{{\"type\":\"toc\"}},{{\"type\":\"heading\",\"label\":\"h\",\"text\":\"{title}\"}},["
    );
    for _ in 0..60 {
        content.push_str("{\"type\":\"ref\",\"to\":\"h\",\"form\":\"text\"},");
    }
    content.push_str("\"end\"]]");
    let bytes = hieratic::render(
        doc(&content).as_bytes(),
        &Options {
            limits: Limits {
                max_output_bytes: 8 << 20,
                ..Limits::default()
            },
            ..Options::default()
        },
    )
    .unwrap();
    let p = common::Package::open(&bytes);
    // The heading is there once in full; the fields show its start.
    assert!(p.parts["word/document.xml"].len() < 3 << 20);
}

#[test]
fn figures_are_counted_by_kind_whatever_they_are_called() {
    let p = render(
        r#"{"hieratic": 1, "lang": "de-AT", "content": [
        {"type": "figure", "caption": "a", "content": "x"},
        {"type": "figure", "supplement": "Abb.", "caption": "b", "content": "x"},
        {"type": "figure", "kind": "table", "supplement": "Abbildung", "caption": "d", "content": "x"},
        {"type": "toc", "target": "figure"}]}"#,
    );
    p.assert_sound();
    let all = codes(&p, "word/document.xml");
    let seq: Vec<&String> = all.iter().filter(|c| c.starts_with("SEQ")).collect();
    assert_eq!(
        seq,
        [
            "SEQ Abbildung \\* ARABIC",
            "SEQ Abbildung \\* ARABIC",
            "SEQ Tabelle \\* ARABIC"
        ]
    );
    let paragraphs = p.paragraphs();
    for line in ["Abbildung 1: a", "Abb. 2: b", "Abbildung 1: d"] {
        assert!(
            paragraphs.iter().any(|t| t == line),
            "{line} in {paragraphs:?}"
        );
    }
    assert!(all.iter().any(|c| c.contains("\\c \"Abbildung\"")));
    refused(
        r#"[{"type": "figure", "supplement": " ", "caption": "j", "content": "x"}]"#,
        "is empty",
    );
    refused(
        r#"[{"type": "figure", "supplement": "a\nb", "caption": "j", "content": "x"}]"#,
        "one line",
    );
}

#[test]
fn a_figure_cannot_stand_in_a_figure() {
    refused(
        r#"[{"type": "figure", "caption": "Outer", "content": [{"type": "figure", "caption": "Inner", "content": "deep"}]}]"#,
        "inside another figure",
    );
}

#[test]
fn notes_hold_no_headings_contents_or_breaks() {
    for element in ["heading", "toc", "pagebreak", "colbreak"] {
        refused(
            &format!(
                r#"[["x", {{"type": "footnote", "content": ["text", {{"type": "{element}", "text": "t"}}]}}]]"#
            ),
            "a note cannot hold",
        );
    }
}

#[test]
fn the_language_is_the_first_part_of_its_tag() {
    for (lang, word) in [
        ("de-AT", "Abbildung 1"),
        ("den", "Figure 1"),
        ("DE", "Abbildung 1"),
        ("pt-BR", "Figura 1"),
        ("est", "Figure 1"),
    ] {
        let p = render(&format!(
            r#"{{"hieratic": 1, "lang": "{lang}", "content": [{{"type": "figure", "content": "x"}}]}}"#
        ));
        assert!(p.text().contains(word), "{lang}: {}", p.text());
    }
}

#[test]
fn words_messages_and_schema_agree() {
    // The words of the reference are the words of the schema.
    let schema = hieratic::schema().to_string();
    assert!(schema.contains("\"bottom\"") && schema.contains("\"top\""));
    render_content(
        r#"[{"type": "figure", "caption-position": "top", "caption": "c", "content": "x"}]"#,
    )
    .assert_sound();
    render_content(
        r#"[{"type": "figure", "caption_position": "below", "caption": "c", "content": "x"}]"#,
    )
    .assert_sound();
    refused(
        r#"[{"type": "figure", "kind": "heading", "content": "x"}]"#,
        "is taken",
    );
    refused(
        r#"[{"type": "figure", "content": "x"}, {"type": "toc", "target": "figures"}]"#,
        "no numbered figure is of the kind \"figures\"",
    );
    refused(
        r#"[{"type": "figure", "numbering": "0", "content": "x"}]"#,
        "\"none\"",
    );
    let found = problems(r#"{"hieratic": 1, "endnotes": {"numbering": "x"}, "content": []}"#);
    assert!(found[0].contains("\"*\""), "{found:?}");
    // One problem, not two.
    assert_eq!(problems(&doc(r#"[[{"type": "ref"}]]"#)).len(), 1);
    for empty in [
        r#""text": """#,
        r#""text": []"#,
        r#""text": "  ""#,
        r#""content": []"#,
    ] {
        refused(
            &format!(r#"[["x", {{"type": "footnote", {empty}}}]]"#),
            "a note needs text",
        );
    }
    let twice = hieratic::check(
        br#"{"hieratic": 1, "content": [], "content": []}"#,
        &Limits::default(),
    );
    assert!(
        twice[0].message.contains("cannot be read") && twice[0].message.contains("twice"),
        "{twice:?}"
    );
}

#[test]
fn references_show_what_their_target_has() {
    let p = render(
        r#"{"hieratic": 1, "styles": {"heading": {"numbering": "1."}}, "content": [
        {"type": "heading", "label": "h", "text": "Start"},
        {"type": "p", "label": "p1", "text": "The whole paragraph."},
        {"type": "table", "label": "t1", "rows": [["a"]]},
        [{"type": "ref", "to": "h"}, "|", {"type": "ref", "to": "p1", "form": "text"}, "|", {"type": "ref", "to": "t1", "form": "text"}]]}"#,
    );
    p.assert_sound();
    // The number without its full stop, the text of the paragraph, and
    // the page for a table, which has no text of its own: only Word knows it.
    assert!(
        p.paragraphs()
            .iter()
            .any(|t| t == "1|The whole paragraph.|…"),
        "{:?}",
        p.paragraphs()
    );
    let all = codes(&p, "word/document.xml");
    assert!(
        all.contains(&"REF h \\n \\h".to_owned()) && all.contains(&"PAGEREF t1 \\h".to_owned()),
        "{all:?}"
    );
}

#[test]
fn a_text_cannot_refer_to_itself() {
    refused(
        r#"[{"type": "heading", "label": "h", "text": ["See ", {"type": "ref", "to": "h"}]}]"#,
        "refers to the element it stands in",
    );
    refused(
        r#"[{"type": "figure", "label": "f", "numbering": "none", "caption": [{"type": "ref", "to": "f"}], "content": "x"}]"#,
        "refers to the element it stands in",
    );
    // Its page is another matter.
    render_content(r#"[{"type": "heading", "label": "h", "text": ["On page ", {"type": "ref", "to": "h", "form": "page"}]}]"#)
        .assert_sound();
}

#[test]
fn names_of_bookmarks_hold_letters_and_plain_digits() {
    let p = render_content(
        r#"[{"type": "p", "label": "x²½Ⅷé9", "text": "t"}, [{"type": "ref", "to": "x²½Ⅷé9"}]]"#,
    );
    p.assert_sound();
    let names: Vec<String> = p
        .document()
        .descendants("w:bookmarkStart")
        .iter()
        .filter_map(|b| b.attr("w:name").map(str::to_owned))
        .collect();
    assert_eq!(names, ["x___é9"]);
}

#[test]
fn web_addresses_name_a_host_in_ascii() {
    for bad in [
        "https:x",
        "https:/x",
        "https:///a.b",
        "https://@/",
        "https://\u{430}pple.com/",
        "https://a.b/\u{61C}",
        "https://a.b/\u{3164}x",
        "https://a.b/\u{E0041}",
    ] {
        refused(
            &format!(r#"[[{{"type": "link", "to": "{bad}", "text": "t"}}]]"#),
            "/content/0/0/to",
        );
    }
    for good in [
        "https://example.org",
        "http://user@example.org:8080/a?b#c",
        "https://[::1]:8443/",
        "https://xn--pple-43d.com/",
        "mailto:a@example.org",
    ] {
        render_content(&format!(
            r#"[[{{"type": "link", "to": "{good}", "text": "t"}}]]"#
        ))
        .assert_sound();
    }
}
