//! Startup Applications scanner & mutator (HKCU Run, HKLM Run, Startup Folders, UWP).

use candykit_core::i18n::MsgKey;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

use windows::Win32::Foundation::{ERROR_NO_MORE_ITEMS, ERROR_SUCCESS};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, KEY_SET_VALUE, KEY_WOW64_32KEY,
    KEY_WOW64_64KEY, KEY_WRITE, REG_BINARY, REG_DWORD, REG_EXPAND_SZ, REG_OPTION_NON_VOLATILE,
    REG_SZ, REG_VALUE_TYPE, RegCloseKey, RegCreateKeyExW, RegDeleteValueW, RegEnumKeyExW,
    RegEnumValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
};
use windows::core::{PCWSTR, PWSTR};

use super::{
    BinaryMeta, StartupAppItem, StartupLocation, extract_app_icon, extract_exe_path, inspect_binary,
};
use crate::wide;

const RUN_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
const APPROVED_RUN: &str =
    "Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\StartupApproved\\Run";
const APPROVED_RUN32: &str =
    "Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\StartupApproved\\Run32";
const APPROVED_FOLDER: &str =
    "Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\StartupApproved\\StartupFolder";
const UWP_STARTUP_ROOT: &str = "Software\\Classes\\Local Settings\\Software\\Microsoft\\Windows\\CurrentVersion\\AppModel\\SystemAppData";

