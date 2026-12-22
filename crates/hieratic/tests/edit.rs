//! Filling the placeholders of an existing Word file.

mod common;

use common::Package;
use hieratic::zip::{ZipLimits, ZipWriter, read};
use hieratic::{Files, Options};

/// A Word file with placeholders, as someone would write it in Word.
const FORM: &str = r##"{"hieratic": 1,
  "page": {"header": [{"type": "paragraph", "text": "For {{customer.name}}"}]},
  "content": [
    {"type": "paragraph", "text": "Dear {{ customer.name }}, your order {{order}} of {{date}}."},
    {"type": "paragraph", "text": ["Total: {{", {"type": "strong", "text": "tot"}, "al}} EUR",
        {"type": "footnote", "content": "Order {{order}}."}]},
    {"type": "table", "header": [["Item", "Qty", "Price"]],
     "rows": [["{{#each items as it index n}}{{n}}. {{it.name}}", "{{it.qty}}", "{{it.price | number:2}}{{/each}}"],
              ["Sum", "", "{{ sum(items.*.price) | number:2 }}"]]},
    {"type": "paragraph", "text": "{{#if discount}}"},
    {"type": "paragraph", "text": "You get {{discount.percent}} % off, {{discount.reason}}."},
    {"type": "paragraph", "text": "{{/if}}"},
    {"type": "paragraph", "text": "{{#if not items}}Nothing was ordered.{{/if}}"},
    {"type": "paragraph", "text": "Tags: {{#each tags as t index n}}{{t}}{{#if n < count(tags)}}, {{/if}}{{/each}}. All: {{ join(tags, '/') }}. Braces: \\{{x}}."},
    {"type": "paragraph", "text": "{{#each chapters as c}}"},
    {"type": "heading", "level": 2, "text": "{{c.title}}"},
    {"type": "paragraph", "text": "{{c.text}}"},
    {"type": "paragraph", "text": "{{/each}}"},
    {"type": "paragraph", "text": "{{#if express}}Sent by express. {{/if}}Thank you."}
  ]}"##;

