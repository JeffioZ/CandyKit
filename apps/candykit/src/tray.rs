//! Native Win32 system tray icon (`Shell_NotifyIconW`) hosted on the hidden
//! window.
//!
//! Left click / double click toggles the unique `cpui` main window; right click
//! launches the custom CandyKit v3.0 `cpui` frameless opaque rounded tray menu
//! (`Window::named("candykit_tray_menu")`) anchored at the cursor's monitor and DPI.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicIsize, AtomicU32, Ordering};

use windows::Win32::Foundation::{HWND, LPARAM, POINT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITOR_DEFAULTTOPRIMARY, MONITORINFO,
    MonitorFromPoint, MonitorFromWindow,
};
use windows::Win32::System::SystemInformation::GetTickCount;
use windows::Win32::UI::HiDpi::{
    GetDpiForMonitor, GetDpiForSystem, GetDpiForWindow, GetSystemMetricsForDpi, MDT_EFFECTIVE_DPI,
};
use windows::Win32::UI::Shell::{
    NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_INFO, NIM_ADD, NIM_DELETE, NIM_MODIFY,
    NOTIFYICONDATAW, Shell_NotifyIconW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    DestroyIcon, FindWindowW, GetCursorPos, GetSystemMetrics, HICON, IMAGE_ICON, LR_DEFAULTCOLOR,
    LoadImageW, RegisterWindowMessageW, SM_CXSCREEN, SM_CXSMICON, SM_CYSCREEN, WM_CONTEXTMENU,
    WM_LBUTTONDBLCLK, WM_LBUTTONUP, WM_RBUTTONUP,
};
use windows::core::{PCWSTR, w};

use crate::runtime;
use crate::wide;

pub const CALLBACK_MSG: u32 = crate::messages::WM_TRAY_CALLBACK;

const TRAY_ID: u32 = 1;
// Resource ID 3 = dark strokes (#111622) for light taskbar;
// Resource ID 4 = light strokes (#EEF1F6) for dark taskbar.
const RES_DARK_STROKES: i32 = 3;
const RES_LIGHT_STROKES: i32 = 4;
const TIP_DEFAULT: &str = "CandyKit";

static HOST: AtomicIsize = AtomicIsize::new(0);
static ICON: AtomicIsize = AtomicIsize::new(0);
static TASKBAR_CREATED: AtomicU32 = AtomicU32::new(0);
static THEME_DARK: AtomicBool = AtomicBool::new(false);
static ICON_SIZE: AtomicI32 = AtomicI32::new(0);
static TIP: Mutex<String> = Mutex::new(String::new());
static DOUBLE_CLICK_AT: AtomicU32 = AtomicU32::new(0);

/// Adds the tray icon matching `SystemUsesLightTheme` and live taskbar DPI.
/// Call on the UI thread.
pub fn add(host: HWND) -> bool {
    register_taskbar_created();
    let dark = crate::theme::is_system_dark();
    let size = tray_icon_size(host);
    let Some(icon) = load_theme_hicon(dark, size) else {
        return false;
    };
    let mut nid = nid_base(host, NIF_MESSAGE | NIF_ICON | NIF_TIP);
    nid.hIcon = icon;
    nid.szTip = make_tip(TIP_DEFAULT);
    if !notify(NIM_ADD, &nid) {
        unsafe {
            let _ = DestroyIcon(icon);
        }
        return false;
    }
    HOST.store(host.0 as isize, Ordering::SeqCst);
    ICON.store(icon.0 as isize, Ordering::SeqCst);
    THEME_DARK.store(dark, Ordering::SeqCst);
    ICON_SIZE.store(size, Ordering::SeqCst);
    *runtime::lock(&TIP) = TIP_DEFAULT.to_string();
    true
}

/// Displays a native Windows tray balloon / toast notification via `NIF_INFO`.
pub fn show_balloon(title: &str, body: &str) {
    let host = HWND(HOST.load(Ordering::SeqCst) as *mut core::ffi::c_void);
    if host.is_invalid() {
        return;
    }
    let mut nid = nid_base(host, NIF_INFO);
    nid.dwInfoFlags = NIIF_INFO;
    nid.szInfoTitle = make_wide_fixed(title);
    nid.szInfo = make_wide_fixed(body);
    let _ = notify(NIM_MODIFY, &nid);
}

fn make_wide_fixed<const N: usize>(text: &str) -> [u16; N] {
    let mut buf = [0u16; N];
    for (slot, unit) in buf
        .iter_mut()
        .take(N.saturating_sub(1))
        .zip(text.encode_utf16())
    {
        *slot = unit;
    }
    buf
}

/// Removes the tray icon and frees its HICON. Call on the UI thread.
pub fn remove() {
    let host = HWND(HOST.swap(0, Ordering::SeqCst) as *mut core::ffi::c_void);
    let icon = HICON(ICON.swap(0, Ordering::SeqCst) as *mut core::ffi::c_void);
    ICON_SIZE.store(0, Ordering::SeqCst);
    if host.is_invalid() {
        if !icon.is_invalid() {
            unsafe {
                let _ = DestroyIcon(icon);
            }
        }
        return;
    }
    let mut nid = nid_base(host, NIF_ICON);
    nid.hIcon = icon;
    let _ = notify(NIM_DELETE, &nid);
    if !icon.is_invalid() {
        unsafe {
            let _ = DestroyIcon(icon);
        }
    }
}

