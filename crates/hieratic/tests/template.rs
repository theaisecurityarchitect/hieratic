//! A Word file as a template: what is taken over, what stays behind, and
//! what a hostile template is refused for.

mod common;

use common::Package;
use hieratic::picture::solid_png;
use hieratic::zip::{ZipLimits, ZipWriter, read};
use hieratic::{Files, Options};

const LETTERHEAD: &str = r##"{"hieratic": 1,
  "theme": {"body_font": "Georgia", "heading_font": "Arial", "accent1": "#8B1A1A"},
  "page": {"margin": {"left": "30mm", "right": "20mm", "top": "45mm", "bottom": "30mm"},
    "header": [{"type": "paragraph", "text": [{"type": "image", "src": "logo.png", "height": "12mm"}, " Muster & Söhne"]}],
    "first_header": [{"type": "paragraph", "text": [{"type": "image", "src": "logo.png", "height": "20mm"}]}],
    "footer": [{"type": "paragraph", "text": ["Page ", {"type": "page_number"}, " · ",
        {"type": "link", "to": "https://example.org/", "text": "example.org"}]}]},
  "styles": {"Firmenhinweis": {"color": "accent1", "bold": true},
             "heading1": {"color": "accent1", "size": "20pt"}},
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

/// A copy of an archive with some parts changed, added or, where the
/// change gives nothing back, left out.
fn changed(archive: &[u8], change: impl Fn(&str, &str) -> Option<String>) -> Vec<u8> {
    let mut zip = ZipWriter::new();
    for entry in read(archive, ZipLimits::default()).unwrap() {
        match std::str::from_utf8(&entry.data) {
            Ok(text) => {
                if let Some(text) = change(&entry.name, text) {
                    zip.add(&entry.name, text.as_bytes()).unwrap();
                }
            }
            Err(_) => zip.add(&entry.name, &entry.data).unwrap(),
        }
    }
    zip.finish().unwrap()
}

fn options(template: Vec<u8>) -> Options {
    let mut files = Files::new();
    files.insert("brief", template);
    files.insert("logo.png", solid_png(20, 10, [0, 0, 0, 255]));
    Options {
        files,
        ..Options::default()
    }
}

