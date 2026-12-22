//! Regression E2E tests reproducing P0 integration bugs in `tether-daemon` pipeline and UDS RPC.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use tether_core::{
    LinkParams, LinkResult, Role, RpcCall, RpcRequest, Session, Turn, decode_frame, encode_frame,
};
use tether_daemon::config::WatchRootConfig;
use tether_daemon::pipeline::{Pipeline, matches_storage_format};
use tether_daemon::uds::{RpcContext, dispatch_request};
use tether_parsers::StorageFormat;
use tether_store::Store;

static COUNTER: AtomicU64 = AtomicU64::new(0);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(prefix: &str) -> io::Result<Self> {
        let seq = COUNTER.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "tether-daemon-p0-{prefix}-{}-{seq}",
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

fn init_repo(path: &Path) -> Result<(), Box<dyn std::error::Error>> {
    fs::create_dir_all(path)?;
    git(path, &["init", "-b", "main"])?;
    fs::write(path.join("README.md"), "p0 test\n")?;
    git(path, &["add", "README.md"])?;
    git(path, &["commit", "-m", "init"])?;
    Ok(())
}

#[test]
fn antigravity_extracts_conversation_id_and_skips_transcript_full()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = TempDir::new("antigravity")?;
    let root = dir.path().join("brain");
    let conv_a = root.join("conv-alpha-111").join(".system_generated/logs");
    let conv_b = root.join("conv-beta-222").join(".system_generated/logs");
    fs::create_dir_all(&conv_a)?;
    fs::create_dir_all(&conv_b)?;

    let line_a = "{\"step_index\":0,\"source\":\"USER_EXPLICIT\",\"type\":\"USER_INPUT\",\"timestamp\":\"2026-12-17T10:00:00Z\",\"content\":\"Alpha question\"}\n";
    let line_b = "{\"step_index\":0,\"source\":\"USER_EXPLICIT\",\"type\":\"USER_INPUT\",\"timestamp\":\"2026-12-17T10:01:00Z\",\"content\":\"Beta question\"}\n";
    fs::write(conv_a.join("transcript.jsonl"), line_a)?;
    fs::write(conv_a.join("transcript_full.jsonl"), line_a)?;
    fs::write(conv_b.join("transcript.jsonl"), line_b)?;

    let store = Arc::new(Mutex::new(Store::open(dir.path().join("tether.db"))?));
    let pipeline = Pipeline::new(Arc::clone(&store), Vec::new());
    pipeline.scan_watch_root(&WatchRootConfig {
        surface_id: "antigravity".to_string(),
        root,
    });

    let counts = store.lock().map_err(|_| "lock")?.counts()?;
    assert_eq!(
        counts.sessions, 2,
        "two distinct conversations must not collide on 'transcript'"
    );
    assert_eq!(
        counts.turns, 2,
        "transcript_full.jsonl must not duplicate turns"
    );
    let alpha = store.lock().map_err(|_| "lock")?.get_turns(
        "antigravity:conv-alpha-111",
        None,
        None,
        10,
    )?;
    let beta =
        store
            .lock()
            .map_err(|_| "lock")?
            .get_turns("antigravity:conv-beta-222", None, None, 10)?;
    assert_eq!(
        alpha.turns.len(),
        1,
        "conv-alpha-111 session ID must be extracted from path"
    );
    assert_eq!(
        beta.turns.len(),
        1,
        "conv-beta-222 session ID must be extracted from path"
    );
    Ok(())
}

