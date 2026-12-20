//! The findings of the twelfth review.

mod common;

use common::Package;
use hieratic::xml::Element;
use hieratic::{Files, Limits, Options};

fn made(json: &str) -> Vec<u8> {
    let bytes =
        hieratic::render(json.as_bytes(), &Options::default()).unwrap_or_else(|e| panic!("{e}"));
    Package::open(&bytes).assert_sound();
    bytes
}

fn try_edit(file: &[u8], rest: &str) -> Result<Vec<u8>, String> {
    let mut files = Files::new();
    files.insert("f.docx", file.to_vec());
    let options = Options {
        files,
        ..Options::default()
    };
    let json = format!(r#"{{"hieratic": 1, "edit": "f.docx", {rest}}}"#);
    hieratic::render(json.as_bytes(), &options).map_err(|e| e.to_string())
}

#[track_caller]
fn edit(file: &[u8], rest: &str) -> Package {
    let bytes = try_edit(file, rest).unwrap_or_else(|e| panic!("{e}"));
    let p = Package::open(&bytes);
    p.assert_sound();
    p
}

fn troubles(json: &str) -> String {
    hieratic::check(json.as_bytes(), &Limits::default())
        .iter()
        .map(|e| format!("{e}\n"))
        .collect()
}

fn store(p: &Package) -> String {
    let store = p.parts.iter().find(|(n, d)| {
        n.starts_with("customXml/item") && d.windows(18).any(|w| w == b"urn:hieratic:form\"")
    });
    String::from_utf8(store.expect("the data").1.clone()).unwrap()
}

/// 1.
#[test]
fn rows_in_controls_are_filled() {
    let file = made(
        r#"{"hieratic": 1, "content": [{"type": "table", "repeat_rows": true, "header": [["H"]],
          "rows": [["{{ who }}"], ["{{#each items as it}}{{ it.n }}{{/each}}"], ["{{#if no}}gone{{/if}}x"]]}]}"#,
    );
    let data = r#""changes": [{"fill": true}], "data": {"who": "Ann", "no": false, "items": [{"n": "a"}, {"n": "b"}]}"#;
    let text = edit(&file, data).text();
    assert_eq!(text.trim_end(), "H\nAnn\nab\nx");
    // Whole rows are repeated, and left out, in their control.
    let file = made(
        r#"{"hieratic": 1, "content": [{"type": "table", "repeat_rows": true, "header": [["H", "I"]],
          "rows": [["{{#each items as it}}{{ it.n }}", "q{{/each}}"]]}]}"#,
    );
    let p = edit(&file, data);
    assert_eq!(p.text().trim_end(), "H\nI\na\nq\nb\nq");
    let p = edit(
        &file,
        r#""changes": [{"fill": true}], "data": {"items": []}"#,
    );
    assert_eq!(p.text().trim_end(), "H\nI");
    assert!(p.document().descendants("w:sdt").is_empty());
    let wrong = made(
        r#"{"hieratic": 1, "content": [{"type": "table", "repeat_rows": true, "rows": [["{{ nosuch"]]}]}"#,
    );
    assert!(try_edit(&wrong, data).is_err());
}

const BOUND: &str = r#"{"hieratic": 1, "page": {"header": [[{"type": "control", "bind": "name"}]]}, "content": [
  ["For ", {"type": "control", "tag": "n", "bind": "name", "value": "{{ who }} Ada"}],
  [{"type": "control", "tag": "c", "kind": "choice", "bind": "plan", "value": "p1", "options": [{"text": "Basic", "value": "p1"}, {"text": "Premium", "value": "p2"}]}],
  [{"type": "control", "tag": "k", "kind": "checkbox", "bind": "ok", "checked": false}],
  [{"type": "control", "tag": "d", "kind": "date", "bind": "day", "value": "2026-01-31"}],
  {"type": "table", "repeat_rows": {"bind": "rows"}, "rows": [[[{"type": "control", "bind": "n", "value": "Sweden"}]], [[{"type": "control", "bind": "n", "value": "Hungary"}]]]}]}"#;

