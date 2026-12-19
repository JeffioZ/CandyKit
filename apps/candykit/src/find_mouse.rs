//! PowerToys-inspired "Find My Mouse" spotlight overlay.
//!
//! Triggered by a clean double-tap of Left Ctrl (cancels if any other key is
//! pressed in between, preventing Ctrl+C/Ctrl+V misfires) and/or rapid mouse
//! shaking. Renders a 60fps cursor-tracking radial spotlight on the active
//! monitor via `UpdateLayeredWindow` and frees its backing DIB when hidden.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::time::Instant;

use candykit_core::schema::AppConfig;
use windows::Win32::Foundation::{
    COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM,
};
use windows::Win32::Graphics::Gdi::{
    AC_SRC_ALPHA, AC_SRC_OVER, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION,
    CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject, GetMonitorInfoW,
    HDC, HGDIOBJ, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint, SelectObject,
};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, GetDpiForWindow, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, VK_CONTROL, VK_ESCAPE, VK_LBUTTON, VK_LCONTROL, VK_MBUTTON, VK_RBUTTON,
    VK_XBUTTON1, VK_XBUTTON2,
};
use windows::Win32::UI::Input::{MOUSE_MOVE_ABSOLUTE, RAWINPUT, RIM_TYPEKEYBOARD, RIM_TYPEMOUSE};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, GetCursorPos, GetSystemMetrics, HWND_TOPMOST, KillTimer,
    RI_KEY_BREAK, RI_KEY_E0, RI_KEY_E1, RI_MOUSE_BUTTON_4_DOWN, RI_MOUSE_BUTTON_5_DOWN,
    RI_MOUSE_HWHEEL, RI_MOUSE_LEFT_BUTTON_DOWN, RI_MOUSE_MIDDLE_BUTTON_DOWN,
    RI_MOUSE_RIGHT_BUTTON_DOWN, RI_MOUSE_WHEEL, RegisterClassW, SM_CXVIRTUALSCREEN,
    SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, SW_HIDE, SWP_NOACTIVATE, SWP_NOMOVE,
    SWP_NOSIZE, SWP_SHOWWINDOW, SetTimer, SetWindowPos, ShowWindow, ULW_ALPHA, UpdateLayeredWindow,
    WM_DESTROY, WM_TIMER, WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
    WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};
use windows::core::PCWSTR;

use crate::wide;

const TIMER_ANIM: usize = 71;
const FRAME_MS: u32 = 16;
const FADE_IN_MS: f32 = 240.0;
const HOLD_MS: f32 = 2500.0;
const FADE_OUT_MS: f32 = 220.0;
const DOUBLE_TAP_WINDOW_MS: u128 = 380;

static OVERLAY_HWND: AtomicIsize = AtomicIsize::new(0);
static ACTIVE: AtomicBool = AtomicBool::new(false);

#[derive(Default)]
struct DetectorState {
    ctrl_down: bool,
    ctrl_down_at: Option<Instant>,
    other_key_pressed: bool,
    first_tap_clean: bool,
    last_ctrl_up: Option<Instant>,
    // Mouse shake tracking (accumulated across high-polling-rate 1000Hz packets)
    accum_dx: i32,
    accum_dy: i32,
    last_dir: i32,
    reversals: u32,
    travel_px: i32,
    last_reversal_at: Option<Instant>,
    shake_start: Option<Instant>,
}

struct OverlayState {
    phase: Phase,
    phase_start: Instant,
    shown_at: Instant,
    mon_rect: RECT,
    base_radius: f32,
    radius_px: f32,
    dark_mode: bool,
    animated: bool,
    hc_ring_rgb: Option<(u8, u8, u8)>,
    alpha_cur: f32,
    radius_cur: f32,
    last_drawn_pt: Option<(i32, i32)>,
    last_dirty: Option<(i32, i32, i32, i32)>,
    last_scrim_px: u32,
    dib_w: i32,
    dib_h: i32,
    dc: isize,
    bmp: isize,
    old_bmp: isize,
    bits: usize,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Hidden,
    FadeIn,
    Hold,
    FadeOut,
}

