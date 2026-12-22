//! Reads allocation profiles produced outside blamegraph: pprof `profile.proto` files (what Go's
//! `runtime/pprof` writes for the `allocs` and `heap` profiles, gzip-compressed or not) and the
//! plain `stack count bytes` text the shim writes.
//!
//! The protobuf wire format is decoded by hand; only the handful of fields needed here are
//! read, and everything else is skipped.

use blamegraph_core::folded::Folded;

use crate::error::CliError;

/// Largest decompressed profile accepted, as a guard against decompression bombs.
const MAX_INFLATED: usize = 512 << 20;

/// Sample type names that carry allocation counts, in order of preference.
const COUNT_TYPES: &[&str] = &["alloc_objects", "allocations", "objects", "count"];
/// Sample type names that carry allocated bytes, in order of preference.
const BYTES_TYPES: &[&str] = &["alloc_space", "allocated_bytes", "space", "bytes"];

fn bad(msg: impl std::fmt::Display) -> CliError {
    CliError::Usage(format!("allocation profile: {msg}"))
}

/// Parses an allocation profile, detecting its format: gzip (pprof), raw pprof, or the text
/// format. Returns the folded allocation counts and bytes.
pub fn parse_any(data: &[u8]) -> Result<(Folded, Folded), CliError> {
    if data.starts_with(&[0x1f, 0x8b]) {
        return parse_pprof(&gunzip(data)?);
    }
    if looks_like_text(data)
        && let Ok(text) = std::str::from_utf8(data)
    {
        return crate::collect::parse_alloc_report(text);
    }
    parse_pprof(data)
}

fn looks_like_text(data: &[u8]) -> bool {
    !data.is_empty()
        && data.iter().all(|&b| {
            b == b'\n' || b == b'\t' || b == b'\r' || (0x20..0x7f).contains(&b) || b >= 0x80
        })
        && !data.contains(&0)
}

/// Decompresses a gzip stream (one member).
pub fn gunzip(data: &[u8]) -> Result<Vec<u8>, CliError> {
    let err = || bad("truncated gzip header");
    if data.len() < 18 || data[0] != 0x1f || data[1] != 0x8b || data[2] != 8 {
        return Err(bad("not a gzip file"));
    }
    let flags = data[3];
    let mut pos = 10;
    if flags & 4 != 0 {
        let n = usize::from(u16::from_le_bytes([
            *data.get(pos).ok_or_else(err)?,
            *data.get(pos + 1).ok_or_else(err)?,
        ]));
        pos += 2 + n;
    }
    for bit in [8u8, 16] {
        if flags & bit != 0 {
            let z = data
                .get(pos..)
                .ok_or_else(err)?
                .iter()
                .position(|&b| b == 0)
                .ok_or_else(err)?;
            pos += z + 1;
        }
    }
    if flags & 2 != 0 {
        pos += 2;
    }
    let body = data.get(pos..data.len() - 8).ok_or_else(err)?;
    miniz_oxide::inflate::decompress_to_vec_with_limit(body, MAX_INFLATED)
        .map_err(|e| bad(format!("cannot decompress: {:?}", e.status)))
}

struct Cursor<'a> {
    b: &'a [u8],
    pos: usize,
}

impl<'a> Cursor<'a> {
    fn done(&self) -> bool {
        self.pos >= self.b.len()
    }
    fn varint(&mut self) -> Option<u64> {
        let mut v = 0u64;
        for shift in (0..64).step_by(7) {
            let byte = *self.b.get(self.pos)?;
            self.pos += 1;
            v |= u64::from(byte & 0x7f) << shift;
            if byte & 0x80 == 0 {
                return Some(v);
            }
        }
        None
    }
    fn bytes(&mut self, n: usize) -> Option<&'a [u8]> {
        let s = self.b.get(self.pos..self.pos.checked_add(n)?)?;
        self.pos += n;
        Some(s)
    }
    /// Next field: number and either a varint or a length-delimited payload.
    fn field(&mut self) -> Option<(u64, Value<'a>)> {
        let key = self.varint()?;
        let v = match key & 7 {
            0 => Value::Varint(self.varint()?),
            1 => {
                self.bytes(8)?;
                Value::Skipped
            }
            2 => {
                let n = usize::try_from(self.varint()?).ok()?;
                Value::Bytes(self.bytes(n)?)
            }
            5 => {
                self.bytes(4)?;
                Value::Skipped
            }
            _ => return None,
        };
        Some((key >> 3, v))
    }
}

