//! Capability-driven `HarnessInjectAdapter` registry for turn-1 context enforcement.

use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde_json::{Map, Value, json};
use thiserror::Error;

/// Harness integration capability tier (`specs/harness-matrix.md` §1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CapabilityTier {
    Full,
    PushOnly,
    PullOnly,
    BridgeOnly,
    Unsupported,
}

impl CapabilityTier {
    /// Returns the stable human-readable tier label.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Full => "Full",
            Self::PushOnly => "PushOnly",
            Self::PullOnly => "PullOnly",
            Self::BridgeOnly => "BridgeOnly",
            Self::Unsupported => "Unsupported",
        }
    }
}

impl fmt::Display for CapabilityTier {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// User-configurable turn-1 injection mode (`OD-02`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum InjectionMode {
    /// Use each harness adapter's recommended default (`Both` for Copilot/Cursor/Kiro per `OD-02`).
    #[default]
    Auto,
    HookOnly,
    RuleOnly,
    Both,
}

/// Frontmatter style for always-on rule projection files.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RuleFrontmatter {
    Antigravity,
    Cursor,
    Kiro,
    Copilot,
    Plain,
}

impl RuleFrontmatter {
    /// Renders the minimal YAML frontmatter header for an always-on rule projection.
    pub const fn header(self) -> &'static str {
        match self {
            Self::Antigravity => "---\ntrigger: always_on\n---\n\n",
            Self::Cursor => "---\nalwaysApply: true\n---\n\n",
            Self::Kiro => "---\ninclusion: always\n---\n\n",
            Self::Copilot => "---\napplyTo: \"**\"\n---\n\n",
            Self::Plain => "",
        }
    }
}

/// Format used to register a repo-local runtime hook or auto-include instruction.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HookConfigFormat {
    /// Claude Code / Gemini CLI `settings.json` (`hooks.SessionStart` matcher array).
    SettingsSessionStart,
    /// Cursor `hooks.json` (`version: 1`, `hooks.sessionStart` command array).
    CursorHooks,
    /// Copilot / Kiro / Codex / Command Code JSON hook file with `event` + `command`.
    SimpleEventHook { event: &'static str },
    /// OpenCode `opencode.json` `"instructions": [".tether/HEAD.md"]`.
    OpenCodeInstructions,
    /// Aider `.aider.conf.yml` `read:` list entry for `.tether/HEAD.md`.
    AiderReadConfig,
}

/// Repo-relative runtime hook or auto-include configuration target.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HookSpec {
    pub relative_path: &'static str,
    pub command: &'static str,
    pub format: HookConfigFormat,
}

/// Repo-relative always-on rule projection file excluded via `<git-common-dir>/info/exclude`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RuleProjectionSpec {
    pub relative_path: &'static str,
    pub frontmatter: RuleFrontmatter,
}

/// Declarative turn-1 enforcement metadata for a single AI coding harness.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HarnessInjectAdapter {
    pub surface_id: &'static str,
    pub display_name: &'static str,
    pub tier: CapabilityTier,
    pub default_mode: InjectionMode,
    pub repo_markers: &'static [&'static str],
    pub home_markers: &'static [&'static str],
    pub hook: Option<HookSpec>,
    pub rule_projection: Option<RuleProjectionSpec>,
    pub mcp_config_path: Option<&'static str>,
}

/// Result of applying a single harness adapter inside a repository.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApplyReport {
    pub surface_id: &'static str,
    pub tier: CapabilityTier,
    pub changed_files: Vec<PathBuf>,
    pub exclude_patterns: Vec<String>,
    pub notes: Vec<String>,
}

/// Errors returned while reading or updating harness configuration files.
#[derive(Debug, Error)]
pub enum AdapterError {
    #[error("unknown harness adapter '{0}'")]
    UnknownHarness(String),
    #[error("I/O error at {path}: {source}")]
    Io { path: PathBuf, source: io::Error },
    #[error("invalid JSON in {path}: {source}")]
    InvalidJson {
        path: PathBuf,
        source: serde_json::Error,
    },
    #[error("expected top-level JSON object in {0}")]
    ExpectedJsonObject(PathBuf),
}

