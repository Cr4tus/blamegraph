#![allow(dead_code)]

use std::fs;
use std::path::{Path, PathBuf};

use blamegraph_core::testing::{rng, synthetic_run};

pub const BASE: [(&str, f64); 4] = [
    ("main;parse", 1.0),
    ("main;hot_loop", 2.0),
    ("main;hot_loop;checksum", 1.0),
    ("main;io", 0.5),
];

pub const HEAD_SLOW: [(&str, f64); 4] = [
    ("main;parse", 1.0),
    ("main;hot_loop", 2.8),
    ("main;hot_loop;checksum", 1.0),
    ("main;io", 0.5),
];

/// Writes `n` synthetic runs into `dir/run-NNNN`.
pub fn write_group(dir: &Path, seed: u64, n: usize, stacks: &[(&str, f64)]) {
    let mut r = rng(seed);
    for i in 1..=n {
        let run = synthetic_run(&mut r, stacks, 1000.0, 0.03, 0.02);
        let d = dir.join(format!("run-{i:04}"));
        fs::create_dir_all(&d).unwrap();
        fs::write(
            d.join("run.json"),
            format!("{{\"wall_secs\":{},\"sample_hz\":1000.0}}", run.wall_secs),
        )
        .unwrap();
        fs::write(d.join("cpu.folded"), run.cpu.unwrap().to_text()).unwrap();
    }
}

/// A fake `perf` executable for tests that cannot use the real one.
///
/// `perf record ... -o FILE -- CMD...` runs CMD with stdout redirected to FILE and
/// `perf script -i FILE` prints FILE. A test program can therefore "emit" any perf-script
/// text. `FAKE_PERF_MODE=paranoid` simulates a permission error.
pub fn fake_perf_dir(root: &Path) -> PathBuf {
    let bin = root.join("fakebin");
    fs::create_dir_all(&bin).unwrap();
    let script = r#"#!/bin/sh
if [ "$FAKE_PERF_MODE" = "paranoid" ]; then
  echo "Error: Access to performance monitoring and observability operations is limited. perf_event_paranoid setting is 2" >&2
  exit 255
fi
sub="$1"; shift
case "$sub" in
  record)
    out=""
    while [ $# -gt 0 ]; do
      case "$1" in
        -o) out="$2"; shift 2 ;;
        --) shift; break ;;
        *) shift ;;
      esac
    done
    "$@" > "$out"
    ;;
  script)
    while [ $# -gt 0 ]; do
      case "$1" in
        -i) cat "$2"; shift 2 ;;
        *) shift ;;
      esac
    done
    ;;
esac
"#;
    let p = bin.join("perf");
    fs::write(&p, script).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&p, fs::Permissions::from_mode(0o755)).unwrap();
    }
    bin
}

/// `perf script` text with `count` samples for each `(stack root-first, count)`.
pub fn script_text(stacks: &[(&str, u32)]) -> String {
    let mut s = String::new();
    for (stack, count) in stacks {
        let frames: Vec<&str> = stack.split(';').rev().collect();
        for _ in 0..*count {
            s.push_str("app 1 1.0: 1000 cpu-clock:\n");
            for f in &frames {
                s.push_str(&format!("\t 55d0 {f}+0x1 (/usr/bin/app)\n"));
            }
            s.push('\n');
        }
    }
    s
}
