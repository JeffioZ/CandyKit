//! Strongly-typed OS events emitted by the hidden Win32 host window.
//!
//! Modules subscribe only to the events they need; zero subscribers means zero
//! listener overhead.

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SystemEvent {
    PowerStatusChanged,
    SessionLocked,
    SessionUnlocked,
    SystemResumed,
    DisplayChanged,
    DpiChanged,
    ThemeChanged,
    TimeChanged,
    HotkeyTriggered {
        module_id: String,
        action_id: String,
    },
    TrayLeftClick,
    TrayRightClick {
        cursor_px: (i32, i32),
        work_area_px: (i32, i32, i32, i32),
        dpi: u32,
    },
    ShowPanelRequested,
}
