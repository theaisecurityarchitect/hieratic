//! Fields of a mail merge: written into new documents, and filled in
//! existing files.

mod common;

use common::{Package, problems, render};
use hieratic::{Files, Limits, Options};

const LETTER: &str = r#"{"hieratic": 1, "content": [
    ["Dear ", {"type": "field", "name": "merge", "column": "Title", "before": "Dr. ", "after": " "},
     {"type": "field", "name": "merge", "column": "Last Name", "bold": true}, "!"]]}"#;

fn fill(file: &[u8], data: &str) -> Result<Package, String> {
    let mut files = Files::new();
    files.insert("f.docx", file.to_vec());
    let options = Options {
        files,
        ..Options::default()
    };
    let json = format!(
        r#"{{"hieratic": 1, "edit": "f.docx", "data": {data}, "changes": [{{"fill": true}}]}}"#
    );
    let made = hieratic::render(json.as_bytes(), &options).map_err(|e| {
        let all: Vec<String> = e.problems().iter().map(ToString::to_string).collect();
        all.join("\n")
    })?;
    let p = Package::open(&made);
    p.assert_sound();
    Ok(p)
}

fn made(json: &str) -> Vec<u8> {
    hieratic::render(json.as_bytes(), &Options::default()).unwrap()
}

/// A file with one paragraph of raw runs.
fn raw(runs: &str) -> Vec<u8> {
    common::in_part(
        &made(r#"{"hieratic": 1, "content": ["HERE"]}"#),
        "word/document.xml",
        |text| {
            let at = text.find("HERE").unwrap();
            let from = text[..at].rfind("<w:r>").unwrap();
            let to = at + text[at..].find("</w:r>").unwrap() + 6;
            format!("{}{runs}{}", &text[..from], &text[to..])
        },
    )
}

#[test]
fn fields_are_written_as_word_reads_them() {
    let p = render(LETTER);
    let codes: Vec<String> = p
        .document()
        .descendants("w:instrText")
        .iter()
        .map(|t| t.text().trim().to_owned())
        .collect();
    assert_eq!(
        codes,
        [
            r#"MERGEFIELD "Title" \b "Dr. " \f " ""#,
            r#"MERGEFIELD "Last Name""#
        ]
    );
    for (field, says) in [
        (r#""name": "merge""#, "which column"),
        (
            r#""name": "title", "column": "x""#,
            "only the field \"merge\"",
        ),
        (
            r#""name": "merge", "column": "a\" \\* Upper""#,
            "without quotes",
        ),
        (r#""name": "merge", "column": " ""#, "1 to 200"),
    ] {
        let found = problems(&format!(
            r#"{{"hieratic": 1, "content": [[{{"type": "field", {field}}}]]}}"#
        ));
        assert!(found.len() == 1 && found[0].contains(says), "{found:?}");
    }
}

#[test]
fn fields_of_a_file_are_filled() {
    let file = made(LETTER);
    let shown = hieratic::inspect(&file, &Limits::default()).unwrap();
    assert_eq!(
        shown["merge_fields"],
        serde_json::json!(["Title", "Last Name"])
    );
    let p = fill(&file, r#"{"title": "Miles", "Last_Name": "A & B"}"#).unwrap();
    assert_eq!(p.paragraphs(), ["Dear Dr. Miles A & B!"]);
    assert!(p.document().descendants("w:fldChar").is_empty());
    assert_eq!(p.document().descendants("w:b").len(), 1);
    let p = fill(&file, r#"{"title": "", "Last_Name": "X"}"#).unwrap();
    assert_eq!(p.paragraphs(), ["Dear X!"]);
    let e = fill(&file, r#"{"title": "x"}"#).err().unwrap();
    assert!(
        e.contains("no value for the mail merge field \"Last Name\""),
        "{e}"
    );
    let e = fill(&file, r#"{"other": "x"}"#).err().unwrap();
    assert!(
        e.contains("\"Title\"") && e.contains("\"Last Name\""),
        "{e}"
    );
}

#[test]
fn placeholders_leave_fields_for_word_where_the_data_does_not_know_them() {
    let file = made(&LETTER.replace("\"!\"", "\"{{ sign }}\""));
    let p = fill(&file, r#"{"sign": "?"}"#).unwrap();
    assert_eq!(p.document().descendants("w:instrText").len(), 2);
}

#[test]
fn fields_in_every_form_are_found() {
    let simple = raw(
        r#"<w:fldSimple w:instr=" MERGEFIELD  name \* MERGEFORMAT "><w:r><w:rPr><w:i/></w:rPr><w:t>«name»</w:t></w:r></w:fldSimple>"#,
    );
    // All in one run, with the code in pieces.
    let single = raw(
        r#"<w:r><w:fldChar w:fldCharType="begin"/><w:instrText> MERGE</w:instrText><w:instrText>FIELD name </w:instrText><w:fldChar w:fldCharType="separate"/><w:t>x</w:t><w:fldChar w:fldCharType="end"/></w:r>"#,
    );
    for (file, slanted) in [(simple, 1), (single, 0)] {
        let p = fill(&file, r#"{"name": "Ada"}"#).unwrap();
        assert_eq!(p.paragraphs(), ["Ada"]);
        assert_eq!(p.document().descendants("w:i").len(), slanted);
    }
    let run = |code: &str| {
        format!(
            r#"<w:r><w:fldChar w:fldCharType="begin"/></w:r>{code}<w:r><w:fldChar w:fldCharType="end"/></w:r>"#
        )
    };
    let code = |text: &str| format!("<w:r><w:instrText>{text}</w:instrText></w:r>");
    let name = run(&code(" MERGEFIELD name "));
    for (runs, says) in [
        (
            run(&format!(
                "{}{name}{}",
                code(" IF "),
                code(" = \"x\" \"a\" \"b\" ")
            )),
            "inside the field \"IF\"",
        ),
        (
            format!("{name}{}", run(&code(" NEXT "))),
            "mail merge field NEXT",
        ),
        (run(&code(" MERGEFIELD name \\* Upper ")), "\\* Upper"),
        (
            format!(
                r#"<w:r><w:fldChar w:fldCharType="begin"/></w:r>{}<w:hyperlink w:anchor="a"><w:r><w:fldChar w:fldCharType="end"/></w:r></w:hyperlink>{name}"#,
                code(" MERGEFIELD name ")
            ),
            "",
        ),
    ] {
        let e = fill(&raw(&runs), r#"{"name": "Ada"}"#)
            .err()
            .unwrap_or_else(|| panic!("{says}"));
        assert!(e.contains(says), "{e}");
    }
}
