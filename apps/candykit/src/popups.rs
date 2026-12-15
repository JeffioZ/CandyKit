//! Countdown state for automation actions (rendered by `ui::countdown`) and
//! retained Win32 layered lock-key HUD (`UpdateLayeredWindow` per-pixel alpha,
//! polled on the message-pumping Win32 UI thread via `GetKeyState` 50ms timer).
#![allow(clippy::manual_dangling_ptr)]

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};

use windows::Win32::Foundation::{
    COLORREF, ERROR_CLASS_ALREADY_EXISTS, GetLastError, HWND, LPARAM, LRESULT, POINT, SIZE, WPARAM,
};
use windows::Win32::Graphics::Gdi::{
    AC_SRC_ALPHA, AC_SRC_OVER, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION, CreateCompatibleDC,
    CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject, GetMonitorInfoW, HBITMAP, HDC,
    HGDIOBJ, MONITOR_DEFAULTTONEAREST, MONITOR_DEFAULTTOPRIMARY, MONITORINFO, MonitorFromPoint,
    MonitorFromWindow, SelectObject,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::GetKeyState;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, GetCursorPos, GetForegroundWindow, HWND_TOPMOST, IDC_ARROW,
    KillTimer, LoadCursorW, NONCLIENTMETRICSW, PostMessageW, RegisterClassW,
    SPI_GETCLIENTAREAANIMATION, SPI_GETNONCLIENTMETRICS, SW_HIDE, SWP_NOACTIVATE, SWP_NOMOVE,
    SWP_NOSIZE, SWP_NOZORDER, SWP_SHOWWINDOW, SetTimer, SetWindowPos, ShowWindow,
    SystemParametersInfoW, UpdateLayeredWindow, WINDOW_EX_STYLE, WINDOW_STYLE, WM_DESTROY,
    WM_MOUSEACTIVATE, WM_TIMER, WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
    WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};

use crate::automation::{self, ACTION_BUSY, PENDING_ACTION};
use crate::ui::countdown::{CountdownKind, CountdownSnapshot};

#[derive(Clone)]
struct Countdown {
    pending: automation::PendingAction,
    deadline: std::time::Instant,
    last_secs: u64,
}
static CURRENT: Mutex<Option<Countdown>> = Mutex::new(None);

pub fn is_action_active() -> bool {
    crate::runtime::lock(&CURRENT).is_some()
}

pub fn show_pending() {
    let Some(pending) = crate::runtime::lock(&PENDING_ACTION).take() else {
        return;
    };
    if !pending.is_current() {
        ACTION_BUSY.store(false, Ordering::SeqCst);
        return;
    }
    *crate::runtime::lock(&CURRENT) = Some(Countdown {
        pending: pending.clone(),
        deadline: std::time::Instant::now()
            + std::time::Duration::from_secs(pending.seconds as u64),
        last_secs: pending.seconds as u64,
    });
    ACTION_BUSY.store(true, Ordering::SeqCst);
    unsafe {
        let _ = SetTimer(
            Some(crate::hwnd(&crate::HIDDEN)),
            crate::ACTION_WARN_TIMER,
            1000,
            None,
        );
    }
    crate::ui::open_countdown(CountdownKind::Action);
    crate::log_line(&format!(
        "action countdown started: {} in {}s (rule {})",
        pending.action, pending.seconds, pending.rule_id
    ));
}

pub(crate) fn action_snapshot() -> Option<CountdownSnapshot> {
    let current = crate::runtime::lock(&CURRENT).clone()?;
    let action_key = current.pending.action.clone();
    let action_label = crate::t_pub(&format!("menu_action_{action_key}"));
    let name = current
        .pending
        .rule
        .as_ref()
        .map_or_else(|| current.pending.rule_id.clone(), automation::display_name);
    let rem_ms = current
        .deadline
        .saturating_duration_since(std::time::Instant::now())
        .as_millis();
    let total_ms = (current.pending.seconds.max(1) as f64) * 1000.0;
    let secs = rem_ms.div_ceil(1000).clamp(1, u128::from(u32::MAX)) as u32;
    let progress = (rem_ms as f64 / total_ms).clamp(0.0, 1.0);
    Some(CountdownSnapshot {
        action: action_key,
        title: crate::t_args("countdown_title", &[&action_label]),
        subtitle: crate::t_args("countdown_action_sub", &[&name]),
        remaining_pill: crate::ui::countdown::format_remaining_pill(secs),
        progress,
        cancel_label: crate::t_pub("automation_cancel_once"),
        snooze_label: Some(crate::t_pub("btn_snooze_5m")),
        execute_label: Some(crate::t_args("countdown_run_named", &[&action_label])),
    })
}

pub fn tick_action() {
    let current = crate::runtime::lock(&CURRENT).clone();
    let Some(current) = current else {
        return;
    };
    if !current.pending.is_current() {
        close_action(false);
        return;
    }
    let left = current
        .deadline
        .saturating_duration_since(std::time::Instant::now());
    let seconds = left.as_secs() + u64::from(left.subsec_nanos() != 0);
    if seconds == 0 && current.last_secs > 3 {
        restart(current);
    } else if seconds == 0 {
        execute_action_now();
    } else {
        let mut slot = crate::runtime::lock(&CURRENT);
        if let Some(active) = slot.as_mut()
            && active.deadline == current.deadline
        {
            active.last_secs = seconds;
        }
        drop(slot);
        crate::ui::notify_refresh();
    }
}

fn restart(current: Countdown) {
    let seconds = current.pending.seconds as u64;
    let mut slot = crate::runtime::lock(&CURRENT);
    let Some(active) = slot.as_mut() else {
        return;
    };
    active.deadline = std::time::Instant::now() + std::time::Duration::from_secs(seconds);
    active.last_secs = seconds;
    drop(slot);
    crate::ui::notify_refresh();
    crate::log_line("action countdown restarted after a time jump or resume");
}

pub fn restart_after_resume() {
    let current = crate::runtime::lock(&CURRENT).clone();
    if let Some(current) = current {
        restart(current);
    }
}

pub fn cancel_action() {
    close_action(true);
}

/// Extends an active action countdown by `extra_secs` (e.g. +5 minutes) so the
/// user can finish saving work without abandoning the scheduled action.
pub fn snooze_action(extra_secs: u64) {
    let mut slot = crate::runtime::lock(&CURRENT);
    let Some(current) = slot.as_mut() else {
        return;
    };
    let now = std::time::Instant::now();
    let remaining = current.deadline.saturating_duration_since(now).as_secs();
    let next_secs = remaining.saturating_add(extra_secs).clamp(extra_secs, 3600);
    current.deadline = now + std::time::Duration::from_secs(next_secs);
    current.last_secs = next_secs;
    current.pending.seconds = (next_secs as i32).max(current.pending.seconds);
    drop(slot);
    crate::ui::notify_refresh();
    crate::log_line(&format!("action countdown snoozed by {extra_secs}s"));
}

fn close_action(cancelled: bool) {
    let current = crate::runtime::lock(&CURRENT).take();
    if current.is_none() {
        return;
    }
    unsafe {
        let _ = KillTimer(Some(crate::hwnd(&crate::HIDDEN)), crate::ACTION_WARN_TIMER);
    }
    crate::ui::close_countdown(CountdownKind::Action);
    if cancelled {
        if let Some(current) = &current
            && current.pending.is_current()
            && current.pending.once_date.is_some()
        {
            automation::disable_rule_after_cancel(&current.pending.rule_id);
        }
        crate::log_line("action countdown cancelled");
    }
    ACTION_BUSY.store(false, Ordering::SeqCst);
}

pub fn execute_action_now() {
    let current = crate::runtime::lock(&CURRENT).clone();
    let Some(current) = current else {
        return;
    };
    let valid = current.pending.is_current();
    close_action(false);
    if valid {
        if current.pending.once_date.is_some() {
            automation::disable_rule_after_cancel(&current.pending.rule_id);
        }
        crate::log_line(&format!("action executing: {}", current.pending.action));
        crate::execute_system_action(&current.pending.action);
    }
}

// ---- Lock-key layered capsule HUD (CandyKit v3.0 translucent L3 concentric pill) ----

const LN_TIMER: usize = 2;
const SHADOW_INSET: i32 = 22;
const PILL_H: i32 = 38;
const HOLD_MS: u128 = 1450;
/// ~92.5% opaque hold phase: keeps an airy floating-OSD translucency while
/// preserving crisp legibility for key names and status badges.
const HOLD_OPACITY: u8 = 236;

pub const VK_CAPITAL: i32 = 0x14;
pub const VK_NUMLOCK: i32 = 0x90;
pub const VK_SCROLL: i32 = 0x91;

static LN_WINDOW: AtomicIsize = AtomicIsize::new(0);

#[derive(Clone, Copy, PartialEq, Eq)]
enum HudAnimKind {
    Slide,
    Pop,
    Fade,
}

impl HudAnimKind {
    fn from_str(s: &str) -> Self {
        match s {
            candykit_core::key_hud::ANIM_POP => Self::Pop,
            candykit_core::key_hud::ANIM_FADE => Self::Fade,
            _ => Self::Slide,
        }
    }
}

struct Surface {
    dc: HDC,
    bitmap: HBITMAP,
    old: HGDIOBJ,
    bits: *const u8,
    w: i32,
    h: i32,
    inset: i32,
}

impl Drop for Surface {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.old);
            let _ = DeleteObject(HGDIOBJ(self.bitmap.0));
            let _ = DeleteDC(self.dc);
        }
    }
}

unsafe impl Send for Surface {}

struct NoticeState {
    surface: Option<Surface>,
    shown: Option<std::time::Instant>,
    alpha: u8,
    initial_alpha: u8,
    anim: HudAnimKind,
    slide_px: i32,
    skip_enter_motion: bool,
    animated: bool,
    position: (i32, i32),
    last_rendered: Option<((i32, i32), u8, i32)>,
}

static NOTICE: Mutex<Option<NoticeState>> = Mutex::new(None);

fn notice() -> std::sync::MutexGuard<'static, Option<NoticeState>> {
    crate::runtime::lock(&NOTICE)
}

