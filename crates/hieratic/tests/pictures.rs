//! Pictures: found by name or carried in the JSON, sized, cut, turned,
//! placed in the line or floating, and refused when they are not safe.

mod common;

use common::Package;
use hieratic::picture::solid_png;
use hieratic::{Files, Limits, Options};

const SVG: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 96 48"><rect width="96" height="48" fill="#06c"/></svg>"##;

fn files() -> Files {
    let mut files = Files::new();
    // 200 by 100 pixels: 200 pt by 100 pt at 72 to the inch.
    files.insert("wide.png", solid_png(200, 100, [10, 90, 160, 255]));
    files.insert("huge.png", solid_png(3000, 1500, [200, 40, 40, 255]));
    files.insert("mark.svg", SVG.to_vec());
    files
}

fn options() -> Options {
    Options {
        files: files(),
        ..Options::default()
    }
}

fn render(content: &str) -> Package {
    let json = format!("{{\"hieratic\": 1, \"content\": {content}}}");
    let bytes = hieratic::render(json.as_bytes(), &options()).unwrap_or_else(|e| panic!("{e}"));
    let p = Package::open(&bytes);
    p.assert_sound();
    p
}

fn problems_with(content: &str, options: &Options) -> Vec<String> {
    let json = format!("{{\"hieratic\": 1, \"content\": {content}}}");
    match hieratic::render(json.as_bytes(), options) {
        Ok(_) => Vec::new(),
        Err(e) => e.problems().iter().map(ToString::to_string).collect(),
    }
}

fn refused(content: &str, piece: &str) {
    let found = problems_with(content, &options());
    assert!(
        found.iter().any(|p| p.contains(piece)),
        "expected \"{piece}\" in {found:?}"
    );
}

/// The sizes of the pictures of a part, in points.
fn sizes(p: &Package, part: &str) -> Vec<(f64, f64)> {
    p.xml(part)
        .descendants("wp:extent")
        .iter()
        .map(|e| {
            let n = |k| e.attr(k).unwrap().parse::<f64>().unwrap() / 12700.0;
            (n("cx"), n("cy"))
        })
        .collect()
}

fn media(p: &Package) -> Vec<&str> {
    p.parts
        .keys()
        .filter(|n| n.starts_with("word/media/"))
        .map(String::as_str)
        .collect()
}

#[test]
fn a_picture_is_stored_once_and_sized() {
    let p = render(
        r#"[
        {"type": "image", "src": "wide.png", "alt": "A blue bar"},
        {"type": "image", "src": "wide.png", "width": "100pt"},
        {"type": "image", "src": "wide.png", "height": "25pt"},
        {"type": "image", "src": "wide.png", "width": "50%"},
        {"type": "image", "src": "huge.png"},
        ["in a line ", {"type": "img", "src": "wide.png", "height": "10pt"}, " of text"]
        ]"#,
    );
    // Two files, however often they are placed.
    assert_eq!(
        media(&p),
        ["word/media/image1.png", "word/media/image2.png"]
    );
    let types = String::from_utf8(p.parts["[Content_Types].xml"].clone()).unwrap();
    assert!(types.contains("Extension=\"png\" ContentType=\"image/png\""));
    let s = sizes(&p, "word/document.xml");
    assert_eq!(s[0], (200.0, 100.0));
    assert_eq!(s[1], (100.0, 50.0));
    assert_eq!(s[2], (50.0, 25.0));
    // Half of the text width of A4 with margins of 2.5 cm.
    let text_width = (210.0 - 50.0) / 25.4 * 72.0;
    assert!((s[3].0 - text_width / 2.0).abs() < 0.1, "{:?}", s[3]);
    // Too large for the page: made smaller, in its shape.
    assert!(
        (s[4].0 - text_width).abs() < 0.1 && (s[4].0 / s[4].1 - 2.0).abs() < 0.01,
        "{:?}",
        s[4]
    );
    assert_eq!(s[5], (20.0, 10.0));
    let doc = p.document();
    assert_eq!(doc.descendants("wp:inline").len(), 6);
    let described: Vec<_> = doc
        .descendants("wp:docPr")
        .iter()
        .filter_map(|d| d.attr("descr").map(str::to_owned))
        .collect();
    assert_eq!(described, ["A blue bar"]);
    // Every drawing has a number of its own.
    let mut ids: Vec<_> = doc
        .descendants("wp:docPr")
        .iter()
        .map(|d| d.attr("id").unwrap().to_owned())
        .collect();
    ids.sort();
    ids.dedup();
    assert_eq!(ids.len(), 6);
}

