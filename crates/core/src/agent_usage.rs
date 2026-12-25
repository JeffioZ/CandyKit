//! Pure domain models, parsers, formatters, and cost estimators for AI Agent
//! quota and local usage tracking.
//!
//! Zero OS dependencies — all file I/O, DPAPI secrets, and WinHTTP calls live
//! in `apps/candykit/src/agent_usage/`.

use std::collections::BTreeMap;

use candypack::{CandyPack, Value};

/// Opening-window auto-refresh cooldown (seconds).
pub const OPEN_REFRESH_COOLDOWN_SECS: i64 = 5 * 60;
/// Manual refresh anti-spam cooldown (seconds).
pub const MANUAL_REFRESH_COOLDOWN_SECS: i64 = 15;
/// Default 429 rate-limit backoff duration when `Retry-After` is missing (seconds).
pub const DEFAULT_RATE_LIMIT_BACKOFF_SECS: i64 = 15 * 60;
/// Threshold below or equal to which a primary quota window is flagged as low.
pub const LOW_QUOTA_THRESHOLD_PCT: u8 = 20;

/// Supported AI agent / API quota providers in fixed display order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, CandyPack)]
#[pack(rename_all = "snake_case")]
pub enum AgentProviderId {
    Antigravity,
    ClaudeCode,
    CodexCli,
    GitHubCopilot,
    OpenRouter,
    DeepSeek,
    GeminiCli,
}

impl AgentProviderId {
    /// Fixed stable display order for the standalone page (prevents row jumping).
    pub const ALL: [Self; 7] = [
        Self::Antigravity,
        Self::ClaudeCode,
        Self::CodexCli,
        Self::GitHubCopilot,
        Self::OpenRouter,
        Self::DeepSeek,
        Self::GeminiCli,
    ];

    /// Providers actively queried in Phase 1 (excluding probe-only placeholders).
    pub const ACTIVE_SUPPORTED: [Self; 6] = [
        Self::Antigravity,
        Self::ClaudeCode,
        Self::CodexCli,
        Self::GitHubCopilot,
        Self::OpenRouter,
        Self::DeepSeek,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Antigravity => "antigravity",
            Self::ClaudeCode => "claude_code",
            Self::CodexCli => "codex_cli",
            Self::GitHubCopilot => "github_copilot",
            Self::OpenRouter => "openrouter",
            Self::DeepSeek => "deepseek",
            Self::GeminiCli => "gemini_cli",
        }
    }

    pub const fn display_name(self) -> &'static str {
        match self {
            Self::Antigravity => "Antigravity",
            Self::ClaudeCode => "Claude",
            Self::CodexCli => "Codex",
            Self::GitHubCopilot => "Copilot",
            Self::OpenRouter => "OpenRouter",
            Self::DeepSeek => "DeepSeek",
            Self::GeminiCli => "Gemini",
        }
    }

    pub const fn short_name(self) -> &'static str {
        self.display_name()
    }

    pub const fn is_api_key(self) -> bool {
        matches!(self, Self::OpenRouter | Self::DeepSeek)
    }

    pub const fn is_probe_only(self) -> bool {
        matches!(self, Self::GeminiCli)
    }
}

/// Background refresh cadence for AI Agent quota snapshots.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, CandyPack)]
#[pack(rename_all = "snake_case")]
pub enum AgentSyncInterval {
    #[default]
    Every15Min,
    Every30Min,
    ManualOnly,
}

impl AgentSyncInterval {
    pub const ALL: [Self; 3] = [Self::Every15Min, Self::Every30Min, Self::ManualOnly];

    pub const fn as_secs(self) -> Option<i64> {
        match self {
            Self::Every15Min => Some(15 * 60),
            Self::Every30Min => Some(30 * 60),
            Self::ManualOnly => None,
        }
    }
}

/// Snapshot health status for a single provider.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, CandyPack)]
#[pack(rename_all = "snake_case")]
pub enum ProviderStatus {
    #[default]
    Ok,
    Low,
    Backoff,
    Unauthenticated,
    Error,
}

