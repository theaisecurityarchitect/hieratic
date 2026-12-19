//! A file with works (BibTeX, CSL-JSON), or a style for them (CSL).
#![no_main]

use hieratic_fuzz::{files, options, render};
use libfuzzer_sys::fuzz_target;
use serde_json::json;

fuzz_target!(|data: &[u8]| {
    let mut files = files();
    for name in ["w.bib", "w.json", "w.csl"] {
        files.insert(name, data);
    }
    for (works, style) in [
        ("w.bib", "author-date"),
        ("w.json", "notes"),
        ("literature.bib", "w.csl"),
    ] {
        let json = json!({"hieratic": 1, "content": [
            {"type": "bibliography", "sources": works, "citation_style": style, "all": true}]});
        render(json.to_string().as_bytes(), &options(files.clone()));
    }
});