/// 2.
#[test]
fn a_stored_value_follows_the_text() {
    let file = made(BOUND);
    let p = edit(
        &file,
        r#""changes": [{"fill": true}, {"replace": {"Ada": "Lovelace", "Sweden": "Norway"}},
          {"control": "c", "text": "Premium"}, {"control": "k", "checked": true}], "data": {"who": "Miss"}"#,
    );
    let data = store(&p);
    for piece in [
        "<name>Miss Lovelace</name>",
        "<plan>p2</plan>",
        "<ok>true</ok>",
        "<n>Norway</n>",
        "<n>Hungary</n>",
        "<day>2026-01-31</day>",
    ] {
        assert!(data.contains(piece), "{piece} in {data}");
    }
    // Every place with the same value shows it.
    let header = p.xml("word/header1.xml");
    let shown: String = header.descendants("w:t").iter().map(|t| t.text()).collect();
    assert_eq!(shown, "Miss Lovelace");
    assert_eq!(p.document().descendants("w:dataBinding").len(), 5);
    assert_eq!(p.document().descendants("w15:dataBinding").len(), 1);
    // One place changed is enough for all of them.
    let p = edit(&file, r#""changes": [{"control": "n", "text": "Eve"}]"#);
    assert!(store(&p).contains("<name>Eve</name>"));
    let header = p.xml("word/header1.xml");
    assert_eq!(header.descendants("w:t")[0].text(), "Eve");
    // A date cannot be read back from its words: it goes on as a text.
    let p = edit(&file, r#""changes": [{"control": "d", "text": "soon"}]"#);
    assert!(store(&p).contains("<day>2026-01-31</day>"));
    let document = p.document();
    let free = document
        .descendants("w:sdtPr")
        .into_iter()
        .find(|pr| {
            pr.child("w:tag")
                .is_some_and(|t| t.attr("w:val") == Some("d"))
        })
        .unwrap();
    assert!(free.child("w:dataBinding").is_none());
    // Tracked changes that are taken back take the value back.
    let tracked = try_edit(
        &file,
        r#""track_changes": true, "changes": [{"replace": {"Ada": "Eve"}}]"#,
    )
    .unwrap();
    assert!(store(&Package::open(&tracked)).contains("Eve</name>"));
    let back = edit(&tracked, r#""changes": [{"reject": true}]"#);
    assert!(store(&back).contains("Ada</name>"));
}

/// 2.
#[test]
fn a_title_in_the_properties_of_the_file_is_changed_with_its_control() {
    let file = made(
        r#"{"hieratic": 1, "info": {"title": "Old title"}, "content": [[{"type": "control", "tag": "t", "value": "Old title"}]]}"#,
    );
    let mut zip = hieratic::zip::ZipWriter::new();
    for entry in hieratic::zip::read(&file, hieratic::zip::ZipLimits::default()).unwrap() {
        let mut data = entry.data;
        if entry.name == "word/document.xml" {
            let binding = r#"<w:dataBinding w:prefixMappings="xmlns:ns0='http://purl.org/dc/elements/1.1/' xmlns:ns1='http://schemas.openxmlformats.org/package/2006/metadata/core-properties' " w:xpath="/ns1:coreProperties[1]/ns0:title[1]" w:storeItemID="{6C3C8BC8-F283-45AE-878A-BAB7291924A1}"/><w:text/>"#;
            let text = String::from_utf8(data).unwrap();
            assert!(text.contains("<w:text/>"));
            data = text.replace("<w:text/>", binding).into_bytes();
        }
        zip.add(&entry.name, &data).unwrap();
    }
    let file = zip.finish().unwrap();
    let p = edit(&file, r#""changes": [{"replace": {"Old": "New"}}]"#);
    let core = String::from_utf8(p.parts["docProps/core.xml"].clone()).unwrap();
    assert!(core.contains("New title"), "{core}");
}

/// 2.
#[test]
fn what_is_locked_is_not_exchanged() {
    let file = made(
        r#"{"hieratic": 1, "content": [
          ["free word ", {"type": "control", "lock": "content", "value": "locked word"}],
          {"type": "control", "lock": "content", "content": ["block word"]},
          {"type": "control", "lock": "text", "content": [["fixed word ", {"type": "control", "value": "inner word"}]]}]}"#,
    );
    let p = edit(&file, r#""changes": [{"replace": {"word": "term"}}]"#);
    assert_eq!(
        p.text(),
        "free term locked word\nblock word\nfixed word inner term"
    );
    let found = try_edit(&file, r#""changes": [{"replace": {"block": "x"}}]"#).unwrap_err();
    assert!(found.contains("locked is left alone"), "{found}");
}

/// The number a list counts by, for every numbered paragraph.
fn shapes(p: &Package) -> Vec<String> {
    let numbering = p.xml("word/numbering.xml");
    p.document()
        .descendants("w:numId")
        .iter()
        .map(|n| {
            let id = n.attr("w:val");
            let num = numbering
                .elements()
                .find(|e| e.name == "w:num" && e.attr("w:numId") == id)
                .unwrap();
            let shape = num.child("w:abstractNumId").unwrap();
            shape.attr("w:val").unwrap().to_owned()
        })
        .collect()
}

/// 3.
#[test]
fn a_list_in_a_cell_does_not_move_the_list_around_it() {
    let list = r#"{"type": "enum", "items": ["x", "y"]}"#;
    let p = Package::open(&made(&format!(
        r#"{{"hieratic": 1, "content": [{{"type": "enum", "items": ["A", ["B", {{"type": "table", "rows": [[{list}], [{list}]]}}], "C"]}}, {list}]}}"#
    )));
    let shapes = shapes(&p);
    let (outer, inner) = (&shapes[0], &shapes[2]);
    assert_ne!(outer, inner);
    let wanted = [
        outer, outer, inner, inner, inner, inner, outer, outer, outer,
    ];
    assert_eq!(shapes.iter().collect::<Vec<_>>(), wanted);
}

/// 4 and 5.
#[test]
fn a_row_that_is_gone_is_not_part_of_the_document() {
    let p = Package::open(&made(
        r#"{"hieratic": 1, "content": [{"type": "toc"}, {"type": "table", "rows": [{"cells": [{"type": "heading", "text": "Gone"}], "change": "deleted"},
          {"cells": [{"type": "heading", "text": "Come"}], "change": "inserted"}]}]}"#,
    ));
    let toc = p.paragraphs().into_iter().next().unwrap();
    assert!(toc.contains("Come"), "{toc}");
    assert!(!p.paragraphs().iter().take(2).any(|t| t.contains("Gone")));
    let row = |cell: &str, kind: &str| {
        troubles(&format!(
            r#"{{"hieratic": 1, "content": [{{"type": "table", "rows": [["a"], {{"cells": [{cell}], "change": "{kind}"}}]}}]}}"#
        ))
    };
    for (cell, kind, piece) in [
        (
            r#"[["x", {"type": "footnote", "content": "n"}]]"#,
            "deleted",
            "cannot hold the element \"footnote\"",
        ),
        (
            r#"{"type": "heading", "label": "l", "text": "h"}"#,
            "deleted",
            "cannot be referred to",
        ),
        (
            r#"[{"type": "inserted", "content": ["x"]}]"#,
            "deleted",
            "cannot stand in another one",
        ),
        (
            r#"[["x", {"type": "deleted", "text": "n"}]]"#,
            "inserted",
            "cannot stand in another one",
        ),
    ] {
        let found = row(cell, kind);
        assert!(found.contains(piece), "{piece} in {found}");
    }
    assert_eq!(
        row(
            r#"[["x", {"type": "footnote", "content": "n"}]]"#,
            "inserted"
        ),
        ""
    );
    // 16.
    let found = troubles(
        r#"{"hieratic": 1, "content": [{"type": "table", "rows": [{"cells": [{"content": "a", "rowspan": 2}, "b"], "change": "deleted"}, ["c"]]}]}"#,
    );
    assert!(found.contains("do not go or come together"), "{found}");
}

