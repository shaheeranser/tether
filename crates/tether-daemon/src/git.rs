//! Git worktree inspection, branch-lineage discovery, and idempotent `info/exclude` management.

use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

use tether_core::GitState;
use thiserror::Error;

use crate::atomic::write_atomic;

/// Errors returned while inspecting a git worktree or updating `info/exclude`.
#[derive(Debug, Error)]
pub enum GitError {
    #[error("I/O error: {0}")]
    Io(#[from] io::Error),
    #[error("path is not inside a git worktree: {0}")]
    NotAGitRepository(PathBuf),
    #[error("git command failed ({command}): {stderr}")]
    CommandFailed { command: String, stderr: String },
}

/// Resolved repository identity, branch lineage, and working tree status for a worktree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorktreeInfo {
    pub project_id: String,
    pub repo_name: String,
    pub git_common_dir: PathBuf,
    pub worktree_root: PathBuf,
    pub default_branch: String,
    pub merged_ancestors: Vec<String>,
    pub git_state: GitState,
}

/// Computes a deterministic, collision-resistant project ID from a canonical `git_common_dir`.
pub fn project_id_for_common_dir(git_common_dir: &Path) -> String {
    let bytes = git_common_dir.to_string_lossy();
    let hash = fnv1a_128(bytes.as_bytes());
    format!("proj-{hash:032x}")
}

/// Inspects the git worktree containing `path`, resolving shared repo identity and status.
pub fn inspect_worktree(path: &Path) -> Result<WorktreeInfo, GitError> {
    let raw_common = run_git_checked(path, &["rev-parse", "--git-common-dir"])
        .map_err(|_| GitError::NotAGitRepository(path.to_path_buf()))?;
    let common_candidate = PathBuf::from(&raw_common);
    let resolved_common = if common_candidate.is_absolute() {
        common_candidate
    } else {
        path.join(common_candidate)
    };
    let git_common_dir = fs::canonicalize(&resolved_common).unwrap_or(resolved_common);

    let raw_toplevel = run_git_checked(path, &["rev-parse", "--show-toplevel"])?;
    let toplevel_path = PathBuf::from(raw_toplevel);
    let worktree_root = fs::canonicalize(&toplevel_path).unwrap_or(toplevel_path);

    let repo_name = derive_repo_name(&git_common_dir, &worktree_root);
    let project_id = project_id_for_common_dir(&git_common_dir);

    let branch = detect_current_branch(&worktree_root);
    let head_short_sha = run_git_checked(&worktree_root, &["rev-parse", "--short", "HEAD"])
        .unwrap_or_else(|_| "unborn".to_string());
    let default_branch = detect_default_branch(&worktree_root, &branch);
    let merged_ancestors = detect_merged_ancestors(&worktree_root, &branch);
    let (dirty_files, untracked_files) = detect_porcelain_status(&worktree_root)?;

    Ok(WorktreeInfo {
        project_id,
        repo_name: repo_name.clone(),
        git_common_dir,
        worktree_root,
        default_branch,
        merged_ancestors,
        git_state: GitState {
            repo_name,
            branch,
            head_short_sha,
            dirty_files,
            untracked_files,
        },
    })
}

/// Idempotently ensures all `patterns` are present in `<git_common_dir>/info/exclude`.
///
/// Returns `Ok(true)` if the file was modified, or `Ok(false)` if every pattern was already listed.
/// Never reads or modifies tracked `.gitignore` files.
pub fn ensure_info_exclude(git_common_dir: &Path, patterns: &[&str]) -> Result<bool, GitError> {
    let exclude_path = git_common_dir.join("info").join("exclude");
    let existing = match fs::read_to_string(&exclude_path) {
        Ok(text) => text,
        Err(err) if err.kind() == io::ErrorKind::NotFound => String::new(),
        Err(err) => return Err(GitError::Io(err)),
    };

    let present: BTreeSet<&str> = existing.lines().map(str::trim).collect();
    let missing: Vec<&str> = patterns
        .iter()
        .copied()
        .map(str::trim)
        .filter(|pattern| !pattern.is_empty() && !present.contains(pattern))
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();

    if missing.is_empty() {
        return Ok(false);
    }

    let mut updated = existing;
    if !updated.is_empty() && !updated.ends_with('\n') {
        updated.push('\n');
    }
    for pattern in missing {
        updated.push_str(pattern);
        updated.push('\n');
    }

    write_atomic(&exclude_path, updated.as_bytes())?;
    Ok(true)
}

fn derive_repo_name(git_common_dir: &Path, worktree_root: &Path) -> String {
    if git_common_dir.file_name().and_then(|n| n.to_str()) == Some(".git")
        && let Some(parent_name) = git_common_dir
            .parent()
            .and_then(|p| p.file_name())
            .and_then(|n| n.to_str())
    {
        return parent_name.to_string();
    }
    worktree_root
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("repo")
        .to_string()
}