pub fn lock_create() {
    unsafe {
        let instance = GetModuleHandleW(None).expect("module handle");
        let class_name = windows::core::w!("CandyKitLockNotify");
        let wc = WNDCLASSW {
            lpfnWndProc: Some(lock_wnd_proc),
            hInstance: instance.into(),
            lpszClassName: class_name,
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            ..Default::default()
        };
        let atom = RegisterClassW(&wc);
        if atom == 0 && GetLastError() != ERROR_CLASS_ALREADY_EXISTS {
            panic!("RegisterClassW lock notify failed");
        }
        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE(
                WS_EX_LAYERED.0
                    | WS_EX_TRANSPARENT.0
                    | WS_EX_NOACTIVATE.0
                    | WS_EX_TOPMOST.0
                    | WS_EX_TOOLWINDOW.0,
            ),
            class_name,
            windows::core::w!("CandyKit"),
            WINDOW_STYLE(WS_POPUP.0),
            0,
            0,
            1,
            1,
            None,
            None,
            Some(instance.into()),
            None,
        )
        .expect("lock notify window");
        LN_WINDOW.store(hwnd.0 as isize, Ordering::SeqCst);
    }
}

fn system_ui_face() -> String {
    unsafe {
        let mut metrics = NONCLIENTMETRICSW {
            cbSize: std::mem::size_of::<NONCLIENTMETRICSW>() as u32,
            ..Default::default()
        };
        if SystemParametersInfoW(
            SPI_GETNONCLIENTMETRICS,
            metrics.cbSize,
            Some(&mut metrics as *mut _ as *mut core::ffi::c_void),
            Default::default(),
        )
        .is_ok()
        {
            let raw = &metrics.lfMessageFont.lfFaceName;
            let len = raw.iter().position(|&c| c == 0).unwrap_or(raw.len());
            let name = String::from_utf16_lossy(&raw[..len]);
            if !name.trim().is_empty() {
                return name;
            }
        }
    }
    "Segoe UI".to_string()
}

/// Signed distance to an axis-aligned rounded rectangle centered at `(cx, cy)`
/// with half-extents `(hw, hh)` and corner radius `r`. Negative inside.
#[inline]
fn rounded_rect_sdf(px: f64, py: f64, cx: f64, cy: f64, hw: f64, hh: f64, r: f64) -> f64 {
    let r = r.clamp(0.0, hw.min(hh));
    let dx = (px - cx).abs() - hw + r;
    let dy = (py - cy).abs() - hh + r;
    dx.max(0.0).hypot(dy.max(0.0)) + dx.max(dy).min(0.0) - r
}

#[inline]
fn unpack_bgr(colorref: u32) -> (f64, f64, f64) {
    (
        ((colorref >> 16) & 0xFF) as f64,
        ((colorref >> 8) & 0xFF) as f64,
        (colorref & 0xFF) as f64,
    )
}

/// Alpha-blends a tightly cropped glyph coverage mask onto an opaque BGRA buffer,
/// applying `cpui-render`'s exact dark/light text coverage gamma curve
/// (`1 - (1 - cov)^exp`, 1.25 dark / 1.10 light) so stroke weight matches the
/// main `cpui` window 1:1.
#[allow(clippy::too_many_arguments)]
fn blend_text_mask(
    slice: &mut [u8],
    sw: i32,
    sh: i32,
    mask: &crate::paint::TextMask,
    dst_x: i32,
    dst_y: i32,
    colorref: u32,
    dark: bool,
) {
    let (tb, tg, tr) = unpack_bgr(colorref);
    let exponent = if dark { 1.25 } else { 1.1 };
    for my in 0..mask.h {
        let y = dst_y + my;
        if y < 0 || y >= sh {
            continue;
        }
        let m_row = (my * mask.w) as usize;
        let d_row = (y * sw * 4) as usize;
        for mx in 0..mask.w {
            let a = mask.alpha[m_row + mx as usize];
            if a == 0 {
                continue;
            }
            let x = dst_x + mx;
            if x < 0 || x >= sw {
                continue;
            }
            let raw = a as f64 / 255.0;
            let cov = 1.0 - (1.0 - raw).powf(exponent);
            let inv = 1.0 - cov;
            let idx = d_row + (x as usize) * 4;
            slice[idx] = (slice[idx] as f64 * inv + tb * cov).round() as u8;
            slice[idx + 1] = (slice[idx + 1] as f64 * inv + tg * cov).round() as u8;
            slice[idx + 2] = (slice[idx + 2] as f64 * inv + tr * cov).round() as u8;
        }
    }
}

