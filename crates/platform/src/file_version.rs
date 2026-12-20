//! Windows PE (`EXE` / `DLL`) version resource reader using
//! `GetFileVersionInfoSizeW` + `GetFileVersionInfoW` + `VerQueryValueW`.
//!
//! Prefers `StringFileInfo` (`ProductVersion` -> `FileVersion` -> `ProductName`),
//! falling back to `VS_FIXEDFILEINFO` when string tables are absent.

use std::path::Path;

use windows::Win32::Storage::FileSystem::{
    GetFileVersionInfoSizeW, GetFileVersionInfoW, VS_FIXEDFILEINFO, VerQueryValueW,
};
use windows::core::PCWSTR;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FileVersionInfo {
    pub product_version: Option<String>,
    pub file_version: Option<String>,
    pub product_name: Option<String>,
    pub file_description: Option<String>,
    pub company_name: Option<String>,
}

impl FileVersionInfo {
    /// Returns the preferred version string.
    ///
    /// Windows `.NET` / SDK-style binaries (e.g. G-Helper) frequently leave
    /// `ProductVersion` at the template default `1.0.0+<gitsha>` while setting
    /// the real release number in `FileVersion` (e.g. `0.291`). Conversely,
    /// Rust/Electron prereleases often keep `-beta.1` in `ProductVersion` while
    /// `FileVersion` is purely numeric (`3.1.0.0`).
    ///
    /// Rule:
    /// - If both exist and their leading numeric cores match (e.g. `3.1.0-beta.1`
    ///   vs `3.1.0.0`), prefer `ProductVersion` (cleaner / preserves prerelease).
    /// - If both exist and their numeric cores differ, prefer `FileVersion`
    ///   unless `FileVersion` is empty/placeholder (`0.0.0.0` / `1.0.0.0`).
    /// - Otherwise return whichever is present.
    pub fn preferred_version(&self) -> Option<&str> {
        let pv = self
            .product_version
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let fv = self
            .file_version
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());

        match (pv, fv) {
            (Some(p), Some(f)) => {
                if same_numeric_core(p, f)
                    || (is_placeholder_version(f) && !is_placeholder_version(p))
                {
                    Some(p)
                } else {
                    Some(f)
                }
            }
            (Some(p), None) => Some(p),
            (None, Some(f)) => Some(f),
            (None, None) => None,
        }
    }

    /// Returns the preferred display name (`ProductName`, then `FileDescription`).
    pub fn preferred_name(&self) -> Option<&str> {
        self.product_name
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .or_else(|| {
                self.file_description
                    .as_deref()
                    .filter(|s| !s.trim().is_empty())
            })
    }
}

