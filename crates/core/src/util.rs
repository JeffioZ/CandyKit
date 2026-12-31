//! Shared low-level utilities for `candykit-core`:
//! - Strict, zero-panic, timezone-aware ISO-8601 timestamp parsing.
//! - Concurrency-safe, crash-safe atomic file persistence.

use std::io::Write;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::error::CoreError;

static TMP_SEQ: AtomicU64 = AtomicU64::new(0);

/// Parse an ASCII decimal unsigned integer of exact length from `bytes`,
/// returning `None` if any byte is not an ASCII digit.
#[inline]
fn parse_ascii_u32(bytes: &[u8]) -> Option<u32> {
    if bytes.is_empty() {
        return None;
    }
    let mut acc: u32 = 0;
    for &b in bytes {
        if !b.is_ascii_digit() {
            return None;
        }
        acc = acc.checked_mul(10)?.checked_add((b - b'0') as u32)?;
    }
    Some(acc)
}

#[inline]
const fn is_leap_year(y: i64) -> bool {
    (y % 4 == 0 && y % 100 != 0) || (y % 400 == 0)
}

#[inline]
const fn days_in_month(y: i64, m: u32) -> u32 {
    match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if is_leap_year(y) {
                29
            } else {
                28
            }
        }
        _ => 0,
    }
}

/// Parses an ISO-8601 / RFC-3339 timestamp string (e.g.
/// `2026-04-06T12:34:56Z`, `2026-04-06T12:34:56.789+08:00`,
/// `2026-04-06 12:34:56-0500`) into Unix epoch seconds.
///
/// Pure byte-level parsing: never panics on non-ASCII / multi-byte UTF-8 input,
/// rejects negative or out-of-range calendar/clock fields, and properly applies
/// explicit timezone offsets when present (bare timestamps default to UTC).
pub fn parse_iso8601_unix(raw: &str) -> Option<i64> {
    let b = raw.trim().as_bytes();
    if b.len() < 19 {
        return None;
    }
    if b[4] != b'-'
        || b[7] != b'-'
        || (b[10] != b'T' && b[10] != b't' && b[10] != b' ')
        || b[13] != b':'
        || b[16] != b':'
    {
        return None;
    }

    let year = parse_ascii_u32(&b[0..4])? as i64;
    let month = parse_ascii_u32(&b[5..7])?;
    let day = parse_ascii_u32(&b[8..10])?;
    let hour = parse_ascii_u32(&b[11..13])?;
    let min = parse_ascii_u32(&b[14..16])?;
    let sec = parse_ascii_u32(&b[17..19])?;

    if !(1..=12).contains(&month)
        || day == 0
        || day > days_in_month(year, month)
        || hour > 23
        || min > 59
        || sec > 60
    {
        return None;
    }

    // Parse optional fractional seconds and optional timezone offset.
    let mut rest = &b[19..];
    if rest.first() == Some(&b'.') {
        rest = &rest[1..];
        let frac_end = rest
            .iter()
            .position(|c| !c.is_ascii_digit())
            .unwrap_or(rest.len());
        if frac_end == 0 {
            return None;
        }
        rest = &rest[frac_end..];
    }

    let tz_offset_secs: i64 = if rest.is_empty() || rest == b"Z" || rest == b"z" {
        0
    } else if matches!(rest[0], b'+' | b'-') {
        let sign: i64 = if rest[0] == b'+' { 1 } else { -1 };
        let (th, tm) = if rest.len() == 6 && rest[3] == b':' {
            (parse_ascii_u32(&rest[1..3])?, parse_ascii_u32(&rest[4..6])?)
        } else if rest.len() == 5 {
            (parse_ascii_u32(&rest[1..3])?, parse_ascii_u32(&rest[3..5])?)
        } else {
            return None;
        };
        if th > 23 || tm > 59 {
            return None;
        }
        sign * (th as i64 * 3600 + tm as i64 * 60)
    } else {
        return None;
    };

    // Howard Hinnant civil-from-days inverse algorithm (days since 1970-01-01).
    let m = month as i64;
    let d = day as i64;
    let y = year - i64::from(m <= 2);
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;

    let secs = days
        .checked_mul(86_400)?
        .checked_add(hour as i64 * 3600 + min as i64 * 60 + sec as i64)?
        .checked_sub(tz_offset_secs)?;
    Some(secs)
}

/// Atomically writes `bytes` to `path` using a unique per-write temporary file
/// in the same directory (`sync_all` + `rename`).
///
/// Safe under concurrent writers in the same process (uses `pid` + monotonic
/// atomic sequence counter) and cleans up the temporary file on any I/O error
/// without destroying the existing destination file.
pub fn atomic_write(path: &Path, bytes: &[u8]) -> Result<(), CoreError> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent).map_err(|source| CoreError::Io {
            path: parent.to_path_buf(),
            source,
        })?;
    }

    let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp_name = format!(
        ".{}-{}-{seq}.tmp",
        path.file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("candykit"),
        std::process::id(),
    );
    let tmp_path = path.with_file_name(tmp_name);

    let write_res = (|| -> std::io::Result<()> {
        let mut file = std::fs::File::create(&tmp_path)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        Ok(())
    })();

    if let Err(source) = write_res {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(CoreError::Io {
            path: tmp_path,
            source,
        });
    }

    if let Err(source) = std::fs::rename(&tmp_path, path) {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(CoreError::Io {
            path: path.to_path_buf(),
            source,
        });
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_iso8601_handles_utc_offsets_and_fractional() {
        assert_eq!(parse_iso8601_unix("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(
            parse_iso8601_unix("2026-04-06T08:00:00+08:00"),
            parse_iso8601_unix("2026-04-06T00:00:00Z")
        );
        assert_eq!(
            parse_iso8601_unix("2026-04-06T00:00:00.123456-0500"),
            Some(parse_iso8601_unix("2026-04-06T05:00:00Z").unwrap())
        );
    }

    #[test]
    fn parse_iso8601_rejects_malformed_utf8_and_negative_fields() {
        // Multi-byte UTF-8 inside fixed byte slices must never panic.
        assert_eq!(parse_iso8601_unix("2026-01-01T12:00:1é"), None);
        assert_eq!(parse_iso8601_unix("2026-01-01T12:00:00+08:é"), None);
        assert_eq!(parse_iso8601_unix("2026-01-01T-1:-1:-1Z"), None);
        assert_eq!(parse_iso8601_unix("2026-01-01T12:00:00+-5:00"), None);
        // Invalid calendar dates (non-leap Feb 29).
        assert_eq!(parse_iso8601_unix("2025-02-29T00:00:00Z"), None);
        assert!(parse_iso8601_unix("2024-02-29T00:00:00Z").is_some());
    }
}
