#![no_main]
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    if let Ok(s) = std::str::from_utf8(data) {
        if let Ok(v) = blamegraph_core::model::parse_latencies(s) {
            let _ = blamegraph_core::model::latency_percentiles(&v);
        }
    }
});
