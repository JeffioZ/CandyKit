//! Read-only Toolhelp process snapshot scanner (no elevation, no injection).

use super::*;

// ---- Process scanner -------------------------------------------------

use std::collections::BTreeSet;
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};

/// One snapshot of running processes: lowercase executable names, plus the
/// set of PIDs per name for on-demand path resolution. `display` keeps the
/// first-seen original-case spelling per name so UI surfaces can match Task
/// Manager while every lookup stays case-insensitive.
pub struct Snapshot {
    pub(super) names: BTreeSet<String>,
    pub(super) display: BTreeMap<String, String>,
    pub(super) pids_by_name: Vec<(String, u32)>,
}

impl Snapshot {
    pub fn take() -> Option<Snapshot> {
        unsafe {
            let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0).ok()?;
            let mut names = BTreeSet::new();
            let mut display = BTreeMap::new();
            let mut pids_by_name = Vec::new();
            let mut entry = PROCESSENTRY32W {
                dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
                ..Default::default()
            };
            let first = windows::Win32::System::Diagnostics::ToolHelp::Process32FirstW(
                snapshot, &mut entry,
            );
            if let Err(err) = &first {
                let _ = CloseHandle(snapshot);
                // ERROR_NO_MORE_FILES from the FIRST call is not "zero
                // processes" (a Windows session always has some); treating it
                // as an empty snapshot would judge every name target absent
                // and fire process-exited rules. Any first-call failure is
                // reported as a failed snapshot, never as an empty one.
                crate::log_line(&format!("automation: process snapshot failed: {err}"));
                return None;
            }
            {
                loop {
                    let len = entry
                        .szExeFile
                        .iter()
                        .position(|c| *c == 0)
                        .unwrap_or(entry.szExeFile.len());
                    let original = String::from_utf16_lossy(&entry.szExeFile[..len]);
                    let name = original.to_lowercase();
                    if !name.is_empty() {
                        names.insert(name.clone());
                        display.entry(name.clone()).or_insert(original);
                        pids_by_name.push((name, entry.th32ProcessID));
                    }
                    if let Err(err) = windows::Win32::System::Diagnostics::ToolHelp::Process32NextW(
                        snapshot, &mut entry,
                    ) {
                        if err.code()
                            != windows::Win32::Foundation::ERROR_NO_MORE_FILES.to_hresult()
                        {
                            let _ = CloseHandle(snapshot);
                            return None; // A partial list must not manufacture process exits.
                        }
                        break;
                    }
                }
            }
            let _ = CloseHandle(snapshot);
            Some(Snapshot {
                names,
                display,
                pids_by_name,
            })
        }
    }

    /// Lowercase executable names currently running.
    pub fn names(&self) -> &BTreeSet<String> {
        &self.names
    }

    /// Original-case spelling for a lowercase name (falls back to the key).
    pub fn display_of<'a>(&'a self, lower: &'a str) -> &'a str {
        self.display.get(lower).map_or(lower, String::as_str)
    }

    /// (lowercase name, pid) pairs for grouping and self-exclusion.
    pub fn pid_names(&self) -> &[(String, u32)] {
        &self.pids_by_name
    }

    pub fn count_target(&self, target: &auto::ProcessTarget) -> u32 {
        let expected_exe = target.executable.to_lowercase();
        let expected_path = auto::normalize_path(&target.path).to_lowercase();
        self.pids_by_name
            .iter()
            .filter(|(name, pid)| {
                *pid != std::process::id()
                    && *name == expected_exe
                    && (target.kind != auto::MATCH_PATH
                        || query_process_path(*pid).is_some_and(|p| {
                            auto::normalize_path(&p).to_lowercase() == expected_path
                        }))
            })
            .count() as u32
    }

    pub(super) fn matches_path(
        &self,
        target: &auto::ProcessTarget,
        resolve: impl Fn(u32) -> Option<String>,
    ) -> Option<bool> {
        let expected_exe = target.executable.to_lowercase();
        let expected = auto::normalize_path(&target.path).to_lowercase();
        let mut same_name = false;
        let mut unresolvable = false;
        let mut matched = false;
        for (name, pid) in &self.pids_by_name {
            if *name != expected_exe {
                continue;
            }
            same_name = true;
            match resolve(*pid) {
                Some(path) => {
                    if auto::normalize_path(&path).to_lowercase() == expected {
                        matched = true;
                    }
                }
                None => unresolvable = true,
            }
        }
        if matched {
            Some(true)
        } else if same_name && unresolvable {
            None
        } else {
            Some(false)
        }
    }

    /// Absolute lowercase path of the first process with this executable
    /// name, resolved through `PROCESS_QUERY_LIMITED_INFORMATION`.
    pub fn path_of(&self, executable_lower: &str) -> Option<String> {
        for (name, pid) in &self.pids_by_name {
            if name != executable_lower {
                continue;
            }
            if let Some(path) = query_process_path(*pid) {
                return Some(path.to_lowercase());
            }
        }
        None
    }
}

pub(super) fn query_process_path(pid: u32) -> Option<String> {
    unsafe {
        let handle: HANDLE = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut stack_buf = [0u16; 512];
        let mut size = stack_buf.len() as u32;
        let res = windows::Win32::System::Threading::QueryFullProcessImageNameW(
            handle,
            Default::default(),
            windows::core::PWSTR(stack_buf.as_mut_ptr()),
            &mut size,
        );
        let out = if res.is_ok() {
            Some(String::from_utf16_lossy(&stack_buf[..size as usize]))
        } else {
            let mut heap_buf = vec![0u16; 32768];
            let mut heap_size = heap_buf.len() as u32;
            let ok = windows::Win32::System::Threading::QueryFullProcessImageNameW(
                handle,
                Default::default(),
                windows::core::PWSTR(heap_buf.as_mut_ptr()),
                &mut heap_size,
            )
            .is_ok();
            ok.then(|| String::from_utf16_lossy(&heap_buf[..heap_size as usize]))
        };
        let _ = CloseHandle(handle);
        out
    }
}
