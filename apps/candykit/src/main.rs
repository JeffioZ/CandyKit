//! CandyKit v4 — lightweight native Windows power, day/night theme, automation,
//! context-menu, startup, screen HUD, and GitHub project-update utility.
//!
//! Hybrid architecture:
//! - Unique fixed-size main window (`860 × 540`, pin state remembered in `state.json`)
//!   and custom opaque rounded tray menu (`ui/tray_menu.rs`) rendered with
//!   `cpui` (CPU software rendering, system fonts, zero WebView).
//! - Lightweight Win32 system layer hosted on the main message-pumping thread:
//!   `Shell_NotifyIconW` system tray icon (`tray.rs`), `UpdateLayeredWindow`
//!   layered HUDs (`popups/`, 50ms `GetKeyState` polling), and
//!   non-activating action/idle countdown warning cards (`ui/countdown.rs`).

#![windows_subsystem = "windows"]

use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{
    AtomicBool, AtomicI32, AtomicI64, AtomicIsize, AtomicU8, AtomicU32, AtomicU64, AtomicUsize,
    Ordering,
};
use std::time::Duration;

use candykit_core::i18n;
use candykit_core::i18n::MsgKey;
use candykit_core::schema;
use candykit_platform::{display, dpi, gpu_activity, net, reg, single_instance};
use runtime::*;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Globalization::GetUserDefaultUILanguage;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Power::{
    ES_CONTINUOUS, ES_DISPLAY_REQUIRED, ES_SYSTEM_REQUIRED, EXECUTION_STATE, GetSystemPowerStatus,
    SYSTEM_POWER_STATUS, SetSuspendState, SetThreadExecutionState,
};
use windows::Win32::System::Shutdown::{
    EWX_FORCEIFHUNG, EWX_LOGOFF, EWX_POWEROFF, EWX_REBOOT, ExitWindowsEx, LockWorkStation,
};
use windows::Win32::System::StationsAndDesktops::{
    BSF_POSTMESSAGE, BSM_APPLICATIONS, BroadcastSystemMessageW,
};
use windows::Win32::System::SystemInformation::GetTickCount;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, IDC_ARROW, KillTimer, LoadCursorW, LoadIconW, PostMessageW,
    RegisterClassW, RegisterWindowMessageW, SC_MONITORPOWER, SMTO_ABORTIFHUNG, SendMessageTimeoutW,
    SetTimer, WINDOW_EX_STYLE, WINDOW_STYLE, WM_DISPLAYCHANGE, WM_DPICHANGED, WM_HOTKEY, WM_INPUT,
    WM_POWERBROADCAST, WM_SETTINGCHANGE, WM_SYSCOLORCHANGE, WM_SYSCOMMAND, WM_THEMECHANGED,
    WM_TIMECHANGE, WM_TIMER, WM_WTSSESSION_CHANGE, WNDCLASSW, WS_OVERLAPPED,
};
use windows::core::{PCWSTR, w};

mod agent_usage;
mod app;
mod appearance;
mod automation;
mod background_io;
mod ctx;
#[cfg(feature = "devtools")]
mod devtools;
mod display_recovery;
mod find_mouse;
mod github;
mod host_window;
mod hosts;
mod idle_monitor;
mod monitor;
mod power_ctrl;
use host_window::*;
use power_ctrl::*;
mod ipc;
mod iplocate;
mod key_hud;
mod messages;
mod paths;
mod popups;
mod runtime;
mod selfupdate;
mod startup;
mod system;
mod theme;
mod tray;
mod ui;
mod warning;

use messages::{
    WM_ACTION_SHOW, WM_EXTERNAL_RELOAD, WM_IDLE_CANCEL, WM_IDLE_WARN, WM_IPC_REQUEST,
    WM_LOCK_NOTIFY, WM_REFRESH_THEME, WM_REFRESH_UI,
};

const APP_VERSION: &str = match option_env!("CANDYKIT_VERSION") {
    Some(v) => v,
    None => env!("CARGO_PKG_VERSION"),
};

#[cfg(not(target_arch = "x86_64"))]
compile_error!("CandyKit only supports x86_64 Windows.");

const APP_ARCH: &str = "x64";

