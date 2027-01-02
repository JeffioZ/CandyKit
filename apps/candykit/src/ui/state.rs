//! Shared UI state, navigation pages, drawers, dialogs, and toast queue.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use candykit_core::agent_usage as core_agents;
use candykit_core::automation as auto;
use candykit_core::ctx_menu as core_ctx;
use candykit_core::hosts as core_hosts;
use candykit_core::repo_monitor as core_mon;

use crate::automation::processes::PickItem;
use crate::selfupdate::UpdateOffer;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Page {
    #[default]
    Home,
    Power,
    Auto,
    Theme,
    Hud,
    Startup,
    Ctx,
    Agents,
    Monitor,
    Hosts,
    Settings,
}

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub enum ThemeSubTab {
    #[default]
    Schedule,
    Appearance,
}

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub enum CtxSubTab {
    #[default]
    Manage,
    NewMenu,
    SendTo,
    Enhance,
    Rules,
}

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub enum NewMenuFilter {
    #[default]
    All,
    System,
    ThirdParty,
    Custom,
    Disabled,
    Broken,
}

#[derive(Default)]
pub struct AddNewMenuDrawer {
    pub ext: String,
    pub name: String,
    pub use_template: bool,
    pub template_path: String,
    pub error: Option<String>,
    pub closing: bool,
}

impl AddNewMenuDrawer {
    pub fn is_dirty(&self) -> bool {
        !self.ext.trim().is_empty()
            || !self.name.trim().is_empty()
            || !self.template_path.trim().is_empty()
    }
}

#[derive(Default)]
pub struct AddSendToDrawer {
    pub name: String,
    pub target_path: String,
    pub args: String,
    pub is_folder: bool,
    pub error: Option<String>,
    pub closing: bool,
}

