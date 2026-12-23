//! Statistics, data model and report rendering for `blamegraph`.
//!
//! This crate does no I/O and no profiling. It turns per-run observations of a base and a
//! head version into a [`Verdict`](analyze::Verdict): which functions genuinely regressed,
//! which merely fluctuated, and whether the data are too noisy to say.

#![deny(missing_docs)]

pub mod analyze;
pub mod attribute;
pub mod callgrind;
pub mod changes;
pub mod config;
pub mod folded;
pub mod model;
pub mod perfscript;
pub mod report;
pub mod stacks;
pub mod stats;
pub mod testing;

/// Errors from parsing and validating input.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// Malformed text input.
    #[error("parse error on line {line}: {message}")]
    Parse {
        /// 1-based line number.
        line: usize,
        /// What was wrong.
        message: String,
    },
    /// Invalid configuration.
    #[error("invalid configuration: {0}")]
    Config(String),
}
