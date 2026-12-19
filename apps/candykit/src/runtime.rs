//! Runtime state layer: the loaded configuration (values, TOML document,
//! source snapshot), the serialized write transaction around it, and the
//! log file. Configuration internals are private; readers get owned snapshots
//! and writers publish only after persistence or validated external reload.

use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use candykit_core::config;

// Production callers use snapshots and transactions. Direct access remains
// available only to the existing in-process test fixtures.
mod config_state {
    use super::*;
    pub(crate) static CONFIG: Mutex<Option<config::Config>> = Mutex::new(None);
    pub(crate) static CONFIG_APP: Mutex<Option<candykit_core::schema::AppConfig>> =
        Mutex::new(None);
    pub(crate) static CONFIG_WRITER: Mutex<()> = Mutex::new(());
    pub(crate) static CONFIG_SOURCE: Mutex<Option<String>> = Mutex::new(None);
    pub(crate) static CONFIG_LOAD_FAILED: AtomicBool = AtomicBool::new(false);
    pub(crate) static CONFIG_PATH: Mutex<Option<PathBuf>> = Mutex::new(None);
}
#[cfg(not(test))]
use config_state::*;
#[cfg(test)]
pub(crate) use config_state::*;
#[cfg(test)]
pub(crate) static CONFIG_TEST_LOCK: Mutex<()> = Mutex::new(());
pub(crate) static CTX_SYNC_BLOCKED: AtomicBool = AtomicBool::new(false);
pub(crate) static LOG_FILE: Mutex<Option<std::fs::File>> = Mutex::new(None);

/// Serializes consumers that must not run across a configuration publication.
/// Do not hold this guard while calling edit_config/commit_config.
pub(crate) fn config_writer() -> std::sync::MutexGuard<'static, ()> {
    lock(&CONFIG_WRITER)
}
pub(crate) fn config_snapshot() -> Option<config::Config> {
    lock(&CONFIG).clone()
}
pub(crate) fn config_app() -> Option<candykit_core::schema::AppConfig> {
    lock(&CONFIG_APP).clone()
}
pub(crate) fn config_path() -> Option<PathBuf> {
    lock(&CONFIG_PATH).clone()
}
pub(crate) fn config_source() -> Option<String> {
    lock(&CONFIG_SOURCE).clone()
}
pub(crate) fn config_load_failed() -> bool {
    CONFIG_LOAD_FAILED.load(Ordering::SeqCst)
}
pub(crate) fn ensure_config_path(path: PathBuf) {
    lock(&CONFIG_PATH).get_or_insert(path);
}
pub(crate) fn initialize_config(path: PathBuf, loaded: &config::Loaded) {
    let _writer = config_writer();
    *lock(&CONFIG_PATH) = Some(path);
    *lock(&CONFIG) = Some(loaded.config.clone());
    *lock(&CONFIG_APP) = Some(loaded.app.clone());
    crate::app::AppRuntime::global().set_config(loaded.app.clone());
    *lock(&CONFIG_SOURCE) = loaded.source_text.clone();
    CONFIG_LOAD_FAILED.store(loaded.load_error.is_some(), Ordering::SeqCst);
    CTX_SYNC_BLOCKED.store(
        loaded.load_error.is_some() || loaded.field_errors.is_some(),
        Ordering::SeqCst,
    );
}

/// Locks a runtime mutex, recovering from poisoning. A panic caught by the
/// window-proc guard may have poisoned the lock mid-hold; published state is
/// only ever swapped in from prepared clones, so the last consistent value
/// stays usable. Without recovery every later access would panic again and
/// degrade the process into a zombie that only logs.
pub(crate) fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Extracts a human-readable message from a caught panic payload.
pub(crate) fn panic_message(payload: Box<dyn std::any::Any + Send>) -> String {
    payload
        .downcast_ref::<&str>()
        .map(|value| (*value).to_string())
        .or_else(|| payload.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "opaque panic payload".into())
}

/// Runs a background-thread body, logging instead of letting the panic kill
/// the thread silently under unwind builds. Under `panic = "abort"` release
/// builds, the panic hook writes `panic.txt` before the process terminates.
#[cfg(panic = "unwind")]
pub(crate) fn catch_and_log(name: &str, body: impl FnOnce()) -> bool {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(body)) {
        Ok(()) => false,
        Err(payload) => {
            log_line(&format!("{name} thread panic: {}", panic_message(payload)));
            true
        }
    }
}

