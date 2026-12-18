//! Read-only static scanner, non-destructive HKCU/SendTo toggle engine, and
//! single-shot UAC batch helper for Windows Context Menu Management.
//!
//! Safety redline: NEVER loads third-party COM DLLs in-process; all inspection
//! is strictly read-only registry + filesystem path checks.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::ffi::OsString;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};

use candykit_core::ctx_catalog::{self as cat, DisplayMode, EntryKind, RiskLevel, SceneFilter};
use windows::Win32::Foundation::{CloseHandle, ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
use windows::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_HIDDEN, GetFileAttributesW, INVALID_FILE_ATTRIBUTES, SetFileAttributesW,
};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CLASSES_ROOT, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, KEY_SET_VALUE,
    KEY_WOW64_64KEY, KEY_WRITE, REG_BINARY, REG_OPTION_NON_VOLATILE, REG_SZ, RegCloseKey,
    RegCreateKeyExW, RegDeleteTreeW, RegDeleteValueW, RegEnumKeyExW, RegEnumValueW, RegOpenKeyExW,
    RegQueryInfoKeyW, RegQueryValueExW, RegRenameKey, RegSetValueExW,
};
use windows::Win32::System::Threading::{GetExitCodeProcess, INFINITE, WaitForSingleObject};
use windows::Win32::UI::Shell::{
    SEE_MASK_NOCLOSEPROCESS, SHCNE_ASSOCCHANGED, SHCNF_IDLIST, SHChangeNotify, SHELLEXECUTEINFOW,
    ShellExecuteExW,
};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::PCWSTR;

use super::inspect;
use crate::wide;

const BLOCKED_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Shell Extensions\\Blocked";
const APPMODEL_PACKAGES_KEY: &str = "Software\\Classes\\Local Settings\\Software\\Microsoft\\Windows\\CurrentVersion\\AppModel\\Repository\\Packages";

#[derive(Clone)]
pub struct ManagedEntry {
    pub id: String,
    pub title: String,
    pub default_title: String,
    pub raw_key: String,
    pub file_desc: String,
    pub pkg_family: String,
    pub icon: Option<cpui::Bitmap>,
    pub icon_light_glyph: bool,
    pub icon_dark_glyph: bool,
    pub kind: EntryKind,
    pub scenes: Vec<SceneFilter>,
    pub is_hklm: bool,
    pub is_builtin: bool,
    pub broken: bool,
    pub supports_shift: bool,
    pub publisher: String,
    pub clsid: String,
    pub reg_path: String,
    pub subkey_rel: String,
    /// Exact `(is_hklm, subkey_rel)` registry keys to delete when removing this
    /// entry (empty for non-deletable Win11 Modern / SendTo / ShellNew entries;
    /// multi-scene deduplicated `ShellEx` entries hold all their scene keys).
    pub delete_keys: Vec<(bool, String)>,
    pub target_path: String,
    pub risk: RiskLevel,
    pub mode: DisplayMode,
    pub default_mode: DisplayMode,
}

impl ManagedEntry {
    /// Returns true if this `ShellNew` entry was created by CandyKit.
    pub fn is_custom_shellnew(&self) -> bool {
        self.kind == EntryKind::ShellNew && self.pkg_family == "candykit_custom"
    }
}

#[derive(Clone, Debug)]
pub struct PendingHklmPatch {
    pub id: String,
    pub subkey_rel: String,
    pub mode: DisplayMode,
    pub title: String,
    pub default_title: String,
    pub is_shell_new: bool,
}

// ---- Low-level Registry Helpers --------------------------------------------

fn open_key(root: HKEY, path: &str, write: bool) -> Option<HKEY> {
    let mut hkey = HKEY::default();
    let access = if write {
        KEY_READ | KEY_WRITE | KEY_WOW64_64KEY
    } else {
        KEY_READ | KEY_WOW64_64KEY
    };
    let status =
        unsafe { RegOpenKeyExW(root, PCWSTR(wide(path).as_ptr()), None, access, &mut hkey) };
    (status == ERROR_SUCCESS).then_some(hkey)
}

fn create_key(root: HKEY, path: &str) -> Option<HKEY> {
    let mut hkey = HKEY::default();
    let status = unsafe {
        RegCreateKeyExW(
            root,
            PCWSTR(wide(path).as_ptr()),
            None,
            None,
            REG_OPTION_NON_VOLATILE,
            KEY_READ | KEY_SET_VALUE | KEY_WOW64_64KEY,
            None,
            &mut hkey,
            None,
        )
    };
    (status == ERROR_SUCCESS).then_some(hkey)
}

fn value_exists(root: HKEY, path: &str, name: &str) -> bool {
    let Some(hkey) = open_key(root, path, false) else {
        return false;
    };
    let status =
        unsafe { RegQueryValueExW(hkey, PCWSTR(wide(name).as_ptr()), None, None, None, None) };
    unsafe {
        let _ = RegCloseKey(hkey);
    }
    status == ERROR_SUCCESS
}

fn set_sz(root: HKEY, path: &str, name: &str, value: &str) -> Result<(), String> {
    let hkey = create_key(root, path).ok_or_else(|| format!("cannot open/create {path}"))?;
    let wval = wide(value);
    let bytes = unsafe { std::slice::from_raw_parts(wval.as_ptr() as *const u8, wval.len() * 2) };
    let status =
        unsafe { RegSetValueExW(hkey, PCWSTR(wide(name).as_ptr()), None, REG_SZ, Some(bytes)) };
    unsafe {
        let _ = RegCloseKey(hkey);
    }
    if status == ERROR_SUCCESS {
        Ok(())
    } else {
        Err(format!("RegSetValueExW failed: {}", status.0))
    }
}

fn delete_value(root: HKEY, path: &str, name: &str) -> Result<(), String> {
    let Some(hkey) = open_key(root, path, true) else {
        return Ok(());
    };
    let status = unsafe { RegDeleteValueW(hkey, PCWSTR(wide(name).as_ptr())) };
    unsafe {
        let _ = RegCloseKey(hkey);
    }
    if status == ERROR_SUCCESS || status == ERROR_FILE_NOT_FOUND {
        Ok(())
    } else {
        Err(format!("RegDeleteValueW failed: {}", status.0))
    }
}

fn enum_subkeys(root: HKEY, path: &str) -> Vec<String> {
    let Some(hkey) = open_key(root, path, false) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut count = 0u32;
    let ok = unsafe {
        RegQueryInfoKeyW(
            hkey,
            None,
            None,
            None,
            Some(&mut count),
            None,
            None,
            None,
            None,
            None,
            None,
            None,
        ) == ERROR_SUCCESS
    };
    if ok {
        for idx in 0..count {
            let mut buf = [0u16; 256];
            let mut len = buf.len() as u32;
            let st = unsafe {
                RegEnumKeyExW(
                    hkey,
                    idx,
                    Some(windows::core::PWSTR(buf.as_mut_ptr())),
                    &mut len,
                    None,
                    None,
                    None,
                    None,
                )
            };
            if st == ERROR_SUCCESS && len > 0 {
                out.push(String::from_utf16_lossy(&buf[..len as usize]));
            }
        }
    }
    unsafe {
        let _ = RegCloseKey(hkey);
    }
    out
}

fn notify_assoc_changed() {
    unsafe {
        SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None);
    }
}

fn open_key_write_strict(root: HKEY, path: &str) -> Result<Option<HKEY>, String> {
    let mut hkey = HKEY::default();
    let status = unsafe {
        RegOpenKeyExW(
            root,
            PCWSTR(wide(path).as_ptr()),
            None,
            KEY_READ | KEY_WRITE | KEY_WOW64_64KEY,
            &mut hkey,
        )
    };
    if status == ERROR_SUCCESS {
        Ok(Some(hkey))
    } else if status == ERROR_FILE_NOT_FOUND {
        Ok(None)
    } else {
        Err(format!("RegOpenKeyExW({path}) failed: {}", status.0))
    }
}

/// Deletes `subkey` under `root` in the 64-bit registry view (`KEY_WOW64_64KEY`),
/// avoiding WOW6432Node redirection when running the x86 binary on x64 Windows.
fn delete_tree_wow64(root: HKEY, subkey: &str) -> Result<(), String> {
    let Some((parent_path, leaf)) = subkey.rsplit_once('\\') else {
        let st = unsafe { RegDeleteTreeW(root, PCWSTR(wide(subkey).as_ptr())) };
        return if st == ERROR_SUCCESS || st == ERROR_FILE_NOT_FOUND {
            Ok(())
        } else {
            Err(format!("RegDeleteTreeW failed: {}", st.0))
        };
    };
    let Some(parent) = open_key_write_strict(root, parent_path)? else {
        return Ok(());
    };
    let st = unsafe { RegDeleteTreeW(parent, PCWSTR(wide(leaf).as_ptr())) };
    unsafe {
        let _ = RegCloseKey(parent);
    }
    if st == ERROR_SUCCESS || st == ERROR_FILE_NOT_FOUND {
        Ok(())
    } else {
        Err(format!("RegDeleteTreeW failed: {}", st.0))
    }
}