impl Default for OverlayState {
    fn default() -> Self {
        Self {
            phase: Phase::Hidden,
            phase_start: Instant::now(),
            shown_at: Instant::now(),
            mon_rect: RECT::default(),
            base_radius: 116.0,
            radius_px: 116.0,
            dark_mode: false,
            animated: true,
            hc_ring_rgb: None,
            alpha_cur: 0.0,
            radius_cur: 104.0,
            last_drawn_pt: None,
            last_dirty: None,
            last_scrim_px: 0,
            dib_w: 0,
            dib_h: 0,
            dc: 0,
            bmp: 0,
            old_bmp: 0,
            bits: 0,
        }
    }
}

impl OverlayState {
    fn free_surface(&mut self) {
        unsafe {
            if self.dc != 0 {
                let dc = HDC(self.dc as *mut _);
                if self.old_bmp != 0 {
                    SelectObject(dc, HGDIOBJ(self.old_bmp as *mut _));
                }
                if self.bmp != 0 {
                    let _ = DeleteObject(HGDIOBJ(self.bmp as *mut _));
                }
                let _ = DeleteDC(dc);
            }
        }
        self.dc = 0;
        self.bmp = 0;
        self.old_bmp = 0;
        self.bits = 0;
        self.dib_w = 0;
        self.dib_h = 0;
        self.last_drawn_pt = None;
        self.last_dirty = None;
        self.last_scrim_px = 0;
    }

    fn ensure_surface(&mut self, w: i32, h: i32) -> bool {
        if self.dc != 0 && self.dib_w == w && self.dib_h == h && self.bits != 0 {
            return true;
        }
        self.free_surface();
        if w <= 0 || h <= 0 {
            return false;
        }
        unsafe {
            let dc = CreateCompatibleDC(None);
            if dc.is_invalid() {
                return false;
            }
            let info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w,
                    biHeight: -h,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
            let Ok(bmp) = CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0)
            else {
                let _ = DeleteDC(dc);
                return false;
            };
            if bmp.is_invalid() || bits.is_null() {
                if !bmp.is_invalid() {
                    let _ = DeleteObject(HGDIOBJ(bmp.0));
                }
                let _ = DeleteDC(dc);
                return false;
            }
            let old = SelectObject(dc, HGDIOBJ(bmp.0));
            self.dc = dc.0 as isize;
            self.bmp = bmp.0 as isize;
            self.old_bmp = old.0 as isize;
            self.bits = bits as usize;
            self.dib_w = w;
            self.dib_h = h;
            true
        }
    }
}

static DETECTOR: Mutex<DetectorState> = Mutex::new(DetectorState {
    ctrl_down: false,
    ctrl_down_at: None,
    other_key_pressed: false,
    first_tap_clean: false,
    last_ctrl_up: None,
    accum_dx: 0,
    accum_dy: 0,
    last_dir: 0,
    reversals: 0,
    travel_px: 0,
    last_reversal_at: None,
    shake_start: None,
});
static OVERLAY: Mutex<Option<OverlayState>> = Mutex::new(None);

fn overlay_hwnd() -> HWND {
    HWND(OVERLAY_HWND.load(Ordering::SeqCst) as *mut _)
}

/// Creates the hidden layered spotlight window once on the hidden UI thread.
pub fn create() {
    if !overlay_hwnd().is_invalid() {
        return;
    }
    let hinstance: HINSTANCE = unsafe {
        windows::Win32::System::LibraryLoader::GetModuleHandleW(None)
            .map(Into::into)
            .unwrap_or_default()
    };
    let cls = wide("CandyKitFindMouse");
    let wc = WNDCLASSW {
        lpfnWndProc: Some(wnd_proc),
        hInstance: hinstance,
        lpszClassName: PCWSTR(cls.as_ptr()),
        ..Default::default()
    };
    unsafe {
        let _ = RegisterClassW(&wc);
        let Ok(hwnd) = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
            PCWSTR(cls.as_ptr()),
            PCWSTR::null(),
            WS_POPUP,
            0,
            0,
            1,
            1,
            None,
            None,
            Some(hinstance),
            None,
        ) else {
            return;
        };
        OVERLAY_HWND.store(hwnd.0 as isize, Ordering::SeqCst);
    }
}

