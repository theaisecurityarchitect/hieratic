//! The colour of the paper, watermarks, properties of the document's own
//! and protection.

mod common;

use common::Package;
use hieratic::picture::solid_png;
use hieratic::{Files, Options};

fn options() -> Options {
    let mut files = Files::new();
    files.insert("logo.png", solid_png(200, 100, [10, 90, 160, 255]));
    Options {
        files,
        ..Options::default()
    }
}

fn render(json: &str) -> Package {
    let bytes = hieratic::render(json.as_bytes(), &options()).unwrap_or_else(|e| panic!("{e}"));
    let p = Package::open(&bytes);
    p.assert_sound();
    p
}

fn problems(json: &str) -> Vec<String> {
    match hieratic::render(json.as_bytes(), &options()) {
        Ok(_) => Vec::new(),
        Err(e) => e.problems().iter().map(ToString::to_string).collect(),
    }
}

fn refused(json: &str, piece: &str) {
    let found = problems(json);
    assert!(
        found.iter().any(|p| p.contains(piece)),
        "expected \"{piece}\" in {found:?}"
    );
}

#[test]
fn the_paper_has_a_colour() {
    let p = render(
        r##"{"hieratic": 1, "page": {"fill": "#FFF8E7"}, "content": [{"type": "paragraph", "text": "a"}]}"##,
    );
    let doc = p.document();
    // The colour stands before the text, and Word is told to show it.
    let first = doc.elements().next().unwrap();
    assert_eq!(first.name, "w:background");
    assert_eq!(first.attr("w:color"), Some("FFF8E7"));
    assert!(
        p.xml("word/settings.xml")
            .child("w:displayBackgroundShape")
            .is_some()
    );
    let plain = render(r#"{"hieratic": 1, "content": []}"#);
    assert!(plain.document().child("w:background").is_none());
    assert!(
        plain
            .xml("word/settings.xml")
            .child("w:displayBackgroundShape")
            .is_none()
    );
    let themed = render(r#"{"hieratic": 1, "page": {"fill": "accent1"}, "content": []}"#);
    assert_eq!(
        themed
            .document()
            .child("w:background")
            .unwrap()
            .attr("w:themeColor"),
        Some("accent1")
    );
    // A section has a sheet of its own behind its pages.
    let own = render(
        r##"{"hieratic": 1, "content": [{"type": "section", "page": {"fill": "#FF0000"}, "content": []}]}"##,
    );
    assert!(own.document().child("w:background").is_none());
    assert!(format!("{:?}", own.xml("word/header1.xml")).contains("FF0000"));
}

/// The watermark shapes of a header, with their text.
fn marks(p: &Package, part: &str) -> Vec<(String, String)> {
    p.xml(part)
        .descendants("v:shape")
        .iter()
        .map(|s| {
            let path = s.child("v:textpath").unwrap();
            (
                path.attr("string").unwrap().to_owned(),
                s.attr("style").unwrap().to_owned(),
            )
        })
        .collect()
}

#[test]
fn a_text_lies_behind_every_page() {
    let p = render(
        r#"{"hieratic": 1, "page": {"watermark": "DRAFT"}, "content": [{"type": "paragraph", "text": "a"}]}"#,
    );
    // No header was asked for: one is made to carry the watermark.
    let found = marks(&p, "word/header1.xml");
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].0, "DRAFT");
    assert!(found[0].1.contains("rotation:315;"), "{}", found[0].1);
    assert!(found[0].1.contains("mso-position-horizontal:center"));
    let header = p.xml("word/header1.xml");
    assert_eq!(header.descendants("w:p").len(), 1);
    let shape = &header.descendants("v:shape")[0];
    assert_eq!(shape.attr("fillcolor"), Some("#C0C0C0"));
    assert_eq!(
        shape.child("v:fill").unwrap().attr("opacity"),
        Some("0.500")
    );
    // It fits between the margins of A4 once it is turned.
    let number = |key: &str| -> f64 {
        let at = found[0].1.find(key).unwrap() + key.len();
        found[0].1[at..]
            .split("pt")
            .next()
            .unwrap()
            .parse()
            .unwrap()
    };
    let (w, h) = (number("width:"), number("height:"));
    let across = (w + h) / std::f64::consts::SQRT_2;
    assert!(across <= 453.6 + 0.1 && across > 440.0, "{w} {h}");
}