/// Renames `parent_path\from_name` to `to_name` in the 64-bit registry view.
/// Removes any stale `to_name` target first so Windows Update recreations don't
/// block re-disabling with `ERROR_ALREADY_EXISTS`.
fn rename_key_wow64(
    root: HKEY,
    parent_path: &str,
    from_name: &str,
    to_name: &str,
) -> Result<(), String> {
    let Some(parent) = open_key_write_strict(root, parent_path)? else {
        return Ok(());
    };
    let w_from = wide(from_name);
    let w_to = wide(to_name);
    // Clear stale destination only if source actually exists.
    let mut probe = HKEY::default();
    let has_src = unsafe {
        RegOpenKeyExW(
            parent,
            PCWSTR(w_from.as_ptr()),
            None,
            KEY_READ | KEY_WOW64_64KEY,
            &mut probe,
        ) == ERROR_SUCCESS
    };
    if !has_src {
        unsafe {
            let _ = RegCloseKey(parent);
        }
        return Ok(());
    }
    unsafe {
        let _ = RegCloseKey(probe);
        let _ = RegDeleteTreeW(parent, PCWSTR(w_to.as_ptr()));
    }
    let st = unsafe { RegRenameKey(parent, PCWSTR(w_from.as_ptr()), PCWSTR(w_to.as_ptr())) };
    unsafe {
        let _ = RegCloseKey(parent);
    }
    if st == ERROR_SUCCESS || st == ERROR_FILE_NOT_FOUND {
        Ok(())
    } else {
        Err(format!("RegRenameKey failed: {}", st.0))
    }
}

fn read_blocked_set(root: HKEY) -> HashSet<String> {
    let Some(hkey) = open_key(root, BLOCKED_KEY, false) else {
        return HashSet::new();
    };
    let mut set = HashSet::new();
    let mut idx = 0u32;
    loop {
        let mut buf = [0u16; 128];
        let mut len = buf.len() as u32;
        let st = unsafe {
            RegEnumValueW(
                hkey,
                idx,
                Some(windows::core::PWSTR(buf.as_mut_ptr())),
                &mut len,
                None,
                None,
                None,
                None,
            )
        };
        if st != ERROR_SUCCESS {
            break;
        }
        let name = String::from_utf16_lossy(&buf[..len as usize]);
        if !name.is_empty() {
            set.insert(name.to_ascii_uppercase());
        }
        idx += 1;
    }
    unsafe {
        let _ = RegCloseKey(hkey);
    }
    set
}

fn blocked_clsids() -> (HashSet<String>, HashSet<String>) {
    (
        read_blocked_set(HKEY_CURRENT_USER),
        read_blocked_set(HKEY_LOCAL_MACHINE),
    )
}

fn clsid_exists(clsid: &str) -> bool {
    let p1 = format!("CLSID\\{clsid}");
    if let Some(h) = open_key(HKEY_CLASSES_ROOT, &p1, false) {
        unsafe {
            let _ = RegCloseKey(h);
        }
        return true;
    }
    let p2 = format!("SOFTWARE\\Classes\\PackagedCom\\ClassIndex\\{clsid}");
    if let Some(h) = open_key(HKEY_LOCAL_MACHINE, &p2, false) {
        unsafe {
            let _ = RegCloseKey(h);
        }
        return true;
    }
    false
}

fn clsid_inproc_dll(clsid: &str) -> String {
    let inproc = format!("CLSID\\{clsid}\\InprocServer32");
    if let Some(val) = crate::reg::read_sz(HKEY_CLASSES_ROOT, &inproc, None, true) {
        let trimmed = val.trim();
        if !trimmed.is_empty() {
            return trimmed.to_string();
        }
    }
    let local = format!("CLSID\\{clsid}\\LocalServer32");
    if let Some(val) = crate::reg::read_sz(HKEY_CLASSES_ROOT, &local, None, true)
        && let Some(exe) = extract_exe_from_command(&val)
    {
        return exe;
    }
    String::new()
}

fn clsid_default_icon(clsid: &str) -> String {
    let p = format!("CLSID\\{clsid}\\DefaultIcon");
    crate::reg::read_sz(HKEY_CLASSES_ROOT, &p, None, true).unwrap_or_default()
}

fn lookup_app_paths_exe(name: &str) -> Option<String> {
    if name.is_empty() {
        return None;
    }
    let sub = format!("SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\App Paths\\{name}.exe");
    for root in [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE] {
        if let Some(raw) = crate::reg::read_sz(root, &sub, None, true)
            && let Some(exe) = extract_exe_from_command(&raw)
            && Path::new(&exe).is_file()
        {
            return Some(exe);
        }
    }
    None
}

fn resolve_com_verb_clsid(root_key: HKEY, verb_rel: &str, cmd_rel: &str) -> Option<String> {
    for (sub, val_name) in [
        (verb_rel, "ExplorerCommandHandler"),
        (cmd_rel, "DelegateExecute"),
    ] {
        if let Some(raw) = crate::reg::read_sz(root_key, sub, Some(val_name), true) {
            let trimmed = raw.trim();
            if trimmed.starts_with('{') && trimmed.ends_with('}') {
                return Some(trimmed.to_string());
            }
        }
    }
    None
}

fn is_generic_container_dir(dir: &Path) -> bool {
    let Some(name) = dir.file_name().and_then(|n| n.to_str()) else {
        return true; // Drive root
    };
    matches!(
        name.to_ascii_lowercase().as_str(),
        "program files"
            | "program files (x86)"
            | "programdata"
            | "windows"
            | "users"
            | "appdata"
            | "local"
            | "roaming"
            | "locallow"
            | "common files"
            | "programs"
            | "system32"
            | "syswow64"
            | "winsxs"
            | "driverstore"
            | "filerepository"
    )
}

fn is_auxiliary_exe_name(stem_lower: &str) -> bool {
    stem_lower.starts_with("unins")
        || stem_lower.starts_with("uninstall")
        || stem_lower.starts_with("setup")
        || stem_lower.starts_with("install")
        || stem_lower.starts_with("update")
        || stem_lower.starts_with("crash")
        || stem_lower.starts_with("bugreport")
        || stem_lower.starts_with("vc_redist")
        || stem_lower.starts_with("elevate")
        || stem_lower.ends_with("uninstall")
        || stem_lower.ends_with("uninstaller")
        || stem_lower.ends_with("updater")
        || stem_lower.ends_with("crashhandler")
        || stem_lower.ends_with("helper")
}

/// For third-party COM shell DLLs without embedded icon resources (e.g.
/// `...\MI\HyperConnect\2.0.5.610\resources\native-interconnect\win32\MiDropShellExt.dll`
/// or `...\BaiduNetdisk\sysres\YunShellCommand64.dll`), walks up to 4 ancestor
/// directories (stopping at generic system/container roots) and checks `App Paths`
/// for the host application's `.exe` strictly read-only.
fn find_nearby_app_exe(
    dll_path: &str,
    hint_name: &str,
    cache: &mut HashMap<String, Option<cpui::Bitmap>>,
) -> Option<cpui::Bitmap> {
    let p = Path::new(dll_path);
    let lower = dll_path.to_ascii_lowercase();
    if lower.contains("\\windows\\system32\\")
        || lower.contains("\\windows\\syswow64\\")
        || lower.contains("\\windows\\winsxs\\")
    {
        return None;
    }
    let hint_clean: String = hint_name
        .trim()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
        .collect();

    let mut ancestor_dirs: Vec<PathBuf> = Vec::new();
    let mut dir_names: Vec<String> = Vec::new();
    if p.is_absolute() {
        let mut cur = p.parent();
        for _ in 0..5 {
            let Some(d) = cur else {
                break;
            };
            if is_generic_container_dir(d) {
                break;
            }
            if let Some(name) = d.file_name().and_then(|n| n.to_str()) {
                dir_names.push(name.to_string());
            }
            ancestor_dirs.push(d.to_path_buf());
            cur = d.parent();
        }
    }

    // Pass 1: Direct name match (`<dir_name>.exe`, `<parent_name>.exe`, `<hint>.exe`)
    // across all ancestor directories (catches `HyperConnect\2.0.5.610\hyperConnect.exe`).
    for dir in &ancestor_dirs {
        for name in dir_names.iter().chain(std::iter::once(&hint_clean)) {
            if name.is_empty() {
                continue;
            }
            let cand = dir.join(format!("{name}.exe"));
            if cand.is_file()
                && let Some(bmp) = inspect::extract_icon_from_spec(&cand.to_string_lossy(), cache)
            {
                return Some(bmp);
            }
        }
    }

    // Pass 2: Pick the primary non-auxiliary `.exe` with an embedded icon in any
    // ancestor directory (deepest app root first).
    for dir in &ancestor_dirs {
        let Ok(read) = std::fs::read_dir(dir) else {
            continue;
        };
        let mut fallback: Option<PathBuf> = None;
        for entry in read.flatten().take(32) {
            let ep = entry.path();
            if !ep.is_file()
                || !ep
                    .extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case("exe"))
            {
                continue;
            }
            let stem = ep
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            if stem.is_empty() || is_auxiliary_exe_name(&stem) {
                continue;
            }
            let matches_dir = dir_names.iter().any(|d| {
                d.to_ascii_lowercase().contains(&stem) || stem.contains(&d.to_ascii_lowercase())
            });
            if matches_dir
                && let Some(bmp) = inspect::extract_icon_from_spec(&ep.to_string_lossy(), cache)
            {
                return Some(bmp);
            }
            if fallback.is_none() {
                fallback = Some(ep);
            }
        }
        if let Some(ep) = fallback
            && let Some(bmp) = inspect::extract_icon_from_spec(&ep.to_string_lossy(), cache)
        {
            return Some(bmp);
        }
    }

    // Pass 3: Windows `App Paths` registry lookup.
    if let Some(exe) = lookup_app_paths_exe(&hint_clean)
        && let Some(bmp) = inspect::extract_icon_from_spec(&exe, cache)
    {
        return Some(bmp);
    }
    for name in dir_names {
        let clean: String = name
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
            .collect();
        if let Some(exe) = lookup_app_paths_exe(&clean)
            && let Some(bmp) = inspect::extract_icon_from_spec(&exe, cache)
        {
            return Some(bmp);
        }
    }
    None
}

