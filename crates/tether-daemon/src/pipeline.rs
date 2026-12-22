//! Orchestrates incremental parsing, store ingestion, lease updates, and atomic `HEAD.md` writes.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use tether_compiler::{compile_head, render_rule_projection};
use tether_core::{BranchLease, Project, Session, TokenBudget};
use tether_parsers::{ParseError, ParserRegistry, StorageFormat};
use tether_store::{
    BranchLineage, DEFAULT_RECENT_TURNS_LIMIT, DEFAULT_SESSIONS_LIMIT, HeadSnapshotQuery,
    IngestCursor, Store, StoreError, read_codex_thread_meta, read_opencode_snapshot,
};
use thiserror::Error;

use crate::atomic::write_atomic;
use crate::config::{WatchRootConfig, WorktreeWatchConfig};
use crate::git::{GitError, ensure_info_exclude, inspect_worktree};

/// Maximum file size read during passive local transcript ingestion (64 MiB).
const MAX_TRANSCRIPT_BYTES: u64 = 64 * 1024 * 1024;

/// Maximum directory recursion depth when scanning harness log roots.
const MAX_SCAN_DEPTH: usize = 6;

/// Relative path of the compiled head file inside each managed worktree.
pub const HEAD_REL_PATH: &str = ".tether/HEAD.md";

