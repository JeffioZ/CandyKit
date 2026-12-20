//! Shared GitHub REST API and download acceleration layer.
//!
//! Credentials (PAT) are stored DPAPI-encrypted in `<data_root>/data/github/github_token.dpapi`,
//! never logged, never written to `config.toml`, and only sent to `api.github.com`.

pub mod accel;
pub mod api;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

/// Application-specific DPAPI optional entropy for the saved GitHub PAT.
///
/// NEVER change this constant after release — doing so would invalidate every
/// previously saved token file.
const TOKEN_ENTROPY: &[u8] = b"CandyKit.GitHubToken.v1";

static UNREADABLE_LOGGED: AtomicBool = AtomicBool::new(false);

/// Tri-state result of inspecting the saved GitHub PAT file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TokenState {
    /// No token file exists (or it is empty).
    Missing,
    /// Decrypted successfully and ready for API calls.
    Ready(String),
    /// Token file exists on disk but could not be decrypted or decoded
    /// (e.g. different Windows account/machine or corrupted file).
    Unreadable,
}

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

fn token_state_at(path: &Path, migrate: bool) -> TokenState {
    match candykit_platform::dpapi::load_dpapi_secret(path, Some(TOKEN_ENTROPY)) {
        Ok(Some(loaded)) => {
            UNREADABLE_LOGGED.store(false, Ordering::Relaxed);
            if loaded.legacy
                && migrate
                && let Err(err) = candykit_platform::dpapi::save_dpapi_secret(
                    path,
                    &loaded.value,
                    Some(TOKEN_ENTROPY),
                )
            {
                crate::log_line(&format!("github: failed to re-encrypt legacy PAT: {err}"));
            }
            TokenState::Ready(loaded.value)
        }
        Ok(None) => {
            UNREADABLE_LOGGED.store(false, Ordering::Relaxed);
            TokenState::Missing
        }
        Err(_) => {
            if !UNREADABLE_LOGGED.swap(true, Ordering::Relaxed) {
                crate::log_line("github: saved PAT could not be decrypted; using anonymous quota");
            }
            TokenState::Unreadable
        }
    }
}

/// Inspects and decrypts the saved GitHub PAT, transparently migrating legacy
/// no-entropy files on first read.
pub fn token_state() -> TokenState {
    token_state_at(&token_file_path(), true)
}

/// Loads the DPAPI-protected GitHub PAT if configured and readable.
pub fn load_token() -> Option<String> {
    match token_state() {
        TokenState::Ready(tok) => Some(tok),
        TokenState::Missing | TokenState::Unreadable => None,
    }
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

/// Saves (or clears when empty) the GitHub PAT via Windows DPAPI with optional entropy.
pub fn save_token(token: &str) -> Result<(), String> {
    candykit_platform::dpapi::save_dpapi_secret(&token_file_path(), token, Some(TOKEN_ENTROPY))?;
    UNREADABLE_LOGGED.store(false, Ordering::Relaxed);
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

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_token_path(tag: &str) -> PathBuf {
        static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let n = SEQ.fetch_add(1, Ordering::Relaxed);
        std::env::temp_dir().join(format!(
            "candykit-gh-token-{tag}-{}-{n}.dpapi",
            std::process::id()
        ))
    }

    #[test]
    fn token_state_missing_when_absent() {
        let path = temp_token_path("missing");
        let _ = std::fs::remove_file(&path);
        assert_eq!(token_state_at(&path, false), TokenState::Missing);
    }

    #[test]
    fn token_state_ready_when_valid() {
        let path = temp_token_path("ready");
        candykit_platform::dpapi::save_dpapi_secret(&path, "ghp_valid_123", Some(TOKEN_ENTROPY))
            .expect("save");
        assert_eq!(
            token_state_at(&path, false),
            TokenState::Ready("ghp_valid_123".into())
        );
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn token_state_unreadable_when_wrong_entropy_or_corrupt() {
        let path = temp_token_path("unreadable");
        candykit_platform::dpapi::save_dpapi_secret(
            &path,
            "ghp_other_app",
            Some(b"DifferentEntropy.v1"),
        )
        .expect("save with different entropy");
        assert_eq!(token_state_at(&path, false), TokenState::Unreadable);
        std::fs::write(&path, b"corrupt-bytes").expect("write corrupt");
        assert_eq!(token_state_at(&path, false), TokenState::Unreadable);
        let _ = std::fs::remove_file(&path);
    }
}
