//! Debounced `notify` filesystem and git worktree watcher driving the ingestion pipeline.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use notify::{Event, RecommendedWatcher, RecursiveMode, Watcher};
use thiserror::Error;
use tokio::sync::{mpsc, watch};

use tether_parsers::ParserRegistry;

use crate::config::WatchRootConfig;
use crate::pipeline::{HEAD_REL_PATH, Pipeline, should_ingest_path};

/// Upper bound on queued raw filesystem events before backpressure coalescing.
const WATCH_EVENT_CHANNEL_CAPACITY: usize = 256;

/// Errors returned while initializing the OS filesystem watcher.
#[derive(Debug, Error)]
pub enum WatcherError {
    #[error("notify watcher error: {0}")]
    Notify(#[from] notify::Error),
}

#[derive(Debug, Clone)]
enum WatchEvent {
    TranscriptChanged { surface_id: String, path: PathBuf },
    WorktreeChanged,
}

/// Runs the debounced watcher loop until `shutdown` signals `true`.
///
/// Performs an initial scan + worktree compilation on startup, coalesces bursty filesystem
/// and HTTP ingest events over `debounce`, and flushes pending work on clean shutdown.
pub async fn run_watcher(
    pipeline: Arc<Pipeline>,
    watch_roots: Vec<WatchRootConfig>,
    debounce: Duration,
    mut ingest_notify_rx: mpsc::Receiver<()>,
    mut shutdown: watch::Receiver<bool>,
) -> Result<(), WatcherError> {
    // Initial sync ensures `.tether/HEAD.md` is fresh immediately on daemon startup.
    for root in &watch_roots {
        let _ = pipeline.scan_watch_root(root);
    }
    pipeline.refresh_all_worktrees();

    let (tx, mut rx) = mpsc::channel::<WatchEvent>(WATCH_EVENT_CHANNEL_CAPACITY);
    let roots_for_cb = watch_roots.clone();
    let ignored_suffixes = collect_ignored_suffixes(&pipeline);
    let registry = ParserRegistry::with_defaults();

    let mut watcher = RecommendedWatcher::new(
        move |res: Result<Event, notify::Error>| {
            let Ok(event) = res else {
                return;
            };
            for path in event.paths {
                if is_self_managed_path(&path, &ignored_suffixes) {
                    continue;
                }
                if let Some(surface_id) = match_watch_root(&path, &roots_for_cb) {
                    let Some(target_path) = resolve_watch_target(surface_id, &path, &registry)
                    else {
                        continue;
                    };
                    let _ = tx.try_send(WatchEvent::TranscriptChanged {
                        surface_id: surface_id.to_string(),
                        path: target_path,
                    });
                } else {
                    let _ = tx.try_send(WatchEvent::WorktreeChanged);
                }
            }
        },
        notify::Config::default(),
    )?;

    for root in &watch_roots {
        if root.root.exists()
            && let Err(err) = watcher.watch(&root.root, RecursiveMode::Recursive)
        {
            tracing::warn!(
                surface = %root.surface_id,
                path = %root.root.display(),
                error = %err,
                "failed to watch harness root"
            );
        }
    }

    for wt in pipeline.worktrees() {
        if wt.worktree_path.exists()
            && let Err(err) = watcher.watch(&wt.worktree_path, RecursiveMode::Recursive)
        {
            tracing::warn!(
                worktree = %wt.worktree_path.display(),
                error = %err,
                "failed to watch git worktree"
            );
        }
    }

    let mut pending_files: BTreeSet<(String, PathBuf)> = BTreeSet::new();
    let mut needs_refresh = false;
    let mut flush_timer = Box::pin(tokio::time::sleep(Duration::from_secs(3600)));
    let mut timer_armed = false;

    loop {
        tokio::select! {
            changed = shutdown.changed() => {
                if changed.is_err() || *shutdown.borrow() {
                    flush_pending(&pipeline, &mut pending_files, &mut needs_refresh);
                    break;
                }
            }
            maybe_event = rx.recv() => {
                match maybe_event {
                    Some(WatchEvent::TranscriptChanged { surface_id, path }) => {
                        pending_files.insert((surface_id, path));
                        needs_refresh = true;
                        flush_timer.as_mut().reset(tokio::time::Instant::now() + debounce);
                        timer_armed = true;
                    }
                    Some(WatchEvent::WorktreeChanged) => {
                        needs_refresh = true;
                        flush_timer.as_mut().reset(tokio::time::Instant::now() + debounce);
                        timer_armed = true;
                    }
                    None => {
                        flush_pending(&pipeline, &mut pending_files, &mut needs_refresh);
                        break;
                    }
                }
            }
            maybe_http = ingest_notify_rx.recv() => {
                if maybe_http.is_some() {
                    needs_refresh = true;
                    flush_timer.as_mut().reset(tokio::time::Instant::now() + debounce);
                    timer_armed = true;
                }
            }
            () = &mut flush_timer, if timer_armed => {
                timer_armed = false;
                flush_pending(&pipeline, &mut pending_files, &mut needs_refresh);
            }
        }
    }

    drop(watcher);
    Ok(())
}

fn flush_pending(
    pipeline: &Pipeline,
    pending_files: &mut BTreeSet<(String, PathBuf)>,
    needs_refresh: &mut bool,
) {
    let files = std::mem::take(pending_files);
    for (surface_id, path) in files {
        let result = if surface_id == "opencode"
            && path.extension().and_then(|e| e.to_str()) == Some("db")
        {
            pipeline.ingest_opencode_db(&path)
        } else {
            pipeline.ingest_file(&surface_id, &path)
        };
        if let Err(err) = result {
            tracing::warn!(
                surface = %surface_id,
                path = %path.display(),
                error = %err,
                "debounced transcript ingest failed"
            );
        }
    }
    if *needs_refresh {
        *needs_refresh = false;
        pipeline.refresh_all_worktrees();
    }
}

fn match_watch_root<'a>(path: &Path, roots: &'a [WatchRootConfig]) -> Option<&'a str> {
    roots
        .iter()
        .find(|root| path.starts_with(&root.root))
        .map(|root| root.surface_id.as_str())
}