/// Reads version metadata from a Windows PE binary (`.exe` / `.dll`).
pub fn read_file_version(path: &Path) -> Option<FileVersionInfo> {
    let path_str = path.to_str()?;
    let w_path = crate::wide(path_str);
    unsafe {
        let mut handle = 0u32;
        let size = GetFileVersionInfoSizeW(PCWSTR(w_path.as_ptr()), Some(&mut handle));
        if size == 0 || size > 16 * 1024 * 1024 {
            return None;
        }
        let mut buf = vec![0u8; size as usize];
        if GetFileVersionInfoW(
            PCWSTR(w_path.as_ptr()),
            Some(0),
            size,
            buf.as_mut_ptr().cast(),
        )
        .is_err()
        {
            return None;
        }

        let mut info = FileVersionInfo::default();

        // 1. Enumerate translation pairs in `\VarFileInfo\Translation`.
        let mut translations = query_translations(&buf);
        // Always include standard US-English / Unicode fallback pairs.
        if !translations.contains(&(0x0409, 0x04B0)) {
            translations.push((0x0409, 0x04B0));
        }
        if !translations.contains(&(0x0804, 0x04B0)) {
            translations.push((0x0804, 0x04B0));
        }
        if !translations.contains(&(0x0409, 0x04E4)) {
            translations.push((0x0409, 0x04E4));
        }
        if !translations.contains(&(0x0000, 0x04B0)) {
            translations.push((0x0000, 0x04B0));
        }

        for (lang, cp) in translations {
            if info.product_version.is_none() {
                info.product_version = query_string_info(&buf, lang, cp, "ProductVersion");
            }
            if info.file_version.is_none() {
                info.file_version = query_string_info(&buf, lang, cp, "FileVersion");
            }
            if info.product_name.is_none() {
                info.product_name = query_string_info(&buf, lang, cp, "ProductName");
            }
            if info.file_description.is_none() {
                info.file_description = query_string_info(&buf, lang, cp, "FileDescription");
            }
            if info.company_name.is_none() {
                info.company_name = query_string_info(&buf, lang, cp, "CompanyName");
            }
            if info.product_version.is_some()
                && info.file_version.is_some()
                && info.product_name.is_some()
                && info.file_description.is_some()
                && info.company_name.is_some()
            {
                break;
            }
        }

        // 2. Fallback to VS_FIXEDFILEINFO when StringFileInfo version strings are missing.
        if info.product_version.is_none() || info.file_version.is_none() {
            let mut ptr: *mut core::ffi::c_void = std::ptr::null_mut();
            let mut len = 0u32;
            let root = crate::wide("\\");
            if VerQueryValueW(
                buf.as_ptr().cast(),
                PCWSTR(root.as_ptr()),
                &mut ptr,
                &mut len,
            )
            .as_bool()
                && !ptr.is_null()
                && bounded_byte_len(&buf, ptr, len as usize)
                    >= std::mem::size_of::<VS_FIXEDFILEINFO>()
            {
                let fixed = std::ptr::read_unaligned(ptr.cast::<VS_FIXEDFILEINFO>());
                if info.product_version.is_none() {
                    let pv =
                        format_fixed_version(fixed.dwProductVersionMS, fixed.dwProductVersionLS);
                    if !pv.is_empty() {
                        info.product_version = Some(pv);
                    }
                }
                if info.file_version.is_none() {
                    let fv = format_fixed_version(fixed.dwFileVersionMS, fixed.dwFileVersionLS);
                    if !fv.is_empty() {
                        info.file_version = Some(fv);
                    }
                }
            }
        }

        if info.preferred_version().is_some()
            || info.preferred_name().is_some()
            || info.company_name.is_some()
        {
            Some(info)
        } else {
            None
        }
    }
}

fn format_fixed_version(ms: u32, ls: u32) -> String {
    let major = (ms >> 16) & 0xFFFF;
    let minor = ms & 0xFFFF;
    let build = (ls >> 16) & 0xFFFF;
    let rev = ls & 0xFFFF;
    if major == 0 && minor == 0 && build == 0 && rev == 0 {
        return String::new();
    }
    if rev == 0 {
        format!("{major}.{minor}.{build}")
    } else {
        format!("{major}.{minor}.{build}.{rev}")
    }
}

/// Clamps a `VerQueryValueW` pointer/byte-length against the owned version
/// buffer so malformed PE resources cannot cause out-of-bounds reads or huge
/// allocations.
fn bounded_byte_len(buf: &[u8], ptr: *const core::ffi::c_void, reported_bytes: usize) -> usize {
    let start = buf.as_ptr() as usize;
    let end = start + buf.len();
    let p = ptr as usize;
    if p < start || p >= end {
        return 0;
    }
    reported_bytes.min(end - p)
}