/// Processes Raw Input from `key_hud::handle_raw_input` on the hidden UI thread.
pub fn on_raw_input(raw: &RAWINPUT, cfg: &AppConfig) {
    if !cfg.hud.find_mouse.enabled {
        return;
    }
    let header_type = raw.header.dwType;
    let trigger = cfg.hud.find_mouse.trigger.as_str();
    let want_ctrl = matches!(trigger, "ctrl" | "both");
    let want_shake = matches!(trigger, "shake" | "both");

    if header_type == RIM_TYPEKEYBOARD.0 {
        let kb = unsafe { raw.data.keyboard };
        let vk = kb.VKey;
        let flags = u32::from(kb.Flags);
        let is_up = (flags & RI_KEY_BREAK) != 0;
        // Exclude RI_KEY_E1 so `Pause` (`VK_CONTROL` + `RI_KEY_E1`) never falses Left Ctrl.
        let is_left_ctrl =
            vk == VK_LCONTROL.0 || (vk == VK_CONTROL.0 && (flags & (RI_KEY_E0 | RI_KEY_E1)) == 0);

        // Any non-Ctrl keydown immediately dismisses an active spotlight.
        if !is_up && !is_left_ctrl && ACTIVE.load(Ordering::SeqCst) {
            begin_fade_out();
        }

        if !want_ctrl {
            return;
        }
        let mut fire = false;
        {
            let mut st = crate::runtime::lock(&DETECTOR);
            if !is_up {
                if is_left_ctrl {
                    if !st.ctrl_down {
                        st.ctrl_down = true;
                        st.ctrl_down_at = Some(Instant::now());
                        st.other_key_pressed = false;
                        if st.first_tap_clean
                            && st
                                .last_ctrl_up
                                .is_some_and(|t| t.elapsed().as_millis() <= DOUBLE_TAP_WINDOW_MS)
                        {
                            fire = true;
                            st.first_tap_clean = false;
                            st.last_ctrl_up = None;
                        }
                    }
                } else {
                    st.other_key_pressed = true;
                    st.first_tap_clean = false;
                    st.last_ctrl_up = None;
                }
            } else if is_left_ctrl && st.ctrl_down {
                st.ctrl_down = false;
                let quick_tap = st
                    .ctrl_down_at
                    .is_some_and(|t| t.elapsed().as_millis() <= 500);
                if !st.other_key_pressed && quick_tap {
                    st.first_tap_clean = true;
                    st.last_ctrl_up = Some(Instant::now());
                } else {
                    st.first_tap_clean = false;
                    st.last_ctrl_up = None;
                }
            }
        }
        if fire {
            trigger_spotlight(cfg, false);
        }
    } else if header_type == RIM_TYPEMOUSE.0 {
        let mouse = unsafe { raw.data.mouse };
        let btn_flags = u32::from(unsafe { mouse.Anonymous.Anonymous.usButtonFlags });
        let click_or_wheel = (btn_flags
            & (RI_MOUSE_LEFT_BUTTON_DOWN
                | RI_MOUSE_RIGHT_BUTTON_DOWN
                | RI_MOUSE_MIDDLE_BUTTON_DOWN
                | RI_MOUSE_BUTTON_4_DOWN
                | RI_MOUSE_BUTTON_5_DOWN
                | RI_MOUSE_WHEEL
                | RI_MOUSE_HWHEEL))
            != 0;
        if click_or_wheel {
            // Cancel any in-progress Ctrl double-tap (prevents Ctrl+Click / Ctrl+Wheel misfires).
            {
                let mut st = crate::runtime::lock(&DETECTOR);
                st.other_key_pressed = true;
                st.first_tap_clean = false;
                st.last_ctrl_up = None;
                st.accum_dx = 0;
                st.accum_dy = 0;
                st.reversals = 0;
                st.travel_px = 0;
                st.shake_start = None;
                st.last_reversal_at = None;
            }
            if ACTIVE.load(Ordering::SeqCst) {
                let past_grace = crate::runtime::lock(&OVERLAY)
                    .as_ref()
                    .is_some_and(|o| o.shown_at.elapsed().as_millis() > 220);
                if past_grace {
                    begin_fade_out();
                }
            }
            return;
        }
        if !want_shake {
            return;
        }
        // Ignore absolute pointer packets (RDP, VMs, drawing tablets).
        if (mouse.usFlags.0 & MOUSE_MOVE_ABSOLUTE.0) != 0 {
            return;
        }
        let dx = mouse.lLastX;
        let dy = mouse.lLastY;
        if dx == 0 && dy == 0 {
            return;
        }
        // Suppress shake detection while dragging or holding any mouse button.
        let button_held = unsafe {
            (GetAsyncKeyState(i32::from(VK_LBUTTON.0)) as u16 & 0x8000) != 0
                || (GetAsyncKeyState(i32::from(VK_RBUTTON.0)) as u16 & 0x8000) != 0
                || (GetAsyncKeyState(i32::from(VK_MBUTTON.0)) as u16 & 0x8000) != 0
                || (GetAsyncKeyState(i32::from(VK_XBUTTON1.0)) as u16 & 0x8000) != 0
                || (GetAsyncKeyState(i32::from(VK_XBUTTON2.0)) as u16 & 0x8000) != 0
        };
        if button_held {
            let mut st = crate::runtime::lock(&DETECTOR);
            st.accum_dx = 0;
            st.accum_dy = 0;
            st.reversals = 0;
            st.travel_px = 0;
            st.shake_start = None;
            st.last_reversal_at = None;
            return;
        }
        let now = Instant::now();
        let mut fire = false;
        {
            let mut st = crate::runtime::lock(&DETECTOR);
            if st
                .last_reversal_at
                .is_some_and(|t| now.duration_since(t).as_millis() > 280)
            {
                st.accum_dx = 0;
                st.accum_dy = 0;
                st.reversals = 0;
                st.travel_px = 0;
                st.shake_start = None;
            }
            // Accumulate deltas so 1000Hz mice with 1-5 count packets still trigger reliably.
            // Encode axis + sign (+1/-1 for X, +2/-2 for Y) so smooth diagonal sweeps
            // never register bogus reversals.
            st.accum_dx = st.accum_dx.saturating_add(dx);
            st.accum_dy = st.accum_dy.saturating_add(dy);
            let (dominant, axis_mag) = if st.accum_dx.abs() >= st.accum_dy.abs() {
                (st.accum_dx, 1)
            } else {
                (st.accum_dy, 2)
            };
            if dominant.abs() < 12 {
                return;
            }
            let dir = if dominant > 0 { axis_mag } else { -axis_mag };
            st.travel_px = st.travel_px.saturating_add(dominant.abs());
            st.accum_dx = 0;
            st.accum_dy = 0;
            if st.last_dir == -dir {
                if st.shake_start.is_none() {
                    st.shake_start = Some(now);
                }
                st.reversals += 1;
                st.last_reversal_at = Some(now);
                if st.reversals >= 4
                    && st.travel_px >= 160
                    && st
                        .shake_start
                        .is_some_and(|t| now.duration_since(t).as_millis() <= 450)
                {
                    fire = true;
                    st.reversals = 0;
                    st.travel_px = 0;
                    st.shake_start = None;
                    st.last_reversal_at = None;
                }
            }
            st.last_dir = dir;
        }
        if fire {
            trigger_spotlight(cfg, false);
        }
    }
}

