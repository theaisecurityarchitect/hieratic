//! Numbers of one's own, the signs that count, and the texts that headers
//! look for.

mod common;

use common::{Package, in_part, problems};
use hieratic::{Files, Options};

fn made(content: &str) -> Vec<u8> {
    let json = format!(r#"{{"hieratic": 1, "content": [{content}]}}"#);
    let bytes = hieratic::render(json.as_bytes(), &Options::default()).expect("a file");
    Package::open(&bytes).assert_sound();
    bytes
}

fn edit(file: &[u8], changes: &str) -> Result<Vec<u8>, String> {
    let mut files = Files::new();
    files.insert("f.docx", file.to_vec());
    let options = Options {
        files,
        ..Options::default()
    };
    let json = format!(r#"{{"hieratic": 1, "edit": "f.docx", "changes": [{changes}]}}"#);
    hieratic::render(json.as_bytes(), &options).map_err(|e| e.to_string())
}

fn lines(file: &[u8]) -> Vec<String> {
    Package::open(file).paragraphs()
}

fn count(name: &str, more: &str) -> String {
    format!(r#"{{"type": "counter", "name": "{name}"{more}}}"#)
}

fn refused(content: &str, piece: &str) {
    let found = problems(&format!(r#"{{"hieratic": 1, "content": [{content}]}}"#));
    assert!(
        found.iter().any(|p| p.contains(piece)),
        "{content}: \"{piece}\" is not in {found:?}"
    );
}

#[test]
fn a_counter_counts_as_word_does() {
    let a = count("x", r#", "numbering": "A""#);
    let file = made(&format!(
        r#"["{{", {a}, "of", {}, "}}"], [{a}, {}, {}, {a}]"#,
        count("x", r#", "numbering": "A", "total": true"#),
        count("x", r#", "step": 0"#),
        count("x", r#", "set": 9, "hidden": true"#),
    ));
    assert_eq!(lines(&file), ["{AofJ}", "B2J"]);
    let doc = Package::open(&file).raw("word/document.xml");
    for code in [
        r"SEQ X \* ALPHABETIC",
        r"SEQ X \c \* ARABIC",
        r"SEQ X \h \r 9",
        r"REF x_last \h",
    ] {
        assert!(doc.contains(code), "{code}");
    }
}

#[test]
fn levels_and_chapters() {
    let one = count("law", r#", "numbering": "§ 1a""#);
    let two = count("law", r#", "numbering": "§ 1a", "level": 2"#);
    let file = made(&format!(
        r#"[{one}, ",", {two}, ",", {two}, ",", {one}, ",", {two}]"#
    ));
    assert_eq!(lines(&file), ["§ 1,§ 1a,§ 1b,§ 2,§ 2a"]);
    // The first letter under the second number starts anew in Word too.
    let doc = Package::open(&file).raw("word/document.xml");
    assert_eq!(doc.matches(r"SEQ Law_2 \* alphabetic \r 1 ").count(), 1);

    let json = format!(
        r#"{{"hieratic": 1, "styles": {{"heading": {{"numbering": "1."}}}}, "content": [
            {{"type": "heading", "text": "a"}}, [{0}, " ", {0}], {{"type": "heading", "text": "b"}}, [{0}],
            [{1}], {{"type": "figure", "caption": "c", "content": "x"}}]}}"#,
        count("y", r#", "within": 1"#),
        count("figure", r#", "set": 4, "hidden": true"#)
    );
    let text = common::render(&json).paragraphs().join("|");
    assert!(text.contains("1.1 1.2|"), "{text}");
    assert!(text.contains("|2.1|"), "{text}");
    assert!(text.contains("Figure 5: c"), "{text}");
}

#[test]
fn a_counter_has_its_place() {
    let x = count("x", "");
    refused(
        &format!(r#"["a", {{"type": "footnote", "text": [{x}]}}]"#),
        "stands in the text",
    );
    refused(&format!("[{}]", count("page", "")), "not counted this way");
    refused(
        &format!("[{}]", count("footnote", "")),
        "not counted this way",
    );
    refused(&format!("[{}]", count("1st", "")), "not a name");
    refused(&format!("[{}]", count("x", r#", "level": 7"#)), "1 to 6");
    refused(
        &format!("[{}]", count("x", r#", "total": true, "set": 1"#)),
        "neither counts",
    );
    refused(
        &format!("[{}]", count("x", r#", "numbering": "あ""#)),
        "katakana",
    );
}

#[test]
fn new_counters_count_on_in_a_file() {
    let a = count("x", "");
    let file = made(&format!(
        r#"[{a}], [{a}, " ", {}]"#,
        count("x", r#", "step": 0"#)
    ));
    let out = edit(
        &file,
        &format!(r#"{{"after": 1, "content": [["new ", {a}]]}}"#),
    )
    .expect("a file");
    assert_eq!(lines(&out), ["1", "new 2", "3 3"]);
    let wrong = edit(
        &file,
        &format!(
            r#"{{"after": 1, "content": [[{}]]}}"#,
            count("x", r#", "total": true"#)
        ),
    );
    assert!(wrong.unwrap_err().contains("counts on by one"));
}

const RUNNING: &str = r#"{"hieratic": 1,
 "page": {"header": [[{"type": "running", "name": "sum", "pick": "before", "prefix": "From "}]],
          "footer": [[{"type": "running", "name": "sum"}]]},
 "content": [{"type": "mark", "name": "sum", "text": "first"}, "a",
   {"type": "heading", "text": ["b", {"type": "mark", "name": "sum", "text": "second"}]}, "c",
   {"type": "mark", "name": "sum", "text": ["n ", {"type": "counter", "name": "x"}]}]}"#;

/// The texts of the runs in a style that marks.
fn marked(file: &[u8]) -> Vec<String> {
    let package = Package::open(file);
    let styles = package.xml("word/styles.xml");
    let named: Vec<String> = styles
        .elements()
        .filter(|s| {
            s.child("w:name")
                .and_then(|n| n.attr("w:val"))
                .is_some_and(|n| n.starts_with("Mark "))
        })
        .filter_map(|s| s.attr("w:styleId").map(str::to_owned))
        .collect();
    assert_eq!(named.len() % 3, 0);
    package
        .document()
        .descendants("w:r")
        .into_iter()
        .filter(|r| {
            r.child("w:rPr")
                .and_then(|p| p.child("w:rStyle"))
                .and_then(|s| s.attr("w:val"))
                .is_some_and(|s| named.iter().any(|n| n == s))
        })
        .map(common::text_of)
        .collect()
}

const OFF: &str = "\u{2800}\u{2800}";
const ON: &str = "\u{2800}";

#[test]
fn headers_find_the_marks_of_their_page() {
    let bytes = hieratic::render(RUNNING.as_bytes(), &Options::default()).expect("a file");
    let package = Package::open(&bytes);
    package.assert_sound();
    assert_eq!(
        marked(&bytes),
        [
            OFF, " ", "first", "first", ON, //
            ON, "first", "second", "second", ON, //
            ON, "second", "n 1", "n 1", ON,
        ]
    );
    // The heading holds none: a table of contents repeats all of it.
    let text = package.paragraphs();
    assert_eq!(text[1], "b");
    let header = package.raw("word/header1.xml");
    assert!(
        header.contains(r#"STYLEREF "Mark sum before""#)
            || header.contains("STYLEREF &quot;Mark sum before&quot;"),
        "{header}"
    );
    // The first mark begins the document, so that no condition is needed.
    assert!(!package.raw("word/footer1.xml").contains(" IF "));
}

#[test]
fn marks_are_settled_when_a_file_is_changed() {
    let file = hieratic::render(RUNNING.as_bytes(), &Options::default()).expect("a file");
    let out = edit(
        &file,
        r#"{"after": 1, "content": [["x", {"type": "mark", "name": "sum", "text": "between"}]]}"#,
    )
    .expect("a file");
    let texts = marked(&out);
    assert_eq!(
        texts[5..15],
        [
            ON, "first", "between", "between", ON, ON, "between", "second", "second", ON
        ]
    );
    // What is changed in Word beforehand is settled too.
    let odd = in_part(&file, "word/document.xml", |t| t.replace(">first<", "><"));
    assert!(edit(&odd, r#"{"after": 1, "content": ["x"]}"#).is_ok());
}

#[test]
fn what_marks_cannot_do_is_said() {
    let found = problems(
        r#"{"hieratic": 1, "page": {"header": [[{"type": "running", "name": "sun"}]]}, "content": [{"type": "mark", "name": "sum", "text": "x"}, "a"]}"#,
    );
    assert!(
        found[0].contains("nothing is marked as \"sun\""),
        "{found:?}"
    );
    refused(
        r#"[{"type": "running", "name": "x"}]"#,
        "a header or a footer",
    );
    refused(
        r#"[{"type": "mark", "name": "x", "text": ""}]"#,
        "needs a text",
    );
    refused(
        r#"[{"type": "mark", "name": "x", "text": [{"type": "link", "to": "https://example.com", "text": "x"}]}]"#,
        "words and counters only",
    );
}

#[test]
fn pages_are_numbered_in_a_pattern() {
    let package = common::render(
        r#"{"hieratic": 1, "page": {"numbering": "- i / 1 -"}, "content": [["a ", {"type": "page_number", "numbering": "001"}]]}"#,
    );
    assert!(
        package
            .raw("word/document.xml")
            .contains(r#"w:fmt="lowerRoman""#)
    );
    let footer = package.raw("word/footer1.xml");
    assert!(
        footer.contains("NUMPAGES") && footer.contains(">- <") && footer.contains("> / <"),
        "{footer}"
    );
    for (numbering, piece) in [
        ("α", "numbers no pages this way"),
        ("page 1", "in a word would count"),
        ("1 / 1 / 1", "at most two"),
        ("1 / i", "is written"),
    ] {
        let json =
            format!(r#"{{"hieratic": 1, "page": {{"numbering": "{numbering}"}}, "content": []}}"#);
        let found = problems(&json);
        assert!(
            found.iter().any(|p| p.contains(piece)),
            "{numbering}: {found:?}"
        );
    }
}

#[test]
fn headings_and_captions_count_in_greek() {
    let json = r#"{"hieratic": 1, "styles": {"heading": {"numbering": "'Annex' Α.01"}}, "content": [
        {"type": "heading", "text": "a"}, {"type": "heading", "level": 2, "text": "b", "label": "b"},
        [{"type": "ref", "to": "b"}],
        {"type": "figure", "numbering": "β", "caption": "c", "content": "x"}]}"#;
    let found = problems(json);
    assert!(found[0].contains("not a numbering"), "{found:?}");
    let package = common::render(&json.replace("β", "α"));
    let text = package.paragraphs();
    assert!(text.contains(&"Annex Α.01".to_owned()), "{text:?}");
    assert!(text.contains(&"Figure α: c".to_owned()), "{text:?}");
    let numbering = package.raw("word/numbering.xml");
    assert!(numbering.contains(
        r#"<mc:Choice Requires="w14"><w:numFmt w:val="custom" w:format="Α, Β, Γ, ..."/>"#
    ));
    assert!(numbering.contains(r#"<w:numFmt w:val="decimalZero"/>"#));
    // A file made so can be changed, and its headings keep their numbers.
    let file = hieratic::render(json.replace("β", "α").as_bytes(), &Options::default()).unwrap();
    let out = edit(&file, r#"{"after": 0, "content": [{"type": "toc"}]}"#).unwrap();
    assert!(
        lines(&out).iter().any(|l| l.contains("Annex Α.01")),
        "{:?}",
        lines(&out)
    );
}
