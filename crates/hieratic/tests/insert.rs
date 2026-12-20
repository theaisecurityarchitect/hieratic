//! New content in an existing Word file, written as in a new document.

mod common;

use common::{Package, text_of};
use hieratic::xml::Element;
use hieratic::zip::{ZipLimits, ZipWriter, read};
use hieratic::{Files, Options};

const PNG: &[u8] = include_bytes!("../../../examples/assets/logo.png");

const BASE: &str = r##"{"hieratic": 1, "lang": "en-GB",
  "page": {"width": "200mm", "margin": {"left": "20mm", "right": "20mm"}},
  "styles": {"Boxed": {"fill": "#eef5f7"}},
  "content": [
    {"type": "heading", "text": "Old heading"},
    ["See ", {"type": "ref", "to": "old"}, {"type": "footnote", "content": "Old note."}, "."],
    {"type": "paragraph", "label": "spot", "text": "PLACE"},
    {"type": "figure", "kind": "table", "label": "old", "caption": "Old table",
     "content": {"type": "table", "rows": [["1", "2"]]}},
    ["A ", {"type": "comment", "author": "O", "text": "word", "comment": "old comment"}, "."],
    [{"type": "control", "kind": "text", "tag": "inline", "value": "x"}],
    "Last."]}"##;

fn base() -> Vec<u8> {
    hieratic::render(BASE.as_bytes(), &Options::default()).unwrap_or_else(|e| panic!("{e}"))
}

fn in_part(archive: &[u8], part: &str, change: impl Fn(&str) -> String) -> Vec<u8> {
    let mut zip = ZipWriter::new();
    for entry in read(archive, ZipLimits::default()).unwrap() {
        let data = if entry.name == part {
            let text = String::from_utf8(entry.data).unwrap();
            let new = change(&text);
            assert_ne!(new, text, "{part} was not changed");
            new.into_bytes()
        } else {
            entry.data
        };
        zip.add(&entry.name, &data).unwrap();
    }
    zip.finish().unwrap()
}

