//! Diagrams in the notation of Mermaid, as shapes of Word.

mod common;

use common::{Package, problems, render, text_of};
use hieratic::xml::Element;
use hieratic::{Files, Limits, Options};
use serde_json::{Value, json};

const FLOW: &str = "flowchart LR\n  A[Order] -->|fast| B{In stock?}\n  B -->|no| C((Wait))";

fn doc(content: Value) -> String {
    json!({"hieratic": 1, "content": content}).to_string()
}

fn diagram(source: &str) -> Value {
    json!({"type": "diagram", "source": source})
}

fn drawn(source: &str) -> Package {
    let p = render(&doc(json!([diagram(source)])));
    p.assert_sound();
    p
}

/// The shape with this text in it.
fn shape<'a>(d: &'a Element, text: &str) -> &'a Element {
    let shapes = d.descendants("wps:wsp");
    let found = shapes.into_iter().find(|s| text_of(s) == text);
    found.unwrap_or_else(|| panic!("no shape says {text:?}"))
}

fn form(s: &Element) -> &str {
    s.descendants("a:prstGeom")
        .first()
        .and_then(|g| g.attr("prst"))
        .unwrap_or("own")
}

/// The width and the height of the whole, in points.
fn size(d: &Element) -> (f64, f64) {
    let e = d.descendants("wp:extent")[0];
    let side = |k| e.attr(k).unwrap().parse::<f64>().unwrap() / 12700.0;
    (side("cx"), side("cy"))
}

fn one_problem(json: &str, pieces: &[&str]) {
    let found = problems(json);
    assert_eq!(found.len(), 1, "{found:?}");
    for piece in pieces {
        assert!(found[0].contains(piece), "no {piece:?} in {found:?}");
    }
}

#[test]
fn nodes_are_shapes_and_connections_lines_with_arrows() {
    let d = drawn(FLOW).document();
    assert_eq!(d.descendants("wpc:wpc").len(), 1);
    assert_eq!(form(shape(&d, "Order")), "rect");
    // Both lines hold on to the shapes they join.
    let number = |t: &str| {
        let own = shape(&d, t).child("wps:cNvPr").unwrap();
        own.attr("id").unwrap().to_owned()
    };
    let ends = |name: &str| -> Vec<String> {
        let all = d.descendants(name);
        all.iter().map(|e| e.attr("id").unwrap().into()).collect()
    };
    assert_eq!(ends("a:stCxn"), [number("Order"), number("In stock?")]);
    assert_eq!(ends("a:endCxn"), [number("In stock?"), number("Wait")]);
    for text in ["In stock?", "Wait", "fast", "no"] {
        shape(&d, text);
    }
    let tips = d.descendants("a:tailEnd");
    let arrows = tips.iter().filter(|t| t.attr("type") == Some("triangle"));
    assert_eq!(arrows.count(), 2);
    // Nothing is a picture.
    assert!(d.descendants("a:blip").is_empty());
}

/// Word lets text into a round shape only as far as a box inside it reaches
/// and cuts off the rest.
#[test]
fn small_round_shapes_take_their_text_everywhere() {
    let d = drawn("sequenceDiagram\n  autonumber\n  A->>B: go").document();
    let number = shape(&d, "1");
    assert_eq!(form(number), "own");
    let wide = drawn("flowchart LR\n  A((A much longer text))").document();
    let round = shape(&wide, "A much longer text");
    let ext = round.descendants("a:ext")[0];
    assert_eq!(ext.attr("cx"), ext.attr("cy"));
}

