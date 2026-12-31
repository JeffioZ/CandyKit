//! Global Keystroke & Modifier+Mouse HUD input capture via Win32 Raw Input
//! (`WM_INPUT` + `RIDEV_INPUTSINK`) and optional global toggle hotkey.
//!
//! Zero low-level hooks (`WH_KEYBOARD_LL` / `WH_MOUSE_LL`): never blocks input,
//! never gets silently unhooked by `LowLevelHooksTimeout`, and unregisters
//! completely whenever `key_hud_enabled` is off.

use std::collections::{HashSet, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

use candykit_core::i18n::MsgKey;
use candykit_core::key_hud as core_kh;
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, WPARAM};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
};
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows::Win32::UI::Accessibility::{CUIAutomation, IUIAutomation};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, GetKeyboardLayout, ToUnicodeEx, VK_CONTROL, VK_LWIN, VK_MENU, VK_RWIN,
    VK_SHIFT,
};
use windows::Win32::UI::Input::{
    GetRawInputData, HRAWINPUT, RAWINPUT, RAWINPUTDEVICE, RAWINPUTHEADER, RID_INPUT,
    RIDEV_INPUTSINK, RIDEV_REMOVE, RIM_TYPEKEYBOARD, RIM_TYPEMOUSE, RegisterRawInputDevices,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GUITHREADINFO, GWL_STYLE, GetForegroundWindow, GetGUIThreadInfo, GetWindowLongW,
    GetWindowThreadProcessId, RI_KEY_BREAK, RI_KEY_E0, RI_KEY_E1, RI_MOUSE_LEFT_BUTTON_DOWN,
    RI_MOUSE_MIDDLE_BUTTON_DOWN, RI_MOUSE_RIGHT_BUTTON_DOWN, RI_MOUSE_WHEEL, SMTO_ABORTIFHUNG,
    SendMessageTimeoutW,
};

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
static HELD_KEYS: Mutex<Option<HashSet<u16>>> = Mutex::new(None);
static SAW_E1_PREFIX: AtomicBool = AtomicBool::new(false);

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
    let (enabled, mouse_combo, fmm_enabled) = crate::cfg_map(|c| {
        (
            c.hud.key_cast.enabled,
            c.hud.key_cast.mouse_combo,
            c.hud.find_mouse.enabled,
        )
    });
    // Register both keyboard and mouse raw input whenever Find My Mouse is enabled so
    // Ctrl+Click/Wheel cancels Ctrl double-tap and any keypress/click dismisses the
    // spotlight immediately without per-frame GetAsyncKeyState polling.
    let want_kb = enabled || fmm_enabled;
    let want_mouse = (enabled && mouse_combo) || fmm_enabled;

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
static LAST_REGISTERED_HOTKEY: Mutex<String> = Mutex::new(String::new());