fn find_msix_fallback_icon(
    clsid: &str,
    pkg_roots: &[(String, String)],
    cache: &mut HashMap<String, Option<cpui::Bitmap>>,
) -> Option<cpui::Bitmap> {
    let prefix = match clsid.to_ascii_uppercase().as_str() {
        // NVIDIA Control Panel DCH shell extension (`nvshext.dll` in DriverStore has no icon;
        // its icon lives in the companion `NVIDIACorp.NVIDIAControlPanel` MSIX package).
        "{3D1975AF-48C6-4F8E-A182-BE0E08FA86A9}" => "NVIDIACorp.NVIDIAControlPanel",
        _ => return None,
    };
    let (_, root_folder) = pkg_roots
        .iter()
        .find(|(full, _)| full.starts_with(prefix))?;
    let logo = inspect::resolve_appx_logo_for_package(root_folder)?;
    inspect::load_png_icon(&logo, cache)
}

fn extract_clsid_icon(
    clsid: &str,
    server_bin: &str,
    hint: &str,
    pkg_roots: &[(String, String)],
    cache: &mut HashMap<String, Option<cpui::Bitmap>>,
) -> Option<cpui::Bitmap> {
    if !clsid.is_empty() {
        let default_icon = clsid_default_icon(clsid);
        if !default_icon.is_empty()
            && let Some(bmp) = inspect::extract_icon_from_spec(&default_icon, cache)
        {
            return Some(bmp);
        }
    }
    inspect::extract_icon_from_spec(server_bin, cache)
        .or_else(|| find_nearby_app_exe(server_bin, hint, cache))
        .or_else(|| find_msix_fallback_icon(clsid, pkg_roots, cache))
}

fn extract_exe_from_command(cmd: &str) -> Option<String> {
    let trimmed = cmd.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Some(rest) = trimmed.strip_prefix('"') {
        return rest.split('"').next().map(str::to_string);
    }
    if Path::new(trimmed).exists() {
        return Some(trimmed.to_string());
    }
    // Unquoted paths with spaces (e.g. `C:\Program Files\App\tool.exe %1`):
    // progressively join tokens up to an existing file or executable extension.
    let mut candidate = String::new();
    for tok in trimmed.split_whitespace() {
        if !candidate.is_empty() {
            candidate.push(' ');
        }
        candidate.push_str(tok);
        let lower = candidate.to_ascii_lowercase();
        let has_exec_ext = [
            ".exe", ".dll", ".bat", ".cmd", ".com", ".msc", ".vbs", ".ps1", ".cpl",
        ]
        .iter()
        .any(|ext| lower.ends_with(ext));
        if Path::new(&candidate).exists() || has_exec_ext {
            return Some(candidate);
        }
    }
    trimmed.split_whitespace().next().map(str::to_string)
}

fn is_file_broken(raw_file: &str) -> bool {
    let expanded = crate::reg::expand_env_vars(raw_file.trim().trim_matches('"').trim());
    let trimmed = expanded.trim();
    if trimmed.is_empty()
        || trimmed.contains('%')
        || !trimmed.contains('\\')
        || trimmed.contains("WindowsApps")
    {
        return false;
    }
    let p = Path::new(trimmed);
    p.is_absolute() && !p.exists()
}

fn is_path_broken(raw_path: &str) -> bool {
    let Some(exe) = extract_exe_from_command(raw_path) else {
        return false;
    };
    is_file_broken(&exe)
}

fn sendto_dir() -> Option<PathBuf> {
    std::env::var_os("APPDATA").map(|app| PathBuf::from(app).join("Microsoft\\Windows\\SendTo"))
}

fn read_desktop_ini_localized_names(dir: &Path) -> HashMap<String, String> {
    let mut map = HashMap::new();
    let ini = dir.join("desktop.ini");
    let Ok(bytes) = std::fs::read(&ini) else {
        return map;
    };
    let text = if bytes.starts_with(&[0xFF, 0xFE]) {
        let u16s: Vec<u16> = bytes[2..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        String::from_utf16_lossy(&u16s)
    } else if bytes.starts_with(&[0xFE, 0xFF]) {
        let u16s: Vec<u16> = bytes[2..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_be_bytes([c[0], c[1]]))
            .collect();
        String::from_utf16_lossy(&u16s)
    } else {
        String::from_utf8_lossy(&bytes).into_owned()
    };
    let mut in_section = false;
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            in_section = trimmed.eq_ignore_ascii_case("[LocalizedFileNames]");
            continue;
        }
        if !in_section {
            continue;
        }
        if let Some((k, v)) = trimmed.split_once('=')
            && let Some(resolved) = inspect::resolve_indirect_string(v.trim())
        {
            map.insert(k.trim().to_ascii_lowercase(), resolved);
        }
    }
    map
}

fn is_file_hidden(path: &Path) -> bool {
    let attrs = unsafe { GetFileAttributesW(PCWSTR(wide(&path.to_string_lossy()).as_ptr())) };
    attrs != INVALID_FILE_ATTRIBUTES && (attrs & FILE_ATTRIBUTE_HIDDEN.0) != 0
}

fn set_file_hidden(path: &Path, hidden: bool) -> Result<(), String> {
    let w = wide(&path.to_string_lossy());
    let attrs = unsafe { GetFileAttributesW(PCWSTR(w.as_ptr())) };
    if attrs == INVALID_FILE_ATTRIBUTES {
        return Err("File not found".into());
    }
    let next = if hidden {
        attrs | FILE_ATTRIBUTE_HIDDEN.0
    } else {
        attrs & !FILE_ATTRIBUTE_HIDDEN.0
    };
    unsafe {
        SetFileAttributesW(
            PCWSTR(w.as_ptr()),
            windows::Win32::Storage::FileSystem::FILE_FLAGS_AND_ATTRIBUTES(next),
        )
    }
    .map_err(|e| e.to_string())
}

// ---- Public Scanner --------------------------------------------------------

