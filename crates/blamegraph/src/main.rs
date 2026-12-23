//! `blamegraph` command-line entry point.

mod alloc_run;
mod alloc_support;
mod build;
mod callgraph;
mod cli;
mod collect;
mod commands;
mod doctor;
mod elf;
mod elfcheck;
mod error;
mod output;
mod pipeline;
mod pprof;
mod precise;
mod privdir;
mod refflow;
mod refs;
mod runner;
mod store;
mod svgdiff;
mod symbolize;

use clap::Parser;

fn main() {
    let cli = cli::Cli::parse();
    match commands::dispatch(cli.command, cli.json, &collect::PerfCollector::default()) {
        Ok(code) => std::process::exit(code),
        Err(e) => {
            eprintln!("blamegraph: error: {e}");
            std::process::exit(e.exit_code());
        }
    }
}