/// Renders CandyKit v3.0 L3 floating HUD card (`● Caps Lock  (已开启)`) using
/// analytical subpixel SDF geometry + tightly cropped GDI+ antialiased glyph
/// masks so Latin and CJK text optically dead-center with the status dot and
/// full-capsule badge (matching `hud_page.rs` preview 1:1).
fn render_surface(
    dpi: u32,
    dark: bool,
    on: bool,
    name: &str,
    badge_on: &str,
    badge_off: &str,
) -> Option<Surface> {
    let eff_dpi = (dpi * crate::dpi::text_percent() + 50) / 100;
    let size_mult = hud_size_scale(&crate::cfg_map(|c| c.hud_size.clone()));
    let scale_f = (eff_dpi as f64 / 96.0) * size_mult;
    let scale = |v: i32| -> i32 { (v as f64 * scale_f).round() as i32 };
    let hud_style = crate::cfg_map(|c| c.hud_style.clone());
    let p = crate::theme::palette();

    let active_badge = if on { badge_on } else { badge_off };
    let other_badge = if on { badge_off } else { badge_on };
    let badge_is_ascii = badge_on.is_ascii() && badge_off.is_ascii();
    let name_face = "Segoe UI Semibold";
    let badge_face = system_ui_face();
    // Aligned to DESIGN.md's 6-step scale: FS_CARD (13.5px) for key title,
    // FS_META (11.0px) for CJK status badges (optical match to Latin FS_SUB 11.5px).
    let name_size = (13.5 * scale_f) as f32;
    let badge_size = (if badge_is_ascii { 11.5 } else { 11.0 } * scale_f) as f32;

    unsafe {
        let dc = CreateCompatibleDC(None);
        if dc.is_invalid() {
            return None;
        }
        let name_mask = crate::paint::rasterize_aa_text(dc, name_face, name_size, 600, name);
        // Reference cap-only mask (`"CL"`) gives the exact cap-top..baseline
        // span in the same scratch coordinates so descenders (like `'p'` in
        // `"Caps Lock"`) never push the title upward off the card centerline.
        let name_cap_ref = crate::paint::rasterize_aa_text(dc, name_face, name_size, 600, "CL");
        let badge_mask =
            crate::paint::rasterize_aa_text(dc, &badge_face, badge_size, 400, active_badge);
        // Measure both On and Off labels and lock the badge box to their max
        // ink bounds so toggling state never jitters the pill width across
        // languages, fonts, or DPI grid-fitting.
        let other_badge_mask =
            crate::paint::rasterize_aa_text(dc, &badge_face, badge_size, 400, other_badge);
        // Symmetric optical-body reference (`"国"` for CJK, `"CL"` for Latin) so
        // top-accent dots (`启` / `关`) don't push the badge text downward off the
        // pill centerline, especially noticeable at 200% DPI.
        let badge_ref = crate::paint::rasterize_aa_text(
            dc,
            &badge_face,
            badge_size,
            400,
            if badge_is_ascii { "CL" } else { "国" },
        );
        let name_w = name_mask.as_ref().map_or(scale(48), |m| m.w);
        let (badge_min_x, badge_min_y, badge_tw, badge_th) = match (&badge_mask, &other_badge_mask)
        {
            (Some(a), Some(b)) => {
                let min_x = a.origin_x.min(b.origin_x);
                let max_x = (a.origin_x + a.w).max(b.origin_x + b.w);
                let min_y = a.origin_y.min(b.origin_y);
                let max_y = (a.origin_y + a.h).max(b.origin_y + b.h);
                (min_x, min_y, max_x - min_x, max_y - min_y)
            }
            (Some(a), None) => (a.origin_x, a.origin_y, a.w, a.h),
            (None, Some(b)) => (b.origin_x, b.origin_y, b.w, b.h),
            (None, None) => (0, 0, scale(24), scale(12)),
        };

        let pad = scale(SHADOW_INSET);
        let dot_d = scale(8);
        let gap_dot = scale(8);
        let gap_badge = scale(12);
        let badge_px = scale(8);
        let badge_w = badge_tw + badge_px * 2;
        let badge_h = (badge_th + scale(8)).max(scale(22));
        let height = scale(PILL_H).max(badge_h + scale(14));
        // True concentric capsule ends: dot centered on left semicircle center
        // (`left_pad + dot_d/2 == height/2`) and uniform top/bottom/right margin
        // around the right inner pill (`badge_r + right_pad == height/2`).
        let left_pad = ((height - dot_d) / 2).max(scale(14));
        let right_pad = ((height - badge_h) / 2).max(scale(8));
        let width = left_pad + dot_d + gap_dot + name_w + gap_badge + badge_w + right_pad;
        let (sw, sh) = (width + 2 * pad, height + 2 * pad);

        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: 40,
                biWidth: sw,
                biHeight: -sh,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: 0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
        let bitmap = match CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0) {
            Ok(b) => b,
            Err(_) => {
                let _ = DeleteDC(dc);
                return None;
            }
        };
        if bitmap.is_invalid() || bits.is_null() {
            if !bitmap.is_invalid() {
                let _ = DeleteObject(HGDIOBJ(bitmap.0));
            }
            let _ = DeleteDC(dc);
            return None;
        }
        let old = SelectObject(dc, HGDIOBJ(bitmap.0));
        let pixels = bits as *mut u8;
        let count = (sw * sh * 4) as usize;
        let slice = std::slice::from_raw_parts_mut(pixels, count);

        // Unified semantic colors (Emerald when ON, elevated neutral badge when
        // OFF matching `cpui::Badge`, system highlight pair in High Contrast).
        let hc = crate::theme::contrast::active();
        let (dot_color, badge_bg, badge_fg) = if on {
            if hc {
                (p.accent, p.accent, p.danger_text)
            } else if dark {
                (
                    crate::ui::tokens::rgb_to_bgr(crate::ui::tokens::HUD_DOT_ON_DARK_RGB),
                    crate::ui::tokens::rgb_to_bgr(crate::ui::tokens::HUD_BADGE_ON_BG_DARK_RGB),
                    crate::ui::tokens::rgb_to_bgr(crate::ui::tokens::HUD_BADGE_ON_FG_DARK_RGB),
                )
            } else {
                (
                    crate::ui::tokens::rgb_to_bgr(crate::ui::tokens::HUD_DOT_ON_LIGHT_RGB),
                    crate::ui::tokens::rgb_to_bgr(crate::ui::tokens::HUD_BADGE_ON_BG_LIGHT_RGB),
                    crate::ui::tokens::rgb_to_bgr(crate::ui::tokens::HUD_BADGE_ON_FG_LIGHT_RGB),
                )
            }
        } else if hc {
            (p.muted, p.hover_surface, p.text2)
        } else if dark {
            (
                p.muted,
                crate::ui::tokens::rgb_to_bgr(crate::ui::tokens::HUD_BADGE_OFF_BG_DARK_RGB),
                crate::ui::tokens::rgb_to_bgr(crate::ui::tokens::HUD_BADGE_OFF_FG_DARK_RGB),
            )
        } else {
            (p.muted, p.hover_surface, p.text2)
        };

        let dot_cx = (pad + left_pad) as f64 + dot_d as f64 * 0.5;
        let dot_cy = pad as f64 + height as f64 * 0.5;
        let dot_r = 3.8 * scale_f;

        let name_x = pad + left_pad + dot_d + gap_dot;
        let badge_x = name_x + name_w + gap_badge;
        let badge_cx = badge_x as f64 + badge_w as f64 * 0.5;
        let badge_cy = dot_cy;
        let badge_hw = badge_w as f64 * 0.5;
        let badge_hh = badge_h as f64 * 0.5;
        let badge_r = match hud_style.as_str() {
            candykit_core::key_hud::STYLE_CAPSULE => badge_hh,
            candykit_core::key_hud::STYLE_ELEVATED => (5.0 * scale_f).min(badge_hh),
            _ => (4.0 * scale_f).min(badge_hh),
        };

        // Pass 1: Fill opaque base + analytical subpixel SDF dot & badge
        let (fb, fg, fr) = unpack_bgr(p.elevated);
        let (db, dg, dr) = unpack_bgr(dot_color);
        let (ab, ag, ar) = unpack_bgr(badge_bg);
        let is_mech = hud_style == candykit_core::key_hud::STYLE_MECHANICAL;
        let is_elev = hud_style == candykit_core::key_hud::STYLE_ELEVATED;
        let is_flat = hud_style == candykit_core::key_hud::STYLE_FLAT;
        let (mb, mg, mr) = if hc {
            (fb, fg, fr)
        } else if dark {
            unpack_bgr(0x002B_201B) // #1B202B cool slate mechanical housing
        } else {
            unpack_bgr(0x00EB_DDD3) // #D3DDEB cool cobalt-tinted housing
        };
        let (eb, eg, er) = if hc {
            (fb, fg, fr)
        } else if dark {
            unpack_bgr(0x001C_1512) // #12151C 3D keycap bottom skirt
        } else {
            unpack_bgr(0x00E6_D8CE) // #CED8E6 3D keycap bottom skirt
        };
        let (card_cx, card_cy) = (sw as f64 * 0.5, sh as f64 * 0.5);
        let (card_hw_i, card_hh_i) = (width as f64 * 0.5, height as f64 * 0.5);
        let elev_lip_y = card_cy + card_hh_i - 3.6 * scale_f;
        for y in 0..sh {
            let py = y as f64 + 0.5;
            for x in 0..sw {
                let px = x as f64 + 0.5;
                let (mut b, mut g, mut r) = if is_mech {
                    let dish_d = rounded_rect_sdf(
                        px,
                        py,
                        card_cx,
                        card_cy - 1.5 * scale_f,
                        card_hw_i - 4.0 * scale_f,
                        card_hh_i - 4.5 * scale_f,
                        5.5 * scale_f,
                    );
                    let cov = (0.5 - dish_d).clamp(0.0, 1.0);
                    (
                        mb * (1.0 - cov) + fb * cov,
                        mg * (1.0 - cov) + fg * cov,
                        mr * (1.0 - cov) + fr * cov,
                    )
                } else if is_elev && py > elev_lip_y {
                    let lip = ((py - elev_lip_y) / (1.0 * scale_f)).clamp(0.0, 1.0);
                    (
                        fb * (1.0 - lip) + eb * lip,
                        fg * (1.0 - lip) + eg * lip,
                        fr * (1.0 - lip) + er * lip,
                    )
                } else {
                    (fb, fg, fr)
                };

                let dd = (px - dot_cx).hypot(py - dot_cy) - dot_r;
                if dd < 1.0 {
                    let cov = (0.5 - dd).clamp(0.0, 1.0);
                    b = b * (1.0 - cov) + db * cov;
                    g = g * (1.0 - cov) + dg * cov;
                    r = r * (1.0 - cov) + dr * cov;
                }

                let bd = rounded_rect_sdf(px, py, badge_cx, badge_cy, badge_hw, badge_hh, badge_r);
                if bd < 1.0 {
                    let cov = (0.5 - bd).clamp(0.0, 1.0);
                    b = b * (1.0 - cov) + ab * cov;
                    g = g * (1.0 - cov) + ag * cov;
                    r = r * (1.0 - cov) + ar * cov;
                }

                let idx = ((y * sw + x) * 4) as usize;
                slice[idx] = b.round() as u8;
                slice[idx + 1] = g.round() as u8;
                slice[idx + 2] = r.round() as u8;
                slice[idx + 3] = 255;
            }
        }

        // Pass 2: Composite tightly cropped antialiased glyph masks at exact optical centers
        if let Some(mask) = &name_mask {
            let cap_center_in_mask = if let Some(cap) = &name_cap_ref {
                (cap.origin_y - mask.origin_y) as f64 + cap.h as f64 * 0.5
            } else {
                mask.h as f64 * 0.5
            };
            let ny = (pad as f64 + height as f64 * 0.5 - cap_center_in_mask).floor() as i32;
            blend_text_mask(slice, sw, sh, mask, name_x, ny, p.text, dark);
        }
        if let Some(mask) = &badge_mask {
            let same_len = badge_on.chars().count() == badge_off.chars().count();
            let bx = if same_len {
                (badge_cx - badge_tw as f64 * 0.5).round() as i32 + (mask.origin_x - badge_min_x)
            } else {
                (badge_cx - mask.w as f64 * 0.5).round() as i32
            };
            let badge_center_in_mask = if let Some(ref_mask) = &badge_ref {
                (ref_mask.origin_y - mask.origin_y) as f64 + ref_mask.h as f64 * 0.5
            } else {
                (badge_min_y - mask.origin_y) as f64 + badge_th as f64 * 0.5
            };
            let by = (badge_cy - badge_center_in_mask).floor() as i32;
            blend_text_mask(slice, sw, sh, mask, bx, by, badge_fg, dark);
        }

        // Pass 3: Compose unified HUD SDF (4 skins) + rim + shadow (premultiplied).
        let (cx, cy) = (sw as f64 * 0.5, sh as f64 * 0.5);
        let (card_hw, card_hh) = (width as f64 * 0.5, height as f64 * 0.5);
        let radius = match hud_style.as_str() {
            candykit_core::key_hud::STYLE_ELEVATED => (7.5 * scale_f).min(card_hh),
            candykit_core::key_hud::STYLE_FLAT => (6.0 * scale_f).min(card_hh),
            candykit_core::key_hud::STYLE_MECHANICAL => (9.0 * scale_f).min(card_hh),
            _ => card_hh,
        };
        let border_w = if hc || hud_style == candykit_core::key_hud::STYLE_FLAT {
            1.5 * scale_f
        } else {
            1.0 * scale_f
        };
        let rim_color = if hc {
            p.border
        } else if is_flat {
            crate::ui::tokens::rgb_to_bgr(if dark { 0x424B5F } else { 0xB2BFD4 })
        } else if dark {
            crate::ui::tokens::rgb_to_bgr(crate::ui::tokens::HUD_RIM_DARK_RGB)
        } else {
            p.border
        };
        let (bb, bg_, br_) = unpack_bgr(rim_color);
        let (sb, sg, sr) = unpack_bgr(0x0019_0F0B); // #0B0F19 cool navy shadow

        let no_shadow = hc || hud_style == candykit_core::key_hud::STYLE_FLAT;
        let (ambient_str, contact_str) = if no_shadow {
            (0.0, 0.0)
        } else if dark {
            (0.24, 0.14)
        } else {
            (0.095, 0.065)
        };
        let ambient_sigma = 5.6 * scale_f;
        let ambient_dy = if hud_style == candykit_core::key_hud::STYLE_ELEVATED {
            4.2 * scale_f
        } else {
            2.8 * scale_f
        };
        let contact_sigma = 1.8 * scale_f;
        let contact_dy = if hud_style == candykit_core::key_hud::STYLE_ELEVATED {
            2.5 * scale_f
        } else {
            1.0 * scale_f
        };
        let ambient_inv_2s2 = 1.0 / (2.0 * ambient_sigma * ambient_sigma);
        let contact_inv_2s2 = 1.0 / (2.0 * contact_sigma * contact_sigma);
        let ambient_cutoff = 3.5 * ambient_sigma;
        let contact_cutoff = 3.5 * contact_sigma;

        for y in 0..sh {
            let py = y as f64 + 0.5;
            for x in 0..sw {
                let px = x as f64 + 0.5;
                let d = rounded_rect_sdf(px, py, cx, cy, card_hw, card_hh, radius);
                let coverage = (0.5 - d).clamp(0.0, 1.0);
                let inner = (0.5 - d - border_w).clamp(0.0, 1.0);
                let rim = coverage - inner;

                let shadow = if coverage >= 1.0 || hc {
                    0.0
                } else {
                    let sd1 =
                        rounded_rect_sdf(px, py, cx, cy + ambient_dy, card_hw, card_hh, radius)
                            .max(0.0);
                    let s1 = if sd1 < ambient_cutoff {
                        ambient_str * (-sd1 * sd1 * ambient_inv_2s2).exp()
                    } else {
                        0.0
                    };
                    let s2 = if sd1 < contact_cutoff + (ambient_dy - contact_dy).abs() {
                        let sd2 =
                            rounded_rect_sdf(px, py, cx, cy + contact_dy, card_hw, card_hh, radius)
                                .max(0.0);
                        if sd2 < contact_cutoff {
                            contact_str * (-sd2 * sd2 * contact_inv_2s2).exp()
                        } else {
                            0.0
                        }
                    } else {
                        0.0
                    };
                    (s1 + s2).min(0.36)
                };

                let shadow_w = shadow * (1.0 - coverage);
                let alpha = (coverage + shadow_w).clamp(0.0, 1.0);
                let alpha_u8 = (alpha * 255.0).round().clamp(0.0, 255.0) as u8;
                let index = ((y * sw + x) * 4) as usize;
                if alpha_u8 == 0 {
                    slice[index] = 0;
                    slice[index + 1] = 0;
                    slice[index + 2] = 0;
                    slice[index + 3] = 0;
                    continue;
                }
                for (c, border_channel, shadow_channel) in
                    [(0usize, bb, sb), (1, bg_, sg), (2, br_, sr)]
                {
                    let v = slice[index + c] as f64 * inner
                        + border_channel * rim
                        + shadow_channel * shadow_w;
                    slice[index + c] = (v.round().clamp(0.0, 255.0) as u8).min(alpha_u8);
                }
                slice[index + 3] = alpha_u8;
            }
        }
        Some(Surface {
            dc,
            bitmap,
            old,
            bits: bits as *const u8,
            w: sw,
            h: sh,
            inset: pad,
        })
    }
}