pub fn scan_all(chinese: bool) -> Vec<ManagedEntry> {
    let (blocked_hkcu, blocked_hklm) = blocked_clsids();
    let mut entries = Vec::new();
    let mut seen_clsids: BTreeMap<String, usize> = BTreeMap::new();
    let mut icon_cache: HashMap<String, Option<cpui::Bitmap>> = HashMap::new();

    let mut pkg_roots = Vec::new();
    for full_name in enum_subkeys(HKEY_CURRENT_USER, APPMODEL_PACKAGES_KEY) {
        let p_rel = format!("{APPMODEL_PACKAGES_KEY}\\{full_name}");
        if let Some(root_folder) =
            crate::reg::read_sz(HKEY_CURRENT_USER, &p_rel, Some("PackageRootFolder"), true)
            && !root_folder.is_empty()
        {
            pkg_roots.push((full_name, root_folder));
        }
    }

    // 1A. Dynamic Win11 Modern Menu entries via AppModel\Repository\Packages + AppxManifest.xml
    if crate::system::is_windows_11() {
        for item in inspect::scan_win11_modern_packages(&pkg_roots) {
            let upper = item.clsid.to_ascii_uppercase();
            if seen_clsids.contains_key(&upper) {
                continue;
            }
            let in_hklm_block = blocked_hklm.contains(&upper);
            let is_blocked = blocked_hkcu.contains(&upper) || in_hklm_block;
            let known = cat::lookup_clsid(&item.clsid);
            let title = if let Some(k) = known {
                if chinese { k.title_zh } else { k.title_en }.to_string()
            } else {
                item.title.clone()
            };
            let pe = inspect::read_pe_version_info(&item.target_path);
            let icon =
                inspect::extract_icon_from_spec(&item.target_path, &mut icon_cache).or_else(|| {
                    item.logo_path
                        .as_deref()
                        .and_then(|p| inspect::load_png_icon(p, &mut icon_cache))
                });
            let (icon_light_glyph, icon_dark_glyph) = icon
                .as_ref()
                .map_or((false, false), inspect::classify_icon_luma);
            let idx = entries.len();
            entries.push(ManagedEntry {
                id: format!("modern:{upper}"),
                title: title.clone(),
                default_title: title,
                raw_key: item.pkg_family.clone(),
                file_desc: pe.file_desc,
                pkg_family: item.pkg_family,
                icon,
                icon_light_glyph,
                icon_dark_glyph,
                kind: EntryKind::Modern,
                scenes: item.scenes,
                is_hklm: in_hklm_block,
                is_builtin: known.map_or(item.is_builtin, |k| k.is_builtin),
                broken: !item.target_path.is_empty() && is_file_broken(&item.target_path),
                supports_shift: false,
                publisher: if !item.publisher.is_empty() {
                    item.publisher
                } else {
                    known
                        .map(|k| k.publisher.to_string())
                        .unwrap_or_else(|| pe.company_name)
                },
                clsid: item.clsid.clone(),
                reg_path: if in_hklm_block {
                    format!("HKLM\\{BLOCKED_KEY}")
                } else {
                    format!("HKCU\\{BLOCKED_KEY}")
                },
                subkey_rel: item.clsid,
                delete_keys: Vec::new(),
                target_path: item.target_path,
                risk: known.map_or(RiskLevel::Low, |k| k.risk),
                mode: if is_blocked {
                    DisplayMode::Disabled
                } else {
                    DisplayMode::Normal
                },
                default_mode: DisplayMode::Normal,
            });
            seen_clsids.insert(upper, idx);
        }
    }

    // 1B. Known Win11 Modern Menu entries fallback (present on this machine or already blocked)
    for known in cat::KNOWN_CLSIDS {
        if !known.is_modern {
            continue;
        }
        let upper = known.clsid.to_ascii_uppercase();
        if seen_clsids.contains_key(&upper) {
            continue;
        }
        let in_hklm_block = blocked_hklm.contains(&upper);
        let is_blocked = blocked_hkcu.contains(&upper) || in_hklm_block;
        if !is_blocked && !clsid_exists(known.clsid) {
            continue;
        }
        let title = if chinese {
            known.title_zh
        } else {
            known.title_en
        };
        let dll = clsid_inproc_dll(known.clsid);
        let pe = inspect::read_pe_version_info(&dll);
        let icon = extract_clsid_icon(known.clsid, &dll, title, &pkg_roots, &mut icon_cache);
        let (icon_light_glyph, icon_dark_glyph) = icon
            .as_ref()
            .map_or((false, false), inspect::classify_icon_luma);
        let idx = entries.len();
        entries.push(ManagedEntry {
            id: format!("modern:{}", upper),
            title: title.to_string(),
            default_title: title.to_string(),
            raw_key: known.publisher.to_string(),
            file_desc: pe.file_desc,
            pkg_family: known.publisher.to_string(),
            icon,
            icon_light_glyph,
            icon_dark_glyph,
            kind: EntryKind::Modern,
            scenes: known.scenes.to_vec(),
            is_hklm: in_hklm_block,
            is_builtin: known.is_builtin,
            broken: !dll.is_empty() && is_file_broken(&dll),
            supports_shift: false,
            publisher: known.publisher.to_string(),
            clsid: known.clsid.to_string(),
            reg_path: if in_hklm_block {
                format!("HKLM\\{BLOCKED_KEY}")
            } else {
                format!("HKCU\\{BLOCKED_KEY}")
            },
            subkey_rel: known.clsid.to_string(),
            delete_keys: Vec::new(),
            target_path: if dll.is_empty() {
                known.publisher.to_string()
            } else {
                dll
            },
            risk: known.risk,
            mode: if is_blocked {
                DisplayMode::Disabled
            } else {
                DisplayMode::Normal
            },
            default_mode: DisplayMode::Normal,
        });
        seen_clsids.insert(upper, idx);
    }

    // 2. Classic Static Verbs (HKCU & HKLM across 8 orthogonal roots)
    for (root_key, prefix_name, base_rel, is_hklm) in [
        (HKEY_CURRENT_USER, "HKCU", "Software\\Classes", false),
        (HKEY_LOCAL_MACHINE, "HKLM", "SOFTWARE\\Classes", true),
    ] {
        for (scene_root, scene) in cat::CLASSIC_SCENE_ROOTS {
            let shell_rel = format!("{base_rel}\\{scene_root}\\shell");
            for verb in enum_subkeys(root_key, &shell_rel) {
                if cat::is_candykit_owned_key(&verb) {
                    continue;
                }
                let verb_rel = format!("{shell_rel}\\{verb}");
                let cmd_rel = format!("{verb_rel}\\command");
                let cmd = crate::reg::read_sz(root_key, &cmd_rel, None, true).unwrap_or_default();
                let icon_val = crate::reg::read_sz(root_key, &verb_rel, Some("Icon"), true)
                    .unwrap_or_default();
                let exe_path = extract_exe_from_command(&cmd).unwrap_or_default();
                let com_clsid = if exe_path.is_empty() {
                    resolve_com_verb_clsid(root_key, &verb_rel, &cmd_rel).unwrap_or_default()
                } else {
                    String::new()
                };
                let com_dll = if !com_clsid.is_empty() {
                    clsid_inproc_dll(&com_clsid)
                } else {
                    String::new()
                };
                let bin_path = if !exe_path.is_empty() {
                    exe_path.as_str()
                } else {
                    com_dll.as_str()
                };
                let pe = inspect::read_pe_version_info(bin_path);

                // 4-stage read-only display name resolution:
                // 1) MUIVerb / default via SHLoadIndirectString
                // 2) COMMON_ALIASES dictionary
                // 3) PE FileDescription / ProductName
                // 4) Raw registry key fallback
                let mui_raw = crate::reg::read_sz(root_key, &verb_rel, Some("MUIVerb"), true)
                    .unwrap_or_default();
                let def_raw =
                    crate::reg::read_sz(root_key, &verb_rel, None, true).unwrap_or_default();
                let alias = cat::lookup_alias(&verb, bin_path, chinese);
                let title = inspect::resolve_indirect_string(&mui_raw)
                    .or_else(|| inspect::resolve_indirect_string(&def_raw))
                    .or_else(|| alias.map(|(t, _)| t.to_string()))
                    .or_else(|| (!pe.file_desc.is_empty()).then(|| pe.file_desc.clone()))
                    .or_else(|| (!pe.product_name.is_empty()).then(|| pe.product_name.clone()))
                    .unwrap_or_else(|| verb.clone());

                let disabled = value_exists(root_key, &verb_rel, "LegacyDisable")
                    || value_exists(root_key, &verb_rel, "ProgrammaticAccessOnly")
                    || value_exists(root_key, &verb_rel, "HideBasedOnVelocityId");
                let shift_only = !disabled && value_exists(root_key, &verb_rel, "Extended");
                let mode = if disabled {
                    DisplayMode::Disabled
                } else if shift_only {
                    DisplayMode::ShiftOnly
                } else {
                    DisplayMode::Normal
                };
                let broken = if !cmd.is_empty() {
                    is_path_broken(&cmd)
                } else {
                    !com_dll.is_empty() && is_file_broken(&com_dll)
                };
                let builtin = cat::is_builtin_verb(&verb)
                    || bin_path
                        .to_ascii_lowercase()
                        .contains("\\windows\\system32\\");

                let exe_name = Path::new(bin_path)
                    .file_name()
                    .map(|f| f.to_string_lossy().to_string())
                    .filter(|s| !s.is_empty());
                let publisher = if builtin {
                    "Microsoft Windows".into()
                } else if !pe.company_name.is_empty() {
                    pe.company_name.clone()
                } else if let Some((_, pub_name)) = alias {
                    pub_name.into()
                } else if let Some(exe) = exe_name {
                    exe
                } else if chinese {
                    if is_hklm {
                        "系统注册表"
                    } else {
                        "当前用户"
                    }
                    .into()
                } else if is_hklm {
                    "System".into()
                } else {
                    "Current user".into()
                };

                let icon = if !icon_val.is_empty() {
                    inspect::extract_icon_from_spec(&icon_val, &mut icon_cache)
                } else {
                    None
                }
                .or_else(|| {
                    if !com_clsid.is_empty() {
                        extract_clsid_icon(
                            &com_clsid,
                            &com_dll,
                            &title,
                            &pkg_roots,
                            &mut icon_cache,
                        )
                    } else {
                        inspect::extract_icon_from_spec(bin_path, &mut icon_cache)
                    }
                });

                let (icon_light_glyph, icon_dark_glyph) = icon
                    .as_ref()
                    .map_or((false, false), inspect::classify_icon_luma);
                let target_path = if !cmd.is_empty() { cmd } else { com_dll };

                entries.push(ManagedEntry {
                    id: format!("classic:{prefix_name}:{scene_root}:{verb}"),
                    title: title.clone(),
                    default_title: title,
                    raw_key: verb,
                    file_desc: pe.file_desc,
                    pkg_family: String::new(),
                    icon,
                    icon_light_glyph,
                    icon_dark_glyph,
                    kind: EntryKind::Classic,
                    scenes: vec![scene],
                    is_hklm,
                    is_builtin: builtin,
                    broken,
                    supports_shift: true,
                    publisher,
                    clsid: com_clsid,
                    reg_path: format!("{prefix_name}\\{verb_rel}"),
                    delete_keys: vec![(is_hklm, verb_rel.clone())],
                    subkey_rel: verb_rel,
                    target_path,
                    risk: if broken {
                        RiskLevel::Medium
                    } else {
                        RiskLevel::Low
                    },
                    mode,
                    default_mode: DisplayMode::Normal,
                });
            }
        }
    }

    // 3. COM Shell Extensions (`shellex\ContextMenuHandlers`) — controlled via HKCU Blocked (zero UAC!)
    for (root_key, base_rel, handler_is_hklm) in [
        (HKEY_CURRENT_USER, "Software\\Classes", false),
        (HKEY_LOCAL_MACHINE, "SOFTWARE\\Classes", true),
    ] {
        for (scene_root, scene) in cat::CLASSIC_SCENE_ROOTS {
            let sx_rel = format!("{base_rel}\\{scene_root}\\shellex\\ContextMenuHandlers");
            for handler in enum_subkeys(root_key, &sx_rel) {
                if cat::is_candykit_owned_key(&handler) {
                    continue;
                }
                let h_rel = format!("{sx_rel}\\{handler}");
                let clsid = crate::reg::read_sz(root_key, &h_rel, None, true)
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| handler.clone());
                if !clsid.starts_with('{') || !clsid.ends_with('}') {
                    continue;
                }
                let upper = clsid.to_ascii_uppercase();
                if let Some(&existing_idx) = seen_clsids.get(&upper) {
                    let e = &mut entries[existing_idx];
                    if !e.scenes.contains(&scene) {
                        e.scenes.push(scene);
                        if e.scenes.len() > 1 {
                            e.risk = RiskLevel::Medium;
                        }
                    }
                    let key_pair = (handler_is_hklm, h_rel);
                    if !e.delete_keys.contains(&key_pair) {
                        e.delete_keys.push(key_pair);
                    }
                    continue;
                }
                let in_hklm_block = blocked_hklm.contains(&upper);
                let is_blocked = blocked_hkcu.contains(&upper) || in_hklm_block;
                let known = cat::lookup_clsid(&clsid);
                let dll = clsid_inproc_dll(&clsid);
                let pe = inspect::read_pe_version_info(&dll);
                let alias = cat::lookup_alias(&handler, &dll, chinese);
                let title = if let Some(k) = known {
                    if chinese { k.title_zh } else { k.title_en }.to_string()
                } else if let Some((t, _)) = alias {
                    t.to_string()
                } else if !pe.file_desc.is_empty() {
                    pe.file_desc.clone()
                } else if !pe.product_name.is_empty() {
                    pe.product_name.clone()
                } else {
                    handler.clone()
                };
                let publisher = known
                    .map(|k| k.publisher.to_string())
                    .or_else(|| (!pe.company_name.is_empty()).then(|| pe.company_name.clone()))
                    .or_else(|| alias.map(|(_, p)| p.to_string()))
                    .unwrap_or_else(|| {
                        if dll.to_ascii_lowercase().contains("\\windows\\system32") {
                            "Microsoft Windows".into()
                        } else {
                            "COM Shell Extension".into()
                        }
                    });
                let is_builtin = known.map(|k| k.is_builtin).unwrap_or_else(|| {
                    publisher == "Microsoft Windows"
                        || publisher.eq_ignore_ascii_case("Microsoft Corporation")
                });
                let icon = extract_clsid_icon(&clsid, &dll, &title, &pkg_roots, &mut icon_cache);
                let (icon_light_glyph, icon_dark_glyph) = icon
                    .as_ref()
                    .map_or((false, false), inspect::classify_icon_luma);
                let idx = entries.len();
                entries.push(ManagedEntry {
                    id: format!("shellex:{upper}"),
                    title: title.clone(),
                    default_title: title,
                    raw_key: handler.clone(),
                    file_desc: pe.file_desc,
                    pkg_family: String::new(),
                    icon,
                    icon_light_glyph,
                    icon_dark_glyph,
                    kind: EntryKind::ShellEx,
                    scenes: vec![scene],
                    is_hklm: in_hklm_block, // HKCU Blocked unless blocked in HKLM
                    is_builtin,
                    broken: !dll.is_empty() && is_file_broken(&dll),
                    supports_shift: false,
                    publisher,
                    clsid: clsid.clone(),
                    reg_path: format!(
                        "HKCR\\{scene_root}\\shellex\\ContextMenuHandlers\\{handler}"
                    ),
                    subkey_rel: clsid,
                    delete_keys: vec![(handler_is_hklm, h_rel)],
                    target_path: dll,
                    risk: known.map_or(RiskLevel::Low, |k| k.risk),
                    mode: if is_blocked {
                        DisplayMode::Disabled
                    } else {
                        DisplayMode::Normal
                    },
                    default_mode: DisplayMode::Normal,
                });
                seen_clsids.insert(upper, idx);
            }
        }
    }

    // 4. SendTo user folder (`%APPDATA%\Microsoft\Windows\SendTo`)
    // Primary disable mechanism is in-place `FILE_ATTRIBUTE_HIDDEN` (matches
    // ContextMenuManager without polluting Explorer with a visible `_Disabled`
    // subfolder); legacy `_Disabled` items are still scanned for compatibility.
    if let Some(dir) = sendto_dir() {
        let localized = read_desktop_ini_localized_names(&dir);
        let mut seen_sendto: HashSet<String> = HashSet::new();
        for (folder, legacy_disabled) in [(dir.clone(), false), (dir.join("_Disabled"), true)] {
            if let Ok(read) = std::fs::read_dir(&folder) {
                for item in read.flatten() {
                    let path = item.path();
                    if !path.is_file() {
                        continue;
                    }
                    let Some(fname) = path.file_name().and_then(|s| s.to_str()) else {
                        continue;
                    };
                    if fname.eq_ignore_ascii_case("desktop.ini") {
                        continue;
                    }
                    let fname_lower = fname.to_ascii_lowercase();
                    if !seen_sendto.insert(fname_lower.clone()) {
                        continue;
                    }
                    let disabled = legacy_disabled || is_file_hidden(&path);
                    let title = localized.get(&fname_lower).cloned().unwrap_or_else(|| {
                        path.file_stem()
                            .and_then(|s| s.to_str())
                            .unwrap_or(fname)
                            .to_string()
                    });
                    let path_str = path.to_string_lossy().to_string();
                    let icon = inspect::extract_icon_from_spec(&path_str, &mut icon_cache);
                    let (icon_light_glyph, icon_dark_glyph) = icon
                        .as_ref()
                        .map_or((false, false), inspect::classify_icon_luma);
                    entries.push(ManagedEntry {
                        id: format!("sendto:{fname_lower}"),
                        title: title.clone(),
                        default_title: title,
                        raw_key: fname.to_string(),
                        file_desc: String::new(),
                        pkg_family: String::new(),
                        icon,
                        icon_light_glyph,
                        icon_dark_glyph,
                        kind: EntryKind::SendTo,
                        scenes: vec![SceneFilter::SendTo],
                        is_hklm: false,
                        is_builtin: false,
                        broken: false,
                        supports_shift: false,
                        publisher: "SendTo".into(),
                        clsid: String::new(),
                        reg_path: path_str.clone(),
                        subkey_rel: fname.to_string(),
                        delete_keys: Vec::new(),
                        target_path: path_str,
                        risk: RiskLevel::Low,
                        mode: if disabled {
                            DisplayMode::Disabled
                        } else {
                            DisplayMode::Normal
                        },
                        default_mode: DisplayMode::Normal,
                    });
                }
            }
        }
    }

    // 5. ShellNew ("New" submenu) — scan all `.ext` keys under HKLM\SOFTWARE\Classes
    // (plus built-in baseline extensions) so third-party and user-added entries are
    // never missed. Checks both `<ext>\ShellNew` and `<ext>\<ProgID>\ShellNew`.
    let mut shellnew_exts: Vec<String> = Vec::new();
    let mut seen_exts: BTreeSet<String> = BTreeSet::new();
    for ext in [
        ".txt", ".bmp", ".rtf", ".zip", ".lnk", ".docx", ".xlsx", ".pptx", ".rar", ".7z", ".md",
        ".json", ".ps1",
    ] {
        if seen_exts.insert(ext.to_string()) {
            shellnew_exts.push(ext.to_string());
        }
    }
    for sub in enum_subkeys(HKEY_LOCAL_MACHINE, "SOFTWARE\\Classes") {
        if sub.starts_with('.') && sub.len() <= 16 {
            let low = sub.to_ascii_lowercase();
            if seen_exts.insert(low.clone()) {
                shellnew_exts.push(low);
            }
        }
    }
    // Fast-check `<ext>\ShellNew` first before opening UserChoice/ProgId keys on ~1,000+ extensions.
    for ext in &shellnew_exts {
        let ext = ext.as_str();
        let direct_parent = format!("SOFTWARE\\Classes\\{ext}");
        let direct_active = format!("{direct_parent}\\ShellNew");
        let direct_disabled = format!("{direct_parent}\\ShellNew_CandyKitDisabled");
        let mut found: Option<(String, String, bool)> = None;
        if let Some(h) = open_key(HKEY_LOCAL_MACHINE, &direct_active, false) {
            unsafe {
                let _ = RegCloseKey(h);
            }
            found = Some((direct_parent, direct_active, false));
        } else if let Some(h) = open_key(HKEY_LOCAL_MACHINE, &direct_disabled, false) {
            unsafe {
                let _ = RegCloseKey(h);
            }
            found = Some((direct_parent, direct_disabled, true));
        }

        let check_nested_progid = matches!(
            ext,
            ".docx"
                | ".xlsx"
                | ".pptx"
                | ".doc"
                | ".xls"
                | ".ppt"
                | ".rtf"
                | ".txt"
                | ".bmp"
                | ".zip"
                | ".lnk"
                | ".rar"
                | ".7z"
                | ".psd"
                | ".wps"
                | ".et"
                | ".dps"
        );
        if found.is_none() && !check_nested_progid {
            continue;
        }

        let user_choice_key = format!(
            "Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\FileExts\\{ext}\\UserChoice"
        );
        let prog_id =
            crate::reg::read_sz(HKEY_CURRENT_USER, &user_choice_key, Some("ProgId"), true)
                .filter(|s| !s.is_empty())
                .or_else(|| crate::reg::read_sz(HKEY_CLASSES_ROOT, ext, None, true))
                .unwrap_or_default();
        if found.is_none() {
            let default_prog_id =
                crate::reg::read_sz(HKEY_CLASSES_ROOT, ext, None, true).unwrap_or_default();
            let mut candidate_parents = Vec::new();
            if !default_prog_id.is_empty() {
                candidate_parents.push(format!("SOFTWARE\\Classes\\{ext}\\{default_prog_id}"));
            }
            if !prog_id.is_empty() && !prog_id.eq_ignore_ascii_case(&default_prog_id) {
                candidate_parents.push(format!("SOFTWARE\\Classes\\{ext}\\{prog_id}"));
            }
            for parent_rel in &candidate_parents {
                let active_rel = format!("{parent_rel}\\ShellNew");
                let disabled_rel = format!("{parent_rel}\\ShellNew_CandyKitDisabled");
                if let Some(h) = open_key(HKEY_LOCAL_MACHINE, &active_rel, false) {
                    unsafe {
                        let _ = RegCloseKey(h);
                    }
                    found = Some((parent_rel.clone(), active_rel, false));
                    break;
                } else if let Some(h) = open_key(HKEY_LOCAL_MACHINE, &disabled_rel, false) {
                    unsafe {
                        let _ = RegCloseKey(h);
                    }
                    found = Some((parent_rel.clone(), disabled_rel, true));
                    break;
                }
            }
        }
        let Some((parent_rel, found_rel, is_disabled)) = found else {
            continue;
        };
        let is_custom = value_exists(HKEY_LOCAL_MACHINE, &found_rel, "CandyKitCustom");
        let tpl_desc = if let Some(fname) =
            crate::reg::read_sz(HKEY_LOCAL_MACHINE, &found_rel, Some("FileName"), true)
                .filter(|s| !s.is_empty())
        {
            if chinese {
                format!("模板文件 ({fname})")
            } else {
                format!("Template ({fname})")
            }
        } else if value_exists(HKEY_LOCAL_MACHINE, &found_rel, "Command") {
            if chinese {
                "系统向导".into()
            } else {
                "System wizard".into()
            }
        } else if value_exists(HKEY_LOCAL_MACHINE, &found_rel, "Data") {
            if chinese {
                "预设文件头".into()
            } else {
                "Preset header".into()
            }
        } else if chinese {
            "空白文件".into()
        } else {
            "Blank file".into()
        };
        let custom_name =
            crate::reg::read_sz(HKEY_LOCAL_MACHINE, &found_rel, Some("CandyKitLabel"), true)
                .filter(|s| !s.is_empty());
        let friendly = custom_name.or_else(|| {
            if !prog_id.is_empty() {
                crate::reg::read_sz(HKEY_CLASSES_ROOT, &prog_id, None, true)
                    .and_then(|s| inspect::resolve_indirect_string(&s))
            } else {
                None
            }
        });
        let title = friendly.unwrap_or_else(|| ext.to_string());
        let icon = inspect::extract_extension_icon(ext, &mut icon_cache);
        let (icon_light_glyph, icon_dark_glyph) = icon
            .as_ref()
            .map_or((false, false), inspect::classify_icon_luma);
        let is_builtin = matches!(ext, ".txt" | ".rtf" | ".bmp" | ".zip" | ".lnk");
        entries.push(ManagedEntry {
            id: format!("shellnew:{ext}"),
            title: title.clone(),
            default_title: title,
            raw_key: ext.to_string(),
            file_desc: tpl_desc,
            pkg_family: if is_custom {
                "candykit_custom".into()
            } else {
                String::new()
            },
            icon,
            icon_light_glyph,
            icon_dark_glyph,
            kind: EntryKind::ShellNew,
            scenes: vec![SceneFilter::ShellNew],
            is_hklm: true,
            is_builtin,
            broken: false,
            supports_shift: false,
            publisher: if is_builtin {
                if chinese {
                    "Windows 默认".into()
                } else {
                    "Windows Default".into()
                }
            } else if is_custom {
                if chinese {
                    "CandyKit 自定义".into()
                } else {
                    "CandyKit Custom".into()
                }
            } else if chinese {
                "第三方应用".into()
            } else {
                "Third-party".into()
            },
            clsid: String::new(),
            reg_path: format!("HKLM\\{found_rel}"),
            subkey_rel: parent_rel,
            delete_keys: Vec::new(),
            target_path: String::new(),
            risk: RiskLevel::Low,
            mode: if is_disabled {
                DisplayMode::Disabled
            } else {
                DisplayMode::Normal
            },
            default_mode: DisplayMode::Normal,
        });
    }

    entries.sort_by(|a, b| {
        a.is_builtin
            .cmp(&b.is_builtin)
            .then_with(|| a.title.to_lowercase().cmp(&b.title.to_lowercase()))
    });
    entries
}

