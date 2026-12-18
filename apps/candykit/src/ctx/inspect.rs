//! Pure read-only Win32 metadata & icon inspector for Context Menu Manager.
//!
//! Safety redline: NEVER loads third-party COM DLLs with `DllMain` execution.
//! - `SHLoadIndirectString` loads `@dll,-id` MUI strings with `LOAD_LIBRARY_AS_DATAFILE`.
//! - `GetFileVersionInfoW` reads PE version resources strictly as data.
//! - `ExtractIconExW` / `SHGetFileInfoW` read PE icon resources strictly as data.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use candykit_core::ctx_catalog::SceneFilter;
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, CreateDIBSection,
    DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDIBits, GetObjectW, HGDIOBJ, SelectObject,
};
use windows::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_NORMAL, GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW,
};
use windows::Win32::UI::Shell::{
    ExtractIconExW, SHFILEINFOW, SHGFI_ICON, SHGFI_LARGEICON, SHGFI_USEFILEATTRIBUTES,
    SHGetFileInfoW, SHLoadIndirectString,
};
use windows::Win32::UI::WindowsAndMessaging::{
    DI_NORMAL, DestroyIcon, DrawIconEx, GetIconInfo, HICON, ICONINFO, PrivateExtractIconsW,
};
use windows::core::PCWSTR;

use crate::wide;

/// Strips Win32 `&` accelerator mnemonics while preserving escaped `&&` as `&`.
fn strip_mnemonic(raw: &str) -> String {
    raw.replace("&&", "\0").replace('&', "").replace('\0', "&")
}

/// Resolves Windows `@dll,-id` indirect MUI strings read-only via `SHLoadIndirectString`.
pub fn resolve_indirect_string(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if !trimmed.starts_with('@') {
        return Some(strip_mnemonic(trimmed));
    }
    let w_in = wide(trimmed);
    let mut out = [0u16; 1024];
    let ok = unsafe { SHLoadIndirectString(PCWSTR(w_in.as_ptr()), &mut out, None).is_ok() };
    if !ok {
        return None;
    }
    let len = out.iter().position(|&c| c == 0).unwrap_or(out.len());
    let resolved = strip_mnemonic(String::from_utf16_lossy(&out[..len]).trim());
    if resolved.is_empty() || resolved.starts_with('@') {
        None
    } else {
        Some(resolved)
    }
}

/// Resolves an AppxManifest `ms-resource:...` string via `SHLoadIndirectString`.
fn resolve_appx_resource(full_name: &str, raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if !trimmed.starts_with("ms-resource:") {
        return None;
    }
    let spec = format!("@{{{full_name}?{trimmed}}}");
    resolve_indirect_string(&spec).or_else(|| {
        let leaf = trimmed
            .trim_start_matches("ms-resource:")
            .trim_start_matches('/');
        if leaf.is_empty() {
            return None;
        }
        let alt = format!("@{{{full_name}?ms-resource:///Resources/{leaf}}}");
        resolve_indirect_string(&alt)
    })
}

/// Extracted read-only PE version metadata (`FileDescription`, `ProductName`, `CompanyName`).
#[derive(Clone, Debug, Default)]
pub struct PeVersionInfo {
    pub file_desc: String,
    pub product_name: String,
    pub company_name: String,
}

