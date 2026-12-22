//! A small ELF reader: just enough to tell how a program is linked and which allocator
//! symbols it defines or imports, and to look up function names by address.
//!
//! Handles 32 and 64 bit files of either byte order. Never panics on malformed input; every
//! read is bounds-checked and failures surface as `None` or an `Err`.

use std::collections::HashSet;

const PT_DYNAMIC: u32 = 2;
const PT_INTERP: u32 = 3;
const SHT_SYMTAB: u32 = 2;
const SHT_DYNSYM: u32 = 11;
const SHT_DYNAMIC: u32 = 6;
const DT_NEEDED: u64 = 1;
const STT_FUNC: u8 = 2;
const STT_GNU_IFUNC: u8 = 10;
const SHN_UNDEF: u16 = 0;

/// Why a file could not be parsed.
#[derive(Debug, PartialEq, Eq)]
pub enum ElfError {
    /// The file does not start with the ELF magic number.
    NotElf,
    /// A header or table points outside the file.
    Truncated,
}

/// A symbol table entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Symbol {
    /// Symbol name, as stored (not demangled).
    pub name: String,
    /// Link-time address.
    pub addr: u64,
    /// Size in bytes, 0 if unknown.
    pub size: u64,
    /// Whether it is a function (or an indirect function).
    pub func: bool,
    /// Whether the file defines it, as opposed to importing it.
    pub defined: bool,
}

/// What blamegraph needs to know about an ELF file.
#[derive(Debug, Default)]
pub struct Elf {
    /// Path of the dynamic loader (`PT_INTERP`), if any.
    pub interp: Option<String>,
    /// Whether there is a dynamic section (`PT_DYNAMIC`).
    pub has_dynamic: bool,
    /// Libraries named by `DT_NEEDED`.
    pub needed: Vec<String>,
    /// Section names, empty if the section table was stripped.
    pub sections: Vec<String>,
    /// Symbols of `.symtab` and `.dynsym`.
    pub symbols: Vec<Symbol>,
    /// Whether `.symtab` is present (an unstripped file).
    pub has_symtab: bool,
}

struct Reader<'a> {
    data: &'a [u8],
    le: bool,
}

impl Reader<'_> {
    fn bytes(&self, off: u64, n: usize) -> Option<&[u8]> {
        let off = usize::try_from(off).ok()?;
        self.data.get(off..off.checked_add(n)?)
    }
    fn u16(&self, off: u64) -> Option<u16> {
        let b: [u8; 2] = self.bytes(off, 2)?.try_into().ok()?;
        Some(if self.le {
            u16::from_le_bytes(b)
        } else {
            u16::from_be_bytes(b)
        })
    }
    fn u32(&self, off: u64) -> Option<u32> {
        let b: [u8; 4] = self.bytes(off, 4)?.try_into().ok()?;
        Some(if self.le {
            u32::from_le_bytes(b)
        } else {
            u32::from_be_bytes(b)
        })
    }
    fn u64(&self, off: u64) -> Option<u64> {
        let b: [u8; 8] = self.bytes(off, 8)?.try_into().ok()?;
        Some(if self.le {
            u64::from_le_bytes(b)
        } else {
            u64::from_be_bytes(b)
        })
    }
    fn cstr(&self, table: &[u8], off: u64) -> Option<String> {
        let rest = table.get(usize::try_from(off).ok()?..)?;
        let end = rest.iter().position(|&b| b == 0)?;
        Some(String::from_utf8_lossy(&rest[..end]).into_owned())
    }
}

struct Section {
    name_off: u32,
    kind: u32,
    offset: u64,
    size: u64,
    link: u32,
}

