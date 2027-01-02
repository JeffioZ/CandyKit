//! Project update monitor persistence, local version refresh, and GitHub check orchestration.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use candykit_core::i18n::MsgKey;
use candykit_core::repo_monitor::{
    CommitVersionOrder, ReleaseRecord, RepoMonitorStore, RepoSnapshot, SkillProtocol,
    SkillSuiteEntry, SourceKind, TargetKind, TrackedRepo, VersionSource, load_monitor_store,
    normalize_accel_node_url, pick_latest_release, save_monitor_store,
};
use candykit_core::version_compare;

use crate::app::GenerationToken;
use crate::github::api::{
    self, CommitCompareResult, CommitsResult, DirEntryShaResult, ReleasesResult, RepoInfoResult,
};
use crate::monitor::detector;

const CHECK_CONCURRENCY: usize = 3;

static TOTAL_COUNT: AtomicUsize = AtomicUsize::new(0);
static UPDATABLE_COUNT: AtomicUsize = AtomicUsize::new(0);
static STORE_REVISION: AtomicU64 = AtomicU64::new(0);

fn sync_summary_cache(store: &RepoMonitorStore, bump_revision: bool) {
    let total = store.repos.len();
    let updatable = store.updatable_count();
    let prev_total = TOTAL_COUNT.swap(total, Ordering::Relaxed);
    let prev_updatable = UPDATABLE_COUNT.swap(updatable, Ordering::Relaxed);
    if bump_revision {
        STORE_REVISION.fetch_add(1, Ordering::Release);
        if total != prev_total || updatable != prev_updatable {
            crate::request_update_refresh();
        }
    }
}

/// Returns `(total_tracked, updatable)` from the lock-free in-memory cache.
pub fn cached_summary() -> (usize, usize) {
    (
        TOTAL_COUNT.load(Ordering::Relaxed),
        UPDATABLE_COUNT.load(Ordering::Relaxed),
    )
}

/// Monotonic revision bumped whenever `save_store` persists monitor state.
pub fn store_revision() -> u64 {
    STORE_REVISION.load(Ordering::Acquire)
}

/// Pre-warms the in-memory summary cache from disk at startup so the tray
/// tooltip reflects persisted update counts immediately, and schedules a
/// zero-network background local version check when stale updates are cached.
pub fn warm_cache() {
    let store = load_store();
    if store.updatable_count() > 0 {
        crate::monitor::scheduler::trigger_local_refresh();
    }
}

pub fn now_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

pub fn store_file_path() -> PathBuf {
    crate::paths::resolve()
        .module_data_dir("monitor")
        .join("repo_monitor.json")
}

pub fn load_store() -> RepoMonitorStore {
    let path = store_file_path();
    let store = match load_monitor_store(&path) {
        Ok(store) => store,
        Err(err) => {
            crate::log_line(&format!(
                "monitor: failed to load {}: {err}",
                path.display()
            ));
            RepoMonitorStore::default()
        }
    };
    sync_summary_cache(&store, false);
    store
}

pub fn save_store(store: &RepoMonitorStore) -> Result<(), String> {
    let path = store_file_path();
    let res = save_monitor_store(&path, store).map_err(|e| e.to_string());
    if res.is_ok() {
        sync_summary_cache(store, true);
    }
    res
}

/// Applies freshly detected local target metadata to a `TrackedRepo`.
/// Returns `true` if any local version/source/commit/branch/name changed.
pub fn apply_detected_local(repo: &mut TrackedRepo, detected: detector::DetectedLocalInfo) -> bool {
    let mut changed = false;
    if repo.detected_version != detected.version {
        repo.detected_version = detected.version;
        changed = true;
    }
    if repo.detected_source != detected.source {
        repo.detected_source = detected.source;
        changed = true;
    }
    if repo.detected_commit != detected.git_commit {
        repo.detected_commit = detected.git_commit;
        changed = true;
    }
    if repo.detected_branch != detected.git_branch {
        repo.detected_branch = detected.git_branch;
        changed = true;
    }
    if detected.skill_digest.is_some() && repo.detected_digest != detected.skill_digest {
        repo.detected_digest = detected.skill_digest;
        changed = true;
    }
    if repo.auto_note
        && let Some(name) = detected.display_name
        && repo.note_name.as_deref() != Some(name.as_str())
    {
        repo.note_name = Some(name);
        changed = true;
    }
    changed
}