// ---- Non-Destructive HKCU / SendTo Apply -----------------------------------

/// Applies an HKCU or SendTo change immediately (zero UAC).
/// Returns `Ok(needs_explorer_refresh)`.
pub fn apply_hkcu(
    entry: &ManagedEntry,
    next_mode: DisplayMode,
    next_title: &str,
) -> Result<bool, String> {
    match entry.kind {
        EntryKind::Modern | EntryKind::ShellEx => {
            if entry.is_hklm {
                return Err("HKLM entry requires batch elevation".into());
            }
            if next_mode == DisplayMode::Disabled {
                set_sz(HKEY_CURRENT_USER, BLOCKED_KEY, &entry.subkey_rel, "")?;
            } else {
                delete_value(HKEY_CURRENT_USER, BLOCKED_KEY, &entry.subkey_rel)?;
            }
            notify_assoc_changed();
            Ok(true)
        }
        EntryKind::Classic if !entry.is_hklm => {
            apply_classic_verb(
                HKEY_CURRENT_USER,
                &entry.subkey_rel,
                next_mode,
                next_title,
                &entry.default_title,
            )?;
            notify_assoc_changed();
            Ok(false)
        }
        EntryKind::SendTo => {
            let dir = sendto_dir().ok_or_else(|| "APPDATA unavailable".to_string())?;
            let legacy_dir = dir.join("_Disabled");
            let active_path = dir.join(&entry.subkey_rel);
            let legacy_path = legacy_dir.join(&entry.subkey_rel);
            if next_mode == DisplayMode::Disabled {
                if active_path.exists() {
                    set_file_hidden(&active_path, true)?;
                }
            } else {
                if legacy_path.exists() && !active_path.exists() {
                    std::fs::rename(&legacy_path, &active_path).map_err(|e| e.to_string())?;
                    // Remove legacy `_Disabled` directory once empty so it disappears from SendTo.
                    let _ = std::fs::remove_dir(&legacy_dir);
                }
                if active_path.exists() {
                    set_file_hidden(&active_path, false)?;
                }
            }
            notify_assoc_changed();
            Ok(false)
        }
        _ => Err("HKLM entry requires batch elevation".into()),
    }
}

