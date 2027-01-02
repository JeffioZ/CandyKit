//! Open-source Project Updates (GitHub) page:
//! - `mod`: Main page, topbar pill & actions, sticky search/filter toolbar,
//!   list rows (32×32 icon slot, tabular version diff, status pills, quick actions),
//!   empty state, and TaskRunner/EventBus check orchestration.
//! - `drawers`: Add/Edit project drawer (404px), Project detail drawer (404px),
//!   and AGY plugin directory scan modal.

mod drawers;
mod markdown;
mod network_drawer;
mod sort;

pub use drawers::{render_add_drawer, render_detail_drawer};
pub use network_drawer::render_network_drawer;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use candykit_core::i18n::MsgKey;
use candykit_core::repo_monitor::{
    self as core_mon, AccelNode, AccelNodeSource, MonitorGroup, MonitorStatus, RepoMonitorStore,
    RepoSnapshot, SkillProtocol, SourceKind, TargetKind, TrackedRepo, VersionSource,
};
use candykit_core::version_compare;
use cpui::{FileDialog, IconName, Sizing, Ui};

use crate::github::accel::AccelRuntimeState;
use crate::github::api::TokenValidation;
use crate::monitor::detector;
use crate::monitor::service::{self, CheckRepoOutcome};
use crate::ui::state::{
    ActiveAssetDownload, AiAddonScanItem, AiAddonScanModal, ConfirmModal, InstalledAppScanItem,
    MonitorAddDrawer, MonitorAddMode, MonitorFilter, NpmPackageScanItem, ToastKind, UiState,
    UndoPayload,
};
use crate::ui::tokens::{CandyPalette, FS_BODY, FS_CTRL, FS_META, FS_SUB, R_CTRL, R_ROW};
use crate::ui::widgets::{
    AppIconStyle, ContainerDynExt, TagTone, UiDynExt, ghost_accent_btn, ghost_icon_btn, l1_card,
    outline_icon_btn, pill_tag, render_app_icon, row_divider, section_label, section_label_first,
    segmented_choice, sheet_card,
};
use crate::{t_args, t_pub};

pub(crate) const SLOT_MONITOR_CHECK_ALL: &str = "monitor.check_all";
pub(crate) const SLOT_MONITOR_CHECK_ONE: &str = "monitor.check_one";
pub(crate) const SLOT_MONITOR_DOWNLOAD: &str = "monitor.download";
pub(crate) const SLOT_MONITOR_VERIFY_TOKEN: &str = "monitor.verify_token";
pub(crate) const SLOT_MONITOR_SPEED_TEST: &str = "monitor.speed_test";
pub(crate) const SLOT_MONITOR_FETCH_SUB: &str = "monitor.fetch_sub";
pub(crate) const SLOT_MONITOR_SUGGEST_REPO: &str = "monitor.suggest_repo";
pub(crate) const SLOT_MONITOR_LOCAL_SCAN: &str = "monitor.local_scan";

pub(crate) fn start_repo_suggest(query: String) {
    let q_for_task = query.clone();
    crate::app::AppRuntime::global().tasks().spawn_latest(
        SLOT_MONITOR_SUGGEST_REPO,
        move |_token| {
            let results = crate::github::api::search_repositories(&q_for_task);
            (q_for_task, results)
        },
    );
}

pub(crate) fn on_repo_suggested(
    state: &mut UiState,
    query: String,
    suggestions: Vec<crate::github::api::RepoSuggestion>,
) {
    if let Some(d) = state.monitor.add_drawer.as_mut()
        && d.last_suggested_query == query
    {
        d.suggesting = false;
        if (d.repo_input.trim().is_empty() || d.repo_auto_filled)
            && let Some(first) = suggestions.first()
        {
            d.repo_input = first.full_name.clone();
            d.repo_auto_filled = true;
        }
        d.suggestions = suggestions;
    }
}

pub(crate) struct AssetDownloadResult {
    pub repo_id: String,
    pub asset_name: String,
    pub result: Result<(PathBuf, Option<String>), String>,
    pub cancelled: bool,
}

pub(crate) fn start_asset_download(
    state: &mut UiState,
    repo_id: String,
    asset_name: String,
    url: String,
) {
    if let Some(prev) = &state.monitor.active_download {
        prev.cancel.store(true, Ordering::Relaxed);
    }

    // Remember the selected Windows asset variant pattern on the tracked repo
    if let Some(pat) = service::extract_asset_variant_pattern(&asset_name)
        && let Some(r) = state
            .monitor
            .store
            .repos
            .iter_mut()
            .find(|r| r.id == repo_id)
    {
        r.preferred_asset_pattern = Some(pat);
        let _ = save_ui_store(state);
    }

    let cancel = Arc::new(AtomicBool::new(false));
    let done_bytes = Arc::new(AtomicU64::new(0));
    let total_bytes = Arc::new(AtomicU64::new(0));
    let repo_id_for_task = repo_id.clone();
    state.monitor.active_download = Some(ActiveAssetDownload {
        repo_id,
        asset_name: asset_name.clone(),
        cancel: Arc::clone(&cancel),
        done_bytes: Arc::clone(&done_bytes),
        total_bytes: Arc::clone(&total_bytes),
    });

    let configured_dir = crate::cfg_map(|c| c.github.accel.download_dir.clone());
    let target_dir = crate::github::resolve_download_dir(&configured_dir);

    crate::app::AppRuntime::global()
        .tasks()
        .spawn_latest(SLOT_MONITOR_DOWNLOAD, move |_token| {
            let mut last_wake = Instant::now();
            let mut progress = |done: u64, total: u64| {
                done_bytes.store(done, Ordering::Relaxed);
                total_bytes.store(total, Ordering::Relaxed);
                if last_wake.elapsed() >= Duration::from_millis(120) {
                    last_wake = Instant::now();
                    crate::app::AppRuntime::global()
                        .bus()
                        .publish(crate::app::AppEvent::UiRefresh);
                }
            };
            let res = service::download_asset_to_dir(
                &url,
                &asset_name,
                &target_dir,
                &cancel,
                &mut progress,
            );
            let cancelled = cancel.load(Ordering::Relaxed);
            AssetDownloadResult {
                repo_id: repo_id_for_task,
                asset_name,
                result: res,
                cancelled,
            }
        });
}

pub(crate) fn on_download_finished(state: &mut UiState, res: AssetDownloadResult) {
    state.monitor.active_download = None;
    if res.cancelled {
        state.toast(ToastKind::Info, t_pub(MsgKey::MonitorDlCancelled));
        return;
    }
    match res.result {
        Ok((path, mirror)) => {
            state
                .monitor
                .completed_downloads
                .insert((res.repo_id, res.asset_name.clone()), (path, mirror));
            state.toast(
                ToastKind::Success,
                t_args(MsgKey::MonitorDlDone, &[&res.asset_name]),
            );
        }
        Err(err) => {
            state.toast(ToastKind::Error, t_args(MsgKey::MonitorDlFailed, &[&err]));
        }
    }
}

