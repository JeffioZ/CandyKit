//! Three-tier storage path resolution for CandyKit:
//! 1. `config.toml` — lightweight user settings & switches.
//! 2. `state.json`  — ephemeral runtime UI state (pin, dismissed update, etc.).
//! 3. `data/<module_id>/` & `plugins/` — isolated storage for heavy module data
//!    and future external plugins.
//!
//! Portable mode: place an empty `portable` marker file beside `CandyKit.exe`
//! to keep all runtime data in `<exe_dir>\data\`. Otherwise uses
//! `%LOCALAPPDATA%\CandyKit\`.

use std::path::{Path, PathBuf};

const APP_DIR: &str = "CandyKit";
const PORTABLE_MARKER: &str = "portable";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoragePaths {
    root: PathBuf,
    portable: bool,
}

impl StoragePaths {
    /// Resolves the active data root for this session.
    pub fn resolve() -> Self {
        let exe_dir = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(Path::to_path_buf))
            .unwrap_or_else(|| PathBuf::from("."));

        if exe_dir.join(PORTABLE_MARKER).exists() {
            return Self {
                root: exe_dir.join("data"),
                portable: true,
            };
        }

        if let Some(local_app_data) = local_app_data_dir() {
            return Self {
                root: local_app_data.join(APP_DIR),
                portable: false,
            };
        }

        // Last-resort fallback if KnownFolder lookup fails.
        Self {
            root: exe_dir.join("data"),
            portable: true,
        }
    }

    /// Creates a `StoragePaths` rooted at an explicit directory (for tests or devtools).
    pub fn from_root(root: impl Into<PathBuf>, portable: bool) -> Self {
        Self {
            root: root.into(),
            portable,
        }
    }

    pub fn is_portable(&self) -> bool {
        self.portable
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn config_file(&self) -> PathBuf {
        self.root.join("config.toml")
    }

    pub fn state_file(&self) -> PathBuf {
        self.root.join("state.json")
    }

    pub fn log_file(&self) -> PathBuf {
        self.root.join("app.log")
    }

    /// Isolated directory for a module's heavy data (caches, history, backups).
    pub fn module_data_dir(&self, module_id: &str) -> PathBuf {
        self.root.join("data").join(module_id)
    }
}

fn local_app_data_dir() -> Option<PathBuf> {
    use windows::Win32::System::Com::CoTaskMemFree;
    use windows::Win32::UI::Shell::{FOLDERID_LocalAppData, KF_FLAG_DEFAULT, SHGetKnownFolderPath};
    unsafe {
        let raw = SHGetKnownFolderPath(&FOLDERID_LocalAppData, KF_FLAG_DEFAULT, None).ok()?;
        if raw.is_null() {
            return None;
        }
        let path = raw.to_string().ok();
        CoTaskMemFree(Some(raw.as_ptr() as _));
        path.map(PathBuf::from)
    }
}

/// Resolves a Windows system executable under `%SystemRoot%\System32\<name>`
/// (falling back to `C:\Windows\System32\<name>`) so `Command::new` never
/// resolves hijacked binaries from the application directory or CWD.
pub fn system32_exe(name: &str) -> PathBuf {
    let root = std::env::var_os("SystemRoot")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
    root.join("System32").join(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn storage_paths_tiers_are_cleanly_separated() {
        let paths = StoragePaths::from_root(r"C:\Users\Test\AppData\Local\CandyKit", false);
        assert!(!paths.is_portable());
        assert_eq!(
            paths.config_file(),
            PathBuf::from(r"C:\Users\Test\AppData\Local\CandyKit\config.toml")
        );
        assert_eq!(
            paths.state_file(),
            PathBuf::from(r"C:\Users\Test\AppData\Local\CandyKit\state.json")
        );
        assert_eq!(
            paths.module_data_dir("clipboard"),
            PathBuf::from(r"C:\Users\Test\AppData\Local\CandyKit\data\clipboard")
        );
    }
}
