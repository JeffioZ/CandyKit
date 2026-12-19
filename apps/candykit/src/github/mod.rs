//! Shared GitHub REST API and download acceleration layer.
//!
//! Credentials (PAT) are stored DPAPI-encrypted in `<data_root>/data/github/github_token.dpapi`,
//! never logged, never written to `config.toml`, and only sent to `api.github.com`.

pub mod accel;
pub mod api;

use std::path::PathBuf;

pub fn token_file_path() -> PathBuf {
    crate::paths::resolve()
        .module_data_dir("github")
        .join("github_token.dpapi")
}

pub fn token_username_file_path() -> PathBuf {
    crate::paths::resolve()
        .module_data_dir("github")
        .join("github_token_user.txt")
}

/// Loads the DPAPI-protected GitHub PAT if configured.
pub fn load_token() -> Option<String> {
    candykit_platform::dpapi::load_dpapi_secret(&token_file_path())
        .ok()
        .flatten()
}

/// Loads the cached GitHub login associated with the saved PAT, if any.
pub fn load_token_username() -> Option<String> {
    let raw = std::fs::read_to_string(token_username_file_path()).ok()?;
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

/// Persists (or clears when `None`/empty) the GitHub login associated with the saved PAT.
pub fn save_token_username(username: Option<&str>) {
    let path = token_username_file_path();
    let trimmed = username.map(str::trim).filter(|s| !s.is_empty());
    if let Some(u) = trimmed {
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let _ = std::fs::write(&path, u);
    } else {
        let _ = std::fs::remove_file(&path);
    }
}

/// Saves (or clears when empty) the GitHub PAT via Windows DPAPI.
pub fn save_token(token: &str) -> Result<(), String> {
    candykit_platform::dpapi::save_dpapi_secret(&token_file_path(), token)?;
    if token.trim().is_empty() {
        save_token_username(None);
    }
    Ok(())
}

/// Resolves the active asset download directory (configured or `%USERPROFILE%\Downloads\CandyKit`).
pub fn resolve_download_dir(configured: &str) -> PathBuf {
    let trimmed = configured.trim();
    if !trimmed.is_empty() {
        return PathBuf::from(trimmed);
    }
    if let Some(profile) = std::env::var_os("USERPROFILE") {
        return PathBuf::from(profile).join("Downloads").join("CandyKit");
    }
    crate::paths::resolve()
        .module_data_dir("monitor")
        .join("downloads")
}
