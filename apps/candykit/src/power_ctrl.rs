//! Effective power state, Stay Awake / timed overlay, idle monitor, battery, and system actions.

use super::*;

// ---- Effective Power State & Tray Tooltip --------------------------------

pub(crate) struct EffectivePowerState {
    pub requested: bool,
    pub paused: bool,
    pub lock_paused: bool,
    pub battery_allowed: bool,
    pub awake: bool,
    pub keep_screen: bool,
    pub idle_requested: bool,
    pub idle_paused: bool,
    pub idle_minutes: i32,
}

impl EffectivePowerState {
    pub fn idle_running(&self) -> bool {
        self.idle_requested && !self.idle_paused && !self.awake
    }
}

pub(crate) fn effective_power_state() -> EffectivePowerState {
    let overrides = automation::overrides();
    let (
        nosleep_enabled,
        nosleep_on_battery,
        nosleep_battery_threshold,
        nosleep_pause_on_lock,
        keep_screen_on,
        idle_enabled,
        idle_timeout_minutes,
    ) = cfg_map(|c| {
        (
            c.power.stay_awake,
            c.power.allow_on_battery,
            c.power.battery_threshold,
            c.power.pause_on_lock,
            c.power.keep_screen_on,
            c.idle.enabled,
            c.idle.timeout_minutes,
        )
    });
    let timed = timed_nosleep_state();
    let requested = nosleep_enabled || overrides.stay_awake || timed.is_some();
    let battery_allowed = ON_AC.load(Ordering::SeqCst)
        || (nosleep_on_battery
            && BATTERY_PERCENT.load(Ordering::SeqCst) >= nosleep_battery_threshold);
    let lock_paused = nosleep_pause_on_lock && SESSION_LOCKED.load(Ordering::SeqCst);
    EffectivePowerState {
        requested,
        paused: overrides.pause_stay_awake,
        lock_paused,
        battery_allowed,
        awake: requested && !overrides.pause_stay_awake && !lock_paused && battery_allowed,
        keep_screen: (nosleep_enabled && keep_screen_on)
            || (overrides.stay_awake && overrides.keep_screen_on)
            || timed.is_some_and(|(_, keep_screen)| keep_screen),
        idle_requested: idle_enabled || overrides.enable_idle,
        idle_paused: overrides.pause_idle,
        idle_minutes: if overrides.enable_idle {
            overrides.idle_minutes
        } else {
            idle_timeout_minutes
        },
    }
}

pub(crate) fn refresh_status() {
    if timed_nosleep_state().is_none() {
        TIMED_ARMED_MINS.store(0, Ordering::SeqCst);
    }
    if theme::engine::snooze_deadline().is_none() {
        SNOOZE_ARMED_KIND.store(0, Ordering::SeqCst);
    }
    let power = effective_power_state();
    let effective_nosleep = NOSLEEP_EXECUTION_ON.load(Ordering::SeqCst);
    let idle_running = power.idle_requested && !power.idle_paused && !effective_nosleep;
    tray_update_tooltip(&build_tray_tooltip(effective_nosleep, idle_running, &power));
    tray::refresh_theme_icon();
}

pub(crate) fn tray_update_tooltip(lines: &[(u8, String)]) {
    const MAX_TOOLTIP_UTF16: usize = 125;
    static LAST: Mutex<Option<String>> = Mutex::new(None);
    let utf16_len = |text: &str| text.encode_utf16().count();
    let mut text = lines
        .iter()
        .map(|(_, l)| l.as_str())
        .collect::<Vec<_>>()
        .join("\n");
    if utf16_len(&text) > MAX_TOOLTIP_UTF16
        && let Some((first, rest)) = text.split_once('\n')
        && let Some((bare_name, _)) = first.split_once(" v")
    {
        let candidate = format!("{bare_name}\n{rest}");
        if utf16_len(&candidate) <= MAX_TOOLTIP_UTF16 {
            text = candidate;
        }
    }
    if utf16_len(&text) > MAX_TOOLTIP_UTF16 {
        let mut drop_rank = lines.iter().filter(|(r, _)| *r > 0).map(|(r, _)| *r).max();
        while let Some(rank) = drop_rank {
            text = lines
                .iter()
                .filter(|(r, _)| *r < rank)
                .map(|(_, l)| l.as_str())
                .collect::<Vec<_>>()
                .join("\n");
            if utf16_len(&text) <= MAX_TOOLTIP_UTF16 {
                break;
            }
            drop_rank = lines
                .iter()
                .filter(|(r, _)| *r > 0 && *r < rank)
                .map(|(r, _)| *r)
                .max();
        }
    }
    let text = if utf16_len(&text) > MAX_TOOLTIP_UTF16 {
        let mut wide: Vec<u16> = text.encode_utf16().collect();
        let mut cut = MAX_TOOLTIP_UTF16;
        if (0xD800..0xDC00).contains(&wide[cut - 1]) {
            cut -= 1;
        }
        wide.truncate(cut);
        wide.push('…' as u16);
        String::from_utf16_lossy(&wide)
    } else {
        text
    };
    let mut last = runtime::lock(&LAST);
    if last.as_deref() == Some(text.as_str()) {
        return;
    }
    if tray::set_tooltip(&text) {
        *last = Some(text);
    }
}

