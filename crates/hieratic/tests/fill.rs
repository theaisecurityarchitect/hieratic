//! Filling the placeholders of an existing Word file.

mod common;

use common::Package;
use hieratic::zip::{ZipLimits, ZipWriter, read};
use hieratic::{Files, Options};

/// A Word file with placeholders, as someone would write it in Word.
const FORM: &str = r##"{"hieratic": 1,
  "page": {"header": [{"type": "paragraph", "text": "For {{customer.name}}"}]},
  "content": [
    {"type": "paragraph", "text": "Dear {{customer.name}}, your order {{order}} of {{date}}."},
    {"type": "paragraph", "text": ["Total: {{", {"type": "strong", "text": "tot"}, "al}} EUR",
        {"type": "footnote", "content": "Order {{order}}."}]},
    {"type": "table", "header": [["Item", "Qty", "Price"]],
     "rows": [["{{#items}}{{@index}}. {{name}}", "{{qty}}", "{{price}}{{/items}}"],
              ["Sum", "", "{{total}}"]]},
    {"type": "paragraph", "text": "{{#discount}}"},
    {"type": "paragraph", "text": "You get {{discount.percent}} % off, {{reason}}."},
    {"type": "paragraph", "text": "{{/discount}}"},
    {"type": "paragraph", "text": "{{^items}}Nothing was ordered.{{/items}}"},
    {"type": "paragraph", "text": "Tags: {{#tags}}{{.}}{{^@last}}, {{/@last}}{{/tags}}."},
    {"type": "paragraph", "text": "{{#chapters}}"},
    {"type": "heading", "level": 2, "text": "{{title}}"},
    {"type": "paragraph", "text": "{{text}}"},
    {"type": "paragraph", "text": "{{/chapters}}"},
    {"type": "paragraph", "text": "{{#express}}Sent by express. {{/express}}Thank you."}
  ]}"##;

const DATA: &str = r#"{"customer": {"name": "Ada & Co <Ltd>"}, "order": 4711, "date": "3 May 2027",
    "total": "61.50", "items": [
        {"name": "Tea", "qty": 2, "price": "9.00"},
        {"name": "Cups", "qty": 6, "price": "43.50"},
        {"name": "Line one\nline two", "qty": 1, "price": "9.00"}],
    "discount": {"percent": 5, "reason": "as agreed"},
    "tags": ["new", "paid", "sent"],
    "chapters": [{"title": "One", "text": "First text."}, {"title": "Two", "text": "Second text."}],
    "express": false}"#;

fn form() -> Vec<u8> {
    hieratic::render(FORM.as_bytes(), &Options::default()).unwrap_or_else(|e| panic!("{e}"))
}

fn options(file: Vec<u8>) -> Options {
    let mut files = Files::new();
    files.insert("form.docx", file);
    Options {
        files,
        ..Options::default()
    }
}