/// Triggers the live spotlight from the Screen HUD preview button (ignores fullscreen skip).
pub fn show_preview() {
    let cfg = crate::cfg_map(Clone::clone);
    trigger_spotlight(&cfg, true);
}

/// Immediately hides the spotlight overlay, releases its DIB surface, and
/// resets detector state (guarding against stuck `ctrl_down` after lock/UAC).
pub fn hide() {
    {
        let mut det = crate::runtime::lock(&DETECTOR);
        *det = DetectorState::default();
    }
    let hwnd = overlay_hwnd();
    if hwnd.is_invalid() {
        return;
    }
    ACTIVE.store(false, Ordering::SeqCst);
    unsafe {
        let _ = KillTimer(Some(hwnd), TIMER_ANIM);
        let _ = ShowWindow(hwnd, SW_HIDE);
    }
    let mut guard = crate::runtime::lock(&OVERLAY);
    if let Some(st) = guard.as_mut() {
        st.phase = Phase::Hidden;
        st.free_surface();
    }
}

fn begin_fade_out() {
    let mut instant_hide = false;
    {
        let mut guard = crate::runtime::lock(&OVERLAY);
        if let Some(st) = guard.as_mut()
            && matches!(st.phase, Phase::FadeIn | Phase::Hold)
        {
            if st.animated {
                st.phase = Phase::FadeOut;
                st.phase_start = Instant::now();
            } else {
                instant_hide = true;
            }
        }
    }
    if instant_hide {
        hide();
    }
}

