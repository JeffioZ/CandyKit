//! Custom CandyKit v3.0 `cpui` opaque rounded tray right-click menu
//! (`Window::named("candykit_tray_menu")`).
//!
//! Uses a non-transparent (`transparent(false)`) borderless `cpui` window with
//! native Win11 `DwmSetWindowAttribute(DWMWCP_ROUND)`, `DWMWA_BORDER_COLOR`,
//! and a pre-show themed class brush (`L3` solid surface). Menu rows use
//! `gap(2.0)`, instant crisp hover (`motion = 0.0`), and unified single-row
//! mouse/keyboard focus (`↑ / ↓ / Enter / Esc`) so adjacent items never fuse.

use cpui::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use cpui::{IconName, Key, Options, Sizing, Ui, Window};
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Dwm::DwmSetWindowAttribute;
use windows::Win32::UI::WindowsAndMessaging::{
    GCLP_HBRBACKGROUND, GetWindowRect, SW_HIDE, SWP_NOACTIVATE, SWP_NOZORDER, SetForegroundWindow,
    SetWindowPos, ShowWindow,
};

use crate::ui::state::{TrayMenuPlacement, TrayMenuState};
use crate::ui::tokens::{
    CandyPalette, DARK, FS_CTRL, FS_SUB, LIGHT, R_SM, build_cpui_theme, candy_fonts, candy_locale,
};
use crate::ui::widgets::{ContainerDynExt, UiDynExt};
use crate::{cfg_map, t_pub};

pub const MENU_W: f32 = 188.0;
/// Exact fixed height (Win11 borderless):
/// 4 (top) + 7×28 (196) + 58 (timed strip) + 3×5 (15) + 10×2 (20) + 4 (bottom) = 297px.
/// Fixed height prevents any runtime `WM_SIZE` / swapchain recreation flicker.
pub const MENU_H: f32 = 297.0;

fn menu_height() -> f32 {
    if crate::system::is_windows_11() {
        MENU_H
    } else {
        MENU_H + 2.0
    }
}

pub fn tray_window_key() -> Window {
    Window::named("candykit_tray_menu")
}

/// Computes exact physical pixel placement anchored above the cursor inside the
/// target monitor's work area at its per-monitor DPI, plus a logical hint for
/// initial window creation.
pub fn compute_placement(
    cursor_px: (i32, i32),
    work_px: (i32, i32, i32, i32),
    dpi: u32,
) -> TrayMenuPlacement {
    let dpi = dpi.max(96);
    let scale = (dpi as f32) / 96.0;
    let w_px = (MENU_W * scale).round() as i32;
    let h_px = (menu_height() * scale).round() as i32;
    let margin_px = (6.0 * scale).round() as i32;
    let offset_x_px = (16.0 * scale).round() as i32;

    let min_x = work_px.0 + margin_px;
    let max_x = (work_px.2 - w_px - margin_px).max(min_x);
    let x_px = (cursor_px.0 - w_px + offset_x_px).clamp(min_x, max_x);

    let work_top_px = work_px.1 + margin_px;
    let min_bottom = work_top_px + h_px;
    let max_bottom = (work_px.3 - margin_px).max(min_bottom);
    let bottom_px = (cursor_px.1 - margin_px).clamp(min_bottom, max_bottom);
    let y_px = (bottom_px - h_px).max(work_top_px);

    TrayMenuPlacement {
        win_x: x_px as f32 / scale,
        win_y: y_px as f32 / scale,
        x_px,
        y_px,
        dpi,
    }
}

