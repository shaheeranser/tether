//! `tether head` command handler with hook JSON envelopes and offline `.tether/HEAD.md` fallback.

use std::fs;
use std::io;
use std::path::Path;

use serde_json::json;
use tether_core::HeadParams;

use crate::client::DaemonClient;
use crate::commands::CommandError;
use crate::repo::discover_worktree;

/// Output envelope format for `tether head` stdout (`M05-R3`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum HeadFormat {
    /// Raw compiled markdown.
    #[default]
    Plain,
    /// Generic JSON envelope `{"additionalContext": "..."}`.
    Json,
    /// Claude Code `SessionStart` hook JSON envelope.
    Claude,
    /// OpenAI Codex `SessionStart` hook JSON envelope.
    Codex,
    /// GitHub Copilot `sessionStart` hook JSON envelope.
    Copilot,
    /// Gemini CLI `SessionStart` hook JSON envelope.
    Gemini,
    /// Cursor `sessionStart` hook JSON envelope.
    Cursor,
}

/// Result of running `tether head`, including whether the offline disk fallback was used.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeadOutput {
    pub rendered: String,
    pub used_fallback: bool,
}

/// Fetches the current branch's compiled `HEAD.md` via `tetherd` or falls back to disk (`OD-07`).
pub fn run_head(
    client: &DaemonClient,
    cwd: &Path,
    branch_override: Option<String>,
    format: HeadFormat,
) -> Result<HeadOutput, CommandError> {
    let worktree_root = discover_worktree(cwd)
        .map(|ctx| ctx.worktree_root)
        .unwrap_or_else(|_| cwd.to_path_buf());

    let params = HeadParams {
        project_path: None,
        worktree_path: Some(worktree_root.to_string_lossy().into_owned()),
        branch: branch_override,
    };

    let (markdown, used_fallback) = match client.head(params) {
        Ok(res) => (res.markdown, false),
        Err(err) if err.is_daemon_unavailable() => {
            tracing::warn!(
                socket = %client.socket_path().display(),
                "tetherd unavailable; falling back to .tether/HEAD.md on disk"
            );
            let fallback_path = worktree_root.join(".tether").join("HEAD.md");
            let disk_markdown = match fs::read_to_string(&fallback_path) {
                Ok(text) => text,
                Err(io_err) if io_err.kind() == io::ErrorKind::NotFound => {
                    return Err(CommandError::FallbackHeadMissing(fallback_path));
                }
                Err(io_err) => return Err(CommandError::Io(io_err)),
            };
            (disk_markdown, true)
        }
        Err(err) => return Err(CommandError::Client(err)),
    };

    let rendered = format_head_output(&markdown, format)?;
    Ok(HeadOutput {
        rendered,
        used_fallback,
    })
}

/// Formats raw compiled markdown into the requested CLI/hook output envelope.
pub fn format_head_output(markdown: &str, format: HeadFormat) -> Result<String, CommandError> {
    match format {
        HeadFormat::Plain => Ok(markdown.to_string()),
        HeadFormat::Json | HeadFormat::Copilot | HeadFormat::Gemini | HeadFormat::Cursor => {
            let mut out = serde_json::to_string(&json!({
                "additionalContext": markdown,
            }))?;
            out.push('\n');
            Ok(out)
        }
        HeadFormat::Claude | HeadFormat::Codex => {
            let mut out = serde_json::to_string(&json!({
                "hookSpecificOutput": {
                    "hookEventName": "SessionStart",
                    "additionalContext": markdown,
                }
            }))?;
            out.push('\n');
            Ok(out)
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io::{BufRead, BufReader, Write};
    use std::os::unix::net::UnixListener;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::thread;

    use serde_json::Value;
    use tether_core::{HeadResult, RpcRequest, RpcResponse, decode_frame, encode_frame};

    use super::*;

    static COUNTER: AtomicU64 = AtomicU64::new(0);

    struct TempDir {
        path: PathBuf,
    }

    impl TempDir {
        fn new(prefix: &str) -> io::Result<Self> {
            let seq = COUNTER.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "tether-cli-head-{prefix}-{}-{seq}",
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
    fn format_head_output_renders_plain_and_json_hook_envelopes()
    -> Result<(), Box<dyn std::error::Error>> {
        let md = "# Tether HEAD\nBranch: main\n";

        assert_eq!(format_head_output(md, HeadFormat::Plain)?, md);

        for fmt in [
            HeadFormat::Json,
            HeadFormat::Copilot,
            HeadFormat::Gemini,
            HeadFormat::Cursor,
        ] {
            let rendered = format_head_output(md, fmt)?;
            let parsed: Value = serde_json::from_str(&rendered)?;
            assert_eq!(parsed["additionalContext"], md);
        }

        let claude = format_head_output(md, HeadFormat::Claude)?;
        let parsed: Value = serde_json::from_str(&claude)?;
        assert_eq!(
            parsed["hookSpecificOutput"]["hookEventName"],
            "SessionStart"
        );
        assert_eq!(parsed["hookSpecificOutput"]["additionalContext"], md);
        Ok(())
    }

    #[test]
    fn run_head_falls_back_to_disk_when_daemon_socket_is_unavailable()
    -> Result<(), Box<dyn std::error::Error>> {
        let dir = TempDir::new("fallback")?;
        let repo = dir.path().join("repo");
        fs::create_dir_all(repo.join(".tether"))?;
        fs::write(repo.join(".tether/HEAD.md"), "# Offline HEAD\n")?;

        let client = DaemonClient::new(dir.path().join("offline.sock"));
        let out = run_head(&client, &repo, None, HeadFormat::Copilot)?;
        assert!(out.used_fallback);
        let parsed: Value = serde_json::from_str(&out.rendered)?;
        assert_eq!(parsed["additionalContext"], "# Offline HEAD\n");
        Ok(())
    }

    #[test]
    fn run_head_uses_live_daemon_over_uds_when_available() -> Result<(), Box<dyn std::error::Error>>
    {
        let dir = TempDir::new("live")?;
        let repo = dir.path().join("repo");
        fs::create_dir_all(&repo)?;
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
                        &HeadResult {
                            markdown: "# Live HEAD\n".to_string(),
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
        let out = run_head(&client, &repo, Some("main".to_string()), HeadFormat::Plain)?;
        assert!(!out.used_fallback);
        assert_eq!(out.rendered, "# Live HEAD\n");

        server.join().map_err(|_| "server thread panicked")?;
        Ok(())
    }
}
