//! Session data-path adapter delegating to `candykit_platform::paths::StoragePaths`.

use std::path::{Path, PathBuf};

pub(crate) use candykit_platform::paths::StoragePaths;

#[cfg(feature = "devtools")]
fn devtools_override_dir() -> Option<PathBuf> {
    if std::env::var("CANDYKIT_DEVTOOLS").as_deref() != Ok("1") {
        return None;
    }
    std::env::var_os("CANDYKIT_DEVTOOLS_APPDATA")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

/// Resolves the active `StoragePaths` for this session.
pub(crate) fn resolve() -> StoragePaths {
    #[cfg(feature = "devtools")]
    if let Some(dir) = devtools_override_dir() {
        return StoragePaths::from_root(dir, false);
    }
    StoragePaths::resolve()
}

/// Read-only config path lookup used by CLI and out-of-process helpers.
pub(crate) fn read_config_path() -> PathBuf {
    resolve().config_file()
}

/// Directory for crash panic reports.
pub(crate) fn panic_file_dir() -> Option<PathBuf> {
    Some(resolve().root().to_path_buf())
}

/// Establishes the session storage location (creating the root directory if needed).
pub(crate) fn establish(_exe_dir: &Path) -> (StoragePaths, Vec<String>) {
    let paths = resolve();
    let mut notes = Vec::new();
    if let Err(err) = std::fs::create_dir_all(paths.root()) {
        notes.push(format!(
            "failed to create data dir {}: {err}",
            paths.root().display()
        ));
    }
    (paths, notes)
}
