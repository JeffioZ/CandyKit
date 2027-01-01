//! Remote hosts URL subscription fetcher and DoH (DNS-over-HTTPS) domain resolver.
//! Reuses `candykit_platform::net` (shared WinHTTP with Windows automatic proxy).

use std::net::Ipv4Addr;

use candykit_core::hosts::{DohProviderId, DomainResolveItem, DomainResolveStatus, build_doh_url};
use candykit_platform::net::{Timeouts, http_get, http_get_with_headers};

const MAX_REMOTE_HOSTS_BYTES: usize = 8 * 1024 * 1024;
const MAX_DOH_JSON_BYTES: usize = 256 * 1024;

/// Fetches a remote hosts URL subscription via shared WinHTTP.
pub fn fetch_remote_hosts(url: &str) -> Result<String, String> {
    let trimmed = url.trim();
    if !(trimmed.starts_with("https://") || trimmed.starts_with("http://")) {
        return Err(crate::t_pub(candykit_core::i18n::MsgKey::HostsErrUrlScheme));
    }
    let timeouts: Timeouts = (8_000, 10_000, 10_000, 15_000);
    let resp = http_get(trimmed, timeouts, MAX_REMOTE_HOSTS_BYTES).map_err(|e| {
        crate::t_args(
            candykit_core::i18n::MsgKey::HostsErrFetch,
            &[&e.to_string()],
        )
    })?;
    if resp.status < 200 || resp.status >= 300 {
        return Err(format!("HTTP {}", resp.status));
    }
    let text = String::from_utf8_lossy(&resp.body)
        .trim_start_matches('\u{feff}')
        .replace("\r\n", "\n");
    Ok(text)
}

/// Resolves a list of domains via the selected DoH provider.
/// On per-domain failure, preserves the previous IP as `Stale` if one existed.
pub fn resolve_doh_domains(
    provider: DohProviderId,
    custom_url: &str,
    existing: &[DomainResolveItem],
) -> (Vec<DomainResolveItem>, Option<String>) {
    let now = super::store::now_ms();
    let mut results = Vec::with_capacity(existing.len());
    let mut failed_count = 0usize;
    let mut last_err: Option<String> = None;

    for prev in existing {
        let domain = prev.domain.trim();
        if domain.is_empty() {
            continue;
        }
        match query_single_doh(provider, custom_url, domain) {
            Ok(ip) => {
                results.push(DomainResolveItem {
                    domain: domain.to_string(),
                    ip,
                    status: DomainResolveStatus::Resolved,
                    updated_at_ms: Some(now),
                    last_error: None,
                });
            }
            Err(err) => {
                failed_count += 1;
                last_err = Some(err.clone());
                let has_cached = !prev.ip.trim().is_empty();
                results.push(DomainResolveItem {
                    domain: domain.to_string(),
                    ip: prev.ip.clone(),
                    status: if has_cached {
                        DomainResolveStatus::Stale
                    } else {
                        DomainResolveStatus::Failed
                    },
                    updated_at_ms: prev.updated_at_ms,
                    last_error: Some(err),
                });
            }
        }
    }

    let summary_err = if failed_count > 0 {
        Some(format!(
            "{failed_count}/{} failed{}",
            results.len(),
            last_err
                .as_deref()
                .map(|e| format!(" ({e})"))
                .unwrap_or_default()
        ))
    } else {
        None
    };

    (results, summary_err)
}

fn query_single_doh(
    provider: DohProviderId,
    custom_url: &str,
    domain: &str,
) -> Result<String, String> {
    let (url, need_json_header) = build_doh_url(provider, custom_url, domain)?;
    let timeouts: Timeouts = (5_000, 6_000, 6_000, 8_000);
    let headers: &[(&str, &str)] = if need_json_header {
        &[("Accept", "application/dns-json")]
    } else {
        &[]
    };
    let resp = http_get_with_headers(&url, headers, timeouts, MAX_DOH_JSON_BYTES)
        .map_err(|e| e.to_string())?;
    if resp.status < 200 || resp.status >= 300 {
        return Err(format!("HTTP {}", resp.status));
    }
    let val: candypack::Value = candypack::json::from_slice(&resp.body).map_err(|e| {
        crate::t_args(
            candykit_core::i18n::MsgKey::HostsErrDohJson,
            &[&e.to_string()],
        )
    })?;
    let status = val.get("Status").and_then(|v| v.as_i64()).unwrap_or(-1);
    if status != 0 {
        return Err(crate::t_args(
            candykit_core::i18n::MsgKey::HostsErrDnsStatus,
            &[&status.to_string()],
        ));
    }
    if let Some(answers) = val.get("Answer").and_then(|v| v.as_array()) {
        for ans in answers {
            let rtype = ans.get("type").and_then(|v| v.as_u64()).unwrap_or(0);
            let data = ans
                .get("data")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim();
            if rtype == 1 && data.parse::<Ipv4Addr>().is_ok() {
                return Ok(data.to_string());
            }
        }
    }
    Err(crate::t_pub(candykit_core::i18n::MsgKey::HostsErrNoIpv4))
}
