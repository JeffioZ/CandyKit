//! Unified `cpui` non-activating countdown warning card shared by:
//! - Idle-action countdown warning (`Window::named("candykit_idle_warning")`)
//! - Automation action countdown (`Window::named("candykit_action_warning")`)
//!
//! Styled in CandyKit v3.0 Mineral Cobalt `L3` solid surface matching
//! `render_update_modal` (draggable header with bespoke action icon, semantic
//! amber/rose severity tone, tabular countdown pill, quiet close button,
//! 30fps smooth continuous progress track, divider, and named footer actions),
//! with `WS_EX_NOACTIVATE` and full memory release on close.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use cpui::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use cpui::{IconName, Key, Options, Sizing, Ui, Window};
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_ESCAPE};
use windows::Win32::UI::WindowsAndMessaging::{
    GWL_EXSTYLE, GetForegroundWindow, GetWindowLongW, GetWindowRect, SWP_NOACTIVATE, SWP_NOSIZE,
    SWP_NOZORDER, SetWindowLongW, SetWindowPos, WS_EX_NOACTIVATE,
};

use crate::ui::tokens::{
    CandyPalette, FS_CTRL, FS_MODAL, FS_SUB, R_ROW, build_cpui_theme, candy_fonts, candy_locale,
    palette,
};
use crate::ui::widgets::{ContainerDynExt, UiDynExt, ghost_icon_btn};

pub const CARD_W: f32 = 412.0;
const CARD_H: f32 = 164.0;

/// Edge-trigger guard so an already-held `Esc` at popup creation does not
/// immediately cancel an action countdown until released and pressed again.
static ACTION_ESC_ARMED: AtomicBool = AtomicBool::new(false);

