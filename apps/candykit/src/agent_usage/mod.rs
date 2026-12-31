//! AI Agent quota & local usage fetcher, DPAPI API-key storage, and on-disk snapshot cache.
//!
//! Strictly read-only on external CLI credential/log files; never reads browser cookies;
//! all HTTPS requests go directly to official provider endpoints via WinHTTP.

pub(crate) mod logs;
pub(crate) mod scheduler;

use std::fs;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use candykit_core::agent_usage::{
    AgentProviderId, AgentUsageStore, DEFAULT_RATE_LIMIT_BACKOFF_SECS, ProviderSnapshot,
    ProviderStatus, TokenUsageSummary, decode_jwt_email_and_plan, format_claude_plan,
    parse_antigravity_usage_json, parse_claude_usage_json, parse_codex_usage_json,
    parse_copilot_usage_json, parse_deepseek_balance_json, parse_openrouter_key_json,
};
use candykit_platform::dpapi::{load_dpapi_secret, save_dpapi_secret};
use candykit_platform::net::{Timeouts, http_get_with_headers};
use candypack::Value;

const STORE_FILE: &str = "agent_usage.json";
const MAX_RESP_BYTES: usize = 512 * 1024;
const OPENROUTER_ENTROPY: &[u8] = b"candykit.agent.openrouter.v1";
const DEEPSEEK_ENTROPY: &[u8] = b"candykit.agent.deepseek.v1";

fn http_timeouts() -> Timeouts {
    (5_000, 5_000, 5_000, 8_000)
}

fn user_profile_dir() -> Option<PathBuf> {
    std::env::var_os("USERPROFILE")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

pub(crate) fn claude_cred_path() -> Option<PathBuf> {
    Some(
        user_profile_dir()?
            .join(".claude")
            .join(".credentials.json"),
    )
}

pub(crate) fn claude_logs_dir() -> Option<PathBuf> {
    Some(user_profile_dir()?.join(".claude").join("projects"))
}

pub(crate) fn codex_auth_path() -> Option<PathBuf> {
    Some(user_profile_dir()?.join(".codex").join("auth.json"))
}

pub(crate) fn codex_logs_dir() -> Option<PathBuf> {
    Some(user_profile_dir()?.join(".codex").join("sessions"))
}

pub(crate) fn gemini_cred_path() -> Option<PathBuf> {
    Some(user_profile_dir()?.join(".gemini").join("oauth_creds.json"))
}

/// Locates official `agy` CLI (`agy.exe` or `agy.cmd`) on `PATH` or standard
/// Windows Antigravity installation directories.
pub(crate) fn find_agy_cli() -> Option<PathBuf> {
    if let Some(path_env) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path_env) {
            for name in ["agy.exe", "agy.cmd"] {
                let cand = dir.join(name);
                if cand.is_file() {
                    return Some(cand);
                }
            }
        }
    }
    let mut candidates = Vec::new();
    if let Some(local) = std::env::var_os("LOCALAPPDATA").filter(|v| !v.is_empty()) {
        let base = PathBuf::from(local);
        for rel in [
            "Programs\\Antigravity\\bin\\agy.cmd",
            "Programs\\Antigravity\\bin\\agy.exe",
            "Programs\\Antigravity\\resources\\app\\bin\\agy.cmd",
            "Programs\\Antigravity\\resources\\app\\bin\\agy.exe",
            "Google\\Antigravity\\bin\\agy.cmd",
            "Google\\Antigravity\\bin\\agy.exe",
        ] {
            candidates.push(base.join(rel));
        }
    }
    if let Some(home) = user_profile_dir() {
        candidates.push(home.join(".antigravity").join("bin").join("agy.exe"));
        candidates.push(home.join(".antigravity").join("bin").join("agy.cmd"));
    }
    candidates.into_iter().find(|p| p.is_file())
}

fn store_path() -> PathBuf {
    crate::paths::resolve().root().join(STORE_FILE)
}

fn api_key_path(id: AgentProviderId) -> Option<(PathBuf, &'static [u8])> {
    let root = crate::paths::resolve().root().to_path_buf();
    match id {
        AgentProviderId::OpenRouter => {
            Some((root.join("agent_openrouter.dpapi"), OPENROUTER_ENTROPY))
        }
        AgentProviderId::DeepSeek => Some((root.join("agent_deepseek.dpapi"), DEEPSEEK_ENTROPY)),
        _ => None,
    }
}