impl Elf {
    /// Parses `data`.
    pub fn parse(data: &[u8]) -> Result<Elf, ElfError> {
        if data.len() < 20 || &data[..4] != b"\x7fELF" {
            return Err(ElfError::NotElf);
        }
        let is64 = data[4] == 2;
        let r = Reader {
            data,
            le: data[5] != 2,
        };
        let mut elf = Elf::default();
        // Header field offsets differ between the classes.
        let (phoff, shoff, phentsize, phnum, shentsize, shnum, shstrndx) = if is64 {
            (
                r.u64(32),
                r.u64(40),
                r.u16(54),
                r.u16(56),
                r.u16(58),
                r.u16(60),
                r.u16(62),
            )
        } else {
            (
                r.u32(28).map(u64::from),
                r.u32(32).map(u64::from),
                r.u16(42),
                r.u16(44),
                r.u16(46),
                r.u16(48),
                r.u16(50),
            )
        };
        let (phoff, shoff) = (
            phoff.ok_or(ElfError::Truncated)?,
            shoff.ok_or(ElfError::Truncated)?,
        );

        // Program headers: interpreter and dynamic section.
        for i in 0..u64::from(phnum.unwrap_or(0)) {
            let base = phoff + i * u64::from(phentsize.unwrap_or(0));
            let Some(kind) = r.u32(base) else { break };
            if kind == PT_DYNAMIC {
                elf.has_dynamic = true;
            }
            if kind == PT_INTERP {
                let (off, size) = if is64 {
                    (r.u64(base + 8), r.u64(base + 32))
                } else {
                    (
                        r.u32(base + 4).map(u64::from),
                        r.u32(base + 16).map(u64::from),
                    )
                };
                if let (Some(off), Some(size)) = (off, size)
                    && let Some(b) = r.bytes(off, size.min(4096) as usize)
                {
                    let end = b.iter().position(|&c| c == 0).unwrap_or(b.len());
                    elf.interp = Some(String::from_utf8_lossy(&b[..end]).into_owned());
                }
            }
        }

        // Section headers.
        let mut sections = Vec::new();
        if shoff != 0 {
            for i in 0..u64::from(shnum.unwrap_or(0)) {
                let b = shoff + i * u64::from(shentsize.unwrap_or(0));
                let sec = if is64 {
                    (|| {
                        Some(Section {
                            name_off: r.u32(b)?,
                            kind: r.u32(b + 4)?,
                            offset: r.u64(b + 24)?,
                            size: r.u64(b + 32)?,
                            link: r.u32(b + 40)?,
                        })
                    })()
                } else {
                    (|| {
                        Some(Section {
                            name_off: r.u32(b)?,
                            kind: r.u32(b + 4)?,
                            offset: u64::from(r.u32(b + 16)?),
                            size: u64::from(r.u32(b + 20)?),
                            link: r.u32(b + 24)?,
                        })
                    })()
                };
                match sec {
                    Some(s) => sections.push(s),
                    None => break,
                }
            }
        }
        let sec_data = |s: &Section| -> Option<&[u8]> {
            if s.kind == 8 {
                return None; // SHT_NOBITS
            }
            r.bytes(s.offset, usize::try_from(s.size).ok()?)
        };
        let shstr = shstrndx
            .and_then(|i| sections.get(usize::from(i)))
            .and_then(sec_data)
            .unwrap_or(&[]);
        elf.sections = sections
            .iter()
            .filter_map(|s| r.cstr(shstr, u64::from(s.name_off)))
            .collect();
        elf.has_symtab = sections.iter().any(|s| s.kind == SHT_SYMTAB);

        let mut seen: HashSet<(String, u64, bool)> = HashSet::new();
        for s in &sections {
            let Some(table) = sec_data(s) else { continue };
            let strtab = sections
                .get(s.link as usize)
                .and_then(sec_data)
                .unwrap_or(&[]);
            match s.kind {
                SHT_SYMTAB | SHT_DYNSYM => {
                    let ent = if is64 { 24 } else { 16 };
                    for chunk in table.chunks_exact(ent) {
                        let sub = Reader {
                            data: chunk,
                            le: r.le,
                        };
                        let (name, info, shndx, value, size) = if is64 {
                            (sub.u32(0), chunk[4], sub.u16(6), sub.u64(8), sub.u64(16))
                        } else {
                            (
                                sub.u32(0),
                                chunk[12],
                                sub.u16(14),
                                sub.u32(4).map(u64::from),
                                sub.u32(8).map(u64::from),
                            )
                        };
                        let (Some(name), Some(shndx), Some(value), Some(size)) =
                            (name, shndx, value, size)
                        else {
                            continue;
                        };
                        let Some(name) = r.cstr(strtab, u64::from(name)) else {
                            continue;
                        };
                        if name.is_empty() {
                            continue;
                        }
                        let ty = info & 0xf;
                        let defined = shndx != SHN_UNDEF;
                        if seen.insert((name.clone(), value, defined)) {
                            elf.symbols.push(Symbol {
                                name,
                                addr: value,
                                size,
                                func: ty == STT_FUNC || ty == STT_GNU_IFUNC,
                                defined,
                            });
                        }
                    }
                }
                SHT_DYNAMIC => {
                    let ent = if is64 { 16 } else { 8 };
                    for chunk in table.chunks_exact(ent) {
                        let sub = Reader {
                            data: chunk,
                            le: r.le,
                        };
                        let (tag, val) = if is64 {
                            (sub.u64(0), sub.u64(8))
                        } else {
                            (sub.u32(0).map(u64::from), sub.u32(4).map(u64::from))
                        };
                        if let (Some(DT_NEEDED), Some(v)) = (tag, val)
                            && let Some(n) = r.cstr(strtab, v)
                        {
                            elf.needed.push(n);
                        }
                    }
                }
                _ => {}
            }
        }
        Ok(elf)
    }

