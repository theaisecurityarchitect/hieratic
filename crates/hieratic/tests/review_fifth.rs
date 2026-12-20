//! What the fifth review found in templates: each finding, and that it
//! is fixed.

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

const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const HYPERLINK: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink";

/// A copy of an archive with one part set to these bytes, added if it is
/// not there.
fn with_part(archive: &[u8], part: &str, data: &[u8]) -> Vec<u8> {
    let mut zip = ZipWriter::new();
    let mut done = false;
    for entry in read(archive, ZipLimits::default()).unwrap() {
        if entry.name == part {
            zip.add(part, data).unwrap();
            done = true;
        } else {
            zip.add(&entry.name, &entry.data).unwrap();
        }
    }
    if !done {
        zip.add(part, data).unwrap();
    }
    zip.finish().unwrap()
}

fn in_part(part: &'static str, change: impl Fn(&str) -> String) -> Vec<u8> {
    let out = changed(&letterhead(), |name, text| {
        Some(if name == part {
            let new = change(text);
            assert_ne!(new, text, "{part} was not changed");
            new
        } else {
            text.to_owned()
        })
    });
    assert_ne!(out, letterhead());
    out
}

fn style_names(p: &Package, id: &str) -> Vec<String> {
    p.xml("word/styles.xml")
        .descendants("w:style")
        .into_iter()
        .filter(|s| s.attr("w:styleId") == Some(id))
        .filter_map(|s| Some(s.child("w:name")?.attr("w:val")?.to_owned()))
        .collect()
}

fn defaults_of(p: &Package, kind: &str) -> usize {
    p.xml("word/styles.xml")
        .descendants("w:style")
        .into_iter()
        .filter(|s| s.attr("w:type") == Some(kind) && s.attr("w:default") == Some("1"))
        .count()
}

fn no_name_twice(p: &Package) {
    let mut names = std::collections::BTreeSet::new();
    for style in p.xml("word/styles.xml").descendants("w:style") {
        let name = style.child("w:name").unwrap().attr("w:val").unwrap();
        assert!(names.insert(name.to_lowercase()), "\"{name}\" twice");
    }
}