#[test]
fn colours_come_from_the_theme() {
    let json = json!({"hieratic": 1, "theme": {"accent1": "#aa0000"},
        "content": [diagram("flowchart LR\n  A --> B\n  style B fill:#00ff00")]});
    let d = render(&json.to_string()).document();
    let line = shape(&d, "A").descendants("a:ln")[0];
    assert_eq!(
        line.descendants("a:schemeClr")[0].attr("val"),
        Some("accent1")
    );
    let fill = shape(&d, "B").descendants("a:srgbClr")[0];
    assert_eq!(fill.attr("val"), Some("00FF00"));
    // Its own theme wins.
    let own = "%%{init: {\"theme\": \"forest\"}}%%\nflowchart LR\n  A --> B";
    let own = drawn(own).document();
    assert!(shape(&own, "A").descendants("a:schemeClr").is_empty());
}

#[test]
fn letters_on_dark_slices_are_light() {
    let d = drawn("pie\n  \"Dogs\" : 80\n  \"Cats\" : 20").document();
    let color = |t: &str| {
        let s = shape(&d, t).descendants("w:r")[0].clone();
        let c = s.descendants("w:color")[0].clone();
        c.attr("w:themeColor").map(ToOwned::to_owned)
    };
    assert_eq!(color("80%").as_deref(), Some("light1"));
}

#[test]
fn links_lead_somewhere_and_never_run_anything() {
    let p =
        drawn("flowchart LR\n  A[Shop] --> B\n  click A \"https://example.org/\" \"To the shop\"");
    let d = p.document();
    let link = d.descendants("w:hyperlink");
    assert_eq!(text_of(link[0]), "Shop");
    assert_eq!(link[0].attr("w:tooltip"), Some("To the shop"));
    let rels = p.xml("word/_rels/document.xml.rels");
    let all = |p: &str| {
        rels.descendants("Relationship")
            .iter()
            .any(|r| r.attr("Target").is_some_and(|t| t.starts_with(p)))
    };
    assert!(all("https://example.org/"));
    for bad in ["javascript:alert(1)", "file:///etc/passwd"] {
        let json = doc(json!([diagram(&format!(
            "flowchart LR\n  A --> B\n  click A \"{bad}\""
        ))]));
        if let Ok(bytes) = hieratic::render(json.as_bytes(), &Options::default()) {
            let p = Package::open(&bytes);
            for (name, data) in &p.parts {
                let text = String::from_utf8_lossy(data);
                assert!(!text.contains("javascript:"), "{name}");
                assert!(!text.contains("file:///"), "{name}");
            }
        }
    }
}

/// An address in letters that look like others is refused as in any link.
#[test]
fn links_keep_the_rules_of_all_links() {
    for bad in ["https://ex\u{430}mple.org/", "https://", "https://a@b.org/"] {
        let source = format!("flowchart LR\n  A --> B\n  click A \"{bad}\"");
        let wanted = problems(&doc(json!([[{"type": "link", "to": bad, "text": "x"}]])));
        let found = problems(&doc(json!([diagram(&source)])));
        assert_eq!(wanted.is_empty(), found.is_empty(), "{bad}: {found:?}");
    }
}

#[test]
fn it_is_as_large_as_asked_or_as_fits() {
    let with = |more: Value| {
        let mut d = diagram(FLOW);
        d.as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        size(&render(&doc(json!([d]))).document())
    };
    let usual = with(json!({}));
    let wide = with(json!({"width": 200}));
    assert!((wide.0 - 200.0).abs() < 0.1);
    assert!((wide.0 / wide.1 - usual.0 / usual.1).abs() < 0.01);
    let both = with(json!({"width": 200, "height": 20}));
    assert!((both.1 - 20.0).abs() < 0.1 && both.0 < 100.0);
    let long = "flowchart LR\n  A[One step of the way] --> B[One step of the way] --> \
                C[One step of the way] --> D[One step of the way] --> E[One step of the way]";
    let room = size(&drawn(long).document()).0;
    assert!(room < 453.7, "{room}");
}

