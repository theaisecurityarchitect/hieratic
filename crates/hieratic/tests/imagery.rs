//! Other pictures in an existing file.

mod common;

use common::{Package, text_of};
use hieratic::xml::Element;
use hieratic::{Files, Limits, Options, picture::solid_png};

const LOGO: &[u8] = include_bytes!("../../../examples/assets/logo.png");
const SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="40" height="20"><rect width="40" height="20" fill="red"/></svg>"#;

fn options(file: &[u8]) -> Options {
    let mut files = Files::new();
    files.insert("f.docx", file.to_vec());
    files.insert("logo.png", LOGO.to_vec());
    files.insert("wide.png", solid_png(200, 50, [200, 0, 0, 255]));
    files.insert("tall.png", solid_png(50, 200, [0, 0, 200, 255]));
    files.insert("new.svg", SVG.as_bytes().to_vec());
    files.insert("note.txt", b"no picture".to_vec());
    Options {
        files,
        ..Options::default()
    }
}

fn made(json: &str) -> Vec<u8> {
    hieratic::render(json.as_bytes(), &options(b"")).unwrap_or_else(|e| panic!("{e}"))
}

fn try_edit(file: &[u8], rest: &str) -> Result<Vec<u8>, Vec<String>> {
    let json = format!(r#"{{"hieratic": 1, "edit": "f.docx", {rest}}}"#);
    hieratic::render(json.as_bytes(), &options(file))
        .map_err(|e| e.problems().iter().map(ToString::to_string).collect())
}

fn edit(file: &[u8], rest: &str) -> Package {
    let p = Package::open(&try_edit(file, rest).unwrap_or_else(|e| panic!("{e:?}")));
    p.assert_sound();
    for (name, data) in &p.parts {
        assert!(!data.contains(&1u8) || !name.ends_with(".xml"), "{name}");
    }
    p
}

fn square() -> Vec<u8> {
    made(
        r#"{"hieratic": 1, "page": {"header": [{"type": "image", "src": "logo.png", "alt": "Logo", "width": "30mm"}]},
        "content": [{"type": "image", "src": "tall.png", "alt": "First", "width": "40mm", "height": "40mm", "fit": "stretch"},
          ["Text ", {"type": "image", "src": "logo.png", "alt": "Logo", "width": "30mm"}]]}"#,
    )
}

/// Width and height of the pictures in millimetres.
fn sizes(root: &Element) -> Vec<(f64, f64)> {
    root.descendants("wp:extent")
        .iter()
        .map(|e| {
            let mm = |k: &str| (e.attr(k).unwrap().parse::<f64>().unwrap() / 3600.0).round() / 10.0;
            (mm("cx"), mm("cy"))
        })
        .collect()
}

/// The bytes of the files the pictures of a part show.
fn shown<'a>(p: &'a Package, part: &str) -> Vec<&'a [u8]> {
    let root = p.xml(part);
    let rels = p.xml(
        &part
            .replace("word/", "word/_rels/")
            .replace(".xml", ".xml.rels"),
    );
    root.descendants("a:blip")
        .iter()
        .map(|b| {
            let id = b.attr("r:embed").unwrap();
            let target = rels
                .elements()
                .find(|r| r.attr("Id") == Some(id))
                .and_then(|r| r.attr("Target"))
                .unwrap();
            p.parts[&format!("word/{target}")].as_slice()
        })
        .collect()
}