const DEFAULT_ADAPTERS: &[HarnessInjectAdapter] = &[
    HarnessInjectAdapter {
        surface_id: "claude-code",
        display_name: "Claude Code",
        tier: CapabilityTier::Full,
        default_mode: InjectionMode::HookOnly,
        repo_markers: &[".claude", "CLAUDE.md"],
        home_markers: &[".claude"],
        hook: Some(HookSpec {
            relative_path: ".claude/settings.json",
            command: "tether head --format claude",
            format: HookConfigFormat::SettingsSessionStart,
        }),
        rule_projection: Some(RuleProjectionSpec {
            relative_path: ".claude/rules/tether-head.md",
            frontmatter: RuleFrontmatter::Plain,
        }),
        mcp_config_path: Some(".mcp.json"),
    },
    HarnessInjectAdapter {
        surface_id: "codex",
        display_name: "Codex CLI",
        tier: CapabilityTier::Full,
        default_mode: InjectionMode::HookOnly,
        repo_markers: &[".codex"],
        home_markers: &[".codex"],
        hook: Some(HookSpec {
            relative_path: ".codex/hooks.json",
            command: "tether head --format codex",
            format: HookConfigFormat::SettingsSessionStart,
        }),
        rule_projection: None,
        mcp_config_path: Some("~/.codex/config.toml"),
    },
    HarnessInjectAdapter {
        surface_id: "opencode",
        display_name: "OpenCode",
        tier: CapabilityTier::Full,
        default_mode: InjectionMode::HookOnly,
        repo_markers: &["opencode.json", "opencode.jsonc"],
        home_markers: &[".config/opencode", ".local/share/opencode"],
        hook: Some(HookSpec {
            relative_path: "opencode.json",
            command: ".tether/HEAD.md",
            format: HookConfigFormat::OpenCodeInstructions,
        }),
        rule_projection: None,
        mcp_config_path: Some("opencode.json"),
    },
    HarnessInjectAdapter {
        surface_id: "command-code",
        display_name: "Command Code",
        tier: CapabilityTier::Full,
        // Dual-mode: interactive hook in settings.json + auto-loaded .commandcode/AGENTS.md rule.
        default_mode: InjectionMode::Both,
        repo_markers: &[".commandcode"],
        home_markers: &[".commandcode"],
        hook: Some(HookSpec {
            relative_path: ".commandcode/settings.json",
            command: "tether head --format claude",
            format: HookConfigFormat::SettingsSessionStart,
        }),
        rule_projection: Some(RuleProjectionSpec {
            relative_path: ".commandcode/AGENTS.md",
            frontmatter: RuleFrontmatter::Plain,
        }),
        mcp_config_path: Some(".commandcode/mcp.json"),
    },
    HarnessInjectAdapter {
        surface_id: "antigravity",
        display_name: "Antigravity",
        tier: CapabilityTier::Full,
        default_mode: InjectionMode::RuleOnly,
        repo_markers: &[".agents/rules"],
        home_markers: &[".gemini/antigravity"],
        hook: None,
        rule_projection: Some(RuleProjectionSpec {
            relative_path: ".agents/rules/tether-head.md",
            frontmatter: RuleFrontmatter::Antigravity,
        }),
        mcp_config_path: Some("~/.gemini/config/mcp_config.json"),
    },
    HarnessInjectAdapter {
        surface_id: "copilot",
        display_name: "GitHub Copilot",
        tier: CapabilityTier::Full,
        // OD-02: register both runtime hook and always-on rule projection by default.
        default_mode: InjectionMode::Both,
        repo_markers: &[
            ".github/copilot-instructions.md",
            ".github/instructions",
            ".github/hooks",
        ],
        home_markers: &[".copilot"],
        hook: Some(HookSpec {
            relative_path: ".github/hooks/tether-head.json",
            command: "tether head --format copilot",
            format: HookConfigFormat::SimpleEventHook {
                event: "sessionStart",
            },
        }),
        rule_projection: Some(RuleProjectionSpec {
            relative_path: ".github/instructions/tether-head.instructions.md",
            frontmatter: RuleFrontmatter::Copilot,
        }),
        mcp_config_path: Some("~/.copilot/mcp-config.json"),
    },
    HarnessInjectAdapter {
        surface_id: "kiro",
        display_name: "Kiro",
        tier: CapabilityTier::Full,
        // OD-02: register both runtime hook and always-on steering projection by default.
        default_mode: InjectionMode::Both,
        repo_markers: &[".kiro"],
        home_markers: &[".kiro"],
        hook: Some(HookSpec {
            relative_path: ".kiro/hooks/tether-head.json",
            command: "tether head",
            format: HookConfigFormat::SimpleEventHook {
                event: "PromptSubmit",
            },
        }),
        rule_projection: Some(RuleProjectionSpec {
            relative_path: ".kiro/steering/tether-head.md",
            frontmatter: RuleFrontmatter::Kiro,
        }),
        mcp_config_path: Some(".kiro/settings/mcp.json"),
    },
    HarnessInjectAdapter {
        surface_id: "gemini-cli",
        display_name: "Gemini CLI",
        tier: CapabilityTier::Full,
        default_mode: InjectionMode::HookOnly,
        repo_markers: &[".gemini", "GEMINI.md"],
        home_markers: &[".gemini/settings.json"],
        hook: Some(HookSpec {
            relative_path: ".gemini/settings.json",
            command: "tether head --format gemini",
            format: HookConfigFormat::SettingsSessionStart,
        }),
        rule_projection: None,
        mcp_config_path: Some(".gemini/settings.json"),
    },
    HarnessInjectAdapter {
        surface_id: "cline",
        display_name: "Cline",
        tier: CapabilityTier::Full,
        default_mode: InjectionMode::RuleOnly,
        repo_markers: &[".cline", ".clinerules"],
        home_markers: &[".cline"],
        hook: Some(HookSpec {
            relative_path: ".cline/hooks/tether-head.json",
            command: "tether head",
            format: HookConfigFormat::SimpleEventHook { event: "TaskStart" },
        }),
        rule_projection: Some(RuleProjectionSpec {
            relative_path: ".cline/rules/tether-head.md",
            frontmatter: RuleFrontmatter::Plain,
        }),
        mcp_config_path: Some(".cline/mcp.json"),
    },
    HarnessInjectAdapter {
        surface_id: "cursor",
        display_name: "Cursor",
        tier: CapabilityTier::Full,
        // OD-02: register both runtime hook and always-on `.mdc` rule projection by default.
        default_mode: InjectionMode::Both,
        repo_markers: &[".cursor"],
        home_markers: &[".cursor"],
        hook: Some(HookSpec {
            relative_path: ".cursor/hooks.json",
            command: "tether head --format cursor",
            format: HookConfigFormat::CursorHooks,
        }),
        rule_projection: Some(RuleProjectionSpec {
            relative_path: ".cursor/rules/tether-head.mdc",
            frontmatter: RuleFrontmatter::Cursor,
        }),
        mcp_config_path: Some(".cursor/mcp.json"),
    },
    HarnessInjectAdapter {
        surface_id: "windsurf",
        display_name: "Windsurf",
        tier: CapabilityTier::Full,
        default_mode: InjectionMode::RuleOnly,
        repo_markers: &[".windsurf", ".windsurfrules"],
        home_markers: &[".codeium/windsurf", ".windsurf"],
        hook: None,
        rule_projection: Some(RuleProjectionSpec {
            relative_path: ".windsurf/rules/tether-head.md",
            frontmatter: RuleFrontmatter::Plain,
        }),
        mcp_config_path: Some("~/.codeium/windsurf/mcp_config.json"),
    },
    HarnessInjectAdapter {
        surface_id: "aider",
        display_name: "Aider",
        tier: CapabilityTier::PushOnly,
        default_mode: InjectionMode::HookOnly,
        repo_markers: &[".aider.conf.yml", ".aider.chat.history.md"],
        home_markers: &[".aider.conf.yml"],
        hook: Some(HookSpec {
            relative_path: ".aider.conf.yml",
            command: ".tether/HEAD.md",
            format: HookConfigFormat::AiderReadConfig,
        }),
        rule_projection: None,
        mcp_config_path: None,
    },
];

