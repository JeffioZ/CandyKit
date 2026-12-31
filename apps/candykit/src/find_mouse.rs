//! PowerToys-inspired "Find My Mouse" spotlight overlay.
//!
//! Triggered by a clean double-tap of Left Ctrl (cancels if any other key is
//! pressed in between, preventing Ctrl+C/Ctrl+V misfires) and/or rapid mouse
//! shaking. Renders a VSync-locked (`DwmFlush`) cursor-tracking radial spotlight
//! via `UpdateLayeredWindowIndirect` dirty-rect updates and DWM hardware
//! `SourceConstantAlpha`, freeing its backing DIB immediately when hidden.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::time::{Duration, Instant};

use candykit_core::schema::{FindMouseTrigger, HudSize};
use candykit_platform::overlay::LayeredSurface;
use windows::Win32::Foundation::{HANDLE, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::DwmFlush;
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint,
};
use windows::Win32::System::Threading::{CreateEventW, INFINITE, SetEvent};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, GetDpiForWindow, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, VK_CONTROL, VK_ESCAPE, VK_LBUTTON, VK_LCONTROL, VK_MBUTTON, VK_RBUTTON,
};
use windows::Win32::UI::Input::{MOUSE_MOVE_ABSOLUTE, RAWINPUT, RIM_TYPEKEYBOARD, RIM_TYPEMOUSE};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, GetCursorPos, GetSystemMetrics,
    HWND_TOPMOST, MSG, MWMO_INPUTAVAILABLE, MsgWaitForMultipleObjectsEx, PM_REMOVE, PeekMessageW,
    QS_ALLINPUT, RI_KEY_BREAK, RI_KEY_E0, RI_KEY_E1, RI_MOUSE_BUTTON_4_DOWN, RI_MOUSE_BUTTON_4_UP,
    RI_MOUSE_BUTTON_5_DOWN, RI_MOUSE_BUTTON_5_UP, RI_MOUSE_HWHEEL, RI_MOUSE_LEFT_BUTTON_DOWN,
    RI_MOUSE_LEFT_BUTTON_UP, RI_MOUSE_MIDDLE_BUTTON_DOWN, RI_MOUSE_MIDDLE_BUTTON_UP,
    RI_MOUSE_RIGHT_BUTTON_DOWN, RI_MOUSE_RIGHT_BUTTON_UP, RI_MOUSE_WHEEL, RegisterClassW,
    SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, SW_HIDE,
    SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW, SetWindowPos, ShowWindow,
    TranslateMessage, WM_DESTROY, WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
    WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};
use windows::core::PCWSTR;

use crate::wide;

const FADE_IN_MS: f32 = 240.0;
const HOLD_MS: f32 = 2500.0;
const FADE_OUT_MS: f32 = 160.0;
const DOUBLE_TAP_WINDOW_MS: u128 = 380;
const DISMISS_GRACE_MS: u128 = 220;
const KEY_DISMISS_GRACE_MS: u128 = 160;
const DPI_SMOOTH_RATE: f32 = 24.0;
const SCRIM_ALPHA_F: f32 = 0.50;
const SCRIM_PX: u32 = 128u32 << 24; // round(0.50 * 255) = 128

const BTN_LEFT: u8 = 1 << 0;
const BTN_RIGHT: u8 = 1 << 1;
const BTN_MIDDLE: u8 = 1 << 2;
const BTN_X1: u8 = 1 << 3;
const BTN_X2: u8 = 1 << 4;

static WORKER_STARTED: AtomicBool = AtomicBool::new(false);
static WAKE_EVENT: AtomicIsize = AtomicIsize::new(0);
static ACTIVE: AtomicBool = AtomicBool::new(false);

/// Copyable slice of `AppConfig.hud.find_mouse` read on the `WM_INPUT` hot path
/// without cloning the full application configuration.
#[derive(Clone, Copy)]
pub struct FindMouseInputCfg {
    pub enabled: bool,
    pub trigger: FindMouseTrigger,
    pub size: HudSize,
    pub skip_fullscreen: bool,
}

#[derive(Default)]
struct DetectorState {
    ctrl_down: bool,
    ctrl_down_at: Option<Instant>,
    other_key_pressed: bool,
    first_tap_clean: bool,
    last_ctrl_up: Option<Instant>,
    // Track held mouse buttons from Raw Input flags (zero GetAsyncKeyState syscalls).
    buttons_held: u8,
    // Vector-based mouse shake tracking (handles 1000Hz mice & diagonal/circular shakes).
    accum_dx: i32,
    accum_dy: i32,
    has_last_dir: bool,
    last_nx: f32,
    last_ny: f32,
    reversals: u32,
    travel_px: f32,
    last_reversal_at: Option<Instant>,
    shake_start: Option<Instant>,
}

