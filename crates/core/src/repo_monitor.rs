//! Domain models, URL parsers, status evaluation, and atomic state store
//! for GitHub Open-Source Project Update Monitoring.

use std::collections::{BTreeMap, HashSet};
use std::io::Write;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::error::CoreError;
use crate::version_compare;

pub const STORE_SCHEMA_VERSION: u32 = 1;
pub const CURRENT_BUILTIN_ACCEL_REVISION: u32 = 2;
const RECENTLY_VIEWED_CAP: usize = 128;
const ROLLING_ASSET_LIFT_SECS: i64 = 6 * 3600;

/// Verified built-in public GitHub acceleration nodes (1:1 with CandyTick).
pub const BUILT_IN_ACCEL_URLS: &[&str] = &[
    "https://edgeone.gh-proxy.org/",
    "https://hk.gh-proxy.org/",
    "https://cdn.gh-proxy.org/",
    "https://gh-proxy.com/",
    "https://gh-proxy.org/",
    "https://gh.monlor.com/",
    "https://tvv.tw/",
    "https://ghproxy.vip/",
    "https://gh.nxnow.top/",
];

fn default_true() -> bool {
    true
}

fn default_store_version() -> u32 {
    STORE_SCHEMA_VERSION
}

fn default_built_in_revision() -> u32 {
    CURRENT_BUILTIN_ACCEL_REVISION
}