/// Reads PE version strings from an `.exe` or `.dll` without executing any code.
pub fn read_pe_version_info(path: &str) -> PeVersionInfo {
    let expanded = expand_env_vars(path.trim().trim_matches('"'));
    let p = Path::new(&expanded);
    if !p.is_absolute() || !p.is_file() {
        return PeVersionInfo::default();
    }
    let w_path = wide(&expanded);
    let mut handle = 0u32;
    let size = unsafe { GetFileVersionInfoSizeW(PCWSTR(w_path.as_ptr()), Some(&mut handle)) };
    if size == 0 || size > 4 * 1024 * 1024 {
        return PeVersionInfo::default();
    }
    let mut buf = vec![0u8; size as usize];
    let ok = unsafe {
        GetFileVersionInfoW(
            PCWSTR(w_path.as_ptr()),
            Some(0),
            size,
            buf.as_mut_ptr() as *mut core::ffi::c_void,
        )
        .is_ok()
    };
    if !ok {
        return PeVersionInfo::default();
    }

    // Query VarFileInfo\Translation to discover language/codepage pairs.
    let mut lang_cp: Vec<(u16, u16)> = Vec::new();
    let mut trans_ptr: *mut core::ffi::c_void = std::ptr::null_mut();
    let mut trans_len = 0u32;
    let w_trans = wide("\\VarFileInfo\\Translation");
    let has_trans = unsafe {
        VerQueryValueW(
            buf.as_ptr() as *const core::ffi::c_void,
            PCWSTR(w_trans.as_ptr()),
            &mut trans_ptr,
            &mut trans_len,
        )
        .as_bool()
    };
    if has_trans && !trans_ptr.is_null() && trans_len >= 4 {
        let count = (trans_len as usize) / 4;
        let pairs = unsafe { std::slice::from_raw_parts(trans_ptr as *const u16, count * 2) };
        for chunk in pairs.as_chunks::<2>().0 {
            lang_cp.push((chunk[0], chunk[1]));
        }
    }
    // Common fallbacks (Simplified Chinese, US English Unicode, Neutral)
    lang_cp.push((0x0804, 0x04B0));
    lang_cp.push((0x0409, 0x04B0));
    lang_cp.push((0x0409, 0x04E4));

    let query_field = |field: &str| -> String {
        for &(lang, cp) in &lang_cp {
            let sub = format!("\\StringFileInfo\\{lang:04x}{cp:04x}\\{field}");
            let w_sub = wide(&sub);
            let mut ptr: *mut core::ffi::c_void = std::ptr::null_mut();
            let mut len = 0u32;
            let found = unsafe {
                VerQueryValueW(
                    buf.as_ptr() as *const core::ffi::c_void,
                    PCWSTR(w_sub.as_ptr()),
                    &mut ptr,
                    &mut len,
                )
                .as_bool()
            };
            if found && !ptr.is_null() && len > 1 {
                let slice = unsafe { std::slice::from_raw_parts(ptr as *const u16, len as usize) };
                let end = slice.iter().position(|&c| c == 0).unwrap_or(slice.len());
                let s = String::from_utf16_lossy(&slice[..end]).trim().to_string();
                let is_placeholder = s.starts_with("TODO:")
                    || s.starts_with("TODO ")
                    || (s.starts_with('<') && s.ends_with('>'));
                if !s.is_empty() && !is_placeholder {
                    return s;
                }
            }
        }
        String::new()
    };

    PeVersionInfo {
        file_desc: query_field("FileDescription"),
        product_name: query_field("ProductName"),
        company_name: query_field("CompanyName"),
    }
}

/// Analyzes a bitmap's non-transparent pixels and returns `(is_light_glyph, is_dark_glyph)`
/// so strictly monochrome white/black line-art icons (e.g. ChatGPT) receive a contrasting badge,
/// while colorful icons on white tiles (e.g. Baidu Netdisk) are never misclassified.
pub fn classify_icon_luma(bmp: &cpui::Bitmap) -> (bool, bool) {
    let mut visible = 0u32;
    let mut luma_sum = 0.0f32;
    let mut dark_px = 0u32;
    let mut light_px = 0u32;
    let mut colorful_px = 0u32;
    for px in bmp.rgba().as_chunks::<4>().0 {
        if px[3] < 64 {
            continue;
        }
        visible += 1;
        let max_c = px[0].max(px[1]).max(px[2]);
        let min_c = px[0].min(px[1]).min(px[2]);
        if max_c.saturating_sub(min_c) > 28 {
            colorful_px += 1;
        }
        let luma =
            (0.2126 * f32::from(px[0]) + 0.7152 * f32::from(px[1]) + 0.0722 * f32::from(px[2]))
                / 255.0;
        luma_sum += luma;
        if luma < 0.50 {
            dark_px += 1;
        }
        if luma > 0.50 {
            light_px += 1;
        }
    }
    if visible == 0 {
        return (false, false);
    }
    let is_achromatic = (colorful_px * 20) < visible;
    if !is_achromatic {
        return (false, false);
    }
    let avg = luma_sum / visible as f32;
    let is_light = avg > 0.84 && (dark_px * 10) < visible;
    let is_dark = avg < 0.16 && (light_px * 10) < visible;
    (is_light, is_dark)
}