/// 6.
#[test]
fn a_header_of_a_template_brings_no_data() {
    let template = made(
        r#"{"hieratic": 1, "page": {"header": [["Head ", {"type": "control", "tag": "t", "bind": "name", "value": "Ada"}, {"type": "control", "placeholder": "Own words"}]]}, "content": ["x"]}"#,
    );
    let mut files = Files::new();
    files.insert("t.docx", template);
    let options = Options {
        files,
        ..Options::default()
    };
    let json = r#"{"hieratic": 1, "template": "t.docx", "content": [[{"type": "control", "bind": "name", "placeholder": "Other", "value": "Zoe"}]]}"#;
    let p = Package::open(&hieratic::render(json.as_bytes(), &options).unwrap());
    p.assert_sound();
    let header = p.xml("word/header1.xml");
    assert_eq!(header.descendants("w:sdt").len(), 2);
    for name in ["w:dataBinding", "w:placeholder", "w:id"] {
        assert!(header.descendants(name).is_empty(), "{name}");
    }
    let text: String = header.descendants("w:t").iter().map(|t| t.text()).collect();
    assert_eq!(text, "Head AdaOwn words");
}

/// 7 and 8.
#[test]
fn nothing_goes_into_a_field() {
    let mut body = String::from(
        r#"{"hieratic": 1, "content": ["p1", {"type": "toc"}, {"type": "heading", "text": "One"}, {"type": "heading", "text": "Two"}, {"type": "heading", "text": "Three"}, "end"]}"#,
    );
    let file = made(&body);
    let edges: Vec<bool> = (0..=7)
        .map(|n| {
            try_edit(
                &file,
                &format!(r#""changes": [{{"after": {n}, "add": ["x"]}}]"#),
            )
            .is_ok()
        })
        .collect();
    assert_eq!(edges, [true, true, false, false, false, true, true, true]);
    for n in 1..=7 {
        let done = try_edit(
            &file,
            &format!(r#""changes": [{{"block": {n}, "content": ["x"]}}]"#),
        );
        assert_eq!(done.is_ok(), !(2..=5).contains(&n), "{n}");
    }
    // Many places in a large file.
    body = format!(
        r#"{{"hieratic": 1, "content": [{}]}}"#,
        vec!["\"p\""; 20_000].join(",")
    );
    let file = made(&body);
    let steps: Vec<String> = (0..1000)
        .map(|i| format!(r#"{{"after": {}, "add": ["x"]}}"#, 19_000 + i))
        .collect();
    let start = std::time::Instant::now();
    edit(&file, &format!(r#""changes": [{}]"#, steps.join(",")));
    assert!(start.elapsed().as_secs() < 20);
}

/// 9.
#[test]
fn captions_are_counted_again_when_one_goes() {
    let file = made(
        r#"{"hieratic": 1, "content": [
          {"type": "figure", "kind": "table", "caption": "A", "content": {"type": "table", "rows": [["a"]]}}, "between",
          {"type": "figure", "kind": "table", "label": "b", "caption": "B", "content": {"type": "table", "rows": [["b"]]}},
          ["see ", {"type": "ref", "to": "b"}]]}"#,
    );
    let p = edit(
        &file,
        r#""changes": [{"block": 1, "remove": true}, {"block": 2, "remove": true}]"#,
    );
    assert!(p.text().contains("Table 1: B"), "{}", p.text());
    let document = p.document();
    let dirty = |e: &&Element| e.attr("w:dirty").is_some();
    assert!(document.descendants("w:fldChar").iter().any(dirty));
}

/// 10, 13 and 14.
#[test]
fn one_value_is_the_same_everywhere() {
    let p = Package::open(&made(
        r#"{"hieratic": 1, "content": [{"type": "toc"}, [{"type": "control", "bind": "n", "value": "Acme"}],
          {"type": "heading", "label": "h", "text": ["Offer for ", {"type": "control", "bind": "n"}]}, ["see ", {"type": "ref", "to": "h", "form": "text"}]]}"#,
    ));
    let text = p.text();
    assert_eq!(text.matches("Offer for Acme").count(), 3, "{text}");
    let found = troubles(
        r#"{"hieratic": 1, "content": [[{"type": "control", "kind": "checkbox", "bind": "k", "checked": true},
          {"type": "control", "kind": "checkbox", "bind": "k", "checked": false}]]}"#,
    );
    assert!(found.contains("\"false\" here and \"true\""), "{found}");
    let p = Package::open(&made(
        r#"{"hieratic": 1, "content": [[{"type": "control", "bind": "b", "value": "l1\r\nl2\rl3", "multiline": true},
          {"type": "control", "bind": "b", "value": "l1\nl2\nl3", "multiline": true}]]}"#,
    ));
    assert!(!store(&p).contains('\r') && !store(&p).contains("#13"));
}

