//! Domain models, URL parsers, status evaluation, and atomic state store
//! for GitHub Open-Source Project Update Monitoring.

use std::collections::{BTreeMap, HashSet};
use std::path::Path;

use candypack::CandyPack;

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

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, CandyPack)]
#[pack(rename_all = "snake_case")]
pub enum GitHubAccelRouting {
    #[default]
    Auto,
    Fixed,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, CandyPack)]
#[pack(rename_all = "snake_case")]
pub enum AccelNodeSource {
    #[default]
    BuiltIn,
    Custom,
    Subscription,
}

#[derive(Debug, Clone, PartialEq, Eq, CandyPack)]
#[pack(default)]
pub struct AccelNode {
    pub id: String,
    pub url: String,
    pub source: AccelNodeSource,
    #[pack(default = "default_true")]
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

#[derive(Debug, Clone, PartialEq, Eq, CandyPack)]
#[pack(default)]
pub struct GitHubAccelPrefs {
    pub enabled: bool,
    pub routing: GitHubAccelRouting,
    #[pack(default = "default_true")]
    pub fallback_to_direct: bool,
    #[pack(default, skip_serializing_if = "String::is_empty")]
    pub fixed_node: String,
    #[pack(default = "default_built_in_revision")]
    pub built_in_revision: u32,
    #[pack(default = "default_built_in_accel_nodes")]
    pub nodes: Vec<AccelNode>,
    #[pack(default, skip_serializing_if = "String::is_empty")]
    pub subscription_url: String,
    #[pack(default, skip_serializing_if = "String::is_empty")]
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
    /// Returns true if built-in nodes match factory defaults (zero allocations).
    pub fn is_built_in_at_default(&self) -> bool {
        let built_in_count = self
            .nodes
            .iter()
            .filter(|n| n.source == AccelNodeSource::BuiltIn)
            .count();
        if built_in_count != BUILT_IN_ACCEL_URLS.len() {
            return false;
        }
        BUILT_IN_ACCEL_URLS.iter().enumerate().all(|(idx, &url)| {
            self.nodes.iter().any(|cur| {
                cur.source == AccelNodeSource::BuiltIn
                    && cur.enabled
                    && cur.url == url
                    && cur
                        .id
                        .strip_prefix("builtin_")
                        .and_then(|n| n.parse::<usize>().ok())
                        == Some(idx + 1)
            })
        })
    }

    fn rebuild_built_in_nodes(mut self, fresh_built_in: Vec<AccelNode>) -> Self {
        let old_fixed_url = self
            .nodes
            .iter()
            .find(|n| n.id == self.fixed_node)
            .map(|n| n.url.clone());
        let built_in_urls: HashSet<&str> = fresh_built_in.iter().map(|n| n.url.as_str()).collect();
        let mut next_nodes: Vec<AccelNode> = self
            .nodes
            .iter()
            .filter(|n| {
                n.source != AccelNodeSource::BuiltIn && !built_in_urls.contains(n.url.as_str())
            })
            .cloned()
            .collect();
        drop(built_in_urls);
        next_nodes.extend(fresh_built_in);
        self.fixed_node = remap_fixed_node(&self.fixed_node, old_fixed_url.as_deref(), &next_nodes);
        self.nodes = next_nodes;
        self.built_in_revision = CURRENT_BUILTIN_ACCEL_REVISION;
        self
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
        let fresh_built_in: Vec<AccelNode> = default_built_in_accel_nodes()
            .into_iter()
            .map(|mut def| {
                let legacy_url = def.url.replace(".gh-proxy.org/", ".gh-proxy.com/");
                def.enabled = old_enabled
                    .get(&def.url)
                    .or_else(|| old_enabled.get(&legacy_url))
                    .copied()
                    .unwrap_or(true);
                def
            })
            .collect();
        self.rebuild_built_in_nodes(fresh_built_in)
    }