/// Converts a Win32 `HICON` into a crisp RGBA `cpui::Bitmap` (top-down, non-premultiplied)
/// and destroys the `HICON`.
///
/// Prefers reading the native 32-bit `ICONINFO.hbmColor` directly via `GetDIBits` so modern
/// HiDPI PNG/ARGB icons retain their exact straight-alpha anti-aliased edges without GDI
/// resampling jaggedness; falls back to `DrawIconEx` for legacy masked icons.
unsafe fn hicon_to_bitmap(hicon: HICON) -> Option<cpui::Bitmap> {
    if hicon.is_invalid() {
        return None;
    }
    unsafe {
        let dc = CreateCompatibleDC(None);
        if dc.is_invalid() {
            let _ = DestroyIcon(hicon);
            return None;
        }

        // Lossless path: read native 32-bit ARGB color bitmap directly.
        let mut ii = ICONINFO::default();
        if GetIconInfo(hicon, &mut ii).is_ok() {
            let mut result: Option<cpui::Bitmap> = None;
            if !ii.hbmColor.is_invalid() {
                let mut bm = BITMAP::default();
                let got = GetObjectW(
                    HGDIOBJ(ii.hbmColor.0),
                    std::mem::size_of::<BITMAP>() as i32,
                    Some(&mut bm as *mut _ as *mut core::ffi::c_void),
                );
                if got > 0
                    && bm.bmWidth > 0
                    && bm.bmHeight > 0
                    && bm.bmWidth <= 256
                    && bm.bmHeight <= 256
                {
                    let w = bm.bmWidth as usize;
                    let h = bm.bmHeight as usize;
                    let mut bmi = BITMAPINFO {
                        bmiHeader: BITMAPINFOHEADER {
                            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                            biWidth: bm.bmWidth,
                            biHeight: -bm.bmHeight,
                            biPlanes: 1,
                            biBitCount: 32,
                            biCompression: BI_RGB.0,
                            ..Default::default()
                        },
                        ..Default::default()
                    };
                    let mut raw = vec![0u8; w * h * 4];
                    let lines = GetDIBits(
                        dc,
                        ii.hbmColor,
                        0,
                        bm.bmHeight as u32,
                        Some(raw.as_mut_ptr() as *mut core::ffi::c_void),
                        &mut bmi,
                        DIB_RGB_COLORS,
                    );
                    if lines > 0 {
                        let any_alpha = raw.as_chunks::<4>().0.iter().any(|px| px[3] > 0);
                        if any_alpha {
                            let mut rgba = vec![0u8; w * h * 4];
                            for (src, dst) in raw
                                .as_chunks::<4>()
                                .0
                                .iter()
                                .zip(rgba.as_chunks_mut::<4>().0.iter_mut())
                            {
                                dst[0] = src[2];
                                dst[1] = src[1];
                                dst[2] = src[0];
                                dst[3] = src[3];
                            }
                            result = cpui::Bitmap::from_rgba(w as u32, h as u32, rgba);
                        }
                    }
                }
            }
            if !ii.hbmColor.is_invalid() {
                let _ = DeleteObject(HGDIOBJ(ii.hbmColor.0));
            }
            if !ii.hbmMask.is_invalid() {
                let _ = DeleteObject(HGDIOBJ(ii.hbmMask.0));
            }
            if result.is_some() {
                let _ = DeleteDC(dc);
                let _ = DestroyIcon(hicon);
                return result;
            }
        }

        // Legacy fallback for 1-bit masked icons without an alpha channel.
        const ICON_PX: i32 = 64;
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: ICON_PX,
                biHeight: -ICON_PX,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
        let Ok(bmp) = CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0) else {
            let _ = DeleteDC(dc);
            let _ = DestroyIcon(hicon);
            return None;
        };
        if bmp.is_invalid() || bits.is_null() {
            if !bmp.is_invalid() {
                let _ = DeleteObject(HGDIOBJ(bmp.0));
            }
            let _ = DeleteDC(dc);
            let _ = DestroyIcon(hicon);
            return None;
        }
        let old = SelectObject(dc, HGDIOBJ(bmp.0));
        let len = (ICON_PX * ICON_PX * 4) as usize;
        let slice = std::slice::from_raw_parts_mut(bits as *mut u8, len);
        slice.fill(0);
        let _ = DrawIconEx(dc, 0, 0, hicon, ICON_PX, ICON_PX, 0, None, DI_NORMAL);

        // Convert BGRA -> RGBA and verify the icon isn't completely transparent.
        let mut rgba = vec![0u8; len];
        let mut any_visible = false;
        let mut any_alpha = false;
        for (src, dst) in slice
            .as_chunks::<4>()
            .0
            .iter()
            .zip(rgba.as_chunks_mut::<4>().0.iter_mut())
        {
            dst[0] = src[2];
            dst[1] = src[1];
            dst[2] = src[0];
            dst[3] = src[3];
            if src[3] > 0 {
                any_alpha = true;
                any_visible = true;
            } else if src[0] > 0 || src[1] > 0 || src[2] > 0 {
                any_visible = true;
            }
        }
        // Legacy 24-bit icons without an alpha channel leave alpha=0 while RGB>0.
        if any_visible && !any_alpha {
            for px in rgba.as_chunks_mut::<4>().0 {
                if px[0] > 0 || px[1] > 0 || px[2] > 0 {
                    px[3] = 255;
                }
            }
        }

        SelectObject(dc, old);
        let _ = DeleteObject(HGDIOBJ(bmp.0));
        let _ = DeleteDC(dc);
        let _ = DestroyIcon(hicon);
        if any_visible {
            cpui::Bitmap::from_rgba(ICON_PX as u32, ICON_PX as u32, rgba)
        } else {
            None
        }
    }
}