fn try_bytes(file: Vec<u8>, rest: &str) -> Result<Vec<u8>, Vec<String>> {
    let mut files = Files::new();
    files.insert("f.docx", file);
    files.insert("logo.png", PNG.to_vec());
    let options = Options {
        files,
        ..Options::default()
    };
    let json = format!(r#"{{"hieratic": 1, "edit": "f.docx", {rest}}}"#);
    hieratic::render(json.as_bytes(), &options)
        .map_err(|e| e.problems().iter().map(ToString::to_string).collect())
}

fn edit(file: Vec<u8>, rest: &str) -> Package {
    let p = Package::open(&try_bytes(file, rest).unwrap_or_else(|e| panic!("{e:?}")));
    p.assert_sound();
    for (name, data) in &p.parts {
        assert!(!data.contains(&1u8) || name.ends_with(".png") || name.ends_with(".xlsx"));
        assert!(!data.windows(7).any(|w| w == b"w:piece"), "{name}");
    }
    p
}

fn one_problem(file: Vec<u8>, changes: &str, piece: &str) {
    let found = try_bytes(file, &format!(r#""changes": [{changes}]"#)).expect_err(piece);
    assert!(
        found.len() == 1 && found[0].contains(piece),
        "expected only \"{piece}\" in {found:?}"
    );
}

/// The blocks of the text: the text of paragraphs, "#" for tables.
fn blocks(p: &Package) -> Vec<String> {
    let document = p.document();
    document
        .child("w:body")
        .unwrap()
        .elements()
        .filter_map(|e| match e.name.as_str() {
            "w:p" => Some(text_of(e)),
            "w:tbl" => Some("#".into()),
            _ => None,
        })
        .collect()
}

fn ids(root: &Element, name: &str, key: &str) -> Vec<String> {
    root.descendants(name)
        .iter()
        .filter_map(|e| e.attr(key).map(str::to_owned))
        .collect()
}

#[test]
fn everything_comes_along() {
    let p = edit(
        base(),
        r##""styles": {
            "Steps": {"kind": "list", "levels": [{"numbering": "1.", "bold": true}]},
            "Fig": {"kind": "table", "table": {"header": {"fill": "accent1"}}},
            "Warn": {"extends": "Boxed", "color": "red"}},
          "changes": [{"after": 1, "content": [
            {"type": "heading", "level": 2, "text": "New heading", "label": "spot"},
            ["Note", {"type": "footnote", "content": [["With ", {"type": "link", "to": "https://example.org", "text": "link"}]]},
             ", see ", {"type": "ref", "to": "new"}, " and ", {"type": "ref", "to": "spot"}, ", ",
             {"type": "comment", "author": "N", "text": "this", "comment": "new", "replies": [{"author": "B", "comment": "yes"}]}],
            {"type": "enum", "style": "Steps", "items": ["one", "two"]},
            {"type": "figure", "kind": "table", "label": "new", "caption": "New table",
             "content": {"type": "table", "style": "Fig", "header": [["n"]], "rows": [["1"]]}},
            {"type": "image", "src": "logo.png", "width": "30mm"},
            {"type": "image", "src": "logo.png", "width": "20mm"},
            {"type": "chart", "kind": "column", "categories": ["a"], "series": [{"name": "S", "values": [3]}]},
            {"type": "paragraph", "style": "Warn", "text": "Careful"}]}]"##,
    );
    let document = p.document();
    // Styles: the new ones are there, those of the file are there once.
    let styles = p.xml("word/styles.xml");
    let names = ids(&styles, "w:name", "w:val");
    for name in ["Steps", "Fig", "Warn", "Boxed", "Normal", "heading 2"] {
        assert_eq!(
            names
                .iter()
                .filter(|n| n.eq_ignore_ascii_case(name))
                .count(),
            1,
            "{name} in {names:?}"
        );
    }
    let defaults: Vec<_> = styles
        .elements()
        .filter(|s| s.attr("w:default").is_some() && s.attr("w:type") == Some("paragraph"))
        .collect();
    assert_eq!(defaults.len(), 1);
    // Notes and comments stand behind the old ones.
    let notes = p.xml("word/footnotes.xml");
    let refs = ids(&document, "w:footnoteReference", "w:id");
    let note = |id: &str| {
        text_of(
            notes
                .elements()
                .find(|n| n.attr("w:id") == Some(id))
                .unwrap(),
        )
    };
    assert_eq!(note(&refs[0]).trim(), "With link");
    assert_eq!(note(&refs[1]).trim(), "Old note.");
    let comments = p.xml("word/comments.xml");
    let refs = ids(&document, "w:commentReference", "w:id");
    assert_eq!(refs.len(), 3);
    let comment = |id: &str| {
        text_of(
            comments
                .elements()
                .find(|n| n.attr("w:id") == Some(id))
                .unwrap(),
        )
    };
    assert_eq!(
        refs.iter().map(|r| comment(r)).collect::<Vec<_>>(),
        ["new", "yes", "old comment"]
    );
    let threads = p.xml("word/commentsExtended.xml");
    let paragraphs = ids(&comments, "w:p", "w14:paraId");
    for id in ids(&threads, "w15:commentEx", "w15:paraId") {
        assert!(paragraphs.contains(&id));
    }
    // The label is in the file already: the new bookmark has another
    // name, also where it is referred to.
    let marks = ids(&document, "w:bookmarkStart", "w:name");
    assert!(marks.contains(&"spot".to_owned()) && marks.contains(&"spot_2".to_owned()));
    let code: String = document
        .descendants("w:instrText")
        .iter()
        .map(|e| e.text())
        .collect();
    assert!(code.contains("REF spot_2 "), "{code}");
    // Numbers are used once.
    for (name, key) in [("w:bookmarkStart", "w:id"), ("wp:docPr", "id")] {
        let mut all = ids(&document, name, key);
        let count = all.len();
        all.sort();
        all.dedup();
        assert_eq!(all.len(), count, "{name}");
    }
    // Captions are counted through, and the old reference is looked at
    // again by Word.
    let all = blocks(&p);
    let at = |text: &str| {
        all.iter()
            .position(|b| b == text)
            .unwrap_or_else(|| panic!("{text} in {all:?}"))
    };
    assert!(at("Table 1: New table") < at("Table 2: Old table"));
    // One picture is stored once.
    let pictures = p.parts.keys().filter(|n| n.ends_with(".png")).count();
    assert_eq!(pictures, 1);
    assert!(p.parts.keys().any(|n| n.ends_with(".xlsx")));
}

#[test]
fn content_goes_where_it_is_told() {
    let p = edit(
        base(),
        r#""changes": [
            {"after": 0, "content": "start"},
            {"after": 2, "content": ["a", "b"]}, {"after": 2, "add": ["c"]}, {"after": 2, "content": "d"},
            {"block": 1, "content": {"type": "heading", "text": "Other heading"}},
            {"bookmark": "spot", "content": [{"type": "table", "rows": [["t"]]}, {"type": "table", "rows": [["u"]]}]},
            {"content": {"type": "table", "rows": [["end"]]}},
            {"replace": {"Other": "Another"}}]"#,
    );
    assert_eq!(
        blocks(&p),
        [
            "start",
            "Another heading",
            "See Table 1.",
            "a",
            "b",
            "c",
            "d",
            "#",
            "",
            "#",
            "",
            "Table 1: Old table",
            "#",
            "A word.",
            "x",
            "Last.",
            "#",
            ""
        ]
    );
    // The bookmark stays around what is new.
    let document = p.document();
    let body: Vec<&Element> = document.child("w:body").unwrap().elements().collect();
    let start = body
        .iter()
        .position(|e| e.attr("w:name") == Some("spot"))
        .unwrap();
    let end = body
        .iter()
        .position(|e| e.name == "w:bookmarkEnd" && e.attr("w:id") == body[start].attr("w:id"))
        .unwrap();
    assert_eq!(body[start + 1].name, "w:tbl");
    assert!(end > start + 2);
    // Tables are as wide as the page of the file: 200 mm less 40 mm.
    let width: i32 = document.descendants("w:tblW")[0]
        .attr("w:w")
        .unwrap()
        .parse()
        .unwrap();
    assert!((width - 9071).abs() < 3, "{width}");
    // The same place can be filled again.
    let mut zip = ZipWriter::new();
    for (name, data) in &p.parts {
        zip.add(name, data).unwrap();
    }
    let again = edit(
        zip.finish().unwrap(),
        r#""changes": [{"bookmark": "spot", "content": "just text"}]"#,
    );
    let all = blocks(&again);
    assert_eq!(all[6..9], ["d", "just text", "Table 1: Old table"]);
}

#[test]
fn a_content_control_takes_content() {
    let file = in_part(&base(), "word/document.xml", |t| {
        let at = t.find("PLACE").unwrap();
        let start = t[..at].rfind("<w:p>").or(t[..at].rfind("<w:p ")).unwrap();
        let end = at + t[at..].find("</w:p>").unwrap() + 6;
        format!(
            r#"{}<w:sdt><w:sdtPr><w:tag w:val="slot"/><w:id w:val="77"/><w:showingPlcHdr/></w:sdtPr><w:sdtContent>{}</w:sdtContent></w:sdt>{}"#,
            &t[..start],
            "<w:p><w:r><w:t>Click here</w:t></w:r></w:p>",
            &t[end..]
        )
    });
    let p = edit(
        file.clone(),
        r#""changes": [{"control": "slot", "content": ["one", {"type": "table", "rows": [["t"]]}]}]"#,
    );
    let document = p.document();
    let slot = document
        .descendants("w:sdt")
        .into_iter()
        .find(|s| !s.descendants("w:tbl").is_empty())
        .unwrap();
    assert!(slot.descendants("w:showingPlcHdr").is_empty());
    assert!(!text_of(slot).contains("Click"));
    one_problem(
        file,
        r#"{"control": "inline", "content": "x"}"#,
        "does not stand around paragraphs",
    );
}

#[test]
fn a_file_without_lists_and_notes_gets_them() {
    let bare = hieratic::render(
        br#"{"hieratic": 1, "content": ["only text"]}"#,
        &Options::default(),
    )
    .unwrap();
    let p = edit(
        bare,
        r#""data": {"rows": [["a", 1], ["b", 2]]}, "changes": [{"content": [
            {"type": "each", "in": "rows", "as": "r", "content": ["{{ r.0 }}"]},
            {"type": "list", "items": ["x", {"type": "endnote", "content": "end"}]},
            [{"type": "comment", "author": "A", "text": "t", "comment": "c"}]]}]"#,
    );
    for part in [
        "word/numbering.xml",
        "word/endnotes.xml",
        "word/comments.xml",
    ] {
        assert!(p.parts.contains_key(part), "{part}");
    }
    assert_eq!(blocks(&p)[..4], ["only text", "a", "b", "x"]);
}

