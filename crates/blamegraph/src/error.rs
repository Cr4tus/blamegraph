//! Error type and the stable exit codes.

use std::path::Path;

/// Exit code: no regression.
pub const EXIT_PASS: i32 = 0;
/// Exit code: confirmed regression.
pub const EXIT_REGRESSION: i32 = 1;
/// Exit code: usage or configuration error.
pub const EXIT_USAGE: i32 = 2;
/// Exit code: environment error (perf missing, no permission, empty profile).
pub const EXIT_ENV: i32 = 3;
/// Exit code: data too noisy or too short to decide.
pub const EXIT_INCONCLUSIVE: i32 = 4;

/// An error that ends the program with a specific exit code.
#[derive(Debug, thiserror::Error)]
pub enum CliError {
    /// Wrong arguments, bad config, missing input files.
    #[error("{0}")]
    Usage(String),
    /// The machine cannot do what was asked.
    #[error("{0}")]
    Env(String),
}

impl CliError {
    /// Process exit code for this error.
    pub fn exit_code(&self) -> i32 {
        match self {
            Self::Usage(_) => EXIT_USAGE,
            Self::Env(_) => EXIT_ENV,
        }
    }
}

/// Process exit code for a verdict status.
pub fn status_exit(s: blamegraph_core::analyze::Status) -> i32 {
    use blamegraph_core::analyze::Status;
    match s {
        Status::Pass => EXIT_PASS,
        Status::Regression => EXIT_REGRESSION,
        Status::Inconclusive => EXIT_INCONCLUSIVE,
    }
}

/// Wraps an I/O error with the path it concerns.
pub fn io_error(action: &str, path: &Path, e: &std::io::Error) -> CliError {
    CliError::Env(format!("cannot {action} {}: {e}", path.display()))
}

impl From<blamegraph_core::Error> for CliError {
    fn from(e: blamegraph_core::Error) -> Self {
        Self::Usage(e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exit_codes_are_stable() {
        assert_eq!(CliError::Usage("x".into()).exit_code(), 2);
        assert_eq!(CliError::Env("x".into()).exit_code(), 3);
        assert_eq!(
            [
                EXIT_PASS,
                EXIT_REGRESSION,
                EXIT_USAGE,
                EXIT_ENV,
                EXIT_INCONCLUSIVE
            ],
            [0, 1, 2, 3, 4]
        );
    }

    #[test]
    fn status_codes_match_core() {
        use blamegraph_core::analyze::Status;
        for s in [Status::Pass, Status::Regression, Status::Inconclusive] {
            assert_eq!(status_exit(s), s.exit_code());
        }
    }

    #[test]
    fn core_errors_are_usage_errors() {
        let e: CliError = blamegraph_core::Error::Config("bad".into()).into();
        assert_eq!(e.exit_code(), 2);
    }
}
