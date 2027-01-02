use super::*;
use candykit_core::i18n::MsgKey;

// ---- Windows 11 classic-menu rollback ------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClassicState {
    /// Modern menu active (system default).
    Off,
    /// Rollback key present and written by IdleTrigger.
    ByUs,
    /// Rollback key present without a matching current ownership record.
    ByOther,
    Legacy,
    Unavailable,
}

// A timestamp is a conservative change detector, not proof of ownership.
// Only the expected empty default value, with no children, can be recognized
// as our own override for automatic rollback of a failed enable operation.
fn classic_stamp() -> Result<Option<String>, String> {
    let mut key = HKEY::default();
    let status = unsafe {
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(wide(WIN11_CLASSIC_KEY).as_ptr()),
            None,
            KEY_READ | KEY_WOW64_64KEY,
            &mut key,
        )
    };
    if status == ERROR_FILE_NOT_FOUND {
        return Ok(None);
    }
    if status != ERROR_SUCCESS {
        return Err(crate::t_pub(MsgKey::CtxRegistryFailed));
    }
    let mut children = 0;
    let mut values = 0;
    let mut stamp = windows::Win32::Foundation::FILETIME::default();
    let queried = unsafe {
        RegQueryInfoKeyW(
            key,
            None,
            None,
            None,
            Some(&mut children),
            None,
            None,
            Some(&mut values),
            None,
            None,
            None,
            Some(&mut stamp),
        )
    };
    unsafe {
        let _ = RegCloseKey(key);
    }
    if queried != ERROR_SUCCESS {
        return Err(crate::t_pub(MsgKey::CtxRegistryFailed));
    }
    if children != 0 || values != 1 || read_sz(WIN11_CLASSIC_KEY, None).as_deref() != Some("") {
        return Ok(Some("foreign".into()));
    }
    Ok(Some(format!(
        "{}:{}",
        stamp.dwHighDateTime, stamp.dwLowDateTime
    )))
}

pub fn classic_state() -> ClassicState {
    let stamp = match classic_stamp() {
        Ok(None) => return ClassicState::Off,
        Err(_) => return ClassicState::Unavailable,
        Ok(Some(stamp)) if stamp == "foreign" => return ClassicState::ByOther,
        Ok(Some(stamp)) => stamp,
    };
    let marker = read_sz(WIN11_CLASSIC_MARKER, Some("Value"));
    classify_classic_marker(&stamp, marker.as_deref())
}

fn classify_classic_marker(stamp: &str, marker: Option<&str>) -> ClassicState {
    match marker {
        Some("1") => ClassicState::Legacy,
        Some(value) if value == format!("v2:{stamp}") => ClassicState::ByUs,
        _ => ClassicState::ByOther,
    }
}

fn delete_classic_key() -> bool {
    let status = unsafe {
        windows::Win32::System::Registry::RegDeleteKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(wide(WIN11_CLASSIC_KEY).as_ptr()),
            KEY_WOW64_64KEY.0,
            None,
        )
    };
    status == ERROR_SUCCESS || status == ERROR_FILE_NOT_FOUND
}

/// Applies the rollback without restarting Explorer; the caller owns the
/// disruptive restart (and its confirmation).
pub fn set_classic(on: bool) -> Result<(), String> {
    if on {
        if classic_state() != ClassicState::Off {
            return Err(crate::t_pub(MsgKey::CtxWin11OtherTool));
        }
        // Retire stale ownership before creating a new target. If this fails,
        // leave Windows untouched rather than inheriting an old marker.
        if !delete_tree(WIN11_CLASSIC_MARKER) {
            return Err(crate::t_pub(MsgKey::CtxRegistryFailed));
        }
        // Disposition closes the read-then-create race with another tool.
        let mut key = HKEY::default();
        let mut disposition =
            windows::Win32::System::Registry::REG_CREATE_KEY_DISPOSITION::default();
        let status = unsafe {
            RegCreateKeyExW(
                HKEY_CURRENT_USER,
                PCWSTR(wide(WIN11_CLASSIC_KEY).as_ptr()),
                None,
                PCWSTR::null(),
                REG_OPTION_NON_VOLATILE,
                KEY_WRITE | KEY_WOW64_64KEY,
                None,
                &mut key,
                Some(&mut disposition),
            )
        };
        if status != ERROR_SUCCESS {
            return Err(crate::t_pub(MsgKey::CtxRegistryFailed));
        }
        unsafe {
            let _ = RegCloseKey(key);
        }
        if disposition != windows::Win32::System::Registry::REG_CREATED_NEW_KEY {
            return Err(crate::t_pub(MsgKey::CtxWin11OtherTool));
        }
        if !write_sz(WIN11_CLASSIC_KEY, None, "") {
            return Err(crate::t_pub(MsgKey::CtxRegistryFailed));
        }
        let stamp = classic_stamp()?.ok_or_else(|| crate::t_pub(MsgKey::CtxRegistryFailed))?;
        if stamp == "foreign"
            || !write_sz(WIN11_CLASSIC_MARKER, Some("Value"), &format!("v2:{stamp}"))
        {
            // Roll back only the unchanged key we just populated, never a
            // recursive tree. If ownership is uncertain, explain partial apply.
            if stamp != "foreign"
                && classic_stamp().ok().flatten().as_deref() == Some(&stamp)
                && delete_classic_key()
            {
                return Err(crate::t_pub(MsgKey::CtxRegistryFailed));
            }
            return Err(crate::t_pub(MsgKey::CtxClassicPartial));
        }
        Ok(())
    } else {
        // The user explicitly confirmed restoring the Windows default.
        // Ownership is irrelevant for this manual action. Remove only the
        // exact InprocServer32 override (non-recursively); do not remove its
        // parent CLSID or unrelated menu registrations.
        if !delete_classic_key() {
            return Err(crate::t_pub(MsgKey::CtxRegistryFailed));
        }
        // Target removal succeeded. An inert timestamp marker must not prevent
        // the caller from restarting Explorer to apply that successful change.
        if !delete_tree(WIN11_CLASSIC_MARKER) {
            crate::log_line("classic-menu target removed; stale marker cleanup failed");
        }
        Ok(())
    }
}