    /// Restores factory built-in nodes while preserving custom and subscription nodes.
    pub fn with_restored_built_in_nodes(self) -> Self {
        self.rebuild_built_in_nodes(default_built_in_accel_nodes())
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

fn is_private_or_reserved_ipv4(host: &str) -> bool {
    let Ok(ip) = host.parse::<std::net::Ipv4Addr>() else {
        return false;
    };
    let [a, b, _, _] = ip.octets();
    ip.is_loopback()
        || ip.is_private()
        || ip.is_link_local()
        || ip.is_unspecified()
        || (a == 100 && (64..=127).contains(&b))
}

/// Validates and normalizes an acceleration mirror prefix URL:
/// - Must be `https://` with a valid public hostname (no localhost / loopback / private IP / `.local`)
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
        || host.starts_with('.')
        || host.ends_with('.')
        || host.contains("..")
        || host == "localhost"
        || host.ends_with(".local")
        || is_private_or_reserved_ipv4(&host)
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
    let val: candypack::Value = candypack::json::from_str(json_text.trim()).ok()?;
    match val {
        candypack::Value::Array(arr) => Some(extract_urls_from_json_array(&arr)),
        candypack::Value::Table(map) => {
            for key in ["nodes", "lines", "mirrors", "urls", "proxies", "data"] {
                if let Some(candypack::Value::Array(arr)) = map.get(key) {
                    return Some(extract_urls_from_json_array(arr));
                }
            }
            None
        }
        _ => None,
    }
}

fn extract_urls_from_json_array(arr: &[candypack::Value]) -> Vec<String> {
    let mut out = Vec::new();
    for item in arr {
        match item {
            candypack::Value::Str(s) => out.push(s.clone()),
            candypack::Value::Table(obj) => {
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

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, CandyPack)]
#[pack(rename_all = "snake_case")]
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

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, CandyPack)]
#[pack(rename_all = "snake_case")]
pub enum TargetKind {
    #[default]
    Exe,
    Directory,
    WatchOnly,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, CandyPack)]
#[pack(rename_all = "snake_case")]
pub enum SourceKind {
    #[default]
    GitHub,
    Npm,
    Skill,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, CandyPack)]
#[pack(rename_all = "snake_case")]
pub enum SkillProtocol {
    #[default]
    GitHubPath,
    WellKnownSuite,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, CandyPack)]
#[pack(rename_all = "snake_case")]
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
    SkillLock,
    WellKnown,
    Manual,
}

#[derive(Debug, Clone, PartialEq, Eq, CandyPack)]
#[pack(default)]
pub struct TrackedRepo {
    /// Stable local key (`"gh:<github_id>"`, `"npm:<pkg>"`, `"skill:..."`, or provisional `"local:..."`).
    pub id: String,
    /// Upstream source protocol (defaults to `GitHub` for backwards compatibility).
    #[pack(default)]
    pub source_kind: SourceKind,
    /// GitHub numeric repository ID (`None` until first successful API fetch).
    /// Survives repository renames and owner transfers.
    #[pack(default, skip_serializing_if = "Option::is_none")]
    pub github_id: Option<u64>,
    pub owner: String,
    pub repo: String,
    /// Package name when `source_kind == SourceKind::Npm` (e.g. `@larksuite/cli`).
    #[pack(default, skip_serializing_if = "Option::is_none")]
    pub npm_package: Option<String>,
    /// Upstream protocol when `source_kind == SourceKind::Skill`.
    #[pack(default)]
    pub skill_protocol: SkillProtocol,
    /// Skill name in `.agents/.skill-lock.json` when tracking a single GitHub skill.
    #[pack(default, skip_serializing_if = "Option::is_none")]
    pub skill_name: Option<String>,
    /// Relative `SKILL.md` path inside the repository (e.g. `skills/pptx/SKILL.md`).
    #[pack(default, skip_serializing_if = "Option::is_none")]
    pub skill_path: Option<String>,
    /// Base URL for Well-Known skill suites (e.g. `https://open.feishu.cn/lark-cli/skills/regular`).
    #[pack(default, skip_serializing_if = "Option::is_none")]
    pub skill_source_url: Option<String>,
    #[pack(default, skip_serializing_if = "Option::is_none")]
    pub note_name: Option<String>,
    /// When true, `note_name` was auto-derived from the local binary/plugin and
    /// may refresh automatically. Manual user edits set `auto_note = false`.
    pub auto_note: bool,
    pub target_kind: TargetKind,
    #[pack(default, skip_serializing_if = "String::is_empty")]
    pub local_path: String,
    #[pack(default, skip_serializing_if = "Option::is_none")]
    pub manual_version: Option<String>,
    #[pack(default = "default_true")]
    pub include_prerelease: bool,
    #[pack(default = "default_true")]
    pub track_commits_fallback: bool,
    #[pack(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    #[pack(default, skip_serializing_if = "Option::is_none")]
    pub pinned_at: Option<u64>,
    #[pack(default, skip_serializing_if = "Option::is_none")]
    pub preferred_asset_pattern: Option<String>,
    pub added_at: u64,
    // Local detection cache (refreshed on page open with zero network requests)
    #[pack(default, skip_serializing_if = "Option::is_none")]
    pub detected_version: Option<String>,
    pub detected_source: VersionSource,
    #[pack(default, skip_serializing_if = "Option::is_none")]
    pub detected_commit: Option<String>,
    #[pack(default, skip_serializing_if = "Option::is_none")]
    pub detected_branch: Option<String>,
    /// Local tree hash (`skillFolderHash`) or digest for Skill items.
    #[pack(default, skip_serializing_if = "Option::is_none")]
    pub detected_digest: Option<String>,
}