/// Capability-driven registry of turn-1 harness injection adapters.
#[derive(Debug, Default)]
pub struct AdapterRegistry {
    adapters: Vec<HarnessInjectAdapter>,
}

impl AdapterRegistry {
    /// Constructs the default registry covering all supported harnesses in `specs/harness-matrix.md`.
    pub fn with_defaults() -> Self {
        Self {
            adapters: DEFAULT_ADAPTERS.to_vec(),
        }
    }

    /// Returns all registered adapters in deterministic order.
    pub fn all(&self) -> &[HarnessInjectAdapter] {
        &self.adapters
    }

    /// Looks up an adapter by its `surface_id`.
    pub fn get(&self, surface_id: &str) -> Option<&HarnessInjectAdapter> {
        self.adapters
            .iter()
            .find(|adapter| adapter.surface_id == surface_id)
    }

    /// Detects harnesses present in `repo_root` or under `home` without mutating any files.
    pub fn detect(&self, repo_root: &Path, home: Option<&Path>) -> Vec<&HarnessInjectAdapter> {
        self.adapters
            .iter()
            .filter(|adapter| is_adapter_present(adapter, repo_root, home))
            .collect()
    }

    /// Resolves explicit `--harness` IDs or auto-detects harnesses when `requested` is empty.
    pub fn resolve_targets(
        &self,
        requested: &[String],
        repo_root: &Path,
        home: Option<&Path>,
    ) -> Result<Vec<&HarnessInjectAdapter>, AdapterError> {
        if requested.is_empty() {
            return Ok(self.detect(repo_root, home));
        }

        let mut selected = Vec::with_capacity(requested.len());
        for id in requested {
            let adapter = self
                .get(id)
                .ok_or_else(|| AdapterError::UnknownHarness(id.clone()))?;
            if !selected
                .iter()
                .any(|existing: &&HarnessInjectAdapter| existing.surface_id == adapter.surface_id)
            {
                selected.push(adapter);
            }
        }
        Ok(selected)
    }

