//! What the sixth review found in filling files and in templates: each
//! finding, and that it is fixed.

mod common;

use std::time::{Duration, Instant};

use common::Package;
use hieratic::picture::solid_png;
use hieratic::zip::{ZipLimits, ZipWriter, read};
use hieratic::{Files, Options};

const NS: &str = r#"xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:pic="http://schemas.openxmlformats.org/drawingml/2006/picture" xmlns:v="urn:schemas-microsoft-com:vml" xmlns:o="urn:schemas-microsoft-com:office:office" xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006" xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math" xmlns:w14="http://schemas.microsoft.com/office/word/2010/wordml""#;
const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const HEAD: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#;

/// A Word file written by hand, part by part.
struct Raw {
    /// The name of the main part.
    main: &'static str,
    /// What stands in the body.
    body: String,
    /// The relationships of the main part, as XML.
    links: String,
    /// More content types, as XML.
    types: String,
    /// More parts.
    parts: Vec<(String, String)>,
    /// The name of the part with the relationships of the main part,
    /// if it is not the usual one.
    links_name: Option<&'static str>,
}

impl Raw {
    fn new(body: &str) -> Self {
        Self {
            main: "word/document.xml",
            body: body.to_owned(),
            links: String::new(),
            types: String::new(),
            parts: Vec::new(),
            links_name: None,
        }
    }

    fn link(mut self, id: &str, kind: &str, target: &str, outside: bool) -> Self {
        let mode = if outside {
            r#" TargetMode="External""#
        } else {
            ""
        };
        self.links.push_str(&format!(
            r#"<Relationship Id="{id}" Type="{REL}/{kind}" Target="{target}"{mode}/>"#
        ));
        self
    }

    fn part(mut self, name: &str, text: &str) -> Self {
        self.parts.push((name.to_owned(), text.to_owned()));
        self
    }

    fn file(&self) -> Vec<u8> {
        let rels = |inner: &str| {
            format!(
                r#"{HEAD}<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">{inner}</Relationships>"#
            )
        };
        let mut zip = ZipWriter::new();
        zip.add(
            "[Content_Types].xml",
            format!(
                r#"{HEAD}<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/{}" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/>{}</Types>"#,
                self.main, self.types
            )
            .as_bytes(),
        )
        .unwrap();
        zip.add(
            "_rels/.rels",
            rels(&format!(
                r#"<Relationship Id="rId1" Type="{REL}/officeDocument" Target="{}"/>"#,
                self.main
            ))
            .as_bytes(),
        )
        .unwrap();
        zip.add(
            self.main,
            format!(
                r#"{HEAD}<w:document {NS}><w:body>{}<w:sectPr><w:pgSz w:w="11906" w:h="16838"/></w:sectPr></w:body></w:document>"#,
                self.body
            )
            .as_bytes(),
        )
        .unwrap();
        let (folder, name) = self.main.rsplit_once('/').unwrap();
        let usual = format!("{folder}/_rels/{name}.rels");
        zip.add(
            self.links_name.unwrap_or(&usual),
            rels(&self.links).as_bytes(),
        )
        .unwrap();
        for (name, text) in &self.parts {
            zip.add(name, text.as_bytes()).unwrap();
        }
        zip.finish().unwrap()
    }
}

