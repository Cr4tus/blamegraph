//! Git revisions and temporary worktrees.
//!
//! Every ref is checked out into its own `git worktree` under the system temp directory, so the
//! user's working tree is never touched. The worktrees are removed when [`Worktrees`] is
//! dropped, and also when the process is interrupted (see [`install_interrupt_handler`]).

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Mutex, Once, PoisonError};

use crate::error::{CliError, io_error};

/// Runs `git -C repo args...` and returns trimmed stdout, or the trimmed stderr on failure.
fn git(repo: &Path, args: &[&str]) -> Result<String, String> {
    let out = Command::new("git")
        .arg("-C")
        .arg(repo)
        .args(args)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("cannot run git: {e}"))?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_owned())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_owned())
    }
}

/// A git repository, found from the current directory.
#[derive(Debug, Clone)]
pub struct Repo {
    /// Top-level directory of the working tree.
    pub root: PathBuf,
}

impl Repo {
    /// Finds the repository that contains `start`.
    pub fn discover(start: &Path) -> Result<Self, CliError> {
        match git(start, &["rev-parse", "--show-toplevel"]) {
            Ok(root) if !root.is_empty() => Ok(Self {
                root: PathBuf::from(root),
            }),
            Ok(_) => Err(not_a_repo(start, "git printed no path")),
            Err(e) => Err(not_a_repo(start, &e)),
        }
    }

    /// Whether the repository is a shallow clone.
    pub fn is_shallow(&self) -> bool {
        git(&self.root, &["rev-parse", "--is-shallow-repository"]).is_ok_and(|s| s == "true")
    }

    /// Resolves a branch, tag or revision to a full commit hash.
    ///
    /// # Errors
    /// A [`CliError::Usage`] that says how to fetch the missing history.
    pub fn resolve(&self, rev: &str) -> Result<String, CliError> {
        if rev.trim().is_empty() || rev.starts_with('-') {
            return Err(CliError::Usage(format!(
                "`{rev}` is not a valid git revision"
            )));
        }
        let spec = format!("{rev}^{{commit}}");
        match git(&self.root, &["rev-parse", "--verify", "--quiet", &spec]) {
            Ok(sha) if !sha.is_empty() => Ok(sha),
            _ if self.is_shallow() => Err(CliError::Usage(format!(
                "cannot find `{rev}`: this repository is a shallow clone, so older commits are \
                 missing. Fetch the full history: in GitHub Actions set `fetch-depth: 0` on \
                 actions/checkout; elsewhere run `git fetch --unshallow`, or fetch the ref \
                 with `git fetch --depth=1 origin {rev}`."
            ))),
            _ => Err(CliError::Usage(format!(
                "cannot resolve `{rev}` to a commit. If it is a remote branch, fetch it first, \
                 for example `git fetch origin {rev}`."
            ))),
        }
    }
}

fn not_a_repo(start: &Path, why: &str) -> CliError {
    CliError::Usage(format!(
        "{} is not inside a git repository ({why}); building refs needs one. \
         Run blamegraph from the repository, or use --base/--head with commands.",
        start.display()
    ))
}

/// Roots of the live worktree sets: (repository, temp root).
static ACTIVE: Mutex<Vec<(PathBuf, PathBuf)>> = Mutex::new(Vec::new());
/// Process group of the build that is running now, 0 if none.
static BUILD_GROUP: AtomicU32 = AtomicU32::new(0);

/// Records the process group of the running build so an interrupt can kill it.
pub fn set_build_group(pid: u32) {
    BUILD_GROUP.store(pid, Ordering::SeqCst);
}

