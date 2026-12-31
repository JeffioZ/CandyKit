//! Pure domain models and algorithms for CandyKit Hosts Manager.
//!
//! No Win32, network, or UI dependencies: handles parsing, validation,
//! deterministic merging, IPv4/IPv6-separated deduplication, managed block
//! composition, DoH provider metadata, and JSON import/export.

use std::collections::HashMap;
use std::net::{Ipv4Addr, Ipv6Addr};

use candypack::CandyPack;

pub const BLOCK_START: &str = "# --- CandyKit Hosts Start ---";
pub const BLOCK_END: &str = "# --- CandyKit Hosts End ---";
pub const SYSTEM_PRESET_ID: &str = "system";
pub const DEFAULT_HISTORY_LIMIT: u32 = 20;
pub const MAX_HISTORY_LIMIT: u32 = 50;
pub const MAX_TRASH_ITEMS: usize = 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, CandyPack)]
#[pack(rename_all = "snake_case")]
pub enum HostsWriteMode {
    /// Only manage the `# --- CandyKit Hosts Start/End ---` section and keep
    /// any external user-edited lines intact.
    #[default]
    Append,
    /// Take full ownership of the system hosts file.
    Overwrite,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, CandyPack)]
#[pack(rename_all = "snake_case")]
pub enum HostsGroupKind {
    Base,
    Env,
    #[default]
    Addon,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, CandyPack)]
#[pack(rename_all = "snake_case")]
pub enum HostsSourceKind {
    SystemBase,
    #[default]
    Local,
    RemoteUrl,
    DohDomains,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, CandyPack)]
#[pack(rename_all = "snake_case")]
pub enum HostsRefreshInterval {
    Manual,
    Hours1,
    #[default]
    Hours6,
    Hours24,
}

impl HostsRefreshInterval {
    pub fn seconds(self) -> Option<u64> {
        match self {
            Self::Manual => None,
            Self::Hours1 => Some(3600),
            Self::Hours6 => Some(6 * 3600),
            Self::Hours24 => Some(24 * 3600),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, CandyPack)]
#[pack(rename_all = "snake_case")]
pub enum DohProviderId {
    #[default]
    AliDns,
    Dnspod,
    Cloudflare,
    Google,
    Custom,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DohProviderSpec {
    pub id: DohProviderId,
    pub label: &'static str,
    pub template: &'static str,
    pub json_accept_header: bool,
}

pub const BUILTIN_DOH_PROVIDERS: [DohProviderSpec; 4] = [
    DohProviderSpec {
        id: DohProviderId::AliDns,
        label: "Ali DoH (223.5.5.5)",
        template: "https://223.5.5.5/resolve?name={domain}&type=A",
        json_accept_header: false,
    },
    DohProviderSpec {
        id: DohProviderId::Dnspod,
        label: "DNSPod (120.53.53.53)",
        template: "https://120.53.53.53/dns-query?name={domain}&type=A",
        json_accept_header: false,
    },
    DohProviderSpec {
        id: DohProviderId::Cloudflare,
        label: "Cloudflare (1.1.1.1)",
        template: "https://1.1.1.1/dns-query?name={domain}&type=A",
        json_accept_header: true,
    },
    DohProviderSpec {
        id: DohProviderId::Google,
        label: "Google (8.8.8.8)",
        template: "https://8.8.8.8/resolve?name={domain}&type=A",
        json_accept_header: false,
    },
];

pub fn doh_provider_spec(id: DohProviderId) -> Option<DohProviderSpec> {
    BUILTIN_DOH_PROVIDERS.iter().copied().find(|p| p.id == id)
}

pub fn build_doh_url(
    id: DohProviderId,
    custom_template: &str,
    domain: &str,
) -> Result<(String, bool), String> {
    if !is_valid_domain(domain) {
        return Err(format!("invalid domain: {domain}"));
    }
    if id == DohProviderId::Custom {
        let tpl = custom_template.trim();
        if !tpl.contains("{domain}") || !(tpl.starts_with("https://") || tpl.starts_with("http://"))
        {
            return Err("custom DoH URL must start with http(s):// and contain {domain}".into());
        }
        return Ok((tpl.replace("{domain}", domain), true));
    }
    let spec = doh_provider_spec(id).ok_or_else(|| "unknown DoH provider".to_string())?;
    Ok((
        spec.template.replace("{domain}", domain),
        spec.json_accept_header,
    ))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, CandyPack)]
#[pack(rename_all = "snake_case")]
pub enum DomainResolveStatus {
    #[default]
    Resolved,
    Stale,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq, CandyPack)]