pub(crate) fn on_token_verified(
    state: &mut UiState,
    candidate: Option<String>,
    result: TokenValidation,
) {
    if let Some(candidate) = candidate {
        state.monitor.token_verifying = false;
        match result {
            TokenValidation::Valid { username } => {
                if let Err(err) = crate::github::save_token(&candidate) {
                    state.toast(ToastKind::Error, err);
                    return;
                }
                crate::github::save_token_username(username.as_deref());
                state.monitor.token_has_saved = true;
                state.monitor.token_unreadable = false;
                state.monitor.token_username = username.clone();
                state.monitor.token_input.clear();
                if let Some(u) = username {
                    state.toast(
                        ToastKind::Success,
                        t_args(MsgKey::MonitorNetTokenValid, &[&u]),
                    );
                } else {
                    state.toast(ToastKind::Success, t_pub(MsgKey::MonitorNetTokenValidAnon));
                }
            }
            TokenValidation::Invalid => {
                state.toast(ToastKind::Error, t_pub(MsgKey::MonitorNetTokenInvalid));
            }
            TokenValidation::Network(err) => {
                state.toast(ToastKind::Warning, err);
            }
        }
    } else if let TokenValidation::Valid { username } = result
        && state.monitor.token_has_saved
    {
        crate::github::save_token_username(username.as_deref());
        state.monitor.token_username = username;
    }
}

pub(crate) fn on_speed_test_finished(_state: &mut UiState, _rt: AccelRuntimeState) {
    // Live UI updates already happened via `AppEvent::UiRefresh` as each node finished.
}

pub(crate) fn on_sub_fetched(state: &mut UiState, result: Result<Vec<AccelNode>, String>) {
    state.monitor.sub_fetching = false;
    match result {
        Ok(sub_nodes) => {
            let count = sub_nodes.len();
            if let Err(err) = crate::edit_config(|c| {
                let mut kept: Vec<AccelNode> = c
                    .github
                    .accel
                    .nodes
                    .iter()
                    .filter(|n| n.source != AccelNodeSource::Subscription)
                    .cloned()
                    .collect();
                for sn in sub_nodes {
                    if !kept.iter().any(|k| k.url == sn.url) {
                        kept.insert(0, sn);
                    }
                }
                c.github.accel.nodes = kept;
            }) {
                state.toast(ToastKind::Error, err);
            } else {
                state.toast(
                    ToastKind::Success,
                    t_args(MsgKey::MonitorNetSubOk, &[&count.to_string()]),
                );
            }
        }
        Err(err) => {
            state.toast(ToastKind::Error, t_args(MsgKey::MonitorNetSubErr, &[&err]));
        }
    }
}

static MONITOR_UI_REV: AtomicU64 = AtomicU64::new(1);

#[derive(Default)]
struct MonitorSortCache {
    lang: Option<candykit_core::i18n::Lang>,
    filter: MonitorFilter,
    query: String,
    indices: Vec<usize>,
    rev: u64,
    repos_len: usize,
    snaps_len: usize,
    grouped: Vec<(MonitorGroup, Vec<usize>)>,
}

thread_local! {
    static MONITOR_SORT_CACHE: std::cell::RefCell<MonitorSortCache> =
        std::cell::RefCell::new(MonitorSortCache::default());
}

pub(crate) fn bump_sort_cache_rev() {
    MONITOR_UI_REV.fetch_add(1, Ordering::Relaxed);
}

pub(crate) fn clear_frame_cache() {
    MONITOR_SORT_CACHE.with(|cell| {
        *cell.borrow_mut() = MonitorSortCache::default();
    });
}

pub(crate) fn save_ui_store(state: &mut UiState) -> Result<(), String> {
    bump_sort_cache_rev();
    let res = service::save_store(&state.monitor.store);
    if res.is_ok() {
        state.monitor.synced_revision = service::store_revision();
    }
    res
}

pub(crate) fn on_bg_sync_finished(state: &mut UiState, updated: Option<RepoMonitorStore>) {
    if let Some(store) = updated {
        if !state.monitor.loaded {
            state.monitor.store = store;
            state.monitor.loaded = true;
        } else {
            // Merge background snapshots and freshly detected local version fields
            // into the live UI store so concurrent add/edit/pin/delete actions are
            // preserved without reverting background local-version refreshes.
            let bg_repos: HashMap<&str, &TrackedRepo> =
                store.repos.iter().map(|r| (r.id.as_str(), r)).collect();
            for repo in &mut state.monitor.store.repos {
                if let Some(bg) = bg_repos.get(repo.id.as_str()) {
                    repo.detected_version = bg.detected_version.clone();
                    repo.detected_source = bg.detected_source;
                    repo.detected_commit = bg.detected_commit.clone();
                    repo.detected_branch = bg.detected_branch.clone();
                    repo.detected_digest = bg.detected_digest.clone();
                    if repo.github_id.is_none() && bg.github_id.is_some() {
                        repo.github_id = bg.github_id;
                    }
                    let same_gh_rename = bg.github_id.is_some() && bg.github_id == repo.github_id;
                    if !bg.owner.is_empty() && (repo.owner.is_empty() || same_gh_rename) {
                        repo.owner = bg.owner.clone();
                    }
                    if !bg.repo.is_empty() && (repo.repo.is_empty() || same_gh_rename) {
                        repo.repo = bg.repo.clone();
                    }
                    if repo.auto_note && bg.note_name.is_some() {
                        repo.note_name = bg.note_name.clone();
                    }
                }
                if let Some(mut snap) = store.snapshots.get(&repo.id).cloned() {
                    snap.scrub_disallowed_prerelease(repo.include_prerelease);
                    state.monitor.store.snapshots.insert(repo.id.clone(), snap);
                }
            }
            // Only re-persist when the live UI store diverged from the background
            // store (e.g. concurrent add/edit/delete or prerelease scrub).
            if state.monitor.store != store {
                let _ = service::save_store(&state.monitor.store);
            }
        }
        bump_sort_cache_rev();
        state.monitor.synced_revision = service::store_revision();
        state.monitor.frozen_order = None;
    }
}

const MIN_BUSY_MS: u64 = 350;
const ON_OPEN_COOLDOWN_SECS: u64 = 5 * 60;

/// Refreshes local installed EXE/folder versions with zero network I/O so the
/// sidebar badge and Home card stay accurate even when the user updated an app
/// externally and opened CandyKit on another page.
pub(crate) fn refresh_local_versions_now(state: &mut UiState) {
    let rev = service::store_revision();
    if !state.monitor.loaded || state.monitor.synced_revision != rev {
        state.monitor.store = service::load_store();
        state.monitor.loaded = true;
        state.monitor.synced_revision = rev;
        bump_sort_cache_rev();
    }
    if service::refresh_local_versions(&mut state.monitor.store) {
        let _ = save_ui_store(state);
    }
}

/// Called whenever the user navigates to the Project Updates page.
/// Loads `repo_monitor.json` once, refreshes local file/folder versions with zero network I/O,
/// and if `check_on_open` is enabled and cooldown (5 min) has elapsed, triggers a silent check.
pub(crate) fn on_enter_page(state: &mut UiState) {
    refresh_local_versions_now(state);
    let check_on_open = crate::cfg_map(|c| c.monitor.check_on_open);
    let cooldown_ok = state
        .monitor
        .last_open_check_at
        .is_none_or(|at| at.elapsed() >= Duration::from_secs(ON_OPEN_COOLDOWN_SECS));
    if check_on_open && cooldown_ok && !state.monitor.store.repos.is_empty() {
        state.monitor.last_open_check_at = Some(Instant::now());
        start_check_all_inner(state, false);
    }
}

