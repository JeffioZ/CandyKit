//! Pure data catalog for Windows Context Menu Management (Classic verbs,
//! COM Shell Extensions, Win11 Modern PackagedCom, ShellNew, and SendTo).
//!
//! Decoupled from Win32 registry I/O so future Windows 11 updates or upstream
//! `PLFJY/ContextMenuMgr` catalog additions only require updating static tables.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SceneFilter {
    All,
    File,
    Dir,
    Background,
    Desktop,
    AllObjects,
    Drive,
    ThisPcRecycle,
    ShellNew,
    SendTo,
    ByExtension,
}

impl SceneFilter {
    pub const ALL: [SceneFilter; 11] = [
        SceneFilter::All,
        SceneFilter::File,
        SceneFilter::Dir,
        SceneFilter::Background,
        SceneFilter::Desktop,
        SceneFilter::AllObjects,
        SceneFilter::Drive,
        SceneFilter::ThisPcRecycle,
        SceneFilter::ShellNew,
        SceneFilter::SendTo,
        SceneFilter::ByExtension,
    ];

    pub fn label_key(self) -> &'static str {
        match self {
            SceneFilter::All => "ctxm_scene_all",
            SceneFilter::File => "ctxm_scene_file",
            SceneFilter::Dir => "ctxm_scene_dir",
            SceneFilter::Background => "ctxm_scene_bg",
            SceneFilter::Desktop => "ctxm_scene_desktop",
            SceneFilter::AllObjects => "ctxm_scene_all_objects",
            SceneFilter::Drive => "ctxm_scene_drive",
            SceneFilter::ThisPcRecycle => "ctxm_scene_thispc",
            SceneFilter::ShellNew => "ctxm_scene_new",
            SceneFilter::SendTo => "ctxm_scene_sendto",
            SceneFilter::ByExtension => "ctxm_scene_by_ext",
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

impl KnownClsid {
    /// Returns the catalog display title for `lang`.
    /// Third-party / Windows catalog aliases use Simplified Chinese only for
    /// `zh-CN` and fall back to English for other languages to keep maintenance
    /// bounded.
    pub const fn title(&self, lang: crate::i18n::Lang) -> &'static str {
        match lang {
            crate::i18n::Lang::ZhCn => self.title_zh,
            _ => self.title_en,
        }
    }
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
pub const CLASSIC_SCENE_ROOTS: [(&str, SceneFilter); 8] = [
    ("*", SceneFilter::File),
    ("Directory", SceneFilter::Dir),
    ("Directory\\Background", SceneFilter::Background),
    ("DesktopBackground", SceneFilter::Desktop),
    ("AllFilesystemObjects", SceneFilter::AllObjects),
    ("Drive", SceneFilter::Drive),
    (
        "CLSID\\{20D04FE0-3AEA-1069-A2D8-08002B30309D}",
        SceneFilter::ThisPcRecycle,
    ),
    (
        "CLSID\\{645FF040-5081-101B-9F08-00AA002F954E}",
        SceneFilter::ThisPcRecycle,
    ),
];

/// Friendly alias table for high-frequency Chinese & international shell
/// extensions whose registry key names are cryptic (e.g. `YunShellExtV164`,
/// `kdesktopshellext`, `Thunder`). Matched case-insensitively by substring on
/// the raw key name or DLL/EXE path.
pub struct FriendlyAlias {
    pub needle: &'static str,
    pub title_zh: &'static str,
    pub title_en: &'static str,
    pub publisher_zh: &'static str,
    pub publisher_en: &'static str,
}

pub const COMMON_ALIASES: &[FriendlyAlias] = &[
    FriendlyAlias {
        needle: "yunshellext",
        title_zh: "上传到百度网盘",
        title_en: "Upload to Baidu Netdisk",
        publisher_zh: "百度网盘",
        publisher_en: "Baidu Netdisk",
    },
    FriendlyAlias {
        needle: "baidunetdisk",
        title_zh: "百度网盘",
        title_en: "Baidu Netdisk",
        publisher_zh: "百度网盘",
        publisher_en: "Baidu Netdisk",
    },
    FriendlyAlias {
        needle: "thunder",
        title_zh: "上传到迅雷云盘",
        title_en: "Thunder",
        publisher_zh: "迅雷网络",
        publisher_en: "Xunlei",
    },
    FriendlyAlias {
        needle: "kdesktopshellext",
        title_zh: "WPS 桌面办公",
        title_en: "WPS Desktop",
        publisher_zh: "金山办公 WPS Office",
        publisher_en: "Kingsoft WPS Office",
    },
    FriendlyAlias {
        needle: "wps",
        title_zh: "WPS Office",
        title_en: "WPS Office",
        publisher_zh: "金山办公 WPS Office",
        publisher_en: "Kingsoft WPS Office",
    },
    FriendlyAlias {
        needle: "bandizip",
        title_zh: "Bandizip 压缩",
        title_en: "Bandizip",
        publisher_zh: "Bandisoft",
        publisher_en: "Bandisoft",
    },
    FriendlyAlias {
        needle: "7-zip",
        title_zh: "7-Zip",
        title_en: "7-Zip",
        publisher_zh: "7-Zip",
        publisher_en: "7-Zip",
    },
    FriendlyAlias {
        needle: "winrar",
        title_zh: "WinRAR",
        title_en: "WinRAR",
        publisher_zh: "RARLAB",
        publisher_en: "RARLAB",
    },
    FriendlyAlias {
        needle: "vscode",
        title_zh: "通过 Code 打开",
        title_en: "Open with Code",
        publisher_zh: "Visual Studio Code",
        publisher_en: "Visual Studio Code",
    },
    FriendlyAlias {
        needle: "notepad++",
        title_zh: "使用 Notepad++ 编辑",
        title_en: "Edit with Notepad++",
        publisher_zh: "Notepad++",
        publisher_en: "Notepad++",
    },
    FriendlyAlias {
        needle: "nppShell",
        title_zh: "使用 Notepad++ 编辑",
        title_en: "Edit with Notepad++",
        publisher_zh: "Notepad++",
        publisher_en: "Notepad++",
    },
    FriendlyAlias {
        needle: "everything",
        title_zh: "搜索 Everything",
        title_en: "Search Everything",
        publisher_zh: "voidtools Everything",
        publisher_en: "voidtools Everything",
    },
    FriendlyAlias {
        needle: "git_shell",
        title_zh: "Git Bash / GUI",
        title_en: "Git Bash / GUI",
        publisher_zh: "Git for Windows",
        publisher_en: "Git for Windows",
    },
    FriendlyAlias {
        needle: "potplayer",
        title_zh: "使用 PotPlayer 播放",
        title_en: "Play with PotPlayer",
        publisher_zh: "PotPlayer",
        publisher_en: "PotPlayer",
    },
    FriendlyAlias {
        needle: "nilesoft",
        title_zh: "Nilesoft Shell",
        title_en: "Nilesoft Shell",
        publisher_zh: "Nilesoft",
        publisher_en: "Nilesoft",
    },
    FriendlyAlias {
        needle: "huorong",
        title_zh: "火绒安全扫描",
        title_en: "Huorong Security Scan",
        publisher_zh: "火绒安全",
        publisher_en: "Huorong Security",
    },
    FriendlyAlias {
        needle: "360",
        title_zh: "360 安全卫士",
        title_en: "360 Security",
        publisher_zh: "奇虎 360",
        publisher_en: "360 Security",
    },
];

pub fn lookup_alias(
    raw_key: &str,
    target_path: &str,
    lang: crate::i18n::Lang,
) -> Option<(&'static str, &'static str)> {
    let k_low = raw_key.to_ascii_lowercase();
    let p_low = target_path.to_ascii_lowercase();
    for item in COMMON_ALIASES {
        let needle = item.needle.to_ascii_lowercase();
        if k_low.contains(&needle) || p_low.contains(&needle) {
            return Some(match lang {
                crate::i18n::Lang::ZhCn => (item.title_zh, item.publisher_zh),
                _ => (item.title_en, item.publisher_en),
            });
        }
    }
    None
}

/// Common extensions inspected for `ShellNew` ("New" submenu) entries.
pub const SHELL_NEW_EXTENSIONS: [&str; 12] = [
    ".txt", ".rtf", ".bmp", ".zip", ".rar", ".7z", ".docx", ".xlsx", ".pptx", ".md", ".json",
    ".ps1",
];
