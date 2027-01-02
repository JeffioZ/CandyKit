//! Antigravity quota provider:
//! - Layer 1 (primary): official `agy usage --json` CLI (`ANTIGRAVITY_CLI_PATH`
//!   override -> `PATH` -> standard Windows install paths).
//! - Layer 2 (fallback): local running Antigravity `language_server` loopback
//!   Connect-RPC (`RetrieveUserQuotaSummary` -> `GetUserStatus`) when `agy` CLI
//!   is unavailable or fails.

use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};

use candykit_core::agent_usage::{
    AgentProviderId, ParsedAntigravityQuota, ProviderSnapshot, ProviderStatus,
    parse_antigravity_daemon_json, parse_antigravity_ls_cmdline, parse_antigravity_usage_json,
    parse_antigravity_user_status_json,
};
use candykit_platform::net::{Timeouts, http_post_loopback_json};
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::NetworkManagement::IpHelper::{
    GetExtendedTcpTable, MIB_TCPTABLE_OWNER_PID, TCP_TABLE_OWNER_PID_LISTENER,
};
use windows::Win32::Networking::WinSock::AF_INET;
use windows::Win32::System::Diagnostics::Debug::ReadProcessMemory;
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_QUERY_INFORMATION, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_VM_READ,
};

use super::{MAX_RESP_BYTES, run_command_with_timeout};
use crate::agent_usage::user_profile_dir;

const LOOPBACK_TIMEOUTS: Timeouts = (1_000, 1_500, 3_000, 3_000);
const RPC_QUOTA_SUMMARY_PATH: &str =
    "/exa.language_server_pb.LanguageServerService/RetrieveUserQuotaSummary";
const RPC_USER_STATUS_PATH: &str = "/exa.language_server_pb.LanguageServerService/GetUserStatus";
const USER_STATUS_BODY: &[u8] =
    br#"{"metadata":{"ideName":"antigravity","extensionName":"antigravity","locale":"en"}}"#;

/// Locates official `agy` CLI (`agy.exe` or `agy.cmd`) via `ANTIGRAVITY_CLI_PATH`,
/// `PATH`, or standard Windows Antigravity installation directories.
pub(crate) fn find_agy_cli() -> Option<PathBuf> {
    if let Some(custom) = std::env::var_os("ANTIGRAVITY_CLI_PATH").filter(|v| !v.is_empty()) {
        let p = PathBuf::from(custom);
        if p.is_file() {
            return Some(p);
        }
    }
    if let Some(path_env) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path_env) {
            for name in ["agy.exe", "agy.cmd"] {
                let cand = dir.join(name);
                if cand.is_file() {
                    return Some(cand);
                }
            }
        }
    }
    let mut candidates = Vec::new();
    if let Some(local) = std::env::var_os("LOCALAPPDATA").filter(|v| !v.is_empty()) {
        let base = PathBuf::from(local);
        for rel in [
            "agy\\bin\\agy.exe",
            "agy\\bin\\agy.cmd",
            "Programs\\Antigravity\\bin\\agy.cmd",
            "Programs\\Antigravity\\bin\\agy.exe",
            "Programs\\Antigravity\\resources\\bin\\agy.exe",
            "Programs\\Antigravity\\resources\\bin\\agy.cmd",
            "Programs\\Antigravity\\resources\\app\\bin\\agy.cmd",
            "Programs\\Antigravity\\resources\\app\\bin\\agy.exe",
            "Programs\\Google\\Antigravity\\bin\\agy.cmd",
            "Programs\\Google\\Antigravity\\bin\\agy.exe",
            "Google\\Antigravity\\bin\\agy.cmd",
            "Google\\Antigravity\\bin\\agy.exe",
            "Google\\Antigravity\\resources\\app\\bin\\agy.cmd",
            "Google\\Antigravity\\resources\\app\\bin\\agy.exe",
        ] {
            candidates.push(base.join(rel));
        }
    }
    if let Some(roaming) = std::env::var_os("APPDATA").filter(|v| !v.is_empty()) {
        let base = PathBuf::from(roaming);
        candidates.push(base.join("npm\\agy.cmd"));
        candidates.push(base.join("npm\\agy.exe"));
    }
    if let Some(pf) = std::env::var_os("ProgramFiles").filter(|v| !v.is_empty()) {
        let base = PathBuf::from(pf);
        for rel in [
            "Antigravity\\bin\\agy.cmd",
            "Antigravity\\bin\\agy.exe",
            "Google\\Antigravity\\bin\\agy.cmd",
            "Google\\Antigravity\\bin\\agy.exe",
        ] {
            candidates.push(base.join(rel));
        }
    }
    if let Some(home) = user_profile_dir() {
        for rel in [
            ".antigravity\\bin\\agy.exe",
            ".antigravity\\bin\\agy.cmd",
            ".local\\bin\\agy.exe",
            ".local\\bin\\agy.cmd",
        ] {
            candidates.push(home.join(rel));
        }
    }
    candidates.into_iter().find(|p| p.is_file())
}