pub(crate) fn load_api_key(id: AgentProviderId) -> Option<String> {
    let (path, entropy) = api_key_path(id)?;
    load_dpapi_secret(&path, Some(entropy))
        .ok()
        .flatten()
        .map(|s| s.value)
        .filter(|s| !s.trim().is_empty())
}

pub(crate) fn save_api_key(id: AgentProviderId, key: &str) -> Result<(), String> {
    let (path, entropy) =
        api_key_path(id).ok_or_else(|| "provider does not use API key".to_string())?;
    let trimmed = key.trim();
    if trimmed.is_empty() {
        return Err("err:key_empty".to_string());
    }
    save_dpapi_secret(&path, trimmed, Some(entropy))
}

pub(crate) fn clear_api_key(id: AgentProviderId) {
    if let Some((path, _)) = api_key_path(id) {
        let _ = fs::remove_file(path);
    }
}

pub(crate) fn has_api_key(id: AgentProviderId) -> bool {
    load_api_key(id).is_some()
}

pub(crate) fn load_store() -> AgentUsageStore {
    let path = store_path();
    let Ok(text) = fs::read_to_string(&path) else {
        return AgentUsageStore::default();
    };
    candypack::json::from_str(&text).unwrap_or_default()
}

pub(crate) fn save_store(store: &AgentUsageStore) {
    let path = store_path();
    let Ok(text) = candypack::json::to_string_pretty(store) else {
        return;
    };
    let tmp = path.with_extension("json.tmp");
    if fs::write(&tmp, text).is_ok() {
        let _ = fs::rename(&tmp, &path);
    }
}

/// Pure local file-existence probe (zero network calls, read-only).
#[derive(Debug, Clone, Default)]
pub(crate) struct LocalDetection {
    pub antigravity: bool,
    pub claude: bool,
    pub codex: bool,
    pub copilot: bool,
    pub openrouter: bool,
    pub deepseek: bool,
    pub gemini: bool,
}

impl LocalDetection {
    pub fn detected_providers(&self) -> Vec<AgentProviderId> {
        let mut out = Vec::new();
        if self.antigravity {
            out.push(AgentProviderId::Antigravity);
        }
        if self.claude {
            out.push(AgentProviderId::ClaudeCode);
        }
        if self.codex {
            out.push(AgentProviderId::CodexCli);
        }
        if self.copilot {
            out.push(AgentProviderId::GitHubCopilot);
        }
        if self.openrouter {
            out.push(AgentProviderId::OpenRouter);
        }
        if self.deepseek {
            out.push(AgentProviderId::DeepSeek);
        }
        out
    }

    pub fn is_detected(&self, id: AgentProviderId) -> bool {
        match id {
            AgentProviderId::Antigravity => self.antigravity,
            AgentProviderId::ClaudeCode => self.claude,
            AgentProviderId::CodexCli => self.codex,
            AgentProviderId::GitHubCopilot => self.copilot,
            AgentProviderId::OpenRouter => self.openrouter,
            AgentProviderId::DeepSeek => self.deepseek,
            AgentProviderId::GeminiCli => self.gemini,
        }
    }
}

pub(crate) fn detect_local_sources() -> LocalDetection {
    LocalDetection {
        antigravity: find_agy_cli().is_some(),
        claude: claude_cred_path().is_some_and(|p| p.is_file()),
        codex: codex_auth_path().is_some_and(|p| p.is_file()),
        copilot: crate::github::load_token().is_some(),
        openrouter: has_api_key(AgentProviderId::OpenRouter),
        deepseek: has_api_key(AgentProviderId::DeepSeek),
        gemini: gemini_cred_path().is_some_and(|p| p.is_file()),
    }
}

/// Verifies an API key against the official endpoint and saves it via DPAPI on success.
pub(crate) fn verify_and_save_api_key(
    id: AgentProviderId,
    raw_key: &str,
) -> Result<ProviderSnapshot, String> {
    let key = raw_key.trim();
    if key.is_empty() {
        return Err("err:key_empty".to_string());
    }
    let now = logs::now_unix_secs();
    let snap = match id {
        AgentProviderId::OpenRouter => fetch_openrouter_with_key(key, None, now)?,
        AgentProviderId::DeepSeek => fetch_deepseek_with_key(key, None, now)?,
        _ => return Err("unsupported API key provider".to_string()),
    };
    save_api_key(id, key)?;
    Ok(snap)
}

