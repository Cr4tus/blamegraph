//! Turning raw return addresses into report lines. Pure functions, tested on every platform.
//!
//! A frame is written as `module+0xOFFSET`, where the offset is the address inside the module
//! as the linker saw it (the value an ELF symbol table uses). `blamegraph` resolves these to
//! function names from the program's symbol table after the run.

use std::fmt::Write as _;

/// One line of `/proc/self/maps`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Region {
    /// First address of the mapping.
    pub start: usize,
    /// One past the last address.
    pub end: usize,
    /// Backing file, empty for anonymous mappings.
    pub path: String,
}

/// Parses the text of `/proc/self/maps`. Lines that do not parse are skipped.
pub fn parse_maps(text: &str) -> Vec<Region> {
    text.lines()
        .filter_map(|l| {
            let mut it = l.split_whitespace();
            let range = it.next()?;
            let (a, b) = range.split_once('-')?;
            // perms, offset, dev, inode, then the path (which may contain spaces).
            let rest: Vec<&str> = it.collect();
            let path = rest.get(4..).map(|p| p.join(" ")).unwrap_or_default();
            Some(Region {
                start: usize::from_str_radix(a, 16).ok()?,
                end: usize::from_str_radix(b, 16).ok()?,
                path,
            })
        })
        .collect()
}

/// Maps addresses to `module+0xoffset`.
pub struct Resolver {
    regions: Vec<Region>,
    /// Paths of fixed-address executables (ELF type `ET_EXEC`), whose addresses are already
    /// link-time addresses.
    fixed: Vec<String>,
}

impl Resolver {
    /// Builds a resolver. `is_fixed(path)` tells whether a module is non-relocatable.
    pub fn new(regions: Vec<Region>, is_fixed: impl Fn(&str) -> bool) -> Self {
        let mut fixed = Vec::new();
        for r in &regions {
            if r.path.starts_with('/') && !fixed.contains(&r.path) && is_fixed(&r.path) {
                fixed.push(r.path.clone());
            }
        }
        Self { regions, fixed }
    }

    /// Name of one frame.
    pub fn frame(&self, addr: usize) -> String {
        let Some(r) = self
            .regions
            .iter()
            .find(|r| addr >= r.start && addr < r.end && r.path.starts_with('/'))
        else {
            return format!("unknown+{addr:#x}");
        };
        let base = if self.fixed.contains(&r.path) {
            0
        } else {
            self.regions
                .iter()
                .filter(|o| o.path == r.path)
                .map(|o| o.start)
                .min()
                .unwrap_or(r.start)
        };
        let name = r.path.rsplit('/').next().unwrap_or(&r.path);
        format!("{}+{:#x}", sanitize(name), addr - base)
    }
}

fn sanitize(s: &str) -> String {
    s.replace([';', ' '], "_")
}

/// Formats one entry: root-first stack, count, bytes. `frames` is leaf first, the order in
/// which they are captured.
pub fn format_line(frames: &[usize], resolver: &Resolver, count: u64, bytes: u64) -> String {
    let mut s = String::new();
    for (i, a) in frames.iter().rev().enumerate() {
        if i > 0 {
            s.push(';');
        }
        s.push_str(&resolver.frame(*a));
    }
    let _ = write!(s, " {count} {bytes}");
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    const MAPS: &str = "\
55d0c3a00000-55d0c3a10000 r--p 00000000 fe:01 1234 /usr/bin/my app
55d0c3a10000-55d0c3a40000 r-xp 00010000 fe:01 1234 /usr/bin/my app
7f0000100000-7f0000200000 r-xp 00000000 fe:01 99 /usr/lib/libc.so.6
7f0000200000-7f0000210000 rw-p 00000000 00:00 0
";

    #[test]
    fn parses_regions_including_paths_with_spaces() {
        let r = parse_maps(MAPS);
        assert_eq!(r.len(), 4);
        assert_eq!(r[0].path, "/usr/bin/my app");
        assert_eq!(r[2].start, 0x7f00_0010_0000);
        assert_eq!(r[3].path, "");
        assert!(parse_maps("garbage\n\n").is_empty());
    }

    #[test]
    fn offsets_are_relative_to_the_lowest_mapping() {
        let res = Resolver::new(parse_maps(MAPS), |_| false);
        assert_eq!(res.frame(0x55d0_c3a1_0123), "my_app+0x10123");
        assert_eq!(res.frame(0x7f00_0010_0040), "libc.so.6+0x40");
    }

    #[test]
    fn fixed_executables_keep_absolute_addresses() {
        let res = Resolver::new(parse_maps(MAPS), |p| p.ends_with("my app"));
        assert_eq!(res.frame(0x55d0_c3a1_0123), "my_app+0x55d0c3a10123");
    }

    #[test]
    fn unmapped_and_anonymous_addresses_are_unknown() {
        let res = Resolver::new(parse_maps(MAPS), |_| false);
        assert_eq!(res.frame(0x7f00_0020_0010), "unknown+0x7f0000200010");
        assert_eq!(res.frame(0x10), "unknown+0x10");
    }

    #[test]
    fn lines_are_root_first() {
        let res = Resolver::new(parse_maps(MAPS), |_| false);
        let l = format_line(&[0x7f00_0010_0010, 0x55d0_c3a1_0001], &res, 3, 96);
        assert_eq!(l, "my_app+0x10001;libc.so.6+0x10 3 96");
    }
}