fn any_non_ctrl_key_down() -> bool {
    unsafe {
        for vk in 0x08..=0xFE {
            if vk == i32::from(VK_CONTROL.0) || vk == i32::from(VK_LCONTROL.0) || vk == 0xA3
            // VK_RCONTROL
            {
                continue;
            }
            if (GetAsyncKeyState(vk) as u16 & 0x8000) != 0 {
                return true;
            }
        }
    }
    false
}

fn trigger_spotlight(cfg: &AppConfig, is_preview: bool) {
    if !is_preview
        && cfg.hud.find_mouse.skip_fullscreen
        && crate::display::foreground_is_fullscreen()
    {
        return;
    }
    let hwnd = overlay_hwnd();
    if hwnd.is_invalid() {
        return;
    }
    let mut pt = POINT::default();
    if unsafe { GetCursorPos(&mut pt) }.is_err() {
        return;
    }
    let hmon = unsafe { MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST) };
    let mut dpi_x = 0u32;
    let mut dpi_y = 0u32;
    let dpi = if unsafe { GetDpiForMonitor(hmon, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y) }
        .is_ok()
        && dpi_x >= 96
    {
        dpi_x as f32
    } else {
        unsafe { GetDpiForWindow(hwnd) }.max(96) as f32
    };
    let scale = dpi / 96.0;
    let base_radius = match cfg.hud.find_mouse.size.as_str() {
        "sm" => 84.0,
        "lg" => 156.0,
        _ => 116.0,
    };

    // Cover the entire virtual desktop so multi-monitor setups dim uniformly.
    let vx = unsafe { GetSystemMetrics(SM_XVIRTUALSCREEN) };
    let vy = unsafe { GetSystemMetrics(SM_YVIRTUALSCREEN) };
    let vw = unsafe { GetSystemMetrics(SM_CXVIRTUALSCREEN) };
    let vh = unsafe { GetSystemMetrics(SM_CYVIRTUALSCREEN) };
    let mon_rect = if vw > 0 && vh > 0 {
        RECT {
            left: vx,
            top: vy,
            right: vx + vw,
            bottom: vy + vh,
        }
    } else {
        let mut mi = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if unsafe { !GetMonitorInfoW(hmon, &mut mi).as_bool() } {
            return;
        }
        mi.rcMonitor
    };

    let now = Instant::now();
    let dark_mode = crate::theme::is_dark();
    let animated = crate::popups::client_area_animations();
    let hc_ring_rgb = crate::theme::contrast::palette().map(|hc| {
        let c = hc.accent;
        (
            (c & 0xFF) as u8,
            ((c >> 8) & 0xFF) as u8,
            ((c >> 16) & 0xFF) as u8,
        )
    });
    {
        let mut guard = crate::runtime::lock(&OVERLAY);
        let st = guard.get_or_insert_with(OverlayState::default);
        st.mon_rect = mon_rect;
        st.base_radius = base_radius;
        st.radius_px = base_radius * scale;
        st.dark_mode = dark_mode;
        st.animated = animated;
        st.hc_ring_rgb = hc_ring_rgb;
        st.phase = if animated { Phase::FadeIn } else { Phase::Hold };
        st.phase_start = now;
        st.shown_at = now;
        st.alpha_cur = if animated { 0.0 } else { 1.0 };
        st.radius_cur = if animated {
            st.radius_px * 3.4
        } else {
            st.radius_px
        };
        st.last_drawn_pt = None;
        st.last_dirty = None;
        st.last_scrim_px = 0;
    }
    ACTIVE.store(true, Ordering::SeqCst);
    paint_frame(hwnd);
    unsafe {
        // Re-promote above all existing topmost/pinned windows and taskbar.
        // SWP_NOMOVE | SWP_NOSIZE prevents invalidating UpdateLayeredWindow's surface (no horizontal flash).
        let _ = SetWindowPos(
            hwnd,
            Some(HWND_TOPMOST),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
        );
        let _ = SetTimer(Some(hwnd), TIMER_ANIM, FRAME_MS, None);
    }
}

