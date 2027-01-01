//! CandyKit v4 × `cpui` main window shell, custom `cpui` tray right-click
//! menu, event bridge, navigation rail, custom draggable topbar, unified update
//! modal, confirm dialogs, toast host, and 2-tier idle memory reclamation.

mod chrome;
pub mod countdown;
mod modals;
mod shell;

pub(crate) use chrome::apply_frameless_dwm_chrome;
pub use chrome::prepare_file_dialog;
use chrome::{apply_window_pinned, sync_native_window_chrome};
use modals::{execute_undo, flush_toasts, render_confirm_dialog, render_update_modal};
pub(crate) use shell::topbar::topbar_pill;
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
    App, AppControl, Appearance, Edges, Options, Shortcut, Sizing, Style, ToastPosition, Ui, Waker,
    Window,
};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::Graphics::Dwm::DwmSetWindowAttribute;
use windows::Win32::UI::WindowsAndMessaging::{
    IMAGE_ICON, LR_DEFAULTCOLOR, LR_SHARED, LoadImageW, SendMessageW,
};
use windows::core::PCWSTR;

use crate::selfupdate::{Phase, UpdateOffer};
use crate::ui::pages::table::{PAGES, any_overlay_open, spec_for};
use crate::ui::state::{
    ConfirmModal, Page, ToastKind, TrayMenuState, UiCmd, UiState, UndoPayload, UpdateModal,
};
use crate::ui::tokens::{
    CandyPalette, DARK, FS_CTRL, FS_MODAL, LIGHT, R_MENU, SIDEBAR_W, build_cpui_theme, candy_fonts,
    candy_locale, decel, high_contrast_palette, palette,
};
use crate::ui::widgets::{ContainerDynExt, ghost_accent_btn};
use crate::{t_args, t_pub};

cpui::actions! {
    enum AppAction {
        Undo = "candykit.undo",
    }
}

const WINDOW_W: u32 = 900;
const WINDOW_H: u32 = 580;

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
    crate::app::AppRuntime::global()
        .bus()
        .publish(crate::app::AppEvent::UiRefresh);
}

pub fn notify_theme_changed() {
    crate::app::AppRuntime::global()
        .bus()
        .publish(crate::app::AppEvent::ThemeUpdated);
}

pub fn open_update_offer(offer: UpdateOffer) {
    send_cmd(UiCmd::OpenUpdateOffer(offer));
}