pub(crate) fn start_check_all(state: &mut UiState) {
    state.monitor.last_open_check_at = Some(Instant::now());
    start_check_all_inner(state, true);
}

fn start_check_all_inner(state: &mut UiState, show_toast: bool) {
    if state.monitor.checking || state.monitor.store.repos.is_empty() {
        return;
    }
    state.monitor.checking = true;
    state.monitor.checking_since = Some(Instant::now());
    let repos = state.monitor.store.repos.clone();
    let snaps = state.monitor.store.snapshots.clone();
    crate::app::AppRuntime::global()
        .tasks()
        .spawn_latest(SLOT_MONITOR_CHECK_ALL, move |token| {
            let started = Instant::now();
            let outcomes = service::check_all_repos(repos, snaps, token);
            let elapsed = started.elapsed();
            if elapsed < Duration::from_millis(MIN_BUSY_MS) {
                std::thread::sleep(Duration::from_millis(MIN_BUSY_MS) - elapsed);
            }
            (outcomes, show_toast)
        });
}

pub(crate) fn start_check_one(state: &mut UiState, repo_id: String) {
    if state.monitor.checking_single_id.as_deref() == Some(repo_id.as_str()) {
        return;
    }
    let Some(repo) = state
        .monitor
        .store
        .repos
        .iter()
        .find(|r| r.id == repo_id)
        .cloned()
    else {
        return;
    };
    let prev = state.monitor.store.snapshots.get(&repo_id).cloned();
    state.monitor.checking_single_id = Some(repo_id);
    crate::app::AppRuntime::global()
        .tasks()
        .spawn_latest(SLOT_MONITOR_CHECK_ONE, move |_token| {
            let started = Instant::now();
            let outcome = service::check_single_repo(&repo, prev.as_ref());
            let elapsed = started.elapsed();
            if elapsed < Duration::from_millis(MIN_BUSY_MS) {
                std::thread::sleep(Duration::from_millis(MIN_BUSY_MS) - elapsed);
            }
            outcome
        });
}

fn apply_outcome(state: &mut UiState, outcome: CheckRepoOutcome) {
    let mut invalidate_icon_path: Option<String> = None;
    let include_prerelease = {
        let Some(repo) = state
            .monitor
            .store
            .repos
            .iter_mut()
            .find(|r| r.id == outcome.repo_id)
        else {
            // Repo was deleted while the check was in flight; do not insert an orphaned snapshot.
            return;
        };
        if let Some(local) = outcome.refreshed_local
            && service::apply_detected_local(repo, local)
            && !repo.local_path.trim().is_empty()
        {
            invalidate_icon_path = Some(repo.local_path.to_ascii_lowercase());
        }
        if let Some(gid) = outcome.github_id {
            repo.github_id = Some(gid);
        }
        if let Some(owner) = outcome.resolved_owner {
            repo.owner = owner;
        }
        if let Some(name) = outcome.resolved_repo {
            repo.repo = name;
        }
        repo.include_prerelease
    };
    if let Some(key) = invalidate_icon_path {
        state.monitor.exe_icons.remove(&key);
    }
    let mut snap = outcome.snapshot;
    snap.scrub_disallowed_prerelease(include_prerelease);
    state.monitor.store.snapshots.insert(outcome.repo_id, snap);
}

pub(crate) fn on_check_all_finished(
    state: &mut UiState,
    outcomes: Vec<CheckRepoOutcome>,
    show_toast: bool,
) {
    state.monitor.checking = false;
    state.monitor.checking_since = None;
    state.monitor.frozen_order = None;
    let total = outcomes.len();
    let failed = outcomes.iter().filter(|o| o.error.is_some()).count();
    for outcome in outcomes {
        apply_outcome(state, outcome);
    }
    if let Err(err) = save_ui_store(state) {
        state.toast(ToastKind::Error, err);
        return;
    }
    if show_toast {
        let updatable = state.monitor.updatable_count();
        if failed > 0 {
            state.toast(
                ToastKind::Warning,
                t_args(
                    MsgKey::MonitorToastCheckDoneErr,
                    &[
                        &total.to_string(),
                        &updatable.to_string(),
                        &failed.to_string(),
                    ],
                ),
            );
        } else {
            state.toast(
                ToastKind::Success,
                t_args(
                    MsgKey::MonitorToastCheckDone,
                    &[&total.to_string(), &updatable.to_string()],
                ),
            );
        }
    }
}

pub(crate) fn on_check_one_finished(state: &mut UiState, outcome: CheckRepoOutcome) {
    state.monitor.checking_single_id = None;
    let name = state
        .monitor
        .store
        .repos
        .iter()
        .find(|r| r.id == outcome.repo_id)
        .map(|r| r.display_name().to_string())
        .unwrap_or_else(|| outcome.repo_id.clone());
    let err_opt = outcome.error.clone();
    apply_outcome(state, outcome);
    if let Err(err) = save_ui_store(state) {
        state.toast(ToastKind::Error, err);
        return;
    }
    if let Some(err) = err_opt {
        state.toast(
            ToastKind::Warning,
            t_args(MsgKey::MonitorToastCheckOneErr, &[&name, &err]),
        );
    } else {
        state.toast(
            ToastKind::Success,
            t_args(MsgKey::MonitorToastCheckOneOk, &[&name]),
        );
    }
}

/// Starts a background local scan and populates `state.monitor.ai_scan_modal`
/// (rendered inline inside the unified Add drawer's "Scan Local" tab).
pub(crate) fn start_local_scan(state: &mut UiState) {
    state.monitor.ai_scan_modal = Some(AiAddonScanModal {
        scanning: true,
        query: String::new(),
        apps: Vec::new(),
        items: Vec::new(),
        npm_items: Vec::new(),
    });
    crate::app::AppRuntime::global()
        .tasks()
        .spawn_latest(SLOT_MONITOR_LOCAL_SCAN, |_token| {
            let apps = detector::scan_installed_github_apps();
            let addons = detector::scan_ai_tool_addons();
            let npm_pkgs = detector::scan_npm_global_packages();
            (apps, addons, npm_pkgs)
        });
}

pub(crate) fn open_add_drawer(state: &mut UiState, mode: MonitorAddMode) {
    let mut drawer = MonitorAddDrawer::new_empty(TargetKind::Exe);
    drawer.add_mode = mode;
    state.monitor.add_drawer = Some(drawer);
    state.open_dialog_queue.push("monitor_add_drawer");
    if mode == MonitorAddMode::Scan {
        start_local_scan(state);
    }
}