/// One quota or balance window (e.g. 5h window, 7d window, monthly requests, or USD/CNY balance).
#[derive(Debug, Clone, PartialEq, Default, CandyPack)]
#[pack(default)]
pub struct QuotaWindow {
    /// Short machine or display label (e.g. `"5h"`, `"7d"`, `"monthly"`, `"balance"`).
    pub label: String,
    /// Remaining percentage clamped to `0..=100` (used for progress bars and urgent sorting).
    pub remain_pct: u8,
    /// Human-readable remaining summary (e.g. `"14%"`, `"188 / 300"`, `"$18.45"`, `"¥42.80"`).
    pub detail: String,
    /// Optional reset UTC timestamp in seconds.
    pub reset_at_unix: Option<i64>,
    /// Fallback or supplementary reset hint (e.g. `"$6.55 / $25.00"`).
    pub reset_hint: String,
}

/// Local JSONL or official API usage summary (USD-denominated only).
#[derive(Debug, Clone, PartialEq, Default, CandyPack)]
#[pack(default)]
pub struct TokenUsageSummary {
    pub today_tokens: u64,
    pub today_cost_usd: f64,
    pub week_tokens: u64,
    pub week_cost_usd: f64,
    /// Optional request count (e.g. GitHub Copilot premium requests).
    pub today_requests: Option<u64>,
    pub week_requests: Option<u64>,
}

/// Cached quota + local usage snapshot for one provider.
#[derive(Debug, Clone, PartialEq, CandyPack)]
#[pack(default)]
pub struct ProviderSnapshot {
    pub id: AgentProviderId,
    pub status: ProviderStatus,
    pub plan: String,
    pub account: String,
    pub windows: Vec<QuotaWindow>,
    pub usage: Option<TokenUsageSummary>,
    /// Whether this provider's cost belongs to the top-level USD estimate sum.
    pub currency_usd: bool,
    pub updated_at_unix: i64,
    pub retry_after_unix: Option<i64>,
    pub error_message: Option<String>,
    pub cred_path: String,
    pub log_path: String,
}

impl Default for ProviderSnapshot {
    fn default() -> Self {
        Self {
            id: AgentProviderId::ClaudeCode,
            status: ProviderStatus::Unauthenticated,
            plan: String::new(),
            account: String::new(),
            windows: Vec::new(),
            usage: None,
            currency_usd: true,
            updated_at_unix: 0,
            retry_after_unix: None,
            error_message: None,
            cred_path: String::new(),
            log_path: String::new(),
        }
    }
}

impl ProviderSnapshot {
    /// Stable map key for `AgentUsageStore` (supports multiple accounts per provider).
    pub fn store_key(&self) -> String {
        let acct = self.account.trim();
        if acct.is_empty() {
            self.id.as_str().to_string()
        } else {
            format!("{}:{}", self.id.as_str(), acct.to_ascii_lowercase())
        }
    }

    /// Primary remaining percentage used for urgent sorting on Home & Tray.
    pub fn primary_remain_pct(&self) -> u8 {
        self.windows.first().map(|w| w.remain_pct).unwrap_or(100)
    }

    /// Whether this provider is currently inside a 429 rate-limit backoff window.
    pub fn is_in_backoff(&self, now_unix: i64) -> bool {
        self.retry_after_unix.is_some_and(|until| until > now_unix)
    }

    /// Recomputes `status` from windows and backoff state.
    pub fn recompute_status(&mut self, now_unix: i64) {
        if self.is_in_backoff(now_unix) {
            self.status = ProviderStatus::Backoff;
            return;
        }
        if self.error_message.is_some() && self.windows.is_empty() {
            self.status = ProviderStatus::Error;
            return;
        }
        if self
            .windows
            .first()
            .is_some_and(|w| w.remain_pct <= LOW_QUOTA_THRESHOLD_PCT)
        {
            self.status = ProviderStatus::Low;
        } else if !self.windows.is_empty() {
            self.status = ProviderStatus::Ok;
        }
    }
}

/// On-disk snapshot cache (`<data_dir>/agent_usage.json`).
#[derive(Debug, Clone, PartialEq, Default, CandyPack)]
#[pack(default)]
pub struct AgentUsageStore {
    pub last_sync_unix: i64,
    #[pack(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub snapshots: BTreeMap<String, ProviderSnapshot>,
}