impl Default for TrackedRepo {
    fn default() -> Self {
        Self {
            id: String::new(),
            source_kind: SourceKind::GitHub,
            github_id: None,
            owner: String::new(),
            repo: String::new(),
            npm_package: None,
            skill_protocol: SkillProtocol::GitHubPath,
            skill_name: None,
            skill_path: None,
            skill_source_url: None,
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
            detected_digest: None,
        }
    }
}

/// Validates an npm package name (supports optional `@scope/name`) strictly
/// for both registry URL construction and safe terminal update invocation.
pub fn is_valid_npm_package_name(raw: &str) -> bool {
    let s = raw.trim();
    if s.is_empty() || s.len() > 214 {
        return false;
    }
    let check_segment = |seg: &str| -> bool {
        !seg.is_empty()
            && !seg.starts_with('.')
            && !seg.starts_with('_')
            && seg.bytes().all(|b| {
                b.is_ascii_lowercase()
                    || b.is_ascii_digit()
                    || matches!(b, b'-' | b'.' | b'_' | b'~')
            })
    };
    if let Some(rest) = s.strip_prefix('@') {
        let Some((scope, pkg)) = rest.split_once('/') else {
            return false;
        };
        !pkg.contains('/') && check_segment(scope) && check_segment(pkg)
    } else {
        !s.contains('/') && check_segment(s)
    }
}

/// Validates an Agent Skill name strictly for safe terminal update invocation.
pub fn is_valid_skill_name(raw: &str) -> bool {
    let s = raw.trim();
    !s.is_empty()
        && s.len() <= 128
        && !s.starts_with('.')
        && !s.starts_with('-')
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}

impl TrackedRepo {
    pub fn is_npm(&self) -> bool {
        self.source_kind == SourceKind::Npm
    }

    pub fn is_skill(&self) -> bool {
        self.source_kind == SourceKind::Skill
    }

    pub fn is_well_known_suite(&self) -> bool {
        self.source_kind == SourceKind::Skill
            && self.skill_protocol == SkillProtocol::WellKnownSuite
    }

    pub fn effective_npm_package(&self) -> Option<&str> {
        self.npm_package
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
    }

    pub fn display_name(&self) -> &str {
        if let Some(n) = self.note_name.as_deref().filter(|s| !s.trim().is_empty()) {
            return n;
        }
        if self.is_npm()
            && let Some(pkg) = self.effective_npm_package()
        {
            return pkg;
        }
        if self.is_skill()
            && let Some(sk) = self.skill_name.as_deref().filter(|s| !s.trim().is_empty())
        {
            return sk;
        }
        &self.repo
    }

    pub fn slug(&self) -> String {
        match self.source_kind {
            SourceKind::GitHub => format!("{}/{}", self.owner, self.repo),
            SourceKind::Npm => self
                .effective_npm_package()
                .map(|p| format!("npm · {p}"))
                .unwrap_or_else(|| self.repo.clone()),
            SourceKind::Skill => match self.skill_protocol {
                SkillProtocol::WellKnownSuite => {
                    if let Some(url) = self.skill_source_url.as_deref() {
                        let host = url
                            .strip_prefix("https://")
                            .or_else(|| url.strip_prefix("http://"))
                            .unwrap_or(url)
                            .split('/')
                            .next()
                            .unwrap_or(url);
                        host.to_string()
                    } else {
                        self.owner.clone()
                    }
                }
                SkillProtocol::GitHubPath => {
                    let base = format!("{}/{}", self.owner, self.repo);
                    if let Some(sp) = self.skill_path.as_deref().filter(|s| !s.is_empty()) {
                        let dir = sp.strip_suffix("/SKILL.md").unwrap_or(sp);
                        if dir != "SKILL.md" && !dir.is_empty() {
                            return format!("{base} · {dir}");
                        }
                    }
                    base
                }
            },
        }
    }

