//! The old form fields of Word: looked at and filled in.

mod common;

use common::raw::{Raw, p};
use common::{Package, text_of};
use hieratic::{Files, Limits, Options};

fn field(code: &str, about: &str, result: &str) -> String {
    format!(
        r#"<w:r><w:rPr><w:b/></w:rPr><w:fldChar w:fldCharType="begin"><w:ffData>{about}</w:ffData></w:fldChar></w:r><w:r><w:instrText xml:space="preserve"> {code} </w:instrText></w:r><w:r><w:fldChar w:fldCharType="separate"/></w:r>{result}<w:r><w:fldChar w:fldCharType="end"/></w:r>"#
    )
}

fn named(name: &str, rest: &str) -> String {
    format!(r#"<w:name w:val="{name}"/><w:enabled/><w:calcOnExit w:val="0"/>{rest}"#)
}

const BLANK: &str = r#"<w:r><w:rPr><w:b/><w:noProof/></w:rPr><w:t>     </w:t></w:r>"#;

fn form() -> Vec<u8> {
    let text = field(
        "FORMTEXT",
        &named(
            "Name",
            r#"<w:textInput><w:maxLength w:val="12"/></w:textInput>"#,
        ),
        BLANK,
    );
    // All in one run, as some programs write it.
    let one_run = r#"<w:r><w:rPr><w:i/></w:rPr><w:fldChar w:fldCharType="begin"><w:ffData><w:name w:val="Town"/><w:enabled/><w:calcOnExit w:val="0"/><w:textInput/></w:ffData></w:fldChar><w:instrText xml:space="preserve"> FORMTEXT </w:instrText><w:fldChar w:fldCharType="separate"/><w:t>Kiel</w:t><w:fldChar w:fldCharType="end"/></w:r>"#;
    let check = field(
        "FORMCHECKBOX",
        &named(
            "Mail",
            r#"<w:checkBox><w:sizeAuto/><w:default w:val="1"/></w:checkBox>"#,
        ),
        "",
    );
    let list = field(
        "FORMDROPDOWN",
        &named(
            "Plan",
            r#"<w:ddList><w:listEntry w:val="Basic"/><w:listEntry w:val="Premium"/></w:ddList>"#,
        ),
        "",
    );
    let shut = field(
        "FORMTEXT",
        r#"<w:name w:val="Sum"/><w:enabled w:val="0"/><w:calcOnExit w:val="0"/><w:textInput/>"#,
        BLANK,
    );
    let mut raw = Raw::new(&format!(
        r#"<w:p><w:r><w:t xml:space="preserve">Name: </w:t></w:r><w:bookmarkStart w:id="1" w:name="Name"/>{text}<w:bookmarkEnd w:id="1"/></w:p><w:p>{one_run}</w:p><w:p>{check}{list}</w:p><w:p>{shut}</w:p>{}"#,
        p("End")
    ))
    .link("rId1", "styles", "styles.xml", false)
    .part(
        "word/styles.xml",
        r#"<w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"/>"#,
    );
    raw.types = r#"<Override PartName="/word/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml"/>"#.into();
    raw.file()
}

fn try_edit(file: &[u8], rest: &str) -> Result<Vec<u8>, Vec<String>> {
    let mut files = Files::new();
    files.insert("f.docx", file.to_vec());
    let options = Options {
        files,
        ..Options::default()
    };
    let json = format!(r#"{{"hieratic": 1, "edit": "f.docx", {rest}}}"#);
    hieratic::render(json.as_bytes(), &options)
        .map_err(|e| e.problems().iter().map(ToString::to_string).collect())
}

fn controls(file: &[u8]) -> Vec<serde_json::Value> {
    let found = hieratic::inspect(file, &Limits::default()).unwrap();
    found["controls"].as_array().unwrap().clone()
}

#[test]
fn form_fields_are_found_and_filled_in() {
    let file = form();
    let before = controls(&file);
    let names: Vec<&str> = before
        .iter()
        .map(|c| c["control"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["Name", "Town", "Mail", "Plan", "Sum"]);
    assert_eq!(before[0]["empty"], true);
    assert_eq!(before[1]["text"], "Kiel");
    assert_eq!(before[2]["checked"], true);
    assert_eq!(before[3]["text"], "Basic");
    assert_eq!(before[3]["choices"][1], "Premium");
    assert_eq!(before[4]["locked"], true);

    let new = try_edit(
        &file,
        r#""changes": [{"control": "Name", "text": "Ada"}, {"control": "Town", "text": "Bergen"},
          {"control": "Mail", "checked": false}, {"control": "Plan", "text": "Premium"}]"#,
    )
    .unwrap();
    let p = Package::open(&new);
    p.assert_sound();
    let after = controls(&new);
    assert_eq!(after[0]["text"], "Ada");
    assert_eq!(after[1]["text"], "Bergen");
    assert_eq!(after[2]["checked"], false);
    assert_eq!(after[3]["text"], "Premium");
    let document = p.document();
    let runs = document.descendants("w:r");
    let ada = runs.iter().find(|r| text_of(r) == "Ada").unwrap();
    assert!(ada.child("w:rPr").unwrap().child("w:b").is_some());
    let town = runs.iter().find(|r| text_of(r) == "Bergen").unwrap();
    assert!(town.child("w:rPr").unwrap().child("w:i").is_some());

    // Emptied again, it can still be found and filled in.
    let empty = try_edit(&new, r#""changes": [{"control": "Name", "text": ""}]"#).unwrap();
    assert_eq!(controls(&empty)[0]["empty"], true);
    let again = try_edit(&empty, r#""changes": [{"control": "Name", "text": "Bo"}]"#).unwrap();
    assert_eq!(controls(&again)[0]["text"], "Bo");
}

#[test]
fn form_fields_can_be_tracked() {
    let file = form();
    let tracked = try_edit(
        &file,
        r#""track_changes": true, "changes": [{"control": "Name", "text": "Ada"}, {"control": "Mail", "checked": false}]"#,
    )
    .unwrap();
    Package::open(&tracked).assert_sound();
    let rejected = try_edit(&tracked, r#""changes": [{"reject": true}]"#).unwrap();
    assert_eq!(controls(&rejected), controls(&file));
    let accepted = try_edit(&tracked, r#""changes": [{"accept": true}]"#).unwrap();
    let after = controls(&accepted);
    assert_eq!(after[0]["text"], "Ada");
    assert_eq!(after[2]["checked"], false);
}

#[test]
fn mistakes_in_form_fields_are_told() {
    let file = form();
    for (changes, piece) in [
        (
            r#"{"control": "Name", "text": "A very long name"}"#,
            "at most 12",
        ),
        (r#"{"control": "Name", "checked": true}"#, "is no checkbox"),
        (r#"{"control": "Mail", "text": "x"}"#, "is a checkbox"),
        (r#"{"control": "Plan", "text": "Gold"}"#, "no choice"),
        (
            r#"{"control": "Sum", "text": "1"}"#,
            "not open for filling in",
        ),
        (r#"{"control": "Nobody", "text": "1"}"#, "\"Town\""),
        (r#"{"control": "Name", "content": ["x"]}"#, "old form field"),
    ] {
        let found = try_edit(&file, &format!(r#""changes": [{changes}]"#)).expect_err(piece);
        assert!(found.len() == 1 && found[0].contains(piece), "{found:?}");
    }
}
