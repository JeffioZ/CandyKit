//! Incremental local JSONL session log scanner for Claude Code and OpenAI Codex CLI.
//!
//! Only inspects `.jsonl` files modified within the last 7 days, caching parsed
//! per-file token & cost totals by `(mtime, file_len, day_key)` in memory so
//! repeated refreshes skip unchanged files in <1ms.

use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use candykit_core::agent_usage::{TokenUsageSummary, estimate_model_cost_usd, parse_iso8601_unix};
use candypack::Value;

#[derive(Clone, Copy)]
struct CachedFileStats {
    mtime_secs: i64,
    len: u64,
    day_bucket: i64,
    today_tokens: u64,
    today_cost: f64,
    week_tokens: u64,
    week_cost: f64,
}

static LOG_CACHE: LazyLock<Mutex<HashMap<PathBuf, CachedFileStats>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

pub(crate) fn now_unix_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// Computes local midnight UTC timestamp using Windows local timezone bias.
fn local_today_start_unix(now_unix: i64) -> i64 {
    // Use Win32 GetTimeZoneInformation to get exact local offset without external crates.
    let offset_secs = local_tz_offset_secs();
    let local_now = now_unix + offset_secs;
    let local_midnight = local_now - local_now.rem_euclid(86400);
    local_midnight - offset_secs
}

fn local_tz_offset_secs() -> i64 {
    use windows::Win32::System::Time::{GetTimeZoneInformation, TIME_ZONE_INFORMATION};
    let mut tzi = TIME_ZONE_INFORMATION::default();
    let kind = unsafe { GetTimeZoneInformation(&mut tzi) };
    let bias_mins = match kind {
        2 => tzi.Bias + tzi.DaylightBias,
        1 => tzi.Bias + tzi.StandardBias,
        _ => tzi.Bias,
    };
    // Win32 Bias is UTC - Local (minutes), so Local = UTC - Bias * 60.
    -(i64::from(bias_mins) * 60)
}

/// Scans `%USERPROFILE%\.claude\projects\**\*.jsonl` incrementally for today / 7-day usage.
pub(crate) fn scan_claude_logs(root: &Path) -> Option<TokenUsageSummary> {
    if !root.is_dir() {
        return None;
    }
    scan_jsonl_tree(root, parse_claude_line)
}

/// Scans `%USERPROFILE%\.codex\sessions\**\*.jsonl` incrementally for today / 7-day usage.
pub(crate) fn scan_codex_logs(root: &Path) -> Option<TokenUsageSummary> {
    if !root.is_dir() {
        return None;
    }
    scan_jsonl_tree(root, parse_codex_line)
}

type LineParser = fn(&str, i64, i64) -> Option<(bool, u64, f64)>;

fn scan_jsonl_tree(root: &Path, line_parser: LineParser) -> Option<TokenUsageSummary> {
    let now = now_unix_secs();
    let today_start = local_today_start_unix(now);
    let week_start = today_start - 6 * 86400;
    let day_bucket = today_start / 86400;

    let mut files = Vec::new();
    collect_recent_jsonl(root, week_start, 0, &mut files);
    if files.is_empty() {
        return None;
    }

    let mut total = TokenUsageSummary::default();
    let mut uncached: Vec<(PathBuf, i64, u64)> = Vec::new();
    {
        let cache = LOG_CACHE.lock().unwrap_or_else(|e| e.into_inner());
        for (path, mtime_secs, len) in files {
            if let Some(hit) = cache.get(&path)
                && hit.mtime_secs == mtime_secs
                && hit.len == len
                && hit.day_bucket == day_bucket
            {
                total.today_tokens = total.today_tokens.saturating_add(hit.today_tokens);
                total.today_cost_usd += hit.today_cost;
                total.week_tokens = total.week_tokens.saturating_add(hit.week_tokens);
                total.week_cost_usd += hit.week_cost;
            } else {
                uncached.push((path, mtime_secs, len));
            }
        }
    }

    if !uncached.is_empty() {
        let mut fresh_entries = Vec::with_capacity(uncached.len());
        for (path, mtime_secs, len) in uncached {
            let stats = parse_file(&path, today_start, week_start, line_parser);
            total.today_tokens = total.today_tokens.saturating_add(stats.0);
            total.today_cost_usd += stats.1;
            total.week_tokens = total.week_tokens.saturating_add(stats.2);
            total.week_cost_usd += stats.3;
            fresh_entries.push((
                path,
                CachedFileStats {
                    mtime_secs,
                    len,
                    day_bucket,
                    today_tokens: stats.0,
                    today_cost: stats.1,
                    week_tokens: stats.2,
                    week_cost: stats.3,
                },
            ));
        }
        let mut cache = LOG_CACHE.lock().unwrap_or_else(|e| e.into_inner());
        for (path, entry) in fresh_entries {
            cache.insert(path, entry);
        }
        // Bound memory cache size.
        if cache.len() > 1024 {
            cache.retain(|_, v| v.day_bucket == day_bucket);
        }
    }

    Some(total)
}

