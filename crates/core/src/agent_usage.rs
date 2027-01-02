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

/// Per-model-group quota breakdown (e.g. Antigravity Gemini vs. Claude/GPT pools).
#[derive(Debug, Clone, PartialEq, Default, CandyPack)]
#[pack(default)]
pub struct ModelGroupQuota {
    pub name: String,
    pub windows: Vec<QuotaWindow>,
}

/// Burn-rate warning computed locally from a rolling window's remaining fraction and reset time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct QuotaPace {
    /// Projected seconds until exhaustion at the current average burn rate.
    pub eta_secs: i64,
}

impl QuotaWindow {
    /// Returns a burn-rate warning when this rolling window is burning at least
    /// 35% faster than sustainable pace and is projected to exhaust before reset.
    pub fn pace(&self, now_unix: i64) -> Option<QuotaPace> {
        let window_secs: i64 = match self.label.as_str() {
            "5h" => 5 * 3600,
            "7d" => 7 * 86_400,
            _ => return None,
        };
        if self.remain_pct == 0 || self.remain_pct > 85 {
            return None;
        }
        let reset = self.reset_at_unix?;
        let rem_secs = reset.saturating_sub(now_unix);
        if rem_secs <= 0 || rem_secs >= window_secs {
            return None;
        }
        let elapsed_secs = window_secs - rem_secs;
        // Skip the very beginning of a window so a single burst doesn't trigger noise.
        if elapsed_secs < window_secs / 12 {
            return None;
        }
        let used = 1.0 - (f64::from(self.remain_pct) / 100.0);
        let elapsed_frac = elapsed_secs as f64 / window_secs as f64;
        if used / elapsed_frac < 1.35 {
            return None;
        }
        let rate_per_sec = used / elapsed_secs as f64;
        let remain_frac = f64::from(self.remain_pct) / 100.0;
        let eta_secs = (remain_frac / rate_per_sec).round() as i64;
        if eta_secs <= 0 || eta_secs >= rem_secs - 60 {
            return None;
        }
        Some(QuotaPace { eta_secs })
    }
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
    /// Optional per-model-group quota breakdown shown in the detail drawer.
    #[pack(default, skip_serializing_if = "Vec::is_empty")]
    pub model_groups: Vec<ModelGroupQuota>,
    pub usage: Option<TokenUsageSummary>,
    /// Strategy that produced this snapshot (e.g. `"agy-cli"`, `"local-rpc"`, `"oauth"`, `"github-pat"`, `"api-key"`).
    #[pack(default, skip_serializing_if = "String::is_empty")]
    pub fetch_source: String,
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
            model_groups: Vec::new(),
            usage: None,
            fetch_source: String::new(),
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
        self.snapshots
            .values()
            .filter(|s| s.id == id)
            .max_by(|a, b| {
                a.updated_at_unix
                    .cmp(&b.updated_at_unix)
                    .then_with(|| b.account.cmp(&a.account))
            })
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
        if !snap.account.trim().is_empty() {
            // Concrete account identity replaces any legacy account-less placeholder.
            self.snapshots.remove(snap.id.as_str());
        } else if self
            .snapshots
            .values()
            .any(|s| s.id == snap.id && !s.account.trim().is_empty())
        {
            // Never spawn a ghost anonymous row alongside an existing named account.
            return;
        }
        self.snapshots.insert(key, snap);
    }

    /// Removes stale account-less placeholder entries for any provider that already
    /// has at least one concrete named account snapshot.
    pub fn prune_anonymous_placeholders(&mut self) {
        let mut named_ids = Vec::new();
        for snap in self.snapshots.values() {
            if !snap.account.trim().is_empty() && !named_ids.contains(&snap.id) {
                named_ids.push(snap.id);
            }
        }
        for id in named_ids {
            self.snapshots.remove(id.as_str());
        }
    }

    /// Returns up to `limit` snapshots across enabled providers, lowest remaining % first.
    pub fn urgent_snapshots(
        &self,
        enabled: &[AgentProviderId],
        limit: usize,
    ) -> Vec<&ProviderSnapshot> {
        let mut list: Vec<(u8, usize, i64, &ProviderSnapshot)> = Vec::new();
        for (ord, &id) in enabled.iter().enumerate() {
            if id.is_probe_only() {
                continue;
            }
            for snap in self.snapshots.values().filter(|s| s.id == id) {
                list.push((snap.primary_remain_pct(), ord, snap.updated_at_unix, snap));
            }
        }
        list.sort_by(|a, b| {
            a.0.cmp(&b.0)
                .then_with(|| a.1.cmp(&b.1))
                .then_with(|| b.2.cmp(&a.2))
                .then_with(|| a.3.account.cmp(&b.3.account))
        });
        list.into_iter().take(limit).map(|(_, _, _, s)| s).collect()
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

    /// Aggregates USD-denominated local/API usage across all accounts of enabled providers.
    pub fn aggregate_usd_usage(&self, enabled: &[AgentProviderId], week: bool) -> (u64, f64) {
        let mut tokens = 0u64;
        let mut cost = 0.0f64;
        for snap in self.snapshots.values() {
            if !enabled.contains(&snap.id) || !snap.currency_usd {
                continue;
            }
            if let Some(u) = &snap.usage {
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
        self.snapshots
            .values()
            .filter(|s| s.status == ProviderStatus::Low && enabled.contains(&s.id))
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
    let diff = reset_at_unix.saturating_sub(now_unix);
    if diff <= 0 {
        return "0m".to_string();
    }
    if diff < 60 {
        return "<1m".to_string();
    }
    let mins = diff.saturating_add(59) / 60;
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
        let d = mins.saturating_add(12 * 60) / (24 * 60);
        format!("{d}d")
    }
}

/// RFC-3339 / ISO-8601 timestamp parser (`YYYY-MM-DDTHH:MM:SS(.fff)?(Z|+HH:MM)`).
pub fn parse_iso8601_unix(s: &str) -> Option<i64> {
    crate::util::parse_iso8601_unix(s)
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

/// Parsed Antigravity quota summary including optional per-model-group breakdown.
#[derive(Debug, Clone, PartialEq)]
pub struct ParsedAntigravityQuota {
    pub windows: Vec<QuotaWindow>,
    pub model_groups: Vec<ModelGroupQuota>,
    pub account: Option<String>,
    pub plan: Option<String>,
}

/// Parses `agy usage --json` or `RetrieveUserQuotaSummary` output into summary
/// windows, per-model-group breakdown, and optional account/plan metadata.
pub fn parse_antigravity_usage_json(body: &str) -> Result<ParsedAntigravityQuota, String> {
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
    let mut model_groups: Vec<ModelGroupQuota> = Vec::new();

    for g in groups {
        let Some(buckets) = g.get("buckets").and_then(Value::as_array) else {
            continue;
        };
        let group_name = json_str(g, "displayName")
            .or_else(|| json_str(g, "display_name"))
            .or_else(|| json_str(g, "name"))
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let mut g_5h: Option<QuotaWindow> = None;
        let mut g_7d: Option<QuotaWindow> = None;

        for b in buckets {
            let raw_id = json_str(b, "id")
                .or_else(|| json_str(b, "bucketId"))
                .or_else(|| json_str(b, "bucket_id"))
                .unwrap_or("")
                .to_ascii_lowercase();
            let raw_win = json_str(b, "window")
                .or_else(|| json_str(b, "displayName"))
                .or_else(|| json_str(b, "display_name"))
                .unwrap_or("")
                .to_ascii_lowercase();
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
            let is_week = raw_id.contains("week")
                || raw_id.contains("7d")
                || raw_id.contains("7-day")
                || raw_win.contains("week")
                || raw_win.contains("7d")
                || raw_win.contains("7-day");
            let w = QuotaWindow {
                label: if is_week { "7d" } else { "5h" }.to_string(),
                remain_pct: remain,
                detail: format!("{remain}%"),
                reset_at_unix: reset_at,
                reset_hint: String::new(),
            };
            let g_slot = if is_week { &mut g_7d } else { &mut g_5h };
            if is_more_constrained_bucket(&w, g_slot.as_ref()) {
                *g_slot = Some(w.clone());
            }
            let slot = if is_week { &mut best_7d } else { &mut best_5h };
            // Keep the most constrained bucket across model groups so alerts surface accurately.
            if is_more_constrained_bucket(&w, slot.as_ref()) {
                *slot = Some(w);
            }
        }

        if let Some(name) = group_name {
            let mut gwins = Vec::new();
            if let Some(w) = g_5h {
                gwins.push(w);
            }
            if let Some(w) = g_7d {
                gwins.push(w);
            }
            if !gwins.is_empty() {
                model_groups.push(ModelGroupQuota {
                    name,
                    windows: gwins,
                });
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
    // Only surface model_groups when there are >= 2 distinct groups (otherwise top-level windows already show it).
    if model_groups.len() < 2 {
        model_groups.clear();
    }
    Ok(ParsedAntigravityQuota {
        windows,
        model_groups,
        account,
        plan,
    })
}

/// Returns true when `candidate` is more constrained than `current` (lower
/// `remain_pct`, or on ties, preferring a valid/earlier `reset_at_unix`).
fn is_more_constrained_bucket(candidate: &QuotaWindow, current: Option<&QuotaWindow>) -> bool {
    let Some(cur) = current else {
        return true;
    };
    if candidate.remain_pct != cur.remain_pct {
        return candidate.remain_pct < cur.remain_pct;
    }
    match (candidate.reset_at_unix, cur.reset_at_unix) {
        (Some(a), Some(b)) => a < b,
        (Some(_), None) => true,
        _ => false,
    }
}

/// Parses local Antigravity `LanguageServerService/GetUserStatus` JSON response
/// into summary windows, per-model-group breakdown, and optional account/plan.
pub fn parse_antigravity_user_status_json(
    body: &str,
    now_unix: i64,
) -> Result<ParsedAntigravityQuota, String> {
    let val: Value = candypack::json::from_str(body).map_err(|e| format!("invalid json: {e}"))?;
    let status = val.get("userStatus").unwrap_or(&val);
    let account = json_str(status, "email")
        .or_else(|| status.get("user").and_then(|u| json_str(u, "email")))
        .or_else(|| json_str(status, "name"))
        .map(str::to_string);
    let plan_info = status
        .get("planStatus")
        .and_then(|p| p.get("planInfo"))
        .or_else(|| status.get("planInfo"));
    let plan = plan_info
        .and_then(|pi| {
            json_str(pi, "planName")
                .or_else(|| json_str(pi, "teamsTier"))
                .or_else(|| json_str(pi, "tier"))
        })
        .map(|raw| {
            let trimmed = raw
                .strip_prefix("TEAMS_TIER_")
                .or_else(|| raw.strip_prefix("PLAN_TIER_"))
                .unwrap_or(raw);
            title_case_plan(&trimmed.to_ascii_lowercase())
        });

    let configs = status
        .get("cascadeModelConfigData")
        .and_then(|c| c.get("clientModelConfigs"))
        .and_then(Value::as_array);

    let mut best_5h: Option<QuotaWindow> = None;
    let mut best_7d: Option<QuotaWindow> = None;
    let mut group_buckets: BTreeMap<String, (Option<QuotaWindow>, Option<QuotaWindow>)> =
        BTreeMap::new();

    if let Some(configs) = configs {
        for cfg in configs {
            let Some(qi) = cfg.get("quotaInfo") else {
                continue;
            };
            let Some(frac) =
                json_f64(qi, "remainingFraction").or_else(|| json_f64(qi, "remaining_fraction"))
            else {
                continue;
            };
            let remain = (frac.clamp(0.0, 1.0) * 100.0).round() as u8;
            let reset_at = json_str(qi, "resetTime")
                .or_else(|| json_str(qi, "reset_time"))
                .and_then(parse_iso8601_unix)
                .filter(|&ts| ts > 86_400);
            let is_week = reset_at.is_some_and(|ts| ts.saturating_sub(now_unix) > 36 * 3600);
            let w = QuotaWindow {
                label: if is_week { "7d" } else { "5h" }.to_string(),
                remain_pct: remain,
                detail: format!("{remain}%"),
                reset_at_unix: reset_at,
                reset_hint: String::new(),
            };

            if let Some(raw_label) = json_str(cfg, "label")
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                let lower = raw_label.to_ascii_lowercase();
                let family = if lower.contains("gemini") {
                    "Gemini".to_string()
                } else if lower.contains("claude") || lower.contains("gpt") {
                    "Claude / GPT".to_string()
                } else {
                    raw_label.to_string()
                };
                let entry = group_buckets.entry(family).or_default();
                let g_slot = if is_week { &mut entry.1 } else { &mut entry.0 };
                if is_more_constrained_bucket(&w, g_slot.as_ref()) {
                    *g_slot = Some(w.clone());
                }
            }

            let slot = if is_week { &mut best_7d } else { &mut best_5h };
            if is_more_constrained_bucket(&w, slot.as_ref()) {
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
        return Err("no quotaInfo in GetUserStatus output".to_string());
    }
    let mut model_groups: Vec<ModelGroupQuota> = group_buckets
        .into_iter()
        .filter_map(|(name, (w5, w7))| {
            let mut gwins = Vec::new();
            if let Some(w) = w5 {
                gwins.push(w);
            }
            if let Some(w) = w7 {
                gwins.push(w);
            }
            (!gwins.is_empty()).then_some(ModelGroupQuota {
                name,
                windows: gwins,
            })
        })
        .collect();
    if model_groups.len() < 2 {
        model_groups.clear();
    }
    Ok(ParsedAntigravityQuota {
        windows,
        model_groups,
        account,
        plan,
    })
}

/// Extracts `(csrf_token, optional extension_server_port)` from an Antigravity
/// `language_server` process command line. Returns `None` if the command line
/// does not belong to Antigravity or lacks a non-empty `--csrf_token`.
pub fn parse_antigravity_ls_cmdline(cmdline: &str) -> Option<(String, Option<u16>)> {
    let lower = cmdline.to_ascii_lowercase();
    let is_antigravity = lower.contains("antigravity")
        || lower.contains("cloudcode")
        || lower.contains("generativelanguage.googleapis.com")
        || lower.contains("\\agy\\")
        || lower.contains("/agy/");
    if !is_antigravity {
        return None;
    }
    let tokens = split_windows_cmdline(cmdline);
    let mut csrf: Option<String> = None;
    let mut ext_port: Option<u16> = None;

    let mut i = 0;
    while i < tokens.len() {
        let tok = tokens[i].as_str();
        if let Some(val) = tok
            .strip_prefix("--csrf_token=")
            .or_else(|| tok.strip_prefix("--csrf-token="))
        {
            if !val.is_empty() {
                csrf = Some(val.to_string());
            }
        } else if matches!(tok, "--csrf_token" | "--csrf-token") {
            if let Some(val) = tokens.get(i + 1)
                && !val.is_empty()
            {
                csrf = Some(val.clone());
                i += 1;
            }
        } else if let Some(val) = tok
            .strip_prefix("--extension_server_port=")
            .or_else(|| tok.strip_prefix("--extension-server-port="))
        {
            if let Ok(p) = val.parse::<u16>()
                && p > 0
            {
                ext_port = Some(p);
            }
        } else if matches!(tok, "--extension_server_port" | "--extension-server-port")
            && let Some(val) = tokens.get(i + 1)
            && let Ok(p) = val.parse::<u16>()
            && p > 0
        {
            ext_port = Some(p);
            i += 1;
        }
        i += 1;
    }

    Some((csrf?, ext_port))
}

/// Local Antigravity daemon discovery record parsed from `~/.gemini/antigravity/daemon/*.json`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedDaemonDiscovery {
    pub pid: Option<u32>,
    pub https_port: Option<u16>,
    pub http_port: Option<u16>,
    pub csrf_token: String,
}

/// Parses an Antigravity local daemon discovery JSON file.
pub fn parse_antigravity_daemon_json(body: &str) -> Option<ParsedDaemonDiscovery> {
    let val: Value = candypack::json::from_str(body).ok()?;
    let csrf_token = json_str(&val, "csrfToken")
        .or_else(|| json_str(&val, "csrf_token"))?
        .to_string();
    let as_u16 = |k: &str| {
        val.get(k)
            .and_then(|v| {
                v.as_u64()
                    .or_else(|| v.as_i64().and_then(|i| u64::try_from(i).ok()))
                    .or_else(|| v.as_str().and_then(|s| s.parse::<u64>().ok()))
            })
            .and_then(|n| u16::try_from(n).ok())
            .filter(|&p| p > 0)
    };
    let pid = val
        .get("pid")
        .and_then(|v| {
            v.as_u64()
                .or_else(|| v.as_i64().and_then(|i| u64::try_from(i).ok()))
                .or_else(|| v.as_str().and_then(|s| s.parse::<u64>().ok()))
        })
        .and_then(|n| u32::try_from(n).ok());
    let https_port = as_u16("httpsPort").or_else(|| as_u16("https_port"));
    let http_port = as_u16("httpPort")
        .or_else(|| as_u16("http_port"))
        .or_else(|| as_u16("port"));
    if https_port.is_none() && http_port.is_none() && pid.is_none() {
        return None;
    }
    Some(ParsedDaemonDiscovery {
        pid,
        https_port,
        http_port,
        csrf_token,
    })
}

fn split_windows_cmdline(cmdline: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut in_quotes = false;
    for ch in cmdline.chars() {
        match ch {
            '"' => in_quotes = !in_quotes,
            c if c.is_whitespace() && !in_quotes => {
                if !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
            }
            c => cur.push(c),
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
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
        let fallback_pct = if ent > 0.0 {
            (rem / ent) * 100.0
        } else {
            100.0
        };
        let pct = json_f64(prem, "percent_remaining")
            .unwrap_or(fallback_pct)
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
    let parsed: f64 = total_str.parse().unwrap_or(0.0);
    let total = if parsed.is_finite() { parsed } else { 0.0 };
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

#[inline]
fn contains_ascii_ci(haystack: &str, needle: &[u8]) -> bool {
    haystack
        .as_bytes()
        .windows(needle.len())
        .any(|w| w.eq_ignore_ascii_case(needle))
}

/// Conservative USD cost estimate for local JSONL token usage.
pub fn estimate_model_cost_usd(
    model: &str,
    input_tokens: u64,
    output_tokens: u64,
    cache_read_tokens: u64,
    cache_create_tokens: u64,
) -> f64 {
    // (input $/1M, output $/1M, cache_read $/1M, cache_create $/1M)
    let (in_p, out_p, cr_p, cc_p) = if contains_ascii_ci(model, b"opus") {
        (15.0, 75.0, 1.5, 18.75)
    } else if contains_ascii_ci(model, b"haiku") {
        (0.8, 4.0, 0.08, 1.0)
    } else if contains_ascii_ci(model, b"claude") || contains_ascii_ci(model, b"sonnet") {
        (3.0, 15.0, 0.3, 3.75)
    } else if contains_ascii_ci(model, b"o4-mini") || contains_ascii_ci(model, b"mini") {
        (1.1, 4.4, 0.275, 1.1)
    } else if contains_ascii_ci(model, b"codex")
        || contains_ascii_ci(model, b"gpt-5")
        || contains_ascii_ci(model, b"gpt-4")
    {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jwt_decoder_extracts_email_and_openai_plan() {
        // Payload: {"email":"alice@example.com","https://api.openai.com/auth":{"chatgpt_plan_type":"pro_lite"}}
        let jwt = "eyJhbGciOiJub25lIn0.eyJlbWFpbCI6ImFsaWNlQGV4YW1wbGUuY29tIiwiaHR0cHM6Ly9hcGkub3BlbmFpLmNvbS9hdXRoIjp7ImNoYXRncHRfcGxhbl90eXBlIjoicHJvX2xpdGUifX0.sig";
        let (email, plan) = decode_jwt_email_and_plan(jwt);
        assert_eq!(email.as_deref(), Some("alice@example.com"));
        assert_eq!(plan.as_deref(), Some("Pro Lite"));

        assert_eq!(decode_jwt_email_and_plan("not-a-jwt"), (None, None));
        assert_eq!(decode_jwt_email_and_plan("a.!!!invalid!!!.c"), (None, None));
    }

    #[test]
    fn parse_claude_usage_handles_windows_and_clamping() {
        let body = r#"{
            "five_hour": {"utilization": 25.4, "resets_at": "2026-05-01T12:00:00Z"},
            "seven_day": {"utilization": 120.0, "resets_at": "2026-05-07T00:00:00Z"}
        }"#;
        let wins = parse_claude_usage_json(body).expect("valid claude payload");
        assert_eq!(wins.len(), 2);
        assert_eq!(wins[0].label, "5h");
        assert_eq!(wins[0].remain_pct, 75);
        assert!(wins[0].reset_at_unix.is_some());
        assert_eq!(wins[1].label, "7d");
        assert_eq!(wins[1].remain_pct, 0);

        assert!(parse_claude_usage_json("{}").is_err());
    }

    #[test]
    fn parse_codex_usage_reads_primary_and_additional_weekly_windows() {
        let body = r#"{
            "plan_type": "plus",
            "email": "dev@example.com",
            "rate_limit": {
                "primary_window": {"used_percent": 40, "limit_window_seconds": 18000, "reset_after_seconds": 3600}
            },
            "additional_rate_limits": [
                {"rate_limit": {"secondary_window": {"used_percent": 15, "limit_window_seconds": 604800, "reset_at": 1777777777}}}
            ]
        }"#;
        let (wins, plan, email) =
            parse_codex_usage_json(body, 1_700_000_000).expect("valid codex payload");
        assert_eq!(plan.as_deref(), Some("Plus"));
        assert_eq!(email.as_deref(), Some("dev@example.com"));
        assert_eq!(wins.len(), 2);
        assert_eq!(wins[0].label, "5h");
        assert_eq!(wins[0].remain_pct, 60);
        assert_eq!(wins[0].reset_at_unix, Some(1_700_003_600));
        assert_eq!(wins[1].label, "7d");
        assert_eq!(wins[1].remain_pct, 85);
        assert_eq!(wins[1].reset_at_unix, Some(1_777_777_777));
    }

    #[test]
    fn parse_antigravity_usage_strips_noise_and_keeps_tightest_bucket() {
        let body = r#"warning: noisy line
        {"command":{"data":{
            "email":"user@example.com",
            "tier":"team_premium",
            "groups":[
                {"buckets":[
                    {"id":"5h_flash","remaining_fraction":0.9,"reset_time":"1970-01-01T00:00:00Z"},
                    {"id":"5h_pro","remaining_fraction":0.35,"reset_time":"2026-06-01T10:00:00Z"},
                    {"id":"7d_weekly","remainingFraction":0.6,"resetTime":"2026-06-07T00:00:00Z"}
                ]}
            ]
        }}}
        trailing log"#;
        let parsed = parse_antigravity_usage_json(body).expect("valid agy payload");
        assert_eq!(parsed.account.as_deref(), Some("user@example.com"));
        assert_eq!(parsed.plan.as_deref(), Some("Team Premium"));
        assert_eq!(parsed.windows.len(), 2);
        assert_eq!(parsed.windows[0].label, "5h");
        assert_eq!(parsed.windows[0].remain_pct, 35);
        assert!(parsed.windows[0].reset_at_unix.is_some());
        assert_eq!(parsed.windows[1].label, "7d");
        assert_eq!(parsed.windows[1].remain_pct, 60);

        // RetrieveUserQuotaSummary shape (bucketId + window + 2 named groups)
        let summary = r#"{
            "groups": [
                {"displayName": "Gemini Models", "buckets": [
                    {"bucketId": "gemini-weekly", "window": "weekly", "remainingFraction": 0.85, "resetTime": "2026-10-18T00:00:00Z"},
                    {"bucketId": "gemini-5h", "window": "5h", "remainingFraction": 0.42, "resetTime": "2026-10-14T05:00:00Z"}
                ]},
                {"displayName": "Claude & GPT", "buckets": [
                    {"bucketId": "3p-5h", "window": "5h", "remainingFraction": 0.90, "resetTime": "2026-10-14T05:00:00Z"}
                ]}
            ]
        }"#;
        let sp = parse_antigravity_usage_json(summary).expect("valid summary");
        assert_eq!(sp.windows.len(), 2);
        assert_eq!(sp.windows[0].label, "5h");
        assert_eq!(sp.windows[0].remain_pct, 42);
        assert_eq!(sp.windows[1].label, "7d");
        assert_eq!(sp.windows[1].remain_pct, 85);
        assert_eq!(sp.model_groups.len(), 2);
        assert_eq!(sp.model_groups[0].name, "Gemini Models");
        assert_eq!(sp.model_groups[1].name, "Claude & GPT");

        // GetUserStatus shape
        let user_status = r#"{
            "userStatus": {
                "email": "dev@example.com",
                "planStatus": {"planInfo": {"teamsTier": "TEAMS_TIER_PRO"}},
                "cascadeModelConfigData": {
                    "clientModelConfigs": [
                        {"label": "Gemini 3.1 Pro", "quotaInfo": {"remainingFraction": 0.72, "resetTime": "2026-10-14T05:00:00Z"}},
                        {"label": "Claude Sonnet 4.6", "quotaInfo": {"remainingFraction": 0.25, "resetTime": "2026-10-14T04:00:00Z"}}
                    ]
                }
            }
        }"#;
        let now = parse_iso8601_unix("2026-10-14T01:00:00Z").unwrap();
        let up = parse_antigravity_user_status_json(user_status, now).expect("valid userStatus");
        assert_eq!(up.account.as_deref(), Some("dev@example.com"));
        assert_eq!(up.plan.as_deref(), Some("Pro"));
        assert_eq!(up.windows.len(), 1);
        assert_eq!(up.windows[0].label, "5h");
        assert_eq!(up.windows[0].remain_pct, 25);
        assert_eq!(up.model_groups.len(), 2);

        // Burn-rate pace math: 5h window, 2h elapsed (40%), 70% used (30% remain) => fast pace
        let fast_win = QuotaWindow {
            label: "5h".to_string(),
            remain_pct: 30,
            detail: "30%".to_string(),
            reset_at_unix: Some(now + 3 * 3600),
            reset_hint: String::new(),
        };
        let pace = fast_win.pace(now).expect("expected fast pace warning");
        assert!(pace.eta_secs > 0 && pace.eta_secs < 3 * 3600);

        // Normal pace: 2h elapsed (40%), 30% used (70% remain) => None
        let normal_win = QuotaWindow {
            label: "5h".to_string(),
            remain_pct: 70,
            detail: "70%".to_string(),
            reset_at_unix: Some(now + 3 * 3600),
            reset_hint: String::new(),
        };
        assert!(normal_win.pace(now).is_none());

        // Command line extraction (Antigravity vs non-Antigravity)
        let cmd = r#""C:\Users\u\AppData\Local\Programs\Antigravity\language_server_windows_x64.exe" --app_data_dir antigravity --csrf_token tok-123 --extension_server_port 54321"#;
        assert_eq!(
            parse_antigravity_ls_cmdline(cmd),
            Some(("tok-123".to_string(), Some(54321)))
        );
        let windsurf = r#""C:\Users\u\AppData\Local\Programs\Windsurf\language_server_windows_x64.exe" --csrf_token=tok-999"#;
        assert_eq!(parse_antigravity_ls_cmdline(windsurf), None);

        // Daemon discovery JSON
        let daemon = r#"{"pid":1234,"httpsPort":58768,"httpPort":58769,"csrfToken":"csrf-abc"}"#;
        let parsed_d = parse_antigravity_daemon_json(daemon).expect("valid daemon json");
        assert_eq!(parsed_d.pid, Some(1234));
        assert_eq!(parsed_d.https_port, Some(58768));
        assert_eq!(parsed_d.http_port, Some(58769));
        assert_eq!(parsed_d.csrf_token, "csrf-abc");

        // Store placeholder deduplication (named replaces anonymous; anonymous never duplicates named)
        let mut store = AgentUsageStore::default();
        store.upsert(ProviderSnapshot {
            id: AgentProviderId::Antigravity,
            status: ProviderStatus::Unauthenticated,
            ..Default::default()
        });
        assert_eq!(store.snapshots_for(AgentProviderId::Antigravity).len(), 1);
        store.upsert(ProviderSnapshot {
            id: AgentProviderId::Antigravity,
            status: ProviderStatus::Ok,
            account: "dev@example.com".to_string(),
            ..Default::default()
        });
        assert_eq!(store.snapshots_for(AgentProviderId::Antigravity).len(), 1);
        store.upsert(ProviderSnapshot {
            id: AgentProviderId::Antigravity,
            status: ProviderStatus::Unauthenticated,
            ..Default::default()
        });
        assert_eq!(store.snapshots_for(AgentProviderId::Antigravity).len(), 1);
    }

    #[test]
    fn parse_copilot_openrouter_and_deepseek_payloads() {
        let copilot = r#"{
            "copilot_plan": "pro_plus",
            "quota_reset_date": "2026-06-01T00:00:00Z",
            "quota_snapshots": {
                "premium_interactions": {"entitlement": 1500, "remaining": 1200}
            }
        }"#;
        let (cwins, cplan, used) = parse_copilot_usage_json(copilot).expect("valid copilot");
        assert_eq!(cplan.as_deref(), Some("Pro+"));
        assert_eq!(used, Some(300));
        assert_eq!(cwins[0].remain_pct, 80);
        assert_eq!(cwins[0].detail, "1200 / 1500");

        let or_body = r#"{"data":{"label":"prod-key","usage":12.5,"usage_daily":1.25,"usage_weekly":5.0,"limit":50.0,"limit_remaining":37.5}}"#;
        let (owins, olabel, osum) = parse_openrouter_key_json(or_body).expect("valid openrouter");
        assert_eq!(olabel.as_deref(), Some("Key: prod-key"));
        assert_eq!(owins[0].remain_pct, 75);
        assert_eq!(owins[0].detail, "$37.50");
        assert!((osum.expect("summary").today_cost_usd - 1.25).abs() < 1e-6);

        let ds = r#"{"balance_infos":[{"currency":"USD","total_balance":"5.0"},{"currency":"CNY","total_balance":"42.50"}]}"#;
        let dwins = parse_deepseek_balance_json(ds).expect("valid deepseek");
        assert_eq!(dwins[0].remain_pct, 50);
        assert_eq!(dwins[0].detail, "¥42.50");
    }

    #[test]
    fn cost_and_formatting_helpers_handle_boundaries() {
        let opus = estimate_model_cost_usd("claude-opus-4", 1_000_000, 0, 0, 0);
        let haiku = estimate_model_cost_usd("claude-haiku-4", 1_000_000, 0, 0, 0);
        assert!((opus - 15.0).abs() < 1e-6);
        assert!((haiku - 0.8).abs() < 1e-6);

        assert_eq!(format_tokens(850), "850");
        assert_eq!(format_tokens(64_000), "64K");
        assert_eq!(format_tokens(1_420_000), "1.42M");
        assert_eq!(format_usd(-3.0), "$0.00");
        assert_eq!(format_countdown(100, 100), "0m");
        assert_eq!(format_countdown(130, 100), "<1m");
        assert_eq!(format_countdown(100 + 3600, 100), "1h");
        assert_eq!(format_countdown(100 + 5400, 100), "1h 30m");
        assert_eq!(mask_account("Key: sk-123456"), "Key: sk***");
    }
}