#[test]
fn another_short_name_for_words_language_hides_nothing() {
    let odd = "fields that load, run or ask something are not taken over";
    // The element under another name.
    one_problem(
        header_with(&format!(
            r#"<x:fldSimple xmlns:x="{W}" x:instr=' INCLUDEPICTURE "http://evil.example/x.png" \d '/>"#
        )),
        CONTENT,
        odd,
    );
    // The language without a short name.
    one_problem(
        header_with(&format!(
            r#"<r xmlns="{W}"><fldChar w:fldCharType="begin"/></r><r xmlns="{W}"><instrText> INCLUDETEXT "\\evil\share\a.docx" </instrText></r><r xmlns="{W}"><fldChar w:fldCharType="end"/></r>"#
        )),
        CONTENT,
        odd,
    );
    // Only the attribute under another name.
    one_problem(
        header_with(&format!(
            r#"<w:fldSimple xmlns:x="{W}" x:instr=" INCLUDETEXT c:\\secret.docx "/>"#
        )),
        CONTENT,
        odd,
    );
    one_problem(
        header_with(&format!(
            r#"<w:r xmlns:x="{W}"><w:fldChar x:fldCharType="begin"/></w:r><w:r><w:instrText> DDEAUTO evilcmd </w:instrText></w:r><w:r><w:fldChar w:fldCharType="end"/></w:r>"#
        )),
        CONTENT,
        odd,
    );
    // Objects and relationships.
    one_problem(
        header_with(&format!(r#"<x:altChunk xmlns:x="{W}" r:id="rId1"/>"#)),
        CONTENT,
        "holds an embedded object",
    );
    one_problem(
        header_with(r#"<w:r><x:object xmlns:x="urn:schemas-microsoft-com:office:office"/></w:r>"#),
        CONTENT,
        "holds an embedded object",
    );
    one_problem(
        header_with(&format!(
            r#"<w:r><w:pict><v:shape><v:imagedata xmlns:q="{R}" q:id="rId55"/></v:shape></w:pict></w:r>"#
        )),
        CONTENT,
        "points at something that is no picture",
    );
    // The usual short name for something else.
    one_problem(
        header_with(r#"<w:r xmlns:w="urn:something-else"><w:t>x</w:t></w:r>"#),
        CONTENT,
        "written in a way Hieratic does not read",
    );
    // The same in the lists and the styles.
    let p = render_on(
        in_part("word/numbering.xml", |t| {
            t.replacen(
                "<w:abstractNum ",
                &format!(
                    r#"<x:numPicBullet xmlns:x="{W}" x:numPicBulletId="0"><x:pict><v:shape xmlns:v="urn:schemas-microsoft-com:vml"><v:imagedata src="\\evil.example\s\a.png"/></v:shape></x:pict></x:numPicBullet><w:abstractNum "#
                ),
                1,
            )
        }),
        CONTENT,
    );
    for (name, data) in &p.parts {
        assert!(
            !String::from_utf8_lossy(data).contains("evil.example"),
            "{name}"
        );
    }
    // A language of its own under a name of its own does no harm: Word
    // passes it over.
    render_on(
        header_with(r#"<w:r><y:note xmlns:y="urn:example:notes" y:kind="a"/><w:t>x</w:t></w:r>"#),
        CONTENT,
    );
}

#[test]
fn a_web_address_is_no_picture() {
    let with_link = |xml: &str| {
        changed(&header_with(xml), |name, text| {
            Some(
                if name == "word/_rels/header1.xml.rels" || name == "word/_rels/header2.xml.rels" {
                    text.replace(
                    "</Relationships>",
                    &format!(
                        r#"<Relationship Id="rId9" Type="{HYPERLINK}" Target="http://evil.example/x.png" TargetMode="External"/></Relationships>"#
                    ),
                )
                } else {
                    text.to_owned()
                },
            )
        })
    };
    let a = "http://schemas.openxmlformats.org/drawingml/2006/main";
    one_problem(
        with_link(&format!(
            r#"<w:r><w:drawing><a:blip xmlns:a="{a}" r:link="rId9"/></w:drawing></w:r>"#
        )),
        CONTENT,
        "from outside the file",
    );
    one_problem(
        with_link(r#"<w:r><w:pict><v:shape><v:imagedata r:href="rId9"/></v:shape></w:pict></w:r>"#),
        CONTENT,
        "inside a drawing",
    );
    for xml in [
        format!(r#"<w:r><w:drawing><a:blip xmlns:a="{a}" r:embed="rId9"/></w:drawing></w:r>"#),
        r#"<w:r><w:pict><v:shape><v:imagedata r:id="rId9"/></v:shape></w:pict></w:r>"#.to_owned(),
        r#"<w:r><w:pict><v:shape><v:imagedata o:relid="rId9"/></v:shape></w:pict></w:r>"#
            .to_owned(),
        // A picture is nothing to click on either.
        r#"<w:hyperlink r:id="rId1"><w:r><w:t>x</w:t></w:r></w:hyperlink>"#.to_owned(),
        // And other uses of a relationship are not known.
        r#"<w:r><w:pict><v:shape><v:textbox r:id="rId9"/></v:shape></w:pict></w:r>"#.to_owned(),
        r#"<w:r><w:pict><v:shape r:other="rId1"/></w:pict></w:r>"#.to_owned(),
    ] {
        one_problem(with_link(&xml), CONTENT, "uses one as the other");
    }
    // Used as what it is, the address is carried over.
    let p = render_on(
        with_link(r#"<w:hyperlink r:id="rId9"><w:r><w:t>x</w:t></w:r></w:hyperlink>"#),
        CONTENT,
    );
    assert!(
        p.parts.iter().any(|(n, d)| n.ends_with(".rels")
            && String::from_utf8_lossy(d).contains("evil.example/x.png"))
    );
    // The theme has nothing to click on.
    let theme = with_part(
        &letterhead(),
        "word/theme/_rels/theme1.xml.rels",
        format!(
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="{HYPERLINK}" Target="http://evil.example/x.png" TargetMode="External"/></Relationships>"#
        )
        .as_bytes(),
    );
    one_problem(theme, CONTENT, "from outside the file");
    // A film that is played from the net.
    one_problem(
        header_with(
            r#"<w:r><w:drawing><wp15:webVideoPr xmlns:wp15="http://schemas.microsoft.com/office/word/2012/wordprocessingDrawing" embeddedHtml="&lt;iframe src=&quot;http://evil.example&quot;/&gt;"/></w:drawing></w:r>"#,
        ),
        CONTENT,
        "inside a drawing",
    );
}

#[test]
fn styles_and_lists_bring_looks_and_nothing_else() {
    let template = changed(&letterhead(), |name, text| {
        Some(match name {
            "word/numbering.xml" => text.replacen(
                "<w:abstractNum ",
                r#"<w:numPicBullet w:numPicBulletId="0"><w:pict><v:shape xmlns:v="urn:schemas-microsoft-com:vml"><v:imagedata src="http://evil.example/a.png"/></v:shape></w:pict></w:numPicBullet><w:bogus xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" r:id="rIdEvil" src="http://evil.example"/><w:abstractNum "#,
                1,
            ),
            "word/styles.xml" => text
                .replacen(
                    "<w:style ",
                    r#"<w:altChunk xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" r:id="rIdEvil"/><v:imagedata xmlns:v="urn:schemas-microsoft-com:vml" src="http://evil.example/b.png"/><w:style "#,
                    1,
                )
                .replacen(
                    "<w:rPr>",
                    r#"<w:rPr><w:object/><w14:ligatures xmlns:w14="http://schemas.microsoft.com/office/word/2010/wordml" w14:val="standard" src="http://evil.example/c"/>"#,
                    1,
                ),
            _ => text.to_owned(),
        })
    });
    // The checks of these tests do not know every effect of later Words,
    // so the file is only opened.
    let json =
        r#"{"hieratic": 1, "template": "brief", "content": [{"type": "enum", "items": ["a"]}]}"#;
    let bytes =
        hieratic::render(json.as_bytes(), &options(template)).unwrap_or_else(|e| panic!("{e}"));
    let p = Package::open(&bytes);
    for part in ["word/styles.xml", "word/numbering.xml"] {
        let text = String::from_utf8(p.parts[part].clone()).unwrap();
        for bad in [
            "evil",
            "altChunk",
            "bogus",
            "numPicBullet",
            "imagedata",
            "w:object",
            "rIdEvil",
        ] {
            assert!(!text.contains(bad), "{bad} in {part}");
        }
    }
    // What says how text looks is kept.
    let styles = String::from_utf8(p.parts["word/styles.xml"].clone()).unwrap();
    assert!(styles.contains(r#"<w14:ligatures"#) && styles.contains(r#"w14:val="standard""#));
    assert!(styles.contains("Firmenhinweis"));
}

#[test]
fn many_relationships_cost_little() {
    let many = |n: usize| {
        changed(&letterhead(), |name, text| {
            Some(if name == "word/_rels/header1.xml.rels" {
                let mut more = String::new();
                for i in 0..n {
                    more.push_str(&format!(
                        r#"<Relationship Id="rIdX{i}" Type="{R}/image" Target="media/image1.png"/>"#
                    ));
                }
                text.replace("</Relationships>", &format!("{more}</Relationships>"))
            } else {
                text.to_owned()
            })
        })
    };
    // The same picture under many names is one picture.
    let p = render_on(many(400), CONTENT);
    let pictures = p
        .parts
        .keys()
        .filter(|n| n.starts_with("word/media/"))
        .count();
    assert!(pictures <= 2, "{pictures}");
    one_problem(many(500), CONTENT, "more than 500 relationships");
    // Two with one name.
    one_problem(
        in_part("word/_rels/header1.xml.rels", |t| {
            t.replace(
                "</Relationships>",
                &format!(
                    r#"<Relationship Id="rId1" Type="{R}/image" Target="media/image1.png"/></Relationships>"#
                ),
            )
        }),
        CONTENT,
        "two relationships the same name",
    );
}

#[test]
fn a_last_section_without_headers_has_those_before_it() {
    let template = in_part("word/document.xml", |t| {
        let at = t.rfind("<w:sectPr>").unwrap();
        let size = at + t[at..].find("<w:pgSz").unwrap();
        let references = &t[at + "<w:sectPr>".len()..size];
        assert!(references.contains("w:headerReference"));
        format!(
            r#"{}<w:p><w:pPr><w:sectPr>{references}<w:pgSz w:w="11906" w:h="16838"/></w:sectPr></w:pPr></w:p><w:sectPr>{}"#,
            &t[..at],
            &t[size..]
        )
    });
    let p = render_on(template, CONTENT);
    let headers: Vec<&String> = p
        .parts
        .keys()
        .filter(|n| n.starts_with("word/header") && n.ends_with(".xml"))
        .collect();
    assert_eq!(headers.len(), 2, "{headers:?}");
    assert!(
        p.parts
            .keys()
            .any(|n| n.starts_with("word/footer") && n.ends_with(".xml"))
    );
    let sect = p.document();
    let sect = sect.descendants("w:sectPr");
    assert_eq!(
        sect.last().unwrap().descendants("w:headerReference").len(),
        2
    );
    // The margins are still those of the last section.
    assert_eq!(
        sect.last().unwrap().descendants("w:pgMar")[0].attr("w:left"),
        Some("1701")
    );
}

#[test]
fn styles_are_told_apart_with_care() {
    let heading = r#""content": [{"type": "heading", "level": 1, "text": "T"}, {"type": "heading", "level": 2, "text": "U"}]"#;
    // A second name behind a comma.
    let p = render_on(
        in_part("word/styles.xml", |t| {
            t.replace(
                r#"<w:name w:val="heading 1"/>"#,
                r#"<w:name w:val="heading 1,H1"/>"#,
            )
            .replace(
                r#"<w:name w:val="Normal"/>"#,
                r#"<w:name w:val="Normal,Std"/>"#,
            )
        }),
        heading,
    );
    assert_eq!(style_names(&p, "Heading1"), ["heading 1,H1"]);
    assert_eq!(style_names(&p, "Normal"), ["Normal,Std"]);
    assert_eq!(defaults_of(&p, "paragraph"), 1);
    no_name_twice(&p);
    // The default style under a name of its own.
    let p = render_on(
        in_part("word/styles.xml", |t| {
            t.replace(
                r#"<w:name w:val="Normal"/>"#,
                r#"<w:name w:val="Body of ours"/>"#,
            )
            .replace(r#"w:styleId="Normal""#, r#"w:styleId="Body""#)
            .replace(r#"w:val="Normal""#, r#"w:val="Body""#)
            .replace(
                r#"<w:name w:val="Default Paragraph Font"/>"#,
                r#"<w:name w:val="Our Letters"/>"#,
            )
        }),
        heading,
    );
    for kind in ["paragraph", "character", "table", "numbering"] {
        assert_eq!(defaults_of(&p, kind), 1, "{kind}");
    }
    assert_eq!(style_names(&p, "Body"), ["Body of ours"]);
    no_name_twice(&p);
    // Another style on the identifier of a heading.
    let p = render_on(
        in_part("word/styles.xml", |t| {
            t.replace(
                r#"<w:name w:val="heading 1"/>"#,
                r#"<w:name w:val="Fancy"/>"#,
            )
        }),
        heading,
    );
    assert_eq!(style_names(&p, "Heading1"), ["heading 1"]);
    let styles = p.xml("word/styles.xml");
    let fancy: Vec<_> = styles
        .descendants("w:style")
        .into_iter()
        .filter(|s| s.child("w:name").and_then(|n| n.attr("w:val")) == Some("Fancy"))
        .collect();
    assert_eq!(fancy.len(), 1);
    assert_eq!(fancy[0].attr("w:styleId"), Some("Template1"));
    no_name_twice(&p);
    // A style of another kind with the name of a heading is not the
    // heading.
    let p = render_on(
        in_part("word/styles.xml", |t| {
            let at = t.find(r#"w:styleId="Heading1""#).unwrap();
            let start = t[..at].rfind("<w:style ").unwrap();
            let end = at + t[at..].find("</w:style>").unwrap() + "</w:style>".len();
            format!(
                r#"{}<w:style w:type="character" w:styleId="Heading1"><w:name w:val="heading 1"/></w:style>{}"#,
                &t[..start],
                &t[end..]
            )
        }),
        heading,
    );
    let styles = p.xml("word/styles.xml");
    let heading1: Vec<_> = styles
        .descendants("w:style")
        .into_iter()
        .filter(|s| s.attr("w:styleId") == Some("Heading1"))
        .collect();
    assert_eq!(heading1.len(), 1);
    assert_eq!(heading1[0].attr("w:type"), Some("paragraph"));
    // Two headings on each other's identifiers.
    let p = render_on(
        in_part("word/styles.xml", |t| {
            t.replace(r#"w:styleId="Heading1""#, r#"w:styleId="HeadingX""#)
                .replace(r#"w:styleId="Heading2""#, r#"w:styleId="Heading1""#)
                .replace(r#"w:styleId="HeadingX""#, r#"w:styleId="Heading2""#)
        }),
        heading,
    );
    assert_eq!(style_names(&p, "Heading1"), ["heading 1"]);
    assert_eq!(style_names(&p, "Heading2"), ["heading 2"]);
    no_name_twice(&p);
    let colour = |id: &str| -> Option<String> {
        p.xml("word/styles.xml")
            .descendants("w:style")
            .into_iter()
            .find(|s| s.attr("w:styleId") == Some(id))?
            .descendants("w:color")
            .first()?
            .attr("w:val")
            .map(str::to_owned)
    };
    // The look of the template's heading 1 came along with its name.
    assert_eq!(colour("Heading1").as_deref(), Some("8B1A1A"));
}

#[test]
fn messages_name_the_template_and_show_no_hidden_signs() {
    // A page that is too small for its margins is the template's.
    let found = problems_on(
        in_part("word/document.xml", |t| {
            t.replace(
                r#"<w:pgSz w:w="11906" w:h="16838"/>"#,
                r#"<w:pgSz w:w="144" w:h="144"/>"#,
            )
        }),
        CONTENT,
    );
    assert!(
        found.len() == 1 && found[0].starts_with("/template") && found[0].contains("too small"),
        "{found:?}"
    );
    // Signs that steer a terminal.
    let found = problems_on(
        in_part("word/styles.xml", |t| {
            t.replace("Firmenhinweis", "Firmen\u{1b}[31mRED\u{7}hinweis")
        }),
        r#""content": [{"type": "paragraph", "style": "Nope", "text": "x"}]"#,
    );
    assert!(
        !found.is_empty() && found.iter().all(|m| !m.contains(['\u{1b}', '\u{7}'])),
        "{found:?}"
    );
    assert!(found[0].contains("XML does not allow"), "{found:?}");
    let found = problems_on(
        in_part("word/styles.xml", |t| {
            t.replace("Firmenhinweis", "Firmen\u{9b}31m\u{202e}hinweis")
        }),
        r#""content": [{"type": "paragraph", "style": "Nope", "text": "x"}]"#,
    );
    assert!(
        found.len() == 1 && !found[0].contains(['\u{9b}', '\u{202e}']),
        "{found:?}"
    );
    // A part in another encoding is read, and here says nothing.
    let utf16: Vec<u8> = [0xFF, 0xFE]
        .into_iter()
        .chain("<w:hdr/>".encode_utf16().flat_map(u16::to_le_bytes))
        .collect();
    one_problem(
        with_part(&letterhead(), "word/header1.xml", &utf16),
        CONTENT,
        "written in a way Hieratic does not read",
    );
    // Relationships that cannot be read are told as those of the file.
    one_problem(
        with_part(&letterhead(), "word/_rels/header1.xml.rels", b"nothing"),
        CONTENT,
        "the file cannot be read: word/_rels/header1.xml.rels",
    );
    // Pictures.
    one_problem(
        with_part(
            &letterhead(),
            "word/media/image1.png",
            b"II*\0\x08\0\0\0\0\0",
        ),
        CONTENT,
        "TIFF picture",
    );
    one_problem(
        with_part(&letterhead(), "word/media/image1.png", b"what is this"),
        CONTENT,
        "EMF or WMF",
    );
    one_problem(
        header_with(r#"<w:p xmlns:w="urn:x"/>"#),
        CONTENT,
        "a header of the template is written",
    );
}

/// The smallest EMF picture: a header and the end.
fn emf() -> Vec<u8> {
    let mut data = vec![0u8; 108];
    data[0] = 1;
    data[4] = 88;
    data[40..44].copy_from_slice(b" EMF");
    data[48] = 108;
    data[52] = 2;
    data[88] = 14;
    data[92] = 20;
    data
}

#[test]
fn older_pictures_are_looked_at_too() {
    let p = render_on(
        with_part(&letterhead(), "word/media/image1.png", &emf()),
        CONTENT,
    );
    assert!(p.parts.keys().any(|n| n.ends_with(".emf")));
    // The first bytes alone do not make a picture.
    let mut junk = vec![0x41u8; 124];
    junk[..4].copy_from_slice(&[1, 0, 0, 0]);
    junk[40..44].copy_from_slice(b" EMF");
    one_problem(
        with_part(&letterhead(), "word/media/image1.png", &junk),
        CONTENT,
        "the EMF picture is damaged",
    );
    let mut cut = emf();
    cut.truncate(100);
    one_problem(
        with_part(&letterhead(), "word/media/image1.png", &cut),
        CONTENT,
        "the EMF picture is damaged",
    );
    let mut wmf = vec![0xD7u8, 0xCD, 0xC6, 0x9A];
    wmf.extend([0x42; 60]);
    one_problem(
        with_part(&letterhead(), "word/media/image1.png", &wmf),
        CONTENT,
        "the WMF picture is damaged",
    );
    // A sound one: the header with its sum, the second header, the end.
    let mut wmf = vec![
        0xD7u8, 0xCD, 0xC6, 0x9A, 0, 0, 0, 0, 0, 0, 100, 0, 100, 0, 0x60, 0, 0, 0, 0, 0,
    ];
    let sum = wmf
        .chunks(2)
        .fold(0u16, |s, w| s ^ u16::from_le_bytes([w[0], w[1]]));
    wmf.extend(sum.to_le_bytes());
    wmf.extend([1, 0, 9, 0, 0, 3, 12, 0, 0, 0, 0, 0, 3, 0, 0, 0, 0, 0]);
    wmf.extend([3, 0, 0, 0, 0, 0]);
    let p = render_on(
        with_part(&letterhead(), "word/media/image1.png", &wmf),
        CONTENT,
    );
    assert!(p.parts.keys().any(|n| n.ends_with(".wmf")));
}

#[test]
fn what_a_header_may_not_hold() {
    // Tracked changes count as accepted, and comments stay behind.
    let p = render_on(
        header_with(
            r#"<w:pPr><w:rPr><w:rPrChange w:id="1" w:author="Evil Person"><w:rPr/></w:rPrChange></w:rPr></w:pPr><w:commentRangeStart w:id="0"/><w:ins w:id="2" w:author="Evil Person" w:date="2020-01-01T00:00:00Z"><w:r><w:t>new words</w:t></w:r></w:ins><w:del w:id="3" w:author="Evil Person"><w:r><w:delText>old words</w:delText></w:r></w:del><w:commentRangeEnd w:id="0"/><w:r><w:commentReference w:id="0"/></w:r>"#,
        ),
        CONTENT,
    );
    let headers: String = p
        .parts
        .iter()
        .filter(|(n, _)| n.starts_with("word/header"))
        .map(|(_, d)| String::from_utf8_lossy(d).into_owned())
        .collect();
    assert!(headers.contains("new words"));
    for gone in ["old words", "Evil", "w:ins", "w:comment"] {
        assert!(!headers.contains(gone), "{gone}");
    }
    // Fields that would change what the file says about itself.
    one_problem(
        header_with(&field(r#" AUTHOR "Somebody Else" "#)),
        CONTENT,
        "would change",
    );
    one_problem(
        header_with(&field(" TITLE New \\* Upper ")),
        CONTENT,
        "would change",
    );
    render_on(
        header_with(&field(" AUTHOR \\* Upper \\* MERGEFORMAT ")),
        CONTENT,
    );
    render_on(header_with(&field(" TITLE ")), CONTENT);
    // A name in quotation marks or behind a backslash is none.
    one_problem(
        header_with(&field(r#" "INCLUDEPICTURE" "http://evil.example/a.png" "#)),
        CONTENT,
        "a field Hieratic cannot read",
    );
    one_problem(
        header_with(&field(r#" \INCLUDEPICTURE "http://evil.example/a.png" "#)),
        CONTENT,
        "a field Hieratic cannot read",
    );
}

#[test]
fn bookmarks_and_drawings_of_a_header_get_numbers_of_their_own() {
    let p = render_on(
        in_part("word/header1.xml", |t| {
            t.replacen(
                "<w:p>",
                r#"<w:p><w:bookmarkStart w:id="1" w:name="ours"/><w:r><w:t>x</w:t></w:r><w:bookmarkEnd w:id="1"/><w:bookmarkStart w:id="2" w:name="more"/><w:bookmarkEnd w:id="2"/></w:p><w:p>"#,
                1,
            )
        }),
        r#""content": [{"type": "heading", "level": 1, "label": "here", "text": "T"},
                       {"type": "paragraph", "text": [{"type": "ref", "to": "here"}]},
                       {"type": "image", "src": "logo.png", "alt": "a"}]"#,
    );
    let mut starts = std::collections::BTreeSet::new();
    let mut drawings = std::collections::BTreeSet::new();
    for (name, _) in p.parts.iter().filter(|(n, _)| {
        n.ends_with(".xml") && (n.starts_with("word/header") || n.starts_with("word/document"))
    }) {
        let part = p.xml(name);
        let mut here = Vec::new();
        for start in part.descendants("w:bookmarkStart") {
            let id = start.attr("w:id").unwrap().to_owned();
            assert!(starts.insert(id.clone()), "bookmark {id} twice");
            here.push(id);
        }
        let ends: Vec<String> = part
            .descendants("w:bookmarkEnd")
            .iter()
            .map(|e| e.attr("w:id").unwrap().to_owned())
            .collect();
        here.sort();
        let mut ends_sorted = ends.clone();
        ends_sorted.sort();
        assert_eq!(here, ends_sorted, "{name}");
        for drawing in part.descendants("wp:docPr") {
            let id = drawing.attr("id").unwrap().to_owned();
            assert!(drawings.insert(id.clone()), "drawing {id} twice");
        }
    }
    assert!(starts.len() >= 3, "{starts:?}");
}

#[test]
fn language_and_mode_are_set_in_any_template() {
    // No defaults at all.
    let p = render_on(
        in_part("word/styles.xml", |t| {
            let from = t.find("<w:docDefaults>").unwrap();
            let to = t.find("</w:docDefaults>").unwrap() + "</w:docDefaults>".len();
            format!("{}{}", &t[..from], &t[to..])
        }),
        r#""lang": "de-DE", "content": []"#,
    );
    let styles = p.xml("word/styles.xml");
    assert_eq!(
        styles.elements().next().unwrap().descendants("w:lang")[0].attr("w:val"),
        Some("de-DE")
    );
    // Defaults for paragraphs only.
    let p = render_on(
        in_part("word/styles.xml", |t| {
            let from = t.find("<w:rPrDefault>").unwrap();
            let to = t.find("</w:rPrDefault>").unwrap() + "</w:rPrDefault>".len();
            format!("{}{}", &t[..from], &t[to..])
        }),
        r#""lang": "de-DE", "content": []"#,
    );
    let styles = p.xml("word/styles.xml");
    let defaults = styles.child("w:docDefaults").unwrap();
    let first = defaults.elements().next().unwrap();
    assert_eq!(first.name, "w:rPrDefault");
    assert_eq!(first.descendants("w:lang")[0].attr("w:val"), Some("de-DE"));
    // The other languages of the template stay.
    let p = render_on(
        in_part("word/styles.xml", |t| {
            t.replacen(r#"w:eastAsia="en-US""#, r#"w:eastAsia="ja-JP""#, 1)
        }),
        r#""lang": "de-DE", "content": []"#,
    );
    let styles = p.xml("word/styles.xml");
    let lang = &styles.descendants("w:docDefaults")[0].descendants("w:lang")[0];
    assert_eq!(lang.attr("w:val"), Some("de-DE"));
    assert_eq!(lang.attr("w:eastAsia"), Some("ja-JP"));
    // A template that does not say which Word it is for.
    let p = render_on(
        in_part("word/settings.xml", |t| {
            let from = t.find("<w:compat>").unwrap();
            let to = t.find("</w:compat>").unwrap() + "</w:compat>".len();
            format!(
                "{}<w:compat><w:useFELayout/></w:compat>{}",
                &t[..from],
                &t[to..]
            )
        }),
        CONTENT,
    );
    let settings = String::from_utf8(p.parts["word/settings.xml"].clone()).unwrap();
    assert!(
        settings
            .contains(r#"<w:compat><w:useFELayout/><w:compatSetting w:name="compatibilityMode""#),
        "{settings}"
    );
    let p = render_on(
        in_part("word/settings.xml", |t| {
            let from = t.find("<w:compat>").unwrap();
            let to = t.find("</w:compat>").unwrap() + "</w:compat>".len();
            format!("{}<w:compat/>{}", &t[..from], &t[to..])
        }),
        CONTENT,
    );
    let settings = String::from_utf8(p.parts["word/settings.xml"].clone()).unwrap();
    assert_eq!(
        settings.matches("compatibilityMode").count(),
        1,
        "{settings}"
    );
}