pub(crate) fn on_local_scan_finished(
    state: &mut UiState,
    app_candidates: Vec<detector::InstalledAppCandidate>,
    addon_candidates: Vec<detector::AiToolAddonCandidate>,
    npm_candidates: Vec<detector::NpmPackageCandidate>,
) {
    let existing_paths: Vec<String> = state
        .monitor
        .store
        .repos
        .iter()
        .map(|r| r.local_path.to_ascii_lowercase())
        .collect();
    let existing_slugs: Vec<String> = state
        .monitor
        .store
        .repos
        .iter()
        .map(|r| r.slug().to_ascii_lowercase())
        .collect();
    let existing_npm: Vec<String> = state
        .monitor
        .store
        .repos
        .iter()
        .filter(|r| r.is_npm())
        .filter_map(|r| r.effective_npm_package().map(str::to_ascii_lowercase))
        .collect();
    let existing_skill_names: Vec<String> = state
        .monitor
        .store
        .repos
        .iter()
        .filter(|r| r.is_skill() && r.skill_protocol == SkillProtocol::GitHubPath)
        .filter_map(|r| r.skill_name.as_deref().map(str::to_ascii_lowercase))
        .collect();
    let existing_wk_urls: Vec<String> = state
        .monitor
        .store
        .repos
        .iter()
        .filter(|r| r.is_well_known_suite())
        .filter_map(|r| {
            r.skill_source_url
                .as_deref()
                .map(|u| u.trim_end_matches('/').to_ascii_lowercase())
        })
        .collect();

    let mut apps: Vec<InstalledAppScanItem> = app_candidates
        .into_iter()
        .map(|c| {
            let already_by_slug = c.github_slug.as_ref().is_some_and(|(o, r)| {
                let slug_low = format!("{}/{}", o.to_ascii_lowercase(), r.to_ascii_lowercase());
                existing_slugs.contains(&slug_low)
            });
            let already_by_path = c
                .exe_path
                .as_deref()
                .is_some_and(|p| existing_paths.contains(&p.to_ascii_lowercase()))
                || c.install_dir
                    .as_deref()
                    .is_some_and(|d| existing_paths.contains(&d.to_ascii_lowercase()));
            InstalledAppScanItem {
                candidate: c,
                selected: false,
                already_tracked: already_by_slug || already_by_path,
            }
        })
        .collect();
    // Sort: matched & not yet tracked -> unmatched & not yet tracked -> already tracked
    apps.sort_by_key(|it| {
        let bucket = if it.already_tracked {
            2u8
        } else if it.candidate.github_slug.is_some() {
            0
        } else {
            1
        };
        (bucket, it.candidate.display_name.to_ascii_lowercase())
    });

    let mut items: Vec<AiAddonScanItem> = addon_candidates
        .into_iter()
        .map(|c| {
            let already = match c.source_kind {
                SourceKind::Skill => match c.skill_protocol {
                    SkillProtocol::WellKnownSuite => {
                        c.skill_source_url.as_deref().is_some_and(|u| {
                            existing_wk_urls.contains(&u.trim_end_matches('/').to_ascii_lowercase())
                        })
                    }
                    SkillProtocol::GitHubPath => {
                        c.skill_name
                            .as_deref()
                            .is_some_and(|n| existing_skill_names.contains(&n.to_ascii_lowercase()))
                            || existing_paths
                                .contains(&c.install_dir.to_string_lossy().to_ascii_lowercase())
                    }
                },
                _ => existing_paths.contains(&c.install_dir.to_string_lossy().to_ascii_lowercase()),
            };
            AiAddonScanItem {
                candidate: c,
                selected: false,
                already_tracked: already,
            }
        })
        .collect();
    items.sort_by_key(|it| {
        let is_matched =
            it.candidate.source_kind == SourceKind::Skill || it.candidate.github_slug.is_some();
        let bucket = if it.already_tracked {
            2u8
        } else if is_matched {
            0
        } else {
            1
        };
        (
            bucket,
            it.candidate.tool_name,
            it.candidate.display_name.to_ascii_lowercase(),
        )
    });

    let mut npm_items: Vec<NpmPackageScanItem> = npm_candidates
        .into_iter()
        .map(|c| {
            let already = existing_npm.contains(&c.package_name.to_ascii_lowercase());
            NpmPackageScanItem {
                candidate: c,
                selected: false,
                already_tracked: already,
            }
        })
        .collect();
    npm_items.sort_by_key(|it| {
        let bucket = if it.already_tracked { 1u8 } else { 0u8 };
        (bucket, it.candidate.package_name.to_ascii_lowercase())
    });

    if let Some(m) = state.monitor.ai_scan_modal.as_mut() {
        m.scanning = false;
        m.apps = apps;
        m.items = items;
        m.npm_items = npm_items;
    }
}

// ============================================================================
// Topbar pill & actions
// ============================================================================

pub fn render_topbar_pill(ui: &mut Ui<'_>, p: &CandyPalette, state: &mut UiState) {
    if !state.monitor.loaded {
        on_enter_page(state);
    }
    let updatable = state.monitor.updatable_count();
    if updatable == 0 {
        return;
    }
    let label = t_args(MsgKey::MonitorTopbarUpdatable, &[&updatable.to_string()]);
    let _ = crate::ui::topbar_pill(ui, p, &label, false, true);
}

fn render_toolbar_actions(ui: &mut Ui<'_>, _p: &CandyPalette, state: &mut UiState) {
    let busy = state.monitor.checking || state.monitor.checking_single_id.is_some();

    if outline_icon_btn(
        ui,
        IconName::Settings,
        crate::t_str(MsgKey::FeatureSettings),
        false,
    ) {
        network_drawer::open_network_drawer(state);
    }

    if ui
        .button(t_pub(MsgKey::MonitorBtnAdd))
        .primary()
        .small()
        .icon(IconName::Plus)
        .clicked()
    {
        open_add_drawer(state, MonitorAddMode::Scan);
    }

    let check_disabled = busy || state.monitor.store.repos.is_empty();
    let check_tip = if state.monitor.checking {
        crate::t_str(MsgKey::MonitorChecking)
    } else {
        crate::t_str(MsgKey::MonitorBtnCheckAll)
    };
    if crate::ui::widgets::outline_icon_btn_loading(
        ui,
        IconName::Refresh,
        check_tip,
        check_disabled,
        state.monitor.checking,
    ) && !check_disabled
    {
        start_check_all(state);
    }
}

// ============================================================================
// Sticky sub-toolbar (filter segments + toolbar actions; search below when non-empty)
// ============================================================================