impl Surface {
    unsafe fn present(&self, hwnd: HWND, position: (i32, i32), alpha: u8) -> bool {
        unsafe {
            UpdateLayeredWindow(
                hwnd,
                None,
                Some(&POINT {
                    x: position.0,
                    y: position.1,
                }),
                Some(&SIZE {
                    cx: self.w,
                    cy: self.h,
                }),
                Some(self.dc),
                Some(&POINT { x: 0, y: 0 }),
                COLORREF(0),
                Some(&BLENDFUNCTION {
                    BlendOp: AC_SRC_OVER as u8,
                    BlendFlags: 0,
                    SourceConstantAlpha: alpha,
                    AlphaFormat: AC_SRC_ALPHA as u8,
                }),
                windows::Win32::UI::WindowsAndMessaging::ULW_ALPHA,
            )
            .is_ok()
        }
    }

    /// Presents the surface scaled around its visual center (used by `ANIM_POP`).
    /// Falls back directly to zero-copy `present()` when `scale ≈ 1.0`.
    unsafe fn present_scaled(
        &self,
        hwnd: HWND,
        position: (i32, i32),
        alpha: u8,
        scale: f64,
    ) -> bool {
        if (scale - 1.0).abs() < 0.002 || self.bits.is_null() || self.w <= 0 || self.h <= 0 {
            return unsafe { self.present(hwnd, position, alpha) };
        }
        unsafe {
            let dc = CreateCompatibleDC(None);
            if dc.is_invalid() {
                return self.present(hwnd, position, alpha);
            }
            let info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: 40,
                    biWidth: self.w,
                    biHeight: -self.h,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: 0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut dst_ptr: *mut core::ffi::c_void = std::ptr::null_mut();
            let Ok(bmp) = CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut dst_ptr, None, 0)
            else {
                let _ = DeleteDC(dc);
                return self.present(hwnd, position, alpha);
            };
            if bmp.is_invalid() || dst_ptr.is_null() {
                if !bmp.is_invalid() {
                    let _ = DeleteObject(HGDIOBJ(bmp.0));
                }
                let _ = DeleteDC(dc);
                return self.present(hwnd, position, alpha);
            }
            let old = SelectObject(dc, HGDIOBJ(bmp.0));
            let (w, h) = (self.w as usize, self.h as usize);
            let src = std::slice::from_raw_parts(self.bits, w * h * 4);
            let dst = std::slice::from_raw_parts_mut(dst_ptr as *mut u8, w * h * 4);
            dst.fill(0);

            let cx = w as f64 * 0.5;
            let cy = h as f64 * 0.5;
            let inv_s = 1.0 / scale;
            let max_x = (w - 1) as isize;
            let max_y = (h - 1) as isize;
            for y in 0..h {
                let sy = (y as f64 + 0.5 - cy) * inv_s + cy - 0.5;
                let y0 = sy.floor() as isize;
                let y1 = y0 + 1;
                if y1 < 0 || y0 > max_y {
                    continue;
                }
                let fy = sy - y0 as f64;
                let cy0 = y0.clamp(0, max_y) as usize;
                let cy1 = y1.clamp(0, max_y) as usize;
                for x in 0..w {
                    let sx = (x as f64 + 0.5 - cx) * inv_s + cx - 0.5;
                    let x0 = sx.floor() as isize;
                    let x1 = x0 + 1;
                    if x1 < 0 || x0 > max_x {
                        continue;
                    }
                    let fx = sx - x0 as f64;
                    let cx0 = x0.clamp(0, max_x) as usize;
                    let cx1 = x1.clamp(0, max_x) as usize;
                    let i00 = (cy0 * w + cx0) * 4;
                    let i10 = (cy0 * w + cx1) * 4;
                    let i01 = (cy1 * w + cx0) * 4;
                    let i11 = (cy1 * w + cx1) * 4;
                    let w00 = (1.0 - fx) * (1.0 - fy);
                    let w10 = fx * (1.0 - fy);
                    let w01 = (1.0 - fx) * fy;
                    let w11 = fx * fy;
                    let di = (y * w + x) * 4;
                    let a_val = (src[i00 + 3] as f64 * w00
                        + src[i10 + 3] as f64 * w10
                        + src[i01 + 3] as f64 * w01
                        + src[i11 + 3] as f64 * w11)
                        .round()
                        .clamp(0.0, 255.0) as u8;
                    if a_val == 0 {
                        continue;
                    }
                    for c in 0..3 {
                        let v = (src[i00 + c] as f64 * w00
                            + src[i10 + c] as f64 * w10
                            + src[i01 + c] as f64 * w01
                            + src[i11 + c] as f64 * w11)
                            .round()
                            .clamp(0.0, 255.0) as u8;
                        dst[di + c] = v.min(a_val);
                    }
                    dst[di + 3] = a_val;
                }
            }

            let ok = UpdateLayeredWindow(
                hwnd,
                None,
                Some(&POINT {
                    x: position.0,
                    y: position.1,
                }),
                Some(&SIZE {
                    cx: self.w,
                    cy: self.h,
                }),
                Some(dc),
                Some(&POINT { x: 0, y: 0 }),
                COLORREF(0),
                Some(&BLENDFUNCTION {
                    BlendOp: AC_SRC_OVER as u8,
                    BlendFlags: 0,
                    SourceConstantAlpha: alpha,
                    AlphaFormat: AC_SRC_ALPHA as u8,
                }),
                windows::Win32::UI::WindowsAndMessaging::ULW_ALPHA,
            )
            .is_ok();
            SelectObject(dc, old);
            let _ = DeleteObject(HGDIOBJ(bmp.0));
            let _ = DeleteDC(dc);
            ok
        }
    }
}

fn lock_key_name(vk: i32) -> &'static str {
    match vk {
        VK_CAPITAL => "Caps Lock",
        VK_NUMLOCK => "Num Lock",
        _ => "Scroll Lock",
    }
}

pub(crate) fn client_area_animations() -> bool {
    unsafe {
        let mut value: i32 = 0;
        let _ = SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            Some(&mut value as *mut i32 as *mut core::ffi::c_void),
            Default::default(),
        );
        value != 0
    }
}

fn hud_frame_transform(
    anim: HudAnimKind,
    elapsed_ms: u128,
    hold_ms: u128,
    initial_alpha: u8,
    slide_px: i32,
    skip_enter_motion: bool,
    animated: bool,
) -> (i32, f64, u8) {
    let enter_ms: u128 = if anim == HudAnimKind::Pop { 160 } else { 150 };
    let exit_ms: u128 = if anim == HudAnimKind::Pop { 140 } else { 160 };
    let hold_end = enter_ms + hold_ms;
    if elapsed_ms >= hold_end + exit_ms {
        return (0, 1.0, 0);
    }
    if !animated {
        return (0, 1.0, HOLD_OPACITY);
    }
    if elapsed_ms < enter_ms {
        let t = (elapsed_ms as f64) / (enter_ms as f64);
        let ease = 1.0 - (1.0 - t).powi(3);
        let alpha =
            initial_alpha + (HOLD_OPACITY.saturating_sub(initial_alpha) as f64 * ease) as u8;
        match anim {
            HudAnimKind::Slide => {
                let dy = if skip_enter_motion {
                    0
                } else {
                    (slide_px as f64 * (1.0 - ease)).round() as i32
                };
                (dy, 1.0, alpha)
            }
            HudAnimKind::Pop => {
                let scale = if skip_enter_motion {
                    1.0
                } else {
                    let c1 = 1.55;
                    let c3 = c1 + 1.0;
                    let back = 1.0 + c3 * (t - 1.0).powi(3) + c1 * (t - 1.0).powi(2);
                    (0.82 + 0.18 * back).clamp(0.80, 1.04)
                };
                (0, scale, alpha)
            }
            HudAnimKind::Fade => (0, 1.0, alpha),
        }
    } else if elapsed_ms > hold_end {
        let t = ((elapsed_ms - hold_end) as f64 / (exit_ms as f64)).clamp(0.0, 1.0);
        let alpha = (HOLD_OPACITY as f64 * (1.0 - t * t)) as u8;
        match anim {
            HudAnimKind::Slide => {
                let dy = (slide_px as f64 * 0.5 * t * t).round() as i32;
                (dy, 1.0, alpha)
            }
            HudAnimKind::Pop => (0, 1.0 - 0.12 * t * t, alpha),
            HudAnimKind::Fade => (0, 1.0, alpha),
        }
    } else {
        (0, 1.0, HOLD_OPACITY)
    }
}