/// Re-scans local file/directory versions for all tracked repos (zero network).
/// Returns `true` if any local version/name/commit/digest changed.
pub fn refresh_local_versions(store: &mut RepoMonitorStore) -> bool {
    let mut changed = false;
    let has_skills = store.repos.iter().any(TrackedRepo::is_skill);
    let skill_lock = if has_skills {
        Some(detector::load_skill_lock())
    } else {
        None
    };

    for repo in &mut store.repos {
        if repo.is_skill() {
            let Some(lock) = skill_lock.as_ref() else {
                continue;
            };
            match repo.skill_protocol {
                SkillProtocol::GitHubPath => {
                    if let Some(name) = repo.skill_name.as_deref()
                        && let Some(entry) = lock.get(name)
                    {
                        if repo.detected_digest != entry.skill_folder_hash {
                            repo.detected_digest = entry.skill_folder_hash.clone();
                            changed = true;
                        }
                        if repo.detected_commit != entry.commit {
                            repo.detected_commit = entry.commit.clone();
                            changed = true;
                        }
                        if repo.detected_source != VersionSource::SkillLock {
                            repo.detected_source = VersionSource::SkillLock;
                            changed = true;
                        }
                    }
                    if !repo.local_path.trim().is_empty() {
                        let det =
                            detector::detect_local_target(TargetKind::Directory, &repo.local_path);
                        if det.version.is_some() && repo.detected_version != det.version {
                            repo.detected_version = det.version;
                            changed = true;
                        }
                    }
                }
                SkillProtocol::WellKnownSuite => {
                    let Some(base) = repo
                        .skill_source_url
                        .as_deref()
                        .map(|u| u.trim_end_matches('/'))
                    else {
                        continue;
                    };
                    let mut local_map: BTreeMap<String, Option<String>> = BTreeMap::new();
                    for entry in lock.values() {
                        if entry.source_type.eq_ignore_ascii_case("well-known")
                            && entry
                                .source_base_url
                                .as_deref()
                                .is_some_and(|u| u.trim_end_matches('/').eq_ignore_ascii_case(base))
                        {
                            local_map.insert(entry.name.clone(), entry.well_known_digest.clone());
                        }
                    }
                    let count_str = format!("{}", local_map.len());
                    if repo.detected_version.as_deref() != Some(count_str.as_str()) {
                        repo.detected_version = Some(count_str);
                        changed = true;
                    }
                    if repo.detected_source != VersionSource::WellKnown {
                        repo.detected_source = VersionSource::WellKnown;
                        changed = true;
                    }
                    if let Some(snap) = store.snapshots.get_mut(&repo.id) {
                        let old_remote: BTreeMap<String, Option<String>> = snap
                            .suite_skills
                            .iter()
                            .map(|s| (s.name.clone(), s.remote_digest.clone()))
                            .collect();
                        let mut next_entries = Vec::with_capacity(local_map.len());
                        for (name, local_digest) in local_map {
                            let remote_digest = old_remote.get(&name).cloned().flatten();
                            let updated = match (&local_digest, &remote_digest) {
                                (Some(l), Some(r)) => !l.eq_ignore_ascii_case(r),
                                _ => false,
                            };
                            next_entries.push(SkillSuiteEntry {
                                name,
                                local_digest,
                                remote_digest,
                                updated,
                            });
                        }
                        next_entries.sort_by(|a, b| {
                            b.updated.cmp(&a.updated).then_with(|| {
                                a.name
                                    .to_ascii_lowercase()
                                    .cmp(&b.name.to_ascii_lowercase())
                            })
                        });
                        if snap.suite_skills != next_entries {
                            snap.suite_skills = next_entries;
                            changed = true;
                        }
                    }
                }
            }
            continue;
        }

        if repo.target_kind == TargetKind::WatchOnly || repo.local_path.trim().is_empty() {
            continue;
        }
        let detected = detector::detect_local_target(repo.target_kind, &repo.local_path);
        if apply_detected_local(repo, detected) {
            changed = true;
        }
    }
    changed
}

/// Launches a visible Windows terminal to run the whitelisted update command
/// for an npm package or Agent Skill item.
pub fn launch_terminal_update(repo: &TrackedRepo) -> Result<(), String> {
    let cmd = repo
        .update_command()
        .ok_or_else(|| "no valid update command for this item".to_string())?;
    let mut proc = std::process::Command::new("cmd.exe");
    proc.args(["/k", &cmd]);
    proc.spawn().map(|_| ()).map_err(|e| e.to_string())
}

#[derive(Debug, Clone)]
pub struct CheckRepoOutcome {
    pub repo_id: String,
    pub github_id: Option<u64>,
    pub resolved_owner: Option<String>,
    pub resolved_repo: Option<String>,
    pub refreshed_local: Option<detector::DetectedLocalInfo>,
    pub snapshot: RepoSnapshot,
    pub error: Option<String>,
}

fn localize_gh_error(err: &api::GitHubError) -> String {
    match err {
        api::GitHubError::RateLimited => crate::t_pub(MsgKey::MonitorErrRateLimit),
        api::GitHubError::NotFound => crate::t_pub(MsgKey::MonitorErrNotFound),
        api::GitHubError::Network(detail) => crate::t_args(MsgKey::MonitorErrNetwork, &[detail]),
        api::GitHubError::Parse(detail) => crate::t_args(MsgKey::MonitorErrParse, &[detail]),
        api::GitHubError::Http(code) => crate::t_args(MsgKey::MonitorErrHttp, &[&code.to_string()]),
    }
}

const REMOTE_CHECK_TIMEOUTS: candykit_platform::net::Timeouts = (10_000, 10_000, 15_000, 20_000);
const MAX_REMOTE_JSON_BYTES: usize = 4 * 1024 * 1024;

