//! Context Menu Manager — split by responsibility:
//! - `mod`: Shared data models (`ManagedEntry`, `PendingHklmPatch`) & public re-exports
//! - `registry`: Low-level HKCU/HKLM/ShellNew/SendTo registry & icon helpers
//! - `scanner`: Read-only static Explorer/ShellNew/SendTo/By-Extension scanner
//! - `apply`: Non-destructive HKCU/SendTo apply, single-shot HKLM UAC batch, safe delete

mod apply;
mod registry;
mod scanner;

pub use apply::*;
pub use scanner::{normalize_extension, scan_all, scan_extension};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::ffi::OsString;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};

use candykit_core::ctx_catalog::{self as cat, DisplayMode, EntryKind, RiskLevel, SceneFilter};
use windows::Win32::Foundation::{CloseHandle, ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
use windows::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_HIDDEN, GetFileAttributesW, INVALID_FILE_ATTRIBUTES, SetFileAttributesW,
};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CLASSES_ROOT, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_ALL_ACCESS, KEY_READ,
    KEY_SET_VALUE, KEY_WOW64_64KEY, KEY_WRITE, REG_BINARY, REG_OPTION_NON_VOLATILE, REG_SZ,
    RegCloseKey, RegCreateKeyExW, RegDeleteTreeW, RegDeleteValueW, RegEnumKeyExW, RegEnumValueW,
    RegOpenKeyExW, RegQueryInfoKeyW, RegQueryValueExW, RegRenameKey, RegSetValueExW,
};
use windows::Win32::System::Threading::{GetExitCodeProcess, INFINITE, WaitForSingleObject};
use windows::Win32::UI::Shell::{
    SEE_MASK_NOCLOSEPROCESS, SHCNE_ASSOCCHANGED, SHCNF_IDLIST, SHChangeNotify, SHELLEXECUTEINFOW,
    ShellExecuteExW,
};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::PCWSTR;

use super::inspect;
use crate::wide;

const BLOCKED_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Shell Extensions\\Blocked";
const APPMODEL_PACKAGES_KEY: &str = "Software\\Classes\\Local Settings\\Software\\Microsoft\\Windows\\CurrentVersion\\AppModel\\Repository\\Packages";

#[derive(Clone)]
pub struct ManagedEntry {
    pub id: String,
    pub title: String,
    pub default_title: String,
    pub raw_key: String,
    pub file_desc: String,
    pub pkg_family: String,
    pub icon: Option<cpui::Bitmap>,
    pub icon_light_glyph: bool,
    pub icon_dark_glyph: bool,
    pub kind: EntryKind,
    pub scenes: Vec<SceneFilter>,
    pub is_hklm: bool,
    pub is_builtin: bool,
    pub broken: bool,
    pub supports_shift: bool,
    pub publisher: String,
    pub clsid: String,
    pub reg_path: String,
    pub subkey_rel: String,
    /// Exact `(is_hklm, subkey_rel)` registry keys to delete when removing this
    /// entry (empty for non-deletable Win11 Modern / SendTo / ShellNew entries;
    /// multi-scene deduplicated `ShellEx` entries hold all their scene keys).
    pub delete_keys: Vec<(bool, String)>,
    pub target_path: String,
    pub risk: RiskLevel,
    pub mode: DisplayMode,
    pub default_mode: DisplayMode,
    /// Non-empty when an extension-scoped entry lives under a shared `ProgId` or
    /// `PerceivedType` (e.g. `SystemFileAssociations\image`), warning that changes
    /// affect other extensions sharing that type.
    pub shared_scope_note: String,
}

impl ManagedEntry {
    /// Returns true if this `ShellNew` entry was created by CandyKit.
    pub fn is_custom_shellnew(&self) -> bool {
        self.kind == EntryKind::ShellNew && self.pkg_family == "candykit_custom"
    }

    /// Returns true if this `SendTo` shortcut was created by CandyKit.
    pub fn is_custom_sendto(&self) -> bool {
        self.kind == EntryKind::SendTo && self.pkg_family == "candykit_custom"
    }
}

#[derive(Clone, Copy, Debug)]
pub struct DefaultSendToSpec {
    pub filename: &'static str,
    pub ext: &'static str,
    pub localized_spec: &'static str,
    pub label_zh: &'static str,
    pub label_en: &'static str,
}

/// Windows initial-install default `SendTo` drop targets in `%APPDATA%\Microsoft\Windows\SendTo`.
pub const DEFAULT_SENDTO_ITEMS: [DefaultSendToSpec; 4] = [
    DefaultSendToSpec {
        filename: "Desktop (create shortcut).DeskLink",
        ext: ".desklink",
        localized_spec: "@sendmail.dll,-21",
        label_zh: "桌面(创建快捷方式)",
        label_en: "Desktop (create shortcut)",
    },
    DefaultSendToSpec {
        filename: "Compressed (zipped) Folder.ZFSendToTarget",
        ext: ".zfsendtotarget",
        localized_spec: "@zipfldr.dll,-10148",
        label_zh: "压缩(zipped)文件夹",
        label_en: "Compressed (zipped) folder",
    },
    DefaultSendToSpec {
        filename: "Documents.mydocs",
        ext: ".mydocs",
        localized_spec: "@shell32.dll,-34575",
        label_zh: "文档",
        label_en: "Documents",
    },
    DefaultSendToSpec {
        filename: "Mail Recipient.MAPIMail",
        ext: ".mapimail",
        localized_spec: "@sendmail.dll,-4",
        label_zh: "邮件接收者",
        label_en: "Mail recipient",
    },
];

/// Returns true if a SendTo filename matches a built-in Windows drop target spec
/// (matches by unique drop-target extension so localized filenames like `文档.mydocs`
/// are recognized without creating duplicates).
pub fn matches_sendto_spec(raw_key: &str, spec: &DefaultSendToSpec) -> bool {
    raw_key.to_ascii_lowercase().ends_with(spec.ext)
}

const SENDTO_CUSTOM_MARKER: &str = "CandyKitCustom";

#[derive(Clone, Debug)]
pub struct PendingHklmPatch {
    pub id: String,
    pub subkey_rel: String,
    pub mode: DisplayMode,
    pub title: String,
    pub default_title: String,
    pub is_shell_new: bool,
}
