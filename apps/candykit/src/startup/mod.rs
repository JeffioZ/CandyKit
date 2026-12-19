//! Startup Apps, Scheduled Tasks, and Windows Services inspection & management.
//!
//! Safety principles:
//! - Read-only background scanning; never executes untrusted binaries.
//! - Multi-signal Microsoft system classification (`svchost.exe` -> `ServiceDll`,
//!   file version `CompanyName`, Windows Catalog / Authenticode signature, and
//!   per-user service flags) with path-keyed deduplication.
//! - All admin-required mutations batch into a single UAC prompt via CandyKit's
//!   existing `--ctx-elevated` helper.

pub mod apps;
pub mod services;
pub mod tasks;

use std::collections::HashMap;
use std::os::windows::process::CommandExt;
use std::path::Path;

use windows::Win32::Foundation::{CloseHandle, ERROR_SUCCESS, GENERIC_READ, HANDLE};
use windows::Win32::Security::Cryptography::Catalog::{
    CryptCATAdminAcquireContext2, CryptCATAdminCalcHashFromFileHandle2,
    CryptCATAdminEnumCatalogFromHash, CryptCATAdminReleaseCatalogContext,
    CryptCATAdminReleaseContext,
};
use windows::Win32::Security::WinTrust::{
    WINTRUST_ACTION_GENERIC_VERIFY_V2, WINTRUST_DATA, WINTRUST_DATA_0, WINTRUST_FILE_INFO,
    WTD_CHOICE_FILE, WTD_REVOKE_NONE, WTD_STATEACTION_CLOSE, WTD_STATEACTION_VERIFY, WTD_UI_NONE,
    WinVerifyTrust,
};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_READ, GetFileVersionInfoSizeW,
    GetFileVersionInfoW, OPEN_EXISTING, VerQueryValueW,
};
use windows::Win32::System::Registry::{
    HKEY_CURRENT_USER, KEY_SET_VALUE, KEY_WOW64_64KEY, REG_OPTION_NON_VOLATILE, REG_SZ,
    RegCloseKey, RegCreateKeyExW, RegSetValueExW,
};
use windows::core::{GUID, PCWSTR, PWSTR};

use crate::wide;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StartupLocation {
    HkcuRun,
    HklmRun,
    StartupFolder,
    Uwp,
}

impl StartupLocation {
    pub fn code(self) -> &'static str {
        match self {
            StartupLocation::HkcuRun => "hkcu",
            StartupLocation::HklmRun => "hklm",
            StartupLocation::StartupFolder => "folder",
            StartupLocation::Uwp => "uwp",
        }
    }

    pub fn from_code(s: &str) -> Option<Self> {
        match s {
            "hkcu" => Some(StartupLocation::HkcuRun),
            "hklm" => Some(StartupLocation::HklmRun),
            "folder" => Some(StartupLocation::StartupFolder),
            "uwp" => Some(StartupLocation::Uwp),
            _ => None,
        }
    }
}