pub fn scan_startup_apps(
    lang: candykit_core::i18n::Lang,
    cache: &mut HashMap<String, BinaryMeta>,
) -> Vec<StartupAppItem> {
    let mut items = Vec::new();
    let mut icon_cache: HashMap<String, Option<cpui::Bitmap>> = HashMap::new();
    let unknown_pub =
        candykit_core::i18n::get(lang, candykit_core::i18n::MsgKey::StartupUnknownPublisher);

    // 1. HKCU Run (64-bit view)
    scan_run_key(
        HKEY_CURRENT_USER,
        StartupLocation::HkcuRun,
        false,
        false,
        unknown_pub,
        cache,
        &mut icon_cache,
        &mut items,
    );
    // 2. HKLM Run (64-bit + 32-bit WOW6432Node)
    scan_run_key(
        HKEY_LOCAL_MACHINE,
        StartupLocation::HklmRun,
        false,
        true,
        unknown_pub,
        cache,
        &mut icon_cache,
        &mut items,
    );
    scan_run_key(
        HKEY_LOCAL_MACHINE,
        StartupLocation::HklmRun,
        true,
        true,
        unknown_pub,
        cache,
        &mut icon_cache,
        &mut items,
    );
    // 3. User & Common Startup folders
    if let Ok(appdata) = std::env::var("APPDATA") {
        let dir = PathBuf::from(appdata).join("Microsoft\\Windows\\Start Menu\\Programs\\Startup");
        scan_startup_folder(&dir, false, unknown_pub, cache, &mut icon_cache, &mut items);
    }
    if let Ok(progdata) = std::env::var("ProgramData") {
        let dir = PathBuf::from(progdata).join("Microsoft\\Windows\\Start Menu\\Programs\\Startup");
        scan_startup_folder(&dir, true, unknown_pub, cache, &mut icon_cache, &mut items);
    }
    // 4. UWP / Store StartupTasks
    scan_uwp_tasks(lang, &mut icon_cache, &mut items);

    items.sort_by(|a, b| {
        b.enabled
            .cmp(&a.enabled)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    items
}

#[allow(clippy::too_many_arguments)]
fn scan_run_key(
    root: HKEY,
    loc: StartupLocation,
    wow32: bool,
    requires_admin: bool,
    unknown_pub: &str,
    cache: &mut HashMap<String, BinaryMeta>,
    icon_cache: &mut HashMap<String, Option<cpui::Bitmap>>,
    out: &mut Vec<StartupAppItem>,
) {
    let flags = KEY_READ
        | if wow32 {
            KEY_WOW64_32KEY
        } else {
            KEY_WOW64_64KEY
        };
    let mut hkey = HKEY::default();
    if unsafe { RegOpenKeyExW(root, PCWSTR(wide(RUN_KEY).as_ptr()), None, flags, &mut hkey) }
        != ERROR_SUCCESS
    {
        return;
    }
    let approved_key = if wow32 { APPROVED_RUN32 } else { APPROVED_RUN };
    let root_prefix = if root == HKEY_LOCAL_MACHINE {
        if wow32 {
            "HKLM\\SOFTWARE\\WOW6432Node\\Microsoft\\Windows\\CurrentVersion\\Run"
        } else {
            "HKLM\\SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Run"
        }
    } else {
        "HKCU\\Software\\Microsoft\\Windows\\CurrentVersion\\Run"
    };

    let mut idx = 0u32;
    loop {
        let mut name_buf = [0u16; 260];
        let mut name_len = name_buf.len() as u32;
        let mut val_type = 0u32;
        let mut data_buf = [0u16; 1024];
        let mut data_len = (data_buf.len() * 2) as u32;
        let status = unsafe {
            RegEnumValueW(
                hkey,
                idx,
                Some(PWSTR(name_buf.as_mut_ptr())),
                &mut name_len,
                None,
                Some(&mut val_type),
                Some(data_buf.as_mut_ptr().cast::<u8>()),
                Some(&mut data_len),
            )
        };
        idx += 1;
        if status == ERROR_NO_MORE_ITEMS {
            break;
        }
        if status != ERROR_SUCCESS
            || name_len == 0
            || (val_type != REG_SZ.0 && val_type != REG_EXPAND_SZ.0)
        {
            continue;
        }
        let val_name = String::from_utf16_lossy(&name_buf[..name_len as usize]);
        let u16_len = (data_len as usize / 2).min(data_buf.len());
        let u16_slice = &data_buf[..u16_len];
        let end = u16_slice
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(u16_slice.len());
        let cmd = String::from_utf16_lossy(&u16_slice[..end])
            .trim()
            .to_string();
        if cmd.is_empty() {
            continue;
        }
        let enabled = read_startup_approved(root, approved_key, &val_name).unwrap_or(true);
        let raw_target = extract_exe_path(&cmd);
        let target = resolve_exe_if_bare(&raw_target);
        let broken = !target.is_empty() && !Path::new(&target).exists();
        let meta = inspect_binary(&target, cache, true);
        let publisher = if meta.publisher.is_empty() {
            unknown_pub.to_string()
        } else {
            meta.publisher
        };
        let (icon, icon_light_glyph, icon_dark_glyph) = if broken {
            (None, false, false)
        } else {
            extract_app_icon(&target, icon_cache)
        };
        let id = format!(
            "run:{}:{}:{}",
            loc.code(),
            if wow32 { "32" } else { "64" },
            val_name.to_ascii_lowercase()
        );
        out.push(StartupAppItem {
            id,
            name: val_name.clone(),
            publisher,
            location: loc,
            enabled,
            requires_admin,
            signed: meta.signed,
            broken,
            command: cmd,
            target_path: target,
            reg_source: root_prefix.to_string(),
            key_id: val_name,
            is_wow64: wow32,
            icon,
            icon_light_glyph,
            icon_dark_glyph,
        });
    }
    unsafe {
        let _ = RegCloseKey(hkey);
    }
}

fn scan_startup_folder(
    dir: &Path,
    requires_admin: bool,
    unknown_pub: &str,
    cache: &mut HashMap<String, BinaryMeta>,
    icon_cache: &mut HashMap<String, Option<cpui::Bitmap>>,
    out: &mut Vec<StartupAppItem>,
) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    let root = if requires_admin {
        HKEY_LOCAL_MACHINE
    } else {
        HKEY_CURRENT_USER
    };
    for entry in rd.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Some(fname) = path.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        if fname.eq_ignore_ascii_case("desktop.ini") {
            continue;
        }
        let display = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or(fname)
            .to_string();
        let enabled = read_startup_approved(root, APPROVED_FOLDER, fname).unwrap_or(true);
        let full = path.to_string_lossy().into_owned();
        let meta = inspect_binary(&full, cache, true);
        let publisher = if meta.publisher.is_empty() {
            unknown_pub.to_string()
        } else {
            meta.publisher
        };
        let (icon, icon_light_glyph, icon_dark_glyph) = extract_app_icon(&full, icon_cache);
        out.push(StartupAppItem {
            id: format!(
                "folder:{}:{}",
                if requires_admin { "all" } else { "user" },
                fname.to_ascii_lowercase()
            ),
            name: display,
            publisher,
            location: StartupLocation::StartupFolder,
            enabled,
            requires_admin,
            signed: meta.signed,
            broken: false,
            command: full.clone(),
            target_path: full.clone(),
            reg_source: dir.to_string_lossy().into_owned(),
            key_id: full,
            is_wow64: false,
            icon,
            icon_light_glyph,
            icon_dark_glyph,
        });
    }
}

