//! `tether status` command handler reporting daemon health, counts, branch, and detected adapters.

use std::fmt::Write as _;
use std::path::Path;

use tether_core::StatusResult;

use crate::adapters::{AdapterRegistry, CapabilityTier};
use crate::client::DaemonClient;
use crate::commands::CommandError;
use crate::repo::discover_worktree;

/// Snapshot of a detected harness adapter for status reporting.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DetectedAdapter {
    pub surface_id: &'static str,
    pub display_name: &'static str,
    pub tier: CapabilityTier,
}

/// Structured report produced by `tether status`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatusReport {
    pub daemon: Option<StatusResult>,
    pub socket_path: String,
    pub branch: Option<String>,
    pub project_id: Option<String>,
    pub detected_adapters: Vec<DetectedAdapter>,
}

/// Queries `tetherd` over UDS and inspects the local worktree and detected harness adapters.
pub fn run_status(
    client: &DaemonClient,
    cwd: &Path,
    home: Option<&Path>,
) -> Result<StatusReport, CommandError> {
    let daemon = match client.status() {
        Ok(status) => Some(status),
        Err(err) if err.is_daemon_unavailable() => None,
        Err(err) => return Err(CommandError::Client(err)),
    };

    let worktree = discover_worktree(cwd).ok();
    let repo_root = worktree
        .as_ref()
        .map_or(cwd, |ctx| ctx.worktree_root.as_path());

    let registry = AdapterRegistry::with_defaults();
    let detected_adapters = registry
        .detect(repo_root, home)
        .into_iter()
        .map(|adapter| DetectedAdapter {
            surface_id: adapter.surface_id,
            display_name: adapter.display_name,
            tier: adapter.tier,
        })
        .collect();

    Ok(StatusReport {
        daemon,
        socket_path: client.socket_path().to_string_lossy().into_owned(),
        branch: worktree.as_ref().map(|ctx| ctx.branch.clone()),
        project_id: worktree.as_ref().map(|ctx| ctx.project_id.clone()),
        detected_adapters,
    })
}

/// Renders a human-readable summary of [`StatusReport`] for `stdout`.
pub fn render_status(report: &StatusReport) -> String {
    let mut out = String::new();
    match &report.daemon {
        Some(daemon) => {
            let _ = writeln!(
                out,
                "tetherd: online (v{}, uptime {}s)",
                daemon.version, daemon.uptime_secs
            );
            let _ = writeln!(
                out,
                "index: {} projects, {} sessions, {} turns",
                daemon.projects, daemon.sessions, daemon.turns
            );
        }
        None => {
            let _ = writeln!(out, "tetherd: offline ({})", report.socket_path);
        }
    }

    if let Some(branch) = &report.branch {
        let project_suffix = report
            .project_id
            .as_deref()
            .map_or(String::new(), |id| format!(" ({id})"));
        let _ = writeln!(out, "worktree: branch {branch}{project_suffix}");
    } else {
        let _ = writeln!(out, "worktree: not inside a git repository");
    }

    if report.detected_adapters.is_empty() {
        let _ = writeln!(out, "harnesses: none detected");
    } else {
        let _ = writeln!(out, "harnesses:");
        for adapter in &report.detected_adapters {
            let _ = writeln!(
                out,
                "  - {} ({}, tier: {})",
                adapter.surface_id, adapter.display_name, adapter.tier
            );
        }
    }

    out
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::io::{self, BufRead, BufReader, Write};
    use std::os::unix::net::UnixListener;
    use std::path::PathBuf;
    use std::process::Command;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::thread;

    use tether_core::{RpcRequest, RpcResponse, decode_frame, encode_frame};

    use super::*;

    static COUNTER: AtomicU64 = AtomicU64::new(0);

    struct TempDir {
        path: PathBuf,
    }

    impl TempDir {
        fn new(prefix: &str) -> io::Result<Self> {
            let seq = COUNTER.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "tether-cli-status-{prefix}-{}-{seq}",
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
    fn run_status_reports_online_daemon_counts_branch_and_adapters()
    -> Result<(), Box<dyn std::error::Error>> {
        let dir = TempDir::new("online")?;
        let repo = dir.path().join("repo");
        let home = dir.path().join("home");
        fs::create_dir_all(repo.join(".claude"))?;
        fs::create_dir_all(&home)?;

        let status = Command::new("git")
            .env_remove("GIT_DIR")
            .env_remove("GIT_WORK_TREE")
            .env_remove("GIT_INDEX_FILE")
            .env_remove("GIT_COMMON_DIR")
            .arg("-C")
            .arg(&repo)
            .args(["init", "-b", "feat/status"])
            .status()?;
        assert!(status.success());

        let sock = dir.path().join("tetherd.sock");
        let listener = UnixListener::bind(&sock)?;
        let server = thread::spawn(move || {
            if let Ok((stream, _)) = listener.accept() {
                let mut reader = BufReader::new(stream);
                let mut line = String::new();
                if reader.read_line(&mut line).is_ok()
                    && let Ok(req) = decode_frame::<RpcRequest>(&line)
                    && let Ok(resp) = RpcResponse::ok(
                        req.id,
                        &StatusResult {
                            version: "0.1.0".to_string(),
                            uptime_secs: 15,
                            projects: 1,
                            sessions: 3,
                            turns: 42,
                        },
                    )
                    && let Ok(encoded) = encode_frame(&resp)
                {
                    let mut stream = reader.into_inner();
                    let _ = stream.write_all(encoded.as_bytes());
                    let _ = stream.write_all(b"\n");
                    let _ = stream.flush();
                }
            }
        });

        let client = DaemonClient::new(&sock);
        let report = run_status(&client, &repo, Some(&home))?;
        let rendered = render_status(&report);
        assert!(rendered.contains("tetherd: online (v0.1.0, uptime 15s)"));
        assert!(rendered.contains("index: 1 projects, 3 sessions, 42 turns"));
        assert!(rendered.contains("branch feat/status"));
        assert!(rendered.contains("claude-code"));

        server.join().map_err(|_| "server panicked")?;
        Ok(())
    }

    #[test]
    fn run_status_reports_offline_daemon_cleanly() -> Result<(), Box<dyn std::error::Error>> {
        let dir = TempDir::new("offline")?;
        let client = DaemonClient::new(dir.path().join("missing.sock"));
        let report = run_status(&client, dir.path(), Some(dir.path()))?;
        assert!(report.daemon.is_none());
        let rendered = render_status(&report);
        assert!(rendered.contains("tetherd: offline"));
        Ok(())
    }
}
