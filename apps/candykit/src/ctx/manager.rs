//! Read-only static scanner, non-destructive HKCU/SendTo toggle engine, and
//! single-shot UAC batch helper for Windows Context Menu Management.
//!
//! Safety redline: NEVER loads third-party COM DLLs in-process; all inspection
//! is strictly read-only registry + filesystem path checks.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::ffi::OsString;
use std::path::{Path, PathBuf};

use candykit_core::ctx_catalog::{self as cat, DisplayMode, EntryKind, RiskLevel, SceneFilter};
use windows::Win32::Foundation::{CloseHandle, ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CLASSES_ROOT, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, KEY_SET_VALUE,
    KEY_WOW64_64KEY, KEY_WRITE, REG_OPTION_NON_VOLATILE, REG_SZ, RegCloseKey, RegCreateKeyExW,
    RegDeleteTreeW, RegDeleteValueW, RegEnumKeyExW, RegEnumValueW, RegOpenKeyExW, RegQueryInfoKeyW,
    RegQueryValueExW, RegRenameKey, RegSetValueExW,
};
use windows::Win32::System::Threading::{GetExitCodeProcess, INFINITE, WaitForSingleObject};
use windows::Win32::UI::Shell::{SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW};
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
    /// Exact `(is_hklm, subkey_rel)` registry key to delete when removing this
    /// entry (`None` for non-deletable Win11 Modern / SendTo / ShellNew entries).
    pub delete_key: Option<(bool, String)>,
    pub target_path: String,
    pub risk: RiskLevel,
    pub mode: DisplayMode,
    pub default_mode: DisplayMode,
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

