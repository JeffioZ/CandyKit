//! Lightweight runtime state (`state.json`) persisted across restarts:
//! window pin state, dismissed update version, taskbar accent restore flag,
//! and automation rule occurrence records.

use std::collections::BTreeMap;
use std::io::Write;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::error::CoreError;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppState {
    /// Remembered always-on-top pin state of the main window.
    pub window_pinned: bool,
    /// Passive major-update notice dismissed for this version string.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub update_notice_dismissed: String,
    /// Set while CandyKit temporarily overrides taskbar accent during theme repair.
    pub taskbar_accent_restore: bool,
    /// Last triggered occurrence token per automation rule id.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub rule_occurrences: BTreeMap<String, String>,
    /// Open state map for future built-in modules and plugins.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub extensions: BTreeMap<String, serde_json::Value>,
}

pub fn load_state(path: &Path) -> Result<AppState, CoreError> {
    let raw = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(AppState::default()),
        Err(source) => {
            return Err(CoreError::Io {
                path: path.to_path_buf(),
                source,
            });
        }
    };
    serde_json::from_str(raw.trim_start_matches('\u{feff}')).map_err(|err| CoreError::ParseConfig {
        path: path.to_path_buf(),
        detail: err.to_string(),
    })
}

pub fn save_state(path: &Path, state: &AppState) -> Result<(), CoreError> {
    let content = serde_json::to_string_pretty(state)
        .map_err(|e| CoreError::SerializeConfig(e.to_string()))?;
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent).map_err(|source| CoreError::Io {
            path: parent.to_path_buf(),
            source,
        })?;
    }
    let tmp_name = format!(".state-{}.tmp", std::process::id());
    let tmp_path = path.with_file_name(tmp_name);
    {
        let mut file = std::fs::File::create(&tmp_path).map_err(|source| CoreError::Io {
            path: tmp_path.clone(),
            source,
        })?;
        file.write_all(content.as_bytes())
            .map_err(|source| CoreError::Io {
                path: tmp_path.clone(),
                source,
            })?;
        file.sync_all().map_err(|source| CoreError::Io {
            path: tmp_path.clone(),
            source,
        })?;
    }
    if let Err(err) = std::fs::rename(&tmp_path, path) {
        if path.exists() {
            let _ = std::fs::remove_file(path);
            std::fs::rename(&tmp_path, path).map_err(|source| CoreError::Io {
                path: path.to_path_buf(),
                source,
            })?;
        } else {
            let _ = std::fs::remove_file(&tmp_path);
            return Err(CoreError::Io {
                path: path.to_path_buf(),
                source: err,
            });
        }
    }
    Ok(())
}