fn check_npm_package(repo: &TrackedRepo, prev: Option<&RepoSnapshot>) -> CheckRepoOutcome {
    let mut effective_repo = repo.clone();
    let refreshed_local = if effective_repo.target_kind != TargetKind::WatchOnly
        && !effective_repo.local_path.trim().is_empty()
    {
        let detected =
            detector::detect_local_target(effective_repo.target_kind, &effective_repo.local_path);
        apply_detected_local(&mut effective_repo, detected.clone());
        Some(detected)
    } else {
        None
    };

    let mut snap = prev.cloned().unwrap_or_default();
    let Some(pkg) = effective_repo
        .effective_npm_package()
        .filter(|p| candykit_core::repo_monitor::is_valid_npm_package_name(p))
        .map(ToString::to_string)
    else {
        let msg = crate::t_pub(MsgKey::MonitorErrNpmInvalid);
        snap.last_error = Some(msg.clone());
        snap.last_sync_at = Some(now_unix_secs());
        return CheckRepoOutcome {
            repo_id: effective_repo.id,
            github_id: None,
            resolved_owner: None,
            resolved_repo: None,
            refreshed_local,
            snapshot: snap,
            error: Some(msg),
        };
    };

    let registry = detector::read_npmrc_registry_for(&pkg)
        .unwrap_or_else(|| "https://registry.npmjs.org".to_string());
    let encoded_pkg = pkg.replace('/', "%2f");
    let url = format!("{registry}/{encoded_pkg}");
    let mut headers: Vec<(&str, &str)> = vec![("Accept", "application/vnd.npm.install-v1+json")];
    if let Some(etag) = snap.etag.as_deref() {
        headers.push(("If-None-Match", etag));
    }

    match candykit_platform::net::http_get_with_headers(
        &url,
        &headers,
        REMOTE_CHECK_TIMEOUTS,
        MAX_REMOTE_JSON_BYTES,
    ) {
        Ok(resp) if resp.status == 304 => {
            snap.last_error = None;
            snap.last_sync_at = Some(now_unix_secs());
            CheckRepoOutcome {
                repo_id: effective_repo.id,
                github_id: None,
                resolved_owner: None,
                resolved_repo: None,
                refreshed_local,
                snapshot: snap,
                error: None,
            }
        }
        Ok(resp) if resp.status == 200 => {
            let parsed: Result<candypack::Value, _> = candypack::json::from_slice(&resp.body);
            match parsed {
                Ok(val) => {
                    let obj = val.as_object();
                    let dist_tags = obj
                        .and_then(|o| o.get("dist-tags"))
                        .and_then(|d| d.as_object());
                    let latest_tag = dist_tags
                        .and_then(|d| d.get("latest"))
                        .and_then(|v| v.as_str())
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .or_else(|| {
                            if effective_repo.include_prerelease {
                                dist_tags
                                    .and_then(|d| {
                                        d.get("next")
                                            .or_else(|| d.get("beta"))
                                            .or_else(|| d.get("alpha"))
                                            .or_else(|| d.get("canary"))
                                    })
                                    .and_then(|v| v.as_str())
                                    .map(str::trim)
                                    .filter(|s| !s.is_empty())
                            } else {
                                None
                            }
                        });
                    let Some(ver) = latest_tag else {
                        let msg =
                            crate::t_args(MsgKey::MonitorErrParse, &["missing dist-tags.latest"]);
                        snap.last_error = Some(msg.clone());
                        snap.last_sync_at = Some(now_unix_secs());
                        return CheckRepoOutcome {
                            repo_id: effective_repo.id,
                            github_id: None,
                            resolved_owner: None,
                            resolved_repo: None,
                            refreshed_local,
                            snapshot: snap,
                            error: Some(msg),
                        };
                    };
                    let modified = obj
                        .and_then(|o| o.get("modified"))
                        .and_then(|v| v.as_str())
                        .or_else(|| {
                            obj.and_then(|o| o.get("time"))
                                .and_then(|t| t.as_object())
                                .and_then(|t| t.get(ver).or_else(|| t.get("modified")))
                                .and_then(|v| v.as_str())
                        })
                        .map(ToString::to_string);
                    let npm_web = format!("https://www.npmjs.com/package/{pkg}");
                    let is_pre = candykit_core::version_compare::is_prerelease(ver);
                    snap.latest_release = Some(ReleaseRecord {
                        tag_name: ver.to_string(),
                        name: Some(ver.to_string()),
                        published_at: modified,
                        body: String::new(),
                        prerelease: is_pre,
                        draft: false,
                        html_url: npm_web.clone(),
                        assets: Vec::new(),
                    });
                    snap.html_url = npm_web;
                    snap.etag = resp.header("etag");
                    snap.last_error = None;
                    snap.last_sync_at = Some(now_unix_secs());
                    CheckRepoOutcome {
                        repo_id: effective_repo.id,
                        github_id: None,
                        resolved_owner: None,
                        resolved_repo: None,
                        refreshed_local,
                        snapshot: snap,
                        error: None,
                    }
                }
                Err(e) => {
                    let msg = crate::t_args(MsgKey::MonitorErrParse, &[&e.to_string()]);
                    snap.last_error = Some(msg.clone());
                    snap.last_sync_at = Some(now_unix_secs());
                    CheckRepoOutcome {
                        repo_id: effective_repo.id,
                        github_id: None,
                        resolved_owner: None,
                        resolved_repo: None,
                        refreshed_local,
                        snapshot: snap,
                        error: Some(msg),
                    }
                }
            }
        }
        Ok(resp) => {
            let msg = if resp.status == 404 {
                crate::t_pub(MsgKey::MonitorErrNotFound)
            } else {
                crate::t_args(MsgKey::MonitorErrHttp, &[&resp.status.to_string()])
            };
            snap.last_error = Some(msg.clone());
            snap.last_sync_at = Some(now_unix_secs());
            CheckRepoOutcome {
                repo_id: effective_repo.id,
                github_id: None,
                resolved_owner: None,
                resolved_repo: None,
                refreshed_local,
                snapshot: snap,
                error: Some(msg),
            }
        }
        Err(err) => {
            let msg = crate::t_args(MsgKey::MonitorErrNetwork, &[&err.to_string()]);
            snap.last_error = Some(msg.clone());
            snap.last_sync_at = Some(now_unix_secs());
            CheckRepoOutcome {
                repo_id: effective_repo.id,
                github_id: None,
                resolved_owner: None,
                resolved_repo: None,
                refreshed_local,
                snapshot: snap,
                error: Some(msg),
            }
        }
    }
}