/// Restart the shell so the rollback takes effect. Explorer windows close
/// and the taskbar reloads — callers must have warned the user.
pub fn restart_explorer() -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    use std::time::{Duration, Instant};
    use windows::Win32::UI::WindowsAndMessaging::{GetShellWindow, GetWindowThreadProcessId};
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let failure = || crate::t_pub(MsgKey::CtxRestartFailed);
    let shell_pid = || unsafe {
        let shell = GetShellWindow();
        let mut pid = 0;
        if !shell.is_invalid() {
            GetWindowThreadProcessId(shell, Some(&mut pid));
        }
        pid
    };
    let old_pid = shell_pid();
    if old_pid == 0 {
        return Err(failure());
    }
    let mut session = 0;
    let mut ours = 0;
    unsafe {
        windows::Win32::System::RemoteDesktop::ProcessIdToSessionId(old_pid, &mut session)
            .map_err(|_| failure())?;
        windows::Win32::System::RemoteDesktop::ProcessIdToSessionId(std::process::id(), &mut ours)
            .map_err(|_| failure())?;
    }
    if session != ours {
        return Err(failure());
    }
    let root = std::env::var("SystemRoot").map_err(|_| failure())?;
    let mut task = std::process::Command::new(format!("{root}\\System32\\taskkill.exe"))
        .args([
            "/f",
            "/pid",
            &old_pid.to_string(),
            "/fi",
            &format!("SESSION eq {ours}"),
        ])
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map_err(|_| failure())?;
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if let Some(status) = task.try_wait().map_err(|_| failure())? {
            if !status.success() {
                return Err(failure());
            }
            break;
        }
        if Instant::now() >= deadline {
            if task.kill().is_ok() {
                let _ = task.wait();
            }
            return Err(failure());
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    // Explorer commonly restarts itself. Give that path time before spawning
    // another process; a successful spawn alone does not prove recovery.
    let deadline = Instant::now() + Duration::from_secs(10);
    let launch_at = Instant::now() + Duration::from_secs(2);
    let mut launched = false;
    loop {
        let pid = shell_pid();
        if pid != 0 && pid != old_pid {
            return Ok(());
        }
        if Instant::now() >= deadline {
            return Err(failure());
        }
        if !launched && Instant::now() >= launch_at {
            std::process::Command::new(format!("{root}\\explorer.exe"))
                .spawn()
                .map_err(|_| failure())?;
            launched = true;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

// ---- Coexistence warnings -------------------------------------------------

/// Third-party menu managers that may hide or duplicate our entries. Only
/// known managers (which rebuild the whole menu) are named: ordinary
/// extension DLLs (TortoiseGit, cloud drives, ...) coexist fine and flagging
/// them would be noise.
pub fn detect_conflicts() -> Vec<String> {
    let mut hits: Vec<String> = Vec::new();
    let roots = [
        "*\\shellex\\ContextMenuHandlers",
        "Directory\\shellex\\ContextMenuHandlers",
        "Folder\\shellex\\ContextMenuHandlers",
        "Directory\\Background\\shellex\\ContextMenuHandlers",
        "AllFilesystemObjects\\shellex\\ContextMenuHandlers",
    ];
    for root in roots {
        for hive in [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE] {
            let wow64 = true;
            let path = format!("{CLASSES}\\{root}");
            for handler in subkeys_at(hive, &path, wow64) {
                let clsid = read_sz_at(hive, &format!("{path}\\{handler}"), None, wow64)
                    .unwrap_or_default();
                // The CLSID key path keeps the braces: stripping them makes
                // every probe miss (the first draft never found anything).
                if !clsid.starts_with('{') || !clsid.ends_with('}') {
                    continue;
                }
                let dll = [
                    format!("CLSID\\{clsid}\\InprocServer32"),
                    format!("Wow6432Node\\CLSID\\{clsid}\\InprocServer32"),
                ]
                .iter()
                .find_map(|probe| read_sz_at(hive, &format!("{CLASSES}\\{probe}"), None, wow64))
                .unwrap_or_default()
                .to_ascii_lowercase();
                if dll.is_empty() {
                    continue;
                }
                let label = if dll.contains("nilesoft") || dll.ends_with("\\shell.dll") {
                    "nilesoft"
                } else if dll.contains("openxx") {
                    "openxx"
                } else {
                    continue;
                };
                if !hits.iter().any(|hit| hit == label) {
                    hits.push(label.to_string());
                }
            }
        }
    }
    hits
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menu_sync_distinguishes_invalid_config_from_explicit_off_and_empty() {
        use std::sync::atomic::Ordering;
        let _test = crate::runtime::lock(&crate::CONFIG_TEST_LOCK);
        let _writer = crate::runtime::config_writer();
        let mut test_cfg = candykit_core::schema::AppConfig::default();
        test_cfg.ctx.enabled = true;
        test_cfg.ctx.copy.enabled = false;
        let old_app = crate::runtime::lock(&crate::CONFIG_APP).take();
        let old_blocked = crate::runtime::CTX_SYNC_BLOCKED.swap(false, Ordering::SeqCst);
        let old_failed = crate::runtime::CONFIG_LOAD_FAILED.swap(false, Ordering::SeqCst);
        assert!(desired_entries().is_err());
        test_cfg.ctx.enabled = false;
        *crate::runtime::lock(&crate::CONFIG_APP) = Some(std::sync::Arc::new(test_cfg.clone()));
        assert!(desired_entries().unwrap().is_empty());
        crate::runtime::CTX_SYNC_BLOCKED.store(true, Ordering::SeqCst);
        assert!(desired_entries().is_err());
        crate::runtime::CTX_SYNC_BLOCKED.store(false, Ordering::SeqCst);
        test_cfg.ctx.enabled = true;
        *crate::runtime::lock(&crate::CONFIG_APP) = Some(std::sync::Arc::new(test_cfg));
        assert!(desired_entries().unwrap().is_empty());
        *crate::runtime::lock(&crate::CONFIG_APP) = old_app;
        crate::runtime::CTX_SYNC_BLOCKED.store(old_blocked, Ordering::SeqCst);
        crate::runtime::CONFIG_LOAD_FAILED.store(old_failed, Ordering::SeqCst);
    }

    #[test]
    fn classic_marker_requires_matching_generation_or_explicit_legacy_confirmation() {
        assert_eq!(
            classify_classic_marker("10:20", Some("v2:10:20")),
            ClassicState::ByUs
        );
        assert_eq!(
            classify_classic_marker("10:21", Some("v2:10:20")),
            ClassicState::ByOther
        );
        assert_eq!(
            classify_classic_marker("10:20", Some("1")),
            ClassicState::Legacy
        );
        assert_eq!(
            classify_classic_marker("10:20", None),
            ClassicState::ByOther
        );
    }

    fn rule(id: &str, scope: &str) -> core_ctx::CtxRule {
        core_ctx::CtxRule {
            id: id.into(),
            title: id.into(),
            scope: scope.into(),
            command: "tool.exe".into(),
            ..Default::default()
        }
    }

    #[test]
    fn unified_menu_keeps_one_root_and_preserves_leaf_filters_and_handlers() {
        let rules = vec![
            core_ctx::CtxRule {
                patterns: vec!["*.txt".into()],
                selection_mode: core_ctx::SelectionMode::Together,
                args: "%*".into(),
                ..rule("file", core_ctx::SCOPE_FILE)
            },
            core_ctx::CtxRule {
                separator: true,
                ..Default::default()
            },
            rule("second", core_ctx::SCOPE_FILE),
            rule("bg", core_ctx::SCOPE_BACKGROUND),
        ];
        let grouped = build_grouped_entries(true, true, "app.exe", &rules);
        assert!(grouped.contains_key(&format!(
            "{CLASSES}\\AllFilesystemObjects\\shell\\{GROUP_VERB}"
        )));
        for root in COPY_ROOTS {
            assert!(grouped.contains_key(&format!("{CLASSES}\\{root}\\shell\\{GROUP_VERB}")));
            let menu = format!("{CLASSES}\\{root}\\{GROUP_MENU_KEY}\\shell");
            assert!(grouped.contains_key(&format!("{menu}\\000_{COPY_VERB}")));
            assert!(!grouped.contains_key(&format!("{CLASSES}\\{root}\\shell\\{RULES_VERB}")));
            assert!(!grouped.contains_key(&format!("{CLASSES}\\{root}\\shell\\{COPY_VERB}")));
        }
        for root in ["*", "Directory"] {
            assert!(!grouped.contains_key(&format!("{CLASSES}\\{root}\\shell\\{GROUP_VERB}")));
            assert!(!grouped.contains_key(&format!("{CLASSES}\\{root}\\shell\\{RULES_VERB}")));
        }
        let file = format!(
            "{CLASSES}\\AllFilesystemObjects\\{GROUP_MENU_KEY}\\shell\\CandyKitRule000_file"
        );
        assert!(grouped[&file].contains_key(&Some("AppliesTo".into())));
        let RegistryValue::Text(filter) = &grouped[&file][&Some("AppliesTo".into())] else {
            panic!("missing filter");
        };
        assert!(filter.contains("NOT (System.ItemType:=\"Directory\")"));
        assert!(filter.contains("System.FileExtension:=\".txt\""));
        assert_eq!(
            grouped[&file][&Some("MultiSelectModel".into())],
            RegistryValue::Text("Player".into())
        );
        assert!(grouped[&file].contains_key(&Some("CommandFlags".into())));
        assert!(grouped[&format!("{file}\\command")].contains_key(&Some("DelegateExecute".into())));
        assert!(
            !grouped
                .keys()
                .any(|path| path.contains("Directory\\") && path.contains("_file"))
        );
        // Every cascade reference resolves to an existing nonempty child list.
        for values in grouped.values() {
            if let Some(RegistryValue::Text(target)) =
                values.get(&Some("ExtendedSubCommandsKey".into()))
            {
                let prefix = format!("{CLASSES}\\{target}\\shell\\");
                assert!(grouped.keys().any(|path| path.starts_with(&prefix)));
            }
        }
        let rules_only = build_grouped_entries(true, false, "app.exe", &rules);
        assert!(!rules_only.contains_key(&format!("{CLASSES}\\Drive\\shell\\{GROUP_VERB}")));
        assert!(!rules_only.contains_key(&format!("{CLASSES}\\Directory\\shell\\{GROUP_VERB}")));
        assert!(build_grouped_entries(true, false, "app.exe", &[]).is_empty());
        assert!(build_grouped_entries(false, true, "app.exe", &rules).is_empty());
    }

    #[test]
    fn cascades_keep_scope_filters_background_parameters_and_containers() {
        let file = core_ctx::CtxRule {
            patterns: vec!["*.txt".into()],
            ..rule("file", core_ctx::SCOPE_FILE)
        };
        let map = build_entries(
            true,
            false,
            true,
            "app.exe",
            &[file, rule("bg", core_ctx::SCOPE_BACKGROUND)],
        );
        let file_path = format!("{CLASSES}\\*\\{RULES_MENU_KEY}\\shell\\CandyKitRule000_file");
        assert!(map[&file_path].contains_key(&Some("AppliesTo".into())));
        assert!(contains_registry_path(
            &map,
            &file_path.to_ascii_lowercase()
        ));
        assert!(!map.keys().any(|path| path.contains("Directory\\shell")));
        assert!(
            !map.keys()
                .any(|path| path.contains("Directory\\Background") && path.contains("_file"))
        );
        let bg = format!(
            "{CLASSES}\\Directory\\Background\\{RULES_MENU_KEY}\\shell\\CandyKitRule001_bg\\command"
        );
        assert_eq!(
            map[&bg][&None],
            RegistryValue::Text("\"app.exe\" ctx rule bg \"%V|\"".into())
        );
        for root in ["*", "Directory\\Background"] {
            assert!(map.contains_key(&format!("{CLASSES}\\{root}\\{RULES_MENU_KEY}")));
        }
    }

    #[test]
    fn reordering_changes_menu_order_and_trailing_separators_are_omitted() {
        let a = rule("a", core_ctx::SCOPE_FILE);
        let b = rule("b", core_ctx::SCOPE_FILE);
        for submenu in [false, true] {
            assert_ne!(
                build_entries(true, false, submenu, "app.exe", &[a.clone(), b.clone()]),
                build_entries(true, false, submenu, "app.exe", &[b.clone(), a.clone()])
            );
        }
        let separator = core_ctx::CtxRule {
            separator: true,
            ..Default::default()
        };
        let map = build_entries(
            true,
            false,
            true,
            "app.exe",
            &[a, separator.clone(), b, separator],
        );
        let flags: Vec<_> = map
            .iter()
            .filter(|(_, values)| values.contains_key(&Some("CommandFlags".into())))
            .collect();
        assert_eq!(flags.len(), 1);
        assert!(flags[0].0.ends_with("000_a"));
        assert!(build_entries(true, false, true, "app.exe", &[]).is_empty());
    }

    #[test]
    fn copy_entries_delegate_complete_selections_and_preserve_background_commands() {
        let map = build_entries(true, true, false, "app.exe", &[]);
        for (path, values) in &map {
            if path.contains("\\shell\\00") && !path.ends_with("\\command") {
                assert_eq!(
                    values[&Some("MultiSelectModel".into())],
                    RegistryValue::Text("Player".into())
                );
            }
            if path.ends_with("\\command") {
                assert_eq!(
                    values.contains_key(&Some("DelegateExecute".into())),
                    !path.contains("Directory\\Background")
                );
            }
        }
        for index in 0..FORMATS.len() {
            let class = class_name(index);
            let server = &map[&format!("{CLASSES}\\CLSID\\{class}\\LocalServer32")];
            assert_eq!(
                server[&None],
                RegistryValue::Text("\"app.exe\" ctx-selection".into())
            );
        }
        assert!(
            !map.keys()
                .any(|path| path.contains("Directory\\Background")
                    && path.contains("ctx_copy_target"))
        );
    }

    #[test]
    fn rule_selection_modes_register_their_model_and_complete_selection_handler() {
        for (mode, model) in [
            (core_ctx::SelectionMode::Single, "Single"),
            (core_ctx::SelectionMode::Each, "Document"),
            (core_ctx::SelectionMode::Together, "Player"),
        ] {
            let rule = core_ctx::CtxRule {
                id: "selected".into(),
                title: "Selected".into(),
                command: "tool.exe".into(),
                args: "%*".into(),
                scope: core_ctx::SCOPE_ALL.into(),
                selection_mode: mode,
                ..Default::default()
            };
            let map = build_entries(true, false, true, "app.exe", std::slice::from_ref(&rule));
            let grouped =
                build_grouped_entries(true, false, "app.exe", std::slice::from_ref(&rule));
            for (map, root, verb) in [
                (&map, "*", RULES_VERB),
                (&grouped, "AllFilesystemObjects", GROUP_VERB),
            ] {
                assert_eq!(
                    map[&format!("{CLASSES}\\{root}\\shell\\{verb}")]
                        [&Some("MultiSelectModel".into())],
                    RegistryValue::Text(model.into())
                );
            }
            let with_copy = build_grouped_entries(true, true, "app.exe", &[rule]);
            assert_eq!(
                with_copy[&format!("{CLASSES}\\AllFilesystemObjects\\shell\\{GROUP_VERB}")]
                    [&Some("MultiSelectModel".into())],
                RegistryValue::Text("Player".into())
            );
            let class = class_name(RULE_CLASS);
            assert!(map.contains_key(&format!("{CLASSES}\\CLSID\\{class}\\LocalServer32")));
            for (path, values) in &map {
                if path.ends_with("_selected") {
                    assert_eq!(
                        values[&Some("MultiSelectModel".into())],
                        RegistryValue::Text(model.into())
                    );
                }
                if path.ends_with("\\command") {
                    assert_eq!(
                        values.contains_key(&Some("DelegateExecute".into())),
                        !path.contains("Directory\\Background")
                    );
                }
            }
        }
        assert!(build_entries(false, true, true, "app.exe", &[]).is_empty());
    }
}

// ===== Out-of-process Shell verb host (ctxselection) ======================
use std::cell::Cell;
use std::ffi::c_void;
use std::sync::Mutex;
use windows::Win32::Foundation::{
    CLASS_E_NOAGGREGATION, E_FAIL, E_POINTER, POINT, RPC_E_WRONG_THREAD,
};
use windows::Win32::System::Com::*;
use windows::Win32::UI::Shell::{
    IExecuteCommand, IExecuteCommand_Impl, IInitializeCommand, IInitializeCommand_Impl,
    IObjectWithSelection, IObjectWithSelection_Impl, IShellItemArray, SIGDN_FILESYSPATH,
};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, GUID, IUnknown, Interface, Ref, implement};

// Stable, application-owned CLSIDs. LocalServer32 works across bitness;
// no DLL is loaded into Explorer and no service is installed.
pub(crate) const FORMATS: [&str; 6] = ["full", "target", "dir", "name", "stem", "ext"];
pub(crate) const RULE_CLASS: usize = FORMATS.len();
pub(crate) const CLASS_COUNT: usize = RULE_CLASS + 1;
pub(crate) fn clsid(index: usize) -> GUID {
    GUID::from_u128(0x3751ee7b_2c46_4e8a_9e65_e03a29d36810 + index as u128)
}
pub(crate) fn class_name(index: usize) -> String {
    format!("{{{:?}}}", clsid(index))
}

thread_local! {
    static STARTUP: Cell<bool> = const { Cell::new(true) };
}

fn release_server() {
    unsafe {
        // COM atomically suspends activation when the last reference goes.
        if CoReleaseServerProcess() == 0 {
            PostQuitMessage(0);
        }
    }
}

fn release_startup() {
    STARTUP.with(|startup| {
        if startup.replace(false) {
            release_server();
        }
    });
}

struct StaInterface<T> {
    thread_id: u32,
    value: std::mem::ManuallyDrop<T>,
}

// SAFETY: `CopyCommand` disables agility (`Agile = false`) inside an STA
// local server, so COM keeps calls and final release on the STA thread.
// Access and drop check `GetCurrentThreadId() == self.thread_id` before
// touching the wrapped COM interface.
unsafe impl<T> Send for StaInterface<T> {}
unsafe impl<T> Sync for StaInterface<T> {}

impl<T> StaInterface<T> {
    fn new(value: T) -> Self {
        Self {
            thread_id: unsafe { windows::Win32::System::Threading::GetCurrentThreadId() },
            value: std::mem::ManuallyDrop::new(value),
        }
    }

    fn clone_on_sta(&self) -> Option<T>
    where
        T: Clone,
    {
        if unsafe { windows::Win32::System::Threading::GetCurrentThreadId() } == self.thread_id {
            Some((*self.value).clone())
        } else {
            None
        }
    }
}

impl<T> Drop for StaInterface<T> {
    fn drop(&mut self) {
        if unsafe { windows::Win32::System::Threading::GetCurrentThreadId() } == self.thread_id {
            unsafe { std::mem::ManuallyDrop::drop(&mut self.value) };
        }
    }
}

// Keep Shell proxies, state and server lifetime on the STA thread.
// windows-rs otherwise supplies the free-threaded marshaler by default.
#[implement(
    IExecuteCommand,
    IObjectWithSelection,
    IInitializeCommand,
    Agile = false
)]
struct CopyCommand {
    class: usize,
    rule_id: Mutex<Option<String>>,
    selection: Mutex<Option<StaInterface<IShellItemArray>>>,
}