/// Refreshes enabled providers (respecting per-provider 429 backoff unless `force_id` matches).
pub(crate) fn refresh_providers(
    enabled: &[AgentProviderId],
    mut store: AgentUsageStore,
    force_id: Option<AgentProviderId>,
) -> AgentUsageStore {
    let now = logs::now_unix_secs();
    for &id in enabled {
        if id.is_probe_only() {
            continue;
        }
        if let Some(target) = force_id
            && target != id
        {
            continue;
        }
        let prev = store.get(id).cloned();
        let skip_remote =
            force_id != Some(id) && prev.as_ref().is_some_and(|p| p.is_in_backoff(now));

        let snap = match id {
            AgentProviderId::Antigravity => fetch_antigravity(prev, skip_remote, now),
            AgentProviderId::ClaudeCode => fetch_claude(prev, skip_remote, now),
            AgentProviderId::CodexCli => fetch_codex(prev, skip_remote, now),
            AgentProviderId::GitHubCopilot => fetch_copilot(prev, skip_remote, now),
            AgentProviderId::OpenRouter => fetch_openrouter(prev, skip_remote, now),
            AgentProviderId::DeepSeek => fetch_deepseek(prev, skip_remote, now),
            AgentProviderId::GeminiCli => continue,
        };
        store.upsert(snap);
    }
    store.last_sync_unix = now;
    save_store(&store);
    store
}

fn retry_after_secs(resp: &candykit_platform::net::HttpResponse) -> i64 {
    resp.header("retry-after")
        .and_then(|s| s.trim().parse::<i64>().ok())
        .filter(|&s| s > 0)
        .unwrap_or(DEFAULT_RATE_LIMIT_BACKOFF_SECS)
}

fn json_str<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
    v.get(key).and_then(Value::as_str).filter(|s| !s.is_empty())
}

fn path_display(p: Option<&Path>) -> String {
    p.map(|x| x.display().to_string()).unwrap_or_default()
}

fn fetch_antigravity(
    prev: Option<ProviderSnapshot>,
    skip_remote: bool,
    now: i64,
) -> ProviderSnapshot {
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let agy = find_agy_cli();
    let mut snap = prev.unwrap_or_else(|| ProviderSnapshot {
        id: AgentProviderId::Antigravity,
        plan: "Antigravity".to_string(),
        currency_usd: false,
        ..Default::default()
    });
    snap.id = AgentProviderId::Antigravity;
    snap.currency_usd = false;
    snap.cred_path = agy
        .as_ref()
        .map(|p| format!("{} usage --json", p.display()))
        .unwrap_or_else(|| "agy usage --json".to_string());
    snap.log_path = "agy usage --json".to_string();

    let Some(bin) = agy else {
        snap.status = ProviderStatus::Unauthenticated;
        snap.error_message = Some("err:agy_missing".to_string());
        return snap;
    };
    if skip_remote {
        snap.recompute_status(now);
        return snap;
    }

    let is_cmd = bin
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("cmd"));
    let mut cmd = if is_cmd {
        let mut c = Command::new("cmd.exe");
        c.args(["/C", &bin.to_string_lossy(), "usage", "--json"]);
        c
    } else {
        let mut c = Command::new(&bin);
        c.args(["usage", "--json"]);
        c
    };
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .creation_flags(CREATE_NO_WINDOW);

    const AGY_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(15);
    match run_command_with_timeout(&mut cmd, AGY_TIMEOUT) {
        Ok(out) if out.status.success() => {
            let stdout = String::from_utf8_lossy(&out.stdout);
            match parse_antigravity_usage_json(&stdout) {
                Ok((windows, account, plan)) => {
                    snap.windows = windows;
                    if let Some(a) = account {
                        snap.account = a;
                    }
                    if let Some(p) = plan {
                        snap.plan = p;
                    }
                    snap.updated_at_unix = now;
                    snap.retry_after_unix = None;
                    snap.error_message = None;
                }
                Err(err) => snap.error_message = Some(err),
            }
        }
        Ok(out) => {
            let stderr = String::from_utf8_lossy(&out.stderr);
            let first = stderr.lines().next().unwrap_or("agy usage failed").trim();
            snap.error_message = Some(first.to_string());
        }
        Err(err) => snap.error_message = Some(err),
    }

    snap.recompute_status(now);
    snap
}