pub fn push_toast(kind: ToastKind, message: impl Into<String>) {
    crate::app::AppRuntime::global()
        .bus()
        .publish(crate::app::AppEvent::Toast {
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
    let lang = crate::current_lang();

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
        .locale(candy_locale(lang))
        .fonts(candy_fonts(lang));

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
            .pause_loading_when_unfocused(true)
            .popups_outside(true)
            .themes(
                build_cpui_theme(false, reduced),
                build_cpui_theme(true, reduced),
            )
            .appearance(if dark {
                Appearance::Dark
            } else {
                Appearance::Light
            })
            .locale(candy_locale(self.state.lang))
            .fonts(candy_fonts(self.state.lang))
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
        self.state.lang = crate::current_lang();
        pages::monitor::refresh_local_versions_now(&mut self.state);
        pages::agents::maybe_refresh_on_open(&mut self.state);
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
        app.focus_window(Window::MAIN);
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

        // Drain the unified v4 EventBus (tasks routed via PAGES, shell events folded).
        let bus_cmds = shell::dispatch::drain_event_bus(&mut self.state);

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
            bus_cmds.into_iter().chain(q.drain(..)).collect()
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
                    self.state.navigate_to(page);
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
                    pages::hosts::ensure_loaded(&mut self.state);
                    let has_hosts = self.state.hosts.has_custom_presets();
                    let has_agents = pages::agents::is_active_for_surfaces(&mut self.state);
                    let extra_rows = usize::from(has_hosts) + usize::from(has_agents);
                    let placement =
                        tray_menu::compute_placement(cursor_px, work_area_px, dpi, extra_rows);
                    self.state.dark = crate::theme::is_dark();
                    self.state.reduced_motion = !crate::popups::client_area_animations();
                    self.state.lang = crate::current_lang();
                    self.state.tray_theme_synced = None;
                    self.state.tray_locale_synced = None;
                    self.state.tray_menu = Some(TrayMenuState {
                        placement,
                        had_focus: false,
                        chrome_dark: None,
                        active_idx: None,
                        keyboard_nav: false,
                        hosts_view: false,
                        agents_view: false,
                    });
                    TRAY_MENU_OPEN.store(true, Ordering::SeqCst);
                    let opts = tray_menu::window_options(
                        placement,
                        self.state.dark,
                        self.state.lang,
                        extra_rows,
                    );
                    app.open_window(tray_win, opts);
                }
                UiCmd::OpenCountdown(kind) => {
                    let key = countdown::window_key(kind);
                    self.state.dark = crate::theme::is_dark();
                    self.state.reduced_motion = !crate::popups::client_area_animations();
                    self.state.lang = crate::current_lang();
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
                        self.state.lang,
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
                    self.state.lang = crate::current_lang();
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
            self.state.lang = crate::current_lang();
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
        if *locale_synced != Some(self.state.lang) {
            *locale_synced = Some(self.state.lang);
            ui.set_locale(candy_locale(self.state.lang));
        }

        // Dispatch secondary custom tray-menu window
        if ui.window() == tray_menu::tray_window_key() {
            let dark = self.state.dark;
            let p = palette(dark);
            let mut tray_menu_state = self.state.tray_menu.take();
            let should_close = if let Some(menu) = tray_menu_state.as_mut() {
                tray_menu::render(ui, &p, menu, &mut self.state, dark)
            } else {
                true
            };
            self.state.tray_menu = tray_menu_state;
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

        for key in self.state.open_dialog_queue.drain(..) {
            ui.open_dialog(key);
        }
        for key in self.state.close_dialog_queue.drain(..) {
            ui.close_dialog(key);
        }

        ui.set_toast_position(ToastPosition::BottomRight);
        ui.set_toast_width(272.0);
        ui.set_toast_insets(Edges {
            left: SIDEBAR_W,
            top: 48.0,
            ..Edges::default()
        });
        flush_toasts(ui, &mut self.state);

        if ui.action(AppAction::Undo)
            && let Some(payload) = self.state.pop_fresh_undo(Duration::from_secs(10))
        {
            execute_undo(&mut self.state, payload);
        }

        // Main-window keyboard shortcuts (derived from `PAGES` order; Ctrl+1..9, Ctrl+0 for 10th, Ctrl+, for Settings).
        if !any_overlay_open(&self.state) {
            for (idx, spec) in PAGES.iter().enumerate() {
                if spec.page == Page::Settings {
                    if ui.shortcut_pressed(Shortcut::command(',')) {
                        self.state.navigate_to(Page::Settings);
                        break;
                    }
                    continue;
                }
                let ch = if idx < 9 {
                    (b'1' + idx as u8) as char
                } else if idx == 9 {
                    '0'
                } else {
                    continue;
                };
                if ui.shortcut_pressed(Shortcut::command(ch)) {
                    self.state.navigate_to(spec.page);
                    break;
                }
            }
            // Do not hijack Ctrl+Z while the Hosts local text editor is active.
            let in_hosts_editor = self.state.page == Page::Hosts
                && self.state.hosts.selected_id.as_deref().is_some_and(|id| {
                    self.state.hosts.draft.iter().any(|p| {
                        p.meta.id == id
                            && p.meta.source == candykit_core::hosts::HostsSourceKind::Local
                    })
                });
            if !in_hosts_editor
                && ui.shortcut_pressed(Shortcut::command('z'))
                && let Some(payload) = self.state.pop_fresh_undo(Duration::from_secs(6))
            {
                execute_undo(&mut self.state, payload);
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
        let spec = spec_for(self.state.page);
        let mut hide_requested = false;
        root.body(|ui| {
            shell::rail::render(ui, &p, &mut self.state);

            // Native cpui vertical separator between rail and main column
            ui.vertical_separator();

            // Main column: 48px merged draggable topbar + optional sticky sub-toolbar + body
            ui.column().w(Sizing::FILL).h_fill().bg(p.l0).body(|ui| {
                hide_requested = shell::topbar::render(ui, &p, &mut self.state);

                // Optional sticky sub-toolbar stays anchored while body scrolls
                if let Some(header_fn) = spec.header {
                    ui.column().w_fill().px(20.0).pt(2.0).pb(8.0).body(|ui| {
                        header_fn(ui, &p, &mut self.state);
                    });
                }

                // Unified window-level sticky UAC batch bar (stays visible across all tabs & pages)
                shell::uac_bar::render(ui, &p, &mut self.state);

                let owns_scroll = (spec.owns_scroll)(&self.state);

                // Subtle 1px divider emerges cleanly only when scrolled
                let scroll_t = ui.animate_with(
                    "page_scroll_chrome",
                    if !owns_scroll && self.state.page_scrolled {
                        1.0
                    } else {
                        0.0
                    },
                    decel(0.12, self.state.reduced_motion),
                );
                ui.container(
                    Style::default()
                        .w_fill()
                        .h(1.0)
                        .bg(p.divider.alpha(scroll_t)),
                );

                if owns_scroll {
                    self.state.reset_scroll = false;
                    self.state.page_scrolled = false;
                    ui.column()
                        .w_fill()
                        .h(Sizing::FILL)
                        .px(20.0)
                        .pt(2.0)
                        .pb(16.0)
                        .body(|ui| {
                            (spec.render)(ui, &p, &mut self.state);
                        });
                } else {
                    let scroll_resp = ui
                        .scroll()
                        .w_fill()
                        .h(Sizing::FILL)
                        .px(20.0)
                        .pt(2.0)
                        .pb(16.0)
                        .body_with_response(|ui| {
                            ui.column().w_fill().body(|ui| {
                                (spec.render)(ui, &p, &mut self.state);
                            });
                        });
                    if self.state.reset_scroll {
                        self.state.reset_scroll = false;
                        self.state.page_scrolled = false;
                        ui.set_scroll_offset(&scroll_resp, 0.0);
                    } else {
                        self.state.page_scrolled = ui.scroll_offset(&scroll_resp) > 2.0;
                    }
                }
            });
        });

        if hide_requested {
            MAIN_VISIBLE.store(false, Ordering::SeqCst);
            MAIN_HIDDEN_SINCE.store(mono_secs_now(), Ordering::SeqCst);
            ui.hide_window();
        }

        // ---- Right-side grouped L1-card sheets & modals --------------------
        for page_spec in &PAGES {
            if let Some(overlay_fn) = page_spec.overlays {
                overlay_fn(ui, &p, &mut self.state);
            }
        }
        render_confirm_dialog(ui, &mut self.state);
        render_update_modal(ui, &p, &mut self.state);
    }
}
