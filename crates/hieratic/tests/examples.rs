//! The example documents render, fit together and come out the same every
//! time.

mod common;

use common::Package;

/// The pictures of the examples, under their file names.
fn assets() -> hieratic::Files {
    let mut files = hieratic::Files::new();
    for name in ["logo.svg", "logo.png", "server-room.jpg", "literature.bib"] {
        let path = format!(
            "{}/../../examples/assets/{name}",
            env!("CARGO_MANIFEST_DIR")
        );
        let data = std::fs::read(&path).unwrap_or_else(|e| panic!("{path}: {e}"));
        assert!(files.insert(name, data));
    }
    files
}

const EXAMPLES: [&str; 20] = [
    "handover",
    "literature",
    "brochure",
    "service-card",
    "shapes",
    "formulas",
    "charts",
    "diagrams",
    "letter",
    "contract",
    "report",
    "features",
    "references",
    "datasheet",
    "order-form",
    "review",
    "letterhead",
    "offer",
    "confirmation-form",
    "confirmation",
];

/// The files an example names besides pictures: other examples, rendered.
fn with_made_files(name: &str, files: &mut hieratic::Files) {
    match name {
        // The offer is written into the letterhead.
        "offer" => assert!(files.insert("letterhead.docx", example("letterhead"))),
        // The confirmation is the form, filled.
        "confirmation" => {
            assert!(files.insert("confirmation-form.docx", example("confirmation-form")));
        }
        _ => {}
    }
}

fn example(name: &str) -> Vec<u8> {
    let path = format!("{}/../../examples/{name}.json", env!("CARGO_MANIFEST_DIR"));
    let json = std::fs::read(&path).unwrap_or_else(|e| panic!("{path}: {e}"));
    let mut files = assets();
    with_made_files(name, &mut files);
    let options = hieratic::Options {
        files,
        ..hieratic::Options::default()
    };
    hieratic::render(&json, &options).unwrap_or_else(|e| panic!("{name}: {e}"))
}

#[test]
fn confirmation_from_the_form() {
    let p = Package::open(&example("confirmation"));
    p.assert_sound();
    let text = p.text();
    assert!(!text.contains("{{"), "{text}");
    assert!(text.contains("Order confirmation 2027-0311"));
    assert!(text.contains("Till with card reader (model T3)"));
    assert!(text.contains(
        "We deliver on 2 April 2027 to 3 Mill Lane, Leith. The delivery is sent by express."
    ));
    assert!(
        text.contains("£2,400.00") && text.contains("£3,780.00"),
        "{text}"
    );
    assert!(text.contains("Yours sincerely") && !text.contains("Kind regards"));
    assert!(!text.contains("No items were ordered."));
    assert_eq!(p.document().descendants("w:tr").len(), 5);
    let header = p.xml("word/header1.xml");
    assert_eq!(
        common::text_of(&header),
        "Order 2027-0311 · Harbour Bakery Ltd"
    );
}

#[test]
fn offer_on_the_letterhead() {
    let p = Package::open(&example("offer"));
    p.assert_sound();
    let text = p.text();
    assert!(text.contains("Offer 2027-014: a new till system"));
    assert!(!text.contains("This text stays behind"));
    // Both headers of the letterhead, with its logo and the watermark.
    let headers: Vec<&String> = p
        .parts
        .keys()
        .filter(|k| k.starts_with("word/header") && k.ends_with(".xml"))
        .collect();
    assert_eq!(headers.len(), 2);
    for name in headers {
        let header = p.xml(name);
        assert_eq!(header.descendants("v:shape").len(), 1);
        assert_eq!(header.descendants("pic:pic").len(), 1);
    }
    assert!(p.parts.contains_key("word/media/template1.png"));
    let theme = String::from_utf8(p.parts["word/theme/theme1.xml"].clone()).unwrap();
    assert!(theme.contains("Georgia") && theme.contains("0B6E8E"));
}