enum Value<'a> {
    Varint(u64),
    Bytes(&'a [u8]),
    Skipped,
}

/// Reads a repeated integer field, packed or not, into `out`.
fn repeated(v: Value<'_>, out: &mut Vec<u64>) -> Option<()> {
    match v {
        Value::Varint(x) => out.push(x),
        Value::Bytes(b) => {
            let mut c = Cursor { b, pos: 0 };
            while !c.done() {
                out.push(c.varint()?);
            }
        }
        Value::Skipped => {}
    }
    Some(())
}

#[derive(Default)]
struct Location {
    id: u64,
    /// Function ids, innermost (inlined) first.
    functions: Vec<u64>,
}

#[derive(Default)]
struct Raw {
    sample_types: Vec<u64>, // string index of each sample type's name
    samples: Vec<(Vec<u64>, Vec<u64>)>,
    locations: Vec<Location>,
    functions: Vec<(u64, u64)>, // id, name string index
    strings: Vec<String>,
}

fn decode(data: &[u8]) -> Option<Raw> {
    let mut raw = Raw::default();
    let mut c = Cursor { b: data, pos: 0 };
    while !c.done() {
        let (num, v) = c.field()?;
        let Value::Bytes(b) = v else { continue };
        match num {
            1 => {
                let mut m = Cursor { b, pos: 0 };
                while !m.done() {
                    if let (1, Value::Varint(t)) = m.field()? {
                        raw.sample_types.push(t);
                    }
                }
            }
            2 => {
                let (mut locs, mut vals) = (Vec::new(), Vec::new());
                let mut m = Cursor { b, pos: 0 };
                while !m.done() {
                    match m.field()? {
                        (1, v) => repeated(v, &mut locs)?,
                        (2, v) => repeated(v, &mut vals)?,
                        _ => {}
                    }
                }
                raw.samples.push((locs, vals));
            }
            4 => {
                let mut loc = Location::default();
                let mut m = Cursor { b, pos: 0 };
                while !m.done() {
                    match m.field()? {
                        (1, Value::Varint(id)) => loc.id = id,
                        (4, Value::Bytes(line)) => {
                            let mut l = Cursor { b: line, pos: 0 };
                            while !l.done() {
                                if let (1, Value::Varint(f)) = l.field()? {
                                    loc.functions.push(f);
                                }
                            }
                        }
                        _ => {}
                    }
                }
                raw.locations.push(loc);
            }
            5 => {
                let (mut id, mut name) = (0, 0);
                let mut m = Cursor { b, pos: 0 };
                while !m.done() {
                    match m.field()? {
                        (1, Value::Varint(x)) => id = x,
                        (2, Value::Varint(x)) => name = x,
                        _ => {}
                    }
                }
                raw.functions.push((id, name));
            }
            6 => raw.strings.push(String::from_utf8_lossy(b).into_owned()),
            _ => {}
        }
    }
    Some(raw)
}

/// Parses an uncompressed `profile.proto` and returns allocation counts and bytes by stack.
pub fn parse_pprof(data: &[u8]) -> Result<(Folded, Folded), CliError> {
    let raw = decode(data).ok_or_else(|| bad("not a valid pprof (protobuf) file"))?;
    let name_of = |i: u64| raw.strings.get(i as usize).map_or("", String::as_str);
    let types: Vec<&str> = raw.sample_types.iter().map(|&i| name_of(i)).collect();
    let find = |wanted: &[&str]| {
        wanted
            .iter()
            .find_map(|w| types.iter().position(|t| t == w))
    };
    let (Some(ci), Some(bi)) = (find(COUNT_TYPES), find(BYTES_TYPES)) else {
        return Err(bad(format!(
            "it has no allocation sample types (found: {}). Use the `allocs` profile, which \
             has alloc_objects and alloc_space, not a CPU profile",
            if types.is_empty() {
                "none".to_owned()
            } else {
                types.join(", ")
            }
        )));
    };

    let funcs: std::collections::HashMap<u64, u64> = raw.functions.iter().copied().collect();
    let locs: std::collections::HashMap<u64, &Location> =
        raw.locations.iter().map(|l| (l.id, l)).collect();
    let (mut count, mut bytes) = (Folded::new(), Folded::new());
    for (loc_ids, vals) in &raw.samples {
        let (Some(&c), Some(&b)) = (vals.get(ci), vals.get(bi)) else {
            continue;
        };
        // Values are signed in the format; a negative one is meaningless here.
        let (c, b) = (c as i64, b as i64);
        if c <= 0 && b <= 0 {
            continue;
        }
        // Locations are leaf first, and so are the functions inside one location.
        let mut names: Vec<String> = Vec::new();
        for id in loc_ids {
            if let Some(loc) = locs.get(id) {
                for f in &loc.functions {
                    let n = funcs.get(f).map_or("", |&s| name_of(s));
                    names.push(if n.is_empty() {
                        "unknown".to_owned()
                    } else {
                        n.replace([';', ' '], "_")
                    });
                }
            }
        }
        if names.is_empty() {
            continue;
        }
        names.reverse();
        let stack = names.join(";");
        count.add(&stack, c.max(0) as u64);
        bytes.add(&stack, b.max(0) as u64);
    }
    Ok((count, bytes))
}

