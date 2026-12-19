//! CandyKit v3.0 × `cpui` main window shell, custom `cpui` tray right-click
//! menu, event bridge, navigation rail, custom draggable topbar, unified update
//! modal, confirm dialogs, toast host, and 2-tier idle memory reclamation.

mod chrome;
pub mod countdown;
mod modals;

pub(crate) use chrome::apply_frameless_dwm_chrome;
pub use chrome::prepare_file_dialog;
use chrome::{apply_window_pinned, sync_native_window_chrome};
use modals::{
    execute_undo, flush_toasts, on_ctx_mgr_op_finished, render_confirm_dialog, render_update_modal,
};
pub mod pages;
pub mod state;
pub mod tokens;
pub mod tray_menu;
pub mod widgets;

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

use cpui::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use cpui::{
    App, AppControl, Appearance, Edges, IconName, Options, Shortcut, Sizing, Style, ToastPosition,
    Ui, Waker, Window,
};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::Graphics::Dwm::DwmSetWindowAttribute;
use windows::Win32::UI::WindowsAndMessaging::{
    IMAGE_ICON, LR_DEFAULTCOLOR, LR_SHARED, LoadImageW, SendMessageW,
};
use windows::core::PCWSTR;

use crate::selfupdate::{Phase, UpdateOffer};
use crate::ui::state::{
    ConfirmModal, Page, ToastKind, TrayMenuState, UiCmd, UiState, UndoPayload, UpdateModal,
};
use crate::ui::tokens::{
    CandyPalette, DARK, FS_CARD, FS_CTRL, FS_META, FS_MODAL, FS_PAGE, FS_SUB, LIGHT, R_CTRL,
    R_MENU, R_ROW, build_cpui_theme, candy_fonts, candy_locale, decel, high_contrast_palette,
    palette,
};
use crate::ui::widgets::{ContainerDynExt, UiDynExt, draw_brand_logo, ghost_accent_btn};
use crate::{t_args, t_pub};

cpui::actions! {
    enum AppAction {
        Undo = "candykit.undo",
    }
}

const WINDOW_W: u32 = 860;
const WINDOW_H: u32 = 540;
const SIDEBAR_W: f32 = 176.0;

/// Keeps `WINDOW_H` untouched on standard displays, and clamps safely into the
/// primary monitor's logical work area (matching `cpui::Options::centered()`)
/// only on very short high-DPI screens (e.g. 1080p at 200% scaling where
/// logical work height is ~500px).
fn effective_main_window_height() -> u32 {
    use windows::Win32::Foundation::POINT;
    use windows::Win32::Graphics::Gdi::{
        GetMonitorInfoW, MONITOR_DEFAULTTOPRIMARY, MONITORINFO, MonitorFromPoint,
    };
    use windows::Win32::UI::HiDpi::{GetDpiForMonitor, GetDpiForSystem, MDT_EFFECTIVE_DPI};

    unsafe {
        let monitor = MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY);
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if !GetMonitorInfoW(monitor, &mut info).as_bool() {
            return WINDOW_H;
        }
        let mut dpi_x = 96u32;
        let mut dpi_y = 96u32;
        let dpi = if GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y).is_ok()
            && dpi_y > 0
        {
            dpi_y
        } else {
            GetDpiForSystem().max(96)
        };
        let work_h_px = (info.rcWork.bottom - info.rcWork.top).max(0) as u32;
        let work_h_logical = ((work_h_px as f32) * 96.0 / (dpi as f32)).floor() as u32;
        if work_h_logical > 0 && work_h_logical < WINDOW_H + 16 {
            work_h_logical.saturating_sub(16).clamp(440, WINDOW_H)
        } else {
            WINDOW_H
        }
    }
}
/// Grace period (seconds) a hidden main window stays warm for instant reopen
/// before being destroyed to drop `View`, `FontSystem`, and trim working set.
const IDLE_RECLAIM_SECS: u64 = 30;

static CPUI_WAKER: Mutex<Option<Waker>> = Mutex::new(None);
static UI_QUEUE: Mutex<VecDeque<UiCmd>> = Mutex::new(VecDeque::new());
/// Lock-free visibility & idle-reclaim clocks queried by `main.rs`'s `STATUS_TIMER`.
static MAIN_VISIBLE: AtomicBool = AtomicBool::new(false);
static TRAY_MENU_OPEN: AtomicBool = AtomicBool::new(false);
static MAIN_HIDDEN_SINCE: AtomicU64 = AtomicU64::new(0);
static MONO_EPOCH: LazyLock<Instant> = LazyLock::new(Instant::now);

fn mono_secs_now() -> u64 {
    MONO_EPOCH.elapsed().as_secs().max(1)
}

pub fn is_main_visible() -> bool {
    MAIN_VISIBLE.load(Ordering::SeqCst)
}

pub fn is_tray_menu_open() -> bool {
    TRAY_MENU_OPEN.load(Ordering::SeqCst)
}

/// Returns true once the hidden main window has sat idle in tray past the grace
/// period; atomically clears the clock so only one reclaim command fires.
pub fn take_idle_reclaim_due() -> bool {
    let since = MAIN_HIDDEN_SINCE.load(Ordering::SeqCst);
    if since == 0 || MAIN_VISIBLE.load(Ordering::SeqCst) {
        return false;
    }
    if mono_secs_now().saturating_sub(since) >= IDLE_RECLAIM_SECS {
        return MAIN_HIDDEN_SINCE
            .compare_exchange(since, 0, Ordering::SeqCst, Ordering::SeqCst)
            .is_ok();
    }
    false
}

/// Asks Windows to trim freed heap/renderer pages from the process working set
/// once no `cpui` windows remain alive in tray-only background mode.
pub fn trim_working_set() {
    unsafe {
        use windows::Win32::System::Threading::{GetCurrentProcess, SetProcessWorkingSetSize};
        let _ = SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX);
    }
}

pub fn send_cmd(cmd: UiCmd) {
    crate::runtime::lock(&UI_QUEUE).push_back(cmd);
    if let Some(waker) = crate::runtime::lock(&CPUI_WAKER).clone() {
        waker.wake();
    }
}

pub fn show_main_window() {
    send_cmd(UiCmd::ShowMainWindow);
}

pub fn open_page(page: Page) {
    send_cmd(UiCmd::OpenPage(page));
}

pub fn toggle_main_window() {
    send_cmd(UiCmd::ToggleMainWindow);
}

pub fn show_tray_menu(cursor_px: (i32, i32), work_area_px: (i32, i32, i32, i32), dpi: u32) {
    send_cmd(UiCmd::ShowTrayMenu {
        cursor_px,
        work_area_px,
        dpi,
    });
}

pub fn open_countdown(kind: countdown::CountdownKind) {
    send_cmd(UiCmd::OpenCountdown(kind));
}

pub fn close_countdown(kind: countdown::CountdownKind) {
    send_cmd(UiCmd::CloseCountdown(kind));
}