fn check_skill_item(repo: &TrackedRepo, prev: Option<&RepoSnapshot>) -> CheckRepoOutcome {
    let mut snap = prev.cloned().unwrap_or_default();
    let lock = detector::load_skill_lock();

    match repo.skill_protocol {
        SkillProtocol::GitHubPath => {
            let mut refreshed_local = if !repo.local_path.trim().is_empty() {
                detector::detect_local_target(TargetKind::Directory, &repo.local_path)
            } else {
                detector::DetectedLocalInfo::default()
            };
            refreshed_local.source = VersionSource::SkillLock;
            if let Some(sk_name) = repo.skill_name.as_deref()
                && let Some(entry) = lock.get(sk_name)
            {
                refreshed_local.skill_digest = entry.skill_folder_hash.clone();
                refreshed_local.git_commit = entry.commit.clone();
            } else {
                refreshed_local.skill_digest = repo.detected_digest.clone();
                refreshed_local.git_commit = repo.detected_commit.clone();
            }
            let has_effective_digest = refreshed_local.skill_digest.is_some();
            let refreshed_local = Some(refreshed_local);

            let owner = repo.owner.clone();
            let name = repo.repo.clone();
            let skill_path = repo.skill_path.as_deref().unwrap_or("SKILL.md").trim();
            let norm_path = skill_path.replace('\\', "/");
            let dir_path = norm_path
                .strip_suffix("/SKILL.md")
                .unwrap_or(&norm_path)
                .trim_matches('/');

            let use_root_commit = dir_path.is_empty()
                || dir_path.eq_ignore_ascii_case("SKILL.md")
                || !has_effective_digest;

            if use_root_commit {
                match api::fetch_commits(&owner, &name, None, snap.commits_etag.as_deref()) {
                    Ok(CommitsResult::NotModified) => {
                        snap.last_error = None;
                        snap.last_sync_at = Some(now_unix_secs());
                    }
                    Ok(CommitsResult::Page { commits, etag }) => {
                        snap.commits_etag = etag;
                        if let Some(head) = commits.first() {
                            snap.remote_skill_hash = Some(head.sha.clone());
                            snap.last_commit_sha = Some(head.sha.clone());
                            snap.last_commit_date = head.date.clone();
                        }
                        snap.html_url = format!("https://github.com/{owner}/{name}");
                        snap.last_error = None;
                        snap.last_sync_at = Some(now_unix_secs());
                    }
                    Err(err) => {
                        let msg = localize_gh_error(&err);
                        snap.last_error = Some(msg.clone());
                        snap.last_sync_at = Some(now_unix_secs());
                        return CheckRepoOutcome {
                            repo_id: repo.id.clone(),
                            github_id: None,
                            resolved_owner: None,
                            resolved_repo: None,
                            refreshed_local,
                            snapshot: snap,
                            error: Some(msg),
                        };
                    }
                }
            } else {
                let (parent_dir, entry_name) = match dir_path.rsplit_once('/') {
                    Some((p, e)) => (p, e),
                    None => ("", dir_path),
                };
                match api::fetch_dir_entry_sha(
                    &owner,
                    &name,
                    parent_dir,
                    entry_name,
                    snap.etag.as_deref(),
                ) {
                    Ok(DirEntryShaResult::NotModified) => {
                        snap.last_error = None;
                        snap.last_sync_at = Some(now_unix_secs());
                    }
                    Ok(DirEntryShaResult::Found { sha, etag }) => {
                        snap.remote_skill_hash = Some(sha);
                        snap.etag = etag;
                        snap.html_url =
                            format!("https://github.com/{owner}/{name}/tree/HEAD/{dir_path}");
                        snap.last_error = None;
                        snap.last_sync_at = Some(now_unix_secs());
                    }
                    Ok(DirEntryShaResult::NotFound) => {
                        let msg = crate::t_pub(MsgKey::MonitorErrNotFound);
                        snap.last_error = Some(msg.clone());
                        snap.last_sync_at = Some(now_unix_secs());
                        return CheckRepoOutcome {
                            repo_id: repo.id.clone(),
                            github_id: None,
                            resolved_owner: None,
                            resolved_repo: None,
                            refreshed_local,
                            snapshot: snap,
                            error: Some(msg),
                        };
                    }
                    Err(err) => {
                        let msg = localize_gh_error(&err);
                        snap.last_error = Some(msg.clone());
                        snap.last_sync_at = Some(now_unix_secs());
                        return CheckRepoOutcome {
                            repo_id: repo.id.clone(),
                            github_id: None,
                            resolved_owner: None,
                            resolved_repo: None,
                            refreshed_local,
                            snapshot: snap,
                            error: Some(msg),
                        };
                    }
                }
            }

            CheckRepoOutcome {
                repo_id: repo.id.clone(),
                github_id: None,
                resolved_owner: None,
                resolved_repo: None,
                refreshed_local,
                snapshot: snap,
                error: None,
            }
        }
        SkillProtocol::WellKnownSuite => {
            let Some(raw_base) = repo.skill_source_url.as_deref() else {
                let msg = crate::t_pub(MsgKey::MonitorErrNotFound);
                snap.last_error = Some(msg.clone());
                snap.last_sync_at = Some(now_unix_secs());
                return CheckRepoOutcome {
                    repo_id: repo.id.clone(),
                    github_id: None,
                    resolved_owner: None,
                    resolved_repo: None,
                    refreshed_local: None,
                    snapshot: snap,
                    error: Some(msg),
                };
            };
            let Some(norm_base) = normalize_accel_node_url(raw_base) else {
                let msg = crate::t_args(MsgKey::MonitorErrNetwork, &["invalid well-known URL"]);
                snap.last_error = Some(msg.clone());
                snap.last_sync_at = Some(now_unix_secs());
                return CheckRepoOutcome {
                    repo_id: repo.id.clone(),
                    github_id: None,
                    resolved_owner: None,
                    resolved_repo: None,
                    refreshed_local: None,
                    snapshot: snap,
                    error: Some(msg),
                };
            };
            let base_trimmed = norm_base.trim_end_matches('/');
            let local_entries: Vec<&detector::SkillLockEntry> = lock
                .values()
                .filter(|entry| {
                    entry.source_type.eq_ignore_ascii_case("well-known")
                        && entry.source_base_url.as_deref().is_some_and(|u| {
                            u.trim_end_matches('/').eq_ignore_ascii_case(base_trimmed)
                        })
                })
                .collect();
            let refreshed_local = Some(detector::DetectedLocalInfo {
                version: Some(local_entries.len().to_string()),
                source: VersionSource::WellKnown,
                ..Default::default()
            });

            let index_url = format!("{base_trimmed}/.well-known/agent-skills/index.json");
            let mut headers: Vec<(&str, &str)> = vec![("Accept", "application/json")];
            // Only send `If-None-Match` when every currently installed local skill
            // already has a cached remote digest; otherwise fetch fresh digests.
            let all_local_cached = !local_entries.is_empty()
                && local_entries.iter().all(|e| {
                    snap.suite_skills
                        .iter()
                        .any(|s| s.name == e.name && s.remote_digest.is_some())
                });
            if all_local_cached && let Some(etag) = snap.etag.as_deref() {
                headers.push(("If-None-Match", etag));
            }

            match candykit_platform::net::http_get_with_headers(
                &index_url,
                &headers,
                REMOTE_CHECK_TIMEOUTS,
                MAX_REMOTE_JSON_BYTES,
            ) {
                Ok(resp) if resp.status == 304 => {
                    // Remote index unchanged: re-compare cached remote digests against fresh local lockfile.
                    let cached_remote: BTreeMap<String, Option<String>> = snap
                        .suite_skills
                        .iter()
                        .map(|s| (s.name.clone(), s.remote_digest.clone()))
                        .collect();
                    let mut entries = Vec::with_capacity(local_entries.len());
                    for entry in &local_entries {
                        let remote_digest = cached_remote.get(&entry.name).cloned().flatten();
                        let updated = match (&entry.well_known_digest, &remote_digest) {
                            (Some(l), Some(r)) => !l.eq_ignore_ascii_case(r),
                            _ => false,
                        };
                        entries.push(SkillSuiteEntry {
                            name: entry.name.clone(),
                            local_digest: entry.well_known_digest.clone(),
                            remote_digest,
                            updated,
                        });
                    }
                    entries.sort_by(|a, b| {
                        b.updated.cmp(&a.updated).then_with(|| {
                            a.name
                                .to_ascii_lowercase()
                                .cmp(&b.name.to_ascii_lowercase())
                        })
                    });
                    snap.suite_skills = entries;
                    snap.last_error = None;
                    snap.last_sync_at = Some(now_unix_secs());
                }
                Ok(resp) if resp.status == 200 => {
                    let parsed: Result<candypack::Value, _> =
                        candypack::json::from_slice(&resp.body);
                    match parsed {
                        Ok(val) => {
                            let mut remote_digests: BTreeMap<String, String> = BTreeMap::new();
                            if let Some(arr) = val
                                .as_object()
                                .and_then(|o| o.get("skills"))
                                .and_then(|v| v.as_array())
                            {
                                for item in arr {
                                    let Some(obj) = item.as_object() else {
                                        continue;
                                    };
                                    let Some(name) = obj.get("name").and_then(|v| v.as_str())
                                    else {
                                        continue;
                                    };
                                    if let Some(digest) = obj.get("digest").and_then(|v| v.as_str())
                                    {
                                        remote_digests.insert(
                                            name.trim().to_string(),
                                            digest.trim().to_string(),
                                        );
                                    }
                                }
                            }

                            let mut entries = Vec::with_capacity(local_entries.len());
                            for entry in &local_entries {
                                let remote_digest = remote_digests.get(&entry.name).cloned();
                                let updated = match (&entry.well_known_digest, &remote_digest) {
                                    (Some(l), Some(r)) => !l.eq_ignore_ascii_case(r),
                                    _ => false,
                                };
                                entries.push(SkillSuiteEntry {
                                    name: entry.name.clone(),
                                    local_digest: entry.well_known_digest.clone(),
                                    remote_digest,
                                    updated,
                                });
                            }
                            entries.sort_by(|a, b| {
                                b.updated.cmp(&a.updated).then_with(|| {
                                    a.name
                                        .to_ascii_lowercase()
                                        .cmp(&b.name.to_ascii_lowercase())
                                })
                            });
                            snap.suite_skills = entries;
                            snap.html_url = index_url;
                            snap.etag = resp.header("etag");
                            snap.last_error = None;
                            snap.last_sync_at = Some(now_unix_secs());
                        }
                        Err(e) => {
                            let msg = crate::t_args(MsgKey::MonitorErrParse, &[&e.to_string()]);
                            snap.last_error = Some(msg.clone());
                            snap.last_sync_at = Some(now_unix_secs());
                            return CheckRepoOutcome {
                                repo_id: repo.id.clone(),
                                github_id: None,
                                resolved_owner: None,
                                resolved_repo: None,
                                refreshed_local,
                                snapshot: snap,
                                error: Some(msg),
                            };
                        }
                    }
                }
                Ok(resp) => {
                    let msg = crate::t_args(MsgKey::MonitorErrHttp, &[&resp.status.to_string()]);
                    snap.last_error = Some(msg.clone());
                    snap.last_sync_at = Some(now_unix_secs());
                    return CheckRepoOutcome {
                        repo_id: repo.id.clone(),
                        github_id: None,
                        resolved_owner: None,
                        resolved_repo: None,
                        refreshed_local,
                        snapshot: snap,
                        error: Some(msg),
                    };
                }
                Err(err) => {
                    let msg = crate::t_args(MsgKey::MonitorErrNetwork, &[&err.to_string()]);
                    snap.last_error = Some(msg.clone());
                    snap.last_sync_at = Some(now_unix_secs());
                    return CheckRepoOutcome {
                        repo_id: repo.id.clone(),
                        github_id: None,
                        resolved_owner: None,
                        resolved_repo: None,
                        refreshed_local,
                        snapshot: snap,
                        error: Some(msg),
                    };
                }
            }

            CheckRepoOutcome {
                repo_id: repo.id.clone(),
                github_id: None,
                resolved_owner: None,
                resolved_repo: None,
                refreshed_local,
                snapshot: snap,
                error: None,
            }
        }
    }
}