#[test]
fn a_diagram_too_wide_to_read_is_reported() {
    let steps: Vec<String> = (0..40).map(|i| format!("S{i}[Step number {i}]")).collect();
    let source = format!("flowchart LR\n  {}", steps.join(" --> "));
    one_problem(
        &doc(json!(["x", diagram(&source)])),
        &["/content/1/source", "letters would be", "TB in place of LR"],
    );
    // Whoever gives a width wants it so.
    let sized = json!([{"type": "diagram", "source": source, "width": "100%"}]);
    assert_eq!(problems(&doc(sized)), Vec::<String>::new());
}

#[test]
fn mistakes_name_their_place() {
    one_problem(
        &doc(json!([diagram("flowchart LR\n  A --> B\n  C[open")])),
        &["/content/0/source", "line 3"],
    );
    one_problem(&doc(json!([diagram("")])), &["/content/0/source"]);
    one_problem(&doc(json!([{"type": "diagram"}])), &["source"]);
    one_problem(
        &doc(json!([{"type": "diagram", "source": 3}])),
        &["/content/0/source"],
    );
    one_problem(
        &doc(json!([{"type": "diagram", "source": FLOW, "witdh": 3}])),
        &["witdh", "width"],
    );
    one_problem(
        &doc(json!([diagram(
            "architecture-beta\n  service a(logos:aws)[Cloud]"
        )])),
        &["/content/0/source", "logos:aws"],
    );
    let note = json!([["A", {"type": "footnote", "content": ["b", diagram(FLOW)]}]]);
    one_problem(&doc(note), &["with text cannot stand in a note"]);
}

#[test]
fn the_json_of_iteru_is_taken_too() {
    let d = render(&doc(json!([{"type": "diagram", "source": {
        "kind": "pie", "title": "Pets", "slices": [
            {"label": "Dogs", "value": 3}, {"label": "Cats", "value": 1}]}}])));
    d.assert_sound();
    shape(&d.document(), "Pets");
}

/// Two braces draw a hexagon; only a source that is one placeholder is
/// filled from the data.
#[test]
fn braces_stay_the_notation_of_the_diagram() {
    let json = json!({"hieratic": 1, "data": {"way": FLOW, "B": "wrong"}, "content": [
        diagram("flowchart LR\n  A{{B}} --> C"), diagram("{{way}}")]});
    let p = render(&json.to_string());
    p.assert_sound();
    let d = p.document();
    shape(&d, "B");
    shape(&d, "In stock?");
}

#[test]
fn it_is_read_aloud_as_the_source_says() {
    let alt = |d: Value| {
        let d = render(&doc(json!([d]))).document();
        let p = d.descendants("wp:docPr")[0];
        (
            p.attr("descr").map(ToOwned::to_owned),
            !d.descendants("adec:decorative").is_empty(),
        )
    };
    let said = "flowchart LR\n  accTitle: Orders\n  accDescr: How an order goes\n  A --> B";
    let (text, _) = alt(diagram(said));
    let text = text.unwrap();
    assert!(text.contains("Orders") && text.contains("How an order goes"));
    let own = alt(json!({"type": "diagram", "source": said, "alt": "Mine"}));
    assert_eq!(own.0.as_deref(), Some("Mine"));
    let (none, marked) = alt(json!({"type": "diagram", "source": said, "decorative": true}));
    assert!(none.is_none_or(|t| t.is_empty()) && marked);
}

#[test]
fn it_stands_in_cells_headers_figures_and_text() {
    let json = json!({"hieratic": 1, "page": {"header": [["H ", {"type": "diagram", "source": FLOW, "height": "1cm"}]]},
        "content": [
            ["In ", diagram(FLOW), " text"],
            {"type": "table", "columns": ["3cm", "1fr"], "rows": [["a", [diagram(FLOW)]], [[diagram(FLOW)], "b"]]},
            {"type": "figure", "caption": "The way", "content": diagram(FLOW)},
            {"type": "diagram", "source": FLOW, "width": "5cm", "x": "right", "y": 0, "wrap": "square"},
            "Around it."]});
    let p = render(&json.to_string());
    p.assert_sound();
    let d = p.document();
    assert_eq!(d.descendants("wpc:wpc").len(), 5);
    assert_eq!(d.descendants("wp:anchor").len(), 1);
    // In a cell it is no wider than the cell.
    let cell = d.descendants("w:tc")[2];
    assert!(size(cell).0 <= 85.1);
}

