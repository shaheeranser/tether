//! Pure deterministic renderer compiling snapshots and git state into `.tether/HEAD.md`.

pub mod budget;
pub mod sections;

pub use budget::{ELLIPSIS, allocate_priority_budgets, char_len, truncate_chars};
pub use sections::compile_head;