pub fn notify_refresh() {
    send_cmd(UiCmd::Refresh);
}

pub fn notify_theme_changed() {
    send_cmd(UiCmd::ThemeChanged);
}

pub fn open_update_offer(offer: UpdateOffer) {
    send_cmd(UiCmd::OpenUpdateOffer(offer));
}

pub fn push_toast(kind: ToastKind, message: impl Into<String>) {
    send_cmd(UiCmd::Toast {
        kind,
        message: message.into(),
    });
}

pub fn request_reclaim_idle() {
    send_cmd(UiCmd::ReclaimIdleResources);
}

pub fn request_quit() {
    send_cmd(UiCmd::Quit);
}

/// Runs the `cpui` background-capable event loop on the main Win32 thread.
/// All hidden Win32 system windows (`tray`, `LOCK_POLL_TIMER`, layered HUDs)
/// created on this thread pump seamlessly inside winit's `GetMessageW` loop.
pub fn run(start_visible: bool) {
    let initial_pinned = crate::automation::saved_window_pinned();
    let dark = crate::theme::is_dark();
    let reduced = !crate::popups::client_area_animations();
    let chinese = crate::i18n_is_chinese();

    let options = Options::new("CandyKit")
        .app_id("JeffioZ.CandyKit")
        .themes(
            build_cpui_theme(false, reduced),
            build_cpui_theme(true, reduced),
        )
        .appearance(if dark {
            Appearance::Dark
        } else {
            Appearance::Light
        })
        .locale(candy_locale(chinese))
        .fonts(candy_fonts(chinese));

    let app = CandyKitApp {
        state: UiState::new(initial_pinned),
        waker_installed: false,
        start_visible,
    };

    if let Err(err) = cpui::run_in_background(options, app) {
        crate::log_line(&format!("cpui event loop error: {err}"));
    }
}

struct CandyKitApp {
    state: UiState,
    waker_installed: bool,
    start_visible: bool,
}

impl CandyKitApp {
    fn main_window_options(&self) -> Options {
        let dark = self.state.dark;
        let reduced = self.state.reduced_motion;
        Options::new("CandyKit")
            .size(WINDOW_W, effective_main_window_height())
            .centered()
            .resizable(false)
            .decorations(false)
            .transparent(false)
            .always_on_top(self.state.pinned)
            .themes(
                build_cpui_theme(false, reduced),
                build_cpui_theme(true, reduced),
            )
            .appearance(if dark {
                Appearance::Dark
            } else {
                Appearance::Light
            })
            .locale(candy_locale(self.state.chinese))
            .fonts(candy_fonts(self.state.chinese))
    }

    fn open_or_focus_main(&mut self, app: &mut AppControl<'_>) {
        // Close tray menu if open
        let tray_win = tray_menu::tray_window_key();
        if app.windows().contains(&tray_win) {
            app.close_window(tray_win);
            self.state.tray_menu = None;
            TRAY_MENU_OPEN.store(false, Ordering::SeqCst);
        }
        MAIN_VISIBLE.store(true, Ordering::SeqCst);
        MAIN_HIDDEN_SINCE.store(0, Ordering::SeqCst);
        self.state.dark = crate::theme::is_dark();
        self.state.reduced_motion = !crate::popups::client_area_animations();
        self.state.chinese = crate::i18n_is_chinese();
        let main_exists = app.windows().contains(&Window::MAIN);
        let hidden_theme_stale = main_exists
            && !app.is_window_visible(Window::MAIN)
            && self.state.last_border_dark != Some(self.state.dark);
        let mut reopen_fresh = !main_exists;
        if hidden_theme_stale && !self.state.has_dirty_drawer() {
            // Drop stale-theme hidden window so it recreates cleanly under the
            // 2-frame DWM cloak gate instead of flashing old-theme pixels.
            app.close_window(Window::MAIN);
            reopen_fresh = true;
        }
        if !reopen_fresh {
            if hidden_theme_stale {
                self.state.snap_theme_anim = true;
                if let Some(raw) = self.state.main_hwnd {
                    let hwnd = HWND(raw as *mut core::ffi::c_void);
                    unsafe {
                        let one: u32 = 1;
                        let _ = DwmSetWindowAttribute(
                            hwnd,
                            windows::Win32::Graphics::Dwm::DWMWINDOWATTRIBUTE(13), // DWMWA_CLOAK
                            &one as *const u32 as *const core::ffi::c_void,
                            std::mem::size_of::<u32>() as u32,
                        );
                    }
                    apply_frameless_dwm_chrome(hwnd, self.state.dark, crate::theme::bg_brush());
                    self.state.last_border_dark = Some(self.state.dark);
                    self.state.cloak_stage = 1;
                }
            }
            self.state.last_applied_pinned = None;
            app.focus_window(Window::MAIN);
        } else {
            self.state.hwnd_configured = false;
            self.state.main_hwnd = None;
            self.state.snap_theme_anim = false;
            self.state.cloak_stage = 2;
            self.state.last_icon_sys_dark = None;
            self.state.last_icon_dpi = None;
            self.state.last_border_dark = None;
            self.state.last_applied_pinned = Some(self.state.pinned);
            self.state.main_theme_synced = None;
            self.state.main_locale_synced = None;
            app.open_window(Window::MAIN, self.main_window_options());
        }
        crate::selfupdate::on_panel_shown();
        self.sync_passive_update_pill();
    }

    fn hide_main_to_tray(&mut self, app: &mut AppControl<'_>) {
        MAIN_VISIBLE.store(false, Ordering::SeqCst);
        MAIN_HIDDEN_SINCE.store(mono_secs_now(), Ordering::SeqCst);
        app.hide_window(Window::MAIN);
    }

    fn sync_passive_update_pill(&mut self) {
        self.state.show_stable_update_pill = crate::selfupdate::pending_update_version().is_some();
    }
}

impl App for CandyKitApp {
    fn close_requested(&mut self, window: Window) -> bool {
        if window == Window::MAIN {
            send_cmd(UiCmd::HideMainWindow);
            return false;
        }
        // Tray menu window always destroys cleanly on close
        if window == tray_menu::tray_window_key() {
            self.state.tray_menu = None;
            TRAY_MENU_OPEN.store(false, Ordering::SeqCst);
            return true;
        }
        if window == countdown::window_key(countdown::CountdownKind::Idle) {
            self.state.idle_countdown_chrome_dark = None;
            crate::warning::cancel_warning("user");
            return true;
        }
        if window == countdown::window_key(countdown::CountdownKind::Action) {
            self.state.action_countdown_chrome_dark = None;
            crate::popups::cancel_action();
            return true;
        }
        true
    }

