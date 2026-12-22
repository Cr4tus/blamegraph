//! Names for the frames of an allocation report.
//!
//! The shim and `blamegraph-alloc` write frames they cannot name as `module+0xoffset`, and
//! exported Rust symbols arrive mangled. This module turns the first into function names using
//! the program's symbol table, and demangles the second so that function names stay the same
//! between two builds of the program (a legacy Rust symbol ends in a hash that changes with
//! every build).

use crate::elf::{Elf, FunctionIndex};

/// Resolves `module+0xoffset` frames of one executable.
pub struct Symbolizer {
    module: String,
    index: FunctionIndex,
}

impl Symbolizer {
    /// Builds a symbolizer for the executable `module` (its file name) from its bytes. `None`
    /// when the file has no usable function symbols (stripped).
    pub fn new(module: &str, exe: &[u8]) -> Option<Self> {
        let index = Elf::parse(exe).ok()?.function_index();
        (!index.is_empty()).then(|| Self {
            module: module.to_owned(),
            index,
        })
    }

    /// Rewrites every frame of every report line; comments and malformed lines pass through.
    pub fn apply(&self, report: &str) -> String {
        rewrite(report, |frame| self.name(frame))
    }

    fn name(&self, frame: &str) -> Option<String> {
        let (module, off) = split_offset(frame)?;
        if module != self.module {
            return None;
        }
        // Frames are return addresses; step back so a call that ends a function is still
        // attributed to that function.
        self.index.lookup(off.saturating_sub(1)).map(str::to_owned)
    }
}

/// Splits `module+0x1f` into the module and the offset.
fn split_offset(frame: &str) -> Option<(&str, u64)> {
    let (module, hex) = frame.rsplit_once("+0x")?;
    Some((module, u64::from_str_radix(hex, 16).ok()?))
}

/// Demangles all frames of a report; frames that are not mangled are left alone.
pub fn demangle_report(report: &str) -> String {
    rewrite(report, |_| None)
}

fn rewrite(report: &str, resolve: impl Fn(&str) -> Option<String>) -> String {
    let mut out = String::with_capacity(report.len());
    for line in report.lines() {
        let t = line.trim();
        let parsed = (!t.starts_with('#'))
            .then(|| t.rsplit_once(' '))
            .flatten()
            .and_then(|(rest, bytes)| {
                rest.rsplit_once(' ')
                    .map(|(stack, count)| (stack, count, bytes))
            });
        match parsed {
            Some((stack, count, bytes)) => {
                let mut frames: Vec<String> = stack
                    .split(';')
                    .map(|f| {
                        let name = resolve(f).unwrap_or_else(|| f.to_owned());
                        sanitize(&demangle(&name).unwrap_or(name))
                    })
                    .collect();
                trim_allocator_glue(&mut frames);
                out.push_str(&format!("{} {count} {bytes}\n", frames.join(";")));
            }
            None => {
                out.push_str(line);
                out.push('\n');
            }
        }
    }
    out
}

/// Whether a frame is the plumbing between a Rust allocation and the allocator, which says
/// nothing about who allocated.
fn is_glue(name: &str) -> bool {
    const PREFIXES: &[&str] = &[
        "__rust_alloc",
        "__rust_realloc",
        "__rust_dealloc",
        "__rdl_",
        "__rg_",
        "__rustc::__rust_",
        "__rustc::__rdl_",
        "__rustc::__rg_",
    ];
    PREFIXES.iter().any(|p| name.starts_with(p)) || name.contains("blamegraph_alloc::")
}

/// Removes allocator glue from the leaf end of a stack (the last frames), unless that would
/// leave nothing.
fn trim_allocator_glue(frames: &mut Vec<String>) {
    let keep = frames
        .iter()
        .rposition(|f| !is_glue(f))
        .map_or(0, |i| i + 1);
    if keep > 0 {
        frames.truncate(keep);
    }
}

/// Keeps a name usable as one frame of a folded stack.
fn sanitize(s: &str) -> String {
    s.replace([';', ' '], "_")
}