fn rule_id_from_command(command: &str) -> Option<String> {
    let rest = command
        .strip_prefix("CandyKitRule")
        .or_else(|| command.strip_prefix("IdleTriggerRule"))?;
    let (index, id) = rest.split_once('_')?;
    if index.is_empty()
        || !index.bytes().all(|ch| ch.is_ascii_digit())
        || id.is_empty()
        || !id
            .bytes()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == b'-' || ch == b'_')
    {
        return None;
    }
    Some(id.to_owned())
}

impl IInitializeCommand_Impl for CopyCommand_Impl {
    fn Initialize(
        &self,
        command: &PCWSTR,
        _: Ref<StructuredStorage::IPropertyBag>,
    ) -> windows::core::Result<()> {
        if self.class == RULE_CLASS {
            let mut rule_id = crate::runtime::lock(&self.rule_id);
            *rule_id = None;
            if command.is_null() {
                return Err(E_POINTER.into());
            }
            let command =
                unsafe { command.to_string() }.map_err(|_| windows::core::Error::from(E_FAIL))?;
            *rule_id = Some(rule_id_from_command(&command).ok_or(E_FAIL)?);
        }
        Ok(())
    }
}

impl Drop for CopyCommand {
    fn drop(&mut self) {
        // Release proxies before the last server reference.
        match self.selection.get_mut() {
            Ok(slot) => {
                slot.take();
            }
            Err(poisoned) => {
                poisoned.into_inner().take();
            }
        }
        release_server();
    }
}

