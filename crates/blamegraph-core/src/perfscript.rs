//! Parser for the default text output of `perf script` with call chains.
//!
//! A sample starts with a non-indented header line (command, pid, time, event) followed by
//! indented frame lines, innermost first: `<addr> <symbol>+0x<off> (<dso>)`. Samples are
//! separated by a blank line.

use crate::folded::Folded;

/// Options that control how frames are turned into function names.
#[derive(Debug, Clone, Copy, Default)]
pub struct ScriptOptions {
    /// Prefix every stack with the command name (`comm`) from the sample header.
    pub include_comm: bool,
    /// Drop frames from the kernel (`[kernel.kallsyms]` and similar).
    pub skip_kernel: bool,
    /// Drop frames whose shared object path contains one of these substrings, for example
    /// `libc.so` so that lock contention is attributed to the application function.
    pub skip_dso_containing: &'static [&'static str],
    /// Drop frames whose symbol starts with one of these prefixes, for example `std::` so
    /// that lock contention is attributed to the caller of the standard library mutex.
    pub skip_symbol_prefixes: &'static [&'static str],
}

/// Converts `perf script` output into folded stacks, one unit of weight per sample.
///
/// Samples without any frame are dropped. Unresolvable frames become `[unknown]`; the
/// `+0x..` offset and the Rust legacy hash suffix (`::h0123456789abcdef`) are stripped so
/// that the same function in two builds gets the same name.
pub fn parse_perf_script(text: &str, opts: ScriptOptions) -> Folded {
    let mut folded = Folded::new();
    let mut comm: Option<&str> = None;
    let mut frames: Vec<String> = Vec::new();
    let mut flush = |comm: &mut Option<&str>, frames: &mut Vec<String>| {
        if !frames.is_empty() {
            frames.reverse();
            let mut stack = frames.join(";");
            if opts.include_comm
                && let Some(c) = comm
            {
                stack = format!("{c};{stack}");
            }
            folded.add(&stack, 1);
        }
        frames.clear();
        *comm = None;
    };
    for line in text.lines() {
        if line.trim().is_empty() {
            flush(&mut comm, &mut frames);
        } else if line.starts_with(char::is_whitespace) {
            let (name, dso) = parse_frame(line.trim());
            let skip = (opts.skip_kernel && dso.contains("kernel"))
                || opts.skip_dso_containing.iter().any(|d| dso.contains(d))
                || opts
                    .skip_symbol_prefixes
                    .iter()
                    .any(|p| name.starts_with(p));
            if !skip {
                frames.push(name);
            }
        } else {
            // A header without a preceding blank line starts a new sample.
            flush(&mut comm, &mut frames);
            comm = line.split_whitespace().next();
        }
    }
    flush(&mut comm, &mut frames);
    folded
}

/// Splits a frame line into the normalised symbol and the shared-object text.
fn parse_frame(line: &str) -> (String, &str) {
    // Drop the leading address, then the trailing `(dso)`.
    let rest = line
        .split_once(char::is_whitespace)
        .map_or("", |(_, r)| r.trim());
    match rest.rfind(" (") {
        Some(i) if rest.ends_with(')') => {
            (normalize_symbol(&rest[..i]), &rest[i + 2..rest.len() - 1])
        }
        _ => (normalize_symbol(rest), ""),
    }
}