fn collect_recent_jsonl(
    dir: &Path,
    min_mtime: i64,
    depth: usize,
    out: &mut Vec<(PathBuf, i64, u64)>,
) {
    if depth > 6 {
        return;
    }
    let Ok(rd) = fs::read_dir(dir) else {
        return;
    };
    for entry in rd.flatten() {
        let path = entry.path();
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.file_type().is_symlink() {
            continue;
        }
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
            if (meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT) != 0 {
                continue;
            }
        }
        if meta.is_dir() {
            collect_recent_jsonl(&path, min_mtime, depth + 1, out);
            continue;
        }
        if !meta.is_file() {
            continue;
        }
        if path.extension().and_then(|e| e.to_str()) != Some("jsonl") {
            continue;
        }
        let mtime_secs = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        if mtime_secs >= min_mtime {
            out.push((path, mtime_secs, meta.len()));
        }
    }
}

fn parse_file(
    path: &Path,
    today_start: i64,
    week_start: i64,
    line_parser: LineParser,
) -> (u64, f64, u64, f64) {
    let Ok(file) = File::open(path) else {
        return (0, 0.0, 0, 0.0);
    };
    let reader = BufReader::with_capacity(16 * 1024, file);
    let mut today_tok = 0u64;
    let mut today_cost = 0.0f64;
    let mut week_tok = 0u64;
    let mut week_cost = 0.0f64;

    for line in reader.lines().map_while(Result::ok) {
        if let Some((is_today, tok, cost)) = line_parser(&line, today_start, week_start) {
            week_tok = week_tok.saturating_add(tok);
            week_cost += cost;
            if is_today {
                today_tok = today_tok.saturating_add(tok);
                today_cost += cost;
            }
        }
    }
    (today_tok, today_cost, week_tok, week_cost)
}

fn json_u64(v: &Value, key: &str) -> u64 {
    v.get(key)
        .and_then(|x| x.as_i64().or_else(|| x.as_f64().map(|f| f as i64)))
        .map(|n| n.max(0) as u64)
        .unwrap_or(0)
}

/// Parses one Claude Code JSONL record containing `message.usage`.
fn parse_claude_line(line: &str, today_start: i64, week_start: i64) -> Option<(bool, u64, f64)> {
    if !line.contains("\"usage\"") {
        return None;
    }
    let val: Value = candypack::json::from_str(line).ok()?;
    let ts = val
        .get("timestamp")
        .and_then(Value::as_str)
        .and_then(parse_iso8601_unix)?;
    if ts < week_start {
        return None;
    }
    let msg = val.get("message")?;
    let usage = msg.get("usage")?;
    let input = json_u64(usage, "input_tokens");
    let output = json_u64(usage, "output_tokens");
    let cache_read = json_u64(usage, "cache_read_input_tokens");
    let cache_create = json_u64(usage, "cache_creation_input_tokens");
    let total = input
        .saturating_add(output)
        .saturating_add(cache_read)
        .saturating_add(cache_create);
    if total == 0 {
        return None;
    }
    let model = msg
        .get("model")
        .and_then(Value::as_str)
        .unwrap_or("claude-sonnet");
    let cost = estimate_model_cost_usd(model, input, output, cache_read, cache_create);
    Some((ts >= today_start, total, cost))
}

/// Parses one Codex CLI JSONL record containing `token_count` / `usage`.
fn parse_codex_line(line: &str, today_start: i64, week_start: i64) -> Option<(bool, u64, f64)> {
    if !line.contains("token") && !line.contains("usage") {
        return None;
    }
    let val: Value = candypack::json::from_str(line).ok()?;
    let ts = val
        .get("timestamp")
        .and_then(Value::as_str)
        .and_then(parse_iso8601_unix)?;
    if ts < week_start {
        return None;
    }
    let payload = val.get("payload").unwrap_or(&val);
    let info = payload.get("info").unwrap_or(payload);
    // Only read per-turn `last_token_usage` so cumulative session totals are never double-counted.
    let usage = info.get("last_token_usage")?;
    let input = json_u64(usage, "input_tokens");
    let output = json_u64(usage, "output_tokens");
    let cached = json_u64(usage, "cached_input_tokens");
    let total = input.saturating_add(output);
    if total == 0 {
        return None;
    }
    let non_cached_in = input.saturating_sub(cached);
    let model = payload
        .get("model")
        .and_then(Value::as_str)
        .unwrap_or("gpt-5-codex");
    let cost = estimate_model_cost_usd(model, non_cached_in, output, cached, 0);
    Some((ts >= today_start, total, cost))
}