/// Fast local presence check: true if any Antigravity `language_server` process
/// or active daemon discovery file with a CSRF token is present for the current user.
pub(crate) fn has_local_language_server() -> bool {
    !discover_rpc_targets().is_empty()
}

pub(super) fn fetch(
    prev: Option<ProviderSnapshot>,
    skip_remote: bool,
    now: i64,
) -> ProviderSnapshot {
    let agy = find_agy_cli();
    let mut snap = prev.unwrap_or_else(|| ProviderSnapshot {
        id: AgentProviderId::Antigravity,
        plan: "Antigravity".to_string(),
        currency_usd: false,
        ..Default::default()
    });
    snap.id = AgentProviderId::Antigravity;
    snap.currency_usd = false;

    if skip_remote {
        snap.recompute_status(now);
        return snap;
    }

    // Layer 1: official `agy usage --json` CLI.
    let mut cli_err: Option<String> = None;
    if let Some(bin) = agy.as_ref() {
        snap.cred_path = format!("{} usage --json", bin.display());
        snap.log_path = "agy usage --json".to_string();
        match fetch_via_cli(bin) {
            Ok(parsed) => {
                apply_parsed(&mut snap, parsed, "agy-cli", now);
                snap.recompute_status(now);
                return snap;
            }
            Err(err) => cli_err = Some(err),
        }
    }

    // Layer 2: local running Antigravity `language_server` loopback RPC fallback.
    match fetch_via_local_rpc(now) {
        Ok(res) => {
            snap.cred_path = format!("127.0.0.1:{} (language_server)", res.port);
            snap.log_path = res.endpoint.to_string();
            apply_parsed(&mut snap, res.parsed, "local-rpc", now);
        }
        Err(rpc_err) => {
            if let Some(err) = cli_err {
                snap.error_message = Some(err);
            } else {
                snap.cred_path = "agy usage --json".to_string();
                snap.log_path = "agy usage --json".to_string();
                if rpc_err == "no_ls" {
                    snap.status = ProviderStatus::Unauthenticated;
                    snap.error_message = Some("err:agy_missing".to_string());
                    return snap;
                }
                snap.error_message = Some(rpc_err);
            }
        }
    }

    snap.recompute_status(now);
    snap
}

fn apply_parsed(
    snap: &mut ProviderSnapshot,
    parsed: ParsedAntigravityQuota,
    source: &str,
    now: i64,
) {
    snap.windows = parsed.windows;
    snap.model_groups = parsed.model_groups;
    if let Some(a) = parsed.account {
        // Avoid overwriting a known email identity with a non-email display name
        // fallback (e.g. from `GetUserStatus`) which would split `store_key()`.
        let keep_existing_email = snap.account.contains('@') && !a.contains('@');
        if !keep_existing_email {
            snap.account = a;
        }
    }
    if let Some(p) = parsed.plan {
        snap.plan = p;
    }
    snap.fetch_source = source.to_string();
    snap.updated_at_unix = now;
    snap.retry_after_unix = None;
    snap.error_message = None;
}