fn p(text: &str) -> String {
    format!(r#"<w:p><w:r><w:t xml:space="preserve">{text}</w:t></w:r></w:p>"#)
}

fn cell(inner: &str) -> String {
    format!(r#"<w:tc><w:tcPr><w:tcW w:w="3000" w:type="dxa"/></w:tcPr>{inner}</w:tc>"#)
}

fn table(rows: &str) -> String {
    format!(
        r#"<w:tbl><w:tblPr/><w:tblGrid><w:gridCol w:w="3000"/><w:gridCol w:w="3000"/></w:tblGrid>{rows}</w:tbl>"#
    )
}

fn row(cells: &[&str]) -> String {
    let cells: String = cells.iter().map(|c| cell(&p(c))).collect();
    format!("<w:tr>{cells}</w:tr>")
}

fn field(code: &str) -> String {
    format!(
        r#"<w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText xml:space="preserve">{code}</w:instrText></w:r><w:r><w:fldChar w:fldCharType="separate"/></w:r><w:r><w:t>x</w:t></w:r><w:r><w:fldChar w:fldCharType="end"/></w:r>"#
    )
}

fn fill(file: Vec<u8>, data: &str) -> Result<Package, Vec<String>> {
    let json = format!(
        r#"{{"hieratic": 1, "edit": "f.docx", "data": {data}, "changes": [{{"fill": true}}]}}"#
    );
    let mut files = Files::new();
    files.insert("f.docx", file);
    let options = Options {
        files,
        ..Options::default()
    };
    hieratic::render(json.as_bytes(), &options)
        .map(|bytes| Package::open(&bytes))
        .map_err(|e| e.problems().iter().map(ToString::to_string).collect())
}

fn refused(file: Vec<u8>, piece: &str) {
    let found = fill(file, r#"{"n": "v"}"#).err().unwrap_or_default();
    assert!(
        found.len() == 1 && found[0].contains(piece),
        "expected only \"{piece}\" in {found:?}"
    );
}

/// A form that is filled with `n`.
fn form(body: &str) -> Raw {
    Raw::new(&format!("{}{body}", p("{{n}}")))
}

// -- A: limits ---------------------------------------------------------------

#[test]
fn a_form_made_of_parts_that_never_end_is_read_in_one_go() {
    let forms = [
        // Paragraphs that each start a part.
        p("{{#if a}}").repeat(20_000),
        // One text that starts a part again and again.
        p(&"{{#if a}}".repeat(100_000)),
        // Braces without end.
        p(&format!("{}}}}}", "{".repeat(400_000))),
        // Pairs that are opened again and again.
        p(&format!("{}}}}}", "{{a ".repeat(100_000))),
        // Rows that each start a part.
        table(
            &format!(
                "<w:tr>{}</w:tr>",
                cell(&format!("{}{}", p("{{#if a}}"), p("x")))
            )
            .repeat(8000),
        ),
    ];
    for (i, body) in forms.iter().enumerate() {
        let start = Instant::now();
        let found = fill(Raw::new(body).file(), r#"{"a": true}"#)
            .err()
            .unwrap_or_default();
        assert!(!found.is_empty(), "form {i} was filled");
        assert!(
            start.elapsed() < Duration::from_secs(20),
            "form {i} took {:?}",
            start.elapsed()
        );
    }
}

#[test]
fn long_values_in_parts_inside_parts_stop_at_the_limit() {
    let body = p("{{#each l}}{{#each l}}{{#each l}}{{a}}{{/each}}{{/each}}{{/each}}");
    let list = vec!["1"; 60].join(",");
    let data = format!(r#"{{"l": [{list}], "a": "{}"}}"#, "x".repeat(8192));
    let start = Instant::now();
    let found = fill(Raw::new(&body).file(), &data)
        .err()
        .unwrap_or_default();
    assert!(
        found.len() == 1 && found[0].contains("the filled file would be too large"),
        "{found:?}"
    );
    assert!(
        start.elapsed() < Duration::from_secs(20),
        "{:?}",
        start.elapsed()
    );
    // One long value, many times.
    let body = p("{{a}}").repeat(300);
    let data = format!(r#"{{"a": "{}"}}"#, "x".repeat(1 << 20));
    let found = fill(Raw::new(&body).file(), &data)
        .err()
        .unwrap_or_default();
    assert!(
        found.len() == 1 && found[0].contains("the filled file would be too large"),
        "{found:?}"
    );
}

// -- B: what a file must not hold ---------------------------------------------

#[test]
fn a_part_with_another_ending_is_looked_at_all_the_same() {
    let picture = r#"<w:p><w:r><w:drawing><a:blip r:link="rId9"/></w:drawing></w:r></w:p>"#;
    let mut raw = form(picture).link("rId9", "hyperlink", "http://example.org/x.png", true);
    refused(raw.file(), "loads something from a web address");
    raw.main = "word/document.dat";
    refused(raw.file(), "loads something from a web address");
}

#[test]
fn relationships_under_a_name_in_capitals_are_not_overlooked() {
    let mut raw = form("").link("rId9", "image", "http://example.org/x.png", true);
    raw.links_name = Some("word/_rels/document.xml.RELS");
    refused(raw.file(), "written in a way Hieratic does not read");
    let raw = form("").part("word/_RELS/x.xml.rels", "<a/>");
    refused(raw.file(), "written in a way Hieratic does not read");
}

#[test]
fn files_that_take_in_other_files_or_objects_are_refused() {
    refused(
        form(r#"<w:altChunk r:id="rId5"/>"#).file(),
        "takes in another file",
    );
    refused(
        form("").link("rId5", "aFChunk", "chunk.html", false).file(),
        "takes in another file",
    );
    refused(
        form(r#"<w:p><w:subDoc r:id="rId5"/></w:p>"#).file(),
        "takes in another file",
    );
    refused(
        form(r#"<w:p><w:r><w:object><o:OLEObject Type="Embed" ProgID="Package" r:id="rId5"/></w:object></w:r></w:p>"#).file(),
        "an embedded object or a control",
    );
    refused(
        form("")
            .link("rId5", "oleObject", "embeddings/o.bin", false)
            .file(),
        "an embedded object or a control",
    );
    refused(
        form(r#"<w:p><w:r><w:pict><v:shape><v:imagedata src="http://example.org/x.png"/></v:shape></w:pict></w:r></w:p>"#).file(),
        "names an address inside a drawing",
    );
}

#[test]
fn the_template_of_the_author_goes_wherever_it_is_named() {
    let settings = format!(
        r#"{HEAD}<w:settings {NS}><mc:AlternateContent><mc:Choice Requires="w14"><w:attachedTemplate r:id="rId1"/></mc:Choice></mc:AlternateContent><w:zoom w:percent="100"/></w:settings>"#
    );
    let rels = format!(
        r#"{HEAD}<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="{REL}/hyperlink" Target="http://example.org/t.dotm" TargetMode="External"/></Relationships>"#
    );
    for name in ["settings.xml", "settings.dat"] {
        let raw = form("")
            .link("rId3", "settings", name, false)
            .part(&format!("word/{name}"), &settings)
            .part(&format!("word/_rels/{name}.rels"), &rels);
        let p = fill(raw.file(), r#"{"n": "v"}"#).unwrap_or_else(|e| panic!("{e:?}"));
        let text = String::from_utf8_lossy(&p.parts[&format!("word/{name}")]).into_owned();
        assert!(!text.contains("attachedTemplate"), "{text}");
        assert!(text.contains("w:zoom"), "{text}");
    }
}

#[test]
fn fields_are_read_as_word_reads_them() {
    let run = |inner: &str| format!("<w:r>{inner}</w:r>");
    let begin = run(r#"<w:fldChar w:fldCharType="begin"/>"#);
    let end = run(r#"<w:fldChar w:fldCharType="end"/>"#);
    let code = |text: &str| {
        run(&format!(
            r#"<w:instrText xml:space="preserve">{text}</w:instrText>"#
        ))
    };
    let para = |inner: &str| format!("<w:p>{inner}</w:p>");
    // A tab between the name and its words.
    refused(
        form(&para(&format!(
            "{begin}{}{}{}{end}",
            code("DDEAUTO"),
            run("<w:tab/>"),
            code("c:\\\\x y")
        )))
        .file(),
        "the field \"DDEAUTO\"",
    );
    // Deleted code in front of the name: read with it and without it.
    refused(
        form(&para(&format!(
            "{begin}{}{}{end}",
            run("<w:delInstrText>X</w:delInstrText>"),
            code("INCLUDEPICTURE \"http://example.org/x\"")
        )))
        .file(),
        "INCLUDEPICTURE\", which",
    );
    // A name that another field finishes.
    refused(
        form(&para(&format!(
            "{begin}{}{begin}{}{end}{}{end}",
            code("D"),
            code("QUOTE \"DEAUTO\""),
            code(" cmd")
        )))
        .file(),
        "whose name is worked out by another field",
    );
    // Too deep to be read.
    refused(
        form(&para(
            &[
                format!("{begin}{}", code("IF 1 = 1 ")).repeat(64),
                format!("{begin}{}{end}", code("DDEAUTO x")),
                end.repeat(64),
            ]
            .concat(),
        ))
        .file(),
        "too deep inside one another",
    );
    // A field nobody knows.
    refused(
        form(&para(&field("AUTOTEXT x"))).file(),
        "which Hieratic does not know",
    );
    // A link to a file.
    refused(
        form(&para(&field("HYPERLINK \"file:///c:/x.exe\""))).file(),
        "a link that goes neither to a web address",
    );
    refused(
        form(r#"<w:p><w:hyperlink r:id="rId7"><w:r><w:t>x</w:t></w:r></w:hyperlink></w:p>"#)
            .link("rId7", "hyperlink", "file:///\\\\host\\share\\x.exe", true)
            .file(),
        "a link that goes neither to a web address",
    );
    // A placeholder where Word reads commands.
    refused(
        form(&para(&format!(
            "{begin}{}{}{end}",
            code("QUOTE "),
            run("<w:t>{{n}}</w:t>")
        )))
        .file(),
        "a placeholder stands in the code of the field \"QUOTE\"",
    );
    refused(
        form(&para(&field("IF {{n}} = 1 \"a\" \"b\""))).file(),
        "a placeholder stands in the code of the field \"IF\"",
    );
    // The usual fields stay.
    let fine = form(&para(&format!(
        "{}{}{}",
        field("PAGE"),
        field("HYPERLINK \"https://example.org/\""),
        field("IF 1 = 1 \"a\" \"b\"")
    )));
    fill(fine.file(), r#"{"n": "v"}"#).unwrap_or_else(|e| panic!("{e:?}"));
}

#[test]
fn macros_are_found_by_what_the_file_says_they_are() {
    let mut raw = form("")
        .link("rId8", "vbaProject", "code.dat", false)
        .part("word/code.dat", "x");
    refused(raw.file(), "the file holds macros");
    let mut raw2 = form("").part("word/code.dat", "x");
    raw2.types = r#"<Override PartName="/word/code.dat" ContentType="application/vnd.ms-office.vbaProject"/>"#.into();
    refused(raw2.file(), "the file holds macros");
    raw.links.clear();
    raw.types = r#"<Override PartName="/word/sig.dat" ContentType="application/vnd.openxmlformats-package.digital-signature-xmlsignature+xml"/>"#.into();
    refused(raw.file(), "the file is signed");
}

#[test]
fn the_strict_form_of_the_format_hides_nothing() {
    let body = r#"<w:p><s:fldSimple xmlns:s="http://purl.oclc.org/ooxml/wordprocessingml/main" s:instr="DDEAUTO x"/></w:p>"#;
    refused(form(body).file(), "written in a way Hieratic does not read");
}

// -- D: what is written -------------------------------------------------------

/// The children of an element, by name.
fn names(e: &hieratic::xml::Element) -> Vec<String> {
    e.elements().map(|c| c.name.clone()).collect()
}

#[test]
fn a_cell_keeps_a_paragraph_and_a_table_a_row() {
    // A cell whose whole content is left out.
    let inner = format!("{}{}{}", p("{{#if x}}"), p("inner"), p("{{/if}}"));
    let body = table(&format!("<w:tr>{}</w:tr>", cell(&inner)));
    let out = fill(Raw::new(&body).file(), r#"{"x": false}"#).unwrap_or_else(|e| panic!("{e:?}"));
    let doc = out.document();
    let tc = doc.descendants("w:tc")[0];
    assert_eq!(names(tc), ["w:tcPr", "w:p"]);
    // A cell that would end with a table.
    let inner = format!(
        "{}{}{}",
        p("{{#if x}}"),
        table(&row(&["in", "side"])),
        p("{{/if}}")
    );
    let body = table(&format!("<w:tr>{}</w:tr>", cell(&inner)));
    let out = fill(Raw::new(&body).file(), r#"{"x": true}"#).unwrap_or_else(|e| panic!("{e:?}"));
    let doc = out.document();
    let tc = doc.descendants("w:tc")[0];
    assert_eq!(names(tc), ["w:tcPr", "w:tbl", "w:p"]);
    // The end of a bookmark behind the last paragraph is no block.
    let inner = format!(r#"{}<w:bookmarkEnd w:id="3"/>"#, p("{{#if x}}gone{{/if}}"));
    let body = table(&format!("<w:tr>{}</w:tr>", cell(&inner)));
    let out = fill(Raw::new(&body).file(), r#"{"x": false}"#).unwrap_or_else(|e| panic!("{e:?}"));
    let doc = out.document();
    let tc = doc.descendants("w:tc")[0];
    assert_eq!(names(tc), ["w:tcPr", "w:p", "w:bookmarkEnd"]);
    // A table whose rows are all left out goes with them.
    let body = format!(
        "{}{}",
        table(&row(&["{{#each items as it}}{{it}}", "b{{/each}}"])),
        p("after")
    );
    let out = fill(Raw::new(&body).file(), r#"{"items": []}"#).unwrap_or_else(|e| panic!("{e:?}"));
    assert!(out.document().descendants("w:tbl").is_empty());
    assert_eq!(out.paragraphs(), ["after"]);
}

#[test]
fn rows_of_a_table_in_a_cell_are_its_own() {
    let inner = table(&row(&[
        "{{#each items as it}}{{it.name}}",
        "{{it.price}}{{/each}}",
    ]));
    let body = table(&format!(
        "<w:tr>{}{}</w:tr>",
        cell(&format!("{inner}{}", p(""))),
        cell(&p("beside"))
    ));
    let data = r#"{"items": [{"name": "a", "price": 1}, {"name": "b", "price": 2}]}"#;
    let out = fill(Raw::new(&body).file(), data).unwrap_or_else(|e| panic!("{e:?}"));
    let doc = out.document();
    let tables = doc.descendants("w:tbl");
    assert_eq!(tables.len(), 2);
    // One row outside, two inside.
    assert_eq!(doc.descendants("w:tr").len(), 3);
    assert_eq!(tables[1].descendants("w:tr").len(), 2);
    assert_eq!(out.text().matches("beside").count(), 1);
}

#[test]
fn parts_of_rows_stand_inside_parts_of_rows() {
    let body = table(&format!(
        "{}{}{}",
        row(&["{{#each groups as g}}{{g.title}}", ""]),
        row(&[
            "{{#each g.items as it}}{{it.name}}",
            "{{it.price}}{{/each}}"
        ]),
        row(&["sum", "{{g.sum}}{{/each}}"])
    ));
    let data = r#"{"groups": [
        {"title": "A", "sum": 3, "items": [{"name": "a1", "price": 1}, {"name": "a2", "price": 2}]},
        {"title": "B", "sum": 5, "items": [{"name": "b1", "price": 5}]}]}"#;
    let out = fill(Raw::new(&body).file(), data).unwrap_or_else(|e| panic!("{e:?}"));
    let rows: Vec<String> = out
        .document()
        .descendants("w:tr")
        .iter()
        .map(|r| common::text_of(r))
        .collect();
    assert_eq!(rows, ["A", "a11", "a22", "sum3", "B", "b15", "sum5"]);
}

#[test]
fn a_paragraph_that_starts_a_part_takes_nothing_else_with_it() {
    // The end of a section in the paragraph of the start.
    let start = r#"<w:p><w:pPr><w:sectPr><w:pgSz w:w="16838" w:h="11906" w:orient="landscape"/></w:sectPr></w:pPr><w:r><w:t>{{#if x}}</w:t></w:r></w:p>"#;
    let body = format!("{}{start}{}{}", p("one"), p("two"), p("{{/if}}"));
    let found = fill(Raw::new(&body).file(), r#"{"x": true}"#)
        .err()
        .unwrap_or_default();
    assert!(
        found
            .iter()
            .any(|m| m.contains("{{#if x}} starts a part that does not end")),
        "{found:?}"
    );
    // A bookmark and the start of a field in the paragraph of the end.
    let end = r#"<w:p><w:bookmarkStart w:id="7" w:name="bm"/><w:r><w:t>{{/if}}</w:t></w:r><w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText> PAGE </w:instrText></w:r></w:p>"#;
    let rest = r#"<w:p><w:r><w:fldChar w:fldCharType="end"/></w:r><w:bookmarkEnd w:id="7"/></w:p>"#;
    let body = format!("{}{}{end}{rest}", p("{{#if x}}"), p("two"));
    let found = fill(Raw::new(&body).file(), r#"{"x": true}"#)
        .err()
        .unwrap_or_default();
    assert!(!found.is_empty(), "the paragraph went with what it held");
    // The mark Word leaves at the place of the last change is no reason.
    let end = r#"<w:p><w:bookmarkStart w:id="7" w:name="_GoBack"/><w:bookmarkEnd w:id="7"/><w:r><w:t>{{/if}}</w:t></w:r></w:p>"#;
    let body = format!("{}{}{end}{}", p("{{#if x}}"), p("two"), p("three"));
    let out = fill(Raw::new(&body).file(), r#"{"x": true}"#).unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(out.paragraphs(), ["two", "three"]);
}

#[test]
fn what_has_a_number_gets_one_of_its_own_in_every_copy() {
    let inner = r#"<w:p><w:ins w:id="5" w:author="A" w:date="2026-01-01T00:00:00Z"><w:r><w:t>new {{it}}</w:t></w:r></w:ins><w:permStart w:id="9" w:edGrp="everyone"/><w:r><w:t>free</w:t></w:r><w:permEnd w:id="9"/></w:p><w:sdt><w:sdtPr><w:id w:val="77"/></w:sdtPr><w:sdtContent><w:p><w:r><w:t>c</w:t></w:r></w:p></w:sdtContent></w:sdt>"#;
    let body = format!("{}{inner}{}", p("{{#each l as it}}"), p("{{/each}}"));
    let out =
        fill(Raw::new(&body).file(), r#"{"l": [1, 2, 3]}"#).unwrap_or_else(|e| panic!("{e:?}"));
    let doc = out.document();
    let ids = |name: &str, key: &str| -> Vec<String> {
        doc.descendants(name)
            .iter()
            .filter_map(|e| e.attr(key).map(str::to_owned))
            .collect()
    };
    for (name, key) in [
        ("w:ins", "w:id"),
        ("w:permStart", "w:id"),
        ("w:id", "w:val"),
    ] {
        let mut found = ids(name, key);
        assert_eq!(found.len(), 3, "{name}");
        found.sort();
        found.dedup();
        assert_eq!(found.len(), 3, "{name} has a number twice");
    }
    assert_eq!(ids("w:permStart", "w:id"), ids("w:permEnd", "w:id"));
}

#[test]
fn placeholders_where_nothing_is_filled_are_said() {
    let math = r#"<w:p><m:oMath><m:r><m:t>{{n}}</m:t></m:r></m:oMath></w:p>"#;
    let found = fill(form(math).file(), r#"{"n": "v"}"#)
        .err()
        .unwrap_or_default();
    assert!(
        found.len() == 1 && found[0].contains("{{n}} in a formula"),
        "{found:?}"
    );
    let found = fill(
        form(&format!("<w:p>{}</w:p>", field("REF {{n}}"))).file(),
        r#"{"n": "v"}"#,
    )
    .err()
    .unwrap_or_default();
    assert!(
        found.len() == 1 && found[0].contains("in the code of the field \"REF\""),
        "{found:?}"
    );
}

// -- E: what is said ----------------------------------------------------------

#[test]
fn messages_say_where_and_what() {
    // One brace too many: with what follows it.
    let found = fill(Raw::new(&p("{{{n}}}")).file(), r#"{"n": "v"}"#)
        .err()
        .unwrap_or_default();
    assert!(
        found.iter().any(|m| m.contains("no placeholder: {{{n}}}")),
        "{found:?}"
    );
    // Not a Word file at all.
    let mut files = Files::new();
    files.insert("f.docx", b"just text".to_vec());
    let options = Options {
        files,
        ..Options::default()
    };
    let json = br#"{"hieratic": 1, "edit": "f.docx", "changes": [{"fill": true}]}"#;
    let found = hieratic::render(json, &options).unwrap_err().problems();
    assert!(
        found.len() == 1 && found[0].hint.as_deref() == Some("hand over a Word document (.docx)"),
        "{found:?}"
    );
    // Data of the wrong kind stops before the file is looked at.
    let found = fill(Raw::new(&p("{{n}} {{m}}")).file(), "[1]")
        .err()
        .unwrap_or_default();
    assert_eq!(found.len(), 1, "{found:?}");
}

// -- C: templates -------------------------------------------------------------

const LETTERHEAD: &str = r##"{"hieratic": 1,
  "page": {"header": [{"type": "paragraph", "text": [{"type": "image", "src": "logo.png", "height": "12mm"}, " Muster"]}]},
  "styles": {"Firmenhinweis": {"bold": true}},
  "content": [{"type": "paragraph", "text": "The text of the template stays behind."},
              {"type": "enum", "items": ["one", "two"]}]}"##;

fn letterhead() -> Vec<u8> {
    let mut files = Files::new();
    files.insert("logo.png", solid_png(200, 100, [10, 90, 160, 255]));
    let options = Options {
        files,
        ..Options::default()
    };
    hieratic::render(LETTERHEAD.as_bytes(), &options).unwrap_or_else(|e| panic!("{e}"))
}

/// The letterhead with the text of one part changed.
fn in_part(part: &str, change: impl Fn(&str) -> String) -> Vec<u8> {
    let mut zip = ZipWriter::new();
    let mut done = false;
    for entry in read(&letterhead(), ZipLimits::default()).unwrap() {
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

fn header_with(xml: &str) -> Vec<u8> {
    in_part("word/header1.xml", |text| {
        text.replacen("<w:p>", &format!("<w:p>{xml}</w:p><w:p>"), 1)
    })
}

fn on_template(template: Vec<u8>) -> Result<Package, Vec<String>> {
    let json = br#"{"hieratic": 1, "template": "brief", "content": [{"type": "heading", "level": 1, "text": "new"}]}"#;
    let mut files = Files::new();
    files.insert("brief", template);
    let options = Options {
        files,
        ..Options::default()
    };
    hieratic::render(json, &options)
        .map(|bytes| Package::open(&bytes))
        .map_err(|e| e.problems().iter().map(ToString::to_string).collect())
}

fn not_taken(template: Vec<u8>, piece: &str) {
    let found = on_template(template).err().unwrap_or_default();
    assert!(
        found.len() == 1 && found[0].contains(piece),
        "expected only \"{piece}\" in {found:?}"
    );
}

#[test]
fn a_template_in_the_strict_form_hides_nothing() {
    not_taken(
        header_with(
            r#"<s:fldSimple xmlns:s="http://purl.oclc.org/ooxml/wordprocessingml/main" s:instr="DDEAUTO x"/>"#,
        ),
        "written in a way Hieratic does not read",
    );
}

#[test]
fn fields_of_a_template_cannot_be_dressed_up() {
    let run = |inner: &str| format!("<w:r>{inner}</w:r>");
    let begin = run(r#"<w:fldChar w:fldCharType="begin"/>"#);
    let end = run(r#"<w:fldChar w:fldCharType="end"/>"#);
    let code = |text: &str| {
        run(&format!(
            r#"<w:instrText xml:space="preserve">{text}</w:instrText>"#
        ))
    };
    // Deleted code that makes a command look like a formula.
    not_taken(
        header_with(&format!(
            "{begin}{}{}{end}",
            run("<w:delInstrText>=</w:delInstrText>"),
            code("DDEAUTO c:\\\\x")
        )),
        "holds tracked changes",
    );
    // The address of a link, and the text of a property, from a field.
    for outer in ["HYPERLINK ", "AUTHOR "] {
        not_taken(
            header_with(&format!(
                "{begin}{}{begin}{}{end}{end}",
                code(outer),
                code("QUOTE \"file:///c:/x\"")
            )),
            "takes its words from another field",
        );
    }
    // A line break in the code is a space: this is a formula, with
    // words behind the sign that mean nothing.
    on_template(header_with(&format!(
        "{begin}{}{}{}{end}",
        code("="),
        run("<w:br/>"),
        code("DDEAUTO c:\\\\x")
    )))
    .unwrap_or_else(|e| panic!("{e:?}"));
}

#[test]
fn the_packed_copy_of_an_old_drawing_stays_behind() {
    let shape = r#"<w:r><w:pict><v:rect style="width:10pt;height:10pt" o:gfxdata="UEsDBBQABgAIAAAAIQ"/></w:pict></w:r>"#;
    let out = on_template(header_with(shape)).unwrap_or_else(|e| panic!("{e:?}"));
    let header = out
        .parts
        .iter()
        .find(|(name, data)| name.contains("header") && data.windows(6).any(|w| w == b"v:rect"))
        .map(|(_, data)| String::from_utf8_lossy(data).into_owned())
        .expect("the header with the drawing");
    assert!(!header.contains("gfxdata"), "{header}");
}

#[test]
fn styles_of_a_template_with_one_name_or_none() {
    let style = |id: &str, name: &str, kind: &str| {
        format!(
            r#"<w:style w:type="{kind}" w:styleId="{id}"><w:name w:val="{name}"/><w:rPr><w:i/></w:rPr></w:style>"#
        )
    };
    let extra = format!(
        "{}{}{}{}{}",
        style("Twice", "Twice", "paragraph"),
        style("Twice", "Twice again", "paragraph"),
        style("", "No identifier", "paragraph"),
        style("Loud", "TWICE", "paragraph"),
        style("Squat", "heading 2", "character"),
    );
    let template = in_part("word/styles.xml", |text| {
        // The template has no paragraph style of that name, so the
        // character style is the only "heading 2" it brings.
        let text = text.replacen(
            r#"<w:name w:val="heading 2"/>"#,
            r#"<w:name w:val="Old two"/>"#,
            1,
        );
        assert!(text.contains("Old two"));
        text.replacen("</w:styles>", &format!("{extra}</w:styles>"), 1)
    });
    let out = on_template(template).unwrap_or_else(|e| panic!("{e:?}"));
    let styles = out.xml("word/styles.xml");
    let all: Vec<(String, String)> = styles
        .elements()
        .filter(|e| e.name == "w:style")
        .map(|e| {
            (
                e.attr("w:styleId").unwrap_or_default().to_owned(),
                e.child("w:name")
                    .and_then(|n| n.attr("w:val"))
                    .unwrap_or_default()
                    .to_owned(),
            )
        })
        .collect();
    let ids: Vec<&str> = all.iter().map(|(id, _)| id.as_str()).collect();
    let mut unique = ids.clone();
    unique.sort_unstable();
    unique.dedup();
    assert_eq!(unique.len(), ids.len(), "an identifier twice: {ids:?}");
    assert!(!ids.contains(&""), "{ids:?}");
    let mut names: Vec<String> = all.iter().map(|(_, n)| n.to_lowercase()).collect();
    let count = names.len();
    names.sort();
    names.dedup();
    assert_eq!(names.len(), count, "a name twice: {all:?}");
    assert!(
        all.iter().any(|(_, n)| n == "heading 2 (template)"),
        "{all:?}"
    );
}

#[test]
fn later_languages_of_word_are_known_by_what_they_are() {
    let template = in_part("word/styles.xml", |text| {
        let text = text.replacen(
            "<w:styles ",
            r#"<w:styles xmlns:w16x="urn:x" xmlns:w16se="http://schemas.microsoft.com/office/word/2015/wordml/symex" "#,
            1,
        );
        text.replacen(
            "</w:styles>",
            r#"<w:style w:type="paragraph" w:styleId="Odd"><w:name w:val="Odd"/><w:rPr><w16x:any w16x:a="1"/><w16se:fine/><w14:textFill xmlns:w14="http://schemas.microsoft.com/office/word/2010/wordml"><w14:blipFill><a:blip xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"/></w14:blipFill></w14:textFill></w:rPr></w:style></w:styles>"#,
            1,
        )
    });
    let out = on_template(template).unwrap_or_else(|e| panic!("{e:?}"));
    let styles = String::from_utf8_lossy(&out.parts["word/styles.xml"]).into_owned();
    assert!(!styles.contains("w16x:any"), "{styles}");
    assert!(styles.contains("w16se:fine"), "{styles}");
    // What lost a part goes whole.
    assert!(
        !styles.contains("w14:blipFill") && !styles.contains("w14:textFill"),
        "{styles}"
    );
}

#[test]
fn the_version_of_the_layout_is_read_not_looked_for() {
    let template = in_part("word/settings.xml", |text| {
        let start = text.find("<w:compat>").expect("compat");
        let end = text.find("</w:compat>").expect("compat") + "</w:compat>".len();
        format!(
            r#"{}<w:compat><w:spaceForUL w:name="compatibilityMode"/></w:compat>{}"#,
            &text[..start],
            &text[end..]
        )
    });
    let out = on_template(template).unwrap_or_else(|e| panic!("{e:?}"));
    let settings = out.xml("word/settings.xml");
    let modes: Vec<_> = settings
        .descendants("w:compatSetting")
        .into_iter()
        .filter(|e| e.attr("w:name") == Some("compatibilityMode"))
        .collect();
    assert_eq!(modes.len(), 1);
    assert_eq!(modes[0].attr("w:val"), Some("15"));
}

#[test]
fn files_of_word_2007_are_read() {
    // Word 2007 gave one of its languages another short name.
    let raw = form("");
    let file = raw.file();
    let mut zip = ZipWriter::new();
    for entry in read(&file, ZipLimits::default()).unwrap() {
        if entry.name == "word/document.xml" {
            let text = String::from_utf8(entry.data)
                .unwrap()
                .replacen("xmlns:mc=", "xmlns:ve=", 1);
            zip.add(&entry.name, text.as_bytes()).unwrap();
        } else {
            zip.add(&entry.name, &entry.data).unwrap();
        }
    }
    let out = fill(zip.finish().unwrap(), r#"{"n": "v"}"#).unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(out.paragraphs(), ["v"]);
}