fn detect_current_branch(worktree_root: &Path) -> String {
    if let Ok(branch) = run_git_checked(worktree_root, &["symbolic-ref", "--short", "HEAD"])
        && !branch.is_empty()
    {
        return branch;
    }
    if let Ok(branch) = run_git_checked(worktree_root, &["rev-parse", "--abbrev-ref", "HEAD"])
        && !branch.is_empty()
    {
        return branch;
    }
    "HEAD".to_string()
}

fn detect_default_branch(worktree_root: &Path, current_branch: &str) -> String {
    if let Ok(origin_head) =
        run_git_checked(worktree_root, &["symbolic-ref", "refs/remotes/origin/HEAD"])
        && let Some(short) = origin_head.strip_prefix("refs/remotes/origin/")
        && !short.is_empty()
    {
        return short.to_string();
    }
    for candidate in ["main", "master"] {
        let ref_name = format!("refs/heads/{candidate}");
        if run_git_checked(
            worktree_root,
            &["show-ref", "--verify", "--quiet", &ref_name],
        )
        .is_ok()
        {
            return candidate.to_string();
        }
    }
    current_branch.to_string()
}

fn detect_merged_ancestors(worktree_root: &Path, current_branch: &str) -> Vec<String> {
    let head_sha = run_git_checked(worktree_root, &["rev-parse", "HEAD"]).ok();
    let Ok(output) = run_git_raw(
        worktree_root,
        &[
            "branch",
            "--merged",
            "HEAD",
            "--format=%(objectname) %(refname:short)",
        ],
    ) else {
        return Vec::new();
    };
    output
        .lines()
        .filter_map(|line| {
            let (sha, name) = line.trim().split_once(' ')?;
            let name = name.trim();
            if name.is_empty() || name == current_branch || name.starts_with('(') {
                return None;
            }
            // Exclude freshly branched sibling worktrees sitting at the exact same commit as HEAD.
            if head_sha.as_deref() == Some(sha.trim()) {
                return None;
            }
            Some(name.to_string())
        })
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect()
}

fn detect_porcelain_status(worktree_root: &Path) -> Result<(Vec<String>, Vec<String>), GitError> {
    let output = git_command(worktree_root)
        .args(["status", "--porcelain=v1", "-z"])
        .output()?;
    if !output.status.success() {
        return Err(GitError::CommandFailed {
            command: "git status --porcelain=v1 -z".to_string(),
            stderr: String::from_utf8_lossy(&output.stderr).trim().to_string(),
        });
    }

    let mut dirty = BTreeSet::new();
    let mut untracked = BTreeSet::new();
    let mut entries = output.stdout.split(|byte| *byte == 0);

    while let Some(raw_entry) = entries.next() {
        if raw_entry.len() < 4 {
            continue;
        }
        let status_x = raw_entry[0];
        let status_y = raw_entry[1];
        let path_bytes = &raw_entry[3..];
        let path = String::from_utf8_lossy(path_bytes).into_owned();

        // Renames/copies in `-z` mode emit a second NUL-terminated original path entry.
        if matches!(status_x, b'R' | b'C') || matches!(status_y, b'R' | b'C') {
            let _ = entries.next();
        }

        if status_x == b'?' && status_y == b'?' {
            untracked.insert(path);
        } else if status_x != b'!' {
            dirty.insert(path);
        }
    }

    Ok((dirty.into_iter().collect(), untracked.into_iter().collect()))
}

fn run_git_checked(cwd: &Path, args: &[&str]) -> Result<String, GitError> {
    Ok(run_git_raw(cwd, args)?.trim().to_string())
}

fn git_command(cwd: &Path) -> Command {
    let mut cmd = Command::new("git");
    // Clear inherited git hook environment variables so `-C <cwd>` always targets `cwd`.
    cmd.env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE")
        .env_remove("GIT_COMMON_DIR")
        .arg("-C")
        .arg(cwd);
    cmd
}

