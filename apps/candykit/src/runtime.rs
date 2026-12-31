//! Runtime state layer: single source of truth `AppConfig`, serialized write
//! transaction, hot reload, and log file.

use candykit_core::i18n::MsgKey;
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use candykit_core::schema::{self, AppConfig};

mod config_state {
    use super::*;
    pub(crate) static CONFIG_APP: Mutex<Option<AppConfig>> = Mutex::new(None);
    pub(crate) static CONFIG_SNAPSHOT: Mutex<Option<std::sync::Arc<AppConfig>>> = Mutex::new(None);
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

fn publish_config_app(app: AppConfig) {
    *lock(&CONFIG_SNAPSHOT) = Some(std::sync::Arc::new(app.clone()));
    *lock(&CONFIG_APP) = Some(app);
}

/// Serializes consumers that must not run across a configuration publication.
/// Do not hold this guard while calling edit_config/commit_config.
pub(crate) fn config_writer() -> std::sync::MutexGuard<'static, ()> {
    lock(&CONFIG_WRITER)
}

pub(crate) fn config_app() -> Option<AppConfig> {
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

pub(crate) fn initialize_config(
    path: PathBuf,
    app: AppConfig,
    source_text: Option<String>,
    load_failed: bool,
) {
    let _writer = config_writer();
    *lock(&CONFIG_PATH) = Some(path);
    publish_config_app(app);
    *lock(&CONFIG_SOURCE) = source_text;
    CONFIG_LOAD_FAILED.store(load_failed, Ordering::SeqCst);
    CTX_SYNC_BLOCKED.store(load_failed, Ordering::SeqCst);
}

/// Locks a runtime mutex, recovering from poisoning.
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

/// Returns an O(1) reference-counted snapshot of the active `AppConfig`,
/// avoiding per-frame deep clones on UI render paths and keystroke hooks.
pub(crate) fn cfg_snapshot() -> std::sync::Arc<AppConfig> {
    #[cfg(feature = "devtools")]
    if crate::devtools::ENABLED.load(Ordering::SeqCst) {
        let mut runtime = lock(&CONFIG_APP)
            .as_ref()
            .expect("config initialized")
            .clone();
        crate::devtools::apply_idle_test(&mut runtime);
        crate::devtools::apply_config_overrides(&mut runtime);
        return std::sync::Arc::new(runtime);
    }
    if let Some(arc) = lock(&CONFIG_SNAPSHOT).as_ref() {
        return std::sync::Arc::clone(arc);
    }
    let cloned = lock(&CONFIG_APP)
        .as_ref()
        .expect("config initialized")
        .clone();
    let arc = std::sync::Arc::new(cloned);
    *lock(&CONFIG_SNAPSHOT) = Some(std::sync::Arc::clone(&arc));
    arc
}

pub(crate) fn cfg_map<T>(f: impl FnOnce(&AppConfig) -> T) -> T {
    let guard = lock(&CONFIG_APP);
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
pub(crate) fn cfg_edit<T>(f: impl FnOnce(&mut AppConfig) -> T) -> T {
    let mut guard = lock(&CONFIG_APP);
    let out = f(guard.as_mut().expect("config initialized"));
    if let Some(app) = guard.as_ref() {
        *lock(&CONFIG_SNAPSHOT) = Some(std::sync::Arc::new(app.clone()));
    }
    out
}

pub(crate) fn log_line(msg: &str) {
    use std::io::Write;
    let mut guard = lock(&LOG_FILE);
    if guard
        .as_ref()
        .and_then(|file| file.metadata().ok())
        .is_some_and(|meta| meta.len() >= 5 * 1024 * 1024)
    {
        guard.take();
        if let Some(log_path) = log_file_path() {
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

fn local_timestamp() -> String {
    let now = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
        now.wYear, now.wMonth, now.wDay, now.wHour, now.wMinute, now.wSecond
    )
}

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
        let _ = writeln!(
            file,
            "[{}] [{}] --- session start ---",
            local_timestamp(),
            crate::APP_VERSION
        );
        let _ = file.flush();
        *current = Some(file);
    }
}

fn open_log(path: &std::path::Path) -> std::io::Result<std::fs::File> {
    if std::fs::metadata(path).is_ok_and(|meta| meta.len() >= 5 * 1024 * 1024) {
        std::fs::rename(path, path.with_extension("log.1"))?;
    }
    std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
}

pub(crate) fn sync_logging() {
    if cfg_map(|c| c.app.logging) {
        init_log();
    } else {
        lock(&LOG_FILE).take();
    }
}

pub(crate) static LAST_RELOAD_ERROR: Mutex<Option<String>> = Mutex::new(None);

pub(crate) fn commit_config(
    edit: impl FnOnce(&mut AppConfig) -> Result<(), String>,
) -> Result<(), String> {
    let writer = lock(&CONFIG_WRITER);
    if CONFIG_LOAD_FAILED.load(Ordering::SeqCst) {
        return Err(crate::t_pub(MsgKey::WarningConfigRecovery));
    }
    let path = lock(&CONFIG_PATH)
        .clone()
        .ok_or_else(|| crate::t_pub(MsgKey::ConfigUnavailable))?;
    let source = match std::fs::read_to_string(&path) {
        Ok(text) => Some(text),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => None,
        Err(err) => return Err(err.to_string()),
    };
    if source.is_some() && source != *lock(&CONFIG_SOURCE) {
        let mut message = crate::t_pub(MsgKey::SettingsSaveConflict);
        if let Some(reason) = lock(&LAST_RELOAD_ERROR).clone() {
            message.push('\n');
            message.push_str(&reason);
        }
        return Err(message);
    }
    let mut app_cfg = lock(&CONFIG_APP)
        .clone()
        .ok_or_else(|| crate::t_pub(MsgKey::ConfigUnavailable))?;
    let nosleep_was_on = app_cfg.power.stay_awake;
    edit(&mut app_cfg)?;
    let app_cfg = app_cfg.sanitized();
    let stay_awake_turned_off = nosleep_was_on && !app_cfg.power.stay_awake;
    let written = schema::save_config(&path, &app_cfg)
        .map_err(|e| crate::t_args(MsgKey::MsgConfigSaveFailed, &[&e.to_string()]))?;
    *lock(&CONFIG_SOURCE) = Some(written);
    publish_config_app(app_cfg);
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

pub(crate) fn edit_config(edit: impl FnOnce(&mut AppConfig)) -> Result<(), String> {
    commit_config(|app_cfg| {
        edit(app_cfg);
        Ok(())
    })
}

pub(crate) fn reset_settings() -> Result<(), String> {
    let writer = lock(&CONFIG_WRITER);
    let path = lock(&CONFIG_PATH)
        .clone()
        .ok_or_else(|| crate::t_pub(MsgKey::ConfigUnavailable))?;
    let load_failed = CONFIG_LOAD_FAILED.load(Ordering::SeqCst);
    if !load_failed {
        let source = match std::fs::read_to_string(&path) {
            Ok(text) => Some(text),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => None,
            Err(err) => return Err(err.to_string()),
        };
        if source.is_some() && source != *lock(&CONFIG_SOURCE) {
            let mut message = crate::t_pub(MsgKey::SettingsSaveConflict);
            if let Some(reason) = lock(&LAST_RELOAD_ERROR).clone() {
                message.push('\n');
                message.push_str(&reason);
            }
            return Err(message);
        }
    }

    let mut next_app = AppConfig::default();
    if !load_failed && let Some(current) = lock(&CONFIG_APP).as_ref() {
        next_app.automation.rules = current.automation.rules.clone();
        next_app.ctx.rules = current.ctx.rules.clone();
        next_app.extensions = current.extensions.clone();
        next_app.theme.restore_wallpaper = current.theme.restore_wallpaper.clone();
        next_app.theme.restore_cursor = current.theme.restore_cursor.clone();
        next_app.ctx.win11_classic = current.ctx.win11_classic;
    }
    let written = schema::save_config(&path, &next_app)
        .map_err(|e| crate::t_args(MsgKey::MsgConfigSaveFailed, &[&e.to_string()]))?;
    *lock(&CONFIG_SOURCE) = Some(written);
    publish_config_app(next_app);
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
    commit_config(|app_cfg| {
        let (existing_norm, existing_issues) =
            candykit_core::automation::prepare_rules(&app_cfg.automation.rules);
        let existing_runtime =
            candykit_core::automation::runtime_rules(existing_norm, &existing_issues);
        if existing_runtime != base {
            return Err(crate::t_pub(MsgKey::AutomationChangedExternal));
        }
        let (normalized, issues) = candykit_core::automation::prepare_rules(rules);
        if let Some(first) = issues.first() {
            return Err(crate::t_args(
                MsgKey::AutomationSaveFailed,
                &[&first.message],
            ));
        }
        app_cfg.automation.rules = normalized;
        Ok(())
    })
}

pub(crate) enum SaveCtxError {
    Config(String),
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

pub(crate) fn save_ctx_rules(
    base: &[candykit_core::ctx_menu::CtxRule],
    rules: &[candykit_core::ctx_menu::CtxRule],
) -> Result<(), SaveCtxError> {
    commit_config(|app_cfg| {
        let (existing_norm, _) = candykit_core::ctx_menu::prepare_rules(app_cfg.ctx.rules.clone());
        if existing_norm != base {
            return Err(crate::t_pub(MsgKey::CtxChangedExternal));
        }
        let (normalized, issues) = candykit_core::ctx_menu::prepare_rules(rules.to_vec());
        if let Some(first) = issues.first() {
            return Err(crate::t_args(MsgKey::CtxSaveFailed, &[&first.message]));
        }
        app_cfg.ctx.rules = normalized;
        Ok(())
    })
    .map_err(SaveCtxError::Config)?;
    crate::ctx::menu::sync("rules");
    if crate::cfg_map(|c| c.ctx.enabled) && !crate::ctx::menu::registration_healthy() {
        return Err(SaveCtxError::RegistrySync(crate::t_pub(
            MsgKey::CtxSaveSyncFailed,
        )));
    }
    Ok(())
}

pub(crate) fn reload_config() -> Result<(AppConfig, bool), String> {
    let writer = lock(&CONFIG_WRITER);
    let config_path = lock(&CONFIG_PATH)
        .clone()
        .ok_or("configuration path unavailable")?;
    let loaded = match schema::load_config(&config_path) {
        Ok(loaded) => loaded,
        Err(err) => {
            let msg = err.to_string();
            log_line(&format!(
                "config reload rejected; retaining last valid configuration: {msg}"
            ));
            *lock(&LAST_RELOAD_ERROR) = Some(msg.clone());
            return Err(msg);
        }
    };
    if loaded.created_default {
        return Err(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            "configuration file is missing",
        )
        .to_string());
    }
    let nosleep_was_on = lock(&CONFIG_APP)
        .as_ref()
        .is_some_and(|c| c.power.stay_awake);
    publish_config_app(loaded.config.clone());
    *lock(&CONFIG_SOURCE) = loaded.source_text;
    *lock(&LAST_RELOAD_ERROR) = None;
    CONFIG_LOAD_FAILED.store(false, Ordering::SeqCst);
    CTX_SYNC_BLOCKED.store(false, Ordering::SeqCst);
    crate::automation::reload_rules();
    crate::ctx::exec::reload_rules();
    drop(writer);
    let turned_off = nosleep_was_on && !loaded.config.power.stay_awake;
    Ok((loaded.config, turned_off))
}