fn hud_next_delay_ms(anim: HudAnimKind, elapsed_ms: u128, hold_ms: u128, animated: bool) -> u32 {
    let enter_ms: u128 = if anim == HudAnimKind::Pop { 160 } else { 150 };
    let exit_ms: u128 = if anim == HudAnimKind::Pop { 140 } else { 160 };
    let hold_end = enter_ms + hold_ms;
    if !animated {
        return (hold_end + exit_ms).saturating_sub(elapsed_ms).max(1) as u32;
    }
    if (enter_ms..hold_end).contains(&elapsed_ms) {
        return (hold_end - elapsed_ms).max(1) as u32;
    }
    15
}

fn hud_total_ms(anim: HudAnimKind, hold_ms: u128) -> u128 {
    let enter_ms: u128 = if anim == HudAnimKind::Pop { 160 } else { 150 };
    let exit_ms: u128 = if anim == HudAnimKind::Pop { 140 } else { 160 };
    enter_ms + hold_ms + exit_ms
}

fn hide_notice() {
    unsafe {
        let hwnd = HWND(LN_WINDOW.load(Ordering::SeqCst) as *mut _);
        let _ = KillTimer(Some(hwnd), LN_TIMER);
        let _ = ShowWindow(hwnd, SW_HIDE);
    }
    if let Some(state) = notice().as_mut() {
        state.surface = None;
        state.shown = None;
        state.alpha = 0;
        state.skip_enter_motion = false;
        state.last_rendered = None;
    }
}

fn animate_notice(hwnd: HWND) {
    let (elapsed, animated, anim, slide_px, skip_enter_motion, initial_alpha) = {
        let guard = notice();
        let Some(state) = guard.as_ref() else {
            return;
        };
        (
            state
                .shown
                .map(|t| t.elapsed().as_millis())
                .unwrap_or(u128::MAX),
            state.animated,
            state.anim,
            state.slide_px,
            state.skip_enter_motion,
            state.initial_alpha,
        )
    };
    if elapsed >= hud_total_ms(anim, HOLD_MS) {
        hide_notice();
        return;
    }
    let (dy, scale, alpha) = hud_frame_transform(
        anim,
        elapsed,
        HOLD_MS,
        initial_alpha,
        slide_px,
        skip_enter_motion,
        animated,
    );
    let (mut position, prev_rendered) = {
        let mut guard = notice();
        let Some(state) = guard.as_mut() else {
            return;
        };
        state.alpha = alpha;
        (state.position, state.last_rendered)
    };
    position.1 += dy;
    let scale_key = (scale * 1000.0).round() as i32;
    if prev_rendered != Some((position, alpha, scale_key)) {
        let ok = notice()
            .as_ref()
            .and_then(|s| s.surface.as_ref())
            .map(|surface| unsafe { surface.present_scaled(hwnd, position, alpha, scale) })
            .unwrap_or(false);
        if !ok {
            hide_notice();
            return;
        }
        if let Some(state) = notice().as_mut() {
            state.last_rendered = Some((position, alpha, scale_key));
        }
    }
    unsafe {
        if SetTimer(
            Some(hwnd),
            LN_TIMER,
            hud_next_delay_ms(anim, elapsed, HOLD_MS, animated),
            None,
        ) == 0
        {
            hide_notice();
        }
    }
}

pub fn show(vk: i32, on: bool) {
    unsafe {
        let hwnd = HWND(LN_WINDOW.load(Ordering::SeqCst) as *mut _);
        if hwnd.is_invalid() {
            return;
        }
        let any_warning_visible = is_action_active() || crate::warning::is_active();
        if any_warning_visible {
            hide_notice();
            return;
        }
        let name = lock_key_name(vk);
        let badge_on = crate::t_pub("lock_keys_on");
        let badge_off = crate::t_pub("lock_keys_off");
        let (hud_anchor, hud_monitor, hud_anim) = crate::cfg_map(|c| {
            (
                c.hud_anchor.clone(),
                c.hud_monitor.clone(),
                c.hud_animation.clone(),
            )
        });
        let Some((monitor, info)) = resolve_hud_monitor(&hud_monitor) else {
            return;
        };
        if MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) != monitor {
            hide_notice();
            let _ = SetWindowPos(
                hwnd,
                None,
                info.rcWork.left,
                info.rcWork.top,
                0,
                0,
                SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
        let dpi = GetDpiForWindow(hwnd).max(96);
        let eff_dpi = (dpi * crate::dpi::text_percent() + 50) / 100;
        let scale = |v: i32| ((v as i64 * eff_dpi as i64 + 48) / 96) as i32;
        let Some(surface) = render_surface(
            dpi,
            crate::theme::is_dark(),
            on,
            name,
            &badge_on,
            &badge_off,
        ) else {
            hide_notice();
            return;
        };
        let (sw, sh, inset) = (surface.w, surface.h, surface.inset);
        let mut position = place_hud_rect(&info.rcWork, sw, sh, inset, &hud_anchor, scale);
        // Anti-overlap: if Keystroke HUD is currently visible on the same anchor,
        // offset Lock Key HUD by 8px above (or below if top-anchored).
        if let Some(kh_h) = active_key_hud_card_height() {
            let (row, _) = candykit_core::key_hud::anchor_grid(&hud_anchor);
            let gap = scale(8);
            if row == 0 {
                position.1 += kh_h + gap;
            } else {
                position.1 -= kh_h + gap;
            }
            let max_y = (info.rcWork.bottom - sh - scale(4)).max(info.rcWork.top);
            position.1 = position.1.clamp(info.rcWork.top, max_y);
        }
        let animated = client_area_animations();
        let anim_kind = HudAnimKind::from_str(&hud_anim);
        let (anchor_row, _) = candykit_core::key_hud::anchor_grid(&hud_anchor);
        let slide_dir = if anchor_row == 0 { -1 } else { 1 };
        {
            let mut guard = notice();
            let state = guard.get_or_insert_with(|| NoticeState {
                surface: None,
                shown: None,
                alpha: 0,
                initial_alpha: 0,
                anim: anim_kind,
                slide_px: 0,
                skip_enter_motion: false,
                animated: false,
                position: (0, 0),
                last_rendered: None,
            });
            let was_visible = state.shown.is_some() && state.alpha > 0;
            state.surface = Some(surface);
            state.initial_alpha = state.alpha;
            state.anim = anim_kind;
            state.slide_px = scale(12) * slide_dir;
            state.skip_enter_motion = was_visible;
            state.animated = animated;
            state.position = position;
            state.last_rendered = None;
            state.shown = Some(std::time::Instant::now());
        }
        animate_notice(hwnd);
        if reveal_notice(hwnd).is_err() {
            hide_notice();
        }
    }
}

fn reveal_notice(hwnd: HWND) -> windows::core::Result<()> {
    unsafe {
        SetWindowPos(
            hwnd,
            Some(HWND_TOPMOST),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
        )
    }
}

unsafe extern "system" fn lock_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    crate::guarded_proc("lock-notify", hwnd, msg, wparam, lparam, move || unsafe {
        match msg {
            WM_MOUSEACTIVATE => LRESULT(3),
            WM_TIMER if wparam.0 == LN_TIMER => {
                animate_notice(hwnd);
                LRESULT(0)
            }
            WM_DESTROY => {
                *notice() = None;
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    })
}

static LOCK_BASELINE_SEEDED: AtomicBool = AtomicBool::new(false);

pub fn reseed_lock_keys() {
    LOCK_BASELINE_SEEDED.store(false, Ordering::SeqCst);
}

fn key_toggled(vk: i32) -> i16 {
    unsafe { GetKeyState(vk) & 1 }
}

pub fn reset_lock_baseline() {
    LOCK_BASELINE_SEEDED.store(false, Ordering::SeqCst);
}

/// Polls Caps/Num/Scroll Lock on the message-pumping Win32 UI thread (`GetKeyState`
/// toggle bit requirement). Posts `WM_LOCK_NOTIFY` on transitions.
pub fn poll() {
    static LAST_STATES: Mutex<[(i32, i16); 3]> =
        Mutex::new([(VK_CAPITAL, 0), (VK_NUMLOCK, 0), (VK_SCROLL, 0)]);
    let mut last_states = crate::runtime::lock(&LAST_STATES);
    if !LOCK_BASELINE_SEEDED.swap(true, Ordering::SeqCst) {
        for (vk, last) in last_states.iter_mut() {
            *last = key_toggled(*vk);
        }
        return;
    }
    let (enabled, caps, num, scroll, skip_fs) = crate::cfg_map(|c| {
        (
            c.lock_keys_enabled,
            c.lock_keys_caps_enabled,
            c.lock_keys_num_enabled,
            c.lock_keys_scroll_enabled,
            c.lock_keys_skip_fullscreen,
        )
    });
    for (vk, last) in last_states.iter_mut() {
        let now = key_toggled(*vk);
        if now != *last {
            *last = now;
            if !enabled {
                continue;
            }
            let key_on = match *vk {
                VK_CAPITAL => caps,
                VK_NUMLOCK => num,
                _ => scroll,
            };
            if !key_on {
                continue;
            }
            if skip_fs && crate::display::foreground_is_fullscreen() {
                continue;
            }
            #[cfg(feature = "devtools")]
            crate::devtools::trace_input("lock-key state changed");
            unsafe {
                let _ = PostMessageW(
                    Some(crate::hwnd(&crate::HIDDEN)),
                    crate::WM_LOCK_NOTIFY,
                    WPARAM(*vk as usize),
                    LPARAM(isize::from(now != 0)),
                );
            }
        }
    }
}

// ---- Shared HUD Placement & Keystroke HUD Layered Window -------------------

fn hud_size_scale(size: &str) -> f64 {
    match size {
        candykit_core::key_hud::SIZE_SM => 0.86,
        candykit_core::key_hud::SIZE_LG => 1.16,
        _ => 1.0,
    }
}

fn resolve_hud_monitor(
    mode: &str,
) -> Option<(windows::Win32::Graphics::Gdi::HMONITOR, MONITORINFO)> {
    unsafe {
        let monitor = match mode {
            candykit_core::key_hud::MONITOR_PRIMARY => {
                MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY)
            }
            candykit_core::key_hud::MONITOR_CURSOR => {
                let mut pt = POINT::default();
                if GetCursorPos(&mut pt).is_ok() {
                    MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST)
                } else {
                    MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY)
                }
            }
            _ => {
                let foreground = GetForegroundWindow();
                if !foreground.is_invalid() {
                    MonitorFromWindow(foreground, MONITOR_DEFAULTTONEAREST)
                } else {
                    let mut pt = POINT::default();
                    if GetCursorPos(&mut pt).is_ok() {
                        MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST)
                    } else {
                        MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY)
                    }
                }
            }
        };
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        GetMonitorInfoW(monitor, &mut info)
            .as_bool()
            .then_some((monitor, info))
    }
}

