//! The index and the marks for it.

mod common;

use common::{problems, render_content, text_of};

#[track_caller]
fn refused(content: &str, path: &str, piece: &str) {
    let found = problems(&format!(r#"{{"hieratic": 1, "content": {content}}}"#));
    assert!(
        found.len() == 1 && found[0].contains(path) && found[0].contains(piece),
        "expected only \"{path}\" with \"{piece}\" in {found:?}"
    );
}

#[test]
fn the_marked_terms_are_listed() {
    let p = render_content(
        r#"[["a ", {"type": "index_entry", "text": "Server", "bold": true}, {"type": "index_entry", "term": ["Server", "Kühlung"], "main": true}],
            [{"type": "strong", "text": [{"type": "index_entry", "term": "Äther"}]}, "x", {"type": "footnote", "text": ["n", {"type": "index_entry", "term": "Apfel"}]}],
            {"type": "table", "rows": [[[["c", {"type": "index_entry", "term": "Server"}]]]]},
            [{"type": "index_entry", "term": "A:b;c \"d\"", "see": "siehe Server"}],
            {"type": "index", "title": "Stichwörter"}]"#,
    );
    let doc = p.document();
    let codes: Vec<String> = doc
        .descendants("w:instrText")
        .iter()
        .map(|c| c.text().trim().to_owned())
        .collect();
    assert_eq!(
        codes,
        [
            r#"XE "Server""#,
            r#"XE "Server:Kühlung" \b"#,
            r#"XE "Äther""#,
            r#"XE "Server""#,
            r#"XE "A\:b\;c \"d\"" \t "siehe Server""#,
            r#"INDEX \e ", " \h "A""#,
        ]
    );
    let listed: Vec<(String, String)> = doc
        .descendants("w:p")
        .iter()
        .filter_map(|p| {
            let style = p.descendants("w:pStyle").first()?.attr("w:val")?.to_owned();
            (style.starts_with("Index") || style == "TOCHeading").then(|| (style, text_of(p)))
        })
        .collect();
    let want = [
        ("TOCHeading", "Stichwörter"),
        ("IndexHeading", "A"),
        ("Index1", "A:b;c \"d\", siehe Server"),
        ("Index1", "Apfel"),
        ("Index1", "Äther"),
        ("IndexHeading", "S"),
        ("Index1", "Server"),
        ("Index2", "Kühlung"),
    ];
    assert_eq!(listed.len(), want.len(), "{listed:?}");
    for ((style, text), want) in listed.iter().zip(want) {
        assert_eq!((style.as_str(), text.as_str()), want);
    }
    // What is shown keeps its look, what is not shown takes no room.
    assert!(p.text().starts_with("a Server\n"));
}

#[test]
fn page_numbers_at_the_margin() {
    let p = render_content(
        r#"[["a", {"type": "index_entry", "term": "b"}], {"type": "index", "pages": "right", "letters": false}]"#,
    );
    let doc = p.document();
    assert_eq!(
        doc.descendants("w:instrText")[1].text(),
        " INDEX \\e \"\t\" "
    );
    assert_eq!(doc.descendants("w:tab")[0].attr("w:leader"), Some("dot"));
    // Word takes a hanging indent for a tab stop.
    let styles = p.xml("word/styles.xml");
    let style = styles
        .elements()
        .find(|s| s.attr("w:styleId") == Some("Index1"))
        .unwrap();
    assert!(
        style
            .descendants("w:ind")
            .iter()
            .all(|i| i.attr("w:hanging").is_none())
    );
}

#[test]
fn what_is_wrong_with_an_index_is_said() {
    refused(
        r#"["a", {"type": "index"}]"#,
        "/content/1",
        "nothing is marked",
    );
    refused(
        r#"[[{"type": "index_entry"}]]"#,
        "/content/0/0",
        "\"term\" or a \"text\"",
    );
    refused(
        r#"[[{"type": "index_entry", "term": "a\\\\b"}]]"#,
        "/content/0/0/term",
        "no backslash",
    );
    refused(
        r#"[[{"type": "index_entry", "term": ["a", ""]}]]"#,
        "/content/0/0/term/1",
        "not empty",
    );
    refused(
        r#"[[{"type": "index_entry", "term": "a", "see": "b", "main": true}]]"#,
        "/content/0/0/main",
        "no page",
    );
    refused(
        r#"[{"type": "textbox", "content": [["a", {"type": "index_entry", "term": "b"}]]}]"#,
        "/content/0/content/0/1",
        "text of the document",
    );
    refused(
        r#"[["a", {"type": "index_entry", "term": "b"}], {"type": "index"}, {"type": "index"}]"#,
        "/content/2",
        "one index",
    );
}

#[test]
fn many_marks_cost_little() {
    let begin = std::time::Instant::now();
    let marks: Vec<String> = (0..50_000)
        .map(|i| {
            format!(
                r#"{{"type": "index_entry", "term": ["t{}", "u{i}"]}}"#,
                i % 97
            )
        })
        .collect();
    render_content(&format!(
        r#"[["a", {}], {{"type": "index"}}]"#,
        marks.join(",")
    ));
    assert!(begin.elapsed().as_secs() < 30, "{:?}", begin.elapsed());
}
