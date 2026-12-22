//! `tether init` command handler for repo exclusion, harness adapter registration, and linking.

use std::fmt::Write as _;
use std::fs;
use std::path::Path;

use tether_core::{HeadParams, LinkParams, ProjectionRegistration, RegisterWorktreeParams};

use crate::adapters::{AdapterRegistry, ApplyReport, InjectionMode};
use crate::client::DaemonClient;
use crate::commands::CommandError;
use crate::repo::{discover_worktree, ensure_info_exclude};

/// Options passed to [`run_init`].
#[derive(Debug, Clone, Default)]
pub struct InitOptions {
    pub link_session_id: Option<String>,
    pub harnesses: Vec<String>,
    pub mode: InjectionMode,
}

/// Structured summary of actions taken by `tether init`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InitReport {
    pub project_id: String,
    pub worktree_root: String,
    pub branch: String,
    pub exclude_updated: bool,
    pub excluded_patterns: Vec<String>,
    pub applied_adapters: Vec<ApplyReport>,
    pub daemon_synced: bool,
    pub linked_session: Option<(String, bool)>,
}

/// Initializes Tether turn-1 enforcement and git exclusions for the repository at `cwd`.
pub fn run_init(
    client: &DaemonClient,
    cwd: &Path,
    home: Option<&Path>,
    options: &InitOptions,
) -> Result<InitReport, CommandError> {
    let worktree = discover_worktree(cwd)?;
    let registry = AdapterRegistry::with_defaults();
    let targets = registry.resolve_targets(&options.harnesses, &worktree.worktree_root, home)?;

    let mut applied_adapters = Vec::with_capacity(targets.len());
    let mut exclude_patterns = vec![".tether/HEAD.md".to_string()];

    for adapter in targets {
        let report = registry.apply(adapter, &worktree.worktree_root, options.mode)?;
        exclude_patterns.extend(report.exclude_patterns.iter().cloned());
        applied_adapters.push(report);
    }

    if let Some(home_dir) = home {
        let _ = crate::adapters::register_claude_desktop_mcp(home_dir);
    }

    let exclude_updated = ensure_info_exclude(&worktree.git_common_dir, &exclude_patterns)?;

    let wt_root_str = worktree.worktree_root.to_string_lossy().into_owned();
    let projections: Vec<ProjectionRegistration> = exclude_patterns
        .iter()
        .skip(1)
        .map(|rel| ProjectionRegistration {
            relative_path: rel.clone(),
            target: infer_projection_target(rel).to_string(),
        })
        .collect();
    if let Err(err) = client.register_worktree(RegisterWorktreeParams {
        worktree_path: wt_root_str.clone(),
        projections,
    }) && !err.is_daemon_unavailable()
    {
        tracing::warn!(error = %err, "failed to register worktree with tetherd");
    }

    let linked_session = if let Some(session_id) = &options.link_session_id {
        let res = client.link(LinkParams {
            session_id: session_id.clone(),
            project_id: worktree.project_id.clone(),
            worktree_path: Some(wt_root_str.clone()),
        })?;
        Some((res.session_id, res.linked))
    } else {
        None
    };

    let mut daemon_synced = false;
    match client.head(HeadParams {
        project_path: None,
        worktree_path: Some(wt_root_str),
        branch: None,
    }) {
        Ok(head) => {
            daemon_synced = true;
            let head_path = worktree.worktree_root.join(".tether").join("HEAD.md");
            if let Some(parent) = head_path.parent() {
                fs::create_dir_all(parent)?;
            }
            fs::write(&head_path, head.markdown)?;
        }
        Err(err) if err.is_daemon_unavailable() => {
            tracing::warn!(
                socket = %client.socket_path().display(),
                "tetherd is offline; local harness hooks and info/exclude were configured"
            );
        }
        Err(err) => return Err(CommandError::Client(err)),
    }

    Ok(InitReport {
        project_id: worktree.project_id,
        worktree_root: worktree.worktree_root.to_string_lossy().into_owned(),
        branch: worktree.branch,
        exclude_updated,
        excluded_patterns: exclude_patterns,
        applied_adapters,
        daemon_synced,
        linked_session,
    })
}

fn infer_projection_target(rel_path: &str) -> &'static str {
    if rel_path.contains(".agents/rules/") {
        "antigravity"
    } else if rel_path.contains(".cursor/rules/") {
        "cursor"
    } else if rel_path.contains(".kiro/steering/") {
        "kiro"
    } else if rel_path.contains(".github/instructions/") {
        "copilot"
    } else {
        "plain"
    }
}