/// Runs `cmd` with a hard wall-clock timeout, draining stdout/stderr on helper
/// threads so full pipe buffers never deadlock the child process.
fn run_command_with_timeout(
    cmd: &mut Command,
    timeout: std::time::Duration,
) -> Result<std::process::Output, String> {
    use std::io::Read;
    let mut child = cmd.spawn().map_err(|e| e.to_string())?;
    let mut stdout_pipe = child.stdout.take();
    let mut stderr_pipe = child.stderr.take();
    let out_handle = std::thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(mut r) = stdout_pipe.take() {
            let _ = r.read_to_end(&mut buf);
        }
        buf
    });
    let err_handle = std::thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(mut r) = stderr_pipe.take() {
            let _ = r.read_to_end(&mut buf);
        }
        buf
    });

    let deadline = std::time::Instant::now() + timeout;
    let status = loop {
        match child.try_wait().map_err(|e| e.to_string())? {
            Some(st) => break st,
            None if std::time::Instant::now() >= deadline => {
                let _ = child.kill();
                let _ = child.wait();
                let _ = out_handle.join();
                let _ = err_handle.join();
                return Err(format!("agy usage timed out after {}s", timeout.as_secs()));
            }
            None => std::thread::sleep(std::time::Duration::from_millis(25)),
        }
    };
    let stdout = out_handle.join().unwrap_or_default();
    let stderr = err_handle.join().unwrap_or_default();
    Ok(std::process::Output {
        status,
        stdout,
        stderr,
    })
}

fn fetch_claude(prev: Option<ProviderSnapshot>, skip_remote: bool, now: i64) -> ProviderSnapshot {
    let cred_path = claude_cred_path();
    let logs_dir = claude_logs_dir();
    let usage = logs_dir.as_deref().and_then(logs::scan_claude_logs);

    let mut snap = prev.unwrap_or_else(|| ProviderSnapshot {
        id: AgentProviderId::ClaudeCode,
        currency_usd: true,
        ..Default::default()
    });
    snap.id = AgentProviderId::ClaudeCode;
    snap.currency_usd = true;
    snap.cred_path = path_display(cred_path.as_deref());
    snap.log_path = logs_dir
        .as_ref()
        .map(|d| format!("{}\\**\\*.jsonl", d.display()))
        .unwrap_or_default();
    if usage.is_some() {
        snap.usage = usage;
    }

    let Some(cpath) = cred_path else {
        snap.status = ProviderStatus::Unauthenticated;
        return snap;
    };
    let Ok(cred_text) = fs::read_to_string(&cpath) else {
        snap.status = ProviderStatus::Unauthenticated;
        return snap;
    };
    let Ok(cred_json) = candypack::json::from_str::<Value>(&cred_text) else {
        snap.status = ProviderStatus::Unauthenticated;
        return snap;
    };
    let oauth = cred_json.get("claudeAiOauth").unwrap_or(&cred_json);
    let Some(token) = json_str(oauth, "accessToken") else {
        snap.status = ProviderStatus::Unauthenticated;
        return snap;
    };

    if let Some(sub) =
        json_str(oauth, "rateLimitTier").or_else(|| json_str(oauth, "subscriptionType"))
    {
        snap.plan = format_claude_plan(sub);
    } else if snap.plan.is_empty() {
        snap.plan = "Claude".to_string();
    }
    if let Some(email) = json_str(oauth, "email").or_else(|| json_str(&cred_json, "email")) {
        snap.account = email.to_string();
    }

    if skip_remote {
        snap.recompute_status(now);
        return snap;
    }

    let auth_header = format!("Bearer {token}");
    let headers = [
        ("Authorization", auth_header.as_str()),
        ("Accept", "application/json"),
        ("anthropic-beta", "oauth-2025-04-20"),
        ("User-Agent", "claude-code/2.0"),
    ];
    match http_get_with_headers(
        "https://api.anthropic.com/api/oauth/usage",
        &headers,
        http_timeouts(),
        MAX_RESP_BYTES,
    ) {
        Ok(resp) if resp.status == 200 => {
            let body = String::from_utf8_lossy(&resp.body);
            match parse_claude_usage_json(&body) {
                Ok(windows) => {
                    snap.windows = windows;
                    snap.updated_at_unix = now;
                    snap.retry_after_unix = None;
                    snap.error_message = None;
                }
                Err(err) => {
                    snap.error_message = Some(err);
                }
            }
        }
        Ok(resp) if resp.status == 429 => {
            snap.retry_after_unix = Some(now + retry_after_secs(&resp));
            snap.error_message = Some("err:rate_limit".to_string());
        }
        Ok(resp) if resp.status == 401 || resp.status == 403 => {
            snap.status = ProviderStatus::Unauthenticated;
            snap.error_message = Some("err:auth".to_string());
            return snap;
        }
        Ok(resp) => {
            snap.error_message = Some(format!("err:http:{}", resp.status));
        }
        Err(err) => {
            snap.error_message = Some(err.to_string());
        }
    }

    snap.recompute_status(now);
    snap
}

