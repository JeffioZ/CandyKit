//! Context-menu execution: the `ctx` CLI arm, clipboard writes, rule
//! spawning, and single-selection clipboard operations through IPC.
//!
//! Registry verbs launch `CandyKit.exe ctx ...`; with the tray running,
//! the short-lived process forwards over the named pipe and the IPC server
//! thread answers with the operation result without a UI round trip.
//! Rule requests spawn their target directly from the
//! server thread. Without a running instance everything executes locally.

use candykit_core::ctx_menu as core_ctx;
use candykit_core::i18n::MsgKey;
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
};
use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::{SW_HIDE, SW_SHOWNORMAL};
use windows::core::PCWSTR;

use crate::wide;

/// IPC message arm prefix, kept in sync with `ipc::dispatch`.
const IPC_PREFIX: &str = "ctx:";
const COPY_SETTINGS_REQUEST: &str = "ctx:copy-settings";
const COPY_SETTINGS_REPLY: &str = "ok ctx-settings:";

/// The rule list published by every config commit (mirrors how automation
/// rules are reloaded from the document inside the writer boundary).
pub(crate) static CTX_RULES: Mutex<Vec<core_ctx::CtxRule>> = Mutex::new(Vec::new());

pub(crate) fn reload_rules() {
    let rules = crate::runtime::config_app()
        .map(|app| core_ctx::prepare_rules(app.ctx.rules).0)
        .unwrap_or_default();
    *crate::runtime::lock(&CTX_RULES) = rules;
}

/// The pipe protocol trims whitespace and splits on ':' — percent-encode the
/// path so trailing spaces and tabs survive (':' stays raw; the parser takes
/// the remainder after the third colon).
fn pct_encode(text: &str) -> String {
    let mut output = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '%' => output.push_str("%25"),
            ' ' => output.push_str("%20"),
            '\t' => output.push_str("%09"),
            '\r' => output.push_str("%0D"),
            '\n' => output.push_str("%0A"),
            _ => output.push(ch),
        }
    }
    output
}

fn pct_decode(text: &str) -> String {
    let bytes: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == '%' && index + 3 <= bytes.len() {
            let hex: String = bytes[index + 1..index + 3].iter().collect();
            if let Ok(byte) = u8::from_str_radix(&hex, 16)
                && let Some(ch) = char::from_u32(byte as u32)
            {
                out.push(ch);
                index += 3;
                continue;
            }
        }
        out.push(bytes[index]);
        index += 1;
    }
    out
}

/// Lossless OsStr → String on Windows (unpaired surrogates yield None).
fn os_to_string(value: &OsStr) -> Option<String> {
    use std::os::windows::ffi::OsStrExt;
    String::from_utf16(&value.encode_wide().collect::<Vec<u16>>()).ok()
}

fn path_of(value: &OsStr) -> String {
    os_to_string(value).unwrap_or_else(|| value.to_string_lossy().into_owned())
}

/// A real window owns the clipboard even in the short-lived CLI process.
pub(crate) fn copy_to_clipboard(text: &str) -> bool {
    use windows::Win32::Foundation::GlobalFree;
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, HWND_MESSAGE, WINDOW_EX_STYLE, WINDOW_STYLE,
    };
    unsafe {
        let Ok(owner) = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            windows::core::w!("STATIC"),
            None,
            WINDOW_STYLE(0),
            0,
            0,
            0,
            0,
            Some(HWND_MESSAGE),
            None,
            None,
            None,
        ) else {
            return false;
        };
        let mut written = false;
        for _ in 0..10 {
            if OpenClipboard(Some(owner)).is_err() {
                std::thread::sleep(std::time::Duration::from_millis(30));
                continue;
            }
            written = (|| {
                let wide: Vec<u16> = text.encode_utf16().chain([0]).collect();
                let Ok(handle) = GlobalAlloc(GMEM_MOVEABLE, wide.len() * 2) else {
                    return false;
                };
                let dst = GlobalLock(handle);
                if dst.is_null() {
                    let _ = GlobalFree(Some(handle));
                    return false;
                }
                std::ptr::copy_nonoverlapping(
                    wide.as_ptr().cast::<u8>(),
                    dst.cast::<u8>(),
                    wide.len() * 2,
                );
                let _ = GlobalUnlock(handle);
                let ok = EmptyClipboard().is_ok()
                    && SetClipboardData(
                        windows::Win32::System::Ole::CF_UNICODETEXT.0 as u32,
                        Some(windows::Win32::Foundation::HANDLE(handle.0)),
                    )
                    .is_ok();
                if !ok {
                    let _ = GlobalFree(Some(handle));
                }
                ok
            })();
            let _ = CloseClipboard();
            if written {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(30));
        }
        let _ = DestroyWindow(owner);
        written
    }
}

/// One requested copy shape: the raw path formatted per the menu entry.
fn formatted(format: &str, path: &str) -> String {
    let path = Path::new(path);
    match format {
        core_ctx::COPY_FORMAT_NAME => path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.to_string_lossy().into_owned()),
        core_ctx::COPY_FORMAT_DIR => path
            .parent()
            .map(|parent| parent.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.to_string_lossy().into_owned()),
        // Nilesoft Shell parity: name family without extension / extension
        // only (dot kept — ".pdf" pastes better than "pdf").
        core_ctx::COPY_FORMAT_STEM => path
            .file_stem()
            .map(|stem| stem.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.to_string_lossy().into_owned()),
        core_ctx::COPY_FORMAT_EXT => path
            .extension()
            .map(|ext| format!(".{}", ext.to_string_lossy()))
            .unwrap_or_default(),
        // Nilesoft sel.lnk parity: shortcuts copy the real target path;
        // anything else falls back to the full path so the menu item never
        // yields garbage.
        core_ctx::COPY_FORMAT_TARGET => {
            let is_lnk = path
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("lnk"));
            if is_lnk {
                resolve_lnk(&path.to_string_lossy())
                    .unwrap_or_else(|| path.to_string_lossy().into_owned())
            } else {
                path.to_string_lossy().into_owned()
            }
        }
        _ => path.to_string_lossy().into_owned(),
    }
}