impl AgentUsageStore {
    /// Returns the most recently updated snapshot for `id`.
    pub fn get(&self, id: AgentProviderId) -> Option<&ProviderSnapshot> {
        self.snapshots_for(id).into_iter().next()
    }

    /// Returns all cached account snapshots for `id`, newest updated first.
    pub fn snapshots_for(&self, id: AgentProviderId) -> Vec<&ProviderSnapshot> {
        let mut list: Vec<&ProviderSnapshot> =
            self.snapshots.values().filter(|s| s.id == id).collect();
        list.sort_by(|a, b| {
            b.updated_at_unix
                .cmp(&a.updated_at_unix)
                .then_with(|| a.account.cmp(&b.account))
        });
        list
    }

    pub fn get_by_key(&self, key: &str) -> Option<&ProviderSnapshot> {
        self.snapshots.get(key)
    }

    pub fn remove_by_key(&mut self, key: &str) -> bool {
        self.snapshots.remove(key).is_some()
    }

    pub fn upsert(&mut self, snap: ProviderSnapshot) {
        let key = snap.store_key();
        // If we now have a concrete account identity, drop any legacy account-less placeholder.
        if !snap.account.trim().is_empty() {
            self.snapshots.remove(snap.id.as_str());
        }
        self.snapshots.insert(key, snap);
    }

    /// Returns up to `limit` snapshots across enabled providers, lowest remaining % first.
    pub fn urgent_snapshots(
        &self,
        enabled: &[AgentProviderId],
        limit: usize,
    ) -> Vec<&ProviderSnapshot> {
        let mut list: Vec<(u8, usize, &ProviderSnapshot)> = Vec::new();
        for (ord, &id) in enabled.iter().enumerate() {
            if id.is_probe_only() {
                continue;
            }
            for snap in self.snapshots_for(id) {
                list.push((snap.primary_remain_pct(), ord, snap));
            }
        }
        list.sort_by_key(|(pct, ord, _)| (*pct, *ord));
        list.into_iter().take(limit).map(|(_, _, s)| s).collect()
    }

    /// Returns up to `limit` enabled providers ordered by lowest remaining percentage first.
    pub fn urgent_providers(
        &self,
        enabled: &[AgentProviderId],
        limit: usize,
    ) -> Vec<AgentProviderId> {
        let mut list: Vec<(u8, usize, AgentProviderId)> = enabled
            .iter()
            .copied()
            .filter(|id| !id.is_probe_only())
            .enumerate()
            .map(|(ord, id)| {
                let pct = self.get(id).map(|s| s.primary_remain_pct()).unwrap_or(100);
                (pct, ord, id)
            })
            .collect();
        list.sort_by_key(|(pct, ord, _)| (*pct, *ord));
        list.into_iter().take(limit).map(|(_, _, id)| id).collect()
    }

    /// Aggregates USD-denominated local/API usage across enabled providers.
    pub fn aggregate_usd_usage(&self, enabled: &[AgentProviderId], week: bool) -> (u64, f64) {
        let mut tokens = 0u64;
        let mut cost = 0.0f64;
        for &id in enabled {
            if let Some(snap) = self.get(id)
                && snap.currency_usd
                && let Some(u) = &snap.usage
            {
                if week {
                    tokens = tokens.saturating_add(u.week_tokens);
                    cost += u.week_cost_usd;
                } else {
                    tokens = tokens.saturating_add(u.today_tokens);
                    cost += u.today_cost_usd;
                }
            }
        }
        (tokens, cost)
    }

    /// Count of cached snapshots across enabled providers currently flagged as `Low`.
    pub fn low_count(&self, enabled: &[AgentProviderId]) -> usize {
        enabled
            .iter()
            .flat_map(|&id| self.snapshots_for(id))
            .filter(|s| s.status == ProviderStatus::Low)
            .count()
    }
}

