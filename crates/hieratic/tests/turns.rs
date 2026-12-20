//! Pages that change in the middle, columns, titles, code with numbers, and
//! the small words around lines.

mod common;

use common::{Package, problems};
use hieratic::Options;

#[track_caller]
fn open(json: &str) -> Package {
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
fn document(content: &str) -> String {
    let json = format!(r#"{{"hieratic": 1, "content": [{content}]}}"#);
    part(&open(&json), "word/document.xml")
}

/// The properties of all sections.
fn sections(x: &str) -> Vec<&str> {
    x.split("<w:sectPr>")
        .skip(1)
        .map(|s| &s[..s.find("</w:sectPr>").unwrap()])
        .collect()
}

#[test]
fn a_page_break_brings_another_page() {
    let json = r#"{"hieratic": 1, "page": {"numbering": "i", "header": ["Preface"], "margin": {"x": "2cm", "y": "3cm"}},
        "content": ["a", {"type": "pagebreak", "number": 1, "page": {"numbering": "1", "header": null}}, "b",
        {"type": "pagebreak", "page": {"landscape": true, "margin": {"left": "5cm"}}}, "c", {"type": "pagebreak", "to": "odd"}, "d"]}"#;
    let x = part(&open(json), "word/document.xml");
    let all = sections(&x);
    assert_eq!(all.len(), 4);
    assert!(all[0].contains("w:headerReference") && all[0].contains("lowerRoman"));
    assert!(all[1].contains(r#"w:start="1""#) && !all[1].contains("lowerRoman"));
    assert!(all[2].contains(r#"w:orient="landscape""#));
    // Only the margin that is named changes.
    assert!(
        all[2].contains(r#"w:left="2835""#) && all[2].contains(r#"w:right="1134""#),
        "{}",
        all[2]
    );
    assert!(all[2].contains(r#"w:top="1701""#));
    assert!(all[3].contains(r#"<w:type w:val="oddPage"/>"#) && all[3].contains("landscape"));
}

#[test]
fn columns_stand_between_text_over_the_whole_width() {
    let x =
        document(r#""a", {"type": "columns", "count": 3, "rule": true, "content": ["b"]}, "c""#);
    let all = sections(&x);
    assert_eq!(all.len(), 3);
    assert!(all[1].contains(r#"w:num="3""#) && all[1].contains("continuous"));
    assert!(all[2].contains("continuous") && !all[2].contains(r#"w:num="3""#));
    // At the beginning and at the end there is nothing left over.
    assert_eq!(
        sections(&document(r#"{"type": "columns", "content": ["b"]}"#)).len(),
        1
    );
    // In a section the columns begin where it begins.
    let x = document(
        r#""a", {"type": "section", "page": {"start": "odd"}, "content": [{"type": "columns", "content": ["b"]}, "c"]}"#,
    );
    let all = sections(&x);
    assert_eq!(all.len(), 3);
    assert!(all[1].contains("oddPage") && all[1].contains(r#"w:num="2""#));
}

#[test]
fn turns_stand_in_the_text_of_the_pages() {
    for (content, message) in [
        (
            r#"{"type": "table", "rows": [[[{"type": "columns", "content": ["a"]}]]]}"#,
            "stands in the content",
        ),
        (
            r#"{"type": "block", "content": [{"type": "pagebreak", "number": 2}]}"#,
            "no place",
        ),
        (
            r#"{"type": "section", "cover": true, "content": [{"type": "columns", "content": ["a"]}]}"#,
            "the cover is one page",
        ),
        (
            r#"{"type": "columns", "count": 46, "content": ["a"]}"#,
            "1 to 45 columns",
        ),
        (
            r#"{"type": "pagebreak", "to": "continuous"}"#,
            "an odd or an even page",
        ),
        (
            r#"{"type": "pagebreak", "page": {"start": "odd"}}"#,
            "with \"to\"",
        ),
    ] {
        let all = problems(&format!(r#"{{"hieratic": 1, "content": [{content}]}}"#));
        assert!(
            all.iter().any(|p| p.contains(message)),
            "{message}: {all:?}"
        );
    }
}

#[test]
fn a_title_is_that_of_the_document() {
    let x = part(
        &open(
            r#"{"hieratic": 1, "info": {"title": "Getting started"}, "content": [{"type": "title"}]}"#,
        ),
        "word/document.xml",
    );
    assert!(
        x.contains(r#"<w:pStyle w:val="Title"/>"#)
            && x.contains("TITLE")
            && x.contains("Getting started")
    );
    assert!(document(r#"{"type": "title", "text": "Own"}"#).contains("Own"));
    assert!(problems(r#"{"hieratic": 1, "content": [{"type": "title"}]}"#)[0].contains("no title"));
}

#[test]
fn code_has_colours_numbers_and_marks() {
    let x = document(
        r#"{"type": "code", "language": "rust", "text": "fn main() {}"}, ["a ", {"type": "code", "language": "rust", "text": "let x"}]"#,
    );
    assert_eq!(x.matches(r#"<w:color w:val="C2253A"/>"#).count(), 2);
    let package = open(
        r##"{"hieratic": 1, "content": [{"type": "code", "line-numbers": true, "first_line": 9, "marked-lines": [10], "tab": 4, "text": "a\n\tb\n"}]}"##,
    );
    let x = part(&package, "word/document.xml");
    assert_eq!(x.matches("<w:numPr>").count(), 2);
    assert_eq!(x.matches("FFF3BF").count(), 1);
    assert!(x.contains("    b"));
    let n = part(&package, "word/numbering.xml");
    assert!(n.contains(r#"<w:start w:val="9"/>"#) && n.contains(r#"<w:lvlJc w:val="right"/>"#));
    let warned = hieratic::examine(
        br#"{"hieratic": 1, "content": [{"type": "code", "language": "jaba", "marked_lines": [4], "text": "a"}]}"#,
        &Options::default(),
    )
    .unwrap();
    assert!(warned[0].to_string().contains("java") && warned.len() == 2);
}

#[test]
fn entries_bring_their_numbers() {
    let package = open(
        r#"{"hieratic": 1, "content": [{"type": "enum", "items": ["a", {"number": 7, "content": ["b", {"type": "enum", "numbering": "a)", "items": ["c"]}]}, "d"]}]}"#,
    );
    let n = part(&package, "word/numbering.xml");
    assert!(n.contains(r#"<w:startOverride w:val="7"/>"#));
    // Word shows nothing where such a list brings levels of its own.
    assert!(!n[n.find("<w:num ").unwrap()..].contains("<w:lvl "));
    assert!(problems(r#"{"hieratic": 1, "content": [{"type": "enum", "items": [{"number": 40000, "content": "a"}]}]}"#)[0].contains("32767"));
}

#[test]
fn headings_say_themselves_that_they_count() {
    let package = open(
        r#"{"hieratic": 1, "content": [{"type": "heading", "text": "a", "numbering": "1."}, {"type": "heading", "level": 2, "text": "b", "numbering": "1.1"},
            {"type": "heading", "text": "c"}, {"type": "heading", "text": "d", "numbering": "none"}]}"#,
    );
    let x = part(&package, "word/document.xml");
    assert_eq!(x.matches(r#"<w:numId w:val="0"/>"#).count(), 2);
    assert!(part(&package, "word/numbering.xml").contains(r#"w:val="%1.%2""#));
}

#[test]
fn lines_are_numbered_for_the_whole_document() {
    let package = open(
        r##"{"hieratic": 1, "line-numbers": {"pattern": "1", "every": 5, "count": "document", "style": {"size": "8pt", "color": "#777777"}},
            "content": ["a", {"type": "paragraph", "line_numbers": false, "text": "b"}]}"##,
    );
    let x = part(&package, "word/document.xml");
    assert!(x.contains(r#"w:countBy="5""#) && x.contains(r#"w:restart="continuous""#));
    assert_eq!(x.matches("<w:suppressLineNumbers/>").count(), 1);
    let styles = part(&package, "word/styles.xml");
    assert!(styles.contains(r#"w:styleId="LineNumber""#) && styles.contains("777777"));
}

#[test]
fn room_in_a_line_and_sizes_by_the_letters() {
    let x = document(
        r#"["a", {"type": "space", "amount": "1fr"}, "b"], ["a", {"type": "space", "amount": "4pt"}, "b"]"#,
    );
    assert!(
        x.contains(r#"w:val="right""#) && x.contains(r#"<w:w w:val="50"/>"#),
        "{x}"
    );
    let x = document(
        r#"{"type": "paragraph", "size": 20, "below": "1.5em", "text": ["a", {"type": "span", "size": "0.5em", "text": "b"}]}"#,
    );
    assert!(
        x.contains(r#"w:after="600""#) && x.contains(r#"<w:sz w:val="20"/>"#),
        "{x}"
    );
}
