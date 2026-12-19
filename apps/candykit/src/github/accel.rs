//! GitHub public static resource & release asset acceleration engine.
//!
//! Ported 1:1 from CandyTick (`GitHubAccelerationEngine.kt`):
//! - Strict whitelist: ONLY `raw.githubusercontent.com` and `github.com` under
//!   `/releases/download/`, `/raw/`, `/archive/`.
//! - NEVER proxies `api.github.com`, any request with `Authorization`, or 302 signed CDN URLs.
//! - Real 4KB GET probe (no `Range` header, rejects `text/html` ad pages, checks
//!   expected text marker), 4-way concurrent speed test, 15-minute TTL cache.
//! - Pre-download 1.2s race (`ensure_ready_for_download`) on cold start.
//! - Runtime fault tolerance: HTML -> `Blocked`; non-404 errors -> 10-minute cooldown;
//!   404 does not penalize healthy nodes; optional fallback to direct.
//! - Remote JSON subscription fetcher (HTTPS only, 512KB cap, rejects HTML).

use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};

use candykit_core::repo_monitor::{
    AccelNode, AccelNodeSource, GitHubAccelPrefs, GitHubAccelRouting, normalize_accel_node_url,
    parse_accel_json_urls,
};
use candykit_platform::net::{
    HttpResponse, NetError, Timeouts, http_download_cancellable, http_get_with_headers,
};