/// 11.
#[test]
fn the_number_of_a_note_stays() {
    let p = Package::open(&made(
        r#"{"hieratic": 1, "content": [["a", {"type": "footnote", "content": [{"type": "deleted", "content": ["gone"]}, "stays"]}]]}"#,
    ));
    let notes = p.xml("word/footnotes.xml");
    assert_eq!(notes.descendants("w:footnoteRef").len(), 1);
    for change in notes.descendants("w:del") {
        assert!(change.descendants("w:footnoteRef").is_empty());
    }
}

/// 12.
#[test]
fn a_row_behind_the_heading_row_can_be_repeated() {
    let file = made(
        r#"{"hieratic": 1, "content": [{"type": "table", "repeat_rows": true, "header": [["H"]], "rows": [["one"]]}]}"#,
    );
    let p = edit(
        &file,
        r#""changes": [{"table": 1, "after_row": 1, "add": [["n1"], ["n2"]]}, {"table": 1, "after_row": 1, "add": [["n3"]]}]"#,
    );
    assert_eq!(p.text().trim_end(), "H\nn1\nn2\nn3\none");
    let document = p.document();
    let table = document.descendants("w:tbl")[0];
    assert_eq!(table.elements().filter(|e| e.name == "w:tr").count(), 1);
    assert_eq!(document.descendants("w15:repeatingSectionItem").len(), 4);
    let bound = made(
        r#"{"hieratic": 1, "content": [{"type": "table", "repeat_rows": {"bind": "r"}, "header": [["H"]], "rows": [["one"]]}]}"#,
    );
    let rest = r#""changes": [{"table": 1, "after_row": 1, "add": [["n1"]]}]"#;
    assert!(try_edit(&bound, rest).is_err());
}