fn place_hud_rect<F: Fn(i32) -> i32>(
    work: &windows::Win32::Foundation::RECT,
    sw: i32,
    sh: i32,
    inset: i32,
    anchor: &str,
    scale: F,
) -> (i32, i32) {
    let (row, col) = candykit_core::key_hud::anchor_grid(anchor);
    let margin_x = scale(24);
    let margin_top = scale(24);
    let margin_bottom = scale(48);

    let x = match col {
        0 => work.left + margin_x - inset,
        2 => work.right - margin_x - sw + inset,
        _ => work.left + (work.right - work.left - sw) / 2,
    };
    let y = match row {
        0 => work.top + margin_top - inset,
        1 => work.top + (work.bottom - work.top - sh) / 2,
        _ => work.bottom - margin_bottom - sh + inset,
    };
    let max_x = (work.right - sw).max(work.left);
    let max_y = (work.bottom - sh - scale(4)).max(work.top);
    (x.clamp(work.left, max_x), y.clamp(work.top, max_y))
}

const KH_TIMER: usize = 3;
static KH_WINDOW: AtomicIsize = AtomicIsize::new(0);

struct KeyHudState {
    surface: Option<Surface>,
    card_height: i32,
    shown: Option<std::time::Instant>,
    hold_ms: u128,
    alpha: u8,
    initial_alpha: u8,
    anim: HudAnimKind,
    slide_px: i32,
    skip_enter_motion: bool,
    animated: bool,
    position: (i32, i32),
    last_rendered: Option<((i32, i32), u8, i32)>,
}

static KEY_HUD: Mutex<Option<KeyHudState>> = Mutex::new(None);

fn key_hud_state() -> std::sync::MutexGuard<'static, Option<KeyHudState>> {
    crate::runtime::lock(&KEY_HUD)
}

fn active_key_hud_card_height() -> Option<i32> {
    let guard = key_hud_state();
    let st = guard.as_ref()?;
    if st.surface.is_some() && st.alpha > 0 {
        Some(st.card_height)
    } else {
        None
    }
}

pub fn key_hud_create() {
    unsafe {
        let instance = GetModuleHandleW(None).expect("module handle");
        let class_name = windows::core::w!("CandyKitKeyHud");
        let wc = WNDCLASSW {
            lpfnWndProc: Some(key_hud_wnd_proc),
            hInstance: instance.into(),
            lpszClassName: class_name,
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            ..Default::default()
        };
        let atom = RegisterClassW(&wc);
        if atom == 0 && GetLastError() != ERROR_CLASS_ALREADY_EXISTS {
            panic!("RegisterClassW key hud failed");
        }
        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE(
                WS_EX_LAYERED.0
                    | WS_EX_TRANSPARENT.0
                    | WS_EX_NOACTIVATE.0
                    | WS_EX_TOPMOST.0
                    | WS_EX_TOOLWINDOW.0,
            ),
            class_name,
            windows::core::w!("CandyKitKeyHud"),
            WINDOW_STYLE(WS_POPUP.0),
            0,
            0,
            1,
            1,
            None,
            None,
            Some(instance.into()),
            None,
        )
        .expect("key hud window");
        KH_WINDOW.store(hwnd.0 as isize, Ordering::SeqCst);
    }
}

pub fn hide_key_hud() {
    unsafe {
        let hwnd = HWND(KH_WINDOW.load(Ordering::SeqCst) as *mut _);
        if !hwnd.is_invalid() {
            let _ = KillTimer(Some(hwnd), KH_TIMER);
            let _ = ShowWindow(hwnd, SW_HIDE);
        }
    }
    if let Some(st) = key_hud_state().as_mut() {
        st.surface = None;
        st.card_height = 0;
        st.shown = None;
        st.alpha = 0;
        st.skip_enter_motion = false;
        st.last_rendered = None;
    }
}

fn animate_key_hud(hwnd: HWND) {
    let (elapsed, hold_ms, animated, anim, slide_px, skip_enter_motion, initial_alpha) = {
        let guard = key_hud_state();
        let Some(st) = guard.as_ref() else {
            return;
        };
        (
            st.shown
                .map(|t| t.elapsed().as_millis())
                .unwrap_or(u128::MAX),
            st.hold_ms,
            st.animated,
            st.anim,
            st.slide_px,
            st.skip_enter_motion,
            st.initial_alpha,
        )
    };
    if elapsed >= hud_total_ms(anim, hold_ms) {
        hide_key_hud();
        return;
    }
    let (dy, scale, alpha) = hud_frame_transform(
        anim,
        elapsed,
        hold_ms,
        initial_alpha,
        slide_px,
        skip_enter_motion,
        animated,
    );
    let (mut position, prev_rendered) = {
        let mut guard = key_hud_state();
        let Some(st) = guard.as_mut() else {
            return;
        };
        st.alpha = alpha;
        (st.position, st.last_rendered)
    };
    position.1 += dy;
    let scale_key = (scale * 1000.0).round() as i32;
    if prev_rendered != Some((position, alpha, scale_key)) {
        let ok = key_hud_state()
            .as_ref()
            .and_then(|s| s.surface.as_ref())
            .map(|surface| unsafe { surface.present_scaled(hwnd, position, alpha, scale) })
            .unwrap_or(false);
        if !ok {
            hide_key_hud();
            return;
        }
        if let Some(st) = key_hud_state().as_mut() {
            st.last_rendered = Some((position, alpha, scale_key));
        }
    }
    unsafe {
        if SetTimer(
            Some(hwnd),
            KH_TIMER,
            hud_next_delay_ms(anim, elapsed, hold_ms, animated),
            None,
        ) == 0
        {
            hide_key_hud();
        }
    }
}