const APPMODEL_PACKAGES_KEY: &str = "Software\\Classes\\Local Settings\\Software\\Microsoft\\Windows\\CurrentVersion\\AppModel\\Repository\\Packages";

fn scan_uwp_tasks(
    lang: candykit_core::i18n::Lang,
    icon_cache: &mut HashMap<String, Option<cpui::Bitmap>>,
    out: &mut Vec<StartupAppItem>,
) {
    let pkgs = enum_subkeys_hkcu(UWP_STARTUP_ROOT);
    if pkgs.is_empty() {
        return;
    }
    // Map PackageFamilyName (lowercased) -> PackageRootFolder from AppModel\Repository\Packages
    let mut family_roots: HashMap<String, String> = HashMap::new();
    for full_name in enum_subkeys_hkcu(APPMODEL_PACKAGES_KEY) {
        let p_rel = format!("{APPMODEL_PACKAGES_KEY}\\{full_name}");
        if let Some(root_folder) =
            crate::reg::read_sz(HKEY_CURRENT_USER, &p_rel, Some("PackageRootFolder"), true)
            && !root_folder.is_empty()
        {
            let family =
                crate::ctx::inspect::package_family_from_full(&full_name).to_ascii_lowercase();
            family_roots.entry(family).or_insert(root_folder);
        }
    }
    for pkg in pkgs {
        let pkg_path = format!("{UWP_STARTUP_ROOT}\\{pkg}");
        let root_folder = family_roots.get(&pkg.to_ascii_lowercase()).cloned();
        for task_id in enum_subkeys_hkcu(&pkg_path) {
            let task_key = format!("{pkg_path}\\{task_id}");
            let Some(state) = read_dword_hkcu(&task_key, "State") else {
                continue;
            };
            let enabled = matches!(state, 2 | 4);
            let friendly = pkg
                .split('_')
                .next()
                .unwrap_or(&pkg)
                .rsplit('.')
                .next()
                .unwrap_or(&pkg)
                .to_string();
            let pub_str = if pkg.starts_with("Microsoft.") {
                "Microsoft Corporation".to_string()
            } else {
                candykit_core::i18n::get(lang, candykit_core::i18n::MsgKey::StartupStoreApp)
                    .to_string()
            };
            let (icon, icon_light_glyph, icon_dark_glyph) = root_folder
                .as_deref()
                .map(|r| crate::ctx::inspect::extract_uwp_icon(r, icon_cache))
                .unwrap_or((None, false, false));
            out.push(StartupAppItem {
                id: format!(
                    "uwp:{}:{}",
                    pkg.to_ascii_lowercase(),
                    task_id.to_ascii_lowercase()
                ),
                name: friendly,
                publisher: pub_str,
                location: StartupLocation::Uwp,
                enabled,
                requires_admin: false,
                signed: true,
                broken: false,
                command: format!("{pkg} ({task_id})"),
                target_path: root_folder.clone().unwrap_or_default(),
                reg_source: format!("HKCU\\{task_key}"),
                key_id: task_key,
                is_wow64: false,
                icon,
                icon_light_glyph,
                icon_dark_glyph,
            });
        }
    }
}