#[test]
fn fit_cut_and_turn() {
    let p = render(
        r#"[
        {"type": "image", "src": "wide.png", "width": "50pt", "height": "50pt"},
        {"type": "image", "src": "wide.png", "width": "50pt", "height": "50pt", "fit": "contain"},
        {"type": "image", "src": "wide.png", "width": "50pt", "height": "50pt", "fit": "stretch"},
        {"type": "image", "src": "wide.png", "width": "50pt", "crop": {"left": 50}},
        {"type": "image", "src": "wide.png", "width": "60pt", "rotate": 90, "stroke": "2pt red"}
        ]"#,
    );
    let s = sizes(&p, "word/document.xml");
    assert_eq!(s[0], (50.0, 50.0));
    assert_eq!(s[1], (50.0, 25.0));
    assert_eq!(s[2], (50.0, 50.0));
    // Half of the picture is left: 100 by 100, shown 50 wide.
    assert_eq!(s[3], (50.0, 50.0));
    let doc = p.document();
    let cuts: Vec<_> = doc
        .descendants("a:srcRect")
        .iter()
        .map(|r| {
            (
                r.attr("l").unwrap().to_owned(),
                r.attr("r").unwrap().to_owned(),
                r.attr("t").unwrap().to_owned(),
            )
        })
        .collect();
    // To cover a square, a quarter is cut off at each side.
    assert_eq!(cuts[0], ("25000".into(), "25000".into(), "0".into()));
    assert_eq!(cuts[1], ("50000".into(), "0".into(), "0".into()));
    assert_eq!(cuts.len(), 2);
    // Word is told the size before the turn.
    assert_eq!(s[4], (60.0, 30.0));
    let turned = doc.descendants("a:xfrm");
    assert_eq!(turned[4].attr("rot"), Some("5400000"));
    let line = doc.descendants("a:ln");
    assert_eq!(line[0].attr("w"), Some("25400"));
    assert_eq!(
        line[0].descendants("a:srgbClr")[0].attr("val"),
        Some("FF4136")
    );
}

#[test]
fn floating_pictures() {
    let p = render(
        r#"[
        [{"type": "image", "src": "wide.png", "width": "100pt", "wrap": "square", "x": "right", "distance": "6pt", "wrap_side": "left"}, "Text around it."],
        {"type": "image", "src": "wide.png", "wrap": "behind", "x": "center", "y": "bottom", "x_from": "page"},
        [{"type": "image", "src": "wide.png", "wrap": "tight", "x": "1cm", "y": "2cm", "y_from": "page"}, "t"],
        [{"type": "image", "src": "wide.png", "wrap": "top_bottom"}, "t"],
        [{"type": "image", "src": "wide.png", "wrap": "front"}, "t"]
        ]"#,
    );
    let doc = p.document();
    let anchors = doc.descendants("wp:anchor");
    assert_eq!(anchors.len(), 5);
    assert_eq!(anchors[0].attr("distL"), Some("76200"));
    let h = anchors[0].child("wp:positionH").unwrap();
    assert_eq!(
        (h.attr("relativeFrom"), h.text().as_str()),
        (Some("column"), "right")
    );
    assert_eq!(
        anchors[0].child("wp:wrapSquare").unwrap().attr("wrapText"),
        Some("left")
    );
    // A place by a word is measured from the margins.
    assert_eq!(anchors[1].attr("behindDoc"), Some("1"));
    let v = anchors[1].child("wp:positionV").unwrap();
    assert_eq!(
        (v.attr("relativeFrom"), v.text().as_str()),
        (Some("margin"), "bottom")
    );
    assert!(anchors[1].child("wp:wrapNone").is_some());
    let v = anchors[2].child("wp:positionV").unwrap();
    assert_eq!(
        (v.attr("relativeFrom"), v.text().as_str()),
        (Some("page"), "720000")
    );
    assert!(anchors[2].child("wp:wrapTight").is_some());
    assert!(anchors[3].child("wp:wrapTopAndBottom").is_some());
    assert_eq!(anchors[4].attr("behindDoc"), Some("0"));
    // Each floats over the others in the order it comes.
    let mut heights: Vec<_> = anchors
        .iter()
        .map(|a| a.attr("relativeHeight").unwrap().to_owned())
        .collect();
    heights.dedup();
    assert_eq!(heights.len(), 5);
}

