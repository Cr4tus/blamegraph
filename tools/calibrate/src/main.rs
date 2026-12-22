//! Calibration tool: measures blamegraph's false-positive rate and detection power on real
//! runners.
//!
//! * `calibrate probe --runner L --job J --out probe.json`
//! * `calibrate run --blamegraph P --testbed P [--shim P] --runner L --job J --out DIR
//!   [--aa-minutes 12] [--power-minutes 5] [--scales 0.25,1,4] [--effects 0.02,0.05,0.1,0.2] [--lock]`
//! * `calibrate report --input DIR... --json out.json --md out.md`

mod aggregate;
mod binom;
mod markdown;
mod model;
mod probe;
mod run;

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use model::{Probe, Trial};

type Result<T> = std::result::Result<T, String>;

struct Args(Vec<String>);

impl Args {
    fn one(&self, name: &str) -> Option<String> {
        let i = self.0.iter().position(|a| a == name)?;
        self.0.get(i + 1).cloned()
    }
    fn all(&self, name: &str) -> Vec<String> {
        self.0
            .windows(2)
            .filter(|w| w[0] == name)
            .map(|w| w[1].clone())
            .collect()
    }
    fn flag(&self, name: &str) -> bool {
        self.0.iter().any(|a| a == name)
    }
    fn need(&self, name: &str) -> Result<String> {
        self.one(name).ok_or_else(|| format!("missing {name}"))
    }
}

fn floats(text: &str) -> Result<Vec<f64>> {
    text.split(',')
        .map(|p| {
            p.trim()
                .parse::<f64>()
                .map_err(|e| format!("bad number {p:?}: {e}"))
        })
        .collect()
}

fn find_files(dir: &Path, name: &str, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            find_files(&p, name, out);
        } else if p.file_name().is_some_and(|n| n == name) {
            out.push(p);
        }
    }
}

/// Reads every `trials.jsonl` and `probe.json` below the directories. Bad lines are errors.
fn load(dirs: &[String]) -> Result<(Vec<Trial>, Vec<Probe>)> {
    let (mut trials, mut probes) = (Vec::new(), Vec::new());
    for d in dirs {
        let mut files = Vec::new();
        find_files(Path::new(d), "trials.jsonl", &mut files);
        files.sort();
        for f in files {
            let text = std::fs::read_to_string(&f).map_err(|e| format!("{}: {e}", f.display()))?;
            for (i, line) in text
                .lines()
                .enumerate()
                .filter(|(_, l)| !l.trim().is_empty())
            {
                trials.push(
                    serde_json::from_str(line)
                        .map_err(|e| format!("{}:{}: {e}", f.display(), i + 1))?,
                );
            }
        }
        let mut files = Vec::new();
        find_files(Path::new(d), "probe.json", &mut files);
        files.sort();
        for f in files {
            let text = std::fs::read_to_string(&f).map_err(|e| format!("{}: {e}", f.display()))?;
            probes.push(serde_json::from_str(&text).map_err(|e| format!("{}: {e}", f.display()))?);
        }
    }
    Ok((trials, probes))
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

fn real_main(argv: Vec<String>) -> Result<()> {
    let (cmd, rest) = argv
        .split_first()
        .ok_or("usage: calibrate <probe|run|report> ...")?;
    let a = Args(rest.to_vec());
    match cmd.as_str() {
        "probe" => {
            let p = probe::probe(&a.need("--runner")?, &a.need("--job")?, now());
            let text = serde_json::to_string_pretty(&p).map_err(|e| e.to_string())?;
            std::fs::write(a.need("--out")?, text).map_err(|e| e.to_string())
        }
        "run" => {
            let minutes = |name: &str, default: f64| -> Result<Duration> {
                let m = a
                    .one(name)
                    .map_or(Ok(default), |v| v.parse::<f64>().map_err(|e| e.to_string()))?;
                Ok(Duration::from_secs_f64(m * 60.0))
            };
            let s = run::Settings {
                blamegraph: a.need("--blamegraph")?.into(),
                testbed: a.need("--testbed")?.into(),
                shim: a.one("--shim").map(Into::into),
                runner: a.need("--runner")?,
                job: a.need("--job")?,
                out: a.need("--out")?.into(),
                aa_budget: minutes("--aa-minutes", 12.0)?,
                power_budget: minutes("--power-minutes", 5.0)?,
                scales: floats(&a.one("--scales").unwrap_or_else(|| "0.25,1,4".into()))?,
                effects: floats(
                    &a.one("--effects")
                        .unwrap_or_else(|| "0.02,0.05,0.1,0.2".into()),
                )?,
                lock: a.flag("--lock"),
            };
            run::run(&s).map_err(|e| e.to_string())
        }
        "report" => {
            let (trials, probes) = load(&a.all("--input"))?;
            let report = aggregate::aggregate(&trials, &probes);
            if let Some(p) = a.one("--json") {
                let t = serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?;
                std::fs::write(p, t).map_err(|e| e.to_string())?;
            }
            let md = markdown::render(&report);
            match a.one("--md") {
                Some(p) => std::fs::write(p, md).map_err(|e| e.to_string()),
                None => {
                    print!("{md}");
                    Ok(())
                }
            }
        }
        other => Err(format!("unknown command {other:?}")),
    }
}

fn main() {
    if let Err(e) = real_main(std::env::args().skip(1).collect()) {
        eprintln!("calibrate: {e}");
        std::process::exit(2);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_flags() {
        let a = Args(
            ["--x", "1", "--in", "a", "--in", "b", "--lock"]
                .map(String::from)
                .to_vec(),
        );
        assert_eq!(a.one("--x").as_deref(), Some("1"));
        assert_eq!(a.all("--in"), ["a", "b"]);
        assert!(a.flag("--lock"));
        assert!(a.need("--nope").is_err());
    }

    #[test]
    fn parses_float_lists() {
        assert_eq!(floats("0.25, 1,4").unwrap(), [0.25, 1.0, 4.0]);
        assert!(floats("1,x").is_err());
    }

    #[test]
    fn report_reads_artifact_directories_end_to_end() {
        let dir = std::env::temp_dir().join(format!("calibrate-test-{}", std::process::id()));
        let sub = dir.join("nested");
        std::fs::create_dir_all(&sub).unwrap();
        let t = aggregate::tests::trial("r", model::Kind::Aa, "pass");
        std::fs::write(
            sub.join("trials.jsonl"),
            format!("{}\n\n", serde_json::to_string(&t).unwrap()),
        )
        .unwrap();
        let out = dir.join("r.json");
        let md = dir.join("r.md");
        real_main(
            [
                "report",
                "--input",
                dir.to_str().unwrap(),
                "--json",
                out.to_str().unwrap(),
                "--md",
                md.to_str().unwrap(),
            ]
            .map(String::from)
            .to_vec(),
        )
        .unwrap();
        let rep: aggregate::Report =
            serde_json::from_str(&std::fs::read_to_string(&out).unwrap()).unwrap();
        assert_eq!(rep.total_trials, 1);
        assert!(std::fs::read_to_string(&md).unwrap().contains("## r"));
        std::fs::write(sub.join("trials.jsonl"), "not json\n").unwrap();
        assert!(load(&[dir.to_str().unwrap().to_owned()]).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
