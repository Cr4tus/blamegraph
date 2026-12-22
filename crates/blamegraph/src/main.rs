//! `blamegraph` command-line entry point.

mod build;
mod callgraph;
mod cli;
mod collect;
mod commands;
mod doctor;
mod elfcheck;
mod error;
mod output;
mod pipeline;
mod refflow;
mod refs;
mod precise;
mod runner;
mod store;
mod svgdiff;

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