#[test]
fn svg_with_and_without_a_bitmap() {
    let p = render(
        r#"[
        {"type": "image", "src": "mark.svg", "fallback": "wide.png", "decorative": true},
        {"type": "image", "src": "mark.svg"}
        ]"#,
    );
    // The SVG, the fallback, and a bitmap Hieratic drew where none was given.
    assert_eq!(media(&p).len(), 3);
    let doc = p.document();
    assert_eq!(doc.descendants("asvg:svgBlip").len(), 2);
    assert_eq!(doc.descendants("adec:decorative").len(), 1);
    // 96 by 48 at 96 to the inch.
    assert_eq!(sizes(&p, "word/document.xml"), [(72.0, 36.0), (72.0, 36.0)]);
    let types = String::from_utf8(p.parts["[Content_Types].xml"].clone()).unwrap();
    assert!(types.contains("image/svg+xml"));
    refused(
        r#"[{"type": "image", "src": "wide.png", "fallback": "wide.png"}]"#,
        "only an SVG has a fallback",
    );
    refused(
        r#"[{"type": "image", "src": "mark.svg", "fallback": "mark.svg"}]"#,
        "a PNG or a JPEG",
    );
}

#[test]
fn pictures_in_headers_notes_and_from_the_json_itself() {
    let pixel = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==";
    let json = format!(
        r#"{{"hieratic": 1, "page": {{"header": [[{{"type": "image", "src": "wide.png", "height": "12pt"}}]]}},
        "content": [["Text", {{"type": "footnote", "text": [{{"type": "image", "src": "wide.png", "height": "8pt"}}]}}],
                    {{"type": "image", "src": "{pixel}", "width": "1cm", "height": "1cm", "fit": "stretch"}},
                    {{"type": "figure", "caption": "A bar", "content": {{"type": "image", "src": "wide.png"}}}}]}}"#
    );
    let bytes = hieratic::render(json.as_bytes(), &options()).unwrap();
    let p = Package::open(&bytes);
    p.assert_sound();
    assert_eq!(media(&p).len(), 2);
    // Each part has a relationship of its own to the same file.
    for rels in [
        "word/_rels/header1.xml.rels",
        "word/_rels/footnotes.xml.rels",
        "word/_rels/document.xml.rels",
    ] {
        let text = String::from_utf8(p.parts[rels].clone()).unwrap();
        assert!(text.contains("media/image"), "{rels}");
    }
    // The same input gives the same bytes.
    assert_eq!(
        bytes,
        hieratic::render(json.as_bytes(), &options()).unwrap()
    );
}

