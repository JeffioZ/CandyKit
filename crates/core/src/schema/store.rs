//! Atomic load, v3→v4 migration, and crash-safe persistence for `AppConfig`.

use std::io::Write;
use std::path::Path;

use super::{AppConfig, SCHEMA_VERSION, migrate_v3};
use crate::error::CoreError;

/// Result of loading `config.toml` from disk.
#[derive(Debug, Clone)]
pub struct LoadedConfig {
    pub config: AppConfig,
    /// Exact on-disk text after load/migration, for optimistic save-conflict checks.
    pub source_text: Option<String>,
    /// True if the file did not exist and default config was used.
    pub created_default: bool,
    /// True if an older v3 flat config was automatically migrated in memory
    /// (and backed up to `config.v3.bak` + rewritten in v4 format).
    pub migrated_from_v3: bool,
}

const FILE_HEADER: &str = "\
# CandyKit configuration (v4 schema)\n\
# Managed automatically by CandyKit; manual edits are hot-reloaded on save.\n\n";

/// Loads `config.toml` from `path`.
///
/// - Missing file → returns `AppConfig::default()` without writing disk.
/// - Contains `schema_version` → parses directly as v4 sectioned TOML.
/// - Missing `schema_version` → runs isolated `migrate_v3` upgrade, saves a
///   `config.v3.bak` backup, and persists the upgraded v4 file atomically.
pub fn load_config(path: &Path) -> Result<LoadedConfig, CoreError> {
    let raw = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            return Ok(LoadedConfig {
                config: AppConfig::default(),
                source_text: None,
                created_default: true,
                migrated_from_v3: false,
            });
        }
        Err(source) => {
            return Err(CoreError::Io {
                path: path.to_path_buf(),
                source,
            });
        }
    };

    let raw_trimmed = raw.trim_start_matches('\u{feff}');
    if raw_trimmed.trim().is_empty() {
        return Err(CoreError::ParseConfig {
            path: path.to_path_buf(),
            detail: "configuration file is empty".to_string(),
        });
    }

    let table: candypack::Table =
        candypack::toml::from_str(raw_trimmed).map_err(|err| CoreError::ParseConfig {
            path: path.to_path_buf(),
            detail: err.to_string(),
        })?;

    let has_v4_section = [
        "app",
        "power",
        "idle",
        "automation",
        "theme",
        "hud",
        "ctx",
        "github",
        "monitor",
    ]
    .iter()
    .any(|k| matches!(table.get(*k), Some(candypack::Value::Table(_))));

    if table.contains_key("schema_version") || has_v4_section {
        let parsed: AppConfig =
            candypack::toml::from_str(raw_trimmed).map_err(|err| CoreError::ParseConfig {
                path: path.to_path_buf(),
                detail: err.to_string(),
            })?;
        return Ok(LoadedConfig {
            config: parsed.sanitized(),
            source_text: Some(raw),
            created_default: false,
            migrated_from_v3: false,
        });
    }

    // Legacy CandyKit v3.x flat config detected → automatic one-time migration.
    let migrated =
        migrate_v3::parse_v3_toml(raw_trimmed).map_err(|detail| CoreError::Migration {
            path: path.to_path_buf(),
            detail,
        })?;

    // Best-effort backup of the original v3 file before rewriting.
    let v3_backup = path.with_extension("v3.bak");
    if !v3_backup.exists() {
        let _ = std::fs::copy(path, &v3_backup);
    }
    let written_text = save_config(path, &migrated).ok();

    Ok(LoadedConfig {
        config: migrated,
        source_text: written_text.or(Some(raw)),
        created_default: false,
        migrated_from_v3: true,
    })
}

/// Renders `AppConfig` as pretty-printed sectioned TOML.
pub fn serialize_config(config: &AppConfig) -> Result<String, CoreError> {
    let mut sanitized = config.clone().sanitized();
    sanitized.schema_version = SCHEMA_VERSION;
    let body = candypack::toml::to_string_pretty(&sanitized)
        .map_err(|e| CoreError::SerializeConfig(e.to_string()))?;
    Ok(format!("{FILE_HEADER}{body}"))
}

/// Atomically writes `config` to `path` (`.bak` copy + `.tmp` → `sync_all` → `rename`),
/// returning the exact text written to disk.
pub fn save_config(path: &Path, config: &AppConfig) -> Result<String, CoreError> {
    let content = serialize_config(config)?;
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent).map_err(|source| CoreError::Io {
            path: parent.to_path_buf(),
            source,
        })?;
    }

    if path.exists() {
        let backup = path.with_extension("toml.bak");
        let _ = std::fs::copy(path, &backup);
    }

    let tmp_name = format!(
        ".{}-{}.tmp",
        path.file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("config.toml"),
        std::process::id()
    );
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

    Ok(content)
}