/// Resolves a .lnk to its target path via the shell's own link parser
/// (short-lived COM apartment; both the pipe server thread and the local
/// fallback process arrive uninitialized).
fn resolve_lnk(path: &str) -> Option<String> {
    use windows::Win32::System::Com::{
        CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
        CoUninitialize, STGM_READ,
    };
    use windows::Win32::UI::Shell::{IShellLinkW, SLGP_UNCPRIORITY, ShellLink};
    use windows::core::Interface;

    unsafe {
        // RPC_E_CHANGED_MODE (~0x80010106): the thread already runs in the
        // other apartment — the link parser still works, just skip uninit.
        let changed_mode: i32 = 0x8001_0106u32 as i32;
        let apartment = CoInitializeEx(None, COINIT_APARTMENTTHREADED).0;
        let owned = if apartment >= 0 {
            true
        } else if apartment == changed_mode {
            false
        } else {
            return None;
        };
        let result = (|| {
            let link: IShellLinkW =
                CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
            let wide = windows::core::HSTRING::from(path);
            // IPersistFile::Load is the shell's own .lnk reader.
            let file: windows::Win32::System::Com::IPersistFile = link.cast().ok()?;
            file.Load(&wide, STGM_READ).ok()?;
            let mut buffer = [0u16; 32768];
            let mut find = windows::Win32::Storage::FileSystem::WIN32_FIND_DATAW::default();
            // SLGP_UNCPRIORITY keeps mapped-drive forms readable.
            link.GetPath(&mut buffer, &mut find, SLGP_UNCPRIORITY.0 as u32)
                .ok()?;
            let len = buffer.iter().position(|ch| *ch == 0).unwrap_or(0);
            if len == 0 {
                return None;
            }
            Some(String::from_utf16_lossy(&buffer[..len]))
        })();
        if owned {
            CoUninitialize();
        }
        result
    }
}

/// Loads copy-path preferences from the resolved config location — the
/// local fallback path runs before (or without) the tray instance, so it
/// only reads and never migrates.
fn local_copy_settings() -> (String, String) {
    let config = candykit_core::schema::load_config(&crate::paths::read_config_path())
        .map(|l| l.config)
        .unwrap_or_default();
    (
        config.ctx.copy.quote.as_str().to_string(),
        config.ctx.copy.separator.as_str().to_string(),
    )
}

fn selection_copy_settings() -> Option<(String, String)> {
    let reply = crate::ipc::send(COPY_SETTINGS_REQUEST);
    copy_settings_reply(reply.as_deref(), || {
        // No reply can also mean a busy pipe or a tray that is still starting.
        // Fall back only after checking both current and legacy singletons.
        match crate::single_instance::running() {
            Ok(false) => Some(local_copy_settings()),
            _ => None,
        }
    })
}

fn copy_settings_reply(
    reply: Option<&str>,
    without_tray: impl FnOnce() -> Option<(String, String)>,
) -> Option<(String, String)> {
    let Some(reply) = reply else {
        return without_tray();
    };
    let (quote, separator) = reply.strip_prefix(COPY_SETTINGS_REPLY)?.split_once(':')?;
    if !matches!(quote, "auto" | "always" | "none") || !matches!(separator, "newline" | "space") {
        return None;
    }
    Some((quote.into(), separator.into()))
}

/// A complete Shell selection is formatted before opening the clipboard.
/// Never send individual paths through IPC: that would lose batch identity.
pub(crate) fn copy_selection(format: &str, paths: &[String]) -> bool {
    if paths.is_empty() || !valid_copy_format(format) {
        return false;
    }
    let Some((quote, separator)) = selection_copy_settings() else {
        return false;
    };
    let values: Vec<_> = paths.iter().map(|path| formatted(format, path)).collect();
    copy_to_clipboard(&core_ctx::format_paths(&values, &quote, &separator))
}

/// Registry entry point. Failure is visible and returns nonzero; an
/// ambiguous IPC reply is never replayed locally.
pub fn run_ctx(args: &[OsString]) -> i32 {
    let language = candykit_core::schema::load_config(&crate::paths::read_config_path())
        .map(|l| l.config.app.language)
        .unwrap_or_default();
    crate::apply_language(language.as_str());
    let Some(kind) = args.first().and_then(|value| value.to_str()) else {
        return 1;
    };
    let Some(path_os) = args.get(2) else {
        return 1;
    };
    let param = args
        .get(1)
        .map(|value| value.to_string_lossy().into_owned())
        .unwrap_or_default();
    let path = path_of(path_os);
    // New registry commands append a non-path character inside the quotes
    // so a root such as C:\ does not consume the closing quote. Old verbs
    // and direct CLI calls without the sentinel remain supported.
    let path = path.strip_suffix('|').unwrap_or(&path).to_string();
    if kind == "enh" {
        return if run_enhancement(&param, &path) {
            0
        } else {
            crate::warn_dialog("", &crate::t_pub(MsgKey::CtxActionFailed));
            1
        };
    }
    let success =
        match crate::ipc::send(&format!("{IPC_PREFIX}{kind}:{param}:{}", pct_encode(&path))) {
            Some(reply) => reply == "ok ctx",
            None if matches!(crate::single_instance::running(), Ok(false)) => match kind {
                "copy" if valid_copy_format(&param) => {
                    let (quote, separator) = local_copy_settings();
                    copy_to_clipboard(&core_ctx::format_paths(
                        &[formatted(&param, &path)],
                        &quote,
                        &separator,
                    ))
                }
                "rule" => local_rule(&param).is_some_and(|rule| spawn_rule(&rule, &path)),
                _ => false,
            },
            None => false,
        };
    if success {
        0
    } else {
        crate::warn_dialog("", &crate::t_pub(MsgKey::CtxActionFailed));
        1
    }
}

fn valid_copy_format(format: &str) -> bool {
    matches!(
        format,
        core_ctx::COPY_FORMAT_FULL
            | core_ctx::COPY_FORMAT_NAME
            | core_ctx::COPY_FORMAT_DIR
            | core_ctx::COPY_FORMAT_STEM
            | core_ctx::COPY_FORMAT_EXT
            | core_ctx::COPY_FORMAT_TARGET
    )
}

fn local_rule(id: &str) -> Option<core_ctx::CtxRule> {
    let loaded = candykit_core::schema::load_config(&crate::paths::read_config_path()).ok()?;
    if !loaded.config.ctx.enabled {
        return None;
    }
    let (rules, issues) = core_ctx::prepare_rules(loaded.config.ctx.rules);
    rules
        .into_iter()
        .enumerate()
        .find(|(index, rule)| rule.id == id && !issues.iter().any(|issue| issue.index == *index))
        .map(|(_, rule)| rule)
}

/// Read one saved rule from the running tray; never replay a failed IPC locally.
pub(crate) fn rule_selection(id: &str, paths: &[String]) -> bool {
    let request = |offset| crate::ipc::send(&format!("ctx:rule-settings:{offset}:{id}"));
    let rule = match request(0) {
        Some(reply) => read_rule_chunks(id, reply, request),
        None => match crate::single_instance::running() {
            Ok(false) => local_rule(id),
            _ => None,
        },
    };
    rule.is_some_and(|rule| spawn_selection(&rule, paths))
}

const MAX_RULE_REPLY: usize = 256 * 1024;
fn rule_revision(json: &str) -> String {
    use std::hash::{Hash, Hasher};
    let mut hash = std::collections::hash_map::DefaultHasher::new();
    json.hash(&mut hash);
    format!("{:x}", hash.finish())
}