pub(crate) fn build_suffix() -> &'static str {
    static SUFFIX: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    match option_env!("CANDYKIT_BUILD") {
        Some(build) if !build.is_empty() => SUFFIX.get_or_init(|| format!(".{build}")),
        _ => "",
    }
}

pub(crate) fn version_with_arch() -> String {
    format!("{APP_VERSION}{} ({APP_ARCH})", build_suffix())
}

static THEME_REFRESH: theme::refresh::Requests = theme::refresh::Requests::new();

pub(crate) fn request_theme_repair_refresh() {
    enqueue_theme_refresh(true);
}

pub(crate) fn request_update_refresh() {
    unsafe {
        let _ = PostMessageW(Some(hwnd(&HIDDEN)), WM_REFRESH_UI, WPARAM(0), LPARAM(0));
    }
}

pub(crate) fn request_theme_refresh() {
    enqueue_theme_refresh(false);
}

fn enqueue_theme_refresh(force: bool) {
    if hwnd(&HIDDEN).is_invalid() {
        return;
    }
    if THEME_REFRESH.request(force) {
        post_theme_refresh();
    }
}

fn post_theme_refresh() {
    if unsafe { PostMessageW(Some(hwnd(&HIDDEN)), WM_REFRESH_THEME, WPARAM(0), LPARAM(0)) }.is_err()
    {
        THEME_REFRESH.post_failed();
    }
}

const STATUS_TIMER: usize = 1;
const POWER_STATUS_TIMER: usize = 3;
const LOCK_POLL_TIMER: usize = 4;
static LOCK_POLL_ACTIVE: AtomicBool = AtomicBool::new(false);
const NOSLEEP_TIMED_TIMER: usize = 5;
pub(crate) const IDLE_WARN_TIMER: usize = 6;
pub(crate) const ACTION_WARN_TIMER: usize = 7;
const TRAY_DPI_TIMER: usize = 8;
static TRAY_DPI_RETRIES: AtomicU8 = AtomicU8::new(0);

#[cfg(debug_assertions)]
const SHOW_PANEL_MSG_NAME: &str = "CandyKitShowPanelDebug";
#[cfg(not(debug_assertions))]
const SHOW_PANEL_MSG_NAME: &str = "CandyKitShowPanel";

static I18N_LANG: AtomicUsize = AtomicUsize::new(0);
static REGISTERED_SHOW_PANEL: AtomicU32 = AtomicU32::new(0);

static HIDDEN: AtomicIsize = AtomicIsize::new(0);

static IDLE_MS: AtomicI64 = AtomicI64::new(0);
static IDLE_CLOCK: std::sync::LazyLock<Mutex<idle_monitor::Clock>> =
    std::sync::LazyLock::new(|| Mutex::new(idle_monitor::Clock::default()));
static ON_AC: AtomicBool = AtomicBool::new(true);
static HAS_BATTERY: AtomicBool = AtomicBool::new(false);
static BATTERY_PERCENT: AtomicI32 = AtomicI32::new(100);
static BATTERY_BLOCKED: AtomicBool = AtomicBool::new(false);
static NOSLEEP_EXECUTION_ON: AtomicBool = AtomicBool::new(false);
static EXITING: AtomicBool = AtomicBool::new(false);
static SESSION_LOCKED: AtomicBool = AtomicBool::new(false);

/// Which preset chip armed timed Stay Awake (minutes: 0 = none / CLI).
static TIMED_ARMED_MINS: AtomicU64 = AtomicU64::new(0);
/// Which preset chip armed theme snooze (1 = 30m, 2 = 1h, 3 = morning, 0 = none).
static SNOOZE_ARMED_KIND: AtomicU8 = AtomicU8::new(0);

struct TimedNosleep {
    until: std::time::Instant,
    total_secs: u64,
    keep_screen: bool,
}
static NOSLEEP_TIMED: Mutex<Option<TimedNosleep>> = Mutex::new(None);
pub(crate) const NOSLEEP_TIMED_MAX_SECS: u64 = 24 * 60 * 60;

pub(crate) fn current_lang() -> i18n::Lang {
    let lang = I18N_LANG.load(Ordering::Relaxed);
    if lang != 0 {
        return i18n::Lang::from_code(lang);
    }
    cfg_map(|c| match c.app.language.as_str() {
        "auto" => i18n::Lang::from_str_lossy(auto_language()),
        other => i18n::Lang::from_str_lossy(other),
    })
}

