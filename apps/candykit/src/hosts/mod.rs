//! CandyKit Hosts Manager backend: storage, encoding-preserving atomic write,
//! on-demand UAC / single-file ACL elevation, DNS flush, and remote/DoH refresh.

pub(crate) mod elevation;
pub(crate) mod io;
pub(crate) mod net;
pub(crate) mod scheduler;
pub(crate) mod store;

use std::os::windows::ffi::OsStrExt;
use std::path::Path;

use candykit_core::hosts::{
    DohProviderId, HostsHistoryEntry, HostsPreset, HostsSourceKind, compose_system_hosts,
    doh_provider_spec, merge_presets, render_doh_content,
};
use candykit_core::i18n::MsgKey;
use candykit_core::schema::HostsSection;
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::{PCWSTR, w};

#[derive(Debug, Clone)]
pub struct ApplyOutcome {
    pub unchanged: bool,
    pub post_cmd_error: Option<String>,
}

/// Applies `presets` to the Windows system hosts file according to `cfg`,
/// persists `presets` and rolling history, flushes the Windows DNS cache,
/// and optionally executes `cfg.post_apply_cmd`.
pub fn apply_presets(
    presets: &[HostsPreset],
    history: &mut Vec<HostsHistoryEntry>,
    cfg: &HostsSection,
    grant_acl: bool,
    custom_label: Option<String>,
) -> Result<ApplyOutcome, String> {
    let target = io::system_hosts_path(&cfg.custom_hosts_path);
    let existing = io::read_system_hosts(&target)?;
    // In Safe Append mode the external section of system hosts already carries
    // the OS baseline, so only non-SystemBase presets belong inside our managed block.
    let block_presets: Vec<HostsPreset> = match cfg.write_mode {
        candykit_core::hosts::HostsWriteMode::Append => presets
            .iter()
            .filter(|p| p.meta.source != HostsSourceKind::SystemBase)
            .cloned()
            .collect(),
        candykit_core::hosts::HostsWriteMode::Overwrite => presets.to_vec(),
    };
    let merged = merge_presets(&block_presets, cfg.remove_duplicate);
    let composed = compose_system_hosts(&existing.text, &merged.managed_text, cfg.write_mode);
    let target_bytes = io::encode_like(&composed, existing.encoding, existing.line_ending);

    let unchanged = target_bytes == existing.raw_bytes && !grant_acl;
    if !unchanged {
        elevation::write_system_hosts(&target, &target_bytes, grant_acl)?;
    }

    // Persist preset manifest & contents locally after system write succeeds.
    store::save_presets(presets)?;

    if !unchanged {
        let names: Vec<&str> = presets
            .iter()
            .filter(|p| p.meta.enabled && p.meta.source != HostsSourceKind::SystemBase)
            .map(|p| p.meta.title.as_str())
            .collect();
        let label = custom_label.unwrap_or_else(|| {
            if names.is_empty() {
                crate::t_pub(MsgKey::HostsHistBaseOnly)
            } else {
                names.join(" + ")
            }
        });
        let entry = HostsHistoryEntry {
            id: format!("h-{}", store::now_ms()),
            created_at_ms: store::now_ms(),
            label,
            mapping_count: merged.total_mappings,
            content: composed,
        };
        history.insert(0, entry);
        let limit = cfg.history_limit.max(1) as usize;
        history.truncate(limit);
        let _ = store::save_history(history, limit);
        let _ = io::flush_dns_cache();
    }

    let post_cmd_error = if !unchanged {
        io::run_post_apply_cmd(&cfg.post_apply_cmd).err()
    } else {
        None
    };

    Ok(ApplyOutcome {
        unchanged,
        post_cmd_error,
    })
}