/// Masks an email address, `@username`, or `Key: label` for privacy display.
pub fn mask_account(raw: &str) -> String {
    let s = raw.trim();
    if s.is_empty() {
        return String::new();
    }
    if let Some((local, domain)) = s.split_once('@')
        && !local.is_empty()
        && !domain.is_empty()
    {
        let prefix: String = local.chars().take(2).collect();
        return format!("{prefix}***@{domain}");
    }
    if let Some(rest) = s.strip_prefix('@') {
        let prefix: String = rest.chars().take(2).collect();
        return format!("@{prefix}***");
    }
    if let Some(rest) = s.strip_prefix("Key:") {
        let trimmed = rest.trim();
        let prefix: String = trimmed.chars().take(2).collect();
        return format!("Key: {prefix}***");
    }
    let prefix: String = s.chars().take(2).collect();
    format!("{prefix}***")
}

/// Compact token formatting (`1.42M`, `640K`, `850`).
pub fn format_tokens(tokens: u64) -> String {
    if tokens >= 1_000_000 {
        format!("{:.2}M", tokens as f64 / 1_000_000.0)
    } else if tokens >= 1_000 {
        format!("{:.0}K", tokens as f64 / 1_000.0)
    } else {
        tokens.to_string()
    }
}

/// Compact USD formatting (`$6.42`, `$0.08`).
pub fn format_usd(cost: f64) -> String {
    format!("${:.2}", cost.max(0.0))
}

/// Compact countdown formatting (`1h 12m`, `45m`, `3d`, `<1m`).
pub fn format_countdown(reset_at_unix: i64, now_unix: i64) -> String {
    let diff = reset_at_unix - now_unix;
    if diff <= 0 {
        return "0m".to_string();
    }
    if diff < 60 {
        return "<1m".to_string();
    }
    let mins = (diff + 59) / 60;
    if mins < 60 {
        format!("{mins}m")
    } else if mins < 24 * 60 {
        let h = mins / 60;
        let m = mins % 60;
        if m == 0 {
            format!("{h}h")
        } else {
            format!("{h}h {m}m")
        }
    } else {
        let d = (mins + 12 * 60) / (24 * 60);
        format!("{d}d")
    }
}

/// Minimal RFC-3339 / ISO-8601 UTC timestamp parser (`YYYY-MM-DDTHH:MM:SS(.fff)?(Z|+00:00)`).
pub fn parse_iso8601_unix(s: &str) -> Option<i64> {
    let s = s.trim();
    if s.len() < 19 {
        return None;
    }
    let b = s.as_bytes();
    if b[4] != b'-'
        || b[7] != b'-'
        || (b[10] != b'T' && b[10] != b' ')
        || b[13] != b':'
        || b[16] != b':'
    {
        return None;
    }
    let year: i64 = s[0..4].parse().ok()?;
    let month: i64 = s[5..7].parse().ok()?;
    let day: i64 = s[8..10].parse().ok()?;
    let hour: i64 = s[11..13].parse().ok()?;
    let min: i64 = s[14..16].parse().ok()?;
    let sec: i64 = s[17..19].parse().ok()?;
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) || hour > 23 || min > 59 || sec > 60 {
        return None;
    }
    // Howard Hinnant's civil-to-days algorithm.
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let m = month;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146097 + doe - 719468;
    let mut unix = days * 86400 + hour * 3600 + min * 60 + sec;

    // Optional timezone offset after seconds/fractional seconds (e.g. +08:00 / -05:00).
    let rest = &s[19..];
    let tz_start = rest.find(['Z', 'z', '+', '-']);
    if let Some(idx) = tz_start {
        let tz = &rest[idx..];
        let tb = tz.as_bytes();
        if (tb[0] == b'+' || tb[0] == b'-')
            && tz.len() >= 6
            && tb[3] == b':'
            && let (Ok(th), Ok(tm)) = (tz[1..3].parse::<i64>(), tz[4..6].parse::<i64>())
        {
            let offset = (th * 3600) + (tm * 60);
            if tb[0] == b'+' {
                unix -= offset;
            } else {
                unix += offset;
            }
        }
    }
    Some(unix)
}

/// Decodes a Base64URL string (with or without padding) into raw bytes.
fn decode_base64url(input: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(input.len() * 3 / 4);
    let mut buf = 0u32;
    let mut bits = 0u8;
    for b in input.bytes() {
        if b == b'=' {
            break;
        }
        let val = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'-' | b'+' => 62,
            b'_' | b'/' => 63,
            b' ' | b'\n' | b'\r' | b'\t' => continue,
            _ => return None,
        };
        buf = (buf << 6) | u32::from(val);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buf >> bits) as u8);
        }
    }
    Some(out)
}