unsafe fn query_translations(buf: &[u8]) -> Vec<(u16, u16)> {
    let mut ptr: *mut core::ffi::c_void = std::ptr::null_mut();
    let mut len = 0u32;
    let query = crate::wide(r"\VarFileInfo\Translation");
    let ok = unsafe {
        VerQueryValueW(
            buf.as_ptr().cast(),
            PCWSTR(query.as_ptr()),
            &mut ptr,
            &mut len,
        )
        .as_bool()
    };
    if !ok || ptr.is_null() {
        return Vec::new();
    }
    let avail_bytes = bounded_byte_len(buf, ptr, len as usize);
    let count = avail_bytes / 4;
    if count == 0 {
        return Vec::new();
    }
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let pair_ptr = unsafe { ptr.cast::<u16>().add(i * 2) };
        let lang = unsafe { std::ptr::read_unaligned(pair_ptr) };
        let cp = unsafe { std::ptr::read_unaligned(pair_ptr.add(1)) };
        out.push((lang, cp));
    }
    out
}

unsafe fn query_string_info(buf: &[u8], lang: u16, cp: u16, field: &str) -> Option<String> {
    let sub = format!(r"\StringFileInfo\{lang:04x}{cp:04x}\{field}");
    let w_sub = crate::wide(&sub);
    let mut ptr: *mut core::ffi::c_void = std::ptr::null_mut();
    let mut len = 0u32;
    let ok = unsafe {
        VerQueryValueW(
            buf.as_ptr().cast(),
            PCWSTR(w_sub.as_ptr()),
            &mut ptr,
            &mut len,
        )
        .as_bool()
    };
    if !ok || ptr.is_null() || len == 0 {
        return None;
    }
    // Bounds-check the returned pointer against the owned version buffer and
    // read each UTF-16 unit unaligned (malformed PE resources may be odd-aligned).
    let start = buf.as_ptr() as usize;
    let end = start + buf.len();
    let p = ptr as usize;
    let max_units = end.saturating_sub(p) / 2;
    if p < start || max_units == 0 {
        return None;
    }
    let units = (len as usize).min(max_units);
    let mut chars: Vec<u16> = Vec::with_capacity(units);
    for i in 0..units {
        let c = unsafe { ptr.cast::<u16>().add(i).read_unaligned() };
        if c == 0 {
            break;
        }
        chars.push(c);
    }
    let text = String::from_utf16_lossy(&chars);
    let trimmed = text.trim();
    let is_placeholder = trimmed.starts_with("TODO:")
        || trimmed.starts_with("TODO ")
        || (trimmed.starts_with('<') && trimmed.ends_with('>'));
    if trimmed.is_empty() || is_placeholder {
        None
    } else {
        Some(trimmed.to_string())
    }
}

fn extract_numeric_core(ver: &str) -> Vec<u32> {
    let s = ver.trim().trim_start_matches(['v', 'V']);
    let head = s.split(['-', '+', ' ']).next().unwrap_or(s);
    let mut nums: Vec<u32> = head
        .split('.')
        .filter_map(|part| part.parse::<u32>().ok())
        .collect();
    while nums.len() > 1 && nums.last() == Some(&0) {
        nums.pop();
    }
    nums
}

fn same_numeric_core(a: &str, b: &str) -> bool {
    let na = extract_numeric_core(a);
    let nb = extract_numeric_core(b);
    !na.is_empty() && na == nb
}

fn is_placeholder_version(ver: &str) -> bool {
    let core = extract_numeric_core(ver);
    core.is_empty() || core == [0] || core == [1]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prefers_file_version_for_dotnet_default_product_version() {
        let ghelper = FileVersionInfo {
            product_version: Some("1.0.0+f62d584d24d4ea12ff902b873f9127edafbcd742".into()),
            file_version: Some("0.291".into()),
            product_name: Some("GHelper".into()),
            file_description: Some("GHelper".into()),
            company_name: None,
        };
        assert_eq!(ghelper.preferred_version(), Some("0.291"));
    }

    #[test]
    fn preserves_product_version_when_numeric_core_matches() {
        let candykit = FileVersionInfo {
            product_version: Some("3.1.0-beta.1".into()),
            file_version: Some("3.1.0.0".into()),
            product_name: Some("CandyKit".into()),
            file_description: None,
            company_name: None,
        };
        assert_eq!(candykit.preferred_version(), Some("3.1.0-beta.1"));
    }
}
