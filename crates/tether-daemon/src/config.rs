//! XDG path resolution, daemon configuration, and `0600` bearer-token management.

use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};

#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;

use tether_compiler::RuleProjectionTarget;
use tether_parsers::ParserRegistry;
use tether_store::Store;

use crate::atomic::write_atomic_with_mode;

/// Default localhost HTTP ingest port (`OD-06`).
pub const DEFAULT_HTTP_PORT: u16 = 7337;

/// Default debounce window for filesystem and git events (`M04-R3`).
pub const DEFAULT_DEBOUNCE_MS: u64 = 300;

/// Byte length of the generated 256-bit bearer token (`OD-06`).
const INGEST_TOKEN_BYTES: usize = 32;

/// An always-on harness rule file projected alongside `.tether/HEAD.md`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectionSpec {
    pub relative_path: String,
    pub target: RuleProjectionTarget,
}

/// Serializable representation of a persisted worktree registration (`worktrees.json`).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct PersistedProjection {
    relative_path: String,
    target: String,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct PersistedWorktree {
    worktree_path: PathBuf,
    #[serde(default)]
    projections: Vec<PersistedProjection>,
}

/// Resolves the default persisted worktrees registry path (`~/.config/tether/worktrees.json`).
pub fn default_worktrees_path() -> Option<PathBuf> {
    let xdg_config = std::env::var("XDG_CONFIG_HOME").ok();
    let home = std::env::var("HOME").ok();
    if let Some(config_home) = xdg_config.filter(|s| !s.is_empty()) {
        return Some(
            PathBuf::from(config_home)
                .join("tether")
                .join("worktrees.json"),
        );
    }
    let home = home.filter(|h| !h.is_empty())?;
    Some(
        PathBuf::from(home)
            .join(".config")
            .join("tether")
            .join("worktrees.json"),
    )
}

/// Maps a wire projection target name to [`RuleProjectionTarget`].
pub fn parse_projection_target(name: &str) -> RuleProjectionTarget {
    match name.trim().to_ascii_lowercase().as_str() {
        "antigravity" => RuleProjectionTarget::Antigravity,
        "cursor" => RuleProjectionTarget::Cursor,
        "kiro" => RuleProjectionTarget::Kiro,
        "copilot" => RuleProjectionTarget::Copilot,
        _ => RuleProjectionTarget::Plain,
    }
}

/// Returns the canonical wire name for a [`RuleProjectionTarget`].
pub const fn projection_target_name(target: RuleProjectionTarget) -> &'static str {
    match target {
        RuleProjectionTarget::Antigravity => "antigravity",
        RuleProjectionTarget::Cursor => "cursor",
        RuleProjectionTarget::Kiro => "kiro",
        RuleProjectionTarget::Copilot => "copilot",
        RuleProjectionTarget::Plain => "plain",
    }
}

/// Loads persisted worktree registrations from `path` (returns empty on missing file).
pub fn load_worktrees(path: &Path) -> Vec<WorktreeWatchConfig> {
    let Ok(text) = fs::read_to_string(path) else {
        return Vec::new();
    };
    let Ok(items) = serde_json::from_str::<Vec<PersistedWorktree>>(&text) else {
        tracing::warn!(path = %path.display(), "ignoring unreadable worktrees registry");
        return Vec::new();
    };
    items
        .into_iter()
        .map(|item| WorktreeWatchConfig {
            worktree_path: item.worktree_path,
            projections: item
                .projections
                .into_iter()
                .map(|p| ProjectionSpec {
                    relative_path: p.relative_path,
                    target: parse_projection_target(&p.target),
                })
                .collect(),
        })
        .collect()
}

/// Atomically saves registered worktrees to `path`.
pub fn save_worktrees(path: &Path, worktrees: &[WorktreeWatchConfig]) -> io::Result<()> {
    let items: Vec<PersistedWorktree> = worktrees
        .iter()
        .map(|wt| PersistedWorktree {
            worktree_path: wt.worktree_path.clone(),
            projections: wt
                .projections
                .iter()
                .map(|p| PersistedProjection {
                    relative_path: p.relative_path.clone(),
                    target: projection_target_name(p.target).to_string(),
                })
                .collect(),
        })
        .collect();
    let encoded = serde_json::to_string_pretty(&items)
        .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err))?;
    write_atomic_with_mode(path, format!("{encoded}\n").as_bytes(), 0o600)
}

