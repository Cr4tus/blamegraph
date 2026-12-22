#![no_main]
use blamegraph_core::perfscript::{parse_perf_script, ScriptOptions};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    if let Ok(s) = std::str::from_utf8(data) {
        let f = parse_perf_script(s, ScriptOptions::default());
        // The output must itself be valid folded text.
        let _ = blamegraph_core::folded::Folded::parse(&f.to_text()).unwrap();
    }
});