pub fn window_options(placement: TrayMenuPlacement, dark: bool, chinese: bool) -> Options {
    // Crisp zero-trail hover matching native OS context menus (prevents
    // adjacent rows from fusing during fast pointer sweeps).
    let mut light_t = build_cpui_theme(false, true);
    let mut dark_t = build_cpui_theme(true, true);
    light_t.background = LIGHT.l3;
    dark_t.background = DARK.l3;
    // Tray menu sits on elevated L3 (#252A34) in dark mode; lift `border`
    // (used by `ui.separator()`) from L1's #2D3340 to #3E4657 so dividers
    // match the main window's L1 card separator contrast (~1.45:1 on L3).
    dark_t.border = cpui::Color::hex(0x3E4657);

    Options::new("CandyKit Tray Menu")
        .size(MENU_W, menu_height())
        .position(placement.win_x, placement.win_y)
        .decorations(false)
        .transparent(false)
        .resizable(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .focused(true)
        .themes(light_t, dark_t)
        .appearance(if dark {
            cpui::Appearance::Dark
        } else {
            cpui::Appearance::Light
        })
        .locale(candy_locale(chinese))
        .fonts(candy_fonts(chinese))
}

#[derive(Clone, Copy)]
enum TrayAction {
    OpenPanel,
    ToggleNoSleep,
    TimedCancel,
    TimedPreset(u64),
    ToggleIdle,
    SwitchTheme,
    OpenSettings,
    CheckUpdates,
    Exit,
}

fn format_remaining_compact(secs: u64) -> String {
    if secs < 60 {
        return "<1m".to_string();
    }
    let mins = secs.div_ceil(60);
    if mins < 60 {
        format!("{mins}m")
    } else {
        let h = mins / 60;
        let m = mins % 60;
        if m == 0 {
            format!("{h}h")
        } else {
            format!("{h}h {m}m")
        }
    }
}

/// Renders the opaque rounded `cpui` tray menu. Returns `true` to close.
pub fn render(ui: &mut Ui<'_>, p: &CandyPalette, menu: &mut TrayMenuState, dark: bool) -> bool {
    if menu.chrome_dark != Some(dark) {
        let first_frame = menu.chrome_dark.is_none();
        menu.chrome_dark = Some(dark);
        apply_tray_window_chrome(ui, dark, first_frame, menu.placement);
    }

    let focused = ui.window_focused();
    if focused {
        menu.had_focus = true;
    }
    if ui.key_pressed(Key::Escape) || (menu.had_focus && !focused) {
        return true;
    }

    let (nosleep_on, idle_on) = cfg_map(|c| (c.nosleep_enabled, c.idle_enabled));
    let timed = crate::timed_nosleep_state();
    let timed_active = timed.is_some();
    let timed_label = timed.map(|(rem, _)| format_remaining_compact(rem.as_secs()));
    let armed = crate::timed_armed_minutes();

    // Build flat action table so keyboard ↑/↓/←/→/Enter and pointer hover share
    // ONE authoritative active index (at most ONE item highlighted at any instant).
    let mut actions = vec![TrayAction::OpenPanel, TrayAction::ToggleNoSleep];
    if timed_active {
        actions.push(TrayAction::TimedCancel);
    }
    actions.extend([
        TrayAction::TimedPreset(30),
        TrayAction::TimedPreset(60),
        TrayAction::TimedPreset(120),
        TrayAction::ToggleIdle,
        TrayAction::SwitchTheme,
        TrayAction::OpenSettings,
        TrayAction::CheckUpdates,
        TrayAction::Exit,
    ]);

    if let Some(idx) = menu.active_idx
        && idx >= actions.len()
    {
        menu.active_idx = None;
    }
    if ui.key_pressed(Key::Down) {
        menu.active_idx = step_active(actions.len(), menu.active_idx, 1);
        menu.keyboard_nav = true;
    } else if ui.key_pressed(Key::Up) {
        menu.active_idx = step_active(actions.len(), menu.active_idx, -1);
        menu.keyboard_nav = true;
    } else if (ui.key_pressed(Key::Right) || ui.key_pressed(Key::Left))
        && let Some(idx) = menu.active_idx
        && matches!(
            actions.get(idx),
            Some(TrayAction::TimedPreset(_) | TrayAction::TimedCancel)
        )
    {
        let next = if ui.key_pressed(Key::Right) {
            idx.checked_add(1)
        } else {
            idx.checked_sub(1)
        };
        if let Some(n) = next
            && matches!(
                actions.get(n),
                Some(TrayAction::TimedPreset(_) | TrayAction::TimedCancel)
            )
        {
            menu.active_idx = Some(n);
            menu.keyboard_nav = true;
        }
    }

    let mut triggered: Option<TrayAction> = None;
    if (ui.key_pressed(Key::Enter) || ui.key_pressed(Key::Space))
        && let Some(idx) = menu.active_idx
        && let Some(&action) = actions.get(idx)
    {
        triggered = Some(action);
    }

    let prev_active = menu.active_idx;
    let mut loop_ctx = RowLoop {
        cursor: 0,
        active_idx: menu.active_idx,
        hovered_any: None,
        triggered,
    };

    let mut root = ui.column().fill().p(4.0).gap(2.0).bg(p.l3);
    if !crate::system::is_windows_11() {
        root = root.border(1.0, p.outline);
    }
    root.body(|ui| {
        // 0. Open CandyKit
        loop_ctx.row(
            ui,
            p,
            MenuRow::new(&t_pub("menu_open_panel"), TrayAction::OpenPanel).bold(),
        );

        menu_sep(ui, dark);

        // 1. Stay Awake
        loop_ctx.row(
            ui,
            p,
            MenuRow::new(&t_pub("power_nosleep"), TrayAction::ToggleNoSleep).checked(nosleep_on),
        );

        // 2. Fixed-height Timed Stay Awake block (58px: 4pt + 20h + 5gap + 24h + 5pb)
        let timed_title = t_pub(if timed_active {
            "tray_timed_active"
        } else {
            "tray_timed_submenu"
        });
        ui.column()
            .w_fill()
            .px(8.0)
            .pt(4.0)
            .pb(5.0)
            .gap(5.0)
            .body(|ui| {
                // Header row: [check 14px] + label | [remaining + × cancel]
                ui.row()
                    .w_fill()
                    .h(20.0)
                    .items_center()
                    .justify_between()
                    .gap(6.0)
                    .body(|ui| {
                        ui.row().w(Sizing::FILL).items_center().gap(6.0).body(|ui| {
                            ui.row()
                                .w(14.0)
                                .h(14.0)
                                .items_center()
                                .justify_center()
                                .body(|ui| {
                                    if timed_active {
                                        ui.icon(IconName::Check).size(12.0).text_color(p.primary);
                                    }
                                });
                            ui.text(&timed_title)
                                .text_size(FS_SUB)
                                .font_normal()
                                .text_color(if timed_active { p.text1 } else { p.text2 })
                                .truncate();
                        });

                        if let Some(ref rem) = timed_label {
                            ui.row().items_center().gap(3.0).body(|ui| {
                                ui.text(rem)
                                    .text_size(11.5)
                                    .font_semibold()
                                    .tabular_nums(true)
                                    .text_color(p.primary);

                                let cancel_idx = loop_ctx.cursor;
                                let highlighted = loop_ctx.active_idx == Some(cancel_idx);
                                let mut btn = ui
                                    .row()
                                    .w(18.0)
                                    .h(18.0)
                                    .rounded(4.0)
                                    .items_center()
                                    .justify_center()
                                    .active({
                                        let active_bg = p.error_bg.mix(p.error, 0.16);
                                        move |s| s.bg(active_bg)
                                    });
                                if highlighted {
                                    btn = btn.bg(p.error_bg);
                                }
                                let resp = btn.body_with_response(|ui| {
                                    ui.icon(IconName::Close)
                                        .size(10.0)
                                        .text_color(if highlighted { p.error } else { p.text3 });
                                });
                                if resp.hovered() {
                                    loop_ctx.hovered_any = Some(cancel_idx);
                                }
                                if resp.clicked() {
                                    loop_ctx.triggered = Some(TrayAction::TimedCancel);
                                }
                                loop_ctx.cursor += 1;
                            });
                        }
                    });

                // Always-visible 1-click preset pills aligned with label text (pl 20px = 14 + 6)
                ui.row().w_fill().h(24.0).pl(20.0).gap(4.0).body(|ui| {
                    let idle_border = if dark { p.outline } else { p.divider };
                    for (mins, key) in [
                        (30u64, "tray_chip_30m"),
                        (60, "tray_chip_1h"),
                        (120, "tray_chip_2h"),
                    ] {
                        let pill_idx = loop_ctx.cursor;
                        let selected = timed_active && armed == Some(mins);
                        let highlighted = loop_ctx.active_idx == Some(pill_idx);
                        let bg = if selected {
                            if highlighted {
                                p.primary_container.mix(p.primary, 0.10)
                            } else {
                                p.primary_container
                            }
                        } else if highlighted {
                            p.menu_hover
                        } else {
                            p.l0
                        };
                        let active_bg = if selected {
                            p.primary_container.mix(p.primary, 0.18)
                        } else {
                            p.menu_active
                        };
                        let border = if selected { p.primary } else { idle_border };
                        let fg = if selected {
                            p.on_primary_container
                        } else if highlighted {
                            p.text1
                        } else {
                            p.text2
                        };
                        let resp = ui
                            .row()
                            .w(Sizing::FILL)
                            .h(24.0)
                            .rounded(R_SM)
                            .bg(bg)
                            .border(1.0, border)
                            .items_center()
                            .justify_center()
                            .active(move |s| s.bg(active_bg))
                            .body_with_response(|ui| {
                                let txt = ui
                                    .text(t_pub(key))
                                    .text_size(11.5)
                                    .text_color(fg)
                                    .truncate();
                                if selected {
                                    txt.font_semibold();
                                } else {
                                    txt.font_normal();
                                }
                            });
                        if resp.hovered() {
                            loop_ctx.hovered_any = Some(pill_idx);
                        }
                        if resp.clicked() {
                            loop_ctx.triggered = Some(TrayAction::TimedPreset(mins));
                        }
                        loop_ctx.cursor += 1;
                    }
                });
            });

        // Idle Monitoring
        loop_ctx.row(
            ui,
            p,
            MenuRow::new(&t_pub("power_idle"), TrayAction::ToggleIdle).checked(idle_on),
        );

        // Switch to Dark / Light (grouped with quick toggles)
        let theme_lbl = t_pub(if dark {
            "tray_switch_light"
        } else {
            "tray_switch_dark"
        });
        loop_ctx.row(ui, p, MenuRow::new(&theme_lbl, TrayAction::SwitchTheme));

        menu_sep(ui, dark);

        // App Settings (opens main window directly to Settings page)
        loop_ctx.row(
            ui,
            p,
            MenuRow::new(&t_pub("page_settings"), TrayAction::OpenSettings),
        );

        // Check for Updates
        loop_ctx.row(
            ui,
            p,
            MenuRow::new(&t_pub("menu_check_updates"), TrayAction::CheckUpdates),
        );

        menu_sep(ui, dark);

        // Exit (semantic error red)
        loop_ctx.row(
            ui,
            p,
            MenuRow::new(&t_pub("menu_exit"), TrayAction::Exit).danger(),
        );
    });

    if let Some(h) = loop_ctx.hovered_any {
        menu.active_idx = Some(h);
        menu.keyboard_nav = false;
    } else if !menu.keyboard_nav {
        // Clear pointer hover immediately when cursor leaves the menu window
        menu.active_idx = None;
    }
    if menu.active_idx != prev_active {
        ui.request_repaint();
    }

    let mut close_now = false;
    if let Some(action) = loop_ctx.triggered {
        match action {
            TrayAction::OpenPanel => {
                crate::show_panel();
                close_now = true;
            }
            TrayAction::ToggleNoSleep => {
                crate::toggle_nosleep_from_outside();
                close_now = true;
            }
            TrayAction::TimedPreset(mins) => {
                if timed_active && armed == Some(mins) {
                    crate::clear_timed_nosleep();
                    menu.active_idx = menu.active_idx.map(|i| i.saturating_sub(1));
                } else {
                    crate::set_timed_nosleep_preset(mins);
                    if !timed_active {
                        menu.active_idx = menu.active_idx.map(|i| i + 1);
                    }
                }
                ui.request_repaint();
            }
            TrayAction::TimedCancel => {
                crate::clear_timed_nosleep();
                menu.active_idx = if menu.keyboard_nav { Some(2) } else { None };
                ui.request_repaint();
            }
            TrayAction::ToggleIdle => {
                crate::toggle_idle_from_outside();
                close_now = true;
            }
            TrayAction::SwitchTheme => {
                crate::theme::engine::manual_switch();
                close_now = true;
            }
            TrayAction::OpenSettings => {
                crate::show_settings();
                close_now = true;
            }
            TrayAction::CheckUpdates => {
                crate::tray_check_update();
                close_now = true;
            }
            TrayAction::Exit => {
                crate::request_app_quit();
                close_now = true;
            }
        }
    }

    close_now
}

fn step_active(n: usize, current: Option<usize>, delta: isize) -> Option<usize> {
    if n == 0 {
        return None;
    }
    Some(match current {
        Some(c) => (c as isize + delta).rem_euclid(n as isize) as usize,
        None if delta > 0 => 0,
        None => n - 1,
    })
}

fn tray_hwnd(ui: &Ui<'_>) -> Option<HWND> {
    let handle = ui.window_handle().ok()?;
    let RawWindowHandle::Win32(win32) = handle.as_raw() else {
        return None;
    };
    Some(HWND(win32.hwnd.get() as *mut core::ffi::c_void))
}

/// Immediately hides the tray menu HWND before `ui.close_window()` destroys it,
/// preventing a 1-frame empty/refreshed flash when `notify_refresh()` ticks
/// during teardown.
pub fn hide_window(ui: &Ui<'_>) {
    if let Some(hwnd) = tray_hwnd(ui) {
        unsafe {
            let _ = ShowWindow(hwnd, SW_HIDE);
        }
    }
}

/// Applies exact physical-pixel position and size in a single atomic Win32
/// `SetWindowPos` call (handles mixed-DPI multi-monitor setups; no-op when the
/// initial `winit` placement already matches exact pixels).
fn apply_menu_bounds(ui: &mut Ui<'_>, placement: TrayMenuPlacement) {
    let scale = (placement.dpi.max(96) as f32) / 96.0;
    let w_px = (MENU_W * scale).round() as i32;
    let h_logical = menu_height();
    let h_px = (h_logical * scale).round() as i32;
    if let Some(hwnd) = tray_hwnd(ui) {
        unsafe {
            let mut wr = RECT::default();
            if GetWindowRect(hwnd, &mut wr).is_ok()
                && wr.left == placement.x_px
                && wr.top == placement.y_px
                && (wr.right - wr.left) == w_px
                && (wr.bottom - wr.top) == h_px
            {
                return;
            }
            let _ = SetWindowPos(
                hwnd,
                None,
                placement.x_px,
                placement.y_px,
                w_px,
                h_px,
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
    } else {
        ui.set_window_position(placement.win_x, placement.win_y);
        ui.set_window_size(MENU_W, h_logical);
    }
}

fn apply_tray_window_chrome(
    ui: &mut Ui<'_>,
    dark: bool,
    first_frame: bool,
    placement: TrayMenuPlacement,
) {
    let Some(hwnd) = tray_hwnd(ui) else {
        return;
    };
    unsafe {
        #[cfg(target_pointer_width = "64")]
        use windows::Win32::UI::WindowsAndMessaging::SetClassLongPtrW;
        #[cfg(target_pointer_width = "32")]
        use windows::Win32::UI::WindowsAndMessaging::SetClassLongW as SetClassLongPtrW;

        SetClassLongPtrW(
            hwnd,
            GCLP_HBRBACKGROUND,
            crate::theme::elevated_brush().0 as _,
        );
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
            // Windows 10 (no DWMWCP_ROUND): extend DWM frame 1px into the top
            // client edge so the non-resizable borderless menu gets a native
            // drop shadow without a 1px black bar (same pattern as Winc).
            let margins = windows::Win32::UI::Controls::MARGINS {
                cxLeftWidth: 0,
                cxRightWidth: 0,
                cyTopHeight: 1,
                cyBottomHeight: 0,
            };
            let _ = windows::Win32::Graphics::Dwm::DwmExtendFrameIntoClientArea(hwnd, &margins);
        }
        let border: u32 = if dark { 0x0040_332D } else { 0x00EC_E2DC };
        let _ = DwmSetWindowAttribute(
            hwnd,
            windows::Win32::Graphics::Dwm::DWMWINDOWATTRIBUTE(34),
            &border as *const u32 as *const core::ffi::c_void,
            std::mem::size_of::<u32>() as u32,
        );
        if first_frame {
            apply_menu_bounds(ui, placement);
            let _ = SetForegroundWindow(hwnd);
        }
    }
}

fn menu_sep(ui: &mut Ui<'_>, dark: bool) {
    // 2px vertical pad + 2px column gap above & below = exact 4px symmetry with outer p(4).
    // Scope `border` explicitly in dark mode so `ui.set_themes` on theme flips never resets
    // the elevated L3 menu divider back to L1's darker #2D3340.
    ui.row().w_fill().px(8.0).py(2.0).body(|ui| {
        if dark {
            let mut th = ui.theme();
            th.border = cpui::Color::hex(0x3E4657);
            ui.with_theme_body(th, |ui| ui.separator());
        } else {
            ui.separator();
        }
    });
}

struct MenuRow<'a> {
    label: &'a str,
    action: TrayAction,
    bold: bool,
    checked: bool,
    danger: bool,
}

impl<'a> MenuRow<'a> {
    fn new(label: &'a str, action: TrayAction) -> Self {
        Self {
            label,
            action,
            bold: false,
            checked: false,
            danger: false,
        }
    }

    fn bold(mut self) -> Self {
        self.bold = true;
        self
    }

    fn checked(mut self, checked: bool) -> Self {
        self.checked = checked;
        self
    }

    fn danger(mut self) -> Self {
        self.danger = true;
        self
    }
}

struct RowLoop {
    cursor: usize,
    active_idx: Option<usize>,
    hovered_any: Option<usize>,
    triggered: Option<TrayAction>,
}

impl RowLoop {
    fn row(&mut self, ui: &mut Ui<'_>, p: &CandyPalette, item: MenuRow<'_>) {
        let highlighted = self.active_idx == Some(self.cursor);
        let (clk, hov) = menu_row(ui, p, &item, highlighted);
        if hov {
            self.hovered_any = Some(self.cursor);
        }
        if clk {
            self.triggered = Some(item.action);
        }
        self.cursor += 1;
    }
}

fn menu_row(
    ui: &mut Ui<'_>,
    p: &CandyPalette,
    item: &MenuRow<'_>,
    highlighted: bool,
) -> (bool, bool) {
    let fg = if item.danger { p.error } else { p.text1 };
    let hover_bg = if item.danger {
        p.error_bg
    } else {
        p.menu_hover
    };
    let active_bg = if item.danger {
        p.error_bg.mix(p.error, 0.16)
    } else {
        p.menu_active
    };
    let mut row = ui
        .row()
        .w_fill()
        .h(28.0)
        .px(8.0)
        .rounded(R_SM)
        .items_center()
        .gap(6.0);
    if highlighted {
        row = row.bg(hover_bg);
    }
    row = row.active(move |s| s.bg(active_bg));
    let resp = row.body_with_response(|ui| {
        ui.row()
            .w(14.0)
            .h(14.0)
            .items_center()
            .justify_center()
            .body(|ui| {
                if item.checked {
                    ui.icon(IconName::Check).size(12.0).text_color(p.primary);
                }
            });
        let txt = ui
            .text(item.label)
            .text_size(FS_CTRL)
            .text_color(fg)
            .truncate();
        if item.bold {
            txt.font_bold();
        } else {
            txt.font_normal();
        }
    });
    (resp.clicked(), resp.hovered())
}