/// Registered git worktree managed by `tetherd`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorktreeWatchConfig {
    pub worktree_path: PathBuf,
    pub projections: Vec<ProjectionSpec>,
}

/// Harness transcript directory or database root watched by `tetherd`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WatchRootConfig {
    pub surface_id: String,
    pub root: PathBuf,
}

/// Runtime configuration for `tetherd`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DaemonConfig {
    pub db_path: PathBuf,
    pub socket_path: PathBuf,
    pub http_port: u16,
    pub ingest_token_path: PathBuf,
    pub debounce_ms: u64,
    pub worktrees: Vec<WorktreeWatchConfig>,
    pub watch_roots: Vec<WatchRootConfig>,
}

impl DaemonConfig {
    /// Builds default XDG/home-based daemon configuration from the current environment.
    pub fn from_env() -> Option<Self> {
        let db_path = Store::default_db_path()?;
        let socket_path = default_socket_path()?;
        let ingest_token_path = default_ingest_token_path()?;
        let watch_roots = std::env::var("HOME")
            .ok()
            .filter(|h| !h.is_empty())
            .map(|home| discover_default_watch_roots(Path::new(&home)))
            .unwrap_or_default();

        Some(Self {
            db_path,
            socket_path,
            http_port: DEFAULT_HTTP_PORT,
            ingest_token_path,
            debounce_ms: DEFAULT_DEBOUNCE_MS,
            worktrees: Vec::new(),
            watch_roots,
        })
    }
}

/// Resolves the default UDS socket path (`$XDG_RUNTIME_DIR/tether/tetherd.sock` or `~/.tether/tetherd.sock`).
pub fn default_socket_path() -> Option<PathBuf> {
    let xdg_runtime = std::env::var("XDG_RUNTIME_DIR").ok();
    let home = std::env::var("HOME").ok();
    resolve_socket_path(xdg_runtime.as_deref(), home.as_deref())
}

/// Resolves the default bearer-token path (`$XDG_CONFIG_HOME/tether/ingest.token` or `~/.config/tether/ingest.token`).
pub fn default_ingest_token_path() -> Option<PathBuf> {
    let xdg_config = std::env::var("XDG_CONFIG_HOME").ok();
    let home = std::env::var("HOME").ok();
    resolve_ingest_token_path(xdg_config.as_deref(), home.as_deref())
}

/// Pure resolver for the UDS socket path.
pub fn resolve_socket_path(xdg_runtime_dir: Option<&str>, home: Option<&str>) -> Option<PathBuf> {
    if let Some(runtime_dir) = xdg_runtime_dir
        && !runtime_dir.is_empty()
    {
        return Some(
            PathBuf::from(runtime_dir)
                .join("tether")
                .join("tetherd.sock"),
        );
    }
    let home = home.filter(|h| !h.is_empty())?;
    Some(PathBuf::from(home).join(".tether").join("tetherd.sock"))
}

/// Pure resolver for the bearer-token file path (`OD-06`).
pub fn resolve_ingest_token_path(
    xdg_config_home: Option<&str>,
    home: Option<&str>,
) -> Option<PathBuf> {
    if let Some(config_home) = xdg_config_home
        && !config_home.is_empty()
    {
        return Some(
            PathBuf::from(config_home)
                .join("tether")
                .join("ingest.token"),
        );
    }
    let home = home.filter(|h| !h.is_empty())?;
    Some(
        PathBuf::from(home)
            .join(".config")
            .join("tether")
            .join("ingest.token"),
    )
}

/// Expands leading `~/` against `home` so discovery templates resolve without mutating global env.
pub fn expand_home_template(template: &str, home: &Path) -> PathBuf {
    if let Some(rest) = template.strip_prefix("~/") {
        home.join(rest)
    } else if template == "~" {
        home.to_path_buf()
    } else {
        PathBuf::from(template)
    }
}

/// Resolves default watch roots from `ParserRegistry` capabilities for `home`.
pub fn discover_default_watch_roots(home: &Path) -> Vec<WatchRootConfig> {
    let registry = ParserRegistry::with_defaults();
    let mut roots = Vec::new();
    for cap in registry.capabilities() {
        for template in cap.discovery_roots {
            roots.push(WatchRootConfig {
                surface_id: cap.surface_id.to_string(),
                root: expand_home_template(template, home),
            });
        }
    }
    roots
}

