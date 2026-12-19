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
    assert_eq!(d.descendants("wpg:wgp").len(), 1);
    assert_eq!(form(shape(&d, "Order")), "rect");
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
    one_problem(&doc(note), &["cannot stand in a note"]);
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
    assert_eq!(d.descendants("wpg:wgp").len(), 5);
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