    /// Whether the file defines a symbol of this name.
    pub fn defines(&self, name: &str) -> bool {
        self.symbols.iter().any(|s| s.defined && s.name == name)
    }

    /// Whether a section of this name exists.
    pub fn has_section(&self, name: &str) -> bool {
        self.sections.iter().any(|s| s == name)
    }

    /// Whether the program is linked statically: no loader and no dynamic section entries
    /// that need one. A static-PIE has a dynamic section but no interpreter.
    pub fn is_static(&self) -> bool {
        self.interp.is_none() && self.needed.is_empty()
    }

    /// Builds a function lookup by link-time address.
    pub fn function_index(&self) -> FunctionIndex {
        let mut v: Vec<(u64, u64, &str)> = self
            .symbols
            .iter()
            .filter(|s| s.defined && s.func && s.addr != 0)
            .map(|s| (s.addr, s.size, s.name.as_str()))
            .collect();
        v.sort_by_key(|&(a, _, _)| a);
        v.dedup_by_key(|&mut (a, _, _)| a);
        FunctionIndex(
            v.into_iter()
                .map(|(a, s, n)| (a, s, n.to_owned()))
                .collect(),
        )
    }
}

/// Sorted functions for address lookup.
pub struct FunctionIndex(Vec<(u64, u64, String)>);

impl FunctionIndex {
    /// Name of the function containing `addr`. A symbol with a size must contain the address;
    /// a symbol of size 0 matches only up to the next symbol.
    pub fn lookup(&self, addr: u64) -> Option<&str> {
        let i = self
            .0
            .partition_point(|&(a, _, _)| a <= addr)
            .checked_sub(1)?;
        let (start, size, name) = &self.0[i];
        let fits = if *size > 0 {
            addr < start + size
        } else {
            self.0.get(i + 1).is_some_and(|n| addr < n.0)
        };
        fits.then_some(name.as_str())
    }

    /// Whether the index holds no functions (a stripped binary).
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

#[cfg(test)]
pub(crate) mod testing {
    //! Builds tiny ELF64 little-endian files for tests.