    fn update(&mut self, app: &mut AppControl<'_>) {
        if !self.waker_installed {
            let waker = app.waker();
            *crate::runtime::lock(&CPUI_WAKER) = Some(waker.clone());
            crate::app::AppRuntime::global().bus().install_waker(waker);
            self.waker_installed = true;
            crate::request_update_refresh();
            if self.start_visible {
                self.open_or_focus_main(app);
            }
        }

        // Drain unified v4 EventBus notifications (Toast / Theme / Config / Tasks).
        for event in crate::app::AppRuntime::global().bus().drain() {
            match event {
                crate::app::AppEvent::Toast { kind, message } => {
                    self.state.toast(kind, message);
                }
                crate::app::AppEvent::ThemeUpdated => {
                    self.state.dark = crate::theme::is_dark();
                    self.state.reduced_motion = !crate::popups::client_area_animations();
                    self.state.chinese = crate::i18n_is_chinese();
                }
                crate::app::AppEvent::ConfigReloaded | crate::app::AppEvent::UiRefresh => {
                    self.state.chinese = crate::i18n_is_chinese();
                }
                crate::app::AppEvent::TaskFinished { slot, payload, .. } => match slot.as_str() {
                    pages::ctx::SLOT_CTX_SCAN => {
                        if let Ok(res) =
                            payload.downcast::<(Vec<crate::ctx::manager::ManagedEntry>, bool)>()
                        {
                            let (items, show_toast) = *res;
                            pages::ctx::on_scan_finished(&mut self.state, items, show_toast);
                        }
                    }
                    pages::ctx::SLOT_CTX_EXT_SCAN => {
                        if let Ok(res) =
                            payload.downcast::<(String, Vec<crate::ctx::manager::ManagedEntry>)>()
                        {
                            let (ext, items) = *res;
                            pages::ctx::on_ext_scan_finished(&mut self.state, ext, items);
                        }
                    }
                    pages::ctx::SLOT_CTX_OP => {
                        if let Ok(res) = payload.downcast::<state::CtxMgrOpResult>() {
                            on_ctx_mgr_op_finished(&mut self.state, *res);
                        }
                    }
                    pages::startup::SLOT_STARTUP_SCAN => {
                        if let Ok(res) =
                            payload.downcast::<(crate::startup::StartupSnapshot, bool)>()
                        {
                            let (snap, _show_toast) = *res;
                            pages::startup::on_scan_finished(&mut self.state, snap);
                        }
                    }
                    pages::startup::SLOT_STARTUP_OP => {
                        if let Ok(res) = payload.downcast::<state::StartupOpResult>() {
                            pages::startup::on_op_finished(&mut self.state, *res);
                        }
                    }
                    pages::auto::SLOT_AUTO_PICKER => {
                        if let Ok(res) =
                            payload.downcast::<Result<Vec<crate::automation::processes::PickItem>, String>>()
                        {
                            pages::auto::on_picker_finished(&mut self.state, *res);
                        }
                    }
                    pages::monitor::SLOT_MONITOR_CHECK_ALL => {
                        if let Ok(res) = payload
                            .downcast::<(Vec<crate::monitor::service::CheckRepoOutcome>, bool)>()
                        {
                            let (outcomes, show_toast) = *res;
                            pages::monitor::on_check_all_finished(
                                &mut self.state,
                                outcomes,
                                show_toast,
                            );
                        }
                    }
                    pages::monitor::SLOT_MONITOR_CHECK_ONE => {
                        if let Ok(res) =
                            payload.downcast::<crate::monitor::service::CheckRepoOutcome>()
                        {
                            pages::monitor::on_check_one_finished(&mut self.state, *res);
                        }
                    }
                    crate::monitor::scheduler::SLOT_MONITOR_BG_SYNC => {
                        if let Ok(res) = payload
                            .downcast::<Option<candykit_core::repo_monitor::RepoMonitorStore>>()
                        {
                            pages::monitor::on_bg_sync_finished(&mut self.state, *res);
                        }
                    }
                    pages::monitor::SLOT_MONITOR_DOWNLOAD => {
                        if let Ok(res) = payload.downcast::<pages::monitor::AssetDownloadResult>() {
                            pages::monitor::on_download_finished(&mut self.state, *res);
                        }
                    }
                    pages::monitor::SLOT_MONITOR_VERIFY_TOKEN => {
                        if let Ok(res) =
                            payload.downcast::<(String, crate::github::api::TokenValidation)>()
                        {
                            let (candidate, validation) = *res;
                            pages::monitor::on_token_verified(
                                &mut self.state,
                                candidate,
                                validation,
                            );
                        }
                    }
                    pages::monitor::SLOT_MONITOR_SPEED_TEST => {
                        if let Ok(res) =
                            payload.downcast::<crate::github::accel::AccelRuntimeState>()
                        {
                            pages::monitor::on_speed_test_finished(&mut self.state, *res);
                        }
                    }
                    pages::monitor::SLOT_MONITOR_FETCH_SUB => {
                        if let Ok(res) = payload.downcast::<Result<
                            Vec<candykit_core::repo_monitor::AccelNode>,
                            String,
                        >>() {
                            pages::monitor::on_sub_fetched(&mut self.state, *res);
                        }
                    }
                    pages::monitor::SLOT_MONITOR_SUGGEST_REPO => {
                        if let Ok(res) =
                            payload.downcast::<(String, Vec<crate::github::api::RepoSuggestion>)>()
                        {
                            let (query, suggestions) = *res;
                            pages::monitor::on_repo_suggested(&mut self.state, query, suggestions);
                        }
                    }
                    pages::monitor::SLOT_MONITOR_LOCAL_SCAN => {
                        if let Ok(res) = payload.downcast::<(
                            Vec<crate::monitor::detector::InstalledAppCandidate>,
                            Vec<crate::monitor::detector::AiToolAddonCandidate>,
                        )>() {
                            let (apps, addons) = *res;
                            pages::monitor::on_local_scan_finished(&mut self.state, apps, addons);
                        }
                    }
                    _ => {}
                },
                crate::app::AppEvent::System(_) | crate::app::AppEvent::ModuleMessage { .. } => {}
            }
        }

        // If a secondary popup just closed and NO cpui windows remain alive,
        // immediately trim freed working-set pages back to the OS.
        let tray_win = tray_menu::tray_window_key();
        let idle_win = countdown::window_key(countdown::CountdownKind::Idle);
        let action_win = countdown::window_key(countdown::CountdownKind::Action);
        let mut secondary_closed = false;
        if self.state.tray_menu.is_some() && !app.windows().contains(&tray_win) {
            self.state.tray_menu = None;
            TRAY_MENU_OPEN.store(false, Ordering::SeqCst);
            secondary_closed = true;
        }
        if self.state.idle_countdown_chrome_dark.is_some() && !app.windows().contains(&idle_win) {
            self.state.idle_countdown_chrome_dark = None;
            secondary_closed = true;
        }
        if self.state.action_countdown_chrome_dark.is_some() && !app.windows().contains(&action_win)
        {
            self.state.action_countdown_chrome_dark = None;
            secondary_closed = true;
        }
        if secondary_closed && app.windows().is_empty() {
            trim_working_set();
        }

        let cmds: Vec<UiCmd> = {
            let mut q = crate::runtime::lock(&UI_QUEUE);
            q.drain(..).collect()
        };
        for cmd in cmds {
            match cmd {
                UiCmd::ShowMainWindow => {
                    self.open_or_focus_main(app);
                }
                UiCmd::HideMainWindow => {
                    if app.windows().contains(&Window::MAIN) {
                        self.hide_main_to_tray(app);
                    }
                }
                UiCmd::OpenPage(page) => {
                    let win_h = if app.windows().contains(&Window::MAIN) {
                        self.state.last_window_h
                    } else {
                        effective_main_window_height() as f32
                    };
                    self.state.navigate_to(page, win_h);
                    self.open_or_focus_main(app);
                }
                UiCmd::ToggleMainWindow => {
                    if app.windows().contains(&Window::MAIN)
                        && app.is_window_visible(Window::MAIN)
                        && !app.is_window_minimized(Window::MAIN)
                    {
                        self.hide_main_to_tray(app);
                    } else {
                        self.open_or_focus_main(app);
                    }
                }
                UiCmd::ShowTrayMenu {
                    cursor_px,
                    work_area_px,
                    dpi,
                } => {
                    // Close any existing tray menu first so position updates cleanly
                    if app.windows().contains(&tray_win) {
                        app.close_window(tray_win);
                    }
                    let placement = tray_menu::compute_placement(cursor_px, work_area_px, dpi);
                    self.state.dark = crate::theme::is_dark();
                    self.state.reduced_motion = !crate::popups::client_area_animations();
                    self.state.chinese = crate::i18n_is_chinese();
                    self.state.tray_theme_synced = None;
                    self.state.tray_locale_synced = None;
                    self.state.tray_menu = Some(TrayMenuState {
                        placement,
                        had_focus: false,
                        chrome_dark: None,
                        active_idx: None,
                        keyboard_nav: false,
                    });
                    TRAY_MENU_OPEN.store(true, Ordering::SeqCst);
                    let opts =
                        tray_menu::window_options(placement, self.state.dark, self.state.chinese);
                    app.open_window(tray_win, opts);
                }
                UiCmd::OpenCountdown(kind) => {
                    let key = countdown::window_key(kind);
                    self.state.dark = crate::theme::is_dark();
                    self.state.reduced_motion = !crate::popups::client_area_animations();
                    self.state.chinese = crate::i18n_is_chinese();
                    if app.windows().contains(&key) {
                        app.close_window(key);
                    }
                    match kind {
                        countdown::CountdownKind::Idle => {
                            self.state.idle_countdown_chrome_dark = None;
                            self.state.idle_countdown_theme_synced = None;
                            self.state.idle_countdown_locale_synced = None;
                        }
                        countdown::CountdownKind::Action => {
                            self.state.action_countdown_chrome_dark = None;
                            self.state.action_countdown_theme_synced = None;
                            self.state.action_countdown_locale_synced = None;
                        }
                    }
                    let opts = countdown::window_options(
                        self.state.dark,
                        self.state.reduced_motion,
                        self.state.chinese,
                    );
                    app.open_window(key, opts);
                }
                UiCmd::CloseCountdown(kind) => {
                    let key = countdown::window_key(kind);
                    if app.windows().contains(&key) {
                        app.close_window(key);
                    }
                    match kind {
                        countdown::CountdownKind::Idle => {
                            self.state.idle_countdown_chrome_dark = None;
                            self.state.idle_countdown_theme_synced = None;
                            self.state.idle_countdown_locale_synced = None;
                        }
                        countdown::CountdownKind::Action => {
                            self.state.action_countdown_chrome_dark = None;
                            self.state.action_countdown_theme_synced = None;
                            self.state.action_countdown_locale_synced = None;
                        }
                    }
                    if app.windows().is_empty() {
                        trim_working_set();
                    }
                }
                UiCmd::Refresh => {
                    self.state.chinese = crate::i18n_is_chinese();
                    self.state.reduced_motion = !crate::popups::client_area_animations();
                    self.sync_passive_update_pill();
                }
                UiCmd::ThemeChanged => {
                    let next_dark = crate::theme::is_dark();
                    let next_reduced = !crate::popups::client_area_animations();
                    let desired = (next_dark, next_reduced, crate::theme::contrast::active());
                    let main_changed = self.state.dark != next_dark
                        || self.state.main_theme_synced != Some(desired);
                    self.state.dark = next_dark;
                    self.state.reduced_motion = next_reduced;
                    self.state.main_theme_synced = None;
                    self.state.tray_theme_synced = None;
                    self.state.idle_countdown_theme_synced = None;
                    self.state.action_countdown_theme_synced = None;
                    self.state.last_border_dark = None;
                    if main_changed
                        && !MAIN_VISIBLE.load(Ordering::SeqCst)
                        && app.windows().contains(&Window::MAIN)
                        && !self.state.has_dirty_drawer()
                    {
                        // Reclaim stale-theme hidden window immediately so the
                        // next open starts fresh in the new theme without a
                        // stale-framebuffer or 170ms palette-lerp flash.
                        app.close_window(Window::MAIN);
                        MAIN_HIDDEN_SINCE.store(0, Ordering::SeqCst);
                        self.state.hwnd_configured = false;
                        self.state.main_hwnd = None;
                        self.state.snap_theme_anim = false;
                        self.state.main_locale_synced = None;
                        self.state.theme_t = if next_dark { 1.0 } else { 0.0 };
                        self.state.release_transient_caches();
                        if app.windows().is_empty() {
                            trim_working_set();
                        }
                    }
                }
                UiCmd::OpenUpdateOffer(offer) => {
                    self.open_or_focus_main(app);
                    self.state.open_update(UpdateModal {
                        version: offer.version.clone(),
                        prerelease: offer.prerelease,
                        offer: Some(offer),
                        closing: false,
                    });
                }
                UiCmd::Toast { kind, message } => {
                    self.state.toast(kind, message);
                }
                UiCmd::ReclaimIdleResources => {
                    // Destroy hidden main window after grace period so winit/softbuffer/
                    // AccessKit/Touchpad/FrameClock/FontSystem & glyph cache all release.
                    if !MAIN_VISIBLE.load(Ordering::SeqCst) && app.windows().contains(&Window::MAIN)
                    {
                        if app.windows().contains(&tray_win) || self.state.has_dirty_drawer() {
                            // Tray menu is open or an editor drawer has unsaved changes;
                            // re-arm so reclamation never silently discards user drafts.
                            MAIN_HIDDEN_SINCE.store(mono_secs_now(), Ordering::SeqCst);
                        } else {
                            app.close_window(Window::MAIN);
                            self.state.hwnd_configured = false;
                            self.state.main_hwnd = None;
                            self.state.snap_theme_anim = false;
                            self.state.main_theme_synced = None;
                            self.state.main_locale_synced = None;
                            self.state.release_transient_caches();
                            if app.windows().is_empty() {
                                trim_working_set();
                            }
                            crate::log_line("reclaimed idle UI resources in tray mode");
                        }
                    }
                }
                UiCmd::Quit => {
                    app.quit();
                    return;
                }
            }
        }
    }

