//! Explorer context-menu registry sync & STA COM local selection host — split by concern:
//! - `mod`: Shared constants, imports, and public re-exports
//! - `registry`: HKCU-relative low-level registry helpers
//! - `sync`: Desired verb computation, grouped/enhance/copy sync, and COM selection host
//! - `classic`: Windows 11 classic-menu toggle, Explorer restart, and coexistence checks

mod classic;
mod registry;
mod sync;

pub(crate) use classic::run;
pub use classic::{ClassicState, classic_state, detect_conflicts, restart_explorer, set_classic};
pub use sync::{registration_blocked, registration_healthy, sync};

use classic::{CLASS_COUNT, FORMATS, RULE_CLASS, class_name};
use registry::*;
#[cfg(test)]
use sync::*;

use candykit_core::ctx_menu as core_ctx;
use std::collections::BTreeMap;
use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, KEY_SET_VALUE, KEY_WOW64_64KEY,
    KEY_WRITE, REG_OPTION_NON_VOLATILE, REG_SZ, RegCloseKey, RegCreateKeyExW, RegDeleteTreeW,
    RegDeleteValueW, RegEnumKeyExW, RegOpenKeyExW, RegQueryInfoKeyW, RegSetValueExW,
};
use windows::core::PCWSTR;

use crate::wide;

const CLASSES: &str = "Software\\Classes";
/// Roots the copy-path cascade registers under. `AllFilesystemObjects`
/// covers files and folders, `Drive` drive letters, `Directory\Background`
/// the empty area of a folder (and the desktop).
const COPY_ROOTS: [&str; 3] = ["AllFilesystemObjects", "Drive", "Directory\\Background"];
/// Every root any owned verb may live under (for the ownership scan).
const ALL_ROOTS: [&str; 5] = [
    "*",
    "Directory",
    "Directory\\Background",
    "AllFilesystemObjects",
    "Drive",
];

/// The well-known (undocumented) decoy that makes Explorer skip the
/// Windows 11 modern context menu host and show the classic menu.
const WIN11_CLASSIC_KEY: &str =
    "Software\\Classes\\CLSID\\{86ca1aa0-34aa-4e8b-a509-50c905bae2a2}\\InprocServer32";
/// Ownership marker for the rollback key, kept outside the decoy so the
/// shell never sees unexpected values in it.
const WIN11_CLASSIC_MARKER: &str = "Software\\Classes\\CandyKit\\Win11Classic";

/// Top-level verb of the rules cascade (submenu mode) and the
/// ExtendedSubCommandsKey target holding the rule children.
const RULES_VERB: &str = "CandyKitRules";
/// ECF_SEPARATORAFTER on a real submenu item renders a separating line
/// after it (empty separator children never rendered and broke submenu
/// building).
const ECF_SEPARATOR_AFTER: u32 = 0x40;

/// Class-level cascade containers (deliberately OUTSIDE shell\ — a
/// container under shell\ renders as a phantom verb with its key name).
const RULES_MENU_KEY: &str = "CandyKitRulesMenu";
const COPY_MENU_KEY: &str = "CandyKitCopyMenu";
const COPY_VERB: &str = "CandyKitCopy";
const GROUP_VERB: &str = "CandyKit";
const GROUP_MENU_KEY: &str = "CandyKitMenu";
/// Nilesoft Shell ordering: full path | parent | name family, with
/// separator lines between the groups (ECF works inside cascades).
const COPY_SUB_FORMATS: [(&str, &str, candykit_core::i18n::MsgKey); 6] = [
    (
        core_ctx::COPY_FORMAT_FULL,
        "ctx_copy_full",
        candykit_core::i18n::MsgKey::CtxCopyFull,
    ),
    (
        core_ctx::COPY_FORMAT_TARGET,
        "ctx_copy_target",
        candykit_core::i18n::MsgKey::CtxCopyTarget,
    ),
    (
        core_ctx::COPY_FORMAT_DIR,
        "ctx_copy_dir",
        candykit_core::i18n::MsgKey::CtxCopyDir,
    ),
    (
        core_ctx::COPY_FORMAT_NAME,
        "ctx_copy_name",
        candykit_core::i18n::MsgKey::CtxCopyName,
    ),
    (
        core_ctx::COPY_FORMAT_STEM,
        "ctx_copy_stem",
        candykit_core::i18n::MsgKey::CtxCopyStem,
    ),
    (
        core_ctx::COPY_FORMAT_EXT,
        "ctx_copy_ext",
        candykit_core::i18n::MsgKey::CtxCopyExt,
    ),
];
/// Separator positions inside the cascade (indices into COPY_SUB_FORMATS):
/// after "full" and after "dir".
const COPY_GROUP_SEPS: [usize; 2] = [1, 2];

/// One registry key with its values: `None` name = the default value.
#[derive(Clone, Debug, PartialEq, Eq)]
enum RegistryValue {
    Text(String),
    Dword(u32),
}
type ValueMap = BTreeMap<Option<String>, RegistryValue>;
fn text_value(values: &mut ValueMap, name: Option<&str>, value: impl Into<String>) {
    values.insert(name.map(str::to_string), RegistryValue::Text(value.into()));
}