fn is_core_default_verb(subkey_rel: &str) -> bool {
    let leaf = subkey_rel.rsplit('\\').next().unwrap_or("");
    matches!(
        leaf.to_ascii_lowercase().as_str(),
        "open" | "edit" | "print" | "runas" | "explore" | "find"
    )
}

fn apply_classic_verb(
    root: HKEY,
    subkey_rel: &str,
    next_mode: DisplayMode,
    next_title: &str,
    default_title: &str,
) -> Result<(), String> {
    match next_mode {
        DisplayMode::Normal => {
            delete_value(root, subkey_rel, "LegacyDisable")?;
            delete_value(root, subkey_rel, "ProgrammaticAccessOnly")?;
            delete_value(root, subkey_rel, "HideBasedOnVelocityId")?;
            delete_value(root, subkey_rel, "Extended")?;
        }
        DisplayMode::ShiftOnly => {
            delete_value(root, subkey_rel, "LegacyDisable")?;
            delete_value(root, subkey_rel, "ProgrammaticAccessOnly")?;
            delete_value(root, subkey_rel, "HideBasedOnVelocityId")?;
            set_sz(root, subkey_rel, "Extended", "")?;
        }
        DisplayMode::Disabled => {
            delete_value(root, subkey_rel, "Extended")?;
            if is_core_default_verb(subkey_rel) {
                set_sz(root, subkey_rel, "ProgrammaticAccessOnly", "")?;
            } else {
                set_sz(root, subkey_rel, "LegacyDisable", "")?;
            }
        }
    }
    if !next_title.is_empty() {
        if next_title != default_title {
            set_sz(root, subkey_rel, "MUIVerb", next_title)?;
        } else if let Some(cur) = crate::reg::read_sz(root, subkey_rel, Some("MUIVerb"), true)
            && !cur.starts_with('@')
            && cur != default_title
        {
            set_sz(root, subkey_rel, "MUIVerb", default_title)?;
        }
    }
    Ok(())
}

// ---- Single-Shot HKLM Batch Elevation Helper -------------------------------

fn mode_to_code(m: DisplayMode) -> &'static str {
    match m {
        DisplayMode::Normal => "normal",
        DisplayMode::ShiftOnly => "shift",
        DisplayMode::Disabled => "disabled",
    }
}

fn code_to_mode(s: &str) -> Option<DisplayMode> {
    match s {
        "normal" => Some(DisplayMode::Normal),
        "shift" => Some(DisplayMode::ShiftOnly),
        "disabled" => Some(DisplayMode::Disabled),
        _ => None,
    }
}

