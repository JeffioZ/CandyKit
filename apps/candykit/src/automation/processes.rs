//! Backend process enumeration, PE `FileDescription` lookup, and executable
//! validation for the inline Process Picker in the CandyKit automation drawer.

use std::path::Path;

use candykit_core::automation as auto;
use candykit_core::i18n::MsgKey;

use crate::wide;

/// One row in the process picker list.
#[derive(Clone)]
pub(crate) struct PickItem {
    pub(crate) target: auto::ProcessTarget,
    pub(crate) name: String,
    pub(crate) description: String,
    pub(crate) count: u32,
    pub(crate) icon: Option<cpui::Bitmap>,
    pub(crate) icon_light_glyph: bool,
    pub(crate) icon_dark_glyph: bool,
}

/// Takes a snapshot of currently running user-space processes (excluding kernel
/// pseudo-processes and self), merged with any already-selected targets.
pub(crate) fn list_running_processes(
    selected: &[auto::ProcessTarget],
) -> Result<Vec<PickItem>, String> {
    let snapshot =
        crate::automation::Snapshot::take().ok_or_else(|| "snapshot unavailable".to_string())?;
    let self_pid = std::process::id();
    let mut non_self_counts: std::collections::HashMap<&str, u32> =
        std::collections::HashMap::with_capacity(snapshot.names().len());
    for (n, pid) in snapshot.pid_names() {
        if *pid != self_pid && !n.starts_with('[') {
            *non_self_counts.entry(n.as_str()).or_insert(0) += 1;
        }
    }

    let mut targets: Vec<auto::ProcessTarget> =
        Vec::with_capacity(non_self_counts.len() + selected.len());
    let mut seen_keys: std::collections::HashSet<String> =
        std::collections::HashSet::with_capacity(non_self_counts.len() + selected.len());
    for name in snapshot.names() {
        if non_self_counts.contains_key(name.as_str()) {
            let target = auto::ProcessTarget {
                kind: auto::MATCH_NAME.into(),
                executable: snapshot.display_of(name).to_string(),
                path: String::new(),
            };
            if seen_keys.insert(target.key()) {
                targets.push(target);
            }
        }
    }
    for target in selected {
        if seen_keys.insert(target.key()) {
            targets.push(target.clone());
        }
    }

    let cached_desc = crate::runtime::lock(&crate::automation::rules::DESCRIPTIONS).clone();
    let mut items = Vec::with_capacity(targets.len());
    for target in targets {
        let count = if target.kind == auto::MATCH_NAME {
            non_self_counts
                .get(target.executable.to_lowercase().as_str())
                .copied()
                .unwrap_or_else(|| snapshot.count_target(&target))
        } else {
            snapshot.count_target(&target)
        };
        let description = cached_desc.get(&target.key()).cloned().unwrap_or_default();
        let name = if target.kind == auto::MATCH_PATH {
            target.path.clone()
        } else {
            target.executable.clone()
        };
        items.push(PickItem {
            target,
            name,
            description,
            count,
            icon: None,
            icon_light_glyph: false,
            icon_dark_glyph: false,
        });
    }
    Ok(items)
}

/// Enriches a process list with PE `FileDescription` strings and app icons.
pub(crate) fn enrich_descriptions(items: &mut [PickItem]) {
    let Some(snapshot) = crate::automation::Snapshot::take() else {
        return;
    };
    let mut icon_cache = std::collections::HashMap::new();
    for item in items.iter_mut() {
        let path = if item.target.kind == auto::MATCH_PATH {
            Some(item.target.path.clone())
        } else {
            snapshot.path_of(&item.target.executable.to_lowercase())
        };
        if let Some(p) = path.as_deref() {
            if item.description.is_empty()
                && let Some(desc) = file_description(p)
            {
                item.description = desc;
            }
            if item.icon.is_none() {
                let (bmp, light, dark) = crate::startup::extract_app_icon(p, &mut icon_cache);
                item.icon = bmp;
                item.icon_light_glyph = light;
                item.icon_dark_glyph = dark;
            }
        }
    }
    let mut cache = crate::runtime::lock(&crate::automation::rules::DESCRIPTIONS);
    if cache.len() > 2048 {
        cache.clear();
    }
    for item in items.iter() {
        if !item.description.is_empty() {
            cache.insert(item.target.key(), item.description.clone());
        }
    }
}

/// Validates a browsed file path as a real Windows `.exe` binary and returns a
/// path-matched `ProcessTarget`.
pub(crate) fn validate_exe_path(path: &Path) -> Result<auto::ProcessTarget, String> {
    let ext = path
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    if ext != "exe" {
        return Err(crate::t_pub(MsgKey::ProcessPickerInvalidExe));
    }
    let path_str = path.to_string_lossy().trim().to_string();
    let wide_path = wide(&path_str);
    let mut binary_type: u32 = 0;
    let valid = unsafe {
        windows::Win32::Storage::FileSystem::GetBinaryTypeW(
            windows::core::PCWSTR(wide_path.as_ptr()),
            &mut binary_type,
        )
        .is_ok()
    };
    if !valid {
        return Err(crate::t_pub(MsgKey::ProcessPickerInvalidExe));
    }
    let executable = path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();
    Ok(auto::ProcessTarget {
        kind: auto::MATCH_PATH.into(),
        executable,
        path: path_str,
    })
}

/// Reads the `FileDescription` string from a PE version resource via the
/// shared bounds-checked `candykit_platform::file_version` reader.
pub(crate) fn file_description(path: &str) -> Option<String> {
    candykit_platform::file_version::read_file_version(Path::new(path))
        .and_then(|info| info.file_description)
        .map(|desc| crate::automation::rules::clean_single_line(&desc))
        .filter(|desc| !desc.is_empty())
}