/// Kills a whole process group (the build and everything it started).
pub fn kill_group(pid: u32) {
    if pid != 0 {
        let _ = Command::new("kill")
            .args(["-KILL", "--", &format!("-{pid}")])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
}

/// Removes everything this process created. Called from the interrupt handler.
pub fn cleanup_all() {
    kill_group(BUILD_GROUP.swap(0, Ordering::SeqCst));
    let list: Vec<_> = ACTIVE
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .drain(..)
        .collect();
    for (repo, root) in list {
        remove_root(&repo, &root);
    }
}

/// Makes Ctrl-C and SIGTERM remove the worktrees and exit with status 130.
pub fn install_interrupt_handler() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        // Failing to install only loses the cleanup on interrupt; the normal path still works.
        let _ = ctrlc::set_handler(|| {
            cleanup_all();
            eprintln!("blamegraph: interrupted, temporary worktrees removed");
            std::process::exit(130);
        });
    });
}

fn remove_root(repo: &Path, root: &Path) {
    if let Ok(entries) = std::fs::read_dir(root) {
        for e in entries.flatten() {
            let p = e.path();
            if p.is_dir() {
                let _ = git(
                    repo,
                    &["worktree", "remove", "--force", &p.to_string_lossy()],
                );
            }
        }
    }
    let _ = std::fs::remove_dir_all(root);
    let _ = git(repo, &["worktree", "prune"]);
}

/// A set of detached worktrees in one temporary directory. Dropping it removes them.
#[derive(Debug)]
pub struct Worktrees {
    repo: PathBuf,
    root: PathBuf,
}

impl Worktrees {
    /// Creates the temporary directory.
    pub fn create(repo: &Repo) -> Result<Self, CliError> {
        install_interrupt_handler();
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let root =
            std::env::temp_dir().join(format!("blamegraph-wt-{}-{nanos}", std::process::id()));
        std::fs::create_dir_all(&root).map_err(|e| io_error("create", &root, &e))?;
        let root = std::fs::canonicalize(&root).unwrap_or(root);
        ACTIVE
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push((repo.root.clone(), root.clone()));
        Ok(Self {
            repo: repo.root.clone(),
            root,
        })
    }

    /// The temporary directory that holds the worktrees and other scratch files.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Checks out `sha` (detached) into `<root>/<name>` and returns that path.
    pub fn add(&self, name: &str, sha: &str) -> Result<PathBuf, CliError> {
        let dir = self.root.join(name);
        git(
            &self.repo,
            &[
                "worktree",
                "add",
                "--detach",
                "--quiet",
                &dir.to_string_lossy(),
                sha,
            ],
        )
        .map_err(|e| {
            CliError::Env(format!(
                "cannot check out {sha} into a temporary worktree: {e}"
            ))
        })?;
        Ok(dir)
    }
}

impl Drop for Worktrees {
    fn drop(&mut self) {
        ACTIVE
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .retain(|(_, r)| r != &self.root);
        remove_root(&self.repo, &self.root);
    }
}

#[cfg(test)]
pub(crate) mod testrepo {
    use std::path::Path;
    use std::process::Command;

    /// Runs git in `dir` with a fixed identity; panics on failure.
    pub fn git(dir: &Path, args: &[&str]) -> String {
        let out = Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(["-c", "user.name=t", "-c", "user.email=t@example.invalid"])
            .args([
                "-c",
                "commit.gpgsign=false",
                "-c",
                "protocol.file.allow=always",
            ])
            .args(args)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).trim().to_owned()
    }

    /// A repository with `n` commits; commit `i` writes `file.txt` containing `i`.
    pub fn repo_with_commits(n: usize) -> tempfile::TempDir {
        let t = tempfile::tempdir().unwrap();
        git(t.path(), &["init", "-q", "-b", "main"]);
        for i in 1..=n {
            std::fs::write(t.path().join("file.txt"), format!("{i}\n")).unwrap();
            git(t.path(), &["add", "file.txt"]);
            git(t.path(), &["commit", "-q", "-m", &format!("c{i}")]);
        }
        t
    }
}

#[cfg(test)]
mod tests {
    use super::testrepo::{git as tgit, repo_with_commits};
    use super::*;

