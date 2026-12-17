//! End-to-end smoke test covering `tetherd` + `tether init` + `tether status` + `tether head` + `tether mcp`.

use std::fs;
use std::io::{self, BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

static COUNTER: AtomicU64 = AtomicU64::new(0);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(prefix: &str) -> io::Result<Self> {
        let seq = COUNTER.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "tether-cli-e2e-{prefix}-{}-{seq}",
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

struct ChildGuard(Child);

impl Drop for ChildGuard {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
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

fn locate_tetherd_binary() -> Result<PathBuf, Box<dyn std::error::Error>> {
    let tether_bin = PathBuf::from(env!("CARGO_BIN_EXE_tether"));
    let sibling = tether_bin.with_file_name("tetherd");
    if sibling.is_file() {
        return Ok(sibling);
    }

    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let workspace_root = manifest_dir
        .parent()
        .and_then(Path::parent)
        .ok_or("cannot locate workspace root")?;
    let status = Command::new("cargo")
        .current_dir(workspace_root)
        .args(["build", "--bin", "tetherd", "--quiet"])
        .status()?;
    if !status.success() {
        return Err("failed to build tetherd binary for e2e test".into());
    }
    if sibling.is_file() {
        return Ok(sibling);
    }
    Err(format!("tetherd binary not found at {}", sibling.display()).into())
}

fn wait_for_file(path: &Path, timeout: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if path.exists() {
            return true;
        }
        thread::sleep(Duration::from_millis(25));
    }
    path.exists()
}

fn send_mcp_frame(
    stdin: &mut impl Write,
    stdout: &mut BufReader<impl io::Read>,
    payload: &Value,
) -> Result<Value, Box<dyn std::error::Error>> {
    let encoded = serde_json::to_string(payload)?;
    stdin.write_all(encoded.as_bytes())?;
    stdin.write_all(b"\n")?;
    stdin.flush()?;

    let mut line = String::new();
    let n = stdout.read_line(&mut line)?;
    assert!(n > 0, "expected JSON-RPC response line on MCP stdout");
    let parsed: Value = serde_json::from_str(line.trim())?;
    assert_eq!(parsed["jsonrpc"], "2.0");
    Ok(parsed)
}

#[test]
fn end_to_end_tetherd_cli_and_read_only_mcp_smoke_test() -> Result<(), Box<dyn std::error::Error>> {
    let dir = TempDir::new("smoke")?;
    let repo = dir.path().join("repo");
    let home = dir.path().join("home");
    let log_dir = dir.path().join("claude-logs");
    let db_path = dir.path().join("tether.db");
    let sock_path = dir.path().join("tetherd.sock");
    let token_path = dir.path().join("ingest.token");

    fs::create_dir_all(&repo)?;
    fs::create_dir_all(&home)?;
    fs::create_dir_all(&log_dir)?;

    git(&repo, &["init", "-b", "main"])?;
    fs::write(repo.join("README.md"), "# Tether E2E\n")?;
    git(&repo, &["add", "README.md"])?;
    git(&repo, &["commit", "-m", "initial commit"])?;

    let repo_str = repo.to_string_lossy();
    let transcript = format!(
        "{{\"type\":\"user\",\"sessionId\":\"sess-m05\",\"cwd\":\"{repo_str}\",\"gitBranch\":\"main\",\"timestamp\":\"2026-12-17T12:00:00Z\",\"message\":{{\"role\":\"user\",\"content\":\"Verify end-to-end tether mcp recall\"}}}}\n"
    );
    fs::write(log_dir.join("sess-m05.jsonl"), transcript)?;

    let tetherd_bin = locate_tetherd_binary()?;
    let tether_bin = PathBuf::from(env!("CARGO_BIN_EXE_tether"));

    let daemon = Command::new(&tetherd_bin)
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
    let mut daemon_guard = ChildGuard(daemon);

    assert!(
        wait_for_file(&sock_path, Duration::from_secs(5)),
        "tetherd socket did not appear"
    );
    let head_file = repo.join(".tether").join("HEAD.md");
    assert!(
        wait_for_file(&head_file, Duration::from_secs(5)),
        "tetherd did not write .tether/HEAD.md"
    );

    // 1. `tether init`
    let init_out = Command::new(&tether_bin)
        .env("HOME", &home)
        .args([
            "--socket",
            sock_path.to_str().ok_or("non-utf8 sock path")?,
            "--path",
            repo.to_str().ok_or("non-utf8 repo path")?,
            "init",
            "--harness",
            "claude-code",
            "--harness",
            "antigravity",
        ])
        .output()?;
    assert!(
        init_out.status.success(),
        "tether init failed: {}",
        String::from_utf8_lossy(&init_out.stderr)
    );
    assert!(repo.join(".claude/settings.json").exists());
    assert!(repo.join(".agents/rules/tether-head.md").exists());
    assert!(!repo.join(".gitignore").exists());
    let exclude = fs::read_to_string(repo.join(".git/info/exclude"))?;
    assert!(exclude.contains(".tether/HEAD.md"));
    assert!(exclude.contains(".agents/rules/tether-head.md"));

    // 2. `tether status`
    let status_out = Command::new(&tether_bin)
        .env("HOME", &home)
        .args([
            "--socket",
            sock_path.to_str().ok_or("non-utf8 sock path")?,
            "--path",
            repo.to_str().ok_or("non-utf8 repo path")?,
            "status",
        ])
        .output()?;
    assert!(status_out.status.success());
    let status_stdout = String::from_utf8_lossy(&status_out.stdout);
    assert!(status_stdout.contains("tetherd: online"));
    assert!(status_stdout.contains("1 projects, 1 sessions, 1 turns"));
    assert!(status_stdout.contains("branch main"));
    assert!(status_stdout.contains("claude-code"));

    // 3. `tether head` (plain + claude JSON envelope)
    let head_plain = Command::new(&tether_bin)
        .env("HOME", &home)
        .args([
            "--socket",
            sock_path.to_str().ok_or("non-utf8 sock path")?,
            "--path",
            repo.to_str().ok_or("non-utf8 repo path")?,
            "head",
        ])
        .output()?;
    assert!(head_plain.status.success());
    let head_stdout = String::from_utf8_lossy(&head_plain.stdout);
    assert!(head_stdout.contains("main"));
    assert!(head_stdout.contains("Verify end-to-end tether mcp recall"));

    let head_claude = Command::new(&tether_bin)
        .env("HOME", &home)
        .args([
            "--socket",
            sock_path.to_str().ok_or("non-utf8 sock path")?,
            "--path",
            repo.to_str().ok_or("non-utf8 repo path")?,
            "head",
            "--format",
            "claude",
        ])
        .output()?;
    assert!(head_claude.status.success());
    let claude_json: Value = serde_json::from_slice(&head_claude.stdout)?;
    assert_eq!(
        claude_json["hookSpecificOutput"]["hookEventName"],
        "SessionStart"
    );
    assert!(
        claude_json["hookSpecificOutput"]["additionalContext"]
            .as_str()
            .is_some_and(|s| s.contains("Verify end-to-end tether mcp recall"))
    );

    // 4. `tether mcp` stdio initialize -> tools/list -> tools/call (tether_search + tether_get_turns)
    let mut mcp_child = Command::new(&tether_bin)
        .env("HOME", &home)
        .args([
            "--socket",
            sock_path.to_str().ok_or("non-utf8 sock path")?,
            "mcp",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;

    let mut mcp_stdin = mcp_child.stdin.take().ok_or("missing mcp stdin")?;
    let mcp_stdout_pipe = mcp_child.stdout.take().ok_or("missing mcp stdout")?;
    let mut mcp_stdout = BufReader::new(mcp_stdout_pipe);

    let init_resp = send_mcp_frame(
        &mut mcp_stdin,
        &mut mcp_stdout,
        &json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": {
                "protocolVersion": "2025-03-26",
                "capabilities": {},
                "clientInfo": { "name": "e2e-client", "version": "0.1.0" }
            }
        }),
    )?;
    assert_eq!(init_resp["result"]["serverInfo"]["name"], "tether");

    let notif = serde_json::to_string(&json!({
        "jsonrpc": "2.0",
        "method": "notifications/initialized"
    }))?;
    mcp_stdin.write_all(notif.as_bytes())?;
    mcp_stdin.write_all(b"\n")?;
    mcp_stdin.flush()?;

    let list_resp = send_mcp_frame(
        &mut mcp_stdin,
        &mut mcp_stdout,
        &json!({
            "jsonrpc": "2.0",
            "id": 2,
            "method": "tools/list",
            "params": {}
        }),
    )?;
    let tool_names: Vec<&str> = list_resp["result"]["tools"]
        .as_array()
        .ok_or("missing tools array")?
        .iter()
        .filter_map(|t| t.get("name").and_then(Value::as_str))
        .collect();
    assert_eq!(tool_names, vec!["tether_search", "tether_get_turns"]);

    let search_resp = send_mcp_frame(
        &mut mcp_stdin,
        &mut mcp_stdout,
        &json!({
            "jsonrpc": "2.0",
            "id": 3,
            "method": "tools/call",
            "params": {
                "name": "tether_search",
                "arguments": {
                    "query": "recall",
                    "project_path": repo.to_string_lossy(),
                    "limit": 5
                }
            }
        }),
    )?;
    let search_text = search_resp["result"]["content"][0]["text"]
        .as_str()
        .ok_or("missing search content")?;
    let search_payload: Value = serde_json::from_str(search_text)?;
    let session_id = search_payload["hits"][0]["session_id"]
        .as_str()
        .ok_or("missing hit session_id")?
        .to_string();

    let turns_resp = send_mcp_frame(
        &mut mcp_stdin,
        &mut mcp_stdout,
        &json!({
            "jsonrpc": "2.0",
            "id": 4,
            "method": "tools/call",
            "params": {
                "name": "tether_get_turns",
                "arguments": {
                    "session_id": session_id,
                    "start_seq": 0,
                    "limit": 10
                }
            }
        }),
    )?;
    let turns_text = turns_resp["result"]["content"][0]["text"]
        .as_str()
        .ok_or("missing turns content")?;
    assert!(turns_text.contains("Verify end-to-end tether mcp recall"));

    drop(mcp_stdin);
    let mcp_status = mcp_child.wait()?;
    assert!(mcp_status.success());

    // 5. Stop tetherd and verify `tether head` offline disk fallback (OD-07).
    let pid = daemon_guard.0.id().to_string();
    let kill_status = Command::new("kill").args(["-TERM", &pid]).status()?;
    assert!(kill_status.success());
    let daemon_exit = daemon_guard.0.wait()?;
    assert!(daemon_exit.success());

    let head_offline = Command::new(&tether_bin)
        .env("HOME", &home)
        .args([
            "--socket",
            sock_path.to_str().ok_or("non-utf8 sock path")?,
            "--path",
            repo.to_str().ok_or("non-utf8 repo path")?,
            "head",
        ])
        .output()?;
    assert!(head_offline.status.success());
    let offline_stdout = String::from_utf8_lossy(&head_offline.stdout);
    assert!(offline_stdout.contains("Verify end-to-end tether mcp recall"));
    let offline_stderr = String::from_utf8_lossy(&head_offline.stderr);
    assert!(offline_stderr.contains("falling back to .tether/HEAD.md"));

    Ok(())
}