    /// Idempotently configures turn-1 enforcement for `adapter` inside `repo_root`.
    pub fn apply(
        &self,
        adapter: &HarnessInjectAdapter,
        repo_root: &Path,
        requested_mode: InjectionMode,
    ) -> Result<ApplyReport, AdapterError> {
        let effective_mode = match requested_mode {
            InjectionMode::Auto => adapter.default_mode,
            explicit => explicit,
        };

        let want_hook = matches!(
            effective_mode,
            InjectionMode::HookOnly | InjectionMode::Both
        );
        let want_rule = matches!(
            effective_mode,
            InjectionMode::RuleOnly | InjectionMode::Both
        );

        let mut changed_files = Vec::new();
        let mut exclude_patterns = Vec::new();
        let mut notes = Vec::new();

        if want_hook {
            if let Some(hook) = adapter.hook {
                let target_path = repo_root.join(hook.relative_path);
                if apply_hook(&target_path, hook)? {
                    changed_files.push(target_path);
                }
            } else {
                notes.push(format!(
                    "{}: no repo-local hook supported; relying on rule projection",
                    adapter.surface_id
                ));
            }
        }

        if want_rule {
            if let Some(rule) = adapter.rule_projection {
                exclude_patterns.push(rule.relative_path.to_string());
                let target_path = repo_root.join(rule.relative_path);
                if ensure_rule_projection_stub(&target_path, rule.frontmatter)? {
                    changed_files.push(target_path);
                }
            } else if !want_hook {
                notes.push(format!(
                    "{}: no always-on rule projection defined; use hook mode",
                    adapter.surface_id
                ));
            }
        }

        if let Some(mcp_rel) = adapter.mcp_config_path
            && !mcp_rel.starts_with("~/")
            && mcp_rel.ends_with(".json")
            && mcp_rel != "opencode.json"
        {
            let mcp_path = repo_root.join(mcp_rel);
            if merge_mcp_server_json(&mcp_path)? {
                changed_files.push(mcp_path);
            }
        }

        if adapter.tier == CapabilityTier::PushOnly {
            notes.push(format!(
                "{}: PushOnly tier (no native MCP client support)",
                adapter.surface_id
            ));
        }

        Ok(ApplyReport {
            surface_id: adapter.surface_id,
            tier: adapter.tier,
            changed_files,
            exclude_patterns,
            notes,
        })
    }
}