fn set_binary(root: HKEY, path: &str, name: &str, bytes: &[u8]) -> Result<(), String> {
    let hkey = create_key(root, path).ok_or_else(|| format!("CreateKey failed: {path}"))?;
    let status = unsafe {
        RegSetValueExW(
            hkey,
            PCWSTR(wide(name).as_ptr()),
            None,
            REG_BINARY,
            Some(bytes),
        )
    };
    unsafe {
        let _ = RegCloseKey(hkey);
    }
    if status == ERROR_SUCCESS {
        Ok(())
    } else {
        Err(format!("RegSetValueExW failed: {}", status.0))
    }
}

/// Launches one elevated `CandyKit.exe --ctx-elevated <file>` instance via UAC (`runas`).
pub fn run_elevated_script(body: &str) -> Result<(), String> {
    if body.trim().is_empty() {
        return Ok(());
    }
    static SCRIPT_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let seq = SCRIPT_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let temp_path =
        std::env::temp_dir().join(format!("candykit-ctx-ops-{}-{seq}.txt", std::process::id()));
    std::fs::write(&temp_path, body).map_err(|e| e.to_string())?;

    let w_verb = wide("runas");
    let w_exe = wide(&exe.to_string_lossy());
    let w_params = wide(&format!(
        "--ctx-elevated \"{}\"",
        temp_path.to_string_lossy()
    ));
    let mut sei = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS,
        lpVerb: PCWSTR(w_verb.as_ptr()),
        lpFile: PCWSTR(w_exe.as_ptr()),
        lpParameters: PCWSTR(w_params.as_ptr()),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    let launched = unsafe { ShellExecuteExW(&mut sei).is_ok() };
    if !launched {
        let _ = std::fs::remove_file(&temp_path);
        return Err(crate::t_pub("ctxm_uac_cancelled"));
    }
    let mut exit_code = 1u32;
    let proc_handle = sei.hProcess;
    if !proc_handle.is_invalid() {
        unsafe {
            let _ = WaitForSingleObject(proc_handle, INFINITE);
            let _ = GetExitCodeProcess(proc_handle, &mut exit_code);
            let _ = CloseHandle(proc_handle);
        }
    }
    let _ = std::fs::remove_file(&temp_path);
    if exit_code == 0 {
        Ok(())
    } else {
        Err(crate::t_pub("ctxm_uac_failed"))
    }
}

/// Adds a custom `ShellNew` entry under `HKLM\SOFTWARE\Classes\<ext>\ShellNew`.
pub fn add_custom_shellnew(
    ext: &str,
    name: &str,
    template_path: Option<&str>,
) -> Result<(), String> {
    let clean_ext = ext.trim().to_ascii_lowercase();
    let clean_name = name.trim().replace(['\t', '\r', '\n'], " ");
    let clean_tpl = template_path
        .unwrap_or("")
        .trim()
        .replace(['\t', '\r', '\n'], " ");
    let body = format!("shellnew_add\t{clean_ext}\t{clean_name}\t{clean_tpl}\n");
    run_elevated_script(&body)?;
    notify_assoc_changed();
    Ok(())
}

/// Removes a CandyKit-added custom `ShellNew` key.
pub fn delete_custom_shellnew(parent_rel: &str) -> Result<(), String> {
    let body = format!("shellnew_del\t{parent_rel}\n");
    run_elevated_script(&body)?;
    notify_assoc_changed();
    Ok(())
}

/// Windows initial-install default `ShellNew` extensions.
pub const DEFAULT_SHELLNEW_EXTS: [&str; 5] = [".txt", ".bmp", ".rtf", ".zip", ".lnk"];

/// Restores Windows default "New" menu items and non-destructively disables
/// third-party `ShellNew` entries in a single UAC batch.
pub fn restore_default_shellnew(items: &[ManagedEntry], keep_custom: bool) -> Result<(), String> {
    let mut body = String::new();
    for ext in DEFAULT_SHELLNEW_EXTS {
        if let Some(entry) = items
            .iter()
            .find(|e| e.kind == EntryKind::ShellNew && e.raw_key.eq_ignore_ascii_case(ext))
        {
            if entry.mode == DisplayMode::Disabled {
                body.push_str(&format!("shellnew\t{}\tnormal\n", entry.subkey_rel));
            }
        } else {
            body.push_str(&format!("shellnew_ensure_default\t{ext}\n"));
        }
    }
    for entry in items.iter().filter(|e| e.kind == EntryKind::ShellNew) {
        if entry.is_builtin {
            continue;
        }
        if entry.is_custom_shellnew() && keep_custom {
            continue;
        }
        if entry.mode != DisplayMode::Disabled {
            body.push_str(&format!("shellnew\t{}\tdisabled\n", entry.subkey_rel));
        }
    }
    if body.is_empty() {
        return Ok(());
    }
    run_elevated_script(&body)?;
    notify_assoc_changed();
    Ok(())
}

/// Formats queued HKLM patches into `--ctx-elevated` script lines.
pub fn hklm_batch_script(patches: &[PendingHklmPatch]) -> String {
    let mut body = String::new();
    for p in patches {
        if p.is_shell_new {
            body.push_str(&format!(
                "shellnew\t{}\t{}\n",
                p.subkey_rel,
                mode_to_code(p.mode)
            ));
            continue;
        }
        if p.subkey_rel.starts_with('{') && p.subkey_rel.ends_with('}') {
            body.push_str(&format!(
                "block\t{}\t{}\n",
                p.subkey_rel,
                mode_to_code(p.mode)
            ));
            continue;
        }
        let safe_title = p.title.replace(['\t', '\r', '\n'], " ");
        let safe_def = p.default_title.replace(['\t', '\r', '\n'], " ");
        body.push_str(&format!(
            "{}\t{}\t{}\t{}\n",
            p.subkey_rel,
            mode_to_code(p.mode),
            safe_title,
            safe_def
        ));
    }
    body
}

/// Clears invoking-user HKCU Blocked entries for re-enabled HKLM CLSIDs and notifies Explorer.
pub fn post_apply_hklm_patches(patches: &[PendingHklmPatch]) {
    for p in patches {
        if !p.is_shell_new
            && p.mode != DisplayMode::Disabled
            && p.subkey_rel.starts_with('{')
            && p.subkey_rel.ends_with('}')
        {
            let _ = delete_value(HKEY_CURRENT_USER, BLOCKED_KEY, &p.subkey_rel);
        }
    }
    notify_assoc_changed();
}

/// Writes queued HKLM patches to a temp file and launches one elevated
/// `CandyKit.exe --ctx-elevated <file>` instance via UAC (`runas`).
pub fn apply_hklm_batch(patches: &[PendingHklmPatch]) -> Result<(), String> {
    if patches.is_empty() {
        return Ok(());
    }
    let body = hklm_batch_script(patches);
    run_elevated_script(&body)?;
    post_apply_hklm_patches(patches);
    Ok(())
}