#[test]
fn what_is_wrong_with_a_picture_is_said() {
    refused(
        r#"[{"type": "image", "src": "wide.pgn"}]"#,
        "did you mean \"wide.png\"",
    );
    refused(
        r#"[{"type": "image", "src": "https://example.org/a.png"}]"#,
        "opens no web addresses",
    );
    refused(
        r#"[{"type": "image", "src": "file:///etc/passwd"}]"#,
        "opens no web addresses",
    );
    refused(
        r#"[{"type": "image", "src": "data:image/png;base64,aGVsbG8="}]"#,
        "not PNG, JPEG, GIF, BMP, WebP, TIFF or SVG",
    );
    refused(
        r#"[{"type": "image", "src": "data:image/png,abc"}]"#,
        "base64",
    );
    refused(r#"[{"type": "image"}]"#, "src");
    refused(
        r#"[{"type": "image", "src": "wide.png", "width": "auto"}]"#,
        "/content/0/width",
    );
    refused(
        r#"[{"type": "image", "src": "wide.png", "width": 0}]"#,
        "above zero",
    );
    refused(
        r#"[{"type": "image", "src": "wide.png", "crop": {"left": 60, "right": 60}}]"#,
        "/content/0/crop",
    );
    refused(
        r#"[{"type": "image", "src": "wide.png", "rotate": 1000}]"#,
        "/content/0/rotate",
    );
    refused(
        r#"[{"type": "image", "src": "wide.png", "x": "right"}]"#,
        "stands in the line",
    );
    refused(
        r#"[["t", {"type": "image", "src": "wide.png", "align": "center"}]]"#,
        "block of its own",
    );
    // Without files, it says that they have to be handed over.
    let found = problems_with(
        r#"[{"type": "image", "src": "logo.png"}]"#,
        &Options::default(),
    );
    assert!(
        found[0].contains("hand the picture over under this name") && !found[0].contains("--"),
        "{found:?}"
    );
    let mut files = Files::new();
    files.insert("x.webp", b"RIFF\0\0\0\0WEBPVP8 ".to_vec());
    files.insert(
        "script.svg",
        br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1 1"><image href="http://x.example/a.png"/></svg>"#.to_vec(),
    );
    let options = Options {
        files,
        ..Options::default()
    };
    let found = problems_with(
        r#"[{"type": "image", "src": "x.webp"}, {"type": "image", "src": "script.svg"}]"#,
        &options,
    );
    assert!(
        found[0].contains("WebP") && found[1].contains("elsewhere"),
        "{found:?}"
    );
}

/// Pictures Word does not show become ones it does, and what does not draw
/// goes out of an SVG with a word about it.
#[test]
fn other_pictures_are_written_anew() {
    let mut files = Files::new();
    // One black and one white dot, as a TIFF without packing.
    let mut tiff = b"II*\0\x08\0\0\0\x08\0".to_vec();
    for (tag, kind, value) in [
        (256u16, 4u16, 2u32),
        (257, 4, 1),
        (258, 3, 8),
        (259, 3, 1),
        (262, 3, 1),
        (273, 4, 8 + 2 + 8 * 12 + 4),
        (278, 4, 1),
        (279, 4, 2),
    ] {
        tiff.extend(tag.to_le_bytes());
        tiff.extend(kind.to_le_bytes());
        tiff.extend(1u32.to_le_bytes());
        tiff.extend(value.to_le_bytes());
    }
    tiff.extend([0, 0, 0, 0, 0, 255]);
    files.insert("scan.tif", tiff);
    files.insert(
        "script.svg",
        br#"<!DOCTYPE svg><svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1 1"><script>alert(1)</script><a href="http://x.example"><path d="M0 0h1"/></a></svg>"#.to_vec(),
    );
    let options = Options {
        files,
        ..Options::default()
    };
    let json = br#"{"hieratic": 1, "content": [{"type": "image", "src": "scan.tif", "alt": "a"},
        {"type": "image", "src": "script.svg", "alt": "b"}]}"#;
    let (bytes, warnings) = hieratic::render_and_warn(json, &options).unwrap();
    let p = common::Package::open(&bytes);
    p.assert_sound();
    let png = |n: &String| n.starts_with("word/media/") && n.ends_with(".png");
    assert!(p.parts.keys().any(png));
    let svg = p.parts.iter().find(|(n, _)| n.ends_with(".svg")).unwrap().1;
    let svg = String::from_utf8_lossy(svg);
    assert!(svg.contains("<path") && !svg.contains("alert") && !svg.contains("example"));
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert_eq!(warnings[0].path, "/content/1/src");
    assert!(
        warnings[0].message.contains("links, scripts"),
        "{warnings:?}"
    );
}