#[cfg(not(panic = "unwind"))]
#[inline]
pub(crate) fn catch_and_log(_name: &str, body: impl FnOnce()) -> bool {
    body();
    false
}

pub(crate) fn cfg_map<T>(f: impl FnOnce(&config::Config) -> T) -> T {
    let guard = lock(&CONFIG);
    #[cfg(feature = "devtools")]
    if crate::devtools::ENABLED.load(Ordering::SeqCst) {
        let mut runtime = guard.as_ref().expect("config initialized").clone();
        drop(guard);
        crate::devtools::apply_idle_test(&mut runtime);
        crate::devtools::apply_config_overrides(&mut runtime);
        return f(&runtime);
    }
    f(guard.as_ref().expect("config initialized"))
}

#[cfg(test)]
pub(crate) fn cfg_edit<T>(f: impl FnOnce(&mut config::Config) -> T) -> T {
    let mut guard = lock(&CONFIG);
    f(guard.as_mut().expect("config initialized"))
}

pub(crate) fn log_line(msg: &str) {
    use std::io::Write;
    // The recovering lock keeps the panic path logging: the window-proc
    // guard may log right after another thread poisoned LOG_FILE mid-write.
    let mut guard = lock(&LOG_FILE);
    if guard
        .as_ref()
        .and_then(|file| file.metadata().ok())
        .is_some_and(|meta| meta.len() >= 5 * 1024 * 1024)
    {
        guard.take();
        if let Some(log_path) = log_file_path() {
            // Rotation renames the live file; when another program holds it
            // (AV scan, a viewer) the rename fails — keep appending to the
            // original instead of silently dropping the session's logs.
            *guard = open_log(&log_path)
                .or_else(|_| {
                    std::fs::OpenOptions::new()
                        .create(true)
                        .append(true)
                        .open(&log_path)
                })
                .ok();
        }
    }
    if let Some(file) = guard.as_mut() {
        let _ = writeln!(
            file,
            "[{}] [{}] {msg}",
            local_timestamp(),
            crate::APP_VERSION
        );
        let _ = file.flush();
    }
}

/// Wall-clock local time for log lines; far easier to correlate with user
/// reports than raw Unix seconds.
fn local_timestamp() -> String {
    let now = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
        now.wYear, now.wMonth, now.wDay, now.wHour, now.wMinute, now.wSecond
    )
}

/// Log file lives beside `config.toml` as `app.log`.
fn log_file_path() -> Option<PathBuf> {
    let config = lock(&CONFIG_PATH).as_ref()?.clone();
    Some(
        config
            .parent()
            .unwrap_or_else(|| std::path::Path::new("."))
            .join("app.log"),
    )
}

pub(crate) fn init_log() {
    use std::io::Write;
    let Some(path) = log_file_path() else {
        return;
    };
    let mut current = lock(&LOG_FILE);
    if current.is_some() {
        return;
    }
    if let Ok(mut file) = open_log(&path) {
        let _ = writeln!(file, "---- session {} ----", std::process::id());
        *current = Some(file);
    }
}

pub(crate) fn open_log(path: &std::path::Path) -> std::io::Result<std::fs::File> {
    if std::fs::metadata(path).is_ok_and(|meta| meta.len() >= 5 * 1024 * 1024) {
        std::fs::rename(path, path.with_extension("log.1"))?;
    }
    std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
}

pub(crate) fn sync_logging() {
    if cfg_map(|c| c.logging_enabled) {
        init_log();
    } else {
        lock(&LOG_FILE).take();
    }
}

/// The most recent reason an external reload was rejected, so save-time
/// conflict messages can name the underlying cause. Cleared on the next
/// successful reload.
pub(crate) static LAST_RELOAD_ERROR: Mutex<Option<String>> = Mutex::new(None);

