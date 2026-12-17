//! Incremental byte-offset JSONL line framing resilient to mid-write EOF truncation.

/// Outcome of scanning a byte slice of newline-delimited JSON starting at `start_offset`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JsonlScan<'a> {
    /// Complete UTF-8 lines ready for JSON deserialization, paired with the byte offset
    /// immediately after that line.
    pub lines: Vec<(&'a str, u64)>,
    /// Safe byte offset for the next incremental tail tick.
    pub next_offset: u64,
}

/// Scans `data` starting at `start_offset` into complete lines for incremental tailing.
///
/// - If `start_offset` exceeds `data.len()`, returns no lines and clamps `next_offset`
///   to `data.len()` (handles log rotation/truncation safely).
/// - A trailing line lacking `\n` is only included if it parses as complete valid JSON
///   (supporting static fixtures without a final newline while holding back mid-write
///   truncated JSONL tails at EOF so the next tick retries cleanly).
pub fn scan_jsonl(data: &[u8], start_offset: u64) -> JsonlScan<'_> {
    let total_len = data.len() as u64;
    let Ok(start) = usize::try_from(start_offset) else {
        return JsonlScan {
            lines: Vec::new(),
            next_offset: total_len,
        };
    };
    if start >= data.len() {
        return JsonlScan {
            lines: Vec::new(),
            next_offset: total_len,
        };
    }

    let mut lines = Vec::new();
    let mut cursor = start;
    let mut safe_offset = start as u64;

    while cursor < data.len() {
        let rel_nl = data[cursor..].iter().position(|&b| b == b'\n');
        match rel_nl {
            Some(offset) => {
                let line_end = cursor + offset;
                let after_nl = line_end + 1;
                let raw_line = trim_cr(&data[cursor..line_end]);
                safe_offset = after_nl as u64;
                if !raw_line.is_empty()
                    && let Ok(text) = std::str::from_utf8(raw_line)
                    && !text.trim().is_empty()
                {
                    lines.push((text, safe_offset));
                }
                cursor = after_nl;
            }
            None => {
                // Final line has no trailing '\n'. Only advance past it if it is complete
                // valid JSON (e.g., static file without trailing newline); otherwise leave
                // `safe_offset` at the previous newline so live tailing retries on next tick.
                let raw_line = trim_cr(&data[cursor..]);
                if raw_line.is_empty() {
                    safe_offset = total_len;
                } else if let Ok(text) = std::str::from_utf8(raw_line) {
                    let trimmed = text.trim();
                    if trimmed.is_empty() {
                        safe_offset = total_len;
                    } else if serde_json::from_str::<serde_json::Value>(trimmed).is_ok() {
                        safe_offset = total_len;
                        lines.push((trimmed, safe_offset));
                    } else {
                        tracing::warn!(
                            byte_offset = safe_offset,
                            "holding back incomplete trailing JSONL line at EOF"
                        );
                    }
                } else {
                    tracing::warn!(
                        byte_offset = safe_offset,
                        "holding back incomplete trailing UTF-8 sequence at EOF"
                    );
                }
                break;
            }
        }
    }

    JsonlScan {
        lines,
        next_offset: safe_offset,
    }
}

fn trim_cr(line: &[u8]) -> &[u8] {
    line.strip_suffix(b"\r").unwrap_or(line)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn holds_back_truncated_eof_and_resumes_on_completion() {
        let partial = b"{\"a\":1}\n{\"b\":";
        let first = scan_jsonl(partial, 0);
        assert_eq!(first.lines.len(), 1);
        assert_eq!(first.lines[0].0, "{\"a\":1}");
        assert_eq!(first.next_offset, 8);

        let completed = b"{\"a\":1}\n{\"b\":2}\n";
        let second = scan_jsonl(completed, first.next_offset);
        assert_eq!(second.lines.len(), 1);
        assert_eq!(second.lines[0].0, "{\"b\":2}");
        assert_eq!(second.next_offset, completed.len() as u64);
    }

    #[test]
    fn accepts_complete_final_json_line_without_trailing_newline() {
        let data = b"{\"a\":1}\n{\"b\":2}";
        let scan = scan_jsonl(data, 0);
        assert_eq!(scan.lines.len(), 2);
        assert_eq!(scan.next_offset, data.len() as u64);
    }

    #[test]
    fn clamps_offset_when_file_was_truncated() {
        let data = b"{\"a\":1}\n";
        let scan = scan_jsonl(data, 999);
        assert!(scan.lines.is_empty());
        assert_eq!(scan.next_offset, data.len() as u64);
    }
}
