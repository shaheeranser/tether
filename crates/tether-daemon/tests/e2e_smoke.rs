//! End-to-end smoke test exercising the compiled `tetherd` binary against a tempdir git worktree.

use std::fs;
use std::io::{self, BufRead, BufReader, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use tether_core::{
    HeadParams, HeadResult, RpcCall, RpcRequest, RpcResponse, StatusParams, StatusResult,
    TetherSearchArgs, TetherSearchResult, decode_frame, encode_frame,
};

static COUNTER: AtomicU64 = AtomicU64::new(0);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(prefix: &str) -> io::Result<Self> {
        let seq = COUNTER.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "tether-daemon-e2e-{prefix}-{}-{seq}",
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
    let output = Command::new("git")
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE")
        .env_remove("GIT_COMMON_DIR")
        .arg("-C")
        .arg(cwd)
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

fn send_uds_rpc(
    sock: &Path,
    request: &RpcRequest,
) -> Result<(RpcResponse, Duration), Box<dyn std::error::Error>> {
    let started = Instant::now();
    let mut stream = UnixStream::connect(sock)?;
    let frame = encode_frame(request)?;
    stream.write_all(frame.as_bytes())?;
    stream.write_all(b"\n")?;
    stream.flush()?;

    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    reader.read_line(&mut line)?;
    let elapsed = started.elapsed();
    Ok((decode_frame(&line)?, elapsed))
}

#[test]
fn tetherd_binary_smoke_test_covers_ingest_rpc_head_stderr_and_clean_sigterm()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = TempDir::new("smoke")?;
    let repo = dir.path().join("repo");
    let log_dir = dir.path().join("claude-logs");
    let db_path = dir.path().join("tether.db");
    let sock_path = dir.path().join("tetherd.sock");
    let token_path = dir.path().join("ingest.token");

    fs::create_dir_all(&repo)?;
    fs::create_dir_all(&log_dir)?;

    git(&repo, &["init", "-b", "main"])?;
    fs::write(repo.join("README.md"), "# Smoke repo\n")?;
    git(&repo, &["add", "README.md"])?;
    git(&repo, &["commit", "-m", "initial commit"])?;

    let secret_phrase = "UNIQUE_TRANSCRIPT_BODY_NEVER_LOGGED";
    let repo_str = repo.to_string_lossy();
    let transcript = format!(
        "{{\"type\":\"user\",\"sessionId\":\"sess-e2e\",\"cwd\":\"{repo_str}\",\"gitBranch\":\"main\",\"timestamp\":\"2026-12-17T11:00:00Z\",\"message\":{{\"role\":\"user\",\"content\":\"Smoke test {secret_phrase}\"}}}}\n"
    );
    fs::write(log_dir.join("sess-e2e.jsonl"), transcript)?;

    let child = Command::new(env!("CARGO_BIN_EXE_tetherd"))
        .args([
            "--db",
            db_path.to_str().ok_or("non-utf8 db path")?,
            "--socket",
            sock_path.to_str().ok_or("non-utf8 sock path")?,
            "--http-port",
            "0",
            "--token-path",
            token_path.to_str().ok_or("non-utf8 token path")?,
            "--debounce-ms",
            "50",
            "--worktree",
            repo.to_str().ok_or("non-utf8 repo path")?,
            "--watch-root",
            &format!("claude-code={}", log_dir.display()),
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;

    // Wait for UDS socket and initial HEAD.md compilation.
    let head_path = repo.join(".tether/HEAD.md");
    let mut ready = false;
    for _ in 0..80 {
        if sock_path.exists() && head_path.exists() && token_path.exists() {
            ready = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    assert!(
        ready,
        "tetherd failed to create socket, token, and HEAD.md in time"
    );

    // Verify 0600 permissions on socket and bearer token.
    assert_eq!(
        fs::metadata(&sock_path)?.permissions().mode() & 0o777,
        0o600
    );
    assert_eq!(
        fs::metadata(&token_path)?.permissions().mode() & 0o777,
        0o600
    );
    let token_value = fs::read_to_string(&token_path)?.trim().to_string();

    // Verify atomic HEAD.md contains ingested turn and repo stays clean.
    let head_md = fs::read_to_string(&head_path)?;
    assert!(head_md.contains(secret_phrase));
    assert!(!repo.join(".gitignore").exists());

    // Exercise UDS RPC methods (`status`, `search`, `head`).
    let (status_resp, _) = send_uds_rpc(
        &sock_path,
        &RpcRequest {
            id: 1,
            call: RpcCall::Status(StatusParams {}),
        },
    )?;
    assert!(status_resp.ok);
    let status: StatusResult = serde_json::from_value(status_resp.result.ok_or("missing")?)?;
    assert_eq!(status.projects, 1);
    assert_eq!(status.sessions, 1);
    assert_eq!(status.turns, 1);

    let (search_resp, search_latency) = send_uds_rpc(
        &sock_path,
        &RpcRequest {
            id: 2,
            call: RpcCall::Search(TetherSearchArgs {
                query: secret_phrase.to_string(),
                project_path: Some(repo.to_string_lossy().into_owned()),
                branch: None,
                surface: None,
                limit: Some(5),
            }),
        },
    )?;
    assert!(search_resp.ok);
    let search_res: TetherSearchResult =
        serde_json::from_value(search_resp.result.ok_or("missing")?)?;
    assert_eq!(search_res.hits.len(), 1);
    assert!(
        search_latency < Duration::from_millis(250),
        "unexpectedly slow UDS search: {search_latency:?}"
    );

    let (head_resp, _) = send_uds_rpc(
        &sock_path,
        &RpcRequest {
            id: 3,
            call: RpcCall::Head(HeadParams {
                project_path: Some(repo.to_string_lossy().into_owned()),
                worktree_path: None,
                branch: None,
            }),
        },
    )?;
    assert!(head_resp.ok);
    let head_res: HeadResult = serde_json::from_value(head_resp.result.ok_or("missing")?)?;
    assert!(head_res.markdown.contains(secret_phrase));

    // Send SIGTERM and verify clean exit 0 + UDS socket removal (M04-R7).
    let pid = child.id().to_string();
    let kill_status = Command::new("kill").args(["-TERM", &pid]).status()?;
    assert!(kill_status.success());

    let output = child.wait_with_output()?;
    assert!(
        output.status.success(),
        "tetherd did not exit 0 on SIGTERM: {:?}",
        output.status
    );
    assert!(
        !sock_path.exists(),
        "tetherd left stale UDS socket after SIGTERM"
    );

    // M04-R8: stdout must stay completely empty, and stderr must never leak transcript or token.
    assert!(
        output.stdout.is_empty(),
        "tetherd wrote to stdout: {}",
        String::from_utf8_lossy(&output.stdout)
    );
    let stderr_text = String::from_utf8_lossy(&output.stderr);
    assert!(stderr_text.contains("tetherd listening"));
    assert!(!stderr_text.contains(secret_phrase));
    assert!(!stderr_text.contains(&token_value));

    // Verify `--print-systemd-unit` prints a valid user unit to stdout and exits 0.
    let unit_out = Command::new(env!("CARGO_BIN_EXE_tetherd"))
        .arg("--print-systemd-unit")
        .output()?;
    assert!(unit_out.status.success());
    let unit_text = String::from_utf8_lossy(&unit_out.stdout);
    assert!(unit_text.contains("[Service]"));
    assert!(unit_text.contains("ExecStart="));

    Ok(())
}
