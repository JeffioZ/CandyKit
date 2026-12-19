//! Structured domain errors shared across core, platform, and application layers.

use std::fmt;
use std::path::PathBuf;

/// Domain-level error category independent of UI localization strings.
#[derive(Debug)]
pub enum CoreError {
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
    ParseConfig {
        path: PathBuf,
        detail: String,
    },
    SerializeConfig(String),
    Validation {
        field: &'static str,
        detail: String,
    },
    Migration {
        path: PathBuf,
        detail: String,
    },
}

impl fmt::Display for CoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io { path, source } => write!(f, "{}: {source}", path.display()),
            Self::ParseConfig { path, detail } => {
                write!(f, "failed to parse {}: {detail}", path.display())
            }
            Self::SerializeConfig(detail) => write!(f, "failed to serialize config: {detail}"),
            Self::Validation { field, detail } => write!(f, "invalid `{field}`: {detail}"),
            Self::Migration { path, detail } => {
                write!(f, "failed to migrate {}: {detail}", path.display())
            }
        }
    }
}

impl std::error::Error for CoreError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io { source, .. } => Some(source),
            _ => None,
        }
    }
}