/// Registers or unregisters the optional Keystroke HUD global toggle hotkey.
/// Returns `Ok(())` on success (or if this conflict was already reported), or
/// `Err(spec)` when a newly requested hotkey conflicts with another app.
pub fn sync_hotkey() -> Result<(), String> {
    let hwnd = crate::hwnd(&crate::HIDDEN);
    if hwnd.is_invalid() {
        return Ok(());
    }
    let spec = crate::cfg_map(|c| c.hud.key_cast.hotkey.clone());
    if HOTKEY_REGISTERED.load(Ordering::SeqCst)
        && *crate::runtime::lock(&LAST_REGISTERED_HOTKEY) == spec
    {
        return Ok(());
    }
    if HOTKEY_REGISTERED.swap(false, Ordering::SeqCst) {
        crate::system::unregister_hotkey("key_hud", "toggle");
    }
    crate::runtime::lock(&LAST_REGISTERED_HOTKEY).clear();
    if core_kh::parse_hotkey_spec(&spec).is_none() {
        crate::runtime::lock(&LAST_HOTKEY_CONFLICT).clear();
        return Ok(());
    }
    if crate::system::set_hotkey("key_hud", "toggle", &spec).is_ok() {
        HOTKEY_REGISTERED.store(true, Ordering::SeqCst);
        *crate::runtime::lock(&LAST_REGISTERED_HOTKEY) = spec;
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
    if HOTKEY_REGISTERED.swap(false, Ordering::SeqCst) {
        crate::system::unregister_hotkey("key_hud", "toggle");
    }
    crate::runtime::lock(&LAST_REGISTERED_HOTKEY).clear();
}

pub fn clear_history() {
    crate::runtime::lock(&HISTORY).clear();
    reset_input_state();
}

/// Clears tracked held keys and E1 prefix state (e.g. on lock screen, suspend,
/// or disabling capture, when key-up events may have been swallowed by Winlogon).
pub fn reset_input_state() {
    if let Some(set) = crate::runtime::lock(&HELD_KEYS).as_mut() {
        set.clear();
    }
    SAW_E1_PREFIX.store(false, Ordering::SeqCst);
}

/// Toggles Keystroke HUD on/off (invoked from the optional global hotkey).
pub fn toggle_from_hotkey() {
    let next = !crate::cfg_map(|c| c.hud.key_cast.enabled);
    if let Err(err) = crate::edit_config(|c| c.hud.key_cast.enabled = next) {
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

struct UiaProbeState {
    request_gen: u64,
    done_gen: u64,
    is_password: bool,
    last_fg: isize,
    last_completed: Option<Instant>,
}

struct UiaWorker {
    state: Mutex<UiaProbeState>,
    wake_worker: Condvar,
    wake_caller: Condvar,
    spawned: std::sync::atomic::AtomicBool,
}

static UIA_WORKER: OnceLock<std::sync::Arc<UiaWorker>> = OnceLock::new();

fn uia_worker() -> &'static std::sync::Arc<UiaWorker> {
    UIA_WORKER.get_or_init(|| {
        let worker = std::sync::Arc::new(UiaWorker {
            state: Mutex::new(UiaProbeState {
                request_gen: 0,
                done_gen: 0,
                is_password: false,
                last_fg: 0,
                last_completed: None,
            }),
            wake_worker: Condvar::new(),
            wake_caller: Condvar::new(),
            spawned: std::sync::atomic::AtomicBool::new(false),
        });
        let bg = std::sync::Arc::clone(&worker);
        if std::thread::Builder::new()
            .name("uia-pw-probe".into())
            .spawn(move || {
                unsafe {
                    let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
                }
                let uia: Option<IUIAutomation> =
                    unsafe { CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER).ok() };
                let mut seen_gen = 0u64;
                loop {
                    let target_gen = {
                        let mut st = bg.state.lock().unwrap_or_else(|p| p.into_inner());
                        while st.request_gen == seen_gen {
                            st = bg.wake_worker.wait(st).unwrap_or_else(|p| p.into_inner());
                        }
                        st.request_gen
                    };
                    let is_pw = uia.as_ref().is_some_and(|client| unsafe {
                        client
                            .GetFocusedElement()
                            .and_then(|el| el.CurrentIsPassword())
                            .is_ok_and(|b| b.as_bool())
                    });
                    seen_gen = target_gen;
                    {
                        let mut st = bg.state.lock().unwrap_or_else(|p| p.into_inner());
                        st.is_password = is_pw;
                        st.done_gen = seen_gen;
                        st.last_completed = Some(Instant::now());
                    }
                    bg.wake_caller.notify_all();
                }
            })
            .is_ok()
        {
            worker
                .spawned
                .store(true, std::sync::atomic::Ordering::Release);
        }
        worker
    })
}

/// Queries UIA `CurrentIsPassword()` on a dedicated MTA background thread with
/// a bounded 15ms wait so a hung/elevated foreground app can never freeze the
/// hidden STA UI thread or trigger re-entrant `RefCell` panics.
fn uia_focused_is_password(fg_raw: isize, force_refresh: bool) -> bool {
    let w = uia_worker();
    if !w.spawned.load(std::sync::atomic::Ordering::Acquire) {
        return false;
    }
    let mut st = w.state.lock().unwrap_or_else(|p| p.into_inner());
    let fresh = !force_refresh
        && st.last_fg == fg_raw
        && st
            .last_completed
            .is_some_and(|t| t.elapsed() < Duration::from_millis(120));
    if fresh {
        return st.is_password;
    }
    st.last_fg = fg_raw;
    st.request_gen = st.request_gen.wrapping_add(1);
    let wanted = st.request_gen;
    w.wake_worker.notify_one();
    let (guard, _) = w
        .wake_caller
        .wait_timeout_while(st, Duration::from_millis(15), |s| s.done_gen != wanted)
        .unwrap_or_else(|p| p.into_inner());
    guard.is_password
}

fn invalidate_uia_password_cache() {
    if let Some(w) = UIA_WORKER.get() {
        let mut st = w.state.lock().unwrap_or_else(|p| p.into_inner());
        st.last_completed = None;
    }
}

/// Best-effort check for whether the currently focused control is a password
/// input (fast Win32 `ES_PASSWORD` / `EM_GETPASSWORDCHAR` + password manager
/// list first, then bounded off-thread UIA `IsPassword` for browsers/Electron/UWP).
fn foreground_is_password_context(force_uia_refresh: bool) -> bool {
    let fg = unsafe { GetForegroundWindow() };
    if fg.is_invalid() {
        return false;
    }
    unsafe {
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
    uia_focused_is_password(fg.0 as isize, force_uia_refresh)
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

/// Translates printable OEM/letter keys using the foreground window's keyboard
/// layout via `ToUnicodeEx` with flag `0x04` (Win10 1607+ non-destructive mode
/// that preserves dead-key state). Only called when Ctrl/Alt/Win are NOT held.
fn translate_layout_char(vk: u16, scan: u16, shift_down: bool) -> Option<String> {
    let is_oem_or_alpha =
        matches!(vk, 0x30..=0x39 | 0x41..=0x5A | 0xBA..=0xC0 | 0xDB..=0xDF | 0xE2);
    if !is_oem_or_alpha {
        return None;
    }
    let mut state = [0u8; 256];
    if shift_down {
        state[usize::from(VK_SHIFT.0)] = 0x80;
    }
    let mut buf = [0u16; 8];
    let n = unsafe {
        let fg = GetForegroundWindow();
        let tid = if !fg.is_invalid() {
            GetWindowThreadProcessId(fg, None)
        } else {
            0
        };
        let hkl = GetKeyboardLayout(tid);
        ToUnicodeEx(
            u32::from(vk),
            u32::from(scan),
            &state,
            &mut buf,
            0x04,
            Some(hkl),
        )
    };
    if n <= 0 {
        return None;
    }
    let s = String::from_utf16_lossy(&buf[..n as usize]);
    let ch = s.chars().next()?;
    if ch.is_control() || ch.is_whitespace() {
        return None;
    }
    if !shift_down && ch.is_ascii_alphabetic() {
        Some(ch.to_ascii_uppercase().to_string())
    } else {
        Some(s)
    }
}

#[derive(Clone, Copy)]
struct RawInputSnapshot {
    key_cast_enabled: bool,
    mouse_combo: bool,
    filter: candykit_core::schema::KeyHudFilter,
    icon_symbols: bool,
    password_safe: bool,
    max_history: i32,
    duration_ms: i32,
    lock_enabled: bool,
    lock_caps: bool,
    lock_num: bool,
    lock_scroll: bool,
    lock_skip_fullscreen: bool,
    find_mouse: crate::find_mouse::FindMouseInputCfg,
}

/// Processes a `WM_INPUT` message on the hidden window thread.
pub fn handle_raw_input(lparam: LPARAM) {
    let snap = crate::cfg_map(|c| RawInputSnapshot {
        key_cast_enabled: c.hud.key_cast.enabled,
        mouse_combo: c.hud.key_cast.mouse_combo,
        filter: c.hud.key_cast.filter,
        icon_symbols: c.hud.key_cast.icon_symbols,
        password_safe: c.hud.key_cast.password_safe,
        max_history: c.hud.key_cast.max_history,
        duration_ms: c.hud.key_cast.duration_ms,
        lock_enabled: c.hud.lock_keys.enabled,
        lock_caps: c.hud.lock_keys.caps,
        lock_num: c.hud.lock_keys.num,
        lock_scroll: c.hud.lock_keys.scroll,
        lock_skip_fullscreen: c.hud.lock_keys.skip_fullscreen,
        find_mouse: crate::find_mouse::FindMouseInputCfg {
            enabled: c.hud.find_mouse.enabled,
            trigger: c.hud.find_mouse.trigger,
            size: c.hud.find_mouse.size,
            skip_fullscreen: c.hud.find_mouse.skip_fullscreen,
        },
    });
    if !snap.key_cast_enabled && !snap.find_mouse.enabled {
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

    if snap.find_mouse.enabled {
        crate::find_mouse::on_raw_input(&raw, snap.find_mouse);
    }
    if !snap.key_cast_enabled {
        return;
    }

    let mut chips: Option<Vec<KeyChip>> = None;
    let mut force_uia_refresh = false;
    let header_type = raw.header.dwType;

    if header_type == RIM_TYPEKEYBOARD.0 {
        let kb = unsafe { raw.data.keyboard };
        let flags = u32::from(kb.Flags);
        let is_up = (flags & RI_KEY_BREAK) != 0;
        let mut vk = kb.VKey;

        // `Pause` sends a 2-event Raw Input sequence: `VK_CONTROL` with RI_KEY_E1
        // followed by `VK_NUMLOCK` (MakeCode 0x45). Map the pair to `VK_PAUSE`
        // (`0x13`) instead of leaking a spurious `Num Lock`.
        if (flags & RI_KEY_E1) != 0 {
            SAW_E1_PREFIX.store(!is_up, Ordering::SeqCst);
            return;
        }
        if SAW_E1_PREFIX.swap(false, Ordering::SeqCst) && vk == 0x90 {
            vk = 0x13; // VK_PAUSE
        }

        // Track held non-modifier keys to suppress OS auto-repeat floods when a key is held.
        if is_up {
            if let Some(set) = crate::runtime::lock(&HELD_KEYS).as_mut() {
                set.remove(&vk);
            }
            return;
        }
        if vk == 0 || vk == 0xFF || core_kh::is_modifier_vk(vk) {
            return;
        }
        // Focus-moving keys (Tab / Enter / Esc) invalidate the UIA password cache
        // so typing right after Tabbing into a password field is never leaked.
        if matches!(vk, 0x09 | 0x0D | 0x1B) {
            invalidate_uia_password_cache();
            force_uia_refresh = true;
        }
        {
            let mut guard = crate::runtime::lock(&HELD_KEYS);
            let set = guard.get_or_insert_with(HashSet::new);
            if !set.insert(vk) {
                return;
            }
        }
        // Lock-key deduplication: hand off standalone lock keys to Lock Key HUD
        // whenever Lock Key HUD is enabled for that specific key.
        let mods = active_modifiers();
        if mods == 0 && core_kh::is_lock_vk(vk) && snap.lock_enabled {
            let handled_by_lock = match i32::from(vk) {
                crate::popups::VK_CAPITAL => snap.lock_caps,
                crate::popups::VK_NUMLOCK => snap.lock_num,
                crate::popups::VK_SCROLL => snap.lock_scroll,
                _ => false,
            };
            if handled_by_lock {
                return;
            }
        }
        if snap.filter == candykit_core::schema::KeyHudFilter::Hotkey
            && mods == 0
            && !core_kh::is_standalone_hotkey_vk(vk)
        {
            return;
        }
        let is_e0 = (flags & RI_KEY_E0) != 0;
        let no_cmd_mods =
            (mods & (core_kh::MOD_BIT_CONTROL | core_kh::MOD_BIT_ALT | core_kh::MOD_BIT_WIN)) == 0;
        // Pass `shift_down = false` when Shift is already shown as a modifier chip
        // so `Shift+1` displays `Shift + 1` rather than `Shift + !`.
        let label = if vk == 0x0D && is_e0 {
            Some("Num ↵".to_string())
        } else if no_cmd_mods {
            translate_layout_char(vk, kb.MakeCode, false)
                .or_else(|| core_kh::vk_to_label(vk, snap.icon_symbols))
        } else {
            core_kh::vk_to_label(vk, snap.icon_symbols)
        };
        let Some(label) = label else {
            return;
        };
        let mut row = modifier_chips(mods, snap.icon_symbols);
        row.push(KeyChip {
            label,
            is_mod: false,
        });
        chips = Some(row);
    } else if header_type == RIM_TYPEMOUSE.0 {
        let mouse = unsafe { raw.data.mouse };
        let flags = unsafe { mouse.Anonymous.Anonymous.usButtonFlags };
        if (u32::from(flags)
            & (RI_MOUSE_LEFT_BUTTON_DOWN
                | RI_MOUSE_RIGHT_BUTTON_DOWN
                | RI_MOUSE_MIDDLE_BUTTON_DOWN))
            != 0
        {
            invalidate_uia_password_cache();
        }
        if snap.mouse_combo {
            let mods = active_modifiers();
            if mods == 0 {
                return;
            }
            let mouse_label = if (u32::from(flags) & RI_MOUSE_LEFT_BUTTON_DOWN) != 0 {
                Some(crate::t_pub(MsgKey::HudMouseLeft))
            } else if (u32::from(flags) & RI_MOUSE_RIGHT_BUTTON_DOWN) != 0 {
                Some(crate::t_pub(MsgKey::HudMouseRight))
            } else if (u32::from(flags) & RI_MOUSE_MIDDLE_BUTTON_DOWN) != 0 {
                Some(crate::t_pub(MsgKey::HudMouseMiddle))
            } else if (u32::from(flags) & RI_MOUSE_WHEEL) != 0 {
                let delta = unsafe { mouse.Anonymous.Anonymous.usButtonData } as i16;
                if delta > 0 {
                    Some(crate::t_pub(MsgKey::HudMouseWheelUp))
                } else if delta < 0 {
                    Some(crate::t_pub(MsgKey::HudMouseWheelDown))
                } else {
                    None
                }
            } else {
                None
            };
            if let Some(lbl) = mouse_label {
                let mut row = modifier_chips(mods, snap.icon_symbols);
                row.push(KeyChip {
                    label: lbl,
                    is_mod: false,
                });
                chips = Some(row);
            }
        }
    }

    let Some(chips) = chips else {
        return;
    };

    if snap.lock_skip_fullscreen && crate::display::foreground_is_fullscreen() {
        return;
    }
    if snap.password_safe && foreground_is_password_context(force_uia_refresh) {
        return;
    }

    push_and_show_with_limits(chips, snap.max_history, snap.duration_ms);
}

/// Pushes a keystroke entry (merging consecutive repeats within 900ms) and
/// presents the desktop Keystroke HUD. Also called from the preview button.
pub fn push_and_show(chips: Vec<KeyChip>, cfg: &candykit_core::schema::AppConfig) {
    push_and_show_with_limits(
        chips,
        cfg.hud.key_cast.max_history,
        cfg.hud.key_cast.duration_ms,
    );
}

fn push_and_show_with_limits(chips: Vec<KeyChip>, max_history: i32, duration_ms: i32) {
    let now = Instant::now();
    let max_hist = max_history.clamp(core_kh::MAX_HISTORY_MIN, core_kh::MAX_HISTORY_MAX) as usize;
    let duration_ms = duration_ms.clamp(core_kh::DURATION_MS_MIN, core_kh::DURATION_MS_MAX) as u128;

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
