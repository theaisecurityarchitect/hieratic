//! What the twentieth review found: work that was not counted.

mod common;

use std::time::{Duration, Instant};

use hieratic::{Files, Options};

const SVG: &str = "xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 9 9\"";

/// A document with one picture, or why there is none.
fn with_picture(data: String) -> Result<Vec<u8>, String> {
    let mut files = Files::new();
    files.insert("p.svg", data.into_bytes());
    let options = Options {
        files,
        ..Options::default()
    };
    let json = br#"{"hieratic": 1, "content": [{"type": "image", "src": "p.svg", "alt": "a"}]}"#;
    hieratic::render(json, &options).map_err(|e| e.to_string())
}

#[test]
fn entities_of_an_svg_that_stand_for_nothing_are_counted() {
    // Each of seven names the one before it eight times, and the first one
    // nothing: the picture is no longer for it, but it is work.
    let chain = |each: usize| {
        let names: String = (1..8)
            .map(|i| {
                format!(
                    "<!ENTITY a{i} \"{}\">",
                    format!("&a{};", i - 1).repeat(each)
                )
            })
            .collect();
        format!(
            "<!DOCTYPE svg [<!ENTITY a0 \"\">{names}]><svg {SVG}><path d=\"M0 0h9v9z\"/><desc>&a7;</desc></svg>"
        )
    };
    let bytes = with_picture(chain(2)).unwrap();
    common::Package::open(&bytes).assert_sound();
    let why = with_picture(chain(8)).unwrap_err();
    assert!(why.contains("entities are used too often"), "{why}");
}

#[test]
fn a_formula_of_a_source_that_does_not_end_is_looked_for_once() {
    let open = "\\(".repeat(200_000);
    let started = Instant::now();
    let text = hieratic::bib::latex::plain(&open);
    assert_eq!(text, "");
    // One that ends is still a formula.
    assert_eq!(hieratic::bib::latex::plain("a \\(x\\) \\(b"), "a x b");
    assert!(
        started.elapsed() < Duration::from_secs(10),
        "{:?}",
        started.elapsed()
    );
}
