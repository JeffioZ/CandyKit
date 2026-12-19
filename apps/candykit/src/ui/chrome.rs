//! Native Win32 DWM frameless chrome, window icon, always-on-top, and dialog helpers.

use super::*;

pub(super) fn sync_native_window_chrome(ui: &Ui<'_>, state: &mut UiState) {
    let Ok(handle) = ui.window_handle() else {
        return;
    };
    let RawWindowHandle::Win32(win32) = handle.as_raw() else {
        return;
    };
    let hwnd = HWND(win32.hwnd.get() as *mut core::ffi::c_void);
    state.main_hwnd = Some(hwnd.0 as isize);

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
    let icon_dpi = unsafe {
        let d = windows::Win32::UI::HiDpi::GetDpiForWindow(hwnd);
        if d >= 96 { d } else { 96 }
    };
    if state.last_icon_sys_dark != Some(sys_dark) || state.last_icon_dpi != Some(icon_dpi) {
        state.last_icon_sys_dark = Some(sys_dark);
        state.last_icon_dpi = Some(icon_dpi);
        let res_id: usize = if sys_dark { 5 } else { 1 };
        unsafe {
            if let Ok(module) = windows::Win32::System::LibraryLoader::GetModuleHandleW(None) {
                let sm = windows::Win32::UI::HiDpi::GetSystemMetricsForDpi(
                    windows::Win32::UI::WindowsAndMessaging::SM_CXSMICON,
                    icon_dpi,
                )
                .clamp(16, 64);
                let big = windows::Win32::UI::HiDpi::GetSystemMetricsForDpi(
                    windows::Win32::UI::WindowsAndMessaging::SM_CXICON,
                    icon_dpi,
                )
                .clamp(32, 128);
                for (kind, size) in [(0usize, sm), (1usize, big)] {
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
pub(super) fn apply_window_pinned(ui: &Ui<'_>, state: &mut UiState) {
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
