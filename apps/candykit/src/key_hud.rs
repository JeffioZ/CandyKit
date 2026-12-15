//! Global Keystroke & Modifier+Mouse HUD input capture via Win32 Raw Input
//! (`WM_INPUT` + `RIDEV_INPUTSINK`) and optional global toggle hotkey.
//!
//! Zero low-level hooks (`WH_KEYBOARD_LL` / `WH_MOUSE_LL`): never blocks input,
//! never gets silently unhooked by `LowLevelHooksTimeout`, and unregisters
//! completely whenever `key_hud_enabled` is off.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use candykit_core::key_hud as core_kh;
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, WPARAM};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
};
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows::Win32::UI::Accessibility::{CUIAutomation, IUIAutomation};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, HOT_KEY_MODIFIERS, MOD_NOREPEAT, RegisterHotKey, UnregisterHotKey,
    VK_CONTROL, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT,
};
use windows::Win32::UI::Input::{
    GetRawInputData, HRAWINPUT, RAWINPUT, RAWINPUTDEVICE, RAWINPUTHEADER, RID_INPUT,
    RIDEV_INPUTSINK, RIDEV_REMOVE, RIM_TYPEKEYBOARD, RIM_TYPEMOUSE, RegisterRawInputDevices,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GUITHREADINFO, GWL_STYLE, GetForegroundWindow, GetGUIThreadInfo, GetWindowLongW,
    GetWindowThreadProcessId, RI_KEY_BREAK, RI_MOUSE_LEFT_BUTTON_DOWN, RI_MOUSE_MIDDLE_BUTTON_DOWN,
    RI_MOUSE_RIGHT_BUTTON_DOWN, RI_MOUSE_WHEEL, SMTO_ABORTIFHUNG, SendMessageTimeoutW,
};

pub const KEY_HUD_HOTKEY_ID: u32 = 14;

const EM_GETPASSWORDCHAR: u32 = 0x00D2;
const ES_PASSWORD: i32 = 0x0020;

