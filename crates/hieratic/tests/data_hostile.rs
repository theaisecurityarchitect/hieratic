//! Data from outside brings values into a document, never parts of it, and
//! cannot keep the program busy. The language is that of `medu-template`;
//! these tests hold for the version Hieratic is built with.

mod common;

use common::problems;
use hieratic::Options;
use serde_json::{Value, json};

#[track_caller]
fn refused(document: &Value, message: &str) {
    let all = problems(&document.to_string());
    assert!(all.iter().any(|p| p.contains(message)), "{all:?}");
}

fn taken(document: &Value) -> String {
    let file = hieratic::render(document.to_string().as_bytes(), &Options::default())
        .unwrap_or_else(|e| panic!("{e}"));
    common::Package::open(&file).text()
}

#[test]
fn data_brings_no_elements() {
    let picture = json!({"type": "image", "src": "secret.png"});
    // Alone, in a list, deeper in a list, through `let`, an
    // `each` and a component, and as a value of a property.
    for (data, content) in [
        (json!({"p": picture}), json!(["{{p}}"])),
        (json!({"p": [picture]}), json!("{{p}}")),
        (json!({"p": [[picture]]}), json!(["{{p}}"])),
        (json!({"p": {"q": picture}}), json!(["{{p.q}}"])),
        (
            json!({"p": [picture]}),
            json!([{"type": "each", "in": "p", "as": "i", "content": ["{{i}}"]}]),
        ),
        (
            json!({"p": picture}),
            json!([{"type": "paragraph", "text": "{{p}}"}]),
        ),
        (
            json!({"p": [picture]}),
            json!([{"type": "list", "items": "{{p}}"}]),
        ),
        (
            json!({"p": [[picture]]}),
            json!([{"type": "table", "rows": "{{p}}"}]),
        ),
        (
            json!({"p": picture}),
            json!([{"type": "use", "component": "c", "with": {"x": "{{p}}"}}]),
        ),
    ] {
        let document = json!({
            "hieratic": 1, "data": data, "content": content,
            "components": {"c": {"params": {"x": ""}, "content": ["{{x}}"]}}
        });
        refused(&document, "data");
    }
    let through_let = json!({
        "hieratic": 1, "data": {"p": picture}, "let": {"q": "p"}, "content": ["{{q}}"]
    });
    refused(&through_let, "data");
}

#[test]
fn data_is_never_read_as_a_placeholder() {
    let text = taken(&json!({
        "hieratic": 1,
        "data": {"a": "{{secret}}", "secret": "hidden", "l": ["{{secret}}"]},
        "let": {"b": "a + '!'"},
        "content": ["{{a}}", "x {{a}}", "{{b}}",
            {"type": "each", "in": "l", "as": "i", "content": ["{{i}}"]}]
    }));
    assert_eq!(text.matches("{{secret}}").count(), 4, "{text}");
    assert!(!text.contains("hidden"));
}

#[test]
fn rounds_without_content_are_work_as_well() {
    let mut inner = json!([]);
    for name in ["c", "b", "a"] {
        inner = json!([{"type": "each", "in": "l", "as": name, "content": inner}]);
    }
    let list: Vec<u32> = (0..300).collect();
    refused(
        &json!({"hieratic": 1, "data": {"l": list}, "content": inner}),
        "too much calculation",
    );
    let mut components = serde_json::Map::new();
    components.insert("c0".into(), json!({"content": []}));
    for i in 1..8 {
        let call = json!({"type": "use", "component": format!("c{}", i - 1)});
        components.insert(format!("c{i}"), json!({"content": vec![call; 10]}));
    }
    refused(
        &json!({"hieratic": 1, "components": components, "content": [{"type": "use", "component": "c7"}]}),
        "too much calculation",
    );
}

#[test]
fn joined_texts_have_a_limit() {
    let many = |name: &str| vec![name; 400].join("+");
    refused(
        &json!({"hieratic": 1, "data": {"s": "x".repeat(1000)},
            "let": {"a": many("s"), "b": many("a"), "c": many("b")}, "content": ["{{c}}"]}),
        "longer than",
    );
}

#[test]
fn long_and_deep_expressions_fit_a_small_stack() {
    let run = || {
        for expression in [
            vec!["a"; 490].join("+"),
            vec!["a"; 240].join(" == "),
            vec!["a"; 190].join(" or "),
            vec!["a"; 190].join(" and "),
            format!("{}a{}", "(".repeat(490), ")".repeat(490)),
            format!("{}a", "-".repeat(900)),
            format!("{}a", "not ".repeat(240)),
            format!("{}a{}", "abs(".repeat(190), ")".repeat(190)),
            format!("a{}", ".b".repeat(490)),
        ] {
            let document = json!({"hieratic": 1, "data": {"a": 1},
                "content": ["x", {"type": "if", "test": expression, "content": ["y"]}]});
            // Taken or refused, but it comes back.
            let _ = problems(&document.to_string());
        }
    };
    let thread = std::thread::Builder::new().stack_size(2 << 20).spawn(run);
    thread.unwrap().join().unwrap();
}

#[test]
fn numbers_are_exact_or_refused() {
    let shown = |n: &str| {
        let json =
            format!(r#"{{"hieratic": 1, "data": {{"n": {n}}}, "content": ["v {{{{n * 2}}}}"]}}"#);
        hieratic::render(json.as_bytes(), &Options::default())
            .map(|f| common::Package::open(&f).text())
            .map_err(|e| e.to_string())
    };
    assert!(shown("1e24").is_err() && shown("1e300").is_err());
    // Calculating keeps twelve decimal places, as the format reference says.
    assert_eq!(shown("1e-12").unwrap().trim(), "v 0.000000000002");
    assert_eq!(shown("1e-45").unwrap().trim(), "v 0");
    let text =
        taken(&json!({"hieratic": 1, "data": {"m": [[7, 8], [5, 6]]}, "content": ["{{m.1.0}}"]}));
    assert_eq!(text.trim(), "5");
}