fn render_on(template: Vec<u8>, rest: &str) -> Package {
    let json = format!(r#"{{"hieratic": 1, "template": "brief", {rest}}}"#);
    let bytes =
        hieratic::render(json.as_bytes(), &options(template)).unwrap_or_else(|e| panic!("{e}"));
    let p = Package::open(&bytes);
    p.assert_sound();
    p
}

fn problems_on(template: Vec<u8>, rest: &str) -> Vec<String> {
    let json = format!(r#"{{"hieratic": 1, "template": "brief", {rest}}}"#);
    match hieratic::render(json.as_bytes(), &options(template)) {
        Ok(_) => Vec::new(),
        Err(e) => e.problems().iter().map(ToString::to_string).collect(),
    }
}

fn one_problem(template: Vec<u8>, rest: &str, piece: &str) {
    let found = problems_on(template, rest);
    assert!(
        found.len() == 1 && found[0].contains(piece),
        "expected only \"{piece}\" in {found:?}"
    );
}

const CONTENT: &str = r#""content": [{"type": "paragraph", "text": "new"}]"#;

#[test]
fn a_template_brings_its_looks() {
    let p = render_on(
        letterhead(),
        r#""lang": "de-DE", "content": [
            {"type": "heading", "level": 1, "text": "Offer"},
            {"type": "paragraph", "style": "Firmenhinweis", "text": "In a style of the template."},
            {"type": "list", "items": ["a", "b"]},
            {"type": "enum", "items": ["c", "d"]},
            {"type": "pagebreak"},
            {"type": "paragraph", "text": ["Note", {"type": "footnote", "content": "below"}]}]"#,
    );
    // The text of the template is not the text of the document.
    assert!(!p.text().contains("stays behind"), "{}", p.text());
    assert!(p.text().contains("In a style of the template."));
    // Its style is used under the identifier it has there.
    let styles = p.xml("word/styles.xml");
    let own: Vec<&str> = styles
        .descendants("w:style")
        .into_iter()
        .filter(|s| s.child("w:name").and_then(|n| n.attr("w:val")) == Some("Firmenhinweis"))
        .filter_map(|s| s.attr("w:styleId"))
        .collect();
    assert_eq!(own.len(), 1, "{own:?}");
    let document = p.document();
    assert!(
        document
            .descendants("w:pStyle")
            .iter()
            .any(|s| s.attr("w:val") == Some(own[0]))
    );
    // No identifier of a style twice.
    let mut ids = std::collections::BTreeSet::new();
    for style in styles.descendants("w:style") {
        assert!(ids.insert(style.attr("w:styleId").unwrap().to_owned()));
    }
    // The language of the document is set in the defaults of the template.
    let lang = &styles.descendants("w:docDefaults")[0].descendants("w:lang")[0];
    assert_eq!(lang.attr("w:val"), Some("de-DE"));
    // Page, theme and fonts.
    let sect = document.descendants("w:sectPr");
    let margins = &sect.last().unwrap().descendants("w:pgMar")[0];
    assert_eq!(margins.attr("w:left"), Some("1701"));
    assert_eq!(margins.attr("w:top"), Some("2551"));
    assert!(!sect.last().unwrap().descendants("w:titlePg").is_empty());
    let theme = String::from_utf8(p.parts["word/theme/theme1.xml"].clone()).unwrap();
    assert!(
        theme.contains("Georgia") && theme.contains("8B1A1A"),
        "{theme}"
    );
    // Headers and the footer with their picture and their link.
    let headers: Vec<&String> = p
        .parts
        .keys()
        .filter(|n| n.starts_with("word/header") && n.ends_with(".xml"))
        .collect();
    assert_eq!(headers.len(), 2);
    assert!(p.parts.contains_key("word/media/template1.png"));
    assert!(!p.parts.keys().any(|n| n.starts_with("word/media/image")));
    let footer = String::from_utf8(p.parts["word/_rels/footer1.xml.rels"].clone()).unwrap();
    assert!(footer.contains("https://example.org/") && footer.contains("External"));
    assert!(p.text().contains("Offer"));
    // The lists of the document get numbers behind those of the template.
    let numbering = p.xml("word/numbering.xml");
    let mut shapes = std::collections::BTreeSet::new();
    for shape in numbering.descendants("w:abstractNum") {
        assert!(shapes.insert(shape.attr("w:abstractNumId").unwrap().to_owned()));
    }
    let mut lists = std::collections::BTreeSet::new();
    for list in numbering.elements().filter(|e| e.name == "w:num") {
        assert!(lists.insert(list.attr("w:numId").unwrap().to_owned()));
        let shape = list.descendants("w:abstractNumId")[0]
            .attr("w:val")
            .unwrap();
        assert!(shapes.contains(shape), "{shape}");
    }
    assert!(lists.len() >= 3, "{lists:?}");
    for used in document.descendants("w:numId") {
        assert!(lists.contains(used.attr("w:val").unwrap()));
    }
    // Word wants every definition before the first list.
    let names: Vec<&str> = numbering.elements().map(|e| e.name.as_str()).collect();
    let first_list = names.iter().position(|n| *n == "w:num").unwrap();
    assert!(names[first_list..].iter().all(|n| *n != "w:abstractNum"));
}

#[test]
fn the_same_input_gives_the_same_file() {
    let a = hieratic::render(
        format!(r#"{{"hieratic": 1, "template": "brief", {CONTENT}}}"#).as_bytes(),
        &options(letterhead()),
    )
    .unwrap();
    let b = hieratic::render(
        format!(r#"{{"hieratic": 1, "template": "brief", {CONTENT}}}"#).as_bytes(),
        &options(letterhead()),
    )
    .unwrap();
    assert_eq!(a, b);
}

#[test]
fn a_watermark_is_set_into_the_headers_of_the_template() {
    let p = render_on(
        letterhead(),
        r#""page": {"watermark": "DRAFT"}, "content": [
            {"type": "paragraph", "text": "a"},
            {"type": "section", "page": {"watermark": false}, "content": [{"type": "paragraph", "text": "b"}]}]"#,
    );
    let mut with = 0;
    let mut without = 0;
    let mut ids = std::collections::BTreeSet::new();
    for (name, _) in p
        .parts
        .iter()
        .filter(|(n, _)| n.starts_with("word/header") && n.ends_with(".xml"))
    {
        let header = p.xml(name);
        // The picture of the template is still there.
        assert!(!header.descendants("wp:inline").is_empty(), "{name}");
        match header.descendants("v:shape").first() {
            Some(shape) => {
                with += 1;
                assert!(ids.insert(shape.attr("o:spid").unwrap().to_owned()));
            }
            None => without += 1,
        }
    }
    assert_eq!((with, without), (2, 1));
}

#[test]
fn what_the_document_says_comes_before_the_template() {
    let p = render_on(
        letterhead(),
        r#""page": {"paper": "letter", "header": [{"type": "paragraph", "text": "Own header"}]},
           "styles": {"Hinweis rot": {"extends": "Firmenhinweis", "italic": true}},
           "content": [{"type": "paragraph", "style": "Hinweis rot", "text": "x"}]"#,
    );
    let document = p.document();
    let sect = *document.descendants("w:sectPr").last().unwrap();
    assert_eq!(sect.descendants("w:pgSz")[0].attr("w:w"), Some("12240"));
    // The margins are still those of the template.
    assert_eq!(sect.descendants("w:pgMar")[0].attr("w:left"), Some("1701"));
    let own = p
        .parts
        .keys()
        .filter(|n| n.starts_with("word/header") && n.ends_with(".xml"))
        .filter(|n| common::text_of(&p.xml(n)).contains("Own header"))
        .count();
    assert_eq!(own, 1);
    let styles = p.xml("word/styles.xml");
    let new = styles
        .descendants("w:style")
        .into_iter()
        .find(|s| s.child("w:name").and_then(|n| n.attr("w:val")) == Some("Hinweis rot"))
        .expect("the new style");
    let base = new.child("w:basedOn").unwrap().attr("w:val").unwrap();
    assert!(
        styles
            .descendants("w:style")
            .iter()
            .any(|s| s.attr("w:styleId") == Some(base)
                && s.child("w:name").and_then(|n| n.attr("w:val")) == Some("Firmenhinweis"))
    );
}

#[test]
fn the_looks_stay_those_of_the_template() {
    let t = letterhead;
    one_problem(
        t(),
        &format!(r#""theme": {{"accent1": "red"}}, {CONTENT}"#),
        "come from the template",
    );
    one_problem(
        t(),
        &format!(r#""font": "Arial", {CONTENT}"#),
        "comes from the template",
    );
    one_problem(
        t(),
        &format!(r#""justify": true, {CONTENT}"#),
        "comes from the template",
    );
    one_problem(
        t(),
        &format!(r#""styles": {{"heading1": {{"bold": true}}}}, {CONTENT}"#),
        "has the style \"heading1\" already",
    );
    one_problem(
        t(),
        &format!(r#""styles": {{"heading": {{"numbering": "1.1"}}}}, {CONTENT}"#),
        "several styles of the template",
    );
    one_problem(
        t(),
        &format!(r#""styles": {{"firmenhinweis": {{"bold": true}}}}, {CONTENT}"#),
        "has the style \"firmenhinweis\" already",
    );
    one_problem(
        t(),
        r#""content": [{"type": "paragraph", "style": "Firmenhinweiss", "text": "x"}]"#,
        "Firmenhinweis",
    );
    assert!(problems_on(t(), &format!(r#""lang": "de-DE", {CONTENT}"#)).is_empty());
}

#[test]
fn a_template_that_cannot_be_read_is_one_problem() {
    let content = r#""content": [{"type": "paragraph", "style": "Firmenhinweis", "text": "x"}]"#;
    let json = format!(r#"{{"hieratic": 1, "template": "other", {content}}}"#);
    let found: Vec<String> = hieratic::render(json.as_bytes(), &options(letterhead()))
        .unwrap_err()
        .problems()
        .iter()
        .map(ToString::to_string)
        .collect();
    assert!(
        found.len() == 1 && found[0].contains("no file named \"other\""),
        "{found:?}"
    );
    one_problem(b"not a zip at all".to_vec(), content, "cannot be read");
    one_problem(
        [&[0xD0u8, 0xCF, 0x11, 0xE0][..], &[0; 600]].concat(),
        content,
        "old Word file",
    );
    one_problem(solid_png(4, 4, [0, 0, 0, 255]), content, "cannot be read");
    // An archive that is no Word file.
    let mut zip = ZipWriter::new();
    zip.add("hello.txt", b"hello").unwrap();
    one_problem(zip.finish().unwrap(), content, "not a Word document");
    let json = r#"{"hieratic": 1, "template": 7, "content": []}"#;
    let found = hieratic::render(json.as_bytes(), &options(letterhead())).unwrap_err();
    assert_eq!(found.problems().len(), 1);
}

/// The letterhead with something put into its usual header.
fn header_with(xml: &str) -> Vec<u8> {
    changed(&letterhead(), |name, text| {
        Some(
            if name == "word/header1.xml" || name == "word/header2.xml" {
                text.replacen("<w:p>", &format!("<w:p>{xml}</w:p><w:p>"), 1)
            } else {
                text.to_owned()
            },
        )
    })
}

fn field(code: &str) -> String {
    format!(
        r#"<w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText xml:space="preserve">{code}</w:instrText></w:r><w:r><w:fldChar w:fldCharType="separate"/></w:r><w:r><w:t>x</w:t></w:r><w:r><w:fldChar w:fldCharType="end"/></w:r>"#
    )
}

#[test]
fn fields_that_load_or_run_are_refused() {
    for code in [
        r#" INCLUDETEXT "\\\\server\\share\\x.docx" "#,
        r#" INCLUDEPICTURE "http://evil.example/x.png" \d "#,
        r#" DDEAUTO cmd "/c calc" "#,
        r#" LINK Excel.Sheet.8 "C:\\x.xls" "#,
        r#" MACROBUTTON AutoOpen click "#,
        r#" HYPERLINK "file:///etc/passwd" "#,
        r#" HYPERLINK "javascript:alert(1)" "#,
        r#" HYPERLINK \l "here" "\\\\server\\share" "#,
        r#" hyperlink ms-msdt:/id "#,
        r#" FILLIN "Your password?" "#,
        r#" DATABASE \d "C:\\x.mdb" "#,
    ] {
        let found = problems_on(header_with(&field(code)), CONTENT);
        assert_eq!(found.len(), 1, "{code}: {found:?}");
        assert!(found[0].starts_with("/template: "), "{found:?}");
    }
    // The code cut into pieces, and written the short way.
    let cut = r#"<w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText> INCLUDE</w:instrText></w:r><w:r><w:instrText>TEXT "x" </w:instrText></w:r><w:r><w:fldChar w:fldCharType="end"/></w:r>"#;
    assert_eq!(problems_on(header_with(cut), CONTENT).len(), 1);
    let short = r#"<w:fldSimple w:instr=" INCLUDETEXT &quot;x&quot; "><w:r><w:t>x</w:t></w:r></w:fldSimple>"#;
    assert_eq!(problems_on(header_with(short), CONTENT).len(), 1);
    // A name made up by a field inside.
    let nested = format!(
        r#"<w:r><w:fldChar w:fldCharType="begin"/></w:r>{}<w:r><w:instrText> "x" </w:instrText></w:r><w:r><w:fldChar w:fldCharType="end"/></w:r>"#,
        field(r#" QUOTE "INCLUDETEXT" "#)
    );
    let found = problems_on(header_with(&nested), CONTENT);
    assert!(
        found.len() == 1 && found[0].contains("worked out by another field"),
        "{found:?}"
    );
    // A field that never ends.
    let open = r#"<w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText> DDE x </w:instrText></w:r>"#;
    assert_eq!(problems_on(header_with(open), CONTENT).len(), 1);
    // Fields that only show something stay.
    for code in [
        " PAGE ",
        " NUMPAGES \\* Arabic ",
        r#" DATE \@ "d MMMM yyyy" "#,
        r#" HYPERLINK "https://example.org/a?b=c" \o "tip" "#,
        r#" HYPERLINK \l "bookmark" "#,
        r#" STYLEREF "heading 1" "#,
        " = 2 + 2 ",
    ] {
        let found = problems_on(header_with(&field(code)), CONTENT);
        assert!(found.is_empty(), "{code}: {found:?}");
    }
    let inner = format!(
        r#"<w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText> IF </w:instrText></w:r>{}<w:r><w:instrText> = 1 "a" "b" </w:instrText></w:r><w:r><w:fldChar w:fldCharType="end"/></w:r>"#,
        field(" PAGE ")
    );
    assert!(problems_on(header_with(&inner), CONTENT).is_empty());
}

#[test]
fn nothing_reaches_outside_the_file() {
    // A picture that is loaded from the net.
    let linked = changed(&letterhead(), |name, text| {
        Some(if name == "word/_rels/header1.xml.rels" {
            text.replace(
                r#"Target="media/image1.png""#,
                r#"Target="http://evil.example/track.png" TargetMode="External""#,
            )
        } else {
            text.to_owned()
        })
    });
    let found = problems_on(linked, CONTENT);
    assert!(
        found.len() == 1 && found[0].contains("outside the file"),
        "{found:?}"
    );
    // Something that is no picture.
    let object = changed(&letterhead(), |name, text| {
        Some(if name == "word/_rels/header1.xml.rels" {
            text.replace("relationships/image", "relationships/oleObject")
        } else {
            text.to_owned()
        })
    });
    let found = problems_on(object, CONTENT);
    assert!(
        found.len() == 1 && found[0].contains("such as an embedded object"),
        "{found:?}"
    );
    // A link to a file on the reader's machine.
    let local = changed(&letterhead(), |name, text| {
        Some(if name == "word/_rels/footer1.xml.rels" {
            text.replace(
                "https://example.org/",
                "file:///C:/Windows/System32/calc.exe",
            )
        } else {
            text.to_owned()
        })
    });
    let found = problems_on(local, CONTENT);
    assert!(
        found.len() == 1 && found[0].contains("not a web address"),
        "{found:?}"
    );
    // A picture that points out of the archive, or at nothing.
    for target in [
        "../../../etc/passwd",
        "media/none.png",
        "/word/document.xml",
    ] {
        let astray = changed(&letterhead(), |name, text| {
            Some(if name == "word/_rels/header1.xml.rels" {
                text.replace("media/image1.png", target)
            } else {
                text.to_owned()
            })
        });
        let found = problems_on(astray, CONTENT);
        assert_eq!(found.len(), 1, "{target}: {found:?}");
    }
    // An old drawing with an address of its own.
    for drawing in [
        r#"<w:r><w:pict><v:shape id="x" style="width:10pt;height:10pt"><v:imagedata src="http://evil.example/x.png"/></v:shape></w:pict></w:r>"#,
        r#"<w:r><w:pict><v:shape id="x" href="file:///etc/passwd" style="width:10pt;height:10pt"/></w:pict></w:r>"#,
        r#"<w:r><w:pict><v:shape id="x" style="width:10pt;height:10pt"><v:imagedata o:href="\\server\share\x.png"/></v:shape></w:pict></w:r>"#,
        r#"<w:r><w:object><o:OLEObject Type="Embed" ProgID="Package"/></w:object></w:r>"#,
    ] {
        let found = problems_on(header_with(drawing), CONTENT);
        assert_eq!(found.len(), 1, "{drawing}: {found:?}");
    }
    // A reference to a relationship the part does not have.
    let dangling = r#"<w:r><w:pict><v:shape id="x" style="width:10pt;height:10pt"><v:imagedata r:id="rId99"/></v:shape></w:pict></w:r>"#;
    assert_eq!(problems_on(header_with(dangling), CONTENT).len(), 1);
}

#[test]
fn settings_that_name_files_or_people_stay_behind() {
    let template = changed(&letterhead(), |name, text| {
        Some(match name {
            "word/settings.xml" => text.replacen(
                "<w:defaultTabStop",
                r#"<w:attachedTemplate r:id="rId1" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"/><w:documentProtection w:edit="readOnly" w:enforcement="1"/><w:defaultTabStop"#,
                1,
            )
            .replace(r#"<w:defaultTabStop w:val="720"/>"#, r#"<w:defaultTabStop w:val="567"/><w:autoHyphenation/><w:docVars><w:docVar w:name="secret" w:val="x"/></w:docVars><w:rsids><w:rsidRoot w:val="00AA11BB"/></w:rsids>"#),
            _ => text.to_owned(),
        })
    });
    // The relationship of the settings points at a file on a server.
    let mut zip = ZipWriter::new();
    for entry in read(&template, ZipLimits::default()).unwrap() {
        zip.add(&entry.name, &entry.data).unwrap();
    }
    zip.add(
        "word/_rels/settings.xml.rels",
        br#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/attachedTemplate" Target="\\server\share\evil.dotm" TargetMode="External"/></Relationships>"#,
    )
    .unwrap();
    let p = render_on(zip.finish().unwrap(), CONTENT);
    let settings = String::from_utf8(p.parts["word/settings.xml"].clone()).unwrap();
    for gone in [
        "attachedTemplate",
        "docVar",
        "rsid",
        "documentProtection",
        "server",
    ] {
        assert!(!settings.contains(gone), "{gone}: {settings}");
    }
    assert!(
        settings.contains(r#"<w:defaultTabStop w:val="567"/>"#),
        "{settings}"
    );
    assert!(settings.contains("<w:autoHyphenation/>"), "{settings}");
    assert!(!p.parts.contains_key("word/_rels/settings.xml.rels"));
    assert!(
        !p.parts
            .keys()
            .any(|n| n.contains("vba") || n.contains("customXml"))
    );
}

#[test]
fn styles_are_known_by_the_name_word_gives_them() {
    // A German Word names the identifiers in German; the names stay.
    let german = changed(&letterhead(), |name, text| {
        Some(match name {
            "word/styles.xml" => text
                .replace(r#"w:styleId="Heading1""#, r#"w:styleId="berschrift1""#)
                .replace(r#"w:val="Heading1""#, r#"w:val="berschrift1""#)
                .replace(r#"w:styleId="Normal""#, r#"w:styleId="Standard""#)
                .replace(r#"w:val="Normal""#, r#"w:val="Standard""#)
                .replace(
                    r#"<w:name w:val="Standard"/>"#,
                    r#"<w:name w:val="Normal"/>"#,
                )
                .replace(
                    r#"w:styleId="TableNormal""#,
                    r#"w:styleId="NormaleTabelle""#,
                )
                .replace(r#"w:val="TableNormal""#, r#"w:val="NormaleTabelle""#),
            _ => text.to_owned(),
        })
    });
    let p = render_on(
        german,
        r#""content": [{"type": "heading", "level": 1, "text": "Titel"},
                       {"type": "table", "rows": [["a"]]}]"#,
    );
    let styles = p.xml("word/styles.xml");
    let named = |id: &str| -> Vec<String> {
        styles
            .descendants("w:style")
            .into_iter()
            .filter(|s| s.attr("w:styleId") == Some(id))
            .filter_map(|s| Some(s.child("w:name")?.attr("w:val")?.to_owned()))
            .collect()
    };
    assert_eq!(named("Heading1"), ["heading 1"]);
    assert_eq!(named("Normal"), ["Normal"]);
    assert_eq!(named("TableNormal"), ["Normal Table"]);
    assert!(
        named("berschrift1").is_empty() && named("Standard").is_empty(),
        "{:?} {:?}",
        named("berschrift1"),
        named("Standard")
    );
    // The colour the template gave its heading is still there.
    let heading = styles
        .descendants("w:style")
        .into_iter()
        .find(|s| s.attr("w:styleId") == Some("Heading1"))
        .unwrap();
    assert_eq!(
        heading.child("w:basedOn").unwrap().attr("w:val"),
        Some("Normal")
    );
    assert_eq!(heading.descendants("w:sz")[0].attr("w:val"), Some("40"));
}

#[test]
fn files_written_another_way_are_read() {
    // The strict form, other short names and UTF-16 say the same.
    let usual = render_on(letterhead(), CONTENT);
    let strict = changed(&letterhead(), |_, text| {
        Some(
            text.replace(
                "http://schemas.openxmlformats.org/wordprocessingml/2006/main",
                "http://purl.oclc.org/ooxml/wordprocessingml/main",
            )
            .replace(
                "http://schemas.openxmlformats.org/officeDocument/2006/relationships",
                "http://purl.oclc.org/ooxml/officeDocument/relationships",
            ),
        )
    });
    let prefixed = changed(&letterhead(), |name, text| {
        Some(if name == "word/styles.xml" {
            text.replace("xmlns:w=", "xmlns:ns0=").replace("w:", "ns0:")
        } else {
            text.to_owned()
        })
    });
    for file in [strict, prefixed] {
        let p = render_on(file, CONTENT);
        for name in ["word/styles.xml", "word/document.xml", "word/header1.xml"] {
            assert_eq!(p.xml(name), usual.xml(name), "{name}");
        }
    }
    // Broken XML, and an entity that grows.
    let broken = changed(&letterhead(), |name, text| {
        Some(if name == "word/styles.xml" {
            text.replace("</w:styles>", "")
        } else {
            text.to_owned()
        })
    });
    assert_eq!(problems_on(broken, CONTENT).len(), 1);
    let bomb = changed(&letterhead(), |name, text| {
        Some(if name == "word/header1.xml" {
            text.replacen(
                "<w:hdr",
                r#"<!DOCTYPE x [<!ENTITY a "aaaaaaaaaa"><!ENTITY b "&a;&a;&a;&a;&a;&a;&a;&a;">]><w:hdr"#,
                1,
            )
        } else {
            text.to_owned()
        })
    });
    assert_eq!(problems_on(bomb, CONTENT).len(), 1);
    // A template without styles, lists or headers is still a template.
    let bare = changed(&letterhead(), |name, text| {
        match name {
            "word/styles.xml" | "word/numbering.xml" | "word/settings.xml" | "word/fontTable.xml" => None,
            n if n.starts_with("word/header") || n.starts_with("word/footer") || n.starts_with("word/theme") => None,
            "word/_rels/document.xml.rels" => Some(
                r#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"/>"#.to_owned(),
            ),
            "word/document.xml" => Some(
                r#"<?xml version="1.0"?><w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p/><w:sectPr><w:pgSz w:w="12240" w:h="15840"/></w:sectPr></w:body></w:document>"#.to_owned(),
            ),
            _ => Some(text.to_owned()),
        }
    });
    let p = render_on(
        bare,
        r#""content": [{"type": "heading", "level": 1, "text": "T"}, {"type": "list", "items": ["a"]}]"#,
    );
    assert_eq!(
        p.document().descendants("w:pgSz")[0].attr("w:w"),
        Some("12240")
    );
}

#[test]
fn list_styles_of_the_template_are_used_by_name() {
    let options = |file: &[u8]| {
        let mut files = hieratic::Files::new();
        files.insert("t.docx", file.to_vec());
        hieratic::Options {
            files,
            ..hieratic::Options::default()
        }
    };
    let template = hieratic::render(
        r#"{"hieratic": 1, "styles": {
            "Clauses": {"kind": "list", "levels": [{"numbering": "§ 1"}, {"numbering": "(a)"}]}},
            "content": []}"#
            .as_bytes(),
        &options(b""),
    )
    .unwrap();
    // A paragraph style tied to the second level, as company templates do.
    let template = common::in_part(&template, "word/numbering.xml", |text| {
        let at = text.rfind("(%2)").unwrap();
        let at = text[..at].rfind("<w:lvlText").unwrap();
        format!("{}<w:pStyle w:val=\"Quote\"/>{}", &text[..at], &text[at..])
    });
    let made = |content: &str| {
        let json = format!(r#"{{"hieratic": 1, "template": "t.docx", "content": {content}}}"#);
        hieratic::render(json.as_bytes(), &options(&template))
    };
    let file = made(
        r#"[{"type": "enum", "style": "Clauses", "items": ["a", ["b", {"type": "enum", "items": ["c"]}]]},
            {"type": "enum", "style": "Clauses", "start": 4, "items": ["d"]}]"#,
    )
    .unwrap();
    let p = common::Package::open(&file);
    p.assert_sound();
    let numbering = p.xml("word/numbering.xml");
    let clauses: Vec<_> = numbering
        .elements()
        .filter(|e| e.name == "w:abstractNum" && e.child("w:styleLink").is_some())
        .collect();
    assert_eq!(clauses.len(), 1);
    let id = clauses[0].attr("w:abstractNumId").unwrap();
    let document = p.document();
    let used: Vec<(String, String, String)> = document
        .descendants("w:p")
        .iter()
        .filter_map(|p| {
            let pr = p.child("w:pPr")?;
            let num = pr.child("w:numPr")?;
            let val = |e: Option<&hieratic::xml::Element>| {
                e.and_then(|e| e.attr("w:val"))
                    .unwrap_or_default()
                    .to_owned()
            };
            Some((
                val(num.child("w:numId")),
                val(num.child("w:ilvl")),
                val(pr.child("w:pStyle")),
            ))
        })
        .collect();
    assert_eq!(used.len(), 4);
    assert_eq!(used[0].0, used[1].0);
    assert_ne!(used[0].0, used[3].0);
    assert_eq!((used[2].1.as_str(), used[2].2.as_str()), ("1", "Quote"));
    // Each list leads to the definition of the template and begins anew.
    for (list, start) in [(&used[0].0, "1"), (&used[3].0, "4")] {
        let num = numbering
            .elements()
            .find(|e| e.name == "w:num" && e.attr("w:numId") == Some(list.as_str()))
            .unwrap();
        assert_eq!(
            num.child("w:abstractNumId").unwrap().attr("w:val"),
            Some(id)
        );
        let first = num.descendants("w:startOverride");
        assert_eq!(first[0].attr("w:val"), Some(start));
    }
    let e = made(r#"[{"type": "paragraph", "style": "Clauses", "text": "x"}]"#).unwrap_err();
    assert!(e.problems()[0].to_string().contains("is a list style"));
    let e = made(r#"[{"type": "list", "style": "Nothing", "items": ["x"]}]"#).unwrap_err();
    assert!(e.problems()[0].to_string().contains("no style named"));
}

/// A template whose list style has bullets drawn from pictures: the first
/// level as older versions of Word write it, the second as newer ones do.
fn with_picture_bullets() -> Vec<u8> {
    let json = r#"{"hieratic": 1, "styles": {"Ticks": {"kind": "list",
        "levels": [{"marker": "x"}, {"marker": "y"}, {"marker": "z"}]}},
        "content": [{"type": "list", "style": "Ticks", "items": ["a"]}]}"#;
    let file = hieratic::render(json.as_bytes(), &Options::default()).unwrap();
    let bullets = r#"xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:v="urn:schemas-microsoft-com:vml" xmlns:o="urn:schemas-microsoft-com:office:office" xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:pic="http://schemas.openxmlformats.org/drawingml/2006/picture"><w:numPicBullet w:numPicBulletId="4"><w:pict><v:shape id="s" style="width:11.5pt;height:10pt" o:bullet="t" onmouseover="x"><v:imagedata r:id="rId7" o:title="C:\Users\somebody\tick"/></v:shape></w:pict></w:numPicBullet><w:numPicBullet w:numPicBulletId="5"><w:drawing><wp:inline><wp:extent cx="127000" cy="127000"/><a:graphic><a:graphicData uri="p"><pic:pic><pic:blipFill><a:blip r:embed="rId8"/></pic:blipFill></pic:pic></a:graphicData></a:graphic></wp:inline></w:drawing></w:numPicBullet><w:numPicBullet w:numPicBulletId="6"><w:pict><v:shape><v:imagedata r:id="rId9"/></v:shape></w:pict></w:numPicBullet><w:abstractNum "#;
    let file = common::in_part(&file, "word/numbering.xml", |t| {
        let mut t = t.replacen("><w:abstractNum ", &format!(" {bullets}"), 1);
        for (sign, id) in [("x", 4), ("y", 5), ("z", 6)] {
            let level = format!(r#"<w:lvlText w:val="{sign}"/>"#);
            t = t.replace(
                &level,
                &format!(r#"{level}<w:lvlPicBulletId w:val="{id}"/>"#),
            );
        }
        t
    });
    let mut zip = hieratic::zip::ZipWriter::new();
    for e in hieratic::zip::read(&file, hieratic::zip::ZipLimits::default()).unwrap() {
        let data = if e.name == "[Content_Types].xml" {
            let text = String::from_utf8(e.data).unwrap();
            text.replacen(
                "<Default ",
                r#"<Default Extension="png" ContentType="image/png"/><Default "#,
                1,
            )
            .into_bytes()
        } else {
            e.data
        };
        zip.add(&e.name, &data).unwrap();
    }
    let image = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/image";
    zip.add(
        "word/_rels/numbering.xml.rels",
        format!(
            r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId7" Type="{image}" Target="media/tick.png"/><Relationship Id="rId8" Type="{image}" Target="media/tick.png"/><Relationship Id="rId9" Type="{image}" Target="https://example.org/spy.png" TargetMode="External"/></Relationships>"#
        )
        .as_bytes(),
    )
    .unwrap();
    let png = include_bytes!("../../../examples/assets/logo.png");
    zip.add("word/media/tick.png", png).unwrap();
    zip.finish().unwrap()
}

#[test]
fn bullets_drawn_from_pictures_come_along() {
    let mut files = Files::new();
    files.insert("t.docx", with_picture_bullets());
    let options = Options {
        files,
        ..Options::default()
    };
    let json = r#"{"hieratic": 1, "template": "t.docx", "content": [{"type": "list", "style": "Ticks",
        "items": ["one", ["two", {"type": "list", "items": ["three"]}]]}]}"#;
    let bytes = hieratic::render(json.as_bytes(), &options).unwrap_or_else(|e| panic!("{e}"));
    let p = Package::open(&bytes);
    p.assert_sound();
    let numbering = p.xml("word/numbering.xml");
    let bullets = numbering.descendants("w:numPicBullet");
    assert_eq!(bullets.len(), 2);
    let styles: Vec<&str> = bullets
        .iter()
        .map(|b| b.descendants("v:shape")[0].attr("style").unwrap())
        .collect();
    assert_eq!(
        styles,
        ["width:11.5pt;height:10pt", "width:10pt;height:10pt"]
    );
    // The first two levels have them; the third falls back to its sign, for
    // its picture would be loaded from the web.
    let used: std::collections::BTreeSet<&str> = numbering
        .descendants("w:lvlPicBulletId")
        .iter()
        .map(|e| e.attr("w:val").unwrap())
        .collect();
    assert_eq!(used.into_iter().collect::<Vec<_>>(), ["4", "5"]);
    // Nothing else of the template stands in them, and the picture is there
    // once.
    for (name, data) in &p.parts {
        let text = String::from_utf8_lossy(data);
        for word in ["somebody", "onmouseover", "example.org"] {
            assert!(!text.contains(word), "{word} in {name}");
        }
    }
    let media = p.parts.keys().filter(|n| n.starts_with("word/media/"));
    assert_eq!(media.count(), 1);
}

/// A template with a cover on its side, a part with two columns and the
/// usual pages.
fn three_sections(change: impl Fn(&str, &str) -> Option<String>) -> Vec<u8> {
    let json = r##"{"hieratic": 1, "page": {"margin": "30mm", "header": "usual head", "footer": "usual foot"},
      "content": [
        {"type": "section", "content": "a", "page": {"landscape": true, "margin": "10mm",
            "header": [], "footer": [], "first_header": ["first ", {"type": "image", "src": "logo.png", "height": "9mm"}],
            "first_footer": "first foot"}},
        {"type": "section", "content": "b", "page": {"columns": 2, "header": "columns head"}},
        {"type": "paragraph", "text": "c"}]}"##;
    let mut files = Files::new();
    files.insert("logo.png", solid_png(20, 10, [0, 0, 0, 255]));
    let options = Options {
        files,
        ..Options::default()
    };
    let made = hieratic::render(json.as_bytes(), &options).unwrap_or_else(|e| panic!("{e}"));
    changed(&made, change)
}

/// What the headers and footers of each section say, by their kind.
fn heads(p: &Package) -> Vec<Vec<String>> {
    let rels = p.xml("word/_rels/document.xml.rels");
    let document = p.document();
    let mut out = Vec::new();
    for sect in document.descendants("w:sectPr") {
        let mut here = Vec::new();
        for e in sect.elements().filter(|e| e.name.ends_with("Reference")) {
            let id = e.attr("r:id");
            let rel = rels.elements().find(|r| r.attr("Id") == id).unwrap();
            let part = p.xml(&format!("word/{}", rel.attr("Target").unwrap()));
            here.push(format!(
                "{} {}: {}",
                e.attr("w:type").unwrap(),
                e.name
                    .trim_start_matches("w:")
                    .trim_end_matches("Reference"),
                common::text_of(&part)
            ));
        }
        out.push(here);
    }
    out
}

#[test]
fn any_section_of_a_template_can_be_used() {
    let same = |_: &str, text: &str| Some(text.to_owned());
    let content = r#""page": {"watermark": "DRAFT"}, "content": [
        {"type": "section", "cover": true, "page": {"template_section": 1}, "content": "cover"},
        {"type": "paragraph", "text": "usual"},
        {"type": "section", "page": {"template_section": 2, "footer": "own"}, "content": "columns"},
        {"type": "paragraph", "text": "usual again"}]"#;
    let p = render_on(three_sections(same), content);
    let all = heads(&p);
    assert_eq!(all.len(), 4, "{all:?}");
    assert!(
        all[0].contains(&"first header: first ".to_owned()),
        "{all:?}"
    );
    assert!(
        all[0].contains(&"first footer: first foot".to_owned()),
        "{all:?}"
    );
    assert!(!all[0].iter().any(|t| t.contains("usual")), "{all:?}");
    for usual in [&all[1], &all[3]] {
        assert!(
            usual.contains(&"default header: usual head".to_owned()),
            "{all:?}"
        );
        assert!(
            usual.contains(&"default footer: usual foot".to_owned()),
            "{all:?}"
        );
    }
    assert!(
        all[2].contains(&"default header: columns head".to_owned()),
        "{all:?}"
    );
    assert!(
        all[2].contains(&"default footer: own".to_owned()),
        "{all:?}"
    );
    let document = p.document();
    let sects = document.descendants("w:sectPr");
    let paper = |i: usize| sects[i].child("w:pgSz").unwrap().attr("w:orient");
    assert_eq!((paper(0), paper(1)), (Some("landscape"), None));
    let columns = |i: usize| {
        sects[i]
            .child("w:cols")
            .and_then(|c| c.attr("w:num").map(str::to_owned))
    };
    assert_eq!(columns(2).as_deref(), Some("2"));
    assert_ne!(columns(3).as_deref(), Some("2"));
    // The word behind the text is that of the document, but not on the cover.
    let marked = p.parts.iter().filter(|(name, data)| {
        name.starts_with("word/header") && String::from_utf8_lossy(data).contains("DRAFT")
    });
    assert_eq!(marked.count(), 2);

    // For the whole document.
    let p = render_on(
        three_sections(same),
        &format!(r#""page": {{"template_section": 2}}, {CONTENT}"#),
    );
    assert!(heads(&p)[0].contains(&"default header: columns head".to_owned()));
}

#[test]
fn sections_that_are_not_there_are_named() {
    let same = |_: &str, text: &str| Some(text.to_owned());
    let with = |n: &str| format!(r#""page": {{"template_section": {n}}}, {CONTENT}"#);
    for n in ["0", "4", "4294967295"] {
        one_problem(three_sections(same), &with(n), "has 3 sections");
    }
    one_problem(letterhead(), &with("2"), "only one section");
    let alone = format!(r#"{{"hieratic": 1, {}}}"#, with("1"));
    let error = hieratic::render(alone.as_bytes(), &Options::default()).unwrap_err();
    assert!(error.to_string().contains("no template"), "{error}");
    // What is wrong with a section counts when it is asked for.
    let spoiled = |name: &str, text: &str| {
        Some(
            if name.starts_with("word/header") && text.contains("columns head") {
                "<w:ftr/>".to_owned()
            } else {
                text.to_owned()
            },
        )
    };
    assert!(problems_on(three_sections(spoiled), CONTENT).is_empty());
    one_problem(
        three_sections(spoiled),
        &with("2"),
        "section 2 of the template cannot be used",
    );
}

#[test]
fn lists_in_lists_keep_their_pictures_in_a_changed_file() {
    let json = r#"{"hieratic": 1, "edit": "brief", "changes": [{"after": 1, "content": [
        {"type": "list", "items": ["a", ["b", {"type": "list", "style": "Ticks", "items": ["c"]}]]}]}]}"#;
    // The same number written another way.
    let file = changed(&with_picture_bullets(), |name, text| {
        Some(if name == "word/_rels/numbering.xml.rels" {
            text.replace(
                "https://example.org/spy.png\" TargetMode=\"External\"",
                "media/tick.png\"",
            )
        } else if name == "word/numbering.xml" {
            text.replace(
                r#"<w:lvlPicBulletId w:val="4"/>"#,
                r#"<w:lvlPicBulletId w:val="04"/>"#,
            )
        } else {
            text.to_owned()
        })
    });
    let before = |bytes: &[u8]| {
        let numbering = Package::open(bytes).xml("word/numbering.xml");
        numbering.descendants("w:lvlPicBulletId").len()
    };
    let count = before(&file);
    let bytes =
        hieratic::render(json.as_bytes(), &options(file.clone())).unwrap_or_else(|e| panic!("{e}"));
    assert!(before(&bytes) > count, "{count}");
    let p = render_on(
        file,
        r#""content": [{"type": "list", "style": "Ticks", "items": ["one"]}]"#,
    );
    let numbering = p.xml("word/numbering.xml");
    let used = numbering.descendants("w:lvlPicBulletId");
    assert!(used.iter().any(|e| e.attr("w:val") == Some("4")));
}

#[test]
fn the_pages_of_a_template_keep_their_borders_numbers_and_columns() {
    let change = |name: &str, text: &str| {
        let more = "<w:pgBorders w:offsetFrom=\"page\"><w:top w:val=\"single\" w:sz=\"8\" w:space=\"24\" w:color=\"FF0000\" r:id=\"rId1\"/><w:left w:val=\"custom\" w:sz=\"8\"/></w:pgBorders>\
            <w:lnNumType w:countBy=\"5\" w:restart=\"continuous\"/><w:pgNumType w:fmt=\"upperRoman\" w:start=\"7\"/>\
            <w:cols w:num=\"2\" w:sep=\"1\" w:equalWidth=\"0\"><w:col w:w=\"2000\" w:space=\"300\"/><w:col w:w=\"5000\"/></w:cols>\
            <w:vAlign w:val=\"center\"/><w:docGrid w:type=\"lines\" w:linePitch=\"360\"/></w:sectPr>";
        if name != "word/document.xml" {
            return Some(text.to_owned());
        }
        let at = text.rfind("<w:cols").unwrap();
        Some(format!(
            "{}{more}{}",
            &text[..at],
            &text[text.rfind("</w:sectPr>").unwrap() + 11..]
        ))
    };
    let p = render_on(three_sections(change), CONTENT);
    let document = p.document();
    let sect = document.descendants("w:sectPr")[0].clone();
    let mut xml = String::new();
    sect.write(&mut xml);
    for part in [
        r#"<w:pgBorders w:offsetFrom="page"><w:top w:val="single" w:sz="8" w:space="24" w:color="FF0000"/></w:pgBorders>"#,
        r#"<w:lnNumType w:countBy="5" w:restart="continuous"/>"#,
        r#"<w:pgNumType w:fmt="upperRoman" w:start="7"/>"#,
        r#"<w:col w:w="2000" w:space="300"/><w:col w:w="5000" w:space="0"/>"#,
        r#"<w:vAlign w:val="center"/>"#,
        r#"<w:docGrid w:type="lines" w:linePitch="360"/>"#,
    ] {
        assert!(xml.contains(part), "{part}\n{xml}");
    }
    // What the document says goes before it.
    let own = r#""page": {"line_numbers": false, "stroke": "1pt", "number_start": 3, "valign": "top", "columns": 1},
        "content": ["a", {"type": "section", "content": "b"}]"#;
    let p = render_on(three_sections(change), own);
    let mut xml = String::new();
    p.document().write(&mut xml);
    assert!(
        !xml.contains("lnNumType") && !xml.contains("<w:col "),
        "{xml}"
    );
    assert!(!xml.contains("FF0000"), "{xml}");
    assert_eq!(xml.matches(r#"w:start="3""#).count(), 1, "{xml}");
    assert_eq!(xml.matches(r#"w:fmt="upperRoman""#).count(), 2, "{xml}");
}

/// A chart and a diagram in a header of the template come along with all
/// that belongs to them.
#[test]
fn charts_and_diagrams_of_a_header_come_along() {
    let json = r#"{"hieratic": 1, "page": {"header": [{"type": "chart", "kind": "column", "width": "5cm",
        "categories": ["A"], "series": [{"name": "S", "values": [1]}]}]}, "content": ["old"]}"#;
    let plain = hieratic::render(json.as_bytes(), &Options::default()).unwrap();
    const DGM: &str = "http://schemas.openxmlformats.org/drawingml/2006/diagram";
    const R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
    let with_diagram = |layout: &str| {
        let mut zip = ZipWriter::new();
        for entry in read(&plain, ZipLimits::default()).unwrap() {
            let text = String::from_utf8_lossy(&entry.data);
            let new = match entry.name.as_str() {
                "word/header1.xml" => text.replace("</w:hdr>", &format!(r#"<w:p><w:r><w:drawing><wp:inline><wp:extent cx="900000" cy="900000"/><wp:docPr id="7" name="D"/><a:graphic xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><a:graphicData uri="{DGM}"><dgm:relIds xmlns:dgm="{DGM}" r:dm="d1" r:lo="d2"/></a:graphicData></a:graphic></wp:inline></w:drawing></w:r></w:p></w:hdr>"#)),
                "word/_rels/header1.xml.rels" => text.replace("</Relationships>", &format!(r#"<Relationship Id="d1" Type="{R}/diagramData" Target="diagrams/data1.xml"/><Relationship Id="d2" Type="{R}/diagramLayout" Target="diagrams/layout1.xml"/></Relationships>"#)),
                _ => {
                    zip.add(&entry.name, &entry.data).unwrap();
                    continue;
                }
            };
            zip.add(&entry.name, new.as_bytes()).unwrap();
        }
        let part = |name: &str, inner: &str| {
            format!(r#"<dgm:{name} xmlns:dgm="{DGM}" xmlns:r="{R}">{inner}</dgm:{name}>"#)
        };
        zip.add(
            "word/diagrams/data1.xml",
            part("dataModel", "<dgm:ptLst/>").as_bytes(),
        )
        .unwrap();
        zip.add(
            "word/diagrams/layout1.xml",
            part("layoutDef", layout).as_bytes(),
        )
        .unwrap();
        zip.finish().unwrap()
    };
    let p = render_on(with_diagram(r#"<dgm:shape r:blip=""/>"#), CONTENT);
    for name in [
        "word/charts/template1.xml",
        "word/charts/_rels/template1.xml.rels",
        "word/embeddings/template2.xlsx",
        "word/diagrams/templateData3.xml",
        "word/diagrams/templateLayout4.xml",
    ] {
        assert!(p.parts.contains_key(name), "{name} in {:?}", p.parts.keys());
    }
    // What loads something from outside stays refused, however deep it lies.
    for bad in [
        r#"<dgm:shape r:link="x"/>"#,
        r#"<dgm:shape r:blip="x"/>"#,
        r#"<dgm:shape src="http://x.example/"/>"#,
    ] {
        assert_eq!(problems_on(with_diagram(bad), CONTENT).len(), 1, "{bad}");
    }
}