fn fill(file: Vec<u8>, data: &str) -> Result<Vec<u8>, Vec<String>> {
    let json = format!(r#"{{"hieratic": 1, "fill": "form.docx", "data": {data}}}"#);
    hieratic::render(json.as_bytes(), &options(file))
        .map_err(|e| e.problems().iter().map(ToString::to_string).collect())
}

fn filled(data: &str) -> Package {
    let bytes = fill(form(), data).unwrap_or_else(|e| panic!("{e:?}"));
    let p = Package::open(&bytes);
    p.assert_sound();
    p
}

fn one_problem(file: Vec<u8>, data: &str, piece: &str) {
    let found = fill(file, data).expect_err("a problem");
    assert!(
        found.len() == 1 && found[0].contains(piece),
        "expected only \"{piece}\" in {found:?}"
    );
}

/// A copy of an archive with the text of some parts changed.
fn changed(archive: &[u8], change: impl Fn(&str, &str) -> String) -> Vec<u8> {
    let mut zip = ZipWriter::new();
    for entry in read(archive, ZipLimits::default()).unwrap() {
        match std::str::from_utf8(&entry.data) {
            Ok(text) => zip
                .add(&entry.name, change(&entry.name, text).as_bytes())
                .unwrap(),
            Err(_) => zip.add(&entry.name, &entry.data).unwrap(),
        }
    }
    zip.finish().unwrap()
}

#[test]
fn values_lists_and_conditions_are_filled() {
    let p = filled(DATA);
    let text = p.text();
    assert!(!text.contains("{{") && !text.contains("}}"), "{text}");
    assert!(
        text.contains("Dear Ada & Co <Ltd>, your order 4711 of 3 May 2027."),
        "{text}"
    );
    // A placeholder that Word cut into pieces.
    assert!(text.contains("Total: 61.50 EUR"), "{text}");
    // One row for every entry, numbered, and the row behind them once.
    let document = p.document();
    let rows = document.descendants("w:tr");
    assert_eq!(rows.len(), 5);
    let cells: Vec<String> = rows
        .iter()
        .map(|r| {
            r.descendants("w:tc")
                .iter()
                .map(|c| common::text_of(c))
                .collect::<Vec<_>>()
                .join("|")
        })
        .collect();
    assert_eq!(
        cells,
        [
            "Item|Qty|Price",
            "1. Tea|2|9.00",
            "2. Cups|6|43.50",
            "3. Line oneline two|1|9.00",
            "Sum||61.50"
        ]
    );
    // A line break in a value is a line break in the file.
    assert_eq!(rows[3].descendants("w:br").len(), 1);
    // A part for an object, entered once; names outside are still known.
    assert!(text.contains("You get 5 % off, as agreed."), "{text}");
    // A part for an empty list is left out; with entries the other one is.
    assert!(!text.contains("Nothing was ordered."));
    assert!(text.contains("Tags: new, paid, sent."), "{text}");
    // Paragraphs between a start and an end, each a paragraph of its own.
    let paragraphs = p.paragraphs();
    let at = paragraphs.iter().position(|t| t == "One").unwrap();
    assert_eq!(
        paragraphs[at..at + 4],
        ["One", "First text.", "Two", "Second text."]
    );
    assert!(text.contains("\nThank you."), "{text}");
    assert!(!text.contains("express"));
    // Header and footnote.
    let header = p.xml("word/header1.xml");
    assert_eq!(common::text_of(&header), "For Ada & Co <Ltd>");
    let notes = p.xml("word/footnotes.xml");
    assert!(common::text_of(&notes).contains("Order 4711."));
}

#[test]
fn everything_else_stays_byte_for_byte() {
    let before = Package::open(&form());
    let after = filled(DATA);
    let names = |p: &Package| p.parts.keys().cloned().collect::<Vec<_>>();
    assert_eq!(names(&before), names(&after));
    for (name, data) in &before.parts {
        let same = after.parts[name] == *data;
        let story = [
            "word/document.xml",
            "word/header1.xml",
            "word/footnotes.xml",
        ]
        .contains(&name.as_str());
        assert_eq!(same, !story, "{name}");
    }
    // The same input gives the same file.
    assert_eq!(fill(form(), DATA).unwrap(), fill(form(), DATA).unwrap());
}

#[test]
fn other_values_other_text() {
    let data = DATA
        .replace(
            r#""discount": {"percent": 5, "reason": "as agreed"}"#,
            r#""discount": null, "reason": "x""#,
        )
        .replace(r#""express": false"#, r#""express": true"#);
    let data = data.replace(
        &data[data.find(r#""items": ["#).unwrap()..data.find(r#""discount""#).unwrap()],
        r#""items": [], "#,
    );
    let p = filled(&data);
    let text = p.text();
    assert!(!text.contains("% off"), "{text}");
    assert!(text.contains("Nothing was ordered."), "{text}");
    assert!(text.contains("Sent by express. Thank you."), "{text}");
    assert_eq!(p.document().descendants("w:tr").len(), 2);
}

#[test]
fn what_is_missing_or_wrong_is_said() {
    let without = |key: &str| {
        let value: serde_json::Value = serde_json::from_str(DATA).unwrap();
        let mut map = value.as_object().unwrap().clone();
        map.remove(key);
        serde_json::Value::Object(map).to_string()
    };
    one_problem(form(), &without("date"), "\"data\" has no \"date\"");
    one_problem(form(), &without("items"), "\"data\" has no \"items\"");
    let found = fill(form(), &DATA.replace(r#""order": 4711"#, r#""ordr": 4711"#)).unwrap_err();
    assert!(
        found.len() == 1 && found[0].contains("did you mean \"ordr\""),
        "{found:?}"
    );
    one_problem(
        form(),
        &DATA.replace(r#""total": "61.50""#, r#""total": true"#),
        "is true or false",
    );
    one_problem(
        form(),
        &DATA.replace(r#""total": "61.50""#, r#""total": [1]"#),
        "a list or an object",
    );
    // The file and the data must both be there.
    let json = r#"{"hieratic": 1, "fill": "other.docx", "data": {}}"#;
    let found = hieratic::render(json.as_bytes(), &options(form())).unwrap_err();
    assert_eq!(found.problems().len(), 1);
    assert!(
        found.problems()[0]
            .to_string()
            .contains("no file named \"other.docx\"")
    );
    let json = r#"{"hieratic": 1, "fill": "form.docx"}"#;
    let found = hieratic::render(json.as_bytes(), &options(form())).unwrap_err();
    assert_eq!(found.problems().len(), 1, "{:?}", found.problems());
    let json = format!(
        r#"{{"hieratic": 1, "fill": "form.docx", "data": {DATA}, "content": [], "page": {{}}}}"#
    );
    let found = hieratic::render(json.as_bytes(), &options(form())).unwrap_err();
    assert_eq!(found.problems().len(), 2, "{:?}", found.problems());
    let json = r#"{"hieratic": 1, "data": {}, "content": []}"#;
    let found = hieratic::render(json.as_bytes(), &options(form())).unwrap_err();
    assert_eq!(found.problems().len(), 1, "{:?}", found.problems());
    let json = r#"{"hieratic": 1}"#;
    let found = hieratic::render(json.as_bytes(), &Options::default()).unwrap_err();
    assert_eq!(found.problems().len(), 1, "{:?}", found.problems());
}

fn with_body(paragraphs: &str) -> Vec<u8> {
    let json = format!(r#"{{"hieratic": 1, "content": [{paragraphs}]}}"#);
    hieratic::render(json.as_bytes(), &Options::default()).unwrap_or_else(|e| panic!("{e}"))
}

#[test]
fn parts_that_do_not_fit_together_are_said() {
    let p = |text: &str| format!(r#"{{"type": "paragraph", "text": "{text}"}}"#);
    let data = r#"{"a": [1], "b": [2], "x": "y"}"#;
    one_problem(with_body(&p("{{#a}}text")), data, "does not end");
    one_problem(with_body(&p("text{{/a}}")), data, "was not started");
    one_problem(
        with_body(&p("{{#a}}{{#b}}x{{/a}}{{/b}}")),
        data,
        "is ended by",
    );
    one_problem(
        with_body(&format!("{}, {}", p("{{#a}}"), p("x"))),
        data,
        "does not end",
    );
    one_problem(
        with_body(&format!("{}, {}", p("x"), p("{{/a}}"))),
        data,
        "was not started",
    );
    one_problem(with_body(&p("{{a b}}")), data, "no placeholder");
    one_problem(with_body(&p("{{x")), data, "no placeholder");
    one_problem(
        with_body(&p("no braces at all")),
        data,
        "has no placeholders",
    );
    // Start and end in different rows of a table: the rows between repeat.
    let table =
        r#"{"type": "table", "rows": [["{{#a}}first {{.}}", "x"], ["second", "{{x}}{{/a}}"]]}"#;
    let bytes = fill(with_body(table), r#"{"a": [1, 2], "x": "y"}"#).unwrap();
    let p2 = Package::open(&bytes);
    p2.assert_sound();
    let rows: Vec<String> = p2
        .document()
        .descendants("w:tr")
        .iter()
        .map(|r| common::text_of(r))
        .collect();
    assert_eq!(rows, ["first 1x", "secondy", "first 2x", "secondy"]);
}

#[test]
fn a_filled_file_stays_within_bounds() {
    // A list in a list in a list: a little data, a huge file.
    let body = r#"{"type": "paragraph", "text": "{{#a}}{{#a}}{{#a}}{{#a}}{{#a}}{{#a}}x{{/a}}{{/a}}{{/a}}{{/a}}{{/a}}{{/a}}"}"#;
    let list = format!("[{}]", vec!["1"; 40].join(","));
    one_problem(with_body(body), &format!(r#"{{"a": {list}}}"#), "too large");
}

#[test]
fn files_that_reach_outside_are_refused() {
    // A picture that is loaded from the net.
    let linked = {
        let mut zip = ZipWriter::new();
        for entry in read(&form(), ZipLimits::default()).unwrap() {
            zip.add(&entry.name, &entry.data).unwrap();
        }
        zip.add(
            "word/_rels/header1.xml.rels",
            br#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId9" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="http://evil.example/track.png" TargetMode="External"/></Relationships>"#,
        )
        .unwrap();
        zip.finish().unwrap()
    };
    one_problem(linked, DATA, "from outside itself");
    // Macros.
    let macros = {
        let mut zip = ZipWriter::new();
        for entry in read(&form(), ZipLimits::default()).unwrap() {
            zip.add(&entry.name, &entry.data).unwrap();
        }
        zip.add("word/vbaProject.bin", b"\xD0\xCF\x11\xE0").unwrap();
        zip.finish().unwrap()
    };
    one_problem(macros, DATA, "holds macros");
    // A field that loads a file.
    let field = changed(&form(), |name, text| {
        if name == "word/document.xml" {
            text.replacen(
                "<w:body>",
                r#"<w:body><w:p><w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText> INCLUDETEXT "\\\\server\\x.docx" </w:instrText></w:r><w:r><w:fldChar w:fldCharType="end"/></w:r></w:p>"#,
                1,
            )
        } else {
            text.to_owned()
        }
    });
    one_problem(field, DATA, "the field \"INCLUDETEXT\"");
    one_problem(b"PK not a zip".to_vec(), DATA, "cannot be read");
    one_problem(
        [&[0xD0u8, 0xCF, 0x11, 0xE0][..], &[0; 64]].concat(),
        DATA,
        "old Word file",
    );
    // The template a file was made from is named by a path; it goes.
    let attached = {
        let with = changed(&form(), |name, text| {
            if name == "word/settings.xml" {
                text.replacen(
                    "<w:defaultTabStop",
                    r#"<w:attachedTemplate r:id="rId1" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"/><w:defaultTabStop"#,
                    1,
                )
            } else {
                text.to_owned()
            }
        });
        let mut zip = ZipWriter::new();
        for entry in read(&with, ZipLimits::default()).unwrap() {
            zip.add(&entry.name, &entry.data).unwrap();
        }
        zip.add(
            "word/_rels/settings.xml.rels",
            br#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/attachedTemplate" Target="file:///C:/Users/someone/Templates/Firm.dotm" TargetMode="External"/></Relationships>"#,
        )
        .unwrap();
        zip.finish().unwrap()
    };
    let bytes = fill(attached, DATA).unwrap();
    let p = Package::open(&bytes);
    let all: String = p
        .parts
        .values()
        .map(|d| String::from_utf8_lossy(d).into_owned())
        .collect();
    assert!(!all.contains("someone") && !all.contains("attachedTemplate"));
}

#[test]
fn values_cannot_bring_markup_or_fields() {
    let data = DATA.replace(
        "Ada & Co <Ltd>",
        r#"</w:t></w:r><w:r><w:instrText>DDEAUTO</w:instrText></w:r> {{order}} \u0000\uFFFF"#,
    );
    let p = filled(&data);
    assert!(p.document().descendants("w:instrText").is_empty());
    // A value is text: braces in it are not read again.
    assert!(
        p.text()
            .contains("<w:instrText>DDEAUTO</w:instrText></w:r> {{order}} ,"),
        "{}",
        p.text()
    );
}

#[test]
fn another_short_name_for_words_language_hides_nothing() {
    let w = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
    let odd = "written in a way Hieratic does not read";
    for xml in [
        format!(
            r#"<w:p><x:fldSimple xmlns:x="{w}" x:instr=' INCLUDEPICTURE "http://evil.example/x.png" \d '/></w:p>"#
        ),
        format!(
            r#"<w:p><w:fldSimple xmlns:x="{w}" x:instr=" INCLUDETEXT c:\\secret.docx "/></w:p>"#
        ),
        format!(
            r#"<p xmlns="{w}"><r><fldChar w:fldCharType="begin"/></r><r><instrText> DDEAUTO cmd </instrText></r><r><fldChar w:fldCharType="end"/></r></p>"#
        ),
        r#"<w:p xmlns:w="urn:something-else"/>"#.to_owned(),
    ] {
        let file = changed(&form(), |name, text| {
            if name == "word/document.xml" {
                text.replacen("<w:p>", &format!("{xml}<w:p>"), 1)
            } else {
                text.to_owned()
            }
        });
        assert_ne!(file, form());
        one_problem(file, DATA, odd);
    }
    // The same in a part that is only passed on: a header without a
    // placeholder.
    let header = changed(&form(), |name, text| {
        if name == "word/header1.xml" {
            text.replace("{{customer.name}}", "you").replacen(
                "<w:p>",
                &format!(
                    r#"<w:p><x:fldSimple xmlns:x="{w}" x:instr=" INCLUDETEXT a.docx "/></w:p><w:p>"#
                ),
                1,
            )
        } else {
            text.to_owned()
        }
    });
    one_problem(header, DATA, odd);
}

#[test]
fn a_link_to_click_on_is_no_picture_to_load() {
    let rel = r#"<Relationship Id="rId77" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink" Target="http://evil.example/x.png" TargetMode="External"/></Relationships>"#;
    let with = |xml: &'static str| {
        changed(&form(), move |name, text| match name {
            "word/_rels/document.xml.rels" => text.replace("</Relationships>", rel),
            "word/document.xml" => text.replacen("<w:p>", &format!("<w:p>{xml}</w:p><w:p>"), 1),
            _ => text.to_owned(),
        })
    };
    let a = "a web address it gives as a link";
    one_problem(
        with(
            r#"<w:r><w:drawing><a:blip xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" r:link="rId77"/></w:drawing></w:r>"#,
        ),
        DATA,
        a,
    );
    one_problem(
        with(r#"<w:r><w:pict><v:shape><v:imagedata r:href="rId77"/></v:shape></w:pict></w:r>"#),
        DATA,
        a,
    );
    one_problem(
        with(r#"<w:r><w:pict><v:shape><v:imagedata o:relid="rId77"/></v:shape></w:pict></w:r>"#),
        DATA,
        a,
    );
    // As a link it is fine.
    let bytes = fill(
        with(r#"<w:hyperlink r:id="rId77"><w:r><w:t>click</w:t></w:r></w:hyperlink>"#),
        DATA,
    )
    .unwrap_or_else(|e| panic!("{e:?}"));
    assert!(Package::open(&bytes).text().contains("click"));
}

const COMMENT: &str =
    r#"{"type": "comment", "text": "hello", "comment": "Check this.", "author": "A"}"#;

#[test]
fn comments_are_looked_at_too() {
    // A file with a comment, and in it a field that loads a file.
    let json = r#"{"hieratic": 1, "content": [{"type": "paragraph", "text": [
        "Dear {{name}}, ", COMMENT]}]}"#;
    let file = hieratic::render(
        json.replace("COMMENT", COMMENT).as_bytes(),
        &Options::default(),
    )
    .unwrap_or_else(|e| panic!("{e}"));
    let hostile = changed(&file, |name, text| {
        if name == "word/comments.xml" {
            text.replacen(
                "<w:r>",
                r#"<w:fldSimple w:instr=" INCLUDETEXT c:\\secret.docx "/><w:r>"#,
                1,
            )
        } else {
            text.to_owned()
        }
    });
    assert_ne!(hostile, file);
    let data = r#"{"name": "Ada"}"#;
    one_problem(hostile, data, "INCLUDETEXT");
    // A harmless comment is passed on.
    let bytes = fill(file, data).unwrap_or_else(|e| panic!("{e:?}"));
    assert!(
        Package::open(&bytes)
            .parts
            .contains_key("word/comments.xml")
    );
}

#[test]
fn a_paragraph_whose_parts_are_all_left_out_goes_with_them() {
    let json = r#"{"hieratic": 1, "content": [
        {"type": "paragraph", "text": "Before."},
        {"type": "paragraph", "text": "{{#a}}Shown for a.{{/a}} {{^b}}Shown without b.{{/b}}"},
        {"type": "paragraph", "text": "Between. {{#a}}Also a.{{/a}}"},
        {"type": "table", "rows": [["{{#a}}In a cell.{{/a}}"]]},
        {"type": "paragraph", "text": "{{#a}}Last.{{/a}}"}]}"#;
    let file = hieratic::render(json.as_bytes(), &Options::default()).unwrap();
    let paragraphs = |data: &str| -> Vec<String> {
        let bytes = fill(file.clone(), data).unwrap_or_else(|e| panic!("{e:?}"));
        let p = Package::open(&bytes);
        p.assert_sound();
        p.paragraphs()
    };
    assert_eq!(
        paragraphs(r#"{"a": true, "b": false}"#),
        [
            "Before.",
            "Shown for a. Shown without b.",
            "Between. Also a.",
            "In a cell.",
            "Last."
        ]
    );
    // The paragraph of nothing but parts is gone; one with other text,
    // the only one of a cell and the last one stay, empty.
    assert_eq!(
        paragraphs(r#"{"a": false, "b": true}"#),
        ["Before.", "Between. ", "", ""]
    );
}