unsafe extern "system" fn key_hud_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    crate::guarded_proc("key-hud", hwnd, msg, wparam, lparam, move || unsafe {
        match msg {
            WM_MOUSEACTIVATE => LRESULT(3),
            WM_TIMER if wparam.0 == KH_TIMER => {
                animate_key_hud(hwnd);
                LRESULT(0)
            }
            WM_DESTROY => {
                *key_hud_state() = None;
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    })
}

struct MeasuredKeyRow {
    chips: Vec<(Option<crate::paint::TextMask>, bool, i32)>,
    plus_mask: Option<crate::paint::TextMask>,
    count_mask: Option<crate::paint::TextMask>,
    count_ref: Option<(i32, i32, i32, i32)>,
    count_w: i32,
    row_w: i32,
}

#[allow(clippy::too_many_arguments)]
fn fill_sdf_rect(
    slice: &mut [u8],
    sw: i32,
    sh: i32,
    cx: f64,
    cy: f64,
    hw: f64,
    hh: f64,
    r: f64,
    border_w: f64,
    fill_bgr: u32,
    rim_bgr: u32,
    shadow_strength: f64,
    shadow_dy: f64,
    scale_f: f64,
) {
    let (fb, fg, fr) = unpack_bgr(fill_bgr);
    let (bb, bg_, br_) = unpack_bgr(rim_bgr);
    let (sb, sg, sr) = unpack_bgr(0x0019_0F0B);
    let sigma = 4.6 * scale_f;
    let inv_2s2 = 1.0 / (2.0 * sigma * sigma);
    let pad = (sigma * 3.0 + shadow_dy.abs() + 2.0).ceil() as i32;

    let x0 = ((cx - hw).floor() as i32 - pad).max(0);
    let x1 = ((cx + hw).ceil() as i32 + pad).min(sw - 1);
    let y0 = ((cy - hh).floor() as i32 - pad).max(0);
    let y1 = ((cy + hh).ceil() as i32 + pad).min(sh - 1);

    for y in y0..=y1 {
        let py = y as f64 + 0.5;
        for x in x0..=x1 {
            let px = x as f64 + 0.5;
            let d = rounded_rect_sdf(px, py, cx, cy, hw, hh, r);
            let cov = (0.5 - d).clamp(0.0, 1.0);
            let inner = (0.5 - d - border_w).clamp(0.0, 1.0);
            let rim = cov - inner;

            let sh_a = if cov >= 1.0 || shadow_strength <= 0.001 {
                0.0
            } else {
                let sd = rounded_rect_sdf(px, py, cx, cy + shadow_dy, hw, hh, r).max(0.0);
                shadow_strength * (-sd * sd * inv_2s2).exp() * (1.0 - cov)
            };

            let src_a = (cov + sh_a).clamp(0.0, 1.0);
            if src_a <= 0.001 {
                continue;
            }
            let src_b = fb * inner + bb * rim + sb * sh_a;
            let src_g = fg * inner + bg_ * rim + sg * sh_a;
            let src_r = fr * inner + br_ * rim + sr * sh_a;

            let idx = ((y * sw + x) * 4) as usize;
            let dst_a = slice[idx + 3] as f64 / 255.0;
            let out_a = src_a + dst_a * (1.0 - src_a);
            if out_a <= 0.001 {
                continue;
            }
            let out_b = src_b + (slice[idx] as f64) * (1.0 - src_a);
            let out_g = src_g + (slice[idx + 1] as f64) * (1.0 - src_a);
            let out_r = src_r + (slice[idx + 2] as f64) * (1.0 - src_a);
            let out_a_u8 = (out_a * 255.0).round().clamp(0.0, 255.0) as u8;
            slice[idx] = (out_b.round().clamp(0.0, 255.0) as u8).min(out_a_u8);
            slice[idx + 1] = (out_g.round().clamp(0.0, 255.0) as u8).min(out_a_u8);
            slice[idx + 2] = (out_r.round().clamp(0.0, 255.0) as u8).min(out_a_u8);
            slice[idx + 3] = out_a_u8;
        }
    }
}

fn render_key_hud_surface(
    dpi: u32,
    dark: bool,
    entries: &[crate::key_hud::KeyEntry],
    cfg: &candykit_core::config::Config,
) -> Option<(Surface, i32)> {
    if entries.is_empty() {
        return None;
    }
    let eff_dpi = (dpi * crate::dpi::text_percent() + 50) / 100;
    let size_mult = hud_size_scale(&cfg.hud_size);
    let scale_f = (eff_dpi as f64 / 96.0) * size_mult;
    let scale = |v: i32| -> i32 { (v as f64 * scale_f).round() as i32 };
    let p = crate::theme::palette();
    let hc = crate::theme::contrast::active();
    let style = cfg.hud_style.as_str();
    let is_capsule = style == candykit_core::key_hud::STYLE_CAPSULE;
    let is_mech = style == candykit_core::key_hud::STYLE_MECHANICAL;
    let is_elev = style == candykit_core::key_hud::STYLE_ELEVATED;
    let is_flat = style == candykit_core::key_hud::STYLE_FLAT;

    let face = system_ui_face();
    let key_fs = (12.0 * scale_f) as f32;
    let plus_fs = (11.0 * scale_f) as f32;
    let count_fs = (10.5 * scale_f) as f32;

    let chip_h = scale(if is_capsule { 24 } else { 28 });
    let chip_px = scale(9);
    let row_pad_x = if is_capsule { scale(10) } else { 0 };
    let row_pad_y = if is_capsule { scale(6) } else { 0 };
    let row_h = chip_h + row_pad_y * 2;
    let gap_chip = scale(5);
    let gap_row = scale(8);
    let pad = scale(18);

    unsafe {
        let dc = CreateCompatibleDC(None);
        if dc.is_invalid() {
            return None;
        }

        let mut rows = Vec::with_capacity(entries.len());
        let mut max_row_w = scale(64);
        for entry in entries {
            let plus_mask = crate::paint::rasterize_aa_text(dc, &face, plus_fs, 500, "+");
            let plus_w = plus_mask.as_ref().map_or(scale(8), |m| m.w);
            let mut chips = Vec::with_capacity(entry.chips.len());
            let is_single_capsule = is_capsule && entry.chips.len() == 1 && entry.count <= 1;
            let mut w = if is_single_capsule {
                scale(24)
            } else {
                row_pad_x * 2
            };
            for (idx, chip) in entry.chips.iter().enumerate() {
                if idx > 0 {
                    w += gap_chip + plus_w + gap_chip;
                }
                let mask = crate::paint::rasterize_aa_text(dc, &face, key_fs, 600, &chip.label);
                let tw = mask.as_ref().map_or(scale(14), |m| m.w);
                let cw = if is_single_capsule {
                    tw.max(scale(14))
                } else {
                    (tw + chip_px * 2).max(scale(26))
                };
                w += cw;
                chips.push((mask, chip.is_mod, cw));
            }
            if is_single_capsule {
                w = w.max(scale(38));
            }
            let (count_mask, count_ref, count_w) = if entry.count > 1 {
                let text = format!("×{}", entry.count);
                let m = crate::paint::rasterize_aa_text(dc, &face, count_fs, 600, &text);
                // Lock badge width & text layout origin per digit count (using widest
                // "8" template) so repeated presses like ×2..×9 keep identical badge
                // width, card position, and rock-steady glyph baseline/x-offset.
                let digits = entry.count.to_string().len();
                let ref_text = format!("×{}", "8".repeat(digits));
                let ref_m = crate::paint::rasterize_aa_text(dc, &face, count_fs, 600, &ref_text);
                let ref_w = ref_m.as_ref().map_or(scale(18), |rm| rm.w);
                let cw = m.as_ref().map_or(scale(18), |mm| mm.w).max(ref_w) + scale(12);
                let cref = ref_m.map(|rm| (rm.w, rm.h, rm.origin_x, rm.origin_y));
                w += gap_chip + cw;
                (m, cref, cw)
            } else {
                (None, None, 0)
            };
            max_row_w = max_row_w.max(w);
            rows.push(MeasuredKeyRow {
                chips,
                plus_mask,
                count_mask,
                count_ref,
                count_w,
                row_w: w,
            });
        }

        let content_h = (rows.len() as i32) * row_h + ((rows.len() as i32) - 1).max(0) * gap_row;
        let (sw, sh) = (max_row_w + pad * 2, content_h + pad * 2);

        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: 40,
                biWidth: sw,
                biHeight: -sh,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: 0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
        let bitmap = match CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0) {
            Ok(b) => b,
            Err(_) => {
                let _ = DeleteDC(dc);
                return None;
            }
        };
        if bitmap.is_invalid() || bits.is_null() {
            if !bitmap.is_invalid() {
                let _ = DeleteObject(HGDIOBJ(bitmap.0));
            }
            let _ = DeleteDC(dc);
            return None;
        }
        let old = SelectObject(dc, HGDIOBJ(bitmap.0));
        let slice = std::slice::from_raw_parts_mut(bits as *mut u8, (sw * sh * 4) as usize);
        slice.fill(0);

        let rim_color = if hc {
            p.border
        } else if is_flat {
            crate::ui::tokens::rgb_to_bgr(if dark { 0x424B5F } else { 0xB2BFD4 })
        } else if dark {
            crate::ui::tokens::rgb_to_bgr(crate::ui::tokens::HUD_RIM_DARK_RGB)
        } else {
            p.border
        };
        let capsule_key_bg = if hc {
            p.hover_surface
        } else if dark {
            crate::ui::tokens::rgb_to_bgr(crate::ui::tokens::HUD_CAPSULE_KEY_DARK_RGB)
        } else {
            p.hover_surface
        };
        let (mod_bg, mod_fg, mod_rim) = if cfg.key_hud_mod_accent {
            if hc {
                (p.accent, p.danger_text, p.accent)
            } else if is_elev {
                let prim = crate::ui::tokens::rgb_to_bgr(if dark { 0x6FA0FF } else { 0x2658D6 });
                let on_p = crate::ui::tokens::rgb_to_bgr(if dark { 0x0B152E } else { 0xFFFFFF });
                (prim, on_p, prim)
            } else if dark {
                let bg = crate::ui::tokens::rgb_to_bgr(crate::ui::tokens::HUD_COUNT_BG_DARK_RGB);
                let fg = crate::ui::tokens::rgb_to_bgr(crate::ui::tokens::HUD_COUNT_FG_DARK_RGB);
                let rim = if is_flat {
                    crate::ui::tokens::rgb_to_bgr(0x6FA0FF)
                } else {
                    crate::ui::tokens::rgb_to_bgr(crate::ui::tokens::HUD_COUNT_RIM_DARK_RGB)
                };
                (bg, fg, rim)
            } else {
                let bg = crate::ui::tokens::rgb_to_bgr(crate::ui::tokens::HUD_COUNT_BG_LIGHT_RGB);
                let fg = crate::ui::tokens::rgb_to_bgr(crate::ui::tokens::HUD_COUNT_FG_LIGHT_RGB);
                let rim = if is_flat {
                    crate::ui::tokens::rgb_to_bgr(0x2658D6)
                } else {
                    crate::ui::tokens::rgb_to_bgr(crate::ui::tokens::HUD_COUNT_RIM_LIGHT_RGB)
                };
                (bg, fg, rim)
            }
        } else {
            (
                if is_capsule {
                    capsule_key_bg
                } else {
                    p.elevated
                },
                p.text,
                rim_color,
            )
        };
        let key_bg = if is_capsule {
            capsule_key_bg
        } else {
            p.elevated
        };
        let shadow_str = if hc || is_flat {
            0.0
        } else if dark {
            0.24
        } else {
            0.12
        };
        let shadow_dy = if is_elev {
            3.6 * scale_f
        } else {
            2.4 * scale_f
        };
        let border_w = if hc || is_flat {
            1.5 * scale_f
        } else {
            1.0 * scale_f
        };

        let (_, anchor_col) = candykit_core::key_hud::anchor_grid(&cfg.hud_anchor);

        for (r_idx, row) in rows.iter().enumerate() {
            let row_y = pad + (r_idx as i32) * (row_h + gap_row);
            let row_x = match anchor_col {
                0 => pad,
                2 => sw - pad - row.row_w,
                _ => (sw - row.row_w) / 2,
            };
            let row_cy = row_y as f64 + row_h as f64 * 0.5;

            let is_single_capsule = is_capsule && row.chips.len() == 1 && row.count_mask.is_none();

            if is_capsule {
                let single_is_mod = is_single_capsule && row.chips[0].1;
                let (pill_bg, pill_rim) = if single_is_mod && cfg.key_hud_mod_accent {
                    (mod_bg, mod_rim)
                } else {
                    (p.elevated, rim_color)
                };
                fill_sdf_rect(
                    slice,
                    sw,
                    sh,
                    row_x as f64 + row.row_w as f64 * 0.5,
                    row_cy,
                    row.row_w as f64 * 0.5,
                    row_h as f64 * 0.5,
                    row_h as f64 * 0.5,
                    border_w,
                    pill_bg,
                    pill_rim,
                    shadow_str,
                    shadow_dy,
                    scale_f,
                );
            }

            if is_single_capsule {
                let (mask, is_mod, _) = &row.chips[0];
                let fg = if *is_mod && cfg.key_hud_mod_accent {
                    mod_fg
                } else {
                    p.text
                };
                if let Some(m) = mask {
                    let tx = row_x + (row.row_w - m.w) / 2;
                    let ty = (row_cy - m.h as f64 * 0.5).round() as i32;
                    blend_text_mask(slice, sw, sh, m, tx, ty, fg, dark);
                }
                continue;
            }

            let mut cur_x = row_x + row_pad_x;
            for (idx, (mask, is_mod, cw)) in row.chips.iter().enumerate() {
                if idx > 0 {
                    cur_x += gap_chip;
                    if let Some(pm) = &row.plus_mask {
                        let py = (row_cy - pm.h as f64 * 0.5).round() as i32;
                        blend_text_mask(slice, sw, sh, pm, cur_x, py, p.text2, dark);
                        cur_x += pm.w;
                    } else {
                        cur_x += scale(8);
                    }
                    cur_x += gap_chip;
                }

                let chip_cx = cur_x as f64 + (*cw as f64) * 0.5;
                let (c_bg, c_fg, c_rim) = if *is_mod {
                    (mod_bg, mod_fg, mod_rim)
                } else {
                    (key_bg, p.text, rim_color)
                };
                let chip_r = if is_mech {
                    8.0 * scale_f
                } else if is_capsule || is_elev {
                    7.0 * scale_f
                } else {
                    6.0 * scale_f
                };

                if is_mech {
                    let base_bgr = if hc {
                        p.elevated
                    } else if *is_mod && cfg.key_hud_mod_accent {
                        crate::ui::tokens::rgb_to_bgr(if dark {
                            crate::ui::tokens::HUD_MOD_MECH_HOUSING_DARK_RGB
                        } else {
                            0xB5CCF7
                        })
                    } else {
                        crate::ui::tokens::rgb_to_bgr(if dark { 0x1B202B } else { 0xD3DDEB })
                    };
                    fill_sdf_rect(
                        slice,
                        sw,
                        sh,
                        chip_cx,
                        row_cy,
                        *cw as f64 * 0.5,
                        chip_h as f64 * 0.5,
                        chip_r,
                        border_w,
                        base_bgr,
                        c_rim,
                        shadow_str,
                        shadow_dy,
                        scale_f,
                    );
                    fill_sdf_rect(
                        slice,
                        sw,
                        sh,
                        chip_cx,
                        row_cy - 1.5 * scale_f,
                        (*cw as f64 * 0.5 - 3.0 * scale_f).max(2.0),
                        (chip_h as f64 * 0.5 - 3.5 * scale_f).max(2.0),
                        5.0 * scale_f,
                        0.0,
                        c_bg,
                        c_bg,
                        0.0,
                        0.0,
                        scale_f,
                    );
                } else if is_elev {
                    let skirt_bgr = if hc {
                        c_rim
                    } else if *is_mod && cfg.key_hud_mod_accent {
                        crate::ui::tokens::rgb_to_bgr(if dark { 0x3E6CE0 } else { 0x183D9E })
                    } else {
                        crate::ui::tokens::rgb_to_bgr(if dark { 0x12151C } else { 0xCED8E6 })
                    };
                    fill_sdf_rect(
                        slice,
                        sw,
                        sh,
                        chip_cx,
                        row_cy + 1.5 * scale_f,
                        *cw as f64 * 0.5,
                        chip_h as f64 * 0.5,
                        chip_r,
                        border_w,
                        skirt_bgr,
                        c_rim,
                        shadow_str,
                        shadow_dy,
                        scale_f,
                    );
                    fill_sdf_rect(
                        slice,
                        sw,
                        sh,
                        chip_cx,
                        row_cy - 1.5 * scale_f,
                        *cw as f64 * 0.5,
                        (chip_h as f64 * 0.5 - 1.5 * scale_f).max(2.0),
                        chip_r,
                        border_w,
                        c_bg,
                        c_rim,
                        0.0,
                        0.0,
                        scale_f,
                    );
                } else {
                    fill_sdf_rect(
                        slice,
                        sw,
                        sh,
                        chip_cx,
                        row_cy,
                        *cw as f64 * 0.5,
                        chip_h as f64 * 0.5,
                        chip_r,
                        if is_capsule { 0.0 } else { border_w },
                        c_bg,
                        c_rim,
                        if is_capsule { 0.0 } else { shadow_str },
                        shadow_dy,
                        scale_f,
                    );
                }

                if let Some(m) = mask {
                    let tx = (chip_cx - m.w as f64 * 0.5).round() as i32;
                    let ty = (row_cy - m.h as f64 * 0.5 - if is_mech { 1.0 * scale_f } else { 0.0 })
                        .round() as i32;
                    blend_text_mask(slice, sw, sh, m, tx, ty, c_fg, dark);
                }
                cur_x += *cw;
            }

            if let Some(cm) = &row.count_mask {
                cur_x += gap_chip;
                let bw = row.count_w;
                let bh = scale(20);
                let bcx = cur_x as f64 + bw as f64 * 0.5;
                let (bg, rim, fg) = if hc {
                    (p.accent, p.accent, p.danger_text)
                } else if dark {
                    (
                        crate::ui::tokens::rgb_to_bgr(crate::ui::tokens::HUD_COUNT_BG_DARK_RGB),
                        crate::ui::tokens::rgb_to_bgr(crate::ui::tokens::HUD_COUNT_RIM_DARK_RGB),
                        crate::ui::tokens::rgb_to_bgr(crate::ui::tokens::HUD_COUNT_FG_DARK_RGB),
                    )
                } else {
                    (
                        crate::ui::tokens::rgb_to_bgr(crate::ui::tokens::HUD_COUNT_BG_LIGHT_RGB),
                        crate::ui::tokens::rgb_to_bgr(crate::ui::tokens::HUD_COUNT_RIM_LIGHT_RGB),
                        crate::ui::tokens::rgb_to_bgr(crate::ui::tokens::HUD_COUNT_FG_LIGHT_RGB),
                    )
                };
                fill_sdf_rect(
                    slice,
                    sw,
                    sh,
                    bcx,
                    row_cy,
                    bw as f64 * 0.5,
                    bh as f64 * 0.5,
                    bh as f64 * 0.5,
                    1.0 * scale_f,
                    bg,
                    rim,
                    0.0,
                    0.0,
                    scale_f,
                );
                let (tx, ty) = if let Some((rw, rh, rox, roy)) = row.count_ref {
                    let ref_tx = (bcx - rw as f64 * 0.5).round() as i32;
                    let ref_ty = (row_cy - rh as f64 * 0.5).round() as i32;
                    (ref_tx + (cm.origin_x - rox), ref_ty + (cm.origin_y - roy))
                } else {
                    (
                        (bcx - cm.w as f64 * 0.5).round() as i32,
                        (row_cy - cm.h as f64 * 0.5).round() as i32,
                    )
                };
                blend_text_mask(slice, sw, sh, cm, tx, ty, fg, dark);
            }
        }

        Some((
            Surface {
                dc,
                bitmap,
                old,
                bits: bits as *const u8,
                w: sw,
                h: sh,
                inset: pad,
            },
            content_h,
        ))
    }
}