fn is_adapter_present(
    adapter: &HarnessInjectAdapter,
    repo_root: &Path,
    home: Option<&Path>,
) -> bool {
    if adapter
        .repo_markers
        .iter()
        .any(|marker| repo_root.join(marker).exists())
    {
        return true;
    }
    if let Some(home_dir) = home {
        return adapter
            .home_markers
            .iter()
            .any(|marker| home_dir.join(marker).exists());
    }
    false
}

fn apply_hook(target_path: &Path, hook: HookSpec) -> Result<bool, AdapterError> {
    match hook.format {
        HookConfigFormat::SettingsSessionStart => {
            merge_settings_session_start(target_path, hook.command)
        }
        HookConfigFormat::CursorHooks => merge_cursor_hooks(target_path, hook.command),
        HookConfigFormat::SimpleEventHook { event } => {
            merge_simple_event_hook(target_path, event, hook.command)
        }
        HookConfigFormat::OpenCodeInstructions => {
            merge_opencode_instructions(target_path, hook.command)
        }
        HookConfigFormat::AiderReadConfig => merge_aider_read_config(target_path, hook.command),
    }
}

fn read_json_object(path: &Path) -> Result<Map<String, Value>, AdapterError> {
    match fs::read_to_string(path) {
        Ok(text) if text.trim().is_empty() => Ok(Map::new()),
        Ok(text) => {
            let value: Value =
                serde_json::from_str(&text).map_err(|source| AdapterError::InvalidJson {
                    path: path.to_path_buf(),
                    source,
                })?;
            match value {
                Value::Object(map) => Ok(map),
                _ => Err(AdapterError::ExpectedJsonObject(path.to_path_buf())),
            }
        }
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(Map::new()),
        Err(source) => Err(AdapterError::Io {
            path: path.to_path_buf(),
            source,
        }),
    }
}

fn write_json_object(path: &Path, map: &Map<String, Value>) -> Result<(), AdapterError> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent).map_err(|source| AdapterError::Io {
            path: parent.to_path_buf(),
            source,
        })?;
    }
    let mut rendered =
        serde_json::to_string_pretty(&Value::Object(map.clone())).map_err(|source| {
            AdapterError::InvalidJson {
                path: path.to_path_buf(),
                source,
            }
        })?;
    rendered.push('\n');
    fs::write(path, rendered).map_err(|source| AdapterError::Io {
        path: path.to_path_buf(),
        source,
    })
}

fn merge_mcp_server_json(path: &Path) -> Result<bool, AdapterError> {
    let mut root = read_json_object(path)?;
    let servers = ensure_object_field(&mut root, "mcpServers");
    if servers.contains_key("tether") {
        return Ok(false);
    }
    servers.insert(
        "tether".to_string(),
        json!({
            "command": "tether",
            "args": ["mcp"]
        }),
    );
    write_json_object(path, &root)?;
    Ok(true)
}

/// Registers `tether mcp` in Claude Desktop's config when its config dir exists (`OD-01`).
pub fn register_claude_desktop_mcp(home: &Path) -> Result<Option<PathBuf>, AdapterError> {
    let config_dir = home.join(".config").join("Claude");
    if !config_dir.is_dir() {
        return Ok(None);
    }
    let config_path = config_dir.join("claude_desktop_config.json");
    if merge_mcp_server_json(&config_path)? {
        Ok(Some(config_path))
    } else {
        Ok(None)
    }
}