pub(crate) fn commit_config(
    edit: impl FnOnce(&mut config::Config, &mut candykit_core::schema::AppConfig) -> Result<(), String>,
) -> Result<(), String> {
    let writer = lock(&CONFIG_WRITER);
    if CONFIG_LOAD_FAILED.load(Ordering::SeqCst) {
        return Err(crate::t_pub("warning_config_recovery"));
    }
    let path = lock(&CONFIG_PATH)
        .clone()
        .ok_or_else(|| crate::t_pub("config_unavailable"))?;
    let source = match std::fs::read_to_string(&path) {
        Ok(text) => Some(text),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => None,
        Err(err) => return Err(err.to_string()),
    };
    if source.is_some() && source != *lock(&CONFIG_SOURCE) {
        let mut message = crate::t_pub("settings_save_conflict");
        if let Some(reason) = lock(&LAST_RELOAD_ERROR).clone() {
            message.push('\n');
            message.push_str(&reason);
        }
        return Err(message);
    }
    let mut candidate = lock(&CONFIG)
        .clone()
        .ok_or_else(|| crate::t_pub("config_unavailable"))?;
    let mut app_cfg = lock(&CONFIG_APP)
        .clone()
        .ok_or_else(|| crate::t_pub("config_unavailable"))?;
    let nosleep_was_on = candidate.nosleep_enabled;
    edit(&mut candidate, &mut app_cfg)?;
    app_cfg.apply_flat(&candidate);
    let app_cfg = app_cfg.sanitized();
    let candidate = app_cfg.to_flat();
    let stay_awake_turned_off = nosleep_was_on && !candidate.nosleep_enabled;
    let written = config::save_app(&path, &app_cfg)
        .map_err(|e| crate::t_args("msg_config_save_failed", &[&e]))?;
    *lock(&CONFIG_SOURCE) = Some(written);
    *lock(&CONFIG) = Some(candidate);
    *lock(&CONFIG_APP) = Some(app_cfg.clone());
    crate::app::AppRuntime::global().set_config(app_cfg);
    CTX_SYNC_BLOCKED.store(false, Ordering::SeqCst);
    crate::automation::reload_rules();
    crate::ctx::exec::reload_rules();
    drop(writer);
    if stay_awake_turned_off {
        crate::sync_timed_with_manual();
    }
    crate::theme::engine::wake();
    sync_logging();
    log_line("configuration saved");
    Ok(())
}

pub(crate) fn has_reload_error() -> bool {
    lock(&LAST_RELOAD_ERROR).is_some()
}

pub(crate) fn edit_config(edit: impl FnOnce(&mut config::Config)) -> Result<(), String> {
    commit_config(|config, _| {
        edit(config);
        Ok(())
    })
}

/// Resets global preferences in `config.toml` back to `Config::default()`,
/// preserving `[[automation_rules]]`, `[[ctx_rules]]`, comments, appearance
/// restore snapshots, and the Win11 classic-menu intent flag. Also works as a
/// one-click recovery path when `CONFIG_LOAD_FAILED` is active (backing up the
/// broken file to `.bak` and rebuilding from the embedded template).
pub(crate) fn reset_settings() -> Result<(), String> {
    let writer = lock(&CONFIG_WRITER);
    let path = lock(&CONFIG_PATH)
        .clone()
        .ok_or_else(|| crate::t_pub("config_unavailable"))?;
    let load_failed = CONFIG_LOAD_FAILED.load(Ordering::SeqCst);
    if !load_failed {
        let source = match std::fs::read_to_string(&path) {
            Ok(text) => Some(text),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => None,
            Err(err) => return Err(err.to_string()),
        };
        if source.is_some() && source != *lock(&CONFIG_SOURCE) {
            let mut message = crate::t_pub("settings_save_conflict");
            if let Some(reason) = lock(&LAST_RELOAD_ERROR).clone() {
                message.push('\n');
                message.push_str(&reason);
            }
            return Err(message);
        }
    }

    let mut next_app = candykit_core::schema::AppConfig::default();
    if !load_failed && let Some(current) = lock(&CONFIG_APP).as_ref() {
        next_app.automation.rules = current.automation.rules.clone();
        next_app.ctx.rules = current.ctx.rules.clone();
        next_app.extensions = current.extensions.clone();
        next_app.theme.restore_wallpaper = current.theme.restore_wallpaper.clone();
        next_app.theme.restore_cursor = current.theme.restore_cursor.clone();
        next_app.ctx.win11_classic = current.ctx.win11_classic;
    }
    let defaults = next_app.to_flat();
    let written = config::save_app(&path, &next_app)
        .map_err(|e| crate::t_args("msg_config_save_failed", &[&e]))?;
    *lock(&CONFIG_SOURCE) = Some(written);
    *lock(&CONFIG) = Some(defaults);
    *lock(&CONFIG_APP) = Some(next_app.clone());
    crate::app::AppRuntime::global().set_config(next_app);
    *lock(&LAST_RELOAD_ERROR) = None;
    CONFIG_LOAD_FAILED.store(false, Ordering::SeqCst);
    CTX_SYNC_BLOCKED.store(false, Ordering::SeqCst);
    crate::automation::reload_rules();
    crate::ctx::exec::reload_rules();
    drop(writer);
    crate::clear_timed_nosleep();
    crate::theme::engine::wake();
    sync_logging();
    log_line("settings reset to defaults");
    Ok(())
}

