//! Fields that go over several paragraphs: what they show can be changed,
//! and they can be taken out as a whole, also as tracked changes.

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

/// A quote over the blocks 2 to 4 of five.
fn file() -> Vec<u8> {
    let run = |inner: &str| format!("<w:r>{inner}</w:r>");
    let sign = |kind: &str| run(&format!("<w:fldChar w:fldCharType=\"{kind}\"/>"));
    let text = |t: &str| run(&format!("<w:t xml:space=\"preserve\">{t}</w:t>"));
    let body = [
        "<w:p>",
        &text("intro "),
        &sign("begin"),
        &run("<w:instrText xml:space=\"preserve\"> QUOTE \"x\" </w:instrText>"),
        &sign("separate"),
        &text("one red line"),
        "</w:p><w:p>",
        &text("two red lines"),
        "</w:p><w:p>",
        &text("three red lines"),
        &sign("end"),
        &text(" red"),
        "</w:p>",
    ]
    .concat();
    common::in_part(
        &render(
            r#"{"hieratic": 1, "content": ["front", "HERE", "behind"]}"#,
            None,
        )
        .unwrap(),
        "word/document.xml",
        |xml| {
            let at = xml.find("HERE").unwrap();
            let from = xml[..at]
                .rfind("<w:p>")
                .or(xml[..at].rfind("<w:p "))
                .unwrap();
            let to = at + xml[at..].find("</w:p>").unwrap() + 6;
            format!("{}{body}{}", &xml[..from], &xml[to..])
        },
    )
}

fn edit(file: &[u8], changes: &str, track: bool) -> Result<Vec<u8>, String> {
    let json = format!(
        r#"{{"hieratic": 1, "edit": "f.docx", "track_changes": {track}, "changes": {changes}}}"#
    );
    let made = render(&json, Some(file))?;
    Package::open(&made).assert_sound();
    Ok(made)
}

fn paragraphs(file: &[u8]) -> Vec<String> {
    Package::open(file).paragraphs()
}

/// The same with and without tracking, and nothing changed when rejected.
fn check(changes: &str, wanted: &[&str]) {
    let file = file();
    assert_eq!(paragraphs(&edit(&file, changes, false).unwrap()), wanted);
    let tracked = edit(&file, changes, true).unwrap();
    let accepted = edit(&tracked, r#"[{"accept": true}]"#, false).unwrap();
    assert_eq!(paragraphs(&accepted), wanted);
    let rejected = edit(&tracked, r#"[{"reject": true}]"#, false).unwrap();
    assert_eq!(paragraphs(&rejected), paragraphs(&file));
    let signs = |f: &[u8]| Package::open(f).document().descendants("w:fldChar").len();
    assert_eq!(signs(&rejected), 3);
}

#[test]
fn what_a_field_shows_is_changed_in_all_its_paragraphs() {
    check(
        r#"[{"replace": {"red": "blue"}}]"#,
        &[
            "front",
            "intro one blue line",
            "two blue lines",
            "three blue lines blue",
            "behind",
        ],
    );
}

#[test]
fn a_field_is_taken_out_with_all_its_paragraphs() {
    let out = r#"{"block": 2, "remove": true}, {"block": 4, "remove": true}, {"block": 3, "remove": true}"#;
    check(&format!("[{out}]"), &["front", "behind"]);
    check(
        &format!(r#"[{out}, {{"after": 3, "content": ["new"]}}]"#),
        &["front", "new", "behind"],
    );
    for part in [
        r#"[{"block": 2, "remove": true}, {"block": 3, "remove": true}]"#,
        r#"[{"block": 2, "remove": true}, {"block": 4, "remove": true}]"#,
    ] {
        let e = edit(&file(), part, true).unwrap_err();
        assert!(e.contains("a part of a field"), "{e}");
    }
}