impl DetectorState {
    fn reset_shake(&mut self) {
        self.accum_dx = 0;
        self.accum_dy = 0;
        self.has_last_dir = false;
        self.last_nx = 0.0;
        self.last_ny = 0.0;
        self.reversals = 0;
        self.travel_px = 0.0;
        self.shake_start = None;
        self.last_reversal_at = None;
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Hidden,
    FadeIn,
    Hold,
    FadeOut,
}

/// Compact shared control state between the `HIDDEN` input thread and the
/// dedicated VSync overlay thread. Locks are held only for nanoseconds.
struct ControlState {
    phase: Phase,
    phase_start: Instant,
    shown_at: Instant,
    mon_rect: RECT,
    base_radius: f32,
    radius_target: f32,
    alpha_start: f32,
    alpha_cur: f32,
    radius_start: f32,
    radius_cur: f32,
    dark_mode: bool,
    animated: bool,
    hc_ring_rgb: Option<(u8, u8, u8)>,
    poll_dismiss: bool,
    hide_now: bool,
}

impl Default for ControlState {
    fn default() -> Self {
        let now = Instant::now();
        Self {
            phase: Phase::Hidden,
            phase_start: now,
            shown_at: now,
            mon_rect: RECT::default(),
            base_radius: 116.0,
            radius_target: 116.0,
            alpha_start: 0.0,
            alpha_cur: 0.0,
            radius_start: 116.0,
            radius_cur: 116.0,
            dark_mode: false,
            animated: true,
            hc_ring_rgb: None,
            poll_dismiss: false,
            hide_now: false,
        }
    }
}

/// Thread-local rendering resources owned exclusively by the VSync overlay thread.
#[derive(Default)]
struct RenderState {
    surface: Option<LayeredSurface>,
    surface_initialized: bool,
    window_visible: bool,
    last_mon_rect: RECT,
    last_dark_mode: bool,
    last_hc_ring_rgb: Option<(u8, u8, u8)>,
    last_drawn_pt: Option<(i32, i32)>,
    last_dirty: Option<(i32, i32, i32, i32)>,
    last_drawn_r: f32,
    last_alpha_u8: u8,
    smooth_radius: f32,
    last_frame_at: Option<Instant>,
}

impl RenderState {
    fn reset_and_free(&mut self, hwnd: HWND) {
        if self.window_visible {
            unsafe {
                let _ = ShowWindow(hwnd, SW_HIDE);
            }
            self.window_visible = false;
        }
        self.surface = None;
        self.surface_initialized = false;
        self.last_drawn_pt = None;
        self.last_dirty = None;
        self.last_drawn_r = 0.0;
        self.last_alpha_u8 = 0;
        self.last_frame_at = None;
    }

    fn ensure_surface(&mut self, w: i32, h: i32) -> bool {
        if self
            .surface
            .as_ref()
            .is_some_and(|s| s.width() == w && s.height() == h)
        {
            return true;
        }
        self.surface = LayeredSurface::new(w, h);
        self.surface_initialized = false;
        self.last_drawn_pt = None;
        self.last_dirty = None;
        self.last_drawn_r = 0.0;
        self.last_alpha_u8 = 0;
        self.surface.is_some()
    }
}

static DETECTOR: Mutex<DetectorState> = Mutex::new(DetectorState {
    ctrl_down: false,
    ctrl_down_at: None,
    other_key_pressed: false,
    first_tap_clean: false,
    last_ctrl_up: None,
    buttons_held: 0,
    accum_dx: 0,
    accum_dy: 0,
    has_last_dir: false,
    last_nx: 0.0,
    last_ny: 0.0,
    reversals: 0,
    travel_px: 0.0,
    last_reversal_at: None,
    shake_start: None,
});
static CONTROL: Mutex<Option<ControlState>> = Mutex::new(None);

fn wake_worker() {
    let raw = WAKE_EVENT.load(Ordering::Acquire);
    if raw != 0 {
        unsafe {
            let _ = SetEvent(HANDLE(raw as *mut _));
        }
    }
}

/// Starts the dedicated VSync overlay thread and creates its hidden layered window once.
pub fn create() {
    if WORKER_STARTED
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return;
    }
    let event = unsafe { CreateEventW(None, false, false, None) };
    let Ok(event) = event else {
        WORKER_STARTED.store(false, Ordering::SeqCst);
        return;
    };
    let ev_raw = event.0 as isize;
    if std::thread::Builder::new()
        .name("find-mouse-overlay".into())
        .spawn(move || overlay_thread_main(HANDLE(ev_raw as *mut _)))
        .is_err()
    {
        let _ = unsafe { windows::Win32::Foundation::CloseHandle(event) };
        WORKER_STARTED.store(false, Ordering::SeqCst);
    }
}

fn create_overlay_hwnd() -> Option<HWND> {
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
        CreateWindowExW(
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
        )
        .ok()
    }
}

