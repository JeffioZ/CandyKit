//! System hosts file path resolution, encoding/newline preservation,
//! writability probing, DNS cache flush, and optional post-apply command.

use std::ffi::OsStr;
use std::fs::OpenOptions;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use windows::Win32::Foundation::FreeLibrary;
use windows::Win32::Globalization::{CP_ACP, MultiByteToWideChar, WideCharToMultiByte};
use windows::Win32::System::LibraryLoader::{
    GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
};
use windows::core::{PCSTR, PCWSTR};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextEncoding {
    Utf8,
    Utf8Bom,
    Utf16LeBom,
    Utf16BeBom,
    Ansi,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineEnding {
    Crlf,
    Lf,
}

#[derive(Debug, Clone)]
pub struct DecodedHostsFile {
    pub text: String,
    pub raw_bytes: Vec<u8>,
    pub encoding: TextEncoding,
    pub line_ending: LineEnding,
}

/// Resolves the target Windows hosts file path (honoring optional config override).
pub fn system_hosts_path(custom_override: &str) -> PathBuf {
    let trimmed = custom_override.trim();
    if !trimmed.is_empty() {
        return PathBuf::from(trimmed);
    }
    let root = std::env::var_os("SystemRoot")
        .or_else(|| std::env::var_os("WINDIR"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
    root.join("System32")
        .join("drivers")
        .join("etc")
        .join("hosts")
}

/// Returns true when the current (possibly non-elevated) user can open the
/// system hosts file for writing without triggering UAC.
pub fn can_write_directly(path: &Path) -> bool {
    if !path.exists() {
        return false;
    }
    OpenOptions::new().read(true).write(true).open(path).is_ok()
}

/// Reads and decodes the system hosts file while remembering its original bytes,
/// encoding, and line-ending style.
pub fn read_system_hosts(path: &Path) -> Result<DecodedHostsFile, String> {
    let raw_bytes = match std::fs::read(path) {
        Ok(b) => b,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Vec::new(),
        Err(err) => return Err(format!("read {} failed: {err}", path.display())),
    };
    let (text, encoding) = decode_bytes(&raw_bytes);
    let line_ending = if text.contains("\r\n") || !text.contains('\n') {
        LineEnding::Crlf
    } else {
        LineEnding::Lf
    };
    Ok(DecodedHostsFile {
        text,
        raw_bytes,
        encoding,
        line_ending,
    })
}

/// Encodes `lf_text` back to the target file's original encoding and line endings.
pub fn encode_like(lf_text: &str, encoding: TextEncoding, line_ending: LineEnding) -> Vec<u8> {
    let normalized = lf_text.replace("\r\n", "\n");
    let final_text = match line_ending {
        LineEnding::Crlf => normalized.replace('\n', "\r\n"),
        LineEnding::Lf => normalized,
    };

    match encoding {
        TextEncoding::Utf8 => final_text.into_bytes(),
        TextEncoding::Utf8Bom => {
            let mut out = Vec::with_capacity(final_text.len() + 3);
            out.extend_from_slice(&[0xEF, 0xBB, 0xBF]);
            out.extend_from_slice(final_text.as_bytes());
            out
        }
        TextEncoding::Utf16LeBom => {
            let mut out = vec![0xFF, 0xFE];
            for u in final_text.encode_utf16() {
                out.extend_from_slice(&u.to_le_bytes());
            }
            out
        }
        TextEncoding::Utf16BeBom => {
            let mut out = vec![0xFE, 0xFF];
            for u in final_text.encode_utf16() {
                out.extend_from_slice(&u.to_be_bytes());
            }
            out
        }
        TextEncoding::Ansi => encode_ansi(&final_text),
    }
}

fn decode_bytes(bytes: &[u8]) -> (String, TextEncoding) {
    if bytes.starts_with(&[0xEF, 0xBB, 0xBF])
        && let Ok(s) = std::str::from_utf8(&bytes[3..])
    {
        return (s.to_string(), TextEncoding::Utf8Bom);
    }
    if bytes.starts_with(&[0xFF, 0xFE]) && bytes.len() >= 2 {
        let units: Vec<u16> = bytes[2..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&c| u16::from_le_bytes(c))
            .collect();
        return (String::from_utf16_lossy(&units), TextEncoding::Utf16LeBom);
    }
    if bytes.starts_with(&[0xFE, 0xFF]) && bytes.len() >= 2 {
        let units: Vec<u16> = bytes[2..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&c| u16::from_be_bytes(c))
            .collect();
        return (String::from_utf16_lossy(&units), TextEncoding::Utf16BeBom);
    }
    if let Ok(s) = std::str::from_utf8(bytes) {
        return (s.to_string(), TextEncoding::Utf8);
    }
    (decode_ansi(bytes), TextEncoding::Ansi)
}

fn decode_ansi(bytes: &[u8]) -> String {
    if bytes.is_empty() {
        return String::new();
    }
    unsafe {
        let needed = MultiByteToWideChar(CP_ACP, Default::default(), bytes, None);
        if needed <= 0 {
            return String::from_utf8_lossy(bytes).into_owned();
        }
        let mut wide = vec![0u16; needed as usize];
        let written = MultiByteToWideChar(CP_ACP, Default::default(), bytes, Some(&mut wide));
        if written <= 0 {
            return String::from_utf8_lossy(bytes).into_owned();
        }
        String::from_utf16_lossy(&wide[..written as usize])
    }
}

fn encode_ansi(text: &str) -> Vec<u8> {
    let wide: Vec<u16> = text.encode_utf16().collect();
    if wide.is_empty() {
        return Vec::new();
    }
    unsafe {
        let needed = WideCharToMultiByte(CP_ACP, 0, &wide, None, PCSTR::null(), None);
        if needed <= 0 {
            return text.as_bytes().to_vec();
        }
        let mut out = vec![0u8; needed as usize];
        let written = WideCharToMultiByte(CP_ACP, 0, &wide, Some(&mut out), PCSTR::null(), None);
        if written <= 0 {
            return text.as_bytes().to_vec();
        }
        out.truncate(written as usize);
        out
    }
}

/// Calls `dnsapi.dll!DnsFlushResolverCache` to flush Windows DNS cache silently
/// (no console window, no elevation required).
pub fn flush_dns_cache() -> bool {
    let dll: Vec<u16> = OsStr::new("dnsapi.dll")
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    unsafe {
        let Ok(module) = LoadLibraryExW(PCWSTR(dll.as_ptr()), None, LOAD_LIBRARY_SEARCH_SYSTEM32)
        else {
            return false;
        };
        let proc = GetProcAddress(module, PCSTR(c"DnsFlushResolverCache".as_ptr().cast()));
        let ok = if let Some(f) = proc {
            let func: unsafe extern "system" fn() -> i32 = std::mem::transmute(f);
            func() != 0
        } else {
            false
        };
        let _ = FreeLibrary(module);
        ok
    }
}

/// Runs the user's optional post-apply shell command silently (no console window).
pub fn run_post_apply_cmd(cmd: &str) -> Result<(), String> {
    let trimmed = cmd.trim();
    if trimmed.is_empty() {
        return Ok(());
    }
    let output = Command::new(candykit_platform::paths::system32_exe("cmd.exe"))
        .args(["/C", trimmed])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| {
            crate::t_args(
                candykit_core::i18n::MsgKey::HostsErrPostCmdStart,
                &[&e.to_string()],
            )
        })?;
    if output.status.success() {
        Ok(())
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        Err(if stderr.is_empty() {
            crate::t_args(
                candykit_core::i18n::MsgKey::HostsErrPostCmdExit,
                &[&output.status.to_string()],
            )
        } else {
            stderr
        })
    }
}