pub fn render_header(ui: &mut Ui<'_>, p: &CandyPalette, state: &mut UiState) {
    let empty = state.monitor.store.repos.is_empty();
    let total_cnt = state.monitor.store.repos.len();
    let mut updatable_cnt = 0usize;
    let mut latest_cnt = 0usize;
    let mut error_cnt = 0usize;
    for r in &state.monitor.store.repos {
        let st = core_mon::compute_status(r, state.monitor.store.snapshots.get(&r.id));
        if st.is_updatable() {
            updatable_cnt += 1;
        } else if st == MonitorStatus::UpToDate {
            latest_cnt += 1;
        } else if st.is_error() {
            error_cnt += 1;
        }
    }

    ui.column().w_fill().gap(8.0).body(|ui| {
        ui.row()
            .w_fill()
            .justify_between()
            .items_center()
            .gap(8.0)
            .body(|ui| {
                if !empty {
                    let all_lbl = format!("{} ({total_cnt})", t_pub(MsgKey::MonitorFilterAll));
                    let upd_lbl = format!(
                        "{} ({updatable_cnt})",
                        t_pub(MsgKey::MonitorFilterUpdatable)
                    );
                    let lat_lbl = format!("{} ({latest_cnt})", t_pub(MsgKey::MonitorFilterLatest));
                    let err_lbl = format!("{} ({error_cnt})", t_pub(MsgKey::MonitorFilterError));
                    let show_err = error_cnt > 0 || state.monitor.filter == MonitorFilter::Error;
                    let opts_4 = [
                        (MonitorFilter::All, all_lbl.as_str()),
                        (MonitorFilter::Updatable, upd_lbl.as_str()),
                        (MonitorFilter::Latest, lat_lbl.as_str()),
                        (MonitorFilter::Error, err_lbl.as_str()),
                    ];
                    let opts = if show_err { &opts_4[..] } else { &opts_4[..3] };
                    let _ = segmented_choice(ui, p, &mut state.monitor.filter, opts);
                } else {
                    ui.spacer();
                }

                ui.row().items_center().gap(6.0).body(|ui| {
                    render_toolbar_actions(ui, p, state);
                });
            });

        if !empty {
            crate::ui::widgets::search_input(
                ui,
                &mut state.monitor.query,
                crate::t_str(MsgKey::MonitorSearchPh),
                Sizing::FILL,
            );
        }
    });
}

// ============================================================================
// Main page content (Empty state or L1 card list)
// ============================================================================