/// Parses `"C:\path\app.exe,-101"`, `"@shell32.dll,-167"`, or `"C:\path\app.ico"`
/// into `(path, index)`.
fn split_icon_spec(raw: &str) -> (String, i32) {
    let trimmed = raw.trim().trim_start_matches('@').trim();
    if let Some((left, right)) = trimmed.rsplit_once(',')
        && let Ok(idx) = right.trim().parse::<i32>()
    {
        return (left.trim().trim_matches('"').to_string(), idx);
    }
    (trimmed.trim_matches('"').to_string(), 0)
}

/// Resolves relative system binary names (e.g. `shell32.dll`, `imageres.dll`, `cmd.exe`)
/// against `%SystemRoot%\System32` and `%SystemRoot%`.
fn resolve_icon_file(path: &str) -> Option<PathBuf> {
    let p = Path::new(path);
    if p.is_absolute() {
        return p.is_file().then(|| p.to_path_buf());
    }
    if let Ok(root) = std::env::var("SystemRoot") {
        let sys32 = Path::new(&root).join("System32").join(path);
        if sys32.is_file() {
            return Some(sys32);
        }
        let win = Path::new(&root).join(path);
        if win.is_file() {
            return Some(win);
        }
    }
    if let Ok(path_env) = std::env::var("PATH") {
        for dir in std::env::split_paths(&path_env) {
            let cand = dir.join(path);
            if cand.is_file() {
                return Some(cand);
            }
        }
    }
    p.is_file().then(|| p.to_path_buf())
}

fn expand_env_vars(raw: &str) -> String {
    if !raw.contains('%') {
        return raw.to_string();
    }
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(start) = rest.find('%') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        if let Some(end) = after.find('%') {
            let var = &after[..end];
            if !var.is_empty()
                && let Ok(val) = std::env::var(var)
            {
                out.push_str(&val);
            } else {
                out.push('%');
                out.push_str(var);
                out.push('%');
            }
            rest = &after[end + 1..];
        } else {
            out.push_str(&rest[start..]);
            rest = "";
            break;
        }
    }
    out.push_str(rest);
    out
}

/// Extracts a 24×24 RGBA icon from an icon spec (`"file.exe,0"`), executable, DLL,
/// or sibling `.exe` in the same folder (for COM DLLs that don't embed an icon).
pub fn extract_icon_from_spec(
    raw_spec: &str,
    cache: &mut HashMap<String, Option<cpui::Bitmap>>,
) -> Option<cpui::Bitmap> {
    let (raw_path, idx) = split_icon_spec(raw_spec);
    let path = expand_env_vars(&raw_path);
    if path.is_empty() || path.contains('%') {
        return None;
    }
    let cache_key = format!("{}#{idx}", path.to_ascii_lowercase());
    if let Some(hit) = cache.get(&cache_key) {
        return hit.clone();
    }
    let Some(resolved) = resolve_icon_file(&path) else {
        cache.insert(cache_key, None);
        return None;
    };
    let resolved_str = resolved.to_string_lossy().to_string();
    let is_dll = resolved
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("dll"));

    // For DLLs, only accept embedded icon resources first so a generic Windows
    // DLL file icon from SHGetFileInfoW never masks the sibling-EXE / nearby-app fallback.
    let mut result = extract_embedded_icon(&resolved_str, idx);
    if result.is_none()
        && is_dll
        && let Some(parent) = resolved.parent()
        && let Ok(dir) = std::fs::read_dir(parent)
    {
        for entry in dir.flatten().take(16) {
            let ep = entry.path();
            if ep
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("exe"))
                && let Some(bmp) = extract_embedded_icon(&ep.to_string_lossy(), 0)
            {
                result = Some(bmp);
                break;
            }
        }
    }
    if result.is_none() && !is_dll {
        result = extract_shell_file_icon(&resolved_str);
    }
    cache.insert(cache_key, result.clone());
    result
}

