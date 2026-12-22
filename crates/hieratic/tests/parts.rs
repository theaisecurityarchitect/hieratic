//! The format in pieces: a schema and an example for every part.

use hieratic::{Files, Options, example_of, parts, schema_of, unknown_part};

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

#[test]
fn a_part_that_is_none_names_the_one_that_was_meant() {
    let said = unknown_part("tabel");
    assert!(
        said.starts_with("there is no part \"tabel\". Did you mean \"table\"? The parts are: "),
        "{said}"
    );
    for (name, _) in parts() {
        assert!(said.contains(&name), "{name}");
    }
    assert!(unknown_part("Page").contains("Did you mean \"page\"?"));
    assert!(!unknown_part("xylophone quartet").contains("Did you mean"));
    // The name may come from anywhere.
    let long = unknown_part(&"\u{1b}[31m\u{202e}x".repeat(100_000));
    assert!(long.len() < 2_000, "{}", long.len());
    assert!(!long.contains(['\u{1b}', '\u{202e}']), "{long}");
}

/// A program with the library built in has no command line to be sent to.
#[test]
fn no_schema_names_a_command() {
    let whole = hieratic::schema().to_string();
    let pieces = parts()
        .into_iter()
        .map(|(name, _)| schema_of(&name).unwrap());
    for text in pieces.map(|p| p.to_string()).chain([whole]) {
        for command in [
            "hieratic inspect",
            "hieratic render",
            "hieratic check",
            "--password",
        ] {
            assert!(!text.contains(command), "{command}");
        }
    }
}