    fn ui(&mut self, ui: &mut Ui<'_>) {
        if let Some(lang) = self.state.pending_language.take() {
            crate::apply_language(&lang);
            self.state.chinese = crate::i18n_is_chinese();
            self.state.main_locale_synced = None;
            self.state.tray_locale_synced = None;
            self.state.idle_countdown_locale_synced = None;
            self.state.action_countdown_locale_synced = None;
            crate::ctx::menu::sync("language");
            crate::refresh_status();
        }

        // Keep cpui themes/appearance/locale synced per window so neither
        // idle window reclamation nor secondary popups can drop a pending sync.
        let win = ui.window();
        let desired_theme = (
            self.state.dark,
            self.state.reduced_motion,
            crate::theme::contrast::active(),
        );
        let (theme_synced, locale_synced) = if win == tray_menu::tray_window_key() {
            (
                &mut self.state.tray_theme_synced,
                &mut self.state.tray_locale_synced,
            )
        } else if win == countdown::window_key(countdown::CountdownKind::Idle) {
            (
                &mut self.state.idle_countdown_theme_synced,
                &mut self.state.idle_countdown_locale_synced,
            )
        } else if win == countdown::window_key(countdown::CountdownKind::Action) {
            (
                &mut self.state.action_countdown_theme_synced,
                &mut self.state.action_countdown_locale_synced,
            )
        } else {
            (
                &mut self.state.main_theme_synced,
                &mut self.state.main_locale_synced,
            )
        };
        if *theme_synced != Some(desired_theme) {
            *theme_synced = Some(desired_theme);
            ui.set_themes(
                build_cpui_theme(false, self.state.reduced_motion),
                build_cpui_theme(true, self.state.reduced_motion),
            );
            ui.set_appearance(if self.state.dark {
                Appearance::Dark
            } else {
                Appearance::Light
            });
        }
        if *locale_synced != Some(self.state.chinese) {
            *locale_synced = Some(self.state.chinese);
            ui.set_locale(candy_locale(self.state.chinese));
        }

        // Dispatch secondary custom tray-menu window
        if ui.window() == tray_menu::tray_window_key() {
            let p = palette(self.state.dark);
            let should_close = if let Some(menu) = self.state.tray_menu.as_mut() {
                tray_menu::render(ui, &p, menu, self.state.dark)
            } else {
                true
            };
            if should_close {
                tray_menu::hide_window(ui);
                ui.close_window();
            }
            return;
        }

        // Dispatch unified non-activating countdown warning windows
        if ui.window() == countdown::window_key(countdown::CountdownKind::Idle) {
            let p = palette(self.state.dark);
            if countdown::render(
                ui,
                &p,
                countdown::CountdownKind::Idle,
                &mut self.state.idle_countdown_chrome_dark,
                self.state.dark,
                self.state.reduced_motion,
            ) {
                self.state.idle_countdown_chrome_dark = None;
                ui.close_window();
            }
            return;
        }
        if ui.window() == countdown::window_key(countdown::CountdownKind::Action) {
            let p = palette(self.state.dark);
            if countdown::render(
                ui,
                &p,
                countdown::CountdownKind::Action,
                &mut self.state.action_countdown_chrome_dark,
                self.state.dark,
                self.state.reduced_motion,
            ) {
                self.state.action_countdown_chrome_dark = None;
                ui.close_window();
            }
            return;
        }

        // ---- Main Window (`Window::MAIN`) ----------------------------------
        sync_native_window_chrome(ui, &mut self.state);

        let (_, lh) = ui.window_size();
        if lh > 0.0 {
            self.state.last_window_h = lh;
        }

        for key in self.state.open_dialog_queue.drain(..) {
            ui.open_dialog(key);
        }
        for key in self.state.close_dialog_queue.drain(..) {
            ui.close_dialog(key);
        }

        ui.set_toast_position(ToastPosition::BottomRight);
        ui.set_toast_insets(Edges {
            left: SIDEBAR_W,
            top: 48.0,
            ..Edges::default()
        });
        flush_toasts(ui, &mut self.state);

        if ui.action(AppAction::Undo)
            && let Some((payload, _)) = self.state.last_undo.take()
        {
            execute_undo(&mut self.state, payload);
        }

        // Main-window keyboard shortcuts (non-intrusive; skipped while a modal or sheet is open).
        let overlay_open = self.state.confirm_modal.is_some()
            || self.state.update_modal.is_some()
            || self.state.auto_drawer.is_some()
            || self.state.ctx_drawer.is_some()
            || self.state.ctx_mgr.selected_id.is_some()
            || self.state.ctx_mgr.add_new_drawer.is_some()
            || self.state.ctx_mgr.add_sendto_drawer.is_some()
            || self.state.ctx_mgr.options_drawer_open
            || self.state.ctx_mgr.restore_new_modal_open
            || self.state.ctx_mgr.restore_sendto_modal_open
            || self.state.startup.detail.is_some()
            || self.state.startup.add_drawer.is_some()
            || self.state.monitor.add_drawer.is_some()
            || self.state.monitor.detail_id.is_some()
            || self.state.monitor.ai_scan_modal.is_some()
            || self.state.monitor.network_drawer_open
            || self.state.licenses_open;
        if !overlay_open {
            for (ch, page) in [
                ('1', Page::Home),
                ('2', Page::Power),
                ('3', Page::Auto),
                ('4', Page::Theme),
                ('5', Page::Hud),
                ('6', Page::Startup),
                ('7', Page::Ctx),
                ('8', Page::Settings),
                ('9', Page::Monitor),
            ] {
                if ui.shortcut_pressed(Shortcut::command(ch)) {
                    self.state.navigate_to(page, lh);
                    break;
                }
            }
            if ui.shortcut_pressed(Shortcut::command('z')) {
                let undo_fresh = self
                    .state
                    .last_undo
                    .as_ref()
                    .is_some_and(|(_, at)| at.elapsed() <= Duration::from_secs(6));
                if undo_fresh {
                    if let Some((payload, _)) = self.state.last_undo.take() {
                        execute_undo(&mut self.state, payload);
                    }
                } else {
                    self.state.last_undo = None;
                }
            }
        }

        // Synchronized 170ms Decelerate theme palette interpolation (or system High Contrast).
        // Snap immediately when unhiding a window whose theme flipped while hidden.
        let snap_theme = std::mem::take(&mut self.state.snap_theme_anim);
        let theme_t = ui.animate_with(
            "candy_theme_mix",
            if self.state.dark { 1.0 } else { 0.0 },
            if snap_theme {
                cpui::Motion::new(0.0)
            } else {
                decel(0.17, self.state.reduced_motion)
            },
        );
        self.state.theme_t = theme_t;
        let p =
            high_contrast_palette().unwrap_or_else(|| CandyPalette::lerp(&LIGHT, &DARK, theme_t));

        // ---- Root Layout: Full-Height 176px Sidebar + Main Column ----------
        // Poll async Context Menu Manager and Startup elevated operations.
        if self.state.ctx_mgr.pending_close_drawer {
            self.state.ctx_mgr.pending_close_drawer = false;
            ui.close_dialog("ctx_mgr_drawer");
        }

        let mut root = ui.row().fill().bg(p.l0);
        if self.state.cloak_stage == 0 {
            // Subtle opacity toggle forces cpui to blit every dark pixel to the
            // now-shown DWM redirection surface right before uncloaking.
            root = root.opacity(0.996);
        }
        if !crate::system::is_windows_11() {
            root = root.border(1.0, p.outline);
        }
        root.body(|ui| {
            render_left_rail(ui, &p, &mut self.state, lh);

            // Native cpui vertical separator between rail and main column
            ui.vertical_separator();

            // Main column: 48px merged draggable topbar + optional sticky sub-toolbar + scrollable body
            ui.column().w(Sizing::FILL).h_fill().bg(p.l0).body(|ui| {
                render_topbar(ui, &p, &mut self.state, lh);

                // Optional sticky sub-toolbar stays anchored while body scrolls
                let has_sub_toolbar = matches!(
                    self.state.page,
                    Page::Auto | Page::Theme | Page::Hud | Page::Startup | Page::Ctx
                ) || (self.state.page == Page::Monitor
                    && !self.state.monitor.store.repos.is_empty());
                if has_sub_toolbar {
                    ui.column().w_fill().px(20.0).pt(2.0).pb(8.0).body(|ui| {
                        match self.state.page {
                            Page::Auto => pages::auto_page::render_header(ui, &p, &mut self.state),
                            Page::Theme => {
                                pages::theme_page::render_header(ui, &p, &mut self.state)
                            }
                            Page::Hud => pages::hud_page::render_header(ui, &p, &mut self.state),
                            Page::Startup => {
                                pages::startup_page::render_header(ui, &p, &mut self.state)
                            }
                            Page::Ctx => pages::ctx_page::render_header(ui, &p, &mut self.state),
                            Page::Monitor => pages::monitor::render_header(ui, &p, &mut self.state),
                            _ => {}
                        }
                    });
                }

                // Unified window-level sticky UAC batch bar (stays visible across all tabs & pages)
                render_unified_uac_bar(ui, &p, &mut self.state);

                // Subtle 1px divider emerges cleanly only when scrolled
                let scroll_t = ui.animate_with(
                    "page_scroll_chrome",
                    if self.state.page_scrolled { 1.0 } else { 0.0 },
                    decel(0.12, self.state.reduced_motion),
                );
                ui.container(
                    Style::default()
                        .w_fill()
                        .h(1.0)
                        .bg(p.divider.alpha(scroll_t)),
                );

                let scroll_resp = ui
                    .scroll()
                    .w_fill()
                    .h(Sizing::FILL)
                    .px(20.0)
                    .pt(2.0)
                    .pb(16.0)
                    .body_with_response(|ui| {
                        ui.column().w_fill().body(|ui| match self.state.page {
                            Page::Home => pages::home::render(ui, &p, &mut self.state, lh),
                            Page::Power => pages::power::render(ui, &p, &mut self.state),
                            Page::Auto => pages::auto_page::render(ui, &p, &mut self.state),
                            Page::Theme => pages::theme_page::render(ui, &p, &mut self.state),
                            Page::Hud => pages::hud_page::render(ui, &p, &mut self.state),
                            Page::Startup => pages::startup_page::render(ui, &p, &mut self.state),
                            Page::Ctx => pages::ctx_page::render(ui, &p, &mut self.state),
                            Page::Monitor => pages::monitor::render(ui, &p, &mut self.state),
                            Page::Settings => pages::settings_page::render(ui, &p, &mut self.state),
                        });
                    });
                if self.state.reset_scroll {
                    self.state.reset_scroll = false;
                    self.state.page_scrolled = false;
                    ui.set_scroll_offset(&scroll_resp, 0.0);
                } else {
                    self.state.page_scrolled = ui.scroll_offset(&scroll_resp) > 2.0;
                }
            });
        });

        // ---- Right-side grouped L1-card sheets & modals --------------------
        pages::auto_page::render_drawer(ui, &p, &mut self.state);
        pages::ctx_page::render_drawer(ui, &p, &mut self.state);
        pages::ctx_page::render_manager_drawer(ui, &p, &mut self.state);
        pages::ctx_page::render_options_drawer(ui, &p, &mut self.state);
        pages::ctx_page::render_add_new_menu_drawer(ui, &p, &mut self.state);
        pages::ctx_page::render_restore_new_menu_modal(ui, &p, &mut self.state);
        pages::ctx_page::render_add_sendto_drawer(ui, &p, &mut self.state);
        pages::ctx_page::render_restore_sendto_modal(ui, &p, &mut self.state);
        pages::startup_page::render_detail_drawer(ui, &p, &mut self.state);
        pages::startup_page::render_add_drawer(ui, &p, &mut self.state);
        pages::monitor::render_add_drawer(ui, &p, &mut self.state);
        pages::monitor::render_detail_drawer(ui, &p, &mut self.state);
        pages::monitor::render_network_drawer(ui, &p, &mut self.state);
        pages::monitor::render_ai_scan_modal(ui, &p, &mut self.state);
        pages::settings_page::render_licenses_drawer(ui, &p, &mut self.state);
        render_confirm_dialog(ui, &mut self.state);
        render_update_modal(ui, &p, &mut self.state);
    }
}

