#![no_main]
use blamegraph_core::folded::Folded;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    if let Ok(s) = std::str::from_utf8(data) {
        if let Ok(f) = Folded::parse(s) {
            // A parsed profile must survive a round trip.
            assert_eq!(Folded::parse(&f.to_text()).unwrap(), f);
        }
    }
});
