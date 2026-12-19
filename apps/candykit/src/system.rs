//! System integration: global hotkeys (Ctrl+Win+Shift+S sleep,
//! Win+Shift+L lock, Win+Shift+N toggle Stay Awake, Win+Shift+D manual
//! day/night switch), the autostart registration and its startup repair,
//! and the cached Windows build number.

use std::sync::{LazyLock, Mutex};

use candykit_platform::hotkeys::{HotkeyBinding, HotkeyRegistry};

static HOTKEYS: LazyLock<Mutex<HotkeyRegistry>> =
    LazyLock::new(|| Mutex::new(HotkeyRegistry::new()));

const SYSTEM_HOTKEYS: [(&str, &str); 4] = [
    ("sleep", "Ctrl+Win+Shift+S"),
    ("lock", "Win+Shift+L"),
    ("stay_awake", "Win+Shift+N"),
    ("theme_switch", "Win+Shift+D"),
];

/// The built-in system actions this binary can execute (the whitelist
/// behind `main::try_system_action`).
pub const SYSTEM_ACTIONS: [&str; 7] = [
    candykit_core::automation::ACTION_LOCK,
    candykit_core::automation::ACTION_SLEEP,
    candykit_core::automation::ACTION_HIBERNATE,
    candykit_core::automation::ACTION_SHUTDOWN,
    candykit_core::automation::ACTION_RESTART,
    candykit_core::automation::ACTION_SCREEN_OFF,
    candykit_core::automation::ACTION_LOGOFF,
];

/// Registers built-in system hotkeys on the calling thread (must own the hidden window).
pub fn register_all() -> Vec<&'static str> {
    let hwnd = crate::hwnd(&crate::HIDDEN);
    let mut reg = crate::runtime::lock(&HOTKEYS);
    let mut failed = Vec::new();
    for (action, spec) in SYSTEM_HOTKEYS {
        if reg.set_binding(hwnd, "system", action, spec).is_err() {
            failed.push(spec);
        }
    }
    failed
}

pub fn unregister_all() {
    let hwnd = crate::hwnd(&crate::HIDDEN);
    let mut reg = crate::runtime::lock(&HOTKEYS);
    for (action, _) in SYSTEM_HOTKEYS {
        reg.unregister(
            hwnd,
            &HotkeyBinding {
                module_id: "system".to_string(),
                action_id: action.to_string(),
            },
        );
    }
}

/// Registers or replaces a module-scoped hotkey on the shared registry.
pub fn set_hotkey(module_id: &str, action_id: &str, spec: &str) -> Result<(), String> {
    let hwnd = crate::hwnd(&crate::HIDDEN);
    crate::runtime::lock(&HOTKEYS).set_binding(hwnd, module_id, action_id, spec)
}

/// Unregisters a module-scoped hotkey from the shared registry.
pub fn unregister_hotkey(module_id: &str, action_id: &str) {
    let hwnd = crate::hwnd(&crate::HIDDEN);
    crate::runtime::lock(&HOTKEYS).unregister(
        hwnd,
        &HotkeyBinding {
            module_id: module_id.to_string(),
            action_id: action_id.to_string(),
        },
    );
}

/// Resolves a Win32 `WM_HOTKEY` ID to `(module_id, action_id)`.
pub fn resolve_hotkey(id: i32) -> Option<(String, String)> {
    crate::runtime::lock(&HOTKEYS)
        .resolve(id)
        .map(|b| (b.module_id.clone(), b.action_id.clone()))
}

// ---- Autostart --------------------------------------------------------

use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, KEY_WRITE, REG_OPTION_NON_VOLATILE,
    REG_SZ, RegCloseKey, RegCreateKeyExW, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW,
    RegSetValueExW,
};
use windows::core::PCWSTR;

const VALUE_NAME: &str = "CandyKit";
const SUBKEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";

use crate::wide;

fn extract_registered_exe(command: &str) -> String {
    command
        .strip_prefix('"')
        .and_then(|rest| rest.split_once('"'))
        .map(|(target, _)| target.to_string())
        .unwrap_or_else(|| command.split_whitespace().next().unwrap_or("").to_string())
}

unsafe fn query_run_value(key: HKEY, value_name: &str) -> Result<Option<String>, String> {
    unsafe {
        let mut size = 0;
        let name = wide(value_name);
        let mut kind = windows::Win32::System::Registry::REG_VALUE_TYPE::default();
        let status = RegQueryValueExW(
            key,
            PCWSTR(name.as_ptr()),
            None,
            Some(&mut kind),
            None,
            Some(&mut size),
        );
        if status == ERROR_FILE_NOT_FOUND {
            return Ok(None);
        }
        if status != ERROR_SUCCESS || kind != REG_SZ || size > 128 * 1024 {
            crate::log_line("autostart registration is damaged; rewriting it");
            return Ok(Some(String::new()));
        }
        let mut data = vec![0u8; size as usize];
        let status = RegQueryValueExW(
            key,
            PCWSTR(name.as_ptr()),
            None,
            None,
            Some(data.as_mut_ptr()),
            Some(&mut size),
        );
        if status != ERROR_SUCCESS || !size.is_multiple_of(2) {
            crate::log_line("autostart registration is unreadable; rewriting it");
            return Ok(Some(String::new()));
        }
        data.truncate(size as usize);
        Ok(Some(String::from_utf16_lossy(
            &data
                .as_chunks::<2>()
                .0
                .iter()
                .map(|b| u16::from_le_bytes([b[0], b[1]]))
                .take_while(|c| *c != 0)
                .collect::<Vec<_>>(),
        )))
    }
}