impl IObjectWithSelection_Impl for CopyCommand_Impl {
    fn SetSelection(&self, selection: Ref<IShellItemArray>) -> windows::core::Result<()> {
        // Drop any previous COM proxy outside the lock so STA re-entrancy
        // during out-of-proc Release cannot deadlock on self.selection.
        let previous = std::mem::replace(
            &mut *crate::runtime::lock(&self.selection),
            selection.cloned().map(StaInterface::new),
        );
        drop(previous);
        Ok(())
    }

    fn GetSelection(
        &self,
        iid: *const GUID,
        result: *mut *mut c_void,
    ) -> windows::core::Result<()> {
        if result.is_null() || iid.is_null() {
            return Err(E_POINTER.into());
        }
        unsafe { *result = std::ptr::null_mut() };
        let selection = {
            let guard = crate::runtime::lock(&self.selection);
            let slot = guard.as_ref().ok_or(E_FAIL)?;
            slot.clone_on_sta().ok_or(RPC_E_WRONG_THREAD)?
        };
        unsafe { selection.query(iid, result).ok() }
    }
}

impl IExecuteCommand_Impl for CopyCommand_Impl {
    fn SetKeyState(&self, _: u32) -> windows::core::Result<()> {
        Ok(())
    }
    fn SetParameters(&self, _: &PCWSTR) -> windows::core::Result<()> {
        Ok(())
    }
    fn SetPosition(&self, _: &POINT) -> windows::core::Result<()> {
        Ok(())
    }
    fn SetShowWindow(&self, _: i32) -> windows::core::Result<()> {
        Ok(())
    }
    fn SetNoShowUI(&self, _: BOOL) -> windows::core::Result<()> {
        Ok(())
    }
    fn SetDirectory(&self, _: &PCWSTR) -> windows::core::Result<()> {
        Ok(())
    }

