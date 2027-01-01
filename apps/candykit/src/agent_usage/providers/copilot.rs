//! GitHub Copilot premium-interaction quota fetcher (reuses DPAPI GitHub token).

use candykit_core::agent_usage::{
    AgentProviderId, ProviderSnapshot, ProviderStatus, TokenUsageSummary, parse_copilot_usage_json,
};
use candykit_platform::net::http_get_with_headers;

use super::{MAX_RESP_BYTES, http_timeouts, retry_after_secs};

pub(super) fn fetch(
    prev: Option<ProviderSnapshot>,
    skip_remote: bool,
    now: i64,
) -> ProviderSnapshot {
    let mut snap = prev.unwrap_or_else(|| ProviderSnapshot {
        id: AgentProviderId::GitHubCopilot,
        currency_usd: false,
        ..Default::default()
    });
    snap.id = AgentProviderId::GitHubCopilot;
    snap.currency_usd = false;
    snap.fetch_source = "github-pat".to_string();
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
