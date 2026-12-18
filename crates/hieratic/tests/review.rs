//! One test for each finding of the first independent review: inputs that
//! took too long or too much memory, limits that could be passed, and
//! documents that were accepted but wrong.

mod common;

use std::fmt::Write as _;
use std::time::{Duration, Instant};

use common::{Package, problems, render};
use hieratic::{Error, Limits, Options};

fn doc(content: &str) -> String {
    format!("{{\"hieratic\": 1, \"content\": {content}}}")
}

fn render_with(json: &str, limits: Limits) -> Result<Vec<u8>, Error> {
    hieratic::render(
        json.as_bytes(),
        &Options {
            limits,
            ..Options::default()
        },
    )
}

/// Generous: the tests run unoptimised on a busy machine. What they guard
/// against took minutes.
const SOON: Duration = Duration::from_secs(20);

#[test]
fn many_labels_that_start_alike() {
    let mut content = String::from("[");
    for i in 0..20_000 {
        let _ = write!(
            content,
            "{{\"type\":\"p\",\"label\":\"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaa{i:09}\",\"text\":\"x\"}},"
        );
    }
    content.push_str("\"end\"]");
    let start = Instant::now();
    let bytes = render_with(&doc(&content), Limits::default()).unwrap();
    assert!(start.elapsed() < SOON, "{:?}", start.elapsed());
    Package::open(&bytes).assert_sound();
}

#[test]
fn many_references_to_nothing() {
    let mut content = String::from("[");
    for i in 0..4000 {
        let _ = write!(
            content,
            "{{\"type\":\"p\",\"label\":\"label{i:06}\",\"text\":\"x\"}},"
        );
    }
    content.push('[');
    for i in 0..4000 {
        let _ = write!(content, "{{\"type\":\"a\",\"to\":\"#zzz{i:06}\"}},");
    }
    content.push_str("\"end\"]]");
    let start = Instant::now();
    let p = problems(&doc(&content));
    assert!(start.elapsed() < SOON, "{:?}", start.elapsed());
    assert_eq!(p.len(), 101);
    assert!(
        p[100].contains("3900 more problems are not shown"),
        "{}",
        p[100]
    );
}

#[test]
fn rows_and_cells_count_as_elements() {
    // Empty rows.
    let rows = "[],".repeat(600_000);
    let json = doc(&format!("[{{\"type\":\"table\",\"rows\":[{rows}[]]}}]"));
    let e = render_with(&json, Limits::default()).unwrap_err();
    assert!(e.to_string().contains("more than 500000 elements"), "{e}");
    // Empty cells.
    let cells = "{},".repeat(60);
    let rows = format!("[{cells}{{}}],").repeat(10_000);
    let json = doc(&format!("[{{\"type\":\"table\",\"rows\":[{rows}[]]}}]"));
    let e = render_with(&json, Limits::default()).unwrap_err();
    assert!(e.to_string().contains("more than 500000 elements"), "{e}");
    // Pieces of text in one paragraph.
    let pieces = "\"a\",".repeat(600_000);
    let json = doc(&format!("[[{pieces}\"z\"]]"));
    let e = render_with(&json, Limits::default()).unwrap_err();
    assert!(e.to_string().contains("more than 500000 elements"), "{e}");
}

#[test]
fn a_table_takes_the_memory_it_needs() {
    // 100 000 rows of one cell: the grid is one column wide, not 63.
    let rows = "[\"a\"],".repeat(100_000);
    let json = doc(&format!(
        "[{{\"type\":\"table\",\"rows\":[{rows}[\"z\"]]}}]"
    ));
    let value: serde_json::Value = serde_json::from_str(&json).unwrap();
    let mut cx = hieratic::decode::Cx::new(32, 500_000);
    let document = hieratic::model::Document::from_value(&value, &mut cx).unwrap();
    let hieratic::model::Block::Table(table) = &document.content.0[0] else {
        panic!("a table");
    };
    let (grid, columns) = table.layout();
    assert_eq!(columns, 1);
    assert!(grid.iter().all(|row| row.len() == 1));
    assert_eq!(std::mem::size_of::<hieratic::model::Slot>(), 2);
}

