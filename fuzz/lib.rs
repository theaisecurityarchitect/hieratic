//! What all fuzz targets check.

use hieratic::{Error, Files, Limits, Options};
use serde_json::{Value, json};

/// The checks of the tests for a finished file.
#[allow(dead_code)]
#[path = "../crates/hieratic/tests/common/mod.rs"]
mod common;

/// Limits that keep one run short. They are low enough to be reached.
pub fn limits() -> Limits {
    Limits {
        max_input_bytes: 1 << 18,
        max_elements: 20_000,
        max_output_bytes: 8 << 20,
        max_millis: 5_000,
        max_picture_bytes: 1 << 20,
        max_picture_side: 4_000,
        max_pictures: 50,
        ..Limits::default()
    }
}

pub fn options(files: Files) -> Options {
    Options {
        limits: limits(),
        files,
        data: None,
    }
}

/// Files under the names that the examples use.
pub fn files() -> Files {
    let mut files = Files::new();
    for (name, data) in [
        (
            "logo.png",
            &include_bytes!("../examples/assets/logo.png")[..],
        ),
        ("logo.svg", include_bytes!("../examples/assets/logo.svg")),
        (
            "literature.bib",
            include_bytes!("../examples/assets/literature.bib"),
        ),
    ] {
        files.insert(name, data);
    }
    files
}

/// Errors are short and cannot steer a terminal.
pub fn error(e: &Error) {
    for p in e.problems() {
        let text = format!("{}{}{}", p.path, p.message, p.hint.unwrap_or_default());
        assert!(!text.contains(hieratic::decode::steers), "{text:?}");
        assert!(text.len() < 20_000, "a message of {} bytes", text.len());
    }
}

/// Renders a request and checks the file that comes out.
pub fn render(request: &[u8], options: &Options) -> Option<Vec<u8>> {
    match hieratic::render(request, options) {
        Err(e) => {
            error(&e);
            None
        }
        Ok(file) => {
            let problems = common::Package::open(&file).problems();
            assert!(problems.is_empty(), "{problems:?}");
            Some(file)
        }
    }
}

/// Looks at a Word file in every way, and works with it in every way.
pub fn work_with(file: &[u8]) {
    let limits = limits();
    for seen in [
        hieratic::inspect(file, &limits),
        hieratic::accessibility(file, &limits),
    ] {
        if let Err(e) = seen {
            error(&e);
        }
    }
    let mut files = files();
    files.insert("f.docx", file);
    let options = options(files);
    let ask = |request: Value| {
        // The file may have been damaged before, so it is only looked at
        // whether an answer comes.
        if let Err(e) = hieratic::render(request.to_string().as_bytes(), &options) {
            error(&e);
        }
    };
    let new = json!(["new", {"type": "list", "items": ["a", "b"]}, {"type": "image", "src": "logo.png", "alt": "a"}]);
    for changes in [
        json!([{"fill": true}]),
        json!([{"accept": true}]),
        json!([{"reject": true}]),
        json!([{"replace": {"a": "bc"}}, {"block": 1, "text": "x"}, {"content": new}]),
        json!([{"block": 1, "remove": true}]),
    ] {
        ask(json!({"hieratic": 1, "edit": "f.docx", "changes": changes,
            "data": {"a": "x", "items": [{"p": 1}, {"p": 2}]}}));
    }
    ask(
        json!({"hieratic": 1, "edit": "f.docx", "track_changes": {"author": "A"},
        "changes": [{"replace": {"a": "bc"}}, {"block": 1, "text": "x"}]}),
    );
    ask(json!({"hieratic": 1, "template": "f.docx", "content": [
        {"type": "heading", "text": "h"}, new, {"type": "table", "rows": [["a"]]}]}));
}