fn extract_embedded_icon(path: &str, index: i32) -> Option<cpui::Bitmap> {
    let w_path = wide(path);
    // 1. Prefer PrivateExtractIconsW at 64×64 (matches ContextMenuMgr / Explorer HiDPI quality).
    if w_path.len() <= 260 {
        let mut path_buf = [0u16; 260];
        path_buf[..w_path.len()].copy_from_slice(&w_path);
        let mut hi_icons = [HICON::default()];
        let mut hi_id = 0u32;
        let hi_count = unsafe {
            PrivateExtractIconsW(
                &path_buf,
                index,
                64,
                64,
                Some(&mut hi_icons),
                Some(&mut hi_id),
                0,
            )
        };
        if hi_count > 0 && hi_count != u32::MAX && !hi_icons[0].is_invalid() {
            return unsafe { hicon_to_bitmap(hi_icons[0]) };
        }
    }

    // 2. Fallback to ExtractIconExW
    let mut small = HICON::default();
    let mut large = HICON::default();
    let count = unsafe {
        ExtractIconExW(
            PCWSTR(w_path.as_ptr()),
            index,
            Some(&mut large),
            Some(&mut small),
            1,
        )
    };
    if count > 0 {
        let chosen = if !large.is_invalid() {
            if !small.is_invalid() {
                unsafe {
                    let _ = DestroyIcon(small);
                }
            }
            large
        } else {
            small
        };
        if !chosen.is_invalid() {
            return unsafe { hicon_to_bitmap(chosen) };
        }
    }
    None
}

fn extract_shell_file_icon(path: &str) -> Option<cpui::Bitmap> {
    let w_path = wide(path);
    // Handles `.ico`, `.lnk`, `.exe` without explicit resource index, etc.
    let mut sfi = SHFILEINFOW::default();
    let res = unsafe {
        SHGetFileInfoW(
            PCWSTR(w_path.as_ptr()),
            FILE_ATTRIBUTE_NORMAL,
            Some(&mut sfi),
            std::mem::size_of::<SHFILEINFOW>() as u32,
            SHGFI_ICON | SHGFI_LARGEICON,
        )
    };
    let hicon = sfi.hIcon;
    if res != 0 && !hicon.is_invalid() {
        return unsafe { hicon_to_bitmap(hicon) };
    }
    None
}

/// Extracts the shell icon associated with a file extension (e.g. `".txt"` for `ShellNew`).
pub fn extract_extension_icon(
    ext: &str,
    cache: &mut HashMap<String, Option<cpui::Bitmap>>,
) -> Option<cpui::Bitmap> {
    let key = format!("ext:{}", ext.to_ascii_lowercase());
    if let Some(hit) = cache.get(&key) {
        return hit.clone();
    }
    let w_ext = wide(ext);
    let mut sfi = SHFILEINFOW::default();
    let res = unsafe {
        SHGetFileInfoW(
            PCWSTR(w_ext.as_ptr()),
            FILE_ATTRIBUTE_NORMAL,
            Some(&mut sfi),
            std::mem::size_of::<SHFILEINFOW>() as u32,
            SHGFI_ICON | SHGFI_LARGEICON | SHGFI_USEFILEATTRIBUTES,
        )
    };
    let hicon = sfi.hIcon;
    let bmp = if res != 0 && !hicon.is_invalid() {
        unsafe { hicon_to_bitmap(hicon) }
    } else {
        None
    };
    cache.insert(key, bmp.clone());
    bmp
}

// ---- Dynamic Win11 Modern Context Menu (`AppxManifest.xml`) Scanner --------

#[derive(Clone, Debug)]
pub struct Win11ModernItem {
    pub clsid: String,
    pub title: String,
    pub publisher: String,
    pub pkg_family: String,
    pub target_path: String,
    pub logo_path: Option<PathBuf>,
    pub scenes: Vec<SceneFilter>,
    pub is_builtin: bool,
}

