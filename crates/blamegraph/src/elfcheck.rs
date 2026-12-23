//! Looks inside an ELF executable for what stack unwinding needs: a symbol table, debug
//! information, unwind tables and frame-pointer prologues. Only 64-bit little-endian x86-64
//! and aarch64 files are understood; anything else is reported as unsupported.

use serde::Serialize;

/// Facts about a binary.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ElfInfo {
    /// `x86_64` or `aarch64`.
    pub arch: &'static str,
    /// Has a `.symtab` (not stripped).
    pub has_symtab: bool,
    /// Has `.debug_info`.
    pub has_debug_info: bool,
    /// Has `.eh_frame` (needed for `--call-graph dwarf`).
    pub has_eh_frame: bool,
    /// Functions of at least 16 bytes that were examined.
    pub functions: usize,
    /// Of those, how many set up a frame pointer in their first instructions.
    pub with_frame_pointer: usize,
}

impl ElfInfo {
    /// Share of examined functions that keep a frame pointer, if any were examined.
    pub fn fp_share(&self) -> Option<f64> {
        (self.functions > 0).then(|| self.with_frame_pointer as f64 / self.functions as f64)
    }
}

fn u16_at(b: &[u8], o: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(o..o + 2)?.try_into().ok()?))
}
fn u32_at(b: &[u8], o: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(o..o + 4)?.try_into().ok()?))
}
fn u64_at(b: &[u8], o: usize) -> Option<u64> {
    Some(u64::from_le_bytes(b.get(o..o + 8)?.try_into().ok()?))
}

struct Section {
    name: String,
    ty: u32,
    addr: u64,
    offset: u64,
    size: u64,
}

/// `push %rbp` (after an optional `endbr64`) followed shortly by `mov %rsp,%rbp`. Optimised
/// code often schedules other instructions in between, so the two are not required to be
/// adjacent.
fn x86_fp_prologue(code: &[u8]) -> bool {
    const ENDBR64: [u8; 4] = [0xf3, 0x0f, 0x1e, 0xfa];
    let start = if code.starts_with(&ENDBR64) { 4 } else { 0 };
    if code.get(start) != Some(&0x55) {
        return false;
    }
    code[start + 1..]
        .windows(3)
        .take(14)
        .any(|w| w == [0x48, 0x89, 0xe5] || w == [0x48, 0x8b, 0xec])
}

/// Whether the first bytes of a function set up a frame pointer.
pub fn has_fp_prologue(arch: &str, code: &[u8]) -> bool {
    match arch {
        "x86_64" => x86_fp_prologue(code),
        "aarch64" => code.as_chunks::<4>().0.iter().take(8).any(|c| {
            let w = u32::from_le_bytes(*c);
            // add x29, sp, #imm
            w & 0xffc0_03ff == 0x9100_03fd
        }),
        _ => false,
    }
}

