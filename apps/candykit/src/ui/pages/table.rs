//! Single source of truth for CandyKit's 9 built-in pages.
//!
//! Navigation rail order, `Ctrl+1..9` shortcuts, topbar title, sticky
//! sub-toolbar, topbar status pill, viewport scrolling ownership, overlay
//! rendering, shortcut blocking, and background task dispatch are all derived
//! from [`PAGES`]. Adding or reordering a page only requires updating this table
//! and its page module.

use std::any::Any;

use candykit_core::i18n::MsgKey;
use cpui::{IconName, Ui};

use crate::ui::pages;
use crate::ui::state::{CtxSubTab, Page, UiState};
use crate::ui::tokens::CandyPalette;

pub(crate) type PageFn = fn(&mut Ui<'_>, &CandyPalette, &mut UiState);
pub(crate) type TaskFn = fn(&mut UiState, &str, Box<dyn Any + Send>) -> Option<Box<dyn Any + Send>>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum NavGroup {
    Overview,
    PowerAndAuto,
    Appearance,
    SystemTools,
    DevTools,
    Footer,
}

impl NavGroup {
    pub(crate) const fn label_key(self) -> Option<MsgKey> {
        match self {
            Self::Overview | Self::Footer => None,
            Self::PowerAndAuto => Some(MsgKey::NavGroupPowerAuto),
            Self::Appearance => Some(MsgKey::NavGroupAppearance),
            Self::SystemTools => Some(MsgKey::NavGroupSystem),
            Self::DevTools => Some(MsgKey::NavGroupDev),
        }
    }
}

pub(crate) struct PageSpec {
    pub(crate) page: Page,
    pub(crate) group: NavGroup,
    pub(crate) nav_label: MsgKey,
    pub(crate) title: MsgKey,
    pub(crate) icon: IconName,
    pub(crate) header: Option<PageFn>,
    pub(crate) topbar_pill: Option<PageFn>,
    pub(crate) render: PageFn,
    pub(crate) overlays: Option<PageFn>,
    pub(crate) overlay_open: fn(&UiState) -> bool,
    pub(crate) owns_scroll: fn(&UiState) -> bool,
    pub(crate) on_task: Option<TaskFn>,
}

fn no_overlay(_: &UiState) -> bool {
    false
}

fn no_own_scroll(_: &UiState) -> bool {
    false
}

fn always_own_scroll(_: &UiState) -> bool {
    true
}

fn power_topbar_pill(ui: &mut Ui<'_>, p: &CandyPalette, _state: &mut UiState) {
    pages::power::render_topbar_pill(ui, p);
}

fn auto_overlay_open(s: &UiState) -> bool {
    s.auto_drawer.is_some()
}

fn auto_on_task(
    state: &mut UiState,
    slot: &str,
    payload: Box<dyn Any + Send>,
) -> Option<Box<dyn Any + Send>> {
    if slot == pages::auto::SLOT_AUTO_PICKER {
        if let Ok(res) =
            payload.downcast::<Result<Vec<crate::automation::processes::PickItem>, String>>()
        {
            pages::auto::on_picker_finished(state, *res);
        }
        return None;
    }
    Some(payload)
}

fn startup_overlays(ui: &mut Ui<'_>, p: &CandyPalette, state: &mut UiState) {
    pages::startup_page::render_detail_drawer(ui, p, state);
    pages::startup_page::render_add_drawer(ui, p, state);
}

fn startup_overlay_open(s: &UiState) -> bool {
    s.startup.detail.is_some() || s.startup.add_drawer.is_some()
}

fn startup_on_task(
    state: &mut UiState,
    slot: &str,
    payload: Box<dyn Any + Send>,
) -> Option<Box<dyn Any + Send>> {
    match slot {
        pages::startup::SLOT_STARTUP_SCAN => {
            if let Ok(res) = payload.downcast::<(crate::startup::StartupSnapshot, bool)>() {
                let (snap, _show_toast) = *res;
                pages::startup::on_scan_finished(state, snap);
            }
            None
        }
        pages::startup::SLOT_STARTUP_OP => {
            if let Ok(res) = payload.downcast::<crate::ui::state::StartupOpResult>() {
                pages::startup::on_op_finished(state, *res);
            }
            None
        }
        _ => Some(payload),
    }
}

fn ctx_overlays(ui: &mut Ui<'_>, p: &CandyPalette, state: &mut UiState) {
    pages::ctx_page::render_drawer(ui, p, state);
    pages::ctx_page::render_manager_drawer(ui, p, state);
    pages::ctx_page::render_options_drawer(ui, p, state);
    pages::ctx_page::render_add_new_menu_drawer(ui, p, state);
    pages::ctx_page::render_restore_new_menu_modal(ui, p, state);
    pages::ctx_page::render_add_sendto_drawer(ui, p, state);
    pages::ctx_page::render_restore_sendto_modal(ui, p, state);
}

fn ctx_overlay_open(s: &UiState) -> bool {
    s.ctx_drawer.is_some()
        || s.ctx_mgr.selected_id.is_some()
        || s.ctx_mgr.add_new_drawer.is_some()
        || s.ctx_mgr.add_sendto_drawer.is_some()
        || s.ctx_mgr.options_drawer_open
        || s.ctx_mgr.restore_new_modal_open
        || s.ctx_mgr.restore_sendto_modal_open
}

fn ctx_owns_scroll(s: &UiState) -> bool {
    matches!(
        s.ctx_tab,
        CtxSubTab::Manage | CtxSubTab::NewMenu | CtxSubTab::SendTo
    )
}

fn ctx_on_task(
    state: &mut UiState,
    slot: &str,
    payload: Box<dyn Any + Send>,
) -> Option<Box<dyn Any + Send>> {
    match slot {
        pages::ctx::SLOT_CTX_SCAN => {
            if let Ok(res) = payload.downcast::<(Vec<crate::ctx::manager::ManagedEntry>, bool)>() {
                let (items, show_toast) = *res;
                pages::ctx::on_scan_finished(state, items, show_toast);
            }
            None
        }
        pages::ctx::SLOT_CTX_EXT_SCAN => {
            if let Ok(res) = payload.downcast::<(String, Vec<crate::ctx::manager::ManagedEntry>)>()
            {
                let (ext, items) = *res;
                pages::ctx::on_ext_scan_finished(state, ext, items);
            }
            None
        }
        pages::ctx::SLOT_CTX_OP => {
            if let Ok(res) = payload.downcast::<crate::ui::state::CtxMgrOpResult>() {
                crate::ui::modals::on_ctx_mgr_op_finished(state, *res);
            }
            None
        }
        _ => Some(payload),
    }
}

fn monitor_overlays(ui: &mut Ui<'_>, p: &CandyPalette, state: &mut UiState) {
    pages::monitor::render_add_drawer(ui, p, state);
    pages::monitor::render_detail_drawer(ui, p, state);
    pages::monitor::render_network_drawer(ui, p, state);
}

fn monitor_overlay_open(s: &UiState) -> bool {
    s.monitor.add_drawer.is_some() || s.monitor.detail_id.is_some() || s.monitor.network_drawer_open
}

fn monitor_on_task(
    state: &mut UiState,
    slot: &str,
    payload: Box<dyn Any + Send>,
) -> Option<Box<dyn Any + Send>> {
    match slot {
        pages::monitor::SLOT_MONITOR_CHECK_ALL => {
            if let Ok(res) =
                payload.downcast::<(Vec<crate::monitor::service::CheckRepoOutcome>, bool)>()
            {
                let (outcomes, show_toast) = *res;
                pages::monitor::on_check_all_finished(state, outcomes, show_toast);
            }
            None
        }
        pages::monitor::SLOT_MONITOR_CHECK_ONE => {
            if let Ok(res) = payload.downcast::<crate::monitor::service::CheckRepoOutcome>() {
                pages::monitor::on_check_one_finished(state, *res);
            }
            None
        }
        crate::monitor::scheduler::SLOT_MONITOR_BG_SYNC => {
            if let Ok(res) =
                payload.downcast::<Option<candykit_core::repo_monitor::RepoMonitorStore>>()
            {
                pages::monitor::on_bg_sync_finished(state, *res);
            }
            None
        }
        pages::monitor::SLOT_MONITOR_DOWNLOAD => {
            if let Ok(res) = payload.downcast::<pages::monitor::AssetDownloadResult>() {
                pages::monitor::on_download_finished(state, *res);
            }
            None
        }
        pages::monitor::SLOT_MONITOR_VERIFY_TOKEN => {
            if let Ok(res) =
                payload.downcast::<(Option<String>, crate::github::api::TokenValidation)>()
            {
                let (candidate, validation) = *res;
                pages::monitor::on_token_verified(state, candidate, validation);
            }
            None
        }
        pages::monitor::SLOT_MONITOR_SPEED_TEST => {
            if let Ok(res) = payload.downcast::<crate::github::accel::AccelRuntimeState>() {
                pages::monitor::on_speed_test_finished(state, *res);
            }
            None
        }
        pages::monitor::SLOT_MONITOR_FETCH_SUB => {
            if let Ok(res) =
                payload.downcast::<Result<Vec<candykit_core::repo_monitor::AccelNode>, String>>()
            {
                pages::monitor::on_sub_fetched(state, *res);
            }
            None
        }
        pages::monitor::SLOT_MONITOR_SUGGEST_REPO => {
            if let Ok(res) = payload.downcast::<(String, Vec<crate::github::api::RepoSuggestion>)>()
            {
                let (query, suggestions) = *res;
                pages::monitor::on_repo_suggested(state, query, suggestions);
            }
            None
        }
        pages::monitor::SLOT_MONITOR_LOCAL_SCAN => {
            if let Ok(res) = payload.downcast::<(
                Vec<crate::monitor::detector::InstalledAppCandidate>,
                Vec<crate::monitor::detector::AiToolAddonCandidate>,
                Vec<crate::monitor::detector::NpmPackageCandidate>,
            )>() {
                let (apps, addons, npm_pkgs) = *res;
                pages::monitor::on_local_scan_finished(state, apps, addons, npm_pkgs);
            }
            None
        }
        _ => Some(payload),
    }
}

fn settings_overlay_open(s: &UiState) -> bool {
    s.licenses_open
}

fn hosts_on_task(
    state: &mut UiState,
    slot: &str,
    payload: Box<dyn Any + Send>,
) -> Option<Box<dyn Any + Send>> {
    match slot {
        pages::hosts::SLOT_HOSTS_APPLY => {
            if let Ok(res) = payload.downcast::<pages::hosts::HostsApplyTaskResult>() {
                pages::hosts::on_apply_finished(state, *res);
            }
            None
        }
        pages::hosts::SLOT_HOSTS_REFRESH => {
            if let Ok(res) = payload.downcast::<pages::hosts::HostsRefreshTaskResult>() {
                pages::hosts::on_refresh_finished(state, *res);
            }
            None
        }
        pages::hosts::SLOT_HOSTS_ACL => {
            if let Ok(res) = payload.downcast::<pages::hosts::HostsAclTaskResult>() {
                pages::hosts::on_acl_finished(state, *res);
            }
            None
        }
        _ => Some(payload),
    }
}

fn agents_on_task(
    state: &mut UiState,
    slot: &str,
    payload: Box<dyn Any + Send>,
) -> Option<Box<dyn Any + Send>> {
    match slot {
        pages::agents::SLOT_AGENTS_REFRESH => {
            if let Ok(store) = payload.downcast::<candykit_core::agent_usage::AgentUsageStore>() {
                pages::agents::on_refresh_finished(state, *store);
            }
            None
        }
        pages::agents::SLOT_AGENTS_DETECT => {
            if let Ok(detected) = payload.downcast::<crate::agent_usage::LocalDetection>() {
                pages::agents::on_detect_finished(state, *detected);
            }
            None
        }
        pages::agents::SLOT_AGENTS_VERIFY_KEY => {
            if let Ok(res) = payload.downcast::<(
                candykit_core::agent_usage::AgentProviderId,
                Result<candykit_core::agent_usage::ProviderSnapshot, String>,
            )>() {
                let (id, outcome) = *res;
                pages::agents::on_key_verified(state, id, outcome);
            }
            None
        }
        _ => Some(payload),
    }
}

/// Ordered table of all 11 built-in pages (matches left rail, `Ctrl+1..0`, and `Ctrl+,` for Settings).
pub(crate) static PAGES: [PageSpec; 11] = [
    PageSpec {
        page: Page::Home,
        group: NavGroup::Overview,
        nav_label: MsgKey::NavHome,
        title: MsgKey::HomeTitle,
        icon: IconName::Modules,
        header: None,
        topbar_pill: Some(pages::home::render_topbar_pill),
        render: pages::home::render,
        overlays: None,
        overlay_open: no_overlay,
        owns_scroll: no_own_scroll,
        on_task: None,
    },
    PageSpec {
        page: Page::Power,
        group: NavGroup::PowerAndAuto,
        nav_label: MsgKey::PagePower,
        title: MsgKey::PagePower,
        icon: IconName::Zap,
        header: None,
        topbar_pill: Some(power_topbar_pill),
        render: pages::power::render,
        overlays: None,
        overlay_open: no_overlay,
        owns_scroll: no_own_scroll,
        on_task: None,
    },
    PageSpec {
        page: Page::Auto,
        group: NavGroup::PowerAndAuto,
        nav_label: MsgKey::PageAuto,
        title: MsgKey::PageAuto,
        icon: IconName::Repeat,
        header: Some(pages::auto_page::render_header),
        topbar_pill: None,
        render: pages::auto_page::render,
        overlays: Some(pages::auto_page::render_drawer),
        overlay_open: auto_overlay_open,
        owns_scroll: no_own_scroll,
        on_task: Some(auto_on_task),
    },
    PageSpec {
        page: Page::Theme,
        group: NavGroup::Appearance,
        nav_label: MsgKey::PageTheme,
        title: MsgKey::PageTheme,
        icon: IconName::Contrast,
        header: Some(pages::theme_page::render_header),
        topbar_pill: None,
        render: pages::theme_page::render,
        overlays: None,
        overlay_open: no_overlay,
        owns_scroll: no_own_scroll,
        on_task: None,
    },
    PageSpec {
        page: Page::Hud,
        group: NavGroup::Appearance,
        nav_label: MsgKey::PageHud,
        title: MsgKey::PageHud,
        icon: IconName::Keyboard,
        header: Some(pages::hud_page::render_header),
        topbar_pill: None,
        render: pages::hud_page::render,
        overlays: None,
        overlay_open: no_overlay,
        owns_scroll: no_own_scroll,
        on_task: None,
    },
    PageSpec {
        page: Page::Startup,
        group: NavGroup::SystemTools,
        nav_label: MsgKey::PageStartup,
        title: MsgKey::PageStartup,
        icon: IconName::Rocket,
        header: Some(pages::startup_page::render_header),
        topbar_pill: None,
        render: pages::startup_page::render,
        overlays: Some(startup_overlays),
        overlay_open: startup_overlay_open,
        owns_scroll: always_own_scroll,
        on_task: Some(startup_on_task),
    },
    PageSpec {
        page: Page::Ctx,
        group: NavGroup::SystemTools,
        nav_label: MsgKey::PageCtx,
        title: MsgKey::PageCtx,
        icon: IconName::Menu,
        header: Some(pages::ctx_page::render_header),
        topbar_pill: None,
        render: pages::ctx_page::render,
        overlays: Some(ctx_overlays),
        overlay_open: ctx_overlay_open,
        owns_scroll: ctx_owns_scroll,
        on_task: Some(ctx_on_task),
    },
    PageSpec {
        page: Page::Agents,
        group: NavGroup::DevTools,
        nav_label: MsgKey::PageAgents,
        title: MsgKey::PageAgents,
        icon: IconName::Sparkle,
        header: Some(pages::agents::render_header),
        topbar_pill: Some(pages::agents::render_topbar_pill),
        render: pages::agents::render,
        overlays: Some(pages::agents::render_overlays),
        overlay_open: pages::agents::overlay_open,
        owns_scroll: no_own_scroll,
        on_task: Some(agents_on_task),
    },
    PageSpec {
        page: Page::Monitor,
        group: NavGroup::DevTools,
        nav_label: MsgKey::PageMonitor,
        title: MsgKey::PageMonitor,
        icon: IconName::Download,
        header: Some(pages::monitor::render_header),
        topbar_pill: Some(pages::monitor::render_topbar_pill),
        render: pages::monitor::render,
        overlays: Some(monitor_overlays),
        overlay_open: monitor_overlay_open,
        owns_scroll: no_own_scroll,
        on_task: Some(monitor_on_task),
    },
    PageSpec {
        page: Page::Hosts,
        group: NavGroup::DevTools,
        nav_label: MsgKey::PageHosts,
        title: MsgKey::PageHosts,
        icon: IconName::Globe,
        header: Some(pages::hosts::render_header),
        topbar_pill: None,
        render: pages::hosts::render,
        overlays: Some(pages::hosts::render_overlays),
        overlay_open: pages::hosts::overlay_open,
        owns_scroll: always_own_scroll,
        on_task: Some(hosts_on_task),
    },
    PageSpec {
        page: Page::Settings,
        group: NavGroup::Footer,
        nav_label: MsgKey::PageSettings,
        title: MsgKey::PageSettings,
        icon: IconName::Gear,
        header: None,
        topbar_pill: None,
        render: pages::settings_page::render,
        overlays: Some(pages::settings_page::render_licenses_drawer),
        overlay_open: settings_overlay_open,
        owns_scroll: no_own_scroll,
        on_task: None,
    },
];

pub(crate) fn spec_for(page: Page) -> &'static PageSpec {
    PAGES
        .iter()
        .find(|spec| spec.page == page)
        .expect("every Page variant is registered in PAGES")
}

pub(crate) fn any_overlay_open(state: &UiState) -> bool {
    state.confirm_modal.is_some()
        || state.update_modal.is_some()
        || PAGES.iter().any(|spec| (spec.overlay_open)(state))
}