    #[test]
    fn discovers_and_resolves() {
        let t = repo_with_commits(2);
        let sub = t.path().join("sub");
        std::fs::create_dir(&sub).unwrap();
        let repo = Repo::discover(&sub).unwrap();
        let head = repo.resolve("HEAD").unwrap();
        assert_eq!(head, tgit(t.path(), &["rev-parse", "HEAD"]));
        assert_ne!(repo.resolve("HEAD~1").unwrap(), head);
        assert_eq!(repo.resolve("main").unwrap(), head);
        assert!(!repo.is_shallow());
    }

    #[test]
    fn not_a_repository_message_is_a_usage_error() {
        let err = not_a_repo(Path::new("/x"), "why");
        assert_eq!(err.exit_code(), 2);
        assert!(err.to_string().contains("not inside a git repository"));
    }

    #[test]
    fn unknown_and_hostile_revisions_are_rejected() {
        let t = repo_with_commits(1);
        let repo = Repo::discover(t.path()).unwrap();
        let e = repo.resolve("origin/nope").unwrap_err();
        assert_eq!(e.exit_code(), 2);
        assert!(
            e.to_string().contains("git fetch origin origin/nope"),
            "{e}"
        );
        assert!(repo.resolve("--output=/tmp/x").is_err());
        assert!(repo.resolve("").is_err());
    }

    #[test]
    fn shallow_clone_error_mentions_fetch_depth() {
        let t = repo_with_commits(3);
        let clone = tempfile::tempdir().unwrap();
        let url = format!("file://{}", t.path().display());
        tgit(clone.path(), &["clone", "-q", "--depth=1", &url, "c"]);
        let repo = Repo::discover(&clone.path().join("c")).unwrap();
        assert!(repo.is_shallow());
        let e = repo.resolve("HEAD~2").unwrap_err().to_string();
        assert!(e.contains("fetch-depth: 0"), "{e}");
        assert!(e.contains("shallow"), "{e}");
        assert!(repo.resolve("HEAD").is_ok());
    }

    #[test]
    fn worktree_lifecycle_leaves_the_working_tree_alone() {
        let t = repo_with_commits(2);
        std::fs::write(t.path().join("untracked.txt"), "keep").unwrap();
        std::fs::write(t.path().join("file.txt"), "dirty\n").unwrap();
        let repo = Repo::discover(t.path()).unwrap();
        let first = repo.resolve("HEAD~1").unwrap();
        let root;
        {
            let wt = Worktrees::create(&repo).unwrap();
            root = wt.root().to_path_buf();
            let p = wt.add("base", &first).unwrap();
            assert_eq!(std::fs::read_to_string(p.join("file.txt")).unwrap(), "1\n");
            assert!(tgit(t.path(), &["worktree", "list"]).contains("base"));
        }
        assert!(!root.exists(), "temp root must be removed");
        assert!(!tgit(t.path(), &["worktree", "list"]).contains("base"));
        assert_eq!(
            std::fs::read_to_string(t.path().join("file.txt")).unwrap(),
            "dirty\n"
        );
        assert_eq!(
            std::fs::read_to_string(t.path().join("untracked.txt")).unwrap(),
            "keep"
        );
    }

    #[test]
    fn remove_root_is_idempotent() {
        let t = repo_with_commits(1);
        let repo = Repo::discover(t.path()).unwrap();
        let sha = repo.resolve("HEAD").unwrap();
        let wt = Worktrees::create(&repo).unwrap();
        let root = wt.root().to_path_buf();
        wt.add("head", &sha).unwrap();
        remove_root(&repo.root, &root);
        assert!(!root.exists());
        assert!(!tgit(t.path(), &["worktree", "list"]).contains("head"));
        drop(wt); // dropping after the directory is gone must be harmless
    }

    #[test]
    fn adding_a_bad_commit_fails_cleanly() {
        let t = repo_with_commits(1);
        let repo = Repo::discover(t.path()).unwrap();
        let wt = Worktrees::create(&repo).unwrap();
        let e = wt.add("x", &"0".repeat(40)).unwrap_err();
        assert_eq!(e.exit_code(), 3);
    }
}
