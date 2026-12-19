//! Windows Task Scheduler COM scanner & mutator (`ITaskService`).

use std::collections::HashMap;

use windows::Win32::Foundation::VARIANT_BOOL;
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize,
};
use windows::Win32::System::TaskScheduler::{
    IExecAction, IRegisteredTask, ITaskFolder, ITaskService, TASK_ACTION_EXEC, TASK_ACTION_TYPE,
    TASK_ENUM_HIDDEN, TASK_RUNLEVEL_HIGHEST, TASK_RUNLEVEL_TYPE, TASK_STATE_DISABLED,
    TASK_STATE_RUNNING, TASK_TRIGGER_BOOT, TASK_TRIGGER_DAILY, TASK_TRIGGER_LOGON,
    TASK_TRIGGER_MONTHLY, TASK_TRIGGER_MONTHLYDOW, TASK_TRIGGER_TIME, TASK_TRIGGER_TYPE2,
    TASK_TRIGGER_WEEKLY, TaskScheduler,
};
use windows::Win32::System::Variant::VARIANT;
use windows::core::{BSTR, Interface};

use super::{
    BinaryMeta, ScheduledTaskItem, TaskRunState, TaskTriggerKind, extract_app_icon,
    extract_exe_path, inspect_binary, is_microsoft_string,
};

struct ComGuard(bool);
impl ComGuard {
    fn init() -> Self {
        let ok = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).is_ok() };
        Self(ok)
    }
}
impl Drop for ComGuard {
    fn drop(&mut self) {
        if self.0 {
            unsafe { CoUninitialize() };
        }
    }
}

fn connect_task_service() -> Result<ITaskService, String> {
    let svc: ITaskService = unsafe { CoCreateInstance(&TaskScheduler, None, CLSCTX_INPROC_SERVER) }
        .map_err(|e| e.to_string())?;
    let empty = VARIANT::default();
    unsafe { svc.Connect(&empty, &empty, &empty, &empty) }.map_err(|e| e.to_string())?;
    Ok(svc)
}