#[test]
fn a_template_that_is_changed_becomes_a_document() {
    let file = in_part(&base(), "[Content_Types].xml", |t| {
        t.replace("document.main+xml", "template.main+xml")
    });
    let p = edit(file, r#""changes": [{"replace": {"Last": "The last"}}]"#);
    let types = String::from_utf8(p.parts["[Content_Types].xml"].clone()).unwrap();
    assert!(types.contains("document.main+xml") && !types.contains("template.main+xml"));
}

#[test]
fn mistakes_are_told() {
    for (change, piece) in [
        (r#"{"after": 99, "content": "x"}"#, "there is no block 99"),
        (
            r#"{"after": 1, "content": "x", "add": ["y"]}"#,
            "does not go with",
        ),
        (
            r#"{"block": 1, "content": "x", "remove": true}"#,
            "does not go with \"content\"",
        ),
        (r#"{"block": 1, "content": null}"#, "missing"),
        (
            r#"{"in": "header 1", "content": {"type": "toc"}}"#,
            "header",
        ),
        (
            r#"{"table": 1, "row": 1, "cell": 1, "content": [{"type": "section", "content": "x"}]}"#,
            "section",
        ),
        (
            r#"{"content": {"type": "section", "page": {"two_sided": true}, "content": "x"}}"#,
            "mirror each other",
        ),
        (
            r#"{"content": [[{"type": "field", "name": "property", "property": "none"}]]}"#,
            "the file has no property",
        ),
        (
            r#"{"content": [[{"type": "cite", "to": "k"}]]}"#,
            "citation",
        ),
        (
            r#"{"content": [[{"type": "ref", "to": "nowhere"}]]}"#,
            "nowhere",
        ),
        (
            r#"{"content": {"type": "paragraph", "style": "Boxy", "text": "x"}}"#,
            "Boxed",
        ),
        (
            r#"{"bookmark": "gone", "content": "x"}"#,
            "it has: \"spot\"",
        ),
        (
            r#"{"bookmark": "old", "content": "x"}"#,
            "a part of a paragraph",
        ),
        (
            r#"{"control": "gone", "content": "x"}"#,
            "no content control",
        ),
        (r#"{"table": 1, "content": "x"}"#, "goes into one cell"),
    ] {
        one_problem(base(), change, piece);
    }
    let found = try_bytes(
        base(),
        r#""styles": {"Boxed": {"bold": true}}, "changes": [{"content": "x"}]"#,
    )
    .unwrap_err();
    assert!(
        found[0].contains("the file has the style \"Boxed\" already"),
        "{found:?}"
    );
    // Styles go with content only.
    let found = try_bytes(
        base(),
        r#""styles": {"B": {"bold": true}}, "changes": [{"fill": true}]"#,
    )
    .unwrap_err();
    assert!(found[0].starts_with("/styles"), "{found:?}");
    // The name of a file that is no Word file.
    let found = try_bytes(b"nothing".to_vec(), r#""changes": [{"content": "x"}]"#).unwrap_err();
    assert!(
        found.len() == 1 && found[0].starts_with("/edit"),
        "{found:?}"
    );
}
