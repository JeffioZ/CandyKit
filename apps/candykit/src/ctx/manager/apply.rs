use super::registry::*;
use super::*;
use candykit_core::i18n::MsgKey;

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
        EntryKind::ShellNew if !entry.is_hklm => {
            let (from_name, to_name) = if next_mode == DisplayMode::Disabled {
                ("ShellNew", "ShellNew_CandyKitDisabled")
            } else {
                ("ShellNew_CandyKitDisabled", "ShellNew")
            };
            rename_key_wow64(HKEY_CURRENT_USER, &entry.subkey_rel, from_name, to_name)?;
            clear_shellnew_cache();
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
    // Write the op list into CandyKit's private data directory (not the shared
    // `%TEMP%`) under an unpredictable name to shrink the pre-UAC tamper window.
    let nonce = {
        use std::hash::{BuildHasher, Hasher};
        let mut h = std::collections::hash_map::RandomState::new().build_hasher();
        h.write_u64(seq);
        h.write_u32(std::process::id());
        h.write_u128(
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0),
        );
        h.finish()
    };
    let ops_dir = crate::paths::resolve().root().join("elevated");
    std::fs::create_dir_all(&ops_dir).map_err(|e| e.to_string())?;
    let temp_path = ops_dir.join(format!("candykit-ctx-ops-{nonce:016x}.txt"));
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
        return Err(crate::t_pub(MsgKey::CtxmUacCancelled));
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
        Err(crate::t_pub(MsgKey::CtxmUacFailed))
    }
}

/// Adds a custom `ShellNew` entry under `HKCU\Software\Classes\<ext>\ShellNew`
/// (current user only, zero UAC, takes effect immediately).
pub fn add_custom_shellnew(
    ext: &str,
    name: &str,
    template_path: Option<&str>,
) -> Result<(), String> {
    let clean_ext = ext.trim().to_ascii_lowercase();
    let valid_ext = clean_ext.starts_with('.')
        && clean_ext.len() >= 2
        && clean_ext.len() <= 16
        && clean_ext[1..]
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'+'));
    if !valid_ext {
        return Err(crate::t_pub(MsgKey::CtxmErrInvalidExt));
    }
    let clean_name = name.trim().replace(['\t', '\r', '\n'], " ");
    let clean_tpl = template_path
        .unwrap_or("")
        .trim()
        .replace(['\t', '\r', '\n'], " ");

    let ext_key = format!("Software\\Classes\\{clean_ext}");
    let hklm_ext_key = format!("SOFTWARE\\Classes\\{clean_ext}");
    let existing_prog = crate::reg::read_sz(HKEY_CLASSES_ROOT, &clean_ext, None, true)
        .filter(|s| !s.is_empty())
        .or_else(|| {
            crate::reg::read_sz(HKEY_LOCAL_MACHINE, &hklm_ext_key, None, true)
                .filter(|s| !s.is_empty())
        });
    if existing_prog.is_none() {
        let prog_id = format!("CandyKit.NewFile.{}", clean_ext.trim_start_matches('.'));
        set_sz(HKEY_CURRENT_USER, &ext_key, "", &prog_id)?;
        let _ = set_sz(
            HKEY_CURRENT_USER,
            &format!("Software\\Classes\\{prog_id}"),
            "",
            &clean_name,
        );
    }
    let _ = delete_tree_wow64(
        HKEY_CURRENT_USER,
        &format!("{ext_key}\\ShellNew_CandyKitDisabled"),
    );
    let sn_key = format!("{ext_key}\\ShellNew");
    if clean_tpl.is_empty() {
        let _ = delete_value(HKEY_CURRENT_USER, &sn_key, "FileName");
        set_sz(HKEY_CURRENT_USER, &sn_key, "NullFile", "")?;
    } else {
        let _ = delete_value(HKEY_CURRENT_USER, &sn_key, "NullFile");
        set_sz(HKEY_CURRENT_USER, &sn_key, "FileName", &clean_tpl)?;
    }
    set_sz(HKEY_CURRENT_USER, &sn_key, "CandyKitCustom", "1")?;
    if !clean_name.is_empty() {
        let _ = set_sz(HKEY_CURRENT_USER, &sn_key, "CandyKitLabel", &clean_name);
    }
    clear_shellnew_cache();
    notify_assoc_changed();
    Ok(())
}