/// Renders a concise human-readable summary of [`InitReport`] for `stdout`.
pub fn render_init(report: &InitReport) -> String {
    let mut out = String::new();
    let _ = writeln!(
        out,
        "initialized tether for {} (branch {}, {})",
        report.worktree_root, report.branch, report.project_id
    );
    let _ = writeln!(
        out,
        "info/exclude: {} ({})",
        if report.exclude_updated {
            "updated"
        } else {
            "already up to date"
        },
        report.excluded_patterns.join(", ")
    );
    let _ = writeln!(
        out,
        "tetherd: {}",
        if report.daemon_synced {
            "synced (.tether/HEAD.md refreshed)"
        } else {
            "offline (start tetherd to sync .tether/HEAD.md)"
        }
    );
    if report.applied_adapters.is_empty() {
        let _ = writeln!(out, "harnesses: none selected or detected");
    } else {
        let _ = writeln!(out, "harnesses:");
        for adapter in &report.applied_adapters {
            let _ = writeln!(
                out,
                "  - {} (tier: {}, {} files updated)",
                adapter.surface_id,
                adapter.tier,
                adapter.changed_files.len()
            );
            for note in &adapter.notes {
                let _ = writeln!(out, "    note: {note}");
            }
        }
    }
    if let Some((session_id, linked)) = &report.linked_session {
        let _ = writeln!(
            out,
            "link: session {session_id} -> {}",
            if *linked { "linked" } else { "not found" }
        );
    }
    out
}

#[cfg(test)]
mod tests {
    use std::io::{self, BufRead, BufReader, Write};
    use std::os::unix::net::UnixListener;
    use std::path::PathBuf;
    use std::process::Command;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::thread;

    use tether_core::{
        HeadResult, LinkResult, RpcCall, RpcRequest, RpcResponse, decode_frame, encode_frame,
    };

    use super::*;

    static COUNTER: AtomicU64 = AtomicU64::new(0);

    struct TempDir {
        path: PathBuf,
    }

    impl TempDir {
        fn new(prefix: &str) -> io::Result<Self> {
            let seq = COUNTER.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "tether-cli-init-{prefix}-{}-{seq}",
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
    fn run_init_configures_excludes_adapters_head_and_optional_link()
    -> Result<(), Box<dyn std::error::Error>> {
        let dir = TempDir::new("full")?;
        let repo = dir.path().join("repo");
        let home = dir.path().join("home");
        fs::create_dir_all(&repo)?;
        fs::create_dir_all(&home)?;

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

        let sock = dir.path().join("tetherd.sock");
        let listener = UnixListener::bind(&sock)?;
        let server = thread::spawn(move || {
            for _ in 0..3 {
                let Ok((stream, _)) = listener.accept() else {
                    break;
                };
                let mut reader = BufReader::new(stream);
                let mut line = String::new();
                if reader.read_line(&mut line).is_ok()
                    && let Ok(req) = decode_frame::<RpcRequest>(&line)
                {
                    let resp = match req.call {
                        RpcCall::RegisterWorktree(params) => RpcResponse::ok(
                            req.id,
                            &tether_core::RegisterWorktreeResult {
                                registered: true,
                                worktree_path: params.worktree_path,
                                projections: params.projections.len(),
                            },
                        ),
                        RpcCall::Head(_) => RpcResponse::ok(
                            req.id,
                            &HeadResult {
                                markdown: "# Synced HEAD\n".to_string(),
                            },
                        ),
                        RpcCall::Link(params) => RpcResponse::ok(
                            req.id,
                            &LinkResult {
                                session_id: params.session_id,
                                project_id: params.project_id,
                                linked: true,
                            },
                        ),
                        _ => continue,
                    };
                    if let Ok(resp) = resp
                        && let Ok(encoded) = encode_frame(&resp)
                    {
                        let mut stream = reader.into_inner();
                        let _ = stream.write_all(encoded.as_bytes());
                        let _ = stream.write_all(b"\n");
                        let _ = stream.flush();
                    }
                }
            }
        });

        let client = DaemonClient::new(&sock);
        let report = run_init(
            &client,
            &repo,
            Some(&home),
            &InitOptions {
                link_session_id: Some("sess-pre-repo".to_string()),
                harnesses: vec!["claude-code".to_string(), "antigravity".to_string()],
                mode: InjectionMode::Auto,
            },
        )?;

        assert!(report.exclude_updated);
        assert!(report.daemon_synced);
        assert_eq!(
            report.linked_session,
            Some(("sess-pre-repo".to_string(), true))
        );
        assert!(repo.join(".claude/settings.json").exists());
        assert!(repo.join(".agents/rules/tether-head.md").exists());
        assert_eq!(
            fs::read_to_string(repo.join(".tether/HEAD.md"))?,
            "# Synced HEAD\n"
        );
        assert!(!repo.join(".gitignore").exists());

        let exclude = fs::read_to_string(repo.join(".git/info/exclude"))?;
        assert!(exclude.contains(".tether/HEAD.md"));
        assert!(exclude.contains(".agents/rules/tether-head.md"));

        let rendered = render_init(&report);
        assert!(rendered.contains("claude-code"));
        assert!(rendered.contains("antigravity"));
        assert!(rendered.contains("sess-pre-repo -> linked"));

        server.join().map_err(|_| "server panicked")?;
        Ok(())
    }
}