/// Checks a single tracked item against its upstream source (GitHub, npm, or Agent Skill),
/// always re-detecting the local file/folder version on disk first so manually
/// overwritten binaries/plugins reflect immediately without restarting CandyKit.
pub fn check_single_repo(repo: &TrackedRepo, prev: Option<&RepoSnapshot>) -> CheckRepoOutcome {
    match repo.source_kind {
        SourceKind::Npm => return check_npm_package(repo, prev),
        SourceKind::Skill => return check_skill_item(repo, prev),
        SourceKind::GitHub => {}
    }
    let mut effective_repo = repo.clone();
    let refreshed_local = if effective_repo.target_kind != TargetKind::WatchOnly
        && !effective_repo.local_path.trim().is_empty()
    {
        let detected =
            detector::detect_local_target(effective_repo.target_kind, &effective_repo.local_path);
        apply_detected_local(&mut effective_repo, detected.clone());
        Some(detected)
    } else {
        None
    };

    let mut snap = prev.cloned().unwrap_or_default();
    let mut owner = effective_repo.owner.clone();
    let mut name = effective_repo.repo.clone();
    let mut github_id = effective_repo.github_id;

    // 1. Fetch repository metadata (with ETag)
    match api::fetch_repo_info(&owner, &name, snap.etag.as_deref()) {
        Ok(RepoInfoResult::NotModified) => {}
        Ok(RepoInfoResult::Fetched { meta, etag }) => {
            github_id = Some(meta.github_id);
            owner = meta.owner;
            name = meta.repo;
            snap.stars = meta.stars;
            snap.archived = meta.archived;
            snap.description = meta.description;
            snap.default_branch = meta.default_branch;
            snap.html_url = meta.html_url;
            snap.etag = etag;
        }
        Err(err) => {
            let msg = localize_gh_error(&err);
            snap.last_error = Some(msg.clone());
            snap.last_sync_at = Some(now_unix_secs());
            return CheckRepoOutcome {
                repo_id: effective_repo.id.clone(),
                github_id,
                resolved_owner: None,
                resolved_repo: None,
                refreshed_local,
                snapshot: snap,
                error: Some(msg),
            };
        }
    }

    // 2. Fetch releases page (with ETag)
    snap.scrub_disallowed_prerelease(effective_repo.include_prerelease);
    match api::fetch_releases(&owner, &name, snap.release_page_etag.as_deref()) {
        Ok(ReleasesResult::NotModified) => {}
        Ok(ReleasesResult::Page { releases, etag }) => {
            snap.release_page_etag = etag;
            let picked = pick_latest_release(&releases, effective_repo.include_prerelease);
            if let Some(ref rel) = picked {
                snap.activity.discover_release(&rel.tag_name);
            }
            snap.latest_release = picked;
        }
        Err(err) => {
            let msg = localize_gh_error(&err);
            snap.last_error = Some(msg.clone());
            snap.last_sync_at = Some(now_unix_secs());
            return CheckRepoOutcome {
                repo_id: effective_repo.id.clone(),
                github_id,
                resolved_owner: Some(owner),
                resolved_repo: Some(name),
                refreshed_local,
                snapshot: snap,
                error: Some(msg),
            };
        }
    }

    // 3. Same-baseline commit hash Compare API resolution (if needed)
    if let (Some(rel), Some(local_ver)) = (
        &snap.latest_release,
        effective_repo.effective_local_version(),
    ) {
        let remote_ver = rel.comparable_version();
        let already_cached = snap
            .commit_version_order
            .as_ref()
            .is_some_and(|c| c.remote == remote_ver && c.local == local_ver);
        if !already_cached
            && let Some((r_hash, l_hash)) =
                version_compare::comparable_commit_hashes(&remote_ver, local_ver)
        {
            match api::compare_commits(&owner, &name, &l_hash, &r_hash) {
                CommitCompareResult::Ordered(ord) => {
                    snap.commit_version_order = Some(CommitVersionOrder {
                        remote: remote_ver,
                        local: local_ver.to_string(),
                        order: Some(ord),
                    });
                }
                CommitCompareResult::Incomparable => {
                    snap.commit_version_order = Some(CommitVersionOrder {
                        remote: remote_ver,
                        local: local_ver.to_string(),
                        order: None,
                    });
                }
                CommitCompareResult::Failed => {}
            }
        }
    }

    // 4. Commit fallback when no release exists and repo is a Git target (or WatchOnly without release)
    let want_commits = snap.latest_release.is_none()
        && ((effective_repo.is_git_target() && effective_repo.track_commits_fallback)
            || effective_repo.target_kind == TargetKind::WatchOnly);
    if want_commits {
        let branch = effective_repo
            .branch
            .as_deref()
            .or(effective_repo.detected_branch.as_deref())
            .or(snap.default_branch.as_deref());
        if let Ok(CommitsResult::Page { commits, etag }) =
            api::fetch_commits(&owner, &name, branch, snap.commits_etag.as_deref())
        {
            snap.commits_etag = etag;
            if let Some(head) = commits.first() {
                snap.last_commit_sha = Some(head.sha.clone());
                snap.last_commit_date = head.date.clone();
            }
            snap.recent_commits = commits;
        }
    }

    snap.last_error = None;
    snap.last_sync_at = Some(now_unix_secs());

    CheckRepoOutcome {
        repo_id: effective_repo.id.clone(),
        github_id,
        resolved_owner: Some(owner),
        resolved_repo: Some(name),
        refreshed_local,
        snapshot: snap,
        error: None,
    }
}

