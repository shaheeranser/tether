//! Stateless transcript and export converters producing `tether-core` turns.

pub mod antigravity;
pub mod claude_code;
pub mod codex;
pub mod command_code;
pub mod copilot_cli;
pub mod error;
pub mod http_ingest;
pub mod jsonl;
pub mod opencode;
pub mod timestamp;

use std::collections::BTreeMap;

pub use error::ParseError;
use tether_core::Turn;

/// Storage wire format consumed by a harness ingestion adapter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StorageFormat {
    Jsonl,
    JsonlZst,
    Sqlite,
    MarkdownYaml,
    HttpIngest,
}

/// Incremental cursor strategy used by `tetherd` when polling a source.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CursorStrategy {
    ByteOffset,
    RowIdOrSeq,
    MtimeHash,
    StatelessPush,
}

/// Declarative capability metadata for a harness ingestion source.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IngestCapability {
    pub surface_id: &'static str,
    pub discovery_roots: &'static [&'static str],
    pub format: StorageFormat,
    pub cursor_strategy: CursorStrategy,
}

/// Session-level metadata extracted during a parse batch.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SessionMeta {
    pub surface: String,
    pub external_id: Option<String>,
    pub worktree_path: Option<String>,
    pub branch: Option<String>,
    pub title: Option<String>,
    pub created_at: Option<i64>,
    pub updated_at: Option<i64>,
}

/// Result of parsing a transcript slice, archive, row dump, or ingest payload.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ParseBatch {
    pub session_meta: SessionMeta,
    pub turns: Vec<Turn>,
    pub next_offset: u64,
    pub next_seq: u64,
}

/// Capability-driven ingestion adapter contract for a supported harness surface.
pub trait HarnessIngestAdapter: Send + Sync {
    /// Returns static capability and discovery metadata for this surface.
    fn capability(&self) -> IngestCapability;

    /// Parses raw bytes incrementally starting at `start_offset` and `start_seq`.
    fn parse_bytes(
        &self,
        data: &[u8],
        start_offset: u64,
        start_seq: u64,
    ) -> Result<ParseBatch, ParseError>;
}

/// Registry mapping `surface_id` values to capability-driven ingestion adapters.
#[derive(Default)]
pub struct ParserRegistry {
    adapters: BTreeMap<&'static str, Box<dyn HarnessIngestAdapter>>,
}

impl ParserRegistry {
    /// Creates an empty adapter registry.
    pub fn new() -> Self {
        Self::default()
    }

    /// Creates a registry populated with all verified built-in harness adapters.
    pub fn with_defaults() -> Self {
        let mut registry = Self::new();
        registry.register(antigravity::AntigravityAdapter);
        registry.register(claude_code::ClaudeCodeAdapter);
        registry.register(codex::CodexAdapter);
        registry.register(command_code::CommandCodeAdapter);
        registry.register(copilot_cli::CopilotCliAdapter);
        registry.register(http_ingest::HttpIngestAdapter);
        registry.register(opencode::OpenCodeAdapter);
        registry
    }

    /// Registers an adapter keyed by its `capability().surface_id`.
    pub fn register<A: HarnessIngestAdapter + 'static>(&mut self, adapter: A) {
        let surface_id = adapter.capability().surface_id;
        self.adapters.insert(surface_id, Box::new(adapter));
    }

    /// Looks up a registered adapter by `surface_id`.
    pub fn get(&self, surface_id: &str) -> Option<&dyn HarnessIngestAdapter> {
        self.adapters.get(surface_id).map(Box::as_ref)
    }

    /// Lists capabilities of all registered adapters in deterministic `surface_id` order.
    pub fn capabilities(&self) -> Vec<IngestCapability> {
        self.adapters
            .values()
            .map(|adapter| adapter.capability())
            .collect()
    }

    /// Returns the number of registered adapters.
    pub fn len(&self) -> usize {
        self.adapters.len()
    }

    /// Returns `true` when no adapters are registered.
    pub fn is_empty(&self) -> bool {
        self.adapters.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_registry_exposes_all_verified_surfaces_deterministically() {
        let registry = ParserRegistry::with_defaults();
        let surfaces: Vec<&str> = registry
            .capabilities()
            .into_iter()
            .map(|cap| cap.surface_id)
            .collect();
        assert_eq!(
            surfaces,
            vec![
                "antigravity",
                "claude-code",
                "codex",
                "command-code",
                "copilot-cli",
                "http-ingest",
                "opencode",
            ]
        );
        assert_eq!(registry.len(), 7);
        assert!(registry.get("claude-code").is_some());
        assert!(registry.get("unknown-harness").is_none());
    }
}