/// Removes a CandyKit-added custom `ShellNew` key (zero UAC for HKCU entries;
/// falls back to elevated delete for legacy HKLM custom entries).
pub fn delete_custom_shellnew(parent_rel: &str, is_hklm: bool) -> Result<(), String> {
    if !is_hklm {
        if !parent_rel
            .to_ascii_lowercase()
            .starts_with("software\\classes\\")
            || parent_rel.contains("..")
        {
            return Err("Invalid registry path".into());
        }
        let active_key = format!("{parent_rel}\\ShellNew");
        let disabled_key = format!("{parent_rel}\\ShellNew_CandyKitDisabled");
        let r1 = delete_tree_wow64(HKEY_CURRENT_USER, &active_key);
        let r2 = delete_tree_wow64(HKEY_CURRENT_USER, &disabled_key);
        if r1.is_err() && r2.is_err() {
            return r1;
        }
        clear_shellnew_cache();
        notify_assoc_changed();
        return Ok(());
    }
    let body = format!("shellnew_del\t{parent_rel}\n");
    run_elevated_script(&body)?;
    clear_shellnew_cache();
    notify_assoc_changed();
    Ok(())
}

/// Windows initial-install default `ShellNew` extensions.
/// Note: Windows 11 24H2 (build 26100+) removed WordPad, so `.rtf` is only
/// treated as a built-in default on Windows 10 / Windows 11 <= 23H2.
pub fn default_shellnew_exts() -> &'static [&'static str] {
    if crate::system::windows_build() >= 26100 {
        &[".txt", ".bmp", ".zip", ".lnk"]
    } else {
        &[".txt", ".bmp", ".rtf", ".zip", ".lnk"]
    }
}

/// Returns true if `HKCU\Software\Classes\<ext>` has an explicit empty `(default)` value
/// that shadows a non-empty `HKLM\SOFTWARE\Classes\<ext>` ProgId (which causes Explorer's
/// `CNewMenu` to hide the extension from the New submenu).
pub fn hkcu_empty_default_shadows_hklm(ext: &str) -> bool {
    let hkcu_key = format!("Software\\Classes\\{ext}");
    let hklm_key = format!("SOFTWARE\\Classes\\{ext}");
    let hkcu_empty = crate::reg::read_sz(HKEY_CURRENT_USER, &hkcu_key, None, true)
        .is_some_and(|s| s.trim().is_empty());
    let hklm_present = crate::reg::read_sz(HKEY_LOCAL_MACHINE, &hklm_key, None, true)
        .is_some_and(|s| !s.trim().is_empty());
    hkcu_empty && hklm_present
}

/// Returns true if `HKLM\SOFTWARE\Classes\.zip\ShellNew` exists without `ItemName`
/// or `HKCU\Software\Classes\.zip` shadows `HKLM`'s `CompressedFolder` with an empty default.
pub fn zip_shellnew_needs_item_name() -> bool {
    if hkcu_empty_default_shadows_hklm(".zip") {
        return true;
    }
    let key = "SOFTWARE\\Classes\\.zip\\ShellNew";
    if let Some(h) = open_key(HKEY_LOCAL_MACHINE, key, false) {
        unsafe {
            let _ = RegCloseKey(h);
        }
        !value_exists(HKEY_LOCAL_MACHINE, key, "ItemName")
    } else {
        false
    }
}