#[test]
fn the_size_before_compression_is_limited() {
    let small = Limits {
        max_output_bytes: 1 << 20,
        ..Limits::default()
    };
    // Empty cells that only fill up the table.
    let rows = "[],".repeat(6000);
    let json = doc(&format!(
        "[{{\"type\":\"table\",\"columns\":63,\"rows\":[{rows}[]]}}]"
    ));
    let e = render_with(&json, small).unwrap_err();
    assert!(e.to_string().contains("larger than 1048576 bytes"), "{e}");
    // A header that is written again for every section.
    let table = "{\"type\":\"table\",\"columns\":63,\"rows\":[[],[],[],[],[],[],[],[],[],[]]}";
    let mut content = String::from("[");
    for i in 0..300 {
        let _ = write!(
            content,
            "{{\"type\":\"section\",\"page\":{{\"width\":{},\"header\":{table},\"footer\":{table}}},\"content\":[\"x\"]}},",
            300 + i
        );
    }
    content.push_str("\"end\"]");
    let e = render_with(&doc(&content), small).unwrap_err();
    assert!(e.to_string().contains("larger than 1048576 bytes"), "{e}");
    // Tables of contents that repeat every heading.
    let mut content = String::from("[");
    content.push_str(&"{\"type\":\"toc\"},".repeat(16));
    content.push_str(&"{\"type\":\"h\",\"text\":\"A heading\"},".repeat(2000));
    content.push_str("\"end\"]");
    let e = render_with(&doc(&content), small).unwrap_err();
    assert!(e.to_string().contains("larger than 1048576 bytes"), "{e}");
}

#[test]
fn a_flood_of_unknown_words() {
    let mut par = String::from("{\"type\":\"p\",\"text\":\"x\"");
    for i in 0..100_000 {
        let _ = write!(par, ",\"k{i}\":1");
    }
    par.push('}');
    let start = Instant::now();
    let p = problems(&doc(&format!("[{par}]")));
    assert!(start.elapsed() < SOON, "{:?}", start.elapsed());
    assert_eq!(p.len(), 101);
    // Many references to styles that do not exist.
    let mut styles = String::new();
    for i in 0..500 {
        let _ = write!(styles, "\"style{i}\":{{}},");
    }
    let pars = "{\"type\":\"p\",\"style\":\"nope\",\"text\":\"x\"},".repeat(20_000);
    let json = format!(
        "{{\"hieratic\":1,\"styles\":{{{styles}\"last\":{{}}}},\"content\":[{pars}\"end\"]}}"
    );
    let start = Instant::now();
    assert_eq!(problems(&json).len(), 101);
    assert!(start.elapsed() < SOON, "{:?}", start.elapsed());
}

#[test]
fn many_links_in_one_paragraph() {
    let mut par = String::from("[");
    for i in 0..30_000 {
        let _ = write!(
            par,
            "{{\"type\":\"a\",\"to\":\"https://example.org/{i}\"}},"
        );
    }
    par.push_str("\"end\"]");
    let start = Instant::now();
    let bytes = render_with(&doc(&format!("[{par}]")), Limits::default()).unwrap();
    assert!(start.elapsed() < SOON, "{:?}", start.elapsed());
    Package::open(&bytes).assert_sound();
}

#[test]
fn reading_and_writing_share_the_time() {
    let e = render_with(
        &doc("[\"a\"]"),
        Limits {
            max_millis: 0,
            ..Limits::default()
        },
    )
    .unwrap_err();
    assert!(matches!(e, Error::Limit(_)), "{e}");
}

fn style_problems(styles: &str, content: &str) -> Vec<String> {
    problems(&format!(
        "{{\"hieratic\": 1, \"styles\": {styles}, \"content\": {content}}}"
    ))
}

