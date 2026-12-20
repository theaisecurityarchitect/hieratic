//! Fonts that travel inside the document.

mod common;

use common::Package;
use common::fonts::Made;
use hieratic::{Files, Options};

fn with(files: &[(&str, Vec<u8>)], json: &str) -> Result<Vec<u8>, Vec<String>> {
    let mut handed = Files::new();
    for (name, data) in files {
        handed.insert(*name, data.clone());
    }
    let options = Options {
        files: handed,
        ..Options::default()
    };
    hieratic::render(json.as_bytes(), &options)
        .map_err(|e| e.problems().iter().map(ToString::to_string).collect())
}

const ONE: &str =
    r#"{"hieratic": 1, "fonts": ["a.ttf"], "theme": {"body_font": "Test Sans"}, "content": ["x"]}"#;

#[track_caller]
fn refused(font: Vec<u8>, piece: &str) {
    let found = with(&[("a.ttf", font)], ONE).expect_err(piece);
    assert!(
        found.len() == 1 && found[0].contains("/fonts/0") && found[0].contains(piece),
        "{found:?}"
    );
}

/// The fonts of a file as a reader gets them: the face, the key and the data.
fn stored(p: &Package) -> Vec<(String, String, Vec<u8>)> {
    let rels = p.xml("word/_rels/fontTable.xml.rels");
    let mut out = Vec::new();
    for font in p.xml("word/fontTable.xml").descendants("w:font") {
        for e in font.elements().filter(|e| e.name.starts_with("w:embed")) {
            let rel = rels
                .elements()
                .find(|r| r.attr("Id") == e.attr("r:id"))
                .unwrap();
            let guid = e.attr("w:fontKey").unwrap().to_owned();
            let hex: String = guid.chars().filter(char::is_ascii_hexdigit).collect();
            assert_eq!((hex.len(), guid.len()), (32, 38));
            let key: Vec<u8> = (0..16)
                .map(|i| u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).unwrap())
                .rev()
                .collect();
            let mut data = p.parts[&format!("word/{}", rel.attr("Target").unwrap())].clone();
            for i in 0..32 {
                data[i] ^= key[i % 16];
            }
            let name = format!("{} {}", font.attr("w:name").unwrap(), e.name);
            out.push((name, guid, data));
        }
    }
    out
}

#[test]
fn fonts_are_stored_as_word_stores_them() {
    let face = |look| {
        Made {
            look,
            ..Made::new("Test Sans")
        }
        .font()
    };
    let files = [
        ("bi.ttf", face(0x21)),
        ("r.ttf", face(0x40)),
        ("b.ttf", face(0x20)),
        ("i.ttf", face(0x01)),
    ];
    let json = r#"{"hieratic": 1, "fonts": ["bi.ttf", "r.ttf", "b.ttf", "i.ttf"], "content": [{"type": "paragraph", "font": "test sans", "text": "x"}]}"#;
    let bytes = with(&files, json).unwrap();
    assert_eq!(bytes, with(&files, json).unwrap());
    let p = Package::open(&bytes);
    p.assert_sound();
    let found = stored(&p);
    let names: Vec<&str> = found.iter().map(|f| f.0.as_str()).collect();
    assert_eq!(
        names,
        [
            "Test Sans w:embedRegular",
            "Test Sans w:embedBold",
            "Test Sans w:embedItalic",
            "Test Sans w:embedBoldItalic"
        ]
    );
    for (i, look) in [0x40, 0x20, 0x01, 0x21].into_iter().enumerate() {
        assert_eq!(found[i].2, face(look));
    }
    assert!(
        p.xml("word/settings.xml")
            .child("w:embedTrueTypeFonts")
            .is_some()
    );
    let table = p.xml("word/fontTable.xml");
    let entry = table.descendants("w:font");
    let entry = entry
        .iter()
        .find(|e| e.attr("w:name") == Some("Test Sans"))
        .unwrap();
    assert_eq!(
        entry.child("w:panose1").unwrap().attr("w:val"),
        Some("020B0604020202020204")
    );
}