/// Keep each reply within the pipe's 4 KiB message bound, without splitting UTF-8.
fn rule_chunk(rule: &core_ctx::CtxRule, offset: usize) -> Option<String> {
    let json = rule.to_json();
    if json.len() > MAX_RULE_REPLY || offset >= json.len() || !json.is_char_boundary(offset) {
        return None;
    }
    let mut end = (offset + 1800).min(json.len());
    while !json.is_char_boundary(end) {
        end -= 1;
    }
    // Hex avoids the pipe's whitespace trimming changing a chunk boundary.
    let chunk = candykit_core::encoding::hex_lower(&json.as_bytes()[offset..end]);
    Some(format!(
        "ok ctx-rule:{}:{}:{chunk}",
        rule_revision(&json),
        json.len()
    ))
}

fn read_rule_chunks(
    id: &str,
    mut reply: String,
    request: impl Fn(usize) -> Option<String>,
) -> Option<core_ctx::CtxRule> {
    let mut json = String::new();
    let mut version = None;
    loop {
        let mut parts = reply.strip_prefix("ok ctx-rule:")?.splitn(3, ':');
        let revision = parts.next()?;
        let total = parts.next()?.parse::<usize>().ok()?;
        let encoded = parts.next()?;
        if !encoded.is_ascii() || encoded.len() % 2 != 0 {
            return None;
        }
        let bytes = (0..encoded.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&encoded[i..i + 2], 16).ok())
            .collect::<Option<Vec<_>>>()?;
        let chunk = String::from_utf8(bytes).ok()?;
        if total > MAX_RULE_REPLY || chunk.is_empty() || json.len() + chunk.len() > total {
            return None;
        }
        let snapshot = (revision.to_owned(), total);
        if version.as_ref().is_some_and(|old| old != &snapshot) {
            return None;
        }
        version = Some(snapshot);
        json.push_str(&chunk);
        if json.len() == total {
            if rule_revision(&json) != revision {
                return None;
            }
            return core_ctx::CtxRule::from_json(&json)
                .ok()
                .filter(|rule| rule.id == id);
        }
        reply = request(json.len())?;
    }
}

/// IPC fast path: called on the pipe server thread before the UI queue, so
/// per-item copy bursts never wait behind window work.
pub(crate) fn handle_ipc(request: &str) -> Option<String> {
    if request == COPY_SETTINGS_REQUEST {
        return Some(crate::cfg_map(|config| {
            format!(
                "{COPY_SETTINGS_REPLY}{}:{}",
                config.ctx.copy.quote, config.ctx.copy.separator
            )
        }));
    }
    let rest = request.strip_prefix(IPC_PREFIX)?;
    match rest.split_once(':') {
        Some(("rule-settings", tail)) => {
            let (offset, id) = tail.split_once(':')?;
            let offset = offset.parse::<usize>().ok()?;
            if !crate::cfg_map(|config| config.ctx.enabled) {
                return Some("err: context menu disabled".into());
            }
            let rules = crate::runtime::lock(&CTX_RULES);
            let reply = rules
                .iter()
                .find(|rule| rule.id == id && rule.enabled && !rule.separator)
                .and_then(|rule| rule_chunk(rule, offset));
            Some(reply.unwrap_or_else(|| "err: rule unavailable or configuration too large".into()))
        }
        Some(("copy", tail)) => {
            let (format, encoded) = tail.split_once(':')?;
            if !valid_copy_format(format) {
                return Some("err: bad copy format".into());
            }
            let path = pct_decode(encoded);
            let (quote, separator) = crate::cfg_map(|c| (c.ctx.copy.quote, c.ctx.copy.separator));
            let text = core_ctx::format_paths(
                &[formatted(format, &path)],
                quote.as_str(),
                separator.as_str(),
            );
            Some(
                if copy_to_clipboard(&text) {
                    "ok ctx"
                } else {
                    "err: clipboard unavailable"
                }
                .into(),
            )
        }
        Some(("rule", tail)) => {
            let (id, encoded) = tail.split_once(':')?;
            let path = pct_decode(encoded);
            let rules = crate::runtime::lock(&CTX_RULES).clone();
            let executed = crate::cfg_map(|config| config.ctx.enabled)
                && rules
                    .iter()
                    .find(|rule| rule.id == id)
                    .is_some_and(|rule| spawn_rule(rule, &path));
            if executed {
                Some("ok ctx".into())
            } else {
                crate::log_line(&format!("ctx rule {id} not applied (missing or filtered)"));
                Some("err: rule missing, filtered, or failed to launch".into())
            }
        }
        _ => Some("err: unknown ctx request".into()),
    }
}

/// Launches a rule's target for one selected path. `ShellExecuteW` handles
/// .bat/.cmd and document associations; `hidden_console` rides the show
/// command (console hosts honor SW_HIDE).
pub(crate) fn spawn_rule(rule: &core_ctx::CtxRule, path: &str) -> bool {
    spawn_selection(rule, &[path.to_owned()])
}

fn selection_allowed(rule: &core_ctx::CtxRule, paths: &[String]) -> bool {
    if !rule.enabled || rule.separator {
        return false;
    }
    if paths.is_empty()
        || (rule.selection_mode == core_ctx::SelectionMode::Single && paths.len() != 1)
        || !core_ctx::prepare_rules(vec![rule.clone()]).1.is_empty()
    {
        return false;
    }
    paths.iter().all(|path| {
        let selection = PathBuf::from(path);
        let allowed = match rule.scope.as_str() {
            core_ctx::SCOPE_FILE => selection.is_file(),
            core_ctx::SCOPE_DIR | core_ctx::SCOPE_BACKGROUND => selection.is_dir(),
            _ => selection.exists(),
        };
        allowed && core_ctx::extension_matches(&rule.patterns, &selection)
    })
}

fn spawn_selection(rule: &core_ctx::CtxRule, paths: &[String]) -> bool {
    if !selection_allowed(rule, paths) {
        return false;
    }
    let batches: Vec<&[String]> = if rule.selection_mode == core_ctx::SelectionMode::Together {
        vec![paths]
    } else {
        paths.chunks(1).collect()
    };
    let Some(arguments) = batches
        .iter()
        .map(|batch| core_ctx::rule_selection_args(rule, batch))
        .collect::<Option<Vec<_>>>()
    else {
        return false;
    };
    // Validate every launch before any side effects; Shell/CRT command lines are bounded.
    if arguments.iter().any(|args| {
        args.contains('\0')
            || rule.command.encode_utf16().count() + args.encode_utf16().count() + 4 > 32767
    }) {
        return false;
    }
    let mut success = true;
    for (batch, args) in batches.iter().zip(arguments) {
        success &= launch_rule(rule, &batch[0], &args);
    }
    success
}