const PASSWORD_MANAGER_PROCS: [&str; 6] = [
    "keepassxc.exe",
    "keepass.exe",
    "1password.exe",
    "bitwarden.exe",
    "enpass.exe",
    "dashlane.exe",
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyChip {
    pub label: String,
    pub is_mod: bool,
}

#[derive(Clone, Debug)]
pub struct KeyEntry {
    pub chips: Vec<KeyChip>,
    pub count: u32,
    pub at: Instant,
}

static KB_REGISTERED: AtomicBool = AtomicBool::new(false);
static MOUSE_REGISTERED: AtomicBool = AtomicBool::new(false);
static HOTKEY_REGISTERED: AtomicBool = AtomicBool::new(false);
static HISTORY: Mutex<VecDeque<KeyEntry>> = Mutex::new(VecDeque::new());

/// Synchronizes Raw Input device registration on the hidden message window.
/// Must be called on the UI thread that owns `HIDDEN`.
pub fn sync_capture() {
    sync_capture_inner(false);
}

/// Force-reasserts Raw Input registration on `HIDDEN` (reclaims ownership if
/// `winit`'s window creation overwrote the per-process Raw Input target).
pub fn reassert_capture() {
    sync_capture_inner(true);
}

fn sync_capture_inner(force: bool) {
    let hwnd = crate::hwnd(&crate::HIDDEN);
    if hwnd.is_invalid() {
        return;
    }
    let (enabled, mouse_combo, fmm_enabled, fmm_trigger) = crate::cfg_map(|c| {
        (
            c.key_hud_enabled,
            c.key_hud_mouse_combo,
            c.find_mouse_enabled,
            c.find_mouse_trigger.clone(),
        )
    });
    let fmm_kb = fmm_enabled && matches!(fmm_trigger.as_str(), "ctrl" | "both");
    let fmm_mouse = fmm_enabled && matches!(fmm_trigger.as_str(), "shake" | "both");
    let want_kb = enabled || fmm_kb;
    let want_mouse = (enabled && mouse_combo) || fmm_mouse;

    let mut devices = Vec::with_capacity(2);
    if (force && want_kb) || want_kb != KB_REGISTERED.load(Ordering::SeqCst) {
        devices.push(RAWINPUTDEVICE {
            usUsagePage: 0x01,
            usUsage: 0x06, // Generic Desktop: Keyboard
            dwFlags: if want_kb {
                RIDEV_INPUTSINK
            } else {
                RIDEV_REMOVE
            },
            hwndTarget: if want_kb { hwnd } else { HWND::default() },
        });
    }
    if (force && want_mouse) || want_mouse != MOUSE_REGISTERED.load(Ordering::SeqCst) {
        devices.push(RAWINPUTDEVICE {
            usUsagePage: 0x01,
            usUsage: 0x02, // Generic Desktop: Mouse
            dwFlags: if want_mouse {
                RIDEV_INPUTSINK
            } else {
                RIDEV_REMOVE
            },
            hwndTarget: if want_mouse { hwnd } else { HWND::default() },
        });
    }
    if !devices.is_empty() {
        let ok = unsafe {
            RegisterRawInputDevices(&devices, std::mem::size_of::<RAWINPUTDEVICE>() as u32).is_ok()
        };
        if ok {
            KB_REGISTERED.store(want_kb, Ordering::SeqCst);
            MOUSE_REGISTERED.store(want_mouse, Ordering::SeqCst);
        }
    }
    if !enabled {
        clear_history();
        crate::popups::hide_key_hud();
    }
    if !fmm_enabled {
        crate::find_mouse::hide();
    }
}

static LAST_HOTKEY_CONFLICT: Mutex<String> = Mutex::new(String::new());

/// Registers or unregisters the optional Keystroke HUD global toggle hotkey.
/// Returns `Ok(())` on success (or if this conflict was already reported), or
/// `Err(spec)` when a newly requested hotkey conflicts with another app.
pub fn sync_hotkey() -> Result<(), String> {
    let hwnd = crate::hwnd(&crate::HIDDEN);
    if hwnd.is_invalid() {
        return Ok(());
    }
    unsafe {
        if HOTKEY_REGISTERED.swap(false, Ordering::SeqCst) {
            let _ = UnregisterHotKey(Some(hwnd), KEY_HUD_HOTKEY_ID as i32);
        }
    }
    let spec = crate::cfg_map(|c| c.key_hud_hotkey.clone());
    let Some((mods, vk)) = core_kh::parse_hotkey_spec(&spec) else {
        crate::runtime::lock(&LAST_HOTKEY_CONFLICT).clear();
        return Ok(());
    };
    let ok = unsafe {
        RegisterHotKey(
            Some(hwnd),
            KEY_HUD_HOTKEY_ID as i32,
            HOT_KEY_MODIFIERS(mods | MOD_NOREPEAT.0),
            u32::from(vk),
        )
        .is_ok()
    };
    if ok {
        HOTKEY_REGISTERED.store(true, Ordering::SeqCst);
        crate::runtime::lock(&LAST_HOTKEY_CONFLICT).clear();
        Ok(())
    } else {
        let mut last = crate::runtime::lock(&LAST_HOTKEY_CONFLICT);
        if *last != spec {
            *last = spec.clone();
            Err(spec)
        } else {
            Ok(())
        }
    }
}

pub fn unregister_hotkey() {
    let hwnd = crate::hwnd(&crate::HIDDEN);
    if !hwnd.is_invalid() && HOTKEY_REGISTERED.swap(false, Ordering::SeqCst) {
        unsafe {
            let _ = UnregisterHotKey(Some(hwnd), KEY_HUD_HOTKEY_ID as i32);
        }
    }
}

pub fn clear_history() {
    crate::runtime::lock(&HISTORY).clear();
}

/// Toggles Keystroke HUD on/off (invoked from the optional global hotkey).
pub fn toggle_from_hotkey() {
    let next = !crate::cfg_map(|c| c.key_hud_enabled);
    if let Err(err) = crate::edit_config(|c| c.key_hud_enabled = next) {
        crate::ui::push_toast(crate::ui::state::ToastKind::Error, err);
        return;
    }
    sync_capture();
    crate::refresh_status();
    crate::ui::notify_refresh();
}

fn key_down(vk: i32) -> bool {
    unsafe { (GetAsyncKeyState(vk) as u16 & 0x8000) != 0 }
}

fn active_modifiers() -> u32 {
    let mut mods = 0u32;
    if key_down(i32::from(VK_CONTROL.0)) {
        mods |= core_kh::MOD_BIT_CONTROL;
    }
    if key_down(i32::from(VK_LWIN.0)) || key_down(i32::from(VK_RWIN.0)) {
        mods |= core_kh::MOD_BIT_WIN;
    }
    if key_down(i32::from(VK_MENU.0)) {
        mods |= core_kh::MOD_BIT_ALT;
    }
    if key_down(i32::from(VK_SHIFT.0)) {
        mods |= core_kh::MOD_BIT_SHIFT;
    }
    mods
}

fn modifier_chips(mods: u32, icon_symbols: bool) -> Vec<KeyChip> {
    let mut out = Vec::new();
    for bit in [
        core_kh::MOD_BIT_CONTROL,
        core_kh::MOD_BIT_WIN,
        core_kh::MOD_BIT_ALT,
        core_kh::MOD_BIT_SHIFT,
    ] {
        if (mods & bit) != 0 {
            out.push(KeyChip {
                label: core_kh::modifier_label(bit, icon_symbols).to_string(),
                is_mod: true,
            });
        }
    }
    out
}

thread_local! {
    static UIA_CLIENT: RefCell<Option<IUIAutomation>> = const { RefCell::new(None) };
}

fn uia_focused_is_password() -> bool {
    UIA_CLIENT.with(|cell| {
        let mut opt = cell.borrow_mut();
        if opt.is_none() {
            unsafe {
                let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
                if let Ok(client) =
                    CoCreateInstance::<_, IUIAutomation>(&CUIAutomation, None, CLSCTX_INPROC_SERVER)
                {
                    *opt = Some(client);
                }
            }
        }
        let Some(uia) = opt.as_ref() else {
            return false;
        };
        unsafe {
            uia.GetFocusedElement()
                .and_then(|el| el.CurrentIsPassword())
                .is_ok_and(|b| b.as_bool())
        }
    })
}

/// Best-effort check for whether the currently focused control is a password
/// input (via UI Automation `IsPassword` for browsers/Electron/UWP, plus Win32
/// `ES_PASSWORD` / `EM_GETPASSWORDCHAR` fallback) or a known password manager.
fn foreground_is_password_context() -> bool {
    if uia_focused_is_password() {
        return true;
    }
    unsafe {
        let fg = GetForegroundWindow();
        if fg.is_invalid() {
            return false;
        }
        let mut pid = 0u32;
        let tid = GetWindowThreadProcessId(fg, Some(&mut pid));
        if tid != 0 {
            let mut gui = GUITHREADINFO {
                cbSize: std::mem::size_of::<GUITHREADINFO>() as u32,
                ..Default::default()
            };
            if GetGUIThreadInfo(tid, &mut gui).is_ok() && !gui.hwndFocus.is_invalid() {
                let style = GetWindowLongW(gui.hwndFocus, GWL_STYLE);
                if (style & ES_PASSWORD) != 0 {
                    return true;
                }
                let mut res = 0usize;
                let ok = SendMessageTimeoutW(
                    gui.hwndFocus,
                    EM_GETPASSWORDCHAR,
                    WPARAM(0),
                    LPARAM(0),
                    SMTO_ABORTIFHUNG,
                    15,
                    Some(&mut res),
                );
                if ok.0 != 0 && res != 0 {
                    return true;
                }
            }
        }
        if pid != 0
            && let Some(exe) = process_exe_name(pid)
        {
            let lower = exe.to_ascii_lowercase();
            if PASSWORD_MANAGER_PROCS.iter().any(|p| *p == lower) {
                return true;
            }
        }
    }
    false
}

fn process_exe_name(pid: u32) -> Option<String> {
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; 260];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(
            handle,
            PROCESS_NAME_WIN32,
            windows::core::PWSTR(buf.as_mut_ptr()),
            &mut len,
        )
        .is_ok();
        let _ = CloseHandle(handle);
        if !ok || len == 0 {
            return None;
        }
        let path = String::from_utf16_lossy(&buf[..len as usize]);
        path.rsplit('\\').next().map(str::to_string)
    }
}