pub(crate) fn t_str(key: i18n::MsgKey) -> &'static str {
    let lang = I18N_LANG.load(Ordering::Relaxed);
    i18n::get(i18n::Lang::from_code(lang), key)
}

fn t(key: i18n::MsgKey) -> String {
    t_str(key).to_string()
}

pub(crate) fn auto_language() -> &'static str {
    let native = unsafe { GetUserDefaultUILanguage() };
    // Traditional Chinese: Taiwan (0x0404), Hong Kong (0x0C04), Macau (0x1404).
    if matches!(native, 0x0404 | 0x0C04 | 0x1404) {
        return "zh-TW";
    }
    match native & 0x03FF {
        0x04 => "zh-CN", // Simplified Chinese (PRC, Singapore, etc.)
        0x11 => "ja",    // Japanese
        0x12 => "ko",    // Korean
        _ => "en",
    }
}

pub(crate) fn apply_language(lang: &str) {
    let resolved = match lang {
        "auto" | "" => i18n::Lang::from_str_lossy(auto_language()),
        other => i18n::Lang::from_str_lossy(other),
    };
    I18N_LANG.store(resolved.as_code(), Ordering::Relaxed);
}

pub(crate) fn hwnd(slot: &AtomicIsize) -> HWND {
    HWND(slot.load(Ordering::SeqCst) as *mut core::ffi::c_void)
}

/// Posts a Win32 message to the hidden message window, silently no-oping when
/// `HIDDEN` is null/invalid so `PostMessageW(NULL, ...)` never posts to the
/// calling background thread's queue.
pub(crate) fn post_hidden(msg: u32, wparam: WPARAM, lparam: LPARAM) {
    let target = hwnd(&HIDDEN);
    if !target.is_invalid() {
        let _ = unsafe { PostMessageW(Some(target), msg, wparam, lparam) };
    }
}

pub(crate) use candykit_platform::wide;

fn parse_startup_args(raw_args: &[std::ffi::OsString]) -> (bool, u64, Vec<String>) {
    let mut start_minimized = false;
    let mut startup_delay = 0u64;
    let mut cli_args: Vec<String> = Vec::new();
    for arg in raw_args {
        let Ok(text) = arg.clone().into_string() else {
            continue;
        };
        if !cli_args.is_empty() {
            cli_args.push(text);
        } else if text == "--minimized" {
            start_minimized = true;
        } else if let Some(v) = text.strip_prefix("--delay=") {
            startup_delay = v.parse().unwrap_or(0).clamp(0, 60);
        } else if text == "--version" || text == "--help" || !text.starts_with("--") {
            cli_args.push(text);
        }
    }
    (start_minimized, startup_delay, cli_args)
}

