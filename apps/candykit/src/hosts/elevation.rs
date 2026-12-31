//! Direct and UAC-elevated system hosts writer + single-file current-user ACL
//! grant/restore helpers.
//!
//! Elevated operations run via one-shot `CandyKit.exe --hosts-elevated <file>`
//! using the same private `elevated/` payload directory as Context Menu Manager.

use candykit_core::i18n::MsgKey;
use std::ffi::{OsStr, OsString};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use windows::Win32::Foundation::CloseHandle;
use windows::Win32::System::Threading::{GetExitCodeProcess, INFINITE, WaitForSingleObject};
use windows::Win32::UI::Shell::{SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::PCWSTR;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Debug)]
enum ElevatedPayload {
    WriteHosts {
        target: PathBuf,
        bytes: Vec<u8>,
        grant_user_sid: Option<String>,
    },
    GrantUserAcl {
        target: PathBuf,
        user_sid: String,
    },
    RestoreDefaultAcl {
        target: PathBuf,
        user_sid: String,
    },
}

impl ElevatedPayload {
    fn to_json_bytes(&self) -> Result<Vec<u8>, String> {
        let val = match self {
            Self::WriteHosts {
                target,
                bytes,
                grant_user_sid,
            } => candypack::json!({
                "op": "write_hosts",
                "target": target.to_string_lossy(),
                "bytes": bytes,
                "grant_user_sid": grant_user_sid,
            }),
            Self::GrantUserAcl { target, user_sid } => candypack::json!({
                "op": "grant_user_acl",
                "target": target.to_string_lossy(),
                "user_sid": user_sid,
            }),
            Self::RestoreDefaultAcl { target, user_sid } => candypack::json!({
                "op": "restore_default_acl",
                "target": target.to_string_lossy(),
                "user_sid": user_sid,
            }),
        };
        candypack::json::to_vec(&val).map_err(|e| e.to_string())
    }

    fn from_json_bytes(raw: &[u8]) -> Option<Self> {
        let val: candypack::Value = candypack::json::from_slice(raw).ok()?;
        let op = val.get("op")?.as_str()?;
        let target = PathBuf::from(val.get("target")?.as_str()?);
        match op {
            "write_hosts" => {
                let bytes = val
                    .get("bytes")?
                    .as_array()?
                    .iter()
                    .map(|v| v.as_u64().and_then(|n| u8::try_from(n).ok()))
                    .collect::<Option<Vec<u8>>>()?;
                let grant_user_sid = val
                    .get("grant_user_sid")
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string());
                Some(Self::WriteHosts {
                    target,
                    bytes,
                    grant_user_sid,
                })
            }
            "grant_user_acl" => Some(Self::GrantUserAcl {
                target,
                user_sid: val.get("user_sid")?.as_str()?.to_string(),
            }),
            "restore_default_acl" => Some(Self::RestoreDefaultAcl {
                target,
                user_sid: val.get("user_sid")?.as_str()?.to_string(),
            }),
            _ => None,
        }
    }
}

