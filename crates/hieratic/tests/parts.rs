//! The format in pieces: a schema and an example for every part.

use hieratic::{Files, Options, example_of, parts, schema_of};

/// Enough for a page or two of text, not more.
const ROOM: usize = 34_000;

#[test]
fn every_part_has_a_short_schema_that_holds_together() {
    let parts = parts();
    assert!(parts.len() > 60, "{}", parts.len());
    for (name, what) in &parts {
        assert!(!what.is_empty(), "{name}");
        let schema = schema_of(name).unwrap_or_else(|| panic!("{name}"));
        let text = schema.to_string();
        assert!(text.len() < ROOM, "{name}: {}", text.len());
        // Everything it names is there, and nothing else.
        let defs = schema["$defs"].as_object().cloned().unwrap_or_default();
        for rest in text.split("\"#/$defs/").skip(1) {
            let wanted = rest.split('"').next().unwrap();
            assert!(defs.contains_key(wanted), "{name} names {wanted}");
        }
        for def in defs.keys() {
            assert!(
                text.contains(&format!("\"#/$defs/{def}\"")),
                "{name}: {def}"
            );
        }
    }
    assert!(schema_of("nothing").is_none() && example_of("nothing").is_none());
}

#[test]
fn every_part_has_an_example_that_works() {
    let letter = hieratic::render(
        br#"{"hieratic": 1, "content": ["Dear {{ name }},", "Kind regards"]}"#,
        &Options::default(),
    )
    .unwrap_or_else(|e| panic!("{e}"));
    let mut files = Files::new();
    files.insert("letter.docx", letter);
    let options = Options {
        files,
        ..Options::default()
    };
    for (name, _) in parts() {
        let example = example_of(&name).unwrap_or_else(|| panic!("no example for {name}"));
        assert!(example.len() < 1500, "{name}");
        let made = hieratic::render(example.as_bytes(), &options);
        made.unwrap_or_else(|e| panic!("{name}: {e}"));
        // It shows what it is for.
        let elements = schema_of(&name).unwrap().to_string();
        if elements.contains(&format!("{{\"const\":\"{name}\"}}")) {
            assert!(example.contains(&format!("\"type\": \"{name}\"")), "{name}");
        }
    }
}