fn launch_rule(rule: &core_ctx::CtxRule, path: &str, args: &str) -> bool {
    let selection = PathBuf::from(path);
    let directory = if rule.working_dir.is_empty() {
        if selection.is_dir() {
            path.to_string()
        } else {
            selection
                .parent()
                .map(|parent| parent.to_string_lossy().into_owned())
                .unwrap_or_default()
        }
    } else {
        rule.working_dir.clone()
    };
    let show = if rule.hidden_console {
        SW_HIDE
    } else {
        SW_SHOWNORMAL
    };
    let file = wide(&rule.command);
    let params = wide(args);
    let dir = wide(&directory);
    let result = unsafe {
        struct ComGuard(bool);
        impl Drop for ComGuard {
            fn drop(&mut self) {
                if self.0 {
                    unsafe { windows::Win32::System::Com::CoUninitialize() };
                }
            }
        }
        let com_hr = windows::Win32::System::Com::CoInitializeEx(
            None,
            windows::Win32::System::Com::COINIT_APARTMENTTHREADED
                | windows::Win32::System::Com::COINIT_DISABLE_OLE1DDE,
        );
        let _com = ComGuard(com_hr.is_ok());
        ShellExecuteW(
            None,
            None,
            PCWSTR(file.as_ptr()),
            PCWSTR(params.as_ptr()),
            PCWSTR(dir.as_ptr()),
            show,
        )
    };
    let ok = result.0 as usize > 32;
    if !ok {
        crate::log_line(&format!(
            "ctx rule {} failed to launch {} (code {})",
            rule.id, rule.command, result.0 as usize
        ));
    }
    ok
}

// ---- Native Rust Built-in Context Menu Enhancements ------------------------

fn run_enhancement(action: &str, path: &str) -> bool {
    match action {
        "copy_content" => enh_copy_content(path),
        "file_hash" => enh_file_hash(path),
        "perm_delete" => enh_perm_delete(path),
        "open_terminal" => enh_open_terminal(path, false),
        "open_admin_terminal" => enh_open_terminal(path, true),
        "take_ownership" => enh_take_ownership(path),
        "toggle_hidden" => enh_toggle_hidden(),
        "reg_dll" => enh_regsvr32(path, false),
        "unreg_dll" => enh_regsvr32(path, true),
        "unblock_file" => enh_unblock_file(path),
        "copy_tree" => enh_copy_tree(path),
        _ => false,
    }
}

fn enh_copy_content(path: &str) -> bool {
    const MAX_BYTES: u64 = 2 * 1024 * 1024;
    let p = Path::new(path);
    let Ok(meta) = std::fs::metadata(p) else {
        return false;
    };
    if !meta.is_file() {
        return false;
    }
    if meta.len() > MAX_BYTES {
        crate::warn_dialog("", &crate::t_pub(MsgKey::CtxEnhCopyTooLarge));
        return true;
    }
    let Ok(bytes) = std::fs::read(p) else {
        return false;
    };
    let text = if bytes.starts_with(&[0xFF, 0xFE]) && bytes.len() >= 2 {
        let u16s: Vec<u16> = bytes[2..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        String::from_utf16_lossy(&u16s)
    } else if bytes.starts_with(&[0xFE, 0xFF]) && bytes.len() >= 2 {
        let u16s: Vec<u16> = bytes[2..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_be_bytes([c[0], c[1]]))
            .collect();
        String::from_utf16_lossy(&u16s)
    } else {
        let probe = &bytes[..bytes.len().min(8192)];
        if probe.contains(&0) {
            crate::warn_dialog("", &crate::t_pub(MsgKey::CtxEnhCopyBinary));
            return true;
        }
        let body = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(&bytes);
        match std::str::from_utf8(body) {
            Ok(s) => s.to_string(),
            Err(_) => decode_ansi(body),
        }
    };
    copy_to_clipboard(&text)
}

fn decode_ansi(bytes: &[u8]) -> String {
    use windows::Win32::Globalization::{
        CP_ACP, MULTI_BYTE_TO_WIDE_CHAR_FLAGS, MultiByteToWideChar,
    };
    if bytes.is_empty() {
        return String::new();
    }
    unsafe {
        let needed = MultiByteToWideChar(CP_ACP, MULTI_BYTE_TO_WIDE_CHAR_FLAGS(0), bytes, None);
        if needed <= 0 {
            return String::from_utf8_lossy(bytes).into_owned();
        }
        let mut out = vec![0u16; needed as usize];
        let written = MultiByteToWideChar(
            CP_ACP,
            MULTI_BYTE_TO_WIDE_CHAR_FLAGS(0),
            bytes,
            Some(&mut out),
        );
        if written <= 0 {
            String::from_utf8_lossy(bytes).into_owned()
        } else {
            String::from_utf16_lossy(&out[..written as usize])
        }
    }
}

fn bcrypt_hash_file(path: &Path, alg: PCWSTR) -> Option<String> {
    use std::io::Read;
    use windows::Win32::Security::Cryptography::{
        BCRYPT_ALG_HANDLE, BCRYPT_HASH_HANDLE, BCRYPT_HASH_LENGTH, BCRYPT_OBJECT_LENGTH,
        BCRYPT_OPEN_ALGORITHM_PROVIDER_FLAGS, BCryptCloseAlgorithmProvider, BCryptCreateHash,
        BCryptDestroyHash, BCryptFinishHash, BCryptGetProperty, BCryptHashData,
        BCryptOpenAlgorithmProvider,
    };

    let mut file = std::fs::File::open(path).ok()?;
    unsafe {
        let mut alg_h = BCRYPT_ALG_HANDLE::default();
        if BCryptOpenAlgorithmProvider(
            &mut alg_h,
            alg,
            None,
            BCRYPT_OPEN_ALGORITHM_PROVIDER_FLAGS(0),
        )
        .is_err()
        {
            return None;
        }
        let result = (|| {
            let mut obj_len_bytes = [0u8; 4];
            let mut cb = 0u32;
            BCryptGetProperty(
                alg_h.into(),
                BCRYPT_OBJECT_LENGTH,
                Some(&mut obj_len_bytes),
                &mut cb,
                0,
            )
            .ok()
            .ok()?;
            let obj_len = u32::from_le_bytes(obj_len_bytes) as usize;

            let mut hash_len_bytes = [0u8; 4];
            BCryptGetProperty(
                alg_h.into(),
                BCRYPT_HASH_LENGTH,
                Some(&mut hash_len_bytes),
                &mut cb,
                0,
            )
            .ok()
            .ok()?;
            let hash_len = u32::from_le_bytes(hash_len_bytes) as usize;

            let mut hash_obj = vec![0u8; obj_len];
            let mut hash_h = BCRYPT_HASH_HANDLE::default();
            BCryptCreateHash(alg_h, &mut hash_h, Some(&mut hash_obj), None, 0)
                .ok()
                .ok()?;

            let mut buf = [0u8; 65536];
            let mut read_ok = true;
            loop {
                match file.read(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => {
                        if BCryptHashData(hash_h, &buf[..n], 0).is_err() {
                            read_ok = false;
                            break;
                        }
                    }
                    Err(_) => {
                        read_ok = false;
                        break;
                    }
                }
            }
            let mut digest = vec![0u8; hash_len];
            let ok = read_ok && BCryptFinishHash(hash_h, &mut digest, 0).is_ok();
            let _ = BCryptDestroyHash(hash_h);
            ok.then(|| candykit_core::encoding::hex_lower(&digest))
        })();
        let _ = BCryptCloseAlgorithmProvider(alg_h, 0);
        result
    }
}

fn enh_file_hash(path: &str) -> bool {
    use windows::Win32::Security::Cryptography::{BCRYPT_MD5_ALGORITHM, BCRYPT_SHA256_ALGORITHM};
    use windows::Win32::UI::WindowsAndMessaging::{MB_ICONINFORMATION, MB_OK, MessageBoxW};

    let p = Path::new(path);
    if !p.is_file() {
        return false;
    }
    let Some(sha256) = bcrypt_hash_file(p, BCRYPT_SHA256_ALGORITHM) else {
        return false;
    };
    let Some(md5) = bcrypt_hash_file(p, BCRYPT_MD5_ALGORITHM) else {
        return false;
    };
    let fname = p
        .file_name()
        .map(|f| f.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.to_string());
    let clip = format!("SHA-256: {sha256}\r\nMD5: {md5}");
    let _ = copy_to_clipboard(&clip);
    let body = crate::t_args(MsgKey::CtxEnhHashResultBody, &[&fname, &sha256, &md5]);
    let title = crate::t_pub(MsgKey::CtxEnhFileHashTitle);
    unsafe {
        let _ = MessageBoxW(
            None,
            PCWSTR(wide(&body).as_ptr()),
            PCWSTR(wide(&title).as_ptr()),
            MB_OK | MB_ICONINFORMATION,
        );
    }
    true
}

fn clear_readonly_recursive(path: &Path) {
    use std::os::windows::fs::MetadataExt;
    use windows::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;
    if let Ok(meta) = std::fs::symlink_metadata(path) {
        // Never follow Windows symlinks or directory junctions (reparse points).
        if (meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0) != 0 {
            return;
        }
        let mut perms = meta.permissions();
        if perms.readonly() {
            #[allow(clippy::permissions_set_readonly_false)]
            perms.set_readonly(false);
            let _ = std::fs::set_permissions(path, perms);
        }
        if meta.file_type().is_dir()
            && let Ok(entries) = std::fs::read_dir(path)
        {
            for entry in entries.flatten() {
                clear_readonly_recursive(&entry.path());
            }
        }
    }
}

fn enh_perm_delete(path: &str) -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{
        IDYES, MB_DEFBUTTON2, MB_ICONWARNING, MB_YESNO, MessageBoxW,
    };
    let p = Path::new(path);
    if !p.exists() {
        return false;
    }
    let body = crate::t_args(MsgKey::CtxEnhPermDeleteConfirm, &[path]);
    let title = crate::t_pub(MsgKey::CtxEnhPermDeleteTitle);
    let choice = unsafe {
        MessageBoxW(
            None,
            PCWSTR(wide(&body).as_ptr()),
            PCWSTR(wide(&title).as_ptr()),
            MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2,
        )
    };
    if choice != IDYES {
        return true;
    }
    clear_readonly_recursive(p);
    let res = if p.is_dir() {
        std::fs::remove_dir_all(p)
    } else {
        std::fs::remove_file(p)
    };
    res.is_ok()
}