fn pump_messages() {
    let mut msg = MSG::default();
    unsafe {
        while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

fn wait_vsync() {
    let t0 = Instant::now();
    let ok = unsafe { DwmFlush().is_ok() };
    // Guard against DWM disabled / RDP / headless environments where DwmFlush fails
    // or returns instantaneously, preventing a busy-spin loop.
    if !ok || t0.elapsed() < Duration::from_millis(1) {
        std::thread::sleep(Duration::from_millis(8));
    }
}

fn overlay_thread_main(wake_event: HANDLE) {
    let Some(hwnd) = create_overlay_hwnd() else {
        // WAKE_EVENT was never published, so no concurrent wake_worker() can hold this handle.
        let _ = unsafe { windows::Win32::Foundation::CloseHandle(wake_event) };
        WORKER_STARTED.store(false, Ordering::SeqCst);
        return;
    };
    // Publish WAKE_EVENT only once the overlay loop is guaranteed to live for the process.
    WAKE_EVENT.store(wake_event.0 as isize, Ordering::Release);
    let mut rstate = RenderState::default();
    let handles = [wake_event];

    loop {
        pump_messages();
        let active = {
            let mut guard = crate::runtime::lock(&CONTROL);
            if let Some(st) = guard.as_mut() {
                if st.hide_now {
                    st.hide_now = false;
                    st.phase = Phase::Hidden;
                    st.alpha_cur = 0.0;
                    ACTIVE.store(false, Ordering::SeqCst);
                    false
                } else {
                    st.phase != Phase::Hidden
                }
            } else {
                false
            }
        };

        if !active {
            rstate.reset_and_free(hwnd);
            unsafe {
                let _ = MsgWaitForMultipleObjectsEx(
                    Some(&handles),
                    INFINITE,
                    QS_ALLINPUT,
                    MWMO_INPUTAVAILABLE,
                );
            }
            continue;
        }

        let keep_running = render_frame(hwnd, &mut rstate);
        if !keep_running {
            rstate.reset_and_free(hwnd);
            continue;
        }
        wait_vsync();
    }
}

/// Processes Raw Input from `key_hud::handle_raw_input` on the hidden window thread.
pub fn on_raw_input(raw: &RAWINPUT, cfg: FindMouseInputCfg) {
    if !cfg.enabled {
        return;
    }
    let header_type = raw.header.dwType;
    let trigger = cfg.trigger.as_str();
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

        // Escape dismisses immediately; other non-Ctrl keydowns dismiss after a brief grace window.
        if !is_up && !is_left_ctrl && ACTIVE.load(Ordering::Acquire) {
            let allow = vk == VK_ESCAPE.0
                || crate::runtime::lock(&CONTROL)
                    .as_ref()
                    .is_some_and(|o| o.shown_at.elapsed().as_millis() >= KEY_DISMISS_GRACE_MS);
            if allow {
                begin_fade_out();
            }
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
        let any_button_event = btn_flags != 0;

        if any_button_event {
            let mut st = crate::runtime::lock(&DETECTOR);
            if (btn_flags & RI_MOUSE_LEFT_BUTTON_DOWN) != 0 {
                st.buttons_held |= BTN_LEFT;
            }
            if (btn_flags & RI_MOUSE_LEFT_BUTTON_UP) != 0 {
                st.buttons_held &= !BTN_LEFT;
            }
            if (btn_flags & RI_MOUSE_RIGHT_BUTTON_DOWN) != 0 {
                st.buttons_held |= BTN_RIGHT;
            }
            if (btn_flags & RI_MOUSE_RIGHT_BUTTON_UP) != 0 {
                st.buttons_held &= !BTN_RIGHT;
            }
            if (btn_flags & RI_MOUSE_MIDDLE_BUTTON_DOWN) != 0 {
                st.buttons_held |= BTN_MIDDLE;
            }
            if (btn_flags & RI_MOUSE_MIDDLE_BUTTON_UP) != 0 {
                st.buttons_held &= !BTN_MIDDLE;
            }
            if (btn_flags & RI_MOUSE_BUTTON_4_DOWN) != 0 {
                st.buttons_held |= BTN_X1;
            }
            if (btn_flags & RI_MOUSE_BUTTON_4_UP) != 0 {
                st.buttons_held &= !BTN_X1;
            }
            if (btn_flags & RI_MOUSE_BUTTON_5_DOWN) != 0 {
                st.buttons_held |= BTN_X2;
            }
            if (btn_flags & RI_MOUSE_BUTTON_5_UP) != 0 {
                st.buttons_held &= !BTN_X2;
            }
            if click_or_wheel {
                // Cancel any in-progress Ctrl double-tap (prevents Ctrl+Click / Ctrl+Wheel misfires).
                st.other_key_pressed = true;
                st.first_tap_clean = false;
                st.last_ctrl_up = None;
                st.reset_shake();
            }
        }

        if click_or_wheel {
            if ACTIVE.load(Ordering::Acquire) {
                let past_grace = crate::runtime::lock(&CONTROL)
                    .as_ref()
                    .is_some_and(|o| o.shown_at.elapsed().as_millis() > DISMISS_GRACE_MS);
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
        let now = Instant::now();
        let mut fire = false;
        {
            let mut st = crate::runtime::lock(&DETECTOR);
            // Suppress shake detection while dragging or holding any mouse button.
            if st.buttons_held != 0 {
                st.reset_shake();
                return;
            }
            if st
                .last_reversal_at
                .is_some_and(|t| now.duration_since(t).as_millis() > 280)
            {
                st.reset_shake();
            }
            // Accumulate deltas so 1000Hz mice with 1-5 count packets trigger reliably,
            // and use 2D unit-vector dot products so horizontal, vertical, diagonal, and
            // tight circular shakes all register naturally.
            st.accum_dx = st.accum_dx.saturating_add(dx);
            st.accum_dy = st.accum_dy.saturating_add(dy);
            let dist_sq = i64::from(st.accum_dx) * i64::from(st.accum_dx)
                + i64::from(st.accum_dy) * i64::from(st.accum_dy);
            if dist_sq < 256 {
                return;
            }
            let dist = (dist_sq as f32).sqrt();
            let nx = st.accum_dx as f32 / dist;
            let ny = st.accum_dy as f32 / dist;
            st.travel_px += dist;
            st.accum_dx = 0;
            st.accum_dy = 0;

            if st.has_last_dir {
                let dot = nx * st.last_nx + ny * st.last_ny;
                if dot < -0.45 {
                    if st.shake_start.is_none() {
                        st.shake_start = Some(now);
                    }
                    st.reversals += 1;
                    st.last_reversal_at = Some(now);
                    if st.reversals >= 4
                        && st.travel_px >= 160.0
                        && st
                            .shake_start
                            .is_some_and(|t| now.duration_since(t).as_millis() <= 480)
                    {
                        fire = true;
                        st.reset_shake();
                    } else {
                        st.last_nx = nx;
                        st.last_ny = ny;
                    }
                } else {
                    st.last_nx = nx;
                    st.last_ny = ny;
                }
            } else {
                st.has_last_dir = true;
                st.last_nx = nx;
                st.last_ny = ny;
            }
        }
        if fire {
            trigger_spotlight(cfg, false);
        }
    }
}

/// Triggers the live spotlight from the Screen HUD preview button (ignores fullscreen skip).
pub fn show_preview() {
    let cfg = crate::cfg_map(|c| FindMouseInputCfg {
        enabled: c.hud.find_mouse.enabled,
        trigger: c.hud.find_mouse.trigger,
        size: c.hud.find_mouse.size,
        skip_fullscreen: c.hud.find_mouse.skip_fullscreen,
    });
    trigger_spotlight(cfg, true);
}

/// Immediately hides the spotlight overlay, releases its DIB surface, and
/// resets detector state (guarding against stuck `ctrl_down` / buttons after lock/UAC).
pub fn hide() {
    {
        let mut det = crate::runtime::lock(&DETECTOR);
        *det = DetectorState::default();
    }
    ACTIVE.store(false, Ordering::SeqCst);
    {
        let mut guard = crate::runtime::lock(&CONTROL);
        if let Some(st) = guard.as_mut() {
            st.hide_now = true;
            st.phase = Phase::Hidden;
        }
    }
    wake_worker();
}

fn begin_fade_out() {
    let mut changed = false;
    {
        let mut guard = crate::runtime::lock(&CONTROL);
        if let Some(st) = guard.as_mut()
            && matches!(st.phase, Phase::FadeIn | Phase::Hold)
        {
            if st.animated {
                st.phase = Phase::FadeOut;
                st.phase_start = Instant::now();
                st.alpha_start = st.alpha_cur.clamp(0.0, 1.0);
                st.radius_start = st.radius_cur.max(8.0);
            } else {
                st.hide_now = true;
                st.phase = Phase::Hidden;
                ACTIVE.store(false, Ordering::SeqCst);
            }
            changed = true;
        }
    }
    if changed {
        wake_worker();
    }
}

fn query_monitor_dpi(pt: POINT, fallback_hwnd: HWND) -> f32 {
    let hmon = unsafe { MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST) };
    let mut dpi_x = 0u32;
    let mut dpi_y = 0u32;
    if unsafe { GetDpiForMonitor(hmon, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y) }.is_ok()
        && dpi_x >= 96
    {
        dpi_x as f32
    } else if !fallback_hwnd.is_invalid() {
        unsafe { GetDpiForWindow(fallback_hwnd) }.max(96) as f32
    } else {
        96.0
    }
}

fn trigger_spotlight(cfg: FindMouseInputCfg, is_preview: bool) {
    if !is_preview && cfg.skip_fullscreen && crate::display::foreground_is_fullscreen() {
        return;
    }
    create();
    let mut pt = POINT::default();
    if unsafe { GetCursorPos(&mut pt) }.is_err() {
        return;
    }
    let dpi = query_monitor_dpi(pt, HWND::default());
    let scale = dpi / 96.0;
    let base_radius = match cfg.size.as_str() {
        "sm" => 84.0,
        "lg" => 156.0,
        _ => 116.0,
    };
    let target_r = base_radius * scale;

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
        let hmon = unsafe { MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST) };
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
        let mut guard = crate::runtime::lock(&CONTROL);
        let st = guard.get_or_insert_with(ControlState::default);
        let was_phase = st.phase;
        let prev_alpha = st.alpha_cur;
        let prev_radius = st.radius_cur;

        st.hide_now = false;
        st.mon_rect = mon_rect;
        st.base_radius = base_radius;
        st.radius_target = target_r;
        st.dark_mode = dark_mode;
        st.animated = animated;
        st.hc_ring_rgb = hc_ring_rgb;
        // When previewing while Find My Mouse is disabled, Raw Input may not be registered;
        // enable a lightweight 4-key fallback poll so click/Esc still dismisses preview early.
        st.poll_dismiss = is_preview && !cfg.enabled;
        st.shown_at = now;

        if !animated {
            st.phase = Phase::Hold;
            st.phase_start = now;
            st.alpha_start = 1.0;
            st.alpha_cur = 1.0;
            st.radius_start = target_r;
            st.radius_cur = target_r;
        } else if was_phase == Phase::Hold {
            // Smoothly extend Hold without flashing or replaying the zoom-in entrance.
            st.phase_start = now;
            st.alpha_cur = 1.0;
        } else if matches!(was_phase, Phase::FadeOut | Phase::FadeIn) && prev_alpha > 0.02 {
            // Seamlessly reverse from current alpha/radius without dipping to 0.
            st.phase = Phase::FadeIn;
            st.phase_start = now;
            st.alpha_start = prev_alpha.clamp(0.0, 1.0);
            st.radius_start = prev_radius.max(target_r);
        } else {
            st.phase = Phase::FadeIn;
            st.phase_start = now;
            st.alpha_start = 0.0;
            st.alpha_cur = 0.0;
            st.radius_start = target_r * 3.4;
            st.radius_cur = st.radius_start;
        }
    }
    ACTIVE.store(true, Ordering::SeqCst);
    wake_worker();
}

#[derive(Clone, Copy)]
struct FrameParams {
    mon_rect: RECT,
    dark_mode: bool,
    hc_ring_rgb: Option<(u8, u8, u8)>,
    alpha: f32,
    cur_r: f32,
    phase: Phase,
    dpi_scale: f32,
}

fn render_frame(hwnd: HWND, rstate: &mut RenderState) -> bool {
    let mut pt = POINT::default();
    let _ = unsafe { GetCursorPos(&mut pt) };
    let now = Instant::now();
    let dt = rstate.last_frame_at.map_or(1.0 / 60.0, |prev| {
        now.duration_since(prev).as_secs_f32().clamp(0.001, 0.05)
    });
    rstate.last_frame_at = Some(now);

    // Step 1: Advance animation state under a short lock and extract a Copy snapshot.
    let params = {
        let mut guard = crate::runtime::lock(&CONTROL);
        let Some(st) = guard.as_mut() else {
            return false;
        };
        if st.hide_now || st.phase == Phase::Hidden {
            st.hide_now = false;
            st.phase = Phase::Hidden;
            ACTIVE.store(false, Ordering::SeqCst);
            return false;
        }

        // Lightweight dismiss fallback only when previewing while Raw Input is inactive.
        if st.poll_dismiss && matches!(st.phase, Phase::FadeIn | Phase::Hold) {
            let esc_down =
                unsafe { (GetAsyncKeyState(i32::from(VK_ESCAPE.0)) as u16 & 0x8000) != 0 };
            let click_down = now.duration_since(st.shown_at).as_millis() > DISMISS_GRACE_MS
                && unsafe {
                    (GetAsyncKeyState(i32::from(VK_LBUTTON.0)) as u16 & 0x8000) != 0
                        || (GetAsyncKeyState(i32::from(VK_RBUTTON.0)) as u16 & 0x8000) != 0
                        || (GetAsyncKeyState(i32::from(VK_MBUTTON.0)) as u16 & 0x8000) != 0
                };
            if esc_down || click_down {
                if st.animated {
                    st.phase = Phase::FadeOut;
                    st.phase_start = now;
                    st.alpha_start = st.alpha_cur.clamp(0.0, 1.0);
                    st.radius_start = st.radius_cur.max(8.0);
                } else {
                    st.phase = Phase::Hidden;
                    ACTIVE.store(false, Ordering::SeqCst);
                    return false;
                }
            }
        }

        // Adapt target radius to whichever monitor's DPI the cursor is currently on.
        if rstate.last_drawn_pt != Some((pt.x, pt.y)) || !rstate.surface_initialized {
            let dpi = query_monitor_dpi(pt, hwnd);
            st.radius_target = st.base_radius * (dpi / 96.0);
        }
        if !rstate.surface_initialized || rstate.smooth_radius <= 1.0 {
            rstate.smooth_radius = st.radius_target;
        } else if (rstate.smooth_radius - st.radius_target).abs() > 0.2 {
            // Smoothly damp cross-monitor DPI changes instead of snapping abruptly.
            let k = 1.0 - (-dt * DPI_SMOOTH_RATE).exp();
            rstate.smooth_radius += (st.radius_target - rstate.smooth_radius) * k;
        } else {
            rstate.smooth_radius = st.radius_target;
        }

        let elapsed = now.duration_since(st.phase_start).as_secs_f32() * 1000.0;
        let (alpha, cur_r, finished) = match st.phase {
            Phase::Hidden => return false,
            Phase::FadeIn => {
                // Start slightly above 0 on the very first frame so we never waste a full
                // frame presenting an invisible surface.
                let t = (elapsed / FADE_IN_MS).clamp(0.04, 1.0);
                if elapsed >= FADE_IN_MS {
                    st.phase = Phase::Hold;
                    st.phase_start = now;
                }
                let ease_r = 1.0 - (1.0 - t).powi(4);
                let ease_a = 1.0 - (1.0 - t).powi(2);
                let a = st.alpha_start + (1.0 - st.alpha_start) * ease_a;
                let r = st.radius_start + (rstate.smooth_radius - st.radius_start) * ease_r;
                (a, r, false)
            }
            Phase::Hold => {
                if elapsed >= HOLD_MS {
                    if st.animated {
                        st.phase = Phase::FadeOut;
                        st.phase_start = now;
                        st.alpha_start = 1.0;
                        st.radius_start = rstate.smooth_radius;
                        (1.0, rstate.smooth_radius, false)
                    } else {
                        st.phase = Phase::Hidden;
                        ACTIVE.store(false, Ordering::SeqCst);
                        (0.0, rstate.smooth_radius, true)
                    }
                } else {
                    (1.0, rstate.smooth_radius, false)
                }
            }
            Phase::FadeOut => {
                if !st.animated || elapsed >= FADE_OUT_MS {
                    st.phase = Phase::Hidden;
                    ACTIVE.store(false, Ordering::SeqCst);
                    (0.0, st.radius_cur, true)
                } else {
                    let t = (elapsed / FADE_OUT_MS).clamp(0.0, 1.0);
                    // Decelerate ease-out: fast, responsive dismissal that settles gently.
                    let ease = 1.0 - (1.0 - t).powi(3);
                    let a = st.alpha_start * (1.0 - ease);
                    let r = st.radius_start * (1.0 + 0.35 * ease);
                    (a, r, false)
                }
            }
        };

        if finished {
            st.alpha_cur = 0.0;
            return false;
        }
        st.alpha_cur = alpha;
        st.radius_cur = cur_r;

        FrameParams {
            mon_rect: st.mon_rect,
            dark_mode: st.dark_mode,
            hc_ring_rgb: st.hc_ring_rgb,
            alpha,
            cur_r,
            phase: st.phase,
            dpi_scale: (rstate.smooth_radius / st.base_radius.max(1.0)).clamp(1.0, 3.0),
        }
    };

    // Step 2: Ensure surface and skip redundant work when completely steady.
    let w = params.mon_rect.right - params.mon_rect.left;
    let h = params.mon_rect.bottom - params.mon_rect.top;
    if !rstate.ensure_surface(w, h) {
        return false;
    }

    let alpha_u8 = (params.alpha * 255.0).round().clamp(0.0, 255.0) as u8;
    let style_changed = rstate.last_mon_rect != params.mon_rect
        || rstate.last_dark_mode != params.dark_mode
        || rstate.last_hc_ring_rgb != params.hc_ring_rgb;
    if style_changed {
        rstate.surface_initialized = false;
        rstate.last_mon_rect = params.mon_rect;
        rstate.last_dark_mode = params.dark_mode;
        rstate.last_hc_ring_rgb = params.hc_ring_rgb;
    }

    let geom_changed = !rstate.surface_initialized
        || rstate.last_drawn_pt != Some((pt.x, pt.y))
        || (params.cur_r - rstate.last_drawn_r).abs() >= 0.15;

    if params.phase == Phase::Hold && !geom_changed && alpha_u8 == rstate.last_alpha_u8 {
        return true;
    }

    // Step 3: Rasterize only the local spotlight region at full opacity (alpha = 1.0);
    // DWM hardware SourceConstantAlpha handles global fade-in/fade-out with zero full-screen fill.
    let prev_dirty = rstate.last_dirty;
    let mut dirty_union: Option<RECT> = None;

    if geom_changed {
        let cx = (pt.x - params.mon_rect.left) as f32 + 0.5;
        let cy = (pt.y - params.mon_rect.top) as f32 + 0.5;
        let Some(surface) = rstate.surface.as_mut() else {
            return false;
        };
        let pixels = surface.pixels_mut();

        if !rstate.surface_initialized {
            pixels.fill(SCRIM_PX);
        } else if let Some((px0, py0, px1, py1)) = prev_dirty {
            let rx0 = px0.clamp(0, w - 1) as usize;
            let rx1 = px1.clamp(0, w - 1) as usize;
            let ry0 = py0.clamp(0, h - 1);
            let ry1 = py1.clamp(0, h - 1);
            for y in ry0..=ry1 {
                let row = (y as usize) * (w as usize);
                pixels[row + rx0..=row + rx1].fill(SCRIM_PX);
            }
        }

        let curr_dirty = draw_spotlight_scanlines(
            pixels,
            w,
            h,
            cx,
            cy,
            params.cur_r,
            params.dpi_scale,
            params.dark_mode,
            params.hc_ring_rgb,
        );

        rstate.last_dirty = curr_dirty;
        rstate.last_drawn_pt = Some((pt.x, pt.y));
        rstate.last_drawn_r = params.cur_r;

        if rstate.surface_initialized {
            dirty_union = merge_dirty_rects(prev_dirty, curr_dirty);
        }
    } else if rstate.surface_initialized {
        // Only SourceConstantAlpha changed; pass a minimal 1x1 dirty rect so DWM updates blend.
        dirty_union = Some(RECT {
            left: 0,
            top: 0,
            right: 1,
            bottom: 1,
        });
    }

    // Step 4: Present via UpdateLayeredWindowIndirect (full surface once, dirty-rect thereafter).
    let present_dirty = if rstate.surface_initialized {
        dirty_union
    } else {
        None
    };
    if let Some(surface) = rstate.surface.as_ref() {
        let _ = surface.present_dirty(
            hwnd,
            params.mon_rect.left,
            params.mon_rect.top,
            alpha_u8,
            present_dirty,
        );
    }
    rstate.surface_initialized = true;
    rstate.last_alpha_u8 = alpha_u8;

    if !rstate.window_visible {
        unsafe {
            // Re-promote above all existing topmost/pinned windows and taskbar.
            // SWP_NOMOVE | SWP_NOSIZE prevents invalidating UpdateLayeredWindow's surface.
            let _ = SetWindowPos(
                hwnd,
                Some(HWND_TOPMOST),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
        }
        rstate.window_visible = true;
    }

    true
}

fn merge_dirty_rects(
    a: Option<(i32, i32, i32, i32)>,
    b: Option<(i32, i32, i32, i32)>,
) -> Option<RECT> {
    let (x0, y0, x1, y1) = match (a, b) {
        (Some((ax0, ay0, ax1, ay1)), Some((bx0, by0, bx1, by1))) => {
            (ax0.min(bx0), ay0.min(by0), ax1.max(bx1), ay1.max(by1))
        }
        (Some(r), None) | (None, Some(r)) => r,
        (None, None) => return None,
    };
    Some(RECT {
        left: x0,
        top: y0,
        right: x1 + 1,
        bottom: y1 + 1,
    })
}

/// Scanline-analytic spotlight rasterizer at full opacity (`alpha = 1.0`).
///
/// Fills the interior disc with contiguous `slice::fill` spans and evaluates
/// per-pixel `sqrt` + C² smootherstep anti-aliasing only on the narrow `4..8px`
/// perimeter arcs, cutting CPU pixel work by >99% at large radii.
#[allow(clippy::too_many_arguments)]
fn draw_spotlight_scanlines(
    pixels: &mut [u32],
    w: i32,
    h: i32,
    cx: f32,
    cy: f32,
    r: f32,
    dpi_scale: f32,
    dark_mode: bool,
    hc_ring_rgb: Option<(u8, u8, u8)>,
) -> Option<(i32, i32, i32, i32)> {
    let inner_veil_f = if dark_mode { 0.14_f32 } else { 0.05_f32 };
    let inner_v = (inner_veil_f * 255.0).round() as u32;
    let inner_px = (inner_v << 24) | (inner_v << 16) | (inner_v << 8) | inner_v;

    let half_feather = 2.0 * dpi_scale;
    let (inner_r, outer_r) = if hc_ring_rgb.is_some() {
        let ring_half = 1.0 * dpi_scale;
        let aa_pad = 1.25;
        ((r - ring_half - aa_pad).max(0.0), r + ring_half + aa_pad)
    } else {
        ((r - half_feather).max(0.0), r + half_feather)
    };

    let x0 = ((cx - outer_r).floor() as i32).max(0);
    let x1 = ((cx + outer_r).ceil() as i32).min(w - 1);
    let y0 = ((cy - outer_r).floor() as i32).max(0);
    let y1 = ((cy + outer_r).ceil() as i32).min(h - 1);
    if x0 > x1 || y0 > y1 {
        return None;
    }

    let inner_r2 = inner_r * inner_r;
    let outer_r2 = outer_r * outer_r;
    let inv_span = 1.0 / (2.0 * half_feather).max(1.0);
    let feather_start = r - half_feather;
    let hc_ring_half = 1.0 * dpi_scale;
    let stride = w as usize;

    for y in y0..=y1 {
        let dy = (y as f32 + 0.5) - cy;
        let dy2 = dy * dy;
        if dy2 >= outer_r2 {
            continue;
        }
        let outer_dx = (outer_r2 - dy2).sqrt();
        let ox0 = ((cx - outer_dx).floor() as i32).max(x0);
        let ox1 = ((cx + outer_dx).ceil() as i32).min(x1);
        if ox0 > ox1 {
            continue;
        }

        let row = &mut pixels[(y as usize) * stride..(y as usize + 1) * stride];

        if dy2 < inner_r2 {
            let inner_dx = (inner_r2 - dy2).sqrt();
            let ix0 = ((cx - inner_dx).ceil() as i32).max(ox0);
            let ix1 = ((cx + inner_dx).floor() as i32).min(ox1);
            if ix0 <= ix1 {
                row[ix0 as usize..=ix1 as usize].fill(inner_px);
                shade_arc_span(
                    row,
                    ox0..ix0,
                    cx,
                    dy2,
                    r,
                    inner_r2,
                    outer_r2,
                    feather_start,
                    inv_span,
                    hc_ring_half,
                    inner_veil_f,
                    inner_px,
                    hc_ring_rgb,
                );
                shade_arc_span(
                    row,
                    (ix1 + 1)..(ox1 + 1),
                    cx,
                    dy2,
                    r,
                    inner_r2,
                    outer_r2,
                    feather_start,
                    inv_span,
                    hc_ring_half,
                    inner_veil_f,
                    inner_px,
                    hc_ring_rgb,
                );
                continue;
            }
        }

        shade_arc_span(
            row,
            ox0..(ox1 + 1),
            cx,
            dy2,
            r,
            inner_r2,
            outer_r2,
            feather_start,
            inv_span,
            hc_ring_half,
            inner_veil_f,
            inner_px,
            hc_ring_rgb,
        );
    }

    Some((x0, y0, x1, y1))
}

#[inline]
#[allow(clippy::too_many_arguments)]
fn shade_arc_span(
    row: &mut [u32],
    xs: std::ops::Range<i32>,
    cx: f32,
    dy2: f32,
    r: f32,
    inner_r2: f32,
    outer_r2: f32,
    feather_start: f32,
    inv_span: f32,
    hc_ring_half: f32,
    inner_veil_f: f32,
    inner_px: u32,
    hc_ring_rgb: Option<(u8, u8, u8)>,
) {
    for x in xs {
        let dx = (x as f32 + 0.5) - cx;
        let dist2 = dx * dx + dy2;
        if dist2 <= inner_r2 {
            row[x as usize] = inner_px;
            continue;
        }
        if dist2 >= outer_r2 {
            continue;
        }
        let dist = dist2.sqrt();
        if let Some((rr, rg, rb)) = hc_ring_rgb {
            // Smooth anti-aliased high-contrast highlight ring over smooth base transition.
            let ring_dist = (dist - r).abs();
            let ring_t = ((ring_dist - hc_ring_half) / 1.1).clamp(0.0, 1.0);
            let ring_cov = 1.0 - ring_t * ring_t * (3.0 - 2.0 * ring_t);
            let base_t = ((dist - (r - 1.0)) * 0.5).clamp(0.0, 1.0);
            let base_smooth = base_t * base_t * (3.0 - 2.0 * base_t);
            let a_bg = SCRIM_ALPHA_F * base_smooth;
            let a_veil = inner_veil_f * (1.0 - base_smooth);
            let base_a = a_veil + a_bg * (1.0 - a_veil);
            let base_w = 255.0 * a_veil;

            let inv_ring = 1.0 - ring_cov;
            let out_a = (ring_cov + base_a * inv_ring).clamp(0.0, 1.0);
            let r_pre = (f32::from(rr) * ring_cov + base_w * inv_ring)
                .round()
                .clamp(0.0, 255.0) as u32;
            let g_pre = (f32::from(rg) * ring_cov + base_w * inv_ring)
                .round()
                .clamp(0.0, 255.0) as u32;
            let b_pre = (f32::from(rb) * ring_cov + base_w * inv_ring)
                .round()
                .clamp(0.0, 255.0) as u32;
            let a_u8 = (out_a * 255.0).round().clamp(0.0, 255.0) as u32;
            row[x as usize] = (a_u8 << 24) | (r_pre << 16) | (g_pre << 8) | b_pre;
        } else {
            let t = ((dist - feather_start) * inv_span).clamp(0.0, 1.0);
            // C² quintic smootherstep for razor-clean vector-like anti-aliasing.
            let smooth = t * t * t * (t * (t * 6.0 - 15.0) + 10.0);
            let a_bg = SCRIM_ALPHA_F * smooth;
            let a_veil = inner_veil_f * (1.0 - smooth);

            let out_a = (a_veil + a_bg * (1.0 - a_veil)).clamp(0.0, 1.0);
            let w_pre = (255.0 * a_veil).round().clamp(0.0, 255.0) as u32;
            let a_u8 = (out_a * 255.0).round().clamp(0.0, 255.0) as u32;
            row[x as usize] = (a_u8 << 24) | (w_pre << 16) | (w_pre << 8) | w_pre;
        }
    }
}

unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_DESTROY {
        ACTIVE.store(false, Ordering::SeqCst);
        return LRESULT(0);
    }
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}
