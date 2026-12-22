//! Parser for `callgrind.out` files written by `valgrind --tool=callgrind`.
//!
//! Callgrind counts the instructions a program executes, per function, without sampling, so
//! the numbers are the same from run to run except for small environment effects (address
//! layout, environment size). Only what blamegraph needs is read: self cost (instructions
//! executed in the function's own code) and inclusive cost (self plus everything it calls).
//!
//! Format notes (see the Callgrind manual, "Callgrind Format Specification"):
//!
//! * `events: Ir ...` names the cost columns; `positions: line` or `positions: instr line`
//!   says how many position columns precede them on a cost line.
//! * `fn=(id) name` starts a function. The name is only given the first time an id is used;
//!   `cfn=(id)` names the callee of the next `calls=` line, sharing the same id table.
//! * A line following `calls=` holds the inclusive cost of that call. It is not self cost of
//!   the caller.
//! * Position fields may be compressed (`+3`, `-1`, `*`); they are skipped, not decoded.

use std::collections::{BTreeMap, HashMap};

use crate::Error;
use crate::model::InstrProfile;
use crate::perfscript::normalize_symbol;

fn err(line: usize, message: impl Into<String>) -> Error {
    Error::Parse {
        line,
        message: message.into(),
    }
}

/// Resolves `(id) name` and `(id)` references to names.
#[derive(Default)]
struct Names(HashMap<String, String>);

impl Names {
    fn resolve(&mut self, spec: &str, line: usize) -> Result<String, Error> {
        let spec = spec.trim();
        let Some(rest) = spec.strip_prefix('(') else {
            return Ok(spec.to_owned());
        };
        let (id, name) = rest
            .split_once(')')
            .ok_or_else(|| err(line, "unterminated `(id)` in name"))?;
        let name = name.trim();
        if name.is_empty() {
            self.0
                .get(id)
                .cloned()
                .ok_or_else(|| err(line, format!("name id ({id}) used before it was defined")))
        } else {
            self.0.insert(id.to_owned(), name.to_owned());
            Ok(name.to_owned())
        }
    }
}

/// Normalises a function name and drops the `'2` suffix callgrind adds to the members of a
/// recursion cycle.
fn clean(name: &str) -> String {
    let base = match name.rfind('\'') {
        Some(i) if name[i + 1..].chars().all(|c| c.is_ascii_digit()) && i + 1 < name.len() => {
            &name[..i]
        }
        _ => name,
    };
    normalize_symbol(base)
}