/// Resolves the inbox System32 PowerShell executable explicitly so `ShellExecuteW`
/// cannot be hijacked by a rogue `powershell.exe` placed in the target directory.
fn system_powershell_path() -> String {
    std::env::var_os("SYSTEMROOT")
        .map(|root| {
            PathBuf::from(root)
                .join(r"System32\WindowsPowerShell\v1.0\powershell.exe")
                .to_string_lossy()
                .into_owned()
        })
        .unwrap_or_else(|| "powershell.exe".to_string())
}

/// Escapes ASCII `'` and all four Unicode curly single quotes that PowerShell's
/// lexer treats as single-quoted string delimiters.
pub(crate) fn escape_ps_single_quoted(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        if matches!(ch, '\'' | '\u{2018}' | '\u{2019}' | '\u{201A}' | '\u{201B}') {
            out.push(ch);
        }
        out.push(ch);
    }
    out
}

/// Encodes a PowerShell script as UTF-16LE Base64 for `-EncodedCommand`,
/// eliminating `-Command "..."` double-quote / `$` / backtick / newline injection.
fn encode_ps_encoded_command(script: &str) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut bytes = Vec::with_capacity(script.len() * 2);
    for unit in script.encode_utf16() {
        bytes.extend_from_slice(&unit.to_le_bytes());
    }
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0];
        let b1 = *chunk.get(1).unwrap_or(&0);
        let b2 = *chunk.get(2).unwrap_or(&0);
        out.push(TABLE[(b0 >> 2) as usize] as char);
        out.push(TABLE[(((b0 & 0x03) << 4) | (b1 >> 4)) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[(((b1 & 0x0F) << 2) | (b2 >> 6)) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(TABLE[(b2 & 0x3F) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

fn enh_open_terminal(path: &str, admin: bool) -> bool {
    let p = Path::new(path);
    let dir = if p.is_dir() {
        path.to_string()
    } else {
        p.parent()
            .map(|d| d.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.to_string())
    };
    let dir_clean = dir.trim_end_matches('\\');
    let dir_arg = if dir_clean.ends_with(':') {
        format!("{dir_clean}\\")
    } else {
        dir_clean.to_string()
    };
    // Avoid trailing backslash escaping the closing quote in Windows CRT argv parsing.
    let wt_dir_arg = if dir_arg.ends_with('\\') {
        format!("{dir_arg}.")
    } else {
        dir_arg.clone()
    };
    let wt_path = std::env::var_os("LOCALAPPDATA")
        .map(|a| PathBuf::from(a).join(r"Microsoft\WindowsApps\wt.exe"))
        .filter(|p| p.is_file())
        .or_else(|| {
            std::env::var_os("PATH").and_then(|p| {
                std::env::split_paths(&p)
                    .map(|d| d.join("wt.exe"))
                    .find(|cand| cand.is_file())
            })
        });
    let (file, params) = if let Some(wt) = wt_path {
        (
            wt.to_string_lossy().into_owned(),
            format!("-d \"{wt_dir_arg}\""),
        )
    } else {
        let escaped = escape_ps_single_quoted(&dir_arg);
        let script = format!("Set-Location -LiteralPath '{escaped}'");
        let encoded = encode_ps_encoded_command(&script);
        (
            system_powershell_path(),
            format!("-NoExit -EncodedCommand {encoded}"),
        )
    };
    let verb = if admin { Some(wide("runas")) } else { None };
    let w_file = wide(&file);
    let w_params = wide(&params);
    let w_dir = wide(&dir_arg);
    let res = unsafe {
        ShellExecuteW(
            None,
            verb.as_ref().map_or(PCWSTR::null(), |v| PCWSTR(v.as_ptr())),
            PCWSTR(w_file.as_ptr()),
            PCWSTR(w_params.as_ptr()),
            PCWSTR(w_dir.as_ptr()),
            SW_SHOWNORMAL,
        )
    };
    res.0 as usize > 32
}

/// Returns the localized Yes character expected by `takeown /d <char>`.
fn takeown_yes_char() -> &'static str {
    use windows::Win32::Globalization::GetUserDefaultUILanguage;
    let primary = unsafe { GetUserDefaultUILanguage() } & 0x03FF;
    match primary {
        0x07 => "J", // German (Ja)
        0x0C => "O", // French (Oui)
        0x0A => "S", // Spanish (Sí)
        0x10 => "S", // Italian (Sì)
        0x16 => "S", // Portuguese (Sim)
        0x13 => "J", // Dutch (Ja)
        0x15 => "T", // Polish (Tak)
        0x19 => "Д", // Russian (Да)
        _ => "Y",
    }
}

fn enh_take_ownership(path: &str) -> bool {
    let p = Path::new(path);
    if !p.exists() {
        return false;
    }
    let clean = path.trim_end_matches('\\');
    let safe_path = if clean.ends_with(':') {
        format!("{clean}\\.")
    } else {
        clean.to_string()
    };
    // Single-quoted PowerShell literal + UTF-16LE Base64 `-EncodedCommand`
    // avoids cmd.exe `%VAR%` expansion, curly-quote escapes, and `-Command` quoting bugs.
    let ps_path = escape_ps_single_quoted(&safe_path);
    let yes = takeown_yes_char();
    let script = if p.is_dir() {
        format!(
            "$p = '{ps_path}'; & takeown.exe /f $p /r /d {yes}; & icacls.exe $p /grant '*S-1-5-32-544:F' /t"
        )
    } else {
        format!("$p = '{ps_path}'; & takeown.exe /f $p; & icacls.exe $p /grant '*S-1-5-32-544:F'")
    };
    let encoded = encode_ps_encoded_command(&script);
    let params = format!("-NoProfile -WindowStyle Hidden -EncodedCommand {encoded}");
    let ps_exe = system_powershell_path();
    let w_verb = wide("runas");
    let w_file = wide(&ps_exe);
    let w_params = wide(&params);
    let res = unsafe {
        ShellExecuteW(
            None,
            PCWSTR(w_verb.as_ptr()),
            PCWSTR(w_file.as_ptr()),
            PCWSTR(w_params.as_ptr()),
            PCWSTR::null(),
            SW_HIDE,
        )
    };
    res.0 as usize > 32
}

fn enh_toggle_hidden() -> bool {
    use windows::Win32::Foundation::{LPARAM, WPARAM};
    use windows::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE, KEY_WOW64_64KEY, REG_DWORD,
        REG_OPTION_NON_VOLATILE, RegCloseKey, RegCreateKeyExW, RegSetValueExW,
    };
    use windows::Win32::UI::Shell::{SHCNE_ASSOCCHANGED, SHCNF_IDLIST, SHChangeNotify};
    use windows::Win32::UI::WindowsAndMessaging::{
        HWND_BROADCAST, SendNotifyMessageW, WM_SETTINGCHANGE,
    };

    const ADV: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\Advanced";
    let cur = crate::reg::read_dword(HKEY_CURRENT_USER, ADV, "Hidden", true).unwrap_or(2);
    let next: u32 = if cur == 1 { 2 } else { 1 };
    let mut hkey = HKEY::default();
    let created = unsafe {
        RegCreateKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(wide(ADV).as_ptr()),
            None,
            PCWSTR::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_SET_VALUE | KEY_WOW64_64KEY,
            None,
            &mut hkey,
            None,
        )
    };
    if created != windows::Win32::Foundation::ERROR_SUCCESS {
        return false;
    }
    let ok = unsafe {
        RegSetValueExW(
            hkey,
            PCWSTR(wide("Hidden").as_ptr()),
            None,
            REG_DWORD,
            Some(&next.to_le_bytes()),
        )
    } == windows::Win32::Foundation::ERROR_SUCCESS;
    unsafe {
        let _ = RegCloseKey(hkey);
    }
    if ok {
        unsafe {
            SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None);
            let w_shell = wide("ShellState");
            let _ = SendNotifyMessageW(
                HWND_BROADCAST,
                WM_SETTINGCHANGE,
                WPARAM(0),
                LPARAM(w_shell.as_ptr() as isize),
            );
        }
    }
    ok
}

/// Reads the PE `IMAGE_FILE_HEADER.Machine` field (`0x8664` = x64, `0x014c` = x86).
fn pe_machine(path: &Path) -> Option<u16> {
    use std::io::{Read, Seek, SeekFrom};
    let mut f = std::fs::File::open(path).ok()?;
    let mut dos = [0u8; 64];
    f.read_exact(&mut dos).ok()?;
    if &dos[0..2] != b"MZ" {
        return None;
    }
    let pe_off = u32::from_le_bytes([dos[60], dos[61], dos[62], dos[63]]) as u64;
    f.seek(SeekFrom::Start(pe_off)).ok()?;
    let mut sig = [0u8; 6];
    f.read_exact(&mut sig).ok()?;
    if &sig[0..4] != b"PE\0\0" {
        return None;
    }
    Some(u16::from_le_bytes([sig[4], sig[5]]))
}

fn regsvr32_for_dll(path: &Path) -> String {
    let Ok(root) = std::env::var("SystemRoot") else {
        return "regsvr32.exe".into();
    };
    // Note: `ShellExecuteW("runas")` elevates via the 64-bit AppInfo service,
    // where `System32\regsvr32.exe` always resolves to 64-bit regsvr32 (even
    // when invoked from an x86 binary; `Sysnative` does not exist in 64-bit AppInfo).
    if pe_machine(path) == Some(0x014c) {
        let wow = Path::new(&root).join("SysWOW64\\regsvr32.exe");
        if wow.is_file() {
            return wow.to_string_lossy().into_owned();
        }
    }
    Path::new(&root)
        .join("System32\\regsvr32.exe")
        .to_string_lossy()
        .into_owned()
}

fn enh_regsvr32(path: &str, unregister: bool) -> bool {
    let p = Path::new(path);
    if !p.is_file() {
        return false;
    }
    let params = if unregister {
        format!("/u \"{path}\"")
    } else {
        format!("\"{path}\"")
    };
    let exe = regsvr32_for_dll(p);
    let w_verb = wide("runas");
    let w_file = wide(&exe);
    let w_params = wide(&params);
    let res = unsafe {
        ShellExecuteW(
            None,
            PCWSTR(w_verb.as_ptr()),
            PCWSTR(w_file.as_ptr()),
            PCWSTR(w_params.as_ptr()),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };
    res.0 as usize > 32
}

fn delete_zone_identifier(path: &Path) -> Result<bool, ()> {
    use windows::Win32::Foundation::{
        ERROR_FILE_NOT_FOUND, ERROR_INVALID_NAME, ERROR_PATH_NOT_FOUND, GetLastError,
    };
    use windows::Win32::Storage::FileSystem::DeleteFileW;

    let raw = path.to_string_lossy();
    let ads = if raw.starts_with("\\\\?\\") {
        format!("{raw}:Zone.Identifier")
    } else {
        format!("\\\\?\\{raw}:Zone.Identifier")
    };
    let w = wide(&ads);
    match unsafe { DeleteFileW(PCWSTR(w.as_ptr())) } {
        Ok(()) => Ok(true),
        Err(_) => {
            let err = unsafe { GetLastError() };
            if err == ERROR_FILE_NOT_FOUND
                || err == ERROR_PATH_NOT_FOUND
                || err == ERROR_INVALID_NAME
            {
                Ok(false)
            } else {
                Err(())
            }
        }
    }
}

fn enh_unblock_file(path: &str) -> bool {
    use std::os::windows::fs::MetadataExt;
    use windows::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;
    use windows::Win32::UI::WindowsAndMessaging::{MB_ICONINFORMATION, MB_OK, MessageBoxW};

    const MAX_FILES: usize = 50_000;
    let root = Path::new(path);
    let Ok(meta) = std::fs::symlink_metadata(root) else {
        return false;
    };

    let mut visited = 0usize;
    let mut unblocked = 0usize;
    let mut failed = 0usize;

    if meta.is_file() {
        match delete_zone_identifier(root) {
            Ok(true) => unblocked += 1,
            Ok(false) => {}
            Err(()) => failed += 1,
        }
    } else if meta.is_dir() {
        let mut stack = vec![root.to_path_buf()];
        while let Some(dir) = stack.pop() {
            let Ok(read) = std::fs::read_dir(&dir) else {
                continue;
            };
            for entry in read.flatten() {
                if visited >= MAX_FILES {
                    break;
                }
                let ep = entry.path();
                let Ok(em) = std::fs::symlink_metadata(&ep) else {
                    continue;
                };
                if (em.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0) != 0 {
                    continue;
                }
                if em.is_dir() {
                    stack.push(ep);
                } else if em.is_file() {
                    visited += 1;
                    match delete_zone_identifier(&ep) {
                        Ok(true) => unblocked += 1,
                        Ok(false) => {}
                        Err(()) => failed += 1,
                    }
                }
            }
        }
    } else {
        return false;
    }

    let title = crate::t_pub(MsgKey::CtxEnhUnblockTitle);
    let body = if unblocked > 0 && failed > 0 {
        crate::t_args(
            MsgKey::CtxEnhUnblockPartial,
            &[&unblocked.to_string(), &failed.to_string()],
        )
    } else if unblocked > 0 {
        crate::t_args(MsgKey::CtxEnhUnblockDone, &[&unblocked.to_string()])
    } else if failed > 0 {
        crate::t_args(MsgKey::CtxEnhUnblockFailed, &[&failed.to_string()])
    } else {
        crate::t_pub(MsgKey::CtxEnhUnblockNone)
    };
    unsafe {
        let _ = MessageBoxW(
            None,
            PCWSTR(wide(&body).as_ptr()),
            PCWSTR(wide(&title).as_ptr()),
            MB_OK | MB_ICONINFORMATION,
        );
    }
    true
}

fn is_tree_noise_dir(name: &str) -> bool {
    matches!(
        name.to_ascii_lowercase().as_str(),
        ".git"
            | "node_modules"
            | "target"
            | "__pycache__"
            | ".venv"
            | "venv"
            | ".vs"
            | ".idea"
            | ".next"
            | ".nuxt"
            | "dist"
            | "build"
            | "bin"
            | "obj"
    )
}

fn enh_copy_tree(path: &str) -> bool {
    use std::os::windows::fs::MetadataExt;
    use windows::Win32::Storage::FileSystem::{
        FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_REPARSE_POINT, FILE_ATTRIBUTE_SYSTEM,
    };

    const MAX_TREE_ITEMS: usize = 5_000;
    let root = Path::new(path);
    if !root.is_dir() {
        return false;
    }

    let cfg = candykit_core::schema::load_config(&crate::paths::read_config_path())
        .map(|l| l.config)
        .unwrap_or_default();
    let dirs_only = cfg.ctx.enhance.tree_dirs_only;
    let max_depth = cfg.ctx.enhance.tree_max_depth.max(0) as usize; // 0 = unlimited
    let ignore_noise = cfg.ctx.enhance.tree_ignore_noise;

    let root_name = root
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| path.trim_end_matches(['\\', '/']).to_string());
    let mut lines = vec![format!("{root_name}/")];
    let mut count = 0usize;
    let mut truncated = false;

    #[allow(clippy::too_many_arguments)]
    fn walk(
        dir: &Path,
        prefix: &str,
        depth: usize,
        dirs_only: bool,
        max_depth: usize,
        ignore_noise: bool,
        lines: &mut Vec<String>,
        count: &mut usize,
        truncated: &mut bool,
    ) {
        if *truncated || (max_depth > 0 && depth > max_depth) {
            return;
        }
        let Ok(read) = std::fs::read_dir(dir) else {
            return;
        };
        let mut children: Vec<(String, PathBuf, bool, bool)> = Vec::new();
        for entry in read.flatten() {
            let ep = entry.path();
            let Ok(meta) = std::fs::symlink_metadata(&ep) else {
                continue;
            };
            let attrs = meta.file_attributes();
            let is_reparse = (attrs & FILE_ATTRIBUTE_REPARSE_POINT.0) != 0;
            let is_dir = meta.is_dir();
            if dirs_only && !is_dir {
                continue;
            }
            let name = entry.file_name().to_string_lossy().into_owned();
            if ignore_noise {
                let is_hidden_or_sys =
                    (attrs & (FILE_ATTRIBUTE_HIDDEN.0 | FILE_ATTRIBUTE_SYSTEM.0)) != 0;
                if is_hidden_or_sys || (is_dir && is_tree_noise_dir(&name)) {
                    continue;
                }
            }
            children.push((name, ep, is_dir, is_reparse));
        }
        children.sort_by(|a, b| {
            b.2.cmp(&a.2)
                .then_with(|| a.0.to_lowercase().cmp(&b.0.to_lowercase()))
        });
        let total = children.len();
        for (idx, (name, ep, is_dir, is_reparse)) in children.into_iter().enumerate() {
            if *count >= MAX_TREE_ITEMS {
                *truncated = true;
                return;
            }
            *count += 1;
            let is_last = idx + 1 == total;
            let branch = if is_last { "└── " } else { "├── " };
            let suffix = if is_dir { "/" } else { "" };
            lines.push(format!("{prefix}{branch}{name}{suffix}"));
            if is_dir && !is_reparse && (max_depth == 0 || depth < max_depth) {
                let next_prefix = format!("{prefix}{}", if is_last { "    " } else { "│   " });
                walk(
                    &ep,
                    &next_prefix,
                    depth + 1,
                    dirs_only,
                    max_depth,
                    ignore_noise,
                    lines,
                    count,
                    truncated,
                );
                if *truncated {
                    return;
                }
            }
        }
    }

    walk(
        root,
        "",
        1,
        dirs_only,
        max_depth,
        ignore_noise,
        &mut lines,
        &mut count,
        &mut truncated,
    );
    if truncated {
        lines.push(crate::t_args(
            MsgKey::CtxEnhTreeTruncated,
            &[&MAX_TREE_ITEMS.to_string()],
        ));
    }
    copy_to_clipboard(&lines.join("\r\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn powershell_quote_escapes_ascii_and_curly_single_quotes() {
        assert_eq!(escape_ps_single_quoted("a'b"), "a''b");
        assert_eq!(
            escape_ps_single_quoted("x\u{2018}y\u{2019}z\u{201A}w\u{201B}"),
            "x\u{2018}\u{2018}y\u{2019}\u{2019}z\u{201A}\u{201A}w\u{201B}\u{201B}"
        );
        assert_eq!(escape_ps_single_quoted("C:\\普通路径"), "C:\\普通路径");
    }

    #[test]
    fn encoded_command_is_utf16le_base64() {
        // "a" -> UTF-16LE [0x61, 0x00] -> "YQA="
        assert_eq!(encode_ps_encoded_command("a"), "YQA=");
        // "ab" -> [0x61,0,0x62,0] -> "YQBiAA=="
        assert_eq!(encode_ps_encoded_command("ab"), "YQBiAA==");
        // "abc" -> 6 bytes -> no padding
        assert_eq!(encode_ps_encoded_command("abc"), "YQBiAGMA");
    }

    #[test]
    fn rule_chunks_preserve_long_unicode_and_reject_mid_read_changes() {
        let rule = core_ctx::CtxRule {
            id: "batch".into(),
            title: "tool".into(),
            command: "tool.exe".into(),
            args: format!("%* {}", "中文 %1 : spaces  ".repeat(700)),
            selection_mode: core_ctx::SelectionMode::Together,
            ..Default::default()
        };
        let first = rule_chunk(&rule, 0).unwrap();
        assert!(first.len() + 2 <= 4096);
        assert_eq!(
            read_rule_chunks("batch", first.clone(), |offset| {
                let chunk = rule_chunk(&rule, offset)?;
                assert!(chunk.len() + 2 <= 4096);
                Some(chunk)
            }),
            Some(rule.clone())
        );
        let changed = core_ctx::CtxRule {
            title: "changed".into(),
            ..rule.clone()
        };
        assert!(
            read_rule_chunks("batch", first.clone(), |offset| rule_chunk(
                &changed, offset
            ))
            .is_none()
        );
        assert!(
            read_rule_chunks("different", first.clone(), |offset| rule_chunk(
                &rule, offset
            ))
            .is_none()
        );
        assert!(read_rule_chunks("batch", first, |_| None).is_none());
        assert!(
            read_rule_chunks("batch", "err: disabled".into(), |_| panic!(
                "must not retry"
            ))
            .is_none()
        );
    }

    #[test]
    fn selection_validation_rejects_entire_mixed_batch_before_launch() {
        let executable = std::env::current_exe()
            .unwrap()
            .to_string_lossy()
            .into_owned();
        let folder = std::env::current_exe()
            .unwrap()
            .parent()
            .unwrap()
            .to_string_lossy()
            .into_owned();
        let mut rule = core_ctx::CtxRule {
            title: "test".into(),
            command: "unused.exe".into(),
            args: "%*".into(),
            selection_mode: core_ctx::SelectionMode::Together,
            ..Default::default()
        };
        assert!(selection_allowed(&rule, std::slice::from_ref(&executable)));
        assert!(!selection_allowed(
            &rule,
            &[executable.clone(), folder.clone()]
        ));
        rule.scope = core_ctx::SCOPE_FILE_DIR.into();
        assert!(selection_allowed(
            &rule,
            &[executable.clone(), folder.clone()]
        ));
        rule.selection_mode = core_ctx::SelectionMode::Single;
        assert!(!selection_allowed(&rule, &[executable.clone(), folder]));
        rule.patterns = vec!["*.txt".into()];
        assert!(!selection_allowed(&rule, &[executable]));
        assert!(!selection_allowed(&rule, &[]));
    }

    #[test]
    fn copy_settings_use_runtime_snapshot_and_never_mask_ipc_errors() {
        let _test = crate::runtime::lock(&crate::CONFIG_TEST_LOCK);
        let mut custom = candykit_core::schema::AppConfig::default();
        custom.ctx.copy.quote = candykit_core::schema::CopyQuote::None;
        custom.ctx.copy.separator = candykit_core::schema::CopySeparator::Space;
        let old = crate::runtime::lock(&crate::CONFIG_APP).replace(custom);
        let reply = handle_ipc(COPY_SETTINGS_REQUEST).unwrap();
        *crate::runtime::lock(&crate::CONFIG_APP) = old;
        let must_not_read_disk = || panic!("connected instance must not fall back to disk");
        assert_eq!(
            copy_settings_reply(Some(&reply), must_not_read_disk),
            Some(("none".into(), "space".into()))
        );
        for reply in [
            "err: IPC response unavailable",
            "err: unknown ctx request",
            "ok ctx-settings:none:bogus",
            "ok ctx-settings:bogus:newline",
            "",
        ] {
            assert!(copy_settings_reply(Some(reply), must_not_read_disk).is_none());
        }
        assert_eq!(
            copy_settings_reply(None, || Some(("always".into(), "newline".into()))),
            Some(("always".into(), "newline".into()))
        );
        assert!(copy_settings_reply(None, || None).is_none());
    }

    #[test]
    fn percent_roundtrip_keeps_spaces_and_trailing_tabs() {
        let original = "C:\\a b\\c d.txt\t";
        assert_eq!(pct_decode(&pct_encode(original)), original);
        assert_eq!(pct_decode("plain"), "plain");
        assert_eq!(pct_decode("100% sure"), "100% sure");
    }

    #[test]
    fn copy_formats_shape_the_path() {
        assert_eq!(formatted("full", "C:\\a\\b.txt"), "C:\\a\\b.txt");
        assert_eq!(formatted("name", "C:\\a\\b.txt"), "b.txt");
        assert_eq!(formatted("dir", "C:\\a\\b.txt"), "C:\\a");
        // Drive roots have no file_name/parent components: fall back whole.
        assert_eq!(formatted("name", "E:\\"), "E:\\");
    }

    #[test]
    fn bcrypt_hash_matches_known_sha256_and_md5_vectors() {
        use windows::Win32::Security::Cryptography::{
            BCRYPT_MD5_ALGORITHM, BCRYPT_SHA256_ALGORITHM,
        };
        let path =
            std::env::temp_dir().join(format!("candykit-hash-test-{}.txt", std::process::id()));
        std::fs::write(&path, b"abc").unwrap();
        let sha = bcrypt_hash_file(&path, BCRYPT_SHA256_ALGORITHM).unwrap();
        let md5 = bcrypt_hash_file(&path, BCRYPT_MD5_ALGORITHM).unwrap();
        let _ = std::fs::remove_file(&path);
        assert_eq!(
            sha,
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(md5, "900150983cd24fb0d6963f7d28e17f72");
    }
}
