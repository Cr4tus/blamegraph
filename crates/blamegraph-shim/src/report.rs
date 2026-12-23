//! Formatting of the shim report. Pure functions, tested on every platform.

/// Turns one line of glibc's `backtrace_symbols` output into a function name.
///
/// Input looks like `/path/app(func+0x1f) [0x55d0c3]` or `/path/app(+0x1f) [0x55d0c3]`.
/// When the symbol is unknown, `basename+0xoffset` is used so frames stay distinguishable.
pub fn frame_name(line: &str) -> String {
    let Some((path, rest)) = line.split_once('(') else {
        return line.trim().to_owned();
    };
    let inner = rest.split(')').next().unwrap_or("");
    let (sym, off) = inner.split_once('+').unwrap_or((inner, ""));
    if !sym.is_empty() {
        return sym.to_owned();
    }
    let base = path.rsplit('/').next().unwrap_or(path);
    if off.is_empty() {
        base.to_owned()
    } else {
        format!("{base}+{off}")
    }
}

/// Whether a frame belongs to the shim itself and must be hidden from the report.
pub fn is_shim_frame(line: &str) -> bool {
    line.contains("libblamegraph_shim")
}

/// Formats one report line: root-first stack, allocation count, bytes.
///
/// `frames` is innermost first, as returned by `backtrace`. Returns `None` if nothing is
/// left after dropping the shim's own frames.
pub fn report_line(frames: &[String], count: u64, bytes: u64) -> Option<String> {
    let names: Vec<String> = frames
        .iter()
        .filter(|f| !is_shim_frame(f))
        .map(|f| {
            frame_name(f).replace(
                |c: char| c == ';' || c.is_whitespace() || c.is_control(),
                "_",
            )
        })
        .collect();
    if names.is_empty() {
        return None;
    }
    let stack: Vec<&str> = names.iter().rev().map(String::as_str).collect();
    Some(format!("{} {count} {bytes}", stack.join(";")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_symbol_names() {
        assert_eq!(
            frame_name("/usr/bin/app(build_index+0x1f) [0x55d0c3]"),
            "build_index"
        );
        assert_eq!(frame_name("/usr/bin/app(+0x1f) [0x55d0c3]"), "app+0x1f");
        assert_eq!(frame_name("/usr/bin/app() [0x1]"), "app");
        assert_eq!(frame_name("[0xdeadbeef]"), "[0xdeadbeef]");
    }

    #[test]
    fn hides_shim_frames_and_reverses_the_stack() {
        let frames: Vec<String> = [
            "/x/libblamegraph_shim.so(malloc+0x10) [0x1]",
            "/x/app(leaf+0x2) [0x2]",
            "/x/app(main+0x3) [0x3]",
        ]
        .map(String::from)
        .to_vec();
        assert_eq!(report_line(&frames, 3, 96).unwrap(), "main;leaf 3 96");
    }

    #[test]
    fn empty_after_filtering_is_dropped() {
        let frames = vec!["/x/libblamegraph_shim.so(malloc+0x10) [0x1]".to_owned()];
        assert!(report_line(&frames, 1, 1).is_none());
        assert!(report_line(&[], 1, 1).is_none());
    }

    #[test]
    fn line_breaks_in_names_cannot_forge_report_lines() {
        // A shared object path can contain a newline; it must not start a new report line.
        let frames = vec!["/x/a\nb;1 99999(f\tg+0x1) [0x1]".to_owned()];
        let line = report_line(&frames, 1, 2).unwrap();
        assert_eq!(line.lines().count(), 1, "{line:?}");
        assert_eq!(line, "f_g 1 2");
        let frames = vec!["/x/lib\r\n(+0x1) [0x1]".to_owned()];
        assert!(!report_line(&frames, 1, 2).unwrap().contains(['\r', '\n']));
    }

    #[test]
    fn separators_in_names_are_replaced() {
        let frames = vec!["/x/app(a b;c+0x1) [0x1]".to_owned()];
        assert_eq!(report_line(&frames, 1, 2).unwrap(), "a_b_c 1 2");
    }
}