/// Checks multiple repositories concurrently (up to `CHECK_CONCURRENCY = 3` workers).
pub fn check_all_repos(
    repos: Vec<TrackedRepo>,
    snapshots: BTreeMap<String, RepoSnapshot>,
    cancel: GenerationToken,
) -> Vec<CheckRepoOutcome> {
    if repos.is_empty() {
        return Vec::new();
    }
    let queue = Arc::new(Mutex::new(repos));
    let snaps = Arc::new(snapshots);
    let results = Arc::new(Mutex::new(Vec::new()));
    let gh_rate_limited = Arc::new(AtomicBool::new(false));
    let rate_limit_msg = crate::t_pub(MsgKey::MonitorErrRateLimit);

    let worker_count = CHECK_CONCURRENCY.min(queue.lock().unwrap_or_else(|p| p.into_inner()).len());
    let mut handles = Vec::with_capacity(worker_count);

    for _ in 0..worker_count {
        let q = Arc::clone(&queue);
        let s = Arc::clone(&snaps);
        let r = Arc::clone(&results);
        let rl = Arc::clone(&gh_rate_limited);
        let rl_msg = rate_limit_msg.clone();
        let tok = cancel.clone();
        handles.push(std::thread::spawn(move || {
            loop {
                if tok.is_cancelled() {
                    break;
                }
                let next = {
                    let mut guard = q.lock().unwrap_or_else(|p| p.into_inner());
                    if guard.is_empty() {
                        None
                    } else {
                        Some(guard.remove(0))
                    }
                };
                let Some(repo) = next else {
                    break;
                };
                let uses_github = repo.source_kind == SourceKind::GitHub
                    || (repo.source_kind == SourceKind::Skill
                        && repo.skill_protocol == SkillProtocol::GitHubPath);
                if uses_github && rl.load(Ordering::Relaxed) {
                    let mut snap = s.get(&repo.id).cloned().unwrap_or_default();
                    snap.last_error = Some(rl_msg.clone());
                    snap.last_sync_at = Some(now_unix_secs());
                    r.lock()
                        .unwrap_or_else(|p| p.into_inner())
                        .push(CheckRepoOutcome {
                            repo_id: repo.id,
                            github_id: None,
                            resolved_owner: None,
                            resolved_repo: None,
                            refreshed_local: None,
                            snapshot: snap,
                            error: Some(rl_msg.clone()),
                        });
                    continue;
                }
                let prev = s.get(&repo.id);
                let outcome = check_single_repo(&repo, prev);
                if uses_github
                    && outcome
                        .error
                        .as_deref()
                        .is_some_and(|e| e == rl_msg.as_str())
                {
                    rl.store(true, Ordering::Relaxed);
                }
                r.lock().unwrap_or_else(|p| p.into_inner()).push(outcome);
            }
        }));
    }

    for h in handles {
        let _ = h.join();
    }

    Arc::try_unwrap(results)
        .ok()
        .and_then(|m| m.into_inner().ok())
        .unwrap_or_default()
}