/// Extracts `(email, plan)` from an OpenAI/Google JWT `id_token` locally without network calls.
pub fn decode_jwt_email_and_plan(jwt: &str) -> (Option<String>, Option<String>) {
    let Some(payload_b64) = jwt.split('.').nth(1) else {
        return (None, None);
    };
    let Some(bytes) = decode_base64url(payload_b64) else {
        return (None, None);
    };
    let Ok(text) = String::from_utf8(bytes) else {
        return (None, None);
    };
    let Ok(val) = candypack::json::from_str::<Value>(&text) else {
        return (None, None);
    };
    let email = json_str(&val, "email").map(str::to_string);
    let plan = val
        .get("https://api.openai.com/auth")
        .and_then(|a| json_str(a, "chatgpt_plan_type"))
        .map(format_openai_plan);
    (email, plan)
}

fn format_openai_plan(raw: &str) -> String {
    match raw.trim().to_ascii_lowercase().as_str() {
        "plus" => "Plus".to_string(),
        "pro" => "Pro".to_string(),
        "prolite" | "pro_lite" | "pro-lite" => "Pro Lite".to_string(),
        "go" => "Go".to_string(),
        "team" => "Team".to_string(),
        "enterprise" => "Enterprise".to_string(),
        "edu" => "Edu".to_string(),
        "free" => "Free".to_string(),
        other if !other.is_empty() => title_case_plan(other),
        _ => String::new(),
    }
}

pub fn format_claude_plan(raw: &str) -> String {
    match raw.trim().to_ascii_lowercase().as_str() {
        "pro" | "claude_pro" => "Pro".to_string(),
        "max" | "claude_max" => "Max".to_string(),
        "max_5x" | "default_claude_max_5x" => "Max 5x".to_string(),
        "max_20x" | "default_claude_max_20x" => "Max 20x".to_string(),
        "team" => "Team".to_string(),
        "enterprise" => "Enterprise".to_string(),
        "free" => "Free".to_string(),
        other if !other.is_empty() => title_case_plan(other),
        _ => String::new(),
    }
}