#[test]
fn styles_cannot_build_on_themselves_by_way_of_word() {
    for styles in [
        r#"{"normal": {"extends": "heading1"}}"#,
        r#"{"normal": {"extends": "paragraph"}}"#,
        r#"{"paragraph": {"extends": "A"}, "A": {}}"#,
        r#"{"normal": {"extends": "A"}, "A": {}}"#,
    ] {
        let p = style_problems(styles, "[]");
        assert_eq!(p.len(), 1, "{styles}: {p:?}");
        assert!(p[0].contains("cannot build on one of them"), "{}", p[0]);
    }
    // The heading of a table of contents builds on the first heading.
    let p = style_problems(r#"{"heading1": {"extends": "toc_heading"}}"#, "[]");
    assert_eq!(p.len(), 1, "{p:?}");
    assert!(p[0].contains("extends itself"), "{}", p[0]);
    // A circle of the document's own styles.
    let p = style_problems(
        r#"{"a": {"extends": "b"}, "b": {"extends": "c"}, "c": {"extends": "a"}}"#,
        "[]",
    );
    assert_eq!(p.len(), 3, "{p:?}");
    // A long chain is fine.
    let mut styles = String::from("{\"s0\": {}");
    for i in 1..400 {
        let _ = write!(styles, ",\"s{i}\": {{\"extends\": \"s{}\"}}", i - 1);
    }
    styles.push('}');
    assert_eq!(style_problems(&styles, "[]"), Vec::<String>::new());
}

#[test]
fn words_for_several_styles_are_not_styles() {
    let p = style_problems(r#"{"heading": {}, "X": {"extends": "heading"}}"#, "[]");
    assert!(
        p.len() == 1 && p[0].contains("several styles at once"),
        "{p:?}"
    );
    let p = style_problems(r#"{"X": {"next": "toc"}}"#, "[]");
    assert!(
        p.len() == 1 && p[0].contains("several styles at once"),
        "{p:?}"
    );
    let p = style_problems(r#"{"heading": {"next": "normal"}}"#, "[]");
    assert!(p.len() == 1 && p[0].contains("has no \"next\""), "{p:?}");
    let p = style_problems("{}", r#"[{"type": "p", "style": "heading", "text": "x"}]"#);
    assert!(
        p.len() == 1 && p[0].contains("several styles at once"),
        "{p:?}"
    );
    // "paragraph" is another word for "normal" and may be used.
    let p = style_problems(
        "{}",
        r#"[{"type": "p", "style": "paragraph", "text": "x"}]"#,
    );
    assert_eq!(p, Vec::<String>::new());
}

#[test]
fn styles_build_on_their_own_kind() {
    let p = style_problems(r#"{"X": {"extends": "strong"}}"#, "[]");
    assert!(
        p.len() == 1 && p[0].contains("\"strong\" is a character style"),
        "{p:?}"
    );
    let p = style_problems(r#"{"X": {"kind": "character", "extends": "normal"}}"#, "[]");
    assert!(
        p.len() == 1 && p[0].contains("a character style is needed"),
        "{p:?}"
    );
    let p = style_problems(r#"{"X": {"kind": "table", "extends": "strong"}}"#, "[]");
    assert!(
        p.len() == 1 && p[0].contains("a table style is needed"),
        "{p:?}"
    );
    let p = style_problems(r#"{"X": {"kind": "character", "next": "normal"}}"#, "[]");
    assert!(
        p.len() == 1 && p[0].contains("only a paragraph style"),
        "{p:?}"
    );
    let p = style_problems(r#"{"X": {"next": "strong"}}"#, "[]");
    assert!(
        p.len() == 1 && p[0].contains("a paragraph style is needed"),
        "{p:?}"
    );
    // What is right stays right.
    let p = style_problems(
        r#"{"X": {"extends": "quote", "next": "normal"}, "Y": {"kind": "character", "extends": "emph"}, "Z": {"kind": "table", "extends": "table"}}"#,
        "[]",
    );
    assert_eq!(p, Vec::<String>::new());
}

#[test]
fn style_names_word_would_mix_up() {
    for name in [
        "Normal",
        "heading 1",
        "Heading1",
        "Default Paragraph Font",
        "Table Grid",
        "Heading 1 Unlisted",
        " ",
        " x",
    ] {
        let p = style_problems(&format!("{{\"{name}\": {{}}}}"), "[]");
        assert_eq!(p.len(), 1, "{name}: {p:?}");
    }
    let p = style_problems(r#"{"MyStyle": {}, "mystyle": {}}"#, "[]");
    assert_eq!(p.len(), 1, "{p:?}");
    assert!(p[0].contains("differ only in capital letters"), "{}", p[0]);
}

#[test]
fn sections_are_reported_where_they_stand() {
    // Entries that are refused do not shift the place of the section.
    let p = problems(
        r#"{"hieratic": 1, "content": [null, true, {"type": "section", "page": {"width": 1}, "content": []}]}"#,
    );
    assert!(p.iter().any(|m| m.starts_with("/content/2/page")), "{p:?}");
    assert!(!p.iter().any(|m| m.starts_with("/content/0/page")), "{p:?}");
    // A section may be the whole content.
    let p = render(
        r#"{"hieratic": 1, "content": {"type": "section", "page": {"landscape": true}, "content": ["x"]}}"#,
    );
    assert_eq!(p.document().descendants("w:sectPr").len(), 1);
    let p = problems(
        r#"{"hieratic": 1, "content": {"type": "section", "page": {"width": 1}, "content": ["x"]}}"#,
    );
    assert!(p.len() == 1 && p[0].starts_with("/content/page"), "{p:?}");
}

#[test]
fn a_cell_in_the_way_is_called_that() {
    let p = problems(&doc(
        r#"[{"type": "table", "rows": [["a", {"content": "b", "rowspan": 2, "colspan": 2}], [{"content": "c", "colspan": 3}]]}]"#,
    ));
    assert_eq!(p.len(), 1, "{p:?}");
    assert!(p[0].contains("from above are in its way"), "{}", p[0]);
    assert!(p[0].starts_with("/content/0/rows/1/0"), "{}", p[0]);
}

#[test]
fn the_space_between_columns_leaves_room_for_them() {
    let p = problems(
        r#"{"hieratic": 1, "page": {"columns": 3, "column_gutter": "500pt"}, "content": []}"#,
    );
    assert!(
        p.len() == 1 && p[0].starts_with("/page/column_gutter"),
        "{p:?}"
    );
}

#[test]
fn a_heading_with_its_own_style_has_no_number() {
    let p = render(
        r#"{"hieratic": 1, "styles": {"heading": {"numbering": "1.1"}, "mine": {}},
            "content": [{"type": "toc"},
                {"type": "heading", "text": "One"},
                {"type": "heading", "text": "Own", "style": "mine"},
                {"type": "heading", "text": "Two"}]}"#,
    );
    let entries = p.paragraphs();
    assert!(
        entries.iter().any(|t| t.starts_with("1 One")),
        "{entries:?}"
    );
    assert!(
        entries.iter().any(|t| t.starts_with("2 Two")),
        "{entries:?}"
    );
    assert!(entries.iter().any(|t| t.starts_with("Own")), "{entries:?}");
}

#[test]
fn addresses_of_links() {
    for bad in [
        "tel:",
        "https://",
        "https://[",
        "http://%zz%",
        "https:\\\\host\\share",
        "https://example.org/\u{202e}gpj.exe",
        "https://exa\u{200b}mple.org/",
        "https://example.org/a b",
        "https://example.org/<x>",
        "https://example.org/a[1]",
        "javascript:alert(1)",
        "file:///etc/passwd",
        " \tJAVASCRIPT:x",
    ] {
        let json = doc(&serde_json::json!([[{"type": "link", "to": bad}]]).to_string());
        let p = problems(&json);
        assert_eq!(p.len(), 1, "{bad:?}: {p:?}");
        assert!(p[0].contains("cannot be the target of a link"), "{}", p[0]);
    }
    // Letters outside ASCII are stored as bytes; the text shows them.
    let json = doc(
        &serde_json::json!([[{"type": "link", "to": "https://de.example.org/wiki/Zürich?q=a%20b"}, {"type": "link", "to": "http://[2001:db8::1]:8080/x"}]])
            .to_string(),
    );
    let p = render(&json);
    let rels = String::from_utf8(p.parts["word/_rels/document.xml.rels"].clone()).unwrap();
    assert!(
        rels.contains("https://de.example.org/wiki/Z%C3%BCrich?q=a%20b"),
        "{rels}"
    );
    assert!(rels.contains("http://[2001:db8::1]:8080/x"), "{rels}");
    assert!(
        p.text()
            .contains("https://de.example.org/wiki/Zürich?q=a%20b")
    );
}

#[test]
fn json_that_says_a_thing_twice() {
    // A byte order mark is skipped.
    let mut bom = vec![0xEF, 0xBB, 0xBF];
    bom.extend_from_slice(doc("[\"a\"]").as_bytes());
    assert!(hieratic::render(&bom, &Options::default()).is_ok());
    // The same key twice.
    let e = hieratic::render(
        br#"{"hieratic": 1, "content": [{"type": "p", "text": "a", "text": "b"}]}"#,
        &Options::default(),
    )
    .unwrap_err();
    assert!(e.to_string().contains("\"text\" appears twice"), "{e}");
    // The same property in both spellings.
    let p = problems(&doc(
        r#"[{"type": "p", "text": "a", "first-line-indent": 5, "first_line_indent": 6}]"#,
    ));
    assert!(p.len() == 1 && p[0].contains("is given twice"), "{p:?}");
    // The kind of a span is its type.
    let p = problems(&doc(
        r#"[[{"type": "strong", "kind": "emph", "text": "a"}]]"#,
    ));
    assert!(
        p.len() == 1 && p[0].starts_with("/content/0/0/kind"),
        "{p:?}"
    );
}

#[test]
fn labels_always_lead_somewhere() {
    // A table, a paragraph in a footnote, a figure without a caption.
    let p = render(&doc(r##"[{"type": "table", "label": "t", "rows": [["x"]]},
            ["a", {"type": "footnote", "content": [{"type": "paragraph", "label": "n", "text": "note"}]}],
            {"type": "figure", "label": "f", "numbering": "none", "content": "x"},
            [{"type": "link", "to": "#t", "text": "t"}, {"type": "link", "to": "#n", "text": "n"}, {"type": "link", "to": "#f", "text": "f"}]]"##));
    let doc_xml = p.document();
    let anchors: Vec<_> = doc_xml
        .descendants("w:hyperlink")
        .iter()
        .map(|h| h.attr("w:anchor").unwrap().to_owned())
        .collect();
    assert_eq!(anchors, ["t", "n", "f"]);
    let mut marks: Vec<String> = doc_xml
        .descendants("w:bookmarkStart")
        .iter()
        .map(|b| b.attr("w:name").unwrap().to_owned())
        .collect();
    marks.extend(
        p.xml("word/footnotes.xml")
            .descendants("w:bookmarkStart")
            .iter()
            .map(|b| b.attr("w:name").unwrap().to_owned()),
    );
    for a in &anchors {
        assert!(marks.contains(a), "{a} in {marks:?}");
    }
    // Not in headers and footers, where a part may be written twice.
    let p = problems(
        r#"{"hieratic": 1, "page": {"header": [{"type": "paragraph", "label": "h", "text": "x"}]}, "content": []}"#,
    );
    assert!(
        p.len() == 1 && p[0].contains("label cannot stand in a header"),
        "{p:?}"
    );
}