fn wide(s: &str) -> Vec<u16> {
    OsStr::new(s)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

fn is_valid_sid(sid: &str) -> bool {
    sid.starts_with("S-1-")
        && sid.len() <= 128
        && !sid.ends_with('-')
        && !sid.contains("--")
        && sid[4..].bytes().all(|b| b.is_ascii_digit() || b == b'-')
}

fn normalize_win_path(path: &Path) -> Option<String> {
    if !path.is_absolute()
        || path
            .components()
            .any(|c| matches!(c, std::path::Component::ParentDir))
    {
        return None;
    }
    let resolved = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let s = resolved.to_string_lossy();
    let stripped = s.strip_prefix(r"\\?\").unwrap_or(&s);
    Some(stripped.replace('/', "\\").to_ascii_lowercase())
}

fn is_allowed_hosts_target(target: &Path) -> bool {
    let Some(norm_target) = normalize_win_path(target) else {
        return false;
    };
    let default_hosts = super::io::system_hosts_path("");
    if normalize_win_path(&default_hosts).as_deref() == Some(norm_target.as_str()) {
        return true;
    }
    if let Ok(loaded) = crate::schema::load_config(&crate::paths::read_config_path()) {
        let custom = loaded.config.hosts.custom_hosts_path.trim();
        if !custom.is_empty() {
            let custom_hosts = super::io::system_hosts_path(custom);
            if normalize_win_path(&custom_hosts).as_deref() == Some(norm_target.as_str()) {
                return true;
            }
        }
    }
    false
}

/// Resolves the current Windows user's SID string (e.g. `S-1-5-21-...`)
/// directly via Win32 `OpenProcessToken` + `GetTokenInformation(TokenUser)`
/// without spawning a `whoami.exe` subprocess.
pub fn current_user_sid() -> Result<String, String> {
    use windows::Win32::Foundation::{CloseHandle, HANDLE, HLOCAL, LocalFree};
    use windows::Win32::Security::Authorization::ConvertSidToStringSidW;
    use windows::Win32::Security::{GetTokenInformation, TOKEN_QUERY, TOKEN_USER, TokenUser};
    use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
    use windows::core::PWSTR;

    unsafe {
        let mut token = HANDLE::default();
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token)
            .map_err(|e| format!("OpenProcessToken failed: {e}"))?;

        let mut size = 0u32;
        let _ = GetTokenInformation(token, TokenUser, None, 0, &mut size);
        if !(std::mem::size_of::<TOKEN_USER>() as u32..=65536).contains(&size) {
            let _ = CloseHandle(token);
            return Err("failed to query current user token size".into());
        }
        let mut buf = vec![0usize; (size as usize).div_ceil(std::mem::size_of::<usize>())];
        let info_res = GetTokenInformation(
            token,
            TokenUser,
            Some(buf.as_mut_ptr().cast()),
            size,
            &mut size,
        );
        let _ = CloseHandle(token);
        info_res.map_err(|e| format!("GetTokenInformation failed: {e}"))?;

        let user = &*buf.as_ptr().cast::<TOKEN_USER>();
        let mut sid_ptr = PWSTR::null();
        ConvertSidToStringSidW(user.User.Sid, &mut sid_ptr)
            .map_err(|e| format!("ConvertSidToStringSidW failed: {e}"))?;
        let sid_res = sid_ptr.to_string();
        let _ = LocalFree(Some(HLOCAL(sid_ptr.0.cast())));
        let sid = sid_res.map_err(|e| format!("decode SID string failed: {e}"))?;
        if !is_valid_sid(&sid) {
            return Err(format!("unexpected SID: {sid}"));
        }
        Ok(sid)
    }
}

/// Writes `bytes` to `target`. Tries direct write first when `grant_acl` is
/// false; falls back to one-shot UAC elevation when access is denied or ACL
/// grant was requested.
pub fn write_system_hosts(target: &Path, bytes: &[u8], grant_acl: bool) -> Result<(), String> {
    if !grant_acl {
        match write_direct(target, bytes) {
            Ok(()) => return Ok(()),
            Err(err) if is_permission_denied(&err) => {}
            Err(err) => return Err(err.to_string()),
        }
    }
    let grant_user_sid = if grant_acl {
        Some(current_user_sid()?)
    } else {
        None
    };
    run_elevated_payload(&ElevatedPayload::WriteHosts {
        target: target.to_path_buf(),
        bytes: bytes.to_vec(),
        grant_user_sid,
    })
}

/// Grants Modify/Write permission on the single `hosts` file to the current
/// Windows user (via one-shot UAC).
pub fn grant_current_user_write(target: &Path) -> Result<(), String> {
    let user_sid = current_user_sid()?;
    run_elevated_payload(&ElevatedPayload::GrantUserAcl {
        target: target.to_path_buf(),
        user_sid,
    })
}

/// Removes the explicit current-user grant on `hosts`, restoring system default
/// inherited ACL (via one-shot UAC).
pub fn restore_default_acl(target: &Path) -> Result<(), String> {
    let user_sid = current_user_sid()?;
    run_elevated_payload(&ElevatedPayload::RestoreDefaultAcl {
        target: target.to_path_buf(),
        user_sid,
    })
}

fn is_permission_denied(err: &std::io::Error) -> bool {
    err.kind() == std::io::ErrorKind::PermissionDenied || err.raw_os_error() == Some(5)
}

fn write_direct(target: &Path, bytes: &[u8]) -> std::io::Result<()> {
    // Strip read-only attribute if present (ignore errors so non-elevated path still attempts open).
    if let Ok(meta) = std::fs::metadata(target) {
        let mut perms = meta.permissions();
        if perms.readonly() {
            #[allow(clippy::permissions_set_readonly_false)]
            perms.set_readonly(false);
            let _ = std::fs::set_permissions(target, perms);
        }
    }
    std::fs::write(target, bytes)
}

fn run_elevated_payload(payload: &ElevatedPayload) -> Result<(), String> {
    static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let seq = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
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
    let payload_path = ops_dir.join(format!("candykit-hosts-op-{nonce:016x}.json"));
    let body = payload.to_json_bytes()?;
    std::fs::write(&payload_path, body).map_err(|e| e.to_string())?;

    let w_verb = wide("runas");
    let w_exe = wide(&exe.to_string_lossy());
    let w_params = wide(&format!(
        "--hosts-elevated \"{}\"",
        payload_path.to_string_lossy()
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
        let _ = std::fs::remove_file(&payload_path);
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
    let _ = std::fs::remove_file(&payload_path);

    if exit_code == 0 {
        Ok(())
    } else {
        Err(crate::t_pub(MsgKey::CtxmUacFailed))
    }
}

fn icacls_grant_single_file(target: &Path, user_sid: &str) -> Result<(), String> {
    if !is_valid_sid(user_sid) {
        return Err("invalid user SID".into());
    }
    let grant_arg = format!("*{user_sid}:(M)");
    let out = Command::new("icacls.exe")
        .arg(target)
        .args(["/grant", &grant_arg])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| format!("icacls grant failed: {e}"))?;
    if out.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
    }
}

fn icacls_remove_single_file(target: &Path, user_sid: &str) -> Result<(), String> {
    if !is_valid_sid(user_sid) {
        return Err("invalid user SID".into());
    }
    let sid_arg = format!("*{user_sid}");
    let out = Command::new("icacls.exe")
        .arg(target)
        .args(["/remove:g", &sid_arg])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| format!("icacls remove failed: {e}"))?;
    if out.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
    }
}