fn fetch_codex(prev: Option<ProviderSnapshot>, skip_remote: bool, now: i64) -> ProviderSnapshot {
    let auth_path = codex_auth_path();
    let logs_dir = codex_logs_dir();
    let usage = logs_dir.as_deref().and_then(logs::scan_codex_logs);

    let mut snap = prev.unwrap_or_else(|| ProviderSnapshot {
        id: AgentProviderId::CodexCli,
        currency_usd: true,
        ..Default::default()
    });
    snap.id = AgentProviderId::CodexCli;
    snap.currency_usd = true;
    snap.cred_path = path_display(auth_path.as_deref());
    snap.log_path = logs_dir
        .as_ref()
        .map(|d| format!("{}\\**\\*.jsonl", d.display()))
        .unwrap_or_default();
    if usage.is_some() {
        snap.usage = usage;
    }

    let Some(apath) = auth_path else {
        snap.status = ProviderStatus::Unauthenticated;
        return snap;
    };
    let Ok(text) = fs::read_to_string(&apath) else {
        snap.status = ProviderStatus::Unauthenticated;
        return snap;
    };
    let Ok(val) = candypack::json::from_str::<Value>(&text) else {
        snap.status = ProviderStatus::Unauthenticated;
        return snap;
    };
    let tokens = val.get("tokens").unwrap_or(&val);
    let Some(access) = json_str(tokens, "access_token") else {
        snap.status = ProviderStatus::Unauthenticated;
        return snap;
    };
    if let Some(id_tok) = json_str(tokens, "id_token") {
        let (email, plan) = decode_jwt_email_and_plan(id_tok);
        if let Some(e) = email {
            snap.account = e;
        }
        if let Some(p) = plan {
            snap.plan = p;
        }
    }
    if snap.plan.is_empty() {
        snap.plan = "Codex".to_string();
    }

    if skip_remote {
        snap.recompute_status(now);
        return snap;
    }

    let auth_header = format!("Bearer {access}");
    let account_id = json_str(tokens, "account_id").unwrap_or("");
    let mut headers: Vec<(&str, &str)> = vec![
        ("Authorization", auth_header.as_str()),
        ("Accept", "application/json"),
        ("User-Agent", "CandyKit"),
    ];
    if !account_id.is_empty() {
        headers.push(("ChatGPT-Account-Id", account_id));
    }

    match http_get_with_headers(
        "https://chatgpt.com/backend-api/wham/usage",
        &headers,
        http_timeouts(),
        MAX_RESP_BYTES,
    ) {
        Ok(resp) if resp.status == 200 => {
            let body = String::from_utf8_lossy(&resp.body);
            match parse_codex_usage_json(&body, now) {
                Ok((windows, plan, email)) => {
                    snap.windows = windows;
                    if let Some(p) = plan {
                        snap.plan = p;
                    }
                    if snap.account.is_empty()
                        && let Some(e) = email
                    {
                        snap.account = e;
                    }
                    snap.updated_at_unix = now;
                    snap.retry_after_unix = None;
                    snap.error_message = None;
                }
                Err(err) => snap.error_message = Some(err),
            }
        }
        Ok(resp) if resp.status == 429 => {
            snap.retry_after_unix = Some(now + retry_after_secs(&resp));
            snap.error_message = Some("err:rate_limit".to_string());
        }
        Ok(resp) if resp.status == 401 || resp.status == 403 => {
            snap.status = ProviderStatus::Unauthenticated;
            snap.error_message = Some("err:auth".to_string());
            return snap;
        }
        Ok(resp) => snap.error_message = Some(format!("err:http:{}", resp.status)),
        Err(err) => snap.error_message = Some(err.to_string()),
    }

    snap.recompute_status(now);
    snap
}