fn render_left_rail(ui: &mut Ui<'_>, p: &CandyPalette, state: &mut UiState, window_h: f32) {
    let ctx_pending = state.ctx_mgr.pending_hklm.len();
    let startup_pending = state.startup.pending_ops.len();
    let monitor_updatable = state.monitor.updatable_count();
    let mut nav_page = state.page;

    // Map native cpui::sidebar_item geometry & selection surface to CandyKit tokens.
    // cpui::sidebar_item paints selected at `muted.alpha(1.0)` and hover at `muted.alpha(0.5)`
    // over `L0`. Use a dedicated Mineral Cobalt rail fill with enough separation from `L0`
    // so both hover (50%) and selected (100%) stay clearly legible in Light and Dark modes.
    let mut sb_theme = ui.theme();
    sb_theme.muted = if crate::theme::contrast::active() {
        p.primary_container
    } else {
        cpui::Color::hex(0xCFE0FC).mix(cpui::Color::hex(0x23355C), state.theme_t)
    };
    sb_theme.foreground = p.text1;
    sb_theme.muted_foreground = p.text2;
    sb_theme.row_height = 32.0;
    sb_theme.radius_sm = R_CTRL;

    let rail_bg = if crate::theme::contrast::active() {
        p.l0
    } else {
        p.l0.mix(p.l2, if p.dark { 0.28 } else { 0.32 })
    };
    ui.column()
        .w(SIDEBAR_W)
        .h_fill()
        .bg(rail_bg)
        .px(10.0)
        .pb(10.0)
        .body(|ui| {
            // 48px draggable brand header row aligned horizontally with the 48px merged topbar
            let brand_resp = ui
                .row()
                .w_fill()
                .h(48.0)
                .items_center()
                .gap(9.0)
                .px(8.0)
                .drag_window()
                .body_with_response(|ui| {
                    draw_brand_logo(ui, 24.0, state.theme_t);
                    ui.text("CandyKit")
                        .text_size(FS_CARD)
                        .font_semibold()
                        .text_color(p.text1);
                    ui.spacer();
                    ui.text(format!("v{}", env!("CARGO_PKG_VERSION")))
                        .text_size(FS_META)
                        .font_medium()
                        .tabular_nums(true)
                        .text_color(p.text3);
                });
            ui.tooltip_with(
                &brand_resp,
                format!("CandyKit v{}", crate::version_with_arch()),
            );

            ui.with_theme_body(sb_theme, |ui| {
                let lang = if state.chinese {
                    candykit_core::i18n::Lang::ZhCn
                } else {
                    candykit_core::i18n::Lang::En
                };
                let registry = crate::app::AppRuntime::global().registry();
                let page_for = |id: &crate::app::ModuleId| match id.as_str() {
                    "home" => Some(Page::Home),
                    "power" => Some(Page::Power),
                    "auto" => Some(Page::Auto),
                    "theme" => Some(Page::Theme),
                    "hud" => Some(Page::Hud),
                    "startup" => Some(Page::Startup),
                    "ctx" => Some(Page::Ctx),
                    "monitor" => Some(Page::Monitor),
                    "settings" => Some(Page::Settings),
                    _ => None,
                };
                // Scrollable grouped navigation driven by `FeatureRegistry`
                ui.scroll().w_fill().h(Sizing::FILL).body(|ui| {
                    ui.column().w_fill().gap(2.0).body(|ui| {
                        let mut last_category = None;
                        for meta in registry.iter().filter(|m| {
                            m.has_page && m.category != crate::app::FeatureCategory::Preferences
                        }) {
                            let Some(page) = page_for(&meta.id) else {
                                continue;
                            };
                            if last_category != Some(meta.category) {
                                if let Some(group_key) = meta.category.label_key() {
                                    ui.sidebar_label(candykit_core::i18n::get(lang, group_key));
                                }
                                last_category = Some(meta.category);
                            }
                            let mut el = ui
                                .sidebar_item(&mut nav_page, page, meta.label.resolve(lang))
                                .icon(meta.icon);
                            let badge = match page {
                                Page::Startup => startup_pending,
                                Page::Ctx => ctx_pending,
                                Page::Monitor => monitor_updatable,
                                _ => 0,
                            };
                            if badge > 0 {
                                el = el.badge(badge);
                            }
                            let _ = el;
                        }
                    });
                });

                // Pinned Preferences footer (driven by `FeatureRegistry`)
                ui.column().w_fill().pt(8.0).gap(8.0).body(|ui| {
                    ui.separator();
                    for meta in registry.iter().filter(|m| {
                        m.has_page && m.category == crate::app::FeatureCategory::Preferences
                    }) {
                        if let Some(page) = page_for(&meta.id) {
                            ui.sidebar_item(&mut nav_page, page, meta.label.resolve(lang))
                                .icon(meta.icon);
                        }
                    }
                });
            });
        });

    if nav_page != state.page {
        state.navigate_to(nav_page, window_h);
    }
}