fn esc_key_down() -> bool {
    (unsafe { GetAsyncKeyState(i32::from(VK_ESCAPE.0)) } as u16 & 0x8000) != 0
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CountdownKind {
    Idle,
    Action,
}

pub struct CountdownSnapshot {
    pub action: String,
    pub title: String,
    pub subtitle: String,
    pub remaining_pill: String,
    pub progress: f64,
    pub cancel_label: String,
    pub snooze_label: Option<String>,
    pub execute_label: Option<String>,
}

/// Returns `(icon, is_destructive)` for a system action key.
/// Destructive actions (`shutdown`, `restart`, `logoff`) use Rose Error tone;
/// reversible power actions (`lock`, `sleep`, `hibernate`, `screen_off`) use
/// calm Amber Warning tone.
fn action_visual(action: &str) -> (IconName, bool) {
    match action {
        "lock" => (IconName::Lock, false),
        "sleep" | "hibernate" => (IconName::Moon, false),
        "screen_off" => (IconName::Monitor, false),
        "shutdown" => (IconName::Power, true),
        "restart" => (IconName::Refresh, true),
        "logoff" => (IconName::LogOut, true),
        _ => (IconName::Warning, true),
    }
}

/// Formats remaining countdown seconds for the header pill:
/// `< 60s` -> `10 秒后` / `in 10s`; `>= 60s` -> `5 分 10 秒后` / `in 5m 10s`.
pub(crate) fn format_remaining_pill(secs: u32) -> String {
    if secs < 60 {
        crate::t_args("countdown_remaining", &[&secs.to_string()])
    } else {
        let m = secs / 60;
        let s = secs % 60;
        if s == 0 {
            crate::t_args("countdown_remaining_min", &[&m.to_string()])
        } else {
            crate::t_args(
                "countdown_remaining_min_sec",
                &[&m.to_string(), &s.to_string()],
            )
        }
    }
}

pub fn window_key(kind: CountdownKind) -> Window {
    match kind {
        CountdownKind::Idle => Window::named("candykit_idle_warning"),
        CountdownKind::Action => Window::named("candykit_action_warning"),
    }
}

fn card_height() -> f32 {
    let text_scale = (crate::dpi::text_percent() as f32 / 100.0).clamp(1.0, 1.5);
    let extra_h = ((text_scale - 1.0) * 60.0).round();
    let base = CARD_H + extra_h;
    if crate::system::is_windows_11() {
        base
    } else {
        base + 2.0
    }
}

pub fn window_options(dark: bool, reduced_motion: bool, chinese: bool) -> Options {
    let mut light_t = build_cpui_theme(false, reduced_motion);
    let mut dark_t = build_cpui_theme(true, reduced_motion);
    light_t.background = palette(false).l3;
    dark_t.background = palette(true).l3;

    Options::new("CandyKit")
        .size(CARD_W, card_height())
        .decorations(false)
        .transparent(false)
        .resizable(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .focused(false)
        .themes(light_t, dark_t)
        .appearance(if dark {
            cpui::Appearance::Dark
        } else {
            cpui::Appearance::Light
        })
        .locale(candy_locale(chinese))
        .fonts(candy_fonts(chinese))
}

/// Renders the countdown popup card. Returns `true` when the window should close.
pub fn render(
    ui: &mut Ui<'_>,
    p: &CandyPalette,
    kind: CountdownKind,
    chrome_dark: &mut Option<bool>,
    dark: bool,
    reduced_motion: bool,
) -> bool {
    if *chrome_dark != Some(dark) {
        let first_frame = chrome_dark.is_none();
        *chrome_dark = Some(dark);
        if first_frame && kind == CountdownKind::Action {
            ACTION_ESC_ARMED.store(!esc_key_down(), Ordering::Relaxed);
        }
        apply_countdown_chrome(ui, dark, first_frame);
    }

    let snap = match kind {
        CountdownKind::Idle => crate::warning::snapshot(),
        CountdownKind::Action => crate::popups::action_snapshot(),
    };
    let Some(snap) = snap else {
        return true;
    };

    // Because `WS_EX_NOACTIVATE` keeps focus in the user's active app, poll
    // `VK_ESCAPE` on action countdowns so pressing Esc always cancels safely.
    let global_action_esc = if kind == CountdownKind::Action {
        let down = esc_key_down();
        if ACTION_ESC_ARMED.load(Ordering::Relaxed) {
            if down {
                ACTION_ESC_ARMED.store(false, Ordering::Relaxed);
                true
            } else {
                false
            }
        } else {
            if !down {
                ACTION_ESC_ARMED.store(true, Ordering::Relaxed);
            }
            false
        }
    } else {
        false
    };

    if ui.key_pressed(Key::Escape) || global_action_esc {
        cancel(kind);
        return true;
    }

    // Drive smooth ~30fps continuous progress bar while visible (stops immediately
    // on close; in reduced-motion mode keep a light 100ms poll on action
    // countdowns so Esc cancellation stays responsive).
    if !reduced_motion && snap.progress > 0.0 {
        ui.request_repaint_after(Duration::from_millis(33));
    } else if kind == CountdownKind::Action && snap.progress > 0.0 {
        ui.request_repaint_after(Duration::from_millis(100));
    }

    let (icon, destructive) = action_visual(&snap.action);
    let (tone_fg, tone_bg) = if destructive {
        (p.error, p.error_bg)
    } else {
        (p.warning, p.warning_bg)
    };
    // Lift tinted surface and add a crisp 1px semantic rim on dark L3 so the
    // icon tile, countdown pill, and progress track never blend into #252A34.
    let (chip_bg, chip_border, track_bg) = if dark {
        (
            p.l3.mix(tone_fg, 0.16),
            p.l3.mix(tone_fg, 0.36),
            p.l3.mix(tone_fg, 0.22),
        )
    } else {
        (tone_bg, tone_bg.mix(tone_fg, 0.24), tone_bg)
    };

    let mut did_cancel = false;
    let mut did_snooze = false;
    let mut did_execute = false;

    let mut root = ui.column().fill().bg(p.l3);
    if !crate::system::is_windows_11() {
        root = root.border(1.0, p.outline);
    }
    root.body(|ui| {
        // ---- Section 1: Draggable header (icon + title + pill + close) -----
        ui.row()
            .w_fill()
            .px(18.0)
            .pt(16.0)
            .pb(10.0)
            .items_start()
            .gap(12.0)
            .drag_window()
            .body(|ui| {
                ui.row()
                    .w(34.0)
                    .h(34.0)
                    .rounded(R_ROW)
                    .bg(chip_bg)
                    .border(1.0, chip_border)
                    .items_center()
                    .justify_center()
                    .body(|ui| {
                        ui.icon(icon).size(16.0).text_color(tone_fg);
                    });

                ui.column().w(Sizing::FILL).gap(4.0).body(|ui| {
                    ui.row()
                        .w_fill()
                        .justify_between()
                        .items_center()
                        .gap(8.0)
                        .body(|ui| {
                            ui.text(&snap.title)
                                .text_size(FS_MODAL)
                                .font_semibold()
                                .text_color(p.text1)
                                .truncate();

                            ui.row().items_center().gap(6.0).body(|ui| {
                                // Tabular countdown pill
                                ui.row()
                                    .px(9.0)
                                    .py(2.0)
                                    .rounded(999.0)
                                    .bg(chip_bg)
                                    .border(1.0, chip_border)
                                    .items_center()
                                    .body(|ui| {
                                        ui.text(&snap.remaining_pill)
                                            .text_size(FS_SUB)
                                            .font_semibold()
                                            .tabular_nums(true)
                                            .text_color(tone_fg);
                                    });

                                if ghost_icon_btn(
                                    ui,
                                    p,
                                    IconName::Close,
                                    &crate::t_pub("common_cancel"),
                                    false,
                                    false,
                                ) {
                                    did_cancel = true;
                                }
                            });
                        });

                    ui.text(&snap.subtitle)
                        .text_size(FS_CTRL)
                        .line_height(18.0)
                        .text_color(p.text2);
                });
            });

        ui.spacer();

        // ---- Section 2: Continuous smooth countdown progress bar -----------
        ui.row().w_fill().px(18.0).pb(14.0).body(|ui| {
            let mut prog_th = ui.theme();
            prog_th.accent = tone_fg;
            prog_th.muted = track_bg;
            // Direct clock-driven tracking at 30fps eliminates stepping lag.
            if !reduced_motion {
                prog_th.motion = 0.0;
            }
            ui.with_theme_body(prog_th, |ui| {
                ui.progress(snap.progress).w(Sizing::FILL);
            });
        });

        ui.separator();

        // ---- Section 3: Footer actions (aligned with update modal) ---------
        ui.row()
            .w_fill()
            .px(18.0)
            .py(11.0)
            .justify_between()
            .items_center()
            .gap(8.0)
            .body(|ui| {
                if let Some(snooze_lbl) = &snap.snooze_label {
                    if ui.button(snooze_lbl).clicked() {
                        did_snooze = true;
                    }
                } else {
                    ui.spacer();
                }

                ui.row().items_center().gap(8.0).body(|ui| {
                    if let Some(exec_lbl) = &snap.execute_label {
                        if ui.button(&snap.cancel_label).clicked() {
                            did_cancel = true;
                        }
                        let clicked = if destructive {
                            ui.button(exec_lbl).danger().clicked()
                        } else {
                            ui.button(exec_lbl).primary().clicked()
                        };
                        if clicked {
                            did_execute = true;
                        }
                    } else if ui.button(&snap.cancel_label).clicked() {
                        did_cancel = true;
                    }
                });
            });
    });

    if did_snooze && kind == CountdownKind::Action {
        crate::popups::snooze_action(300);
        return false;
    }
    if did_cancel {
        cancel(kind);
        return true;
    }
    if did_execute {
        if kind == CountdownKind::Action {
            crate::popups::execute_action_now();
        }
        return true;
    }
    false
}

fn cancel(kind: CountdownKind) {
    match kind {
        CountdownKind::Idle => crate::warning::cancel_warning("user"),
        CountdownKind::Action => crate::popups::cancel_action(),
    }
}

fn apply_countdown_chrome(ui: &Ui<'_>, dark: bool, first_frame: bool) {
    let Ok(handle) = ui.window_handle() else {
        return;
    };
    let RawWindowHandle::Win32(win32) = handle.as_raw() else {
        return;
    };
    let hwnd = HWND(win32.hwnd.get() as *mut core::ffi::c_void);
    unsafe {
        if first_frame {
            crate::ui::install_dpi_drag_subclass(hwnd);
            // Keep focus with the user's active app on show and button clicks.
            let ex = GetWindowLongW(hwnd, GWL_EXSTYLE);
            let _ = SetWindowLongW(hwnd, GWL_EXSTYLE, ex | WS_EX_NOACTIVATE.0 as i32);

            // Center in exact physical pixels on the foreground app's monitor
            // before cpui shows the window after frame 1. Re-center once if
            // moving onto a different-DPI monitor changed the outer size.
            let mut wr = RECT::default();
            if GetWindowRect(hwnd, &mut wr).is_ok() {
                let w = wr.right - wr.left;
                let h = wr.bottom - wr.top;
                let fg = GetForegroundWindow();
                let anchor = if !fg.is_invalid() { fg } else { hwnd };
                let (x, y) = crate::display::centered_on(anchor, w, h);
                let _ = SetWindowPos(
                    hwnd,
                    None,
                    x,
                    y,
                    0,
                    0,
                    SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
                );
                let mut wr2 = RECT::default();
                if GetWindowRect(hwnd, &mut wr2).is_ok() {
                    let w2 = wr2.right - wr2.left;
                    let h2 = wr2.bottom - wr2.top;
                    if w2 != w || h2 != h {
                        let (x2, y2) = crate::display::centered_on(anchor, w2, h2);
                        let _ = SetWindowPos(
                            hwnd,
                            None,
                            x2,
                            y2,
                            0,
                            0,
                            SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
                        );
                    }
                }
            }
        }
    }
    crate::ui::apply_frameless_dwm_chrome(hwnd, dark, crate::theme::elevated_brush());
}