fn main() {
    std::panic::set_hook(Box::new(|info| {
        let mut targets = Vec::new();
        if let Some(dir) = crate::paths::panic_file_dir() {
            let _ = std::fs::create_dir_all(&dir);
            targets.push(dir.join("panic.txt"));
        }
        if let Some(exe_dir) = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|d| d.to_path_buf()))
        {
            targets.push(exe_dir.join("CandyKit-panic.txt"));
        }
        if targets.is_empty() {
            targets.push(PathBuf::from("CandyKit-panic.txt"));
        }
        for path in targets {
            if let Ok(mut f) = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(path)
            {
                use std::io::Write;
                let _ = writeln!(f, "{info:?}");
                let _ = f.flush();
                break;
            }
        }
    }));

    // COM selection host arm
    if std::env::args_os()
        .nth(1)
        .is_some_and(|arg| arg == "ctx-selection")
    {
        std::process::exit(ctx::menu::run());
    }

    let raw_args: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
    if raw_args.first().is_some_and(|arg| arg == "--ctx-elevated") {
        std::process::exit(ctx::manager::run_elevated_ops(&raw_args[1..]));
    }
    if raw_args
        .first()
        .is_some_and(|arg| arg == "--hosts-elevated")
    {
        std::process::exit(hosts::elevation::run_elevated_ops(&raw_args[1..]));
    }
    if raw_args.first().is_some_and(|arg| arg == "ctx") {
        std::process::exit(ctx::exec::run_ctx(&raw_args[1..]));
    }

    let (start_minimized, startup_delay, cli_args) = parse_startup_args(&raw_args);
    if !cli_args.is_empty() {
        let language = schema::load_config(&paths::read_config_path())
            .map(|l| l.config.app.language)
            .unwrap_or_default();
        apply_language(language.as_str());
        #[cfg(feature = "devtools")]
        let _ = devtools::load();
        ipc::attach_console();
        std::process::exit(ipc::run_cli(&cli_args));
    }

    let _instance_guard = match single_instance::acquire() {
        Ok(Some(guard)) => guard,
        Ok(None) => {
            request_show_from_second_instance();
            log_line("another instance is running; requested window show and exiting");
            return;
        }
        Err(err) => {
            let language = schema::load_config(&paths::read_config_path())
                .map(|l| l.config.app.language)
                .unwrap_or_default();
            apply_language(language.as_str());
            warn_dialog("", &crate::t_args(MsgKey::ErrorSingleInstance, &[&err]));
            return;
        }
    };

    let (data_location, relocate_notes) = paths::establish();
    let _runtime = app::AppRuntime::init();
    let config_path = data_location.config_file();
    let (loaded_app, source_text, load_error, migrated_from_v3) =
        match schema::load_config(&config_path) {
            Ok(loaded) => (
                loaded.config,
                loaded.source_text,
                None,
                loaded.migrated_from_v3,
            ),
            Err(err) => (
                schema::AppConfig::default(),
                None,
                Some(err.to_string()),
                false,
            ),
        };

    #[cfg(feature = "devtools")]
    let _ = devtools::load();

    let effective_lang = loaded_app.app.language;
    runtime::initialize_config(
        config_path.clone(),
        loaded_app,
        source_text,
        load_error.is_some(),
    );
    apply_language(effective_lang.as_str());

    if cfg_map(|c| c.app.logging) {
        init_log();
    }
    for note in &relocate_notes {
        log_line(note);
    }
    log_line(&format!("data location: {}", config_path.display()));
    if migrated_from_v3 {
        log_line(
            "migrated v3 flat config.toml to v4 sectioned schema (backup saved to config.v3.bak)",
        );
    }
    log_line("CandyKit starting");

    ctx::exec::reload_rules();
    if load_error.is_none() {
        ctx::menu::sync("startup");
    }

    selfupdate::restore_ready_phase();
    #[cfg(feature = "devtools")]
    let diagnostics = devtools::ENABLED.load(Ordering::SeqCst);
    #[cfg(not(feature = "devtools"))]
    let diagnostics = false;
    if !diagnostics
        && !cfg!(debug_assertions)
        && let Err(error) = system::autostart_ensure_current()
    {
        log_line(&format!("autostart registration repair failed: {error}"));
    }
    if let Some(err) = &load_error {
        log_line(&format!("config load failed, defaults used: {err}"));
        let body = format!(
            "{}\n{}\n\n{}",
            t_pub(MsgKey::WarningConfigDefaults),
            t_pub(MsgKey::WarningConfigRecovery),
            err
        );
        warn_dialog("", &body);
    }

    if startup_delay > 0 {
        std::thread::sleep(Duration::from_secs(startup_delay));
    }

    theme::refresh_from_registry();
    #[cfg(feature = "devtools")]
    devtools::apply_theme_override();

    unsafe {
        let name = wide(SHOW_PANEL_MSG_NAME);
        REGISTERED_SHOW_PANEL.store(
            RegisterWindowMessageW(PCWSTR(name.as_ptr())),
            Ordering::SeqCst,
        );
    }

    create_system_windows();

    unsafe {
        use windows::Win32::System::Power::RegisterPowerSettingNotification;
        use windows::Win32::UI::WindowsAndMessaging::DEVICE_NOTIFY_WINDOW_HANDLE;
        let recipient = windows::Win32::Foundation::HANDLE(hwnd(&HIDDEN).0);
        for guid in [
            windows::Win32::System::SystemServices::GUID_ACDC_POWER_SOURCE,
            windows::Win32::System::SystemServices::GUID_BATTERY_PERCENTAGE_REMAINING,
        ] {
            let _ = RegisterPowerSettingNotification(recipient, &guid, DEVICE_NOTIFY_WINDOW_HANDLE);
        }
    }

    let tray_alive = tray::add(hwnd(&HIDDEN));
    if !tray_alive {
        log_line("tray creation failed; keeping main window visible");
    }
    monitor::service::warm_cache();

    if crate::cfg_map(|c| c.app.hotkeys_enabled) {
        let failed = system::register_all();
        if failed.is_empty() {
            log_line("global hotkeys registered");
        } else {
            log_line(&format!("hotkeys failed: {}", failed.join(", ")));
            let body: String = failed.iter().map(|f| format!("\u{2022} {f}\n")).collect();
            warn_dialog(&t_pub(MsgKey::MsgHotkeyConflict), &body);
        }
    }

    automation::reload_rules();
    automation::spawn(data_location.state_file());
    theme::apply_to_all();
    let theme_worker = theme::engine::spawn();
    spawn_config_watcher();
    #[cfg(feature = "devtools")]
    devtools::maybe_show_warning_preview();
    ipc::spawn_server();

    refresh_battery();
    apply_stay_awake();
    refresh_status();
    spawn_idle_thread();
    selfupdate::cleanup_on_startup();

    // Run cpui background-capable event loop on this Win32 main thread.
    ui::run(!start_minimized || !tray_alive);

    // Graceful shutdown after cpui exits
    EXITING.store(true, Ordering::SeqCst);
    automation::wake();
    display_recovery::changed();
    theme::engine::wake();
    system::unregister_all();
    key_hud::unregister_hotkey();
    tray::set_tooltip(&t(MsgKey::StatusExiting));
    unsafe {
        let _ = SetThreadExecutionState(ES_CONTINUOUS);
    }
    finish_worker_on_ui_thread(theme_worker);
    ctx::finish_classic_restart();
    tray::remove();
    log_line("CandyKit exited");
}