const ASSET_DOWNLOAD_TIMEOUTS: candykit_platform::net::Timeouts = (10_000, 10_000, 30_000, 60_000);
const MAX_ASSET_BYTES: u64 = 2 * 1024 * 1024 * 1024; // 2 GB cap

/// Sanitizes a GitHub release asset filename for safe Windows filesystem use.
/// Strips illegal path characters & ASCII control chars, and prefixes Windows
/// reserved device names (`CON`, `PRN`, `AUX`, `NUL`, `COM1..9`, `LPT1..9`).
pub fn sanitize_asset_filename(asset_name: &str) -> Option<String> {
    let cleaned: String = asset_name
        .chars()
        .filter(|&c| {
            !c.is_control() && !matches!(c, '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|')
        })
        .collect();
    let trimmed = cleaned.trim().trim_matches('.');
    if trimmed.is_empty() {
        return None;
    }
    let stem = trimmed.split('.').next().unwrap_or(trimmed).trim();
    let is_reserved = matches!(
        stem.to_ascii_uppercase().as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    );
    if is_reserved {
        Some(format!("_{trimmed}"))
    } else {
        Some(trimmed.to_string())
    }
}

/// Sanitizes an asset filename and downloads it into `target_dir` using the global
/// GitHub acceleration engine. Never overwrites installed app binaries or executes installers.
/// Returns `Ok((saved_path, used_mirror_host))`.
pub fn download_asset_to_dir(
    url: &str,
    asset_name: &str,
    target_dir: &Path,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(u64, u64),
) -> Result<(PathBuf, Option<String>), String> {
    let safe_name = sanitize_asset_filename(asset_name)
        .ok_or_else(|| crate::t_pub(MsgKey::MonitorErrInvalidFilename))?;
    std::fs::create_dir_all(target_dir)
        .map_err(|e| crate::t_args(MsgKey::MonitorErrCreateDir, &[&e.to_string()]))?;
    let dest = target_dir.join(&safe_name);
    let part = target_dir.join(format!("{safe_name}.part"));
    let _ = std::fs::remove_file(&part);

    let mirror = crate::github::accel::accelerated_download(
        url,
        ASSET_DOWNLOAD_TIMEOUTS,
        &part,
        MAX_ASSET_BYTES,
        cancel,
        progress,
    )
    .map_err(|e| e.to_string())?;

    if let Err(err) = std::fs::rename(&part, &dest) {
        if dest.exists() {
            let _ = std::fs::remove_file(&dest);
            std::fs::rename(&part, &dest)
                .map_err(|e| crate::t_args(MsgKey::MonitorErrSaveFile, &[&e.to_string()]))?;
        } else {
            let _ = std::fs::remove_file(&part);
            return Err(crate::t_args(
                MsgKey::MonitorErrSaveFile,
                &[&err.to_string()],
            ));
        }
    }
    Ok((dest, mirror))
}

