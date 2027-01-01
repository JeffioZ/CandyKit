//! Claude Code OAuth usage + local JSONL session log scanner.

use std::fs;

use candykit_core::agent_usage::{
    AgentProviderId, ProviderSnapshot, ProviderStatus, format_claude_plan, parse_claude_usage_json,
};
use candykit_platform::net::http_get_with_headers;
use candypack::Value;

use super::{MAX_RESP_BYTES, http_timeouts, json_str, path_display, retry_after_secs};
use crate::agent_usage::{claude_cred_path, claude_logs_dir, logs};

pub(super) fn fetch(
    prev: Option<ProviderSnapshot>,
    skip_remote: bool,
    now: i64,
) -> ProviderSnapshot {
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
    snap.fetch_source = "oauth".to_string();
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