/// 15.
#[test]
fn new_controls_keep_their_prompt() {
    let words = |p: &Package| -> Vec<String> {
        let part = p.parts.keys().find(|n| n.contains("glossary/document"));
        let root = p.xml(part.unwrap());
        let parts = root.descendants("w:docPart");
        parts
            .iter()
            .filter(|e| e.child("w:docPartPr").is_some())
            .map(|e| {
                let name = e.child("w:docPartPr").unwrap().child("w:name").unwrap();
                format!(
                    "{}: {}",
                    name.attr("w:val").unwrap(),
                    e.descendants("w:t")[0].text()
                )
            })
            .collect()
    };
    let rest = r#""changes": [{"content": [[{"type": "control", "placeholder": "New words"}, {"type": "control", "placeholder": "Old words"}]]}]"#;
    let plain = made(r#"{"hieratic": 1, "content": ["x"]}"#);
    let p = edit(&plain, rest);
    assert_eq!(
        words(&p),
        ["HieraticHint1: New words", "HieraticHint2: Old words"]
    );
    let with =
        made(r#"{"hieratic": 1, "content": [[{"type": "control", "placeholder": "Old words"}]]}"#);
    let p = edit(&with, rest);
    assert_eq!(
        words(&p),
        ["HieraticHint1: Old words", "HieraticHint2: New words"]
    );
    let document = p.document();
    let names: Vec<_> = document
        .descendants("w:placeholder")
        .iter()
        .map(|e| {
            e.child("w:docPart")
                .unwrap()
                .attr("w:val")
                .unwrap()
                .to_owned()
        })
        .collect();
    assert_eq!(names, ["HieraticHint1", "HieraticHint2", "HieraticHint1"]);
}

/// 17, and the end of a text, which Word can neither accept nor reject.
#[test]
fn new_documents_can_be_settled() {
    let table = r#"{"type": "table", "rows": [["t"]]}"#;
    let file = made(&format!(
        r#"{{"hieratic": 1, "content": [{table}, {{"type": "deleted", "content": ["gone"]}}, {table}, "mid",
          {{"type": "heading", "text": "Stays"}}, {{"type": "inserted", "content": ["new last"]}}]}}"#
    ));
    let document = Package::open(&file).document();
    let last = document.child("w:body").unwrap();
    let last = last.elements().filter(|e| e.name == "w:p").last().unwrap();
    assert!(last.descendants("w:pPr")[0].child("w:rPr").is_none());
    let accepted = edit(&file, r#""changes": [{"accept": true}]"#);
    assert_eq!(
        accepted.paragraphs().last().map(String::as_str),
        Some("new last")
    );
    assert!(!accepted.text().contains("gone"));
    let rejected = edit(&file, r#""changes": [{"reject": true}]"#);
    assert_eq!(
        rejected.paragraphs().last().map(String::as_str),
        Some("Stays")
    );
    assert!(rejected.text().contains("gone"));
}
