//! Zero-dependency RFC 3339 and epoch-millisecond timestamp normalization.

/// Converts Unix epoch milliseconds to Unix epoch seconds.
pub const fn millis_to_secs(ms: i64) -> i64 {
    ms.div_euclid(1_000)
}

/// Parses an RFC 3339 timestamp (e.g. `2026-12-17T08:00:00.000Z` or `+05:00`) into Unix epoch seconds.
///
/// Returns `None` if the input is malformed or out of calendar range.
pub fn parse_rfc3339_secs(input: &str) -> Option<i64> {
    let bytes = input.trim().as_bytes();
    // Minimum length: "YYYY-MM-DDTHH:MM:SSZ" (20 bytes).
    if bytes.len() < 20 {
        return None;
    }

    let year = parse_digits(&bytes[0..4])? as i64;
    if bytes[4] != b'-' {
        return None;
    }
    let month = parse_digits(&bytes[5..7])?;
    if bytes[7] != b'-' {
        return None;
    }
    let day = parse_digits(&bytes[8..10])?;
    if bytes[10] != b'T' && bytes[10] != b't' && bytes[10] != b' ' {
        return None;
    }
    let hour = parse_digits(&bytes[11..13])?;
    if bytes[13] != b':' {
        return None;
    }
    let minute = parse_digits(&bytes[14..16])?;
    if bytes[16] != b':' {
        return None;
    }
    let second = parse_digits(&bytes[17..19])?;

    if !(1..=12).contains(&month)
        || !(1..=days_in_month(year, month)).contains(&day)
        || hour > 23
        || minute > 59
        || second > 60
    {
        return None;
    }

    let mut idx = 19;
    if bytes.get(idx) == Some(&b'.') {
        idx += 1;
        let frac_start = idx;
        while idx < bytes.len() && bytes[idx].is_ascii_digit() {
            idx += 1;
        }
        if idx == frac_start {
            return None;
        }
    }

    let tz_offset_secs = parse_tz_offset(&bytes[idx..])?;
    let days = days_from_civil(year, month, day);
    let secs = days
        .checked_mul(86_400)?
        .checked_add(i64::from(hour) * 3_600)?
        .checked_add(i64::from(minute) * 60)?
        .checked_add(i64::from(second.min(59)))?
        .checked_sub(tz_offset_secs)?;
    Some(secs)
}

fn parse_digits(slice: &[u8]) -> Option<u32> {
    let mut acc: u32 = 0;
    for &b in slice {
        if !b.is_ascii_digit() {
            return None;
        }
        acc = acc.checked_mul(10)?.checked_add(u32::from(b - b'0'))?;
    }
    Some(acc)
}

fn parse_tz_offset(tz: &[u8]) -> Option<i64> {
    match tz {
        [b'Z'] | [b'z'] => Some(0),
        [sign @ (b'+' | b'-'), h1, h2, b':', m1, m2] => {
            let hours = parse_digits(&[*h1, *h2])?;
            let mins = parse_digits(&[*m1, *m2])?;
            if hours > 23 || mins > 59 {
                return None;
            }
            let total = i64::from(hours) * 3_600 + i64::from(mins) * 60;
            Some(if *sign == b'-' { -total } else { total })
        }
        _ => None,
    }
}

fn is_leap_year(year: i64) -> bool {
    (year % 4 == 0 && year % 100 != 0) || (year % 400 == 0)
}

fn days_in_month(year: i64, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if is_leap_year(year) {
                29
            } else {
                28
            }
        }
        _ => 0,
    }
}

/// Howard Hinnant's civil-from-days inverse: days since 1970-01-01.
fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    let y = year - i64::from(month <= 2);
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let m = i64::from(month);
    let d = i64::from(day);
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_valid_rfc3339_timestamps() {
        let cases = [
            ("1970-01-01T00:00:00Z", Some(0)),
            ("2026-12-17T08:00:00.000Z", Some(1_797_494_400)),
            ("2026-12-17T13:00:00+05:00", Some(1_797_494_400)),
            ("2024-02-29T12:30:45.123456Z", Some(1_709_209_845)),
            ("2025-02-29T00:00:00Z", None),
            ("not-a-timestamp", None),
            ("2026-12-17T08:00:00", None),
        ];
        for (input, expected) in cases {
            assert_eq!(parse_rfc3339_secs(input), expected, "input: {input}");
        }
    }

    #[test]
    fn converts_epoch_millis_to_secs() {
        assert_eq!(millis_to_secs(1_797_498_001_000), 1_797_498_001);
        assert_eq!(millis_to_secs(0), 0);
    }
}