fn merge_settings_session_start(path: &Path, command: &str) -> Result<bool, AdapterError> {
    let mut root = read_json_object(path)?;
    let hooks_obj = ensure_object_field(&mut root, "hooks");
    let session_start = ensure_array_field(hooks_obj, "SessionStart");

    let already_present = session_start.iter().any(|entry| {
        entry
            .get("hooks")
            .and_then(Value::as_array)
            .is_some_and(|list| {
                list.iter()
                    .any(|item| item.get("command").and_then(Value::as_str) == Some(command))
            })
    });

    if already_present {
        return Ok(false);
    }

    session_start.push(json!({
        "matcher": "",
        "hooks": [
            {
                "type": "command",
                "command": command
            }
        ]
    }));

    write_json_object(path, &root)?;
    Ok(true)
}

fn merge_cursor_hooks(path: &Path, command: &str) -> Result<bool, AdapterError> {
    let mut root = read_json_object(path)?;
    root.entry("version".to_string())
        .or_insert_with(|| json!(1));
    let hooks_obj = ensure_object_field(&mut root, "hooks");
    let session_start = ensure_array_field(hooks_obj, "sessionStart");

    let already_present = session_start
        .iter()
        .any(|entry| entry.get("command").and_then(Value::as_str) == Some(command));
    if already_present {
        return Ok(false);
    }

    session_start.push(json!({ "command": command }));
    write_json_object(path, &root)?;
    Ok(true)
}

fn merge_simple_event_hook(path: &Path, event: &str, command: &str) -> Result<bool, AdapterError> {
    let mut root = read_json_object(path)?;
    let hooks_obj = ensure_object_field(&mut root, "hooks");
    let event_list = ensure_array_field(hooks_obj, event);

    let already_present = event_list
        .iter()
        .any(|entry| entry.get("command").and_then(Value::as_str) == Some(command));
    if already_present {
        return Ok(false);
    }

    event_list.push(json!({
        "type": "command",
        "command": command
    }));
    write_json_object(path, &root)?;
    Ok(true)
}

fn merge_opencode_instructions(path: &Path, head_path: &str) -> Result<bool, AdapterError> {
    let mut root = read_json_object(path)?;
    let instructions = ensure_array_field(&mut root, "instructions");
    let already_present = instructions
        .iter()
        .any(|entry| entry.as_str() == Some(head_path));

    let mut changed = false;
    if !already_present {
        instructions.push(Value::String(head_path.to_string()));
        changed = true;
    }

    let mcp_obj = ensure_object_field(&mut root, "mcp");
    if !mcp_obj.contains_key("tether") {
        mcp_obj.insert(
            "tether".to_string(),
            json!({
                "type": "local",
                "command": ["tether", "mcp"]
            }),
        );
        changed = true;
    }

    if changed {
        write_json_object(path, &root)?;
    }
    Ok(changed)
}

fn merge_aider_read_config(path: &Path, head_path: &str) -> Result<bool, AdapterError> {
    let existing = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(err) if err.kind() == io::ErrorKind::NotFound => String::new(),
        Err(source) => {
            return Err(AdapterError::Io {
                path: path.to_path_buf(),
                source,
            });
        }
    };

    if existing.contains(head_path) {
        return Ok(false);
    }

    let mut updated = existing;
    if !updated.is_empty() && !updated.ends_with('\n') {
        updated.push('\n');
    }
    updated.push_str("read:\n  - ");
    updated.push_str(head_path);
    updated.push('\n');

    fs::write(path, updated).map_err(|source| AdapterError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    Ok(true)
}

fn ensure_rule_projection_stub(
    path: &Path,
    frontmatter: RuleFrontmatter,
) -> Result<bool, AdapterError> {
    if path.exists() {
        return Ok(false);
    }
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent).map_err(|source| AdapterError::Io {
            path: parent.to_path_buf(),
            source,
        })?;
    }
    let content = format!(
        "{}# Tether HEAD\n\nManaged by `tetherd`. Run `tetherd` to refresh compiled workspace context.\n",
        frontmatter.header()
    );
    fs::write(path, content).map_err(|source| AdapterError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    Ok(true)
}