fn fetch_via_cli(bin: &PathBuf) -> Result<ParsedAntigravityQuota, String> {
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let is_cmd = bin
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("cmd"));
    let mut cmd = if is_cmd {
        let mut c = Command::new(candykit_platform::paths::system32_exe("cmd.exe"));
        c.args(["/C", &bin.to_string_lossy(), "usage", "--json"]);
        c
    } else {
        let mut c = Command::new(bin);
        c.args(["usage", "--json"]);
        c
    };
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .creation_flags(CREATE_NO_WINDOW);

    const AGY_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(15);
    let out = run_command_with_timeout(&mut cmd, AGY_TIMEOUT)?;
    if out.status.success() {
        let stdout = String::from_utf8_lossy(&out.stdout);
        parse_antigravity_usage_json(&stdout)
    } else {
        let stderr = String::from_utf8_lossy(&out.stderr);
        let first = stderr.lines().next().unwrap_or("agy usage failed").trim();
        Err(first.to_string())
    }
}

struct LocalRpcResult {
    parsed: ParsedAntigravityQuota,
    port: u16,
    endpoint: &'static str,
}

#[derive(Debug)]
struct LanguageServerProcess {
    pid: u32,
    csrf_token: String,
    extension_port: Option<u16>,
}

#[derive(Debug)]
struct RpcTarget {
    ports: Vec<(u16, bool)>,
    csrf_token: String,
}

fn fetch_via_local_rpc(now: i64) -> Result<LocalRpcResult, String> {
    let targets = discover_rpc_targets();
    if targets.is_empty() {
        return Err("no_ls".to_string());
    }

    let mut last_err = "local language_server RPC unreachable".to_string();
    for target in targets {
        let headers = [
            ("Content-Type", "application/json"),
            ("Connect-Protocol-Version", "1"),
            ("X-Codeium-Csrf-Token", target.csrf_token.as_str()),
        ];

        for &(port, https) in &target.ports {
            // 1. Primary: RetrieveUserQuotaSummary (5h + 7d buckets + model groups)
            match http_post_loopback_json(
                port,
                https,
                RPC_QUOTA_SUMMARY_PATH,
                &headers,
                b"{}",
                LOOPBACK_TIMEOUTS,
                MAX_RESP_BYTES,
            ) {
                Ok(resp) if resp.status == 200 => {
                    let body = String::from_utf8_lossy(&resp.body);
                    if let Ok(mut parsed) = parse_antigravity_usage_json(&body) {
                        // Opportunistically enrich account/plan via GetUserStatus on the same port.
                        if (parsed.account.is_none() || parsed.plan.is_none())
                            && let Ok(st_resp) = http_post_loopback_json(
                                port,
                                https,
                                RPC_USER_STATUS_PATH,
                                &headers,
                                USER_STATUS_BODY,
                                LOOPBACK_TIMEOUTS,
                                MAX_RESP_BYTES,
                            )
                            && st_resp.status == 200
                        {
                            let st_body = String::from_utf8_lossy(&st_resp.body);
                            if let Ok(st) = parse_antigravity_user_status_json(&st_body, now) {
                                if parsed.account.is_none() {
                                    parsed.account = st.account;
                                }
                                if parsed.plan.is_none() {
                                    parsed.plan = st.plan;
                                }
                            }
                        }
                        return Ok(LocalRpcResult {
                            parsed,
                            port,
                            endpoint: "RetrieveUserQuotaSummary",
                        });
                    }
                }
                Ok(_) => {}
                Err(e) => {
                    last_err = e.to_string();
                    continue;
                }
            }

            // 2. Fallback: GetUserStatus
            match http_post_loopback_json(
                port,
                https,
                RPC_USER_STATUS_PATH,
                &headers,
                USER_STATUS_BODY,
                LOOPBACK_TIMEOUTS,
                MAX_RESP_BYTES,
            ) {
                Ok(resp) if resp.status == 200 => {
                    let body = String::from_utf8_lossy(&resp.body);
                    match parse_antigravity_user_status_json(&body, now) {
                        Ok(parsed) => {
                            return Ok(LocalRpcResult {
                                parsed,
                                port,
                                endpoint: "GetUserStatus",
                            });
                        }
                        Err(err) => last_err = err,
                    }
                }
                Ok(resp) => {
                    last_err = format!("err:http:{}", resp.status);
                }
                Err(e) => {
                    last_err = e.to_string();
                }
            }
        }
    }

    Err(last_err)
}