/// Window-level sticky UAC pending bar shown whenever Context Menu Manager or
/// Startup & Services has queued administrator-level changes.
fn render_unified_uac_bar(ui: &mut Ui<'_>, p: &CandyPalette, state: &mut UiState) {
    let ctx_cnt = state.ctx_mgr.pending_hklm.len();
    let startup_cnt = state.startup.pending_ops.len();
    let total = ctx_cnt + startup_cnt;
    let show = total > 0;
    let mut display_total = 1usize;
    ui.local_mut(
        "unified_uac_last_n",
        || 1usize,
        |cached| {
            if total > 0 {
                *cached = total;
            }
            display_total = *cached;
        },
    );
    let t = ui.animate_with(
        "unified_uac_bar_t",
        if show { 1.0 } else { 0.0 },
        decel(if show { 0.16 } else { 0.12 }, state.reduced_motion),
    );
    if t <= 0.01 {
        return;
    }
    let x = ((t - 0.55) / 0.45).clamp(0.0, 1.0);
    let reveal = x * x * (3.0 - 2.0 * x);
    let busy = state.ctx_mgr.op_busy || state.startup.op_busy;
    let hc = crate::theme::contrast::active();
    let (bg, border, fg) = if hc {
        (p.l0, p.primary, p.text1)
    } else if p.dark {
        (
            p.l1.mix(p.warning, 0.14),
            p.l1.mix(p.warning, 0.34),
            p.warning,
        )
    } else {
        (p.warning_bg, p.warning_bg.mix(p.warning, 0.24), p.warning)
    };
    let mut wrap = ui.column().w_fill().px(20.0).pb(8.0 * t).opacity(reveal);
    if t < 0.999 {
        wrap = wrap.h(46.0 * t).overflow_hidden();
    }
    wrap.body(|ui| {
        ui.row()
            .w_fill()
            .justify_between()
            .items_center()
            .gap(8.0)
            .bg(bg)
            .border(1.0, border)
            .rounded(R_ROW)
            .px(12.0)
            .py(7.0)
            .body(|ui| {
                ui.text(t_args("startup_uac_banner", &[&display_total.to_string()]))
                    .w(Sizing::FILL)
                    .text_size(FS_SUB)
                    .font_medium()
                    .tabular_nums(true)
                    .text_color(fg);
                ui.row().items_center().gap(6.0).body(|ui| {
                    let mut discard = ui.button(t_pub("ctxm_discard_hklm")).outline().small();
                    if busy {
                        discard = discard.disabled(true);
                    }
                    if discard.clicked() && !busy && show {
                        state.ctx_mgr.pending_hklm.clear();
                        state.startup.pending_ops.clear();
                    }
                    let mut apply = ui
                        .button(t_args("ctxm_apply_hklm", &[&display_total.to_string()]))
                        .primary()
                        .small();
                    if busy {
                        apply = apply.disabled(true);
                    }
                    if apply.clicked() && !busy && show {
                        if startup_cnt > 0 && ctx_cnt == 0 {
                            state.open_confirm(ConfirmModal::ApplyPendingStartup);
                        } else {
                            state.open_confirm(ConfirmModal::ApplyPendingHklm);
                        }
                    }
                });
            });
    });
}

