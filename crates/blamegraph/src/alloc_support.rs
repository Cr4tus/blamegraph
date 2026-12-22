//! Decides, before profiling, whether the allocation metric can see a program's allocations,
//! and says why not (and how to fix it) when it cannot.
//!
//! The `LD_PRELOAD` shim hooks glibc's allocator in dynamically linked programs. It sees
//! nothing in statically linked programs, in programs with their own allocator compiled in,
//! or in runtimes such as Go that do not use `malloc`.

use std::path::{Path, PathBuf};

use crate::elf::Elf;

/// Prefix of every message produced here; the verdict picks these warnings up by it.
pub const NOTE_PREFIX: &str = "allocation metric";

/// What the allocation metric can do for one program.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Support {
    /// The program records its own allocations through `blamegraph-alloc`; the shim must not
    /// be loaded as well.
    Native,
    /// The shim sees the program's allocations.
    Full,
    /// The shim works but misses part of the allocations.
    Partial(String),
    /// The shim cannot see this program's allocations.
    Unavailable(String),
    /// Not an ELF program (a script, say); the report is checked after the run instead.
    Unknown,
}

impl Support {
    /// The user-facing message, or `None` when nothing is wrong.
    pub fn message(&self) -> Option<String> {
        match self {
            Support::Native | Support::Full | Support::Unknown => None,
            Support::Partial(r) => Some(format!("{NOTE_PREFIX} partial: {r}")),
            Support::Unavailable(r) => Some(format!("{NOTE_PREFIX} unavailable: {r}")),
        }
    }

    /// Whether running the shim is pointless.
    pub fn is_unavailable(&self) -> bool {
        matches!(self, Support::Unavailable(_))
    }
}

/// Allocator libraries and the symbol prefixes they use, for dynamic and embedded builds.
const ALLOCATORS: &[(&str, &[&str])] = &[
    (
        "jemalloc",
        &["je_malloc", "_rjem_malloc", "je_mallocx", "_rjem_mallocx"],
    ),
    ("mimalloc", &["mi_malloc"]),
    ("tcmalloc", &["tc_malloc"]),
];
const ALLOC_LIBS: &[(&str, &str)] = &[
    ("libjemalloc", "jemalloc"),
    ("libmimalloc", "mimalloc"),
    ("libtcmalloc", "tcmalloc"),
];

const RUST_FIX: &str = "for a Rust program, add the `blamegraph-alloc` crate as the global \
                        allocator and rebuild";
const ANY_FIX: &str = "or write an allocation profile yourself and pass it with --alloc-profile";

/// Bytes that `blamegraph-alloc` and its C counterpart embed in a program that uses them.
/// Built at run time so that this binary does not contain the contiguous string itself.
fn marker() -> Vec<u8> {
    ["BLAMEGRAPH_ALLOC_", "MARKER_V1"].concat().into_bytes()
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    let Some((&first, _)) = needle.split_first() else {
        return true;
    };
    let mut from = 0;
    while let Some(i) = haystack[from..].iter().position(|&b| b == first) {
        let at = from + i;
        if haystack[at..].starts_with(needle) {
            return true;
        }
        from = at + 1;
    }
    false
}

/// Classifies a program from the bytes of its executable.
pub fn assess_bytes(data: &[u8]) -> Support {
    let Ok(elf) = Elf::parse(data) else {
        return Support::Unknown;
    };
    if contains(data, &marker()) {
        return Support::Native;
    }
    // Go keeps its own allocator and does not call malloc, whatever the linking.
    if elf.has_section(".go.buildinfo")
        || elf.has_section(".gopclntab")
        || elf.defines("runtime.mallocgc")
    {
        return Support::Unavailable(
            "this is a Go program, and the Go runtime has its own allocator. Fix: have the \
             program write a heap profile (`pprof.Lookup(\"allocs\")` with \
             `runtime.MemProfileRate = 1`) and pass it with --alloc-profile FILE; see \
             docs/how-it-works.md"
                .to_owned(),
        );
    }

    let embedded = embedded_allocator(&elf);

    if elf.is_static() {
        let libc = if elf.defines("__init_libc") || elf.defines("__libc_start_main_musl") {
            "musl"
        } else {
            "glibc"
        };
        let rust = elf
            .symbols
            .iter()
            .any(|s| s.name.starts_with("__rust_alloc"))
            || elf
                .symbols
                .iter()
                .any(|s| s.name.contains("rust_begin_unwind"));
        let who = embedded
            .map(|a| format!(" and embeds {a}"))
            .unwrap_or_default();
        let fix = if rust {
            format!("Fix: {RUST_FIX}; {ANY_FIX}")
        } else {
            format!(
                "Fix: link crates/blamegraph-alloc/c/blamegraph_alloc.c for a \
                 C or C++ program, or build the program dynamically against glibc; {ANY_FIX}"
            )
        };
        return Support::Unavailable(format!(
            "the program is statically linked ({libc}){who}, so LD_PRELOAD does not apply. {fix}"
        ));
    }

    if let Some(interp) = &elf.interp
        && interp.contains("musl")
    {
        return Support::Unavailable(format!(
            "the program is dynamically linked against musl, and the shim is built for glibc. \
             Fix: {RUST_FIX}; {ANY_FIX}"
        ));
    }

    if !elf.needed.iter().any(|n| n.starts_with("libc.so")) {
        return Support::Unavailable(format!(
            "the program does not link against glibc (libc.so.6 is not among its dependencies). \
             Fix: {RUST_FIX}; {ANY_FIX}"
        ));
    }

    if let Some(a) = embedded {
        return Support::Partial(format!(
            "the program embeds {a} and calls it directly, which LD_PRELOAD cannot intercept; \
             only allocations that reach glibc are counted. Fix: {RUST_FIX}, or link {a} \
             as a shared library"
        ));
    }

    Support::Full
}