fn discover_rpc_targets() -> Vec<RpcTarget> {
    let mut out = Vec::new();
    let mut seen_tokens: Vec<String> = Vec::new();

    // 1. Daemon discovery files under `%USERPROFILE%\.gemini\antigravity\daemon\*.json`
    //    (newest modified first, validated against live listening ports when PID is present).
    if let Some(home) = user_profile_dir() {
        let daemon_dir = home.join(".gemini").join("antigravity").join("daemon");
        if let Ok(rd) = std::fs::read_dir(&daemon_dir) {
            let mut files: Vec<(std::time::SystemTime, PathBuf)> = rd
                .flatten()
                .filter_map(|e| {
                    let p = e.path();
                    let is_json = p
                        .extension()
                        .and_then(|s| s.to_str())
                        .is_some_and(|s| s.eq_ignore_ascii_case("json"));
                    if !is_json || !p.is_file() {
                        return None;
                    }
                    let mtime = e
                        .metadata()
                        .ok()
                        .and_then(|m| m.modified().ok())
                        .unwrap_or(std::time::UNIX_EPOCH);
                    Some((mtime, p))
                })
                .collect();
            files.sort_by_key(|a| std::cmp::Reverse(a.0));

            for (_, path) in files.into_iter().take(8) {
                let Ok(text) = std::fs::read_to_string(&path) else {
                    continue;
                };
                let Some(d) = parse_antigravity_daemon_json(&text) else {
                    continue;
                };
                let mut ports = Vec::new();
                if let Some(pid) = d.pid {
                    // Validate daemon file against live listening ports owned by `pid`
                    // so stale files from crashed sessions never cause false positives
                    // or send CSRF tokens to unrelated services reusing old ports.
                    let live_ports = listening_loopback_ports(pid);
                    if live_ports.is_empty() {
                        continue;
                    }
                    if let Some(p) = d.https_port
                        && live_ports.contains(&p)
                    {
                        ports.push((p, true));
                    }
                    if let Some(p) = d.http_port
                        && live_ports.contains(&p)
                    {
                        ports.push((p, false));
                        if !ports.contains(&(p, true)) {
                            ports.push((p, true));
                        }
                    }
                    for p in live_ports {
                        if !ports.iter().any(|&(ep, _)| ep == p) {
                            ports.push((p, true));
                            ports.push((p, false));
                        }
                    }
                } else {
                    if let Some(p) = d.https_port {
                        ports.push((p, true));
                    }
                    if let Some(p) = d.http_port {
                        ports.push((p, false));
                        if !ports.contains(&(p, true)) {
                            ports.push((p, true));
                        }
                    }
                }
                if !ports.is_empty() && !seen_tokens.contains(&d.csrf_token) {
                    seen_tokens.push(d.csrf_token.clone());
                    out.push(RpcTarget {
                        ports,
                        csrf_token: d.csrf_token,
                    });
                }
            }
        }
    }

    // 2. Live `language_server` processes discovered via ToolHelp + PEB command line.
    for srv in discover_language_servers() {
        if seen_tokens.contains(&srv.csrf_token) {
            continue;
        }
        let mut raw_ports = listening_loopback_ports(srv.pid);
        if let Some(ext) = srv.extension_port {
            raw_ports.sort_by_key(|&p| (p == ext, p));
            if !raw_ports.contains(&ext) {
                raw_ports.push(ext);
            }
        }
        if raw_ports.is_empty() {
            continue;
        }
        let mut ports = Vec::with_capacity(raw_ports.len() * 2);
        for p in raw_ports {
            ports.push((p, true));
            ports.push((p, false));
        }
        seen_tokens.push(srv.csrf_token.clone());
        out.push(RpcTarget {
            ports,
            csrf_token: srv.csrf_token,
        });
    }

    out
}