pub fn show_key_hud(entries: &[crate::key_hud::KeyEntry]) {
    unsafe {
        let hwnd = HWND(KH_WINDOW.load(Ordering::SeqCst) as *mut _);
        if hwnd.is_invalid() || entries.is_empty() {
            return;
        }
        if is_action_active() || crate::warning::is_active() {
            hide_key_hud();
            return;
        }
        let cfg = crate::cfg_map(Clone::clone);
        let Some((monitor, info)) = resolve_hud_monitor(&cfg.hud_monitor) else {
            return;
        };
        if MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) != monitor {
            hide_key_hud();
            let _ = SetWindowPos(
                hwnd,
                None,
                info.rcWork.left,
                info.rcWork.top,
                0,
                0,
                SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
        let dpi = GetDpiForWindow(hwnd).max(96);
        let eff_dpi = (dpi * crate::dpi::text_percent() + 50) / 100;
        let scale = |v: i32| ((v as i64 * eff_dpi as i64 + 48) / 96) as i32;

        let Some((surface, card_h)) =
            render_key_hud_surface(dpi, crate::theme::is_dark(), entries, &cfg)
        else {
            hide_key_hud();
            return;
        };
        let (sw, sh, inset) = (surface.w, surface.h, surface.inset);
        let position = place_hud_rect(&info.rcWork, sw, sh, inset, &cfg.hud_anchor, scale);
        let animated = client_area_animations();
        let anim_kind = HudAnimKind::from_str(&cfg.hud_animation);
        let (anchor_row, _) = candykit_core::key_hud::anchor_grid(&cfg.hud_anchor);
        let slide_dir = if anchor_row == 0 { -1 } else { 1 };
        let hold_ms = cfg.key_hud_duration_ms.clamp(
            candykit_core::key_hud::DURATION_MS_MIN,
            candykit_core::key_hud::DURATION_MS_MAX,
        ) as u128;
        {
            let mut guard = key_hud_state();
            let st = guard.get_or_insert_with(|| KeyHudState {
                surface: None,
                card_height: 0,
                shown: None,
                hold_ms,
                alpha: 0,
                initial_alpha: 0,
                anim: anim_kind,
                slide_px: 0,
                skip_enter_motion: false,
                animated: false,
                position: (0, 0),
                last_rendered: None,
            });
            let was_visible = st.shown.is_some() && st.alpha > 0;
            st.surface = Some(surface);
            st.card_height = card_h;
            st.hold_ms = hold_ms;
            st.initial_alpha = st.alpha;
            st.anim = anim_kind;
            st.slide_px = scale(12) * slide_dir;
            st.skip_enter_motion = was_visible;
            st.animated = animated;
            st.position = position;
            st.last_rendered = None;
            st.shown = Some(std::time::Instant::now());
        }
        animate_key_hud(hwnd);
        if reveal_notice(hwnd).is_err() {
            hide_key_hud();
            return;
        }
        // Anti-overlap: if Lock Key HUD is currently visible on the same anchor,
        // nudge it cleanly 8px above (or below if top-anchored) the Keystroke HUD.
        let ln_hwnd = HWND(LN_WINDOW.load(Ordering::SeqCst) as *mut _);
        if !ln_hwnd.is_invalid() {
            let mut nudged = false;
            {
                let mut guard = notice();
                if let Some(st) = guard.as_mut()
                    && st.shown.is_some()
                    && let Some(surf) = st.surface.as_ref()
                {
                    let mut ln_pos = place_hud_rect(
                        &info.rcWork,
                        surf.w,
                        surf.h,
                        surf.inset,
                        &cfg.hud_anchor,
                        scale,
                    );
                    let (row, _) = candykit_core::key_hud::anchor_grid(&cfg.hud_anchor);
                    let gap = scale(8);
                    if row == 0 {
                        ln_pos.1 += card_h + gap;
                    } else {
                        ln_pos.1 -= card_h + gap;
                    }
                    let max_y = (info.rcWork.bottom - surf.h - scale(4)).max(info.rcWork.top);
                    ln_pos.1 = ln_pos.1.clamp(info.rcWork.top, max_y);
                    if st.position != ln_pos {
                        st.position = ln_pos;
                        st.last_rendered = None;
                        nudged = true;
                    }
                }
            }
            if nudged {
                animate_notice(ln_hwnd);
            }
        }
    }
}