#[test]
fn watermarks_follow_sections_and_headers() {
    let p = render(
        r#"{"hieratic": 1,
        "page": {"watermark": {"text": "Streng vertraulich", "color": "red", "opacity": 0.25,
                 "rotate": 0, "bold": true, "italic": true, "font": "Arial", "size": "40pt"},
                 "header": [{"type": "paragraph", "text": "Head"}],
                 "first_header": [{"type": "paragraph", "text": "First"}],
                 "even_header": [{"type": "table", "rows": [["Even"]]}]},
        "content": [
            {"type": "paragraph", "text": "a"},
            {"type": "section", "page": {"watermark": false}, "content": [{"type": "paragraph", "text": "b"}]},
            {"type": "section", "page": {"watermark": {"src": "logo.png", "width": "50%", "opacity": 0.2}},
             "content": [{"type": "paragraph", "text": "c"}]}
        ]}"#,
    );
    let headers: Vec<&String> = p
        .parts
        .keys()
        .filter(|n| n.starts_with("word/header") && n.ends_with(".xml"))
        .collect();
    let mut with_text = 0;
    let mut with_picture = 0;
    let mut without = 0;
    let mut ids = std::collections::BTreeSet::new();
    for name in &headers {
        let found = marks(&p, name);
        let header = p.xml(name);
        for shape in header.descendants("v:shape") {
            assert!(
                ids.insert(shape.attr("o:spid").unwrap().to_owned()),
                "a number twice"
            );
            assert!(!shape.attr("id").unwrap().contains("NUMBER"));
        }
        if let Some((text, style)) = found.first() {
            with_text += 1;
            assert_eq!(text, "Streng vertraulich");
            assert!(!style.contains("rotation"), "{style}");
            assert!(style.contains("height:37.20pt"), "{style}");
            let letters = header.descendants("v:textpath")[1]
                .attr("style")
                .unwrap()
                .to_owned();
            assert_eq!(
                letters,
                "font-family:\"Arial\";font-size:12pt;font-weight:bold;font-style:italic"
            );
            // The paragraph that carries it takes next to no room.
            let first = &header.descendants("w:p")[0];
            assert_eq!(first.descendants("w:spacing")[0].attr("w:line"), Some("20"));
        } else if !header.descendants("wp:anchor").is_empty() {
            with_picture += 1;
            let anchor = &header.descendants("wp:anchor")[0];
            assert_eq!(anchor.attr("behindDoc"), Some("1"));
            assert_eq!(
                header.descendants("a:alphaModFix")[0].attr("amt"),
                Some("20000")
            );
        } else {
            without += 1;
        }
    }
    // Usual, first and even pages of the first section; then the usual and
    // even pages of the two others.
    assert_eq!((with_text, with_picture, without), (3, 2, 2), "{headers:?}");
}

