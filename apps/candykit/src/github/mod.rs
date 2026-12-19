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

/// Loads the DPAPI-protected GitHub PAT if configured.
pub fn load_token() -> Option<String> {
    candykit_platform::dpapi::load_dpapi_secret(&token_file_path())
        .ok()
        .flatten()
}

/// Saves (or clears when empty) the GitHub PAT via Windows DPAPI.
pub fn save_token(token: &str) -> Result<(), String> {
    candykit_platform::dpapi::save_dpapi_secret(&token_file_path(), token)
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
