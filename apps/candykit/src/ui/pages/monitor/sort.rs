//! Locale-aware natural name comparison for Project Updates sorting.
//!
//! Uses Win32 `CompareStringEx` with `LINGUISTIC_IGNORECASE | SORT_DIGITSASNUMBERS`
//! keyed to the active UI language (falling back to the Windows user locale
//! when language is Auto) so Chinese names sort by pinyin and numeric suffixes
//! (`v9` < `v10`) order naturally.

use std::cmp::Ordering;

use candykit_core::i18n::Lang;
use candykit_core::schema::Language;
use windows::Win32::Globalization::{
    CSTR_EQUAL, CSTR_GREATER_THAN, CSTR_LESS_THAN, CompareStringEx, LINGUISTIC_IGNORECASE,
    SORT_DIGITSASNUMBERS,
};
use windows::core::PCWSTR;

/// Pre-resolved locale buffer reused across every comparison in one sort pass,
/// avoiding `O(N log N)` config locks and UTF-16 locale allocations.
pub(super) struct NameCollator {
    locale_buf: Option<Vec<u16>>,
}

impl NameCollator {
    pub(super) fn for_lang(lang: Lang) -> Self {
        let configured = crate::cfg_map(|c| c.app.language);
        let tag = if configured == Language::Auto {
            None
        } else {
            Some(match lang {
                Lang::En => "en-US",
                Lang::ZhCn => "zh-CN",
                Lang::ZhTw => "zh-TW",
                Lang::Ja => "ja-JP",
                Lang::Ko => "ko-KR",
            })
        };
        Self {
            locale_buf: tag.map(crate::wide),
        }
    }

    pub(super) fn compare(&self, a: &str, b: &str) -> Ordering {
        // Win32 `LOCALE_NAME_USER_DEFAULT` is defined as `NULL`.
        let locale_ptr = match &self.locale_buf {
            Some(buf) => PCWSTR(buf.as_ptr()),
            None => PCWSTR::null(),
        };
        let wa: Vec<u16> = a.encode_utf16().collect();
        let wb: Vec<u16> = b.encode_utf16().collect();
        let flags = LINGUISTIC_IGNORECASE | SORT_DIGITSASNUMBERS;
        let res = unsafe { CompareStringEx(locale_ptr, flags, &wa, &wb, None, None, None) };
        match res {
            CSTR_LESS_THAN => Ordering::Less,
            CSTR_EQUAL => Ordering::Equal,
            CSTR_GREATER_THAN => Ordering::Greater,
            _ => a.to_ascii_lowercase().cmp(&b.to_ascii_lowercase()),
        }
    }
}