#[test]
fn what_is_wrong_with_a_watermark_is_said() {
    let doc = |mark: &str| {
        format!(r#"{{"hieratic": 1, "page": {{"watermark": {mark}}}, "content": []}}"#)
    };
    refused(&doc(r#""""#), "1 to 200 characters");
    refused(&doc(r#""a\nb""#), "on one line");
    refused(&doc(r#"{"text": "x", "opacity": 2}"#), "from 0 to 1");
    refused(&doc(r#"{"text": "x", "rotate": 400}"#), "-360 to 360");
    refused(&doc(r#"{"text": "x", "size": "0pt"}"#), "1 pt to 22 in");
    refused(&doc(r#"{"text": "x", "src": "logo.png"}"#), "not both");
    refused(
        &doc(r#"{"src": "logo.png", "wrap": "front"}"#),
        "does not know this",
    );
    refused(&doc(r#"{"src": "nothing.png"}"#), "no file named");
    refused(&doc("5"), "a watermark");
    // Quotes in a font name cannot leave the style they are written in.
    let p = render(&doc(r#"{"text": "A\"<&>", "font": "Ari\";x:y"}"#));
    let header = p.xml("word/header1.xml");
    let path = &header.descendants("v:textpath")[1];
    assert_eq!(path.attr("string"), Some("A\"<&>"));
    assert_eq!(
        path.attr("style"),
        Some("font-family:\"Arix:y\";font-size:36pt")
    );
}

#[test]
fn a_picture_can_be_half_clear() {
    let p = render(
        r#"{"hieratic": 1, "content": [
            {"type": "image", "src": "logo.png", "opacity": 0.5},
            {"type": "image", "src": "logo.png", "opacity": 1},
            {"type": "image", "src": "logo.png"}]}"#,
    );
    let doc = p.document();
    let found = doc.descendants("a:alphaModFix");
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].attr("amt"), Some("50000"));
    refused(
        r#"{"hieratic": 1, "content": [{"type": "image", "src": "logo.png", "opacity": 1.5}]}"#,
        "from 0 to 1",
    );
}

#[test]
fn properties_of_its_own() {
    let p = render(
        r#"{"hieratic": 1,
        "info": {"custom": {"Project": "Atlas <1>", "Revision": 7, "Ratio": 2.5, "Approved": true,
                 "Due": {"date": "2027-01-31"}}},
        "content": [{"type": "paragraph", "text": [
            {"type": "field", "name": "property", "property": "project"}, " ",
            {"type": "field", "name": "property", "property": "Due"}]}]}"#,
    );
    let custom = p.xml("docProps/custom.xml");
    let found: Vec<(String, String, String, String)> = custom
        .elements()
        .map(|e| {
            let value = e.elements().next().unwrap();
            (
                e.attr("name").unwrap().to_owned(),
                e.attr("pid").unwrap().to_owned(),
                value.name.clone(),
                value.text(),
            )
        })
        .collect();
    let expect = [
        ("Approved", "2", "vt:bool", "true"),
        ("Due", "3", "vt:filetime", "2027-01-31T00:00:00Z"),
        ("Project", "4", "vt:lpwstr", "Atlas <1>"),
        ("Ratio", "5", "vt:r8", "2.5"),
        ("Revision", "6", "vt:i4", "7"),
    ];
    assert_eq!(found.len(), expect.len());
    for (f, e) in found.iter().zip(expect) {
        assert_eq!((f.0.as_str(), f.1.as_str(), f.2.as_str(), f.3.as_str()), e);
    }
    assert!(
        p.parts["[Content_Types].xml"]
            .windows(21)
            .any(|w| w == b"custom-properties+xml")
    );
    assert!(
        p.parts["_rels/.rels"]
            .windows(19)
            .any(|w| w == b"docProps/custom.xml")
    );
    // The field names the property as the document spells it, and shows
    // its value until Word works it out.
    let doc = p.document();
    let codes: Vec<String> = doc
        .descendants("w:instrText")
        .iter()
        .map(|e| e.text())
        .collect();
    assert_eq!(
        codes,
        [" DOCPROPERTY \"Project\" ", " DOCPROPERTY \"Due\" "]
    );
    let text = common::text_of(&doc);
    assert!(
        text.contains("Atlas <1>") && text.contains("2027-01-31"),
        "{text}"
    );
    // Without properties there is no part for them.
    let plain = render(r#"{"hieratic": 1, "content": []}"#);
    assert!(!plain.parts.contains_key("docProps/custom.xml"));
}

#[test]
fn what_is_wrong_with_a_property_is_said() {
    let doc = |custom: &str, content: &str| {
        format!(r#"{{"hieratic": 1, "info": {{"custom": {custom}}}, "content": [{content}]}}"#)
    };
    refused(&doc(r#"{"a": [1]}"#, ""), "the value of a property");
    refused(&doc(r#"{"a": {"date": "soon"}}"#, ""), "not a date");
    refused(&doc(r#"{"a": "x", "A": "y"}"#, ""), "cannot tell this name");
    refused(&doc(r#"{"a\"b": "x"}"#, ""), "without quotes");
    refused(&doc(r#"{" a": "x"}"#, ""), "no spaces at its start");
    refused(
        &doc(&format!(r#"{{"a": "{}"}}"#, "x".repeat(256)), ""),
        "at most 255",
    );
    refused(
        &doc(
            r#"{"Project": "x"}"#,
            r#"{"type": "paragraph", "text": [{"type": "field", "name": "property", "property": "Projekt"}]}"#,
        ),
        "no property \"Projekt\"",
    );
    refused(
        &doc(
            "{}",
            r#"{"type": "paragraph", "text": [{"type": "field", "name": "property"}]}"#,
        ),
        "does not say which property",
    );
    refused(
        &doc(
            "{}",
            r#"{"type": "paragraph", "text": [{"type": "field", "name": "title", "property": "a"}]}"#,
        ),
        "only the field \"property\"",
    );
    let many: Vec<String> = (0..201).map(|i| format!(r#""p{i}": 1"#)).collect();
    refused(&doc(&format!("{{{}}}", many.join(",")), ""), "at most 200");
}

#[test]
fn protection_and_tracking() {
    for (word, edit) in [
        ("read_only", "readOnly"),
        ("comments", "comments"),
        ("tracked_changes", "trackedChanges"),
        ("forms", "forms"),
    ] {
        let p = render(&format!(
            r#"{{"hieratic": 1, "protect": "{word}", "track_changes": true, "content": []}}"#
        ));
        let settings = p.xml("word/settings.xml");
        let protection = settings.child("w:documentProtection").unwrap();
        assert_eq!(protection.attr("w:edit"), Some(edit));
        assert_eq!(protection.attr("w:enforcement"), Some("1"));
        assert!(settings.child("w:trackRevisions").is_some());
    }
    let plain = render(r#"{"hieratic": 1, "content": []}"#);
    let settings = plain.xml("word/settings.xml");
    assert!(settings.child("w:documentProtection").is_none());
    assert!(settings.child("w:trackRevisions").is_none());
    refused(
        r#"{"hieratic": 1, "protect": "locked", "content": []}"#,
        "read_only",
    );
}

#[test]
fn a_protection_can_ask_for_a_password() {
    let made = |text: &str| {
        render(&format!(
            r#"{{"hieratic": 1, "protect": {{"allow": "comments", "password": "open-sesame"}}, "content": ["{text}"]}}"#
        ))
    };
    let read = |p: &common::Package| {
        let settings = p.xml("word/settings.xml");
        let e = settings.child("w:documentProtection").unwrap();
        [
            "w:edit",
            "w:cryptAlgorithmSid",
            "w:cryptSpinCount",
            "w:hash",
            "w:salt",
        ]
        .map(|k| e.attr(k).unwrap().to_owned())
    };
    let (a, b) = (made("one"), made("two"));
    let (first, second) = (read(&a), read(&b));
    assert_eq!(first[..3], ["comments", "14", "100000"]);
    assert_eq!((first[3].len(), first[4].len()), (88, 24));
    // The same input gives the same file, another text another salt.
    assert_eq!(first, read(&made("one")));
    assert_ne!(first[3..], second[3..]);
    assert!(
        !a.parts
            .iter()
            .any(|(_, d)| d.windows(11).any(|w| w == b"open-sesame"))
    );
    let wrong = |protect: &str, says: &str| {
        refused(
            &format!(r#"{{"hieratic": 1, "protect": {protect}, "content": []}}"#),
            says,
        );
    };
    wrong(r#"{"password": "x"}"#, "what stays allowed");
    wrong(r#"{"allow": "read_only", "password": ""}"#, "1 to 15");
    wrong(
        r#"{"allow": "read_only", "password": "1234567890123456"}"#,
        "1 to 15",
    );
    wrong(r#"{"allow": "read_only", "passwort": "x"}"#, "password");
}
