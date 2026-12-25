//! Hidden Win32 system-event host window, timers, hotkeys, and WndProc.

use super::*;

// ---- Retained Win32 hidden message host & popup cards --------------------

pub(crate) fn create_system_windows() {
    if runtime::config_path().is_none() {
        let path = std::env::temp_dir().join(format!("candykit-ui-{}.toml", std::process::id()));
        runtime::ensure_config_path(path);
    }
    unsafe {
        let instance = GetModuleHandleW(None).expect("module handle");
        register_class(
            instance,
            w!("CandyKitHiddenWindow"),
            hidden_proc,
            windows::Win32::UI::WindowsAndMessaging::WNDCLASS_STYLES(0),
        );

        let hidden = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("CandyKitHiddenWindow"),
            w!("CandyKitHidden"),
            WINDOW_STYLE(WS_OVERLAPPED.0),
            0,
            0,
            0,
            0,
            None,
            None,
            Some(instance.into()),
            None,
        )
        .expect("hidden window");
        HIDDEN.store(hidden.0 as isize, Ordering::SeqCst);

        // Start 50ms lock-key polling only when Lock-Key HUD is enabled (zero
        // 20Hz wakeups in default pure-tray idle).
        sync_lock_poll_timer();
        // 1s status ticker keeping tray tooltip & timed overlay countdown live.
        let _ = SetTimer(Some(hidden), STATUS_TIMER, 1000, None);

        if windows::Win32::System::RemoteDesktop::WTSRegisterSessionNotification(
            hidden,
            windows::Win32::System::RemoteDesktop::NOTIFY_FOR_THIS_SESSION,
        )
        .is_err()
        {
            log_line("WTSRegisterSessionNotification failed; lock triggers disabled");
        }

        popups::lock_create();
        popups::key_hud_create();
        find_mouse::create();
        key_hud::sync_capture();
        if let Err(spec) = key_hud::sync_hotkey() {
            ui::push_toast(
                ui::state::ToastKind::Warning,
                t_args(MsgKey::HudKeyHotkeyConflict, &[&spec]),
            );
        }
    }
}

pub(crate) fn register_class(
    instance: windows::Win32::Foundation::HMODULE,
    name: PCWSTR,
    proc: unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT,
    style: windows::Win32::UI::WindowsAndMessaging::WNDCLASS_STYLES,
) {
    unsafe {
        #[allow(clippy::manual_dangling_ptr)]
        let icon =
            LoadIconW(Some(instance.into()), PCWSTR(1usize as *const u16)).unwrap_or_default();
        let wc = WNDCLASSW {
            style,
            lpfnWndProc: Some(proc),
            hInstance: instance.into(),
            lpszClassName: name,
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            hIcon: icon,
            ..Default::default()
        };
        let atom = RegisterClassW(&wc);
        assert!(atom != 0, "RegisterClassW failed");
    }
}