fn blocked_clsids() -> HashSet<String> {
    let Some(hkey) = open_key(HKEY_CURRENT_USER, BLOCKED_KEY, false) else {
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

fn clsid_exists(clsid: &str) -> bool {
    let p1 = format!("CLSID\\{clsid}");
    if open_key(HKEY_CLASSES_ROOT, &p1, false).is_some() {
        return true;
    }
    let p2 = format!("SOFTWARE\\Classes\\PackagedCom\\ClassIndex\\{clsid}");
    open_key(HKEY_LOCAL_MACHINE, &p2, false).is_some()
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

/// For third-party COM shell DLLs without embedded icon resources (e.g.
/// `...\BaiduNetdisk\sysres\YunShellCommand64.dll`), checks the DLL's directory,
/// parent directory, and `App Paths` for a matching host `.exe` strictly
/// read-only. Skips Windows system directories.
fn find_nearby_app_exe(dll_path: &str, hint_name: &str) -> Option<String> {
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
    let mut dir_names: Vec<String> = Vec::new();
    if p.is_absolute()
        && let Some(dir) = p.parent()
    {
        for candidate_dir in [Some(dir), dir.parent()].into_iter().flatten() {
            if let Some(dir_name) = candidate_dir.file_name().and_then(|n| n.to_str()) {
                dir_names.push(dir_name.to_string());
                let by_dir = candidate_dir.join(format!("{dir_name}.exe"));
                if by_dir.is_file() {
                    return Some(by_dir.to_string_lossy().to_string());
                }
            }
            if !hint_clean.is_empty() {
                let by_hint = candidate_dir.join(format!("{hint_clean}.exe"));
                if by_hint.is_file() {
                    return Some(by_hint.to_string_lossy().to_string());
                }
            }
        }
    }
    if let Some(exe) = lookup_app_paths_exe(&hint_clean) {
        return Some(exe);
    }
    for name in dir_names {
        let clean: String = name
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
            .collect();
        if let Some(exe) = lookup_app_paths_exe(&clean) {
            return Some(exe);
        }
    }
    None
}

fn extract_clsid_icon(
    clsid: &str,
    server_bin: &str,
    hint: &str,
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
    inspect::extract_icon_from_spec(server_bin, cache).or_else(|| {
        find_nearby_app_exe(server_bin, hint)
            .and_then(|p| inspect::extract_icon_from_spec(&p, cache))
    })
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
    let trimmed = raw_file.trim().trim_matches('"').trim();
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

// ---- Public Scanner --------------------------------------------------------

pub fn scan_all(chinese: bool) -> Vec<ManagedEntry> {
    let blocked = blocked_clsids();
    let mut entries = Vec::new();
    let mut seen_clsids: BTreeMap<String, usize> = BTreeMap::new();
    let mut icon_cache: HashMap<String, Option<cpui::Bitmap>> = HashMap::new();

    // 1A. Dynamic Win11 Modern Menu entries via AppModel\Repository\Packages + AppxManifest.xml
    if crate::system::is_windows_11() {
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
        for item in inspect::scan_win11_modern_packages(&pkg_roots) {
            let upper = item.clsid.to_ascii_uppercase();
            if seen_clsids.contains_key(&upper) {
                continue;
            }
            let is_blocked = blocked.contains(&upper);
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
                is_hklm: false,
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
                reg_path: format!("HKCU\\{BLOCKED_KEY}"),
                subkey_rel: item.clsid,
                delete_key: None,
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
        let is_blocked = blocked.contains(&upper);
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
        let icon = extract_clsid_icon(known.clsid, &dll, title, &mut icon_cache);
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
            is_hklm: false,
            is_builtin: known.is_builtin,
            broken: !dll.is_empty() && is_file_broken(&dll),
            supports_shift: false,
            publisher: known.publisher.to_string(),
            clsid: known.clsid.to_string(),
            reg_path: format!("HKCU\\{BLOCKED_KEY}"),
            subkey_rel: known.clsid.to_string(),
            delete_key: None,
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

                let disabled = value_exists(root_key, &verb_rel, "LegacyDisable");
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
                        extract_clsid_icon(&com_clsid, &com_dll, &title, &mut icon_cache)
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
                    delete_key: Some((is_hklm, verb_rel.clone())),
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
                let clsid_raw = crate::reg::read_sz(root_key, &h_rel, None, true)
                    .unwrap_or_else(|| handler.clone());
                let clsid = clsid_raw.trim().to_string();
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
                    continue;
                }
                let is_blocked = blocked.contains(&upper);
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
                let icon = extract_clsid_icon(&clsid, &dll, &title, &mut icon_cache);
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
                    is_hklm: false, // Blocked key lives in HKCU!
                    is_builtin,
                    broken: !dll.is_empty() && is_file_broken(&dll),
                    supports_shift: false,
                    publisher,
                    clsid: clsid.clone(),
                    reg_path: format!(
                        "HKCR\\{scene_root}\\shellex\\ContextMenuHandlers\\{handler}"
                    ),
                    subkey_rel: clsid,
                    delete_key: Some((handler_is_hklm, h_rel)),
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
    if let Some(dir) = sendto_dir() {
        for (folder, disabled) in [(dir.clone(), false), (dir.join("_Disabled"), true)] {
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
                    let title = path
                        .file_stem()
                        .and_then(|s| s.to_str())
                        .unwrap_or(fname)
                        .to_string();
                    let path_str = path.to_string_lossy().to_string();
                    let icon = inspect::extract_icon_from_spec(&path_str, &mut icon_cache);
                    let (icon_light_glyph, icon_dark_glyph) = icon
                        .as_ref()
                        .map_or((false, false), inspect::classify_icon_luma);
                    entries.push(ManagedEntry {
                        id: format!("sendto:{}", fname.to_ascii_lowercase()),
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
                        delete_key: None,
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

    // 5. ShellNew ("New" submenu) common extensions under HKLM\SOFTWARE\Classes
    for ext in cat::SHELL_NEW_EXTENSIONS {
        let ext_rel = format!("SOFTWARE\\Classes\\{ext}");
        let active_rel = format!("{ext_rel}\\ShellNew");
        let disabled_rel = format!("{ext_rel}\\ShellNew_CandyKitDisabled");
        let (found_rel, is_disabled) =
            if let Some(h) = open_key(HKEY_LOCAL_MACHINE, &active_rel, false) {
                unsafe {
                    let _ = RegCloseKey(h);
                }
                (active_rel, false)
            } else if let Some(h) = open_key(HKEY_LOCAL_MACHINE, &disabled_rel, false) {
                unsafe {
                    let _ = RegCloseKey(h);
                }
                (disabled_rel, true)
            } else {
                continue;
            };
        let prog_id = crate::reg::read_sz(HKEY_CLASSES_ROOT, ext, None, true).unwrap_or_default();
        let friendly = if !prog_id.is_empty() {
            crate::reg::read_sz(HKEY_CLASSES_ROOT, &prog_id, None, true)
                .and_then(|s| inspect::resolve_indirect_string(&s))
        } else {
            None
        };
        let title = match friendly {
            Some(name) => format!("{name} ({ext})"),
            None => ext.to_string(),
        };
        let icon = inspect::extract_extension_icon(ext, &mut icon_cache);
        let (icon_light_glyph, icon_dark_glyph) = icon
            .as_ref()
            .map_or((false, false), inspect::classify_icon_luma);
        let is_builtin = matches!(ext, ".txt" | ".rtf" | ".bmp" | ".zip");
        entries.push(ManagedEntry {
            id: format!("shellnew:{ext}"),
            title: title.clone(),
            default_title: title,
            raw_key: ext.to_string(),
            file_desc: prog_id,
            pkg_family: String::new(),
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
                "Microsoft Windows".into()
            } else if chinese {
                "新建菜单项".into()
            } else {
                "New Menu Item".into()
            },
            clsid: String::new(),
            reg_path: format!("HKLM\\{found_rel}"),
            subkey_rel: ext_rel,
            delete_key: None,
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
            if next_mode == DisplayMode::Disabled {
                set_sz(HKEY_CURRENT_USER, BLOCKED_KEY, &entry.subkey_rel, "")?;
            } else {
                delete_value(HKEY_CURRENT_USER, BLOCKED_KEY, &entry.subkey_rel)?;
            }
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
            Ok(false)
        }
        EntryKind::SendTo => {
            let dir = sendto_dir().ok_or_else(|| "APPDATA unavailable".to_string())?;
            let disabled_dir = dir.join("_Disabled");
            let active_path = dir.join(&entry.subkey_rel);
            let disabled_path = disabled_dir.join(&entry.subkey_rel);
            if next_mode == DisplayMode::Disabled {
                if active_path.exists() {
                    let _ = std::fs::create_dir_all(&disabled_dir);
                    std::fs::rename(&active_path, &disabled_path).map_err(|e| e.to_string())?;
                }
            } else if disabled_path.exists() {
                std::fs::rename(&disabled_path, &active_path).map_err(|e| e.to_string())?;
            }
            Ok(false)
        }
        _ => Err("HKLM entry requires batch elevation".into()),
    }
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
            delete_value(root, subkey_rel, "Extended")?;
        }
        DisplayMode::ShiftOnly => {
            delete_value(root, subkey_rel, "LegacyDisable")?;
            set_sz(root, subkey_rel, "Extended", "")?;
        }
        DisplayMode::Disabled => {
            delete_value(root, subkey_rel, "Extended")?;
            set_sz(root, subkey_rel, "LegacyDisable", "")?;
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

/// Writes queued HKLM patches to a temp file and launches one elevated
/// `CandyKit.exe --ctx-elevated <file>` instance via UAC (`runas`).
pub fn apply_hklm_batch(patches: &[PendingHklmPatch]) -> Result<(), String> {
    if patches.is_empty() {
        return Ok(());
    }
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let temp_path =
        std::env::temp_dir().join(format!("candykit-ctx-ops-{}.txt", std::process::id()));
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

/// Entry point for elevated single-shot `CandyKit.exe --ctx-elevated <file>`.
pub fn run_elevated_ops(args: &[OsString]) -> i32 {
    let Some(path) = args.first() else {
        return 1;
    };
    let Ok(content) = std::fs::read_to_string(path) else {
        return 1;
    };
    let mut ok = true;
    for line in content.lines() {
        let parts: Vec<&str> = line.split('\t').collect();
        if parts.len() == 2 && parts[0] == "delete" {
            let status =
                unsafe { RegDeleteTreeW(HKEY_LOCAL_MACHINE, PCWSTR(wide(parts[1]).as_ptr())) };
            if status != ERROR_SUCCESS && status != ERROR_FILE_NOT_FOUND {
                ok = false;
            }
            continue;
        }
        if parts.len() == 3 && parts[0] == "shellnew" {
            let Some(mode) = code_to_mode(parts[2]) else {
                continue;
            };
            let (from_name, to_name) = if mode == DisplayMode::Disabled {
                ("ShellNew", "ShellNew_CandyKitDisabled")
            } else {
                ("ShellNew_CandyKitDisabled", "ShellNew")
            };
            let from_full = format!("{}\\{from_name}", parts[1]);
            let status = unsafe {
                RegRenameKey(
                    HKEY_LOCAL_MACHINE,
                    PCWSTR(wide(&from_full).as_ptr()),
                    PCWSTR(wide(to_name).as_ptr()),
                )
            };
            if status != ERROR_SUCCESS && status != ERROR_FILE_NOT_FOUND {
                ok = false;
            }
            continue;
        }
        if parts.len() < 4 {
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
        return Ok(false);
    }
    let Some((is_hklm, subkey)) = entry.delete_key.as_ref() else {
        return Err("Registry location unavailable".into());
    };
    if !*is_hklm {
        let status = unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, PCWSTR(wide(subkey).as_ptr())) };
        if status == ERROR_SUCCESS || status == ERROR_FILE_NOT_FOUND {
            return Ok(entry.kind == EntryKind::ShellEx);
        }
        return Err(format!("RegDeleteTreeW failed: {}", status.0));
    }
    // HKLM deletion: launch single-shot elevated helper.
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let temp_path =
        std::env::temp_dir().join(format!("candykit-ctx-del-{}.txt", std::process::id()));
    std::fs::write(&temp_path, format!("delete\t{subkey}\n")).map_err(|e| e.to_string())?;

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
        Ok(entry.kind == EntryKind::ShellEx)
    } else {
        Err(crate::t_pub("ctxm_uac_failed"))
    }
}

// ---- Utility Actions -------------------------------------------------------

/// Opens Regedit jumped directly to `reg_path`, or selects the file in Explorer
/// for `SendTo` items.
pub fn open_location(entry: &ManagedEntry) -> Result<(), String> {
    if entry.kind == EntryKind::SendTo {
        let _ = std::process::Command::new("explorer.exe")
            .arg(format!("/select,{}", entry.reg_path))
            .spawn();
        return Ok(());
    }
    let full = format!("Computer\\{}", entry.reg_path);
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