/// Entry point for elevated single-shot `CandyKit.exe --ctx-elevated <file>`.
pub fn run_elevated_ops(args: &[OsString]) -> i32 {
    let Some(path) = args.first() else {
        return 1;
    };
    let Ok(content) = std::fs::read_to_string(path) else {
        return 1;
    };
    let is_classes_key = |k: &str| k.to_ascii_lowercase().starts_with("software\\classes\\");
    let mut ok = true;
    for line in content.lines() {
        let parts: Vec<&str> = line.split('\t').collect();
        if let Some(handled_ok) = crate::startup::run_elevated_line(&parts) {
            if !handled_ok {
                ok = false;
            }
            continue;
        }
        if parts.len() == 2 && parts[0] == "delete" {
            // Defense-in-depth: elevated delete is strictly scoped to SOFTWARE\Classes\.
            if !is_classes_key(parts[1]) {
                ok = false;
                continue;
            }
            if delete_tree_wow64(HKEY_LOCAL_MACHINE, parts[1]).is_err() {
                ok = false;
            }
            continue;
        }
        if parts.len() == 3 && parts[0] == "block" {
            let Some(mode) = code_to_mode(parts[2]) else {
                continue;
            };
            let res = if mode == DisplayMode::Disabled {
                set_sz(HKEY_LOCAL_MACHINE, BLOCKED_KEY, parts[1], "")
            } else {
                let _ = delete_value(HKEY_CURRENT_USER, BLOCKED_KEY, parts[1]);
                delete_value(HKEY_LOCAL_MACHINE, BLOCKED_KEY, parts[1])
            };
            if res.is_err() {
                ok = false;
            }
            continue;
        }
        if parts.len() == 3 && parts[0] == "shellnew" {
            if !is_classes_key(parts[1]) {
                ok = false;
                continue;
            }
            let Some(mode) = code_to_mode(parts[2]) else {
                continue;
            };
            let (from_name, to_name) = if mode == DisplayMode::Disabled {
                ("ShellNew", "ShellNew_CandyKitDisabled")
            } else {
                ("ShellNew_CandyKitDisabled", "ShellNew")
            };
            if rename_key_wow64(HKEY_LOCAL_MACHINE, parts[1], from_name, to_name).is_err() {
                ok = false;
            }
            continue;
        }
        if parts.len() == 4 && parts[0] == "shellnew_add" {
            let ext = parts[1];
            let label = parts[2];
            let tpl = parts[3];
            let valid_ext = ext.starts_with('.')
                && ext.len() >= 2
                && ext.len() <= 16
                && ext[1..]
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'+'));
            if !valid_ext {
                ok = false;
                continue;
            }
            let ext_key = format!("SOFTWARE\\Classes\\{ext}");
            let existing_prog = crate::reg::read_sz(HKEY_LOCAL_MACHINE, &ext_key, None, true)
                .filter(|s| !s.is_empty());
            if existing_prog.is_none() {
                let prog_id = format!("CandyKit.NewFile.{}", ext.trim_start_matches('.'));
                let _ = set_sz(HKEY_LOCAL_MACHINE, &ext_key, "", &prog_id);
                let _ = set_sz(
                    HKEY_LOCAL_MACHINE,
                    &format!("SOFTWARE\\Classes\\{prog_id}"),
                    "",
                    label,
                );
            }
            let _ = delete_tree_wow64(
                HKEY_LOCAL_MACHINE,
                &format!("{ext_key}\\ShellNew_CandyKitDisabled"),
            );
            let sn_key = format!("{ext_key}\\ShellNew");
            let res = if tpl.is_empty() {
                let _ = delete_value(HKEY_LOCAL_MACHINE, &sn_key, "FileName");
                set_sz(HKEY_LOCAL_MACHINE, &sn_key, "NullFile", "")
            } else {
                let _ = delete_value(HKEY_LOCAL_MACHINE, &sn_key, "NullFile");
                set_sz(HKEY_LOCAL_MACHINE, &sn_key, "FileName", tpl)
            };
            let _ = set_sz(HKEY_LOCAL_MACHINE, &sn_key, "CandyKitCustom", "1");
            if !label.is_empty() {
                let _ = set_sz(HKEY_LOCAL_MACHINE, &sn_key, "CandyKitLabel", label);
            }
            if res.is_err() {
                ok = false;
            }
            continue;
        }
        if parts.len() == 2 && parts[0] == "shellnew_del" {
            if !is_classes_key(parts[1]) || parts[1].contains("..") {
                ok = false;
                continue;
            }
            let active_key = format!("{}\\ShellNew", parts[1]);
            let disabled_key = format!("{}\\ShellNew_CandyKitDisabled", parts[1]);
            let is_custom = crate::reg::read_sz(
                HKEY_LOCAL_MACHINE,
                &active_key,
                Some("CandyKitCustom"),
                true,
            )
            .as_deref()
                == Some("1")
                || crate::reg::read_sz(
                    HKEY_LOCAL_MACHINE,
                    &disabled_key,
                    Some("CandyKitCustom"),
                    true,
                )
                .as_deref()
                    == Some("1");
            if !is_custom {
                ok = false;
                continue;
            }
            let r1 = delete_tree_wow64(HKEY_LOCAL_MACHINE, &active_key);
            let r2 = delete_tree_wow64(HKEY_LOCAL_MACHINE, &disabled_key);
            if r1.is_err() && r2.is_err() {
                ok = false;
            }
            continue;
        }
        if parts.len() == 2 && parts[0] == "shellnew_ensure_default" {
            let ext = parts[1];
            let sn_key = format!("SOFTWARE\\Classes\\{ext}\\ShellNew");
            // Standard 22-byte empty ZIP End-of-Central-Directory record.
            const EMPTY_ZIP: [u8; 22] = [
                0x50, 0x4B, 0x05, 0x06, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
            ];
            let res = match ext {
                ".txt" | ".bmp" => set_sz(HKEY_LOCAL_MACHINE, &sn_key, "NullFile", ""),
                ".rtf" => set_sz(HKEY_LOCAL_MACHINE, &sn_key, "Data", "{\\rtf1}"),
                ".zip" => set_binary(HKEY_LOCAL_MACHINE, &sn_key, "Data", &EMPTY_ZIP),
                ".lnk" => set_sz(
                    HKEY_LOCAL_MACHINE,
                    &sn_key,
                    "Command",
                    "rundll32.exe appwiz.cpl,NewLinkHere %1",
                ),
                _ => Ok(()),
            };
            if res.is_err() {
                ok = false;
            }
            continue;
        }
        if parts.len() < 4 {
            continue;
        }
        if !is_classes_key(parts[0]) {
            ok = false;
            continue;
        }
        let Some(mode) = code_to_mode(parts[1]) else {
            continue;
        };
        if apply_classic_verb(HKEY_LOCAL_MACHINE, parts[0], mode, parts[2], parts[3]).is_err() {
            ok = false;
        }
    }
    if ok { 0 } else { 1 }
}

// ---- Safe Permanent Delete -------------------------------------------------

/// Returns true if an entry can be safely deleted (third-party classic verbs,
/// SendTo shortcuts, and third-party COM handler reference keys; never built-in
/// Windows entries or MSIX-managed Win11 Modern items).
pub fn can_delete(entry: &ManagedEntry) -> bool {
    !entry.is_builtin
        && matches!(
            entry.kind,
            EntryKind::Classic | EntryKind::SendTo | EntryKind::ShellEx
        )
}

/// Permanently removes a non-builtin entry. Returns `Ok(needs_explorer_refresh)`.
pub fn delete_entry(entry: &ManagedEntry) -> Result<bool, String> {
    if !can_delete(entry) {
        return Err("Built-in or modern system entries cannot be deleted".into());
    }
    if entry.kind == EntryKind::SendTo {
        let p = Path::new(&entry.reg_path);
        if p.exists() {
            std::fs::remove_file(p).map_err(|e| e.to_string())?;
        }
        notify_assoc_changed();
        return Ok(false);
    }
    if entry.delete_keys.is_empty() {
        return Err("Registry location unavailable".into());
    }
    let mut hklm_keys = Vec::new();
    for (is_hklm, subkey) in &entry.delete_keys {
        if *is_hklm {
            hklm_keys.push(subkey.as_str());
        } else {
            delete_tree_wow64(HKEY_CURRENT_USER, subkey)?;
        }
    }
    if !hklm_keys.is_empty() {
        // HKLM deletion: launch single-shot elevated helper for all scene keys.
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let temp_path =
            std::env::temp_dir().join(format!("candykit-ctx-del-{}.txt", std::process::id()));
        let mut body = String::new();
        for subkey in hklm_keys {
            body.push_str(&format!("delete\t{subkey}\n"));
        }
        std::fs::write(&temp_path, body).map_err(|e| e.to_string())?;

        let w_verb = wide("runas");
        let w_exe = wide(&exe.to_string_lossy());
        let w_params = wide(&format!(
            "--ctx-elevated \"{}\"",
            temp_path.to_string_lossy()
        ));
        let mut sei = SHELLEXECUTEINFOW {
            cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_NOCLOSEPROCESS,
            lpVerb: PCWSTR(w_verb.as_ptr()),
            lpFile: PCWSTR(w_exe.as_ptr()),
            lpParameters: PCWSTR(w_params.as_ptr()),
            nShow: SW_SHOWNORMAL.0,
            ..Default::default()
        };
        let launched = unsafe { ShellExecuteExW(&mut sei).is_ok() };
        if !launched {
            let _ = std::fs::remove_file(&temp_path);
            return Err(crate::t_pub("ctxm_uac_cancelled"));
        }
        let mut exit_code = 1u32;
        let proc_handle = sei.hProcess;
        if !proc_handle.is_invalid() {
            unsafe {
                let _ = WaitForSingleObject(proc_handle, INFINITE);
                let _ = GetExitCodeProcess(proc_handle, &mut exit_code);
                let _ = CloseHandle(proc_handle);
            }
        }
        let _ = std::fs::remove_file(&temp_path);
        if exit_code != 0 {
            return Err(crate::t_pub("ctxm_uac_failed"));
        }
    }
    // Clean up any orphaned HKCU Blocked entry for deleted ShellEx items.
    if entry.kind == EntryKind::ShellEx && !entry.clsid.is_empty() {
        let _ = delete_value(HKEY_CURRENT_USER, BLOCKED_KEY, &entry.clsid);
    }
    notify_assoc_changed();
    Ok(entry.kind == EntryKind::ShellEx)
}

// ---- Utility Actions -------------------------------------------------------

fn expand_regedit_hive(reg_path: &str) -> String {
    if let Some(rest) = reg_path.strip_prefix("HKLM\\") {
        format!("HKEY_LOCAL_MACHINE\\{rest}")
    } else if let Some(rest) = reg_path.strip_prefix("HKCU\\") {
        format!("HKEY_CURRENT_USER\\{rest}")
    } else if let Some(rest) = reg_path.strip_prefix("HKCR\\") {
        format!("HKEY_CLASSES_ROOT\\{rest}")
    } else {
        reg_path.to_string()
    }
}

/// Opens Regedit jumped directly to `reg_path`, or selects the file in Explorer
/// for `SendTo` items.
pub fn open_location(entry: &ManagedEntry) -> Result<(), String> {
    if entry.kind == EntryKind::SendTo {
        let _ = std::process::Command::new("explorer.exe")
            .raw_arg(format!("/select,\"{}\"", entry.reg_path))
            .spawn();
        return Ok(());
    }
    let full = format!("Computer\\{}", expand_regedit_hive(&entry.reg_path));
    let _ = set_sz(
        HKEY_CURRENT_USER,
        "Software\\Microsoft\\Windows\\CurrentVersion\\Applets\\Regedit",
        "LastKey",
        &full,
    );
    std::process::Command::new("regedit.exe")
        .spawn()
        .map(|_| ())
        .map_err(|e| e.to_string())
}

/// Opens Windows Explorer selecting the executable/DLL referenced by `entry.target_path`.
pub fn open_file_location(entry: &ManagedEntry) -> Result<(), String> {
    inspect::open_file_location(&entry.target_path)
}