fn read_startup_approved(root: HKEY, subkey: &str, name: &str) -> Option<bool> {
    let mut hkey = HKEY::default();
    if unsafe {
        RegOpenKeyExW(
            root,
            PCWSTR(wide(subkey).as_ptr()),
            None,
            KEY_READ | KEY_WOW64_64KEY,
            &mut hkey,
        )
    } != ERROR_SUCCESS
    {
        return None;
    }
    let mut buf = [0u8; 32];
    let mut len = buf.len() as u32;
    let mut ty = REG_VALUE_TYPE(0);
    let status = unsafe {
        RegQueryValueExW(
            hkey,
            PCWSTR(wide(name).as_ptr()),
            None,
            Some(&mut ty),
            Some(buf.as_mut_ptr()),
            Some(&mut len),
        )
    };
    unsafe {
        let _ = RegCloseKey(hkey);
    }
    if status == ERROR_SUCCESS && len >= 1 {
        // Windows StartupApproved convention: even first byte (0x02/0x06) = enabled, odd (0x03/0x07) = disabled.
        Some(buf[0] % 2 == 0)
    } else {
        None
    }
}

fn write_startup_approved(
    root: HKEY,
    subkey: &str,
    name: &str,
    enable: bool,
) -> Result<(), String> {
    let mut hkey = HKEY::default();
    let status = unsafe {
        RegCreateKeyExW(
            root,
            PCWSTR(wide(subkey).as_ptr()),
            None,
            None,
            REG_OPTION_NON_VOLATILE,
            KEY_SET_VALUE | KEY_WOW64_64KEY,
            None,
            &mut hkey,
            None,
        )
    };
    if status != ERROR_SUCCESS {
        return Err(format!("RegCreateKeyExW failed: {}", status.0));
    }
    let mut data = [0u8; 12];
    data[0] = if enable { 0x02 } else { 0x03 };
    let res = unsafe {
        RegSetValueExW(
            hkey,
            PCWSTR(wide(name).as_ptr()),
            None,
            REG_BINARY,
            Some(&data),
        )
    };
    unsafe {
        let _ = RegCloseKey(hkey);
    }
    if res == ERROR_SUCCESS {
        Ok(())
    } else {
        Err(format!("RegSetValueExW failed: {}", res.0))
    }
}

fn delete_startup_approved(root: HKEY, subkey: &str, name: &str) {
    let mut hkey = HKEY::default();
    if unsafe {
        RegOpenKeyExW(
            root,
            PCWSTR(wide(subkey).as_ptr()),
            None,
            KEY_SET_VALUE | KEY_WOW64_64KEY,
            &mut hkey,
        )
    } == ERROR_SUCCESS
    {
        unsafe {
            let _ = RegDeleteValueW(hkey, PCWSTR(wide(name).as_ptr()));
            let _ = RegCloseKey(hkey);
        }
    }
}

fn startup_folder_dirs() -> (Option<PathBuf>, Option<PathBuf>) {
    let user = std::env::var("APPDATA")
        .ok()
        .map(|v| PathBuf::from(v).join("Microsoft\\Windows\\Start Menu\\Programs\\Startup"));
    let common = std::env::var("ProgramData")
        .ok()
        .map(|v| PathBuf::from(v).join("Microsoft\\Windows\\Start Menu\\Programs\\Startup"));
    (user, common)
}

fn is_common_startup_path(path_str: &str) -> bool {
    let (_, common) = startup_folder_dirs();
    let Some(common_dir) = common else {
        return false;
    };
    let lhs = path_str.to_ascii_lowercase();
    let rhs = common_dir.to_string_lossy().to_ascii_lowercase();
    lhs.starts_with(&rhs)
}

fn is_valid_uwp_task_key(key_id: &str) -> bool {
    let prefix = format!("{UWP_STARTUP_ROOT}\\");
    let Some(rest) = key_id.strip_prefix(&prefix) else {
        return false;
    };
    if rest.contains("..") {
        return false;
    }
    let mut parts = rest.split('\\');
    match (parts.next(), parts.next(), parts.next()) {
        (Some(pkg), Some(task), None) => !pkg.is_empty() && !task.is_empty(),
        _ => false,
    }
}

fn resolve_exe_if_bare(target: &str) -> String {
    if target.is_empty() || target.contains('\\') || target.contains('/') || target.contains(':') {
        return target.to_string();
    }
    if let Ok(path_var) = std::env::var("PATH") {
        for dir in std::env::split_paths(&path_var) {
            let cand = dir.join(target);
            if cand.is_file() {
                return cand.to_string_lossy().into_owned();
            }
        }
    }
    target.to_string()
}