pub(crate) fn finish_worker_on_ui_thread(worker: std::thread::JoinHandle<()>) {
    use windows::Win32::UI::WindowsAndMessaging::{
        MSG, PM_NOREMOVE, PM_QS_SENDMESSAGE, PeekMessageW,
    };
    let mut msg = MSG::default();
    let mut next_notice = std::time::Instant::now();
    while !worker.is_finished() {
        if std::time::Instant::now() >= next_notice {
            if !tray::set_tooltip(&t(MsgKey::StatusExiting)) {
                tray::on_taskbar_created();
                tray::set_tooltip(&t(MsgKey::StatusExiting));
            }
            next_notice = std::time::Instant::now() + Duration::from_secs(1);
        }
        unsafe {
            let _ = PeekMessageW(&mut msg, None, 0, 0, PM_NOREMOVE | PM_QS_SENDMESSAGE);
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    if let Err(payload) = worker.join() {
        log_line(&format!(
            "shutdown worker panic: {}",
            runtime::panic_message(payload)
        ));
    }
}

fn request_show_from_second_instance() {
    if ipc::send("open").is_some_and(|reply| !reply.starts_with("err:")) {
        return;
    }
    unsafe {
        let name = wide(SHOW_PANEL_MSG_NAME);
        let message = RegisterWindowMessageW(PCWSTR(name.as_ptr()));
        if message != 0 {
            REGISTERED_SHOW_PANEL.store(message, Ordering::SeqCst);
            let mut info = BSM_APPLICATIONS;
            let _ = BroadcastSystemMessageW(
                BSF_POSTMESSAGE,
                Some(&mut info as *mut _),
                message,
                WPARAM(0),
                LPARAM(0),
            );
        }
    }
}

// ---- Window & Tray commands ----------------------------------------------

pub fn show_panel() {
    ui::show_main_window();
}

pub fn show_settings() {
    ui::open_page(ui::state::Page::Settings);
}

pub(crate) fn power_supply_snapshot() -> (bool, Option<i32>) {
    let on_ac = ON_AC.load(Ordering::SeqCst);
    let pct = HAS_BATTERY
        .load(Ordering::SeqCst)
        .then(|| BATTERY_PERCENT.load(Ordering::SeqCst).clamp(0, 100));
    (on_ac, pct)
}

pub fn toggle_panel() {
    ui::toggle_main_window();
}

pub fn request_app_quit() {
    ui::request_quit();
}

pub fn tray_check_update() {
    selfupdate::manual_check_prompting();
}

pub(crate) fn sync_lock_poll_timer() {
    let h = hwnd(&HIDDEN);
    if h.is_invalid() {
        return;
    }
    let enabled = cfg_map(|c| c.hud.lock_keys.enabled);
    unsafe {
        if enabled {
            if !LOCK_POLL_ACTIVE.swap(true, Ordering::SeqCst) {
                popups::reset_lock_baseline();
                let _ = SetTimer(Some(h), LOCK_POLL_TIMER, 50, None);
            }
        } else if LOCK_POLL_ACTIVE.swap(false, Ordering::SeqCst) {
            let _ = KillTimer(Some(h), LOCK_POLL_TIMER);
            popups::reset_lock_baseline();
        }
    }
}

pub fn toggle_nosleep_from_outside() {
    let was_idle = cfg_map(|c| c.idle.enabled);
    let next = !cfg_map(|c| c.power.stay_awake);
    if let Err(err) = edit_config(|c| {
        c.power.stay_awake = next;
        if next {
            c.idle.enabled = false;
        }
    }) {
        ui::push_toast(ui::state::ToastKind::Error, err);
        return;
    }
    if next {
        clear_timed_nosleep();
    }
    if next && was_idle {
        ui::push_toast(
            ui::state::ToastKind::Warning,
            t_pub(MsgKey::ToastNosleepPausedIdle),
        );
    }
    apply_stay_awake();
    refresh_status();
    ui::notify_refresh();
}

pub fn toggle_idle_from_outside() {
    let was_awake = cfg_map(|c| c.power.stay_awake) || timed_nosleep_state().is_some();
    let next = !cfg_map(|c| c.idle.enabled);
    if let Err(err) = edit_config(|c| {
        c.idle.enabled = next;
        if next {
            c.power.stay_awake = false;
        }
    }) {
        ui::push_toast(ui::state::ToastKind::Error, err);
        return;
    }
    if next {
        clear_timed_nosleep();
        if was_awake {
            ui::push_toast(
                ui::state::ToastKind::Warning,
                t_pub(MsgKey::ToastIdlePausedNosleep),
            );
        }
    }
    apply_stay_awake();
    refresh_status();
    ui::notify_refresh();
}

pub(crate) fn timed_armed_minutes() -> Option<u64> {
    let v = TIMED_ARMED_MINS.load(Ordering::SeqCst);
    (v > 0).then_some(v)
}

pub(crate) fn set_timed_nosleep_preset(mins: u64) {
    // If permanent Stay Awake is currently ON, transition cleanly into timed
    // mode so Stay Awake actually stops when the countdown expires.
    if cfg_map(|c| c.power.stay_awake) {
        let _ = edit_config(|c| c.power.stay_awake = false);
    }
    set_timed_nosleep(mins * 60, false);
    TIMED_ARMED_MINS.store(mins, Ordering::SeqCst);
}

pub(crate) fn snooze_armed_kind() -> Option<u8> {
    let v = SNOOZE_ARMED_KIND.load(Ordering::SeqCst);
    (v > 0).then_some(v)
}

pub(crate) fn set_theme_snooze_preset(kind: u8) {
    match kind {
        1 => theme::engine::snooze(30),
        2 => theme::engine::snooze(60),
        _ => theme::engine::snooze_until_morning(),
    }
    SNOOZE_ARMED_KIND.store(kind, Ordering::SeqCst);
    refresh_status();
}

pub(crate) fn clear_theme_snooze() {
    theme::engine::snooze_cancel();
    SNOOZE_ARMED_KIND.store(0, Ordering::SeqCst);
    refresh_status();
}

pub(crate) fn warn_dialog(heading: &str, body: &str) {
    let text = match (heading.is_empty(), body.is_empty()) {
        (true, _) => body.to_string(),
        (_, true) => heading.to_string(),
        _ => format!("{heading}\r\n\r\n{body}"),
    };
    let text_wide = wide(&text);
    let title_wide = wide(&t_pub(MsgKey::AppTitle));
    unsafe {
        let _ = windows::Win32::UI::WindowsAndMessaging::MessageBoxW(
            None,
            PCWSTR(text_wide.as_ptr()),
            PCWSTR(title_wide.as_ptr()),
            windows::Win32::UI::WindowsAndMessaging::MB_OK
                | windows::Win32::UI::WindowsAndMessaging::MB_ICONWARNING,
        );
    }
}

// ---- External config hot reload ------------------------------------------

fn hot_reload_config() -> Result<(), String> {
    let (config, stay_awake_turned_off) = runtime::reload_config()?;
    if stay_awake_turned_off {
        sync_timed_with_manual();
    }
    apply_language(config.app.language.as_str());
    ctx::menu::sync("reload");
    theme::engine::wake();
    sync_logging();
    system::unregister_all();
    key_hud::unregister_hotkey();
    if config.app.hotkeys_enabled {
        let failed = system::register_all();
        if !failed.is_empty() {
            log_line(&format!("hotkeys failed: {}", failed.join(", ")));
        }
    }
    refresh_battery();
    apply_stay_awake();
    refresh_status();
    theme::apply_to_all();
    ui::notify_refresh();
    log_line("config reloaded from external change");
    Ok(())
}

fn spawn_config_watcher() {
    let Some(path) = runtime::config_path() else {
        return;
    };
    std::thread::Builder::new()
        .name("config-watch".into())
        .spawn(move || {
            let mut observed = runtime::config_source();
            let mut last_stamp: Option<(u64, Option<std::time::SystemTime>)> =
                std::fs::metadata(&path)
                    .ok()
                    .map(|m| (m.len(), m.modified().ok()));
            while !EXITING.load(Ordering::SeqCst) {
                std::thread::sleep(Duration::from_secs(3));
                runtime::catch_and_log("config-watch", || {
                    let stamp = std::fs::metadata(&path)
                        .ok()
                        .map(|m| (m.len(), m.modified().ok()));
                    if stamp == last_stamp && !runtime::has_reload_error() {
                        return;
                    }
                    let Ok(text) = std::fs::read_to_string(&path) else {
                        last_stamp = stamp;
                        return;
                    };
                    if observed.as_ref() == Some(&text) {
                        last_stamp = stamp;
                        return;
                    }
                    if runtime::config_source().as_ref() != Some(&text)
                        || runtime::has_reload_error()
                    {
                        let posted = unsafe {
                            PostMessageW(
                                Some(hwnd(&HIDDEN)),
                                WM_EXTERNAL_RELOAD,
                                WPARAM(0),
                                LPARAM(0),
                            )
                        };
                        if posted.is_err() {
                            return;
                        }
                    }
                    last_stamp = stamp;
                    observed = Some(text);
                });
            }
        })
        .expect("spawn config watcher");
}

// ---- Module-facing helpers -----------------------------------------------

pub fn t_pub(key: i18n::MsgKey) -> String {
    t(key)
}

pub fn t_args(key: i18n::MsgKey, arguments: &[&str]) -> String {
    candykit_core::i18n::format(t_str(key), arguments)
}

pub(crate) const fn menu_action_key(action: &str) -> Option<i18n::MsgKey> {
    match action.as_bytes() {
        b"sleep" => Some(i18n::MsgKey::MenuActionSleep),
        b"hibernate" => Some(i18n::MsgKey::MenuActionHibernate),
        b"shutdown" => Some(i18n::MsgKey::MenuActionShutdown),
        b"lock" => Some(i18n::MsgKey::MenuActionLock),
        b"restart" => Some(i18n::MsgKey::MenuActionRestart),
        b"screen_off" => Some(i18n::MsgKey::MenuActionScreenOff),
        b"logoff" => Some(i18n::MsgKey::MenuActionLogoff),
        _ => None,
    }
}

pub(crate) fn menu_action_label(action: &str) -> String {
    match menu_action_key(action) {
        Some(key) => t_pub(key),
        None => action.to_string(),
    }
}

#[cfg(all(test, panic = "unwind"))]
#[test]
fn guarded_proc_catches_panics_and_degrades_to_default() {
    let result = guarded_proc(
        "test",
        HWND(std::ptr::null_mut()),
        0x0010,
        WPARAM(1),
        LPARAM(2),
        || panic!("boom"),
    );
    assert_eq!(result.0, 0);
}