    /// One symbol to put in the file: name, address, size, function, defined.
    pub struct Sym(pub &'static str, pub u64, pub u64, pub bool, pub bool);

    fn push_u16(v: &mut Vec<u8>, x: u16) {
        v.extend_from_slice(&x.to_le_bytes());
    }
    fn push_u32(v: &mut Vec<u8>, x: u32) {
        v.extend_from_slice(&x.to_le_bytes());
    }
    fn push_u64(v: &mut Vec<u8>, x: u64) {
        v.extend_from_slice(&x.to_le_bytes());
    }

    /// Builds an ELF with an optional interpreter, DT_NEEDED entries, a `.symtab` and extra
    /// (empty) sections. `dynamic` adds `PT_DYNAMIC`.
    pub fn build(
        interp: Option<&str>,
        needed: &[&str],
        syms: &[Sym],
        extra_sections: &[&str],
        e_type: u16,
    ) -> Vec<u8> {
        // Layout: header(64) | phdrs | interp | sections data | section headers.
        let mut shstr = vec![0u8];
        let name_of = |s: &str, tab: &mut Vec<u8>| -> u32 {
            let o = tab.len() as u32;
            tab.extend_from_slice(s.as_bytes());
            tab.push(0);
            o
        };
        let n_shstrtab = name_of(".shstrtab", &mut shstr);
        let n_symtab = name_of(".symtab", &mut shstr);
        let n_strtab = name_of(".strtab", &mut shstr);
        let n_dynamic = name_of(".dynamic", &mut shstr);
        let n_dynstr = name_of(".dynstr", &mut shstr);
        let extra_names: Vec<u32> = extra_sections
            .iter()
            .map(|s| name_of(s, &mut shstr))
            .collect();

        let mut strtab = vec![0u8];
        let mut symtab = vec![0u8; 24];
        for Sym(n, addr, size, func, defined) in syms {
            let o = name_of(n, &mut strtab);
            push_u32(&mut symtab, o);
            symtab.push(if *func { 2 } else { 1 }); // info: type FUNC or OBJECT
            symtab.push(0);
            push_u16(&mut symtab, if *defined { 1 } else { 0 });
            push_u64(&mut symtab, *addr);
            push_u64(&mut symtab, *size);
        }
        let mut dynstr = vec![0u8];
        let mut dynamic = Vec::new();
        for n in needed {
            let o = name_of(n, &mut dynstr);
            push_u64(&mut dynamic, 1);
            push_u64(&mut dynamic, u64::from(o));
        }
        push_u64(&mut dynamic, 0);
        push_u64(&mut dynamic, 0);

        let has_dyn = interp.is_some() || !needed.is_empty();
        let nph = usize::from(interp.is_some()) + usize::from(has_dyn);
        let interp_bytes: Vec<u8> = interp.map_or(Vec::new(), |s| [s.as_bytes(), &[0]].concat());
        let mut off = 64 + nph * 56;
        let interp_off = off;
        off += interp_bytes.len();
        let mut blobs: Vec<(u32, u32, usize, Vec<u8>, u32)> = Vec::new(); // name, kind, off, data, link
        let mut place = |name: u32, kind: u32, data: Vec<u8>, link: u32, off: &mut usize| {
            blobs.push((name, kind, *off, data.clone(), link));
            *off += data.len();
        };
        // Section indices: 0 null, 1 shstrtab, 2 symtab, 3 strtab, 4 dynamic, 5 dynstr, 6.. extra
        place(n_shstrtab, 3, shstr.clone(), 0, &mut off);
        place(n_symtab, SYMTAB, symtab, 3, &mut off);
        place(n_strtab, 3, strtab, 0, &mut off);
        place(n_dynamic, 6, dynamic.clone(), 5, &mut off);
        place(n_dynstr, 3, dynstr, 0, &mut off);
        for n in &extra_names {
            place(*n, 1, Vec::new(), 0, &mut off);
        }
        let shoff = off;
        let shnum = 1 + blobs.len();

        let mut f = Vec::new();
        f.extend_from_slice(b"\x7fELF\x02\x01\x01\0");
        f.extend_from_slice(&[0u8; 8]);
        push_u16(&mut f, e_type);
        push_u16(&mut f, 0xb7); // aarch64
        push_u32(&mut f, 1);
        push_u64(&mut f, 0);
        push_u64(&mut f, 64); // phoff
        push_u64(&mut f, shoff as u64);
        push_u32(&mut f, 0);
        push_u16(&mut f, 64);
        push_u16(&mut f, 56);
        push_u16(&mut f, nph as u16);
        push_u16(&mut f, 64);
        push_u16(&mut f, shnum as u16);
        push_u16(&mut f, 1); // shstrndx
        if interp.is_some() {
            push_u32(&mut f, 3);
            push_u32(&mut f, 4);
            push_u64(&mut f, interp_off as u64);
            push_u64(&mut f, 0);
            push_u64(&mut f, 0);
            push_u64(&mut f, interp_bytes.len() as u64);
            push_u64(&mut f, interp_bytes.len() as u64);
            push_u64(&mut f, 1);
        }
        if has_dyn {
            push_u32(&mut f, 2);
            push_u32(&mut f, 4);
            push_u64(&mut f, 0);
            push_u64(&mut f, 0);
            push_u64(&mut f, 0);
            push_u64(&mut f, 0);
            push_u64(&mut f, 0);
            push_u64(&mut f, 8);
        }
        f.extend_from_slice(&interp_bytes);
        for b in &blobs {
            f.extend_from_slice(&b.3);
        }
        f.extend_from_slice(&[0u8; 64]); // null section header
        for (name, kind, o, data, link) in &blobs {
            push_u32(&mut f, *name);
            push_u32(&mut f, *kind);
            push_u64(&mut f, 0);
            push_u64(&mut f, 0);
            push_u64(&mut f, *o as u64);
            push_u64(&mut f, data.len() as u64);
            push_u32(&mut f, *link);
            push_u32(&mut f, 0);
            push_u64(&mut f, 1);
            push_u64(&mut f, 0);
        }
        f
    }

    const SYMTAB: u32 = 2;
}

#[cfg(test)]
mod tests {
    use super::testing::{Sym, build};
    use super::*;