fn resolve_appx_logo(root_folder: &str, logo_rel: &str) -> Option<PathBuf> {
    if logo_rel.is_empty() {
        return None;
    }
    let base = PathBuf::from(root_folder).join(logo_rel);
    if base.is_file() {
        return Some(base);
    }
    let stem = base.file_stem()?.to_string_lossy().to_string();
    let ext = base.extension()?.to_string_lossy().to_string();
    let parent = base.parent()?;
    for suffix in [
        "targetsize-48_altform-unplated",
        "targetsize-32_altform-unplated",
        "targetsize-48",
        "targetsize-32",
        "scale-200",
        "scale-150",
        "scale-125",
        "scale-100",
        "targetsize-24",
    ] {
        let cand = parent.join(format!("{stem}.{suffix}.{ext}"));
        if cand.is_file() {
            return Some(cand);
        }
    }
    None
}

/// Decodes a small PNG app logo (MSIX `AppxManifest.xml` `<Logo>`) into a `cpui::Bitmap`.
pub fn load_png_icon(
    path: &Path,
    cache: &mut HashMap<String, Option<cpui::Bitmap>>,
) -> Option<cpui::Bitmap> {
    let key = format!("png:{}", path.to_string_lossy().to_ascii_lowercase());
    if let Some(hit) = cache.get(&key) {
        return hit.clone();
    }
    let bmp = std::fs::read(path)
        .ok()
        .and_then(|bytes| cpui::Bitmap::from_png(&bytes).ok());
    cache.insert(key, bmp.clone());
    bmp
}

/// Derives `PackageFamilyName` (`Name_PubId`) from `PackageFullName`
/// (`Name_Version_Arch_ResourceId_PubId`).
pub fn package_family_from_full(full: &str) -> String {
    let parts: Vec<&str> = full.split('_').collect();
    if parts.len() >= 2 {
        format!("{}_{}", parts[0], parts[parts.len() - 1])
    } else {
        full.to_string()
    }
}

fn extract_xml_tag<'a>(xml: &'a str, tag: &str) -> Option<&'a str> {
    let open = format!("<{tag}>");
    let close = format!("</{tag}>");
    let start = xml.find(&open)? + open.len();
    let end = xml[start..].find(&close)? + start;
    Some(xml[start..end].trim())
}

fn extract_attr<'a>(fragment: &'a str, attr: &str) -> Option<&'a str> {
    let needle = format!("{attr}=\"");
    let mut offset = 0usize;
    while let Some(pos) = fragment[offset..].find(&needle) {
        let abs = offset + pos;
        let boundary_ok = abs == 0
            || fragment.as_bytes()[abs - 1].is_ascii_whitespace()
            || fragment.as_bytes()[abs - 1] == b'<';
        if boundary_ok {
            let start = abs + needle.len();
            let end = fragment[start..].find('"')? + start;
            return Some(&fragment[start..end]);
        }
        offset = abs + needle.len();
    }
    None
}

/// Resolves the best PNG logo path from an MSIX package root's `AppxManifest.xml`.
pub fn resolve_appx_logo_for_package(root_folder: &str) -> Option<PathBuf> {
    let manifest_path = PathBuf::from(root_folder).join("AppxManifest.xml");
    let xml = std::fs::read_to_string(&manifest_path).ok()?;
    let logo_rel = extract_attr(&xml, "Square44x44Logo")
        .or_else(|| extract_xml_tag(&xml, "Logo"))
        .unwrap_or("");
    resolve_appx_logo(root_folder, logo_rel)
}

/// Extracts an MSIX/UWP package's PNG app icon with monochrome luma classification.
pub fn extract_uwp_icon(
    root_folder: &str,
    cache: &mut HashMap<String, Option<cpui::Bitmap>>,
) -> (Option<cpui::Bitmap>, bool, bool) {
    let Some(logo_path) = resolve_appx_logo_for_package(root_folder) else {
        return (None, false, false);
    };
    let bmp = load_png_icon(&logo_path, cache);
    let (light, dark) = bmp.as_ref().map_or((false, false), classify_icon_luma);
    (bmp, light, dark)
}