fn run_git_raw(cwd: &Path, args: &[&str]) -> Result<String, GitError> {
    let output = git_command(cwd).args(args).output()?;
    if !output.status.success() {
        return Err(GitError::CommandFailed {
            command: format!("git {}", args.join(" ")),
            stderr: String::from_utf8_lossy(&output.stderr).trim().to_string(),
        });
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

fn fnv1a_128(data: &[u8]) -> u128 {
    const OFFSET_BASIS: u128 = 0x6c62_272e_07bb_0142_62b8_2175_6295_c58d;
    const PRIME: u128 = 0x0000_0000_0100_0000_0000_0000_0000_013b;
    let mut hash = OFFSET_BASIS;
    for &byte in data {
        hash ^= u128::from(byte);
        hash = hash.wrapping_mul(PRIME);
    }
    hash
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU64, Ordering};

    use super::*;

    static TEST_COUNTER: AtomicU64 = AtomicU64::new(0);

    struct TempDir {
        path: PathBuf,
    }

    impl TempDir {
        fn new(prefix: &str) -> io::Result<Self> {
            let seq = TEST_COUNTER.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "tether-daemon-git-{prefix}-{}-{seq}",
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

    fn git(cwd: &Path, args: &[&str]) -> Result<(), Box<dyn std::error::Error>> {
        let output = git_command(cwd)
            .env("GIT_AUTHOR_NAME", "Tether Test")
            .env("GIT_AUTHOR_EMAIL", "test@example.com")
            .env("GIT_COMMITTER_NAME", "Tether Test")
            .env("GIT_COMMITTER_EMAIL", "test@example.com")
            .args(args)
            .output()?;
        if !output.status.success() {
            return Err(format!(
                "git {:?} failed: {}",
                args,
                String::from_utf8_lossy(&output.stderr)
            )
            .into());
        }
        Ok(())
    }

    #[test]
    fn inspect_worktree_resolves_shared_common_dir_merged_ancestors_and_status()
    -> Result<(), Box<dyn std::error::Error>> {
        let dir = TempDir::new("worktree")?;
        let main_wt = dir.path().join("repo-main");
        let sibling_wt = dir.path().join("repo-sibling");
        fs::create_dir_all(&main_wt)?;

        git(&main_wt, &["init", "-b", "main"])?;
        fs::write(main_wt.join("README.md"), "hello\n")?;
        git(&main_wt, &["add", "README.md"])?;
        git(&main_wt, &["commit", "-m", "init"])?;

        // Create and merge a feature branch into main.
        git(&main_wt, &["checkout", "-b", "feat/merged"])?;
        fs::write(main_wt.join("merged.txt"), "done\n")?;
        git(&main_wt, &["add", "merged.txt"])?;
        git(&main_wt, &["commit", "-m", "merged feature"])?;
        git(&main_wt, &["checkout", "main"])?;
        git(
            &main_wt,
            &["merge", "--no-ff", "feat/merged", "-m", "merge"],
        )?;

        // Create an unmerged sibling worktree on a separate branch.
        git(
            &main_wt,
            &[
                "worktree",
                "add",
                "-b",
                "feat/sibling",
                sibling_wt.to_str().ok_or("non-utf8 path")?,
            ],
        )?;
        fs::write(sibling_wt.join("sibling.txt"), "wip\n")?;
        git(&sibling_wt, &["add", "sibling.txt"])?;
        git(&sibling_wt, &["commit", "-m", "sibling commit"])?;

        // Dirty tracked file + untracked file in main worktree.
        fs::write(main_wt.join("README.md"), "modified\n")?;
        fs::write(main_wt.join("scratch.tmp"), "untracked\n")?;

        let main_info = inspect_worktree(&main_wt)?;
        let sibling_info = inspect_worktree(&sibling_wt)?;

        assert_eq!(main_info.git_common_dir, sibling_info.git_common_dir);
        assert_eq!(main_info.project_id, sibling_info.project_id);
        assert_eq!(main_info.repo_name, "repo-main");
        assert_eq!(sibling_info.repo_name, "repo-main");
        assert_eq!(main_info.default_branch, "main");
        assert_eq!(main_info.git_state.branch, "main");
        assert_eq!(sibling_info.git_state.branch, "feat/sibling");
        assert_eq!(main_info.merged_ancestors, vec!["feat/merged"]);
        assert!(
            !main_info
                .merged_ancestors
                .contains(&"feat/sibling".to_string())
        );
        assert_eq!(main_info.git_state.dirty_files, vec!["README.md"]);
        assert_eq!(main_info.git_state.untracked_files, vec!["scratch.tmp"]);
        Ok(())
    }

    #[test]
    fn ensure_info_exclude_is_idempotent_and_hides_tether_head_without_touching_gitignore()
    -> Result<(), Box<dyn std::error::Error>> {
        let dir = TempDir::new("exclude")?;
        let repo = dir.path().join("repo");
        fs::create_dir_all(&repo)?;
        git(&repo, &["init", "-b", "main"])?;

        let info = inspect_worktree(&repo)?;
        let patterns = [".tether/HEAD.md", ".agents/rules/tether-head.md"];

        assert!(ensure_info_exclude(&info.git_common_dir, &patterns)?);
        assert!(!ensure_info_exclude(&info.git_common_dir, &patterns)?);
        assert!(!repo.join(".gitignore").exists());

        fs::create_dir_all(repo.join(".tether"))?;
        fs::write(repo.join(".tether/HEAD.md"), "# Tether\n")?;

        let refreshed = inspect_worktree(&repo)?;
        assert!(refreshed.git_state.untracked_files.is_empty());
        assert!(refreshed.git_state.dirty_files.is_empty());
        Ok(())
    }
}