/// Demangles a Rust symbol (legacy `_ZN...E`, or simple v0 `_R...` paths). Returns `None` for
/// anything else or anything it cannot parse completely.
pub fn demangle(sym: &str) -> Option<String> {
    if let Some(rest) = sym.strip_prefix("_ZN") {
        return legacy(rest);
    }
    if let Some(rest) = sym.strip_prefix("_R") {
        return v0(rest);
    }
    None
}

fn legacy(mut rest: &str) -> Option<String> {
    let mut parts: Vec<String> = Vec::new();
    loop {
        if rest.starts_with('E') {
            break;
        }
        let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
        if digits == 0 {
            return None;
        }
        let len: usize = rest[..digits].parse().ok()?;
        let end = digits.checked_add(len)?;
        let ident = rest.get(digits..end)?;
        parts.push(ident.to_owned());
        rest = &rest[end..];
    }
    if parts.len() > 1 && is_hash(parts.last()?) {
        parts.pop();
    }
    Some(
        parts
            .iter()
            .map(|p| unescape(p))
            .collect::<Vec<_>>()
            .join("::"),
    )
}

fn is_hash(s: &str) -> bool {
    s.len() == 17 && s.starts_with('h') && s[1..].bytes().all(|b| b.is_ascii_hexdigit())
}

fn unescape(ident: &str) -> String {
    let ident = ident
        .strip_prefix('_')
        .filter(|r| r.starts_with('$'))
        .unwrap_or(ident);
    let mut out = String::new();
    let mut rest = ident;
    while !rest.is_empty() {
        if let Some(r) = rest.strip_prefix("..") {
            out.push_str("::");
            rest = r;
        } else if let Some(r) = rest.strip_prefix('$') {
            let Some(end) = r.find('$') else {
                out.push('$');
                rest = r;
                continue;
            };
            let code = &r[..end];
            let rep = match code {
                "LT" => "<",
                "GT" => ">",
                "C" => ",",
                "RF" => "&",
                "BP" => "*",
                "SP" => "@",
                "LP" => "(",
                "RP" => ")",
                "u20" => " ",
                "u27" => "'",
                "u5b" => "[",
                "u5d" => "]",
                "u7b" => "{",
                "u7d" => "}",
                "u3b" => ";",
                "u2b" => "+",
                "u22" => "\"",
                _ => "",
            };
            if rep.is_empty() {
                out.push('$');
                out.push_str(code);
                out.push('$');
            } else {
                out.push_str(rep);
            }
            rest = &r[end + 1..];
        } else {
            let c = rest.chars().next().unwrap_or(' ');
            out.push(c);
            rest = &rest[c.len_utf8()..];
        }
    }
    out
}

/// A subset of Rust's v0 mangling: crate roots and nested paths without generics. Anything
/// else yields `None` and the symbol stays mangled.
fn v0(s: &str) -> Option<String> {
    let s = s.trim_start_matches(|c: char| c.is_ascii_digit());
    let (name, rest) = v0_path(s)?;
    // What follows may be an instantiating crate suffix; require nothing more of substance.
    rest.is_empty().then_some(name)
}

fn v0_path(s: &str) -> Option<(String, &str)> {
    let mut chars = s.chars();
    match chars.next()? {
        'C' => v0_ident(chars.as_str()),
        'N' => {
            let ns = chars.next()?;
            let (parent, rest) = v0_path(chars.as_str())?;
            let (id, rest) = v0_ident(rest)?;
            let name = if ns.is_ascii_uppercase() {
                // Closures and shims carry a number rather than a name.
                if id.is_empty() {
                    format!(
                        "{parent}::{{{}}}",
                        if ns == 'C' { "closure" } else { "shim" }
                    )
                } else {
                    format!(
                        "{parent}::{{{}#{id}}}",
                        if ns == 'C' { "closure" } else { "shim" }
                    )
                }
            } else {
                format!("{parent}::{id}")
            };
            Some((name, rest))
        }
        _ => None,
    }
}

