//! UTF-8-safe character truncation and priority-ordered section budget allocation.

/// Explicit truncation marker appended when text exceeds its character budget.
pub const ELLIPSIS: &str = "...";

/// Returns the Unicode scalar value count of `text`.
#[must_use]
pub fn char_len(text: &str) -> usize {
    text.chars().count()
}

/// Truncates `text` to at most `max_chars` Unicode scalar values on a valid UTF-8 boundary.
///
/// When truncation occurs and `max_chars` permits, appends [`ELLIPSIS`] so the
/// caller and downstream agents can see that content was elided. Never panics
/// on multi-byte UTF-8 input, tiny budgets, or a zero budget.
#[must_use]
pub fn truncate_chars(text: &str, max_chars: usize) -> String {
    if max_chars == 0 {
        return String::new();
    }
    if char_len(text) <= max_chars {
        return text.to_string();
    }
    let ellipsis_chars = ELLIPSIS.len();
    if max_chars <= ellipsis_chars {
        return ELLIPSIS[..max_chars].to_string();
    }
    let keep_chars = max_chars - ellipsis_chars;
    let cutoff = text
        .char_indices()
        .nth(keep_chars)
        .map_or(text.len(), |(idx, _)| idx);
    let mut out = String::with_capacity(cutoff + ELLIPSIS.len());
    out.push_str(&text[..cutoff]);
    out.push_str(ELLIPSIS);
    out
}

/// Allocates `total_chars` across slots ordered from highest to lowest priority.
///
/// Higher-priority slots receive up to their full desired budget before any
/// remaining capacity flows to lower-priority slots. The sum of returned
/// allocations never exceeds `total_chars`.
#[must_use]
pub fn allocate_priority_budgets(total_chars: usize, desired_by_priority: &[usize]) -> Vec<usize> {
    let mut remaining = total_chars;
    let mut allocated = Vec::with_capacity(desired_by_priority.len());
    for &desired in desired_by_priority {
        let grant = desired.min(remaining);
        allocated.push(grant);
        remaining -= grant;
    }
    allocated
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn truncate_chars_handles_ascii_unicode_tiny_and_zero_budgets() {
        let cases = [
            ("hello", 0, ""),
            ("hello", 1, "."),
            ("hello", 2, ".."),
            ("hello", 3, "..."),
            ("hello", 4, "h..."),
            ("hello", 5, "hello"),
            ("hello", 10, "hello"),
            ("", 0, ""),
            ("", 5, ""),
            ("🦀🔥🚀✨", 0, ""),
            ("🦀🔥🚀✨", 2, ".."),
            ("🦀🔥🚀✨", 3, "..."),
            ("🦀🔥🚀✨", 4, "🦀🔥🚀✨"),
            ("🦀🔥🚀✨🎉", 4, "🦀..."),
            ("café-日本語-file.rs", 8, "café-..."),
        ];

        for (input, max_chars, expected) in cases {
            let actual = truncate_chars(input, max_chars);
            assert_eq!(actual, expected, "input={input:?}, max_chars={max_chars}");
            assert!(
                char_len(&actual) <= max_chars,
                "output exceeded max_chars={max_chars}: {actual:?}"
            );
        }
    }

    #[test]
    fn allocate_priority_budgets_truncates_lowest_priority_first() {
        let cases: &[(&str, usize, &[usize], &[usize])] = &[
            ("zero total budget", 0, &[100, 200, 300], &[0, 0, 0]),
            ("empty slots", 500, &[], &[]),
            ("all fit exactly", 600, &[100, 200, 300], &[100, 200, 300]),
            ("surplus capacity", 1000, &[100, 200, 300], &[100, 200, 300]),
            (
                "lowest priority partially truncated",
                450,
                &[100, 200, 300],
                &[100, 200, 150],
            ),
            (
                "lowest priority dropped and middle truncated",
                250,
                &[100, 200, 300],
                &[100, 150, 0],
            ),
            (
                "tiny budget truncates highest priority",
                40,
                &[100, 200, 300],
                &[40, 0, 0],
            ),
        ];

        for (name, total, desired, expected) in cases {
            let actual = allocate_priority_budgets(*total, desired);
            assert_eq!(actual.as_slice(), *expected, "case={name}");
            let sum: usize = actual.iter().sum();
            assert!(sum <= *total, "case={name}: sum {sum} > total {total}");
        }
    }
}
