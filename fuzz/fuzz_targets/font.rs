//! A font that goes into the file.
#![no_main]

use hieratic_fuzz::{files, options, render};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let mut files = files();
    files.insert("f.ttf", data);
    render(
        br#"{"hieratic": 1, "fonts": ["f.ttf"], "content": "a"}"#,
        &options(files),
    );
});