pub(crate) unsafe extern "system" fn hidden_proc(
    hwnd_: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    guarded_proc("hidden", hwnd_, msg, wparam, lparam, move || unsafe {
        if EXITING.load(Ordering::SeqCst) {
            return DefWindowProcW(hwnd_, msg, wparam, lparam);
        }
        let registered = REGISTERED_SHOW_PANEL.load(Ordering::SeqCst);
        if registered != 0 && msg == registered {
            show_panel();
            return LRESULT(0);
        }
        if tray::is_taskbar_created(msg) {
            tray::on_taskbar_created();
            return LRESULT(0);
        }
        match msg {
            WM_REFRESH_THEME => {
                let _force = THEME_REFRESH.begin();
                if theme::refresh_from_registry() {
                    log_line("system theme changed");
                }
                #[cfg(feature = "devtools")]
                devtools::apply_theme_override();
                theme::apply_to_all();
                refresh_status();
                if THEME_REFRESH.finish() {
                    post_theme_refresh();
                }
                LRESULT(0)
            }
            WM_TIMER if wparam.0 == STATUS_TIMER => {
                static LAST_MIN: AtomicI32 = AtomicI32::new(-1);
                static AWAKE_REASSERT_TICKS: AtomicU32 = AtomicU32::new(0);
                sync_lock_poll_timer();
                let has_timed = timed_nosleep_state().is_some();
                let timed_just_expired =
                    TIMED_ARMED_MINS.load(Ordering::Relaxed) != 0 && !has_timed;
                let snooze_expired = SNOOZE_ARMED_KIND.load(Ordering::Relaxed) != 0
                    && theme::engine::snooze_deadline().is_none();
                if timed_just_expired {
                    apply_stay_awake();
                } else if NOSLEEP_EXECUTION_ON.load(Ordering::Relaxed)
                    && AWAKE_REASSERT_TICKS
                        .fetch_add(1, Ordering::Relaxed)
                        .is_multiple_of(30)
                {
                    // Periodically re-assert SetThreadExecutionState so Modern
                    // Standby / UAC transitions cannot silently drop ES_CONTINUOUS.
                    apply_stay_awake();
                }
                if has_timed || timed_just_expired || snooze_expired {
                    refresh_status();
                }
                let ui_open = ui::is_main_visible() || ui::is_tray_menu_open();
                if ui_open {
                    let st = windows::Win32::System::SystemInformation::GetLocalTime();
                    let cur_min = st.wHour as i32 * 60 + st.wMinute as i32;
                    let minute_flipped = LAST_MIN.swap(cur_min, Ordering::SeqCst) != cur_min;
                    if has_timed || (minute_flipped && ui::is_main_visible()) {
                        ui::notify_refresh();
                    }
                }
                if ui::take_idle_reclaim_due() {
                    ui::request_reclaim_idle();
                }
                monitor::scheduler::tick();
                hosts::scheduler::tick();
                agent_usage::scheduler::tick();
                LRESULT(0)
            }
            WM_TIMER if wparam.0 == POWER_STATUS_TIMER => {
                let _ = KillTimer(Some(hwnd_), POWER_STATUS_TIMER);
                refresh_battery();
                apply_stay_awake();
                refresh_status();
                LRESULT(0)
            }
            WM_TIMER if wparam.0 == NOSLEEP_TIMED_TIMER => {
                let _ = KillTimer(Some(hwnd_), NOSLEEP_TIMED_TIMER);
                if crate::runtime::lock(&NOSLEEP_TIMED).take().is_some() {
                    TIMED_ARMED_MINS.store(0, Ordering::SeqCst);
                    apply_stay_awake();
                    refresh_status();
                    ui::push_toast(ui::state::ToastKind::Info, t_pub(MsgKey::ToastTimedEnded));
                }
                LRESULT(0)
            }
            WM_TIMER if wparam.0 == LOCK_POLL_TIMER => {
                popups::poll();
                LRESULT(0)
            }
            WM_TIMER if wparam.0 == IDLE_WARN_TIMER => {
                warning::tick_warning();
                LRESULT(0)
            }
            WM_TIMER if wparam.0 == ACTION_WARN_TIMER => {
                popups::tick_action();
                LRESULT(0)
            }
            WM_TIMER if wparam.0 == TRAY_DPI_TIMER => {
                tray::refresh_theme_icon();
                let prev = TRAY_DPI_RETRIES.load(Ordering::SeqCst);
                if prev > 1 {
                    let next = prev - 1;
                    TRAY_DPI_RETRIES.store(next, Ordering::SeqCst);
                    let delay_ms = if next == 2 { 900 } else { 1500 };
                    let _ = SetTimer(Some(hwnd_), TRAY_DPI_TIMER, delay_ms, None);
                } else {
                    TRAY_DPI_RETRIES.store(0, Ordering::SeqCst);
                    let _ = KillTimer(Some(hwnd_), TRAY_DPI_TIMER);
                }
                LRESULT(0)
            }
            WM_WTSSESSION_CHANGE => {
                if matches!(wparam.0, 0x1 | 0x3) {
                    // WTS_CONSOLE_CONNECT / WTS_REMOTE_CONNECT (e.g. RDP
                    // reconnect at a different client DPI).
                    tray::refresh_theme_icon();
                    TRAY_DPI_RETRIES.store(3, Ordering::SeqCst);
                    let _ = SetTimer(Some(hwnd_), TRAY_DPI_TIMER, 600, None);
                }
                let locked = match wparam.0 {
                    0x7 => Some(true),
                    0x8 => Some(false),
                    _ => None,
                };
                if let Some(locked) = locked {
                    SESSION_LOCKED.store(locked, Ordering::SeqCst);
                    key_hud::reset_input_state();
                    if locked {
                        find_mouse::hide();
                        popups::hide_all_huds();
                    } else {
                        popups::reseed_lock_keys();
                        crate::runtime::lock(&IDLE_CLOCK).restart(std::time::Instant::now());
                        warning::hide_warning("session unlocked");
                    }
                    log_line(&format!(
                        "session {}",
                        if locked { "locked" } else { "unlocked" }
                    ));
                    automation::on_session_event(locked);
                    apply_stay_awake();
                    refresh_status();
                }
                LRESULT(0)
            }
            tray::CALLBACK_MSG => {
                tray::handle_callback(wparam, lparam);
                LRESULT(0)
            }
            WM_IDLE_WARN => {
                warning::show_warning();
                LRESULT(0)
            }
            WM_IDLE_CANCEL => {
                let cancelled = crate::runtime::lock(&IDLE_CLOCK)
                    .countdown(std::time::Instant::now())
                    .is_none();
                if cancelled && !warning::WARNING_PREVIEW_SESSION.load(Ordering::SeqCst) {
                    warning::hide_warning("session changed");
                }
                LRESULT(0)
            }
            WM_IPC_REQUEST => {
                ipc::process_requests();
                LRESULT(0)
            }
            WM_REFRESH_UI => {
                if selfupdate::take_exit_request() {
                    log_line("exit via self-update");
                    request_app_quit();
                    return LRESULT(0);
                }
                drain_classic_restart_result();
                sync_lock_poll_timer();
                key_hud::reassert_capture();
                if let Err(spec) = key_hud::sync_hotkey() {
                    ui::push_toast(
                        ui::state::ToastKind::Warning,
                        t_args(MsgKey::HudKeyHotkeyConflict, &[&spec]),
                    );
                }
                apply_stay_awake();
                refresh_status();
                if let Some(error) = selfupdate::take_error() {
                    ui::push_toast(ui::state::ToastKind::Error, error);
                }
                if let Some(message) = selfupdate::take_feedback() {
                    ui::push_toast(ui::state::ToastKind::Success, message);
                }
                if let Some(offer) = selfupdate::take_update_prompt() {
                    ui::open_update_offer(offer);
                }
                finish_theme_requests();
                automation::show_save_errors();
                ui::notify_refresh();
                LRESULT(0)
            }
            WM_POWERBROADCAST if wparam.0 == 0x8013 => {
                let _ = SetTimer(Some(hwnd_), POWER_STATUS_TIMER, 1000, None);
                LRESULT(1)
            }
            WM_POWERBROADCAST => {
                if wparam.0 == 4 {
                    // PBT_APMSUSPEND: cancel any in-flight idle warning before sleep.
                    warning::hide_warning("power suspend");
                    find_mouse::hide();
                    key_hud::reset_input_state();
                } else if wparam.0 == 18 || wparam.0 == 7 {
                    log_line("power resume detected");
                    key_hud::reset_input_state();
                    if wparam.0 == 18 {
                        automation::on_resume();
                        crate::runtime::lock(&IDLE_CLOCK).restart(std::time::Instant::now());
                        warning::hide_warning("power resume");
                        popups::restart_after_resume();
                        popups::reseed_lock_keys();
                    }
                    retire_expired_timed_nosleep();
                    refresh_battery();
                    apply_stay_awake();
                    display_recovery::environment_changed(false, true);
                    theme::refresh_from_registry();
                    theme::apply_to_all();
                    monitor::scheduler::on_system_resume();
                    hosts::scheduler::on_system_resume();
                    agent_usage::scheduler::on_system_resume();
                }
                LRESULT(1)
            }
            WM_ACTION_SHOW => {
                popups::show_pending();
                LRESULT(0)
            }
            WM_LOCK_NOTIFY => {
                popups::show(wparam.0 as i32, lparam.0 != 0);
                LRESULT(0)
            }
            WM_EXTERNAL_RELOAD => {
                static ANNOUNCED: Mutex<Option<String>> = Mutex::new(None);
                if let Err(error) = hot_reload_config() {
                    let first_time = runtime::lock(&ANNOUNCED).as_deref() != Some(error.as_str());
                    if first_time {
                        *runtime::lock(&ANNOUNCED) = Some(error.clone());
                        log_line(&format!("external config reload failed: {error}"));
                        ui::push_toast(
                            ui::state::ToastKind::Error,
                            t_args(MsgKey::WarningConfigReloadRejected, &[&error]),
                        );
                    }
                } else {
                    *runtime::lock(&ANNOUNCED) = None;
                }
                LRESULT(0)
            }
            WM_DISPLAYCHANGE => {
                display_recovery::environment_changed(true, false);
                tray::refresh_theme_icon();
                // Explorer may finish relocating `Shell_TrayWnd` to the new
                // primary monitor asynchronously after `WM_DISPLAYCHANGE`
                // (re-check at 600ms, 1500ms, and 3000ms, then stop).
                TRAY_DPI_RETRIES.store(3, Ordering::SeqCst);
                let _ = SetTimer(Some(hwnd_), TRAY_DPI_TIMER, 600, None);
                LRESULT(0)
            }
            WM_DPICHANGED => {
                tray::refresh_theme_icon();
                LRESULT(0)
            }
            WM_TIMECHANGE => {
                theme::engine::wake();
                LRESULT(0)
            }
            WM_SETTINGCHANGE => {
                dpi::refresh_text_scale();
                tray::refresh_theme_icon();
                if theme::contrast::refresh() || theme::is_color_set_change(lparam.0) {
                    request_theme_refresh();
                }
                ui::notify_refresh();
                LRESULT(0)
            }
            WM_SYSCOLORCHANGE | WM_THEMECHANGED => {
                request_theme_refresh();
                LRESULT(0)
            }
            WM_INPUT => {
                key_hud::handle_raw_input(lparam);
                LRESULT(0)
            }
            WM_HOTKEY => {
                if let Some((module, action)) = system::resolve_hotkey(wparam.0 as i32) {
                    match (module.as_str(), action.as_str()) {
                        ("system", "sleep") => {
                            log_line("hotkey: sleep");
                            execute_system_action("sleep");
                        }
                        ("system", "lock") => {
                            log_line("hotkey: lock");
                            execute_system_action("lock");
                        }
                        ("system", "stay_awake") => {
                            log_line("hotkey: toggle stay awake");
                            toggle_nosleep_from_outside();
                        }
                        ("system", "theme_switch") => {
                            log_line("hotkey: manual theme switch");
                            theme::engine::manual_switch();
                        }
                        ("key_hud", "toggle") => {
                            log_line("hotkey: toggle key hud");
                            key_hud::toggle_from_hotkey();
                        }
                        _ => {}
                    }
                }
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd_, msg, wparam, lparam),
        }
    })
}

