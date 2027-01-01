//! Codex CLI OAuth usage + local JSONL session log scanner.

use std::fs;

use candykit_core::agent_usage::{
    AgentProviderId, ProviderSnapshot, ProviderStatus, decode_jwt_email_and_plan,
    parse_codex_usage_json,
};
use candykit_platform::net::http_get_with_headers;
use candypack::Value;

use super::{MAX_RESP_BYTES, http_timeouts, json_str, path_display, retry_after_secs};
use crate::agent_usage::{codex_auth_path, codex_logs_dir, logs};

pub(super) fn fetch(
    prev: Option<ProviderSnapshot>,
    skip_remote: bool,
    now: i64,
) -> ProviderSnapshot {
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
    snap.fetch_source = "oauth".to_string();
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
