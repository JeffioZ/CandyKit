//! Windows accessibility text-scale helper.

use std::sync::LazyLock;
use std::sync::atomic::{AtomicU32, Ordering};

static TEXT_PERCENT: LazyLock<AtomicU32> = LazyLock::new(|| AtomicU32::new(query_text_percent()));

pub fn text_percent() -> u32 {
    TEXT_PERCENT.load(Ordering::Relaxed)
}

pub fn refresh_text_scale() {
    TEXT_PERCENT.store(query_text_percent(), Ordering::Relaxed);
}

fn query_text_percent() -> u32 {
    crate::reg::read_dword(
        windows::Win32::System::Registry::HKEY_CURRENT_USER,
        r"Software\Microsoft\Accessibility",
        "TextScaleFactor",
        false,
    )
    .filter(|percent| (100..=225).contains(percent))
    .unwrap_or(100)
}