/// Parses a `callgrind.out` file into per-function instruction counts.
///
/// Direct recursion is handled (a function's calls to itself are not added to its inclusive
/// cost again); mutual recursion can overstate the inclusive cost of the functions involved.
/// Self cost is exact in both cases.
///
/// # Errors
/// Returns [`Error::Parse`] if the file has no `events:` line with an `Ir` column, a cost
/// line is malformed, or a name id is used before it is defined.
pub fn parse_callgrind(text: &str) -> Result<InstrProfile, Error> {
    let mut positions = 1usize;
    let mut ir_col: Option<usize> = None;
    let mut names = Names::default();
    let mut current: Option<String> = None;
    let mut callee: Option<String> = None;
    let mut in_call = false;
    let mut self_ir: BTreeMap<String, f64> = BTreeMap::new();
    let mut inclusive: BTreeMap<String, f64> = BTreeMap::new();

    for (i, raw) in text.lines().enumerate() {
        let n = i + 1;
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some(v) = line.strip_prefix("events:") {
            ir_col = v.split_whitespace().position(|e| e == "Ir");
            continue;
        }
        if let Some(v) = line.strip_prefix("positions:") {
            positions = v.split_whitespace().count().max(1);
            continue;
        }
        if let Some(v) = line.strip_prefix("fn=") {
            current = Some(clean(&names.resolve(v, n)?));
            in_call = false;
            continue;
        }
        if let Some(v) = line.strip_prefix("cfn=") {
            callee = Some(clean(&names.resolve(v, n)?));
            continue;
        }
        if line.starts_with("calls=") {
            in_call = true;
            continue;
        }
        // Other `key=value` and `key: value` lines (files, objects, totals, jumps) carry no
        // cost we use.
        let first = line.as_bytes()[0];
        if !(first.is_ascii_digit() || matches!(first, b'+' | b'-' | b'*')) {
            continue;
        }
        let col = ir_col.ok_or_else(|| err(n, "cost line before an `events:` line with `Ir`"))?;
        let cost: f64 = line
            .split_whitespace()
            .nth(positions + col)
            .ok_or_else(|| err(n, "cost line has too few columns"))?
            .parse()
            .map_err(|_| err(n, "cost is not a number"))?;
        let Some(f) = current.as_ref() else {
            return Err(err(n, "cost line before any `fn=` line"));
        };
        if in_call {
            in_call = false;
            let target = callee.take();
            if target.as_deref() != Some(f.as_str()) {
                *inclusive.entry(f.clone()).or_insert(0.0) += cost;
            }
        } else {
            *self_ir.entry(f.clone()).or_insert(0.0) += cost;
            *inclusive.entry(f.clone()).or_insert(0.0) += cost;
        }
    }
    if ir_col.is_none() {
        return Err(err(0, "no `events:` line with an `Ir` column"));
    }
    Ok(InstrProfile {
        self_ir,
        inclusive_ir: inclusive,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "\
# callgrind format
version: 1
creator: callgrind-3.19.0
cmd: ./app
positions: line
events: Ir
summary: 1000

ob=(1) /usr/bin/app
fl=(1) app.c
fn=(1) main
10 5
cfn=(2) work
calls=2 20
11 800
12 15

fn=(2) work
20 300
cfn=(2)
calls=3 20
21 100
cfn=(3) leaf
calls=1 30
22 400
";

    #[test]
    fn computes_self_and_inclusive() {
        let p = parse_callgrind(SAMPLE).unwrap();
        assert_eq!(p.self_ir["main"], 20.0);
        assert_eq!(p.self_ir["work"], 300.0);
        // main: 5 + 800 + 15
        assert_eq!(p.inclusive_ir["main"], 820.0);
        // work: self 300, the recursive call (100) is skipped, leaf call 400
        assert_eq!(p.inclusive_ir["work"], 700.0);
    }

    #[test]
    fn name_ids_are_shared_between_fn_and_cfn() {
        let t = "events: Ir\nfn=(1) a\n1 1\ncfn=(2) b\ncalls=1 1\n1 9\nfn=(2)\n1 4\n";
        let p = parse_callgrind(t).unwrap();
        assert_eq!(p.self_ir["b"], 4.0);
        assert_eq!(p.inclusive_ir["a"], 10.0);
    }

    #[test]
    fn handles_instr_positions_and_compression() {
        let t = "positions: instr line\nevents: Ir Dr\nfn=(1) f\n0x10 3 7 1\n+4 +1 5 2\n* * 2 2\n";
        let p = parse_callgrind(t).unwrap();
        assert_eq!(p.self_ir["f"], 14.0);
    }

    #[test]
    fn picks_the_ir_column() {
        let t = "events: Dr Ir\nfn=f\n1 100 7\n";
        assert_eq!(parse_callgrind(t).unwrap().self_ir["f"], 7.0);
    }

    #[test]
    fn strips_rust_hashes_and_merges_duplicate_blocks() {
        let t =
            "events: Ir\nfn=(1) app::run::h0123456789abcdef\n1 5\nfn=(2) other\n1 1\nfn=(1)\n2 6\n";
        let p = parse_callgrind(t).unwrap();
        assert_eq!(p.self_ir["app::run"], 11.0);
    }

    #[test]
    fn drops_cycle_suffixes() {
        let t = "events: Ir\nfn=(1) f'2\n1 5\nfn=(2) g\n1 1\nfn=(1)\n2 6\n";
        let p = parse_callgrind(t).unwrap();
        assert_eq!(p.self_ir["f"], 11.0);
        assert!(!p.self_ir.contains_key("f'2"));
    }

    #[test]
    fn rejects_malformed_input() {
        assert!(parse_callgrind("").is_err());
        assert!(parse_callgrind("fn=f\n1 1\n").is_err());
        assert!(parse_callgrind("events: Cycles\nfn=f\n1 1\n").is_err());
        assert!(parse_callgrind("events: Ir\n1 1\n").is_err());
        assert!(parse_callgrind("events: Ir\nfn=f\n1\n").is_err());
        assert!(parse_callgrind("events: Ir\nfn=f\n1 x\n").is_err());
        assert!(parse_callgrind("events: Ir\nfn=(9)\n").is_err());
        assert!(parse_callgrind("events: Ir\nfn=(9\n").is_err());
    }
}