#[test]
fn a_document_without_fonts_says_nothing_of_them() {
    let p = common::render(r#"{"hieratic": 1, "content": ["x"]}"#);
    assert!(!p.parts.keys().any(|k| k.contains("fontTable.xml.rels")));
    assert!(
        p.xml("word/settings.xml")
            .child("w:embedTrueTypeFonts")
            .is_none()
    );
}

#[test]
fn what_is_no_font_for_word_is_refused() {
    let good = Made::new("Test Sans").font();
    refused(Vec::new(), "not a font");
    refused(b"hello, this is text".to_vec(), "not a font");
    let start = |tag: &[u8]| [tag, &good[4..]].concat();
    refused(start(b"ttcf"), "a collection holds");
    refused(start(b"wOFF"), "cannot be unpacked");
    refused(start(b"wOF2"), "cannot be unpacked");
    for table in ["glyf", "head", "name", "OS/2", "cmap"] {
        let font = Made {
            leave_out: table,
            ..Made::new("Test Sans")
        };
        refused(font.font(), &format!("\"{table}\" is missing"));
    }
    let moving = Made {
        more: Some(b"fvar"),
        ..Made::new("Test Sans")
    };
    refused(moving.font(), "letters cannot be read");
    let twice = Made {
        more: Some(b"head"),
        ..Made::new("Test Sans")
    };
    refused(twice.font(), "a table twice");
    refused(Made::new("").font(), "name of its family");
    refused(Made::new("A\u{202E}B").font(), "name of its family");
}

/// A font packed for web pages: each table with its length before.
fn for_the_web(font: &[u8]) -> Vec<u8> {
    let word = |at: usize| u32::from_be_bytes(font[at..at + 4].try_into().unwrap());
    let count = usize::from(u16::from_be_bytes([font[4], font[5]]));
    let mut out = b"wOFF\0\x01\0\0\0\0\0\0".to_vec();
    out.extend((count as u16).to_be_bytes());
    out.resize(44, 0);
    let mut body: Vec<u8> = Vec::new();
    for i in 0..count {
        let at = 12 + i * 16;
        let (start, len) = (word(at + 8) as usize, word(at + 12) as usize);
        let plain = &font[start..start + len];
        let packed = miniz_oxide::deflate::compress_to_vec_zlib(plain, 6);
        let packed = if packed.len() < len { &packed } else { plain };
        out.extend(&font[at..at + 4]);
        for n in [44 + count * 20 + body.len(), packed.len(), len, 0] {
            out.extend((n as u32).to_be_bytes());
        }
        body.extend(packed);
    }
    out.extend(body);
    out
}

/// Several fonts in one file.
fn together(fonts: &[Vec<u8>]) -> Vec<u8> {
    let mut out = b"ttcf\0\x01\0\0".to_vec();
    out.extend((fonts.len() as u32).to_be_bytes());
    let head = 12 + fonts.len() * 4;
    let mut body: Vec<u8> = Vec::new();
    for font in fonts {
        let begin = head + body.len();
        out.extend((begin as u32).to_be_bytes());
        let mut font = font.clone();
        for i in 0..usize::from(font[5]) {
            let at = 12 + i * 16 + 8;
            let old = u32::from_be_bytes(font[at..at + 4].try_into().unwrap());
            font[at..at + 4].copy_from_slice(&(old + begin as u32).to_be_bytes());
        }
        body.extend(font);
    }
    out.extend(body);
    out
}

#[test]
fn packed_fonts_and_collections_are_taken_apart() {
    let good = Made::new("Test Sans").font();
    let p = Package::open(&with(&[("a.ttf", for_the_web(&good))], ONE).unwrap());
    let tables = |font: &[u8]| {
        let mut list: Vec<Vec<u8>> = (0..usize::from(font[5]))
            .map(|i| font[12 + i * 16..16 + i * 16].to_vec())
            .collect();
        list.sort();
        list
    };
    assert_eq!(tables(&stored(&p)[0].2), tables(&good));
    // Of a collection what is used comes along.
    let both = together(&[good, Made::new("Other Sans").font()]);
    let p = Package::open(&with(&[("a.ttf", both.clone())], ONE).unwrap());
    assert_eq!(stored(&p).len(), 1);
    let found = with(
        &[("a.ttf", both.clone())],
        &ONE.replace("Test Sans", "Arial"),
    );
    assert!(found.unwrap_err()[0].contains("no text uses the font"));
    // Cut off or changed anywhere, they give an answer.
    for font in [for_the_web(&Made::new("Test Sans").font()), both] {
        for at in 0..font.len().min(700) {
            let _ = with(&[("a.ttf", font[..at].to_vec())], ONE);
            for value in [0, 1, 0x7F, 0xFF] {
                let mut bad = font.clone();
                bad[at] = value;
                let _ = with(&[("a.ttf", bad)], ONE);
            }
        }
    }
}

#[test]
fn a_name_too_long_for_word_is_shortened_everywhere() {
    let long = "A family with a name that is far too long";
    let json = format!(
        r#"{{"hieratic": 1, "fonts": ["a.ttf"], "content": [{{"type": "paragraph", "font": "{}", "text": "{long}"}}]}}"#,
        long.to_uppercase()
    );
    let p = Package::open(&with(&[("a.ttf", Made::new(long).font())], &json).unwrap());
    let document = p.document();
    let fonts = document.descendants("w:rFonts");
    let name = fonts[0].attr("w:ascii").unwrap();
    assert!(
        name.len() <= 31 && name.starts_with("A family with"),
        "{name}"
    );
    assert!(common::text_of(&document).contains(long));
    let table = p.xml("word/fontTable.xml");
    let entry = table
        .descendants("w:font")
        .into_iter()
        .find(|e| e.attr("w:name") == Some(name))
        .unwrap();
    assert!(entry.child("w:embedRegular").is_some());
    // The font itself says the same name.
    let font = &stored(&p)[0].2;
    let utf16: Vec<u8> = name.encode_utf16().flat_map(u16::to_be_bytes).collect();
    assert!(font.windows(utf16.len()).any(|w| w == utf16));
}

#[test]
fn letters_beside_signs_make_no_font_of_signs() {
    let font = Made {
        pages: 1 << 31 | 1,
        ..Made::new("Test Sans")
    };
    let p = Package::open(&with(&[("a.ttf", font.font())], ONE).unwrap());
    let table = p.xml("word/fontTable.xml");
    let entry = table.descendants("w:font");
    let entry = entry
        .iter()
        .find(|e| e.attr("w:name") == Some("Test Sans"))
        .unwrap();
    assert_eq!(entry.child("w:charset").unwrap().attr("w:val"), Some("00"));
}

#[test]
fn the_rights_of_the_maker_are_kept() {
    let font = |rights| {
        Made {
            rights,
            ..Made::new("Test Sans")
        }
        .font()
    };
    refused(font(0x0002), "does not allow it");
    refused(font(0x0004), "not changed any more");
    refused(font(0x0208), "pictures of its letters");
    for free in [0, 0x0008, 0x000C, 0x0100] {
        assert!(with(&[("a.ttf", font(free))], ONE).is_ok(), "{free:#x}");
    }
}

/// A font cut off anywhere, or with any byte changed, gives an answer.
#[test]
fn damaged_fonts_are_no_danger() {
    let good = Made::new("Test Sans").font();
    for end in 0..good.len() {
        assert!(
            with(&[("a.ttf", good[..end].to_vec())], ONE).is_err(),
            "{end}"
        );
    }
    for at in 0..good.len() {
        for value in [0, 1, 0x7F, 0xFF] {
            let mut bad = good.clone();
            bad[at] = value;
            if let Ok(bytes) = with(&[("a.ttf", bad)], ONE) {
                assert!(bytes.len() > 100);
            }
        }
    }
    // What hides behind the last table stays outside.
    let mut more = good.clone();
    more.extend(b"a secret");
    let p = Package::open(&with(&[("a.ttf", more)], ONE).unwrap());
    assert_eq!(stored(&p)[0].2, good);
}

#[test]
fn mistakes_with_fonts_are_named() {
    let a = || ("a.ttf", Made::new("Test Sans").font());
    let one = |files: &[(&str, Vec<u8>)], json: &str, pieces: &[&str]| {
        let found = with(files, json).expect_err("a problem");
        assert_eq!(found.len(), 1, "{found:?}");
        for p in pieces {
            assert!(found[0].contains(p), "{p}: {found:?}");
        }
    };
    one(&[], ONE, &["/fonts/0", "a.ttf", "handed over"]);
    one(
        &[a()],
        r#"{"hieratic": 1, "fonts": ["a.ttf"], "content": ["x"]}"#,
        &["/fonts/0", "no text uses", "Test Sans"],
    );
    one(
        &[a(), ("b.ttf", a().1)],
        &ONE.replace(r#"["a.ttf"]"#, r#"["a.ttf", "b.ttf"]"#),
        &["/fonts/1", "there already"],
    );
    one(&[a()], &ONE.replace(r#"["a.ttf"]"#, "3"), &["/fonts"]);
}

#[test]
fn fonts_of_a_template_are_carried_over() {
    let font = Made::new("Test Sans").font();
    let letterhead = with(&[("a.ttf", font.clone())], ONE).unwrap();
    let json = r#"{"hieratic": 1, "template": "t.docx", "content": ["New"]}"#;
    let p = Package::open(&with(&[("t.docx", letterhead.clone())], json).unwrap());
    p.assert_sound();
    let found = stored(&p);
    assert_eq!((found.len(), &found[0].2), (1, &font));

    // One of the document goes before the same one of the template.
    let own = Made {
        rights: 8,
        ..Made::new("Test Sans")
    };
    let json = r#"{"hieratic": 1, "template": "t.docx", "fonts": ["b.ttf"], "content": ["New"]}"#;
    let files = [("t.docx", letterhead.clone()), ("b.ttf", own.font())];
    let found = stored(&Package::open(&with(&files, json).unwrap()));
    assert_eq!((found.len(), &found[0].2), (1, &own.font()));

    // Part of a font, or one that Word left empty, does not come along; the
    // rest of the table does.
    let json = r#"{"hieratic": 1, "template": "t.docx", "content": ["New"]}"#;
    let part = common::in_part(&letterhead, "word/fontTable.xml", |t| {
        t.replace("w:fontKey=", "w:subsetted=\"1\" w:fontKey=")
    });
    let p = Package::open(&with(&[("t.docx", part)], json).unwrap());
    p.assert_sound();
    assert!(!p.parts.keys().any(|k| k.ends_with(".odttf")));
    let table = p.xml("word/fontTable.xml");
    let names = table.descendants("w:font");
    assert!(names.iter().any(|f| f.attr("w:name") == Some("Test Sans")));
    assert!(table.descendants("w:embedRegular").is_empty());
}

#[test]
fn a_file_that_is_changed_keeps_its_fonts() {
    let file = with(&[("a.ttf", Made::new("Test Sans").font())], ONE).unwrap();
    let json =
        r#"{"hieratic": 1, "edit": "f.docx", "changes": [{"after": 1, "content": ["New"]}]}"#;
    let p = Package::open(&with(&[("f.docx", file)], json).unwrap());
    p.assert_sound();
    assert_eq!(stored(&p).len(), 1);
}

/// A copy of an archive with some parts changed.
fn changed(archive: &[u8], change: impl Fn(&str, Vec<u8>) -> Vec<u8>) -> Vec<u8> {
    use hieratic::zip::{ZipLimits, ZipWriter, read};
    let mut zip = ZipWriter::new();
    for entry in read(archive, ZipLimits::default()).unwrap() {
        let data = change(&entry.name, entry.data);
        zip.add(&entry.name, &data).unwrap();
    }
    zip.finish().unwrap()
}

#[test]
fn many_names_at_one_place_take_no_time() {
    // Every entry points at the same long text, which no name may hold.
    let count = 5400u16;
    let mut names = Vec::new();
    names.extend([0, count, 0].map(u16::to_be_bytes).concat());
    for _ in 0..count {
        names.extend([3, 1, 0x407, 1, 64000, 0].map(u16::to_be_bytes).concat());
    }
    let font = Made {
        names: Some(names),
        ..Made::new("Test Sans")
    }
    .font();
    let start = std::time::Instant::now();
    refused(font, "name of its family");
    assert!(start.elapsed().as_secs() < 3, "{:?}", start.elapsed());
}

#[test]
fn a_font_of_signs_is_one() {
    let font = Made {
        encoding: 0,
        pages: 1 << 31,
        ..Made::new("Test Signs")
    }
    .font();
    let json = r#"{"hieratic": 1, "fonts": ["a.ttf"], "content": [{"type": "paragraph", "font": "Test Signs", "text": "x"}]}"#;
    let p = Package::open(&with(&[("a.ttf", font)], json).unwrap());
    let table = p.xml("word/fontTable.xml");
    let entry = table.descendants("w:font");
    let entry = entry
        .iter()
        .find(|e| e.attr("w:name") == Some("Test Signs"))
        .unwrap();
    assert_eq!(entry.child("w:charset").unwrap().attr("w:val"), Some("02"));
}

#[test]
fn fonts_that_are_used_without_being_named_are_taken() {
    for family in ["Calibri", "Courier New", "Cambria Math"] {
        let json = r#"{"hieratic": 1, "fonts": ["a.ttf"], "content": ["x"]}"#;
        let made = with(&[("a.ttf", Made::new(family).font())], json);
        assert!(made.is_ok(), "{family}: {made:?}");
    }
}

#[test]
fn fonts_of_a_template_stay_where_they_stood() {
    let base = with(&[("a.ttf", Made::new("Test Sans").font())], ONE).unwrap();
    // The table gives the family another name, and the face another place;
    // and it names the same font over and over.
    let template = changed(&base, |name, data| match name {
        "word/fontTable.xml" => {
            let text = String::from_utf8(data).unwrap();
            let text = text
                .replace("Test Sans", "Тест")
                .replace("w:embedRegular", "w:embedBold");
            let at = text.find("<w:embedBold").unwrap();
            let end = at + text[at..].find("/>").unwrap() + 2;
            let face = text[at..end].to_owned();
            text.replace(&face, &face.repeat(50_000)).into_bytes()
        }
        _ => data,
    });
    let json = r#"{"hieratic": 1, "template": "t.docx", "content": ["x"]}"#;
    let start = std::time::Instant::now();
    let p = Package::open(&with(&[("t.docx", template)], json).unwrap());
    assert!(start.elapsed().as_secs() < 10, "{:?}", start.elapsed());
    let names: Vec<String> = stored(&p).into_iter().map(|(name, ..)| name).collect();
    assert_eq!(names, ["Тест w:embedBold"]);
    // Damaged references to fonts cost the fonts and nothing else.
    let damaged = changed(&base, |name, data| match name {
        "word/_rels/fontTable.xml.rels" => b"<Relationships".to_vec(),
        _ => data,
    });
    assert!(with(&[("t.docx", damaged)], json).is_ok());
}

// The nineteenth review, 1
#[test]
fn one_font_under_many_names_is_taken_a_few_times() {
    let letterhead = with(&[("a.ttf", Made::new("Test Sans").font())], ONE).unwrap();
    let many = common::in_part(&letterhead, "word/fontTable.xml", |t| {
        let from = t.find("<w:font w:name=\"Test Sans\"").unwrap();
        let to = from + t[from..].find("</w:font>").unwrap() + 9;
        let copies: String = (0..6000)
            .map(|i| t[from..to].replace("Test Sans", &format!("F{i}")))
            .collect();
        format!("{}{copies}{}", &t[..from], &t[to..])
    });
    let start = std::time::Instant::now();
    let json = r#"{"hieratic": 1, "template": "t.docx", "content": ["New"]}"#;
    let p = Package::open(&with(&[("t.docx", many)], json).unwrap());
    p.assert_sound();
    let fonts = p.parts.keys().filter(|k| k.ends_with(".odttf")).count();
    assert!((1..=32).contains(&fonts), "{fonts}");
    assert!(start.elapsed().as_secs() < 8, "{:?}", start.elapsed());
}
