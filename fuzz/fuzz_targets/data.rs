//! Placeholders: in a document as JSON, and in the text of a file.
#![no_main]

use hieratic_fuzz::{files, options, render};
use libfuzzer_sys::fuzz_target;
use serde_json::{Value, json};

fuzz_target!(|text: &str| {
    let data: Value = json!({"a": "x", "n": 12.5, "b": true, "d": "2027-01-14",
        "items": [{"p": 1, "name": "A"}, {"p": 2, "name": "B"}]});
    let json = json!({"hieratic": 1, "lang": "de", "data": data, "let": {"z": text},
        "content": [text, {"type": "each", "in": "items", "as": "it", "content": [text]}]});
    render(json.to_string().as_bytes(), &options(files()));
    let lines: Vec<&str> = text.lines().collect();
    let json = json!({"hieratic": 1, "content": lines});
    let Some(file) = render(json.to_string().as_bytes(), &options(files())) else {
        return;
    };
    let mut files = files();
    files.insert("f.docx", file);
    let json = json!({"hieratic": 1, "edit": "f.docx", "data": data, "changes": [{"fill": true}]});
    render(json.to_string().as_bytes(), &options(files));
});
