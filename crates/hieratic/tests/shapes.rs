//! Shapes, boxes of text, lines and groups.

mod common;

use common::{Package, problems, render, text_of};
use hieratic::xml::Element;

/// A document with these blocks.
fn render_content(blocks: &str) -> Package {
    common::render_content(&format!("[{blocks}]"))
}

fn drawn(element: &str) -> (Package, Element) {
    let p = render_content(element);
    p.assert_sound();
    let first = p.document().descendants("wps:wsp")[0].clone();
    (p, first)
}

#[track_caller]
fn refused(element: &str, piece: &str) {
    let found = problems(&format!(r#"{{"hieratic": 1, "content": [{element}]}}"#));
    assert!(
        found.len() == 1 && found[0].contains(piece),
        "expected only \"{piece}\" in {found:?}"
    );
}

fn size(e: &Element) -> (f64, f64) {
    let ext = e.descendants("a:ext")[0];
    let side = |k: &str| ext.attr(k).unwrap().parse::<f64>().unwrap() / 12700.0;
    (side("cx"), side("cy"))
}

fn outer(p: &Package, name: &str) -> Element {
    p.document().descendants(name)[0].clone()
}

#[test]
fn every_shape_is_drawn() {
    for (element, name, wanted) in [
        (r#"{"type": "rect"}"#, "rect", (45.0, 30.0)),
        (
            r#"{"type": "rect", "width": 80, "height": 20, "radius": 5}"#,
            "roundRect",
            (80.0, 20.0),
        ),
        (
            r#"{"type": "ellipse", "width": 80}"#,
            "ellipse",
            (80.0, 30.0),
        ),
        (
            r#"{"type": "circle", "radius": 20}"#,
            "ellipse",
            (40.0, 40.0),
        ),
        (
            r#"{"type": "shape", "shape": "star", "width": 50}"#,
            "star5",
            (50.0, 50.0),
        ),
        (
            r#"{"type": "shape", "shape": "flowChartDecision"}"#,
            "flowChartDecision",
            (72.0, 72.0),
        ),
        (
            r#"{"type": "shape", "shape": "arrow-right", "height": 10, "width": 30}"#,
            "rightArrow",
            (30.0, 10.0),
        ),
    ] {
        let (_, e) = drawn(element);
        assert_eq!(e.descendants("a:prstGeom")[0].attr("prst"), Some(name));
        assert_eq!(size(&e), wanted, "{element}");
    }
    for (element, wanted) in [
        (
            r#"{"type": "polygon", "points": [[10, 10], [60, 10], [30, "1in"]]}"#,
            (50.0, 62.0),
        ),
        (
            r#"{"type": "polygon", "sides": 4, "size": 100}"#,
            (70.71, 70.71),
        ),
        (
            r#"{"type": "curve", "path": "M 0 0 L 40 20"}"#,
            (40.0, 20.0),
        ),
        (
            r#"{"type": "curve", "view": [24, 12], "width": 48, "path": "M2 2L10 10"}"#,
            (48.0, 24.0),
        ),
        (
            r#"{"type": "curve", "path": [{"move": [0, 0]}, {"line": [10, 30]}]}"#,
            (10.0, 30.0),
        ),
        (r#"{"type": "line", "length": 100}"#, (100.0, 0.0)),
        (
            r#"{"type": "line", "length": 100, "angle": 90}"#,
            (0.0, 100.0),
        ),
        (
            r#"{"type": "line", "from": [10, 50], "to": [40, 10]}"#,
            (30.0, 40.0),
        ),
        // Medu names the ends this way.
        (
            r#"{"type": "line", "start": [10, 50], "end": [40, 10]}"#,
            (30.0, 40.0),
        ),
    ] {
        let (_, e) = drawn(element);
        assert_eq!(e.descendants("a:custGeom").len(), 1);
        let found = size(&e);
        assert!(
            (found.0 - wanted.0).abs() < 0.01 && (found.1 - wanted.1).abs() < 0.01,
            "{element}: {found:?}"
        );
    }
}

#[test]
fn looks_are_written() {
    let (_, e) = drawn(
        r##"{"type": "rect", "fill": "accent2", "stroke": "2pt dashed navy", "opacity": 0.5, "shadow": true, "rotate": -90, "flip": "both"}"##,
    );
    let fill = e.descendants("wps:spPr")[0]
        .elements()
        .find(|c| c.name == "a:solidFill")
        .unwrap()
        .clone();
    let color = fill.descendants("a:schemeClr")[0];
    assert_eq!(color.attr("val"), Some("accent2"));
    assert_eq!(color.descendants("a:alpha")[0].attr("val"), Some("50000"));
    let line = e.descendants("a:ln")[0];
    assert_eq!(line.attr("w"), Some("25400"));
    assert_eq!(line.descendants("a:prstDash")[0].attr("val"), Some("dash"));
    assert_eq!(e.descendants("a:outerShdw").len(), 1);
    let turn = e.descendants("a:xfrm")[0];
    assert_eq!(turn.attr("rot"), Some("16200000"));
    assert_eq!(
        (turn.attr("flipH"), turn.attr("flipV")),
        (Some("1"), Some("1"))
    );

    // Without a fill there is a thin line, with one there is none, and a
    // box of text has none of both.
    let line = |element: &str| drawn(element).1.descendants("a:ln")[0].clone();
    assert_eq!(line(r#"{"type": "rect"}"#).attr("w"), Some("12700"));
    for none in [
        r#"{"type": "rect", "fill": "red"}"#,
        r#"{"type": "rect", "stroke": "none"}"#,
        r#"{"type": "textbox", "content": "x"}"#,
    ] {
        assert_eq!(line(none).descendants("a:noFill").len(), 1, "{none}");
    }
}

#[test]
fn gradients_patterns_and_pictures_fill() {
    let (_, e) = drawn(
        r#"{"type": "rect", "fill": {"gradient": "linear", "angle": 90, "stops": ["white", "red", {"color": "blue", "at": "80%"}, "black"]}}"#,
    );
    let places: Vec<&str> = e
        .descendants("a:gs")
        .iter()
        .map(|s| s.attr("pos").unwrap())
        .collect();
    let mut sorted = places.clone();
    sorted.sort_by_key(|p| p.parse::<u32>().unwrap());
    assert_eq!(sorted, ["0", "40000", "80000", "100000"]);
    assert_eq!(e.descendants("a:lin")[0].attr("ang"), Some("5400000"));

    let (_, e) = drawn(r#"{"type": "circle", "fill": {"pattern": "dots", "color": "red"}}"#);
    assert_eq!(e.descendants("a:pattFill").len(), 1);

    // A red picture of 2 by 1 pixels, cut to a square.
    let png = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAIAAAABCAIAAAB7QOjdAAAADUlEQVR4nGP4z8AARAAI/gH/xp559wAAAABJRU5ErkJggg==";
    let (p, e) = drawn(&format!(
        r#"{{"type": "rect", "width": 50, "height": 50, "fill": {{"image": "{png}"}}}}"#
    ));
    assert_eq!(e.descendants("a:srcRect")[0].attr("l"), Some("25000"));
    assert!(p.parts.contains_key("word/media/image1.png"));
}

#[test]
fn shapes_hold_content() {
    let p = render_content(
        r#"{"type": "textbox", "width": "50%", "content": [
            {"type": "heading", "text": "In a box", "label": "box"},
            {"type": "list", "items": ["one", "two"]},
            {"type": "table", "rows": [["a", "b"]]}]},
           [{"type": "ref", "to": "box"}], {"type": "toc"}"#,
    );
    p.assert_sound();
    let doc = p.document();
    let text = doc.descendants("w:txbxContent")[0];
    assert_eq!(text.descendants("w:tbl").len(), 1);
    // A box ends with a paragraph, and headings in it are found.
    assert_eq!(text.elements().last().unwrap().name, "w:p");
    let all = text_of(&doc);
    assert_eq!(all.matches("In a box").count(), 3, "{all}");
    // No height was given: Word fits it to the text.
    assert_eq!(doc.descendants("a:spAutoFit").len(), 1);
    let fixed = render_content(r#"{"type": "rect", "height": 40, "content": "x"}"#);
    assert_eq!(fixed.document().descendants("a:noAutofit").len(), 1);
}

#[test]
fn text_on_dark_is_light() {
    let color = |fill: &str| {
        let (_, e) = drawn(&format!(
            r#"{{"type": "rect", "fill": {fill}, "content": "x"}}"#
        ));
        e.descendants("w:color")
            .first()
            .and_then(|c| c.attr("w:val"))
            .map(str::to_owned)
    };
    assert_eq!(color(r#""navy""#).as_deref(), Some("FFFFFF"));
    assert_eq!(color(r#""yellow""#), None);
    assert_eq!(color(r#""navy", "opacity": 0.2"#), None);
    assert_eq!(
        color(r#""navy", "color": "red""#).as_deref(),
        Some("FF4136")
    );
    assert_eq!(
        color(r#"{"gradient": "linear", "stops": ["navy", "black"]}"#).as_deref(),
        Some("FFFFFF")
    );
}

#[test]
fn drawings_float_and_take_shares_of_the_page() {
    let p = render(
        r#"{"hieratic": 1, "page": {"paper": "a4", "margin": "2cm"}, "content": [
            {"type": "rect", "wrap": "behind", "x": 0, "y": 0, "x_from": "page", "y_from": "page",
             "width": "100%", "height": "50%", "fill": "navy"},
            {"type": "ellipse", "wrap": "tight", "width": "2cm", "height": "2cm"}, "text"]}"#,
    );
    p.assert_sound();
    let doc = p.document();
    let anchors = doc.descendants("wp:anchor");
    assert_eq!(anchors[0].attr("behindDoc"), Some("1"));
    let extent = anchors[0].descendants("wp:extent")[0];
    let side = |k: &str| extent.attr(k).unwrap().parse::<f64>().unwrap() / 36000.0;
    assert!((side("cx") - 210.0).abs() < 0.1, "{}", side("cx"));
    assert!((side("cy") - 148.5).abs() < 0.1, "{}", side("cy"));
    // Text keeps to the ellipse, not to the box around it.
    let outline = anchors[1].descendants("wp:wrapPolygon")[0];
    assert_eq!(outline.elements().count(), 25);
    // A shape that floats stands in a paragraph without height.
    assert_eq!(doc.descendants("w:spacing")[0].attr("w:line"), Some("20"));
}

#[test]
fn groups_hold_their_parts_and_lines_find_them() {
    let p = render_content(
        r#"{"type": "group", "width": 400, "alt": "A way", "elements": [
            {"type": "rect", "name": "a", "x": 0, "y": 0, "width": 40, "height": 20, "content": "A"},
            {"type": "ellipse", "name": "b", "x": 100, "y": 60, "width": 40, "height": 20},
            {"type": "line", "from": "a", "to": "b", "end": "triangle"},
            {"type": "line", "from": {"shape": "a", "side": "bottom"}, "to": {"shape": "b", "side": "left"}, "route": "elbow"},
            {"type": "line", "from": "a", "to": [200, 10]},
            {"type": "group", "x": 50, "y": 50, "elements": [{"type": "circle"}]}]}"#,
    );
    p.assert_sound();
    // Lines hold on to what they join only in a canvas.
    let extent = outer(&p, "wp:extent");
    let side = |k: &str| extent.attr(k).unwrap().parse::<f64>().unwrap() / 12700.0;
    // As wide as the furthest point, 200 by 80, brought to 400 points.
    assert_eq!((side("cx"), side("cy")), (400.0, 160.0));
    let group = outer(&p, "wpc:wpc");
    let shapes = group.descendants("wps:wsp");
    let at = |i: usize| {
        let x = shapes[i].descendants("a:xfrm")[0];
        let off = x.descendants("a:off")[0];
        let n = |e: &Element, k: &str| e.attr(k).unwrap().parse::<f64>().unwrap() / 12700.0;
        let ext = x.descendants("a:ext")[0];
        (n(off, "x"), n(off, "y"), n(ext, "cx"), n(ext, "cy"))
    };
    // From the bottom of the one to the top of the other: the way is
    // steep, seen from boxes twice as wide as high.
    assert_eq!(at(2), (40.0, 40.0, 200.0, 80.0));
    // It leaves downwards: the box lies on its side, around the same middle.
    assert_eq!(at(3), (70.0, 10.0, 100.0, 160.0));
    assert_eq!(at(4), (80.0, 20.0, 320.0, 0.0));
    let form = |i: usize| shapes[i].descendants("a:prstGeom")[0].attr("prst");
    assert_eq!(form(2), Some("straightConnector1"));
    assert_eq!(form(3), Some("bentConnector2"));
    let hold = |i: usize, name: &str| {
        let holds = shapes[i].descendants(name);
        holds.first().map(|h| {
            let id = h.attr("id").unwrap().to_owned();
            let on = shapes
                .iter()
                .find(|s| s.child("wps:cNvPr").unwrap().attr("id") == Some(&id));
            let name = on.unwrap().child("wps:cNvPr").unwrap().attr("name");
            (name.unwrap().to_owned(), h.attr("idx").unwrap().to_owned())
        })
    };
    let at = |name: &str, n: &str| Some((name.to_owned(), n.to_owned()));
    assert_eq!(hold(2, "a:stCxn"), at("a", "2"));
    assert_eq!(hold(2, "a:endCxn"), at("b", "0"));
    assert_eq!(hold(3, "a:endCxn"), at("b", "2"));
    assert_eq!(hold(4, "a:stCxn"), at("a", "3"));
    assert_eq!(hold(4, "a:endCxn"), None);
    assert_eq!(group.descendants("wpg:wgp").len(), 1);
    // The same is there as a group for programs that know no canvas.
    let whole = p.xml("word/document.xml");
    let copy = whole.descendants("mc:Fallback")[0].clone();
    assert_eq!(copy.descendants("wpg:wgp").len(), 1);
    assert_eq!(copy.descendants("wpg:grpSp").len(), 1);
    assert_eq!(copy.descendants("wps:wsp").len(), shapes.len());
}

#[test]
fn drawings_lead_somewhere() {
    let p = render_content(
        r##"{"type": "rect", "link": "https://example.org/ä"},
            {"type": "paragraph", "text": "there", "label": "there"},
            {"type": "group", "elements": [{"type": "circle", "link": "#there", "alt": "x"}]}"##,
    );
    p.assert_sound();
    let rels = String::from_utf8(p.parts["word/_rels/document.xml.rels"].clone()).unwrap();
    assert!(rels.contains("https://example.org/%C3%A4"), "{rels}");
    assert!(rels.contains("Target=\"#"), "{rels}");
    assert_eq!(p.document().descendants("a:hlinkClick").len(), 2);
    // A file with such links can be changed.
    let file = hieratic::render(
        br##"{"hieratic": 1, "content": [{"type": "rect", "link": "#a"}, {"type": "paragraph", "text": "old", "label": "a"}]}"##,
        &hieratic::Options::default(),
    )
    .unwrap();
    let mut files = hieratic::Files::new();
    files.insert("f.docx", file);
    let options = hieratic::Options {
        files,
        ..hieratic::Options::default()
    };
    let changed = hieratic::render(
        br#"{"hieratic": 1, "edit": "f.docx", "changes": [{"replace": {"old": "new"}}]}"#,
        &options,
    )
    .unwrap_or_else(|e| panic!("{e:?}"));
    assert!(Package::open(&changed).text().contains("new"));
}

#[test]
fn what_makes_no_sense_is_refused() {
    for (element, piece) in [
        (
            r#"{"type": "rect", "points": [[0, 0]]}"#,
            "belongs to: polygon",
        ),
        (r#"{"type": "rect", "wdith": 3}"#, "width"),
        (
            r#"{"type": "circle", "width": 3}"#,
            "a circle has no \"width\"",
        ),
        (r#"{"type": "circle", "radius": 0}"#, "above zero"),
        (r#"{"type": "rect", "width": 0}"#, "above zero"),
        (
            r#"{"type": "rect", "width": "auto"}"#,
            "a length or a share",
        ),
        (
            r#"{"type": "rect", "height": "50%"}"#,
            "a share of the height",
        ),
        (r#"{"type": "rect", "rotate": 400}"#, "-360 to 360"),
        (r#"{"type": "rect", "opacity": 2}"#, "from 0 to 1"),
        (r#"{"type": "rect", "stroke": "wavy"}"#, "cannot be a wave"),
        (r#"{"type": "rect", "x": 3}"#, "stands in the line"),
        (
            r#"{"type": "rect", "wrap": "front", "x": "top"}"#,
            "the other direction",
        ),
        (
            r#"{"type": "rect", "decorative": true, "alt": "x"}"#,
            "decoration only",
        ),
        (
            r#"{"type": "rect", "link": "file:///x"}"#,
            "target of a link",
        ),
        (r##"{"type": "rect", "link": "#nowhere"}"##, "nowhere"),
        (r#"{"type": "shape"}"#, "needs the property \"shape\""),
        (r#"{"type": "shape", "shape": "strar"}"#, "star"),
        (
            r#"{"type": "shape", "shape": "star", "radius": 3}"#,
            "corners",
        ),
        (
            r#"{"type": "shape", "shape": "star", "tip": [1, 2]}"#,
            "callout",
        ),
        (r#"{"type": "polygon"}"#, "\"points\" or \"sides\""),
        (r#"{"type": "polygon", "sides": 2}"#, "3 to 100"),
        (
            r#"{"type": "polygon", "points": [["5%", 0], [1, 1], [2, 2]]}"#,
            "no shares",
        ),
        (r#"{"type": "curve"}"#, "draws nothing"),
        (r#"{"type": "curve", "path": "L 1 1"}"#, "the command M"),
        (
            r#"{"type": "curve", "path": "M 0 0 L 1 9000", "view": [10, 10]}"#,
            "far beyond",
        ),
        (
            r#"{"type": "curve", "path": "M 0 0 L 1 9000"}"#,
            "22 inches",
        ),
        (
            r#"{"type": "line", "from": "a", "to": "b"}"#,
            "only a line in a group",
        ),
        (r#"{"type": "line", "from": [1, 1]}"#, "needs \"to\""),
        (
            r#"{"type": "line", "from": [1, 1], "to": [1, 1]}"#,
            "ends where it begins",
        ),
        (r#"{"type": "line", "to": [1, 1], "length": 5}"#, "not both"),
        (
            r#"{"type": "line", "fill": "red"}"#,
            "a line has no \"fill\"",
        ),
        (
            r#"{"type": "rect", "fill": {"gradient": "linear", "stops": ["red"]}}"#,
            "2 to 32",
        ),
        (
            r#"{"type": "rect", "fill": {"gradient": "radial", "angle": 3, "stops": ["red", "blue"]}}"#,
            "no direction",
        ),
        (
            r#"{"type": "rect", "fill": {"color": "red"}}"#,
            "a gradient, a pattern, a picture or a tile",
        ),
        (
            r#"{"type": "rect", "fill": {"image": "gone.png"}}"#,
            "gone.png",
        ),
        (r#"{"type": "rect", "shadow": {"blur": 500}}"#, "100 points"),
        (
            r#"{"type": "textbox", "content": [{"type": "rect"}]}"#,
            "inside the text of a shape",
        ),
        (
            r#"{"type": "textbox", "content": ["a", {"type": "pagebreak"}]}"#,
            "cannot hold",
        ),
        (
            r#"{"type": "textbox", "content": [["a", {"type": "footnote", "text": "n"}]]}"#,
            "cannot stand in the text of a shape",
        ),
        (
            r#"["a", {"type": "footnote", "content": ["t", {"type": "rect", "content": "w"}]}]"#,
            "with text cannot stand in a note",
        ),
        (r#"{"type": "group", "elements": []}"#, "needs elements"),
        (r#"{"type": "group", "elements": ["x"]}"#, "a shape, a line"),
        (
            r#"{"type": "group", "elements": [{"type": "table", "rows": [["a"]]}]}"#,
            "a group cannot hold",
        ),
        (
            r#"{"type": "group", "elements": [{"type": "rect", "width": "50%"}]}"#,
            "in a group sizes are lengths",
        ),
        (
            r#"{"type": "group", "elements": [{"type": "rect", "wrap": "front"}]}"#,
            "stands in a group",
        ),
        (
            r#"{"type": "group", "elements": [{"type": "rect", "x": "right"}]}"#,
            "a place is a length",
        ),
        (
            r#"{"type": "group", "elements": [{"type": "textbox", "width": 50, "content": "x"}]}"#,
            "needs a height",
        ),
        (
            r#"{"type": "group", "elements": [{"type": "line"}]}"#,
            "needs its ends",
        ),
        (
            r#"{"type": "group", "elements": [{"type": "line", "from": "a", "to": [1, 1]}]}"#,
            "is named \"a\"",
        ),
        (
            r#"{"type": "group", "elements": [{"type": "rect", "name": "a"}, {"type": "rect", "name": "a"}, {"type": "line", "from": "a", "to": [1, 1]}]}"#,
            "more than one",
        ),
    ] {
        refused(element, piece);
    }
}

#[test]
fn hostile_drawings_cost_little() {
    let begin = std::time::Instant::now();
    // Groups in groups.
    let nest = |n: usize| {
        format!(
            "{}{{\"type\": \"rect\"}}{}",
            "{\"type\": \"group\", \"elements\": [".repeat(n),
            "]}".repeat(n)
        )
    };
    assert_eq!(
        render_content(&nest(8))
            .document()
            .descendants("wpg:grpSp")
            .len(),
        7
    );
    for n in [9, 60] {
        refused(&nest(n), "8 deep");
    }
    // An outline of many pieces, and one of too many.
    let long = |n: usize| {
        format!(
            r#"{{"type": "curve", "path": "M0 0{}"}}"#,
            "L9 9 0 5".repeat(n / 2)
        )
    };
    drawn(&long(4990));
    refused(&long(6000), "at most 5000");
    let steps = format!(
        r#"{{"type": "curve", "width": 5, "path": [{{"move": [0, 0]}}{}]}}"#,
        r#",{"line": [100000, 100000], "relative": true}"#.repeat(4000)
    );
    drawn(&steps);
    // Many lines to many names.
    let mut parts: Vec<String> = (0..2000)
        .map(|i| {
            format!(
                r#"{{"type": "rect", "name": "n{i}", "x": {}, "y": {}}}"#,
                i % 15 * 100,
                i / 15 * 10 + 50 * (i % 2)
            )
        })
        .collect();
    parts.extend(
        (1..2000).map(|i| {
            format!(r#"{{"type": "line", "from": "n{i}", "to": "n0", "route": "curved"}}"#)
        }),
    );
    render_content(&format!(
        r#"{{"type": "group", "elements": [{}]}}"#,
        parts.join(",")
    ))
    .assert_sound();
    refused(
        r#"{"type": "curve", "path": "M0 0L0.0000001 1500", "width": 100}"#,
        "too thin",
    );
    refused(
        r#"{"type": "textbox", "height": 10, "content": "some text"}"#,
        "too low",
    );
    drawn(r#"{"type": "textbox", "height": 14, "inset": 0, "content": "some text"}"#);
    refused(
        r#"{"type": "textbox", "width": 0.01, "content": "some text"}"#,
        "too narrow",
    );
    // Extremes of size.
    for element in [
        r#"{"type": "rect", "width": 0.001, "height": 1584, "radius": 1000}"#,
        r#"{"type": "curve", "path": "M0 0L0.01 1500", "width": 100}"#,
        r#"{"type": "textbox", "width": 7, "inset": 0, "content": "some text"}"#,
        r#"{"type": "shape", "shape": "callout", "tip": [-100000, 100000], "width": 1}"#,
    ] {
        let p = render_content(element);
        p.assert_sound();
        for e in p.document().descendants("wp:extent") {
            for k in ["cx", "cy"] {
                let v: i64 = e.attr(k).unwrap().parse().unwrap();
                assert!((0..=20_116_800).contains(&v), "{element}");
            }
        }
    }
    assert!(begin.elapsed().as_secs() < 60, "{:?}", begin.elapsed());
}

#[test]
fn a_list_at_the_end_of_a_box_leaves_no_gap() {
    let (p, _) = drawn(
        r#"{"type": "textbox", "content": ["a", {"type": "list", "items": ["b", ["c", {"type": "enum", "items": ["d", "e"]}]]}]}"#,
    );
    let below: Vec<_> = p
        .document()
        .descendants("w:txbxContent")
        .first()
        .unwrap()
        .descendants("w:p")
        .iter()
        .map(|par| {
            par.descendants("w:spacing")
                .first()
                .and_then(|s| s.attr("w:after").map(str::to_owned))
        })
        .collect();
    assert_eq!(below, [None, None, None, None, Some("0".to_owned())]);
}