#[test]
fn new_content_in_a_file_has_diagrams_in_the_colours_of_the_file() {
    let old = json!({"hieratic": 1, "theme": {"accent1": "#aa0000"}, "content": ["Old."]});
    let old = hieratic::render(old.to_string().as_bytes(), &Options::default()).unwrap();
    let mut files = Files::new();
    files.insert("f.docx", old);
    let options = Options {
        files,
        ..Options::default()
    };
    let json = json!({"hieratic": 1, "edit": "f.docx", "changes": [
        {"after": 1, "content": [diagram(FLOW)]}]});
    let bytes = hieratic::render(json.to_string().as_bytes(), &options).unwrap_or_else(|e| {
        panic!("{:?}", e.problems());
    });
    let p = Package::open(&bytes);
    p.assert_sound();
    let d = p.document();
    let order = shape(&d, "Order");
    let fill = order.descendants("a:solidFill")[0].descendants("a:srgbClr")[0];
    // A breath of the accent of the file: reddish.
    let hex = fill.attr("val").unwrap();
    let part = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).unwrap();
    assert!(part(0) > part(2) + 20 && part(2) == part(4), "{hex}");
}

#[test]
fn hostile_sources_end_in_an_answer() {
    let limits = Limits {
        max_millis: 5_000,
        ..Limits::default()
    };
    let options = Options {
        limits,
        ..Options::default()
    };
    let many = (0..3_000)
        .map(|i| format!("  N{i} --> N{}\n", (i * 7919) % 3_000))
        .collect::<String>();
    let deep = format!("{}{}", "subgraph a\n".repeat(5_000), "end\n".repeat(5_000));
    for source in [
        format!("flowchart TB\n{many}"),
        format!("flowchart TB\n{deep}"),
        format!("flowchart LR\n A[\"{}\"]", "x".repeat(200_000)),
        "flowchart LR\n A[\"\u{1}\u{202e}\u{feff}<w:p/>&amp;]]>\"]".into(),
        "mindmap\n".to_owned() + &" ".repeat(50_000) + "a",
        "pie\n \"a\" : 1e308\n \"b\" : 1e308".into(),
        "xychart-beta\n  bar [1e308, -1e308, 0.00000001]".into(),
        "%%{init: {\"themeVariables\": {\"primaryColor\": \"url(#x)\", \"fontSize\": \"1e9px\"}}}%%\nflowchart LR\n A-->B".into(),
    ] {
        let start = std::time::Instant::now();
        let json = doc(json!([diagram(&source)]));
        if let Ok(bytes) = hieratic::render(json.as_bytes(), &options) {
            Package::open(&bytes).assert_sound();
        }
        assert!(
            start.elapsed().as_secs() < 30,
            "{:?} took {:?}",
            &source[..20],
            start.elapsed()
        );
    }
}

/// Many small diagrams share the limits of one document.
#[test]
fn all_diagrams_count_towards_one_limit() {
    let options = Options {
        limits: Limits {
            max_elements: 500,
            ..Limits::default()
        },
        ..Options::default()
    };
    let json = doc(Value::Array(vec![diagram(FLOW); 100]));
    let e = hieratic::render(json.as_bytes(), &options).unwrap_err();
    assert!(!e.problems().is_empty());
}

fn with(mut d: Value, more: Value) -> Value {
    d.as_object_mut()
        .unwrap()
        .extend(more.as_object().unwrap().clone());
    d
}

/// The largest letters, in points.
fn letters(d: &Element) -> f64 {
    let all = d.descendants("w:sz");
    let sizes = all
        .iter()
        .map(|s| s.attr("w:val").unwrap().parse::<f64>().unwrap());
    sizes.fold(0.0, f64::max) / 2.0
}

