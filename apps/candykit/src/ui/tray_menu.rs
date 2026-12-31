//! Custom CandyKit v3.0 `cpui` opaque rounded tray right-click menu
//! (`Window::named("candykit_tray_menu")`).
//!
//! Uses a non-transparent (`transparent(false)`) borderless `cpui` window with
//! native Win11 `DwmSetWindowAttribute(DWMWCP_ROUND)`, `DWMWA_BORDER_COLOR`,
//! and a pre-show themed class brush (`L3` solid surface). Menu rows use
//! `gap(2.0)`, instant crisp hover (`motion = 0.0`), and unified single-row
//! mouse/keyboard focus (`↑ / ↓ / Enter / Esc`) so adjacent items never fuse.

use candykit_core::i18n::MsgKey;
use cpui::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use cpui::{IconName, Key, Options, Sizing, Ui, Window};
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::UI::WindowsAndMessaging::{
    GetWindowRect, SW_HIDE, SWP_NOACTIVATE, SWP_NOZORDER, SetForegroundWindow, SetWindowPos,
    ShowWindow,
};

use crate::ui::state::{Page, TrayMenuPlacement, TrayMenuState, UiState};
use crate::ui::tokens::{
    CandyPalette, FS_CTRL, FS_SUB, HUD_COUNT_BG_DARK_RGB, HUD_COUNT_FG_DARK_RGB,
    L3_BORDER_DARK_RGB, L3_PILL_IDLE_DARK_RGB, R_SM, build_cpui_theme, candy_fonts, candy_locale,
    palette,
};
use crate::ui::widgets::{ContainerDynExt, UiDynExt};
use crate::{cfg_map, t_args, t_pub};

pub const MENU_W_ZH: f32 = 188.0;
pub const MENU_W_EN: f32 = 208.0;
/// Exact fixed height (Win11 borderless):
/// 4 (top) + 7×28 (196) + 60 (timed strip) + 3×5 (15) + 10×2 (20) + 4 (bottom) = 299px.
/// Fixed height prevents any runtime `WM_SIZE` / swapchain recreation flicker.
pub const MENU_H: f32 = 299.0;

fn menu_width_for(lang: candykit_core::i18n::Lang) -> f32 {
    match lang {
        candykit_core::i18n::Lang::ZhCn | candykit_core::i18n::Lang::ZhTw => MENU_W_ZH,
        _ => MENU_W_EN,
    }
}

fn menu_width() -> f32 {
    menu_width_for(crate::current_lang())
}

