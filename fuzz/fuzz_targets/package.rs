//! A Word file, byte for byte.
#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|file: &[u8]| hieratic_fuzz::work_with(file));