fn ensure_object_field<'a>(
    parent: &'a mut Map<String, Value>,
    key: &str,
) -> &'a mut Map<String, Value> {
    let entry = parent
        .entry(key.to_string())
        .or_insert_with(|| Value::Object(Map::new()));
    if !entry.is_object() {
        *entry = Value::Object(Map::new());
    }
    match entry {
        Value::Object(map) => map,
        _ => unreachable!(),
    }
}

fn ensure_array_field<'a>(parent: &'a mut Map<String, Value>, key: &str) -> &'a mut Vec<Value> {
    let entry = parent
        .entry(key.to_string())
        .or_insert_with(|| Value::Array(Vec::new()));
    if !entry.is_array() {
        *entry = Value::Array(Vec::new());
    }
    match entry {
        Value::Array(list) => list,
        _ => unreachable!(),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU64, Ordering};

    use super::*;

    static COUNTER: AtomicU64 = AtomicU64::new(0);

    struct TempDir {
        path: PathBuf,
    }

    impl TempDir {
        fn new(prefix: &str) -> io::Result<Self> {
            let seq = COUNTER.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "tether-cli-adapters-{prefix}-{}-{seq}",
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
    fn registry_covers_harness_matrix_and_reports_capability_tiers() {
        let registry = AdapterRegistry::with_defaults();
        let ids: Vec<&str> = registry.all().iter().map(|a| a.surface_id).collect();
        for expected in [
            "claude-code",
            "codex",
            "opencode",
            "command-code",
            "antigravity",
            "copilot",
            "kiro",
            "gemini-cli",
            "cline",
            "cursor",
            "windsurf",
            "aider",
        ] {
            assert!(ids.contains(&expected), "missing adapter {expected}");
        }

        assert_eq!(
            registry.get("aider").map(|a| a.tier),
            Some(CapabilityTier::PushOnly)
        );
        assert_eq!(
            registry.get("claude-code").map(|a| a.tier),
            Some(CapabilityTier::Full)
        );
        // OD-02: Copilot, Cursor, and Kiro default to dual-mode (Both).
        for dual in ["copilot", "cursor", "kiro"] {
            assert_eq!(
                registry.get(dual).map(|a| a.default_mode),
                Some(InjectionMode::Both),
                "expected OD-02 dual mode for {dual}"
            );
        }
    }

    #[test]
    fn apply_is_idempotent_and_preserves_existing_user_settings()
    -> Result<(), Box<dyn std::error::Error>> {
        let dir = TempDir::new("idempotent")?;
        let repo = dir.path();
        let registry = AdapterRegistry::with_defaults();

        // Pre-populate `.claude/settings.json` with user settings.
        fs::create_dir_all(repo.join(".claude"))?;
        fs::write(
            repo.join(".claude/settings.json"),
            r#"{"theme": "dark", "hooks": {"PreToolUse": [{"matcher": "Bash"}]}}"#,
        )?;

        let claude = registry.get("claude-code").ok_or("missing claude-code")?;
        let first = registry.apply(claude, repo, InjectionMode::Auto)?;
        assert_eq!(first.changed_files.len(), 2);
        let mcp_json: Value = serde_json::from_str(&fs::read_to_string(repo.join(".mcp.json"))?)?;
        assert_eq!(mcp_json["mcpServers"]["tether"]["command"], "tether");

        let second = registry.apply(claude, repo, InjectionMode::Auto)?;
        assert!(second.changed_files.is_empty());

        let parsed: Value =
            serde_json::from_str(&fs::read_to_string(repo.join(".claude/settings.json"))?)?;
        assert_eq!(parsed["theme"], "dark");
        assert_eq!(parsed["hooks"]["PreToolUse"][0]["matcher"], "Bash");
        assert_eq!(
            parsed["hooks"]["SessionStart"].as_array().map(Vec::len),
            Some(1)
        );
        Ok(())
    }

    #[test]
    fn dual_mode_adapters_register_hook_and_frontmatter_rule_projection()
    -> Result<(), Box<dyn std::error::Error>> {
        let dir = TempDir::new("dual")?;
        let repo = dir.path();
        let registry = AdapterRegistry::with_defaults();

        let cursor = registry.get("cursor").ok_or("missing cursor")?;
        let report = registry.apply(cursor, repo, InjectionMode::Auto)?;
        assert_eq!(report.changed_files.len(), 3);
        let cursor_mcp: Value =
            serde_json::from_str(&fs::read_to_string(repo.join(".cursor/mcp.json"))?)?;
        assert_eq!(cursor_mcp["mcpServers"]["tether"]["command"], "tether");
        assert_eq!(
            report.exclude_patterns,
            vec![".cursor/rules/tether-head.mdc".to_string()]
        );

        let hooks_json: Value =
            serde_json::from_str(&fs::read_to_string(repo.join(".cursor/hooks.json"))?)?;
        assert_eq!(hooks_json["version"], 1);
        assert_eq!(
            hooks_json["hooks"]["sessionStart"][0]["command"],
            "tether head --format cursor"
        );

        let rule_text = fs::read_to_string(repo.join(".cursor/rules/tether-head.mdc"))?;
        assert!(rule_text.starts_with("---\nalwaysApply: true\n---\n"));

        // Second apply must be a no-op.
        let repeat = registry.apply(cursor, repo, InjectionMode::Auto)?;
        assert!(repeat.changed_files.is_empty());
        Ok(())
    }

    #[test]
    fn detect_discovers_repo_and_home_markers_and_rejects_unknown_harness()
    -> Result<(), Box<dyn std::error::Error>> {
        let dir = TempDir::new("detect")?;
        let repo = dir.path().join("repo");
        let home = dir.path().join("home");
        fs::create_dir_all(repo.join(".agents/rules"))?;
        fs::create_dir_all(home.join(".codex"))?;

        let registry = AdapterRegistry::with_defaults();
        let detected: Vec<&str> = registry
            .detect(&repo, Some(&home))
            .into_iter()
            .map(|a| a.surface_id)
            .collect();
        assert!(detected.contains(&"antigravity"));
        assert!(detected.contains(&"codex"));
        assert!(!detected.contains(&"cursor"));

        let err = registry.resolve_targets(&["nonexistent".to_string()], &repo, Some(&home));
        assert!(matches!(err, Err(AdapterError::UnknownHarness(_))));
        Ok(())
    }

    #[test]
    fn opencode_and_aider_adapters_update_configs_idempotently()
    -> Result<(), Box<dyn std::error::Error>> {
        let dir = TempDir::new("opencode-aider")?;
        let repo = dir.path();
        let registry = AdapterRegistry::with_defaults();

        let opencode = registry.get("opencode").ok_or("missing opencode")?;
        assert_eq!(
            registry
                .apply(opencode, repo, InjectionMode::Auto)?
                .changed_files
                .len(),
            1
        );
        assert!(
            registry
                .apply(opencode, repo, InjectionMode::Auto)?
                .changed_files
                .is_empty()
        );
        let oc_json: Value =
            serde_json::from_str(&fs::read_to_string(repo.join("opencode.json"))?)?;
        assert_eq!(oc_json["instructions"], json!([".tether/HEAD.md"]));
        assert_eq!(
            oc_json["mcp"]["tether"]["command"],
            json!(["tether", "mcp"])
        );

        let aider = registry.get("aider").ok_or("missing aider")?;
        let aider_report = registry.apply(aider, repo, InjectionMode::Auto)?;
        assert_eq!(aider_report.tier, CapabilityTier::PushOnly);
        assert_eq!(aider_report.changed_files.len(), 1);
        assert!(
            registry
                .apply(aider, repo, InjectionMode::Auto)?
                .changed_files
                .is_empty()
        );
        let aider_cfg = fs::read_to_string(repo.join(".aider.conf.yml"))?;
        assert!(aider_cfg.contains(".tether/HEAD.md"));
        Ok(())
    }
}
