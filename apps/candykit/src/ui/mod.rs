//! CandyKit v3.0 × `cpui` main window shell, custom `cpui` tray right-click
//! menu, event bridge, navigation rail, custom draggable topbar, unified update
//! modal, confirm dialogs, toast host, and 2-tier idle memory reclamation.

pub mod countdown;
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
    CandyPalette, DARK, FS_BODY, FS_CTRL, FS_META, FS_MODAL, FS_SUB, LIGHT, R_MENU,
    build_cpui_theme, candy_fonts, candy_locale, decel, high_contrast_palette, palette,
};
use crate::ui::widgets::{ContainerDynExt, UiDynExt, draw_brand_logo, ghost_accent_btn};
use crate::{t_args, t_pub};

cpui::actions! {
    enum AppAction {
        Undo = "candykit.undo",
    }
}

const WINDOW_W: u32 = 700;
const WINDOW_H: u32 = 540;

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
            work_h_logical.saturating_sub(16).clamp(420, WINDOW_H)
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
        if app.windows().contains(&Window::MAIN) {
            self.state.last_applied_pinned = None;
            app.focus_window(Window::MAIN);
        } else {
            self.state.hwnd_configured = false;
            self.state.cloak_stage = 2;
            self.state.last_icon_sys_dark = None;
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
            *crate::runtime::lock(&CPUI_WAKER) = Some(app.waker());
            self.waker_installed = true;
            crate::request_update_refresh();
            if self.start_visible {
                self.open_or_focus_main(app);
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
                    self.state.dark = crate::theme::is_dark();
                    self.state.reduced_motion = !crate::popups::client_area_animations();
                    self.state.main_theme_synced = None;
                    self.state.tray_theme_synced = None;
                    self.state.idle_countdown_theme_synced = None;
                    self.state.action_countdown_theme_synced = None;
                    self.state.last_border_dark = None;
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
            left: 68.0,
            top: 40.0,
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
            || self.state.licenses_open;
        if !overlay_open {
            for (ch, page) in [
                ('1', Page::Home),
                ('2', Page::Power),
                ('3', Page::Theme),
                ('4', Page::Auto),
                ('5', Page::Ctx),
                ('6', Page::Hud),
                ('7', Page::Settings),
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

        // Synchronized 170ms Decelerate theme palette interpolation (or system High Contrast)
        let theme_t = ui.animate_with(
            "candy_theme_mix",
            if self.state.dark { 1.0 } else { 0.0 },
            decel(0.17, self.state.reduced_motion),
        );
        self.state.theme_t = theme_t;
        let p =
            high_contrast_palette().unwrap_or_else(|| CandyPalette::lerp(&LIGHT, &DARK, theme_t));

        // ---- Root Layout: Full-Height 68px Left Rail + Main Column ---------
        // Poll async Context Menu Manager elevated operations (HKLM batch apply / entry delete).
        poll_ctx_mgr_op(ui, &mut self.state);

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

            // Main column: 40px custom draggable topbar + sticky page header + scrollable body
            ui.column().w(Sizing::FILL).h_fill().bg(p.l0).body(|ui| {
                render_topbar(ui, &p, &mut self.state);

                // Sticky page header stays anchored while body scrolls
                ui.column()
                    .w_fill()
                    .px(20.0)
                    .pt(6.0)
                    .pb(8.0)
                    .body(|ui| match self.state.page {
                        Page::Home => pages::home::render_header(ui, &p, &mut self.state, lh),
                        Page::Power => pages::power::render_header(ui, &p),
                        Page::Theme => pages::theme_page::render_header(ui, &p, &mut self.state),
                        Page::Auto => pages::auto_page::render_header(ui, &p, &mut self.state),
                        Page::Ctx => pages::ctx_page::render_header(ui, &p, &mut self.state),
                        Page::Hud => pages::hud_page::render_header(ui, &p, &mut self.state),
                        Page::Settings => pages::settings_page::render_header(ui, &p),
                    });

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
                            Page::Theme => pages::theme_page::render(ui, &p, &mut self.state),
                            Page::Auto => pages::auto_page::render(ui, &p, &mut self.state),
                            Page::Ctx => pages::ctx_page::render(ui, &p, &mut self.state),
                            Page::Hud => pages::hud_page::render(ui, &p, &mut self.state),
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
        pages::settings_page::render_licenses_drawer(ui, &p, &mut self.state);
        render_confirm_dialog(ui, &mut self.state);
        render_update_modal(ui, &p, &mut self.state);
    }
}

fn render_left_rail(ui: &mut Ui<'_>, p: &CandyPalette, state: &mut UiState, window_h: f32) {
    let raw_slide = ui.animate_with(
        "candy_rail_slide",
        if state.rail_flip { 1.0 } else { 0.0 },
        decel(0.165, state.reduced_motion),
    );
    let slide_t = if state.rail_flip {
        raw_slide
    } else {
        1.0 - raw_slide
    };
    if state.page == Page::Settings {
        let next_y = UiState::rail_y_for(Page::Settings, window_h);
        state.rail_to_y = next_y;
        if slide_t >= 0.999 {
            state.rail_from_y = next_y;
        }
    }
    let indicator_y = state.rail_from_y + (state.rail_to_y - state.rail_from_y) * slide_t;
    state.rail_shown_y = indicator_y;

    ui.stack().w(68.0).h_fill().bg(p.l0).body(|ui| {
        // Sliding PrimaryContainer active indicator pill (165ms Decelerate)
        ui.container(
            Style::default()
                .absolute()
                .left(7.0)
                .top(indicator_y)
                .w(54.0)
                .h(46.0)
                .rounded(R_MENU)
                .bg(p.primary_container),
        );

        ui.column()
            .w(68.0)
            .h_fill()
            .px(6.0)
            .py(12.0)
            .items_center()
            .gap(3.0)
            .body(|ui| {
                let logo_resp = ui
                    .row()
                    .w(34.0)
                    .h(34.0)
                    .items_center()
                    .justify_center()
                    .mb(8.0)
                    .body_with_response(|ui| {
                        draw_brand_logo(ui, 28.0, state.theme_t);
                    });
                ui.tooltip_with(
                    &logo_resp,
                    format!("CandyKit v{}", crate::version_with_arch()),
                );

                let mut next_page: Option<Page> = None;
                for (page, icon, key) in [
                    (Page::Home, IconName::Modules, "nav_home"),
                    (Page::Power, IconName::Zap, "nav_power"),
                    (Page::Theme, IconName::Sun, "nav_theme"),
                    (Page::Auto, IconName::Clock, "nav_auto"),
                    (Page::Ctx, IconName::Menu, "nav_ctx"),
                    (Page::Hud, IconName::Keyboard, "nav_hud"),
                ] {
                    if rail_button(
                        ui,
                        p,
                        icon,
                        &t_pub(key),
                        state.page == page,
                        state.reduced_motion,
                    ) {
                        next_page = Some(page);
                    }
                }

                ui.spacer();

                if rail_button(
                    ui,
                    p,
                    IconName::Gear,
                    &t_pub("nav_settings"),
                    state.page == Page::Settings,
                    state.reduced_motion,
                ) {
                    next_page = Some(Page::Settings);
                }

                if let Some(target) = next_page {
                    state.navigate_to(target, window_h);
                }
            });
    });
}

fn rail_button(
    ui: &mut Ui<'_>,
    p: &CandyPalette,
    icon: IconName,
    label: &str,
    active: bool,
    reduced_motion: bool,
) -> bool {
    let t = ui.animate_with(
        ("rail_fg", label),
        if active { 1.0 } else { 0.0 },
        decel(0.14, reduced_motion),
    );
    let fg = p.text2.mix(p.on_primary_container, t);
    let mut btn = ui
        .column()
        .w(54.0)
        .h(46.0)
        .rounded(R_MENU)
        .items_center()
        .justify_center()
        .gap(3.0);
    if !active {
        btn = btn
            .hover(move |s| s.bg(p.l2))
            .active(move |s| s.bg(p.row_active));
    }
    let resp = btn.body_with_response(|ui| {
        ui.icon(icon).size(16.0).text_color(fg);
        ui.text(label)
            .text_size(FS_META)
            .font_medium()
            .text_color(fg);
    });
    resp.clicked()
}

fn render_topbar(ui: &mut Ui<'_>, p: &CandyPalette, state: &mut UiState) {
    let power = crate::effective_power_state();
    let timed = crate::timed_nosleep_state();
    let status_pill: Option<String> = if let Some((rem, _)) = timed {
        let secs = rem.as_secs();
        let mmss = format!("{:02}:{:02}", secs / 60, secs % 60);
        Some(t_args("status_pill_timed", &[&mmss]))
    } else if power.awake {
        Some(t_pub("status_pill_awake"))
    } else if power.idle_running() {
        Some(t_pub("status_pill_idle"))
    } else {
        None
    };

    let downloading_update = match crate::selfupdate::phase() {
        Phase::Downloading { version, percent } => Some((version, percent)),
        _ => None,
    };
    let stable_update_ver = if downloading_update.is_none() && state.show_stable_update_pill {
        crate::selfupdate::pending_update_version()
    } else {
        None
    };

    ui.row()
        .w_fill()
        .h(40.0)
        .pl(20.0)
        .pr(8.0)
        .justify_between()
        .items_center()
        .drag_window()
        .body(|ui| {
            ui.row().items_center().gap(9.0).body(|ui| {
                ui.text("CandyKit")
                    .text_size(FS_BODY)
                    .font_semibold()
                    .text_color(p.text1);

                if let Some(pill_text) = &status_pill {
                    let can_jump = state.page != Page::Power;
                    let hc = crate::theme::contrast::active();
                    let (pill_bg, pill_bg_hover, pill_bg_active, pill_border, pill_border_hover) =
                        if hc {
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
                    if can_jump {
                        pill = pill
                            .hover(move |s| s.bg(pill_bg_hover).border(1.0, pill_border_hover))
                            .active(move |s| s.bg(pill_bg_active).border(1.0, pill_border_hover));
                    }
                    let resp = pill.body_with_response(|ui| {
                        ui.container(Style::default().w(6.0).h(6.0).rounded(99.0).bg(dot_bg));
                        ui.text(pill_text)
                            .text_size(FS_SUB)
                            .font_medium()
                            .tabular_nums(true)
                            .text_color(p.on_primary_container);
                    });
                    if can_jump {
                        ui.tooltip_with(&resp, t_pub("tip_home_power_supply"));
                        if resp.clicked() {
                            let win_h = state.last_window_h;
                            state.navigate_to(Page::Power, win_h);
                        }
                    }
                }

                if crate::cfg_map(|c| c.key_hud_enabled) {
                    let can_jump =
                        state.page != Page::Hud || state.hud_tab != state::HudSubTab::Keyboard;
                    let hc = crate::theme::contrast::active();
                    let (pill_bg, pill_bg_hover, pill_bg_active, pill_border, pill_border_hover) =
                        if hc {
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
                    if can_jump {
                        pill = pill
                            .hover(move |s| s.bg(pill_bg_hover).border(1.0, pill_border_hover))
                            .active(move |s| s.bg(pill_bg_active).border(1.0, pill_border_hover));
                    }
                    let resp = pill.body_with_response(|ui| {
                        ui.container(Style::default().w(6.0).h(6.0).rounded(99.0).bg(dot_bg));
                        ui.text(t_pub("status_pill_key_hud"))
                            .text_size(FS_SUB)
                            .font_medium()
                            .text_color(p.on_primary_container);
                    });
                    if can_jump {
                        ui.tooltip_with(&resp, t_pub("tip_topbar_key_hud"));
                        if resp.clicked() {
                            let win_h = state.last_window_h;
                            state.hud_tab = state::HudSubTab::Keyboard;
                            state.navigate_to(Page::Hud, win_h);
                        }
                    }
                }
            });

            ui.row().items_center().gap(4.0).body(|ui| {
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
                    let hc = crate::theme::contrast::active();
                    let (pill_bg, pill_bg_hover, pill_bg_active, pill_border, pill_border_hover) =
                        if hc {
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
                    let resp = ui
                        .row()
                        .h(24.0)
                        .px(9.0)
                        .rounded(99.0)
                        .items_center()
                        .gap(5.0)
                        .bg(pill_bg)
                        .border(1.0, pill_border)
                        .hover(move |s| s.bg(pill_bg_hover).border(1.0, pill_border_hover))
                        .active(move |s| s.bg(pill_bg_active).border(1.0, pill_border_hover))
                        .body_with_response(|ui| {
                            ui.container(Style::default().w(6.0).h(6.0).rounded(99.0).bg(dot_bg));
                            ui.text(&pill_lbl)
                                .text_size(FS_SUB)
                                .font_medium()
                                .tabular_nums(true)
                                .text_color(p.on_primary_container);
                        });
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

                // Native cpui always-on-top pin button (always Ghost — no resting
                // box; switches quietly from muted neutral `text3` to understated
                // dusty mineral cobalt when pinned, with subtle tinted hover/press).
                let pin_tip = t_pub(if state.pinned {
                    "tip_unpin_window"
                } else {
                    "tip_pin_window"
                });
                let mut pin_th = ui.theme();
                if state.pinned {
                    pin_th.foreground = p.text3.mix(p.primary, 0.65);
                    pin_th.muted = p.l2.mix(p.primary_container, 0.60);
                } else {
                    pin_th.foreground = p.text3;
                    pin_th.muted = p.l2;
                }
                let mut pin_clicked = false;
                ui.with_theme_body(pin_th, |ui| {
                    pin_clicked = ui
                        .button(&pin_tip)
                        .ghost()
                        .small()
                        .icon(IconName::Pin)
                        .icon_only()
                        .tooltip(&pin_tip)
                        .clicked();
                });
                if pin_clicked {
                    state.pinned = !state.pinned;
                    apply_window_pinned(ui, state);
                    crate::automation::save_window_pinned(state.pinned);
                }

                if crate::ui::widgets::ghost_icon_btn(
                    ui,
                    p,
                    IconName::Close,
                    &t_pub("tip_close_tray"),
                    true,
                    false,
                ) {
                    MAIN_VISIBLE.store(false, Ordering::SeqCst);
                    MAIN_HIDDEN_SINCE.store(mono_secs_now(), Ordering::SeqCst);
                    ui.hide_window();
                }
            });
        });
}

fn render_confirm_dialog(ui: &mut Ui<'_>, state: &mut UiState) {
    let Some(kind) = state.confirm_modal else {
        return;
    };
    let (title, body, cancel_lbl, ok_lbl, danger) = match kind {
        ConfirmModal::RestoreDefaultAppearance => (
            t_pub("settings_restore_default_confirm_title"),
            t_pub("settings_restore_default_confirm"),
            t_pub("common_cancel"),
            t_pub("btn_restore_default"),
            true,
        ),
        ConfirmModal::ResetSettings => (
            t_pub("settings_reset_confirm_title"),
            t_pub("settings_reset_confirm_body"),
            t_pub("common_cancel"),
            t_pub("settings_reset_btn"),
            true,
        ),
        ConfirmModal::Win11ClassicToggle(enable) => (
            t_pub("ctx_win11_switch"),
            t_pub(if enable {
                "ctx_win11_confirm_on"
            } else {
                "ctx_win11_confirm_off"
            }),
            t_pub("common_cancel"),
            t_pub("btn_continue_restart"),
            false,
        ),
        ConfirmModal::DiscardAutoDrawer
        | ConfirmModal::DiscardCtxDrawer
        | ConfirmModal::DiscardCtxMgrDrawer => (
            t_pub("drawer_discard_title"),
            t_pub("drawer_discard_body"),
            t_pub("btn_keep_editing"),
            t_pub("btn_discard"),
            true,
        ),
        ConfirmModal::ApplyPendingHklm => (
            t_pub("ctxm_uac_title"),
            t_args(
                "ctxm_uac_desc",
                &[&state.ctx_mgr.pending_hklm.len().to_string()],
            ),
            t_pub("common_cancel"),
            t_pub("ctxm_uac_confirm"),
            false,
        ),
        ConfirmModal::RestoreAllManaged => (
            t_pub("ctxm_restore_confirm_title"),
            t_pub("ctxm_restore_confirm_body"),
            t_pub("common_cancel"),
            t_pub("ctxm_restore_confirm_btn"),
            true,
        ),
        ConfirmModal::DeleteManagedEntry => {
            let name = state
                .ctx_mgr
                .pending_delete_id
                .as_ref()
                .and_then(|id| state.ctx_mgr.items.iter().find(|e| &e.id == id))
                .map(|e| e.title.clone())
                .unwrap_or_default();
            (
                t_pub("ctxm_delete_title"),
                t_args("ctxm_delete_desc", &[&name]),
                t_pub("common_cancel"),
                t_pub("ctxm_delete_confirm"),
                true,
            )
        }
    };

    let mut dlg = ui
        .alert_dialog("confirm_modal", title)
        .description(body)
        .cancel(cancel_lbl)
        .confirm(ok_lbl);
    if danger {
        dlg = dlg.danger();
    }
    let confirmed = dlg.confirmed();
    if confirmed {
        state.confirm_modal = None;
        match kind {
            ConfirmModal::RestoreDefaultAppearance => {
                if crate::theme::engine::restore_appearance(true, 2) {
                    state.toast(ToastKind::Info, t_pub("settings_restore_started"));
                }
            }
            ConfirmModal::ResetSettings => match crate::runtime::reset_settings() {
                Ok(()) => {
                    crate::clear_timed_nosleep();
                    crate::clear_theme_snooze();
                    crate::warning::cancel_warning("settings reset");
                    crate::popups::cancel_action();

                    state.pinned = false;
                    apply_window_pinned(ui, state);
                    crate::automation::save_window_pinned(false);

                    let autostart_failed = crate::system::autostart_is_enabled()
                        && !crate::system::autostart_disable();
                    state.autostart_enabled = Some(autostart_failed);

                    crate::apply_language("auto");
                    state.chinese = crate::i18n_is_chinese();
                    state.main_locale_synced = None;
                    state.tray_locale_synced = None;
                    state.idle_countdown_locale_synced = None;
                    state.action_countdown_locale_synced = None;
                    crate::system::unregister_all();
                    crate::popups::hide_key_hud();
                    crate::find_mouse::hide();
                    crate::ctx::menu::sync("reset");
                    crate::refresh_battery();
                    crate::apply_stay_awake();
                    crate::refresh_status();
                    crate::request_update_refresh();
                    crate::theme::apply_to_all();

                    if autostart_failed {
                        state.toast(ToastKind::Warning, t_pub("settings_reset_autostart_warn"));
                    } else {
                        state.toast(ToastKind::Success, t_pub("settings_reset_done"));
                    }
                }
                Err(err) => {
                    state.toast(ToastKind::Error, err);
                }
            },
            ConfirmModal::Win11ClassicToggle(enable) => {
                if let Err(err) = crate::ctx::start_classic_toggle(enable) {
                    state.toast(ToastKind::Error, err);
                }
            }
            ConfirmModal::DiscardAutoDrawer => {
                if let Some((target, win_h)) = state.pending_nav.take() {
                    state.force_navigate_to(target, win_h);
                } else {
                    if let Some(d) = state.auto_drawer.as_mut() {
                        d.closing = true;
                    }
                    ui.close_dialog("auto_drawer");
                }
            }
            ConfirmModal::DiscardCtxDrawer => {
                if let Some((target, win_h)) = state.pending_nav.take() {
                    state.force_navigate_to(target, win_h);
                } else {
                    if let Some(d) = state.ctx_drawer.as_mut() {
                        d.closing = true;
                    }
                    ui.close_dialog("ctx_drawer");
                }
            }
            ConfirmModal::DiscardCtxMgrDrawer => {
                if let Some((target, win_h)) = state.pending_nav.take() {
                    state.force_navigate_to(target, win_h);
                } else {
                    state.ctx_mgr.sheet_closing = true;
                    ui.close_dialog("ctx_mgr_drawer");
                }
            }
            ConfirmModal::RestoreAllManaged => {
                pages::ctx_page::restore_all_managed(state);
            }
            ConfirmModal::ApplyPendingHklm => {
                if !state.ctx_mgr.op_busy {
                    let patches = state.ctx_mgr.pending_hklm.clone();
                    let (tx, rx) = std::sync::mpsc::channel();
                    if std::thread::Builder::new()
                        .name("ctx-hklm-apply".into())
                        .spawn(move || {
                            let result = crate::ctx::manager::apply_hklm_batch(&patches);
                            let _ = tx.send(state::CtxMgrOpResult::AppliedHklm { patches, result });
                            crate::ui::notify_refresh();
                        })
                        .is_ok()
                    {
                        state.ctx_mgr.op_busy = true;
                        state.ctx_mgr.op_rx = Some(rx);
                    } else {
                        state.toast(ToastKind::Warning, t_pub("ctxm_uac_failed"));
                    }
                }
            }
            ConfirmModal::DeleteManagedEntry => {
                if !state.ctx_mgr.op_busy
                    && let Some(id) = state.ctx_mgr.pending_delete_id.take()
                    && let Some(entry) = state.ctx_mgr.items.iter().find(|e| e.id == id).cloned()
                {
                    let title = entry.title.clone();
                    let (tx, rx) = std::sync::mpsc::channel();
                    if std::thread::Builder::new()
                        .name("ctx-delete".into())
                        .spawn(move || {
                            let result = crate::ctx::manager::delete_entry(&entry);
                            let _ =
                                tx.send(state::CtxMgrOpResult::DeletedEntry { id, title, result });
                            crate::ui::notify_refresh();
                        })
                        .is_ok()
                    {
                        state.ctx_mgr.op_busy = true;
                        state.ctx_mgr.op_rx = Some(rx);
                    } else {
                        state.toast(ToastKind::Warning, t_pub("ctxm_uac_failed"));
                    }
                }
            }
        }
    } else if ui.dialog_dismissed("confirm_modal") {
        state.confirm_modal = None;
        state.pending_nav = None;
        state.ctx_mgr.pending_tab = None;
        state.ctx_mgr.pending_delete_id = None;
    }
}

fn poll_ctx_mgr_op(ui: &mut Ui<'_>, state: &mut UiState) {
    let received = state
        .ctx_mgr
        .op_rx
        .as_ref()
        .and_then(|rx| rx.try_recv().ok());
    let Some(res) = received else {
        return;
    };
    state.ctx_mgr.op_busy = false;
    state.ctx_mgr.op_rx = None;
    match res {
        state::CtxMgrOpResult::AppliedHklm { patches, result } => match result {
            Ok(()) => {
                let count = patches.len();
                for patch in &patches {
                    if let Some(entry) = state.ctx_mgr.items.iter().find(|e| e.id == patch.id) {
                        let orig = state
                            .ctx_mgr
                            .modified_originals
                            .entry(entry.id.clone())
                            .or_insert_with(|| (entry.mode, entry.title.clone()))
                            .clone();
                        if patch.mode == orig.0 && patch.title == orig.1 {
                            state.ctx_mgr.modified_originals.remove(&entry.id);
                        }
                    }
                }
                state.ctx_mgr.pending_hklm.retain(|p| {
                    !patches
                        .iter()
                        .any(|a| a.id == p.id && a.mode == p.mode && a.title == p.title)
                });
                pages::ctx_page::start_async_scan(state, false);
                state.toast(
                    ToastKind::Success,
                    t_args("ctxm_uac_done", &[&count.to_string()]),
                );
                if let Some(next_tab) = state.ctx_mgr.pending_tab.take() {
                    state.ctx_tab = next_tab;
                    state.reset_scroll = true;
                }
                if let Some((next_page, wh)) = state.pending_nav.take() {
                    state.force_navigate_to(next_page, wh);
                }
            }
            Err(err) => {
                state.ctx_mgr.pending_tab = None;
                state.pending_nav = None;
                state.toast(ToastKind::Warning, err);
            }
        },
        state::CtxMgrOpResult::DeletedEntry { id, title, result } => match result {
            Ok(need_refresh) => {
                state.ctx_mgr.pending_hklm.retain(|p| p.id != id);
                state.ctx_mgr.modified_originals.remove(&id);
                state.ctx_mgr.sheet_closing = true;
                ui.close_dialog("ctx_mgr_drawer");
                pages::ctx_page::start_async_scan(state, false);
                if need_refresh {
                    state.ctx_mgr.needs_explorer_refresh = true;
                }
                state.toast(ToastKind::Success, t_args("ctxm_delete_done", &[&title]));
            }
            Err(err) => {
                state.toast(ToastKind::Warning, err);
            }
        },
    }
}

fn render_update_modal(ui: &mut Ui<'_>, p: &CandyPalette, state: &mut UiState) {
    if ui.dialog_dismissed("update_modal")
        && let Some(m) = state.update_modal.as_mut()
        && !m.closing
    {
        if !m.prerelease && !matches!(crate::selfupdate::phase(), Phase::Downloading { .. }) {
            state.show_stable_update_pill = true;
        }
        m.closing = true;
    }
    let Some(modal) = state.update_modal.clone() else {
        return;
    };

    let mut dismiss = false;
    let mut start_update = false;
    let mut drawn = false;
    let phase = crate::selfupdate::phase();
    let downloading_pct = match phase {
        Phase::Downloading { percent, .. } => Some(percent),
        _ => None,
    };

    ui.dialog("update_modal").children(|ui| {
        drawn = true;
        ui.column().w_fill().gap(14.0).body(|ui| {
            ui.row()
                .w_fill()
                .justify_between()
                .items_center()
                .gap(8.0)
                .body(|ui| {
                    ui.text(t_pub("update_dialog_title"))
                        .text_size(FS_MODAL)
                        .font_semibold()
                        .text_color(p.text1);
                    let badge_text = if modal.prerelease {
                        t_args("update_badge_prerelease", &[&modal.version])
                    } else {
                        t_args("update_badge_stable", &[&modal.version])
                    };
                    let (tone_fg, tone_bg) = if modal.prerelease {
                        (p.warning, p.warning_bg)
                    } else {
                        (p.primary, p.primary_container)
                    };
                    let hc = crate::theme::contrast::active();
                    let (badge_bg, badge_border, badge_fg) = if hc {
                        (p.primary, p.primary, p.on_primary)
                    } else if p.dark {
                        (
                            p.l3.mix(tone_fg, 0.16),
                            p.l3.mix(tone_fg, 0.36),
                            if modal.prerelease {
                                p.warning
                            } else {
                                p.on_primary_container
                            },
                        )
                    } else {
                        (
                            tone_bg,
                            tone_bg.mix(tone_fg, 0.24),
                            if modal.prerelease {
                                p.warning
                            } else {
                                p.on_primary_container
                            },
                        )
                    };
                    ui.row()
                        .px(9.0)
                        .py(2.0)
                        .rounded(99.0)
                        .bg(badge_bg)
                        .border(1.0, badge_border)
                        .items_center()
                        .body(|ui| {
                            ui.text(&badge_text)
                                .text_size(FS_SUB)
                                .font_semibold()
                                .tabular_nums(true)
                                .text_color(badge_fg);
                        });
                });

            let sub = t_args(
                if modal.prerelease {
                    "update_confirm_prerelease_body"
                } else {
                    "update_confirm_body"
                },
                &[crate::APP_VERSION, &modal.version],
            );
            ui.text(&sub)
                .text_size(FS_CTRL)
                .tabular_nums(true)
                .text_color(p.text2);

            let note_bg = if p.dark { p.l1 } else { p.l0 };
            ui.column()
                .w_fill()
                .bg(note_bg)
                .border(1.0, p.outline)
                .rounded(R_MENU)
                .px(14.0)
                .py(12.0)
                .gap(10.0)
                .body(|ui| {
                    let hint = t_pub(if modal.prerelease {
                        "update_notes_hint_pre"
                    } else {
                        "update_notes_hint_stable"
                    });
                    ui.text(&hint).text_size(FS_CTRL).text_color(p.text2);
                    if let Some(pct) = downloading_pct {
                        let fraction = (pct > 0).then(|| (pct as f64 / 100.0).clamp(0.0, 1.0));
                        ui.progress(fraction).w_fill();
                    }
                });

            ui.separator();

            ui.row()
                .w_fill()
                .justify_between()
                .items_center()
                .gap(8.0)
                .body(|ui| {
                    if ghost_accent_btn(
                        ui,
                        p,
                        &t_pub("update_view_notes"),
                        Some(IconName::ArrowUpRight),
                    ) {
                        let url = format!(
                            "https://github.com/{}/releases/tag/v{}",
                            crate::selfupdate::source_repo(),
                            modal.version
                        );
                        pages::settings_page::open_shell_target(&url);
                    }

                    ui.row().items_center().gap(8.0).body(|ui| {
                        let later_lbl = if downloading_pct.is_some() {
                            t_pub("update_background")
                        } else {
                            t_pub("update_later")
                        };
                        if ui.button(later_lbl).small().clicked() {
                            dismiss = true;
                        }
                        let ok_lbl = if let Some(pct) = downloading_pct {
                            t_args("panel_update_downloading", &[&pct.to_string()])
                        } else if modal.prerelease {
                            t_pub("update_now_prerelease")
                        } else {
                            t_pub("update_now")
                        };
                        if ui
                            .button(&ok_lbl)
                            .primary()
                            .small()
                            .disabled(downloading_pct.is_some())
                            .clicked()
                        {
                            start_update = true;
                        }
                    });
                });
        });
    });

    if !modal.closing && start_update {
        let ver = modal.version.clone();
        if let Some(offer) = modal.offer {
            crate::selfupdate::begin_update_offer(offer);
        } else {
            crate::selfupdate::begin_update(ver.clone());
        }
        state.show_stable_update_pill = false;
        state.toast(ToastKind::Info, t_args("toast_downloading_update", &[&ver]));
    } else if !modal.closing && dismiss {
        if !modal.prerelease && downloading_pct.is_none() {
            state.show_stable_update_pill = true;
        }
        if let Some(m) = state.update_modal.as_mut() {
            m.closing = true;
        }
        ui.close_dialog("update_modal");
    } else if modal.closing && !drawn {
        state.update_modal = None;
    }
}

fn flush_toasts(ui: &mut Ui<'_>, state: &mut UiState) {
    let pending = std::mem::take(&mut state.toasts);
    for item in pending {
        let mut toast = ui.toast(&item.message);
        toast = match item.kind {
            ToastKind::Info => toast.primary().icon(IconName::Info),
            ToastKind::Success => toast.success().icon(IconName::Success),
            ToastKind::Warning => toast.warning().icon(IconName::Warning),
            ToastKind::Error => toast.danger().icon(IconName::Error),
        };
        if let Some(undo) = item.undo {
            state.last_undo = Some((undo, Instant::now()));
            toast = toast
                .action(t_pub("btn_undo"), AppAction::Undo)
                .duration(Duration::from_millis(4500));
        } else {
            toast = toast.duration(Duration::from_millis(2600));
        }
        drop(toast);
    }
}

fn execute_undo(state: &mut UiState, payload: UndoPayload) {
    match payload {
        UndoPayload::RestoreAutoRule { index, rule } => {
            let base = crate::runtime::lock(&crate::automation::RULES).clone();
            let mut next = base.clone();
            let pos = index.min(next.len());
            next.insert(pos, rule);
            if let Err(err) = crate::automation::rules::save_rules_to_config(&base, next) {
                state.toast(ToastKind::Error, err);
            } else {
                crate::apply_stay_awake();
                crate::refresh_status();
            }
        }
        UndoPayload::RestoreCtxRule { index, rule } => {
            let base = crate::runtime::lock(&crate::ctx::exec::CTX_RULES).clone();
            let mut next = base.clone();
            let pos = index.min(next.len());
            next.insert(pos, rule);
            if let Err(err) = crate::runtime::save_ctx_rules(&base, &next) {
                state.toast(ToastKind::Error, err.message());
            }
        }
        UndoPayload::RestoreWallpaper {
            path,
            light_was,
            dark_was,
        } => {
            let mut restore_light = false;
            let mut restore_dark = false;
            if let Err(err) = crate::edit_config(|c| {
                if !c
                    .theme_wallpapers
                    .iter()
                    .any(|p| p.eq_ignore_ascii_case(&path))
                {
                    c.theme_wallpapers.push(path.clone());
                }
                if light_was && c.theme_light_wallpaper.is_empty() {
                    c.theme_light_wallpaper = path.clone();
                    restore_light = true;
                }
                if dark_was && c.theme_dark_wallpaper.is_empty() {
                    c.theme_dark_wallpaper = path.clone();
                    restore_dark = true;
                }
            }) {
                state.toast(ToastKind::Error, err);
            } else if restore_light || restore_dark {
                let mut ch = crate::settings::model::AppearanceChanges::default();
                ch.wallpaper[0] = restore_light;
                ch.wallpaper[1] = restore_dark;
                crate::theme::engine::apply_current_side(ch);
            }
        }
    }
}

fn sync_native_window_chrome(ui: &Ui<'_>, state: &mut UiState) {
    let Ok(handle) = ui.window_handle() else {
        return;
    };
    let RawWindowHandle::Win32(win32) = handle.as_raw() else {
        return;
    };
    let hwnd = HWND(win32.hwnd.get() as *mut core::ffi::c_void);

    // 2-frame DWMWA_CLOAK cold-start gate: keeps the window invisible while
    // `winit` executes `ShowWindow` (preventing the 1-frame white DWM flash in
    // dark mode), forces a full post-show paint onto the live surface, then
    // uncloaks cleanly once painted.
    match state.cloak_stage {
        2 => {
            unsafe {
                let one: u32 = 1;
                let _ = DwmSetWindowAttribute(
                    hwnd,
                    windows::Win32::Graphics::Dwm::DWMWINDOWATTRIBUTE(13), // DWMWA_CLOAK
                    &one as *const u32 as *const core::ffi::c_void,
                    std::mem::size_of::<u32>() as u32,
                );
            }
            state.cloak_stage = 1;
            notify_refresh();
        }
        1 => {
            unsafe {
                let _ = windows::Win32::Graphics::Gdi::InvalidateRect(Some(hwnd), None, false);
            }
            state.cloak_stage = 0;
            notify_refresh();
        }
        0 => {
            unsafe {
                let zero: u32 = 0;
                let _ = DwmSetWindowAttribute(
                    hwnd,
                    windows::Win32::Graphics::Dwm::DWMWINDOWATTRIBUTE(13), // DWMWA_CLOAK
                    &zero as *const u32 as *const core::ffi::c_void,
                    std::mem::size_of::<u32>() as u32,
                );
            }
            state.cloak_stage = 255;
        }
        _ => {}
    }

    if !state.hwnd_configured || state.last_border_dark != Some(state.dark) {
        let first_configure = !state.hwnd_configured;
        state.hwnd_configured = true;
        state.last_border_dark = Some(state.dark);
        if first_configure {
            install_dpi_drag_subclass(hwnd);
            crate::request_update_refresh();
        }
        apply_frameless_dwm_chrome(hwnd, state.dark, crate::theme::bg_brush());
    }

    if state.file_dialog_open {
        let enabled =
            unsafe { windows::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled(hwnd).as_bool() };
        if !enabled || !ui.window_focused() {
            state.file_dialog_saw_blur = true;
        } else if state.file_dialog_saw_blur {
            state.file_dialog_open = false;
            state.file_dialog_saw_blur = false;
            state.last_applied_pinned = None;
        }
    }

    let effective_pinned = state.pinned && !state.file_dialog_open;
    if state.last_applied_pinned != Some(effective_pinned) {
        apply_window_pinned(ui, state);
    }

    let sys_dark = crate::theme::is_system_dark();
    if state.last_icon_sys_dark != Some(sys_dark) {
        state.last_icon_sys_dark = Some(sys_dark);
        let res_id: usize = if sys_dark { 5 } else { 1 };
        unsafe {
            if let Ok(module) = windows::Win32::System::LibraryLoader::GetModuleHandleW(None) {
                for (kind, size) in [(0usize, 16i32), (1usize, 32i32)] {
                    if let Ok(icon) = LoadImageW(
                        Some(module.into()),
                        PCWSTR(res_id as *const u16),
                        IMAGE_ICON,
                        size,
                        size,
                        LR_DEFAULTCOLOR | LR_SHARED,
                    ) {
                        let _ = SendMessageW(
                            hwnd,
                            0x0080,
                            Some(WPARAM(kind)),
                            Some(LPARAM(icon.0 as isize)),
                        );
                    }
                }
            }
        }
    }
}

/// Immediately yields `HWND_TOPMOST` before spawning a native OS `FileDialog`
/// so the dialog always opens in front of a pinned CandyKit window.
pub fn prepare_file_dialog(ui: &Ui<'_>, state: &mut UiState) {
    state.mark_file_dialog_open();
    apply_window_pinned(ui, state);
}

/// Applies Z-order topmost directly via `SetWindowPos` without triggering
/// `winit`'s `SetWindowLongW` + `SWP_FRAMECHANGED` frame rebuild (which causes
/// a full-window white flash on Windows). Automatically yields topmost while a
/// native OS `FileDialog` is open so the dialog is never covered.
fn apply_window_pinned(ui: &Ui<'_>, state: &mut UiState) {
    let Ok(handle) = ui.window_handle() else {
        return;
    };
    let RawWindowHandle::Win32(win32) = handle.as_raw() else {
        return;
    };
    let hwnd = HWND(win32.hwnd.get() as *mut core::ffi::c_void);
    let effective = state.pinned && !state.file_dialog_open;
    state.last_applied_pinned = Some(effective);
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{
            HWND_NOTOPMOST, HWND_TOPMOST, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SetWindowPos,
        };
        let insert_after = if effective {
            HWND_TOPMOST
        } else {
            HWND_NOTOPMOST
        };
        let _ = SetWindowPos(
            hwnd,
            Some(insert_after),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
        );
    }
}

const DPI_DRAG_SUBCLASS_ID: usize = 0x434B_4450; // "CKDP"

thread_local! {
    /// HWND currently inside a modal move/size loop (`WM_ENTERSIZEMOVE`..`WM_EXITSIZEMOVE`).
    static DPI_MOVING_HWND: std::cell::Cell<isize> = const { std::cell::Cell::new(0) };
    /// System-suggested outer top-left `(hwnd, x, y)` captured during `WM_DPICHANGED`.
    static DPI_SUGGESTED_POS: std::cell::Cell<Option<(isize, i32, i32)>> =
        const { std::cell::Cell::new(None) };
}

/// Unified Win11 `DWMWCP_ROUND` + `DWMWA_BORDER_COLOR` + Win10 1px drop-shadow
/// fallback + pre-show class background brush shared by the main window,
/// tray context menu, and countdown warning cards.
pub(crate) fn apply_frameless_dwm_chrome(
    hwnd: HWND,
    dark: bool,
    bg_brush: windows::Win32::Graphics::Gdi::HBRUSH,
) {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::GCLP_HBRBACKGROUND;
        #[cfg(target_pointer_width = "64")]
        use windows::Win32::UI::WindowsAndMessaging::SetClassLongPtrW;
        #[cfg(target_pointer_width = "32")]
        use windows::Win32::UI::WindowsAndMessaging::SetClassLongW as SetClassLongPtrW;

        SetClassLongPtrW(hwnd, GCLP_HBRBACKGROUND, bg_brush.0 as _);
        let dark_val: i32 = i32::from(dark);
        let _ = DwmSetWindowAttribute(
            hwnd,
            windows::Win32::Graphics::Dwm::DWMWINDOWATTRIBUTE(20),
            &dark_val as *const i32 as *const core::ffi::c_void,
            std::mem::size_of::<i32>() as u32,
        );
        let round: u32 = 2; // DWMWCP_ROUND
        let rounded = DwmSetWindowAttribute(
            hwnd,
            windows::Win32::Graphics::Dwm::DWMWINDOWATTRIBUTE(33),
            &round as *const u32 as *const core::ffi::c_void,
            std::mem::size_of::<u32>() as u32,
        )
        .is_ok();
        if !rounded {
            let margins = windows::Win32::UI::Controls::MARGINS {
                cxLeftWidth: 0,
                cxRightWidth: 0,
                cyTopHeight: 1,
                cyBottomHeight: 0,
            };
            let _ = windows::Win32::Graphics::Dwm::DwmExtendFrameIntoClientArea(hwnd, &margins);
        }
        let border: u32 = if let Some(hc) = crate::theme::contrast::palette() {
            hc.border
        } else if dark {
            0x0040_332D
        } else {
            0x00EC_E2DC
        };
        let _ = DwmSetWindowAttribute(
            hwnd,
            windows::Win32::Graphics::Dwm::DWMWINDOWATTRIBUTE(34),
            &border as *const u32 as *const core::ffi::c_void,
            std::mem::size_of::<u32>() as u32,
        );
    }
}

pub(crate) fn install_dpi_drag_subclass(hwnd: HWND) {
    unsafe {
        let _ = windows::Win32::UI::Shell::SetWindowSubclass(
            hwnd,
            Some(dpi_drag_subclass),
            DPI_DRAG_SUBCLASS_ID,
            0,
        );
    }
}

/// Preserves Windows' suggested outer window origin during mixed-DPI monitor
/// drags (matching Winc's `windows/dpi.rs` fix for `winit 0.30`'s
/// `WM_DPICHANGED` ping-pong / runaway window growth).
unsafe extern "system" fn dpi_drag_subclass(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    id: usize,
    _data: usize,
) -> windows::Win32::Foundation::LRESULT {
    use windows::Win32::Foundation::RECT;
    use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass};
    use windows::Win32::UI::WindowsAndMessaging::{
        SWP_NOMOVE, WINDOWPOS, WM_DPICHANGED, WM_ENTERSIZEMOVE, WM_EXITSIZEMOVE, WM_NCDESTROY,
        WM_WINDOWPOSCHANGING,
    };

    let raw = hwnd.0 as isize;
    match msg {
        WM_ENTERSIZEMOVE => {
            DPI_MOVING_HWND.set(raw);
        }
        WM_EXITSIZEMOVE => {
            if DPI_MOVING_HWND.get() == raw {
                DPI_MOVING_HWND.set(0);
            }
        }
        WM_WINDOWPOSCHANGING => {
            if let Some((owner, x, y)) = DPI_SUGGESTED_POS.get()
                && owner == raw
                && lparam.0 != 0
            {
                let pos = unsafe { &mut *(lparam.0 as *mut WINDOWPOS) };
                if (pos.flags & SWP_NOMOVE).0 == 0 {
                    pos.x = x;
                    pos.y = y;
                }
            }
        }
        WM_DPICHANGED if DPI_MOVING_HWND.get() == raw && lparam.0 != 0 => {
            let rect = unsafe { *(lparam.0 as *const RECT) };
            let outer = DPI_SUGGESTED_POS.replace(Some((raw, rect.left, rect.top)));
            let result = unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) };
            DPI_SUGGESTED_POS.set(outer);
            return result;
        }
        WM_NCDESTROY => {
            if DPI_MOVING_HWND.get() == raw {
                DPI_MOVING_HWND.set(0);
            }
            if DPI_SUGGESTED_POS
                .get()
                .is_some_and(|(owner, _, _)| owner == raw)
            {
                DPI_SUGGESTED_POS.set(None);
            }
            unsafe {
                let _ = RemoveWindowSubclass(hwnd, Some(dpi_drag_subclass), id);
            }
        }
        _ => {}
    }
    unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) }
}