pub fn render(ui: &mut Ui<'_>, p: &CandyPalette, state: &mut UiState) {
    if !state.monitor.loaded {
        on_enter_page(state);
    }

    // Zero-network local refresh whenever the main window regains focus
    // (e.g. after running `npx skills update` / `npm install -g` in Terminal).
    let focused = ui.window_focused();
    if focused && !state.monitor.last_window_focused && state.monitor.loaded {
        refresh_local_versions_now(state);
    }
    state.monitor.last_window_focused = focused;

    // Handle quick "Pick Local EXE" / "Pick Project Folder" dialogs launched from empty state.
    if let Some([path]) = ui.file_dialog_result("monitor_empty_pick_exe") {
        let mut drawer = MonitorAddDrawer::new_empty(TargetKind::Exe);
        drawer.add_mode = MonitorAddMode::Manual;
        drawer.local_path = path.to_string_lossy().to_string();
        let detected = detector::detect_local_target(TargetKind::Exe, &drawer.local_path);
        if let Some((o, r)) = &detected.github_slug {
            drawer.repo_input = format!("{o}/{r}");
        } else if let Some(q) = detected
            .search_hint
            .clone()
            .or_else(|| detected.display_name.clone())
            .filter(|s| s.len() >= 2)
        {
            drawer.suggesting = true;
            drawer.last_suggested_query = q.clone();
            start_repo_suggest(q);
        }
        drawer.last_probed_path = drawer.local_path.clone();
        drawer.detected = detected;
        state.monitor.add_drawer = Some(drawer);
        state.open_dialog_queue.push("monitor_add_drawer");
    }

    if state.monitor.store.repos.is_empty() {
        render_empty_state(ui, p, state);
        return;
    }

    let q_low = state.monitor.query.trim().to_ascii_lowercase();
    let filter = state.monitor.filter;

    let indices: Vec<usize> = state
        .monitor
        .store
        .repos
        .iter()
        .enumerate()
        .filter(|(_, r)| {
            let st = core_mon::compute_status(r, state.monitor.store.snapshots.get(&r.id));
            match filter {
                MonitorFilter::All => {}
                MonitorFilter::Updatable if !st.is_updatable() => return false,
                MonitorFilter::Latest if st != MonitorStatus::UpToDate => return false,
                MonitorFilter::Error if !st.is_error() => return false,
                _ => {}
            }
            if !q_low.is_empty() {
                let src_kw = match r.source_kind {
                    SourceKind::GitHub => "github",
                    SourceKind::Npm => "npm",
                    SourceKind::Skill => "skill",
                };
                let hit = r.display_name().to_ascii_lowercase().contains(&q_low)
                    || r.slug().to_ascii_lowercase().contains(&q_low)
                    || r.local_path.to_ascii_lowercase().contains(&q_low)
                    || src_kw.contains(&q_low);
                if !hit {
                    return false;
                }
            }
            true
        })
        .map(|(i, _)| i)
        .collect();

    if indices.is_empty() {
        state.monitor.frozen_order = None;
        if crate::ui::widgets::empty_filter_card(
            ui,
            p,
            IconName::Search,
            crate::t_str(MsgKey::MonitorNoMatch),
            true,
            crate::t_str(MsgKey::BtnClearFilters),
        ) {
            state.monitor.query.clear();
            state.monitor.filter = MonitorFilter::All;
        }
        return;
    }

    // Group & sort using locale-aware natural comparison; freeze order during
    // an active "Check All" run so rows never jump around as results arrive,
    // and cache the sorted grouping across frames keyed by mutation revision.
    let compute_grouped = |state: &UiState, indices: &[usize]| -> Vec<(MonitorGroup, Vec<usize>)> {
        let cur_rev = MONITOR_UI_REV.load(Ordering::Relaxed);
        let repos_len = state.monitor.store.repos.len();
        let snaps_len = state.monitor.store.snapshots.len();
        MONITOR_SORT_CACHE.with(|cell| {
            let mut cache = cell.borrow_mut();
            if cache.lang == Some(state.lang)
                && cache.filter == filter
                && cache.query == q_low
                && cache.indices == indices
                && cache.rev == cur_rev
                && cache.repos_len == repos_len
                && cache.snaps_len == snaps_len
            {
                return cache.grouped.clone();
            }
            let collator = sort::NameCollator::for_lang(state.lang);
            let grouped = core_mon::group_and_sort(
                &state.monitor.store.repos,
                &state.monitor.store.snapshots,
                indices,
                &|a, b| collator.compare(a, b),
            );
            cache.lang = Some(state.lang);
            cache.filter = filter;
            cache.query = q_low.clone();
            cache.indices = indices.to_vec();
            cache.rev = cur_rev;
            cache.repos_len = repos_len;
            cache.snaps_len = snaps_len;
            cache.grouped = grouped.clone();
            grouped
        })
    };

    let key = (filter, q_low.clone());
    if !state.monitor.checking || state.monitor.frozen_key != key {
        state.monitor.frozen_order = None;
    }
    let grouped: Vec<(MonitorGroup, Vec<usize>)> = if state.monitor.checking {
        if let Some(frozen) = &state.monitor.frozen_order {
            let visible_map: HashMap<&str, usize> = indices
                .iter()
                .map(|&idx| (state.monitor.store.repos[idx].id.as_str(), idx))
                .collect();
            let mut out = Vec::with_capacity(frozen.len());
            for (g, ids) in frozen {
                let list: Vec<usize> = ids
                    .iter()
                    .filter_map(|id| visible_map.get(id.as_str()).copied())
                    .collect();
                if !list.is_empty() {
                    out.push((*g, list));
                }
            }
            if out.is_empty() {
                compute_grouped(state, &indices)
            } else {
                out
            }
        } else {
            let computed = compute_grouped(state, &indices);
            state.monitor.frozen_order = Some(
                computed
                    .iter()
                    .map(|(g, list)| {
                        (
                            *g,
                            list.iter()
                                .map(|&i| state.monitor.store.repos[i].id.clone())
                                .collect(),
                        )
                    })
                    .collect(),
            );
            state.monitor.frozen_key = key;
            computed
        }
    } else {
        compute_grouped(state, &indices)
    };

    // Pre-populate EXE icons lazily for visible EXE rows.
    let exe_paths: Vec<String> = indices
        .iter()
        .filter_map(|&idx| {
            let r = &state.monitor.store.repos[idx];
            (r.target_kind == TargetKind::Exe && !r.local_path.is_empty())
                .then(|| r.local_path.clone())
        })
        .collect();
    for path in exe_paths {
        ensure_exe_icon(state, &path);
    }

    let mut open_detail_id: Option<String> = None;
    let mut check_one_id: Option<String> = None;
    let mut run_update_idx: Option<usize> = None;
    let mut run_update_all_skills = false;
    let mut delete_idx: Option<usize> = None;
    let busy_all = state.monitor.checking;
    let checking_one = state.monitor.checking_single_id.clone();

    let updatable_skill_count = state
        .monitor
        .store
        .repos
        .iter()
        .filter(|r| {
            r.is_skill()
                && core_mon::compute_status(r, state.monitor.store.snapshots.get(&r.id))
                    .is_updatable()
        })
        .count();

    let show_group_headers = filter == MonitorFilter::All;
    let sections: Vec<(Option<MonitorGroup>, Vec<usize>)> = if show_group_headers {
        grouped.into_iter().map(|(g, l)| (Some(g), l)).collect()
    } else {
        let flat: Vec<usize> = grouped.into_iter().flat_map(|(_, l)| l).collect();
        vec![(None, flat)]
    };

    for (sec_idx, (group_opt, list)) in sections.into_iter().enumerate() {
        if let Some(group) = group_opt {
            let label = match group {
                MonitorGroup::Pinned => t_pub(MsgKey::MonitorGroupPinned),
                MonitorGroup::Updates => t_pub(MsgKey::MonitorGroupUpdates),
                MonitorGroup::Attention => t_pub(MsgKey::MonitorGroupAttention),
                MonitorGroup::Others => {
                    let all_up_to_date = list.iter().all(|&i| {
                        let r = &state.monitor.store.repos[i];
                        core_mon::compute_status(r, state.monitor.store.snapshots.get(&r.id))
                            == MonitorStatus::UpToDate
                    });
                    if all_up_to_date {
                        t_pub(MsgKey::MonitorFilterLatest)
                    } else {
                        t_pub(MsgKey::MonitorGroupOthers)
                    }
                }
            };
            if group == MonitorGroup::Updates && updatable_skill_count >= 2 {
                let top_pad = if sec_idx == 0 { 2.0 } else { 10.0 };
                ui.row()
                    .w_fill()
                    .justify_between()
                    .items_center()
                    .pt(top_pad)
                    .pb(4.0)
                    .px(2.0)
                    .body(|ui| {
                        ui.text(&label)
                            .text_size(FS_SUB)
                            .font_medium()
                            .text_color(p.text3);
                        let batch_lbl = t_args(
                            MsgKey::MonitorBtnUpdateAllSkills,
                            &[&updatable_skill_count.to_string()],
                        );
                        if ghost_accent_btn(ui, p, &batch_lbl, Some(IconName::Terminal)) {
                            run_update_all_skills = true;
                        }
                    });
            } else if sec_idx == 0 {
                section_label_first(ui, p, &label);
            } else {
                section_label(ui, p, &label);
            }
        }
        l1_card(ui, p, |ui| {
            for (pos, &idx) in list.iter().enumerate() {
                if pos > 0 {
                    row_divider(ui, p);
                }
                let repo = &state.monitor.store.repos[idx];
                let snap = state.monitor.store.snapshots.get(&repo.id);
                let status = core_mon::compute_status(repo, snap);
                let is_row_busy = busy_all || checking_one.as_deref() == Some(repo.id.as_str());

                let icon_entry =
                    if repo.target_kind == TargetKind::Exe && !repo.local_path.is_empty() {
                        state
                            .monitor
                            .exe_icons
                            .get(&repo.local_path.to_ascii_lowercase())
                    } else {
                        None
                    };
                let (bmp, light_g, dark_g) = match icon_entry {
                    Some((b, l, d)) => (b.as_ref(), *l, *d),
                    None => (None, false, false),
                };

                let fallback_icon = match repo.source_kind {
                    SourceKind::Npm => IconName::Terminal,
                    SourceKind::Skill => IconName::Sparkle,
                    SourceKind::GitHub => match repo.target_kind {
                        TargetKind::Exe => IconName::Terminal,
                        TargetKind::Directory => IconName::Folder,
                        TargetKind::WatchOnly => IconName::Globe,
                    },
                };

                let version_line = format_version_summary(repo, snap, status);
                let last_error_msg = snap.and_then(|s| s.last_error.clone());
                let source_label = version_source_label(repo.effective_version_source());
                let (st_label, st_tone) = status_badge(status);
                let is_prerelease = repo.source_kind == SourceKind::GitHub
                    && snap
                        .and_then(|s| s.latest_release.as_ref())
                        .is_some_and(|rel| rel.prerelease);
                let is_pinned = repo.pinned_at.is_some();
                let source_tag = match repo.source_kind {
                    SourceKind::GitHub => None,
                    SourceKind::Npm => Some(crate::t_str(MsgKey::MonitorTagNpm)),
                    SourceKind::Skill => Some(if repo.is_well_known_suite() {
                        crate::t_str(MsgKey::MonitorTagSkillSuite)
                    } else {
                        crate::t_str(MsgKey::MonitorTagSkill)
                    }),
                };
                let repo_id_for_row = repo.id.clone();
                let repo_slug = repo.slug();
                let display_name = repo.display_name().to_string();

                ui.row().w_fill().items_center().p(3.0).gap(4.0).body(|ui| {
                    // Left clickable area opens detail drawer
                    let row_resp = ui
                        .row()
                        .w(Sizing::FILL)
                        .items_center()
                        .gap(10.0)
                        .px(9.0)
                        .py(7.0)
                        .rounded(R_ROW)
                        .hover(|s| s.bg(p.row_hover))
                        .active(|s| s.bg(p.row_active))
                        .body_with_response(|ui| {
                            // Unified 28×28 logical px icon slot matching Startup & Context Menu
                            let icon_style = AppIconStyle::outlined(p, fallback_icon, 28.0, 16.0);
                            render_app_icon(ui, p, bmp, light_g, dark_g, icon_style);

                            // Middle 2-line metadata
                            ui.column().w(Sizing::FILL).gap(2.0).body(|ui| {
                                ui.row().w_fill().items_center().gap(6.0).body(|ui| {
                                    crate::ui::widgets::truncated_text(
                                        ui,
                                        &display_name,
                                        FS_BODY,
                                        p.text1,
                                        true,
                                        false,
                                        18,
                                    );
                                    crate::ui::widgets::truncated_text(
                                        ui, &repo_slug, FS_SUB, p.text3, false, false, 18,
                                    );
                                    if let Some(stag) = source_tag {
                                        pill_tag(ui, p, stag, TagTone::Neutral);
                                    }
                                    if is_pinned {
                                        pill_tag(
                                            ui,
                                            p,
                                            crate::t_str(MsgKey::MonitorTagPinned),
                                            TagTone::Neutral,
                                        );
                                    }
                                    if is_prerelease {
                                        pill_tag(
                                            ui,
                                            p,
                                            crate::t_str(MsgKey::MonitorTagPrerelease),
                                            TagTone::Warning,
                                        );
                                    }
                                });
                                ui.row().w_fill().items_center().gap(6.0).body(|ui| {
                                    if let Some(ref err_msg) = last_error_msg {
                                        let err_resp = ui.row().w_fill().body_with_response(|ui| {
                                            ui.text(err_msg)
                                                .text_size(FS_SUB)
                                                .text_color(p.error)
                                                .truncate();
                                        });
                                        ui.tooltip_with(&err_resp, err_msg);
                                    } else {
                                        ui.text(&version_line)
                                            .text_size(FS_SUB)
                                            .tabular_nums(true)
                                            .text_color(p.text2)
                                            .truncate();
                                        if repo.effective_version_source() == VersionSource::Manual
                                            && let Some(src) = source_label
                                        {
                                            ui.text("·").text_size(FS_META).text_color(p.text3);
                                            ui.text(src).text_size(FS_META).text_color(p.text3);
                                        }
                                    }
                                });
                            });

                            let can_quick_update = status.is_updatable()
                                && (repo.is_npm() || repo.is_skill())
                                && repo.update_command().is_some();
                            if !can_quick_update {
                                let pill_resp = ui.row().items_center().body_with_response(|ui| {
                                    pill_tag(ui, p, &st_label, st_tone);
                                });
                                if let Some(ref err_msg) = last_error_msg {
                                    ui.tooltip_with(&pill_resp, err_msg);
                                }
                            }
                        });
                    if row_resp.clicked() {
                        open_detail_id = Some(repo_id_for_row.clone());
                    }

                    // Trailing light icon actions (Optional quick Update + Check + Delete)
                    let can_quick_update = status.is_updatable()
                        && (repo.is_npm() || repo.is_skill())
                        && repo.update_command().is_some();
                    ui.row().items_center().gap(4.0).pr(4.0).body(|ui| {
                        if can_quick_update
                            && ui
                                .button(t_pub(MsgKey::MonitorBtnUpdateNow))
                                .primary()
                                .small()
                                .clicked()
                        {
                            run_update_idx = Some(idx);
                        }
                        if crate::ui::widgets::ghost_icon_btn_loading(
                            ui,
                            p,
                            IconName::Refresh,
                            crate::t_str(if is_row_busy {
                                MsgKey::MonitorChecking
                            } else {
                                MsgKey::MonitorBtnCheckOne
                            }),
                            false,
                            is_row_busy,
                            is_row_busy,
                        ) && !is_row_busy
                        {
                            check_one_id = Some(repo_id_for_row.clone());
                        }
                        if ghost_icon_btn(
                            ui,
                            p,
                            IconName::Trash,
                            crate::t_str(MsgKey::MonitorBtnDelete),
                            true,
                            is_row_busy,
                        ) && !is_row_busy
                        {
                            delete_idx = Some(idx);
                        }
                    });
                });
            }
        });
    }

    if let Some(id) = open_detail_id {
        // Mark release/commit as viewed when opening detail drawer
        if let Some(snap) = state.monitor.store.snapshots.get_mut(&id) {
            if let Some(tag) = snap.latest_release.as_ref().map(|r| r.tag_name.clone()) {
                snap.activity.mark_release_viewed(&tag);
            }
            if let Some(sha) = snap.last_commit_sha.clone() {
                snap.activity.mark_commit_viewed(&sha);
            }
        }
        state.monitor.detail_id = Some(id);
        state.monitor.detail_closing = false;
        state.monitor.detail_show_local_path = false;
        state.open_dialog_queue.push("monitor_detail_drawer");
    }

    if let Some(idx) = run_update_idx
        && let Some(repo) = state.monitor.store.repos.get(idx)
    {
        match service::launch_terminal_update(repo) {
            Ok(()) => state.toast(ToastKind::Success, t_pub(MsgKey::MonitorDetailTermLaunched)),
            Err(err) => state.toast(
                ToastKind::Error,
                t_args(MsgKey::MonitorDetailTermFailed, &[&err]),
            ),
        }
    }

    if run_update_all_skills {
        let suite_cmd_repo = TrackedRepo {
            source_kind: SourceKind::Skill,
            skill_protocol: SkillProtocol::WellKnownSuite,
            ..TrackedRepo::default()
        };
        match service::launch_terminal_update(&suite_cmd_repo) {
            Ok(()) => state.toast(ToastKind::Success, t_pub(MsgKey::MonitorDetailTermLaunched)),
            Err(err) => state.toast(
                ToastKind::Error,
                t_args(MsgKey::MonitorDetailTermFailed, &[&err]),
            ),
        }
    }

    if let Some(id) = check_one_id {
        start_check_one(state, id);
    }

    if let Some(idx) = delete_idx
        && idx < state.monitor.store.repos.len()
    {
        state.monitor.frozen_order = None;
        let removed = state.monitor.store.repos.remove(idx);
        let removed_snap = state.monitor.store.snapshots.remove(&removed.id);
        let title = removed.display_name().to_string();
        if state.monitor.detail_id.as_deref() == Some(removed.id.as_str()) {
            state.monitor.detail_id = None;
        }
        if let Err(err) = save_ui_store(state) {
            state.toast(ToastKind::Error, err);
        } else {
            state.toast_undo(
                t_args(MsgKey::MonitorToastDeleted, &[&title]),
                UndoPayload::RestoreTrackedRepo {
                    index: idx,
                    repo: Box::new(removed),
                    snapshot: removed_snap.map(Box::new),
                },
            );
        }
    }
}