#[test]
fn a_picture_gets_another_file() {
    let file = square();
    let found = hieratic::inspect(&file, &Limits::default()).unwrap();
    let images = found["images"].as_array().unwrap();
    assert_eq!(images.len(), 3);
    let first = images.iter().find(|i| i["alt"] == "First").unwrap();
    assert_eq!(first["image"], 1);
    assert_eq!(first["block"], 1);
    assert_eq!(first["width"], "40.0mm");

    let wide = solid_png(200, 50, [200, 0, 0, 255]);
    for (fit, size, cut) in [
        ("", (40.0, 10.0), false),
        (r#", "fit": "cover""#, (40.0, 40.0), true),
        (r#", "fit": "stretch""#, (40.0, 40.0), false),
    ] {
        let p = edit(
            &file,
            &format!(r#""changes": [{{"image": 1, "src": "wide.png"{fit}}}]"#),
        );
        let document = p.document();
        assert_eq!(sizes(&document)[0], size);
        assert_eq!(!document.descendants("a:srcRect").is_empty(), cut);
        assert_eq!(shown(&p, "word/document.xml")[0], wide.as_slice());
        // The old one is gone, the other one stays.
        let media = p.parts.keys().filter(|n| n.contains("media/")).count();
        assert_eq!(media, 2);
    }
}

#[test]
fn a_picture_is_called_by_its_alternative_text() {
    let file = square();
    let p = edit(
        &file,
        r#""changes": [{"image": "Logo", "src": "new.svg", "alt": "New logo"}]"#,
    );
    let document = p.document();
    assert_eq!(document.descendants("asvg:svgBlip").len(), 1);
    assert_eq!(
        document.descendants("wp:docPr")[1].attr("descr"),
        Some("New logo")
    );
    let header = p
        .parts
        .keys()
        .find(|n| n.starts_with("word/header"))
        .unwrap()
        .clone();
    assert_eq!(p.xml(&header).descendants("asvg:svgBlip").len(), 1);
    assert_eq!(p.parts.keys().filter(|n| n.ends_with(".svg")).count(), 1);
    // Only there.
    let p = edit(
        &file,
        r#""changes": [{"image": "Logo", "in": "header", "src": "wide.png"}]"#,
    );
    let wide = solid_png(200, 50, [200, 0, 0, 255]);
    assert_eq!(shown(&p, &header)[0], wide.as_slice());
    // The logo itself, without the notes of the program that drew it.
    let notes = LOGO.windows(4).position(|w| w == b"eXIf").unwrap() - 4;
    let kept = [&LOGO[..notes], &LOGO[notes + 56 + 12..]].concat();
    assert_eq!(shown(&p, "word/document.xml")[1], kept);
}

#[test]
fn data_names_pictures() {
    let file = made(
        r#"{"hieratic": 1, "content": [
          {"type": "table", "header": [["Who", "Photo"]], "rows": [
            ["PLACE each people as p", ""],
            ["NAME", {"content": [{"type": "image", "src": "logo.png", "alt": "PHOTO", "width": "20mm", "height": "20mm"}]}],
            ["PLACE end", ""]]},
          "End"]}"#,
    );
    // Placeholders as somebody would type them in Word.
    let file = common::in_part(&file, "word/document.xml", |x| {
        x.replace("PLACE each people as p", "{{#each people as p}}")
            .replace("PLACE end", "{{/each}}")
            .replace("NAME", "{{ p.name }}")
            .replace("PHOTO", "{{ p.photo | picture }}Photo of {{ p.name }}")
    });
    let found = hieratic::inspect(&file, &Limits::default()).unwrap();
    assert!(
        found["placeholders"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p == "{{ p.photo | picture }}")
    );
    let data = r#""data": {"people": [{"name": "Ada", "photo": "wide.png"}, {"name": "Bo", "photo": ""},
        {"name": "Cy", "photo": "tall.png"}]}"#;
    let p = edit(&file, &format!(r#"{data}, "changes": [{{"fill": true}}]"#));
    let document = p.document();
    assert!(text_of(&document).contains("Bo"));
    let alts: Vec<&str> = document
        .descendants("wp:docPr")
        .iter()
        .filter_map(|d| d.attr("descr"))
        .collect();
    assert_eq!(alts, ["Photo of Ada", "Photo of Cy"]);
    assert_eq!(sizes(&document), [(20.0, 5.0), (5.0, 20.0)]);
    assert_eq!(p.parts.keys().filter(|n| n.contains("media/")).count(), 2);
    // The rows that held only the start and the end are gone.
    assert_eq!(document.descendants("w:tr").len(), 4);

    let wrong = data.replace("tall.png", "nobody.png");
    let found = try_edit(&file, &format!(r#"{wrong}, "changes": [{{"fill": true}}]"#)).unwrap_err();
    assert!(
        found.len() == 1 && found[0].contains("nobody.png"),
        "{found:?}"
    );
    let wrong = data.replace("tall.png", "note.txt");
    let found = try_edit(&file, &format!(r#"{wrong}, "changes": [{{"fill": true}}]"#)).unwrap_err();
    assert!(
        found.len() == 1 && found[0].contains("note.txt"),
        "{found:?}"
    );
}

#[test]
fn pictures_can_be_tracked() {
    let file = square();
    let tracked = try_edit(
        &file,
        r#""track_changes": true, "changes": [{"image": 1, "src": "wide.png"}]"#,
    )
    .unwrap();
    Package::open(&tracked).assert_sound();
    let back = edit(&tracked, r#""changes": [{"reject": true}]"#);
    let tall = solid_png(50, 200, [0, 0, 200, 255]);
    assert_eq!(shown(&back, "word/document.xml")[0], tall.as_slice());
    let wide = solid_png(200, 50, [200, 0, 0, 255]);
    let on = edit(&tracked, r#""changes": [{"accept": true}]"#);
    assert_eq!(shown(&on, "word/document.xml")[0], wide.as_slice());
}

#[test]
fn mistakes_with_pictures_are_told() {
    let file = square();
    for (changes, piece) in [
        (r#"{"image": 3, "src": "wide.png"}"#, "no picture 3"),
        (r#"{"image": "Nobody", "src": "wide.png"}"#, "\"First\""),
        (r#"{"image": 1}"#, "no file for it"),
        (r#"{"image": 1, "src": "gone.png"}"#, "no file named"),
        (r#"{"image": 1, "src": "note.txt"}"#, "note.txt"),
        (
            r#"{"image": 1, "src": "wide.png", "text": "x"}"#,
            "does not go with",
        ),
        (
            r#"{"image": 1, "src": "wide.png", "fit": "big"}"#,
            "contain",
        ),
        (
            r#"{"image": 1, "src": "https://example.org/a.png"}"#,
            "opens no web addresses",
        ),
        (r#"{"src": "wide.png"}"#, "needs a place"),
    ] {
        let found = try_edit(&file, &format!(r#""changes": [{changes}]"#)).expect_err(piece);
        assert!(
            found.len() == 1 && found[0].contains(piece),
            "{piece}: {found:?}"
        );
    }
}