pub fn scan_scheduled_tasks(
    lang: candykit_core::i18n::Lang,
    cache: &mut HashMap<String, BinaryMeta>,
) -> Vec<ScheduledTaskItem> {
    let _com = ComGuard::init();
    let Ok(svc) = connect_task_service() else {
        return Vec::new();
    };
    let Ok(root) = (unsafe { svc.GetFolder(&BSTR::from("\\")) }) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut icon_cache: HashMap<String, Option<cpui::Bitmap>> = HashMap::new();
    walk_folder(&root, lang, cache, &mut icon_cache, &mut out, 0);
    out.sort_by(|a, b| {
        a.is_microsoft
            .cmp(&b.is_microsoft)
            .then_with(|| b.enabled.cmp(&a.enabled))
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    out
}

fn walk_folder(
    folder: &ITaskFolder,
    lang: candykit_core::i18n::Lang,
    cache: &mut HashMap<String, BinaryMeta>,
    icon_cache: &mut HashMap<String, Option<cpui::Bitmap>>,
    out: &mut Vec<ScheduledTaskItem>,
    depth: usize,
) {
    if depth > 6 {
        return;
    }
    let folder_path = unsafe { folder.Path() }
        .map(|b| b.to_string())
        .unwrap_or_else(|_| "\\".into());

    if let Ok(tasks) = unsafe { folder.GetTasks(TASK_ENUM_HIDDEN.0) }
        && let Ok(count) = unsafe { tasks.Count() }
    {
        for i in 1..=count {
            let idx = VARIANT::from(i);
            let Ok(task) = (unsafe { tasks.get_Item(&idx) }) else {
                continue;
            };
            if let Some(item) = inspect_task(&task, &folder_path, lang, cache, icon_cache) {
                out.push(item);
            }
        }
    }

    if let Ok(subs) = unsafe { folder.GetFolders(0) }
        && let Ok(count) = unsafe { subs.Count() }
    {
        for i in 1..=count {
            let idx = VARIANT::from(i);
            if let Ok(sub) = unsafe { subs.get_Item(&idx) } {
                walk_folder(&sub, lang, cache, icon_cache, out, depth + 1);
            }
        }
    }
}

fn inspect_task(
    task: &IRegisteredTask,
    folder_path: &str,
    lang: candykit_core::i18n::Lang,
    cache: &mut HashMap<String, BinaryMeta>,
    icon_cache: &mut HashMap<String, Option<cpui::Bitmap>>,
) -> Option<ScheduledTaskItem> {
    let name = unsafe { task.Name() }.ok()?.to_string();
    let full_path = unsafe { task.Path() }.ok()?.to_string();
    let enabled = unsafe { task.Enabled() }
        .map(|b| b.as_bool())
        .unwrap_or(false);
    let raw_state = unsafe { task.State() }.ok();
    let state = match raw_state {
        Some(s) if s == TASK_STATE_RUNNING => TaskRunState::Running,
        Some(s) if s == TASK_STATE_DISABLED => TaskRunState::Disabled,
        _ if !enabled => TaskRunState::Disabled,
        _ => TaskRunState::Ready,
    };

    let last_run = unsafe { task.LastRunTime() }
        .ok()
        .and_then(format_ole_date)
        .unwrap_or_else(|| "—".into());
    let next_run = if state == TaskRunState::Running {
        candykit_core::i18n::get(lang, candykit_core::i18n::MsgKey::StartupTaskRunning).into()
    } else if !enabled {
        "—".into()
    } else {
        unsafe { task.NextRunTime() }
            .ok()
            .and_then(format_ole_date)
            .unwrap_or_else(|| "—".into())
    };
    let last_result_code = unsafe { task.LastTaskResult() }.unwrap_or(0);

    let mut author = String::new();
    let mut requires_admin = true;
    let mut trigger_kind = TaskTriggerKind::Other;
    let mut trigger_text: String =
        candykit_core::i18n::get(lang, candykit_core::i18n::MsgKey::StartupTaskTriggerOther).into();
    let mut command = String::new();

    if let Ok(def) = unsafe { task.Definition() } {
        if let Ok(reg_info) = unsafe { def.RegistrationInfo() } {
            let mut b = BSTR::new();
            if unsafe { reg_info.Author(&mut b) }.is_ok() {
                author = b.to_string().trim().to_string();
            }
        }
        if let Ok(principal) = unsafe { def.Principal() } {
            let mut lvl = TASK_RUNLEVEL_TYPE::default();
            if unsafe { principal.RunLevel(&mut lvl) }.is_ok() {
                requires_admin = lvl == TASK_RUNLEVEL_HIGHEST
                    || folder_path.to_ascii_lowercase().starts_with("\\microsoft");
            }
        }
        if let Ok(triggers) = unsafe { def.Triggers() } {
            let mut cnt = 0i32;
            if unsafe { triggers.Count(&mut cnt) }.is_ok()
                && cnt > 0
                && let Ok(tr) = unsafe { triggers.get_Item(1) }
            {
                let mut ty = TASK_TRIGGER_TYPE2::default();
                if unsafe { tr.Type(&mut ty) }.is_ok() {
                    match ty {
                        t if t == TASK_TRIGGER_LOGON => {
                            trigger_kind = TaskTriggerKind::Logon;
                            trigger_text = candykit_core::i18n::get(
                                lang,
                                candykit_core::i18n::MsgKey::StartupTaskTriggerLogon,
                            )
                            .into();
                        }
                        t if t == TASK_TRIGGER_BOOT => {
                            trigger_kind = TaskTriggerKind::Boot;
                            trigger_text = candykit_core::i18n::get(
                                lang,
                                candykit_core::i18n::MsgKey::StartupTaskTriggerBoot,
                            )
                            .into();
                        }
                        t if t == TASK_TRIGGER_DAILY
                            || t == TASK_TRIGGER_WEEKLY
                            || t == TASK_TRIGGER_MONTHLY
                            || t == TASK_TRIGGER_MONTHLYDOW
                            || t == TASK_TRIGGER_TIME =>
                        {
                            trigger_kind = TaskTriggerKind::Schedule;
                            trigger_text = candykit_core::i18n::get(
                                lang,
                                candykit_core::i18n::MsgKey::StartupTaskTriggerSchedule,
                            )
                            .into();
                        }
                        _ => {}
                    }
                }
            }
        }
        if let Ok(actions) = unsafe { def.Actions() } {
            let mut cnt = 0i32;
            if unsafe { actions.Count(&mut cnt) }.is_ok()
                && cnt > 0
                && let Ok(act) = unsafe { actions.get_Item(1) }
            {
                let mut act_ty = TASK_ACTION_TYPE::default();
                if unsafe { act.Type(&mut act_ty) }.is_ok()
                    && act_ty == TASK_ACTION_EXEC
                    && let Ok(exec) = act.cast::<IExecAction>()
                {
                    let mut exe_b = BSTR::new();
                    let mut args_b = BSTR::new();
                    let _ = unsafe { exec.Path(&mut exe_b) };
                    let _ = unsafe { exec.Arguments(&mut args_b) };
                    let exe_s = exe_b.to_string();
                    let args_s = args_b.to_string();
                    command = if args_s.trim().is_empty() {
                        exe_s
                    } else {
                        format!("{exe_s} {args_s}")
                    };
                }
            }
        }
    }

    let target_path = extract_exe_path(&command);
    let meta = inspect_binary(&target_path, cache, false);
    let path_is_ms = folder_path.to_ascii_lowercase().starts_with("\\microsoft");
    let author_is_ms = is_microsoft_string(&author);
    let is_microsoft = path_is_ms || author_is_ms || meta.is_microsoft;

    if author.is_empty() {
        author = if !meta.publisher.is_empty() {
            meta.publisher
        } else if path_is_ms {
            "Microsoft Windows".into()
        } else {
            candykit_core::i18n::get(lang, candykit_core::i18n::MsgKey::StartupUnknownAuthor).into()
        };
    }

    // Extract real app icons for third-party tasks (fast & visually distinguishes them from system tasks).
    let (icon, icon_light_glyph, icon_dark_glyph) = if is_microsoft {
        (None, false, false)
    } else {
        extract_app_icon(&target_path, icon_cache)
    };

    Some(ScheduledTaskItem {
        id: format!("task:{}", full_path.to_ascii_lowercase()),
        name,
        folder: folder_path.to_string(),
        full_path,
        author,
        is_microsoft,
        trigger_kind,
        trigger_text,
        state,
        enabled,
        requires_admin,
        last_run,
        next_run,
        last_result_code,
        command,
        target_path,
        icon,
        icon_light_glyph,
        icon_dark_glyph,
    })
}

fn format_ole_date(ole: f64) -> Option<String> {
    if ole <= 36526.0 || !ole.is_finite() {
        // <= 2000-01-01 (not set / sentinel)
        return None;
    }
    let whole_days = ole.floor() as i64;
    let frac = (ole - ole.floor()).clamp(0.0, 0.999_999);
    let total_mins = (frac * 1440.0).floor() as u32;
    let hour = (total_mins / 60).min(23);
    let min = total_mins % 60;
    // OLE day 0 = 1899-12-30; Unix day 0 (1970-01-01) = OLE day 25569.
    let z = whole_days - 25569 + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = (z - era * 146097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = y + i64::from(m <= 2);
    if !(2000..=2100).contains(&year) {
        return None;
    }
    Some(format!("{year:04}-{m:02}-{d:02} {hour:02}:{min:02}"))
}

pub fn set_task_enabled(full_path: &str, enable: bool) -> Result<(), String> {
    let _com = ComGuard::init();
    let svc = connect_task_service()?;
    let root = unsafe { svc.GetFolder(&BSTR::from("\\")) }.map_err(|e| e.to_string())?;
    let rel = full_path.trim_start_matches('\\');
    let task = unsafe { root.GetTask(&BSTR::from(rel)) }.map_err(|e| e.to_string())?;
    unsafe { task.SetEnabled(VARIANT_BOOL::from(enable)) }.map_err(|e| e.to_string())
}

pub fn run_task_now(full_path: &str) -> Result<(), String> {
    let _com = ComGuard::init();
    let svc = connect_task_service()?;
    let root = unsafe { svc.GetFolder(&BSTR::from("\\")) }.map_err(|e| e.to_string())?;
    let rel = full_path.trim_start_matches('\\');
    let task = unsafe { root.GetTask(&BSTR::from(rel)) }.map_err(|e| e.to_string())?;
    let empty = VARIANT::default();
    unsafe { task.Run(&empty) }
        .map(|_| ())
        .map_err(|e| e.to_string())
}

pub fn format_result_code(code: i32, lang: candykit_core::i18n::Lang) -> String {
    let u = code as u32;
    match u {
        0 => candykit_core::i18n::get(lang, candykit_core::i18n::MsgKey::StartupResultOk).into(),
        0x0004_1301 => {
            candykit_core::i18n::get(lang, candykit_core::i18n::MsgKey::StartupResultRunning).into()
        }
        0x0004_1303 => {
            candykit_core::i18n::get(lang, candykit_core::i18n::MsgKey::StartupResultNotRun).into()
        }
        _ => format!("0x{u:X}"),
    }
}