fn render_empty_state(ui: &mut Ui<'_>, p: &CandyPalette, state: &mut UiState) {
    let mut scan_local = false;
    let mut pick_exe = false;

    l1_card(ui, p, |ui| {
        ui.column()
            .w_fill()
            .py(48.0)
            .px(24.0)
            .items_center()
            .gap(10.0)
            .body(|ui| {
                ui.row()
                    .w(42.0)
                    .h(42.0)
                    .rounded(R_CTRL)
                    .bg(if p.dark { p.l2 } else { p.l0 })
                    .border(1.0, p.outline)
                    .items_center()
                    .justify_center()
                    .body(|ui| {
                        ui.icon(IconName::Download).size(20.0).text_color(p.text3);
                    });

                ui.text(crate::t_str(MsgKey::MonitorEmptyTitle))
                    .text_size(FS_BODY)
                    .font_semibold()
                    .text_color(p.text1);

                ui.text(crate::t_str(MsgKey::MonitorEmptyDesc))
                    .text_size(FS_CTRL)
                    .text_color(p.text2);

                ui.row().items_center().gap(8.0).pt(6.0).body(|ui| {
                    if ui
                        .button(t_pub(MsgKey::MonitorEmptyScanLocal))
                        .small()
                        .icon(IconName::Search)
                        .clicked()
                    {
                        scan_local = true;
                    }
                    if ui
                        .button(t_pub(MsgKey::MonitorEmptyPickExe))
                        .small()
                        .icon(IconName::FolderOpen)
                        .clicked()
                    {
                        pick_exe = true;
                    }
                });
            });
    });

    if scan_local {
        open_add_drawer(state, MonitorAddMode::Scan);
    }
    if pick_exe {
        crate::ui::prepare_file_dialog(ui, state);
        let dlg = FileDialog::open_file()
            .title(t_pub(MsgKey::MonitorBrowseExeTitle))
            .filter(t_pub(MsgKey::MonitorFilterExe), &["exe"])
            .filter(t_pub(MsgKey::MonitorFilterAllFiles), &["*"]);
        ui.show_file_dialog("monitor_empty_pick_exe", dlg);
    }
}