fn drain_classic_restart_result() {
    if let Some(res) = ctx::take_classic_result() {
        match res {
            Ok(enabled) => {
                ui::push_toast(
                    ui::state::ToastKind::Success,
                    t_pub(if enabled {
                        MsgKey::ToastWin11ClassicOn
                    } else {
                        MsgKey::ToastWin11ClassicOff
                    }),
                );
            }
            Err(err) => {
                ui::push_toast(ui::state::ToastKind::Error, err);
            }
        }
        ui::notify_refresh();
    }
}

fn finish_theme_requests() {
    use theme::engine::Completion;
    let completions = theme::engine::take_completions();
    for completion in completions {
        match completion {
            Completion::Switch(Err(error)) => {
                log_line(&format!("manual theme switch failed: {error}"));
                ui::push_toast(
                    ui::state::ToastKind::Error,
                    t_args(MsgKey::ThemeSwitchFailed, &[&error]),
                );
            }
            Completion::Switch(Ok(())) => {}
            Completion::Appearance(Err(error)) => {
                ui::push_toast(
                    ui::state::ToastKind::Error,
                    t_args(MsgKey::ThemeAppearanceFailed, &[&error]),
                );
            }
            Completion::Appearance(Ok(())) => {}
            Completion::Restore(_id, (wall_res, cur_res)) => {
                let wall_ok = matches!(wall_res, Some(Ok(())));
                let cur_ok = matches!(cur_res, Some(Ok(())));
                // When restoring appearance (either pre-CandyKit snapshot or
                // system defaults), clear the restored light/dark wallpaper &
                // cursor bindings back to "Unchanged" so the next scheduled
                // day/night switch does not re-apply old choices.
                if wall_ok || cur_ok {
                    let _ = edit_config(|c| {
                        if wall_ok {
                            c.theme.light_wallpaper.clear();
                            c.theme.dark_wallpaper.clear();
                        }
                        if cur_ok {
                            c.theme.light_cursor_scheme.clear();
                            c.theme.dark_cursor_scheme.clear();
                        }
                    });
                    ui::notify_refresh();
                }
                let mut ok_parts = Vec::new();
                let mut err_parts = Vec::new();
                if let Some(res) = wall_res {
                    match res {
                        Ok(()) => ok_parts.push(t_pub(MsgKey::SettingsRowWallpaper)),
                        Err(e) => {
                            err_parts.push(format!("{}: {e}", t_pub(MsgKey::SettingsRowWallpaper)))
                        }
                    }
                }
                if let Some(res) = cur_res {
                    match res {
                        Ok(()) => ok_parts.push(t_pub(MsgKey::SettingsRowCursor)),
                        Err(e) => {
                            err_parts.push(format!("{}: {e}", t_pub(MsgKey::SettingsRowCursor)))
                        }
                    }
                }
                if err_parts.is_empty() && !ok_parts.is_empty() {
                    ui::push_toast(
                        ui::state::ToastKind::Success,
                        t_args(MsgKey::SettingsRestoreDone, &[&ok_parts.join(" / ")]),
                    );
                } else if !ok_parts.is_empty() {
                    ui::push_toast(
                        ui::state::ToastKind::Warning,
                        t_args(
                            MsgKey::SettingsRestorePartial,
                            &[&ok_parts.join(" / "), &err_parts.join("; ")],
                        ),
                    );
                } else if !err_parts.is_empty() {
                    ui::push_toast(
                        ui::state::ToastKind::Error,
                        t_args(MsgKey::SettingsRestoreFailed, &[&err_parts.join("; ")]),
                    );
                }
            }
            Completion::Repair(result) => {
                request_theme_repair_refresh();
                match result {
                    Ok(()) => {
                        log_line("theme repair completed");
                        ui::push_toast(
                            ui::state::ToastKind::Success,
                            t_pub(MsgKey::ThemeRepairDone),
                        );
                    }
                    Err(error) => {
                        log_line(&format!("theme repair failed: {error}"));
                        ui::push_toast(
                            ui::state::ToastKind::Error,
                            t_args(MsgKey::ThemeRepairFailed, &[&error]),
                        );
                    }
                }
            }
        }
    }
}

#[cfg(panic = "unwind")]
pub(crate) fn guarded_proc(
    name: &str,
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    body: impl FnOnce() -> LRESULT,
) -> LRESULT {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(body)) {
        Ok(result) => result,
        Err(payload) => {
            log_line(&format!(
                "panic in {name} proc (msg 0x{msg:04X}): {}",
                runtime::panic_message(payload)
            ));
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
    }
}

#[cfg(not(panic = "unwind"))]
#[inline]
pub(crate) fn guarded_proc(
    _name: &str,
    _hwnd: HWND,
    _msg: u32,
    _wparam: WPARAM,
    _lparam: LPARAM,
    body: impl FnOnce() -> LRESULT,
) -> LRESULT {
    body()
}