#[inline(never)]
fn topbar_pill(
    ui: &mut Ui<'_>,
    p: &CandyPalette,
    label: &str,
    interactive: bool,
    tabular: bool,
) -> cpui::Response {
    let hc = crate::theme::contrast::active();
    let (pill_bg, pill_bg_hover, pill_bg_active, pill_border, pill_border_hover) = if hc {
        (p.primary, p.primary, p.primary, p.primary, p.text1)
    } else {
        (
            p.l0.mix(p.primary, if p.dark { 0.16 } else { 0.10 }),
            p.l0.mix(p.primary, if p.dark { 0.24 } else { 0.16 }),
            p.l0.mix(p.primary, if p.dark { 0.30 } else { 0.22 }),
            p.l0.mix(p.primary, if p.dark { 0.36 } else { 0.24 }),
            p.l0.mix(p.primary, if p.dark { 0.52 } else { 0.40 }),
        )
    };
    let dot_bg = if hc { p.on_primary } else { p.primary };
    let mut pill = ui
        .row()
        .h(24.0)
        .px(9.0)
        .rounded(99.0)
        .items_center()
        .gap(5.0)
        .bg(pill_bg)
        .border(1.0, pill_border);
    if interactive {
        pill = pill
            .hover(move |s| s.bg(pill_bg_hover).border(1.0, pill_border_hover))
            .active(move |s| s.bg(pill_bg_active).border(1.0, pill_border_hover));
    }
    pill.body_with_response(|ui| {
        ui.container(Style::default().w(6.0).h(6.0).rounded(99.0).bg(dot_bg));
        let mut txt = ui
            .text(label)
            .text_size(FS_SUB)
            .font_medium()
            .text_color(p.on_primary_container);
        if tabular {
            txt = txt.tabular_nums(true);
        }
        let _ = txt;
    })
}