fn discover_language_servers() -> Vec<LanguageServerProcess> {
    let mut out = Vec::new();
    let Ok(snap) = (unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }) else {
        return out;
    };
    struct SnapGuard(HANDLE);
    impl Drop for SnapGuard {
        fn drop(&mut self) {
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }
    let _guard = SnapGuard(snap);

    let mut entry = PROCESSENTRY32W {
        dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    if unsafe { Process32FirstW(snap, &mut entry) }.is_err() {
        return out;
    }
    loop {
        let end = entry
            .szExeFile
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(entry.szExeFile.len());
        let name = String::from_utf16_lossy(&entry.szExeFile[..end]).to_ascii_lowercase();
        if name.contains("language_server")
            && name.ends_with(".exe")
            && let Some(cmdline) = read_process_cmdline_x64(entry.th32ProcessID)
            && let Some((csrf_token, extension_port)) = parse_antigravity_ls_cmdline(&cmdline)
        {
            out.push(LanguageServerProcess {
                pid: entry.th32ProcessID,
                csrf_token,
                extension_port,
            });
        }
        if unsafe { Process32NextW(snap, &mut entry) }.is_err() {
            break;
        }
    }
    out
}

#[repr(C)]
struct ProcessBasicInformation {
    exit_status: isize,
    peb_base_address: usize,
    affinity_mask: usize,
    base_priority: isize,
    unique_process_id: usize,
    inherited_from_unique_process_id: usize,
}

#[repr(C)]
struct UnicodeString64 {
    length: u16,
    maximum_length: u16,
    _pad: u32,
    buffer: usize,
}

#[link(name = "ntdll")]
unsafe extern "system" {
    fn NtQueryInformationProcess(
        process_handle: HANDLE,
        process_information_class: u32,
        process_information: *mut core::ffi::c_void,
        process_information_length: u32,
        return_length: *mut u32,
    ) -> i32;
}

/// Reads the command line of a same-user x64 process via its PEB.
fn read_process_cmdline_x64(pid: u32) -> Option<String> {
    let handle = unsafe { OpenProcess(PROCESS_QUERY_INFORMATION | PROCESS_VM_READ, false, pid) }
        .or_else(|_| unsafe {
            OpenProcess(
                PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_VM_READ,
                false,
                pid,
            )
        })
        .ok()?;
    struct HandleGuard(HANDLE);
    impl Drop for HandleGuard {
        fn drop(&mut self) {
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }
    let _guard = HandleGuard(handle);

    let mut pbi = std::mem::MaybeUninit::<ProcessBasicInformation>::zeroed();
    let mut ret_len: u32 = 0;
    let status = unsafe {
        NtQueryInformationProcess(
            handle,
            0, // ProcessBasicInformation
            pbi.as_mut_ptr().cast(),
            std::mem::size_of::<ProcessBasicInformation>() as u32,
            &mut ret_len,
        )
    };
    if status != 0 {
        return None;
    }
    let pbi = unsafe { pbi.assume_init() };
    if pbi.peb_base_address == 0 {
        return None;
    }

    // x64 PEB.ProcessParameters is at offset 0x20.
    let mut proc_params: usize = 0;
    unsafe {
        ReadProcessMemory(
            handle,
            (pbi.peb_base_address + 0x20) as *const _,
            (&mut proc_params as *mut usize).cast(),
            std::mem::size_of::<usize>(),
            None,
        )
        .ok()?;
    }
    if proc_params == 0 {
        return None;
    }

    // x64 RTL_USER_PROCESS_PARAMETERS.CommandLine (UNICODE_STRING) is at offset 0x70.
    let mut cmd_us = std::mem::MaybeUninit::<UnicodeString64>::zeroed();
    unsafe {
        ReadProcessMemory(
            handle,
            (proc_params + 0x70) as *const _,
            cmd_us.as_mut_ptr().cast(),
            std::mem::size_of::<UnicodeString64>(),
            None,
        )
        .ok()?;
    }
    let cmd_us = unsafe { cmd_us.assume_init() };
    if cmd_us.length == 0 || cmd_us.buffer == 0 || cmd_us.length > 65_534 {
        return None;
    }
    let wide_len = (cmd_us.length as usize) / 2;
    let mut buf = vec![0u16; wide_len];
    unsafe {
        ReadProcessMemory(
            handle,
            cmd_us.buffer as *const _,
            buf.as_mut_ptr().cast(),
            wide_len * 2,
            None,
        )
        .ok()?;
    }
    Some(String::from_utf16_lossy(&buf))
}

/// Returns IPv4 loopback/wildcard TCP listener ports owned by `pid`.
fn listening_loopback_ports(pid: u32) -> Vec<u16> {
    const ERROR_INSUFFICIENT_BUFFER: u32 = 122;
    const MAX_TABLE_BYTES: u32 = 16 * 1024 * 1024;

    let mut size: u32 = 0;
    let _ = unsafe {
        GetExtendedTcpTable(
            None,
            &mut size,
            false,
            AF_INET.0 as u32,
            TCP_TABLE_OWNER_PID_LISTENER,
            0,
        )
    };
    if size == 0 || size > MAX_TABLE_BYTES {
        return Vec::new();
    }

    // Use `Vec<u32>` to guarantee 4-byte alignment required by `MIB_TCPTABLE_OWNER_PID`.
    let mut words: Vec<u32> = Vec::new();
    let mut ok = false;
    for _ in 0..3 {
        if size == 0 || size > MAX_TABLE_BYTES {
            return Vec::new();
        }
        let needed_words = (size as usize).div_ceil(std::mem::size_of::<u32>());
        words.resize(needed_words, 0);
        let mut cap = (words.len() * std::mem::size_of::<u32>()) as u32;
        let rc = unsafe {
            GetExtendedTcpTable(
                Some(words.as_mut_ptr().cast()),
                &mut cap,
                true,
                AF_INET.0 as u32,
                TCP_TABLE_OWNER_PID_LISTENER,
                0,
            )
        };
        if rc == 0 {
            size = cap;
            ok = true;
            break;
        }
        if rc != ERROR_INSUFFICIENT_BUFFER {
            return Vec::new();
        }
        size = cap.max(size.saturating_add(4096));
    }
    if !ok {
        return Vec::new();
    }

    let buf_bytes = (size as usize).min(words.len() * std::mem::size_of::<u32>());
    let header_offset = std::mem::offset_of!(MIB_TCPTABLE_OWNER_PID, table);
    let row_size =
        std::mem::size_of::<windows::Win32::NetworkManagement::IpHelper::MIB_TCPROW_OWNER_PID>();
    if words.is_empty() || buf_bytes < std::mem::size_of::<u32>() {
        return Vec::new();
    }
    let num_entries = words[0] as usize;
    let max_rows = buf_bytes.saturating_sub(header_offset) / row_size;
    let count = num_entries.min(max_rows);
    if count == 0 {
        return Vec::new();
    }
    let rows_ptr = unsafe {
        (words.as_ptr() as *const u8)
            .add(header_offset)
            .cast::<windows::Win32::NetworkManagement::IpHelper::MIB_TCPROW_OWNER_PID>()
    };
    let rows = unsafe { std::slice::from_raw_parts(rows_ptr, count) };

    const LOOPBACK_BE: u32 = u32::from_ne_bytes([127, 0, 0, 1]);
    let mut ports = Vec::new();
    for row in rows {
        if row.dwOwningPid != pid {
            continue;
        }
        if row.dwLocalAddr != LOOPBACK_BE && row.dwLocalAddr != 0 {
            continue;
        }
        let port = u16::from_be((row.dwLocalPort & 0xFFFF) as u16);
        if port > 0 && !ports.contains(&port) {
            ports.push(port);
        }
    }
    ports
}
