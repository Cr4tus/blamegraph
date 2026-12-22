//! Call-graph mode selection for `perf record`.

use blamegraph_core::config::RunConfig;

/// The `--call-graph` argument for a configured mode. `auto` starts with frame pointers; the
/// collector switches to [`dwarf_spec`] when the recorded stacks turn out to be unusable.
pub fn spec(cfg: &RunConfig) -> String {
    match cfg.call_graph.as_str() {
        "dwarf" => dwarf_spec(cfg.dwarf_stack_bytes),
        "lbr" => "lbr".to_owned(),
        _ => "fp".to_owned(),
    }
}

/// `dwarf,<bytes>`: unwinds with DWARF call-frame information from a copy of the stack top.
pub fn dwarf_spec(bytes: u32) -> String {
    format!("dwarf,{bytes}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_modes() {
        let mut c = RunConfig::default();
        assert_eq!(spec(&c), "fp");
        c.call_graph = "dwarf".into();
        assert_eq!(spec(&c), "dwarf,8192");
        c.dwarf_stack_bytes = 32768;
        assert_eq!(spec(&c), "dwarf,32768");
        c.call_graph = "lbr".into();
        assert_eq!(spec(&c), "lbr");
        c.call_graph = "auto".into();
        assert_eq!(spec(&c), "fp");
    }
}
