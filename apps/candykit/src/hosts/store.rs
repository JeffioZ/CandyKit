//! Local persistence for Hosts presets, system baseline snapshot, history, and trash.
//!
//! Layout under `<data_dir>/hosts/`:
//! - `manifest.json`: ordered `Vec<HostsPresetMeta>`
//! - `presets/<id>.hosts`: raw hosts content per preset
//! - `system_backup.hosts`: immutable baseline captured on first load
//! - `history.json`: rolling system hosts snapshots (capped by `history_limit`)
//! - `trash.json`: soft-deleted presets (capped at `MAX_TRASH_ITEMS`)

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use candykit_core::hosts::{
    HostsGroupKind, HostsHistoryEntry, HostsPreset, HostsPresetMeta, HostsSourceKind,
    HostsTrashEntry, MAX_TRASH_ITEMS, SYSTEM_PRESET_ID, strip_managed_block,
};
use candykit_core::i18n::MsgKey;

#[derive(Debug, Clone, Default)]
pub struct HostsStore {
    pub presets: Vec<HostsPreset>,
    pub history: Vec<HostsHistoryEntry>,
    pub trash: Vec<HostsTrashEntry>,
}

pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

pub fn hosts_data_dir() -> PathBuf {
    crate::paths::resolve().root().join("hosts")
}

pub fn manifest_path() -> PathBuf {
    hosts_data_dir().join("manifest.json")
}

pub fn preset_file_path(id: &str) -> PathBuf {
    if id == SYSTEM_PRESET_ID {
        hosts_data_dir().join("system_backup.hosts")
    } else {
        hosts_data_dir().join("presets").join(format!("{id}.hosts"))
    }
}

fn atomic_write(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, bytes).map_err(|e| e.to_string())?;
    if let Err(err) = std::fs::rename(&tmp, path) {
        let _ = std::fs::remove_file(&tmp);
        return Err(err.to_string());
    }
    Ok(())
}

/// Loads presets, baseline backup, history, and trash from `<data_dir>/hosts/`.
/// Creates the read-only `system_backup.hosts` snapshot on first run without
/// mutating the system hosts file.
pub fn load_store(custom_hosts_path: &str) -> HostsStore {
    let dir = hosts_data_dir();
    let backup_path = dir.join("system_backup.hosts");

    // Capture baseline snapshot once from the current system hosts (minus any managed block).
    let backup_content = if backup_path.exists() {
        std::fs::read_to_string(&backup_path).unwrap_or_default()
    } else {
        let sys_path = super::io::system_hosts_path(custom_hosts_path);
        let raw = super::io::read_system_hosts(&sys_path)
            .map(|d| strip_managed_block(&d.text.replace("\r\n", "\n")))
            .unwrap_or_else(|_| "127.0.0.1       localhost\n::1             localhost".into());
        let _ = atomic_write(&backup_path, raw.as_bytes());
        raw
    };

    let manifest_path = dir.join("manifest.json");
    let mut metas: Vec<HostsPresetMeta> = std::fs::read_to_string(&manifest_path)
        .ok()
        .and_then(|s| candypack::json::from_str(&s).ok())
        .unwrap_or_default();

    // Ensure the read-only system baseline entry always exists at the front.
    if !metas.iter().any(|m| m.id == SYSTEM_PRESET_ID) {
        metas.insert(
            0,
            HostsPresetMeta {
                id: SYSTEM_PRESET_ID.into(),
                title: crate::t_pub(MsgKey::HostsSystemBackup),
                source: HostsSourceKind::SystemBase,
                group: HostsGroupKind::Base,
                enabled: true,
                ..Default::default()
            },
        );
    }

    let mut presets = Vec::with_capacity(metas.len());
    for mut meta in metas {
        let content = if meta.id == SYSTEM_PRESET_ID {
            meta.title = crate::t_pub(MsgKey::HostsSystemBackup);
            meta.source = HostsSourceKind::SystemBase;
            meta.group = HostsGroupKind::Base;
            backup_content.clone()
        } else {
            std::fs::read_to_string(preset_file_path(&meta.id)).unwrap_or_default()
        };
        presets.push(HostsPreset { meta, content });
    }

    let history: Vec<HostsHistoryEntry> = std::fs::read_to_string(dir.join("history.json"))
        .ok()
        .and_then(|s| candypack::json::from_str(&s).ok())
        .unwrap_or_default();

    let trash: Vec<HostsTrashEntry> = std::fs::read_to_string(dir.join("trash.json"))
        .ok()
        .and_then(|s| candypack::json::from_str(&s).ok())
        .unwrap_or_default();

    HostsStore {
        presets,
        history,
        trash,
    }
}

pub fn save_presets(presets: &[HostsPreset]) -> Result<(), String> {
    let dir = hosts_data_dir();
    let presets_dir = dir.join("presets");
    std::fs::create_dir_all(&presets_dir).map_err(|e| e.to_string())?;

    let mut metas = Vec::with_capacity(presets.len());
    for p in presets {
        metas.push(p.meta.clone());
        if p.meta.id != SYSTEM_PRESET_ID {
            atomic_write(&preset_file_path(&p.meta.id), p.content.as_bytes())?;
        }
    }

    let json = candypack::json::to_string_pretty(&metas).map_err(|e| e.to_string())?;
    atomic_write(&dir.join("manifest.json"), json.as_bytes())
}

pub fn save_history(history: &[HostsHistoryEntry], limit: usize) -> Result<(), String> {
    let capped: Vec<HostsHistoryEntry> = history.iter().take(limit.max(1)).cloned().collect();
    let json = candypack::json::to_string_pretty(&capped).map_err(|e| e.to_string())?;
    atomic_write(&hosts_data_dir().join("history.json"), json.as_bytes())
}

pub fn save_trash(trash: &[HostsTrashEntry]) -> Result<(), String> {
    let capped: Vec<HostsTrashEntry> = trash.iter().take(MAX_TRASH_ITEMS).cloned().collect();
    let json = candypack::json::to_string_pretty(&capped).map_err(|e| e.to_string())?;
    atomic_write(&hosts_data_dir().join("trash.json"), json.as_bytes())
}

pub fn generate_preset_id() -> String {
    static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    let seq = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    format!("p-{:x}-{seq}", now_ms())
}