pub(crate) fn build_tray_tooltip(
    effective_nosleep: bool,
    idle_running: bool,
    power: &EffectivePowerState,
) -> Vec<(u8, String)> {
    let line = |key: MsgKey, value: String| t_args(MsgKey::StatusLine, &[&t(key), &value]);
    let mut lines = vec![(
        0u8,
        if APP_VERSION.is_empty() || APP_VERSION == "dev" {
            "CandyKit".to_string()
        } else {
            format!("CandyKit v{APP_VERSION}")
        },
    )];
    let manual_on = cfg_map(|c| c.power.stay_awake);
    let task_awake = !automation::overrides().stay_awake_sources.is_empty();
    let timed = timed_nosleep_state();
    let stay_awake = if effective_nosleep {
        if !manual_on
            && !task_awake
            && let Some((remaining, _)) = timed
        {
            t_args(MsgKey::StatusShortTimed, &[&format_remaining(remaining)])
        } else {
            t(MsgKey::HomeAwakeOn)
        }
    } else if power.requested && !power.awake {
        t(MsgKey::StatusPaused)
    } else {
        t(MsgKey::HomeAwakeOff)
    };
    lines.push((0, line(MsgKey::TooltipNosleep, stay_awake)));

    if effective_nosleep
        && (manual_on || task_awake)
        && let Some((remaining, _)) = timed
    {
        lines.push((
            4,
            line(MsgKey::TooltipNosleepTimed, format_remaining(remaining)),
        ));
    }

    if idle_running {
        let action_label = crate::menu_action_label(cfg_map(|c| c.idle.action).as_str());
        lines.push((
            1,
            line(
                MsgKey::TooltipIdle,
                t_args(
                    MsgKey::TrayIdleFormat,
                    &[&power.idle_minutes.to_string(), &action_label],
                ),
            ),
        ));
    } else if power.idle_requested && (effective_nosleep || power.idle_paused) {
        lines.push((1, line(MsgKey::TooltipIdle, t(MsgKey::StatusPaused))));
    } else {
        lines.push((1, line(MsgKey::TooltipIdle, t(MsgKey::HomeAwakeOff))));
    }

    let enabled_count = runtime::lock(&automation::RULES)
        .iter()
        .filter(|r| r.enabled)
        .count();
    if enabled_count > 0 {
        lines.push((
            2,
            line(
                MsgKey::TooltipAutomation,
                t_args(MsgKey::StatusAutomationCount, &[&enabled_count.to_string()]),
            ),
        ));
    }

    let (mon_total, mon_updatable) = crate::monitor::service::cached_summary();
    if mon_total > 0 {
        if mon_updatable > 0 {
            lines.push((
                2,
                line(
                    MsgKey::TooltipMonitor,
                    t_args(
                        MsgKey::MonitorTopbarUpdatable,
                        &[&mon_updatable.to_string()],
                    ),
                ),
            ));
        } else {
            lines.push((
                3,
                line(MsgKey::TooltipMonitor, t(MsgKey::MonitorStatusLatest)),
            ));
        }
    }
    lines
}

pub(crate) fn format_remaining(duration: Duration) -> String {
    let secs = duration.as_secs();
    if secs >= 3600 {
        let hours = secs / 3600;
        let minutes = (secs % 3600) / 60;
        if minutes == 0 {
            t_args(MsgKey::DurationH, &[&hours.to_string()])
        } else {
            t_args(
                MsgKey::DurationHm,
                &[&hours.to_string(), &minutes.to_string()],
            )
        }
    } else if secs >= 60 {
        t_args(MsgKey::DurationM, &[&(secs / 60).to_string()])
    } else {
        t_args(MsgKey::DurationS, &[&secs.to_string()])
    }
}

// ---- Stay Awake & Timed Overlay ------------------------------------------

