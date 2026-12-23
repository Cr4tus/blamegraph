//! Scratch directories that only the current user can enter.
//!
//! The system temporary directory is shared on many machines. A name that others can guess, and
//! a directory made with `create_dir_all`, would let another user plant a symbolic link or a
//! directory of their own before blamegraph writes profiles there. The directory is created
//! with `create_dir`, which fails if the name exists (it does not follow a link at the end),
//! and with mode 0700.

use std::path::PathBuf;

use crate::error::{CliError, io_error};

/// Creates a new empty directory `<tmp>/<prefix>-<pid>-<nanos>-<n>`, retrying other names if
/// one is taken.
pub fn create(prefix: &str) -> Result<PathBuf, CliError> {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static N: AtomicUsize = AtomicUsize::new(0);
    let base = std::env::temp_dir();
    let mut last = None;
    for _ in 0..64 {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let dir = base.join(format!(
            "{prefix}-{}-{nanos}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        match make(&dir) {
            Ok(()) => return Ok(dir),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => last = Some((dir, e)),
            Err(e) => return Err(io_error("create", &dir, &e)),
        }
    }
    let (dir, e) = last.expect("the loop ran at least once");
    Err(io_error("create", &dir, &e))
}

fn make(dir: &std::path::Path) -> std::io::Result<()> {
    let mut b = std::fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt as _;
        b.mode(0o700);
    }
    b.create(dir)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn creates_distinct_private_directories() {
        let a = create("blamegraph-test").unwrap();
        let b = create("blamegraph-test").unwrap();
        assert_ne!(a, b);
        assert!(a.is_dir() && b.is_dir());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = std::fs::metadata(&a).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o700);
        }
        let _ = std::fs::remove_dir(&a);
        let _ = std::fs::remove_dir(&b);
    }

    #[cfg(unix)]
    #[test]
    fn a_name_that_is_already_a_symlink_is_never_followed() {
        let target = create("blamegraph-test").unwrap();
        let link = std::env::temp_dir().join("blamegraph-test-link");
        let _ = std::fs::remove_file(&link);
        std::os::unix::fs::symlink(&target, &link).unwrap();
        assert!(make(&link).is_err());
        let _ = std::fs::remove_file(&link);
        let _ = std::fs::remove_dir(&target);
    }
}