    fn Execute(&self) -> windows::core::Result<()> {
        let selection = {
            let guard = crate::runtime::lock(&self.selection);
            let slot = guard.as_ref().ok_or(E_FAIL)?;
            slot.clone_on_sta().ok_or(RPC_E_WRONG_THREAD)?
        };
        let paths = selection_paths(&selection)?;
        let success = if self.class == RULE_CLASS {
            let id = crate::runtime::lock(&self.rule_id).clone().ok_or(E_FAIL)?;
            crate::ctx::exec::rule_selection(&id, &paths)
        } else {
            crate::ctx::exec::copy_selection(FORMATS[self.class], &paths)
        };
        if success { Ok(()) } else { Err(E_FAIL.into()) }
    }
}

fn selection_paths(selection: &IShellItemArray) -> windows::core::Result<Vec<String>> {
    let mut paths = Vec::new();
    unsafe {
        let count = selection.GetCount()?;
        if count == 0 {
            return Err(E_FAIL.into());
        }
        for index in 0..count {
            let item = selection.GetItemAt(index)?;
            let name = item.GetDisplayName(SIGDN_FILESYSPATH)?;
            let path = name.to_string();
            CoTaskMemFree(Some(name.0.cast()));
            // Abort before touching the clipboard if even one item fails.
            paths.push(path.map_err(|_| windows::core::Error::from(E_FAIL))?);
        }
    }
    Ok(paths)
}

