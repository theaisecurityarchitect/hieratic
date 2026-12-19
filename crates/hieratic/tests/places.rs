//! Changes that name a place in an existing Word file: a bookmark, a
//! content control, a row of a table, a paragraph; and the look at what
//! a file holds.

mod common;

use common::Package;
use hieratic::zip::{ZipLimits, ZipWriter, read};
use hieratic::{Files, Limits, Options};

/// A small file as someone would write it in Word.
const FILE: &str = r##"{"hieratic": 1,
  "page": {"header": [{"type": "paragraph", "text": "Offer for CUSTOMER"}]},
  "content": [
    {"type": "heading", "level": 1, "text": "Offer"},
    {"type": "paragraph", "text": ["Dear ", {"type": "strong", "text": "NAME"}, ", here is our offer."]},
    {"type": "table", "header": [["Item", "Price"]],
     "rows": [["Desk", "320"], ["Chair", "140"]]},
    {"type": "paragraph", "text": "Valid for 30 days."},
    {"type": "paragraph", "align": "right", "text": [{"type": "em", "text": "Kind regards"}]}
  ]}"##;

fn file() -> Vec<u8> {
    hieratic::render(FILE.as_bytes(), &Options::default()).unwrap_or_else(|e| panic!("{e}"))
}

/// A copy of an archive with the text of one part changed.
fn in_part(archive: &[u8], part: &str, change: impl Fn(&str) -> String) -> Vec<u8> {
    let mut zip = ZipWriter::new();
    let mut done = false;
    for entry in read(archive, ZipLimits::default()).unwrap() {
        if entry.name == part {
            let text = String::from_utf8(entry.data).unwrap();
            let new = change(&text);
            assert_ne!(new, text, "{part} was not changed");
            zip.add(part, new.as_bytes()).unwrap();
            done = true;
        } else {
            zip.add(&entry.name, &entry.data).unwrap();
        }
    }
    assert!(done, "no part {part}");
    zip.finish().unwrap()
}

/// The file with a bookmark around the name in the greeting.
fn with_bookmark() -> Vec<u8> {
    in_part(&file(), "word/document.xml", |text| {
        let at = text.find("NAME").expect("the name");
        let start = text[..at].rfind("<w:r>").expect("its run");
        let end = at + text[at..].find("</w:r>").expect("its end") + "</w:r>".len();
        format!(
            r#"{}<w:bookmarkStart w:id="40" w:name="customer"/>{}<w:bookmarkEnd w:id="40"/>{}"#,
            &text[..start],
            &text[start..end],
            &text[end..]
        )
    })
}