pub fn set_startup_enabled(
    loc: StartupLocation,
    key_id: &str,
    is_wow64: bool,
    enable: bool,
) -> Result<(), String> {
    match loc {
        StartupLocation::HkcuRun => {
            write_startup_approved(HKEY_CURRENT_USER, APPROVED_RUN, key_id, enable)
        }
        StartupLocation::HklmRun => {
            let sub = if is_wow64 {
                APPROVED_RUN32
            } else {
                APPROVED_RUN
            };
            write_startup_approved(HKEY_LOCAL_MACHINE, sub, key_id, enable)
        }
        StartupLocation::StartupFolder => {
            let fname = Path::new(key_id)
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or(key_id);
            let root = if is_common_startup_path(key_id) {
                HKEY_LOCAL_MACHINE
            } else {
                HKEY_CURRENT_USER
            };
            write_startup_approved(root, APPROVED_FOLDER, fname, enable)
        }
        StartupLocation::Uwp => {
            if !is_valid_uwp_task_key(key_id) {
                return Err("Invalid UWP startup task registry path".into());
            }
            let mut hkey = HKEY::default();
            let status = unsafe {
                RegOpenKeyExW(
                    HKEY_CURRENT_USER,
                    PCWSTR(wide(key_id).as_ptr()),
                    None,
                    KEY_SET_VALUE | KEY_WOW64_64KEY,
                    &mut hkey,
                )
            };
            if status != ERROR_SUCCESS {
                return Err(format!("RegOpenKeyExW failed: {}", status.0));
            }
            let val: u32 = if enable { 2 } else { 1 };
            let bytes = val.to_le_bytes();
            let res = unsafe {
                RegSetValueExW(
                    hkey,
                    PCWSTR(wide("State").as_ptr()),
                    None,
                    REG_DWORD,
                    Some(&bytes),
                )
            };
            unsafe {
                let _ = RegCloseKey(hkey);
            }
            if res == ERROR_SUCCESS {
                Ok(())
            } else {
                Err(format!("RegSetValueExW failed: {}", res.0))
            }
        }
    }
}

pub fn add_startup_app(loc: StartupLocation, name: &str, command: &str) -> Result<(), String> {
    let name = name.trim();
    let command = command.trim();
    if name.is_empty() || command.is_empty() {
        return Err(crate::t_pub(MsgKey::StartupErrEmpty));
    }
    let root = match loc {
        StartupLocation::HkcuRun => HKEY_CURRENT_USER,
        StartupLocation::HklmRun => HKEY_LOCAL_MACHINE,
        _ => return Err("Unsupported startup location".into()),
    };
    let mut hkey = HKEY::default();
    let status = unsafe {
        RegCreateKeyExW(
            root,
            PCWSTR(wide(RUN_KEY).as_ptr()),
            None,
            None,
            REG_OPTION_NON_VOLATILE,
            KEY_SET_VALUE | KEY_WOW64_64KEY,
            None,
            &mut hkey,
            None,
        )
    };
    if status != ERROR_SUCCESS {
        return Err(format!("RegCreateKeyExW failed: {}", status.0));
    }
    let wval = wide(command);
    let bytes = unsafe { std::slice::from_raw_parts(wval.as_ptr() as *const u8, wval.len() * 2) };
    let res =
        unsafe { RegSetValueExW(hkey, PCWSTR(wide(name).as_ptr()), None, REG_SZ, Some(bytes)) };
    unsafe {
        let _ = RegCloseKey(hkey);
    }
    if res != ERROR_SUCCESS {
        return Err(format!("RegSetValueExW failed: {}", res.0));
    }
    let _ = write_startup_approved(root, APPROVED_RUN, name, true);
    Ok(())
}