/// Processes a `WM_INPUT` message on the hidden window thread.
pub fn handle_raw_input(lparam: LPARAM) {
    let cfg = crate::cfg_map(Clone::clone);
    if !cfg.key_hud_enabled && !cfg.find_mouse_enabled {
        return;
    }

    let mut raw = RAWINPUT::default();
    let mut size = std::mem::size_of::<RAWINPUT>() as u32;
    let got = unsafe {
        GetRawInputData(
            HRAWINPUT(lparam.0 as *mut _),
            RID_INPUT,
            Some(&mut raw as *mut _ as *mut core::ffi::c_void),
            &mut size,
            std::mem::size_of::<RAWINPUTHEADER>() as u32,
        )
    };
    if got == u32::MAX || got == 0 {
        return;
    }

    if cfg.find_mouse_enabled {
        crate::find_mouse::on_raw_input(&raw, &cfg);
    }
    if !cfg.key_hud_enabled {
        return;
    }

    let mut chips: Option<Vec<KeyChip>> = None;
    let header_type = raw.header.dwType;

    if header_type == RIM_TYPEKEYBOARD.0 {
        let kb = unsafe { raw.data.keyboard };
        // Only trigger on key-down transitions.
        if (u32::from(kb.Flags) & RI_KEY_BREAK) != 0 {
            return;
        }
        let vk = kb.VKey;
        if vk == 0 || vk == 0xFF || core_kh::is_modifier_vk(vk) {
            return;
        }
        // Lock-key deduplication: hand off standalone lock keys to Lock Key HUD
        // whenever Lock Key HUD is enabled for that specific key.
        let mods = active_modifiers();
        if mods == 0 && core_kh::is_lock_vk(vk) && cfg.lock_keys_enabled {
            let handled_by_lock = match i32::from(vk) {
                crate::popups::VK_CAPITAL => cfg.lock_keys_caps_enabled,
                crate::popups::VK_NUMLOCK => cfg.lock_keys_num_enabled,
                crate::popups::VK_SCROLL => cfg.lock_keys_scroll_enabled,
                _ => false,
            };
            if handled_by_lock {
                return;
            }
        }
        if cfg.key_hud_filter == core_kh::FILTER_HOTKEY
            && mods == 0
            && !core_kh::is_standalone_hotkey_vk(vk)
        {
            return;
        }
        let Some(label) = core_kh::vk_to_label(vk, cfg.key_hud_icon_symbols) else {
            return;
        };
        let mut row = modifier_chips(mods, cfg.key_hud_icon_symbols);
        row.push(KeyChip {
            label,
            is_mod: false,
        });
        chips = Some(row);
    } else if header_type == RIM_TYPEMOUSE.0 && cfg.key_hud_mouse_combo {
        let mouse = unsafe { raw.data.mouse };
        let flags = unsafe { mouse.Anonymous.Anonymous.usButtonFlags };
        let mods = active_modifiers();
        if mods == 0 {
            return;
        }
        let mouse_label = if (u32::from(flags) & RI_MOUSE_LEFT_BUTTON_DOWN) != 0 {
            Some(crate::t_pub("hud_mouse_left"))
        } else if (u32::from(flags) & RI_MOUSE_RIGHT_BUTTON_DOWN) != 0 {
            Some(crate::t_pub("hud_mouse_right"))
        } else if (u32::from(flags) & RI_MOUSE_MIDDLE_BUTTON_DOWN) != 0 {
            Some(crate::t_pub("hud_mouse_middle"))
        } else if (u32::from(flags) & RI_MOUSE_WHEEL) != 0 {
            let delta = unsafe { mouse.Anonymous.Anonymous.usButtonData } as i16;
            if delta > 0 {
                Some(crate::t_pub("hud_mouse_wheel_up"))
            } else if delta < 0 {
                Some(crate::t_pub("hud_mouse_wheel_down"))
            } else {
                None
            }
        } else {
            None
        };
        if let Some(lbl) = mouse_label {
            let mut row = modifier_chips(mods, cfg.key_hud_icon_symbols);
            row.push(KeyChip {
                label: lbl,
                is_mod: false,
            });
            chips = Some(row);
        }
    }

    let Some(chips) = chips else {
        return;
    };

    if cfg.lock_keys_skip_fullscreen && crate::display::foreground_is_fullscreen() {
        return;
    }
    if cfg.key_hud_password_safe && foreground_is_password_context() {
        return;
    }

    push_and_show(chips, &cfg);
}

