//! A formula, and a value set into one.
#![no_main]

use hieratic_fuzz::{files, options, render};
use libfuzzer_sys::fuzz_target;
use serde_json::json;

fuzz_target!(|text: &str| {
    let (tex, value) = text.split_once('\n').unwrap_or((text, "a{b"));
    for tex in [tex.to_owned(), format!("{tex}{{{{v}}}}")] {
        let json = json!({"hieratic": 1, "data": {"v": value},
            "content": [{"type": "equation", "tex": tex}, ["a", {"type": "math", "tex": tex}]]});
        render(json.to_string().as_bytes(), &options(files()));
    }
});