pub(crate) fn timed_nosleep_state() -> Option<(Duration, bool)> {
    let guard = runtime::lock(&NOSLEEP_TIMED);
    let timed = guard.as_ref()?;
    let now = std::time::Instant::now();
    (now < timed.until).then(|| (timed.until - now, timed.keep_screen))
}

pub(crate) fn timed_nosleep_total_secs() -> u64 {
    let guard = runtime::lock(&NOSLEEP_TIMED);
    guard
        .as_ref()
        .filter(|timed| std::time::Instant::now() < timed.until)
        .map_or(0, |timed| timed.total_secs)
}

pub(crate) fn set_timed_nosleep(seconds: u64, keep_screen: bool) {
    let seconds = seconds.clamp(1, NOSLEEP_TIMED_MAX_SECS);
    TIMED_ARMED_MINS.store(0, Ordering::SeqCst);
    *runtime::lock(&NOSLEEP_TIMED) = Some(TimedNosleep {
        until: std::time::Instant::now() + Duration::from_secs(seconds),
        total_secs: seconds,
        keep_screen,
    });
    unsafe {
        let _ = KillTimer(Some(hwnd(&HIDDEN)), NOSLEEP_TIMED_TIMER);
        let _ = SetTimer(
            Some(hwnd(&HIDDEN)),
            NOSLEEP_TIMED_TIMER,
            u32::try_from(seconds * 1000).unwrap_or(u32::MAX),
            None,
        );
    }
    apply_stay_awake();
    refresh_status();
    ui::notify_refresh();
}

pub(crate) fn clear_timed_nosleep() {
    TIMED_ARMED_MINS.store(0, Ordering::SeqCst);
    if runtime::lock(&NOSLEEP_TIMED).take().is_some() {
        unsafe {
            let _ = KillTimer(Some(hwnd(&HIDDEN)), NOSLEEP_TIMED_TIMER);
        }
        apply_stay_awake();
        refresh_status();
        ui::notify_refresh();
    }
}

pub(crate) fn retire_expired_timed_nosleep() {
    let expired = runtime::lock(&NOSLEEP_TIMED)
        .as_ref()
        .is_some_and(|timed| std::time::Instant::now() >= timed.until);
    if expired {
        clear_timed_nosleep();
    }
}

pub(crate) fn sync_timed_with_manual() {
    if !cfg_map(|c| c.power.stay_awake) {
        clear_timed_nosleep();
    }
}

pub(crate) fn apply_stay_awake() {
    let power = effective_power_state();
    let effective = power.awake;
    let keep_screen = power.keep_screen;

    unsafe {
        let mut flags = ES_CONTINUOUS.0;
        if effective {
            flags |= ES_SYSTEM_REQUIRED.0;
            if keep_screen {
                flags |= ES_DISPLAY_REQUIRED.0;
            }
        }
        if SetThreadExecutionState(EXECUTION_STATE(flags)).0 == 0 {
            log_line("SetThreadExecutionState failed; retaining previous execution status");
            return;
        }
    }
    let previous = NOSLEEP_EXECUTION_ON.swap(effective, Ordering::SeqCst);
    if previous != effective {
        log_line(&format!("stay awake effective={effective}"));
    }
}

// ---- Idle Monitor & Battery Polling --------------------------------------

pub(crate) fn idle_settings() -> idle_monitor::Settings {
    let power = effective_power_state();
    if !power.idle_running() {
        return idle_monitor::Settings {
            enabled: false,
            threshold: Duration::from_secs(power.idle_minutes as u64 * 60),
            warning: Duration::ZERO,
            action: String::new(),
            enhanced: false,
        };
    }
    let (warning, action, enhanced, pause_fullscreen) = cfg_map(|c| {
        (
            c.idle.warning_seconds,
            c.idle.action,
            c.idle.enhanced_monitor,
            c.idle.pause_fullscreen,
        )
    });
    let threshold = Duration::from_secs(power.idle_minutes as u64 * 60);
    #[cfg(feature = "devtools")]
    let threshold = if devtools::IDLE_MONITOR_TEST.load(Ordering::SeqCst) {
        Duration::from_secs(devtools::IDLE_TEST_SECONDS.load(Ordering::SeqCst) as u64)
    } else {
        threshold
    };
    let min_warning = Duration::from_secs(candykit_core::automation::MIN_WARNING_SECONDS as u64);
    let warn_ceiling = threshold
        .saturating_sub(min_warning)
        .max(min_warning)
        .as_secs() as i32;
    let warning = warning.min(warn_ceiling);
    let fullscreen_paused = pause_fullscreen && display::foreground_is_fullscreen();
    idle_monitor::Settings {
        enabled: !fullscreen_paused,
        threshold,
        warning: Duration::from_secs(warning as u64),
        action: action.as_str().to_string(),
        enhanced,
    }
}