/// Errors returned during passive ingestion or worktree compilation.
#[derive(Debug, Error)]
pub enum PipelineError {
    #[error("I/O error: {0}")]
    Io(#[from] io::Error),
    #[error("store error: {0}")]
    Store(#[from] StoreError),
    #[error("parse error: {0}")]
    Parse(#[from] ParseError),
    #[error("git error: {0}")]
    Git(#[from] GitError),
    #[error("unknown harness surface: {0}")]
    UnknownSurface(String),
    #[error("store lock poisoned")]
    LockPoisoned,
}

/// Stateful coordinator connecting `tether-parsers`, `tether-store`, and `tether-compiler`.
pub struct Pipeline {
    store: Arc<Mutex<Store>>,
    registry: ParserRegistry,
    worktrees: Mutex<Vec<WorktreeWatchConfig>>,
}

impl Pipeline {
    /// Creates a new pipeline backed by `store` and registered `worktrees`.
    pub fn new(store: Arc<Mutex<Store>>, worktrees: Vec<WorktreeWatchConfig>) -> Self {
        Self {
            store,
            registry: ParserRegistry::with_defaults(),
            worktrees: Mutex::new(worktrees),
        }
    }

    /// Returns a snapshot of the configured worktrees managed by this pipeline.
    pub fn worktrees(&self) -> Vec<WorktreeWatchConfig> {
        self.worktrees
            .lock()
            .map(|guard| guard.clone())
            .unwrap_or_default()
    }

    /// Dynamically registers or updates a worktree and its rule projections.
    pub fn register_worktree(&self, wt_config: WorktreeWatchConfig) -> Result<(), PipelineError> {
        let mut guard = self
            .worktrees
            .lock()
            .map_err(|_| PipelineError::LockPoisoned)?;
        if let Some(existing) = guard
            .iter_mut()
            .find(|w| w.worktree_path == wt_config.worktree_path)
        {
            existing.projections = wt_config.projections;
        } else {
            guard.push(wt_config);
        }
        Ok(())
    }

    /// Incrementally parses and ingests a single harness transcript file.
    ///
    /// Resets the cursor to byte offset 0 when log rotation or truncation shrinks the file
    /// below the stored cursor, relying on `(surface, external_id)` + `(session_id, seq)`
    /// idempotency in `tether-store`.
    pub fn ingest_file(&self, surface_id: &str, path: &Path) -> Result<usize, PipelineError> {
        let adapter = self
            .registry
            .get(surface_id)
            .ok_or_else(|| PipelineError::UnknownSurface(surface_id.to_string()))?;

        let meta = fs::metadata(path)?;
        if !meta.is_file() || meta.len() > MAX_TRANSCRIPT_BYTES {
            return Ok(0);
        }

        let file_len = meta.len();
        let mtime_ns = metadata_mtime_ns(&meta);
        let source_key = format!("{surface_id}:{}", path.to_string_lossy());

        let existing_cursor = {
            let store = self.store.lock().map_err(|_| PipelineError::LockPoisoned)?;
            store.get_cursor(&source_key)?
        };

        let (start_offset, start_seq) = match existing_cursor {
            Some(cursor) if file_len == cursor.byte_offset && mtime_ns == cursor.mtime_ns => {
                return Ok(0);
            }
            Some(cursor) if file_len < cursor.byte_offset => {
                // Log rotated or truncated: re-read from offset 0 idempotently.
                (0, 0)
            }
            Some(cursor) => (cursor.byte_offset, cursor.last_seq),
            None => (0, 0),
        };

        let bytes = fs::read(path)?;
        let batch =
            parse_file_for_surface(surface_id, adapter, path, &bytes, start_offset, start_seq)?;
        if batch.turns.is_empty() && batch.next_offset == start_offset {
            return Ok(0);
        }

        let external_id = batch
            .session_meta
            .external_id
            .clone()
            .or_else(|| resolve_fallback_external_id(surface_id, path, &bytes))
            .unwrap_or_else(|| {
                path.file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("unknown")
                    .to_string()
            });
        let now = unix_now_secs();
        let created_at = batch.session_meta.created_at.unwrap_or(now);
        let updated_at = batch.session_meta.updated_at.unwrap_or(created_at);

        let mut branch = batch.session_meta.branch;
        let mut worktree_path = batch.session_meta.worktree_path;
        if surface_id == "codex" && (branch.is_none() || worktree_path.is_none()) {
            let state_db = find_codex_state_db(path);
            if let Some(meta) = state_db
                .as_deref()
                .and_then(|db| read_codex_thread_meta(db, &external_id).ok().flatten())
            {
                if branch.is_none() {
                    branch = meta.git_branch;
                }
                if worktree_path.is_none() {
                    worktree_path = meta.cwd;
                }
            }
        }

        let mut store = self.store.lock().map_err(|_| PipelineError::LockPoisoned)?;

        let project_id = resolve_or_register_project(&mut store, worktree_path.as_deref(), now);

        let session = Session {
            session_id: format!("{surface_id}:{external_id}"),
            project_id,
            surface: surface_id.to_string(),
            external_id,
            branch,
            worktree_path,
            title: batch.session_meta.title,
            created_at,
            updated_at,
        };

        let cursor = IngestCursor {
            source_key,
            surface: surface_id.to_string(),
            byte_offset: batch.next_offset,
            last_seq: batch.next_seq,
            mtime_ns,
            updated_at: now,
        };

        let summary = store.ingest_turns_with_cursor(&session, &batch.turns, Some(&cursor))?;
        Ok(summary.turns_written)
    }

    /// Scans a configured harness watch root and ingests any matching transcript files or SQLite DBs.
    pub fn scan_watch_root(&self, watch_root: &WatchRootConfig) -> usize {
        let Some(adapter) = self.registry.get(&watch_root.surface_id) else {
            return 0;
        };
        let format = adapter.capability().format;
        if !watch_root.root.exists() {
            return 0;
        }
        if format == StorageFormat::Sqlite && watch_root.surface_id == "opencode" {
            match self.ingest_opencode_db(&watch_root.root) {
                Ok(written) => return written,
                Err(err) => {
                    tracing::warn!(
                        surface = "opencode",
                        path = %watch_root.root.display(),
                        error = %err,
                        "skipping unreadable opencode.db"
                    );
                    return 0;
                }
            }
        }

        let mut files = Vec::new();
        collect_matching_files(
            &watch_root.surface_id,
            &watch_root.root,
            format,
            0,
            &mut files,
        );

        let mut total_written = 0usize;
        for path in files {
            match self.ingest_file(&watch_root.surface_id, &path) {
                Ok(written) => total_written += written,
                Err(err) => {
                    tracing::warn!(
                        surface = %watch_root.surface_id,
                        path = %path.display(),
                        error = %err,
                        "skipping unreadable or malformed transcript file"
                    );
                }
            }
        }
        total_written
    }

    /// Updates `branch_leases`, ensures `info/exclude`, and atomically writes `.tether/HEAD.md`
    /// plus any enabled always-on rule projections for `wt_config`.
    pub fn refresh_worktree(
        &self,
        wt_config: &WorktreeWatchConfig,
    ) -> Result<PathBuf, PipelineError> {
        let info = inspect_worktree(&wt_config.worktree_path)?;
        let now = unix_now_secs();
        let worktree_str = info.worktree_root.to_string_lossy().into_owned();

        let snapshot = {
            let mut store = self.store.lock().map_err(|_| PipelineError::LockPoisoned)?;

            let project = Project {
                project_id: info.project_id.clone(),
                name: info.repo_name.clone(),
                repo_root: Some(info.git_common_dir.to_string_lossy().into_owned()),
                default_branch: info.default_branch.clone(),
                created_at: now,
            };
            store.upsert_project(&project)?;

            let lease = BranchLease {
                project_id: info.project_id.clone(),
                worktree_path: worktree_str.clone(),
                branch: info.git_state.branch.clone(),
                dirty_files: info.git_state.dirty_files.clone(),
                updated_at: now,
            };
            store.upsert_branch_lease(&lease)?;

            let query = HeadSnapshotQuery {
                lineage: BranchLineage {
                    project_id: Some(info.project_id.clone()),
                    current_branch: info.git_state.branch.clone(),
                    default_branch: info.default_branch.clone(),
                    merged_ancestors: info.merged_ancestors.clone(),
                },
                current_worktree_path: Some(worktree_str),
                current_dirty_files: info.git_state.dirty_files.clone(),
                recent_turns_limit: DEFAULT_RECENT_TURNS_LIMIT,
                sessions_limit: DEFAULT_SESSIONS_LIMIT,
            };
            store.load_head_snapshot(&query)?
        };

        let mut exclude_patterns: Vec<&str> = Vec::with_capacity(1 + wt_config.projections.len());
        exclude_patterns.push(HEAD_REL_PATH);
        for spec in &wt_config.projections {
            exclude_patterns.push(&spec.relative_path);
        }
        ensure_info_exclude(&info.git_common_dir, &exclude_patterns)?;

        let compiled = compile_head(&snapshot, &info.git_state, TokenBudget::default());
        let head_path = info.worktree_root.join(HEAD_REL_PATH);
        write_atomic(&head_path, compiled.as_bytes())?;

        for spec in &wt_config.projections {
            let projected = render_rule_projection(&compiled, spec.target);
            let target_path = info.worktree_root.join(&spec.relative_path);
            write_atomic(&target_path, projected.as_bytes())?;
        }

        Ok(head_path)
    }

    /// Reads OpenCode `opencode.db` read-only and ingests v2-primary / v1-fallback sessions (`OD-05`).
    pub fn ingest_opencode_db(&self, db_path: &Path) -> Result<usize, PipelineError> {
        let snap = read_opencode_snapshot(db_path)?;
        let dump = tether_parsers::opencode::OpenCodeDump {
            sessions_v2: snap
                .sessions_v2
                .into_iter()
                .map(|s| tether_parsers::opencode::OpenCodeSessionRow {
                    id: s.id,
                    directory: s.directory,
                    title: s.title,
                    time_created: s.time_created,
                    time_updated: s.time_updated,
                })
                .collect(),
            messages_v2: snap
                .messages_v2
                .into_iter()
                .map(|m| tether_parsers::opencode::OpenCodeMessageV2Row {
                    id: m.id,
                    session_id: m.session_id,
                    msg_type: m.msg_type,
                    seq: m.seq,
                    time_created: m.time_created,
                    time_updated: m.time_updated,
                    data: m.data,
                })
                .collect(),
            parts_v2: snap
                .parts_v2
                .into_iter()
                .map(|p| tether_parsers::opencode::OpenCodePartV2Row {
                    message_id: p.message_id,
                    session_id: p.session_id,
                    ordinal: p.ordinal,
                    part_type: p.part_type,
                    call_id: p.call_id,
                    time_created: p.time_created,
                    time_updated: p.time_updated,
                    data: p.data,
                })
                .collect(),
            sessions_v1: snap
                .sessions_v1
                .into_iter()
                .map(|s| tether_parsers::opencode::OpenCodeSessionRow {
                    id: s.id,
                    directory: s.directory,
                    title: s.title,
                    time_created: s.time_created,
                    time_updated: s.time_updated,
                })
                .collect(),
            messages_v1: snap
                .messages_v1
                .into_iter()
                .map(|m| tether_parsers::opencode::OpenCodeMessageV1Row {
                    id: m.id,
                    session_id: m.session_id,
                    time_created: m.time_created,
                    time_updated: m.time_updated,
                    data: m.data,
                })
                .collect(),
            parts_v1: snap
                .parts_v1
                .into_iter()
                .map(|p| tether_parsers::opencode::OpenCodePartV1Row {
                    id: p.id,
                    message_id: p.message_id,
                    session_id: p.session_id,
                    time_created: p.time_created,
                    time_updated: p.time_updated,
                    data: p.data,
                })
                .collect(),
        };
        let batches = tether_parsers::opencode::parse_dump(&dump)?;
        let now = unix_now_secs();
        let mut store = self.store.lock().map_err(|_| PipelineError::LockPoisoned)?;
        let mut total_written = 0usize;
        for batch in batches {
            let Some(external_id) = batch.session_meta.external_id.clone() else {
                continue;
            };
            let project_id = resolve_or_register_project(
                &mut store,
                batch.session_meta.worktree_path.as_deref(),
                now,
            );
            let created_at = batch.session_meta.created_at.unwrap_or(now);
            let updated_at = batch.session_meta.updated_at.unwrap_or(created_at);
            let session = Session {
                session_id: format!("opencode:{external_id}"),
                project_id,
                surface: "opencode".to_string(),
                external_id,
                branch: batch.session_meta.branch,
                worktree_path: batch.session_meta.worktree_path,
                title: batch.session_meta.title,
                created_at,
                updated_at,
            };
            let summary = store.ingest_turns_with_cursor(&session, &batch.turns, None)?;
            total_written += summary.turns_written;
        }
        Ok(total_written)
    }

    /// Prunes expired sibling worktree leases older than `max_age_secs`.
    pub fn prune_stale_leases(&self, max_age_secs: i64) -> usize {
        let cutoff = unix_now_secs().saturating_sub(max_age_secs);
        let Ok(mut store) = self.store.lock() else {
            return 0;
        };
        store.prune_stale_leases(cutoff).unwrap_or(0)
    }

    /// Refreshes every registered worktree, logging warnings for corrupt or missing worktrees
    /// without aborting the daemon (`design.md` §4).
    pub fn refresh_all_worktrees(&self) {
        let _ = self.prune_stale_leases(86_400);
        for wt in self.worktrees() {
            if let Err(err) = self.refresh_worktree(&wt) {
                tracing::warn!(
                    worktree = %wt.worktree_path.display(),
                    error = %err,
                    "skipping worktree refresh"
                );
            }
        }
    }
}

/// Checks whether `path` matches the file pattern expected by `format`.
pub fn matches_storage_format(path: &Path, format: StorageFormat) -> bool {
    let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
        return false;
    };
    match format {
        StorageFormat::Jsonl => name.ends_with(".jsonl"),
        StorageFormat::JsonlZst => name.ends_with(".jsonl") || name.ends_with(".jsonl.zst"),
        StorageFormat::MarkdownYaml => name == "workspace.yaml",
        StorageFormat::Sqlite | StorageFormat::HttpIngest => false,
    }
}

/// Checks whether a path should be ingested for a specific harness surface.
pub fn should_ingest_path(surface_id: &str, path: &Path, format: StorageFormat) -> bool {
    let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
        return false;
    };
    if surface_id == "antigravity" && name == "transcript_full.jsonl" {
        return false;
    }
    matches_storage_format(path, format)
}

fn parse_file_for_surface(
    surface_id: &str,
    adapter: &dyn tether_parsers::HarnessIngestAdapter,
    path: &Path,
    bytes: &[u8],
    start_offset: u64,
    start_seq: u64,
) -> Result<tether_parsers::ParseBatch, ParseError> {
    match surface_id {
        "copilot-cli" => {
            let checkpoints = path
                .parent()
                .map(|dir| dir.join("checkpoints").join("index.md"))
                .and_then(|cp| fs::read(cp).ok());
            tether_parsers::copilot_cli::parse_session(bytes, checkpoints.as_deref())
        }
        "command-code" => {
            let meta_path = path.with_extension("meta.json");
            let sidecar = fs::read(meta_path).ok().and_then(|meta_bytes| {
                tether_parsers::command_code::parse_meta_json(&meta_bytes).ok()
            });
            tether_parsers::command_code::parse_bytes(
                bytes,
                start_offset,
                start_seq,
                sidecar.as_ref(),
            )
        }
        _ => adapter.parse_bytes(bytes, start_offset, start_seq),
    }
}

fn resolve_fallback_external_id(surface_id: &str, path: &Path, bytes: &[u8]) -> Option<String> {
    match surface_id {
        "antigravity" => extract_antigravity_conversation_id(path),
        "codex" => extract_codex_session_meta_id(bytes),
        _ => None,
    }
}

fn extract_antigravity_conversation_id(path: &Path) -> Option<String> {
    let parts: Vec<&str> = path
        .components()
        .filter_map(|c| c.as_os_str().to_str())
        .collect();
    // Pattern: .../brain/<conversation-id>/.system_generated/logs/transcript.jsonl
    let brain_pos = parts.iter().rposition(|seg| *seg == "brain")?;
    let conv_id = *parts.get(brain_pos + 1)?;
    (!conv_id.is_empty()).then(|| conv_id.to_string())
}

fn extract_codex_session_meta_id(bytes: &[u8]) -> Option<String> {
    let first_line = bytes.split(|b| *b == b'\n').next()?;
    let value: serde_json::Value = serde_json::from_slice(first_line).ok()?;
    if value.get("type").and_then(serde_json::Value::as_str) != Some("session_meta") {
        return None;
    }
    value
        .get("payload")
        .and_then(|p| p.get("id"))
        .and_then(serde_json::Value::as_str)
        .filter(|id| !id.is_empty())
        .map(str::to_string)
}

fn collect_matching_files(
    surface_id: &str,
    dir: &Path,
    format: StorageFormat,
    depth: usize,
    out: &mut Vec<PathBuf>,
) {
    if depth > MAX_SCAN_DEPTH {
        return;
    }
    if dir.is_file() {
        if should_ingest_path(surface_id, dir, format) {
            out.push(dir.to_path_buf());
        }
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_matching_files(surface_id, &path, format, depth + 1, out);
        } else if should_ingest_path(surface_id, &path, format) {
            out.push(path);
        }
    }
}

fn resolve_or_register_project(
    store: &mut Store,
    worktree_path: Option<&str>,
    now: i64,
) -> Option<String> {
    let wt = worktree_path?;
    let info = inspect_worktree(Path::new(wt)).ok()?;
    let common_str = info.git_common_dir.to_string_lossy().into_owned();
    if let Ok(Some(existing)) = store.find_project_by_git_common_dir(&common_str) {
        return Some(existing.project_id);
    }
    let project = Project {
        project_id: info.project_id.clone(),
        name: info.repo_name,
        repo_root: Some(common_str),
        default_branch: info.default_branch,
        created_at: now,
    };
    if store.upsert_project(&project).is_ok() {
        Some(project.project_id)
    } else {
        None
    }
}

fn find_codex_state_db(rollout_path: &Path) -> Option<PathBuf> {
    for ancestor in rollout_path.ancestors() {
        if ancestor.file_name().and_then(|n| n.to_str()) == Some(".codex") {
            let candidate = ancestor.join("state_5.sqlite");
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

fn metadata_mtime_ns(meta: &fs::Metadata) -> i64 {
    meta.modified()
        .ok()
        .and_then(|ts| ts.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |d| i64::try_from(d.as_nanos()).unwrap_or(i64::MAX))
}

fn unix_now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
}

#[cfg(test)]
mod tests {
    use std::process::Command;
    use std::sync::atomic::{AtomicU64, Ordering};

    use tether_compiler::RuleProjectionTarget;

    use super::*;
    use crate::config::ProjectionSpec;

    static COUNTER: AtomicU64 = AtomicU64::new(0);

    struct TempDir {
        path: PathBuf,
    }

    impl TempDir {
        fn new(prefix: &str) -> io::Result<Self> {
            let seq = COUNTER.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "tether-daemon-pipeline-{prefix}-{}-{seq}",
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

    #[test]
    fn pipeline_ingests_incrementally_recovers_truncation_and_writes_head_and_projection()
    -> Result<(), Box<dyn std::error::Error>> {
        let dir = TempDir::new("e2e")?;
        let repo = dir.path().join("repo");
        fs::create_dir_all(&repo)?;
        git(&repo, &["init", "-b", "main"])?;
        fs::write(repo.join("Cargo.toml"), "[package]\nname = \"demo\"\n")?;
        git(&repo, &["add", "Cargo.toml"])?;
        git(&repo, &["commit", "-m", "init"])?;

        let log_dir = dir.path().join("claude-logs");
        fs::create_dir_all(&log_dir)?;
        let log_file = log_dir.join("sess-demo.jsonl");
        let repo_str = repo.to_string_lossy();

        let line1 = format!(
            "{{\"type\":\"user\",\"sessionId\":\"sess-demo\",\"cwd\":\"{repo_str}\",\"gitBranch\":\"main\",\"timestamp\":\"2026-12-17T10:00:00Z\",\"message\":{{\"role\":\"user\",\"content\":\"Fix daemon pipeline\"}}}}\n"
        );
        let line2 = format!(
            "{{\"type\":\"assistant\",\"sessionId\":\"sess-demo\",\"cwd\":\"{repo_str}\",\"gitBranch\":\"main\",\"timestamp\":\"2026-12-17T10:00:05Z\",\"message\":{{\"role\":\"assistant\",\"content\":\"Implemented incremental ingestion.\"}}}}\n"
        );
        fs::write(&log_file, &line1)?;

        let store = Arc::new(Mutex::new(Store::open(dir.path().join("tether.db"))?));
        let wt_cfg = WorktreeWatchConfig {
            worktree_path: repo.clone(),
            projections: vec![ProjectionSpec {
                relative_path: ".agents/rules/tether-head.md".to_string(),
                target: RuleProjectionTarget::Antigravity,
            }],
        };
        let pipeline = Pipeline::new(Arc::clone(&store), vec![wt_cfg.clone()]);

        // First ingest writes turn 0.
        let written1 = pipeline.ingest_file("claude-code", &log_file)?;
        assert_eq!(written1, 1);

        // Unchanged file is a no-op.
        let written_noop = pipeline.ingest_file("claude-code", &log_file)?;
        assert_eq!(written_noop, 0);

        // Appending a second line ingests only turn 1.
        fs::write(&log_file, format!("{line1}{line2}"))?;
        let written2 = pipeline.ingest_file("claude-code", &log_file)?;
        assert_eq!(written2, 1);

        // Truncating the file back to line1 resets cursor to 0 without duplicating rows.
        fs::write(&log_file, &line1)?;
        let written_trunc = pipeline.ingest_file("claude-code", &log_file)?;
        assert_eq!(written_trunc, 0);

        // Refresh worktree writes atomic HEAD.md + Antigravity projection + info/exclude.
        let head_path = pipeline.refresh_worktree(&wt_cfg)?;
        let head_md = fs::read_to_string(&head_path)?;
        assert!(head_md.contains("Fix daemon pipeline"));
        assert!(head_md.contains("main"));

        let projection_path = repo.join(".agents/rules/tether-head.md");
        let projection_md = fs::read_to_string(&projection_path)?;
        assert!(projection_md.starts_with("---\ntrigger: always_on\n---\n"));
        assert!(projection_md.contains(&head_md));

        // Verify git status stays clean because info/exclude hides both files.
        let refreshed = inspect_worktree(&repo)?;
        assert!(refreshed.git_state.untracked_files.is_empty());
        assert!(!repo.join(".gitignore").exists());
        Ok(())
    }
}