unsafe fn delete_run_value(value_name: &str) -> bool {
    unsafe {
        let subkey = wide(SUBKEY);
        let name = wide(value_name);
        let mut hkey = HKEY::default();
        let opened = RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey.as_ptr()),
            None,
            KEY_WRITE,
            &mut hkey,
        );
        if opened != ERROR_SUCCESS {
            return opened == ERROR_FILE_NOT_FOUND;
        }
        let result = RegDeleteValueW(hkey, PCWSTR(name.as_ptr()));
        let _ = RegCloseKey(hkey);
        result == ERROR_SUCCESS || result == ERROR_FILE_NOT_FOUND
    }
}

pub fn autostart_is_enabled() -> bool {
    unsafe {
        let subkey = wide(SUBKEY);
        let mut hkey = HKEY::default();
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey.as_ptr()),
            None,
            KEY_READ,
            &mut hkey,
        ) != ERROR_SUCCESS
        {
            return false;
        }
        let name = wide(VALUE_NAME);
        let mut size: u32 = 0;
        let present = RegQueryValueExW(
            hkey,
            PCWSTR(name.as_ptr()),
            None,
            None,
            None,
            Some(&mut size),
        ) == ERROR_SUCCESS;
        let _ = RegCloseKey(hkey);
        present
    }
}

/// Repairs an existing `CandyKit` autostart entry if the EXE moved; never opts
/// the user into autostart.
pub fn autostart_ensure_current() -> Result<(), String> {
    unsafe {
        let mut key = HKEY::default();
        let opened = RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(wide(SUBKEY).as_ptr()),
            None,
            KEY_READ,
            &mut key,
        );
        if opened == ERROR_FILE_NOT_FOUND {
            return Ok(());
        }
        if opened != ERROR_SUCCESS {
            return Err(format!("open autostart: {}", opened.0));
        }
        let result = (|| {
            let path = std::env::current_exe()
                .map_err(|e| e.to_string())?
                .to_string_lossy()
                .into_owned();
            // Delete-only cleanup of a stale retired `IdleTrigger` Run value
            // when it points to a missing binary or to this EXE.
            if let Ok(Some(old_cmd)) = query_run_value(key, "IdleTrigger") {
                let old_path = extract_registered_exe(&old_cmd);
                if old_path.is_empty()
                    || old_path.eq_ignore_ascii_case(&path)
                    || !std::path::Path::new(&old_path).exists()
                {
                    let _ = delete_run_value("IdleTrigger");
                }
            }
            let Some(cur_cmd) = query_run_value(key, VALUE_NAME)? else {
                return Ok(());
            };
            let expected = format!("\"{path}\" --minimized");
            if cur_cmd != expected {
                let registered_path = extract_registered_exe(&cur_cmd);
                if !registered_path.is_empty()
                    && !registered_path.eq_ignore_ascii_case(&path)
                    && std::path::Path::new(&registered_path).exists()
                {
                    crate::log_line(&format!(
                        "autostart points at another existing copy; left as registered: {registered_path}"
                    ));
                    return Ok(());
                }
                if !autostart_enable(&path) {
                    return Err("could not update autostart registration".into());
                }
            }
            Ok(())
        })();
        let _ = RegCloseKey(key);
        result
    }
}

pub fn autostart_enable(exe_path: &str) -> bool {
    if exe_path.is_empty() || exe_path.contains(['\0', '"']) {
        return false;
    }
    unsafe {
        let subkey = wide(SUBKEY);
        let name = wide(VALUE_NAME);
        let mut hkey = HKEY::default();
        if RegCreateKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey.as_ptr()),
            None,
            PCWSTR::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_WRITE,
            None,
            &mut hkey,
            None,
        ) != ERROR_SUCCESS
        {
            return false;
        }
        let value: Vec<u8> = format!("\"{exe_path}\" --minimized")
            .encode_utf16()
            .chain([0])
            .flat_map(|c| c.to_le_bytes())
            .collect();
        let ok = RegSetValueExW(hkey, PCWSTR(name.as_ptr()), None, REG_SZ, Some(&value))
            == ERROR_SUCCESS;
        let _ = RegCloseKey(hkey);
        ok
    }
}

pub fn autostart_disable() -> bool {
    unsafe { delete_run_value(VALUE_NAME) }
}
/// Windows 11 client only; newer Server builds do not use its menu switch.
pub fn is_windows_11() -> bool {
    static CLIENT: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    windows_build() >= 22000
        && *CLIENT.get_or_init(|| {
            crate::reg::read_sz(
                HKEY_LOCAL_MACHINE,
                "SYSTEM\\CurrentControlSet\\Control\\ProductOptions",
                Some("ProductType"),
                true,
            )
            .is_some_and(|product| product.eq_ignore_ascii_case("WinNT"))
        })
}

/// OS build from the machine registry; HKCU does not contain this version key.
pub fn windows_build() -> u32 {
    static BUILD: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    *BUILD.get_or_init(|| {
        crate::reg::read_sz(
            HKEY_LOCAL_MACHINE,
            "SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion",
            Some("CurrentBuildNumber"),
            true,
        )
        .and_then(|build| build.parse().ok())
        .unwrap_or(0)
    })
}
