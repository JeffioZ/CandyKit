use super::*;

// ---- Low-level Registry Helpers --------------------------------------------

pub(super) fn open_key(root: HKEY, path: &str, write: bool) -> Option<HKEY> {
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

pub(super) fn create_key(root: HKEY, path: &str) -> Option<HKEY> {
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

pub(super) fn value_exists(root: HKEY, path: &str, name: &str) -> bool {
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

pub(super) fn set_sz(root: HKEY, path: &str, name: &str, value: &str) -> Result<(), String> {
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

pub(super) fn delete_value(root: HKEY, path: &str, name: &str) -> Result<(), String> {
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

pub(super) fn enum_subkeys(root: HKEY, path: &str) -> Vec<String> {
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

pub(super) fn notify_assoc_changed() {
    unsafe {
        SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None);
    }
}

/// Clears Explorer's cached New-menu extension list so `ShellNew` changes appear
/// without requiring a manual Explorer restart.
pub(super) fn clear_shellnew_cache() {
    let _ = delete_tree_wow64(
        HKEY_CURRENT_USER,
        "Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\Discardable\\PostSetup\\ShellNew",
    );
}

pub(super) fn open_key_write_strict(root: HKEY, path: &str) -> Result<Option<HKEY>, String> {
    let mut hkey = HKEY::default();
    let status = unsafe {
        RegOpenKeyExW(
            root,
            PCWSTR(wide(path).as_ptr()),
            None,
            KEY_ALL_ACCESS | KEY_WOW64_64KEY,
            &mut hkey,
        )
    };
    if status == ERROR_SUCCESS {
        return Ok(Some(hkey));
    }
    if status == ERROR_FILE_NOT_FOUND {
        return Ok(None);
    }
    // Fallback to KEY_READ | KEY_WRITE if DACL does not grant WRITE_DAC / WRITE_OWNER.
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
pub(super) fn delete_tree_wow64(root: HKEY, subkey: &str) -> Result<(), String> {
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
pub(super) fn rename_key_wow64(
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

pub(super) fn read_blocked_set(root: HKEY) -> HashSet<String> {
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

pub(super) fn blocked_clsids() -> (HashSet<String>, HashSet<String>) {
    (
        read_blocked_set(HKEY_CURRENT_USER),
        read_blocked_set(HKEY_LOCAL_MACHINE),
    )
}

pub(super) fn clsid_exists(clsid: &str) -> bool {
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

pub(super) fn clsid_inproc_dll(clsid: &str) -> String {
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

pub(super) fn clsid_default_icon(clsid: &str) -> String {
    let p = format!("CLSID\\{clsid}\\DefaultIcon");
    crate::reg::read_sz(HKEY_CLASSES_ROOT, &p, None, true).unwrap_or_default()
}

pub(super) fn lookup_app_paths_exe(name: &str) -> Option<String> {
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

pub(super) fn resolve_com_verb_clsid(
    root_key: HKEY,
    verb_rel: &str,
    cmd_rel: &str,
) -> Option<String> {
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

pub(super) fn is_generic_container_dir(dir: &Path) -> bool {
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

pub(super) fn is_auxiliary_exe_name(stem_lower: &str) -> bool {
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
pub(super) fn find_nearby_app_exe(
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

pub(super) fn find_msix_fallback_icon(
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

pub(super) fn extract_clsid_icon(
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

pub(super) fn extract_exe_from_command(cmd: &str) -> Option<String> {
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

pub(super) fn is_file_broken(raw_file: &str) -> bool {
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

pub(super) fn is_path_broken(raw_path: &str) -> bool {
    let Some(exe) = extract_exe_from_command(raw_path) else {
        return false;
    };
    is_file_broken(&exe)
}

pub(super) fn sendto_dir() -> Option<PathBuf> {
    std::env::var_os("APPDATA").map(|app| PathBuf::from(app).join("Microsoft\\Windows\\SendTo"))
}

pub(super) fn is_builtin_sendto_file(fname_lower: &str, lnk_target: &str) -> bool {
    if DEFAULT_SENDTO_ITEMS
        .iter()
        .any(|s| s.filename.eq_ignore_ascii_case(fname_lower))
    {
        return true;
    }
    if fname_lower.ends_with(".desklink")
        || fname_lower.ends_with(".zfsendtotarget")
        || fname_lower.ends_with(".mydocs")
        || fname_lower.ends_with(".mapimail")
        || fname_lower == "fax recipient.lnk"
        || fname_lower == "bluetooth.lnk"
    {
        return true;
    }
    let target_low = lnk_target.to_ascii_lowercase();
    target_low.ends_with("\\system32\\fsquirt.exe") || target_low.ends_with("\\system32\\wfs.exe")
}

/// Reads `(target_path, description)` from a `.lnk` file strictly read-only via `IShellLinkW`.
pub(super) fn read_lnk_metadata(path: &Path) -> Option<(String, String)> {
    use windows::Win32::System::Com::{
        CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
        CoUninitialize, IPersistFile, STGM_READ,
    };
    use windows::Win32::UI::Shell::{IShellLinkW, SLGP_UNCPRIORITY, ShellLink};
    use windows::core::Interface;

    unsafe {
        let changed_mode: i32 = 0x8001_0106u32 as i32;
        let apartment = CoInitializeEx(None, COINIT_APARTMENTTHREADED).0;
        let owned = if apartment >= 0 {
            true
        } else if apartment == changed_mode {
            false
        } else {
            return None;
        };
        let result = (|| {
            let link: IShellLinkW =
                CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
            let wide_path = windows::core::HSTRING::from(path.as_os_str());
            let file: IPersistFile = link.cast().ok()?;
            file.Load(&wide_path, STGM_READ).ok()?;

            let mut target_buf = [0u16; 1024];
            let mut find = windows::Win32::Storage::FileSystem::WIN32_FIND_DATAW::default();
            let target = if link
                .GetPath(&mut target_buf, &mut find, SLGP_UNCPRIORITY.0 as u32)
                .is_ok()
            {
                let len = target_buf
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(target_buf.len());
                String::from_utf16_lossy(&target_buf[..len])
            } else {
                String::new()
            };

            let mut desc_buf = [0u16; 260];
            let desc = if link.GetDescription(&mut desc_buf).is_ok() {
                let len = desc_buf
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(desc_buf.len());
                String::from_utf16_lossy(&desc_buf[..len])
            } else {
                String::new()
            };
            Some((target, desc))
        })();
        if owned {
            CoUninitialize();
        }
        result
    }
}

/// Creates a `.lnk` shortcut via `IShellLinkW` + `IPersistFile::Save`.
pub(super) fn create_lnk_shortcut(
    lnk_path: &Path,
    target_path: &str,
    args: &str,
    description: &str,
) -> Result<(), String> {
    use windows::Win32::System::Com::{
        CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
        CoUninitialize, IPersistFile,
    };
    use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};
    use windows::core::Interface;

    unsafe {
        let changed_mode: i32 = 0x8001_0106u32 as i32;
        let apartment = CoInitializeEx(None, COINIT_APARTMENTTHREADED).0;
        let owned = if apartment >= 0 {
            true
        } else if apartment == changed_mode {
            false
        } else {
            return Err("COM initialization failed".into());
        };
        let result: Result<(), String> = (|| {
            let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)
                .map_err(|e| e.to_string())?;
            let w_target = wide(target_path);
            link.SetPath(PCWSTR(w_target.as_ptr()))
                .map_err(|e| e.to_string())?;
            if !args.is_empty() {
                let w_args = wide(args);
                link.SetArguments(PCWSTR(w_args.as_ptr()))
                    .map_err(|e| e.to_string())?;
            }
            let target_p = Path::new(target_path);
            let work_dir = if target_p.is_dir() {
                Some(target_p)
            } else {
                target_p.parent()
            };
            if let Some(wd) = work_dir {
                let w_wd = wide(&wd.to_string_lossy());
                let _ = link.SetWorkingDirectory(PCWSTR(w_wd.as_ptr()));
            }
            if !description.is_empty() {
                let w_desc = wide(description);
                let _ = link.SetDescription(PCWSTR(w_desc.as_ptr()));
            }
            let file: IPersistFile = link.cast().map_err(|e| e.to_string())?;
            let w_lnk = wide(&lnk_path.to_string_lossy());
            file.Save(PCWSTR(w_lnk.as_ptr()), true)
                .map_err(|e| e.to_string())?;
            Ok(())
        })();
        if owned {
            CoUninitialize();
        }
        result
    }
}

/// Decodes UTF-16LE/BE (with BOM) or UTF-8 `desktop.ini` bytes to a Rust `String`.
pub(super) fn decode_ini_bytes(bytes: &[u8]) -> String {
    if bytes.starts_with(&[0xFF, 0xFE]) {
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
        String::from_utf8_lossy(bytes).into_owned()
    }
}

/// Ensures `desktop.ini` in `dir` contains `[LocalizedFileNames]` entries for
/// the specified built-in SendTo items without clobbering existing lines.
pub(super) fn ensure_sendto_desktop_ini(dir: &Path, specs: &[DefaultSendToSpec]) {
    use windows::Win32::Storage::FileSystem::{
        FILE_ATTRIBUTE_READONLY, FILE_ATTRIBUTE_SYSTEM, FILE_FLAGS_AND_ATTRIBUTES,
    };

    if specs.is_empty() {
        return;
    }
    let ini_path = dir.join("desktop.ini");
    let existing = std::fs::read(&ini_path)
        .ok()
        .map(|bytes| decode_ini_bytes(&bytes));

    let mut lines: Vec<String> = existing
        .as_deref()
        .map(|t| t.lines().map(str::to_string).collect())
        .unwrap_or_default();

    let mut existing_keys: HashSet<String> = HashSet::new();
    let mut loc_header_idx: Option<usize> = None;
    let mut in_loc = false;
    for (i, line) in lines.iter().enumerate() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            in_loc = trimmed.eq_ignore_ascii_case("[LocalizedFileNames]");
            if in_loc {
                loc_header_idx = Some(i);
            }
            continue;
        }
        if in_loc && let Some((k, _)) = trimmed.split_once('=') {
            existing_keys.insert(k.trim().to_ascii_lowercase());
        }
    }

    let missing_lines: Vec<String> = specs
        .iter()
        .filter(|s| !existing_keys.contains(&s.filename.to_ascii_lowercase()))
        .map(|s| format!("{}={}", s.filename, s.localized_spec))
        .collect();
    if missing_lines.is_empty() {
        return;
    }

    if let Some(idx) = loc_header_idx {
        let insert_at = idx + 1;
        for (offset, entry) in missing_lines.into_iter().enumerate() {
            lines.insert(insert_at + offset, entry);
        }
    } else {
        if !lines.is_empty() && !lines.last().is_some_and(|l| l.trim().is_empty()) {
            lines.push(String::new());
        }
        lines.push("[LocalizedFileNames]".into());
        lines.extend(missing_lines);
    }

    let content = format!("{}\r\n", lines.join("\r\n"));
    let w_ini = wide(&ini_path.to_string_lossy());
    if ini_path.exists() {
        unsafe {
            let attrs = GetFileAttributesW(PCWSTR(w_ini.as_ptr()));
            if attrs != INVALID_FILE_ATTRIBUTES {
                let clear = attrs
                    & !(FILE_ATTRIBUTE_HIDDEN.0
                        | FILE_ATTRIBUTE_SYSTEM.0
                        | FILE_ATTRIBUTE_READONLY.0);
                let _ =
                    SetFileAttributesW(PCWSTR(w_ini.as_ptr()), FILE_FLAGS_AND_ATTRIBUTES(clear));
            }
        }
    }
    // Write UTF-16LE with BOM (Windows native desktop.ini format).
    let mut out_bytes = Vec::with_capacity(2 + content.len() * 2);
    out_bytes.extend_from_slice(&[0xFF, 0xFE]);
    for u in content.encode_utf16() {
        out_bytes.extend_from_slice(&u.to_le_bytes());
    }
    if std::fs::write(&ini_path, &out_bytes).is_ok() {
        unsafe {
            let _ = SetFileAttributesW(
                PCWSTR(w_ini.as_ptr()),
                FILE_FLAGS_AND_ATTRIBUTES(FILE_ATTRIBUTE_HIDDEN.0 | FILE_ATTRIBUTE_SYSTEM.0),
            );
            let w_dir = wide(&dir.to_string_lossy());
            let dir_attrs = GetFileAttributesW(PCWSTR(w_dir.as_ptr()));
            if dir_attrs != INVALID_FILE_ATTRIBUTES {
                let _ = SetFileAttributesW(
                    PCWSTR(w_dir.as_ptr()),
                    FILE_FLAGS_AND_ATTRIBUTES(dir_attrs | FILE_ATTRIBUTE_READONLY.0),
                );
            }
        }
    }
}

pub(super) fn read_desktop_ini_localized_names(dir: &Path) -> HashMap<String, String> {
    let mut map = HashMap::new();
    let ini = dir.join("desktop.ini");
    let Ok(bytes) = std::fs::read(&ini) else {
        return map;
    };
    let text = decode_ini_bytes(&bytes);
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

pub(super) fn is_file_hidden(path: &Path) -> bool {
    let attrs = unsafe { GetFileAttributesW(PCWSTR(wide(&path.to_string_lossy()).as_ptr())) };
    attrs != INVALID_FILE_ATTRIBUTES && (attrs & FILE_ATTRIBUTE_HIDDEN.0) != 0
}

pub(super) fn set_file_hidden(path: &Path, hidden: bool) -> Result<(), String> {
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
