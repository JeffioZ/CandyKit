//! AI Agent quota & local usage fetcher, DPAPI API-key storage, and on-disk snapshot cache.
//!
//! Strictly read-only on external CLI credential/log files; never reads browser cookies;
//! all HTTPS requests go directly to official provider endpoints via WinHTTP.

pub(crate) mod logs;
mod providers;
pub(crate) mod scheduler;

pub(crate) use providers::antigravity::find_agy_cli;

use std::fs;
use std::path::PathBuf;

use candykit_core::agent_usage::{AgentProviderId, AgentUsageStore, ProviderSnapshot};
use candykit_platform::dpapi::{load_dpapi_secret, save_dpapi_secret};

const STORE_FILE: &str = "agent_usage.json";
const OPENROUTER_ENTROPY: &[u8] = b"candykit.agent.openrouter.v1";
const DEEPSEEK_ENTROPY: &[u8] = b"candykit.agent.deepseek.v1";

pub(crate) fn user_profile_dir() -> Option<PathBuf> {
    std::env::var_os("USERPROFILE")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

pub(crate) fn claude_cred_path() -> Option<PathBuf> {
    let base = std::env::var_os("CLAUDE_CONFIG_DIR")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| Some(user_profile_dir()?.join(".claude")))?;
    Some(base.join(".credentials.json"))
}

pub(crate) fn claude_logs_dir() -> Option<PathBuf> {
    Some(claude_cred_path()?.parent()?.join("projects"))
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
    let mut store: AgentUsageStore = candypack::json::from_str(&text).unwrap_or_default();
    store.prune_anonymous_placeholders();
    store
}

pub(crate) fn save_store(store: &AgentUsageStore) {
    let path = store_path();
    let Ok(text) = candypack::json::to_string_pretty(store) else {
        return;
    };
    let _ = candykit_core::util::atomic_write(&path, text.as_bytes());
}

/// Pure local presence probe (zero network calls, read-only).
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

/// Lightweight UI-thread probe (file/DPAPI checks only; skips process/PEB/TCP enumeration).
pub(crate) fn detect_local_sources_fast() -> LocalDetection {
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

pub(crate) fn detect_local_sources() -> LocalDetection {
    let mut det = detect_local_sources_fast();
    if !det.antigravity {
        det.antigravity = providers::antigravity::has_local_language_server();
    }
    det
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
    let snap = providers::verify_api_key(id, key, now)?;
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

        if let Some(snap) = providers::fetch(id, prev, skip_remote, now) {
            store.upsert(snap);
        }
    }
    store.last_sync_unix = now;
    save_store(&store);
    store
}
