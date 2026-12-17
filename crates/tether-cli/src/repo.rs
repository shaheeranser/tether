//! Lightweight git worktree discovery and idempotent `info/exclude` management for `tether-cli`.

use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

use thiserror::Error;

/// Errors returned while inspecting a git worktree or updating `<git-common-dir>/info/exclude`.
#[derive(Debug, Error)]
pub enum RepoError {
    #[error("I/O error: {0}")]
    Io(#[from] io::Error),
    #[error("path is not inside a git repository: {0}")]
    NotAGitRepository(PathBuf),
    #[error("git command failed ({command}): {stderr}")]
    CommandFailed { command: String, stderr: String },
}

/// Minimal git worktree metadata needed by `tether` CLI commands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorktreeContext {
    pub project_id: String,
    pub worktree_root: PathBuf,
    pub git_common_dir: PathBuf,
    pub branch: String,
}

/// Computes the deterministic FNV-1a-128 project ID for a canonical `git_common_dir`.
///
/// Mirrors `tether-daemon`'s project identity derivation so CLI `link` calls target
/// the exact same project row without violating the one-way crate DAG.
pub fn project_id_for_common_dir(git_common_dir: &Path) -> String {
    const OFFSET_BASIS: u128 = 0x6c62_272e_07bb_0142_62b8_2175_6295_c58d;
    const PRIME: u128 = 0x0000_0000_0100_0000_0000_0000_0000_013b;
    let mut hash = OFFSET_BASIS;
    for &byte in git_common_dir.to_string_lossy().as_bytes() {
        hash ^= u128::from(byte);
        hash = hash.wrapping_mul(PRIME);
    }
    format!("proj-{hash:032x}")
}

/// Discovers the enclosing git worktree, canonical common dir, project ID, and active branch.
pub fn discover_worktree(path: &Path) -> Result<WorktreeContext, RepoError> {
    let raw_common = run_git(path, &["rev-parse", "--git-common-dir"])
        .map_err(|_| RepoError::NotAGitRepository(path.to_path_buf()))?;
    let candidate = PathBuf::from(&raw_common);
    let resolved = if candidate.is_absolute() {
        candidate
    } else {
        path.join(candidate)
    };
    let git_common_dir = fs::canonicalize(&resolved).unwrap_or(resolved);

    let raw_top = run_git(path, &["rev-parse", "--show-toplevel"])?;
    let top_path = PathBuf::from(raw_top);
    let worktree_root = fs::canonicalize(&top_path).unwrap_or(top_path);

    let branch = detect_branch(&worktree_root);
    let project_id = project_id_for_common_dir(&git_common_dir);

    Ok(WorktreeContext {
        project_id,
        worktree_root,
        git_common_dir,
        branch,
    })
}

/// Idempotently appends missing `patterns` to `<git_common_dir>/info/exclude`.
///
/// Never creates or modifies tracked `.gitignore` files.
pub fn ensure_info_exclude(git_common_dir: &Path, patterns: &[String]) -> Result<bool, RepoError> {
    let exclude_path = git_common_dir.join("info").join("exclude");
    let existing = match fs::read_to_string(&exclude_path) {
        Ok(text) => text,
        Err(err) if err.kind() == io::ErrorKind::NotFound => String::new(),
        Err(err) => return Err(RepoError::Io(err)),
    };

    let present: BTreeSet<&str> = existing.lines().map(str::trim).collect();
    let missing: Vec<&str> = patterns
        .iter()
        .map(|p| p.trim())
        .filter(|p| !p.is_empty() && !present.contains(p))
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();

    if missing.is_empty() {
        return Ok(false);
    }

    if let Some(parent) = exclude_path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)?;
    }

    let mut updated = existing;
    if !updated.is_empty() && !updated.ends_with('\n') {
        updated.push('\n');
    }
    for pattern in missing {
        updated.push_str(pattern);
        updated.push('\n');
    }
    fs::write(&exclude_path, updated)?;
    Ok(true)
}

fn detect_branch(worktree_root: &Path) -> String {
    if let Ok(branch) = run_git(worktree_root, &["symbolic-ref", "--short", "HEAD"])
        && !branch.is_empty()
    {
        return branch;
    }
    if let Ok(branch) = run_git(worktree_root, &["rev-parse", "--abbrev-ref", "HEAD"])
        && !branch.is_empty()
    {
        return branch;
    }
    "HEAD".to_string()
}

fn run_git(cwd: &Path, args: &[&str]) -> Result<String, RepoError> {
    let output = Command::new("git")
        // Clear inherited git hook env vars so `-C <cwd>` always targets `cwd`.
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE")
        .env_remove("GIT_COMMON_DIR")
        .arg("-C")
        .arg(cwd)
        .args(args)
        .output()?;
    if !output.status.success() {
        return Err(RepoError::CommandFailed {
            command: format!("git {}", args.join(" ")),
            stderr: String::from_utf8_lossy(&output.stderr).trim().to_string(),
        });
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU64, Ordering};

    use super::*;

    static COUNTER: AtomicU64 = AtomicU64::new(0);

    struct TempDir {
        path: PathBuf,
    }

    impl TempDir {
        fn new(prefix: &str) -> io::Result<Self> {
            let seq = COUNTER.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "tether-cli-repo-{prefix}-{}-{seq}",
                std::process::id()
            ));
            fs::create_dir_all(&path)?;
            Ok(Self { path })
        }

        fn path(&self) -> &Path {
            &self.path
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.path);
        }
    }

    #[test]
    fn discover_worktree_and_info_exclude_are_idempotent() -> Result<(), Box<dyn std::error::Error>>
    {
        let dir = TempDir::new("worktree")?;
        let repo = dir.path().join("sample");
        fs::create_dir_all(&repo)?;

        let status = Command::new("git")
            .env_remove("GIT_DIR")
            .env_remove("GIT_WORK_TREE")
            .env_remove("GIT_INDEX_FILE")
            .env_remove("GIT_COMMON_DIR")
            .arg("-C")
            .arg(&repo)
            .args(["init", "-b", "main"])
            .status()?;
        assert!(status.success());

        let ctx = discover_worktree(&repo)?;
        assert_eq!(ctx.branch, "main");
        assert!(ctx.project_id.starts_with("proj-"));

        let patterns = vec![
            ".tether/HEAD.md".to_string(),
            ".agents/rules/tether-head.md".to_string(),
        ];
        assert!(ensure_info_exclude(&ctx.git_common_dir, &patterns)?);
        assert!(!ensure_info_exclude(&ctx.git_common_dir, &patterns)?);
        assert!(!repo.join(".gitignore").exists());
        Ok(())
    }
}
