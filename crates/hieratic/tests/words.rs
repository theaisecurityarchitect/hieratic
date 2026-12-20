//! Words that came over from Medu: numbers within chapters, figures that no
//! list names, spaces around lists and figures, round boxes, the colour of a
//! section and formulas with a description.

mod common;

use common::Package;
use hieratic::{Files, Options};

fn render(json: &str, file: Option<&[u8]>) -> Result<Vec<u8>, String> {
    let mut files = Files::new();
    if let Some(file) = file {
        files.insert("f.docx", file.to_vec());
    }
    let options = Options {
        files,
        ..Options::default()
    };
    hieratic::render(json.as_bytes(), &options).map_err(|e| {
        let all: Vec<String> = e.problems().iter().map(ToString::to_string).collect();
        all.join("\n")
    })
}

fn made(json: &str) -> Package {
    let package = Package::open(&render(json, None).unwrap());
    package.assert_sound();
    package
}

fn document(json: &str) -> String {
    String::from_utf8(made(json).parts["word/document.xml"].clone()).unwrap()
}

const CHAPTERS: &str = r#"{"hieratic": 1,
 "styles": {"heading": {"numbering": "1.1"}, "figure": {"within": 1}, "equation": {"within": 2}},
 "content": [
  {"type": "figure", "caption": "before all", "content": "x"},
  {"type": "heading", "level": 1, "text": "First"},
  {"type": "figure", "label": "a", "caption": "a", "content": "x"},
  {"type": "figure", "outlined": false, "caption": "hidden", "content": "x"},
  {"type": "equation", "label": "e", "tex": "a=b"},
  {"type": "heading", "level": 2, "text": "Sub", "label": "s"},
  {"type": "equation", "label": "f", "tex": "a=b"},
  {"type": "heading", "level": 1, "text": "Bare", "numbered": false},
  {"type": "figure", "caption": "goes on", "content": "x"},
  {"type": "heading", "level": 1, "text": "Second"},
  {"type": "figure", "label": "b", "caption": "b", "content": "x"},
  ["see ", {"type": "ref", "to": "b"}, ", ", {"type": "ref", "to": "b", "form": "number"},
   ", ", {"type": "ref", "to": "a", "supplement": "Fig."}, ", ", {"type": "ref", "to": "e"},
   ", ", {"type": "ref", "to": "f", "supplement": "Eq."}, ", ",
   {"type": "ref", "to": "s", "supplement": "Section"}, ", ", {"type": "ref", "to": "a", "supplement": ""}],
  {"type": "toc", "target": "figure", "title": null}
 ]}"#;

#[test]
fn numbers_begin_anew_in_every_chapter() {
    let package = made(CHAPTERS);
    let text = package.paragraphs().join("\n");
    for wanted in [
        "Figure 1: before all",
        "Figure 1.1: a",
        // The number in the code of the other field, and what that shows.
        "Figure 1.22: hidden",
        "Figure 1.3: goes on",
        "Figure 2.1: b",
        "see Figure 2.1, 2.1, Fig.\u{a0}1.1, Equation\u{a0}1.1, Eq.\u{a0}1.1.1, Section\u{a0}1.1, 1.1",
    ] {
        assert!(text.contains(wanted), "{wanted} in {text}");
    }
    let xml = String::from_utf8(package.parts["word/document.xml"].clone()).unwrap();
    assert!(xml.contains("STYLEREF 1 \\s"));
    assert!(xml.contains("SEQ Figure \\* ARABIC \\s 1"));
    // Behind a heading without a number Word would begin anew.
    assert!(xml.contains("SEQ Figure \\* ARABIC \\r 3"));
    // One that stands in no list hides its count in another field.
    assert_eq!(xml.matches(" QUOTE ").count(), 1);
    let list = &xml[xml.find("\\c &quot;Figure&quot;").unwrap()..];
    assert!(list.contains("goes on") && !list.contains("hidden"));
    // The style that only says how to count is none of Word's.
    let styles = String::from_utf8(package.parts["word/styles.xml"].clone()).unwrap();
    assert!(!styles.contains("figure\""), "{styles}");
}

#[test]
fn new_captions_in_a_file_learn_their_chapter() {
    let file = render(CHAPTERS, None).unwrap();
    let edit = r#"{"hieratic": 1, "edit": "f.docx", "changes": [{"after": 5, "content": [
        {"type": "heading", "level": 1, "text": "New"},
        {"type": "figure", "within": 2, "caption": "new", "content": "x"}]}]}"#;
    let new = Package::open(&render(edit, Some(&file)).unwrap());
    new.assert_sound();
    let text = new.paragraphs().join("\n");
    for wanted in ["Figure 2.1: new", "Figure 3.1: b", "Figure 1.1: a"] {
        assert!(text.contains(wanted), "{wanted} in {text}");
    }
    let xml = String::from_utf8(new.parts["word/document.xml"].clone()).unwrap();
    assert!(!xml.contains("hieratic:"));
}

#[test]
fn spaces_around_lists_and_figures() {
    let xml = document(
        r#"{"hieratic": 1, "content": [
        {"type": "list", "above": "30pt", "below": "31pt", "items": ["a", "b", "c"]},
        {"type": "terms", "above": "32pt", "below": "33pt", "items": [{"term": "a", "description": ["b", "c"]}]},
        {"type": "figure", "gap": "34pt", "above": "35pt", "below": "36pt", "caption": "c", "content": ["x", "y"]}]}"#,
    );
    for pt in [30, 32, 35, 34] {
        let wanted = format!("w:before=\"{}\"", pt * 20);
        assert_eq!(xml.matches(&wanted).count(), 1, "{wanted} in {xml}");
    }
    for pt in [31, 33, 36] {
        let wanted = format!("w:after=\"{}\"", pt * 20);
        assert_eq!(xml.matches(&wanted).count(), 1, "{wanted} in {xml}");
    }
}