#[test]
fn letter() {
    let p = Package::open(&example("letter"));
    p.assert_sound();
    let text = p.text();
    assert!(text.contains("Dear Ms Whitcombe,"));
    assert!(text.contains("£7,170.00"));
    // The first page has its own header and footer.
    assert!(p.document().descendants("w:titlePg").len() == 1);
    assert_eq!(
        p.parts
            .keys()
            .filter(|k| k.starts_with("word/header"))
            .count(),
        2
    );
    assert_eq!(
        p.parts
            .keys()
            .filter(|k| k.starts_with("word/footer"))
            .count(),
        2
    );
    // Links leave the document through relationships, not through fields.
    let rels = String::from_utf8(p.parts["word/_rels/document.xml.rels"].clone()).unwrap();
    assert!(rels.contains("mailto:hello@nordlicht.example"));
    assert!(rels.contains("TargetMode=\"External\""));
    // Document properties.
    let core = p.xml("docProps/core.xml");
    assert_eq!(
        core.child("dc:title").unwrap().text(),
        "Offer for the renewal of your network"
    );
    assert_eq!(
        core.child("dcterms:created").unwrap().text(),
        "2026-12-18T00:00:00Z"
    );
}

#[test]
fn contract() {
    let p = Package::open(&example("contract"));
    p.assert_sound();
    let doc = p.document();
    // Headings are numbered by Word: the style carries the numbering.
    let styles = p.xml("word/styles.xml");
    let h1 = styles
        .elements()
        .find(|s| s.attr("w:styleId") == Some("Heading1"))
        .unwrap();
    assert!(h1.child("w:pPr").unwrap().child("w:numPr").is_some());
    let numbering = String::from_utf8(p.parts["word/numbering.xml"].clone()).unwrap();
    assert!(numbering.contains("w:val=\"§ %1\""), "{numbering}");
    assert!(numbering.contains("w:val=\"(%1)\""));
    assert!(numbering.contains("w:val=\"%2)\""));
    // The link to § 1 points at a bookmark.
    let link = doc.descendants("w:hyperlink");
    assert_eq!(link[0].attr("w:anchor"), Some("subject"));
    // A table inside a list item is indented to the text of the item.
    let table = &doc.descendants("w:tbl")[0];
    assert!(table.child("w:tblPr").unwrap().child("w:tblInd").is_some());
}