fn render_topbar(ui: &mut Ui<'_>, p: &CandyPalette, state: &mut UiState, window_h: f32) {
    let downloading_update = match crate::selfupdate::phase() {
        Phase::Downloading { version, percent } => Some((version, percent)),
        _ => None,
    };
    let stable_update_ver = if downloading_update.is_none() && state.show_stable_update_pill {
        crate::selfupdate::pending_update_version()
    } else {
        None
    };

    let lang = if state.chinese {
        candykit_core::i18n::Lang::ZhCn
    } else {
        candykit_core::i18n::Lang::En
    };
    let page_title = candykit_core::i18n::get(
        lang,
        match state.page {
            Page::Home => candykit_core::i18n::MsgKey::HomeTitle,
            Page::Power => candykit_core::i18n::MsgKey::PagePower,
            Page::Auto => candykit_core::i18n::MsgKey::PageAuto,
            Page::Theme => candykit_core::i18n::MsgKey::PageTheme,
            Page::Hud => candykit_core::i18n::MsgKey::PageHud,
            Page::Startup => candykit_core::i18n::MsgKey::PageStartup,
            Page::Ctx => candykit_core::i18n::MsgKey::PageCtx,
            Page::Monitor => candykit_core::i18n::MsgKey::PageMonitor,
            Page::Settings => candykit_core::i18n::MsgKey::PageSettings,
        },
    );

    ui.row()
        .w_fill()
        .h(48.0)
        .pl(20.0)
        .pr(10.0)
        .justify_between()
        .items_center()
        .drag_window()
        .body(|ui| {
            ui.row().items_center().gap(10.0).body(|ui| {
                ui.text(page_title)
                    .text_size(FS_PAGE)
                    .font_semibold()
                    .text_color(p.text1);

                match state.page {
                    Page::Home => pages::home::render_topbar_pill(ui, p, state, window_h),
                    Page::Power => pages::power::render_topbar_pill(ui, p),
                    Page::Monitor => pages::monitor::render_topbar_pill(ui, p, state),
                    _ => {}
                }
            });

            ui.row().items_center().gap(4.0).body(|ui| {
                if state.page == Page::Monitor {
                    pages::monitor::render_topbar_actions(ui, p, state);
                    ui.container(Style::default().w(1.0).h(14.0).mx(5.0).bg(p.divider));
                }
                let top_update_pill: Option<(String, String, bool)> =
                    if let Some((ver, pct)) = &downloading_update {
                        Some((
                            t_args("panel_update_downloading", &[&pct.to_string()]),
                            ver.clone(),
                            ver.contains('-'),
                        ))
                    } else {
                        stable_update_ver
                            .as_ref()
                            .map(|ver| (t_args("title_update_pill", &[ver]), ver.clone(), false))
                    };
                if let Some((pill_lbl, ver, prerelease)) = top_update_pill {
                    let resp = topbar_pill(ui, p, &pill_lbl, true, true);
                    if resp.clicked() {
                        state.open_update(UpdateModal {
                            version: ver,
                            prerelease,
                            offer: None,
                            closing: false,
                        });
                    }
                    // Visual separation between app update pill and window controls.
                    ui.container(Style::default().w(1.0).h(14.0).mx(5.0).bg(p.divider));
                }

                // Native cpui always-on-top pin button (28x28px matching Close).
                // Unpinned: Ghost with `text2` (restrained beside `Close`, never
                // looking disabled). Pinned: Secondary with soft cobalt wash matching
                // topbar status pills + crisp `primary` `PinOff` icon.
                let pin_tip = t_pub(if state.pinned {
                    "tip_unpin_window"
                } else {
                    "tip_pin_window"
                });
                let hc = crate::theme::contrast::active();
                let mut pin_th = ui.theme();
                pin_th.font_size_sm = 14.0;
                if state.pinned {
                    if hc {
                        pin_th.secondary = p.primary;
                        pin_th.secondary_foreground = p.on_primary;
                    } else {
                        pin_th.secondary = p.l0.mix(p.primary, if p.dark { 0.18 } else { 0.12 });
                        pin_th.secondary_foreground = p.primary;
                    }
                } else {
                    pin_th.foreground = if hc { p.text1 } else { p.text2 };
                    pin_th.muted = p.l2;
                }
                let mut pin_clicked = false;
                ui.with_theme_body(pin_th, |ui| {
                    let mut btn = ui.button(&pin_tip).small();
                    btn = if state.pinned {
                        btn.icon(IconName::PinOff)
                    } else {
                        btn.ghost().icon(IconName::Pin)
                    };
                    pin_clicked = btn.icon_only().tooltip(&pin_tip).clicked();
                });
                if pin_clicked {
                    state.pinned = !state.pinned;
                    apply_window_pinned(ui, state);
                    crate::automation::save_window_pinned(state.pinned);
                }

                if crate::ui::widgets::window_close_btn(ui, p, &t_pub("tip_close_tray")) {
                    MAIN_VISIBLE.store(false, Ordering::SeqCst);
                    MAIN_HIDDEN_SINCE.store(mono_secs_now(), Ordering::SeqCst);
                    ui.hide_window();
                }
            });
        });
}