fn title_case_plan(raw: &str) -> String {
    raw.split(['_', '-', ' '])
        .filter(|s| !s.is_empty())
        .map(|part| {
            let mut chars = part.chars();
            match chars.next() {
                Some(first) => format!("{}{}", first.to_uppercase(), chars.as_str()),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn json_str<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
    v.get(key).and_then(Value::as_str).filter(|s| !s.is_empty())
}

fn json_f64(v: &Value, key: &str) -> Option<f64> {
    let val = v.get(key)?;
    val.as_f64().or_else(|| val.as_i64().map(|i| i as f64))
}

/// Parses Anthropic `GET /api/oauth/usage` JSON payload into quota windows.
pub fn parse_claude_usage_json(body: &str) -> Result<Vec<QuotaWindow>, String> {
    let val: Value = candypack::json::from_str(body).map_err(|e| format!("invalid json: {e}"))?;
    let mut windows = Vec::new();
    for (field, label) in [("five_hour", "5h"), ("seven_day", "7d")] {
        if let Some(obj) = val.get(field)
            && let Some(util) = json_f64(obj, "utilization")
        {
            let used = util.clamp(0.0, 100.0);
            let remain = (100.0 - used).round().clamp(0.0, 100.0) as u8;
            let reset_at = json_str(obj, "resets_at").and_then(parse_iso8601_unix);
            windows.push(QuotaWindow {
                label: label.to_string(),
                remain_pct: remain,
                detail: format!("{remain}%"),
                reset_at_unix: reset_at,
                reset_hint: String::new(),
            });
        }
    }
    if windows.is_empty() {
        return Err("no usage windows in response".to_string());
    }
    Ok(windows)
}

pub type ParsedQuotaMeta = (Vec<QuotaWindow>, Option<String>, Option<String>);
pub type ParsedCopilotUsage = (Vec<QuotaWindow>, Option<String>, Option<u64>);
pub type ParsedOpenRouterKey = (Vec<QuotaWindow>, Option<String>, Option<TokenUsageSummary>);

/// Parses OpenAI Codex `wham/usage` JSON payload (`rate_limit` + optional `additional_rate_limits`).
pub fn parse_codex_usage_json(body: &str, now_unix: i64) -> Result<ParsedQuotaMeta, String> {
    let val: Value = candypack::json::from_str(body).map_err(|e| format!("invalid json: {e}"))?;
    let plan = json_str(&val, "plan_type").map(format_openai_plan);
    let email = json_str(&val, "email").map(str::to_string);
    let mut windows = Vec::new();

    let parse_window = |obj: &Value, fallback_label: &str| -> Option<QuotaWindow> {
        let used_pct = json_f64(obj, "used_percent")?;
        let remain = (100.0 - used_pct.clamp(0.0, 100.0)).round() as u8;
        let label = match json_f64(obj, "limit_window_seconds").map(|s| s as i64) {
            Some(secs) if secs >= 5 * 86400 => "7d".to_string(),
            Some(secs) if secs <= 6 * 3600 => "5h".to_string(),
            _ => fallback_label.to_string(),
        };
        let reset_at = json_f64(obj, "reset_at")
            .map(|n| n as i64)
            .or_else(|| json_str(obj, "reset_at").and_then(parse_iso8601_unix))
            .or_else(|| {
                json_f64(obj, "reset_after_seconds")
                    .map(|s| s as i64)
                    .filter(|&s| s > 0)
                    .map(|s| now_unix + s)
            });
        Some(QuotaWindow {
            label,
            remain_pct: remain,
            detail: format!("{remain}%"),
            reset_at_unix: reset_at,
            reset_hint: String::new(),
        })
    };

    if let Some(rl) = val.get("rate_limit") {
        for (field, fallback_label) in [("primary_window", "5h"), ("secondary_window", "7d")] {
            if let Some(obj) = rl.get(field)
                && let Some(w) = parse_window(obj, fallback_label)
            {
                windows.push(w);
            }
        }
    }

    // Also inspect `additional_rate_limits` if weekly window lives there.
    if windows.len() < 2
        && let Some(arr) = val.get("additional_rate_limits").and_then(Value::as_array)
    {
        for item in arr {
            let rl = item.get("rate_limit").unwrap_or(item);
            for (field, fallback_label) in [("secondary_window", "7d"), ("primary_window", "5h")] {
                if let Some(obj) = rl.get(field)
                    && let Some(w) = parse_window(obj, fallback_label)
                    && !windows.iter().any(|x| x.label == w.label)
                {
                    windows.push(w);
                }
            }
        }
    }

    if windows.is_empty() {
        return Err("no rate_limit windows in response".to_string());
    }
    Ok((windows, plan, email))
}

/// Parses `agy usage --json` output into `(windows, optional account, optional plan)`.
pub fn parse_antigravity_usage_json(body: &str) -> Result<ParsedQuotaMeta, String> {
    // Some CLI builds emit trailing/leading non-JSON lines; locate the outer JSON object.
    let trimmed = body.trim();
    let json_slice = match (trimmed.find('{'), trimmed.rfind('}')) {
        (Some(s), Some(e)) if e >= s => &trimmed[s..=e],
        _ => return Err("no json object in agy usage output".to_string()),
    };
    let val: Value =
        candypack::json::from_str(json_slice).map_err(|e| format!("invalid json: {e}"))?;
    let data = val
        .get("command")
        .and_then(|c| c.get("data"))
        .or_else(|| val.get("data"))
        .unwrap_or(&val);
    let account = json_str(data, "email")
        .or_else(|| json_str(data, "account"))
        .or_else(|| data.get("user").and_then(|u| json_str(u, "email")))
        .or_else(|| json_str(&val, "email"))
        .map(str::to_string);
    let plan = json_str(data, "plan")
        .or_else(|| json_str(data, "tier"))
        .or_else(|| json_str(data, "plan_type"))
        .map(title_case_plan);
    let groups = data
        .get("groups")
        .and_then(Value::as_array)
        .ok_or_else(|| "missing groups in agy usage output".to_string())?;

    let mut best_5h: Option<QuotaWindow> = None;
    let mut best_7d: Option<QuotaWindow> = None;

    for g in groups {
        let Some(buckets) = g.get("buckets").and_then(Value::as_array) else {
            continue;
        };
        for b in buckets {
            let raw_id = json_str(b, "id").unwrap_or("").to_ascii_lowercase();
            let frac =
                json_f64(b, "remaining_fraction").or_else(|| json_f64(b, "remainingFraction"));
            let Some(frac) = frac else {
                continue;
            };
            let remain = (frac.clamp(0.0, 1.0) * 100.0).round() as u8;
            let reset_at = json_str(b, "reset_time")
                .or_else(|| json_str(b, "resetTime"))
                .and_then(parse_iso8601_unix)
                .filter(|&ts| ts > 86_400); // ignore 1970-01-01 placeholder
            let is_week =
                raw_id.contains("week") || raw_id.contains("7d") || raw_id.contains("7-day");
            let w = QuotaWindow {
                label: if is_week { "7d" } else { "5h" }.to_string(),
                remain_pct: remain,
                detail: format!("{remain}%"),
                reset_at_unix: reset_at,
                reset_hint: String::new(),
            };
            let slot = if is_week { &mut best_7d } else { &mut best_5h };
            // Keep the most constrained bucket across model groups so alerts surface accurately.
            if slot
                .as_ref()
                .is_none_or(|cur| w.remain_pct < cur.remain_pct)
            {
                *slot = Some(w);
            }
        }
    }

    let mut windows = Vec::new();
    if let Some(w) = best_5h {
        windows.push(w);
    }
    if let Some(w) = best_7d {
        windows.push(w);
    }
    if windows.is_empty() {
        return Err("no quota buckets in agy usage output".to_string());
    }
    Ok((windows, account, plan))
}

/// Parses GitHub Copilot internal user quota JSON (`quota_snapshots.premium_interactions`).
pub fn parse_copilot_usage_json(body: &str) -> Result<ParsedCopilotUsage, String> {
    let val: Value = candypack::json::from_str(body).map_err(|e| format!("invalid json: {e}"))?;
    let plan = json_str(&val, "copilot_plan").map(|p| match p.to_ascii_lowercase().as_str() {
        "individual" | "pro" => "Pro".to_string(),
        "pro_plus" => "Pro+".to_string(),
        "business" => "Business".to_string(),
        "enterprise" => "Enterprise".to_string(),
        "free" => "Free".to_string(),
        other => other.to_string(),
    });
    let reset_date = json_str(&val, "quota_reset_date").unwrap_or("").to_string();
    let mut windows = Vec::new();
    let mut used_reqs = None;

    if let Some(snaps) = val.get("quota_snapshots")
        && let Some(prem) = snaps.get("premium_interactions")
    {
        let ent = json_f64(prem, "entitlement").unwrap_or(0.0);
        let rem = json_f64(prem, "remaining").unwrap_or(0.0);
        let pct = json_f64(prem, "percent_remaining")
            .unwrap_or_else(|| {
                if ent > 0.0 {
                    (rem / ent) * 100.0
                } else {
                    100.0
                }
            })
            .clamp(0.0, 100.0)
            .round() as u8;
        let detail = if ent > 0.0 {
            used_reqs = Some((ent - rem).max(0.0).round() as u64);
            format!("{} / {}", rem.max(0.0).round() as u64, ent.round() as u64)
        } else {
            format!("{pct}%")
        };
        windows.push(QuotaWindow {
            label: "monthly".to_string(),
            remain_pct: pct,
            detail,
            reset_at_unix: parse_iso8601_unix(&reset_date),
            reset_hint: reset_date,
        });
    }
    if windows.is_empty() {
        return Err("no copilot quota_snapshots in response".to_string());
    }
    Ok((windows, plan, used_reqs))
}

/// Parses OpenRouter `GET /api/v1/auth/key` JSON response.
pub fn parse_openrouter_key_json(body: &str) -> Result<ParsedOpenRouterKey, String> {
    let val: Value = candypack::json::from_str(body).map_err(|e| format!("invalid json: {e}"))?;
    let data = val.get("data").unwrap_or(&val);
    let label = json_str(data, "label").map(|s| format!("Key: {s}"));
    let usage_daily = json_f64(data, "usage_daily").unwrap_or(0.0);
    let usage_weekly = json_f64(data, "usage_weekly").unwrap_or(usage_daily);
    let usage_total = json_f64(data, "usage").unwrap_or(0.0);
    let limit = json_f64(data, "limit");
    let limit_rem = json_f64(data, "limit_remaining");

    let (remain_pct, detail, hint) = match (limit, limit_rem) {
        (Some(lim), Some(rem)) if lim > 0.0 => {
            let pct = ((rem / lim) * 100.0).clamp(0.0, 100.0).round() as u8;
            (
                pct,
                format_usd(rem),
                format!("{} / {}", format_usd(usage_total), format_usd(lim)),
            )
        }
        (_, Some(rem)) => (100, format_usd(rem), format_usd(usage_total)),
        _ => (100, format_usd(usage_total), String::new()),
    };

    let windows = vec![QuotaWindow {
        label: "balance".to_string(),
        remain_pct,
        detail,
        reset_at_unix: None,
        reset_hint: hint,
    }];

    let summary = TokenUsageSummary {
        today_tokens: 0,
        today_cost_usd: usage_daily.max(0.0),
        week_tokens: 0,
        week_cost_usd: usage_weekly.max(0.0),
        today_requests: None,
        week_requests: None,
    };

    Ok((windows, label, Some(summary)))
}

/// Parses DeepSeek `GET /user/balance` JSON response (`balance_infos`).
pub fn parse_deepseek_balance_json(body: &str) -> Result<Vec<QuotaWindow>, String> {
    let val: Value = candypack::json::from_str(body).map_err(|e| format!("invalid json: {e}"))?;
    let infos = val
        .get("balance_infos")
        .and_then(Value::as_array)
        .ok_or_else(|| "missing balance_infos".to_string())?;
    let info = infos
        .iter()
        .find(|i| json_str(i, "currency") == Some("CNY"))
        .or_else(|| infos.first())
        .ok_or_else(|| "empty balance_infos".to_string())?;

    let currency = json_str(info, "currency").unwrap_or("CNY");
    let total_str = json_str(info, "total_balance").unwrap_or("0");
    let total: f64 = total_str.parse().unwrap_or(0.0);
    let symbol = if currency == "USD" { "$" } else { "¥" };
    let remain_pct = if total <= 0.0 {
        0
    } else if total < 10.0 {
        15
    } else if total < 50.0 {
        50
    } else {
        80
    };
    Ok(vec![QuotaWindow {
        label: "balance".to_string(),
        remain_pct,
        detail: format!("{symbol}{:.2}", total.max(0.0)),
        reset_at_unix: None,
        reset_hint: currency.to_string(),
    }])
}

/// Conservative USD cost estimate for local JSONL token usage.
pub fn estimate_model_cost_usd(
    model: &str,
    input_tokens: u64,
    output_tokens: u64,
    cache_read_tokens: u64,
    cache_create_tokens: u64,
) -> f64 {
    let m = model.to_ascii_lowercase();
    // (input $/1M, output $/1M, cache_read $/1M, cache_create $/1M)
    let (in_p, out_p, cr_p, cc_p) = if m.contains("opus") {
        (15.0, 75.0, 1.5, 18.75)
    } else if m.contains("haiku") {
        (0.8, 4.0, 0.08, 1.0)
    } else if m.contains("claude") || m.contains("sonnet") {
        (3.0, 15.0, 0.3, 3.75)
    } else if m.contains("o4-mini") || m.contains("mini") {
        (1.1, 4.4, 0.275, 1.1)
    } else if m.contains("codex") || m.contains("gpt-5") || m.contains("gpt-4") {
        (2.5, 10.0, 0.625, 2.5)
    } else {
        (2.0, 8.0, 0.2, 2.0)
    };
    (input_tokens as f64 * in_p
        + output_tokens as f64 * out_p
        + cache_read_tokens as f64 * cr_p
        + cache_create_tokens as f64 * cc_p)
        / 1_000_000.0
}