#[test]
fn report() {
    let p = Package::open(&example("report"));
    p.assert_sound();
    let doc = p.document();
    // Two sections: portrait, then landscape.
    let sections = doc.descendants("w:sectPr");
    assert_eq!(sections.len(), 2);
    assert_eq!(
        sections[1].child("w:pgSz").unwrap().attr("w:orient"),
        Some("landscape")
    );
    assert_eq!(sections[0].child("w:pgSz").unwrap().attr("w:orient"), None);
    // The table of contents is a field with the entries filled in.
    let text = String::from_utf8(p.parts["word/document.xml"].clone()).unwrap();
    assert!(
        text.contains("TOC \\o &quot;1-2&quot; \\h \\z \\u"),
        "the field code"
    );
    // Its lines lead to the headings, without dots that end in a gap.
    assert!(text.contains(r#"<w:hyperlink w:anchor="_Toc000000001""#));
    assert!(!text.contains("PAGEREF"));
    let paragraphs = p.paragraphs();
    assert!(paragraphs.iter().any(|t| t == "1 Summary"));
    assert!(paragraphs.iter().any(|t| t == "2.1 Hardware"));
    assert!(paragraphs.iter().any(|t| t == "5 Annex: device list"));
    // The theme carries the fonts and colours of the document.
    let theme = String::from_utf8(p.parts["word/theme/theme1.xml"].clone()).unwrap();
    assert!(theme.contains("Helvetica Neue") && theme.contains("0B5C7A"));
}

#[test]
fn the_same_input_gives_the_same_bytes() {
    for name in EXAMPLES {
        assert_eq!(example(name), example(name), "{name}");
    }
}

#[test]
fn examples_pass_the_check() {
    for name in EXAMPLES {
        let path = format!("{}/../../examples/{name}.json", env!("CARGO_MANIFEST_DIR"));
        let json = std::fs::read(path).unwrap();
        let mut files = assets();
        with_made_files(name, &mut files);
        assert_eq!(
            hieratic::check_with_files(&json, &hieratic::Limits::default(), &files),
            vec![],
            "{name}"
        );
    }
}

#[test]
fn features() {
    let p = Package::open(&example("features"));
    p.assert_sound();
    let doc = p.document();
    // Three sections: the document, the columns and the page of its own.
    assert_eq!(doc.descendants("w:sectPr").len(), 3);
    assert!(doc.descendants("w:bidi").len() >= 2);
    // Even pages are a setting of the whole document; every section
    // then names a header and a footer for them.
    let settings = p.xml("word/settings.xml");
    assert!(settings.child("w:evenAndOddHeaders").is_some());
    for sect in doc.descendants("w:sectPr") {
        let even = sect
            .elements()
            .filter(|e| e.name.ends_with("Reference") && e.attr("w:type") == Some("even"))
            .count();
        assert_eq!(even, 2);
    }
}

#[test]
fn references() {
    let p = Package::open(&example("references"));
    // Sound means, among other things: every reference, link and entry of
    // a list points at a bookmark that is there.
    p.assert_sound();
    assert_eq!(
        p.xml("word/footnotes.xml").descendants("w:footnote").len(),
        4
    );
    assert_eq!(p.xml("word/endnotes.xml").descendants("w:endnote").len(), 4);
    let text = p.text();
    for piece in ["Figure 1", "Table 1", "Listing 1"] {
        assert!(text.contains(piece), "{piece}");
    }
    let paragraphs = p.paragraphs();
    assert!(
        paragraphs
            .iter()
            .any(|t| t == "Table 1: Cost and effect of the options over ten years")
    );
    // The running head starts with the first heading.
    assert_eq!(
        common::text_of(&p.xml("word/header1.xml")),
        "1 SummaryCooling the server room"
    );
}

#[test]
fn datasheet() {
    let p = Package::open(&example("datasheet"));
    p.assert_sound();
    // The logo as SVG with its bitmap, and the photograph, each once.
    let media: Vec<&String> = p
        .parts
        .keys()
        .filter(|n| n.starts_with("word/media/"))
        .collect();
    assert_eq!(media.len(), 3, "{media:?}");
    assert_eq!(
        p.xml("word/header1.xml").descendants("asvg:svgBlip").len(),
        1
    );
    let doc = p.document();
    assert_eq!(doc.descendants("wp:anchor").len(), 1);
    assert_eq!(doc.descendants("wp:inline").len(), 1);
    // Every picture is described.
    for part in ["word/document.xml", "word/header1.xml"] {
        for d in p.xml(part).descendants("wp:docPr") {
            assert!(d.attr("descr").is_some_and(|a| !a.is_empty()), "{part}");
        }
    }
}

#[test]
fn the_schema_is_sound() {
    let schema = hieratic::schema();
    let text = serde_json::to_string(&schema).unwrap();
    // Every reference points at a definition that exists.
    let defs = schema["$defs"].as_object().expect("definitions");
    let mut rest = text.as_str();
    let mut seen = 0;
    while let Some(at) = rest.find("\"#/$defs/") {
        rest = &rest[at + 9..];
        let name = &rest[..rest.find('"').unwrap()];
        assert!(defs.contains_key(name), "missing definition {name}");
        seen += 1;
    }
    assert!(seen > 50, "only {seen} references");
    // The words of the format are in it.
    for word in [
        "paragraph",
        "heading",
        "table",
        "section",
        "toc",
        "page_number",
    ] {
        assert!(text.contains(&format!("\"{word}\"")), "{word}");
    }
    assert_eq!(schema, hieratic::schema(), "the schema is stable");
}

/// The blocks of one kind in the format description, in their order.
fn blocks_of(description: &str, kind: &str) -> Vec<String> {
    let start = format!("```{kind}\n");
    let mut found = Vec::new();
    let mut rest = description;
    while let Some(at) = rest.find(&start) {
        let body = &rest[at + start.len()..];
        let end = body.find("```").expect("a block that ends");
        found.push(body[..end].to_string());
        rest = &body[end..];
    }
    found
}

/// Every whole document the format description shows is a request that
/// works, so that the description cannot fall behind the code.
#[test]
fn the_documents_in_the_description_work() {
    let path = format!("{}/../../docs/FORMAT.md", env!("CARGO_MANIFEST_DIR"));
    let description = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}"));

    // The file the description changes, written from the text it shows.
    let shown = blocks_of(&description, "text")
        .into_iter()
        .find(|b| b.contains("{{#each items as it}}"))
        .expect("the text of the file to change");
    let paragraphs: Vec<serde_json::Value> = shown
        .lines()
        .map(|line| serde_json::json!({"type": "paragraph", "text": line}))
        .collect();
    let form = serde_json::json!({"hieratic": 1, "content": paragraphs}).to_string();
    let form = hieratic::render(form.as_bytes(), &hieratic::Options::default()).expect("the form");

    // The file whose places the description changes.
    let offer = br##"{"hieratic": 1, "content": [
        {"type": "heading", "level": 1, "text": "Offer"},
        {"type": "paragraph", "text": ["For ", {"type": "strong", "text": "CUSTOMER"}]},
        {"type": "table", "header": [["Item", "Qty", "Price"]],
         "rows": [["Desk", "1", "320.00"], ["Chair", "4", "560.00"], ["Shelf", "1", "80.00"], ["Rug", "1", "75.00"]]},
        {"type": "paragraph", "text": "Valid for 30 days."},
        {"type": "paragraph", "text": ["Plan: ", {"type": "control", "kind": "choice", "tag": "plan", "options": ["Basic", "Premium"], "value": "Basic"}]},
        {"type": "paragraph", "text": [{"type": "control", "kind": "checkbox", "tag": "newsletter"}, " Send me the newsletter"]},
        {"type": "paragraph", "text": "We deliver within two weeks."},
        {"type": "paragraph", "text": "Payment within 14 days."},
        {"type": "paragraph", "text": "DRAFT"},
        {"type": "paragraph", "text": "Kind regards"}
      ]}"##;
    let offer = hieratic::render(offer, &hieratic::Options::default()).expect("the offer");
    let offer = {
        let mut zip = hieratic::zip::ZipWriter::new();
        for entry in hieratic::zip::read(&offer, hieratic::zip::ZipLimits::default()).unwrap() {
            if entry.name == "word/document.xml" {
                // A bookmark around the name, as set in Word.
                let text = String::from_utf8(entry.data).unwrap();
                let at = text.find("CUSTOMER").expect("the name");
                let start = text[..at].rfind("<w:r>").expect("its run");
                let end = at + text[at..].find("</w:r>").expect("its end") + "</w:r>".len();
                let text = format!(
                    r#"{}<w:bookmarkStart w:id="40" w:name="customer"/>{}<w:bookmarkEnd w:id="40"/>{}"#,
                    &text[..start],
                    &text[start..end],
                    &text[end..]
                );
                zip.add(&entry.name, text.as_bytes()).unwrap();
            } else {
                zip.add(&entry.name, &entry.data).unwrap();
            }
        }
        zip.finish().unwrap()
    };

    let mut seen = 0;
    let mut changed = None;
    let mut places = None;
    for block in blocks_of(&description, "json") {
        let Ok(serde_json::Value::Object(doc)) = serde_json::from_str(&block) else {
            continue;
        };
        if !doc.contains_key("hieratic") {
            continue;
        }
        seen += 1;
        let mut files = assets();
        assert!(files.insert("letterhead.docx", example("letterhead")));
        assert!(files.insert("order.docx", form.clone()));
        assert!(files.insert("offer.docx", offer.clone()));
        for (name, look) in [("Example-Regular.ttf", 0x40), ("Example-Bold.ttf", 0x20)] {
            let font = common::fonts::Made {
                look,
                ..common::fonts::Made::new("Example Sans")
            };
            assert!(files.insert(name, font.font()));
        }
        // Other pictures for the ones in the offer.
        if block.contains("new-logo.svg") {
            let read = |name: &str| {
                let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/assets");
                std::fs::read(format!("{folder}/{name}")).unwrap()
            };
            // An offer that has some.
            let offer = br#"{"hieratic": 1,
                "page": {"header": [{"type": "image", "src": "logo.png", "width": "2cm", "alt": "Small"}]},
                "content": [
                  {"type": "image", "src": "logo.png", "width": "4cm", "alt": "Logo"},
                  {"type": "image", "src": "server-room.jpg", "width": "6cm", "alt": "A chair"}]}"#;
            let with = hieratic::Options {
                files: assets(),
                ..hieratic::Options::default()
            };
            let offer = hieratic::render(offer, &with).expect("the offer with pictures");
            files.insert("offer.docx", offer);
            assert!(files.insert("new-logo.svg", read("logo.svg")));
            assert!(files.insert("desk.jpg", read("server-room.jpg")));
        }
        if block.contains("letter.docx") {
            let letter = br#"{"hieratic": 1, "content": [["Dear ", {"type": "field", "name": "merge", "column": "Last Name"}]]}"#;
            let letter = hieratic::render(letter, &hieratic::Options::default());
            files.insert("letter.docx", letter.expect("a letter"));
        }
        if block.contains("report.docx") {
            let report = br#"{"hieratic": 1, "content": [
                {"type": "chart", "kind": "column", "title": "Revenue by quarter", "labels": ["Q1", "Q2"],
                 "series": [{"name": "2026", "values": [1, 2]}]},
                {"type": "chart", "kind": "scatter", "series": [{"name": "a", "points": [[1, 2]]}]}]}"#;
            let report = hieratic::render(report, &hieratic::Options::default());
            assert!(files.insert("report.docx", report.expect("the report with charts")));
        }
        let options = hieratic::Options {
            files,
            ..hieratic::Options::default()
        };
        let made = hieratic::render(block.as_bytes(), &options)
            .unwrap_or_else(|e| panic!("{e}\nin the description:\n{block}"));
        let p = Package::open(&made);
        p.assert_sound();
        match doc.get("edit").and_then(|e| e.as_str()) {
            Some("order.docx") => changed = Some(p.paragraphs()),
            Some("offer.docx") if block.contains("\"track_changes\"") => {
                let document = p.document();
                assert!(!document.descendants("w:ins").is_empty());
                assert!(!document.descendants("w:del").is_empty());
            }
            Some("offer.docx") if block.contains("\"content\"") => {
                assert!(p.text().contains("We deliver within two weeks."));
                assert!(p.parts.contains_key("word/charts/chart1.xml"));
            }
            Some("offer.docx") if block.contains("new-logo.svg") => {
                let has = |name: &str| p.parts.keys().any(|k| k.ends_with(name));
                assert!(has(".svg") && has(".jpeg") || has(".jpg"));
            }
            Some("offer.docx") => places = Some(p.text()),
            _ => {}
        }
    }
    assert!(seen >= 6, "{seen} documents found in the description");
    let places = places.expect("a request that changes places");
    for piece in [
        "For Harbour Bakery Ltd",
        "Desk\n1\n330.00",
        "Lamp\n2\n90.00",
        "Valid until 31 March.\nPrices are net.\nTerms",
        "Plan: Premium",
        "\u{2612} Send me the newsletter",
    ] {
        assert!(places.contains(piece), "{piece:?} is not in {places:?}");
    }
    assert!(
        !places.contains("DRAFT") && !places.contains("Rug"),
        "{places:?}"
    );
    assert_eq!(
        changed.expect("a request that changes a file"),
        [
            "Dear Harbour Bakery Ltd, we confirm your order.",
            "3 x Till, £2,400.00. 1 x Training, £900.00. ",
            "Total: £3,300.00",
            "Yours sincerely",
        ]
    );
}