fn menu_height(extra_rows: usize) -> f32 {
    let extra = (extra_rows as f32) * 30.0;
    if crate::system::is_windows_11() {
        MENU_H + extra
    } else {
        MENU_H + extra + 2.0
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
    extra_rows: usize,
) -> TrayMenuPlacement {
    let dpi = dpi.max(96);
    let scale = (dpi as f32) / 96.0;
    let w_px = (menu_width() * scale).round() as i32;
    let h_px = (menu_height(extra_rows) * scale).round() as i32;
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

pub fn window_options(
    placement: TrayMenuPlacement,
    dark: bool,
    lang: candykit_core::i18n::Lang,
    extra_rows: usize,
) -> Options {
    // Crisp zero-trail hover matching native OS context menus (prevents
    // adjacent rows from fusing during fast pointer sweeps).
    let mut light_t = build_cpui_theme(false, true);
    let mut dark_t = build_cpui_theme(true, true);
    light_t.background = palette(false).l3;
    dark_t.background = palette(true).l3;
    // Tray menu sits on elevated L3 (#252A34) in dark mode; lift `border`
    // (used by `ui.separator()`) from L1's #2D3340 to #3E4657 so dividers
    // match the main window's L1 card separator contrast (~1.45:1 on L3).
    if !crate::theme::contrast::active() {
        dark_t.border = cpui::Color::hex(L3_BORDER_DARK_RGB);
    }

    Options::new("CandyKit Tray Menu")
        .size(menu_width_for(lang), menu_height(extra_rows))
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
        .locale(candy_locale(lang))
        .fonts(candy_fonts(lang))
}

#[derive(Clone, Copy)]
enum TrayAction {
    OpenPanel,
    ToggleNoSleep,
    TimedCancel,
    TimedPreset(u64),
    ToggleIdle,
    SwitchTheme,
    EnterHosts,
    EnterAgents,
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
pub fn render(
    ui: &mut Ui<'_>,
    p: &CandyPalette,
    menu: &mut TrayMenuState,
    state: &mut UiState,
    dark: bool,
) -> bool {
    let has_hosts = state.hosts.has_custom_presets();
    let has_agents = crate::ui::pages::agents::is_active_for_surfaces(state);
    let extra_rows = usize::from(has_hosts) + usize::from(has_agents);
    if menu.chrome_dark != Some(dark) {
        let first_frame = menu.chrome_dark.is_none();
        menu.chrome_dark = Some(dark);
        apply_tray_window_chrome(ui, dark, first_frame, menu.placement, extra_rows);
    }

    let focused = ui.window_focused();
    if focused {
        menu.had_focus = true;
    }
    if ui.key_pressed(Key::Escape) {
        if menu.hosts_view {
            menu.hosts_view = false;
            menu.active_idx = None;
            ui.request_repaint();
            return false;
        }
        if menu.agents_view {
            menu.agents_view = false;
            menu.active_idx = None;
            ui.request_repaint();
            return false;
        }
        return true;
    }
    if menu.had_focus && !focused {
        return true;
    }

    if menu.hosts_view {
        return render_hosts_subview(ui, p, menu, state, dark);
    }
    if menu.agents_view {
        return render_agents_subview(ui, p, menu, state, dark);
    }

    let (nosleep_on, idle_on) = cfg_map(|c| (c.power.stay_awake, c.idle.enabled));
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
    ]);
    if has_hosts {
        actions.push(TrayAction::EnterHosts);
    }
    if has_agents {
        actions.push(TrayAction::EnterAgents);
    }
    actions.extend([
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
            MenuRow::new(crate::t_str(MsgKey::MenuOpenPanel), TrayAction::OpenPanel).bold(),
        );

        menu_sep(ui, dark);

        // 1. Stay Awake
        loop_ctx.row(
            ui,
            p,
            MenuRow::new(
                crate::t_str(MsgKey::PowerNosleep),
                TrayAction::ToggleNoSleep,
            )
            .checked(nosleep_on),
        );

        // 2. Fixed-height Timed Stay Awake block (60px: 4pt + 22h + 5gap + 24h + 5pb)
        let timed_title = t_pub(if timed_active {
            MsgKey::TrayTimedActive
        } else {
            MsgKey::TrayTimedSubmenu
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
                    .h(22.0)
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
                                let hc = crate::theme::contrast::active();
                                let (danger_fg, danger_hover_bg, danger_active_bg) = if hc {
                                    (p.on_primary, p.primary, p.primary)
                                } else if p.dark {
                                    (cpui::Color::hex(0xFF949D), p.menu_hover, p.menu_active)
                                } else {
                                    crate::ui::tokens::danger_surface_colors(p)
                                };
                                let mut btn = ui
                                    .row()
                                    .w(20.0)
                                    .h(20.0)
                                    .rounded(5.0)
                                    .items_center()
                                    .justify_center()
                                    .active(move |s| s.bg(danger_active_bg));
                                if highlighted {
                                    btn = btn.bg(danger_hover_bg);
                                }
                                let resp = btn.body_with_response(|ui| {
                                    ui.icon(IconName::Close)
                                        .size(12.0)
                                        .text_color(if highlighted { danger_fg } else { p.text3 });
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
                    let hc = crate::theme::contrast::active();
                    let idle_bg = if hc {
                        p.l0
                    } else if dark {
                        cpui::Color::hex(L3_PILL_IDLE_DARK_RGB)
                    } else {
                        p.l0
                    };
                    let idle_border = if hc {
                        p.outline
                    } else if dark {
                        cpui::Color::hex(L3_BORDER_DARK_RGB)
                    } else {
                        p.divider
                    };
                    let sel_bg = if !hc && dark {
                        cpui::Color::hex(HUD_COUNT_BG_DARK_RGB)
                    } else {
                        p.primary_container
                    };
                    let sel_fg = if !hc && dark {
                        cpui::Color::hex(HUD_COUNT_FG_DARK_RGB)
                    } else {
                        p.on_primary_container
                    };
                    for (mins, key) in [
                        (30u64, MsgKey::TrayChip30m),
                        (60, MsgKey::TrayChip1h),
                        (120, MsgKey::TrayChip2h),
                    ] {
                        let pill_idx = loop_ctx.cursor;
                        let selected = timed_active && armed == Some(mins);
                        let highlighted = loop_ctx.active_idx == Some(pill_idx);
                        let bg = if hc && highlighted {
                            p.primary
                        } else if selected {
                            if highlighted {
                                sel_bg.mix(p.primary, 0.14)
                            } else {
                                sel_bg
                            }
                        } else if highlighted {
                            if dark { p.menu_active } else { p.menu_hover }
                        } else {
                            idle_bg
                        };
                        let active_bg = if hc {
                            p.primary
                        } else if selected {
                            sel_bg.mix(p.primary, 0.22)
                        } else {
                            p.menu_active
                        };
                        let border = if selected || (hc && highlighted) {
                            p.primary
                        } else if highlighted {
                            if dark {
                                cpui::Color::hex(0x556078)
                            } else {
                                p.outline_hover
                            }
                        } else {
                            idle_border
                        };
                        let fg = if hc && highlighted {
                            p.on_primary
                        } else if selected {
                            sel_fg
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
                                ui.text(t_pub(key))
                                    .text_size(11.5)
                                    .font_medium()
                                    .text_color(fg)
                                    .truncate();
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
            MenuRow::new(crate::t_str(MsgKey::PowerIdle), TrayAction::ToggleIdle).checked(idle_on),
        );

        // Switch to Dark / Light (grouped with quick toggles)
        let theme_lbl = t_pub(if dark {
            MsgKey::TraySwitchLight
        } else {
            MsgKey::TraySwitchDark
        });
        loop_ctx.row(ui, p, MenuRow::new(&theme_lbl, TrayAction::SwitchTheme));

        if has_hosts {
            loop_ctx.row(
                ui,
                p,
                MenuRow::new(crate::t_str(MsgKey::PageHosts), TrayAction::EnterHosts).submenu(),
            );
        }
        if has_agents {
            loop_ctx.row(
                ui,
                p,
                MenuRow::new(crate::t_str(MsgKey::PageAgents), TrayAction::EnterAgents).submenu(),
            );
        }

        menu_sep(ui, dark);

        // App Settings (opens main window directly to Settings page)
        loop_ctx.row(
            ui,
            p,
            MenuRow::new(crate::t_str(MsgKey::PageSettings), TrayAction::OpenSettings),
        );

        // Check for Updates
        loop_ctx.row(
            ui,
            p,
            MenuRow::new(
                crate::t_str(MsgKey::MenuCheckUpdates),
                TrayAction::CheckUpdates,
            ),
        );

        menu_sep(ui, dark);

        // Exit (semantic error red)
        loop_ctx.row(
            ui,
            p,
            MenuRow::new(crate::t_str(MsgKey::MenuExit), TrayAction::Exit).danger(),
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
            TrayAction::EnterHosts => {
                menu.hosts_view = true;
                menu.active_idx = None;
                ui.request_repaint();
            }
            TrayAction::EnterAgents => {
                menu.agents_view = true;
                menu.active_idx = None;
                crate::ui::pages::agents::maybe_refresh_on_open(state);
                ui.request_repaint();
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
fn apply_menu_bounds(ui: &mut Ui<'_>, placement: TrayMenuPlacement, extra_rows: usize) {
    let scale = (placement.dpi.max(96) as f32) / 96.0;
    let w_px = (menu_width() * scale).round() as i32;
    let h_logical = menu_height(extra_rows);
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
        ui.set_window_size(menu_width(), h_logical);
    }
}

fn apply_tray_window_chrome(
    ui: &mut Ui<'_>,
    dark: bool,
    first_frame: bool,
    placement: TrayMenuPlacement,
    extra_rows: usize,
) {
    let Some(hwnd) = tray_hwnd(ui) else {
        return;
    };
    crate::ui::apply_frameless_dwm_chrome(hwnd, dark, crate::theme::elevated_brush());
    if first_frame {
        apply_menu_bounds(ui, placement, extra_rows);
        unsafe {
            let _ = SetForegroundWindow(hwnd);
        }
        // Creating a secondary winit window can overwrite process-wide Raw Input
        // targeting; ask the hidden UI thread to reassert Keystroke/Mouse capture.
        crate::request_update_refresh();
    }
}

fn menu_sep(ui: &mut Ui<'_>, dark: bool) {
    // 2px vertical pad + 2px column gap above & below = exact 4px symmetry with outer p(4).
    // Scope `border` explicitly in dark mode so `ui.set_themes` on theme flips never resets
    // the elevated L3 menu divider back to L1's darker #2D3340.
    ui.row().w_fill().px(8.0).py(2.0).body(|ui| {
        if dark && !crate::theme::contrast::active() {
            let mut th = ui.theme();
            th.border = cpui::Color::hex(L3_BORDER_DARK_RGB);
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
    submenu: bool,
}

impl<'a> MenuRow<'a> {
    fn new(label: &'a str, action: TrayAction) -> Self {
        Self {
            label,
            action,
            bold: false,
            checked: false,
            danger: false,
            submenu: false,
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

    fn submenu(mut self) -> Self {
        self.submenu = true;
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
    let hc = crate::theme::contrast::active();
    let (fg, hover_bg, active_bg, check_fg) = if hc {
        let fg = if highlighted {
            p.on_primary
        } else if item.danger {
            p.error
        } else {
            p.text1
        };
        let check_fg = if highlighted { p.on_primary } else { p.primary };
        (fg, p.primary, p.primary, check_fg)
    } else if item.danger {
        let (danger_fg, danger_hover_bg, danger_active_bg) = if p.dark {
            // Match Win11 native dark menus: use the same neutral hover/active
            // surface as sibling rows with lifted rose text (5.58:1 / 4.71:1).
            (cpui::Color::hex(0xFF949D), p.menu_hover, p.menu_active)
        } else {
            crate::ui::tokens::danger_surface_colors(p)
        };
        let fg = if highlighted { danger_fg } else { p.error };
        (fg, danger_hover_bg, danger_active_bg, p.primary)
    } else {
        (p.text1, p.menu_hover, p.menu_active, p.primary)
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
                    ui.icon(IconName::Check).size(12.0).text_color(check_fg);
                }
            });
        let txt = ui
            .text(item.label)
            .w(Sizing::FILL)
            .text_size(FS_CTRL)
            .text_color(fg)
            .truncate();
        if item.bold {
            txt.font_bold();
        } else {
            txt.font_normal();
        }
        if item.submenu {
            ui.icon(IconName::ChevronRight)
                .size(12.0)
                .text_color(p.text3);
        }
    });
    (resp.clicked(), resp.hovered())
}

/// In-place Hosts Manager preset toggle list inside the same tray menu window.
fn render_hosts_subview(
    ui: &mut Ui<'_>,
    p: &CandyPalette,
    menu: &mut TrayMenuState,
    state: &mut UiState,
    dark: bool,
) -> bool {
    let mut go_back = false;
    let mut toggle_id: Option<String> = None;
    let mut apply_now = false;
    let mut open_hosts_page = false;

    let pending_cnt = state.hosts.pending_count();
    let direct_write = state.hosts.can_write_directly;

    let mut root = ui.column().fill().p(4.0).gap(2.0).bg(p.l3);
    if !crate::system::is_windows_11() {
        root = root.border(1.0, p.outline);
    }
    root.body(|ui| {
        // Back row
        let back_resp = ui
            .row()
            .w_fill()
            .h(28.0)
            .px(8.0)
            .rounded(R_SM)
            .items_center()
            .gap(6.0)
            .hover(|s| s.bg(p.menu_hover))
            .active(|s| s.bg(p.menu_active))
            .body_with_response(|ui| {
                ui.icon(IconName::ChevronLeft)
                    .size(12.0)
                    .text_color(p.text2);
                ui.text(crate::t_str(MsgKey::HostsTrayBack))
                    .text_size(FS_CTRL)
                    .font_semibold()
                    .text_color(p.text1)
                    .truncate();
            });
        if back_resp.clicked() {
            go_back = true;
        }

        menu_sep(ui, dark);

        // Scrollable custom presets list
        ui.scroll().w_fill().h(Sizing::FILL).body(|ui| {
            ui.column().w_fill().gap(2.0).body(|ui| {
                for preset in &state.hosts.draft {
                    if preset.meta.source == candykit_core::hosts::HostsSourceKind::SystemBase {
                        continue;
                    }
                    let id = preset.meta.id.clone();
                    let checked = preset.meta.enabled;
                    let resp = ui
                        .row()
                        .w_fill()
                        .h(28.0)
                        .px(8.0)
                        .rounded(R_SM)
                        .items_center()
                        .gap(6.0)
                        .hover(|s| s.bg(p.menu_hover))
                        .active(|s| s.bg(p.menu_active))
                        .body_with_response(|ui| {
                            ui.row()
                                .w(14.0)
                                .h(14.0)
                                .items_center()
                                .justify_center()
                                .body(|ui| {
                                    if checked {
                                        ui.icon(IconName::Check).size(12.0).text_color(p.primary);
                                    }
                                });
                            ui.text(&preset.meta.title)
                                .text_size(FS_CTRL)
                                .text_color(p.text1)
                                .truncate();
                        });
                    if resp.clicked() {
                        toggle_id = Some(id);
                    }
                }
            });
        });

        menu_sep(ui, dark);

        // Footer action: Apply (when pending under UAC) or Open Hosts Manager
        if !direct_write && pending_cnt > 0 {
            let lbl = t_args(MsgKey::CtxmApplyHklm, &[&pending_cnt.to_string()]);
            let resp = ui
                .row()
                .w_fill()
                .h(28.0)
                .px(8.0)
                .rounded(R_SM)
                .items_center()
                .gap(6.0)
                .hover(|s| s.bg(p.menu_hover))
                .active(|s| s.bg(p.menu_active))
                .body_with_response(|ui| {
                    ui.icon(IconName::Shield).size(12.0).text_color(p.primary);
                    ui.text(&lbl)
                        .text_size(FS_CTRL)
                        .font_semibold()
                        .text_color(p.primary_variant)
                        .truncate();
                });
            if resp.clicked() {
                apply_now = true;
            }
        } else {
            let resp = ui
                .row()
                .w_fill()
                .h(28.0)
                .px(8.0)
                .rounded(R_SM)
                .items_center()
                .gap(6.0)
                .hover(|s| s.bg(p.menu_hover))
                .active(|s| s.bg(p.menu_active))
                .body_with_response(|ui| {
                    ui.row().w(14.0).h(14.0).body(|_| {});
                    ui.text(crate::t_str(MsgKey::HostsTrayOpen))
                        .text_size(FS_CTRL)
                        .text_color(p.text2)
                        .truncate();
                });
            if resp.clicked() {
                open_hosts_page = true;
            }
        }
    });

    if go_back {
        menu.hosts_view = false;
        menu.active_idx = None;
        ui.request_repaint();
        return false;
    }
    if let Some(id) = toggle_id {
        if !state.hosts.op_busy {
            candykit_core::hosts::toggle_preset_in_list(&mut state.hosts.draft, &id);
            crate::ui::pages::hosts::apply_immediately_if_direct(state);
        }
        ui.request_repaint();
        return false;
    }
    if apply_now {
        crate::ui::pages::hosts::spawn_apply(state, false, None);
        menu.hosts_view = false;
        return true;
    }
    if open_hosts_page {
        crate::ui::open_page(Page::Hosts);
        menu.hosts_view = false;
        return true;
    }
    false
}

/// Compact 2-line AI Quota subview inside the fixed-height tray window (max 4 items,
/// ordered by lowest remaining percentage first).
fn render_agents_subview(
    ui: &mut Ui<'_>,
    p: &CandyPalette,
    menu: &mut TrayMenuState,
    state: &mut UiState,
    dark: bool,
) -> bool {
    let providers = cfg_map(|c| c.agent_usage.enabled_providers.clone());
    let urgent: Vec<candykit_core::agent_usage::ProviderSnapshot> = state
        .agents
        .store
        .urgent_snapshots(&providers, 4)
        .into_iter()
        .cloned()
        .collect();
    let now = crate::agent_usage::logs::now_unix_secs();

    let mut go_back = false;
    let mut open_agents_page = false;
    let mut open_detail_req: Option<(candykit_core::agent_usage::AgentProviderId, String)> = None;

    let is_win11 = crate::system::is_windows_11();
    let mut root = ui.column().fill().bg(p.l3).p(4.0).gap(2.0);
    if !is_win11 {
        let border = if dark {
            cpui::Color::hex(L3_BORDER_DARK_RGB)
        } else {
            p.outline
        };
        root = root.border(1.0, border);
    }

    root.body(|ui| {
        // Back header
        let back_resp = ui
            .row()
            .w_fill()
            .h(28.0)
            .px(6.0)
            .rounded(R_SM)
            .items_center()
            .gap(4.0)
            .hover(|s| s.bg(p.menu_hover))
            .active(|s| s.bg(p.menu_active))
            .body_with_response(|ui| {
                ui.icon(IconName::ChevronLeft)
                    .size(12.0)
                    .text_color(p.text3);
                ui.text(crate::t_str(MsgKey::AgentsTrayBack))
                    .text_size(FS_CTRL)
                    .font_semibold()
                    .text_color(p.text1)
                    .truncate();
            });
        if back_resp.clicked() {
            go_back = true;
        }

        menu_sep(ui, dark);

        // Max 4 items, 2-line compact layout
        ui.column().w_fill().h(Sizing::FILL).gap(3.0).body(|ui| {
            for snap in &urgent {
                let win = snap.windows.first();
                let pct = win.map(|w| w.remain_pct).unwrap_or(0);
                let metric = win
                    .map(|w| w.detail.clone())
                    .unwrap_or_else(|| "—".to_string());
                let is_low = snap.status == candykit_core::agent_usage::ProviderStatus::Low;
                let reset = win
                    .and_then(|w| w.reset_at_unix)
                    .map(|ts| candykit_core::agent_usage::format_countdown(ts, now))
                    .unwrap_or_default();
                let same_id_cnt = urgent.iter().filter(|x| x.id == snap.id).count();
                let title = if same_id_cnt >= 2 && !snap.account.is_empty() {
                    let tag: String = snap.account.chars().take(6).collect();
                    format!("{} · {tag}", snap.id.short_name())
                } else {
                    snap.id.short_name().to_string()
                };

                let resp = ui
                    .column()
                    .w_fill()
                    .px(8.0)
                    .py(5.0)
                    .rounded(R_SM)
                    .gap(4.0)
                    .hover(|s| s.bg(p.menu_hover))
                    .active(|s| s.bg(p.menu_active))
                    .body_with_response(|ui| {
                        ui.row()
                            .w_fill()
                            .justify_between()
                            .items_center()
                            .gap(4.0)
                            .body(|ui| {
                                ui.text(&title)
                                    .text_size(FS_SUB)
                                    .font_medium()
                                    .text_color(p.text1)
                                    .truncate();
                                ui.row().items_center().gap(4.0).body(|ui| {
                                    if !reset.is_empty() {
                                        ui.text(&reset)
                                            .text_size(10.5)
                                            .tabular_nums(true)
                                            .text_color(p.text3);
                                    }
                                    ui.text(&metric)
                                        .text_size(FS_SUB)
                                        .font_semibold()
                                        .tabular_nums(true)
                                        .text_color(if is_low { p.warning } else { p.text1 });
                                });
                            });
                        let frac = (f64::from(pct) / 100.0).clamp(0.0, 1.0);
                        let mut bar_th = ui.theme();
                        let track = p.text1.alpha(if p.dark { 0.14 } else { 0.10 });
                        bar_th.accent = if is_low { p.warning } else { p.primary };
                        bar_th.muted = track;
                        bar_th.secondary = track;
                        ui.with_theme_body(bar_th, |ui| {
                            ui.progress(frac).w_fill();
                        });
                    });
                if resp.clicked() {
                    open_detail_req = Some((snap.id, snap.store_key()));
                }
            }
        });

        menu_sep(ui, dark);

        let open_resp = ui
            .row()
            .w_fill()
            .h(28.0)
            .px(8.0)
            .rounded(R_SM)
            .items_center()
            .gap(6.0)
            .hover(|s| s.bg(p.menu_hover))
            .active(|s| s.bg(p.menu_active))
            .body_with_response(|ui| {
                ui.text(crate::t_str(MsgKey::AgentsTrayOpen))
                    .text_size(FS_CTRL)
                    .font_medium()
                    .text_color(p.primary_variant)
                    .truncate();
            });
        if open_resp.clicked() {
            open_agents_page = true;
        }
    });

    if go_back {
        menu.agents_view = false;
        menu.active_idx = None;
        ui.request_repaint();
        return false;
    }
    if let Some((id, key)) = open_detail_req {
        crate::ui::open_page(Page::Agents);
        crate::ui::pages::agents::open_detail_key(state, id, key);
        menu.agents_view = false;
        return true;
    }
    if open_agents_page {
        crate::ui::open_page(Page::Agents);
        menu.agents_view = false;
        return true;
    }
    false
}