pub(crate) fn input_sample() -> Option<(u32, Duration)> {
    unsafe {
        let mut info = LASTINPUTINFO {
            cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32,
            dwTime: 0,
        };
        if !GetLastInputInfo(&mut info).as_bool() {
            return None;
        }
        let delta = GetTickCount().wrapping_sub(info.dwTime);
        let delta = if delta > i32::MAX as u32 { 0 } else { delta };
        Some((info.dwTime, Duration::from_millis(u64::from(delta))))
    }
}

pub(crate) fn sample_idle_clock() -> idle_monitor::Update {
    let settings = idle_settings();
    let input = input_sample();
    #[cfg(feature = "devtools")]
    devtools::trace_idle_sample(input.map(|(tick, _)| tick));
    IDLE_MS.store(
        input.map_or(0, |(_, idle)| idle.as_millis() as i64),
        Ordering::SeqCst,
    );
    runtime::lock(&IDLE_CLOCK).sample(std::time::Instant::now(), input, settings)
}

pub(crate) fn spawn_idle_thread() {
    std::thread::Builder::new()
        .name("idle-monitor".into())
        .spawn(|| {
            let mut last_battery = std::time::Instant::now();
            while !EXITING.load(Ordering::SeqCst) {
                let mut sleep_ms = 2000u64;
                runtime::catch_and_log("idle-monitor", || {
                    let update = sample_idle_clock();
                    unsafe {
                        if update.cancel {
                            let _ = PostMessageW(
                                Some(hwnd(&HIDDEN)),
                                WM_IDLE_CANCEL,
                                WPARAM(0),
                                LPARAM(0),
                            );
                        }
                        if update.show
                            && PostMessageW(Some(hwnd(&HIDDEN)), WM_IDLE_WARN, WPARAM(0), LPARAM(0))
                                .is_err()
                        {
                            runtime::lock(&IDLE_CLOCK).restart(std::time::Instant::now());
                        }
                    }
                    if last_battery.elapsed() >= Duration::from_secs(30) {
                        last_battery = std::time::Instant::now();
                        refresh_battery();
                    }
                    // Adaptive cadence: 250ms while warning countdown is active
                    // (or in devtools fast-test mode), 1000ms while idle
                    // monitoring is armed, and 2000ms when monitoring is off.
                    let in_warning = runtime::lock(&IDLE_CLOCK).is_warning();
                    #[cfg(feature = "devtools")]
                    let fast_test = devtools::IDLE_MONITOR_TEST.load(Ordering::SeqCst);
                    #[cfg(not(feature = "devtools"))]
                    let fast_test = false;
                    if in_warning || fast_test {
                        sleep_ms = 250;
                    } else if effective_power_state().idle_running() {
                        sleep_ms = 1000;
                    }
                });
                std::thread::sleep(Duration::from_millis(sleep_ms));
            }
        })
        .expect("spawn idle monitor");
}

pub(crate) fn refresh_battery() {
    unsafe {
        let mut status = SYSTEM_POWER_STATUS::default();
        if GetSystemPowerStatus(&mut status).is_ok() {
            let old_ac = ON_AC.swap(status.ACLineStatus != 0, Ordering::SeqCst);
            if old_ac != (status.ACLineStatus != 0) {
                theme::engine::wake();
            }
            let percent = if status.BatteryLifePercent <= 100 {
                status.BatteryLifePercent as i32
            } else {
                100
            };
            let old_percent = BATTERY_PERCENT.swap(percent, Ordering::SeqCst);
            let was_blocked = BATTERY_BLOCKED.load(Ordering::SeqCst);
            let blocked = status.ACLineStatus == 0
                && cfg_map(|c| c.power.stay_awake && c.power.allow_on_battery)
                && percent < cfg_map(|c| c.power.battery_threshold);
            if blocked != was_blocked {
                BATTERY_BLOCKED.store(blocked, Ordering::SeqCst);
                log_line(&format!(
                    "stay awake {} by low battery (runtime pause)",
                    if blocked { "paused" } else { "resumed" }
                ));
            }
            let ac_known = status.ACLineStatus == 0 || status.ACLineStatus == 1;
            let has_battery = status.BatteryFlag & 128 == 0;
            HAS_BATTERY.store(
                has_battery && status.BatteryLifePercent <= 100,
                Ordering::SeqCst,
            );
            if ac_known && has_battery && status.BatteryLifePercent <= 100 {
                automation::on_battery(status.ACLineStatus == 1, status.BatteryLifePercent as i32);
            }
            if blocked != was_blocked
                || old_ac != (status.ACLineStatus != 0)
                || old_percent != percent
            {
                let _ = PostMessageW(Some(hwnd(&HIDDEN)), WM_REFRESH_UI, WPARAM(0), LPARAM(0));
            }
        }
    }
}