/// Restores Windows default "New" menu items and non-destructively disables
/// third-party `ShellNew` entries (HKCU custom items handled directly without UAC;
/// HKLM changes applied in a single UAC batch when needed).
pub fn restore_default_shellnew(items: &[ManagedEntry], keep_custom: bool) -> Result<(), String> {
    let mut body = String::new();
    let mut hkcu_changed = false;
    for &ext in default_shellnew_exts() {
        // Clear any empty HKCU `(default)` value that shadows HKLM's built-in ProgId.
        if hkcu_empty_default_shadows_hklm(ext) {
            let hkcu_key = format!("Software\\Classes\\{ext}");
            if delete_value(HKEY_CURRENT_USER, &hkcu_key, "").is_ok() {
                hkcu_changed = true;
            }
        }
        if let Some(entry) = items
            .iter()
            .find(|e| e.kind == EntryKind::ShellNew && e.raw_key.eq_ignore_ascii_case(ext))
        {
            if entry.mode == DisplayMode::Disabled {
                if entry.is_hklm {
                    body.push_str(&format!("shellnew\t{}\tnormal\n", entry.subkey_rel));
                } else {
                    rename_key_wow64(
                        HKEY_CURRENT_USER,
                        &entry.subkey_rel,
                        "ShellNew_CandyKitDisabled",
                        "ShellNew",
                    )?;
                    hkcu_changed = true;
                }
            }
            if ext == ".zip"
                && open_key(
                    HKEY_LOCAL_MACHINE,
                    "SOFTWARE\\Classes\\.zip\\ShellNew",
                    false,
                )
                .map(|h| unsafe {
                    let _ = RegCloseKey(h);
                })
                .is_some()
                && !value_exists(
                    HKEY_LOCAL_MACHINE,
                    "SOFTWARE\\Classes\\.zip\\ShellNew",
                    "ItemName",
                )
            {
                body.push_str("shellnew_ensure_default\t.zip\n");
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
            if entry.is_hklm {
                body.push_str(&format!("shellnew\t{}\tdisabled\n", entry.subkey_rel));
            } else {
                rename_key_wow64(
                    HKEY_CURRENT_USER,
                    &entry.subkey_rel,
                    "ShellNew",
                    "ShellNew_CandyKitDisabled",
                )?;
                hkcu_changed = true;
            }
        }
    }
    if !body.is_empty() {
        run_elevated_script(&body)?;
        clear_shellnew_cache();
        notify_assoc_changed();
    } else if hkcu_changed {
        clear_shellnew_cache();
        notify_assoc_changed();
    }
    Ok(())
}

/// Validates a SendTo shortcut display name for Windows filename safety.
pub fn is_valid_sendto_name(name: &str) -> bool {
    let trimmed = name.trim();
    if trimmed.is_empty() || trimmed.len() > 80 || trimmed.ends_with('.') {
        return false;
    }
    if trimmed.chars().any(|c| {
        matches!(c, '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|') || c.is_control()
    }) {
        return false;
    }
    let upper = trimmed.to_ascii_uppercase();
    !matches!(
        upper.as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    )
}

/// Adds a custom `.lnk` shortcut to `%APPDATA%\Microsoft\Windows\SendTo` (zero UAC).
pub fn add_custom_sendto(name: &str, target_path: &str, args: &str) -> Result<String, String> {
    let clean_name = name.trim();
    if !is_valid_sendto_name(clean_name) {
        return Err(crate::t_pub(MsgKey::CtxmErrInvalidName));
    }
    let clean_target = crate::reg::expand_env_vars(target_path.trim().trim_matches('"'));
    if clean_target.is_empty() || !Path::new(&clean_target).exists() {
        return Err(crate::t_pub(MsgKey::CtxmErrTargetMissing));
    }
    let dir = sendto_dir().ok_or_else(|| "APPDATA unavailable".to_string())?;
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let filename = format!("{clean_name}.lnk");
    let lnk_path = dir.join(&filename);
    if lnk_path.exists() {
        return Err(crate::t_args(MsgKey::CtxmErrExists, &[&filename]));
    }
    create_lnk_shortcut(&lnk_path, &clean_target, args.trim(), SENDTO_CUSTOM_MARKER)?;
    notify_assoc_changed();
    Ok(filename)
}

/// Removes a custom `.lnk` shortcut from `%APPDATA%\Microsoft\Windows\SendTo` (zero UAC).
pub fn delete_custom_sendto(filename: &str) -> Result<(), String> {
    if filename.is_empty()
        || filename.contains('\\')
        || filename.contains('/')
        || filename.contains("..")
    {
        return Err(crate::t_pub(MsgKey::CtxmErrInvalidName));
    }
    let dir = sendto_dir().ok_or_else(|| "APPDATA unavailable".to_string())?;
    let active = dir.join(filename);
    let legacy = dir.join("_Disabled").join(filename);
    if active.exists() {
        std::fs::remove_file(&active).map_err(|e| e.to_string())?;
    }
    if legacy.exists() {
        std::fs::remove_file(&legacy).map_err(|e| e.to_string())?;
    }
    notify_assoc_changed();
    Ok(())
}

/// Restores Windows default "Send to" items and non-destructively hides
/// third-party entries via `FILE_ATTRIBUTE_HIDDEN` (zero UAC, instant).
pub fn restore_default_sendto(items: &[ManagedEntry], keep_custom: bool) -> Result<(), String> {
    let dir = sendto_dir().ok_or_else(|| "APPDATA unavailable".to_string())?;
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let legacy_dir = dir.join("_Disabled");
    let default_profile_dir =
        PathBuf::from(r"C:\Users\Default\AppData\Roaming\Microsoft\Windows\SendTo");
    let mut restored_specs = Vec::new();

    for spec in DEFAULT_SENDTO_ITEMS {
        if let Some(existing) = items
            .iter()
            .find(|e| e.kind == EntryKind::SendTo && matches_sendto_spec(&e.raw_key, &spec))
        {
            let active_path = dir.join(&existing.subkey_rel);
            let legacy_path = legacy_dir.join(&existing.subkey_rel);
            if legacy_path.exists() && !active_path.exists() {
                std::fs::rename(&legacy_path, &active_path).map_err(|e| e.to_string())?;
                let _ = std::fs::remove_dir(&legacy_dir);
            }
            if active_path.exists() && is_file_hidden(&active_path) {
                set_file_hidden(&active_path, false)?;
            }
        } else {
            let active_path = dir.join(spec.filename);
            let default_src = default_profile_dir.join(spec.filename);
            if default_src.is_file() && std::fs::copy(&default_src, &active_path).is_ok() {
                let _ = set_file_hidden(&active_path, false);
            } else {
                std::fs::write(&active_path, b"").map_err(|e| e.to_string())?;
            }
            restored_specs.push(spec);
        }
    }
    if !restored_specs.is_empty() {
        ensure_sendto_desktop_ini(&dir, &restored_specs);
    }

    for entry in items.iter().filter(|e| e.kind == EntryKind::SendTo) {
        if entry.is_builtin {
            if entry.mode == DisplayMode::Disabled {
                let active_path = dir.join(&entry.subkey_rel);
                let legacy_path = legacy_dir.join(&entry.subkey_rel);
                if legacy_path.exists() && !active_path.exists() {
                    std::fs::rename(&legacy_path, &active_path).map_err(|e| e.to_string())?;
                    let _ = std::fs::remove_dir(&legacy_dir);
                }
                if active_path.exists() && is_file_hidden(&active_path) {
                    set_file_hidden(&active_path, false)?;
                }
            }
            continue;
        }
        if entry.is_custom_sendto() && keep_custom {
            continue;
        }
        if entry.mode != DisplayMode::Disabled {
            let active_path = dir.join(&entry.subkey_rel);
            if active_path.exists() {
                set_file_hidden(&active_path, true)?;
            }
        }
    }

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
    let mut any_shellnew = false;
    for p in patches {
        if p.is_shell_new {
            any_shellnew = true;
        } else if p.mode != DisplayMode::Disabled
            && p.subkey_rel.starts_with('{')
            && p.subkey_rel.ends_with('}')
        {
            let _ = delete_value(HKEY_CURRENT_USER, BLOCKED_KEY, &p.subkey_rel);
        }
    }
    if any_shellnew {
        clear_shellnew_cache();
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
    // Defense-in-depth: only accept op files produced by `run_elevated_script`.
    let path_ref = std::path::Path::new(path);
    let name_ok = path_ref
        .file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n.starts_with("candykit-ctx-ops-") && n.ends_with(".txt"));
    if !name_ok {
        return 1;
    }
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
                ".zip" => {
                    let _ = set_sz(
                        HKEY_LOCAL_MACHINE,
                        &sn_key,
                        "ItemName",
                        "@%SystemRoot%\\system32\\zipfldr.dll,-10194",
                    );
                    set_binary(HKEY_LOCAL_MACHINE, &sn_key, "Data", &EMPTY_ZIP)
                }
                ".lnk" => {
                    let _ = set_sz(
                        HKEY_LOCAL_MACHINE,
                        &sn_key,
                        "ItemName",
                        "@shell32.dll,-30397",
                    );
                    set_sz(
                        HKEY_LOCAL_MACHINE,
                        &sn_key,
                        "Command",
                        "rundll32.exe appwiz.cpl,NewLinkHere %1",
                    )
                }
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
        return Err(crate::t_pub(MsgKey::CtxmErrProtectedEntry));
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
        return Err(crate::t_pub(MsgKey::CtxmErrRegUnavailable));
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
        let mut body = String::new();
        for subkey in hklm_keys {
            body.push_str(&format!("delete\t{subkey}\n"));
        }
        run_elevated_script(&body)?;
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