/// Pushes a keystroke entry (merging consecutive repeats within 900ms) and
/// presents the desktop Keystroke HUD. Also called from the preview button.
pub fn push_and_show(chips: Vec<KeyChip>, cfg: &candykit_core::config::Config) {
    let now = Instant::now();
    let max_hist = cfg
        .key_hud_max_history
        .clamp(core_kh::MAX_HISTORY_MIN, core_kh::MAX_HISTORY_MAX) as usize;
    let duration_ms = cfg
        .key_hud_duration_ms
        .clamp(core_kh::DURATION_MS_MIN, core_kh::DURATION_MS_MAX) as u128;

    let snapshot: Vec<KeyEntry> = {
        let mut hist = crate::runtime::lock(&HISTORY);
        // Drop entries older than linger window so a new burst starts fresh.
        while let Some(front) = hist.front() {
            if now.duration_since(front.at).as_millis() > duration_ms + 300 {
                hist.pop_front();
            } else {
                break;
            }
        }
        if let Some(back) = hist.back_mut()
            && back.chips == chips
            && now.duration_since(back.at).as_millis() <= 900
        {
            back.count = back.count.saturating_add(1);
            back.at = now;
        } else {
            hist.push_back(KeyEntry {
                chips,
                count: 1,
                at: now,
            });
            while hist.len() > max_hist {
                hist.pop_front();
            }
        }
        hist.iter().cloned().collect()
    };

    crate::popups::show_key_hud(&snapshot);
}