fn fill_of(s: &Element) -> String {
    s.descendants("wps:spPr")[0]
        .child("a:solidFill")
        .unwrap()
        .elements()
        .next()
        .unwrap()
        .attr("val")
        .unwrap()
        .to_owned()
}

/// The seventeenth review, 1 and 2.
#[test]
fn letters_fit_their_boxes_whatever_side_is_given() {
    let steps: Vec<String> = (0..12).map(|i| format!("S{i}[Step {i}]")).collect();
    let down = format!("flowchart TB\n  {}", steps.join(" --> "));
    for side in [json!({"width": "100%"}), json!({"width": "50cm"})] {
        let d = render(&doc(json!([with(diagram(&down), side)]))).document();
        let (_, high) = size(&d);
        assert!(high < 702.0, "{high}");
        let one = shape(&d, "Step 3").descendants("a:ext")[0];
        let box_height = one.attr("cy").unwrap().parse::<f64>().unwrap() / 12700.0;
        assert!(letters(&d) < box_height, "{} in {box_height}", letters(&d));
    }
    let steps: Vec<String> = (0..90).map(|i| format!("S{i}[Step {i}]")).collect();
    let down = format!("flowchart TB\n  {}", steps.join(" --> "));
    one_problem(
        &doc(json!([diagram(&down)])),
        &["/content/0/source", "so high", "LR in place of TB"],
    );
}

/// The seventeenth review, 3 and 12.
#[test]
fn colours_the_source_names_stay() {
    let source = "%%{init: {\"themeVariables\": {\"primaryColor\": \"#ff8800\", \
                  \"primaryTextColor\": \"#003300\"}}}%%\nflowchart LR\n  A --> B";
    let d = drawn(source).document();
    let a = shape(&d, "A");
    assert_eq!(fill_of(a), "FF8800");
    assert_eq!(
        a.descendants("w:color")
            .last()
            .unwrap()
            .attr("w:val")
            .unwrap()
            .to_uppercase(),
        "003300"
    );
    let source = "flowchart LR\n  A --> B\n  style A fill:#eeeeee,color:rgb(200, 200, 10)";
    let d = drawn(source).document();
    let color = shape(&d, "A").descendants("w:color");
    assert_eq!(color.last().unwrap().attr("w:val"), Some("C8C80A"));
}

/// The seventeenth review, 4, 5 and 14.
#[test]
fn letters_can_be_read_on_any_ground() {
    let map = "mindmap\n  root((Plan))\n    One\n    Two";
    let json = json!({"hieratic": 1, "theme": {"accent1": "#ffee88", "accent2": "#ffffcc"},
        "content": [diagram(map)]});
    let d = render(&json.to_string()).document();
    for text in ["Plan", "One", "Two"] {
        let s = shape(&d, text);
        if fill_of(s) == "accent1" || fill_of(s) == "accent2" {
            let c = s.descendants("w:color");
            assert_eq!(c.last().unwrap().attr("w:val"), Some("000000"), "{text}");
        }
    }
    let map = "treemap-beta\n\"A\"\n  \"B\": 3\n  \"C\": 2";
    let json = json!({"hieratic": 1, "theme": {"accent1": "#ffee88"}, "content": [diagram(map)]});
    let d = render(&json.to_string()).document();
    for s in d.descendants("a:srgbClr") {
        assert_ne!(s.attr("val"), Some("80A1E3"));
    }
    // On a dark page or in a dark cell it brings light ground along.
    let panels = |json: Value| {
        let d = render(&json.to_string()).document();
        let all = d.descendants("wps:cNvPr");
        all.iter()
            .filter(|p| p.attr("name") == Some("Background"))
            .count()
    };
    let page = json!({"hieratic": 1, "page": {"fill": "#000000"}, "content": [diagram(FLOW)]});
    assert_eq!(panels(page), 1);
    let cell = json!({"hieratic": 1, "content": [{"type": "table", "rows": [
        [{"fill": "#101010", "content": [diagram(FLOW)]}, {"fill": "#f0f0f0", "content": [diagram(FLOW)]}]]}]});
    assert_eq!(panels(cell), 1);
}

