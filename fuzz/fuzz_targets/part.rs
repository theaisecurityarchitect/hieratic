//! One part of a Word file that is sound otherwise. The first byte says
//! which, so that a fault in it is reached without the ZIP around it.
#![no_main]

use std::sync::LazyLock;

use hieratic::zip::{ZipLimits, ZipWriter, read};
use libfuzzer_sys::fuzz_target;

static PARTS: LazyLock<Vec<(String, Vec<u8>)>> = LazyLock::new(|| {
    let json = include_bytes!("../base.json");
    let file = hieratic::render(json, &hieratic_fuzz::options(hieratic_fuzz::files()));
    let entries = read(&file.expect("a file"), ZipLimits::default()).expect("a ZIP");
    entries.into_iter().map(|e| (e.name, e.data)).collect()
});

fuzz_target!(|data: &[u8]| {
    let Some((which, data)) = data.split_first() else {
        return;
    };
    let which = usize::from(*which) % PARTS.len();
    let mut zip = ZipWriter::new();
    for (i, (name, old)) in PARTS.iter().enumerate() {
        let data = if i == which { data } else { old };
        zip.add(name, data).expect("room");
    }
    hieratic_fuzz::work_with(&zip.finish().expect("a ZIP"));
});