#[test]
fn boxes_have_round_corners() {
    let one = |block: &str| {
        document(&format!(
            r#"{{"hieratic": 1, "content": ["a", {{"type": "block", {block}, "content": ["b"]}}]}}"#
        ))
    };
    let xml = one(r#""radius": "8pt", "fill": "red", "stroke": "2pt", "inset": "10pt""#);
    // A strip above and one below, each of a background and a line.
    assert_eq!(xml.matches("<w:tr>").count(), 3);
    assert_eq!(xml.matches("<a:custGeom>").count(), 4);
    let xml = one(r#""radius": {"top-left": "8pt"}, "fill": "red""#);
    assert_eq!(xml.matches("<w:tr>").count(), 2);
    // No background and no line: nothing to draw.
    assert!(!one(r#""radius": "8pt""#).contains("custGeom"));
    assert!(!one(r#""radius": 0, "fill": "red""#).contains("custGeom"));
    // What reaches beyond its place begins in the margin.
    assert!(one(r#""outset": "10pt", "fill": "red""#).contains("<w:tblInd w:w=\"-200\""));
    let wrong = r#"{"hieratic": 1, "content": [{"type": "rect", "content": [
        {"type": "block", "radius": "8pt", "fill": "red", "content": ["b"]}]}]}"#;
    let said = render(wrong, None).unwrap_err();
    assert!(said.contains("/radius"), "{said}");
    let wrong = r#"{"hieratic": 1, "content": [{"type": "block", "radius": {"topp": 3}, "content": ["b"]}]}"#;
    assert!(render(wrong, None).unwrap_err().contains("unknown corner"));
}

#[test]
fn a_section_has_paper_of_its_own() {
    let package = made(
        r##"{"hieratic": 1, "page": {"fill": "#fffbe6", "header": "head"}, "content": ["a",
        {"type": "section", "page": {"fill": "#1f3a5f"}, "content": ["b"]},
        {"type": "section", "page": {"fill": "#fffbe6"}, "content": ["c"]}]}"##,
    );
    let heads: Vec<String> = package
        .parts
        .iter()
        .filter(|(name, _)| name.starts_with("word/header"))
        .map(|(_, data)| String::from_utf8(data.clone()).unwrap())
        .collect();
    assert_eq!(heads.len(), 2);
    let dark = heads.iter().filter(|h| h.contains("1F3A5F")).count();
    assert_eq!(dark, 1);
    assert!(heads.iter().all(|h| h.contains("head")));
}

#[test]
fn formulas_say_what_they_show() {
    let xml = document(
        r#"{"hieratic": 1, "content": [
        {"type": "equation", "tex": "a=b", "alt": "a is b"},
        ["x ", {"type": "math", "tex": "y^2", "alt": "y squared"}]]}"#,
    );
    assert!(xml.contains("<w:tblDescription w:val=\"a is b\"/>"));
    assert!(xml.contains("<w:alias w:val=\"y squared\"/>"));
}

#[test]
fn a_level_within_is_checked() {
    for wrong in [
        r#"{"type": "figure", "within": 10, "content": "x"}"#,
        r#"{"type": "figure", "within": -1, "content": "x"}"#,
        r#"{"type": "figure", "within": "1", "content": "x"}"#,
    ] {
        let json = format!(r#"{{"hieratic": 1, "content": [{wrong}]}}"#);
        assert!(render(&json, None).unwrap_err().contains("/within"));
    }
    let json = r#"{"hieratic": 1, "styles": {"normal": {"within": 1}}, "content": ["a"]}"#;
    assert!(render(json, None).unwrap_err().contains("only the styles"));
}

fn paragraphs(json: &str) -> Vec<String> {
    let bytes = hieratic::render(json.as_bytes(), &Options::default()).expect(json);
    let file = Package::open(&bytes);
    file.assert_sound();
    file.paragraphs()
}

#[test]
fn quotations_have_the_marks_of_the_language() {
    let lines = paragraphs(
        r#"{"hieratic": 1, "lang": "de-DE", "content": [
            ["a ", {"type": "quote", "content": ["b ", {"type": "quote", "text": "c"}]}, " \"d\""],
            {"type": "quote", "block": false, "content": "e", "lang": "fr"}]}"#,
    );
    assert_eq!(lines, ["a „b ‚c‘“ \"d\"", "«\u{202f}e\u{202f}»"]);
    let lines = paragraphs(
        r#"{"hieratic": 1, "lang": "en-GB", "smart_quotes": true, "content": [
            "He said: \"It's 'so'.\" 5' 3\"",
            ["\"", {"type": "strong", "text": "x"}, "\" ", {"type": "code", "text": "\"y\""}]]}"#,
    );
    assert_eq!(lines, ["He said: “It’s ‘so’.” 5′ 3″", "“x” \"y\""]);
    let lines = paragraphs(
        r#"{"hieratic": 1, "lang": "de", "smart-quotes": "alternative", "content": ["\"a\""]}"#,
    );
    assert_eq!(lines, ["»a«"]);
}
