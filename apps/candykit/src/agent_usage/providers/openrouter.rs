//! OpenRouter API key credit/usage fetcher.

use candykit_core::agent_usage::{
    AgentProviderId, ProviderSnapshot, ProviderStatus, parse_openrouter_key_json,
};
use candykit_platform::net::http_get_with_headers;

use super::{MAX_RESP_BYTES, http_timeouts, retry_after_secs};
use crate::agent_usage::load_api_key;

pub(super) fn fetch(
    prev: Option<ProviderSnapshot>,
    skip_remote: bool,
    now: i64,
) -> ProviderSnapshot {
    let Some(key) = load_api_key(AgentProviderId::OpenRouter) else {
        return ProviderSnapshot {
            id: AgentProviderId::OpenRouter,
            status: ProviderStatus::Unauthenticated,
            plan: "API".to_string(),
            fetch_source: "api-key".to_string(),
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
    match fetch_with_key(&key, prev.clone(), now) {
        Ok(snap) => snap,
        Err(err) => {
            let mut snap = prev.unwrap_or_else(|| ProviderSnapshot {
                id: AgentProviderId::OpenRouter,
                plan: "API".to_string(),
                fetch_source: "api-key".to_string(),
                currency_usd: true,
                cred_path: "Windows DPAPI".to_string(),
                log_path: "openrouter.ai/api/v1/auth/key".to_string(),
                ..Default::default()
            });
            let is_auth = err == "err:auth";
            snap.error_message = Some(err);
            if is_auth {
                snap.status = ProviderStatus::Unauthenticated;
            } else {
                snap.recompute_status(now);
            }
            snap
        }
    }
}

pub(super) fn fetch_with_key(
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
    snap.fetch_source = "api-key".to_string();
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