/// Entry point for elevated single-shot `CandyKit.exe --hosts-elevated <file>`.
pub fn run_elevated_ops(args: &[OsString]) -> i32 {
    let Some(path) = args.first() else {
        return 2;
    };
    let Ok(raw) = std::fs::read(path) else {
        return 3;
    };
    let Some(payload) = ElevatedPayload::from_json_bytes(&raw) else {
        return 4;
    };

    let target = match &payload {
        ElevatedPayload::WriteHosts { target, .. }
        | ElevatedPayload::GrantUserAcl { target, .. }
        | ElevatedPayload::RestoreDefaultAcl { target, .. } => target.as_path(),
    };
    if !is_allowed_hosts_target(target) {
        return 5;
    }

    let res = match payload {
        ElevatedPayload::WriteHosts {
            target,
            bytes,
            grant_user_sid,
        } => {
            let w = write_direct(&target, &bytes).map_err(|e| e.to_string());
            match (w, grant_user_sid) {
                (Ok(()), Some(sid)) => icacls_grant_single_file(&target, &sid),
                (Ok(()), None) => Ok(()),
                (Err(e), _) => Err(e),
            }
        }
        ElevatedPayload::GrantUserAcl { target, user_sid } => {
            icacls_grant_single_file(&target, &user_sid)
        }
        ElevatedPayload::RestoreDefaultAcl { target, user_sid } => {
            icacls_remove_single_file(&target, &user_sid)
        }
    };

    if res.is_ok() { 0 } else { 1 }
}