const PROBE_TARGET_URL: &str = "https://raw.githubusercontent.com/JeffioZ/CandyTick/main/LICENSE";
const PROBE_EXPECTED_MARKER: &str = "GNU GENERAL PUBLIC LICENSE";
const PROBE_TIMEOUTS: Timeouts = (4_000, 4_000, 5_000, 5_000);
const PROBE_CONCURRENCY: usize = 4;
const PROBE_TTL_MS: u64 = 15 * 60 * 1000;
const FIRST_DOWNLOAD_WAIT_MS: u64 = 1_200;
const COOLDOWN_MS: u64 = 10 * 60 * 1000;
const MAX_SUBSCRIPTION_BYTES: usize = 512 * 1024;
const PROBE_MAX_READ_BYTES: usize = 4096;
const MAX_ACCEL_ATTEMPTS: usize = 3;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum AccelProbeStatus {
    #[default]
    Untested,
    Available,
    Timeout,
    Blocked,
    Cooling,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct AccelProbeResult {
    pub status: AccelProbeStatus,
    pub latency_ms: Option<u32>,
    pub tested_at_ms: u64,
}

#[derive(Debug, Clone, Default)]
pub struct AccelRuntimeState {
    pub testing: bool,
    pub test_done: usize,
    pub test_total: usize,
    pub has_ever_tested: bool,
    pub last_test_started_at_ms: u64,
    pub direct_probe: AccelProbeResult,
    pub node_probes: HashMap<String, AccelProbeResult>,
    pub cooldown_until_ms: HashMap<String, u64>,
}

impl AccelRuntimeState {
    pub fn effective_probe(&self, node_id: &str, now_ms: u64) -> AccelProbeResult {
        if let Some(&until) = self.cooldown_until_ms.get(node_id)
            && until > now_ms
        {
            return AccelProbeResult {
                status: AccelProbeStatus::Cooling,
                latency_ms: None,
                tested_at_ms: 0,
            };
        }
        self.node_probes.get(node_id).copied().unwrap_or_default()
    }
}

static MONO_START: LazyLock<Instant> = LazyLock::new(Instant::now);
static RUNTIME: LazyLock<Mutex<AccelRuntimeState>> =
    LazyLock::new(|| Mutex::new(AccelRuntimeState::default()));

pub fn now_ms() -> u64 {
    MONO_START.elapsed().as_millis() as u64
}

pub fn runtime_snapshot() -> AccelRuntimeState {
    RUNTIME.lock().unwrap_or_else(|p| p.into_inner()).clone()
}

pub fn current_prefs() -> GitHubAccelPrefs {
    crate::cfg_map(|c| c.github.accel.clone())
}

/// Strict domain & path whitelist:
/// - ONLY `raw.githubusercontent.com`
/// - OR `github.com/<owner>/<repo>/(releases/download|raw|archive)/...`
/// - NEVER `api.github.com`, NEVER requests with `Authorization`, NEVER HTTP.
pub fn is_acceleratable_url(url: &str, has_auth_header: bool) -> bool {
    if has_auth_header {
        return false;
    }
    let trimmed = url.trim();
    if trimmed.len() <= 8 || !trimmed[..8].eq_ignore_ascii_case("https://") {
        return false;
    }
    let rest = &trimmed[8..];
    let (authority, path) = match rest.find('/') {
        Some(idx) => (&rest[..idx], &rest[idx..]),
        None => return false,
    };
    let host = authority
        .split(':')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    if host == "raw.githubusercontent.com" {
        return true;
    }
    if host != "github.com" {
        return false;
    }
    let segs: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
    if segs.len() < 4 {
        return false;
    }
    match segs[2] {
        "releases" => segs.len() >= 5 && segs[3] == "download",
        "raw" | "archive" => true,
        _ => false,
    }
}

pub fn build_accelerated_url(node_prefix: &str, original_url: &str) -> String {
    format!("{}/{}", node_prefix.trim_end_matches('/'), original_url)
}

/// Returns the fastest currently available enabled node `(node, latency_ms)`.
pub fn fastest_available_node(
    prefs: &GitHubAccelPrefs,
    rt: &AccelRuntimeState,
) -> Option<(AccelNode, u32)> {
    let now = now_ms();
    prefs
        .nodes
        .iter()
        .filter(|n| n.enabled)
        .filter_map(|n| {
            let probe = rt.effective_probe(&n.id, now);
            if probe.status == AccelProbeStatus::Available {
                probe.latency_ms.map(|ms| (n.clone(), ms))
            } else {
                None
            }
        })
        .min_by_key(|(_, ms)| *ms)
}

/// Returns nodes ordered for UI display (enabled available by latency -> untested ->
/// cooling -> disabled -> timeout/blocked).
pub fn ordered_nodes_for_display(
    prefs: &GitHubAccelPrefs,
    rt: &AccelRuntimeState,
) -> Vec<AccelNode> {
    if !rt.has_ever_tested && rt.node_probes.is_empty() && rt.cooldown_until_ms.is_empty() {
        return prefs.nodes.clone();
    }
    let now = now_ms();
    let mut indexed: Vec<(usize, AccelNode)> = prefs.nodes.iter().cloned().enumerate().collect();
    indexed.sort_by_key(|(idx, node)| {
        let probe = rt.effective_probe(&node.id, now);
        let bucket = match (node.enabled, probe.status) {
            (true, AccelProbeStatus::Available) => 0u8,
            (true, AccelProbeStatus::Untested) => 1,
            (true, AccelProbeStatus::Cooling) => 2,
            (false, AccelProbeStatus::Available) => 3,
            (false, AccelProbeStatus::Untested) => 4,
            (true, _) => 5,
            (false, _) => 6,
        };
        (bucket, probe.latency_ms.unwrap_or(u32::MAX), *idx)
    });
    indexed.into_iter().map(|(_, n)| n).collect()
}

/// Computes the ordered list of candidate mirror nodes for an accelerated request.
pub fn candidate_nodes_for_request(
    prefs: &GitHubAccelPrefs,
    rt: &AccelRuntimeState,
) -> Vec<AccelNode> {
    if !prefs.enabled {
        return Vec::new();
    }
    let now = now_ms();
    match prefs.routing {
        GitHubAccelRouting::Fixed => {
            let fixed = prefs
                .nodes
                .iter()
                .find(|n| n.id == prefs.fixed_node)
                .cloned()
                .or_else(|| fastest_available_node(prefs, rt).map(|(n, _)| n))
                .or_else(|| prefs.nodes.iter().find(|n| n.enabled).cloned());
            fixed.into_iter().collect()
        }
        GitHubAccelRouting::Auto => {
            let enabled: Vec<&AccelNode> = prefs.nodes.iter().filter(|n| n.enabled).collect();
            if enabled.is_empty() {
                return Vec::new();
            }
            let mut available: Vec<(u32, AccelNode)> = enabled
                .iter()
                .filter_map(|&n| {
                    let p = rt.effective_probe(&n.id, now);
                    if p.status == AccelProbeStatus::Available {
                        p.latency_ms.map(|ms| (ms, n.clone()))
                    } else {
                        None
                    }
                })
                .collect();
            available.sort_by_key(|(ms, _)| *ms);
            let mut healthy: Vec<AccelNode> = available.into_iter().map(|(_, n)| n).collect();
            for &n in &enabled {
                if rt.effective_probe(&n.id, now).status == AccelProbeStatus::Untested {
                    healthy.push(n.clone());
                }
            }
            if !healthy.is_empty() {
                healthy
            } else {
                enabled
                    .into_iter()
                    .filter(|n| rt.effective_probe(&n.id, now).status == AccelProbeStatus::Cooling)
                    .cloned()
                    .collect()
            }
        }
    }
}

pub fn report_node_success(node_id: &str) {
    let mut rt = RUNTIME.lock().unwrap_or_else(|p| p.into_inner());
    rt.cooldown_until_ms.remove(node_id);
}

pub fn report_node_failure(node_id: &str, blocked_html: bool) {
    let now = now_ms();
    let mut rt = RUNTIME.lock().unwrap_or_else(|p| p.into_inner());
    if blocked_html {
        rt.node_probes.insert(
            node_id.to_string(),
            AccelProbeResult {
                status: AccelProbeStatus::Blocked,
                latency_ms: None,
                tested_at_ms: now,
            },
        );
        rt.cooldown_until_ms.remove(node_id);
    } else {
        rt.cooldown_until_ms
            .insert(node_id.to_string(), now.saturating_add(COOLDOWN_MS));
    }
}

/// Real 4KB GET probe (no `Range` header; rejects `text/html` and verifies expected marker).
fn probe_url(url: &str) -> AccelProbeResult {
    let start = Instant::now();
    let resp = http_get_with_headers(
        url,
        &[("Cache-Control", "no-cache")],
        PROBE_TIMEOUTS,
        PROBE_MAX_READ_BYTES,
    );
    let elapsed = start.elapsed().as_millis().max(1) as u32;
    let tested_at = now_ms();
    match resp {
        Ok(r) => {
            if r.header("content-type")
                .is_some_and(|ct| ct.to_ascii_lowercase().contains("text/html"))
            {
                return AccelProbeResult {
                    status: AccelProbeStatus::Blocked,
                    latency_ms: None,
                    tested_at_ms: tested_at,
                };
            }
            if r.status != 200 && r.status != 206 {
                return AccelProbeResult {
                    status: AccelProbeStatus::Timeout,
                    latency_ms: None,
                    tested_at_ms: tested_at,
                };
            }
            let text = String::from_utf8_lossy(&r.body);
            if text.contains(PROBE_EXPECTED_MARKER) {
                AccelProbeResult {
                    status: AccelProbeStatus::Available,
                    latency_ms: Some(elapsed),
                    tested_at_ms: tested_at,
                }
            } else {
                AccelProbeResult {
                    status: AccelProbeStatus::Blocked,
                    latency_ms: None,
                    tested_at_ms: tested_at,
                }
            }
        }
        Err(NetError::Oversize) => {
            // If probe target exceeded 4KB without HTML, it's still responsive;
            // however our LICENSE target is ~35KB, so let's allow up to 64KB in probe_url_capped.
            AccelProbeResult {
                status: AccelProbeStatus::Timeout,
                latency_ms: None,
                tested_at_ms: tested_at,
            }
        }
        Err(_) => AccelProbeResult {
            status: AccelProbeStatus::Timeout,
            latency_ms: None,
            tested_at_ms: tested_at,
        },
    }
}

/// Probes `url` using a bounded GET (64KB cap covers the full LICENSE file cleanly
/// while still inspecting the first 4KB prefix for `PROBE_EXPECTED_MARKER`).
fn probe_url_checked(url: &str) -> AccelProbeResult {
    let start = Instant::now();
    let resp = http_get_with_headers(
        url,
        &[("Cache-Control", "no-cache")],
        PROBE_TIMEOUTS,
        64 * 1024,
    );
    let elapsed = start.elapsed().as_millis().max(1) as u32;
    let tested_at = now_ms();
    match resp {
        Ok(r) => {
            if r.header("content-type")
                .is_some_and(|ct| ct.to_ascii_lowercase().contains("text/html"))
            {
                return AccelProbeResult {
                    status: AccelProbeStatus::Blocked,
                    latency_ms: None,
                    tested_at_ms: tested_at,
                };
            }
            if r.status != 200 && r.status != 206 {
                return AccelProbeResult {
                    status: AccelProbeStatus::Timeout,
                    latency_ms: None,
                    tested_at_ms: tested_at,
                };
            }
            let prefix_len = r.body.len().min(PROBE_MAX_READ_BYTES);
            let text = String::from_utf8_lossy(&r.body[..prefix_len]);
            if text.contains(PROBE_EXPECTED_MARKER) {
                AccelProbeResult {
                    status: AccelProbeStatus::Available,
                    latency_ms: Some(elapsed),
                    tested_at_ms: tested_at,
                }
            } else {
                AccelProbeResult {
                    status: AccelProbeStatus::Blocked,
                    latency_ms: None,
                    tested_at_ms: tested_at,
                }
            }
        }
        Err(_) => {
            let _ = probe_url; // keep helper referenced if needed
            AccelProbeResult {
                status: AccelProbeStatus::Timeout,
                latency_ms: None,
                tested_at_ms: tested_at,
            }
        }
    }
}

/// Runs a 4-way concurrent speed test across direct + all configured nodes.
/// Publishes `AppEvent::UiRefresh` as each node finishes so UI updates live.
pub fn run_speed_test_blocking(prefs: &GitHubAccelPrefs) -> AccelRuntimeState {
    let nodes = prefs.nodes.clone();
    let total = nodes.len() + 1;
    let started = now_ms();
    {
        let mut rt = RUNTIME.lock().unwrap_or_else(|p| p.into_inner());
        if rt.testing {
            return rt.clone();
        }
        rt.testing = true;
        rt.test_done = 0;
        rt.test_total = total;
        rt.has_ever_tested = true;
        rt.last_test_started_at_ms = started;
        rt.cooldown_until_ms.clear();
    }
    crate::app::AppRuntime::global()
        .bus()
        .publish(crate::app::AppEvent::UiRefresh);

    // Queue items: None = direct, Some(AccelNode) = mirror node
    let mut work: Vec<Option<AccelNode>> = Vec::with_capacity(total);
    work.push(None);
    for n in nodes {
        work.push(Some(n));
    }
    let queue = Arc::new(Mutex::new(work));
    let worker_count = PROBE_CONCURRENCY.min(total);
    let mut handles = Vec::with_capacity(worker_count);

    for _ in 0..worker_count {
        let q = Arc::clone(&queue);
        handles.push(std::thread::spawn(move || {
            loop {
                let item = {
                    let mut guard = q.lock().unwrap_or_else(|p| p.into_inner());
                    if guard.is_empty() {
                        None
                    } else {
                        Some(guard.remove(0))
                    }
                };
                let Some(target) = item else {
                    break;
                };
                match target {
                    None => {
                        let res = probe_url_checked(PROBE_TARGET_URL);
                        let mut rt = RUNTIME.lock().unwrap_or_else(|p| p.into_inner());
                        rt.direct_probe = res;
                        rt.test_done = (rt.test_done + 1).min(rt.test_total);
                    }
                    Some(node) => {
                        let url = build_accelerated_url(&node.url, PROBE_TARGET_URL);
                        let res = probe_url_checked(&url);
                        let mut rt = RUNTIME.lock().unwrap_or_else(|p| p.into_inner());
                        rt.node_probes.insert(node.id, res);
                        rt.test_done = (rt.test_done + 1).min(rt.test_total);
                    }
                }
                crate::app::AppRuntime::global()
                    .bus()
                    .publish(crate::app::AppEvent::UiRefresh);
            }
        }));
    }

    for h in handles {
        let _ = h.join();
    }

    let mut rt = RUNTIME.lock().unwrap_or_else(|p| p.into_inner());
    rt.testing = false;
    rt.clone()
}

fn is_probe_stale(rt: &AccelRuntimeState, now: u64) -> bool {
    !rt.has_ever_tested || now.saturating_sub(rt.last_test_started_at_ms) >= PROBE_TTL_MS
}

/// Pre-download warm-up and cold-start race (`FIRST_DOWNLOAD_WAIT_MS = 1.2s`):
/// - In `Auto` mode, if an available node is already cached, returns in 0ms
///   (and triggers a silent background refresh if stale > 15 min).
/// - On cold start with no available node yet, starts a background speed test and
///   waits up to 1.2s until the first available node appears or testing finishes.
pub fn ensure_ready_for_download(prefs: &GitHubAccelPrefs) {
    if !prefs.enabled || prefs.routing != GitHubAccelRouting::Auto {
        return;
    }
    let now = now_ms();
    let rt = runtime_snapshot();
    let stale = is_probe_stale(&rt, now);
    if stale && !rt.testing {
        let p_clone = prefs.clone();
        std::thread::spawn(move || {
            let _ = run_speed_test_blocking(&p_clone);
        });
    }
    if fastest_available_node(prefs, &rt).is_some() {
        return;
    }
    let deadline = Instant::now() + Duration::from_millis(FIRST_DOWNLOAD_WAIT_MS);
    while Instant::now() < deadline {
        let cur = runtime_snapshot();
        if fastest_available_node(prefs, &cur).is_some() || !cur.testing {
            break;
        }
        std::thread::sleep(Duration::from_millis(40));
    }
}

/// Accelerated GET for whitelisted public GitHub static resources (e.g. `SHA256SUMS.txt`).
/// Falls back to direct when `fallback_to_direct` is enabled or URL is not whitelisted.
pub fn accelerated_get(
    url: &str,
    timeouts: Timeouts,
    max_bytes: usize,
) -> Result<HttpResponse, NetError> {
    if !is_acceleratable_url(url, false) {
        return http_get_with_headers(url, &[], timeouts, max_bytes);
    }
    let prefs = current_prefs();
    if !prefs.enabled {
        return http_get_with_headers(url, &[], timeouts, max_bytes);
    }
    let rt = runtime_snapshot();
    let candidates = candidate_nodes_for_request(&prefs, &rt);
    if candidates.is_empty() {
        return http_get_with_headers(url, &[], timeouts, max_bytes);
    }

    let mut last_err = None;
    for node in candidates.into_iter().take(MAX_ACCEL_ATTEMPTS) {
        let accel_url = build_accelerated_url(&node.url, url);
        match http_get_with_headers(&accel_url, &[], timeouts, max_bytes) {
            Ok(resp) => {
                let is_html = resp
                    .header("content-type")
                    .is_some_and(|ct| ct.to_ascii_lowercase().contains("text/html"));
                if (resp.status == 200 || resp.status == 304) && !is_html {
                    report_node_success(&node.id);
                    return Ok(resp);
                }
                if is_html || resp.status != 404 {
                    report_node_failure(&node.id, is_html);
                }
                last_err = Some(if is_html {
                    NetError::UnexpectedContentType("text/html".into())
                } else {
                    NetError::Status(resp.status)
                });
            }
            Err(err) => {
                report_node_failure(&node.id, false);
                last_err = Some(err);
            }
        }
    }

    if prefs.fallback_to_direct {
        http_get_with_headers(url, &[], timeouts, max_bytes)
    } else {
        Err(last_err.unwrap_or_else(|| NetError::Network("all acceleration nodes failed".into())))
    }
}

/// Accelerated cancellable file download for whitelisted GitHub release assets.
/// Returns `Ok(Some(mirror_host))` when downloaded via a mirror, or `Ok(None)` when direct.
pub fn accelerated_download(
    url: &str,
    timeouts: Timeouts,
    path: &Path,
    max_bytes: u64,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(u64, u64),
) -> Result<Option<String>, NetError> {
    if !is_acceleratable_url(url, false) {
        http_download_cancellable(url, &[], timeouts, path, max_bytes, cancel, false, progress)?;
        return Ok(None);
    }
    let prefs = current_prefs();
    if !prefs.enabled {
        http_download_cancellable(url, &[], timeouts, path, max_bytes, cancel, false, progress)?;
        return Ok(None);
    }
    ensure_ready_for_download(&prefs);
    let rt = runtime_snapshot();
    let candidates = candidate_nodes_for_request(&prefs, &rt);
    if candidates.is_empty() {
        http_download_cancellable(url, &[], timeouts, path, max_bytes, cancel, false, progress)?;
        return Ok(None);
    }

    let mut last_err = None;
    for node in candidates.into_iter().take(MAX_ACCEL_ATTEMPTS) {
        if cancel.load(Ordering::Relaxed) {
            return Err(NetError::Cancelled);
        }
        let accel_url = build_accelerated_url(&node.url, url);
        match http_download_cancellable(
            &accel_url,
            &[],
            timeouts,
            path,
            max_bytes,
            cancel,
            true,
            progress,
        ) {
            Ok(()) => {
                report_node_success(&node.id);
                return Ok(Some(node.host().to_string()));
            }
            Err(NetError::Cancelled) => return Err(NetError::Cancelled),
            Err(NetError::UnexpectedContentType(ct)) => {
                report_node_failure(&node.id, true);
                last_err = Some(NetError::UnexpectedContentType(ct));
            }
            Err(NetError::Status(404)) => {
                // Do not penalize healthy node for upstream 404
                last_err = Some(NetError::Status(404));
            }
            Err(err) => {
                report_node_failure(&node.id, false);
                last_err = Some(err);
            }
        }
    }

    if prefs.fallback_to_direct {
        http_download_cancellable(url, &[], timeouts, path, max_bytes, cancel, false, progress)?;
        Ok(None)
    } else {
        Err(last_err.unwrap_or_else(|| NetError::Network("all acceleration nodes failed".into())))
    }
}

/// Fetches a remote HTTPS JSON node subscription (512KB cap, rejects HTML).
pub fn fetch_remote_subscription(raw_url: &str) -> Result<Vec<AccelNode>, String> {
    let trimmed = raw_url.trim();
    if trimmed.len() <= 8 || !trimmed[..8].eq_ignore_ascii_case("https://") {
        return Err("Subscription URL must use HTTPS".into());
    }
    let resp = http_get_with_headers(
        trimmed,
        &[("Accept", "application/json, text/plain;q=0.8")],
        (8_000, 8_000, 10_000, 15_000),
        MAX_SUBSCRIPTION_BYTES,
    )
    .map_err(|e| e.to_string())?;
    if resp.status < 200 || resp.status >= 300 {
        return Err(format!("HTTP {}", resp.status));
    }
    if resp
        .header("content-type")
        .is_some_and(|ct| ct.to_ascii_lowercase().contains("text/html"))
    {
        return Err("Unexpected HTML response".into());
    }
    let text = std::str::from_utf8(&resp.body).map_err(|_| "Invalid UTF-8 response".to_string())?;
    let urls = parse_accel_json_urls(text)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|u| normalize_accel_node_url(&u))
        .collect::<Vec<_>>();
    let mut dedup = Vec::new();
    for u in urls {
        if !dedup.contains(&u) {
            dedup.push(u);
        }
    }
    if dedup.is_empty() {
        return Err("No valid HTTPS nodes found in JSON".into());
    }
    Ok(dedup
        .into_iter()
        .enumerate()
        .map(|(i, url)| AccelNode {
            id: format!("sub_{i}_{}", fnv1a_hex(&url)),
            url,
            source: AccelNodeSource::Subscription,
            enabled: true,
        })
        .collect())
}

fn fnv1a_hex(s: &str) -> String {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in s.as_bytes() {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x100000001b3);
    }
    format!("{h:08x}")
}