// ============================================================================
// Helpers
// ============================================================================

pub(super) fn ensure_exe_icon(state: &mut UiState, path: &str) {
    let key = path.to_ascii_lowercase();
    if state.monitor.exe_icons.contains_key(&key) {
        return;
    }
    let mut tmp_cache: HashMap<String, Option<cpui::Bitmap>> = HashMap::new();
    let bmp = crate::ctx::inspect::extract_icon_from_spec(path, &mut tmp_cache);
    let (light_g, dark_g) = bmp
        .as_ref()
        .map(crate::ctx::inspect::classify_icon_luma)
        .unwrap_or((false, false));
    state.monitor.exe_icons.insert(key, (bmp, light_g, dark_g));
}

pub(super) fn status_badge(status: MonitorStatus) -> (String, TagTone) {
    match status {
        MonitorStatus::UpdateAvailable => (t_pub(MsgKey::MonitorStatusUpdate), TagTone::Primary),
        MonitorStatus::NewCommits => (t_pub(MsgKey::MonitorStatusCommits), TagTone::Primary),
        MonitorStatus::UpToDate => (t_pub(MsgKey::MonitorStatusLatest), TagTone::Success),
        MonitorStatus::WatchOnly => (t_pub(MsgKey::MonitorStatusWatch), TagTone::Neutral),
        MonitorStatus::Uncomparable => (t_pub(MsgKey::MonitorStatusUncomparable), TagTone::Warning),
        MonitorStatus::CheckFailed => (t_pub(MsgKey::MonitorStatusFailed), TagTone::Error),
        MonitorStatus::Unchecked => (t_pub(MsgKey::MonitorStatusUnchecked), TagTone::Neutral),
    }
}

pub(super) fn version_source_label(src: VersionSource) -> Option<String> {
    match src {
        VersionSource::None => None,
        VersionSource::PeVersion => Some(t_pub(MsgKey::MonitorSrcExe)),
        VersionSource::PluginJson => Some(t_pub(MsgKey::MonitorSrcPlugin)),
        VersionSource::PackageJson => Some(t_pub(MsgKey::MonitorSrcPackage)),
        VersionSource::GitHead => Some(t_pub(MsgKey::MonitorSrcGit)),
        VersionSource::ManifestJson | VersionSource::CargoToml | VersionSource::PyprojectToml => {
            Some(t_pub(MsgKey::MonitorSrcManifest))
        }
        VersionSource::SkillLock => Some(t_pub(MsgKey::MonitorVerSrcSkillLock)),
        VersionSource::WellKnown => Some(t_pub(MsgKey::MonitorVerSrcWellKnown)),
        VersionSource::Manual => Some(t_pub(MsgKey::MonitorSrcManual)),
    }
}

pub(super) fn format_version_summary(
    repo: &TrackedRepo,
    snap: Option<&RepoSnapshot>,
    status: MonitorStatus,
) -> String {
    if repo.is_well_known_suite() {
        let total = snap
            .map(|s| s.suite_skills.len())
            .filter(|&n| n > 0)
            .or_else(|| {
                repo.detected_version
                    .as_deref()
                    .and_then(|v| v.parse::<usize>().ok())
            })
            .unwrap_or(0);
        let updated = snap
            .map(|s| s.suite_skills.iter().filter(|e| e.updated).count())
            .unwrap_or(0);
        if updated > 0 {
            return t_args(
                MsgKey::MonitorSuiteSummaryUpd,
                &[&total.to_string(), &updated.to_string()],
            );
        }
        return t_args(MsgKey::MonitorSuiteSummaryOk, &[&total.to_string()]);
    }

    if repo.is_skill() {
        let local_ver = repo.effective_local_version().map(ToString::to_string);
        let local_hash = repo
            .detected_digest
            .as_deref()
            .or(repo.detected_commit.as_deref())
            .map(|s| s.chars().take(7).collect::<String>());
        let remote_hash = snap.and_then(|s| {
            s.remote_skill_hash
                .as_deref()
                .or(s.last_commit_sha.as_deref())
                .map(|h| h.chars().take(7).collect::<String>())
        });
        let upd_txt = t_pub(MsgKey::MonitorSkillContentUpdated);
        return if status.is_updatable() {
            match (local_ver, local_hash, remote_hash) {
                (Some(v), _, _) => format!("{v} · {upd_txt}"),
                (None, Some(lh), Some(rh)) => format!("{lh} → {rh}"),
                (None, Some(lh), None) => format!("{lh} · {upd_txt}"),
                _ => upd_txt,
            }
        } else {
            local_ver.or(local_hash).unwrap_or_else(|| "—".to_string())
        };
    }

    let local_str = repo
        .effective_local_version()
        .map(version_compare::display_version_short)
        .map(ToString::to_string)
        .or_else(|| {
            repo.detected_commit
                .as_deref()
                .map(|s| s.chars().take(7).collect::<String>())
        });

    let remote_str = snap.and_then(|s| {
        if let Some(rel) = &s.latest_release {
            Some(version_compare::display_version_short(&rel.comparable_version()).to_string())
        } else {
            s.last_commit_sha
                .as_deref()
                .map(|sha| sha.chars().take(7).collect::<String>())
        }
    });

    if repo.target_kind == TargetKind::WatchOnly {
        return remote_str.unwrap_or_else(|| "—".to_string());
    }

    match (local_str, remote_str) {
        (Some(l), Some(r)) if status.is_updatable() => format!("{l} → {r}"),
        (Some(l), _) => l,
        (None, Some(r)) => format!("— → {r}"),
        (None, None) => "—".to_string(),
    }
}

pub(crate) fn format_bytes(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    let b = bytes as f64;
    if b >= GB {
        format!("{:.2} GB", b / GB)
    } else if b >= MB {
        format!("{:.1} MB", b / MB)
    } else if b >= KB {
        format!("{:.0} KB", b / KB)
    } else {
        format!("{bytes} B")
    }
}

pub(super) fn format_date_short(iso: &str) -> String {
    iso.get(0..10).unwrap_or(iso).to_string()
}

pub(super) fn format_stars(stars: u64) -> String {
    if stars >= 1000 {
        format!("★ {:.1}k", stars as f64 / 1000.0)
    } else {
        format!("★ {stars}")
    }
}