/// A template of `examples/templates`, filled with its sample data.
fn filled(name: &str) -> Vec<u8> {
    let dir = format!("{}/../../examples/templates", env!("CARGO_MANIFEST_DIR"));
    let read = |file: String| std::fs::read(&file).unwrap_or_else(|e| panic!("{file}: {e}"));
    let options = hieratic::Options {
        data: Some(serde_json::from_slice(&read(format!("{dir}/{name}-data.json"))).unwrap()),
        ..hieratic::Options::default()
    };
    hieratic::render(&read(format!("{dir}/{name}.json")), &options)
        .unwrap_or_else(|e| panic!("{name}: {e}"))
}

#[test]
fn the_templates_fit_their_data() {
    let expected: [(&str, &[&str]); 7] = [
        (
            "letter",
            &["Sehr geehrte Frau Überbacher,", "18. Januar 2027"],
        ),
        ("offer", &["7.561,26", "14. Februar 2027", "je Monat"]),
        ("invoice", &["2.403,09", "8. Januar 2027", "6,5 Std."]),
        ("contract", &["224,91", "1. Februar 2027", "BD-2207"]),
        ("report", &["6.354,00", "Tabelle 1", "12. März 2027"]),
        ("minutes", &["Mittwoch, 3. Februar 2027", "Sofie Lang"]),
        ("cv", &["04/2021 – heute", "15. Januar 2027"]),
    ];
    for (name, pieces) in expected {
        let p = Package::open(&filled(name));
        p.assert_sound();
        let text = p.text().replace('\u{a0}', " ");
        assert!(!text.contains("{{"), "{name}");
        for piece in pieces {
            assert!(text.contains(piece), "{name}: {piece}");
        }
    }
}