/// Parses an ELF file image.
///
/// # Errors
/// Returns a message when the file is not a supported ELF file.
pub fn inspect(bytes: &[u8]) -> Result<ElfInfo, String> {
    let bad = || "malformed ELF file".to_owned();
    if bytes.get(..4) != Some(b"\x7fELF") {
        return Err("not an ELF file (only Linux binaries can be inspected)".into());
    }
    if bytes.get(4) != Some(&2) || bytes.get(5) != Some(&1) {
        return Err("only 64-bit little-endian ELF files are supported".into());
    }
    let arch = match u16_at(bytes, 18).ok_or_else(bad)? {
        62 => "x86_64",
        183 => "aarch64",
        m => return Err(format!("unsupported machine type {m}")),
    };
    let shoff = u64_at(bytes, 40).ok_or_else(bad)? as usize;
    let shentsize = usize::from(u16_at(bytes, 58).ok_or_else(bad)?);
    let shnum = usize::from(u16_at(bytes, 60).ok_or_else(bad)?);
    let shstrndx = usize::from(u16_at(bytes, 62).ok_or_else(bad)?);
    let mut raw = Vec::new();
    for i in 0..shnum {
        let o = shoff + i * shentsize;
        raw.push((
            u32_at(bytes, o).ok_or_else(bad)?,
            u32_at(bytes, o + 4).ok_or_else(bad)?,
            u64_at(bytes, o + 16).ok_or_else(bad)?,
            u64_at(bytes, o + 24).ok_or_else(bad)?,
            u64_at(bytes, o + 32).ok_or_else(bad)?,
        ));
    }
    let strtab_off = raw.get(shstrndx).ok_or_else(bad)?.3 as usize;
    let cstr = |off: usize| -> String {
        bytes.get(off..).map_or_else(String::new, |s| {
            let end = s.iter().position(|&c| c == 0).unwrap_or(s.len());
            String::from_utf8_lossy(&s[..end]).into_owned()
        })
    };
    let sections: Vec<Section> = raw
        .iter()
        .map(|&(name, ty, addr, offset, size)| Section {
            name: cstr(strtab_off + name as usize),
            ty,
            addr,
            offset,
            size,
        })
        .collect();
    let has = |n: &str| sections.iter().any(|s| s.name == n);
    let mut info = ElfInfo {
        arch,
        has_symtab: has(".symtab"),
        has_debug_info: has(".debug_info"),
        has_eh_frame: has(".eh_frame"),
        functions: 0,
        with_frame_pointer: 0,
    };
    // 2 = SHT_SYMTAB
    if let Some(sym) = sections.iter().find(|s| s.ty == 2) {
        let n = sym.size as usize / 24;
        for i in 0..n {
            let o = sym.offset as usize + i * 24;
            let (Some(&st_info), Some(shndx), Some(value), Some(size)) = (
                bytes.get(o + 4),
                u16_at(bytes, o + 6),
                u64_at(bytes, o + 8),
                u64_at(bytes, o + 16),
            ) else {
                return Err(bad());
            };
            if st_info & 0xf != 2 || size < 16 || shndx == 0 {
                continue;
            }
            let Some(sec) = sections.get(usize::from(shndx)) else {
                continue;
            };
            if value < sec.addr {
                continue;
            }
            let start = (value - sec.addr + sec.offset) as usize;
            let Some(code) = bytes.get(start..start + size.min(32) as usize) else {
                continue;
            };
            info.functions += 1;
            info.with_frame_pointer += usize::from(has_fp_prologue(arch, code));
        }
    }
    Ok(info)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn x86_prologues() {
        assert!(has_fp_prologue("x86_64", &[0x55, 0x48, 0x89, 0xe5, 0x90]));
        assert!(has_fp_prologue(
            "x86_64",
            &[0xf3, 0x0f, 0x1e, 0xfa, 0x55, 0x48, 0x89, 0xe5]
        ));
        assert!(!has_fp_prologue("x86_64", &[0x48, 0x83, 0xec, 0x08, 0xc3]));
        // Real gcc 12 -O2 -fno-omit-frame-pointer output: another instruction sits between the
        // push and the mov (`stage_a`, `main`), and a leaf function has no frame pointer.
        assert!(has_fp_prologue(
            "x86_64",
            &[
                0x55, 0x48, 0x83, 0xf7, 0x03, 0x48, 0x89, 0xe5, 0xe8, 0xe3, 0xff, 0xff, 0xff
            ]
        ));
        assert!(has_fp_prologue(
            "x86_64",
            &[
                0x55, 0x41, 0xb8, 0x04, 0x00, 0x00, 0x00, 0xbf, 0x01, 0x00, 0x00, 0x00, 0x48, 0x89,
                0xe5, 0xbe
            ]
        ));
        assert!(!has_fp_prologue(
            "x86_64",
            &[0x48, 0x89, 0xf8, 0x48, 0x85, 0xf6, 0x7e, 0x28, 0x48, 0xbf]
        ));
        // `push %rbp` used as a callee-saved register, with no frame pointer set up.
        assert!(!has_fp_prologue(
            "x86_64",
            &[
                0x55, 0x53, 0x48, 0x83, 0xec, 0x18, 0x89, 0xfb, 0xe8, 0, 0, 0, 0, 0x5b, 0x5d, 0xc3
            ]
        ));
    }

    #[test]
    fn arm_prologues() {
        // stp x29, x30, [sp, #-16]!; mov x29, sp
        let mut code = Vec::new();
        code.extend(0xa9bf_7bfdu32.to_le_bytes());
        code.extend(0x9100_03fdu32.to_le_bytes());
        assert!(has_fp_prologue("aarch64", &code));
        // add x29, sp, #16
        assert!(has_fp_prologue("aarch64", &0x9100_43fdu32.to_le_bytes()));
        assert!(!has_fp_prologue("aarch64", &0xd503_201fu32.to_le_bytes()));
    }

    #[test]
    fn rejects_other_files() {
        assert!(inspect(b"MZ....").is_err());
        assert!(inspect(b"\x7fELF\x01\x01").unwrap_err().contains("64-bit"));
        assert!(inspect(b"\x7fELF\x02\x01\x01").is_err());
        assert!(inspect(&[]).is_err());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn inspects_the_running_test_binary() {
        let exe = std::fs::read(std::env::current_exe().unwrap()).unwrap();
        let i = inspect(&exe).unwrap();
        assert!(i.has_eh_frame);
        assert!(i.functions > 100, "{i:?}");
    }

    #[cfg(not(target_os = "linux"))]
    #[test]
    fn other_platforms_are_reported_as_unsupported() {
        let exe = std::fs::read(std::env::current_exe().unwrap()).unwrap();
        assert!(inspect(&exe).is_err());
    }
}