    /// Returns the whitelisted CLI update command for npm / Skill items, or `None` for GitHub.
    pub fn update_command(&self) -> Option<String> {
        match self.source_kind {
            SourceKind::GitHub => None,
            SourceKind::Npm => {
                let pkg = self.effective_npm_package()?;
                if !is_valid_npm_package_name(pkg) {
                    return None;
                }
                let is_pnpm = self
                    .local_path
                    .replace('/', "\\")
                    .to_ascii_lowercase()
                    .contains(r"\pnpm\global\");
                if is_pnpm {
                    Some(format!("pnpm add -g {pkg}@latest"))
                } else {
                    Some(format!("npm install -g {pkg}@latest"))
                }
            }
            SourceKind::Skill => match self.skill_protocol {
                SkillProtocol::WellKnownSuite => Some("npx -y skills update -g".to_string()),
                SkillProtocol::GitHubPath => {
                    let name = self.skill_name.as_deref()?.trim();
                    if !is_valid_skill_name(name) {
                        return None;
                    }
                    Some(format!("npx -y skills update {name} -g"))
                }
            },
        }
    }

    /// Returns a deterministic notification deduplication marker when an update is available.
    pub fn notification_marker(&self, snap: &RepoSnapshot) -> Option<String> {
        let status = compute_status(self, Some(snap));
        match self.source_kind {
            SourceKind::GitHub | SourceKind::Npm => match status {
                MonitorStatus::UpdateAvailable => {
                    snap.latest_release.as_ref().map(|r| r.comparable_version())
                }
                MonitorStatus::NewCommits => snap
                    .last_commit_sha
                    .as_deref()
                    .map(|s| s.chars().take(7).collect::<String>()),
                _ => None,
            },
            SourceKind::Skill => {
                if !status.is_updatable() {
                    return None;
                }
                match self.skill_protocol {
                    SkillProtocol::WellKnownSuite => {
                        let mut parts: Vec<String> = snap
                            .suite_skills
                            .iter()
                            .filter(|s| s.updated)
                            .map(|s| {
                                let short: String = s
                                    .remote_digest
                                    .as_deref()
                                    .unwrap_or("")
                                    .strip_prefix("sha256:")
                                    .unwrap_or(s.remote_digest.as_deref().unwrap_or(""))
                                    .chars()
                                    .take(7)
                                    .collect();
                                format!("{}:{short}", s.name)
                            })
                            .collect();
                        parts.sort();
                        if parts.is_empty() {
                            None
                        } else {
                            Some(parts.join(","))
                        }
                    }
                    SkillProtocol::GitHubPath => snap
                        .remote_skill_hash
                        .as_deref()
                        .or(snap.last_commit_sha.as_deref())
                        .map(|s| s.chars().take(7).collect()),
                }
            }
        }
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

#[derive(Debug, Clone, Default, PartialEq, Eq, CandyPack)]
#[pack(default)]
pub struct ReleaseAsset {
    pub name: String,
    pub download_url: String,
    pub size: u64,
    #[pack(default, skip_serializing_if = "Option::is_none")]
    pub updated_at: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, CandyPack)]
#[pack(default)]
pub struct CommitRecord {
    pub sha: String,
    pub message: String,
    #[pack(default, skip_serializing_if = "Option::is_none")]
    pub author: Option<String>,
    #[pack(default, skip_serializing_if = "Option::is_none")]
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

#[derive(Debug, Clone, Default, PartialEq, Eq, CandyPack)]
#[pack(default)]
pub struct ReleaseRecord {
    pub tag_name: String,
    #[pack(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[pack(default, skip_serializing_if = "Option::is_none")]
    pub published_at: Option<String>,
    #[pack(default, skip_serializing_if = "String::is_empty")]
    pub body: String,
    pub prerelease: bool,
    pub draft: bool,
    #[pack(default, skip_serializing_if = "String::is_empty")]
    pub html_url: String,
    #[pack(default, skip_serializing_if = "Vec::is_empty")]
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
        let pub_ts = self.published_at.as_deref().and_then(parse_iso8601_unix);
        if self.is_rolling_tag()
            && let Some(updated) = self.assets_updated_at().and_then(parse_iso8601_unix)
            && pub_ts.is_none_or(|p| updated > p + ROLLING_ASSET_LIFT_SECS)
        {
            return Some(updated);
        }
        pub_ts
    }

    pub fn effective_time_str(&self) -> Option<&str> {
        if self.is_rolling_tag()
            && let Some(updated_str) = self.assets_updated_at()
            && let Some(updated_ts) = parse_iso8601_unix(updated_str)
            && self
                .published_at
                .as_deref()
                .and_then(parse_iso8601_unix)
                .is_none_or(|p| updated_ts > p + ROLLING_ASSET_LIFT_SECS)
        {
            return Some(updated_str);
        }
        self.published_at.as_deref()
    }

    /// For rolling tags, conservatively resolves a comparable version from title or asset names.
    pub fn resolved_version(&self) -> Option<String> {
        if version_compare::is_comparable_format(&self.tag_name) {
            return None;
        }
        let names: Vec<String> = self.assets.iter().map(|a| a.name.clone()).collect();
        version_compare::resolve_comparable_version(&self.tag_name, self.name.as_deref(), &names)
    }

    pub fn comparable_version(&self) -> String {
        self.resolved_version()
            .unwrap_or_else(|| self.tag_name.clone())
    }
}

/// Cached GitHub Compare API ruling for same-baseline different commit hashes.
#[derive(Debug, Clone, PartialEq, Eq, CandyPack)]
pub struct CommitVersionOrder {
    pub remote: String,
    pub local: String,
    pub order: Option<i32>,
}

/// Per-repo unread / recently-viewed memory (cap 128) for notification deduplication.
#[derive(Debug, Clone, Default, PartialEq, Eq, CandyPack)]
#[pack(default)]
pub struct RepoActivity {
    #[pack(default, skip_serializing_if = "Vec::is_empty")]
    pub unread_release_tags: Vec<String>,
    #[pack(default, skip_serializing_if = "Vec::is_empty")]
    pub unread_commit_shas: Vec<String>,
    #[pack(default, skip_serializing_if = "Vec::is_empty")]
    pub recently_viewed_releases: Vec<String>,
    #[pack(default, skip_serializing_if = "Vec::is_empty")]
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

    fn mark_item_viewed(unread: &mut Vec<String>, viewed: &mut Vec<String>, item: &str) {
        unread.retain(|t| t != item);
        if !viewed.iter().any(|t| t == item) {
            viewed.push(item.to_string());
            if viewed.len() > RECENTLY_VIEWED_CAP {
                let excess = viewed.len() - RECENTLY_VIEWED_CAP;
                viewed.drain(..excess);
            }
        }
    }

    pub fn mark_release_viewed(&mut self, tag: &str) {
        Self::mark_item_viewed(
            &mut self.unread_release_tags,
            &mut self.recently_viewed_releases,
            tag,
        );
    }

    pub fn mark_commit_viewed(&mut self, sha: &str) {
        Self::mark_item_viewed(
            &mut self.unread_commit_shas,
            &mut self.recently_viewed_commits,
            sha,
        );
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, CandyPack)]
#[pack(default)]
pub struct SkillSuiteEntry {
    pub name: String,
    #[pack(default, skip_serializing_if = "Option::is_none")]
    pub local_digest: Option<String>,
    #[pack(default, skip_serializing_if = "Option::is_none")]
    pub remote_digest: Option<String>,
    pub updated: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, CandyPack)]
#[pack(default)]
pub struct RepoSnapshot {
    pub stars: u64,
    pub archived: bool,
    #[pack(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[pack(default, skip_serializing_if = "Option::is_none")]
    pub default_branch: Option<String>,
    #[pack(default, skip_serializing_if = "String::is_empty")]
    pub html_url: String,
    #[pack(default, skip_serializing_if = "Option::is_none")]
    pub etag: Option<String>,
    #[pack(default, skip_serializing_if = "Option::is_none")]
    pub release_page_etag: Option<String>,
    #[pack(default, skip_serializing_if = "Option::is_none")]
    pub commits_etag: Option<String>,
    #[pack(default, skip_serializing_if = "Option::is_none")]
    pub last_sync_at: Option<u64>,
    #[pack(default, skip_serializing_if = "Option::is_none")]
    pub last_error: Option<String>,
    #[pack(default, skip_serializing_if = "Option::is_none")]
    pub latest_release: Option<ReleaseRecord>,
    #[pack(default, skip_serializing_if = "Vec::is_empty")]
    pub recent_commits: Vec<CommitRecord>,
    #[pack(default, skip_serializing_if = "Option::is_none")]
    pub last_commit_sha: Option<String>,
    #[pack(default, skip_serializing_if = "Option::is_none")]
    pub last_commit_date: Option<String>,
    #[pack(default, skip_serializing_if = "Option::is_none")]
    pub commit_version_order: Option<CommitVersionOrder>,
    #[pack(default, skip_serializing_if = "Option::is_none")]
    pub notified_tag: Option<String>,
    /// Remote tree SHA (for GitHubPath skills) or digest.
    #[pack(default, skip_serializing_if = "Option::is_none")]
    pub remote_skill_hash: Option<String>,
    /// Per-skill breakdown for aggregated Well-Known skill suites.
    #[pack(default, skip_serializing_if = "Vec::is_empty")]
    pub suite_skills: Vec<SkillSuiteEntry>,
    pub activity: RepoActivity,
}

impl RepoSnapshot {
    /// Drops a cached prerelease and its release-page ETag whenever the repo
    /// no longer opts into prereleases, preventing stale 304 Not Modified loops
    /// or in-flight background sync races from surfacing disallowed prereleases.
    pub fn scrub_disallowed_prerelease(&mut self, include_prerelease: bool) {
        if !include_prerelease && self.latest_release.as_ref().is_some_and(|r| r.prerelease) {
            self.latest_release = None;
            self.release_page_etag = None;
        }
    }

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

#[derive(Debug, Clone, PartialEq, Eq, CandyPack)]
#[pack(default)]
pub struct RepoMonitorStore {
    #[pack(default = "default_store_version")]
    pub version: u32,
    #[pack(default)]
    pub repos: Vec<TrackedRepo>,
    #[pack(default)]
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
    let mut pinned: Vec<usize> = Vec::new();
    let mut updates: Vec<(usize, Option<i64>)> = Vec::new();
    let mut attention: Vec<(usize, u8)> = Vec::new();
    let mut others: Vec<(usize, u8)> = Vec::new();