fn change(file: Vec<u8>, rest: &str) -> Result<Package, Vec<String>> {
    let json = format!(r#"{{"hieratic": 1, "edit": "f.docx", {rest}}}"#);
    let mut files = Files::new();
    files.insert("f.docx", file);
    let options = Options {
        files,
        ..Options::default()
    };
    match hieratic::render(json.as_bytes(), &options) {
        Ok(bytes) => {
            let p = Package::open(&bytes);
            p.assert_sound();
            // The marks that keep the numbers are never written.
            for (name, data) in &p.parts {
                assert!(!data.contains(&1u8), "{name} holds a mark");
            }
            Ok(p)
        }
        Err(e) => Err(e.problems().iter().map(ToString::to_string).collect()),
    }
}

fn changed(file: Vec<u8>, changes: &str) -> Package {
    change(file, &format!(r#""changes": [{changes}]"#)).unwrap_or_else(|e| panic!("{e:?}"))
}

fn one_problem(file: Vec<u8>, changes: &str, piece: &str) {
    let found = change(file, &format!(r#""changes": [{changes}]"#))
        .err()
        .unwrap_or_default();
    assert!(
        found.len() == 1 && found[0].contains(piece),
        "expected only \"{piece}\" in {found:?}"
    );
}

/// The rows of the first table, each as its texts joined by "|".
fn rows(p: &Package) -> Vec<String> {
    p.document()
        .descendants("w:tr")
        .iter()
        .map(|row| {
            row.descendants("w:tc")
                .iter()
                .map(|c| common::text_of(c))
                .collect::<Vec<_>>()
                .join("|")
        })
        .collect()
}

#[test]
fn inspect_says_what_a_file_holds() {
    let found = hieratic::inspect(&with_bookmark(), &Limits::default()).unwrap();
    let blocks = found["blocks"].as_array().unwrap();
    assert_eq!(blocks.len(), 5);
    assert_eq!(blocks[0]["block"], 1);
    assert_eq!(blocks[0]["style"], "heading 1");
    assert_eq!(blocks[0]["text"], "Offer");
    assert_eq!(blocks[1]["text"], "Dear NAME, here is our offer.");
    assert_eq!(blocks[2]["kind"], "table");
    assert_eq!(blocks[2]["table"], 1);
    assert_eq!(blocks[2]["rows"], 3);
    let table = &found["tables"][0];
    assert_eq!(table["block"], 3);
    assert_eq!(
        table["cells"],
        serde_json::json!([["Item", "Price"], ["Desk", "320"], ["Chair", "140"]])
    );
    assert_eq!(
        found["bookmarks"],
        serde_json::json!([{"bookmark": "customer", "in": "document", "text": "NAME"}])
    );
    assert_eq!(found["headers"].as_array().unwrap().len(), 1);
    assert_eq!(found["headers"][0]["in"], "header 1");
    assert_eq!(
        found["headers"][0]["pages"],
        serde_json::json!(["section 1"])
    );
    assert_eq!(found["tracked_changes"], serde_json::json!([]));
    assert_eq!(found["placeholders"], serde_json::json!([]));

    // Content controls, with what can be put into them.
    let form = std::fs::read_to_string(format!(
        "{}/../../examples/order-form.json",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap();
    let form = hieratic::render(form.as_bytes(), &Options::default()).unwrap();
    let found = hieratic::inspect(&form, &Limits::default()).unwrap();
    let controls = found["controls"].as_array().unwrap();
    let by = |name: &str| {
        controls
            .iter()
            .find(|c| c["control"] == name)
            .unwrap_or_else(|| panic!("no control {name}"))
    };
    assert_eq!(by("company")["kind"], "text");
    assert_eq!(by("company")["empty"], true);
    assert_eq!(by("plan")["kind"], "choice");
    assert_eq!(by("plan")["choices"][2], "Premium: around the clock");
    assert_eq!(by("survey")["checked"], true);
    assert_eq!(by("report")["checked"], false);
    assert_eq!(by("start")["kind"], "date");

    // A file that would not be changed is not looked at either.
    let problems = hieratic::inspect(b"no file", &Limits::default())
        .unwrap_err()
        .problems();
    assert_eq!(problems.len(), 1);
}

#[test]
fn a_bookmark_gets_a_new_text() {
    let p = changed(
        with_bookmark(),
        r#"{"bookmark": "customer", "text": "Ada\nLovelace"}"#,
    );
    assert_eq!(p.paragraphs()[1], "Dear AdaLovelace, here is our offer.");
    let doc = p.document();
    let para = doc.descendants("w:p")[1];
    // The bookmark stays around the new text, which is bold as the old.
    let names: Vec<&str> = para.elements().map(|e| e.name.as_str()).collect();
    assert_eq!(
        names,
        ["w:r", "w:bookmarkStart", "w:r", "w:bookmarkEnd", "w:r"]
    );
    let run = para.elements().nth(2).unwrap();
    assert!(run.child("w:rPr").and_then(|p| p.child("w:b")).is_some());
    assert_eq!(run.descendants("w:br").len(), 1);
    // Everything else is as it was.
    let before = Package::open(&with_bookmark());
    for (name, data) in &before.parts {
        assert_eq!(
            p.parts[name] == *data,
            name != "word/document.xml",
            "{name}"
        );
    }

    // Twice in a row: the second text takes the place of the first.
    let p = changed(
        with_bookmark(),
        r#"{"bookmark": "customer", "text": "one"}, {"bookmark": "customer", "text": ""}, {"bookmark": "customer", "text": "two"}"#,
    );
    assert_eq!(p.paragraphs()[1], "Dear two, here is our offer.");

    one_problem(
        with_bookmark(),
        r#"{"bookmark": "client", "text": "x"}"#,
        "/changes/0: the file has no bookmark \"client\" (it has: \"customer\")",
    );
    one_problem(
        file(),
        r#"{"bookmark": "customer", "text": "x"}"#,
        "it has no bookmarks at all",
    );
    // A bookmark that ends in another paragraph.
    let wide = in_part(&with_bookmark(), "word/document.xml", |text| {
        let end = r#"<w:bookmarkEnd w:id="40"/>"#;
        let text = text.replacen(end, "", 1);
        let at = text.find("Valid for").unwrap();
        let run = text[..at].rfind("<w:r>").unwrap();
        format!("{}{end}{}", &text[..run], &text[run..])
    });
    one_problem(
        wide,
        r#"{"bookmark": "customer", "text": "x"}"#,
        "does not lie within one paragraph",
    );
}

fn order_form() -> Vec<u8> {
    let form = std::fs::read_to_string(format!(
        "{}/../../examples/order-form.json",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap();
    hieratic::render(form.as_bytes(), &Options::default()).unwrap()
}

/// The content control with a tag, as XML.
fn control<'a>(doc: &'a hieratic::xml::Element, tag: &str) -> &'a hieratic::xml::Element {
    doc.descendants("w:sdt")
        .into_iter()
        .find(|sdt| {
            sdt.child("w:sdtPr")
                .and_then(|pr| pr.child("w:tag"))
                .and_then(|t| t.attr("w:val"))
                == Some(tag)
        })
        .unwrap_or_else(|| panic!("no control {tag}"))
}

#[test]
fn content_controls_are_filled_in() {
    let p = changed(
        order_form(),
        r#"{"control": "company", "text": "Harbour Bakery Ltd"},
           {"control": "plan", "text": "premium"},
           {"control": "channel", "text": "Carrier pigeon"},
           {"control": "start", "text": "1 March 2027"},
           {"control": "survey", "checked": false},
           {"control": "report", "checked": true},
           {"control": "Notes", "text": "Ring twice.\nAsk for Ada."}"#,
    );
    let doc = p.document();
    let text = |tag: &str| common::text_of(control(&doc, tag).child("w:sdtContent").unwrap());
    assert_eq!(text("company"), "Harbour Bakery Ltd");
    // The words that asked for input are gone, and with them their look.
    let company = control(&doc, "company");
    let pr = company.child("w:sdtPr").unwrap();
    assert!(pr.child("w:showingPlcHdr").is_none());
    assert!(company.descendants("w:rStyle").is_empty());
    // A choice by what is stored shows what the list shows.
    assert_eq!(text("plan"), "Premium: around the clock");
    let list = control(&doc, "plan")
        .child("w:sdtPr")
        .unwrap()
        .child("w:dropDownList")
        .unwrap();
    assert_eq!(list.attr("w:lastValue"), Some("premium"));
    // A list that takes other texts too.
    assert_eq!(text("channel"), "Carrier pigeon");
    assert_eq!(text("start"), "1 March 2027");
    let date = control(&doc, "start")
        .child("w:sdtPr")
        .unwrap()
        .child("w:date")
        .unwrap();
    assert_eq!(date.attr("w:fullDate"), None);
    // Ticks.
    let tick = |tag: &str| {
        let sdt = control(&doc, tag);
        let state = sdt
            .child("w:sdtPr")
            .unwrap()
            .child("w14:checkbox")
            .unwrap()
            .child("w14:checked")
            .unwrap()
            .attr("w14:val")
            .unwrap()
            .to_owned();
        (state, common::text_of(sdt.child("w:sdtContent").unwrap()))
    };
    assert_eq!(tick("survey"), ("0".to_owned(), "\u{2610}".to_owned()));
    assert_eq!(tick("report"), ("1".to_owned(), "\u{2612}".to_owned()));
    // By title where no control has the tag; a line end is a line break.
    let notes = control(&doc, "notes");
    assert_eq!(common::text_of(notes), "Ring twice.Ask for Ada.");
    assert_eq!(notes.descendants("w:br").len(), 1);

    one_problem(
        order_form(),
        r#"{"control": "plan", "text": "Gold"}"#,
        "has no choice \"Gold\" (it has: \"Basic: working days\", \"Standard: every day\", \"Premium: around the clock\")",
    );
    one_problem(
        order_form(),
        r#"{"control": "survey", "text": "yes"}"#,
        "is a checkbox (tick it with",
    );
    one_problem(
        order_form(),
        r#"{"control": "company", "checked": true}"#,
        "is no checkbox: it holds a text",
    );
    one_problem(
        order_form(),
        r#"{"control": "firm", "text": "x"}"#,
        "the file has no content control \"firm\" (it has: \"company\"",
    );
    // A control that must not be changed.
    let locked = in_part(&order_form(), "word/document.xml", |text| {
        text.replacen(
            r#"<w:tag w:val="company"/>"#,
            r#"<w:tag w:val="company"/><w:lock w:val="sdtContentLocked"/>"#,
            1,
        )
    });
    one_problem(
        locked,
        r#"{"control": "company", "text": "x"}"#,
        "is locked against changes",
    );
}

#[test]
fn rows_get_texts_come_and_go() {
    let p = changed(
        file(),
        r#"{"table": 1, "row": 2, "cells": [null, "330"]},
           {"table": 1, "row": 3, "remove": true},
           {"table": 1, "after_row": 2, "add": [["Lamp", "45"], ["Shelf"]]},
           {"table": 1, "after_row": 2, "add": [["Rug", "80"]]},
           {"table": 1, "after_row": 0, "add": [["Our offer", ""]]},
           {"table": 1, "add": [["Total", "455"]]},
           {"table": 1, "after_row": 3, "add": [["behind the row that went", ""]]}"#,
    );
    assert_eq!(
        rows(&p),
        [
            "Our offer|",
            "Item|Price",
            "Desk|330",
            "Lamp|45",
            "Shelf|",
            "Rug|80",
            "behind the row that went|",
            "Total|455"
        ]
    );
    // Only the first row of the file heads the table on every page.
    let doc = p.document();
    let heads: Vec<bool> = doc
        .descendants("w:tr")
        .iter()
        .map(|r| !r.descendants("w:tblHeader").is_empty())
        .collect();
    assert_eq!(
        heads,
        [false, true, false, false, false, false, false, false]
    );

    // Behind the heading, new rows look like the rows below it.
    let p = changed(
        file(),
        r#"{"table": 1, "after_row": 1, "add": [["First", "1"]]}"#,
    );
    assert_eq!(rows(&p), ["Item|Price", "First|1", "Desk|320", "Chair|140"]);
    let doc = p.document();
    let all = doc.descendants("w:tr");
    assert!(all[1].descendants("w:tblHeader").is_empty());
    assert_eq!(
        all[1].descendants("w:b").len(),
        all[2].descendants("w:b").len()
    );

    one_problem(
        file(),
        r#"{"table": 1, "row": 2, "cells": ["a", "b", "c"]}"#,
        "/changes/0: row 2 of table 1 has 2 cells, and 3 texts are given",
    );
    one_problem(
        file(),
        r#"{"table": 1, "row": 9, "cells": ["a"]}"#,
        "there is no row 9 of table 1: the table has 3 rows",
    );
    one_problem(
        file(),
        r#"{"table": 2, "row": 1, "cells": ["a"]}"#,
        "there is no table 2: the file has 1",
    );
    one_problem(
        file(),
        r#"{"table": 1, "row": 2, "remove": true}, {"table": 1, "row": 2, "cells": ["a"]}"#,
        "/changes/1: row 2 of table 1 was taken out by an earlier change",
    );
    one_problem(
        file(),
        r#"{"table": 1, "row": 1, "remove": true}, {"table": 1, "row": 2, "remove": true}, {"table": 1, "row": 3, "remove": true}"#,
        "/changes/2: row 3 is the last row of table 1",
    );
}

#[test]
fn cells_that_are_joined_downwards_stay_joined() {
    // Three rows; the first cell of the first two is one cell.
    let joined = in_part(&file(), "word/document.xml", |text| {
        let mut out = String::new();
        let mut rest = text;
        for mark in [r#"<w:vMerge w:val="restart"/>"#, "<w:vMerge/>"] {
            let cell = rest.find("<w:tcPr>").expect("a cell");
            let at = cell + rest[cell..].find("/>").expect("its width") + 2;
            assert!(rest[cell..at].contains("w:tcW"));
            out.push_str(&rest[..at]);
            out.push_str(mark);
            let row_end = at + rest[at..].find("</w:tr>").expect("the row");
            out.push_str(&rest[at..row_end]);
            rest = &rest[row_end..];
        }
        out.push_str(rest);
        out
    });
    let p = changed(joined, r#"{"table": 1, "row": 1, "remove": true}"#);
    let doc = p.document();
    let merges = doc.descendants("w:vMerge");
    assert_eq!(merges.len(), 1);
    assert_eq!(merges[0].attr("w:val"), Some("restart"));
}

#[test]
fn paragraphs_get_texts_come_and_go() {
    let p = changed(
        file(),
        r#"{"block": 4, "text": "Valid until 31 March."},
           {"after": 4, "add": ["Prices are net.", {"text": "Terms", "like": 1}]},
           {"block": 1, "remove": true},
           {"after": 1, "add": ["In place of the heading."]},
           {"after": 4, "add": ["Delivery is free."]},
           {"after": 0, "add": ["Draft"]},
           {"add": [{"text": "J. Aldous", "like": 5}]}"#,
    );
    assert_eq!(
        p.paragraphs()
            .into_iter()
            .filter(|t| !["Item", "Price", "Desk", "320", "Chair", "140"].contains(&t.as_str()))
            .collect::<Vec<_>>(),
        [
            "Draft",
            "In place of the heading.",
            "Dear NAME, here is our offer.",
            "Valid until 31 March.",
            "Prices are net.",
            "Terms",
            "Delivery is free.",
            "Kind regards",
            "J. Aldous"
        ]
    );
    let doc = p.document();
    let body = doc.child("w:body").unwrap();
    let paragraphs: Vec<_> = body.elements().filter(|e| e.name == "w:p").collect();
    let style = |p: &hieratic::xml::Element| {
        p.child("w:pPr")
            .and_then(|pr| pr.child("w:pStyle"))
            .and_then(|s| s.attr("w:val"))
            .map(str::to_owned)
    };
    // "like" gives the look of the heading.
    assert_eq!(style(paragraphs[5]).as_deref(), Some("Heading1"));
    // Without it, the look of the paragraph the new one follows.
    assert_eq!(style(paragraphs[4]), style(paragraphs[3]));
    // The last one is set right and in italics, as the closing is.
    let last = paragraphs[8];
    assert!(last.child("w:pPr").and_then(|p| p.child("w:jc")).is_some());
    assert_eq!(last.descendants("w:i").len(), 1);
    // The end of the text stays where it was.
    assert_eq!(body.elements().last().unwrap().name, "w:sectPr");

    one_problem(
        file(),
        r#"{"block": 3, "text": "x"}"#,
        "/changes/0: block 3 is a table",
    );
    one_problem(
        file(),
        r#"{"block": 9, "remove": true}"#,
        "there is no block 9: the file has 5",
    );
    one_problem(
        file(),
        r#"{"block": 2, "remove": true}, {"block": 2, "text": "x"}"#,
        "/changes/1: block 2 was taken out by an earlier change",
    );
    one_problem(
        file(),
        r#"{"after": 2, "add": [{"text": "x", "like": 3}]}"#,
        "block 3 is a table (\"like\" names a paragraph",
    );
}

#[test]
fn what_a_new_text_would_wipe_out_stays() {
    let json = r##"{"hieratic": 1, "content": [
        {"type": "paragraph", "text": ["See ", {"type": "link", "to": "https://example.org/", "text": "our site"}, "."]},
        {"type": "paragraph", "text": ["A note", {"type": "footnote", "content": "Below."}]},
        {"type": "table", "rows": [["one"]]},
        {"type": "paragraph", "text": "between"},
        {"type": "table", "rows": [["two"]]},
        {"type": "section", "page": {"landscape": true}, "content": [{"type": "paragraph", "text": "wide"}]}
      ]}"##;
    let made = hieratic::render(json.as_bytes(), &Options::default()).unwrap();
    one_problem(
        made.clone(),
        r#"{"block": 1, "text": "x"}"#,
        "block 1 holds a link, which a new text would wipe out (exchange only the words with \"replace\"",
    );
    one_problem(
        made.clone(),
        r#"{"block": 2, "text": "x"}"#,
        "block 2 holds a footnote or an endnote",
    );
    one_problem(
        made.clone(),
        r#"{"block": 4, "remove": true}"#,
        "block 4 keeps two tables apart",
    );
    // A paragraph may go with its footnote, and an empty text is fine
    // where taking out is not.
    let p = changed(
        made.clone(),
        r#"{"block": 2, "remove": true}, {"block": 4, "text": ""}"#,
    );
    assert!(!p.text().contains("A note") && !p.text().contains("between"));
    assert_eq!(p.document().descendants("w:tbl").len(), 2);
    // The paragraph that ends a section says how its pages look.
    let found = hieratic::inspect(&made, &Limits::default()).unwrap();
    let blocks = found["blocks"].as_array().unwrap();
    let ends: Vec<u64> = (1..=blocks.len() as u64)
        .filter(|n| {
            change(
                made.clone(),
                &format!(r#""changes": [{{"block": {n}, "remove": true}}]"#),
            )
            .err()
            .is_some_and(|e| e[0].contains("ends a section of the file"))
        })
        .collect();
    assert!(!ends.is_empty(), "{blocks:?}");
}

#[test]
fn numbers_mean_the_file_as_it_was_handed_over() {
    let json = r##"{"hieratic": 1, "content": [
        {"type": "paragraph", "text": "{{#if early}}"},
        {"type": "paragraph", "text": "Early bird."},
        {"type": "paragraph", "text": "{{/if}}"},
        {"type": "paragraph", "text": "{{#each items as it}}"},
        {"type": "paragraph", "text": "{{it}}"},
        {"type": "paragraph", "text": "{{/each}}"},
        {"type": "paragraph", "text": "Total: {{ count(items) }} DRAFT"},
        {"type": "table", "rows": [["{{#each items as it}}{{it}}", "x{{/each}}"], ["end", ""]]}
      ]}"##;
    let made = hieratic::render(json.as_bytes(), &Options::default()).unwrap();
    let data = r#""data": {"early": false, "items": ["a", "b"]}"#;
    // Filling first, then the changes in their order: block 7 is still
    // the line with the total, and what a change puts in is exchanged
    // by a later one, not by an earlier one.
    let p = change(
        made.clone(),
        &format!(
            r#"{data}, "changes": [{{"replace": {{"DRAFT": "final"}}}}, {{"fill": true}},
               {{"block": 7, "text": "Total: {{{{ count(items) }}}} DRAFT of {{{{ items.0 }}}}"}},
               {{"replace": {{"Total": "Sum"}}}},
               {{"table": 1, "row": 2, "cells": ["END"]}}]"#
        ),
    )
    .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(
        p.paragraphs(),
        [
            "a",
            "b",
            "Sum: 2 DRAFT of a",
            "a",
            "x",
            "b",
            "x",
            "END",
            "",
            ""
        ]
    );
    // A place that the placeholders leave out or repeat cannot be named.
    let problem = |changes: &str| {
        change(
            made.clone(),
            &format!(r#"{data}, "changes": [{{"fill": true}}, {changes}]"#),
        )
        .err()
        .unwrap_or_default()
    };
    let found = problem(r#"{"block": 2, "text": "x"}"#);
    assert!(
        found.len() == 1 && found[0].contains("/changes/1: block 2 is not there any more"),
        "{found:?}"
    );
    let found = problem(r#"{"block": 5, "text": "x"}"#);
    assert!(
        found.len() == 1 && found[0].contains("block 5 is there several times"),
        "{found:?}"
    );
    let found = problem(r#"{"table": 1, "row": 1, "cells": ["x"]}"#);
    assert!(
        found.len() == 1 && found[0].contains("row 1 of table 1 is there several times"),
        "{found:?}"
    );
}

#[test]
fn a_change_says_one_thing() {
    let wrong = |changes: &str, piece: &str| {
        let found = change(file(), &format!(r#""changes": [{changes}]"#))
            .err()
            .unwrap_or_default();
        assert!(
            !found.is_empty() && found.iter().any(|m| m.contains(piece)),
            "expected \"{piece}\" in {found:?}"
        );
    };
    wrong(
        r#"{"bookmark": "a"}"#,
        "names a bookmark and no text for it",
    );
    wrong(
        r#"{"bookmark": "a", "text": "x", "block": 1}"#,
        "/changes/0/block: \"block\" does not go with \"bookmark\" in one change",
    );
    wrong(
        r#"{"control": "a", "text": "x", "checked": true}"#,
        "needs either a text or a tick",
    );
    wrong(r#"{"table": 1}"#, "does not say one thing to do with it");
    wrong(
        r#"{"table": 1, "row": 1, "cells": ["a"], "remove": true}"#,
        "does not say one thing to do with it",
    );
    wrong(
        r#"{"block": 1}"#,
        "needs either a text for it or \"remove\"",
    );
    wrong(
        r#"{"block": 0, "text": "x"}"#,
        "/changes/0/block: expected a whole number from 1",
    );
    wrong(
        r#"{"block": 1, "remove": false}"#,
        "/changes/0/remove: expected true",
    );
    wrong(
        r#"{"text": "x"}"#,
        "/changes/0/text: \"text\" needs a place",
    );
    wrong(r#"{"after": 1}"#, "nothing is added");
    wrong(
        r#"{"block": 1, "text": "a\u0000b"}"#,
        "holds a sign that cannot be seen",
    );
    wrong(r#"{"blok": 1, "text": "x"}"#, "did you mean \"block\"");
    wrong(
        r#"{"table": 1, "add": [["a"]], "after": 1}"#,
        "\"after\" does not go with \"table\"",
    );
    // The schema knows the new words.
    let schema = hieratic::schema().to_string();
    for word in ["bookmark", "after_row", "checked", "cells"] {
        assert!(schema.contains(&format!("\"{word}\"")), "{word}");
    }
}