#[pack(default)]
pub struct DomainResolveItem {
    pub domain: String,
    pub ip: String,
    pub status: DomainResolveStatus,
    pub updated_at_ms: Option<i64>,
    pub last_error: Option<String>,
}

impl Default for DomainResolveItem {
    fn default() -> Self {
        Self {
            domain: String::new(),
            ip: String::new(),
            status: DomainResolveStatus::Failed,
            updated_at_ms: None,
            last_error: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, CandyPack)]
#[pack(default)]
pub struct HostsPresetMeta {
    pub id: String,
    pub title: String,
    pub source: HostsSourceKind,
    pub group: HostsGroupKind,
    pub enabled: bool,
    pub url: String,
    pub refresh_interval: HostsRefreshInterval,
    pub domains: Vec<DomainResolveItem>,
    pub updated_at_ms: Option<i64>,
    pub last_error: Option<String>,
}

impl Default for HostsPresetMeta {
    fn default() -> Self {
        Self {
            id: String::new(),
            title: String::new(),
            source: HostsSourceKind::Local,
            group: HostsGroupKind::Addon,
            enabled: false,
            url: String::new(),
            refresh_interval: HostsRefreshInterval::Hours6,
            domains: Vec::new(),
            updated_at_ms: None,
            last_error: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, CandyPack)]
pub struct HostsPreset {
    pub meta: HostsPresetMeta,
    pub content: String,
}

#[derive(Debug, Clone, PartialEq, Eq, CandyPack)]
pub struct HostsHistoryEntry {
    pub id: String,
    pub created_at_ms: i64,
    pub label: String,
    pub mapping_count: usize,
    pub content: String,
}

#[derive(Debug, Clone, PartialEq, Eq, CandyPack)]
pub struct HostsTrashEntry {
    pub trash_id: String,
    pub deleted_at_ms: i64,
    pub preset: HostsPreset,
}

#[derive(Debug, Clone, PartialEq, Eq, CandyPack)]
pub struct HostsExportBundle {
    pub format_version: u32,
    pub presets: Vec<HostsPreset>,
}

/// Structured host mapping line (also serves as the search index foundation).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedHostLine {
    pub preset_id: String,
    pub line_no: usize,
    pub ip: String,
    pub ip_version: u8,
    pub domains: Vec<String>,
    pub comment: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LineValidationError {
    pub line_no: usize,
    pub raw: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidationSummary {
    pub mapping_count: usize,
    pub errors: Vec<LineValidationError>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DuplicateRef {
    pub preset_id: String,
    pub preset_title: String,
    pub ip: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MergedLine {
    PresetHeader {
        preset_id: String,
        title: String,
        source: HostsSourceKind,
    },
    Comment(String),
    Entry {
        preset_id: String,
        ip: String,
        ip_version: u8,
        hosts: String,
        comment: String,
        duplicate_of: Option<DuplicateRef>,
        commented_as_duplicate: bool,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MergeResult {
    pub lines: Vec<MergedLine>,
    pub parsed_index: Vec<ParsedHostLine>,
    pub managed_text: String,
    pub active_preset_count: usize,
    pub total_mappings: usize,
    pub duplicate_count: usize,
}

/// Returns `Some(4)` for valid IPv4, `Some(6)` for valid IPv6, or `None`.
pub fn parse_ip_version(token: &str) -> Option<u8> {
    if token.parse::<Ipv4Addr>().is_ok() {
        return Some(4);
    }
    // Strip optional IPv6 scope id (e.g. `fe80::1%eth0`).
    let v6 = token.split('%').next().unwrap_or(token);
    if v6.parse::<Ipv6Addr>().is_ok() {
        return Some(6);
    }
    None
}

/// Validates a bare domain / hostname token (no scheme, no path, no spaces).
pub fn is_valid_domain(s: &str) -> bool {
    let s = s.trim();
    if s.is_empty() || s.len() > 253 || s.starts_with('.') || s.ends_with('.') {
        return false;
    }
    if s.contains("://") || s.contains('/') || s.contains(char::is_whitespace) {
        return false;
    }
    for label in s.split('.') {
        if label.is_empty() || label.len() > 63 {
            return false;
        }
        if label.starts_with('-') || label.ends_with('-') {
            return false;
        }
        if !label
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        {
            return false;
        }
    }
    true
}

/// Validates every non-empty, non-comment line of a hosts text block.
pub fn validate_hosts_text(text: &str) -> ValidationSummary {
    let mut mapping_count = 0usize;
    let mut errors = Vec::new();

    for (idx, raw) in text.lines().enumerate() {
        let before_comment = raw.split('#').next().unwrap_or("").trim();
        if before_comment.is_empty() {
            continue;
        }
        let mut parts = before_comment.split_whitespace();
        let Some(ip) = parts.next() else {
            continue;
        };
        if parse_ip_version(ip).is_none() {
            errors.push(LineValidationError {
                line_no: idx + 1,
                raw: raw.to_string(),
            });
            continue;
        }
        let mut count = 0usize;
        let mut all_valid = true;
        for h in parts {
            count += 1;
            if !is_valid_domain(h) {
                all_valid = false;
                break;
            }
        }
        if count == 0 || !all_valid {
            errors.push(LineValidationError {
                line_no: idx + 1,
                raw: raw.to_string(),
            });
            continue;
        }
        mapping_count += count;
    }

    ValidationSummary {
        mapping_count,
        errors,
    }
}

/// Generates standard hosts text from DoH domain resolution results.
pub fn render_doh_content(provider_label: &str, items: &[DomainResolveItem]) -> String {
    let mut out = Vec::with_capacity(items.len() + 1);
    out.push(format!("# {provider_label}"));
    for item in items {
        let ip = item.ip.trim();
        let domain = item.domain.trim();
        if !ip.is_empty() && !domain.is_empty() {
            out.push(format!("{ip:<15} {domain}"));
        } else if !domain.is_empty() {
            out.push(format!("# unresolved: {domain}"));
        }
    }
    out.join("\n")
}

/// Appends a formatted `<ip padded to 15> <hosts>[ # <comment>]` line directly to `out`.
#[inline]
fn push_formatted_host_line(out: &mut String, ip: &str, hosts: &str, comment: &str) {
    out.push_str(ip);
    if ip.len() < 15 {
        for _ in 0..(15 - ip.len()) {
            out.push(' ');
        }
    }
    out.push(' ');
    out.push_str(hosts);
    if !comment.is_empty() {
        out.push_str(" # ");
        out.push_str(comment);
    }
}

/// Merges enabled presets in list order with IPv4/IPv6-separated deduplication.
///
/// Mirrors SwitchHosts' deduplication contract:
/// - IPv4 and IPv6 occupy separate namespaces (`{domain}_4` vs `{domain}_6`).
/// - Earlier entries win (Windows hosts precedence).
/// - When `remove_duplicate` is true, duplicate records are commented out as
///   `# repeated: <ip> <domain>` instead of silently dropped.
pub fn merge_presets(presets: &[HostsPreset], remove_duplicate: bool) -> MergeResult {
    // Store `(preset_index, ip_slice)` per lowercase domain for IPv4 (slot 0) and IPv6 (slot 1),
    // avoiding `preset_id`/`preset_title`/`ip` String clones on every unique host entry.
    let est_bytes: usize = presets
        .iter()
        .filter(|p| p.meta.enabled)
        .map(|p| p.content.len())
        .sum();
    let est_lines = est_bytes / 24;

    let mut seen: HashMap<String, [Option<(usize, &str)>; 2]> =
        HashMap::with_capacity(est_lines.min(131_072));
    let mut lines = Vec::with_capacity(est_lines.min(131_072));
    let mut parsed_index = Vec::with_capacity(est_lines.min(131_072));
    let mut managed_text = String::with_capacity(est_bytes + 256);
    let mut active_preset_count = 0usize;
    let mut total_mappings = 0usize;
    let mut duplicate_count = 0usize;

    // Reusable scratch buffers to avoid per-line heap churn.
    let mut lower_buf = String::with_capacity(64);
    let mut kept_hosts: Vec<&str> = Vec::with_capacity(8);
    let mut dup_hosts: Vec<&str> = Vec::with_capacity(8);

    for (preset_idx, preset) in presets.iter().enumerate() {
        if !preset.meta.enabled {
            continue;
        }
        if active_preset_count > 0 {
            managed_text.push_str("\n\n");
        }
        active_preset_count += 1;

        lines.push(MergedLine::PresetHeader {
            preset_id: preset.meta.id.clone(),
            title: preset.meta.title.clone(),
            source: preset.meta.source,
        });

        managed_text.push_str("# === ");
        managed_text.push_str(&preset.meta.title);
        managed_text.push_str(" ===");

        let title_trimmed = preset.meta.title.trim();
        let mut skipped_leading_title = false;

        for (idx, raw) in preset.content.lines().enumerate() {
            let (before_comment, comment) = match raw.split_once('#') {
                Some((a, b)) => (a.trim(), b.trim()),
                None => (raw.trim(), ""),
            };
            if before_comment.is_empty() {
                if raw.trim_start().starts_with('#') {
                    // Avoid repeating `# Title` right underneath `# === Title ===`.
                    if !skipped_leading_title && comment.eq_ignore_ascii_case(title_trimmed) {
                        skipped_leading_title = true;
                        continue;
                    }
                    lines.push(MergedLine::Comment(raw.to_string()));
                    managed_text.push('\n');
                    managed_text.push_str(raw);
                }
                continue;
            }
            skipped_leading_title = true;

            let mut parts = before_comment.split_whitespace();
            let Some(ip) = parts.next() else {
                continue;
            };
            let Some(ipv) = parse_ip_version(ip) else {
                // Keep invalid lines commented out in merged output so system hosts stays clean.
                let mut skipped = String::with_capacity(11 + raw.len());
                skipped.push_str("# invalid: ");
                skipped.push_str(raw);
                managed_text.push('\n');
                managed_text.push_str(&skipped);
                lines.push(MergedLine::Comment(skipped));
                continue;
            };

            kept_hosts.clear();
            dup_hosts.clear();
            let mut first_dup: Option<(usize, &str)> = None;
            let slot = usize::from(ipv == 6);

            for host in parts {
                lower_buf.clear();
                lower_buf.push_str(host);
                lower_buf.make_ascii_lowercase();

                if let Some(entry) = seen.get_mut(lower_buf.as_str()) {
                    if let Some(prev) = entry[slot] {
                        duplicate_count += 1;
                        dup_hosts.push(host);
                        if first_dup.is_none() {
                            first_dup = Some(prev);
                        }
                    } else {
                        entry[slot] = Some((preset_idx, ip));
                        kept_hosts.push(host);
                        total_mappings += 1;
                    }
                } else {
                    let mut slots = [None, None];
                    slots[slot] = Some((preset_idx, ip));
                    seen.insert(lower_buf.clone(), slots);
                    kept_hosts.push(host);
                    total_mappings += 1;
                }
            }

            if kept_hosts.is_empty() && dup_hosts.is_empty() {
                continue;
            }

            if !kept_hosts.is_empty() {
                let host_str = kept_hosts.join(" ");
                parsed_index.push(ParsedHostLine {
                    preset_id: preset.meta.id.clone(),
                    line_no: idx + 1,
                    ip: ip.to_string(),
                    ip_version: ipv,
                    domains: kept_hosts.iter().map(|s| (*s).to_string()).collect(),
                    comment: comment.to_string(),
                });
                managed_text.push('\n');
                push_formatted_host_line(&mut managed_text, ip, &host_str, comment);
                lines.push(MergedLine::Entry {
                    preset_id: preset.meta.id.clone(),
                    ip: ip.to_string(),
                    ip_version: ipv,
                    hosts: host_str,
                    comment: comment.to_string(),
                    duplicate_of: None,
                    commented_as_duplicate: false,
                });
            }

            if !dup_hosts.is_empty() {
                let host_str = dup_hosts.join(" ");
                let dup_ref = first_dup.map(|(p_idx, p_ip)| DuplicateRef {
                    preset_id: presets[p_idx].meta.id.clone(),
                    preset_title: presets[p_idx].meta.title.clone(),
                    ip: p_ip.to_string(),
                });
                if remove_duplicate {
                    managed_text.push_str("\n# repeated: ");
                    managed_text.push_str(ip);
                    managed_text.push(' ');
                    managed_text.push_str(&host_str);
                    lines.push(MergedLine::Entry {
                        preset_id: preset.meta.id.clone(),
                        ip: ip.to_string(),
                        ip_version: ipv,
                        hosts: host_str,
                        comment: String::new(),
                        duplicate_of: dup_ref,
                        commented_as_duplicate: true,
                    });
                } else {
                    total_mappings += dup_hosts.len();
                    parsed_index.push(ParsedHostLine {
                        preset_id: preset.meta.id.clone(),
                        line_no: idx + 1,
                        ip: ip.to_string(),
                        ip_version: ipv,
                        domains: dup_hosts.iter().map(|s| (*s).to_string()).collect(),
                        comment: comment.to_string(),
                    });
                    managed_text.push('\n');
                    push_formatted_host_line(&mut managed_text, ip, &host_str, comment);
                    lines.push(MergedLine::Entry {
                        preset_id: preset.meta.id.clone(),
                        ip: ip.to_string(),
                        ip_version: ipv,
                        hosts: host_str,
                        comment: comment.to_string(),
                        duplicate_of: dup_ref,
                        commented_as_duplicate: false,
                    });
                }
            }
        }
    }

    MergeResult {
        lines,
        parsed_index,
        managed_text,
        active_preset_count,
        total_mappings,
        duplicate_count,
    }
}

/// Composes the final system hosts content according to `write_mode`, using `\n`
/// internally (the I/O layer converts line endings to match the target file).
pub fn compose_system_hosts(
    existing_system_hosts: &str,
    managed_text: &str,
    write_mode: HostsWriteMode,
) -> String {
    let normalized_managed = managed_text.replace("\r\n", "\n");
    let block = if normalized_managed.trim().is_empty() {
        String::new()
    } else {
        format!(
            "{BLOCK_START}\n{}\n{BLOCK_END}",
            normalized_managed.trim_end()
        )
    };

    match write_mode {
        HostsWriteMode::Overwrite => {
            if block.is_empty() {
                String::new()
            } else {
                format!("{block}\n")
            }
        }
        HostsWriteMode::Append => {
            let normalized_existing = existing_system_hosts.replace("\r\n", "\n");
            let stripped = strip_managed_block(&normalized_existing);
            let base = stripped.trim_end();
            match (base.is_empty(), block.is_empty()) {
                (true, true) => String::new(),
                (false, true) => format!("{base}\n"),
                (true, false) => format!("{block}\n"),
                (false, false) => format!("{base}\n\n{block}\n"),
            }
        }
    }
}

/// Removes any complete `# --- CandyKit Hosts Start/End ---` block from text.
///
/// If an unclosed `BLOCK_START` appears without a matching `BLOCK_END`, the
/// trailing lines are preserved intact so user entries are never wiped out.
pub fn strip_managed_block(text: &str) -> String {
    let mut out = Vec::new();
    let mut pending_block: Vec<&str> = Vec::new();
    let mut in_block = false;
    for line in text.lines() {
        let trimmed = line.trim();
        if !in_block && trimmed == BLOCK_START {
            in_block = true;
            pending_block.clear();
            pending_block.push(line);
            continue;
        }
        if in_block {
            if trimmed == BLOCK_END {
                in_block = false;
                pending_block.clear();
            } else {
                pending_block.push(line);
            }
            continue;
        }
        out.push(line);
    }
    if in_block {
        out.extend(pending_block);
    }
    out.join("\n")
}

/// Enforces exclusive selection inside `HostsGroupKind::Env`: when `target_id`
/// is enabled and belongs to `Env`, all other `Env` presets are disabled.
pub fn toggle_preset_in_list(presets: &mut [HostsPreset], target_id: &str) -> bool {
    let Some(idx) = presets.iter().position(|p| p.meta.id == target_id) else {
        return false;
    };
    let next_enabled = !presets[idx].meta.enabled;
    let group = presets[idx].meta.group;
    presets[idx].meta.enabled = next_enabled;
    if next_enabled && group == HostsGroupKind::Env {
        for (i, p) in presets.iter_mut().enumerate() {
            if i != idx && p.meta.group == HostsGroupKind::Env {
                p.meta.enabled = false;
            }
        }
    }
    true
}

/// Counts presets that differ between `committed` and `draft` (plus additions/deletions).
pub fn count_draft_changes(committed: &[HostsPreset], draft: &[HostsPreset]) -> usize {
    let mut map_c: HashMap<&str, &HostsPreset> = committed
        .iter()
        .map(|p| (p.meta.id.as_str(), p))
        .collect();

    let mut changed = 0usize;
    for d in draft {
        match map_c.remove(d.meta.id.as_str()) {
            None => changed += 1,
            Some(c) if c != d => changed += 1,
            Some(_) => {}
        }
    }
    // Remaining entries in `map_c` were deleted in `draft`.
    changed += map_c.len();

    // Also detect order changes within the same set of IDs.
    if changed == 0 && committed.len() == draft.len() {
        let order_changed = committed
            .iter()
            .zip(draft.iter())
            .any(|(c, d)| c.meta.id != d.meta.id);
        if order_changed {
            return 1;
        }
    }
    changed
}

/// Moves `target_id` by `delta` (-1 up, +1 down) among peers in the same group.
pub fn move_preset_in_group(presets: &mut [HostsPreset], target_id: &str, delta: isize) -> bool {
    let Some(idx) = presets.iter().position(|p| p.meta.id == target_id) else {
        return false;
    };
    let group = presets[idx].meta.group;
    let peer_indices: Vec<usize> = presets
        .iter()
        .enumerate()
        .filter(|(_, p)| p.meta.group == group)
        .map(|(i, _)| i)
        .collect();
    let Some(pos) = peer_indices.iter().position(|&i| i == idx) else {
        return false;
    };
    let target_pos = pos as isize + delta;
    if target_pos < 0 || target_pos >= peer_indices.len() as isize {
        return false;
    }
    presets.swap(peer_indices[pos], peer_indices[target_pos as usize]);
    true
}

/// Serializes non-system presets into a portable JSON export bundle.
pub fn export_presets_json(presets: &[HostsPreset]) -> Result<String, String> {
    let bundle = HostsExportBundle {
        format_version: 1,
        presets: presets
            .iter()
            .filter(|p| p.meta.source != HostsSourceKind::SystemBase)
            .cloned()
            .collect(),
    };
    candypack::json::to_string_pretty(&bundle).map_err(|e| e.to_string())
}

/// Parses an exported JSON bundle back into presets (excluding system snapshots).
pub fn import_presets_json(json_text: &str) -> Result<Vec<HostsPreset>, String> {
    let bundle: HostsExportBundle = candypack::json::from_str(json_text)
        .map_err(|e| format!("invalid hosts export JSON: {e}"))?;
    Ok(bundle
        .presets
        .into_iter()
        .filter(|p| p.meta.source != HostsSourceKind::SystemBase && !p.meta.title.trim().is_empty())
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn local(
        id: &str,
        title: &str,
        group: HostsGroupKind,
        enabled: bool,
        content: &str,
    ) -> HostsPreset {
        HostsPreset {
            meta: HostsPresetMeta {
                id: id.into(),
                title: title.into(),
                source: HostsSourceKind::Local,
                group,
                enabled,
                ..Default::default()
            },
            content: content.into(),
        }
    }

    #[test]
    fn ipv4_and_ipv6_deduplicate_independently() {
        let presets = vec![
            local(
                "a",
                "Dev",
                HostsGroupKind::Env,
                true,
                "127.0.0.1 api.local\n::1 api.local",
            ),
            local(
                "b",
                "Extra",
                HostsGroupKind::Addon,
                true,
                "10.0.0.9 api.local\n192.168.1.2 nas.home",
            ),
        ];
        let merged = merge_presets(&presets, true);
        assert_eq!(merged.total_mappings, 3);
        assert_eq!(merged.duplicate_count, 1);
        assert!(
            merged
                .managed_text
                .contains("# repeated: 10.0.0.9 api.local")
        );
        assert!(merged.managed_text.contains("::1"));
    }

    #[test]
    fn append_mode_preserves_external_lines_and_replaces_block() {
        let existing = "127.0.0.1 localhost\n# custom\n10.1.1.1 corp.internal\n";
        let first = compose_system_hosts(existing, "127.0.0.1 dev.local", HostsWriteMode::Append);
        assert!(first.contains("10.1.1.1 corp.internal"));
        assert!(first.contains(BLOCK_START));
        let second = compose_system_hosts(&first, "127.0.0.2 dev2.local", HostsWriteMode::Append);
        assert!(second.contains("10.1.1.1 corp.internal"));
        assert!(!second.contains("127.0.0.1 dev.local"));
        assert!(second.contains("127.0.0.2 dev2.local"));
    }

    #[test]
    fn env_group_toggle_is_mutually_exclusive() {
        let mut presets = vec![
            local("dev", "Dev", HostsGroupKind::Env, true, ""),
            local("qa", "QA", HostsGroupKind::Env, false, ""),
            local("gh", "GH", HostsGroupKind::Addon, true, ""),
        ];
        toggle_preset_in_list(&mut presets, "qa");
        assert!(!presets[0].meta.enabled);
        assert!(presets[1].meta.enabled);
        assert!(presets[2].meta.enabled);
    }
}