/// Renders a `systemd --user` unit file template for supervising `tetherd` (`OD-07`).
pub fn render_systemd_user_unit(binary_path: &Path) -> String {
    format!(
        "[Unit]\n\
         Description=Tether local context engine daemon\n\
         After=default.target\n\
         \n\
         [Service]\n\
         Type=simple\n\
         ExecStart={}\n\
         Restart=on-failure\n\
         RestartSec=2\n\
         StandardOutput=journal\n\
         StandardError=journal\n\
         \n\
         [Install]\n\
         WantedBy=default.target\n",
        binary_path.display()
    )
}

/// Loads an existing bearer token from `path` or generates a new 256-bit hex token with mode `0600`.
pub fn load_or_create_ingest_token(path: &Path) -> io::Result<String> {
    match fs::read_to_string(path) {
        Ok(existing) => {
            let trimmed = existing.trim();
            if !trimmed.is_empty() {
                #[cfg(unix)]
                {
                    let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o600));
                }
                return Ok(trimmed.to_string());
            }
        }
        Err(err) if err.kind() == io::ErrorKind::NotFound => {}
        Err(err) => return Err(err),
    }

    let token = generate_random_hex_token()?;
    write_atomic_with_mode(path, format!("{token}\n").as_bytes(), 0o600)?;
    Ok(token)
}

fn generate_random_hex_token() -> io::Result<String> {
    let mut raw = [0u8; INGEST_TOKEN_BYTES];
    let mut urandom = File::open("/dev/urandom")?;
    urandom.read_exact(&mut raw)?;
    Ok(encode_hex_lower(&raw))
}

fn encode_hex_lower(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &byte in bytes {
        out.push(HEX[usize::from(byte >> 4)] as char);
        out.push(HEX[usize::from(byte & 0x0f)] as char);
    }
    out
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU64, Ordering};

    use super::*;

    static TEST_COUNTER: AtomicU64 = AtomicU64::new(0);

    fn temp_dir(prefix: &str) -> io::Result<PathBuf> {
        let seq = TEST_COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "tether-daemon-config-{prefix}-{}-{seq}",
            std::process::id()
        ));
        fs::create_dir_all(&dir)?;
        Ok(dir)
    }

    #[test]
    fn xdg_path_resolvers_prefer_xdg_and_fall_back_to_home() {
        assert_eq!(
            resolve_socket_path(Some("/run/user/1000"), Some("/workspace/acct")),
            Some(PathBuf::from("/run/user/1000/tether/tetherd.sock"))
        );
        assert_eq!(
            resolve_socket_path(None, Some("/workspace/acct")),
            Some(PathBuf::from("/workspace/acct/.tether/tetherd.sock"))
        );
        assert_eq!(
            resolve_ingest_token_path(Some("/xdg/config"), Some("/workspace/acct")),
            Some(PathBuf::from("/xdg/config/tether/ingest.token"))
        );
        assert_eq!(
            resolve_ingest_token_path(None, Some("/workspace/acct")),
            Some(PathBuf::from("/workspace/acct/.config/tether/ingest.token"))
        );
    }

    #[test]
    fn load_or_create_ingest_token_generates_256_bit_hex_with_0600_and_persists()
    -> Result<(), Box<dyn std::error::Error>> {
        let dir = temp_dir("token")?;
        let token_path = dir.join("config").join("ingest.token");

        let first = load_or_create_ingest_token(&token_path)?;
        assert_eq!(first.len(), 64);
        assert!(first.chars().all(|c| c.is_ascii_hexdigit()));

        #[cfg(unix)]
        {
            let mode = fs::metadata(&token_path)?.permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }

        let second = load_or_create_ingest_token(&token_path)?;
        assert_eq!(first, second);

        let _ = fs::remove_dir_all(&dir);
        Ok(())
    }

    #[test]
    fn discover_default_watch_roots_expands_home_templates() {
        let roots = discover_default_watch_roots(Path::new("/sandbox/user"));
        assert!(!roots.is_empty());
        assert!(roots.iter().any(|r| r.surface_id == "claude-code"
            && r.root == Path::new("/sandbox/user/.claude/projects")));
    }

    #[test]
    fn render_systemd_user_unit_includes_exec_start_and_restart_policy() {
        let unit = render_systemd_user_unit(Path::new("/usr/local/bin/tetherd"));
        assert!(unit.contains("ExecStart=/usr/local/bin/tetherd"));
        assert!(unit.contains("Restart=on-failure"));
        assert!(unit.contains("WantedBy=default.target"));
    }
}
