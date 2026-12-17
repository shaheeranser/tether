//! Crash-safe atomic file writer using same-directory temp files, `fsync`, and `rename`.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

#[cfg(unix)]
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Atomically writes `contents` to `path` via a same-directory temp file, `fsync`, and `rename`.
///
/// Creates missing parent directories automatically. Never leaves a partially written target file.
pub fn write_atomic(path: &Path, contents: &[u8]) -> io::Result<()> {
    write_atomic_impl(path, contents, None)
}

/// Atomically writes `contents` to `path` with explicit Unix permissions (e.g. `0o600`).
pub fn write_atomic_with_mode(path: &Path, contents: &[u8], mode: u32) -> io::Result<()> {
    write_atomic_impl(path, contents, Some(mode))
}

fn write_atomic_impl(path: &Path, contents: &[u8], mode: Option<u32>) -> io::Result<()> {
    let parent = match path.parent() {
        Some(dir) if !dir.as_os_str().is_empty() => dir,
        _ => Path::new("."),
    };
    fs::create_dir_all(parent)?;

    let temp_path = unique_temp_path(parent, path)?;
    let write_result = (|| -> io::Result<()> {
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        if let Some(file_mode) = mode {
            options.mode(file_mode);
        }

        let mut file = options.open(&temp_path)?;
        #[cfg(unix)]
        if let Some(file_mode) = mode {
            // Re-apply permissions explicitly so process umask cannot widen or alter the mode.
            file.set_permissions(fs::Permissions::from_mode(file_mode))?;
        }
        file.write_all(contents)?;
        file.sync_all()?;
        drop(file);

        fs::rename(&temp_path, path)?;
        sync_directory(parent);
        Ok(())
    })();

    if write_result.is_err() {
        let _ = fs::remove_file(&temp_path);
    }
    write_result
}

fn unique_temp_path(parent: &Path, target: &Path) -> io::Result<PathBuf> {
    let file_name = target
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidInput, "target path has no file name")
        })?;
    let seq = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let pid = std::process::id();
    Ok(parent.join(format!(".{file_name}.tether-tmp-{pid}-{seq}")))
}

/// Best-effort directory `fsync` so the rename entry is durable across power loss.
fn sync_directory(dir: &Path) {
    if let Ok(handle) = File::open(dir) {
        let _ = handle.sync_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_test_dir(prefix: &str) -> io::Result<PathBuf> {
        let seq = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "tether-daemon-atomic-{prefix}-{}-{seq}",
            std::process::id()
        ));
        fs::create_dir_all(&dir)?;
        Ok(dir)
    }

    #[test]
    fn write_atomic_creates_parents_replaces_content_and_leaves_no_temp_files()
    -> Result<(), Box<dyn std::error::Error>> {
        let root = temp_test_dir("replace")?;
        let target = root.join("nested").join("HEAD.md");

        write_atomic(&target, b"first version\n")?;
        assert_eq!(fs::read_to_string(&target)?, "first version\n");

        write_atomic(&target, b"second version\n")?;
        assert_eq!(fs::read_to_string(&target)?, "second version\n");

        let entries: Vec<String> = fs::read_dir(root.join("nested"))?
            .map(|entry| entry.map(|e| e.file_name().to_string_lossy().into_owned()))
            .collect::<Result<_, _>>()?;
        assert_eq!(entries, vec!["HEAD.md"]);

        let _ = fs::remove_dir_all(&root);
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn write_atomic_with_mode_enforces_owner_only_permissions()
    -> Result<(), Box<dyn std::error::Error>> {
        let root = temp_test_dir("mode")?;
        let target = root.join("ingest.token");

        write_atomic_with_mode(&target, b"secret-token", 0o600)?;
        let mode = fs::metadata(&target)?.permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);

        let _ = fs::remove_dir_all(&root);
        Ok(())
    }
}