/// The seventeenth review, 6.
#[test]
fn the_style_of_the_text_stays_outside() {
    let json = json!({"hieratic": 1, "styles": {"normal": {"indent_end": "3cm", "tracking": "4pt",
        "case": "upper", "fill": "#000000", "underline": true, "strike": true}},
        "content": [diagram(FLOW)]});
    let p = render(&json.to_string());
    p.assert_sound();
    let d = p.document();
    let order = shape(&d, "Order");
    let one = |name: &str, key: &str| {
        order
            .descendants(name)
            .last()
            .and_then(|e| e.attr(key))
            .map(ToOwned::to_owned)
    };
    assert_eq!(one("w:ind", "w:right").as_deref(), Some("0"));
    assert_eq!(one("w:shd", "w:fill").as_deref(), Some("auto"));
    assert_eq!(one("w:caps", "w:val").as_deref(), Some("0"));
    assert_eq!(one("w:strike", "w:val").as_deref(), Some("0"));
    assert_eq!(one("w:u", "w:val").as_deref(), Some("none"));
    assert_eq!(one("w:spacing", "w:val").as_deref(), Some("0"));
}

/// The seventeenth review, 8.
#[test]
fn links_that_cannot_stay_are_reported() {
    for bad in ["tel:+49123", "javascript:alert(1)", "/local", "ftp://a.b/"] {
        let source = format!("flowchart LR\n  A --> B\n  click A href \"{bad}\"");
        one_problem(
            &doc(json!([diagram(&source)])),
            &["/content/0/source", "cannot be the target", "mailto:"],
        );
    }
}

/// The seventeenth review, 9.
#[test]
fn pictures_in_diagrams_count_as_pictures() {
    let dot = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";
    let source = format!(
        "flowchart LR\n  A@{{ img: \"{dot}\", label: \"a\", w: 20, h: 20 }}\n  B@{{ img: \"{dot}\", label: \"b\", w: 20, h: 20 }}"
    );
    let json = doc(json!([diagram(&source), diagram(&source)]));
    let with = |max_pictures| {
        let limits = Limits {
            max_pictures,
            ..Limits::default()
        };
        hieratic::render(
            json.as_bytes(),
            &Options {
                limits,
                ..Options::default()
            },
        )
    };
    assert!(with(4).is_ok());
    let e = with(3).unwrap_err().problems();
    assert!(e[0].to_string().contains("at most 3 pictures"), "{e:?}");
}

/// The seventeenth review, 10, 11 and 13.
#[test]
fn small_things_of_the_seventeenth_review() {
    let source = "flowchart LR\n  A --> B\n  style A fill:#ff000022,stroke:#000000";
    let d = drawn(source).document();
    let lines = d.descendants("a:ln");
    let black = lines.iter().find(|l| {
        l.descendants("a:srgbClr")
            .iter()
            .any(|c| c.attr("val") == Some("000000"))
    });
    assert!(black.unwrap().descendants("a:alpha").is_empty());

    let source = "flowchart LR\n  accDescr {\n first line\n second line\n }\n  A --> B";
    let d = drawn(source).document();
    let alt = d.descendants("wp:docPr")[0].attr("descr").unwrap();
    assert!(alt.contains("line second"), "{alt}");

    let options = Options {
        limits: Limits {
            max_millis: 1,
            ..Limits::default()
        },
        ..Options::default()
    };
    let json = doc(Value::Array(vec![diagram(FLOW); 400]));
    if let Err(e) = hieratic::render(json.as_bytes(), &options) {
        for p in e.problems() {
            assert!(!p.to_string().contains("0 ms"), "{p}");
        }
    }
}