#[test]
fn the_spacing_of_the_text_stays_out_of_tables() {
    let json = br#"{"hieratic": 1, "below": "9pt", "line_spacing": 2, "content": [
        {"type": "table", "rows": [["a"]]}]}"#;
    let p = Package::open(&hieratic::render(json, &hieratic::Options::default()).unwrap());
    let styles = p.xml("word/styles.xml");
    // Word lets a table style change what the defaults say, but not what
    // the style of the paragraph says.
    let defaults = styles.descendants("w:pPrDefault")[0].descendants("w:spacing")[0];
    assert_eq!(defaults.attr("w:after"), Some("180"));
    assert_eq!(defaults.attr("w:line"), Some("480"));
    let style = |id: &str| {
        styles
            .descendants("w:style")
            .into_iter()
            .find(|s| s.attr("w:styleId") == Some(id))
            .unwrap()
    };
    assert!(style("Normal").descendants("w:spacing").is_empty());
    let table = style("TableGrid").descendants("w:spacing")[0];
    assert_eq!(table.attr("w:after"), Some("0"));
}

#[test]
fn a_background_reaches_as_far_as_its_inset() {
    let json = br##"{"hieratic": 1, "content": [
        {"type": "paragraph", "fill": "#eeeeee", "inset": "6pt", "stroke": {"left": "2pt navy"}, "text": "a"},
        {"type": "paragraph", "fill": "#eeeeee", "text": "b"}]}"##;
    let p = Package::open(&hieratic::render(json, &hieratic::Options::default()).unwrap());
    let doc = p.document();
    let found = doc.descendants("w:pBdr");
    assert_eq!(found.len(), 1);
    let top = found[0].child("w:top").unwrap();
    assert_eq!(top.attr("w:space"), Some("6"));
    assert_eq!(top.attr("w:color"), Some("EEEEEE"));
    assert_eq!(found[0].child("w:left").unwrap().attr("w:sz"), Some("16"));
}
