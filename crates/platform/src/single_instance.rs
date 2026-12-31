//! Single-instance guard per Windows session (CandyKit only; legacy IdleTrigger
//! compatibility removed in v4).

use windows::Win32::Foundation::{
    CloseHandle, ERROR_ACCESS_DENIED, ERROR_ALREADY_EXISTS, ERROR_FILE_NOT_FOUND, GetLastError,
    HANDLE,
};
use windows::Win32::System::RemoteDesktop::ProcessIdToSessionId;
use windows::Win32::System::Threading::{CreateMutexW, OpenMutexW, SYNCHRONIZATION_SYNCHRONIZE};
use windows::core::PCWSTR;

use crate::wide;

pub struct Guard(HANDLE);

impl Drop for Guard {
    fn drop(&mut self) {
        let _ = unsafe { CloseHandle(self.0) };
    }
}

#[cfg(debug_assertions)]
const MUTEX_PREFIX: &str = "Local\\CandyKit-Debug-";
#[cfg(not(debug_assertions))]
const MUTEX_PREFIX: &str = "Local\\CandyKit-";

fn session_mutex_name() -> Result<String, String> {
    let mut session = 0u32;
    unsafe { ProcessIdToSessionId(std::process::id(), &mut session) }.map_err(|e| e.to_string())?;
    Ok(format!("{MUTEX_PREFIX}{session}"))
}

pub fn acquire() -> Result<Option<Guard>, String> {
    acquire_named(&session_mutex_name()?)
}

/// Read-only presence check used by out-of-process CLI/context-menu helpers.
pub fn running() -> Result<bool, String> {
    running_named(&session_mutex_name()?)
}

fn running_named(name: &str) -> Result<bool, String> {
    let wide_name = wide(name);
    let result = unsafe {
        OpenMutexW(
            SYNCHRONIZATION_SYNCHRONIZE,
            false,
            PCWSTR(wide_name.as_ptr()),
        )
    };
    match result {
        Ok(handle) => {
            let _ = unsafe { CloseHandle(handle) };
            Ok(true)
        }
        Err(err) if err.code() == ERROR_FILE_NOT_FOUND.to_hresult() => Ok(false),
        // Mutex exists in an elevated instance; non-elevated callers receive ACCESS_DENIED.
        Err(err) if err.code() == ERROR_ACCESS_DENIED.to_hresult() => Ok(true),
        Err(err) => Err(err.to_string()),
    }
}

fn acquire_named(name: &str) -> Result<Option<Guard>, String> {
    if name.contains('\0') {
        return Err("instance name contains NUL".into());
    }
    let wide_name = wide(name);
    let handle = unsafe { CreateMutexW(None, false, PCWSTR(wide_name.as_ptr())) }
        .map_err(|e| e.to_string())?;
    let existed = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
    if existed {
        let _ = unsafe { CloseHandle(handle) };
        return Ok(None);
    }
    Ok(Some(Guard(handle)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn acquires_detects_and_releases_mutex() {
        let name = format!("Local\\CandyKit-v4-test-{}", std::process::id());
        assert!(!running_named(&name).unwrap());
        let guard = acquire_named(&name).unwrap().expect("first acquire");
        assert!(running_named(&name).unwrap());
        assert!(acquire_named(&name).unwrap().is_none());
        drop(guard);
        assert!(!running_named(&name).unwrap());
        assert!(acquire_named(&name).unwrap().is_some());
    }
}
