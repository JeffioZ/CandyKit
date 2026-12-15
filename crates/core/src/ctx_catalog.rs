//! Pure data catalog for Windows Context Menu Management (Classic verbs,
//! COM Shell Extensions, Win11 Modern PackagedCom, ShellNew, and SendTo).
//!
//! Decoupled from Win32 registry I/O so future Windows 11 updates or upstream
//! `PLFJY/ContextMenuMgr` catalog additions only require updating static tables.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SceneFilter {
    All,
    Modern,
    File,
    Dir,
    Background,
    Desktop,
    Drive,
    ShellNew,
    SendTo,
}

impl SceneFilter {
    pub const ALL: [SceneFilter; 9] = [
        SceneFilter::All,
        SceneFilter::Modern,
        SceneFilter::File,
        SceneFilter::Dir,
        SceneFilter::Background,
        SceneFilter::Desktop,
        SceneFilter::Drive,
        SceneFilter::ShellNew,
        SceneFilter::SendTo,
    ];

    pub fn label_key(self) -> &'static str {
        match self {
            SceneFilter::All => "ctxm_scene_all",
            SceneFilter::Modern => "ctxm_scene_modern",
            SceneFilter::File => "ctxm_scene_file",
            SceneFilter::Dir => "ctxm_scene_dir",
            SceneFilter::Background => "ctxm_scene_bg",
            SceneFilter::Desktop => "ctxm_scene_desktop",
            SceneFilter::Drive => "ctxm_scene_drive",
            SceneFilter::ShellNew => "ctxm_scene_new",
            SceneFilter::SendTo => "ctxm_scene_sendto",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EntryKind {
    Modern,
    Classic,
    ShellEx,
    ShellNew,
    SendTo,
}

impl EntryKind {
    pub fn label_key(self) -> &'static str {
        match self {
            EntryKind::Modern => "ctxm_kind_modern",
            EntryKind::Classic => "ctxm_kind_classic",
            EntryKind::ShellEx => "ctxm_kind_shellex",
            EntryKind::ShellNew => "ctxm_kind_shellnew",
            EntryKind::SendTo => "ctxm_kind_sendto",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DisplayMode {
    Normal,
    ShiftOnly,
    Disabled,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RiskLevel {
    Low,
    Medium,
}

/// Static knowledge entry for well-known Win11 Modern & third-party COM CLSIDs.
#[derive(Clone, Copy, Debug)]
pub struct KnownClsid {
    pub clsid: &'static str,
    pub title_zh: &'static str,
    pub title_en: &'static str,
    pub publisher: &'static str,
    pub is_modern: bool,
    pub is_builtin: bool,
    pub risk: RiskLevel,
    pub scenes: &'static [SceneFilter],
}

/// Well-known Windows 11 Modern & popular third-party Shell Extension CLSIDs.
/// Sync target for upstream `Windows11ContextMenuCatalog` updates.
pub const KNOWN_CLSIDS: &[KnownClsid] = &[
    KnownClsid {
        clsid: "{9F156763-7844-4DC4-B2B1-901F640F5155}",
        title_zh: "在终端中打开",
        title_en: "Open in Terminal",
        publisher: "Microsoft.WindowsTerminal",
        is_modern: true,
        is_builtin: true,
        risk: RiskLevel::Low,
        scenes: &[
            SceneFilter::Dir,
            SceneFilter::Background,
            SceneFilter::Desktop,
        ],
    },
    KnownClsid {
        clsid: "{8AB635F8-9A67-4698-AB99-784AD929F3B4}",
        title_zh: "使用 Clipchamp 编辑",
        title_en: "Edit with Clipchamp",
        publisher: "Clipchamp.Clipchamp",
        is_modern: true,
        is_builtin: false,
        risk: RiskLevel::Low,
        scenes: &[SceneFilter::File],
    },
    KnownClsid {
        clsid: "{2430F218-B743-4FD6-97BF-5C76541B4EC9}",
        title_zh: "使用画图编辑",
        title_en: "Edit with Paint",
        publisher: "Microsoft.Paint",
        is_modern: true,
        is_builtin: true,
        risk: RiskLevel::Low,
        scenes: &[SceneFilter::File],
    },
    KnownClsid {
        clsid: "{BFE0E2A4-C70C-4AD7-AC3D-10D1ECEBB5B4}",
        title_zh: "使用照片编辑",
        title_en: "Edit with Photos",
        publisher: "Microsoft.Windows.Photos",
        is_modern: true,
        is_builtin: true,
        risk: RiskLevel::Low,
        scenes: &[SceneFilter::File],
    },
    KnownClsid {
        clsid: "{CA6CC9F1-867A-481E-951E-A90C5E23F9C4}",
        title_zh: "在记事本中编辑",
        title_en: "Edit in Notepad",
        publisher: "Microsoft.WindowsNotepad",
        is_modern: true,
        is_builtin: true,
        risk: RiskLevel::Low,
        scenes: &[SceneFilter::File],
    },
    KnownClsid {
        clsid: "{E2BF9676-5F8F-435C-97EB-11607A5BEDF7}",
        title_zh: "共享",
        title_en: "Share",
        publisher: "Microsoft Windows",
        is_modern: true,
        is_builtin: true,
        risk: RiskLevel::Low,
        scenes: &[SceneFilter::File],
    },
    KnownClsid {
        clsid: "{7AD84985-87B4-4A16-BE58-8B72A5B390F7}",
        title_zh: "播放到设备",
        title_en: "Cast to Device",
        publisher: "Microsoft Windows",
        is_modern: false,
        is_builtin: true,
        risk: RiskLevel::Low,
        scenes: &[SceneFilter::File],
    },
    KnownClsid {
        clsid: "{CB3D0F55-BC2C-4C1A-85ED-23ED75B5106B}",
        title_zh: "OneDrive",
        title_en: "OneDrive",
        publisher: "Microsoft OneDrive",
        is_modern: true,
        is_builtin: true,
        risk: RiskLevel::Low,
        scenes: &[SceneFilter::File, SceneFilter::Dir],
    },
    KnownClsid {
        clsid: "{23170F69-40C1-278A-1000-000100020000}",
        title_zh: "7-Zip",
        title_en: "7-Zip",
        publisher: "Igor Pavlov",
        is_modern: false,
        is_builtin: false,
        risk: RiskLevel::Medium,
        scenes: &[SceneFilter::File, SceneFilter::Dir],
    },
    KnownClsid {
        clsid: "{B41DB860-64E4-11D2-9906-E49FADC173CA}",
        title_zh: "WinRAR",
        title_en: "WinRAR",
        publisher: "RARLAB",
        is_modern: false,
        is_builtin: false,
        risk: RiskLevel::Medium,
        scenes: &[SceneFilter::File, SceneFilter::Dir],
    },
    KnownClsid {
        clsid: "{3D1975AF-48C6-4F8E-A182-BE0E08FA86A9}",
        title_zh: "NVIDIA 控制面板",
        title_en: "NVIDIA Control Panel",
        publisher: "NVIDIA Corporation",
        is_modern: false,
        is_builtin: false,
        risk: RiskLevel::Low,
        scenes: &[SceneFilter::Desktop],
    },
];

pub fn lookup_clsid(clsid: &str) -> Option<&'static KnownClsid> {
    let norm = clsid.trim();
    KNOWN_CLSIDS
        .iter()
        .find(|entry| entry.clsid.eq_ignore_ascii_case(norm))
}

/// Returns true if a registry key/verb name belongs to CandyKit (or legacy IdleTrigger)
/// and must be excluded from System Context Menu Manager to avoid self-conflict.
pub fn is_candykit_owned_key(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.starts_with("candykit") || lower.starts_with("idletrigger")
}

/// Returns true if a static verb name is a well-known Windows built-in verb.
pub fn is_builtin_verb(verb: &str) -> bool {
    matches!(
        verb.to_ascii_lowercase().as_str(),
        "open"
            | "opennew"
            | "opennewwindow"
            | "opennewprocess"
            | "edit"
            | "print"
            | "printto"
            | "find"
            | "explore"
            | "runas"
            | "runasuser"
            | "properties"
            | "cmd"
            | "powershell"
            | "pintohome"
            | "pintostartscreen"
            | "windows.modernshare"
            | "windows.powershell"
            | "updateencryption"
            | "manage"
            | "mount"
            | "eject"
            | "format"
            | "bitlocker"
            | "preview"
            | "setdesktopwallpaper"
    )
}

/// Classic shell scene roots scanned under `HKCU\Software\Classes` and
/// `HKLM\SOFTWARE\Classes`.
pub const CLASSIC_SCENE_ROOTS: [(&str, SceneFilter); 5] = [
    ("*", SceneFilter::File),
    ("Directory", SceneFilter::Dir),
    ("Directory\\Background", SceneFilter::Background),
    ("DesktopBackground", SceneFilter::Desktop),
    ("Drive", SceneFilter::Drive),
];

/// Common extensions inspected for `ShellNew` ("New" submenu) entries.
pub const SHELL_NEW_EXTENSIONS: [&str; 12] = [
    ".txt", ".rtf", ".bmp", ".zip", ".rar", ".7z", ".docx", ".xlsx", ".pptx", ".md", ".json",
    ".ps1",
];