/// Name of an allocator whose code is inside the executable, found by its exported symbols.
fn embedded_allocator(elf: &Elf) -> Option<&'static str> {
    for (name, syms) in ALLOCATORS {
        if syms.iter().any(|s| elf.defines(s)) {
            return Some(name);
        }
    }
    // A program that defines `malloc` itself (a statically linked jemalloc or mimalloc without
    // a prefix, or its own) binds its calls locally, ahead of anything preloaded.
    if elf.defines("malloc") && elf.defines("free") {
        return Some("its own malloc");
    }
    None
}

/// Notes about allocator libraries the program loads dynamically. The shim still measures
/// these programs (it preempts `malloc`, or hooks the prefixed names), but the numbers
/// describe requested sizes, not that allocator's behaviour.
pub fn dynamic_allocator_note(data: &[u8]) -> Option<String> {
    let elf = Elf::parse(data).ok()?;
    let lib = elf.needed.iter().find_map(|n| {
        ALLOC_LIBS
            .iter()
            .find(|(p, _)| n.starts_with(p))
            .map(|(_, a)| *a)
    })?;
    Some(format!(
        "{NOTE_PREFIX} note: the program loads {lib} as a shared library; the shim counts \
         requested allocations through it, so counts and bytes are comparable between runs"
    ))
}

/// Finds the executable a command line runs: a path as given, or the first match in `PATH`.
pub fn resolve_executable(arg0: &str) -> Option<PathBuf> {
    resolve_in(arg0, std::env::var_os("PATH").as_deref())
}

fn resolve_in(arg0: &str, path_var: Option<&std::ffi::OsStr>) -> Option<PathBuf> {
    if arg0.contains('/') {
        let p = PathBuf::from(arg0);
        return p.is_file().then_some(p);
    }
    std::env::split_paths(path_var?)
        .map(|d| d.join(arg0))
        .find(|p| p.is_file())
}

