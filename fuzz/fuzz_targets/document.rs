//! A document as JSON.
#![no_main]

use hieratic_fuzz::{files, limits, options, render};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|json: &[u8]| {
    let options = options(files());
    let Some(file) = render(json, &options) else {
        return;
    };
    // What Hieratic wrote it can read, and the same words give the same file.
    if let Err(e) = hieratic::inspect(&file, &limits()) {
        panic!("{e}");
    }
    if let Ok(again) = hieratic::render(json, &options) {
        assert!(again == file, "two files of one document differ");
    }
});