/// Restores the Windows system hosts file directly to the initial read-only
/// `system_backup.hosts` snapshot, disables all custom presets, persists state,
/// flushes the Windows DNS cache, and optionally runs `cfg.post_apply_cmd`.
pub fn restore_system_baseline(
    presets: &mut [HostsPreset],
    history: &mut Vec<HostsHistoryEntry>,
    cfg: &HostsSection,
) -> Result<ApplyOutcome, String> {
    let baseline = presets
        .iter()
        .find(|p| p.meta.source == HostsSourceKind::SystemBase)
        .map(|p| p.content.clone())
        .unwrap_or_default();
    for p in presets.iter_mut() {
        if p.meta.source != HostsSourceKind::SystemBase {
            p.meta.enabled = false;
        }
    }
    let target = io::system_hosts_path(&cfg.custom_hosts_path);
    let existing = io::read_system_hosts(&target)?;
    let target_bytes = io::encode_like(&baseline, existing.encoding, existing.line_ending);
    let unchanged = target_bytes == existing.raw_bytes;
    if !unchanged {
        elevation::write_system_hosts(&target, &target_bytes, false)?;
    }
    store::save_presets(presets)?;

    if !unchanged {
        let mapping_count = candykit_core::hosts::validate_hosts_text(&baseline).mapping_count;
        let entry = HostsHistoryEntry {
            id: format!("h-{}", store::now_ms()),
            created_at_ms: store::now_ms(),
            label: crate::t_pub(MsgKey::HostsHistRestoreBaseline),
            mapping_count,
            content: baseline,
        };
        history.insert(0, entry);
        let limit = cfg.history_limit.max(1) as usize;
        history.truncate(limit);
        let _ = store::save_history(history, limit);
        let _ = io::flush_dns_cache();
    }

    let post_cmd_error = if !unchanged {
        io::run_post_apply_cmd(&cfg.post_apply_cmd).err()
    } else {
        None
    };

    Ok(ApplyOutcome {
        unchanged,
        post_cmd_error,
    })
}

/// Refreshes a single remote URL or DoH domain preset in place.
pub fn refresh_single_preset(
    preset: &mut HostsPreset,
    doh_provider: DohProviderId,
    doh_custom_url: &str,
) -> Result<(), String> {
    let now = store::now_ms();
    match preset.meta.source {
        HostsSourceKind::RemoteUrl => match net::fetch_remote_hosts(&preset.meta.url) {
            Ok(text) => {
                preset.content = text;
                preset.meta.updated_at_ms = Some(now);
                preset.meta.last_error = None;
                Ok(())
            }
            Err(err) => {
                preset.meta.last_error = Some(err.clone());
                Err(err)
            }
        },
        HostsSourceKind::DohDomains => {
            let (domains, err) =
                net::resolve_doh_domains(doh_provider, doh_custom_url, &preset.meta.domains);
            let label = doh_provider_spec(doh_provider)
                .map(|s| s.label)
                .unwrap_or("Custom DoH");
            preset.content = render_doh_content(label, &domains);
            preset.meta.domains = domains;
            preset.meta.updated_at_ms = Some(now);
            preset.meta.last_error = err.clone();
            match err {
                None => Ok(()),
                Some(e) => Err(e),
            }
        }
        _ => Ok(()),
    }
}

/// Opens the system hosts directory (`C:\Windows\System32\drivers\etc`) in Explorer.
pub fn open_system_hosts_dir(custom_override: &str) {
    let target = io::system_hosts_path(custom_override);
    let dir = target
        .parent()
        .unwrap_or(Path::new(r"C:\Windows\System32\drivers\etc"));
    shell_open_path(dir);
}

/// Opens a preset's `.hosts` file in the user's default system editor.
pub fn open_preset_external(preset: &HostsPreset) -> Result<(), String> {
    let path = store::preset_file_path(&preset.meta.id);
    if preset.meta.source != HostsSourceKind::SystemBase {
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        std::fs::write(&path, preset.content.as_bytes()).map_err(|e| e.to_string())?;
    }
    shell_open_path(&path);
    Ok(())
}

fn shell_open_path(path: &Path) {
    let wide_path: Vec<u16> = path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    unsafe {
        let _ = ShellExecuteW(
            None,
            w!("open"),
            PCWSTR(wide_path.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        );
    }
}