#[test]
fn pictures_have_limits() {
    let content = r#"[{"type": "image", "src": "wide.png"}, {"type": "image", "src": "wide.png"}, {"type": "image", "src": "wide.png"}]"#;
    let with = |limits: Limits| {
        problems_with(
            content,
            &Options {
                limits,
                files: files(),
                ..Options::default()
            },
        )
    };
    let found = with(Limits {
        max_pictures: 2,
        ..Limits::default()
    });
    assert!(
        found.len() == 1 && found[0].contains("at most 2 pictures"),
        "{found:?}"
    );
    let found = with(Limits {
        max_picture_side: 150,
        ..Limits::default()
    });
    assert!(found[0].contains("at most 150"), "{found:?}");
    let found = with(Limits {
        max_picture_bytes: 50,
        ..Limits::default()
    });
    assert!(found[0].contains("the limit is 50"), "{found:?}");
    // Pictures count towards the size of the document.
    let found = with(Limits {
        max_output_bytes: 100,
        ..Limits::default()
    });
    assert!(found[0].contains("larger than 100 bytes"), "{found:?}");
    // A file named ten thousand times is looked at once, and stored once.
    let mut many = String::from("[");
    for _ in 0..4000 {
        many.push_str(r#"{"type": "image", "src": "mark.svg", "width": "1cm"},"#);
    }
    many.push_str("\"end\"]");
    let start = std::time::Instant::now();
    let p = render(&many);
    assert!(start.elapsed() < std::time::Duration::from_secs(20));
    assert_eq!(media(&p).len(), 2);
}

/// An SVG comes with a bitmap for programs that cannot show one.
#[test]
fn an_svg_is_drawn_for_older_programs() {
    let svg = |inner: &str| {
        format!("<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 40 20'>{inner}</svg>")
    };
    let shown = |svg: String| {
        let mut files = Files::new();
        files.insert("a.svg", svg.into_bytes());
        let options = Options {
            files,
            ..Options::default()
        };
        let json = r#"{"hieratic": 1, "content": [{"type": "image", "src": "a.svg", "decorative": true}, {"type": "image", "src": "a.svg", "decorative": true}]}"#;
        let (bytes, told) = hieratic::render_and_warn(json.as_bytes(), &options).unwrap();
        let p = Package::open(&bytes);
        p.assert_sound();
        let pngs: Vec<Vec<u8>> = p
            .parts
            .iter()
            .filter(|(n, _)| n.ends_with(".png"))
            .map(|(_, d)| d.clone())
            .collect();
        assert_eq!(pngs.len(), 1);
        let side = |at: usize| u32::from_be_bytes(pngs[0][at..at + 4].try_into().unwrap());
        ((side(16), side(20)), told.len())
    };
    // Plain outlines, at any size, and what has to be painted.
    assert_eq!(
        shown(svg("<rect width='9' height='9' fill='red'/>")).0,
        (1600, 800)
    );
    let shades = "<defs><linearGradient id='g'><stop offset='0' stop-color='red'/><stop offset='1'/></linearGradient></defs><rect width='40' height='20' fill='url(#g)'/>";
    assert_eq!(shown(svg(shades)), ((512, 256), 0));
    // What cannot be drawn is told, once.
    let pattern = "<defs><pattern id='p' width='2' height='2'><path d='M0 0h1v1z'/></pattern></defs><rect width='9' height='9' fill='url(#p)'/>";
    assert_eq!(shown(svg(pattern)), ((1, 1), 1));
    // Neither do dashes without end cost much time.
    let line = "<path d='M0 0H40' stroke='red' stroke-dasharray='0.0009'/>".repeat(400);
    let begun = std::time::Instant::now();
    shown(svg(&line));
    assert!(begun.elapsed().as_secs() < 20);
}