pub fn delete_startup_app(
    loc: StartupLocation,
    key_id: &str,
    is_wow64: bool,
) -> Result<(), String> {
    match loc {
        StartupLocation::HkcuRun | StartupLocation::HklmRun => {
            let root = if loc == StartupLocation::HklmRun {
                HKEY_LOCAL_MACHINE
            } else {
                HKEY_CURRENT_USER
            };
            let flags = KEY_WRITE
                | if is_wow64 {
                    KEY_WOW64_32KEY
                } else {
                    KEY_WOW64_64KEY
                };
            let mut hkey = HKEY::default();
            let status = unsafe {
                RegOpenKeyExW(root, PCWSTR(wide(RUN_KEY).as_ptr()), None, flags, &mut hkey)
            };
            if status != ERROR_SUCCESS {
                return Err(format!("RegOpenKeyExW failed: {}", status.0));
            }
            let res = unsafe { RegDeleteValueW(hkey, PCWSTR(wide(key_id).as_ptr())) };
            unsafe {
                let _ = RegCloseKey(hkey);
            }
            if res == ERROR_SUCCESS {
                let approved = if is_wow64 {
                    APPROVED_RUN32
                } else {
                    APPROVED_RUN
                };
                delete_startup_approved(root, approved, key_id);
                Ok(())
            } else {
                Err(format!("RegDeleteValueW failed: {}", res.0))
            }
        }
        StartupLocation::StartupFolder => {
            let p = Path::new(key_id);
            let meta = std::fs::symlink_metadata(p).map_err(|e| e.to_string())?;
            if meta.file_type().is_symlink() || !meta.is_file() {
                return Err("Refusing to delete non-regular file in Startup folder".into());
            }
            let canon_parent = p
                .parent()
                .ok_or_else(|| "Invalid Startup folder path".to_string())?
                .canonicalize()
                .map_err(|e| e.to_string())?;
            let (user_dir, common_dir) = startup_folder_dirs();
            let matches_dir = |opt: &Option<PathBuf>| {
                opt.as_ref()
                    .and_then(|d| d.canonicalize().ok())
                    .is_some_and(|d| d == canon_parent)
            };
            let is_common = matches_dir(&common_dir);
            if !is_common && !matches_dir(&user_dir) {
                return Err("Path is outside Windows Startup folders".into());
            }
            std::fs::remove_file(p).map_err(|e| e.to_string())?;
            if let Some(fname) = p.file_name().and_then(|s| s.to_str()) {
                let root = if is_common {
                    HKEY_LOCAL_MACHINE
                } else {
                    HKEY_CURRENT_USER
                };
                delete_startup_approved(root, APPROVED_FOLDER, fname);
            }
            Ok(())
        }
        StartupLocation::Uwp => set_startup_enabled(StartupLocation::Uwp, key_id, false, false),
    }
}

fn enum_subkeys_hkcu(path: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut hkey = HKEY::default();
    if unsafe {
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(wide(path).as_ptr()),
            None,
            KEY_READ | KEY_WOW64_64KEY,
            &mut hkey,
        )
    } != ERROR_SUCCESS
    {
        return out;
    }
    let mut idx = 0u32;
    loop {
        let mut buf = [0u16; 260];
        let mut len = buf.len() as u32;
        let st = unsafe {
            RegEnumKeyExW(
                hkey,
                idx,
                Some(PWSTR(buf.as_mut_ptr())),
                &mut len,
                None,
                None,
                None,
                None,
            )
        };
        idx += 1;
        if st == ERROR_NO_MORE_ITEMS {
            break;
        }
        if st == ERROR_SUCCESS && len > 0 {
            out.push(String::from_utf16_lossy(&buf[..len as usize]));
        }
    }
    unsafe {
        let _ = RegCloseKey(hkey);
    }
    out
}

fn read_dword_hkcu(path: &str, value: &str) -> Option<u32> {
    let mut hkey = HKEY::default();
    if unsafe {
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(wide(path).as_ptr()),
            None,
            KEY_READ | KEY_WOW64_64KEY,
            &mut hkey,
        )
    } != ERROR_SUCCESS
    {
        return None;
    }
    let mut data = [0u8; 4];
    let mut len = 4u32;
    let mut ty = REG_VALUE_TYPE(0);
    let st = unsafe {
        RegQueryValueExW(
            hkey,
            PCWSTR(wide(value).as_ptr()),
            None,
            Some(&mut ty),
            Some(data.as_mut_ptr()),
            Some(&mut len),
        )
    };
    unsafe {
        let _ = RegCloseKey(hkey);
    }
    if st == ERROR_SUCCESS && len == 4 {
        Some(u32::from_le_bytes(data))
    } else {
        None
    }
}