    for &idx in indices {
        let Some(repo) = repos.get(idx) else {
            continue;
        };
        if repo.pinned_at.is_some() {
            pinned.push(idx);
            continue;
        }
        let snap = snapshots.get(&repo.id);
        let st = compute_status(repo, snap);
        if st.is_updatable() {
            updates.push((idx, update_timestamp_unix(snap)));
        } else if st.is_error() {
            let rank = match st {
                MonitorStatus::CheckFailed => 0u8,
                MonitorStatus::Uncomparable => 1u8,
                _ => 2u8,
            };
            attention.push((idx, rank));
        } else {
            let rank = match st {
                MonitorStatus::Unchecked => 0u8,
                _ => 1u8,
            };
            others.push((idx, rank));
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

    updates.sort_by(|&(a, ta), &(b, tb)| {
        match (ta, tb) {
            (Some(a_ts), Some(b_ts)) => b_ts.cmp(&a_ts),
            (Some(_), None) => std::cmp::Ordering::Less,
            (None, Some(_)) => std::cmp::Ordering::Greater,
            (None, None) => std::cmp::Ordering::Equal,
        }
        .then_with(|| name_cmp(repos[a].display_name(), repos[b].display_name()))
    });

    attention.sort_by(|&(a, rank_a), &(b, rank_b)| {
        rank_a
            .cmp(&rank_b)
            .then_with(|| name_cmp(repos[a].display_name(), repos[b].display_name()))
    });

    others.sort_by(|&(a, rank_a), &(b, rank_b)| {
        rank_a
            .cmp(&rank_b)
            .then_with(|| name_cmp(repos[a].display_name(), repos[b].display_name()))
    });

    let mut out = Vec::with_capacity(4);
    if !pinned.is_empty() {
        out.push((MonitorGroup::Pinned, pinned));
    }
    if !updates.is_empty() {
        out.push((
            MonitorGroup::Updates,
            updates.into_iter().map(|(i, _)| i).collect(),
        ));
    }
    if !attention.is_empty() {
        out.push((
            MonitorGroup::Attention,
            attention.into_iter().map(|(i, _)| i).collect(),
        ));
    }
    if !others.is_empty() {
        out.push((
            MonitorGroup::Others,
            others.into_iter().map(|(i, _)| i).collect(),
        ));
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

    if repo.source_kind == SourceKind::Skill {
        return match repo.skill_protocol {
            SkillProtocol::WellKnownSuite => {
                if snap.suite_skills.is_empty() {
                    MonitorStatus::Uncomparable
                } else if snap.suite_skills.iter().any(|s| s.updated) {
                    MonitorStatus::UpdateAvailable
                } else {
                    MonitorStatus::UpToDate
                }
            }
            SkillProtocol::GitHubPath => {
                let local_h = repo
                    .detected_digest
                    .as_deref()
                    .or(repo.detected_commit.as_deref())
                    .map(str::trim)
                    .filter(|s| !s.is_empty());
                let remote_h = snap
                    .remote_skill_hash
                    .as_deref()
                    .or(snap.last_commit_sha.as_deref())
                    .map(str::trim)
                    .filter(|s| !s.is_empty());
                match (local_h, remote_h) {
                    (Some(l), Some(r)) => {
                        let min_len = l.len().min(r.len());
                        if l.as_bytes()[..min_len].eq_ignore_ascii_case(&r.as_bytes()[..min_len]) {
                            MonitorStatus::UpToDate
                        } else {
                            MonitorStatus::UpdateAvailable
                        }
                    }
                    _ => MonitorStatus::Uncomparable,
                }
            }
        };
    }

    if let Some(rel) = &snap.latest_release
        && (repo.include_prerelease || !rel.prerelease)
    {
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
            repo.detected_commit.as_deref().map(str::trim),
            snap.last_commit_sha.as_deref().map(str::trim),
        )
        && !local_sha.is_empty()
        && !remote_sha.is_empty()
    {
        let min_len = local_sha.len().min(remote_sha.len());
        if local_sha.as_bytes()[..min_len].eq_ignore_ascii_case(&remote_sha.as_bytes()[..min_len]) {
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
/// then picks the newest by `effective_time_unix` in O(N) time (preserving first
/// element on tie to match stable sort behavior).
pub fn pick_latest_release(
    releases: &[ReleaseRecord],
    include_prerelease: bool,
) -> Option<ReleaseRecord> {
    let mut best: Option<(i64, &ReleaseRecord)> = None;
    for r in releases {
        if r.draft || r.tag_name.trim().is_empty() || (!include_prerelease && r.prerelease) {
            continue;
        }
        let ts = r.effective_time_unix().unwrap_or(i64::MIN);
        if best.as_ref().is_none_or(|&(best_ts, _)| ts > best_ts) {
            best = Some((ts, r));
        }
    }
    best.map(|(_, r)| r.clone())
}

/// Sorts release assets to prioritize Windows installers/portables, matching
/// the user's remembered `preferred_asset_pattern` first and current arch second.
pub fn sort_windows_assets<'a>(
    assets: &'a [ReleaseAsset],
    preferred_pattern: Option<&str>,
    is_x64: bool,
) -> Vec<&'a ReleaseAsset> {
    let preferred_lower = preferred_pattern
        .filter(|p| !p.is_empty())
        .map(str::to_ascii_lowercase);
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
            if let Some(pat) = preferred_lower.as_deref()
                && lower.contains(pat)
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
    } else if let Some(scheme_pos) = s.find("://") {
        let after_scheme = &s[scheme_pos + 3..];
        let (host, path) = after_scheme.split_once('/')?;
        let host_no_user = host.rsplit_once('@').map_or(host, |(_, h)| h);
        let host_no_port = host_no_user
            .split_once(':')
            .map_or(host_no_user, |(h, _)| h);
        if !host_no_port.eq_ignore_ascii_case("github.com")
            && !host_no_port.eq_ignore_ascii_case("www.github.com")
        {
            return None;
        }
        s = path;
    } else if let Some(rest) = s
        .get(.."github.com/".len())
        .filter(|p| p.eq_ignore_ascii_case("github.com/"))
        .map(|_| &s["github.com/".len()..])
    {
        s = rest;
    } else if let Some(rest) = s
        .get(.."www.github.com/".len())
        .filter(|p| p.eq_ignore_ascii_case("www.github.com/"))
        .map(|_| &s["www.github.com/".len()..])
    {
        s = rest;
    }

    let s = s.trim_start_matches('/');
    let mut parts = s.split('/');
    let owner = parts.next()?.trim();
    let repo_raw = parts.next()?.trim();
    let repo_no_query = repo_raw.split(['?', '#']).next().unwrap_or(repo_raw);
    let repo = repo_no_query.strip_suffix(".git").unwrap_or(repo_no_query);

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

// ============================================================================
// ISO-8601 timestamp parser (delegated to shared `crate::util`)
// ============================================================================

/// Parses an RFC 3339 / ISO-8601 timestamp (e.g. `2026-12-19T08:30:00Z`) to
/// Unix epoch seconds.
pub fn parse_iso8601_unix(s: &str) -> Option<i64> {
    crate::util::parse_iso8601_unix(s)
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
    candypack::json::from_str(raw.trim_start_matches('\u{feff}')).map_err(|err| {
        CoreError::ParseConfig {
            path: path.to_path_buf(),
            detail: err.to_string(),
        }
    })
}

pub fn save_monitor_store(path: &Path, store: &RepoMonitorStore) -> Result<(), CoreError> {
    let content = candypack::json::to_string_pretty(store)
        .map_err(|e| CoreError::SerializeConfig(e.to_string()))?;
    crate::util::atomic_write(path, content.as_bytes())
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
        let json: Vec<candypack::Value> =
            candypack::json::from_str(r#"[{"host": "中文中文中文"}, {"host": "mirror.example"}]"#)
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

    #[test]
    fn npm_and_skill_validation_commands_and_status() {
        assert!(is_valid_npm_package_name("pnpm"));
        assert!(is_valid_npm_package_name("@larksuite/cli"));
        assert!(!is_valid_npm_package_name("@larksuite/cli && calc"));
        assert!(!is_valid_npm_package_name("../bad"));
        assert!(is_valid_skill_name("humanizer-zh-next"));
        assert!(!is_valid_skill_name("bad; rm -rf"));

        let npm_repo = TrackedRepo {
            id: "npm:@larksuite/cli".into(),
            source_kind: SourceKind::Npm,
            npm_package: Some("@larksuite/cli".into()),
            local_path: r"C:\Users\u\AppData\Roaming\npm\node_modules\@larksuite\cli".into(),
            ..Default::default()
        };
        assert_eq!(
            npm_repo.update_command().as_deref(),
            Some("npm install -g @larksuite/cli@latest")
        );

        let pnpm_repo = TrackedRepo {
            local_path: r"C:\Users\u\AppData\Local\pnpm\global\5\node_modules\@larksuite\cli"
                .into(),
            ..npm_repo
        };
        assert_eq!(
            pnpm_repo.update_command().as_deref(),
            Some("pnpm add -g @larksuite/cli@latest")
        );

        let gh_skill = TrackedRepo {
            id: "skill:gh:pbakaus/impeccable:impeccable".into(),
            source_kind: SourceKind::Skill,
            skill_protocol: SkillProtocol::GitHubPath,
            skill_name: Some("impeccable".into()),
            detected_digest: Some("fe1b228915".into()),
            target_kind: TargetKind::Directory,
            ..Default::default()
        };
        assert_eq!(
            gh_skill.update_command().as_deref(),
            Some("npx -y skills update impeccable -g")
        );
        let mut snap = RepoSnapshot {
            last_sync_at: Some(100),
            remote_skill_hash: Some("fe1b228915".into()),
            ..Default::default()
        };
        assert_eq!(
            compute_status(&gh_skill, Some(&snap)),
            MonitorStatus::UpToDate
        );
        snap.remote_skill_hash = Some("a84c910999".into());
        assert_eq!(
            compute_status(&gh_skill, Some(&snap)),
            MonitorStatus::UpdateAvailable
        );
        assert_eq!(
            gh_skill.notification_marker(&snap).as_deref(),
            Some("a84c910")
        );

        let suite = TrackedRepo {
            id: "skill:wk:https://open.feishu.cn/lark-cli/skills/regular".into(),
            source_kind: SourceKind::Skill,
            skill_protocol: SkillProtocol::WellKnownSuite,
            skill_source_url: Some("https://open.feishu.cn/lark-cli/skills/regular".into()),
            target_kind: TargetKind::Directory,
            ..Default::default()
        };
        assert_eq!(
            suite.update_command().as_deref(),
            Some("npx -y skills update -g")
        );
        let suite_snap = RepoSnapshot {
            last_sync_at: Some(100),
            suite_skills: vec![
                SkillSuiteEntry {
                    name: "lark-doc".into(),
                    local_digest: Some("sha256:1111111".into()),
                    remote_digest: Some("sha256:2222222".into()),
                    updated: true,
                },
                SkillSuiteEntry {
                    name: "lark-im".into(),
                    local_digest: Some("sha256:3333333".into()),
                    remote_digest: Some("sha256:3333333".into()),
                    updated: false,
                },
            ],
            ..Default::default()
        };
        assert_eq!(
            compute_status(&suite, Some(&suite_snap)),
            MonitorStatus::UpdateAvailable
        );
        assert_eq!(
            suite.notification_marker(&suite_snap).as_deref(),
            Some("lark-doc:2222222")
        );
    }
}