fn paint_frame(hwnd: HWND) {
    let mut pt = POINT::default();
    let _ = unsafe { GetCursorPos(&mut pt) };

    let mut finish_hide = false;
    {
        let mut guard = crate::runtime::lock(&OVERLAY);
        let Some(st) = guard.as_mut() else {
            return;
        };
        let now = Instant::now();

        // Dynamically adapt spotlight radius to whichever monitor's DPI the cursor is on.
        if st.last_drawn_pt != Some((pt.x, pt.y)) {
            let hmon = unsafe { MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST) };
            let mut dpi_x = 0u32;
            let mut dpi_y = 0u32;
            if unsafe { GetDpiForMonitor(hmon, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y) }.is_ok()
                && dpi_x >= 96
            {
                st.radius_px = st.base_radius * (dpi_x as f32 / 96.0);
            }
        }

        // Dismiss on mouse click, Escape, or any non-Ctrl keypress after a brief 220ms grace period.
        if matches!(st.phase, Phase::FadeIn | Phase::Hold)
            && now.duration_since(st.shown_at).as_millis() > 220
        {
            let dismissed = unsafe {
                (GetAsyncKeyState(i32::from(VK_LBUTTON.0)) as u16 & 0x8000) != 0
                    || (GetAsyncKeyState(i32::from(VK_RBUTTON.0)) as u16 & 0x8000) != 0
                    || (GetAsyncKeyState(i32::from(VK_MBUTTON.0)) as u16 & 0x8000) != 0
                    || (GetAsyncKeyState(i32::from(VK_ESCAPE.0)) as u16 & 0x8000) != 0
            } || any_non_ctrl_key_down();
            if dismissed {
                if st.animated {
                    st.phase = Phase::FadeOut;
                    st.phase_start = now;
                } else {
                    finish_hide = true;
                }
            }
        }

        let elapsed = now.duration_since(st.phase_start).as_secs_f32() * 1000.0;
        let (alpha, cur_r) = if finish_hide {
            (0.0, st.radius_cur)
        } else {
            match st.phase {
                Phase::Hidden => return,
                Phase::FadeIn => {
                    let t = (elapsed / FADE_IN_MS).clamp(0.0, 1.0);
                    if t >= 1.0 {
                        st.phase = Phase::Hold;
                        st.phase_start = now;
                    }
                    // PowerToys-inspired zoom-in: spotlight shrinks smoothly from 3.4× to 1.0×
                    // with quintic ease-out while scrim fades in smoothly.
                    let ease = 1.0 - (1.0 - t).powi(4);
                    let a = 1.0 - (1.0 - t).powi(2);
                    let r = st.radius_px * (3.4 - 2.4 * ease);
                    (a, r)
                }
                Phase::Hold => {
                    if elapsed >= HOLD_MS {
                        if st.animated {
                            st.phase = Phase::FadeOut;
                            st.phase_start = now;
                        } else {
                            finish_hide = true;
                        }
                    }
                    (1.0, st.radius_px)
                }
                Phase::FadeOut => {
                    if !st.animated {
                        finish_hide = true;
                        (0.0, st.radius_cur)
                    } else {
                        let t = (elapsed / FADE_OUT_MS).clamp(0.0, 1.0);
                        if t >= 1.0 {
                            finish_hide = true;
                            (0.0, st.radius_cur)
                        } else {
                            let ease = t * t;
                            let a = st.alpha_cur * (1.0 - ease);
                            let r = st.radius_cur * (1.0 + 0.35 * ease);
                            (a, r)
                        }
                    }
                }
            }
        };
        if !matches!(st.phase, Phase::FadeOut) {
            st.alpha_cur = alpha;
            st.radius_cur = cur_r;
        }

        if !finish_hide {
            let w = st.mon_rect.right - st.mon_rect.left;
            let h = st.mon_rect.bottom - st.mon_rect.top;
            if !st.ensure_surface(w, h) {
                return;
            }
            // Skip redundant redraws when holding steady and cursor hasn't moved.
            if st.phase == Phase::Hold && st.last_drawn_pt == Some((pt.x, pt.y)) {
                return;
            }

            // Center directly on the cursor hotspot pixel center (matching PowerToys
            // Find My Mouse) so arrow tips, I-beams, crosshairs, and custom cursors align.
            let dpi_scale = (st.radius_px / st.base_radius.max(1.0)).clamp(1.0, 3.0);
            let cx = (pt.x - st.mon_rect.left) as f32 + 0.5;
            let cy = (pt.y - st.mon_rect.top) as f32 + 0.5;
            let r = cur_r;
            let pixels = unsafe {
                std::slice::from_raw_parts_mut(st.bits as *mut u32, (w as usize) * (h as usize))
            };

            // Neutral charcoal scrim (50% max opacity) works cleanly on both light & dark desktops.
            let scrim_f = 0.50 * alpha;
            let scrim_a = (scrim_f * 255.0).round().clamp(0.0, 255.0) as u32;
            let scrim_px = scrim_a << 24;

            // Subtle flashlight interior illumination (stronger in dark mode so dark IDEs/terminals
            // visibly light up around the cursor, like PowerToys Find My Mouse).
            let inner_veil_f = if st.dark_mode {
                0.14 * alpha
            } else {
                0.05 * alpha
            };
            let inner_v = (inner_veil_f * 255.0).round().clamp(0.0, 255.0) as u32;
            let inner_px = (inner_v << 24) | (inner_v << 16) | (inner_v << 8) | inner_v;

            // Dirty-rect optimization: when scrim opacity hasn't changed (Hold phase),
            // only clear the previous spotlight box instead of rewriting the entire virtual screen!
            if st.last_scrim_px == scrim_px
                && let Some((px0, py0, px1, py1)) = st.last_dirty
            {
                let rx0 = px0.clamp(0, w - 1) as usize;
                let rx1 = px1.clamp(0, w - 1) as usize;
                let ry0 = py0.clamp(0, h - 1);
                let ry1 = py1.clamp(0, h - 1);
                for y in ry0..=ry1 {
                    let row = (y as usize) * (w as usize);
                    pixels[row + rx0..=row + rx1].fill(scrim_px);
                }
            } else {
                pixels.fill(scrim_px);
                st.last_scrim_px = scrim_px;
            }

            // Pure PowerToys-grade optical spotlight: crisp 4px C² anti-aliased edge
            // (zero jaggedness, zero thick foggy ring or halo) separating the 50% charcoal
            // scrim from the softly illuminated interior disc. In High Contrast mode, draw
            // a crisp 2px system-highlight ring along the aperture perimeter.
            let half_feather = 2.0 * dpi_scale;
            let hc_ring_half = if st.hc_ring_rgb.is_some() {
                1.0 * dpi_scale
            } else {
                0.0
            };
            let inner_r = (r - half_feather - hc_ring_half).max(8.0);
            let outer_r = r + half_feather + hc_ring_half;
            let inner_r2 = inner_r * inner_r;
            let outer_r2 = outer_r * outer_r;
            let inv_span = 1.0 / (2.0 * half_feather).max(1.0);

            let x0 = ((cx - outer_r).floor() as i32).max(0);
            let x1 = ((cx + outer_r).ceil() as i32).min(w - 1);
            let y0 = ((cy - outer_r).floor() as i32).max(0);
            let y1 = ((cy + outer_r).ceil() as i32).min(h - 1);
            st.last_dirty = Some((x0, y0, x1, y1));
            st.last_drawn_pt = Some((pt.x, pt.y));

            for y in y0..=y1 {
                let dy = (y as f32 + 0.5) - cy;
                let dy2 = dy * dy;
                let row_off = (y as usize) * (w as usize);
                for x in x0..=x1 {
                    let dx = (x as f32 + 0.5) - cx;
                    let dist2 = dx * dx + dy2;
                    if dist2 <= inner_r2 {
                        pixels[row_off + x as usize] = inner_px;
                        continue;
                    }
                    if dist2 >= outer_r2 {
                        continue;
                    }
                    let dist = dist2.sqrt();
                    if let Some((rr, rg, rb)) = st.hc_ring_rgb {
                        let ring_dist = (dist - r).abs();
                        let ring_cov =
                            (1.0 - ((ring_dist - hc_ring_half) / 1.0).clamp(0.0, 1.0)) * alpha;
                        if ring_cov > 0.01 {
                            let base_a = if dist < r { inner_veil_f } else { scrim_f };
                            let out_a = (ring_cov + base_a * (1.0 - ring_cov)).clamp(0.0, 1.0);
                            let r_pre = (f32::from(rr) * ring_cov).round().clamp(0.0, 255.0) as u32;
                            let g_pre = (f32::from(rg) * ring_cov).round().clamp(0.0, 255.0) as u32;
                            let b_pre = (f32::from(rb) * ring_cov).round().clamp(0.0, 255.0) as u32;
                            let a_u8 = (out_a * 255.0).round().clamp(0.0, 255.0) as u32;
                            pixels[row_off + x as usize] =
                                (a_u8 << 24) | (r_pre << 16) | (g_pre << 8) | b_pre;
                            continue;
                        }
                        pixels[row_off + x as usize] = if dist < r { inner_px } else { scrim_px };
                        continue;
                    }
                    let t = ((dist - (r - half_feather)) * inv_span).clamp(0.0, 1.0);
                    // C² quintic smootherstep for razor-clean vector-like anti-aliasing
                    let smooth = t * t * t * (t * (t * 6.0 - 15.0) + 10.0);
                    let a_bg = scrim_f * smooth;
                    let a_veil = inner_veil_f * (1.0 - smooth);

                    let out_a = (a_veil + a_bg * (1.0 - a_veil)).clamp(0.0, 1.0);
                    let w_pre = (255.0 * a_veil).round().clamp(0.0, 255.0) as u32;
                    let a_u8 = (out_a * 255.0).round().clamp(0.0, 255.0) as u32;
                    pixels[row_off + x as usize] =
                        (a_u8 << 24) | (w_pre << 16) | (w_pre << 8) | w_pre;
                }
            }

            let dst_pos = POINT {
                x: st.mon_rect.left,
                y: st.mon_rect.top,
            };
            let dst_size = SIZE { cx: w, cy: h };
            let src_pos = POINT { x: 0, y: 0 };
            let blend = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                BlendFlags: 0,
                SourceConstantAlpha: 255,
                AlphaFormat: AC_SRC_ALPHA as u8,
            };
            unsafe {
                let _ = UpdateLayeredWindow(
                    hwnd,
                    None,
                    Some(&dst_pos),
                    Some(&dst_size),
                    Some(HDC(st.dc as *mut _)),
                    Some(&src_pos),
                    COLORREF(0),
                    Some(&blend),
                    ULW_ALPHA,
                );
            }
        }
    }

    if finish_hide {
        hide();
    }
}

unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_TIMER && wparam.0 == TIMER_ANIM {
        paint_frame(hwnd);
        return LRESULT(0);
    }
    if msg == WM_DESTROY {
        ACTIVE.store(false, Ordering::SeqCst);
        unsafe {
            let _ = KillTimer(Some(hwnd), TIMER_ANIM);
        }
        if let Some(st) = crate::runtime::lock(&OVERLAY).as_mut() {
            st.phase = Phase::Hidden;
            st.free_surface();
        }
        return LRESULT(0);
    }
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}