#[derive(Clone)]
pub struct StartupAppItem {
    pub id: String,
    pub name: String,
    pub publisher: String,
    pub location: StartupLocation,
    pub enabled: bool,
    pub requires_admin: bool,
    pub signed: bool,
    pub broken: bool,
    pub command: String,
    pub target_path: String,
    pub reg_source: String,
    /// Registry value name (Run), file path (StartupFolder), or subkey (UWP).
    pub key_id: String,
    /// True if stored under WOW6432Node (`Run32` approved key).
    pub is_wow64: bool,
    pub icon: Option<cpui::Bitmap>,
    pub icon_light_glyph: bool,
    pub icon_dark_glyph: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TaskTriggerKind {
    Logon,
    Boot,
    Schedule,
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TaskRunState {
    Ready,
    Running,
    Disabled,
}

#[derive(Clone)]
pub struct ScheduledTaskItem {
    pub id: String,
    pub name: String,
    pub folder: String,
    pub full_path: String,
    pub author: String,
    pub is_microsoft: bool,
    pub trigger_kind: TaskTriggerKind,
    pub trigger_text: String,
    pub state: TaskRunState,
    pub enabled: bool,
    pub requires_admin: bool,
    pub last_run: String,
    pub next_run: String,
    pub last_result_code: i32,
    pub command: String,
    pub target_path: String,
    pub icon: Option<cpui::Bitmap>,
    pub icon_light_glyph: bool,
    pub icon_dark_glyph: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ServiceStartType {
    Auto,
    DelayedAuto,
    Manual,
    Disabled,
}

impl ServiceStartType {
    pub fn code(self) -> &'static str {
        match self {
            ServiceStartType::Auto => "auto",
            ServiceStartType::DelayedAuto => "delayed",
            ServiceStartType::Manual => "manual",
            ServiceStartType::Disabled => "disabled",
        }
    }

    pub fn from_code(s: &str) -> Option<Self> {
        match s {
            "auto" => Some(ServiceStartType::Auto),
            "delayed" => Some(ServiceStartType::DelayedAuto),
            "manual" => Some(ServiceStartType::Manual),
            "disabled" => Some(ServiceStartType::Disabled),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ServiceAction {
    Start,
    Stop,
    Restart,
}

impl ServiceAction {
    pub fn code(self) -> &'static str {
        match self {
            ServiceAction::Start => "start",
            ServiceAction::Stop => "stop",
            ServiceAction::Restart => "restart",
        }
    }

    pub fn from_code(s: &str) -> Option<Self> {
        match s {
            "start" => Some(ServiceAction::Start),
            "stop" => Some(ServiceAction::Stop),
            "restart" => Some(ServiceAction::Restart),
            _ => None,
        }
    }
}

#[derive(Clone)]
pub struct ServiceItem {
    pub id: String,
    pub display_name: String,
    pub service_name: String,
    pub publisher: String,
    pub description: String,
    pub is_microsoft: bool,
    pub is_protected: bool,
    pub running: bool,
    pub pid: Option<u32>,
    pub start_type: ServiceStartType,
    pub account: String,
    pub binary_path: String,
    pub target_path: String,
    pub icon: Option<cpui::Bitmap>,
    pub icon_light_glyph: bool,
    pub icon_dark_glyph: bool,
}

#[derive(Clone, Default)]
pub struct StartupSnapshot {
    pub apps: Vec<StartupAppItem>,
    pub tasks: Vec<ScheduledTaskItem>,
    pub services: Vec<ServiceItem>,
}

/// Staged admin-required operation across Startup Apps, Scheduled Tasks, and Services.
#[derive(Clone, Debug)]
pub enum PendingStartupOp {
    ToggleApp {
        id: String,
        location: StartupLocation,
        key_id: String,
        is_wow64: bool,
        enable: bool,
    },
    DeleteApp {
        id: String,
        location: StartupLocation,
        key_id: String,
        is_wow64: bool,
    },
    AddApp {
        name: String,
        command: String,
        location: StartupLocation,
    },
    ToggleTask {
        id: String,
        full_path: String,
        enable: bool,
    },
    ServiceStartType {
        id: String,
        service_name: String,
        start_type: ServiceStartType,
    },
    ServiceControl {
        id: String,
        service_name: String,
        action: ServiceAction,
    },
}

impl PendingStartupOp {
    /// Stable deduplication key so toggling the same item twice replaces/cancels cleanly.
    pub fn dedup_key(&self) -> String {
        match self {
            PendingStartupOp::ToggleApp { id, .. } => format!("app_toggle:{id}"),
            PendingStartupOp::DeleteApp { id, .. } => format!("app_del:{id}"),
            PendingStartupOp::AddApp { name, .. } => format!("app_add:{name}"),
            PendingStartupOp::ToggleTask { id, .. } => format!("task_toggle:{id}"),
            PendingStartupOp::ServiceStartType { id, .. } => format!("svc_type:{id}"),
            PendingStartupOp::ServiceControl { id, .. } => format!("svc_ctrl:{id}"),
        }
    }

    pub fn to_script_line(&self) -> String {
        let clean = |s: &str| s.replace(['\t', '\r', '\n'], " ");
        match self {
            PendingStartupOp::ToggleApp {
                location,
                key_id,
                is_wow64,
                enable,
                ..
            } => format!(
                "startup_toggle\t{}\t{}\t{}\t{}\n",
                location.code(),
                clean(key_id),
                if *is_wow64 { "1" } else { "0" },
                if *enable { "1" } else { "0" }
            ),
            PendingStartupOp::DeleteApp {
                location,
                key_id,
                is_wow64,
                ..
            } => format!(
                "startup_del\t{}\t{}\t{}\n",
                location.code(),
                clean(key_id),
                if *is_wow64 { "1" } else { "0" }
            ),
            PendingStartupOp::AddApp {
                name,
                command,
                location,
            } => format!(
                "startup_add\t{}\t{}\t{}\n",
                location.code(),
                clean(name),
                clean(command)
            ),
            PendingStartupOp::ToggleTask {
                full_path, enable, ..
            } => format!(
                "task_toggle\t{}\t{}\n",
                clean(full_path),
                if *enable { "1" } else { "0" }
            ),
            PendingStartupOp::ServiceStartType {
                service_name,
                start_type,
                ..
            } => format!(
                "svc_start_type\t{}\t{}\n",
                clean(service_name),
                start_type.code()
            ),
            PendingStartupOp::ServiceControl {
                service_name,
                action,
                ..
            } => format!("svc_ctrl\t{}\t{}\n", clean(service_name), action.code()),
        }
    }
}

/// Extracts an application icon with monochrome luma classification using the shared cache.
pub fn extract_app_icon(
    path: &str,
    icon_cache: &mut HashMap<String, Option<cpui::Bitmap>>,
) -> (Option<cpui::Bitmap>, bool, bool) {
    if path.is_empty() {
        return (None, false, false);
    }
    let bmp = crate::ctx::inspect::extract_icon_from_spec(path, icon_cache);
    let (light, dark) = bmp
        .as_ref()
        .map_or((false, false), crate::ctx::inspect::classify_icon_luma);
    (bmp, light, dark)
}

/// Scans Startup Apps, Scheduled Tasks, and Windows Services concurrently on 3 worker threads.
pub fn scan_all(lang: candykit_core::i18n::Lang) -> StartupSnapshot {
    std::thread::scope(|s| {
        let h_apps = s.spawn(|| {
            let mut cache = HashMap::new();
            apps::scan_startup_apps(lang, &mut cache)
        });
        let h_tasks = s.spawn(|| {
            let mut cache = HashMap::new();
            tasks::scan_scheduled_tasks(lang, &mut cache)
        });
        let h_svcs = s.spawn(|| {
            let mut cache = HashMap::new();
            services::scan_services(lang, &mut cache)
        });
        StartupSnapshot {
            apps: h_apps.join().unwrap_or_default(),
            tasks: h_tasks.join().unwrap_or_default(),
            services: h_svcs.join().unwrap_or_default(),
        }
    })
}

/// Executes queued admin-required Startup/Task/Service operations in one single UAC batch.
pub fn apply_pending_batch(ops: &[PendingStartupOp]) -> Result<(), String> {
    if ops.is_empty() {
        return Ok(());
    }
    let mut body = String::new();
    for op in ops {
        body.push_str(&op.to_script_line());
    }
    crate::ctx::manager::run_elevated_script(&body)
}

/// Handles `startup_*`, `task_*`, and `svc_*` opcodes inside `CandyKit --ctx-elevated`.
/// Returns `Some(ok)` if the line was handled by this module.
pub fn run_elevated_line(parts: &[&str]) -> Option<bool> {
    match parts {
        ["startup_toggle", loc_code, key_id, wow, en] => {
            let Some(loc) = StartupLocation::from_code(loc_code) else {
                return Some(false);
            };
            let res = apps::set_startup_enabled(loc, key_id, *wow == "1", *en == "1");
            Some(res.is_ok())
        }
        ["startup_del", loc_code, key_id, wow] => {
            let Some(loc) = StartupLocation::from_code(loc_code) else {
                return Some(false);
            };
            let res = apps::delete_startup_app(loc, key_id, *wow == "1");
            Some(res.is_ok())
        }
        ["startup_add", loc_code, name, command] => {
            let Some(loc) = StartupLocation::from_code(loc_code) else {
                return Some(false);
            };
            let res = apps::add_startup_app(loc, name, command);
            Some(res.is_ok())
        }
        ["task_toggle", full_path, en] => {
            let res = tasks::set_task_enabled(full_path, *en == "1");
            Some(res.is_ok())
        }
        ["svc_start_type", svc_name, st_code] => {
            let Some(st) = ServiceStartType::from_code(st_code) else {
                return Some(false);
            };
            let res = services::set_service_start_type(svc_name, st);
            Some(res.is_ok())
        }
        ["svc_ctrl", svc_name, act_code] => {
            let Some(act) = ServiceAction::from_code(act_code) else {
                return Some(false);
            };
            let res = services::control_service(svc_name, act);
            Some(res.is_ok())
        }
        _ => None,
    }
}

// ---- Shared Binary Metadata & Trust Classification -------------------------

#[derive(Clone, Debug, Default)]
pub struct BinaryMeta {
    pub publisher: String,
    pub signed: bool,
    pub is_microsoft: bool,
}

/// Fast binary metadata inspection.
/// When `verify_embedded` is false (used for 200+ Services/Tasks bulk scans),
/// skips slow `WinVerifyTrust` calls and relies on `GetFileVersionInfoW` +
/// Windows system directory + Catalog verification for fast (<200ms) scans.
pub fn inspect_binary(
    path: &str,
    cache: &mut HashMap<String, BinaryMeta>,
    verify_embedded: bool,
) -> BinaryMeta {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return BinaryMeta::default();
    }
    let key = trimmed.to_ascii_lowercase();
    if let Some(hit) = cache.get(&key) {
        return hit.clone();
    }
    let meta = if Path::new(trimmed).exists() {
        let publisher = read_company_name(trimmed).unwrap_or_default();
        let pub_is_ms = is_microsoft_string(&publisher);
        let in_sys_dir = is_system_binary_dir(&key);
        if verify_embedded {
            let catalog_ok = in_sys_dir && is_catalog_signed(trimmed);
            let signed = if catalog_ok {
                true
            } else {
                verify_embedded_signature(trimmed)
            };
            let is_microsoft = (signed && pub_is_ms) || (catalog_ok && in_sys_dir);
            BinaryMeta {
                publisher,
                signed,
                is_microsoft,
            }
        } else {
            // Fast path for bulk Services / Tasks enumeration:
            // Avoid WinVerifyTrust crypto-store latency across 250+ binaries.
            let is_microsoft =
                (in_sys_dir && pub_is_ms) || (in_sys_dir && is_catalog_signed(trimmed));
            BinaryMeta {
                publisher,
                signed: is_microsoft,
                is_microsoft,
            }
        }
    } else {
        BinaryMeta::default()
    };
    cache.insert(key, meta.clone());
    meta
}

pub fn is_microsoft_string(s: &str) -> bool {
    let low = s.to_ascii_lowercase();
    low.contains("microsoft") || low.contains("windows")
}

pub fn is_system_binary_dir(lower_path: &str) -> bool {
    let sysroot = std::env::var("SystemRoot")
        .unwrap_or_else(|_| "C:\\Windows".into())
        .to_ascii_lowercase();
    lower_path.starts_with(&format!("{sysroot}\\system32\\"))
        || lower_path.starts_with(&format!("{sysroot}\\syswow64\\"))
        || lower_path.starts_with(&format!("{sysroot}\\winsxs\\"))
        || lower_path.starts_with(&format!("{sysroot}\\servicing\\"))
}

pub fn expand_env(input: &str) -> String {
    if !input.contains('%') {
        return input.to_string();
    }
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(start) = rest.find('%') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        if let Some(end) = after.find('%') {
            let var_name = &after[..end];
            if !var_name.is_empty()
                && let Ok(val) = std::env::var(var_name)
            {
                out.push_str(&val);
            } else {
                out.push('%');
                out.push_str(var_name);
                out.push('%');
            }
            rest = &after[end + 1..];
        } else {
            out.push_str(&rest[start..]);
            rest = "";
            break;
        }
    }
    out.push_str(rest);
    out
}

/// Extracts the executable path from a Windows command line (quoted or unquoted).
pub fn extract_exe_path(raw_cmd: &str) -> String {
    let expanded = expand_env(raw_cmd.trim());
    let s = expanded.trim();
    if s.is_empty() {
        return String::new();
    }
    if let Some(rest) = s.strip_prefix('"')
        && let Some(end) = rest.find('"')
    {
        return rest[..end].trim().to_string();
    }
    // Unquoted: try progressively longer whitespace prefixes for paths with spaces
    // (e.g. `C:\Program Files\Foo\bar.exe -arg`).
    let low = s.to_ascii_lowercase();
    for ext in [
        ".exe", ".dll", ".sys", ".bat", ".cmd", ".vbs", ".ps1", ".lnk",
    ] {
        if let Some(pos) = low.find(ext) {
            let end = pos + ext.len();
            let candidate = s[..end].trim();
            if Path::new(candidate).exists() {
                return candidate.to_string();
            }
        }
    }
    s.split_whitespace().next().unwrap_or("").to_string()
}

fn read_company_name(path: &str) -> Option<String> {
    let wpath = wide(path);
    let mut handle = 0u32;
    let size = unsafe { GetFileVersionInfoSizeW(PCWSTR(wpath.as_ptr()), Some(&mut handle)) };
    if size == 0 {
        return None;
    }
    let mut buf = vec![0u32; (size as usize).div_ceil(4)];
    if unsafe {
        GetFileVersionInfoW(
            PCWSTR(wpath.as_ptr()),
            Some(0),
            size,
            buf.as_mut_ptr().cast(),
        )
    }
    .is_err()
    {
        return None;
    }
    let mut trans_ptr: *mut std::ffi::c_void = std::ptr::null_mut();
    let mut trans_len = 0u32;
    let trans_q = wide("\\VarFileInfo\\Translation");
    let (lang, cp) = if unsafe {
        VerQueryValueW(
            buf.as_ptr().cast(),
            PCWSTR(trans_q.as_ptr()),
            &mut trans_ptr,
            &mut trans_len,
        )
        .as_bool()
    } && trans_len >= 4
        && !trans_ptr.is_null()
    {
        let pair = unsafe { std::ptr::read_unaligned(trans_ptr as *const [u16; 2]) };
        (pair[0], pair[1])
    } else {
        (0x0409, 0x04B0)
    };
    let sub = wide(&format!(
        "\\StringFileInfo\\{lang:04x}{cp:04x}\\CompanyName"
    ));
    let mut val_ptr: *mut std::ffi::c_void = std::ptr::null_mut();
    let mut val_len = 0u32;
    if unsafe {
        VerQueryValueW(
            buf.as_ptr().cast(),
            PCWSTR(sub.as_ptr()),
            &mut val_ptr,
            &mut val_len,
        )
        .as_bool()
    } && val_len > 0
        && !val_ptr.is_null()
    {
        let mut units = Vec::with_capacity(val_len as usize);
        let p = val_ptr as *const u16;
        for i in 0..val_len as usize {
            let ch = unsafe { std::ptr::read_unaligned(p.add(i)) };
            if ch == 0 {
                break;
            }
            units.push(ch);
        }
        let text = String::from_utf16_lossy(&units).trim().to_string();
        if !text.is_empty() {
            return Some(text);
        }
    }
    None
}

fn check_catalog_with_alg(file: HANDLE, alg: Option<&str>) -> bool {
    let w_alg = alg.map(wide);
    let alg_ptr = w_alg
        .as_ref()
        .map_or(PCWSTR::null(), |w| PCWSTR(w.as_ptr()));
    let mut cat_admin: isize = 0;
    let acquired = unsafe {
        CryptCATAdminAcquireContext2(&mut cat_admin, None, alg_ptr, None, Some(0)).is_ok()
    };
    if !acquired || cat_admin == 0 {
        return false;
    }
    let mut hash_len = 0u32;
    let _ =
        unsafe { CryptCATAdminCalcHashFromFileHandle2(cat_admin, file, &mut hash_len, None, None) };
    let found = if hash_len > 0 && hash_len <= 128 {
        let mut hash = vec![0u8; hash_len as usize];
        if unsafe {
            CryptCATAdminCalcHashFromFileHandle2(
                cat_admin,
                file,
                &mut hash_len,
                Some(hash.as_mut_ptr()),
                None,
            )
            .is_ok()
        } {
            let cat_info = unsafe {
                CryptCATAdminEnumCatalogFromHash(cat_admin, &hash[..hash_len as usize], None, None)
            };
            if cat_info != 0 {
                unsafe {
                    let _ = CryptCATAdminReleaseCatalogContext(cat_admin, cat_info, 0);
                }
                true
            } else {
                false
            }
        } else {
            false
        }
    } else {
        false
    };
    unsafe {
        let _ = CryptCATAdminReleaseContext(cat_admin, 0);
    }
    found
}

fn is_catalog_signed(path: &str) -> bool {
    let wpath = wide(path);
    let file = unsafe {
        CreateFileW(
            PCWSTR(wpath.as_ptr()),
            GENERIC_READ.0,
            FILE_SHARE_READ,
            None,
            OPEN_EXISTING,
            FILE_ATTRIBUTE_NORMAL,
            None,
        )
    };
    let Ok(file) = file else {
        return false;
    };
    let found = check_catalog_with_alg(file, Some("SHA256")) || check_catalog_with_alg(file, None);
    unsafe {
        let _ = CloseHandle(file);
    }
    found
}

fn verify_embedded_signature(path: &str) -> bool {
    let wpath = wide(path);
    let mut file_info = WINTRUST_FILE_INFO {
        cbStruct: std::mem::size_of::<WINTRUST_FILE_INFO>() as u32,
        pcwszFilePath: PCWSTR(wpath.as_ptr()),
        hFile: HANDLE::default(),
        pgKnownSubject: std::ptr::null_mut(),
    };
    let mut action: GUID = WINTRUST_ACTION_GENERIC_VERIFY_V2;
    let mut data = WINTRUST_DATA {
        cbStruct: std::mem::size_of::<WINTRUST_DATA>() as u32,
        dwUIChoice: WTD_UI_NONE,
        fdwRevocationChecks: WTD_REVOKE_NONE,
        dwUnionChoice: WTD_CHOICE_FILE,
        Anonymous: WINTRUST_DATA_0 {
            pFile: &mut file_info,
        },
        dwStateAction: WTD_STATEACTION_VERIFY,
        ..Default::default()
    };
    let status = unsafe {
        WinVerifyTrust(
            windows::Win32::Foundation::HWND::default(),
            &mut action,
            (&mut data as *mut WINTRUST_DATA).cast(),
        )
    };
    data.dwStateAction = WTD_STATEACTION_CLOSE;
    unsafe {
        let _ = WinVerifyTrust(
            windows::Win32::Foundation::HWND::default(),
            &mut action,
            (&mut data as *mut WINTRUST_DATA).cast(),
        );
    }
    status == 0
}

// ---- Desktop Utility Actions (Open Folder / Regedit / Task Scheduler) ------

pub fn open_file_location(target_path: &str) -> Result<(), String> {
    let p = Path::new(target_path);
    if !p.exists() {
        return Err("Target file does not exist".into());
    }
    let arg = format!("/select,\"{}\"", target_path);
    std::process::Command::new("explorer.exe")
        .raw_arg(arg)
        .spawn()
        .map(|_| ())
        .map_err(|e| e.to_string())
}

pub fn open_registry_key(reg_path: &str) -> Result<(), String> {
    if reg_path.is_empty() {
        return Err("Registry path unavailable".into());
    }
    // Strip trailing value name if it's a Run value path so regedit lands on the key.
    let key_only = reg_path
        .replace("HKCU\\", "HKEY_CURRENT_USER\\")
        .replace("HKLM\\", "HKEY_LOCAL_MACHINE\\");
    let last_key_path = "Software\\Microsoft\\Windows\\CurrentVersion\\Applets\\Regedit";
    let mut hkey = windows::Win32::System::Registry::HKEY::default();
    let status = unsafe {
        RegCreateKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(wide(last_key_path).as_ptr()),
            None,
            None,
            REG_OPTION_NON_VOLATILE,
            KEY_SET_VALUE | KEY_WOW64_64KEY,
            None,
            &mut hkey,
            None,
        )
    };
    if status == ERROR_SUCCESS {
        let wval = wide(&key_only);
        let bytes =
            unsafe { std::slice::from_raw_parts(wval.as_ptr() as *const u8, wval.len() * 2) };
        unsafe {
            let _ = RegSetValueExW(
                hkey,
                PCWSTR(wide("LastKey").as_ptr()),
                None,
                REG_SZ,
                Some(bytes),
            );
            let _ = RegCloseKey(hkey);
        }
    }
    shell_open_exe("regedit.exe", "/m")
}

pub fn open_task_scheduler() -> Result<(), String> {
    shell_open_exe("mmc.exe", "taskschd.msc")
}

fn shell_open_exe(file: &str, params: &str) -> Result<(), String> {
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    let w_verb = wide("open");
    let w_file = wide(file);
    let w_params = wide(params);
    let h = unsafe {
        ShellExecuteW(
            None,
            PCWSTR(w_verb.as_ptr()),
            PCWSTR(w_file.as_ptr()),
            PCWSTR(w_params.as_ptr()),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };
    if (h.0 as isize) > 32 {
        Ok(())
    } else {
        Err(format!("ShellExecuteW failed: {}", h.0 as isize))
    }
}

pub fn copy_text_to_clipboard(text: &str) {
    use windows::Win32::Foundation::GlobalFree;
    use windows::Win32::System::DataExchange::{
        CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
    };
    use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
    const CF_UNICODETEXT: u32 = 13;
    let w = wide(text);
    let byte_len = w.len() * 2;
    unsafe {
        if OpenClipboard(None).is_err() {
            return;
        }
        let _ = EmptyClipboard();
        if let Ok(hmem) = GlobalAlloc(GMEM_MOVEABLE, byte_len) {
            let ptr = GlobalLock(hmem) as *mut u16;
            if !ptr.is_null() {
                std::ptr::copy_nonoverlapping(w.as_ptr(), ptr, w.len());
                let _ = GlobalUnlock(hmem);
                if SetClipboardData(CF_UNICODETEXT, Some(HANDLE(hmem.0))).is_err() {
                    let _ = GlobalFree(Some(hmem));
                }
            } else {
                let _ = GlobalFree(Some(hmem));
            }
        }
        let _ = CloseClipboard();
    }
}

pub fn format_pwstr(p: PWSTR) -> String {
    if p.is_null() {
        return String::new();
    }
    unsafe { p.to_string().unwrap_or_default() }
}