fn fetch_copilot(prev: Option<ProviderSnapshot>, skip_remote: bool, now: i64) -> ProviderSnapshot {
    let mut snap = prev.unwrap_or_else(|| ProviderSnapshot {
        id: AgentProviderId::GitHubCopilot,
        currency_usd: false,
        ..Default::default()
    });
    snap.id = AgentProviderId::GitHubCopilot;
    snap.currency_usd = false;
    snap.cred_path = "Windows DPAPI (CandyKit GitHub)".to_string();
    snap.log_path = "api.github.com/copilot_internal/user".to_string();

    let Some(token) = crate::github::load_token() else {
        snap.status = ProviderStatus::Unauthenticated;
        return snap;
    };
    if let Some(user) = crate::github::load_token_username()
        && !user.is_empty()
    {
        snap.account = if user.starts_with('@') {
            user
        } else {
            format!("@{user}")
        };
    }
    if snap.plan.is_empty() {
        snap.plan = "Copilot".to_string();
    }

    if skip_remote {
        snap.recompute_status(now);
        return snap;
    }

    let auth_header = format!("token {token}");
    let headers = [
        ("Authorization", auth_header.as_str()),
        ("Accept", "application/json"),
        ("User-Agent", "CandyKit"),
    ];
    match http_get_with_headers(
        "https://api.github.com/copilot_internal/user",
        &headers,
        http_timeouts(),
        MAX_RESP_BYTES,
    ) {
        Ok(resp) if resp.status == 200 => {
            let body = String::from_utf8_lossy(&resp.body);
            match parse_copilot_usage_json(&body) {
                Ok((windows, plan, used_reqs)) => {
                    snap.windows = windows;
                    if let Some(p) = plan {
                        snap.plan = p;
                    }
                    if let Some(used) = used_reqs {
                        snap.usage = Some(TokenUsageSummary {
                            today_requests: Some(used),
                            week_requests: Some(used),
                            ..Default::default()
                        });
                    }
                    snap.updated_at_unix = now;
                    snap.retry_after_unix = None;
                    snap.error_message = None;
                }
                Err(err) => snap.error_message = Some(err),
            }
        }
        Ok(resp) if resp.status == 429 => {
            snap.retry_after_unix = Some(now + retry_after_secs(&resp));
            snap.error_message = Some("err:rate_limit".to_string());
        }
        Ok(resp) if resp.status == 401 || resp.status == 403 => {
            snap.status = ProviderStatus::Unauthenticated;
            snap.error_message = Some("err:auth".to_string());
            return snap;
        }
        Ok(resp) => snap.error_message = Some(format!("err:http:{}", resp.status)),
        Err(err) => snap.error_message = Some(err.to_string()),
    }

    snap.recompute_status(now);
    snap
}

fn fetch_openrouter(
    prev: Option<ProviderSnapshot>,
    skip_remote: bool,
    now: i64,
) -> ProviderSnapshot {
    let Some(key) = load_api_key(AgentProviderId::OpenRouter) else {
        return ProviderSnapshot {
            id: AgentProviderId::OpenRouter,
            status: ProviderStatus::Unauthenticated,
            plan: "API".to_string(),
            currency_usd: true,
            cred_path: "Windows DPAPI".to_string(),
            log_path: "openrouter.ai/api/v1/auth/key".to_string(),
            ..Default::default()
        };
    };
    if skip_remote && let Some(mut p) = prev {
        p.recompute_status(now);
        return p;
    }
    match fetch_openrouter_with_key(&key, prev.clone(), now) {
        Ok(snap) => snap,
        Err(err) => {
            let mut snap = prev.unwrap_or_else(|| ProviderSnapshot {
                id: AgentProviderId::OpenRouter,
                plan: "API".to_string(),
                currency_usd: true,
                cred_path: "Windows DPAPI".to_string(),
                log_path: "openrouter.ai/api/v1/auth/key".to_string(),
                ..Default::default()
            });
            snap.error_message = Some(err);
            snap.recompute_status(now);
            snap
        }
    }
}