const DATA: &str = r#"{"customer": {"name": "Ada & Co <Ltd>"}, "order": 4711, "date": "3 May 2027",
    "total": "61.50", "items": [
        {"name": "Tea", "qty": 2, "price": 9},
        {"name": "Cups", "qty": 6, "price": 43.5},
        {"name": "Line one\nline two", "qty": 1, "price": 9}],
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
    let json = format!(
        r#"{{"hieratic": 1, "edit": "form.docx", "data": {data}, "changes": [{{"fill": true}}]}}"#
    );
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
    assert!(!text.replace("{{x}}", "").contains("{{"), "{text}");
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
    assert!(
        text.contains("Tags: new, paid, sent. All: new/paid/sent. Braces: {{x}}."),
        "{text}"
    );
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
    one_problem(form(), &without("date"), "{{date}}");
    let found = fill(form(), &without("items")).unwrap_err();
    assert!(
        found
            .iter()
            .all(|m| m.starts_with("/changes/0/fill: ") && m.contains("items")),
        "{found:?}"
    );
    let found = fill(form(), &DATA.replace(r#""order": 4711"#, r#""ordr": 4711"#)).unwrap_err();
    // Once for the text and once for the footnote, which says so.
    assert!(
        found.len() == 2
            && found.iter().all(|m| m.contains("\"ordr\""))
            && found[1].contains("{{order}} (in a footnote)"),
        "{found:?}"
    );
    one_problem(
        form(),
        &DATA.replace(r#""total": "61.50""#, r#""total": [1]"#),
        "cannot stand in a text",
    );
    // The file and the changes must both be there.
    let json = r#"{"hieratic": 1, "edit": "other.docx", "changes": [{"fill": true}]}"#;
    let found = hieratic::render(json.as_bytes(), &options(form())).unwrap_err();
    assert_eq!(found.problems().len(), 1);
    assert!(
        found.problems()[0]
            .to_string()
            .contains("no file named \"other.docx\"")
    );
    let json = r#"{"hieratic": 1, "edit": "form.docx"}"#;
    let found = hieratic::render(json.as_bytes(), &options(form())).unwrap_err();
    assert_eq!(found.problems().len(), 1, "{:?}", found.problems());
    let json = format!(
        r#"{{"hieratic": 1, "edit": "form.docx", "data": {DATA}, "changes": [{{"fill": true}}], "content": [], "page": {{}}}}"#
    );
    let found = hieratic::render(json.as_bytes(), &options(form())).unwrap_err();
    assert_eq!(found.problems().len(), 2, "{:?}", found.problems());
    let json = r#"{"hieratic": 1, "changes": [{"fill": true}], "content": []}"#;
    let found = hieratic::render(json.as_bytes(), &options(form())).unwrap_err();
    assert_eq!(found.problems().len(), 1, "{:?}", found.problems());
    for (changes, piece) in [
        ("[]", "there are no changes"),
        ("[{}]", "changes nothing"),
        (r#"[{"fil": true}]"#, "did you mean"),
        (r#"[{"fill": "yes"}]"#, "true or false"),
        (r#"[{"replace": {"": "x"}}]"#, "empty"),
        (r#"[{"replace": {"a": "b\nc"}}]"#, "line end"),
        (r#"[{"replace": {"a": 1}}]"#, "the new text"),
        (r#"[{"replace": ["a"]}]"#, "old to new"),
        ("7", "a list of changes"),
    ] {
        let json = format!(r#"{{"hieratic": 1, "edit": "form.docx", "changes": {changes}}}"#);
        let found = hieratic::render(json.as_bytes(), &options(form())).unwrap_err();
        let found: Vec<String> = found.problems().iter().map(ToString::to_string).collect();
        assert!(
            found.len() == 1 && found[0].contains(piece),
            "{changes}: expected \"{piece}\" in {found:?}"
        );
    }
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
    one_problem(with_body(&p("{{#each a}}text")), data, "does not end");
    one_problem(with_body(&p("text{{/each}}")), data, "was not started");
    one_problem(
        with_body(&p("{{#each a}}{{#if b}}x{{/each}}{{/if}}")),
        data,
        "is ended by",
    );
    one_problem(
        with_body(&format!("{}, {}", p("{{#each a}}"), p("x"))),
        data,
        "does not end",
    );
    one_problem(
        with_body(&format!("{}, {}", p("x"), p("{{/if}}"))),
        data,
        "was not started",
    );
    one_problem(with_body(&p("{{a b}}")), data, "{{a b}}");
    one_problem(with_body(&p("{{x")), data, "no placeholder");
    one_problem(with_body(&p("{{#loop a}}x")), data, "no placeholder");
    one_problem(
        with_body(&p("{{#each a as}}x{{/each}}")),
        data,
        "{{#each a as}}",
    );
    one_problem(
        with_body(&p("{{#each x}}y{{/each}}")),
        data,
        "goes through a list",
    );
    one_problem(with_body(&p("{{x | nope}}")), data, "nope");
    one_problem(with_body(&p("{{1 / 0}}")), data, "{{1 / 0}}");
    one_problem(
        with_body(&p("no braces at all")),
        data,
        "has no placeholders to fill",
    );
    // Start and end in different rows of a table: the rows between repeat.
    let table = r#"{"type": "table", "rows": [["{{#each a}}first {{item}}", "x"], ["second", "{{x}}{{/each}}"]]}"#;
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
    let body = r#"{"type": "paragraph", "text": "{{#each a}}{{#each a}}{{#each a}}{{#each a}}{{#each a}}{{#each a}}x{{/each}}{{/each}}{{/each}}{{/each}}{{/each}}{{/each}}"}"#;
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
    let json = format!(
        r#"{{"hieratic": 1, "edit": "form.docx", "data": {DATA}, "changes": [{{"fill": true}}]}}"#
    );
    let (bytes, told) = hieratic::render_and_warn(json.as_bytes(), &options(attached)).unwrap();
    // That is told, but not where it was.
    let told: Vec<String> = told.iter().map(ToString::to_string).collect();
    assert!(
        told.len() == 1 && told[0].starts_with("/edit: the link to the template"),
        "{told:?}"
    );
    assert!(!told[0].contains("someone") && !told[0].contains("Firm"));
    let p = Package::open(&bytes);
    let all: String = p
        .parts
        .values()
        .map(|d| String::from_utf8_lossy(d).into_owned())
        .collect();
    assert!(!all.contains("someone") && !all.contains("attachedTemplate"));
    // So is the data source of a mail merge, and nothing where nothing goes.
    let merging = changed(&form(), |name, text| {
        match name {
        "word/settings.xml" => text.replacen(
            "<w:defaultTabStop",
            r#"<w:mailMerge><w:mainDocumentType w:val="formLetters"/><w:dataType w:val="odbc"/><w:connectString w:val="Server=someone"/></w:mailMerge><w:defaultTabStop"#,
            1,
        ),
        _ => text.to_owned(),
    }
    });
    let (bytes, told) = hieratic::render_and_warn(json.as_bytes(), &options(merging)).unwrap();
    assert!(
        told.len() == 1 && told[0].path == "/edit" && told[0].message.contains("mail merge"),
        "{told:?}"
    );
    let settings = Package::open(&bytes).raw("word/settings.xml");
    assert!(!settings.contains("mailMerge") && !settings.contains("someone"));
    let (_, told) = hieratic::render_and_warn(json.as_bytes(), &options(form())).unwrap();
    assert!(told.is_empty(), "{told:?}");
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
    let odd = "which loads, runs or asks something";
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
    // The short name of one language for another.
    let file = changed(&form(), |_, text| {
        text.replacen("<w:p>", r#"<w:p xmlns:w="urn:something-else"/><w:p>"#, 1)
    });
    one_problem(file, DATA, "written in a way Hieratic does not read");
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
        {"type": "paragraph", "text": "{{#if a}}Shown for a.{{/if}} {{#if not b}}Shown without b.{{/if}}"},
        {"type": "paragraph", "text": "Between. {{#if a}}Also a.{{/if}}"},
        {"type": "table", "rows": [["{{#if a}}In a cell.{{/if}}"]]},
        {"type": "paragraph", "text": "{{#if a}}Last.{{/if}}"}]}"#;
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

fn edit(file: Vec<u8>, rest: &str) -> Result<Vec<u8>, Vec<String>> {
    let json = format!(r#"{{"hieratic": 1, "edit": "form.docx", {rest}}}"#);
    hieratic::render(json.as_bytes(), &options(file))
        .map_err(|e| e.problems().iter().map(ToString::to_string).collect())
}

#[test]
fn texts_are_exchanged_and_the_format_stays() {
    let json = r#"{"hieratic": 1,
      "page": {"footer": [{"type": "paragraph", "text": "Draft of 2026"}]},
      "content": [
        {"type": "paragraph", "text": ["The year ", {"type": "strong", "text": "20"}, "26 was good; 2026 again."]},
        {"type": "paragraph", "text": ["Alpha", {"type": "linebreak"}, "Beta and Alpha Beta"]},
        {"type": "table", "rows": [["Cell with 2026", "A to B"]]},
        {"type": "paragraph", "text": ["Note", {"type": "footnote", "content": "Seen in 2026."}]}]}"#;
    let file = hieratic::render(json.as_bytes(), &Options::default()).unwrap();
    let bytes = edit(
        file.clone(),
        r#""changes": [{"replace": {"2026": "2027", "A": "B", "B": "C", "Alpha Beta": "Gamma"}}]"#,
    )
    .unwrap_or_else(|e| panic!("{e:?}"));
    let p = Package::open(&bytes);
    p.assert_sound();
    let text = p.text();
    // Across the pieces Word cut the text into; the new text has the
    // format of the piece the old one started in.
    assert!(
        text.contains("The year 2027 was good; 2027 again."),
        "{text}"
    );
    let document = p.document();
    let bold: Vec<String> = document
        .descendants("w:r")
        .iter()
        .filter(|r| !r.descendants("w:b").is_empty())
        .map(|r| common::text_of(r))
        .collect();
    assert!(bold.contains(&"2027".to_owned()), "{bold:?}");
    // Side by side: A becomes B and B becomes C, not A to C; the longer
    // text comes first; a line break is not crossed.
    assert!(text.contains("Blpha"), "{text}");
    assert!(text.contains("Ceta and Gamma"), "{text}");
    assert!(text.contains("B to C"), "{text}");
    // Tables, footers and notes are searched as well.
    assert!(text.contains("Cell with 2027"), "{text}");
    assert_eq!(common::text_of(&p.xml("word/footer1.xml")), "Draft of 2027");
    assert!(common::text_of(&p.xml("word/footnotes.xml")).contains("Seen in 2027."));
    // Changes are made one after the other.
    let bytes = edit(
        file.clone(),
        r#""changes": [{"replace": {"2026": "2027"}}, {"replace": {"2027": "2028"}}]"#,
    )
    .unwrap();
    assert!(
        Package::open(&bytes)
            .text()
            .contains("The year 2028 was good; 2028 again.")
    );
    // A text that is nowhere is said, with its place in the request.
    let found = edit(
        file.clone(),
        r#""changes": [{"replace": {"2026": "2027"}}, {"replace": {"1999": "2000", "a/b": "c"}}]"#,
    )
    .unwrap_err();
    assert_eq!(found.len(), 2, "{found:?}");
    assert!(
        found[0].starts_with("/changes/1/replace/1999: the text \"1999\" is not in the file"),
        "{found:?}"
    );
    assert!(
        found[1].starts_with("/changes/1/replace/a~1b: "),
        "{found:?}"
    );
    // Upper and lower case count.
    assert!(edit(file.clone(), r#""changes": [{"replace": {"alpha": "x"}}]"#).is_err());
    // What nothing changes stays byte for byte.
    let before = Package::open(&file);
    let after =
        Package::open(&edit(file, r#""changes": [{"replace": {"Draft": "Copy"}}]"#).unwrap());
    for (name, data) in &before.parts {
        assert_eq!(
            after.parts[name] == *data,
            name != "word/footer1.xml",
            "{name}"
        );
    }
}

#[test]
fn filling_and_exchanging_work_together() {
    // The data is filled first; what it brings is exchanged as well, and
    // what an exchange brings is never read as a placeholder.
    let json = r#"{"hieratic": 1, "content": [
        {"type": "paragraph", "text": "Dear {{name}}, see NOTE."}]}"#;
    let file = hieratic::render(json.as_bytes(), &Options::default()).unwrap();
    let bytes = edit(
        file.clone(),
        r#""data": {"name": "Ada", "secret": "no"},
           "changes": [{"replace": {"NOTE": "\\{{secret}}", "Ada": "Bob"}}, {"fill": true}]"#,
    )
    .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(
        Package::open(&bytes).paragraphs(),
        ["Dear Bob, see {{secret}}."]
    );
    // The request itself may use the data.
    let bytes = edit(
        file.clone(),
        r#""data": {"name": "Ada", "word": "NOTE"}, "let": {"n": "1 + 1"},
           "changes": [{"fill": true}, {"replace": {"NOTE": "note {{n}} for {{name}}"}}]"#,
    )
    .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(
        Package::open(&bytes).paragraphs(),
        ["Dear Ada, see note 2 for Ada."]
    );
    // Numbers and dates are written the way of the language.
    let json = r#"{"hieratic": 1, "content": [
        {"type": "paragraph", "text": "{{ total | currency:EUR }} on {{ day | date:long }}, {{ share | percent }}"}]}"#;
    let file = hieratic::render(json.as_bytes(), &Options::default()).unwrap();
    let with = |lang: &str| {
        let rest = format!(
            r#""lang": "{lang}", "data": {{"total": 1234.5, "day": "2027-03-11", "share": 0.19}}, "changes": [{{"fill": true}}]"#
        );
        Package::open(&edit(file.clone(), &rest).unwrap_or_else(|e| panic!("{e:?}"))).paragraphs()
    };
    assert_eq!(
        with("de-DE"),
        ["1.234,50\u{a0}€ on 11. März 2027, 19\u{a0}%"]
    );
    assert_eq!(with("en-US"), ["€1,234.50 on March 11, 2027, 19%"]);
    // Data handed over from outside lies over the data of the request.
    let json = r#"{"hieratic": 1, "edit": "form.docx", "data": {"total": 1, "day": "2027-01-01", "share": 1}, "changes": [{"fill": true}]}"#;
    let mut options = options(file);
    options.data = Some(serde_json::json!({"total": 2}));
    let bytes = hieratic::render(json.as_bytes(), &options).unwrap();
    assert!(Package::open(&bytes).text().starts_with("€2.00 on"));
}