/// Message for a run that finished but recorded nothing.
pub fn empty_report_message(command: &Path) -> String {
    format!(
        "{NOTE_PREFIX} unavailable: no allocations were recorded for {}. The program may be \
         linked statically, use its own allocator, be a script that starts other programs, or \
         be a stripped binary with an embedded allocator. Fix: for Rust use `blamegraph-alloc`, \
         otherwise pass an allocation profile with --alloc-profile",
        command.display()
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::elf::testing::{Sym, build};

    fn dynamic(syms: &[Sym], needed: &[&str]) -> Vec<u8> {
        build(Some("/lib/ld-linux-aarch64.so.1"), needed, syms, &[], 3)
    }

    #[test]
    fn plain_glibc_program_is_fully_supported() {
        let b = dynamic(&[Sym("malloc", 0, 0, true, false)], &["libc.so.6"]);
        assert_eq!(assess_bytes(&b), Support::Full);
        assert!(Support::Full.message().is_none());
    }

    #[test]
    fn programs_with_the_allocator_crate_record_themselves() {
        let mut b = build(None, &[], &[], &[], 2); // static, which would otherwise be unavailable
        assert!(assess_bytes(&b).is_unavailable());
        b.extend_from_slice(b"\0BLAMEGRAPH_ALLOC_MARKER_V1\0");
        assert_eq!(assess_bytes(&b), Support::Native);
    }

    #[test]
    fn scripts_and_garbage_are_unknown() {
        assert_eq!(assess_bytes(b"#!/bin/sh\n"), Support::Unknown);
        assert_eq!(assess_bytes(&[]), Support::Unknown);
    }

    #[test]
    fn go_programs_point_at_alloc_profile() {
        let b = build(None, &[], &[], &[".go.buildinfo", ".gopclntab"], 2);
        let m = assess_bytes(&b).message().unwrap();
        assert!(
            m.starts_with("allocation metric unavailable: this is a Go program"),
            "{m}"
        );
        assert!(m.contains("--alloc-profile"));
    }

    #[test]
    fn static_glibc_and_musl_are_told_apart() {
        let glibc = build(
            None,
            &[],
            &[Sym("__libc_setup_tls", 1, 1, true, true)],
            &[],
            2,
        );
        let m = assess_bytes(&glibc);
        assert!(m.is_unavailable());
        assert!(m.message().unwrap().contains("statically linked (glibc)"));
        assert!(m.message().unwrap().contains("blamegraph_alloc.c"));

        let musl = build(None, &[], &[Sym("__init_libc", 1, 1, true, true)], &[], 2);
        assert!(assess_bytes(&musl).message().unwrap().contains("(musl)"));
    }

    #[test]
    fn static_rust_gets_the_crate_advice() {
        let b = build(None, &[], &[Sym("__rust_alloc", 1, 1, true, true)], &[], 2);
        let m = assess_bytes(&b).message().unwrap();
        assert!(m.contains("blamegraph-alloc"), "{m}");
        assert!(!m.contains("blamegraph_alloc.c"), "{m}");
    }

    #[test]
    fn static_program_with_embedded_allocator_names_it() {
        let b = build(None, &[], &[Sym("mi_malloc", 1, 1, true, true)], &[], 2);
        assert!(
            assess_bytes(&b)
                .message()
                .unwrap()
                .contains("embeds mimalloc")
        );
    }

    #[test]
    fn dynamic_musl_is_unavailable() {
        let b = build(
            Some("/lib/ld-musl-aarch64.so.1"),
            &["libc.musl-aarch64.so.1"],
            &[],
            &[],
            3,
        );
        let m = assess_bytes(&b).message().unwrap();
        assert!(m.contains("against musl"), "{m}");
    }

    #[test]
    fn embedded_jemalloc_in_a_dynamic_program_is_partial() {
        let b = dynamic(&[Sym("_rjem_malloc", 0x10, 4, true, true)], &["libc.so.6"]);
        let s = assess_bytes(&b);
        assert!(matches!(s, Support::Partial(_)));
        let m = s.message().unwrap();
        assert!(
            m.starts_with("allocation metric partial: the program embeds jemalloc"),
            "{m}"
        );
    }

    #[test]
    fn program_that_defines_malloc_is_partial() {
        let b = dynamic(
            &[
                Sym("malloc", 0x10, 4, true, true),
                Sym("free", 0x20, 4, true, true),
            ],
            &["libc.so.6"],
        );
        let m = assess_bytes(&b).message().unwrap();
        assert!(
            m.starts_with("allocation metric partial: the program embeds its own malloc"),
            "{m}"
        );
    }

    #[test]
    fn missing_libc_is_unavailable() {
        let b = dynamic(&[], &["libfoo.so"]);
        assert!(assess_bytes(&b).is_unavailable());
    }

    #[test]
    fn shared_allocator_libraries_are_noted_but_supported() {
        let b = dynamic(
            &[Sym("malloc", 0, 0, true, false)],
            &["libc.so.6", "libjemalloc.so.2"],
        );
        assert_eq!(assess_bytes(&b), Support::Full);
        assert!(dynamic_allocator_note(&b).unwrap().contains("jemalloc"));
        assert!(dynamic_allocator_note(&dynamic(&[], &["libc.so.6"])).is_none());
    }

    #[test]
    fn executables_are_resolved_through_path() {
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("tool");
        std::fs::write(&exe, b"x").unwrap();
        let path = std::env::join_paths([Path::new("/nonexistent"), dir.path()]).unwrap();
        assert_eq!(resolve_in("tool", Some(&path)), Some(exe.clone()));
        assert_eq!(resolve_in("other", Some(&path)), None);
        assert_eq!(resolve_in(exe.to_str().unwrap(), None), Some(exe));
        assert_eq!(resolve_in("tool", None), None);
    }

    #[test]
    fn empty_report_message_has_the_prefix_and_a_fix() {
        let m = empty_report_message(Path::new("./app"));
        assert!(m.starts_with(NOTE_PREFIX) && m.contains("Fix:"));
    }
}