#[cfg(test)]
pub(crate) mod testing {
    //! A minimal pprof writer for tests.

    fn varint(out: &mut Vec<u8>, mut v: u64) {
        loop {
            let b = (v & 0x7f) as u8;
            v >>= 7;
            if v == 0 {
                out.push(b);
                return;
            }
            out.push(b | 0x80);
        }
    }
    fn field(out: &mut Vec<u8>, num: u64, payload: &[u8]) {
        varint(out, num << 3 | 2);
        varint(out, payload.len() as u64);
        out.extend_from_slice(payload);
    }
    fn int(out: &mut Vec<u8>, num: u64, v: u64) {
        varint(out, num << 3);
        varint(out, v);
    }

    /// Builds a profile. `samples` are (functions leaf first, values per sample type).
    /// Every function gets one location with the same id.
    pub fn profile(
        types: &[&str],
        funcs: &[&str],
        samples: &[(&[u64], &[i64])],
        packed: bool,
    ) -> Vec<u8> {
        let mut strings: Vec<&str> = vec![""];
        strings.extend(types);
        strings.extend(funcs);
        let mut out = Vec::new();
        for i in 0..types.len() {
            let mut vt = Vec::new();
            int(&mut vt, 1, 1 + i as u64);
            int(&mut vt, 2, 0);
            field(&mut out, 1, &vt);
        }
        for (locs, vals) in samples {
            let mut s = Vec::new();
            if packed {
                let mut p = Vec::new();
                locs.iter().for_each(|&l| varint(&mut p, l));
                field(&mut s, 1, &p);
                let mut p = Vec::new();
                vals.iter().for_each(|&v| varint(&mut p, v as u64));
                field(&mut s, 2, &p);
            } else {
                locs.iter().for_each(|&l| int(&mut s, 1, l));
                vals.iter().for_each(|&v| int(&mut s, 2, v as u64));
            }
            field(&mut out, 2, &s);
        }
        for i in 0..funcs.len() as u64 {
            let mut line = Vec::new();
            int(&mut line, 1, i + 1);
            let mut loc = Vec::new();
            int(&mut loc, 1, i + 1);
            field(&mut loc, 4, &line);
            field(&mut out, 4, &loc);
            let mut f = Vec::new();
            int(&mut f, 1, i + 1);
            int(&mut f, 2, 1 + types.len() as u64 + i);
            field(&mut out, 5, &f);
        }
        for s in strings {
            field(&mut out, 6, s.as_bytes());
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::testing::profile;
    use super::*;

    fn get(f: &Folded, stack: &str) -> u64 {
        f.iter().find(|(s, _)| *s == stack).map_or(0, |(_, w)| w)
    }

    const TYPES: &[&str] = &[
        "alloc_objects",
        "alloc_space",
        "inuse_objects",
        "inuse_space",
    ];

    #[test]
    fn folds_stacks_root_first_with_both_encodings() {
        // Location ids equal function ids + 1: 1 = leaf, 2 = mid, 3 = main.main.
        let funcs = ["make_index", "main.build", "main.main"];
        for packed in [true, false] {
            let p = profile(
                TYPES,
                &funcs,
                &[(&[1, 2, 3], &[4, 400, 1, 100]), (&[2, 3], &[1, 50, 0, 0])],
                packed,
            );
            let (c, b) = parse_pprof(&p).unwrap();
            assert_eq!(get(&c, "main.main;main.build;make_index"), 4);
            assert_eq!(get(&b, "main.main;main.build;make_index"), 400);
            assert_eq!(get(&c, "main.main;main.build"), 1);
            assert_eq!(get(&b, "main.main;main.build"), 50);
        }
    }

    #[test]
    fn reads_gzip_and_text_through_parse_any() {
        let p = profile(TYPES, &["f"], &[(&[1], &[2, 64, 0, 0])], true);
        let gz = gzip_stored(&p);
        let (c, b) = parse_any(&gz).unwrap();
        assert_eq!((get(&c, "f"), get(&b, "f")), (2, 64));
        let (c, _) = parse_any(&p).unwrap();
        assert_eq!(get(&c, "f"), 2);
        let (c, b) = parse_any(b"main;f 3 96\n").unwrap();
        assert_eq!((get(&c, "main;f"), get(&b, "main;f")), (3, 96));
    }

    #[test]
    fn rejects_cpu_profiles_and_garbage() {
        let cpu = profile(&["samples", "cpu"], &["f"], &[(&[1], &[1, 10])], true);
        let e = parse_pprof(&cpu).unwrap_err().to_string();
        assert!(
            e.contains("no allocation sample types") && e.contains("samples, cpu"),
            "{e}"
        );
        assert!(parse_pprof(&[0x0a, 0xff, 0xff]).is_err());
        assert!(gunzip(b"\x1f\x8b\x08").is_err());
        assert!(gunzip(&[0u8; 30]).is_err());
    }

    #[test]
    fn unknown_locations_and_negative_values_are_ignored() {
        let p = profile(
            TYPES,
            &["f"],
            &[(&[9], &[1, 1, 0, 0]), (&[1], &[-1, -5, 0, 0])],
            true,
        );
        let (c, _) = parse_pprof(&p).unwrap();
        assert!(c.is_empty());
    }

    #[test]
    fn no_panics_on_truncated_input() {
        let p = profile(TYPES, &["f", "g"], &[(&[1, 2], &[1, 8, 0, 0])], true);
        for n in 0..p.len() {
            let _ = parse_pprof(&p[..n]);
            let _ = parse_any(&p[..n]);
        }
    }

    /// Wraps `data` in a gzip container with a stored (uncompressed) deflate block.
    fn gzip_stored(data: &[u8]) -> Vec<u8> {
        let mut g = vec![0x1f, 0x8b, 8, 0, 0, 0, 0, 0, 0, 3];
        g.push(1); // final block, stored
        g.extend_from_slice(&(data.len() as u16).to_le_bytes());
        g.extend_from_slice(&(!(data.len() as u16)).to_le_bytes());
        g.extend_from_slice(data);
        g.extend_from_slice(&[0; 4]); // crc (not checked)
        g.extend_from_slice(&(data.len() as u32).to_le_bytes());
        g
    }
}

#[cfg(test)]
mod go_fixture_tests {
    use super::*;

    /// Profiles written by `examples/go/main.go` (Go 1.27, `allocs` profile with
    /// `runtime.MemProfileRate = 1`, run in `golang:1-alpine`).
    #[test]
    fn real_go_allocs_profiles_are_read() {
        for (data, n) in [
            (
                &include_bytes!("../tests/fixtures/go-allocs-base.pb.gz")[..],
                10_000,
            ),
            (
                &include_bytes!("../tests/fixtures/go-allocs-head.pb.gz")[..],
                30_000,
            ),
        ] {
            let (count, bytes) = parse_any(data).unwrap();
            let by = |f: &Folded, leaf: &str| -> u64 {
                f.iter()
                    .filter(|(s, _)| s.split(';').any(|fr| fr == leaf))
                    .map(|(_, w)| w)
                    .sum()
            };
            // `buildIndex` makes n slices of 64 bytes; growing the outer slice adds a few more
            // allocations, so the count is only bounded.
            let c = by(&count, "main.buildIndex");
            assert!((n..n + 200).contains(&c), "{c}");
            assert!(by(&bytes, "main.buildIndex") >= n * 64);
        }
    }

    #[test]
    fn stacks_are_root_first_and_end_at_the_allocating_function() {
        let (count, _) =
            parse_any(include_bytes!("../tests/fixtures/go-allocs-head.pb.gz")).unwrap();
        let stack = count
            .iter()
            .map(|(s, _)| s)
            .find(|s| s.ends_with("main.buildIndex"))
            .expect("a stack ending in main.buildIndex");
        assert_eq!(stack, "runtime.main;main.main;main.buildIndex");
    }
}