/// Scans installed MSIX packages under `HKCU\...\AppModel\Repository\Packages`
/// and reads their `AppxManifest.xml` to discover dynamic Win11 Modern Context
/// Menu entries (`desktop4:FileExplorerContextMenus` / `desktop5:FileExplorerContextMenus`).
pub fn scan_win11_modern_packages(
    pkg_roots: &[(String, String)], // (PackageFullName, PackageRootFolder)
) -> Vec<Win11ModernItem> {
    let mut out = Vec::new();
    for (full_name, root_folder) in pkg_roots {
        // Fast skip for common non-shell Windows runtime/framework packages.
        if full_name.starts_with("Microsoft.VCLibs.")
            || full_name.starts_with("Microsoft.UI.Xaml.")
            || full_name.starts_with("Microsoft.NET.")
            || full_name.starts_with("Microsoft.DirectX")
            || full_name.starts_with("Microsoft.WindowsAppRuntime.")
            || full_name.starts_with("Microsoft.Services.Store.")
            || full_name.starts_with("Microsoft.Advertising.")
            || full_name.starts_with("Microsoft.WebMediaExtensions")
            || full_name.starts_with("Microsoft.HEIFImageExtension")
            || full_name.starts_with("Microsoft.VP9VideoExtensions")
            || full_name.starts_with("Microsoft.WebpImageExtension")
        {
            continue;
        }
        let manifest_path = PathBuf::from(root_folder).join("AppxManifest.xml");
        let Ok(xml) = std::fs::read_to_string(&manifest_path) else {
            continue;
        };
        if !xml.contains("FileExplorerContextMenus") {
            continue;
        }
        let pkg_family = package_family_from_full(full_name);
        let raw_display = extract_xml_tag(&xml, "DisplayName").unwrap_or("");
        let display_name = if raw_display.is_empty() {
            full_name
                .split('_')
                .next()
                .unwrap_or(full_name)
                .rsplit('.')
                .next()
                .unwrap_or(full_name)
                .to_string()
        } else if raw_display.starts_with("ms-resource:") {
            resolve_appx_resource(full_name, raw_display).unwrap_or_else(|| {
                full_name
                    .split('_')
                    .next()
                    .unwrap_or(full_name)
                    .rsplit('.')
                    .next()
                    .unwrap_or(full_name)
                    .to_string()
            })
        } else {
            raw_display.to_string()
        };
        let raw_pub = extract_xml_tag(&xml, "PublisherDisplayName").unwrap_or("");
        let publisher = if raw_pub.is_empty() {
            pkg_family.clone()
        } else if raw_pub.starts_with("ms-resource:") {
            resolve_appx_resource(full_name, raw_pub).unwrap_or_else(|| pkg_family.clone())
        } else {
            raw_pub.to_string()
        };
        let is_builtin = publisher.eq_ignore_ascii_case("Microsoft Corporation")
            || publisher.eq_ignore_ascii_case("Microsoft Windows")
            || full_name.starts_with("Microsoft.Windows")
            || full_name.starts_with("Microsoft.Paint")
            || full_name.starts_with("Microsoft.WindowsNotepad")
            || full_name.starts_with("Microsoft.WindowsTerminal");

        // Map COM class CLSID -> DLL/EXE relative path from `<com:Class Id="..." Path="...">`
        // or enclosing `<com:InProcessServer Path="...">` / `<com:ExeServer Executable="...">`.
        let mut class_paths: HashMap<String, String> = HashMap::new();
        let mut cur_server_path: Option<String> = None;
        let mut scan_pos = 0usize;
        while scan_pos < xml.len() {
            let Some(lt) = xml[scan_pos..].find('<') else {
                break;
            };
            let idx = scan_pos + lt;
            let Some(gt) = xml[idx..].find('>') else {
                break;
            };
            let end = idx + gt + 1;
            let tag = &xml[idx..end];
            if tag.contains("InProcessServer") {
                if tag.starts_with("</") {
                    cur_server_path = None;
                } else if let Some(p) = extract_attr(tag, "Path") {
                    cur_server_path = Some(p.to_string());
                }
            } else if tag.contains("ExeServer") {
                if tag.starts_with("</") {
                    cur_server_path = None;
                } else if let Some(p) = extract_attr(tag, "Executable") {
                    cur_server_path = Some(p.to_string());
                }
            } else if tag.contains("Class ")
                && let Some(id) = extract_attr(tag, "Id")
            {
                let bin = extract_attr(tag, "Path")
                    .map(str::to_string)
                    .or_else(|| cur_server_path.clone());
                if let Some(p) = bin {
                    let norm_id = if id.starts_with('{') {
                        id.to_ascii_uppercase()
                    } else {
                        format!("{{{}}}", id.to_ascii_uppercase())
                    };
                    class_paths.insert(norm_id, p);
                }
            }
            scan_pos = end;
        }

        // Parse `<ItemType Type="...">` blocks inside `FileExplorerContextMenus`
        let Some(menu_start) = xml.find("FileExplorerContextMenus") else {
            continue;
        };
        let menu_slice = &xml[menu_start..];
        let menu_end = menu_slice
            .find("</desktop4:FileExplorerContextMenus>")
            .or_else(|| menu_slice.find("</desktop5:FileExplorerContextMenus>"))
            .or_else(|| menu_slice.find("</FileExplorerContextMenus>"))
            .unwrap_or(menu_slice.len());
        let block = &menu_slice[..menu_end];

        let mut clsid_scenes: HashMap<String, Vec<SceneFilter>> = HashMap::new();
        let mut cur_scene = SceneFilter::File;
        let mut pos = 0usize;
        while pos < block.len() {
            let Some(lt) = block[pos..].find('<') else {
                break;
            };
            let start = pos + lt;
            let Some(gt) = block[start..].find('>') else {
                break;
            };
            let end = start + gt + 1;
            let tag = &block[start..end];
            if tag.contains("ItemType ")
                && let Some(t) = extract_attr(tag, "Type")
            {
                cur_scene = match t.to_ascii_lowercase().as_str() {
                    "directory" => SceneFilter::Dir,
                    "directory\\background" => SceneFilter::Background,
                    "desktopbackground" => SceneFilter::Desktop,
                    "drive" => SceneFilter::Drive,
                    _ => SceneFilter::File,
                };
            }
            if let Some(clsid_raw) = extract_attr(tag, "Clsid") {
                let norm = if clsid_raw.starts_with('{') {
                    clsid_raw.to_ascii_uppercase()
                } else {
                    format!("{{{}}}", clsid_raw.to_ascii_uppercase())
                };
                let entry = clsid_scenes.entry(norm).or_default();
                if !entry.contains(&cur_scene) {
                    entry.push(cur_scene);
                }
            }
            pos = end;
        }

        let logo_rel = extract_attr(&xml, "Square44x44Logo")
            .or_else(|| extract_xml_tag(&xml, "Logo"))
            .unwrap_or("");
        let logo_path = resolve_appx_logo(root_folder, logo_rel);

        for (clsid, scenes) in clsid_scenes {
            let dll_path = class_paths
                .get(&clsid)
                .map(|rel| {
                    PathBuf::from(root_folder)
                        .join(rel)
                        .to_string_lossy()
                        .to_string()
                })
                .unwrap_or_else(|| root_folder.clone());
            out.push(Win11ModernItem {
                clsid,
                title: display_name.clone(),
                publisher: publisher.clone(),
                pkg_family: pkg_family.clone(),
                target_path: dll_path,
                logo_path: logo_path.clone(),
                scenes,
                is_builtin,
            });
        }
    }
    out
}