// ---- System Actions ------------------------------------------------------

pub fn execute_system_action(action: &str) {
    if let Err(error) = try_system_action(action) {
        log_line(&format!("{action} failed: {error}"));
        ui::push_toast(
            ui::state::ToastKind::Error,
            t_args(
                MsgKey::MsgActionFailed,
                &[&crate::menu_action_label(action), &error],
            ),
        );
    }
}

pub(crate) fn try_system_action(action: &str) -> Result<(), String> {
    if !system::SYSTEM_ACTIONS.contains(&action) {
        return Err(format!("unsupported system action: {action}"));
    }
    #[cfg(feature = "devtools")]
    if devtools::preview_only() {
        log_line(&format!("preview: suppressed system action {action}"));
        return Ok(());
    }
    unsafe {
        match action {
            "lock" => LockWorkStation().map_err(|error| error.to_string()),
            "screen_off" => {
                SendMessageTimeoutW(
                    windows::Win32::UI::WindowsAndMessaging::HWND_BROADCAST,
                    WM_SYSCOMMAND,
                    WPARAM(SC_MONITORPOWER as usize),
                    LPARAM(2),
                    SMTO_ABORTIFHUNG,
                    1000,
                    None,
                );
                Ok(())
            }
            "logoff" => {
                ExitWindowsEx(EWX_LOGOFF, Default::default()).map_err(|error| error.to_string())
            }
            "sleep" | "hibernate" => {
                if !ipc::suspend_available(action == "hibernate") {
                    return Err(t_pub(if action == "hibernate" {
                        MsgKey::CliErrorHibernateUnavailable
                    } else {
                        MsgKey::CliErrorSleepUnavailable
                    }));
                }
                if SetSuspendState(action == "hibernate", false, false) {
                    Ok(())
                } else {
                    let error = windows::core::Error::from_thread();
                    Err(if error.code().0 == 0 {
                        "suspend request was rejected".to_string()
                    } else {
                        error.to_string()
                    })
                }
            }
            _ => {
                enable_shutdown_privilege()?;
                let flags = if action == "shutdown" {
                    EWX_POWEROFF | EWX_FORCEIFHUNG
                } else {
                    EWX_REBOOT | EWX_FORCEIFHUNG
                };
                ExitWindowsEx(flags, Default::default()).map_err(|error| error.to_string())
            }
        }
    }
}

unsafe fn enable_shutdown_privilege() -> Result<(), String> {
    use windows::Win32::Foundation::LUID;
    use windows::Win32::Security::{
        AdjustTokenPrivileges, LUID_AND_ATTRIBUTES, LookupPrivilegeValueW, SE_PRIVILEGE_ENABLED,
        TOKEN_ADJUST_PRIVILEGES, TOKEN_PRIVILEGES, TOKEN_QUERY,
    };
    use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

    unsafe {
        let mut token = windows::Win32::Foundation::HANDLE::default();
        if OpenProcessToken(
            GetCurrentProcess(),
            TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY,
            &mut token,
        )
        .is_err()
        {
            return Err(windows::core::Error::from_thread().to_string());
        }
        let name = wide("SeShutdownPrivilege");
        let mut luid = LUID::default();
        if LookupPrivilegeValueW(None, PCWSTR(name.as_ptr()), &mut luid).is_err() {
            let error = windows::core::Error::from_thread().to_string();
            let _ = windows::Win32::Foundation::CloseHandle(token);
            return Err(error);
        }
        let tp = TOKEN_PRIVILEGES {
            PrivilegeCount: 1,
            Privileges: [LUID_AND_ATTRIBUTES {
                Luid: luid,
                Attributes: SE_PRIVILEGE_ENABLED,
            }],
        };
        let result = AdjustTokenPrivileges(token, false, Some(&tp), 0, None, None);
        let last_error = windows::Win32::Foundation::GetLastError();
        let _ = windows::Win32::Foundation::CloseHandle(token);
        result.map_err(|error| error.to_string())?;
        if last_error == windows::Win32::Foundation::ERROR_NOT_ALL_ASSIGNED {
            return Err(last_error.to_hresult().message().to_string());
        }
        Ok(())
    }
}