fn resolve_watch_target(
    surface_id: &str,
    path: &Path,
    registry: &ParserRegistry,
) -> Option<PathBuf> {
    let adapter = registry.get(surface_id)?;
    let format = adapter.capability().format;
    if should_ingest_path(surface_id, path, format) {
        return Some(path.to_path_buf());
    }
    if surface_id == "copilot-cli"
        && path.file_name().and_then(|n| n.to_str()) == Some("index.md")
        && let Some(ws) = path
            .parent()
            .filter(|p| p.file_name().and_then(|n| n.to_str()) == Some("checkpoints"))
            .and_then(Path::parent)
            .map(|dir| dir.join("workspace.yaml"))
        && ws.is_file()
    {
        return Some(ws);
    }
    if surface_id == "opencode" && path.extension().and_then(|e| e.to_str()) == Some("db") {
        return Some(path.to_path_buf());
    }
    None
}

fn collect_ignored_suffixes(pipeline: &Pipeline) -> Vec<PathBuf> {
    let mut suffixes = vec![PathBuf::from(HEAD_REL_PATH)];
    for wt in pipeline.worktrees() {
        for spec in &wt.projections {
            suffixes.push(PathBuf::from(&spec.relative_path));
        }
    }
    suffixes
}

fn is_self_managed_path(path: &Path, ignored_suffixes: &[PathBuf]) -> bool {
    if let Some(name) = path.file_name().and_then(|n| n.to_str())
        && name.contains(".tether-tmp-")
    {
        return true;
    }
    if path.components().any(|comp| comp.as_os_str() == ".tether") {
        return true;
    }
    if path.ends_with(Path::new("info/exclude")) {
        return true;
    }
    ignored_suffixes.iter().any(|suffix| path.ends_with(suffix))
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::io;
    use std::process::Command;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicU64, Ordering};

    use tether_store::Store;

    use super::*;
    use crate::config::WorktreeWatchConfig;

    static COUNTER: AtomicU64 = AtomicU64::new(0);

    struct TempDir {
        path: PathBuf,
    }

    impl TempDir {
        fn new(prefix: &str) -> io::Result<Self> {
            let seq = COUNTER.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "tether-daemon-watcher-{prefix}-{}-{seq}",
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

    #[tokio::test]
    async fn debounced_watcher_ingests_new_transcript_and_rewrites_head_atomically()
    -> Result<(), Box<dyn std::error::Error>> {
        let dir = TempDir::new("debounce")?;
        let repo = dir.path().join("repo");
        let log_dir = dir.path().join("claude");
        fs::create_dir_all(&repo)?;
        fs::create_dir_all(&log_dir)?;

        git(&repo, &["init", "-b", "main"])?;
        fs::write(repo.join("README.md"), "hello\n")?;
        git(&repo, &["add", "README.md"])?;
        git(&repo, &["commit", "-m", "init"])?;

        let store = Arc::new(Mutex::new(Store::open(dir.path().join("tether.db"))?));
        let pipeline = Arc::new(Pipeline::new(
            Arc::clone(&store),
            vec![WorktreeWatchConfig {
                worktree_path: repo.clone(),
                projections: Vec::new(),
            }],
        ));
        let watch_roots = vec![WatchRootConfig {
            surface_id: "claude-code".to_string(),
            root: log_dir.clone(),
        }];

        let (_ingest_tx, ingest_rx) = mpsc::channel(16);
        let (shutdown_tx, shutdown_rx) = watch::channel(false);

        let handle = tokio::spawn(run_watcher(
            Arc::clone(&pipeline),
            watch_roots,
            Duration::from_millis(50),
            ingest_rx,
            shutdown_rx,
        ));

        // Wait for initial HEAD.md creation.
        let head_path = repo.join(HEAD_REL_PATH);
        for _ in 0..40 {
            if head_path.exists() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        assert!(head_path.exists());

        // Write a new transcript file and verify debounced ingest updates HEAD.md.
        let repo_str = repo.to_string_lossy();
        let line = format!(
            "{{\"type\":\"user\",\"sessionId\":\"sess-watch\",\"cwd\":\"{repo_str}\",\"gitBranch\":\"main\",\"timestamp\":\"2026-12-17T10:15:00Z\",\"message\":{{\"role\":\"user\",\"content\":\"Live watcher debounce works\"}}}}\n"
        );
        fs::write(log_dir.join("sess-watch.jsonl"), line)?;

        let mut updated = false;
        for _ in 0..40 {
            if let Ok(content) = fs::read_to_string(&head_path)
                && content.contains("Live watcher debounce works")
            {
                updated = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert!(updated, "HEAD.md was not updated by debounced watcher");

        let _ = shutdown_tx.send(true);
        handle.await??;
        Ok(())
    }
}