// ============================================================================
// Config types (embedded in v4 AppConfig `[github]` and `[monitor]`)
// ============================================================================

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GitHubAccelRouting {
    #[default]
    Auto,
    Fixed,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AccelNodeSource {
    #[default]
    BuiltIn,
    Custom,
    Subscription,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AccelNode {
    pub id: String,
    pub url: String,
    pub source: AccelNodeSource,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

impl Default for AccelNode {
    fn default() -> Self {
        Self {
            id: String::new(),
            url: String::new(),
            source: AccelNodeSource::BuiltIn,
            enabled: true,
        }
    }
}

impl AccelNode {
    pub fn host(&self) -> &str {
        let rest = self
            .url
            .strip_prefix("https://")
            .or_else(|| self.url.strip_prefix("http://"))
            .unwrap_or(&self.url);
        rest.split('/').next().unwrap_or(rest)
    }
}

pub fn default_built_in_accel_nodes() -> Vec<AccelNode> {
    BUILT_IN_ACCEL_URLS
        .iter()
        .enumerate()
        .map(|(idx, &url)| AccelNode {
            id: format!("builtin_{}", idx + 1),
            url: url.to_string(),
            source: AccelNodeSource::BuiltIn,
            enabled: true,
        })
        .collect()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct GitHubAccelPrefs {
    pub enabled: bool,
    pub routing: GitHubAccelRouting,
    #[serde(default = "default_true")]
    pub fallback_to_direct: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub fixed_node: String,
    #[serde(default = "default_built_in_revision")]
    pub built_in_revision: u32,
    #[serde(default = "default_built_in_accel_nodes")]
    pub nodes: Vec<AccelNode>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub subscription_url: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub download_dir: String,
}

impl Default for GitHubAccelPrefs {
    fn default() -> Self {
        Self {
            enabled: false,
            routing: GitHubAccelRouting::Auto,
            fallback_to_direct: true,
            fixed_node: String::new(),
            built_in_revision: CURRENT_BUILTIN_ACCEL_REVISION,
            nodes: default_built_in_accel_nodes(),
            subscription_url: String::new(),
            download_dir: String::new(),
        }
    }
}

impl GitHubAccelPrefs {
    /// Returns true if built-in nodes match factory defaults.
    pub fn is_built_in_at_default(&self) -> bool {
        let defaults = default_built_in_accel_nodes();
        let built_in_count = self
            .nodes
            .iter()
            .filter(|n| n.source == AccelNodeSource::BuiltIn)
            .count();
        if built_in_count != defaults.len() {
            return false;
        }
        defaults.iter().all(|def| {
            self.nodes.iter().any(|cur| {
                cur.id == def.id
                    && cur.url == def.url
                    && cur.enabled == def.enabled
                    && cur.source == AccelNodeSource::BuiltIn
            })
        })
    }

    /// Migrates older built-in node revisions while preserving user custom/subscription
    /// nodes and per-domain enabled flags.
    pub fn with_migrated_built_in_nodes(mut self) -> Self {
        if self.nodes.is_empty() {
            self.nodes = default_built_in_accel_nodes();
            self.built_in_revision = CURRENT_BUILTIN_ACCEL_REVISION;
            return self;
        }
        if self.built_in_revision >= CURRENT_BUILTIN_ACCEL_REVISION {
            return self;
        }
        let old_enabled: BTreeMap<String, bool> = self
            .nodes
            .iter()
            .filter(|n| n.source == AccelNodeSource::BuiltIn)
            .map(|n| (n.url.clone(), n.enabled))
            .collect();
        let old_fixed_url = self
            .nodes
            .iter()
            .find(|n| n.id == self.fixed_node)
            .map(|n| n.url.clone());
        let non_built_in: Vec<AccelNode> = self
            .nodes
            .iter()
            .filter(|n| n.source != AccelNodeSource::BuiltIn)
            .cloned()
            .collect();
        let fresh_built_in: Vec<AccelNode> = default_built_in_accel_nodes()
            .into_iter()
            .map(|mut def| {
                let legacy_url = def.url.replace(".gh-proxy.org/", ".gh-proxy.com/");
                let enabled = old_enabled
                    .get(&def.url)
                    .or_else(|| old_enabled.get(&legacy_url))
                    .copied()
                    .unwrap_or(true);
                def.enabled = enabled;
                def
            })
            .collect();
        let built_in_urls: HashSet<&str> = fresh_built_in.iter().map(|n| n.url.as_str()).collect();
        let mut next_nodes: Vec<AccelNode> = non_built_in
            .into_iter()
            .filter(|n| !built_in_urls.contains(n.url.as_str()))
            .collect();
        next_nodes.extend(fresh_built_in);
        self.fixed_node = remap_fixed_node(&self.fixed_node, old_fixed_url.as_deref(), &next_nodes);
        self.nodes = next_nodes;
        self.built_in_revision = CURRENT_BUILTIN_ACCEL_REVISION;
        self
    }

    /// Restores factory built-in nodes while preserving custom and subscription nodes.
    pub fn with_restored_built_in_nodes(mut self) -> Self {
        let old_fixed_url = self
            .nodes
            .iter()
            .find(|n| n.id == self.fixed_node)
            .map(|n| n.url.clone());
        let non_built_in: Vec<AccelNode> = self
            .nodes
            .iter()
            .filter(|n| n.source != AccelNodeSource::BuiltIn)
            .cloned()
            .collect();
        let restored = default_built_in_accel_nodes();
        let built_in_urls: HashSet<&str> = restored.iter().map(|n| n.url.as_str()).collect();
        let mut next_nodes: Vec<AccelNode> = non_built_in
            .into_iter()
            .filter(|n| !built_in_urls.contains(n.url.as_str()))
            .collect();
        next_nodes.extend(restored);
        self.fixed_node = remap_fixed_node(&self.fixed_node, old_fixed_url.as_deref(), &next_nodes);
        self.nodes = next_nodes;
        self.built_in_revision = CURRENT_BUILTIN_ACCEL_REVISION;
        self
    }
}

fn remap_fixed_node(current_id: &str, old_url: Option<&str>, next_nodes: &[AccelNode]) -> String {
    if current_id.is_empty() {
        return String::new();
    }
    if let Some(u) = old_url {
        let upgraded = u.replace(".gh-proxy.com/", ".gh-proxy.org/");
        if let Some(found) = next_nodes.iter().find(|n| n.url == u || n.url == upgraded) {
            return found.id.clone();
        }
    }
    next_nodes
        .iter()
        .find(|n| n.enabled)
        .or_else(|| next_nodes.first())
        .map(|n| n.id.clone())
        .unwrap_or_default()
}

/// Validates and normalizes an acceleration mirror prefix URL:
/// - Must be `https://` with a valid public hostname (no localhost / loopback / `.local`)
/// - Rejects credentials (`@`), query (`?`), and fragment (`#`)
/// - Always ends with `/`
pub fn normalize_accel_node_url(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.len() <= 8
        || !trimmed
            .get(..8)
            .is_some_and(|p| p.eq_ignore_ascii_case("https://"))
    {
        return None;
    }
    let rest = &trimmed[8..];
    if rest.contains('?')
        || rest.contains('#')
        || rest.contains('@')
        || rest.chars().any(char::is_whitespace)
    {
        return None;
    }
    let (authority, path_raw) = match rest.find('/') {
        Some(idx) => (&rest[..idx], &rest[idx..]),
        None => (rest, "/"),
    };
    if authority.is_empty() {
        return None;
    }
    let (host_raw, port_opt) = match authority.rsplit_once(':') {
        Some((h, p)) if !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()) => {
            let port: u16 = p.parse().ok()?;
            if port == 0 {
                return None;
            }
            (h, Some(port))
        }
        _ => (authority, None),
    };
    let host = host_raw.to_ascii_lowercase();
    if host.is_empty()
        || !host.contains('.')
        || host == "localhost"
        || host.ends_with(".local")
        || host == "127.0.0.1"
        || host.starts_with("127.")
        || host.starts_with("10.")
        || host.starts_with("192.168.")
        || host.contains('[')
        || host.contains(']')
        || !host
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'.')
    {
        return None;
    }
    let port_part = match port_opt {
        Some(p) if p != 443 => format!(":{p}"),
        _ => String::new(),
    };
    let norm_path = if path_raw.is_empty() || path_raw == "/" {
        "/".to_string()
    } else if path_raw.ends_with('/') {
        path_raw.to_string()
    } else {
        format!("{path_raw}/")
    };
    Some(format!("https://{host}{port_part}{norm_path}"))
}

/// Parses bulk mirror inputs (JSON array/object with `nodes`/`lines`/`mirrors`/`urls`/`proxies`/`data`
/// or plain text separated by newlines, commas, or semicolons).
/// Returns `(valid_normalized_urls, skipped_count)`.
pub fn parse_accel_node_inputs(raw_text: &str) -> (Vec<String>, usize) {
    let trimmed = raw_text.trim();
    if trimmed.is_empty() {
        return (Vec::new(), 0);
    }
    let candidates = if trimmed.starts_with('[') || trimmed.starts_with('{') {
        parse_accel_json_urls(trimmed).unwrap_or_else(|| split_plain_accel_lines(trimmed))
    } else {
        split_plain_accel_lines(trimmed)
    };
    let mut valid = Vec::new();
    let mut seen = HashSet::new();
    let mut skipped = 0usize;
    for item in candidates {
        match normalize_accel_node_url(&item) {
            Some(norm) if seen.insert(norm.clone()) => valid.push(norm),
            _ => skipped += 1,
        }
    }
    (valid, skipped)
}

fn split_plain_accel_lines(text: &str) -> Vec<String> {
    text.split(['\n', '\r', ',', ';'])
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.starts_with('#'))
        .map(ToString::to_string)
        .collect()
}

pub fn parse_accel_json_urls(json_text: &str) -> Option<Vec<String>> {
    let val: serde_json::Value = serde_json::from_str(json_text.trim()).ok()?;
    match val {
        serde_json::Value::Array(arr) => Some(extract_urls_from_json_array(&arr)),
        serde_json::Value::Object(map) => {
            for key in ["nodes", "lines", "mirrors", "urls", "proxies", "data"] {
                if let Some(serde_json::Value::Array(arr)) = map.get(key) {
                    return Some(extract_urls_from_json_array(arr));
                }
            }
            None
        }
        _ => None,
    }
}

fn extract_urls_from_json_array(arr: &[serde_json::Value]) -> Vec<String> {
    let mut out = Vec::new();
    for item in arr {
        match item {
            serde_json::Value::String(s) => out.push(s.clone()),
            serde_json::Value::Object(obj) => {
                let url = obj
                    .get("url")
                    .or_else(|| obj.get("prefix"))
                    .or_else(|| obj.get("baseUrl"))
                    .and_then(|v| v.as_str())
                    .map(ToString::to_string)
                    .or_else(|| {
                        obj.get("host").and_then(|v| v.as_str()).map(|h| {
                            if h.get(..8)
                                .is_some_and(|p| p.eq_ignore_ascii_case("https://"))
                            {
                                h.to_string()
                            } else {
                                format!("https://{h}/")
                            }
                        })
                    });
                if let Some(u) = url
                    && !u.trim().is_empty()
                {
                    out.push(u);
                }
            }
            _ => {}
        }
    }
    out
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MonitorSyncFrequency {
    Manual,
    Every1Hour,
    Every3Hours,
    #[default]
    Every6Hours,
    Every12Hours,
    Daily,
}

impl MonitorSyncFrequency {
    pub const fn hours(self) -> u64 {
        match self {
            Self::Manual => 0,
            Self::Every1Hour => 1,
            Self::Every3Hours => 3,
            Self::Every6Hours => 6,
            Self::Every12Hours => 12,
            Self::Daily => 24,
        }
    }
}

// ============================================================================
// Tracked project & remote snapshot models (1:1 semantics with CandyTick)
// ============================================================================

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TargetKind {
    #[default]
    Exe,
    Directory,
    WatchOnly,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VersionSource {
    #[default]
    None,
    PeVersion,
    PluginJson,
    PackageJson,
    GitHead,
    ManifestJson,
    CargoToml,
    PyprojectToml,
    Manual,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TrackedRepo {
    /// Stable local key (`"gh:<github_id>"` once synced, or provisional `"local:<ts>-<slug>"`).
    pub id: String,
    /// GitHub numeric repository ID (`None` until first successful API fetch).
    /// Survives repository renames and owner transfers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub github_id: Option<u64>,
    pub owner: String,
    pub repo: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note_name: Option<String>,
    /// When true, `note_name` was auto-derived from the local binary/plugin and
    /// may refresh automatically. Manual user edits set `auto_note = false`.
    pub auto_note: bool,
    pub target_kind: TargetKind,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub local_path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub manual_version: Option<String>,
    #[serde(default = "default_true")]
    pub include_prerelease: bool,
    #[serde(default = "default_true")]
    pub track_commits_fallback: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pinned_at: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preferred_asset_pattern: Option<String>,
    pub added_at: u64,
    // Local detection cache (refreshed on page open with zero network requests)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detected_version: Option<String>,
    pub detected_source: VersionSource,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detected_commit: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detected_branch: Option<String>,
}

impl Default for TrackedRepo {
    fn default() -> Self {
        Self {
            id: String::new(),
            github_id: None,
            owner: String::new(),
            repo: String::new(),
            note_name: None,
            auto_note: false,
            target_kind: TargetKind::Exe,
            local_path: String::new(),
            manual_version: None,
            include_prerelease: true,
            track_commits_fallback: true,
            branch: None,
            pinned_at: None,
            preferred_asset_pattern: None,
            added_at: 0,
            detected_version: None,
            detected_source: VersionSource::None,
            detected_commit: None,
            detected_branch: None,
        }
    }
}

impl TrackedRepo {
    pub fn display_name(&self) -> &str {
        self.note_name
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(&self.repo)
    }

    pub fn slug(&self) -> String {
        format!("{}/{}", self.owner, self.repo)
    }

    /// Effective local version: manual override takes precedence over detected version.
    pub fn effective_local_version(&self) -> Option<&str> {
        if let Some(m) = self
            .manual_version
            .as_deref()
            .filter(|s| !s.trim().is_empty())
        {
            return Some(m.trim());
        }
        self.detected_version
            .as_deref()
            .filter(|s| !s.trim().is_empty())
    }

    pub fn effective_version_source(&self) -> VersionSource {
        if self
            .manual_version
            .as_deref()
            .is_some_and(|s| !s.trim().is_empty())
        {
            VersionSource::Manual
        } else {
            self.detected_source
        }
    }

    pub fn is_git_target(&self) -> bool {
        self.target_kind == TargetKind::Directory
            && (self.detected_commit.is_some() || self.detected_source == VersionSource::GitHead)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ReleaseAsset {
    pub name: String,
    pub download_url: String,
    pub size: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub updated_at: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CommitRecord {
    pub sha: String,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub author: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub date: Option<String>,
}

impl CommitRecord {
    pub fn short_sha(&self) -> &str {
        match self.sha.char_indices().nth(7) {
            Some((idx, _)) => &self.sha[..idx],
            None => &self.sha,
        }
    }

    pub fn subject(&self) -> &str {
        self.message.lines().next().unwrap_or("").trim()
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ReleaseRecord {
    pub tag_name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub published_at: Option<String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub body: String,
    pub prerelease: bool,
    pub draft: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub html_url: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub assets: Vec<ReleaseAsset>,
}

impl ReleaseRecord {
    pub fn assets_updated_at(&self) -> Option<&str> {
        self.assets
            .iter()
            .filter_map(|a| a.updated_at.as_deref())
            .max_by_key(|ts| parse_iso8601_unix(ts).unwrap_or(i64::MIN))
    }

    pub fn is_rolling_tag(&self) -> bool {
        version_compare::is_rolling_tag(&self.tag_name, self.prerelease)
    }

    /// True if any asset was uploaded/overwritten more than 6 hours after `published_at`.
    pub fn has_updated_assets(&self) -> bool {
        let Some(updated) = self.assets_updated_at().and_then(parse_iso8601_unix) else {
            return false;
        };
        match self.published_at.as_deref().and_then(parse_iso8601_unix) {
            None => true,
            Some(pub_ts) => updated > pub_ts + ROLLING_ASSET_LIFT_SECS,
        }
    }

    /// Effective timestamp for sorting parallel release lines and rolling tags.
    pub fn effective_time_unix(&self) -> Option<i64> {
        if self.is_rolling_tag() && self.has_updated_assets() {
            self.assets_updated_at().and_then(parse_iso8601_unix)
        } else {
            self.published_at.as_deref().and_then(parse_iso8601_unix)
        }
    }

    pub fn effective_time_str(&self) -> Option<&str> {
        if self.is_rolling_tag() && self.has_updated_assets() {
            self.assets_updated_at()
        } else {
            self.published_at.as_deref()
        }
    }

    /// For rolling tags, conservatively resolves a comparable version from title or asset names.
    pub fn resolved_version(&self) -> Option<String> {
        let names: Vec<String> = self.assets.iter().map(|a| a.name.clone()).collect();
        version_compare::resolve_comparable_version(&self.tag_name, self.name.as_deref(), &names)
    }

    pub fn comparable_version(&self) -> String {
        self.resolved_version()
            .unwrap_or_else(|| self.tag_name.clone())
    }
}

/// Cached GitHub Compare API ruling for same-baseline different commit hashes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommitVersionOrder {
    pub remote: String,
    pub local: String,
    pub order: Option<i32>,
}

/// Per-repo unread / recently-viewed memory (cap 128) for notification deduplication.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct RepoActivity {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unread_release_tags: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unread_commit_shas: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub recently_viewed_releases: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub recently_viewed_commits: Vec<String>,
}

impl RepoActivity {
    pub fn discover_release(&mut self, tag: &str) {
        if !self.unread_release_tags.iter().any(|t| t == tag)
            && !self.recently_viewed_releases.iter().any(|t| t == tag)
        {
            self.unread_release_tags.push(tag.to_string());
        }
    }

    pub fn mark_release_viewed(&mut self, tag: &str) {
        self.unread_release_tags.retain(|t| t != tag);
        if !self.recently_viewed_releases.iter().any(|t| t == tag) {
            self.recently_viewed_releases.push(tag.to_string());
            if self.recently_viewed_releases.len() > RECENTLY_VIEWED_CAP {
                let excess = self.recently_viewed_releases.len() - RECENTLY_VIEWED_CAP;
                self.recently_viewed_releases.drain(..excess);
            }
        }
    }

    pub fn mark_commit_viewed(&mut self, sha: &str) {
        self.unread_commit_shas.retain(|s| s != sha);
        if !self.recently_viewed_commits.iter().any(|s| s == sha) {
            self.recently_viewed_commits.push(sha.to_string());
            if self.recently_viewed_commits.len() > RECENTLY_VIEWED_CAP {
                let excess = self.recently_viewed_commits.len() - RECENTLY_VIEWED_CAP;
                self.recently_viewed_commits.drain(..excess);
            }
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct RepoSnapshot {
    pub stars: u64,
    pub archived: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_branch: Option<String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub html_url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub etag: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub release_page_etag: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commits_etag: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_sync_at: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub latest_release: Option<ReleaseRecord>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub recent_commits: Vec<CommitRecord>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_commit_sha: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_commit_date: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commit_version_order: Option<CommitVersionOrder>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notified_tag: Option<String>,
    pub activity: RepoActivity,
}

impl RepoSnapshot {
    pub fn compare_with_installed(&self, remote: &str, local: Option<&str>) -> Option<i32> {
        let local = local?;
        if let Some(cmp) = version_compare::compare_installed(remote, local) {
            return Some(cmp);
        }
        if let Some(cached) = &self.commit_version_order
            && cached.remote == remote
            && cached.local == local
        {
            return cached.order;
        }
        None
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct RepoMonitorStore {
    #[serde(default = "default_store_version")]
    pub version: u32,
    #[serde(default)]
    pub repos: Vec<TrackedRepo>,
    #[serde(default)]
    pub snapshots: BTreeMap<String, RepoSnapshot>,
}

impl Default for RepoMonitorStore {
    fn default() -> Self {
        Self {
            version: STORE_SCHEMA_VERSION,
            repos: Vec::new(),
            snapshots: BTreeMap::new(),
        }
    }
}

impl RepoMonitorStore {
    /// Counts tracked repositories that currently have a newer release or commit available.
    pub fn updatable_count(&self) -> usize {
        self.repos
            .iter()
            .filter(|r| compute_status(r, self.snapshots.get(&r.id)).is_updatable())
            .count()
    }
}

// ============================================================================
// Status evaluation
// ============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MonitorStatus {
    UpdateAvailable,
    NewCommits,
    UpToDate,
    WatchOnly,
    Uncomparable,
    CheckFailed,
    Unchecked,
}

impl MonitorStatus {
    pub const fn is_updatable(self) -> bool {
        matches!(self, Self::UpdateAvailable | Self::NewCommits)
    }

    pub const fn is_error(self) -> bool {
        matches!(self, Self::CheckFailed | Self::Uncomparable)
    }
}

/// Display group used in the Project Updates "All" view.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MonitorGroup {
    Pinned,
    Updates,
    Attention,
    Others,
}

fn update_timestamp_unix(snap: Option<&RepoSnapshot>) -> Option<i64> {
    let snap = snap?;
    snap.latest_release
        .as_ref()
        .and_then(ReleaseRecord::effective_time_unix)
        .or_else(|| {
            snap.last_commit_date
                .as_deref()
                .and_then(parse_iso8601_unix)
        })
}

/// Partitions `indices` into display groups and sorts each group according to
/// CandyKit's v4 Project Updates rules:
/// 1. `Pinned` — all pinned repos (newest pin first, tie-break by `name_cmp`)
/// 2. `Updates` — `UpdateAvailable` / `NewCommits` (newest release/commit time first,
///    missing timestamps last, tie-break by `name_cmp`)
/// 3. `Attention` — `CheckFailed` before `Uncomparable`, each sorted by `name_cmp`
/// 4. `Others` — `Unchecked` first, then `UpToDate` / `WatchOnly`, sorted by `name_cmp`
///
/// Empty groups are omitted from the returned vector.
pub fn group_and_sort(
    repos: &[TrackedRepo],
    snapshots: &BTreeMap<String, RepoSnapshot>,
    indices: &[usize],
    name_cmp: &dyn Fn(&str, &str) -> std::cmp::Ordering,
) -> Vec<(MonitorGroup, Vec<usize>)> {
    let mut pinned = Vec::new();
    let mut updates = Vec::new();
    let mut attention = Vec::new();
    let mut others = Vec::new();

    for &idx in indices {
        let Some(repo) = repos.get(idx) else {
            continue;
        };
        if repo.pinned_at.is_some() {
            pinned.push(idx);
            continue;
        }
        let st = compute_status(repo, snapshots.get(&repo.id));
        if st.is_updatable() {
            updates.push(idx);
        } else if st.is_error() {
            attention.push(idx);
        } else {
            others.push(idx);
        }
    }

    pinned.sort_by(|&a, &b| {
        let ra = &repos[a];
        let rb = &repos[b];
        rb.pinned_at
            .unwrap_or(0)
            .cmp(&ra.pinned_at.unwrap_or(0))
            .then_with(|| name_cmp(ra.display_name(), rb.display_name()))
    });

    updates.sort_by(|&a, &b| {
        let ra = &repos[a];
        let rb = &repos[b];
        let ta = update_timestamp_unix(snapshots.get(&ra.id));
        let tb = update_timestamp_unix(snapshots.get(&rb.id));
        match (ta, tb) {
            (Some(a_ts), Some(b_ts)) => b_ts.cmp(&a_ts),
            (Some(_), None) => std::cmp::Ordering::Less,
            (None, Some(_)) => std::cmp::Ordering::Greater,
            (None, None) => std::cmp::Ordering::Equal,
        }
        .then_with(|| name_cmp(ra.display_name(), rb.display_name()))
    });

    attention.sort_by(|&a, &b| {
        let ra = &repos[a];
        let rb = &repos[b];
        let rank = |r: &TrackedRepo| match compute_status(r, snapshots.get(&r.id)) {
            MonitorStatus::CheckFailed => 0u8,
            MonitorStatus::Uncomparable => 1u8,
            _ => 2u8,
        };
        rank(ra)
            .cmp(&rank(rb))
            .then_with(|| name_cmp(ra.display_name(), rb.display_name()))
    });

    others.sort_by(|&a, &b| {
        let ra = &repos[a];
        let rb = &repos[b];
        let rank = |r: &TrackedRepo| match compute_status(r, snapshots.get(&r.id)) {
            MonitorStatus::Unchecked => 0u8,
            _ => 1u8,
        };
        rank(ra)
            .cmp(&rank(rb))
            .then_with(|| name_cmp(ra.display_name(), rb.display_name()))
    });

    let mut out = Vec::with_capacity(4);
    for (group, list) in [
        (MonitorGroup::Pinned, pinned),
        (MonitorGroup::Updates, updates),
        (MonitorGroup::Attention, attention),
        (MonitorGroup::Others, others),
    ] {
        if !list.is_empty() {
            out.push((group, list));
        }
    }
    out
}

/// Evaluates the display status of a tracked repository given its latest snapshot.
pub fn compute_status(repo: &TrackedRepo, snap: Option<&RepoSnapshot>) -> MonitorStatus {
    let Some(snap) = snap else {
        return MonitorStatus::Unchecked;
    };
    if snap.last_error.is_some() {
        return MonitorStatus::CheckFailed;
    }
    if snap.last_sync_at.is_none() {
        return MonitorStatus::Unchecked;
    }

    if repo.target_kind == TargetKind::WatchOnly {
        return MonitorStatus::WatchOnly;
    }

    if let Some(rel) = &snap.latest_release {
        let remote_ver = rel.comparable_version();
        let Some(raw_local) = repo.effective_local_version() else {
            return MonitorStatus::Uncomparable;
        };
        let local_ver = version_compare::clean_installed_name(
            raw_local,
            &repo.repo,
            if repo.auto_note {
                repo.note_name.as_deref()
            } else {
                None
            },
        );
        return match snap.compare_with_installed(&remote_ver, Some(local_ver)) {
            Some(c) if c > 0 => MonitorStatus::UpdateAvailable,
            Some(_) => MonitorStatus::UpToDate,
            None => MonitorStatus::Uncomparable,
        };
    }

    // No release found: if local is a Git repo and commit tracking is enabled, compare HEAD SHA.
    if repo.track_commits_fallback
        && let (Some(local_sha), Some(remote_sha)) = (
            repo.detected_commit.as_deref(),
            snap.last_commit_sha.as_deref(),
        )
    {
        let local_l = local_sha.to_ascii_lowercase();
        let remote_l = remote_sha.to_ascii_lowercase();
        if local_l == remote_l || remote_l.starts_with(&local_l) || local_l.starts_with(&remote_l) {
            return MonitorStatus::UpToDate;
        }
        return MonitorStatus::NewCommits;
    }

    if repo.effective_local_version().is_some() {
        MonitorStatus::UpToDate
    } else {
        MonitorStatus::WatchOnly
    }
}

/// Selects the latest applicable release from a GitHub `/releases` page:
/// filters out drafts, empty tags, and (when `!include_prerelease`) prereleases,
/// then re-sorts by `effective_time_unix` descending so parallel release lines
/// don't get hidden behind an older prerelease.
pub fn pick_latest_release(
    releases: &[ReleaseRecord],
    include_prerelease: bool,
) -> Option<ReleaseRecord> {
    let mut candidates: Vec<&ReleaseRecord> = releases
        .iter()
        .filter(|r| !r.draft && !r.tag_name.trim().is_empty())
        .filter(|r| include_prerelease || !r.prerelease)
        .collect();

    if candidates.is_empty() {
        return None;
    }

    candidates.sort_by(|a, b| {
        let ta = a.effective_time_unix().unwrap_or(i64::MIN);
        let tb = b.effective_time_unix().unwrap_or(i64::MIN);
        tb.cmp(&ta)
    });

    Some(candidates[0].clone())
}

/// Sorts release assets to prioritize Windows installers/portables, matching
/// the user's remembered `preferred_asset_pattern` first and current arch second.
pub fn sort_windows_assets<'a>(
    assets: &'a [ReleaseAsset],
    preferred_pattern: Option<&str>,
    is_x64: bool,
) -> Vec<&'a ReleaseAsset> {
    let mut scored: Vec<(i32, usize, &'a ReleaseAsset)> = assets
        .iter()
        .enumerate()
        .map(|(idx, a)| {
            let lower = a.name.to_ascii_lowercase();
            let mut score = 0i32;

            // Skip obvious non-Windows platforms
            let non_win = lower.contains("linux")
                || lower.contains("darwin")
                || lower.contains("macos")
                || lower.contains("osx")
                || lower.ends_with(".dmg")
                || lower.ends_with(".pkg")
                || lower.ends_with(".deb")
                || lower.ends_with(".rpm")
                || lower.ends_with(".appimage")
                || lower.ends_with(".apk")
                || lower.ends_with(".sha256")
                || lower.ends_with(".sig")
                || lower.ends_with(".asc")
                || lower.ends_with(".blockmap");
            if non_win {
                score -= 100;
            }

            // Windows format bonus
            if lower.ends_with(".exe")
                || lower.ends_with(".msi")
                || lower.ends_with(".msix")
                || lower.ends_with(".zip")
                || lower.ends_with(".7z")
            {
                score += 20;
            }
            if lower.contains("win") || lower.contains("windows") {
                score += 15;
            }

            // Architecture match
            if is_x64 {
                if lower.contains("x64")
                    || lower.contains("x86_64")
                    || lower.contains("amd64")
                    || lower.contains("win64")
                {
                    score += 25;
                } else if lower.contains("arm64") || lower.contains("aarch64") {
                    score -= 15;
                } else if lower.contains("x86") || lower.contains("i686") || lower.contains("win32")
                {
                    score += 5;
                }
            } else if lower.contains("x86") || lower.contains("i686") || lower.contains("win32") {
                score += 25;
            }

            // Remembered user preference gets highest priority
            if let Some(pat) = preferred_pattern
                && !pat.is_empty()
                && lower.contains(&pat.to_ascii_lowercase())
            {
                score += 60;
            }

            (score, idx, a)
        })
        .collect();

    scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    scored.into_iter().map(|(_, _, a)| a).collect()
}

// ============================================================================
// GitHub URL & bulk import parsing
// ============================================================================

/// Parses a GitHub repository reference into `(owner, repo)`.
/// Supports:
/// - `owner/repo`
/// - `https://github.com/owner/repo`
/// - `https://github.com/owner/repo.git`
/// - `https://github.com/owner/repo/releases/latest`
/// - `git@github.com:owner/repo.git`
/// - `git+https://github.com/owner/repo.git`
pub fn parse_github_repo_slug(input: &str) -> Option<(String, String)> {
    let mut s = input.trim();
    if s.is_empty() {
        return None;
    }
    if let Some(rest) = s.strip_prefix("git+") {
        s = rest;
    }
    if let Some(rest) = s.strip_prefix("git@github.com:") {
        s = rest;
    } else if let Some(rest) = s.strip_prefix("ssh://git@github.com/") {
        s = rest;
    } else if let Some(idx) = s.to_ascii_lowercase().find("github.com/") {
        s = &s[idx + "github.com/".len()..];
    } else if s.contains("://") {
        // Non-GitHub URL
        return None;
    }

    let s = s.trim_start_matches('/');
    let mut parts = s.split('/');
    let owner = parts.next()?.trim();
    let repo_raw = parts.next()?.trim();
    let repo = repo_raw
        .split(['?', '#'])
        .next()
        .unwrap_or(repo_raw)
        .strip_suffix(".git")
        .unwrap_or(repo_raw);

    if is_valid_gh_segment(owner) && is_valid_gh_segment(repo) {
        Some((owner.to_string(), repo.to_string()))
    } else {
        None
    }
}

fn is_valid_gh_segment(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 100
        && s != "."
        && s != ".."
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}

/// Extracts deduplicated GitHub `(owner, repo)` pairs from plain text lines or
/// Obtainium JSON exports.
pub fn parse_bulk_github_urls(text: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();

    // Try JSON (Obtainium export `{ "apps": [ { "url": "..." } ] }` or string array)
    if let Ok(val) = serde_json::from_str::<serde_json::Value>(text.trim()) {
        let mut stack = vec![&val];
        while let Some(v) = stack.pop() {
            match v {
                serde_json::Value::String(s) => {
                    if let Some((o, r)) = parse_github_repo_slug(s) {
                        let key = format!("{}/{}", o.to_ascii_lowercase(), r.to_ascii_lowercase());
                        if seen.insert(key) {
                            out.push((o, r));
                        }
                    }
                }
                serde_json::Value::Array(arr) => {
                    for item in arr {
                        stack.push(item);
                    }
                }
                serde_json::Value::Object(map) => {
                    for (_, item) in map {
                        stack.push(item);
                    }
                }
                _ => {}
            }
        }
        if !out.is_empty() {
            return out;
        }
    }

    for token in text.split(|c: char| c.is_whitespace() || c == ',' || c == ';') {
        let cleaned = token.trim_matches(|c: char| matches!(c, '"' | '\'' | '<' | '>' | '(' | ')'));
        if let Some((o, r)) = parse_github_repo_slug(cleaned) {
            let key = format!("{}/{}", o.to_ascii_lowercase(), r.to_ascii_lowercase());
            if seen.insert(key) {
                out.push((o, r));
            }
        }
    }
    out
}

// ============================================================================
// Lightweight ISO-8601 UTC timestamp parser (zero external crate deps)
// ============================================================================

/// Parses an RFC 3339 / ISO-8601 timestamp (e.g. `2026-12-19T08:30:00Z`) to
/// Unix epoch seconds.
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
    let month: u32 = s[5..7].parse().ok()?;
    let day: u32 = s[8..10].parse().ok()?;
    let hour: i64 = s[11..13].parse().ok()?;
    let min: i64 = s[14..16].parse().ok()?;
    let sec: i64 = s[17..19].parse().ok()?;

    if !(1..=12).contains(&month) || !(1..=31).contains(&day) || hour > 23 || min > 59 || sec > 59 {
        return None;
    }
    let days = days_from_civil(year, month, day);
    Some(days * 86_400 + hour * 3600 + min * 60 + sec)
}

/// Howard Hinnant's civil-from-days inverse (days since 1970-01-01).
fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = (y - era * 400) as u64;
    let m = month as u64;
    let d = day as u64;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + (doe as i64) - 719_468
}

// ============================================================================
// Atomic JSON persistence (`repo_monitor.json`)
// ============================================================================

pub fn load_monitor_store(path: &Path) -> Result<RepoMonitorStore, CoreError> {
    let raw = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            return Ok(RepoMonitorStore::default());
        }
        Err(source) => {
            return Err(CoreError::Io {
                path: path.to_path_buf(),
                source,
            });
        }
    };
    serde_json::from_str(raw.trim_start_matches('\u{feff}')).map_err(|err| CoreError::ParseConfig {
        path: path.to_path_buf(),
        detail: err.to_string(),
    })
}

pub fn save_monitor_store(path: &Path, store: &RepoMonitorStore) -> Result<(), CoreError> {
    let content = serde_json::to_string_pretty(store)
        .map_err(|e| CoreError::SerializeConfig(e.to_string()))?;
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent).map_err(|source| CoreError::Io {
            path: parent.to_path_buf(),
            source,
        })?;
    }
    let tmp_name = format!(".repo_monitor-{}.tmp", std::process::id());
    let tmp_path = path.with_file_name(tmp_name);
    {
        let mut file = std::fs::File::create(&tmp_path).map_err(|source| CoreError::Io {
            path: tmp_path.clone(),
            source,
        })?;
        file.write_all(content.as_bytes())
            .map_err(|source| CoreError::Io {
                path: tmp_path.clone(),
                source,
            })?;
        file.sync_all().map_err(|source| CoreError::Io {
            path: tmp_path.clone(),
            source,
        })?;
    }
    if let Err(err) = std::fs::rename(&tmp_path, path) {
        if path.exists() {
            let _ = std::fs::remove_file(path);
            std::fs::rename(&tmp_path, path).map_err(|source| CoreError::Io {
                path: path.to_path_buf(),
                source,
            })?;
        } else {
            let _ = std::fs::remove_file(&tmp_path);
            return Err(CoreError::Io {
                path: path.to_path_buf(),
                source: err,
            });
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn non_ascii_urls_never_panic_on_byte_slicing() {
        // Byte offset 8 lands inside a multi-byte char for these inputs.
        for raw in [
            "中文中文中文",
            "https：//镜像.example/",
            "ab中文cdefgh",
            "ééééé",
        ] {
            assert_eq!(normalize_accel_node_url(raw), None);
        }
        let json: Vec<serde_json::Value> =
            serde_json::from_str(r#"[{"host": "中文中文中文"}, {"host": "mirror.example"}]"#)
                .unwrap();
        let urls = extract_urls_from_json_array(&json);
        assert_eq!(urls.len(), 2);
        assert!(urls.iter().all(|u| u.starts_with("https://")));
    }

    #[test]
    fn short_sha_is_char_boundary_safe() {
        let mut c = CommitRecord {
            sha: "0123456789abcdef".into(),
            ..Default::default()
        };
        assert_eq!(c.short_sha(), "0123456");
        c.sha = "中文中文中文中文".into();
        assert_eq!(c.short_sha(), "中文中文中文中");
        c.sha = "abc".into();
        assert_eq!(c.short_sha(), "abc");
    }

    fn mk_repo(
        id: &str,
        name: &str,
        local_ver: Option<&str>,
        pinned_at: Option<u64>,
    ) -> TrackedRepo {
        TrackedRepo {
            id: id.into(),
            owner: "o".into(),
            repo: id.into(),
            note_name: Some(name.into()),
            target_kind: if local_ver.is_some() {
                TargetKind::Exe
            } else {
                TargetKind::WatchOnly
            },
            detected_version: local_ver.map(str::to_string),
            pinned_at,
            ..Default::default()
        }
    }

    fn mk_release_snap(tag: &str, published_at: Option<&str>) -> RepoSnapshot {
        RepoSnapshot {
            last_sync_at: Some(1_700_000_000),
            latest_release: Some(ReleaseRecord {
                tag_name: tag.into(),
                published_at: published_at.map(str::to_string),
                ..Default::default()
            }),
            ..Default::default()
        }
    }

    #[test]
    fn group_and_sort_orders_all_seven_statuses_and_pins() {
        let mut repos = vec![
            mk_repo("latest_b", "Beta", Some("1.0.0"), None),
            mk_repo("latest_a", "Alpha", Some("1.0.0"), None),
            mk_repo("watch", "Watcher", None, None),
            mk_repo("unchecked", "NewApp", Some("1.0.0"), None),
            mk_repo("uncomp", "Mystery", None, None),
            mk_repo("failed", "Broken", Some("1.0.0"), None),
            mk_repo("upd_old", "OldUpd", Some("1.0.0"), None),
            mk_repo("upd_new", "NewUpd", Some("1.0.0"), None),
            mk_repo("upd_notime", "NoTimeUpd", Some("1.0.0"), None),
            mk_repo("pin_early", "PinEarly", Some("1.0.0"), Some(100)),
            mk_repo("pin_late", "PinLate", Some("1.0.0"), Some(200)),
        ];
        // Make "uncomp" an Exe without a detected version so it evaluates as Uncomparable.
        repos[4].target_kind = TargetKind::Exe;

        let mut snaps = BTreeMap::new();
        snaps.insert(
            "latest_b".into(),
            mk_release_snap("v1.0.0", Some("2026-01-01T00:00:00Z")),
        );
        snaps.insert(
            "latest_a".into(),
            mk_release_snap("v1.0.0", Some("2026-01-01T00:00:00Z")),
        );
        snaps.insert(
            "watch".into(),
            mk_release_snap("v1.0.0", Some("2026-01-01T00:00:00Z")),
        );
        snaps.insert(
            "uncomp".into(),
            mk_release_snap("v2.0.0", Some("2026-01-01T00:00:00Z")),
        );
        snaps.insert(
            "failed".into(),
            RepoSnapshot {
                last_sync_at: Some(1_700_000_000),
                last_error: Some("timeout".into()),
                ..Default::default()
            },
        );
        snaps.insert(
            "upd_old".into(),
            mk_release_snap("v2.0.0", Some("2026-01-02T00:00:00Z")),
        );
        snaps.insert(
            "upd_new".into(),
            mk_release_snap("v2.0.0", Some("2026-05-01T00:00:00Z")),
        );
        snaps.insert("upd_notime".into(), mk_release_snap("v2.0.0", None));
        // Pinned repo with an update still stays in Pinned group.
        snaps.insert(
            "pin_early".into(),
            mk_release_snap("v9.0.0", Some("2026-12-01T00:00:00Z")),
        );
        snaps.insert(
            "pin_late".into(),
            mk_release_snap("v1.0.0", Some("2026-01-01T00:00:00Z")),
        );

        let all_idx: Vec<usize> = (0..repos.len()).collect();
        let groups = group_and_sort(&repos, &snaps, &all_idx, &|a, b| {
            a.to_ascii_lowercase().cmp(&b.to_ascii_lowercase())
        });

        let ids_by_group: Vec<(MonitorGroup, Vec<&str>)> = groups
            .into_iter()
            .map(|(g, list)| (g, list.into_iter().map(|i| repos[i].id.as_str()).collect()))
            .collect();

        assert_eq!(
            ids_by_group,
            vec![
                (MonitorGroup::Pinned, vec!["pin_late", "pin_early"]),
                (
                    MonitorGroup::Updates,
                    vec!["upd_new", "upd_old", "upd_notime"]
                ),
                (MonitorGroup::Attention, vec!["failed", "uncomp"]),
                (
                    MonitorGroup::Others,
                    vec!["unchecked", "latest_a", "latest_b", "watch"]
                ),
            ]
        );
    }

    #[test]
    fn group_and_sort_respects_injected_name_comparator() {
        let repos = vec![
            mk_repo("a", "v10", Some("1.0.0"), None),
            mk_repo("b", "v9", Some("1.0.0"), None),
        ];
        let mut snaps = BTreeMap::new();
        snaps.insert("a".into(), mk_release_snap("v1.0.0", None));
        snaps.insert("b".into(), mk_release_snap("v1.0.0", None));
        // Reverse-lex comparator proves caller comparator is invoked.
        let groups = group_and_sort(&repos, &snaps, &[0, 1], &|a, b| b.cmp(a));
        assert_eq!(groups, vec![(MonitorGroup::Others, vec![1, 0])]);
    }

    #[test]
    fn parses_various_github_slugs() {
        assert_eq!(
            parse_github_repo_slug("clash-verge-rev/clash-verge-rev"),
            Some(("clash-verge-rev".into(), "clash-verge-rev".into()))
        );
        assert_eq!(
            parse_github_repo_slug("https://github.com/JeffioZ/CandyKit.git"),
            Some(("JeffioZ".into(), "CandyKit".into()))
        );
        assert_eq!(
            parse_github_repo_slug("https://github.com/owner/repo/releases/tag/v1.0.0"),
            Some(("owner".into(), "repo".into()))
        );
        assert_eq!(
            parse_github_repo_slug("git@github.com:org/tool.git"),
            Some(("org".into(), "tool".into()))
        );
        assert_eq!(parse_github_repo_slug("https://gitlab.com/org/tool"), None);
    }

    #[test]
    fn compute_status_handles_release_and_git_commits() {
        let mut repo = TrackedRepo {
            id: "gh:1".into(),
            github_id: Some(1),
            owner: "a".into(),
            repo: "b".into(),
            target_kind: TargetKind::Exe,
            detected_version: Some("1.2.0.0".into()),
            ..Default::default()
        };
        let mut snap = RepoSnapshot {
            last_sync_at: Some(1000),
            latest_release: Some(ReleaseRecord {
                tag_name: "v1.2.0".into(),
                ..Default::default()
            }),
            ..Default::default()
        };
        assert_eq!(compute_status(&repo, Some(&snap)), MonitorStatus::UpToDate);

        snap.latest_release.as_mut().unwrap().tag_name = "v1.3.0".into();
        assert_eq!(
            compute_status(&repo, Some(&snap)),
            MonitorStatus::UpdateAvailable
        );

        // Git commit fallback when no release exists
        repo.target_kind = TargetKind::Directory;
        repo.detected_version = None;
        repo.detected_commit = Some("abcdef1234567".into());
        snap.latest_release = None;
        snap.last_commit_sha = Some("9999999abcdef".into());
        assert_eq!(
            compute_status(&repo, Some(&snap)),
            MonitorStatus::NewCommits
        );
    }

    #[test]
    fn rolling_tag_asset_time_lift_and_parallel_release_sorting() {
        let old_stable = ReleaseRecord {
            tag_name: "v1.0.0".into(),
            published_at: Some("2026-01-01T00:00:00Z".into()),
            ..Default::default()
        };
        let hotfix_stable = ReleaseRecord {
            tag_name: "v1.0.1".into(),
            published_at: Some("2026-01-10T00:00:00Z".into()),
            ..Default::default()
        };
        let picked = pick_latest_release(&[old_stable, hotfix_stable], false).unwrap();
        assert_eq!(picked.tag_name, "v1.0.1");

        let rolling = ReleaseRecord {
            tag_name: "nightly".into(),
            published_at: Some("2026-01-01T00:00:00Z".into()),
            prerelease: true,
            assets: vec![ReleaseAsset {
                name: "tool-2.0.0-x64.zip".into(),
                updated_at: Some("2026-01-05T12:00:00Z".into()),
                ..Default::default()
            }],
            ..Default::default()
        };
        assert!(rolling.is_rolling_tag());
        assert!(rolling.has_updated_assets());
        assert_eq!(rolling.effective_time_str(), Some("2026-01-05T12:00:00Z"));
        assert_eq!(rolling.comparable_version(), "2.0.0");
    }

    #[test]
    fn normalizes_and_parses_accel_nodes() {
        assert_eq!(
            normalize_accel_node_url("https://EdgeOne.GH-Proxy.org"),
            Some("https://edgeone.gh-proxy.org/".into())
        );
        assert_eq!(normalize_accel_node_url("http://gh-proxy.org/"), None);
        assert_eq!(normalize_accel_node_url("https://localhost/"), None);
        assert_eq!(normalize_accel_node_url("https://127.0.0.1/"), None);
        assert_eq!(
            normalize_accel_node_url("https://mirror.example.com/proxy?x=1"),
            None
        );

        let json =
            r#"{"nodes": [{"url": "https://tvv.tw"}, {"host": "gh.nxnow.top"}, "http://bad.com"]}"#;
        let (urls, skipped) = parse_accel_node_inputs(json);
        assert_eq!(urls, vec!["https://tvv.tw/", "https://gh.nxnow.top/"]);
        assert_eq!(skipped, 1);

        let prefs = GitHubAccelPrefs::default();
        assert_eq!(prefs.nodes.len(), 9);
        assert!(prefs.is_built_in_at_default());
    }
}
