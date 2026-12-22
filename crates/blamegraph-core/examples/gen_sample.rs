//! Writes a synthetic result directory (no `perf` needed), used for the README sample and
//! for trying `blamegraph compare` and `blamegraph report` on any machine.
//!
//! `cargo run -p blamegraph-core --example gen_sample -- examples/sample-result`

use std::fs;
use std::path::Path;

use blamegraph_core::testing::{rng, synthetic_run};

const BASE: [(&str, f64); 5] = [
    ("main;app::load_config", 0.4),
    ("main;app::parse", 1.0),
    ("main;app::hot_loop", 2.0),
    ("main;app::hot_loop;app::checksum", 1.0),
    ("main;app::write_output", 0.5),
];

fn write(dir: &Path, seed: u64, hot_loop_secs: f64) -> std::io::Result<()> {
    let stacks: Vec<(&str, f64)> = BASE
        .iter()
        .map(|&(s, v)| {
            if s == "main;app::hot_loop" {
                (s, hot_loop_secs)
            } else {
                (s, v)
            }
        })
        .collect();
    let mut r = rng(seed);
    for i in 1..=10 {
        let run = synthetic_run(&mut r, &stacks, 999.0, 0.03, 0.02);
        let d = dir.join(format!("run-{i:04}"));
        fs::create_dir_all(&d)?;
        fs::write(
            d.join("run.json"),
            format!("{{\"wall_secs\":{},\"sample_hz\":999.0}}", run.wall_secs),
        )?;
        fs::write(
            d.join("cpu.folded"),
            run.cpu.map(|c| c.to_text()).unwrap_or_default(),
        )?;
    }
    Ok(())
}

fn main() -> std::io::Result<()> {
    let out = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "sample-result".into());
    let out = Path::new(&out);
    write(&out.join("base"), 1, 2.0)?;
    write(&out.join("head"), 2, 2.9)?;
    Ok(())
}