impl AddSendToDrawer {
    pub fn is_dirty(&self) -> bool {
        !self.name.trim().is_empty()
            || !self.target_path.trim().is_empty()
            || !self.args.trim().is_empty()
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub enum CtxViewFilter {
    #[default]
    All,
    ThirdParty,
    Modern,
    Disabled,
    Broken,
}

pub enum CtxMgrOpResult {
    AppliedHklm {
        patches: Vec<crate::ctx::manager::PendingHklmPatch>,
        startup_keys: Vec<String>,
        result: Result<(), String>,
    },
    DeletedEntry {
        id: String,
        title: String,
        result: Result<bool, String>,
    },
    RestoredDefaultNewMenu {
        result: Result<(), String>,
    },
    DeletedCustomNewMenu {
        ext: String,
        result: Result<(), String>,
    },
}

/// Cached state for the Windows Context Menu Manager (`菜单管理`) tab.
pub struct CtxManagerState {
    pub loaded: bool,
    pub scanning: bool,
    pub op_busy: bool,
    pub pending_close_drawer: bool,
    pub items: Vec<crate::ctx::manager::ManagedEntry>,
    pub items_version: u64,
    pub scene: candykit_core::ctx_catalog::SceneFilter,
    pub view_filter: CtxViewFilter,
    pub query: String,
    /// Original `(mode, title)` before the user edited an item in this session,
    /// so `还原修改` only lights up for actual user modifications.
    pub modified_originals: BTreeMap<String, (candykit_core::ctx_catalog::DisplayMode, String)>,
    pub pending_hklm: Vec<crate::ctx::manager::PendingHklmPatch>,
    pub needs_explorer_refresh: bool,
    pub selected_id: Option<String>,
    pub edit_title_buf: String,
    pub sheet_closing: bool,
    pub pending_tab: Option<CtxSubTab>,
    pub pending_delete_id: Option<String>,
    /// Dedicated New Menu (`ShellNew`) tab state.
    pub new_query: String,
    pub new_filter: NewMenuFilter,
    pub keep_custom_on_restore: bool,
    pub restore_new_modal_open: bool,
    pub pending_delete_custom: Option<(String, String, bool)>,
    pub add_new_drawer: Option<AddNewMenuDrawer>,
    /// Dedicated Send To (`SendTo`) tab state.
    pub sendto_query: String,
    pub sendto_filter: NewMenuFilter,
    pub keep_custom_sendto_on_restore: bool,
    pub restore_sendto_modal_open: bool,
    pub pending_delete_custom_sendto: Option<(String, String)>,
    pub add_sendto_drawer: Option<AddSendToDrawer>,
    /// On-demand extension-specific context menu scan (`ByExtension` scene).
    pub ext_query: String,
    pub ext_scanned_for: String,
    pub ext_scanning: bool,
    pub ext_items: Vec<crate::ctx::manager::ManagedEntry>,
    pub options_drawer_open: bool,
    /// Lazy icon cache for Custom Rules (`自定义规则`) keyed by icon spec or command.
    pub rule_icons: std::collections::HashMap<String, (Option<cpui::Bitmap>, bool, bool)>,
}

impl Default for CtxManagerState {
    fn default() -> Self {
        Self {
            loaded: false,
            scanning: false,
            op_busy: false,
            pending_close_drawer: false,
            items: Vec::new(),
            items_version: 0,
            scene: candykit_core::ctx_catalog::SceneFilter::All,
            view_filter: CtxViewFilter::All,
            query: String::new(),
            modified_originals: BTreeMap::new(),
            pending_hklm: Vec::new(),
            needs_explorer_refresh: false,
            selected_id: None,
            edit_title_buf: String::new(),
            sheet_closing: false,
            pending_tab: None,
            pending_delete_id: None,
            new_query: String::new(),
            new_filter: NewMenuFilter::All,
            keep_custom_on_restore: true,
            restore_new_modal_open: false,
            pending_delete_custom: None,
            add_new_drawer: None,
            sendto_query: String::new(),
            sendto_filter: NewMenuFilter::All,
            keep_custom_sendto_on_restore: true,
            restore_sendto_modal_open: false,
            pending_delete_custom_sendto: None,
            add_sendto_drawer: None,
            ext_query: String::new(),
            ext_scanned_for: String::new(),
            ext_scanning: false,
            ext_items: Vec::new(),
            options_drawer_open: false,
            rule_icons: std::collections::HashMap::new(),
        }
    }
}

impl CtxManagerState {
    /// Looks up a managed entry across both global `items` and on-demand `ext_items`.
    pub fn find_entry(&self, id: &str) -> Option<&crate::ctx::manager::ManagedEntry> {
        self.items
            .iter()
            .find(|e| e.id == id)
            .or_else(|| self.ext_items.iter().find(|e| e.id == id))
    }

    /// Returns true if the Context Menu Manager detail drawer is open on a
    /// classic entry with an unapplied rename draft.
    pub fn has_dirty_rename(&self) -> bool {
        if self.sheet_closing {
            return false;
        }
        let Some(sel_id) = self.selected_id.as_deref() else {
            return false;
        };
        let Some(entry) = self.find_entry(sel_id) else {
            return false;
        };
        if entry.kind != candykit_core::ctx_catalog::EntryKind::Classic {
            return false;
        }
        let eff_title = self
            .pending_hklm
            .iter()
            .find(|p| p.id == entry.id)
            .map_or(entry.title.as_str(), |p| p.title.as_str());
        self.edit_title_buf.trim() != eff_title
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub enum StartupSubTab {
    #[default]
    Apps,
    Tasks,
    Services,
}

#[derive(Clone, PartialEq, Eq)]
pub enum StartupDetailTarget {
    App(String),
    Task(String),
    Service(String),
}

#[derive(Default)]
pub struct AddStartupDrawer {
    pub name: String,
    pub command: String,
    pub loc_idx: usize,
    pub error: Option<String>,
    pub closing: bool,
}

impl AddStartupDrawer {
    pub fn is_dirty(&self) -> bool {
        !self.name.trim().is_empty() || !self.command.trim().is_empty()
    }
}

pub enum StartupOpResult {
    AppliedBatch {
        count: usize,
        result: Result<(), String>,
    },
    RunTaskNow {
        name: String,
        result: Result<(), String>,
    },
}

#[derive(Default)]
pub struct ServiceFilterCache {
    pub version: u64,
    pub query: String,
    pub start_type_idx: usize,
    pub hide_ms: bool,
    pub state_idx: usize,
    pub total_cnt: usize,
    pub run_cnt: usize,
    pub filtered: Vec<usize>,
    pub valid: bool,
}

pub struct StartupUiState {
    pub loaded: bool,
    pub scanning: bool,
    pub op_busy: bool,
    pub snapshot: crate::startup::StartupSnapshot,
    pub snapshot_version: u64,
    pub svc_cache: ServiceFilterCache,
    pub tab: StartupSubTab,
    pub app_query: String,
    pub app_loc_idx: usize,
    pub app_status_idx: usize,
    pub task_query: String,
    pub task_trigger_idx: usize,
    pub task_status_idx: usize,
    pub task_hide_ms: bool,
    pub svc_query: String,
    pub svc_state_idx: usize,
    pub svc_start_type_idx: usize,
    pub svc_hide_ms: bool,
    pub pending_ops: BTreeMap<String, crate::startup::PendingStartupOp>,
    pub detail: Option<StartupDetailTarget>,
    pub detail_closing: bool,
    pub add_drawer: Option<AddStartupDrawer>,
    pub pending_delete_app_id: Option<String>,
    pub pending_ms_svc_op: Option<(String, String, crate::startup::PendingStartupOp)>,
}

impl Default for StartupUiState {
    fn default() -> Self {
        Self {
            loaded: false,
            scanning: false,
            op_busy: false,
            snapshot: crate::startup::StartupSnapshot::default(),
            snapshot_version: 0,
            svc_cache: ServiceFilterCache::default(),
            tab: StartupSubTab::Apps,
            app_query: String::new(),
            app_loc_idx: 0,
            app_status_idx: 0,
            task_query: String::new(),
            task_trigger_idx: 0,
            task_status_idx: 0,
            task_hide_ms: true,
            svc_query: String::new(),
            svc_state_idx: 0,
            svc_start_type_idx: 0,
            svc_hide_ms: true,
            pending_ops: BTreeMap::new(),
            detail: None,
            detail_closing: false,
            add_drawer: None,
            pending_delete_app_id: None,
            pending_ms_svc_op: None,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub enum MonitorFilter {
    #[default]
    All,
    Updatable,
    Latest,
    Error,
}

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub enum MonitorAddMode {
    #[default]
    Scan,
    Manual,
}

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub enum MonitorSettingsTab {
    #[default]
    General,
    Network,
}

#[derive(Clone)]
pub struct MonitorAddDrawer {
    pub editing_id: Option<String>,
    pub add_mode: MonitorAddMode,
    pub source_kind: core_mon::SourceKind,
    pub target_kind: core_mon::TargetKind,
    pub local_path: String,
    pub repo_input: String,
    pub npm_input: String,
    pub note_name: String,
    pub manual_version_on: bool,
    pub manual_version: String,
    pub include_prerelease: bool,
    pub track_commits_fallback: bool,
    /// Last path that was locally probed so typing/browsing triggers live preview.
    pub last_probed_path: String,
    pub last_probed_kind: core_mon::TargetKind,
    pub detected: crate::monitor::detector::DetectedLocalInfo,
    /// Async GitHub repository recommendation based on EXE / folder name.
    pub suggesting: bool,
    pub last_suggested_query: String,
    pub suggestions: Vec<crate::github::api::RepoSuggestion>,
    pub repo_auto_filled: bool,
    /// Initial snapshot for dirty-check.
    pub init_source_kind: core_mon::SourceKind,
    pub init_kind: core_mon::TargetKind,
    pub init_path: String,
    pub init_repo: String,
    pub init_npm: String,
    pub init_name: String,
    pub init_manual_on: bool,
    pub init_manual_ver: String,
    pub init_pre: bool,
    pub init_git_commit: bool,
    pub error: Option<String>,
    pub closing: bool,
}

impl MonitorAddDrawer {
    pub fn new_empty(kind: core_mon::TargetKind) -> Self {
        Self {
            editing_id: None,
            add_mode: MonitorAddMode::Scan,
            source_kind: core_mon::SourceKind::GitHub,
            target_kind: kind,
            local_path: String::new(),
            repo_input: String::new(),
            npm_input: String::new(),
            note_name: String::new(),
            manual_version_on: false,
            manual_version: String::new(),
            include_prerelease: true,
            track_commits_fallback: true,
            last_probed_path: String::new(),
            last_probed_kind: kind,
            detected: crate::monitor::detector::DetectedLocalInfo::default(),
            suggesting: false,
            last_suggested_query: String::new(),
            suggestions: Vec::new(),
            repo_auto_filled: false,
            init_source_kind: core_mon::SourceKind::GitHub,
            init_kind: kind,
            init_path: String::new(),
            init_repo: String::new(),
            init_npm: String::new(),
            init_name: String::new(),
            init_manual_on: false,
            init_manual_ver: String::new(),
            init_pre: true,
            init_git_commit: true,
            error: None,
            closing: false,
        }
    }

    pub fn from_existing(repo: &core_mon::TrackedRepo) -> Self {
        let manual_ver = repo.manual_version.clone().unwrap_or_default();
        let manual_on = !manual_ver.trim().is_empty();
        let note = if repo.auto_note {
            String::new()
        } else {
            repo.note_name.clone().unwrap_or_default()
        };
        let repo_input = if repo.source_kind == core_mon::SourceKind::GitHub {
            repo.slug()
        } else {
            String::new()
        };
        let npm_input = repo.npm_package.clone().unwrap_or_default();
        let detected =
            crate::monitor::detector::detect_local_target(repo.target_kind, &repo.local_path);
        Self {
            editing_id: Some(repo.id.clone()),
            add_mode: MonitorAddMode::Manual,
            source_kind: repo.source_kind,
            target_kind: repo.target_kind,
            local_path: repo.local_path.clone(),
            repo_input: repo_input.clone(),
            npm_input: npm_input.clone(),
            note_name: note.clone(),
            manual_version_on: manual_on,
            manual_version: manual_ver.clone(),
            include_prerelease: repo.include_prerelease,
            track_commits_fallback: repo.track_commits_fallback,
            last_probed_path: repo.local_path.clone(),
            last_probed_kind: repo.target_kind,
            detected,
            suggesting: false,
            last_suggested_query: String::new(),
            suggestions: Vec::new(),
            repo_auto_filled: false,
            init_source_kind: repo.source_kind,
            init_kind: repo.target_kind,
            init_path: repo.local_path.clone(),
            init_repo: repo_input,
            init_npm: npm_input,
            init_name: note,
            init_manual_on: manual_on,
            init_manual_ver: manual_ver,
            init_pre: repo.include_prerelease,
            init_git_commit: repo.track_commits_fallback,
            error: None,
            closing: false,
        }
    }

    pub fn is_dirty(&self) -> bool {
        if self.editing_id.is_none() {
            // In Add mode, simply switching target-type/source tabs without typing anything
            // should not trigger a "Discard unsaved changes?" confirmation.
            return !self.local_path.trim().is_empty()
                || !self.repo_input.trim().is_empty()
                || !self.npm_input.trim().is_empty()
                || !self.note_name.trim().is_empty()
                || (self.manual_version_on && !self.manual_version.trim().is_empty());
        }
        self.source_kind != self.init_source_kind
            || self.target_kind != self.init_kind
            || self.local_path != self.init_path
            || self.repo_input != self.init_repo
            || self.npm_input != self.init_npm
            || self.note_name != self.init_name
            || self.manual_version_on != self.init_manual_on
            || self.manual_version != self.init_manual_ver
            || self.include_prerelease != self.init_pre
            || self.track_commits_fallback != self.init_git_commit
    }
}

pub struct InstalledAppScanItem {
    pub candidate: crate::monitor::detector::InstalledAppCandidate,
    pub selected: bool,
    pub already_tracked: bool,
}

pub struct AiAddonScanItem {
    pub candidate: crate::monitor::detector::AiToolAddonCandidate,
    pub selected: bool,
    pub already_tracked: bool,
}

pub struct NpmPackageScanItem {
    pub candidate: crate::monitor::detector::NpmPackageCandidate,
    pub selected: bool,
    pub already_tracked: bool,
}

pub struct AiAddonScanModal {
    pub scanning: bool,
    pub query: String,
    pub apps: Vec<InstalledAppScanItem>,
    pub items: Vec<AiAddonScanItem>,
    pub npm_items: Vec<NpmPackageScanItem>,
}

pub struct ActiveAssetDownload {
    pub repo_id: String,
    pub asset_name: String,
    pub cancel: std::sync::Arc<std::sync::atomic::AtomicBool>,
    pub done_bytes: std::sync::Arc<std::sync::atomic::AtomicU64>,
    pub total_bytes: std::sync::Arc<std::sync::atomic::AtomicU64>,
}

#[derive(Default)]
pub struct MonitorUiState {
    pub loaded: bool,
    pub synced_revision: u64,
    pub checking: bool,
    pub checking_since: Option<Instant>,
    pub checking_single_id: Option<String>,
    pub last_open_check_at: Option<Instant>,
    pub store: core_mon::RepoMonitorStore,
    pub query: String,
    pub filter: MonitorFilter,
    /// Frozen grouped display order `(group, repo_ids)` held while `checking` is
    /// in flight so rows do not jump mid-check; cleared on completion or edits.
    pub frozen_order: Option<Vec<(candykit_core::repo_monitor::MonitorGroup, Vec<String>)>>,
    /// Filter/query snapshot that produced `frozen_order`; any change invalidates it.
    pub frozen_key: (MonitorFilter, String),
    pub add_drawer: Option<MonitorAddDrawer>,
    pub detail_id: Option<String>,
    pub detail_closing: bool,
    pub detail_show_local_path: bool,
    pub last_window_focused: bool,
    pub ai_scan_modal: Option<AiAddonScanModal>,
    /// Drawer 3: Global GitHub Network & Token drawer state.
    pub network_drawer_open: bool,
    pub network_drawer_closing: bool,
    pub settings_tab: MonitorSettingsTab,
    pub settings_nodes_expanded: bool,
    pub token_input: String,
    pub token_has_saved: bool,
    pub token_unreadable: bool,
    pub token_verifying: bool,
    pub token_username: Option<String>,
    pub custom_node_input: String,
    pub sub_url_input: String,
    pub sub_fetching: bool,
    /// In-place accelerated asset download state.
    pub active_download: Option<ActiveAssetDownload>,
    pub completed_downloads:
        std::collections::HashMap<(String, String), (std::path::PathBuf, Option<String>)>,
    /// Pending confirmation payload `(dir, file_count, total_bytes)` for clearing downloaded files.
    pub pending_clear_dl_dir: Option<(std::path::PathBuf, usize, u64)>,
    /// Lazy icon cache for tracked EXEs keyed by lowercase path.
    pub exe_icons: std::collections::HashMap<String, (Option<cpui::Bitmap>, bool, bool)>,
}

impl MonitorUiState {
    pub fn updatable_count(&self) -> usize {
        self.store.updatable_count()
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub enum HudSubTab {
    #[default]
    Keyboard,
    Mouse,
}

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub enum HudPreviewFocus {
    #[default]
    Lock,
    Key,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToastKind {
    Info,
    Success,
    Warning,
    Error,
}

#[derive(Clone)]
#[allow(clippy::enum_variant_names)]
pub enum UndoPayload {
    RestoreAutoRule {
        index: usize,
        rule: auto::Rule,
    },
    RestoreCtxRule {
        index: usize,
        rule: core_ctx::CtxRule,
    },
    RestoreHostsPreset {
        trash_id: String,
        preset: core_hosts::HostsPreset,
    },
    RestoreWallpaper {
        path: String,
        light_was: bool,
        dark_was: bool,
    },
    RestoreTrackedRepo {
        index: usize,
        repo: Box<core_mon::TrackedRepo>,
        snapshot: Option<Box<core_mon::RepoSnapshot>>,
    },
}

pub struct PendingToast {
    pub kind: ToastKind,
    pub message: String,
    pub undo: Option<UndoPayload>,
}

/// Active update modal (shared 4-section skeleton for stable & prerelease).
#[derive(Clone)]
pub struct UpdateModal {
    pub version: String,
    pub prerelease: bool,
    pub offer: Option<UpdateOffer>,
    pub closing: bool,
}

/// Pending confirmation dialog payload.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ConfirmModal {
    RestoreDefaultAppearance,
    ResetSettings,
    Win11ClassicToggle(bool),
    DiscardAutoDrawer,
    DiscardCtxDrawer,
    DiscardCtxMgrDrawer,
    DiscardAddNewMenuDrawer,
    DiscardAddSendToDrawer,
    DiscardAddStartupDrawer,
    DiscardMonitorAddDrawer,
    ApplyPendingHklm,
    ApplyPendingStartup,
    RestoreAllManaged,
    DeleteManagedEntry,
    DeleteCustomNewMenu,
    DeleteCustomSendTo,
    DeleteStartupApp,
    ConfirmMsServiceOp,
    ClearMonitorDownloads,
}

/// Automation rule editor drawer + inline process picker subview.
pub struct AutoDrawer {
    /// `None` when creating a new rule; `Some(id)` when editing an existing rule.
    pub editing_id: Option<String>,
    pub draft: auto::Rule,
    pub initial_draft: auto::Rule,
    pub previous: Option<auto::Rule>,
    pub error: Option<String>,
    /// Inline Process Picker subview inside the same drawer.
    pub picker_open: bool,
    pub picker_query: String,
    pub picker_items: Vec<PickItem>,
    pub picker_cached_query: String,
    pub picker_cached_indices: Vec<usize>,
    pub picker_cache_dirty: bool,
    pub picker_backup: Vec<auto::ProcessTarget>,
    pub picker_loading: bool,
    pub picker_error: Option<String>,
    pub picker_flip: bool,
    pub closing: bool,
}

impl AutoDrawer {
    pub fn new(editing_id: Option<String>, mut draft: auto::Rule) -> Self {
        let trig_keys = crate::automation::rules::trigger_keys_for(&draft.action);
        if !trig_keys.contains(&draft.trigger.as_str()) {
            draft.trigger = trig_keys[0].to_string();
        }
        if draft.process_logic.is_empty() {
            draft.process_logic = auto::LOGIC_ANY.into();
        }
        if draft.blocked_policy.is_empty() {
            draft.blocked_policy = auto::BLOCKED_SKIP.into();
        }
        let initial_draft = draft.clone();
        let previous = editing_id.as_ref().map(|_| draft.clone());
        Self {
            editing_id,
            draft,
            initial_draft,
            previous,
            error: None,
            picker_open: false,
            picker_query: String::new(),
            picker_items: Vec::new(),
            picker_cached_query: String::new(),
            picker_cached_indices: Vec::new(),
            picker_cache_dirty: true,
            picker_backup: Vec::new(),
            picker_loading: false,
            picker_error: None,
            picker_flip: false,
            closing: false,
        }
    }

    pub fn is_dirty(&self) -> bool {
        self.draft != self.initial_draft
    }

    /// Rebuilds the filtered index list only when `picker_query` or `picker_items` changed,
    /// avoiding per-frame string lowercasing and full `PickItem` cloning.
    pub fn refresh_picker_cache(&mut self) {
        let query = self.picker_query.trim().to_lowercase();
        if !self.picker_cache_dirty && self.picker_cached_query == query {
            return;
        }
        self.picker_cached_indices.clear();
        for (i, item) in self.picker_items.iter().enumerate() {
            if query.is_empty()
                || item.name.to_lowercase().contains(&query)
                || item.description.to_lowercase().contains(&query)
            {
                self.picker_cached_indices.push(i);
            }
        }
        self.picker_cached_query = query;
        self.picker_cache_dirty = false;
    }
}

/// Context-menu rule editor drawer.
pub struct CtxDrawer {
    pub editing_id: Option<String>,
    pub draft: core_ctx::CtxRule,
    pub initial_draft: core_ctx::CtxRule,
    pub match_text: String,
    pub initial_match_text: String,
    pub advanced_open: bool,
    pub error: Option<String>,
    pub closing: bool,
}

impl CtxDrawer {
    pub fn new(editing_id: Option<String>, draft: core_ctx::CtxRule) -> Self {
        let match_text = draft.patterns.join(";");
        let initial_draft = draft.clone();
        let initial_match_text = match_text.clone();
        Self {
            editing_id,
            draft,
            initial_draft,
            match_text,
            initial_match_text,
            advanced_open: false,
            error: None,
            closing: false,
        }
    }

    pub fn is_dirty(&self) -> bool {
        self.draft != self.initial_draft || self.match_text != self.initial_match_text
    }
}

#[derive(Clone, Copy)]
pub struct TrayMenuPlacement {
    /// Initial logical hint for `Options::position` (single-DPI fast path).
    pub win_x: f32,
    pub win_y: f32,
    /// Exact physical pixel coordinates on the target monitor (mixed-DPI safe).
    pub x_px: i32,
    pub y_px: i32,
    pub dpi: u32,
}

pub struct TrayMenuState {
    pub placement: TrayMenuPlacement,
    pub had_focus: bool,
    pub chrome_dark: Option<bool>,
    /// Currently active (hovered or keyboard-selected) menu item index.
    pub active_idx: Option<usize>,
    /// True when `active_idx` was set via keyboard arrows (so pointer-out
    /// does not clear keyboard focus; pointer hover resets this to false).
    pub keyboard_nav: bool,
    /// When true, renders the in-place Hosts Manager preset toggle list.
    pub hosts_view: bool,
    pub agents_view: bool,
}

#[derive(Debug, Clone)]
pub struct HostsPresetDrawer {
    pub editing_id: Option<String>,
    pub title: String,
    pub source: core_hosts::HostsSourceKind,
    pub group: core_hosts::HostsGroupKind,
    pub url: String,
    pub refresh_interval: core_hosts::HostsRefreshInterval,
    pub domains_text: String,
    pub error: Option<String>,
    pub closing: bool,
}

impl HostsPresetDrawer {
    pub fn new_empty(source: core_hosts::HostsSourceKind) -> Self {
        Self {
            editing_id: None,
            title: String::new(),
            source,
            group: core_hosts::HostsGroupKind::Addon,
            url: String::new(),
            refresh_interval: core_hosts::HostsRefreshInterval::Hours6,
            domains_text: String::new(),
            error: None,
            closing: false,
        }
    }

    pub fn from_preset(preset: &core_hosts::HostsPreset) -> Self {
        let domains_text = preset
            .meta
            .domains
            .iter()
            .map(|d| d.domain.as_str())
            .collect::<Vec<_>>()
            .join("\n");
        Self {
            editing_id: Some(preset.meta.id.clone()),
            title: preset.meta.title.clone(),
            source: preset.meta.source,
            group: preset.meta.group,
            url: preset.meta.url.clone(),
            refresh_interval: preset.meta.refresh_interval,
            domains_text,
            error: None,
            closing: false,
        }
    }

    pub fn is_dirty(&self) -> bool {
        !self.title.trim().is_empty()
            || !self.url.trim().is_empty()
            || !self.domains_text.trim().is_empty()
    }
}

#[derive(Debug, Clone, Default)]
pub struct HostsUiState {
    pub loaded: bool,
    pub committed: Vec<core_hosts::HostsPreset>,
    pub draft: Vec<core_hosts::HostsPreset>,
    pub history: Vec<core_hosts::HostsHistoryEntry>,
    pub committed_trash: Vec<core_hosts::HostsTrashEntry>,
    pub trash: Vec<core_hosts::HostsTrashEntry>,
    /// Live external (non-managed) section of Windows system hosts currently on disk.
    pub live_system_external: Option<String>,
    pub last_sys_hosts_mtime: Option<std::time::SystemTime>,
    pub last_sys_hosts_probe: Option<Instant>,
    /// `None` selects "Current Hosts" (merged preview); `Some(id)` selects a single preset.
    pub selected_id: Option<String>,
    /// For DoH presets: `false` = domain status cards, `true` = generated hosts text.
    pub doh_view_text: bool,
    pub can_write_directly: bool,
    pub op_busy: bool,
    /// Suppresses `uac_bar` pop-up during silent direct-write applies (e.g. tray toggle / auto-apply).
    pub silent_applying: bool,
    /// Debounce deadline for auto-applying local editor edits in direct-write mode.
    pub auto_apply_deadline: Option<Instant>,
    pub refreshing: bool,
    pub refresh_started_at: Option<Instant>,
    pub settings_drawer_open: bool,
    pub settings_drawer_closing: bool,
    pub history_drawer_open: bool,
    pub history_drawer_closing: bool,
    pub trash_drawer_open: bool,
    pub trash_drawer_closing: bool,
    pub preset_drawer: Option<HostsPresetDrawer>,
    pub apply_modal_open: bool,
    pub apply_grant_check: bool,
    pub empty_trash_modal_open: bool,
}

impl HostsUiState {
    pub fn pending_count(&self) -> usize {
        if !self.loaded
            || self.silent_applying
            || (self.can_write_directly && self.auto_apply_deadline.is_some())
        {
            return 0;
        }
        core_hosts::count_draft_changes(&self.committed, &self.draft)
    }

    pub fn is_preset_dirty(&self, preset: &core_hosts::HostsPreset) -> bool {
        if !self.loaded
            || self.silent_applying
            || (self.can_write_directly && self.auto_apply_deadline.is_some())
        {
            return false;
        }
        self.committed
            .iter()
            .find(|c| c.meta.id == preset.meta.id)
            .is_none_or(|c| c != preset)
    }

    pub fn has_custom_presets(&self) -> bool {
        self.draft
            .iter()
            .any(|p| p.meta.source != core_hosts::HostsSourceKind::SystemBase)
    }
}

/// Commands delivered from the Win32 tray/hidden-window layer to `CandyKitApp`.
pub enum UiCmd {
    ShowMainWindow,
    HideMainWindow,
    OpenPage(Page),
    ToggleMainWindow,
    ShowTrayMenu {
        cursor_px: (i32, i32),
        work_area_px: (i32, i32, i32, i32),
        dpi: u32,
    },
    OpenCountdown(crate::ui::countdown::CountdownKind),
    CloseCountdown(crate::ui::countdown::CountdownKind),
    Refresh,
    ThemeChanged,
    OpenUpdateOffer(UpdateOffer),
    Toast {
        kind: ToastKind,
        message: String,
    },
    ReclaimIdleResources,
    Quit,
}

#[derive(Default)]
pub struct AgentUsageUiState {
    pub loaded: bool,
    pub refreshing: bool,
    pub last_manual_refresh: Option<Instant>,
    pub store: core_agents::AgentUsageStore,
    pub detected: crate::agent_usage::LocalDetection,
    pub detail_id: Option<core_agents::AgentProviderId>,
    pub detail_key: Option<String>,
    pub settings_drawer_open: bool,
    pub openrouter_input: String,
    pub deepseek_input: String,
    pub openrouter_saved: bool,
    pub deepseek_saved: bool,
    pub verifying_key: Option<core_agents::AgentProviderId>,
    pub key_error: Option<String>,
}

pub struct UiState {
    pub page: Page,
    pub theme_tab: ThemeSubTab,
    pub ctx_tab: CtxSubTab,
    pub hud_tab: HudSubTab,
    pub dark: bool,
    pub reduced_motion: bool,
    pub lang: candykit_core::i18n::Lang,
    /// Pending toasts emitted by pages or backend notifications.
    pub toasts: Vec<PendingToast>,
    /// Stack of undoable deletion payloads and creation times for `AppAction::Undo` / `Ctrl+Z`.
    pub undo_stack: Vec<(UndoPayload, Instant)>,
    /// Active automation drawer.
    pub auto_drawer: Option<AutoDrawer>,
    pub auto_filter_idx: usize,
    /// Active context-menu drawer.
    pub ctx_drawer: Option<CtxDrawer>,
    pub ctx_rules_filter_idx: usize,
    /// Context Menu Manager (`菜单管理`) tab state.
    pub ctx_mgr: CtxManagerState,
    /// Startup Apps, Scheduled Tasks, and Windows Services page state.
    pub startup: StartupUiState,
    /// Open-source Project Updates (GitHub) monitor page state.
    pub monitor: MonitorUiState,
    /// System Hosts Manager page state.
    pub hosts: HostsUiState,
    /// AI Agent Quota page state.
    pub agents: AgentUsageUiState,
    /// Open-source licenses right-side sheet.
    pub licenses_open: bool,
    /// HUD page live preview key (VK_CAPITAL / VK_NUMLOCK / VK_SCROLL) and on/off state.
    pub hud_preview_vk: i32,
    pub hud_preview_on: bool,
    pub hud_preview_focus: HudPreviewFocus,
    /// Active unified update modal (stable or prerelease).
    pub update_modal: Option<UpdateModal>,
    /// Whether user dismissed a stable update modal ("稍后再说") and wants the
    /// passive topbar update pill visible (prereleases NEVER set this!).
    pub show_stable_update_pill: bool,
    /// Active confirmation alert dialog.
    pub confirm_modal: Option<ConfirmModal>,
    /// Deferred page navigation waiting for a dirty-drawer discard confirmation.
    pub pending_nav: Option<Page>,
    /// Cached Windows sign-in autostart flag (avoids per-frame registry reads on Settings).
    pub autostart_enabled: Option<bool>,
    /// Pending Win32 dialog trigger flags consumed inside `ui()`.
    pub open_dialog_queue: Vec<&'static str>,
    pub close_dialog_queue: Vec<&'static str>,
    /// Cached cursor schemes list for the Appearance tab (refreshed on visit/install).
    pub cursor_schemes: Vec<String>,
    pub cursor_schemes_loaded: bool,
    /// Window HWND chrome tracking.
    pub hwnd_configured: bool,
    /// Cached Win32 HWND for `Window::MAIN` while alive (used to pre-cloak
    /// before re-showing a hidden window whose theme changed while hidden).
    pub main_hwnd: Option<isize>,
    /// Snaps `candy_theme_mix` to the target palette on the next frame without
    /// playing the 170ms cross-dissolve (used when unhiding after a theme flip).
    pub snap_theme_anim: bool,
    /// 2-frame DWM cloak gate on fresh window creation so Windows DWM never
    /// flashes an uninitialized white frame on dark-mode cold start.
    /// (`2` = cloak pre-show, `1` = force dark blit post-show, `0` = uncloak, `255` = idle)
    pub cloak_stage: u8,
    pub last_icon_sys_dark: Option<bool>,
    pub last_icon_dpi: Option<u32>,
    pub last_border_dark: Option<bool>,
    pub last_applied_pinned: Option<bool>,
    /// Whether the main window is pinned always-on-top.
    pub pinned: bool,
    /// True while a native OS `FileDialog` is open so we temporarily lower
    /// `HWND_TOPMOST` (preventing our pinned main window from covering the
    /// dialog) and restore it automatically when the main window re-enables.
    pub file_dialog_open: bool,
    pub file_dialog_saw_blur: bool,
    /// Which wallpaper side (`false` = light, `true` = dark) initiated Browse.
    pub browse_wallpaper_dark: bool,
    /// Last `(dark, reduced_motion, high_contrast)` theme tuple and `lang`
    /// locale synced onto `cpui` per window, so reopening a reclaimed window or
    /// rendering a secondary popup while `Window::MAIN` is hidden can never
    /// lose a pending theme/locale sync.
    pub main_theme_synced: Option<(bool, bool, bool)>,
    pub main_locale_synced: Option<candykit_core::i18n::Lang>,
    pub tray_theme_synced: Option<(bool, bool, bool)>,
    pub tray_locale_synced: Option<candykit_core::i18n::Lang>,
    pub idle_countdown_theme_synced: Option<(bool, bool, bool)>,
    pub idle_countdown_locale_synced: Option<candykit_core::i18n::Lang>,
    pub action_countdown_theme_synced: Option<(bool, bool, bool)>,
    pub action_countdown_locale_synced: Option<candykit_core::i18n::Lang>,
    /// Deferred language change applied atomically at the start of the next
    /// frame so the entire window switches together without a half-translated tear.
    pub pending_language: Option<String>,
    /// Animated light→dark blend progress (`0.0 = Light`, `1.0 = Dark`) for this frame.
    pub theme_t: f32,
    /// Latched on `navigate_to` so the page canvas resets scroll offset to 0.
    pub reset_scroll: bool,
    /// True when the active page's scroll container is scrolled past the top,
    /// driving the sticky-header divider and top fade scrim.
    pub page_scrolled: bool,
    /// Custom `cpui` tray right-click menu state while open.
    pub tray_menu: Option<TrayMenuState>,
    /// Chrome theme sync state for active `cpui` countdown popup windows.
    pub idle_countdown_chrome_dark: Option<bool>,
    pub action_countdown_chrome_dark: Option<bool>,
}

impl UiState {
    pub fn new(initial_pinned: bool) -> Self {
        let dark = crate::theme::is_dark();
        Self {
            page: Page::Home,
            theme_tab: ThemeSubTab::Schedule,
            ctx_tab: CtxSubTab::Manage,
            hud_tab: HudSubTab::Keyboard,
            dark,
            reduced_motion: !crate::popups::client_area_animations(),
            lang: crate::current_lang(),
            toasts: Vec::new(),
            undo_stack: Vec::new(),
            auto_drawer: None,
            auto_filter_idx: 0,
            ctx_drawer: None,
            ctx_rules_filter_idx: 0,
            ctx_mgr: CtxManagerState::default(),
            startup: StartupUiState::default(),
            monitor: MonitorUiState {
                store: crate::monitor::service::load_store(),
                loaded: true,
                ..Default::default()
            },
            hosts: HostsUiState::default(),
            agents: AgentUsageUiState::default(),
            licenses_open: false,
            hud_preview_vk: crate::popups::VK_CAPITAL,
            hud_preview_on: true,
            hud_preview_focus: HudPreviewFocus::Lock,
            update_modal: None,
            show_stable_update_pill: false,
            confirm_modal: None,
            pending_nav: None,
            autostart_enabled: None,
            open_dialog_queue: Vec::new(),
            close_dialog_queue: Vec::new(),
            cursor_schemes: Vec::new(),
            cursor_schemes_loaded: false,
            hwnd_configured: false,
            main_hwnd: None,
            snap_theme_anim: false,
            cloak_stage: 2,
            last_icon_sys_dark: None,
            last_icon_dpi: None,
            last_border_dark: None,
            last_applied_pinned: Some(initial_pinned),
            pinned: initial_pinned,
            file_dialog_open: false,
            file_dialog_saw_blur: false,
            browse_wallpaper_dark: false,
            main_theme_synced: None,
            main_locale_synced: None,
            tray_theme_synced: None,
            tray_locale_synced: None,
            idle_countdown_theme_synced: None,
            idle_countdown_locale_synced: None,
            action_countdown_theme_synced: None,
            action_countdown_locale_synced: None,
            pending_language: None,
            theme_t: if dark { 1.0 } else { 0.0 },
            reset_scroll: false,
            page_scrolled: false,
            tray_menu: None,
            idle_countdown_chrome_dark: None,
            action_countdown_chrome_dark: None,
        }
    }

    /// Returns true if an open rule/task drawer has unsaved edits or Context
    /// Menu Manager has queued HKLM changes / an active elevated operation.
    pub fn has_dirty_drawer(&self) -> bool {
        self.auto_drawer
            .as_ref()
            .is_some_and(|d| !d.closing && d.is_dirty())
            || self
                .ctx_drawer
                .as_ref()
                .is_some_and(|d| !d.closing && d.is_dirty())
            || self.ctx_mgr.has_dirty_rename()
            || self
                .ctx_mgr
                .add_new_drawer
                .as_ref()
                .is_some_and(|d| !d.closing && d.is_dirty())
            || self
                .startup
                .add_drawer
                .as_ref()
                .is_some_and(|d| !d.closing && d.is_dirty())
            || self
                .monitor
                .add_drawer
                .as_ref()
                .is_some_and(|d| !d.closing && d.is_dirty())
            || !self.ctx_mgr.pending_hklm.is_empty()
            || !self.startup.pending_ops.is_empty()
            || self.hosts.op_busy
            || self.hosts.pending_count() > 0
            || self.ctx_mgr.op_busy
            || self.startup.op_busy
            || self.hosts.op_busy
            || self
                .hosts
                .preset_drawer
                .as_ref()
                .is_some_and(|d| !d.closing && d.is_dirty())
    }

    /// Switches active page with rail-indicator glide, scroll reset, and
    /// automatic drawer dismissal. Prompts before discarding unsaved drawer edits.
    /// Queued HKLM context menu changes stay preserved across page switches.
    pub fn navigate_to(&mut self, next: Page) {
        if self.page == next {
            return;
        }
        if let Some(d) = self.auto_drawer.as_ref()
            && !d.closing
            && d.is_dirty()
        {
            self.pending_nav = Some(next);
            self.open_confirm(ConfirmModal::DiscardAutoDrawer);
            return;
        }
        if let Some(d) = self.ctx_drawer.as_ref()
            && !d.closing
            && d.is_dirty()
        {
            self.pending_nav = Some(next);
            self.open_confirm(ConfirmModal::DiscardCtxDrawer);
            return;
        }
        if self.ctx_mgr.has_dirty_rename() {
            self.pending_nav = Some(next);
            self.open_confirm(ConfirmModal::DiscardCtxMgrDrawer);
            return;
        }
        if let Some(d) = self.ctx_mgr.add_new_drawer.as_ref()
            && !d.closing
            && d.is_dirty()
        {
            self.pending_nav = Some(next);
            self.open_confirm(ConfirmModal::DiscardAddNewMenuDrawer);
            return;
        }
        if let Some(d) = self.ctx_mgr.add_sendto_drawer.as_ref()
            && !d.closing
            && d.is_dirty()
        {
            self.pending_nav = Some(next);
            self.open_confirm(ConfirmModal::DiscardAddSendToDrawer);
            return;
        }
        if let Some(d) = self.startup.add_drawer.as_ref()
            && !d.closing
            && d.is_dirty()
        {
            self.pending_nav = Some(next);
            self.open_confirm(ConfirmModal::DiscardAddStartupDrawer);
            return;
        }
        if let Some(d) = self.monitor.add_drawer.as_ref()
            && !d.closing
            && d.is_dirty()
        {
            self.pending_nav = Some(next);
            self.open_confirm(ConfirmModal::DiscardMonitorAddDrawer);
            return;
        }
        self.force_navigate_to(next);
    }

    /// Pops the newest undo payload that is still within `max_age`, discarding expired entries.
    pub fn pop_fresh_undo(&mut self, max_age: Duration) -> Option<UndoPayload> {
        let now = Instant::now();
        self.undo_stack
            .retain(|(_, created)| now.saturating_duration_since(*created) <= max_age);
        self.undo_stack.pop().map(|(payload, _)| payload)
    }

    /// Unconditionally switches active page and dismisses any open drawers.
    pub fn force_navigate_to(&mut self, next: Page) {
        if self.page == next {
            return;
        }
        self.pending_nav = None;
        self.undo_stack.clear();
        self.page = next;
        self.reset_scroll = true;
        self.page_scrolled = false;
        if next == Page::Settings {
            self.autostart_enabled = None;
        }
        if next == Page::Monitor {
            crate::ui::pages::monitor::on_enter_page(self);
        }
        if next == Page::Hosts {
            crate::ui::pages::hosts::on_enter_page(self);
        }
        if let Some(d) = self.auto_drawer.as_mut()
            && !d.closing
        {
            d.closing = true;
            self.close_dialog_queue.push("auto_drawer");
        }
        if let Some(d) = self.ctx_drawer.as_mut()
            && !d.closing
        {
            d.closing = true;
            self.close_dialog_queue.push("ctx_drawer");
        }
        if self.ctx_mgr.selected_id.is_some() && !self.ctx_mgr.sheet_closing {
            self.ctx_mgr.sheet_closing = true;
            self.close_dialog_queue.push("ctx_mgr_drawer");
        }
        if let Some(d) = self.ctx_mgr.add_new_drawer.as_mut()
            && !d.closing
        {
            d.closing = true;
            self.close_dialog_queue.push("add_new_menu_drawer");
        }
        if let Some(d) = self.ctx_mgr.add_sendto_drawer.as_mut()
            && !d.closing
        {
            d.closing = true;
            self.close_dialog_queue.push("add_sendto_drawer");
        }
        if self.ctx_mgr.options_drawer_open {
            self.ctx_mgr.options_drawer_open = false;
            self.close_dialog_queue.push("ctx_options_drawer");
        }
        if self.ctx_mgr.restore_new_modal_open {
            self.ctx_mgr.restore_new_modal_open = false;
            self.close_dialog_queue.push("restore_new_menu_modal");
        }
        if self.ctx_mgr.restore_sendto_modal_open {
            self.ctx_mgr.restore_sendto_modal_open = false;
            self.close_dialog_queue.push("restore_sendto_modal");
        }
        if self.startup.detail.is_some() && !self.startup.detail_closing {
            self.startup.detail_closing = true;
            self.close_dialog_queue.push("startup_detail_drawer");
        }
        if let Some(d) = self.startup.add_drawer.as_mut()
            && !d.closing
        {
            d.closing = true;
            self.close_dialog_queue.push("startup_add_drawer");
        }
        if let Some(d) = self.monitor.add_drawer.as_mut()
            && !d.closing
        {
            d.closing = true;
            self.close_dialog_queue.push("monitor_add_drawer");
        }
        if self.monitor.detail_id.is_some() && !self.monitor.detail_closing {
            self.monitor.detail_closing = true;
            self.close_dialog_queue.push("monitor_detail_drawer");
        }
        if self.monitor.network_drawer_open && !self.monitor.network_drawer_closing {
            self.monitor.network_drawer_closing = true;
            self.close_dialog_queue.push("monitor_network_drawer");
        }
        if self.hosts.settings_drawer_open && !self.hosts.settings_drawer_closing {
            self.hosts.settings_drawer_closing = true;
            self.close_dialog_queue.push("hosts_settings_drawer");
        }
        if self.hosts.history_drawer_open && !self.hosts.history_drawer_closing {
            self.hosts.history_drawer_closing = true;
            self.close_dialog_queue.push("hosts_history_drawer");
        }
        if self.hosts.trash_drawer_open && !self.hosts.trash_drawer_closing {
            self.hosts.trash_drawer_closing = true;
            self.close_dialog_queue.push("hosts_trash_drawer");
        }
        if let Some(d) = self.hosts.preset_drawer.as_mut()
            && !d.closing
        {
            d.closing = true;
            self.close_dialog_queue.push("hosts_preset_drawer");
        }
        if self.hosts.apply_modal_open {
            self.hosts.apply_modal_open = false;
            self.close_dialog_queue.push("hosts_apply_modal");
        }
        if self.hosts.empty_trash_modal_open {
            self.hosts.empty_trash_modal_open = false;
            self.close_dialog_queue.push("hosts_empty_trash_modal");
        }
        if self.licenses_open {
            self.licenses_open = false;
            self.close_dialog_queue.push("licenses_drawer");
        }
    }

    /// Releases transient caches when the app goes into deep tray idle.
    pub fn release_transient_caches(&mut self) {
        self.cursor_schemes.clear();
        self.cursor_schemes.shrink_to_fit();
        self.cursor_schemes_loaded = false;
        self.autostart_enabled = None;
        self.pending_nav = None;
        self.undo_stack.clear();
        self.undo_stack.shrink_to_fit();
        self.toasts.clear();
        self.toasts.shrink_to_fit();
        self.auto_drawer = None;
        self.ctx_drawer = None;
        self.ctx_mgr.selected_id = None;
        self.ctx_mgr.sheet_closing = false;
        self.ctx_mgr.add_new_drawer = None;
        self.ctx_mgr.add_sendto_drawer = None;
        self.ctx_mgr.options_drawer_open = false;
        self.ctx_mgr.restore_new_modal_open = false;
        self.ctx_mgr.restore_sendto_modal_open = false;
        self.ctx_mgr.pending_delete_id = None;
        self.ctx_mgr.pending_delete_custom = None;
        self.ctx_mgr.rule_icons.clear();
        self.ctx_mgr.rule_icons.shrink_to_fit();
        if self.ctx_mgr.pending_hklm.is_empty() {
            self.ctx_mgr.items.clear();
            self.ctx_mgr.items.shrink_to_fit();
            self.ctx_mgr.items_version = self.ctx_mgr.items_version.wrapping_add(1);
            self.ctx_mgr.loaded = false;
            self.ctx_mgr.scanning = false;
            let tasks = crate::app::AppRuntime::global().tasks();
            tasks.cancel(crate::ui::pages::ctx::SLOT_CTX_SCAN);
            tasks.cancel(crate::ui::pages::ctx::SLOT_CTX_EXT_SCAN);
        }
        self.startup.detail = None;
        self.startup.detail_closing = false;
        self.startup.add_drawer = None;
        self.startup.pending_delete_app_id = None;
        self.startup.pending_ms_svc_op = None;
        self.monitor.add_drawer = None;
        self.monitor.detail_id = None;
        self.monitor.detail_closing = false;
        self.monitor.ai_scan_modal = None;
        self.monitor.network_drawer_open = false;
        self.monitor.network_drawer_closing = false;
        self.monitor.token_input.clear();
        self.monitor.exe_icons.clear();
        self.monitor.exe_icons.shrink_to_fit();
        if self.startup.pending_ops.is_empty() {
            self.startup.snapshot = crate::startup::StartupSnapshot::default();
            self.startup.snapshot_version = self.startup.snapshot_version.wrapping_add(1);
            self.startup.svc_cache.valid = false;
            self.startup.svc_cache.filtered.clear();
            self.startup.loaded = false;
            self.startup.scanning = false;
            crate::app::AppRuntime::global()
                .tasks()
                .cancel(crate::ui::pages::startup::SLOT_STARTUP_SCAN);
        }
        self.hosts.settings_drawer_open = false;
        self.hosts.settings_drawer_closing = false;
        self.hosts.history_drawer_open = false;
        self.hosts.history_drawer_closing = false;
        self.hosts.trash_drawer_open = false;
        self.hosts.trash_drawer_closing = false;
        self.hosts.preset_drawer = None;
        self.hosts.apply_modal_open = false;
        self.hosts.empty_trash_modal_open = false;
        self.licenses_open = false;
        crate::ui::pages::hosts::clear_frame_cache();
        crate::ui::pages::monitor::clear_frame_cache();
        crate::ui::pages::ctx::clear_frame_caches();
        crate::ui::pages::startup::clear_frame_caches();
    }

    pub fn toast(&mut self, kind: ToastKind, message: impl Into<String>) {
        self.toasts.push(PendingToast {
            kind,
            message: message.into(),
            undo: None,
        });
    }

    pub fn toast_undo(&mut self, message: impl Into<String>, undo: UndoPayload) {
        self.toasts.push(PendingToast {
            kind: ToastKind::Info,
            message: message.into(),
            undo: Some(undo),
        });
    }

    pub fn open_auto_drawer(&mut self, editing_id: Option<String>, draft: auto::Rule) {
        self.ctx_drawer = None;
        self.auto_drawer = Some(AutoDrawer::new(editing_id, draft));
        self.open_dialog_queue.push("auto_drawer");
    }

    pub fn open_ctx_drawer(&mut self, editing_id: Option<String>, draft: core_ctx::CtxRule) {
        self.auto_drawer = None;
        self.ctx_drawer = Some(CtxDrawer::new(editing_id, draft));
        self.open_dialog_queue.push("ctx_drawer");
    }

    pub fn open_licenses_drawer(&mut self) {
        self.licenses_open = true;
        self.open_dialog_queue.push("licenses_drawer");
    }

    /// Marks that a native OS `FileDialog` has been launched so topmost mode
    /// temporarily yields until the dialog closes.
    pub fn mark_file_dialog_open(&mut self) {
        self.file_dialog_open = true;
        self.file_dialog_saw_blur = false;
        self.last_applied_pinned = None;
    }

    pub fn open_confirm(&mut self, kind: ConfirmModal) {
        self.confirm_modal = Some(kind);
        self.open_dialog_queue.push("confirm_modal");
    }

    pub fn open_update(&mut self, modal: UpdateModal) {
        self.update_modal = Some(modal);
        self.open_dialog_queue.push("update_modal");
    }
}