fn fetch_openrouter_with_key(
    key: &str,
    prev: Option<ProviderSnapshot>,
    now: i64,
) -> Result<ProviderSnapshot, String> {
    let auth = format!("Bearer {key}");
    let headers = [
        ("Authorization", auth.as_str()),
        ("Accept", "application/json"),
        ("User-Agent", "CandyKit"),
    ];
    let resp = http_get_with_headers(
        "https://openrouter.ai/api/v1/auth/key",
        &headers,
        http_timeouts(),
        MAX_RESP_BYTES,
    )
    .map_err(|e| e.to_string())?;

    let mut snap = prev.unwrap_or_else(|| ProviderSnapshot {
        id: AgentProviderId::OpenRouter,
        currency_usd: true,
        ..Default::default()
    });
    snap.id = AgentProviderId::OpenRouter;
    snap.plan = "API".to_string();
    snap.currency_usd = true;
    snap.cred_path = "Windows DPAPI".to_string();
    snap.log_path = "openrouter.ai/api/v1/auth/key".to_string();

    if resp.status == 429 {
        snap.retry_after_unix = Some(now + retry_after_secs(&resp));
        snap.error_message = Some("err:rate_limit".to_string());
        snap.recompute_status(now);
        return Ok(snap);
    }
    if resp.status == 401 || resp.status == 403 {
        return Err("err:auth".to_string());
    }
    if resp.status != 200 {
        return Err(format!("err:http:{}", resp.status));
    }
    let body = String::from_utf8_lossy(&resp.body);
    let (windows, label, usage) = parse_openrouter_key_json(&body)?;
    snap.windows = windows;
    if let Some(l) = label {
        snap.account = l;
    }
    snap.usage = usage;
    snap.updated_at_unix = now;
    snap.retry_after_unix = None;
    snap.error_message = None;
    snap.recompute_status(now);
    Ok(snap)
}

fn fetch_deepseek(prev: Option<ProviderSnapshot>, skip_remote: bool, now: i64) -> ProviderSnapshot {
    let Some(key) = load_api_key(AgentProviderId::DeepSeek) else {
        return ProviderSnapshot {
            id: AgentProviderId::DeepSeek,
            status: ProviderStatus::Unauthenticated,
            plan: "API".to_string(),
            currency_usd: false,
            cred_path: "Windows DPAPI".to_string(),
            log_path: "api.deepseek.com/user/balance".to_string(),
            ..Default::default()
        };
    };
    if skip_remote && let Some(mut p) = prev {
        p.recompute_status(now);
        return p;
    }
    match fetch_deepseek_with_key(&key, prev.clone(), now) {
        Ok(snap) => snap,
        Err(err) => {
            let mut snap = prev.unwrap_or_else(|| ProviderSnapshot {
                id: AgentProviderId::DeepSeek,
                plan: "API".to_string(),
                currency_usd: false,
                cred_path: "Windows DPAPI".to_string(),
                log_path: "api.deepseek.com/user/balance".to_string(),
                ..Default::default()
            });
            snap.error_message = Some(err);
            snap.recompute_status(now);
            snap
        }
    }
}

fn fetch_deepseek_with_key(
    key: &str,
    prev: Option<ProviderSnapshot>,
    now: i64,
) -> Result<ProviderSnapshot, String> {
    let auth = format!("Bearer {key}");
    let headers = [
        ("Authorization", auth.as_str()),
        ("Accept", "application/json"),
        ("User-Agent", "CandyKit"),
    ];
    let resp = http_get_with_headers(
        "https://api.deepseek.com/user/balance",
        &headers,
        http_timeouts(),
        MAX_RESP_BYTES,
    )
    .map_err(|e| e.to_string())?;

    let mut snap = prev.unwrap_or_else(|| ProviderSnapshot {
        id: AgentProviderId::DeepSeek,
        currency_usd: false,
        ..Default::default()
    });
    snap.id = AgentProviderId::DeepSeek;
    snap.plan = "API".to_string();
    snap.currency_usd = false;
    snap.cred_path = "Windows DPAPI".to_string();
    snap.log_path = "api.deepseek.com/user/balance".to_string();

    if resp.status == 429 {
        snap.retry_after_unix = Some(now + retry_after_secs(&resp));
        snap.error_message = Some("err:rate_limit".to_string());
        snap.recompute_status(now);
        return Ok(snap);
    }
    if resp.status == 401 || resp.status == 403 {
        return Err("err:auth".to_string());
    }
    if resp.status != 200 {
        return Err(format!("err:http:{}", resp.status));
    }
    let body = String::from_utf8_lossy(&resp.body);
    let windows = parse_deepseek_balance_json(&body)?;
    snap.windows = windows;
    if snap.account.is_empty() {
        snap.account = "Key: deepseek".to_string();
    }
    snap.updated_at_unix = now;
    snap.retry_after_unix = None;
    snap.error_message = None;
    snap.recompute_status(now);
    Ok(snap)
}