/// `[s<base62>_]<len>[_]<bytes>`: skips the disambiguator and reads the name.
fn v0_ident(s: &str) -> Option<(String, &str)> {
    let mut s = s;
    if let Some(r) = s.strip_prefix('s') {
        let end = r.find('_')?;
        s = &r[end + 1..];
    }
    let digits = s.bytes().take_while(u8::is_ascii_digit).count();
    if digits == 0 {
        // A closure without an explicit index is written as nothing; not worth guessing.
        return None;
    }
    let len: usize = s[..digits].parse().ok()?;
    let mut r = &s[digits..];
    r = r.strip_prefix('_').unwrap_or(r);
    let name = r.get(..len)?;
    Some((name.to_owned(), &r[len..]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::elf::testing::{Sym, build};

    #[test]
    fn legacy_symbols_lose_their_hash() {
        assert_eq!(
            demangle("_ZN4core3fmt5write17h0123456789abcdefE").as_deref(),
            Some("core::fmt::write")
        );
        assert_eq!(
            demangle("_ZN5alloc3vec16Vec$LT$T$C$A$GT$4push17hdeadbeefdeadbeefE").as_deref(),
            Some("alloc::vec::Vec<T,A>::push")
        );
        assert_eq!(
            demangle("_ZN4main27$u7b$$u7b$closure$u7d$$u7d$17h0123456789abcdefE").as_deref(),
            Some("main::{{closure}}")
        );
    }

    #[test]
    fn v0_simple_paths_are_demangled() {
        assert_eq!(
            demangle("_RNvNtCsjPaSTdtKURI_3std2rt19lang_start_internal").as_deref(),
            Some("std::rt::lang_start_internal")
        );
        assert_eq!(
            demangle("_RNvCs1234_7testbed11build_index").as_deref(),
            Some("testbed::build_index")
        );
    }

    #[test]
    fn unsupported_or_broken_symbols_stay_mangled() {
        assert_eq!(demangle("main"), None);
        assert_eq!(demangle("_ZN3foo"), None);
        assert_eq!(demangle("_ZN99foo17h0123456789abcdefE"), None);
        assert_eq!(demangle("_RINvCs1_3foo3barIjEE"), None);
        assert_eq!(demangle("_R"), None);
    }

    #[test]
    fn report_frames_are_resolved_demangled_and_sanitised() {
        let exe = build(
            None,
            &[],
            &[
                Sym(
                    "_ZN3app5build17h0123456789abcdefE",
                    0x1000,
                    0x80,
                    true,
                    true,
                ),
                Sym("main", 0x2000, 0x10, true, true),
            ],
            &[],
            2,
        );
        let sym = Symbolizer::new("app", &exe).unwrap();
        let out = sym.apply(
            "# frees 3\n_start;app+0x2004;app+0x1040;libc.so.6+0x1040;app+0x9999 2 64\nmalformed\n",
        );
        assert_eq!(
            out,
            "# frees 3\n_start;main;app::build;libc.so.6+0x1040;app+0x9999 2 64\nmalformed\n"
        );
    }

    #[test]
    fn stripped_executables_get_no_symbolizer() {
        let exe = build(None, &[], &[], &[], 2);
        assert!(Symbolizer::new("app", &exe).is_none());
        assert!(Symbolizer::new("app", b"not elf").is_none());
    }

    #[test]
    fn allocator_glue_is_trimmed_from_the_leaf_end_only() {
        let out = demangle_report(
            "main;build;_RNvCs1_7___rustc12___rust_alloc;<blamegraph_alloc::BlamegraphAlloc<A>_as_X>::alloc 3 9\n\
             __rust_alloc;__rdl_alloc 1 1\n\
             main;__rust_alloc;real 1 1\n",
        );
        assert_eq!(
            out,
            "main;build 3 9\n__rust_alloc;__rdl_alloc 1 1\nmain;__rust_alloc;real 1 1\n"
        );
    }

    #[test]
    fn names_with_separators_are_made_safe() {
        assert_eq!(
            demangle_report("a;_ZN4core3foo6$u20$b17h0123456789abcdefE 1 2\n"),
            "a;core::foo::_b 1 2\n"
        );
    }
}