#[implement(IClassFactory, Agile = false)]
struct Factory {
    class: usize,
}

impl IClassFactory_Impl for Factory_Impl {
    fn CreateInstance(
        &self,
        outer: Ref<IUnknown>,
        iid: *const GUID,
        result: *mut *mut c_void,
    ) -> windows::core::Result<()> {
        if result.is_null() || iid.is_null() {
            return Err(E_POINTER.into());
        }
        unsafe { *result = std::ptr::null_mut() };
        if outer.is_some() {
            return Err(CLASS_E_NOAGGREGATION.into());
        }
        unsafe {
            CoAddRefServerProcess();
        }
        let command: IUnknown = CopyCommand {
            class: self.class,
            rule_id: Mutex::new(None),
            selection: Mutex::new(None),
        }
        .into();
        release_startup();
        unsafe { command.query(iid, result).ok() }
    }
    fn LockServer(&self, lock: BOOL) -> windows::core::Result<()> {
        if lock.as_bool() {
            unsafe {
                CoAddRefServerProcess();
            }
        } else {
            release_server();
        }
        Ok(())
    }
}

pub(crate) fn run() -> i32 {
    unsafe {
        if CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_err() {
            return 1;
        }
        CoAddRefServerProcess(); // Activation has 30 seconds to arrive.
        let mut cookies = Vec::new();
        let result = (|| -> windows::core::Result<()> {
            for index in 0..CLASS_COUNT {
                let factory: IClassFactory = Factory { class: index }.into();
                cookies.push(CoRegisterClassObject(
                    &clsid(index),
                    &factory,
                    CLSCTX_LOCAL_SERVER,
                    REGCLS_MULTIPLEUSE | REGCLS_SUSPENDED,
                )?);
            }
            CoResumeClassObjects()?;
            let started = std::time::Instant::now();
            loop {
                let mut message = MSG::default();
                while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
                    if message.message == WM_QUIT {
                        return Ok(());
                    }
                    let _ = TranslateMessage(&message);
                    DispatchMessageW(&message);
                }
                if started.elapsed().as_secs() >= 30 {
                    release_startup();
                }
                MsgWaitForMultipleObjectsEx(None, 250, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
            }
        })();
        let _ = CoSuspendClassObjects();
        for cookie in cookies {
            let _ = CoRevokeClassObject(cookie);
        }
        release_startup();
        CoUninitialize();
        i32::from(result.is_err())
    }
}