/// Strips the `+0x..` offset and a Rust legacy hash from a symbol. Empty or unresolved
/// symbols become `[unknown]`.
pub fn normalize_symbol(sym: &str) -> String {
    let sym = sym.trim();
    let sym = match sym.rfind("+0x") {
        Some(i) if sym[i + 3..].chars().all(|c| c.is_ascii_hexdigit()) => &sym[..i],
        _ => sym,
    };
    let sym = match sym.rfind("::h") {
        Some(i) if sym.len() - i == 19 && sym[i + 3..].chars().all(|c| c.is_ascii_hexdigit()) => {
            &sym[..i]
        }
        _ => sym,
    };
    let sym = sym.replace(';', ":");
    if sym.is_empty() || sym == "[unknown]" {
        "[unknown]".to_owned()
    } else {
        sym
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "\
testbed 1234 100.000100:    1000 cpu-clock:
\t    55d0a1 testbed::checksum::h0123456789abcdef+0x1a (/usr/bin/testbed)
\t    55d0b2 testbed::hot_loop+0x40 (/usr/bin/testbed)
\t    55d0c3 main+0x10 (/usr/bin/testbed)

testbed 1234 100.001100:    1000 cpu-clock:
\t    55d0b2 testbed::hot_loop+0x44 (/usr/bin/testbed)
\t    55d0c3 main+0x10 (/usr/bin/testbed)

";

    #[test]
    fn folds_frames_root_first_and_strips_noise() {
        let f = parse_perf_script(SAMPLE, ScriptOptions::default());
        assert_eq!(f.total(), 2);
        assert_eq!(
            f.to_text(),
            "main;testbed::hot_loop 1\nmain;testbed::hot_loop;testbed::checksum 1\n"
        );
    }

    #[test]
    fn can_prefix_comm() {
        let f = parse_perf_script(
            SAMPLE,
            ScriptOptions {
                include_comm: true,
                ..Default::default()
            },
        );
        assert!(f.to_text().starts_with("testbed;main;"));
    }

    #[test]
    fn unknown_and_dso_only_frames() {
        let t =
            "p 1 1.0: 1 cpu-clock:\n\t 7f00 [unknown] ([unknown])\n\t 7f01 foo+0x3 (/lib/x.so)\n";
        let f = parse_perf_script(t, ScriptOptions::default());
        assert_eq!(f.to_text(), "foo;[unknown] 1\n");
    }

    #[test]
    fn skips_kernel_and_selected_shared_objects() {
        let t = "p 1 1.0: 1 e:\n\t ff do_syscall_64+0x1 ([kernel.kallsyms])\n\t 7f __lll_lock_wait+0x3 (/lib/libc.so.6)\n\t 55 app::take_lock+0x9 (/bin/app)\n\t 56 main+0x1 (/bin/app)\n";
        let opts = ScriptOptions {
            skip_kernel: true,
            skip_dso_containing: &["libc.so"],
            ..Default::default()
        };
        assert_eq!(
            parse_perf_script(t, opts).to_text(),
            "main;app::take_lock 1\n"
        );
        let opts = ScriptOptions {
            skip_symbol_prefixes: &["app::take"],
            ..Default::default()
        };
        assert_eq!(
            parse_perf_script(t, opts).to_text(),
            "main;__lll_lock_wait;do_syscall_64 1\n"
        );
        let all = parse_perf_script(t, ScriptOptions::default()).to_text();
        assert!(all.contains("do_syscall_64"));
    }

    #[test]
    fn missing_trailing_blank_line_and_no_blank_between_samples() {
        let t = "p 1 1.0: 1 e:\n\t 1 a+0x1 (x)\np 1 2.0: 1 e:\n\t 2 b+0x1 (x)";
        let f = parse_perf_script(t, ScriptOptions::default());
        assert_eq!(f.total(), 2);
    }

    #[test]
    fn empty_and_headers_only() {
        assert!(parse_perf_script("", ScriptOptions::default()).is_empty());
        assert!(parse_perf_script("p 1 1.0: 1 e:\n\n", ScriptOptions::default()).is_empty());
    }

    #[test]
    fn normalizes_symbols() {
        assert_eq!(normalize_symbol("a::b::h00112233445566ff"), "a::b");
        assert_eq!(normalize_symbol("a::hello"), "a::hello");
        assert_eq!(normalize_symbol("f+0x1f"), "f");
        assert_eq!(normalize_symbol(""), "[unknown]");
        assert_eq!(normalize_symbol("a;b"), "a:b");
    }
}