#[test]
fn copilot_cli_ingests_checkpoints_index_md() -> Result<(), Box<dyn std::error::Error>> {
    let dir = TempDir::new("copilot")?;
    let repo = dir.path().join("repo");
    init_repo(&repo)?;
    let sess_dir = dir.path().join("session-state/cp-uuid-1");
    fs::create_dir_all(sess_dir.join("checkpoints"))?;

    let ws_yaml = format!(
        "id: cp-uuid-1\ncwd: {}\nclient_name: copilot-cli\ncreated_at: 2026-12-17T10:00:00Z\nupdated_at: 2026-12-17T10:05:00Z\n",
        repo.display()
    );
    fs::write(sess_dir.join("workspace.yaml"), ws_yaml)?;
    fs::write(
        sess_dir.join("checkpoints/index.md"),
        "## Auth refactor\nMoved token check into middleware.\n\n## Tests\nVerified 401 handling.\n",
    )?;

    let store = Arc::new(Mutex::new(Store::open(dir.path().join("tether.db"))?));
    let pipeline = Pipeline::new(Arc::clone(&store), Vec::new());
    let written = pipeline.ingest_file("copilot-cli", &sess_dir.join("workspace.yaml"))?;
    assert_eq!(
        written, 2,
        "Copilot checkpoints/index.md must be ingested live"
    );
    Ok(())
}

#[test]
fn command_code_loads_sidecar_meta_json() -> Result<(), Box<dyn std::error::Error>> {
    let dir = TempDir::new("command-code")?;
    let repo = dir.path().join("repo");
    init_repo(&repo)?;
    let logs = dir.path().join("commandcode");
    fs::create_dir_all(&logs)?;

    let jsonl = format!(
        "{{\"type\":\"session\",\"id\":\"cc-uuid-1\",\"cwd\":\"{}\",\"timestamp\":\"2026-12-17T10:00:00Z\"}}\n\
         {{\"type\":\"message\",\"message\":{{\"role\":\"user\",\"content\":\"Run clippy\"}},\"timestamp\":\"2026-12-17T10:00:02Z\"}}\n",
        repo.display()
    );
    fs::write(logs.join("cc-uuid-1.jsonl"), jsonl)?;
    fs::write(
        logs.join("cc-uuid-1.meta.json"),
        "{\"title\":\"Clippy cleanup\",\"branch\":\"feat/lint\"}",
    )?;

    let store = Arc::new(Mutex::new(Store::open(dir.path().join("tether.db"))?));
    let pipeline = Pipeline::new(Arc::clone(&store), Vec::new());
    let written = pipeline.ingest_file("command-code", &logs.join("cc-uuid-1.jsonl"))?;
    assert_eq!(written, 1);

    let wt = tether_daemon::git::inspect_worktree(&repo)?;
    let guard = store.lock().map_err(|_| "lock")?;
    let snap = guard.load_head_snapshot(&tether_store::HeadSnapshotQuery {
        lineage: tether_store::BranchLineage {
            project_id: Some(wt.project_id),
            current_branch: "feat/lint".to_string(),
            default_branch: "main".to_string(),
            merged_ancestors: Vec::new(),
        },
        current_worktree_path: None,
        current_dirty_files: Vec::new(),
        recent_turns_limit: 10,
        sessions_limit: 10,
    })?;
    let sess = snap
        .sessions
        .iter()
        .find(|s| s.session_id == "command-code:cc-uuid-1")
        .ok_or("command-code session not found")?;
    assert_eq!(sess.title, "Clippy cleanup");
    assert_eq!(sess.branch.as_deref(), Some("feat/lint"));
    Ok(())
}