/// Extracts a stable Windows asset variant token (e.g. `x64-setup.exe`, `portable.zip`)
/// by stripping version numbers so future releases auto-prioritize the same variant.
pub fn extract_asset_variant_pattern(filename: &str) -> Option<String> {
    let lower = filename.to_ascii_lowercase();
    let tokens = [
        "x64-setup",
        "x64_setup",
        "x64-portable",
        "x64_portable",
        "win64-portable",
        "win64-setup",
        "amd64-setup",
        "x86-setup",
        "x86-portable",
        "portable",
        "setup",
        "installer",
        "x64",
        "x86_64",
        "amd64",
        "win64",
        "x86",
        "win32",
    ];
    for t in tokens {
        if lower.contains(t) {
            return Some(t.to_string());
        }
    }
    Path::new(&lower)
        .extension()
        .and_then(|e| e.to_str())
        .map(|ext| format!(".{ext}"))
}

/// Counts top-level regular files (skipping subdirectories and reparse points)
/// and sums their total size in bytes inside `dir`.
pub fn inspect_download_dir(dir: &Path) -> (usize, u64) {
    use std::os::windows::fs::MetadataExt;
    use windows::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;

    let Ok(read) = std::fs::read_dir(dir) else {
        return (0, 0);
    };
    let mut count = 0usize;
    let mut bytes = 0u64;
    for entry in read.flatten() {
        let Ok(meta) = std::fs::symlink_metadata(entry.path()) else {
            continue;
        };
        if (meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0) != 0 {
            continue;
        }
        if meta.is_file() {
            count += 1;
            bytes = bytes.saturating_add(meta.len());
        }
    }
    (count, bytes)
}

/// Deletes top-level regular files inside `dir` (never recurses into subfolders
/// and never follows symlinks/reparse points). Returns `(deleted, failed)`.
pub fn clear_download_dir(dir: &Path) -> (usize, usize) {
    use std::os::windows::fs::MetadataExt;
    use windows::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;

    let Ok(read) = std::fs::read_dir(dir) else {
        return (0, 0);
    };
    let mut deleted = 0usize;
    let mut failed = 0usize;
    for entry in read.flatten() {
        let path = entry.path();
        let Ok(meta) = std::fs::symlink_metadata(&path) else {
            continue;
        };
        if (meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0) != 0 || !meta.is_file() {
            continue;
        }
        match std::fs::remove_file(&path) {
            Ok(()) => deleted += 1,
            Err(_) => failed += 1,
        }
    }
    (deleted, failed)
}

#[cfg(test)]
mod tests {
    use super::sanitize_asset_filename;

    #[test]
    fn asset_names_are_sanitized_for_windows() {
        assert_eq!(
            sanitize_asset_filename("app-x64.zip").as_deref(),
            Some("app-x64.zip")
        );
        assert_eq!(
            sanitize_asset_filename("..\\..\\evil.exe").as_deref(),
            Some("evil.exe")
        );
        assert_eq!(
            sanitize_asset_filename("a\u{0}b\u{1f}c.txt").as_deref(),
            Some("abc.txt")
        );
        assert_eq!(
            sanitize_asset_filename("NUL.exe").as_deref(),
            Some("_NUL.exe")
        );
        assert_eq!(sanitize_asset_filename("com1").as_deref(), Some("_com1"));
        assert_eq!(
            sanitize_asset_filename("COM10.zip").as_deref(),
            Some("COM10.zip")
        );
        assert_eq!(sanitize_asset_filename(" ... "), None);
        assert_eq!(sanitize_asset_filename("<>|"), None);
    }
}
