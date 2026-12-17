//! Pure deterministic renderer compiling snapshots and git state into `.tether/HEAD.md`.

pub mod budget;

pub use budget::{ELLIPSIS, allocate_priority_budgets, char_len, truncate_chars};