#[test]
fn codex_incremental_tailing_keeps_single_session_id() -> Result<(), Box<dyn std::error::Error>> {
    let dir = TempDir::new("codex-tail")?;
    let repo = dir.path().join("repo");
    init_repo(&repo)?;
    let logs = dir.path().join("codex");
    fs::create_dir_all(&logs)?;

    let line1 = format!(
        "{{\"type\":\"session_meta\",\"timestamp\":\"2026-12-17T10:00:00Z\",\"payload\":{{\"id\":\"codex-meta-99\",\"cwd\":\"{}\"}}}}\n",
        repo.display()
    );
    let line2 = "{\"type\":\"response_item\",\"timestamp\":\"2026-12-17T10:00:01Z\",\"payload\":{\"type\":\"message\",\"role\":\"user\",\"content\":[{\"type\":\"input_text\",\"text\":\"First turn\"}]}}\n";
    let line3 = "{\"type\":\"response_item\",\"timestamp\":\"2026-12-17T10:00:05Z\",\"payload\":{\"type\":\"message\",\"role\":\"assistant\",\"content\":[{\"type\":\"output_text\",\"text\":\"Second turn\"}]}}\n";

    let file = logs.join("rollout-2026-12-17T10-00-00-codex-meta-99.jsonl");
    fs::write(&file, format!("{line1}{line2}"))?;

    let store = Arc::new(Mutex::new(Store::open(dir.path().join("tether.db"))?));
    let pipeline = Pipeline::new(Arc::clone(&store), Vec::new());
    assert_eq!(pipeline.ingest_file("codex", &file)?, 1);

    // Append turn 2; tailing starts past line 1's session_meta.
    fs::write(&file, format!("{line1}{line2}{line3}"))?;
    assert_eq!(pipeline.ingest_file("codex", &file)?, 1);

    let counts = store.lock().map_err(|_| "lock")?.counts()?;
    assert_eq!(
        counts.sessions, 1,
        "incremental codex tail must not create an orphan session"
    );
    assert_eq!(counts.turns, 2);
    Ok(())
}

#[test]
fn link_rpc_upserts_project_before_linking_new_repo() -> Result<(), Box<dyn std::error::Error>> {
    let dir = TempDir::new("link-fk")?;
    let repo = dir.path().join("new-repo");
    init_repo(&repo)?;

    let mut store = Store::open(dir.path().join("tether.db"))?;
    store.ingest_turns_with_cursor(
        &Session {
            session_id: "chatgpt-web:abc".to_string(),
            project_id: None,
            surface: "chatgpt-web".to_string(),
            external_id: "abc".to_string(),
            branch: None,
            worktree_path: None,
            title: Some("Pre-repo brainstorm".to_string()),
            created_at: 1_760_000_000,
            updated_at: 1_760_000_001,
        },
        &[Turn {
            turn_id: None,
            session_id: "chatgpt-web:abc".to_string(),
            seq: 0,
            role: Role::User,
            content: "Design a context engine".to_string(),
            tool_name: None,
            tool_status: None,
            files_touched: Vec::new(),
            timestamp: 1_760_000_000,
        }],
        None,
    )?;

    let ctx = RpcContext::new(Arc::new(Mutex::new(store)));
    let head_req = RpcRequest {
        id: 1,
        call: RpcCall::Head(tether_core::HeadParams {
            project_path: None,
            worktree_path: Some(repo.to_string_lossy().into_owned()),
            branch: None,
        }),
    };
    let head_resp = dispatch_request(&ctx, head_req);
    assert!(head_resp.ok);

    let wt = tether_daemon::git::inspect_worktree(&repo)?;
    let link_req = RpcRequest {
        id: 2,
        call: RpcCall::Link(LinkParams {
            session_id: "chatgpt-web:abc".to_string(),
            project_id: wt.project_id,
            worktree_path: Some(repo.to_string_lossy().into_owned()),
        }),
    };
    let link_line = encode_frame(&link_req)?;
    let decoded: RpcRequest = decode_frame(&link_line)?;
    let link_resp = dispatch_request(&ctx, decoded);
    assert!(
        link_resp.ok,
        "link RPC must not fail with FK violation: {:?}",
        link_resp.error
    );
    let result: LinkResult = serde_json::from_value(link_resp.result.ok_or("missing result")?)?;
    assert!(result.linked);
    Ok(())
}

#[test]
fn format_filter_rejects_unrelated_files() {
    assert!(!matches_storage_format(
        Path::new("/tmp/notes.txt"),
        StorageFormat::Jsonl
    ));
    assert!(matches_storage_format(
        Path::new("/tmp/session.jsonl"),
        StorageFormat::Jsonl
    ));
    assert!(matches_storage_format(
        Path::new("/tmp/workspace.yaml"),
        StorageFormat::MarkdownYaml
    ));
    assert!(!matches_storage_format(
        Path::new("/tmp/other.yaml"),
        StorageFormat::MarkdownYaml
    ));
}