pub(crate) fn save_automation_rules(
    base: &[candykit_core::automation::Rule],
    rules: &[candykit_core::automation::Rule],
) -> Result<(), String> {
    commit_config(|_, app_cfg| {
        let (existing_norm, existing_issues) =
            candykit_core::automation::prepare_rules(&app_cfg.automation.rules);
        let existing_runtime =
            candykit_core::automation::runtime_rules(existing_norm, &existing_issues);
        if existing_runtime != base {
            return Err(crate::t_pub("automation_changed_external"));
        }
        let (normalized, issues) = candykit_core::automation::prepare_rules(rules);
        if let Some(first) = issues.first() {
            return Err(crate::t_args("automation_save_failed", &[&first.message]));
        }
        app_cfg.automation.rules = normalized;
        Ok(())
    })
}

pub(crate) enum SaveCtxError {
    /// Config commit was rejected or failed — nothing was written to disk.
    Config(String),
    /// Config was written, but syncing the Windows registry verbs failed.
    RegistrySync(String),
}

impl SaveCtxError {
    pub(crate) fn message(&self) -> &str {
        match self {
            Self::Config(msg) | Self::RegistrySync(msg) => msg,
        }
    }

    pub(crate) fn saved(&self) -> bool {
        matches!(self, Self::RegistrySync(_))
    }
}

/// Saves the context-menu rule list and resyncs the registry verbs; rule
/// publication itself happens inside commit_config like automation's.
pub(crate) fn save_ctx_rules(
    base: &[candykit_core::ctx_menu::CtxRule],
    rules: &[candykit_core::ctx_menu::CtxRule],
) -> Result<(), SaveCtxError> {
    commit_config(|_, app_cfg| {
        let (existing_norm, _) = candykit_core::ctx_menu::prepare_rules(app_cfg.ctx.rules.clone());
        if existing_norm != base {
            return Err(crate::t_pub("ctx_changed_external"));
        }
        let (normalized, issues) = candykit_core::ctx_menu::prepare_rules(rules.to_vec());
        if let Some(first) = issues.first() {
            return Err(crate::t_args("ctx_save_failed", &[&first.message]));
        }
        app_cfg.ctx.rules = normalized;
        Ok(())
    })
    .map_err(SaveCtxError::Config)?;
    crate::ctx::menu::sync("rules");
    // The config is saved; verify the registry actually caught up. A
    // silent drift here would leave the UI claiming success while the
    // menu still runs the previous rules. Skipped while the menu is
    // disabled — then nothing needs to be registered.
    if crate::cfg_map(|c| c.ctx_menu_enabled) && !crate::ctx::menu::registration_healthy() {
        return Err(SaveCtxError::RegistrySync(crate::t_pub(
            "ctx_save_sync_failed",
        )));
    }
    Ok(())
}

/// Validate and publish an external edit under the same writer boundary as saves.
pub(crate) fn reload_config() -> Result<(config::Config, bool), String> {
    let writer = lock(&CONFIG_WRITER);
    let config_path = lock(&CONFIG_PATH)
        .clone()
        .ok_or("configuration path unavailable")?;
    let loaded = config::load(&config_path);
    if loaded.created_from_template {
        return Err(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            "configuration file is missing",
        )
        .to_string());
    }
    if let Some(err) = loaded.load_error.as_ref().or(loaded.field_errors.as_ref()) {
        log_line(&format!(
            "config reload rejected; retaining last valid configuration: {err}"
        ));
        *lock(&LAST_RELOAD_ERROR) = Some(err.clone());
        return Err(err.clone());
    }
    let nosleep_was_on = lock(&CONFIG).as_ref().is_some_and(|c| c.nosleep_enabled);
    *lock(&CONFIG) = Some(loaded.config.clone());
    *lock(&CONFIG_APP) = Some(loaded.app.clone());
    crate::app::AppRuntime::global().set_config(loaded.app);
    *lock(&CONFIG_SOURCE) = loaded.source_text;
    *lock(&LAST_RELOAD_ERROR) = None;
    CONFIG_LOAD_FAILED.store(false, Ordering::SeqCst);
    CTX_SYNC_BLOCKED.store(false, Ordering::SeqCst);
    crate::automation::reload_rules();
    crate::ctx::exec::reload_rules();
    drop(writer);
    let turned_off = nosleep_was_on && !loaded.config.nosleep_enabled;
    Ok((loaded.config, turned_off))
}