#[cfg(test)]
mod selection_tests {
    use super::*;
    use windows::Win32::UI::Shell::{SHCreateShellItemArrayFromIDLists, SHParseDisplayName};

    #[test]
    fn command_identity_uses_rule_id_not_list_position() {
        assert_eq!(
            rule_id_from_command("CandyKitRule003_my_rule-2"),
            Some("my_rule-2".into())
        );
        assert_eq!(
            rule_id_from_command("CandyKitRule001_my_rule-2"),
            Some("my_rule-2".into())
        );
        // Legacy prefix stays accepted while Explorer caches pre-upgrade menus.
        assert_eq!(
            rule_id_from_command("IdleTriggerRule003_my_rule-2"),
            Some("my_rule-2".into())
        );
        for invalid in [
            "other",
            "CandyKitRule003_",
            "CandyKitRuleX_id",
            "CandyKitRule003_a:b",
            "IdleTriggerRule003_",
        ] {
            assert_eq!(rule_id_from_command(invalid), None);
        }
    }

    #[test]
    fn shell_selection_retains_all_items_order_and_unicode() {
        // Real Shell arrays exercise the native boundary without changing
        // registration, launching Explorer or touching the clipboard.
        unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().unwrap();
            struct Apartment;
            impl Drop for Apartment {
                fn drop(&mut self) {
                    unsafe { CoUninitialize() };
                }
            }
            let _apartment = Apartment;
            struct Fixture(std::path::PathBuf);
            impl Drop for Fixture {
                fn drop(&mut self) {
                    let _ = std::fs::remove_dir_all(&self.0);
                }
            }
            let fixture = Fixture(std::env::temp_dir().join(format!(
                    "IdleTrigger-selection-{}-{}",
                    std::process::id(),
                    std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .unwrap()
                        .as_nanos()
                )));
            std::fs::create_dir(&fixture.0).unwrap();
            let file = fixture.0.join("中文 空格 % &.txt");
            let folder = fixture.0.join("folder.with.dots");
            std::fs::write(&file, b"selection fixture").unwrap();
            std::fs::create_dir(&folder).unwrap();
            let expected = [folder, file].map(|path| path.to_str().unwrap().to_owned());
            let mut pidls = Vec::new();
            for path in &expected {
                let mut pidl = std::ptr::null_mut();
                SHParseDisplayName(
                    &windows::core::HSTRING::from(path),
                    None,
                    &mut pidl,
                    0,
                    None,
                )
                .unwrap();
                pidls.push(pidl);
            }
            let pointers: Vec<_> = pidls.iter().map(|pidl| *pidl as *const _).collect();
            let selection = SHCreateShellItemArrayFromIDLists(&pointers);
            for pidl in pidls {
                CoTaskMemFree(Some(pidl.cast()));
            }
            let selection = selection.unwrap();
            // CI may expose TEMP through an 8.3 alias (RUNNER~1), while
            // Shell returns long paths. Compare canonical paths without
            // weakening item count, ordering or Unicode file identity.
            let canonical = |paths: &[String]| {
                paths
                    .iter()
                    .map(|path| std::fs::canonicalize(path).unwrap())
                    .collect::<Vec<_>>()
            };
            assert_eq!(
                canonical(&selection_paths(&selection).unwrap()),
                canonical(&expected)
            );
        }
    }

    #[test]
    fn copy_command_is_non_agile_and_roundtrips_selection() {
        const IID_IAGILE_OBJECT: GUID = GUID::from_u128(0x94ea2b94_e9cc_49e0_c0ff_ee64ca8f5b90);
        unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().unwrap();
            struct Apartment;
            impl Drop for Apartment {
                fn drop(&mut self) {
                    unsafe { CoUninitialize() };
                }
            }
            let _apartment = Apartment;

            // Keep server count above zero during CopyCommand::drop so this
            // unit test does not post WM_QUIT onto the runner thread.
            CoAddRefServerProcess();
            CoAddRefServerProcess();
            {
                let command: IUnknown = CopyCommand {
                    class: 0,
                    rule_id: Mutex::new(None),
                    selection: Mutex::new(None),
                }
                .into();

                let _exec: IExecuteCommand = command.cast().unwrap();
                let _init: IInitializeCommand = command.cast().unwrap();
                let with_sel: IObjectWithSelection = command.cast().unwrap();

                let mut agile = std::ptr::null_mut();
                assert_eq!(
                    command.query(&IID_IAGILE_OBJECT, &mut agile),
                    windows::Win32::Foundation::E_NOINTERFACE
                );
                assert!(agile.is_null());

                let mut pidl = std::ptr::null_mut();
                let exe = std::env::current_exe().unwrap();
                SHParseDisplayName(
                    &windows::core::HSTRING::from(exe.to_str().unwrap()),
                    None,
                    &mut pidl,
                    0,
                    None,
                )
                .unwrap();
                let selection = SHCreateShellItemArrayFromIDLists(&[pidl as *const _]);
                CoTaskMemFree(Some(pidl.cast()));
                let selection = selection.unwrap();

                with_sel.SetSelection(&selection).unwrap();
                let roundtrip: IShellItemArray = with_sel.GetSelection().unwrap();
                assert_eq!(roundtrip.GetCount().unwrap(), 1);

                // Replacing and clearing selection must release the previous proxy cleanly.
                with_sel.SetSelection(&selection).unwrap();
                with_sel.SetSelection(None).unwrap();
                assert!(with_sel.GetSelection::<IShellItemArray>().is_err());
            }
            CoReleaseServerProcess();
        }
    }

    #[test]
    fn enhancements_preserve_applies_to_and_respect_grouped_mode() {
        let mut grouped_only_dll = BTreeMap::new();
        append_enhancements(
            &mut grouped_only_dll,
            true,
            "C:\\App\\CandyKit.exe",
            EnhFlags {
                reg_dll: true,
                ..Default::default()
            },
        );
        let group_verb = format!("{CLASSES}\\AllFilesystemObjects\\shell\\{GROUP_VERB}");
        let parent = grouped_only_dll.get(&group_verb).expect("group verb");
        assert!(
            matches!(
                parent.get(&Some("AppliesTo".into())),
                Some(RegistryValue::Text(aqs)) if aqs.contains(".dll") && aqs.contains(".ocx")
            ),
            "grouped parent must retain AppliesTo when only conditional enhancements exist"
        );

        let mut ungrouped_all = BTreeMap::new();
        append_enhancements(
            &mut ungrouped_all,
            false,
            "C:\\App\\CandyKit.exe",
            EnhFlags {
                copy_content: true,
                file_hash: true,
                perm_delete: true,
                open_terminal: true,
                open_admin_terminal: true,
                take_ownership: true,
                toggle_hidden: true,
                reg_dll: true,
                unblock: true,
                copy_tree: true,
            },
        );
        assert!(
            ungrouped_all.contains_key(&format!("{CLASSES}\\*\\shell\\CandyKitEnh_copy_content"))
        );
        assert!(ungrouped_all.contains_key(&format!("{CLASSES}\\*\\shell\\CandyKitEnh_file_hash")));
        assert!(ungrouped_all.contains_key(&format!(
            "{CLASSES}\\AllFilesystemObjects\\shell\\CandyKitEnh_perm_delete"
        )));
        assert!(ungrouped_all.contains_key(&format!(
            "{CLASSES}\\Directory\\Background\\shell\\CandyKitEnh_toggle_hidden"
        )));
        assert!(ungrouped_all.contains_key(&format!("{CLASSES}\\*\\shell\\CandyKitEnh_reg_dll")));
        assert!(ungrouped_all.contains_key(&format!("{CLASSES}\\*\\shell\\CandyKitEnh_unreg_dll")));
    }
}
