//! Shared one-shot UAC `ShellExecuteExW("runas")` self-elevation runner.

use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

use windows::Win32::Foundation::CloseHandle;
use windows::Win32::System::Threading::{GetExitCodeProcess, INFINITE, WaitForSingleObject};
use windows::Win32::UI::Shell::{SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::PCWSTR;

use crate::wide;

/// Error returned by [`run_self_elevated`].
#[derive(Debug)]
pub enum ElevatedRunError {
    /// Failed to prepare the payload file or resolve the current executable.
    Io(String),
    /// User declined the UAC prompt or `ShellExecuteExW` failed to launch.
    LaunchFailed,
    /// Elevated child exited with a non-zero exit code.
    NonZeroExit(u32),
}

/// Formats the unique temporary payload filename used by [`run_self_elevated`].
pub fn payload_filename(file_prefix: &str, nonce: u64, file_ext: &str) -> String {
    let ext = file_ext.trim_start_matches('.');
    format!("{file_prefix}-{nonce:016x}.{ext}")
}

/// Writes `body` to a unique temporary payload file under `ops_dir`, launches
/// the current executable elevated via `ShellExecuteExW("runas")` passing
/// `{flag} "<payload_path>"`, waits for completion, cleans up the payload file,
/// and returns `Ok(())` when the child exits with code `0`.
pub fn run_self_elevated(
    ops_dir: &Path,
    file_prefix: &str,
    file_ext: &str,
    cli_flag: &str,
    body: &[u8],
) -> Result<(), ElevatedRunError> {
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let seq = SEQ.fetch_add(1, Ordering::Relaxed);
    let exe = std::env::current_exe().map_err(|e| ElevatedRunError::Io(e.to_string()))?;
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

    std::fs::create_dir_all(ops_dir).map_err(|e| ElevatedRunError::Io(e.to_string()))?;
    let payload_path = ops_dir.join(payload_filename(file_prefix, nonce, file_ext));
    {
        use std::io::Write;
        let mut f = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&payload_path)
            .map_err(|e| ElevatedRunError::Io(e.to_string()))?;
        f.write_all(body)
            .map_err(|e| ElevatedRunError::Io(e.to_string()))?;
    }

    let w_verb = wide("runas");
    let w_exe = wide(&exe.to_string_lossy());
    let w_params = wide(&format!(
        "{cli_flag} \"{}\"",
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
        return Err(ElevatedRunError::LaunchFailed);
    }

    let mut exit_code = 1u32;
    if !sei.hProcess.is_invalid() {
        unsafe {
            let _ = WaitForSingleObject(sei.hProcess, INFINITE);
            let _ = GetExitCodeProcess(sei.hProcess, &mut exit_code);
            let _ = CloseHandle(sei.hProcess);
        }
    }
    let _ = std::fs::remove_file(&payload_path);
    if exit_code == 0 {
        Ok(())
    } else {
        Err(ElevatedRunError::NonZeroExit(exit_code))
    }
}

#[cfg(test)]
mod tests {
    use super::payload_filename;

    #[test]
    fn payload_filename_matches_ctx_and_hosts_consumers() {
        let ctx_name = payload_filename("candykit-ctx-ops", 0x1234, "txt");
        assert!(ctx_name.starts_with("candykit-ctx-ops-"));
        assert!(ctx_name.ends_with(".txt"));

        let hosts_name = payload_filename("candykit-hosts-op", 0xabcd, ".json");
        assert!(hosts_name.starts_with("candykit-hosts-op-"));
        assert!(hosts_name.ends_with(".json"));
    }
}