pub fn is_taskbar_created(msg: u32) -> bool {
    let registered = TASKBAR_CREATED.load(Ordering::SeqCst);
    registered != 0 && msg == registered
}

pub fn on_taskbar_created() {
    let host = HWND(HOST.load(Ordering::SeqCst) as *mut core::ffi::c_void);
    if host.is_invalid() {
        return;
    }
    let dark = crate::theme::is_system_dark();
    let size = tray_icon_size(host);
    let mut icon = HICON(ICON.load(Ordering::SeqCst) as *mut core::ffi::c_void);
    if (icon.is_invalid()
        || dark != THEME_DARK.load(Ordering::SeqCst)
        || size != ICON_SIZE.load(Ordering::SeqCst))
        && let Some(fresh) = load_theme_hicon(dark, size)
    {
        let old = HICON(ICON.swap(fresh.0 as isize, Ordering::SeqCst) as *mut core::ffi::c_void);
        if !old.is_invalid() {
            unsafe {
                let _ = DestroyIcon(old);
            }
        }
        THEME_DARK.store(dark, Ordering::SeqCst);
        ICON_SIZE.store(size, Ordering::SeqCst);
        icon = fresh;
    }
    if icon.is_invalid() {
        return;
    }
    let mut nid = nid_base(host, NIF_MESSAGE | NIF_ICON | NIF_TIP);
    nid.hIcon = icon;
    nid.szTip = make_tip(&runtime::lock(&TIP).clone());
    let _ = notify(NIM_ADD, &nid);
}

pub fn handle_callback(_wparam: WPARAM, lparam: LPARAM) {
    match lparam.0 as u32 {
        WM_LBUTTONDBLCLK => {
            DOUBLE_CLICK_AT.store(unsafe { GetTickCount() }, Ordering::SeqCst);
        }
        WM_LBUTTONUP => {
            let stamped = DOUBLE_CLICK_AT.swap(0, Ordering::SeqCst);
            let now = unsafe { GetTickCount() };
            if stamped != 0 && now.wrapping_sub(stamped) < 1_000 {
                return;
            }
            crate::toggle_panel();
        }
        WM_RBUTTONUP | WM_CONTEXTMENU => open_custom_tray_menu(),
        _ => {}
    }
}

/// Captures cursor coordinates, target monitor work area, and effective monitor
/// DPI, then asks `CandyKitApp` to open the custom `cpui` tray menu window.
fn open_custom_tray_menu() {
    unsafe {
        let mut pt = POINT::default();
        if GetCursorPos(&mut pt).is_err() {
            pt.x = GetSystemMetrics(SM_CXSCREEN) - 64;
            pt.y = GetSystemMetrics(SM_CYSCREEN) - 48;
        }
        let monitor = MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let work = if GetMonitorInfoW(monitor, &mut info).as_bool() {
            (
                info.rcWork.left,
                info.rcWork.top,
                info.rcWork.right,
                info.rcWork.bottom,
            )
        } else {
            (
                0,
                0,
                GetSystemMetrics(SM_CXSCREEN),
                GetSystemMetrics(SM_CYSCREEN),
            )
        };
        let mut dpi_x = 0u32;
        let mut dpi_y = 0u32;
        let dpi = if GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y).is_ok()
            && dpi_x >= 96
        {
            dpi_x
        } else {
            GetDpiForSystem().max(96)
        };
        crate::ui::show_tray_menu((pt.x, pt.y), work, dpi);
    }
}

pub fn set_tooltip(text: &str) -> bool {
    let host = host();
    if host.is_invalid() {
        return false;
    }
    let mut nid = nid_base(host, NIF_TIP);
    nid.szTip = make_tip(text);
    if notify(NIM_MODIFY, &nid) {
        *runtime::lock(&TIP) = text.to_string();
        true
    } else {
        false
    }
}

