//! Stateless transcript and export converters producing `tether-core` turns.

pub mod antigravity;
pub mod claude_code;
pub mod codex;
pub mod command_code;
pub mod error;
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

    struct DummyAdapter;

    impl HarnessIngestAdapter for DummyAdapter {
        fn capability(&self) -> IngestCapability {
            IngestCapability {
                surface_id: "dummy",
                discovery_roots: &["~/.dummy/sessions"],
                format: StorageFormat::Jsonl,
                cursor_strategy: CursorStrategy::ByteOffset,
            }
        }

        fn parse_bytes(
            &self,
            data: &[u8],
            start_offset: u64,
            start_seq: u64,
        ) -> Result<ParseBatch, ParseError> {
            Ok(ParseBatch {
                session_meta: SessionMeta {
                    surface: "dummy".to_string(),
                    ..SessionMeta::default()
                },
                turns: Vec::new(),
                next_offset: start_offset.max(data.len() as u64),
                next_seq: start_seq,
            })
        }
    }

    #[test]
    fn registry_registers_and_looks_up_adapters() -> Result<(), ParseError> {
        let mut registry = ParserRegistry::new();
        assert!(registry.is_empty());

        registry.register(DummyAdapter);
        assert_eq!(registry.len(), 1);
        assert!(registry.get("missing").is_none());

        let adapter = registry.get("dummy").ok_or_else(|| {
            ParseError::InvalidInput("expected dummy adapter to be registered".to_string())
        })?;
        assert_eq!(adapter.capability().surface_id, "dummy");
        let batch = adapter.parse_bytes(b"{}\n", 0, 0)?;
        assert_eq!(batch.next_offset, 3);
        Ok(())
    }
}