/// Opens Windows Explorer selecting the file at `raw_path` (extracting the exe
/// if `raw_path` is a command line).
pub fn open_file_location(raw_path: &str) -> Result<(), String> {
    let trimmed = raw_path.trim();
    if trimmed.is_empty() {
        return Err("No target file path".into());
    }
    let clean = if let Some(rest) = trimmed.strip_prefix('"') {
        rest.split('"').next().unwrap_or(trimmed).to_string()
    } else if Path::new(trimmed).exists() {
        trimmed.to_string()
    } else {
        let mut candidate = String::new();
        let mut found = None;
        for tok in trimmed.split_whitespace() {
            if !candidate.is_empty() {
                candidate.push(' ');
            }
            candidate.push_str(tok);
            if Path::new(&candidate).exists() {
                found = Some(candidate.clone());
                break;
            }
        }
        found.unwrap_or_else(|| trimmed.to_string())
    };
    let expanded = expand_env_vars(&clean);
    let p = Path::new(&expanded);
    if !p.exists() {
        return Err("Target file does not exist".into());
    }
    use std::os::windows::process::CommandExt;
    std::process::Command::new("explorer.exe")
        .raw_arg(format!("/select,\"{expanded}\""))
        .spawn()
        .map(|_| ())
        .map_err(|e| e.to_string())
}
