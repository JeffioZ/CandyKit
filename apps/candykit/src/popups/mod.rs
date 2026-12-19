//! Popup & HUD subsystem — split by domain responsibility:
//! - `countdown`: Automation action countdown state machine (fed to `ui::countdown`)
//! - `lock_hud`: Win32 layered Lock-Key pill HUD + shared surface/animation helpers
//! - `key_hud`: Win32 layered Keystroke HUD

#![allow(clippy::manual_dangling_ptr)]

mod countdown;
mod key_hud;
mod lock_hud;

pub(crate) use countdown::action_snapshot;
pub use countdown::{
    cancel_action, execute_action_now, is_action_active, restart_after_resume, show_pending,
    snooze_action, tick_action,
};
pub use key_hud::{hide_key_hud, key_hud_create, show_key_hud};
pub(crate) use lock_hud::client_area_animations;
pub use lock_hud::{
    VK_CAPITAL, VK_NUMLOCK, VK_SCROLL, hide_all_huds, lock_create, poll, reseed_lock_keys,
    reset_lock_baseline, show,
};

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
use windows::Win32::UI::Input::KeyboardAndMouse::GetKeyState;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, GetCursorPos, GetForegroundWindow, HWND_TOPMOST, IDC_ARROW,
    KillTimer, LoadCursorW, NONCLIENTMETRICSW, PostMessageW, RegisterClassW,
    SPI_GETCLIENTAREAANIMATION, SPI_GETNONCLIENTMETRICS, SW_HIDE, SWP_NOACTIVATE, SWP_NOMOVE,
    SWP_NOSIZE, SWP_SHOWWINDOW, SetTimer, SetWindowPos, ShowWindow, SystemParametersInfoW,
    UpdateLayeredWindow, WINDOW_EX_STYLE, WINDOW_STYLE, WM_DESTROY, WM_MOUSEACTIVATE, WM_TIMER,
    WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT,
    WS_POPUP,
};

use crate::automation::{self, ACTION_BUSY, PENDING_ACTION};
use crate::ui::countdown::{CountdownKind, CountdownSnapshot};