/// Swaps the tray icon when `SystemUsesLightTheme` flips or the taskbar's
/// effective DPI changes (e.g. plugging/unplugging a mixed-DPI external monitor
/// or changing Windows display scale). Call on the UI thread.
pub fn refresh_theme_icon() {
    let host = host();
    if host.is_invalid() {
        return;
    }
    let dark = crate::theme::is_system_dark();
    let size = tray_icon_size(host);
    let old_dark = THEME_DARK.load(Ordering::SeqCst);
    let old_size = ICON_SIZE.load(Ordering::SeqCst);
    if dark == old_dark && size == old_size {
        return;
    }
    let Some(icon) = load_theme_hicon(dark, size) else {
        return;
    };
    let size_changed = size != old_size;
    let updated = if size_changed {
        // On Windows 11's XAML taskbar & overflow flyout, `NIM_MODIFY` with a
        // differently-sized `HICON` can leave Explorer's cached bitmap at the
        // old DPI surface size. Recreating the registration via `NIM_DELETE` +
        // `NIM_ADD` flushes the stale cache cleanly.
        let del = nid_base(host, Default::default());
        let _ = notify(NIM_DELETE, &del);
        let mut add = nid_base(host, NIF_MESSAGE | NIF_ICON | NIF_TIP);
        add.hIcon = icon;
        add.szTip = make_tip(&runtime::lock(&TIP).clone());
        notify(NIM_ADD, &add)
    } else {
        let mut nid = nid_base(host, NIF_ICON);
        nid.hIcon = icon;
        notify(NIM_MODIFY, &nid)
    };
    if updated {
        THEME_DARK.store(dark, Ordering::SeqCst);
        ICON_SIZE.store(size, Ordering::SeqCst);
        let old = HICON(ICON.swap(icon.0 as isize, Ordering::SeqCst) as *mut core::ffi::c_void);
        if !old.is_invalid() {
            unsafe {
                let _ = DestroyIcon(old);
            }
        }
        if size_changed {
            crate::log_line(&format!("tray icon resized: {old_size}px -> {size}px"));
        }
    } else {
        unsafe {
            let _ = DestroyIcon(icon);
        }
    }
}

fn host() -> HWND {
    HWND(HOST.load(Ordering::SeqCst) as *mut core::ffi::c_void)
}

fn tray_dpi(host: HWND) -> u32 {
    unsafe {
        // Query the live effective DPI of the monitor currently hosting
        // `Shell_TrayWnd` (falling back to the primary monitor at (0, 0)),
        // because `GetSystemMetrics(SM_CXSMICON)` is frozen to the process's
        // initial system DPI and never updates after monitor hot-unplug.
        let tray_hwnd = FindWindowW(w!("Shell_TrayWnd"), PCWSTR::null()).ok();
        let monitor = match tray_hwnd {
            Some(hwnd) if !hwnd.is_invalid() => MonitorFromWindow(hwnd, MONITOR_DEFAULTTOPRIMARY),
            _ => MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY),
        };
        let mut dpi_x = 0u32;
        let mut dpi_y = 0u32;
        if GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y).is_ok()
            && dpi_x >= 96
        {
            return dpi_x;
        }
        if !host.is_invalid() {
            let win_dpi = GetDpiForWindow(host);
            if win_dpi >= 96 {
                return win_dpi;
            }
        }
        GetDpiForSystem().max(96)
    }
}

fn tray_icon_size(host: HWND) -> i32 {
    let dpi = tray_dpi(host);
    let size = unsafe { GetSystemMetricsForDpi(SM_CXSMICON, dpi) };
    if size > 0 {
        size.clamp(16, 64)
    } else {
        unsafe { GetSystemMetrics(SM_CXSMICON) }.clamp(16, 64)
    }
}

fn load_theme_hicon(dark: bool, size: i32) -> Option<HICON> {
    let id = if dark {
        RES_LIGHT_STROKES
    } else {
        RES_DARK_STROKES
    };
    load_resource_hicon(id, size).or_else(|| load_resource_hicon(1, size))
}

fn load_resource_hicon(resource_id: i32, size: i32) -> Option<HICON> {
    unsafe {
        let module = windows::Win32::System::LibraryLoader::GetModuleHandleW(None).ok()?;
        let handle = LoadImageW(
            Some(module.into()),
            PCWSTR(resource_id as usize as *const u16),
            IMAGE_ICON,
            size,
            size,
            LR_DEFAULTCOLOR,
        )
        .ok()?;
        Some(HICON(handle.0))
    }
}

fn nid_base(
    host: HWND,
    flags: windows::Win32::UI::Shell::NOTIFY_ICON_DATA_FLAGS,
) -> NOTIFYICONDATAW {
    NOTIFYICONDATAW {
        cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: host,
        uID: TRAY_ID,
        uFlags: flags,
        uCallbackMessage: CALLBACK_MSG,
        ..Default::default()
    }
}

fn notify(cmd: windows::Win32::UI::Shell::NOTIFY_ICON_MESSAGE, nid: &NOTIFYICONDATAW) -> bool {
    unsafe { Shell_NotifyIconW(cmd, nid).as_bool() }
}

fn make_tip(text: &str) -> [u16; 128] {
    let mut tip = [0u16; 128];
    let mut units: Vec<u16> = text.encode_utf16().take(127).collect();
    if units.last().is_some_and(|u| (0xD800..0xDC00).contains(u)) {
        units.pop();
    }
    for (slot, unit) in tip.iter_mut().zip(units) {
        *slot = unit;
    }
    tip
}

fn register_taskbar_created() {
    if TASKBAR_CREATED.load(Ordering::SeqCst) != 0 {
        return;
    }
    let name = wide("TaskbarCreated");
    let message = unsafe { RegisterWindowMessageW(PCWSTR(name.as_ptr())) };
    TASKBAR_CREATED.store(message, Ordering::SeqCst);
}
