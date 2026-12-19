//! A picture: PNG, JPEG, GIF or SVG.
#![no_main]

use hieratic_fuzz::{files, options, render};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let mut files = files();
    files.insert("p", data);
    let json = br#"{"hieratic": 1, "content": [{"type": "image", "src": "p", "alt": "a"},
        {"type": "image", "src": "p", "alt": "b", "width": "2cm", "height": "1cm", "fit": "cover"}]}"#;
    render(json, &options(files));
});