    #[test]
    fn rejects_non_elf_and_truncated_files() {
        assert_eq!(
            Elf::parse(b"#!/bin/sh\necho hi\n").unwrap_err(),
            ElfError::NotElf
        );
        assert_eq!(Elf::parse(b"").unwrap_err(), ElfError::NotElf);
        let full = build(None, &[], &[], &[], 3);
        // Every prefix must either parse or fail cleanly, never panic.
        for n in 0..full.len() {
            let _ = Elf::parse(&full[..n]);
        }
    }

    #[test]
    fn reads_interpreter_needed_libraries_and_symbols() {
        let bytes = build(
            Some("/lib/ld-linux-aarch64.so.1"),
            &["libc.so.6", "libjemalloc.so.2"],
            &[
                Sym("main", 0x1000, 0x40, true, true),
                Sym("malloc", 0, 0, true, false),
                Sym("_rjem_malloc", 0x2000, 0x10, true, true),
            ],
            &[".go.buildinfo"],
            3,
        );
        let e = Elf::parse(&bytes).unwrap();
        assert_eq!(e.interp.as_deref(), Some("/lib/ld-linux-aarch64.so.1"));
        assert_eq!(e.needed, ["libc.so.6", "libjemalloc.so.2"]);
        assert!(e.has_dynamic && !e.is_static());
        assert!(e.defines("main") && e.defines("_rjem_malloc"));
        assert!(!e.defines("malloc"));
        assert!(e.has_section(".go.buildinfo") && e.has_symtab);
    }

    #[test]
    fn static_executables_have_no_interpreter() {
        let e = Elf::parse(&build(
            None,
            &[],
            &[Sym("main", 0x10, 4, true, true)],
            &[],
            2,
        ))
        .unwrap();
        assert!(e.is_static());
    }

    #[test]
    fn function_lookup_uses_size_and_neighbours() {
        let e = Elf::parse(&build(
            None,
            &[],
            &[
                Sym("a", 0x100, 0x10, true, true),
                Sym("b", 0x200, 0, true, true),
                Sym("c", 0x300, 0x10, true, true),
                Sym("data", 0x110, 8, false, true),
            ],
            &[],
            2,
        ))
        .unwrap();
        let idx = e.function_index();
        assert_eq!(idx.lookup(0x100), Some("a"));
        assert_eq!(idx.lookup(0x10f), Some("a"));
        assert_eq!(idx.lookup(0x110), None);
        assert_eq!(idx.lookup(0x250), Some("b")); // size 0: up to the next symbol
        assert_eq!(idx.lookup(0x305), Some("c"));
        assert_eq!(idx.lookup(0x50), None);
        assert!(!idx.is_empty());
    }
}
