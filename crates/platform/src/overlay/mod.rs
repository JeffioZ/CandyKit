//! Shared Win32 `UpdateLayeredWindow` transparent click-through overlay host
//! primitives (used by Lock-Key HUD, Keystroke HUD, Find My Mouse, and future
//! overlay tools such as color picker / screen ruler).

pub mod text;

use windows::Win32::Foundation::{COLORREF, HWND, POINT, RECT, SIZE};
use windows::Win32::Graphics::Gdi::{
    AC_SRC_ALPHA, AC_SRC_OVER, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION, CreateCompatibleDC,
    CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject, HBITMAP, HDC, HGDIOBJ, SelectObject,
};
use windows::Win32::UI::WindowsAndMessaging::{
    SPI_GETCLIENTAREAANIMATION, SystemParametersInfoW, ULW_ALPHA, UPDATELAYEREDWINDOWINFO,
    UpdateLayeredWindow, UpdateLayeredWindowIndirect,
};

/// Returns true when Windows client-area animations are enabled.
pub fn client_area_animations() -> bool {
    let mut enabled: i32 = 1;
    unsafe {
        let _ = SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            Some(&mut enabled as *mut i32 as *mut core::ffi::c_void),
            windows::Win32::UI::WindowsAndMessaging::SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        );
    }
    enabled != 0
}

/// Lightweight RAII compatible DC for GDI+ font measurement/rasterization
/// before the final surface dimensions are known.
pub struct MeasureDc(HDC);

impl MeasureDc {
    pub fn new() -> Option<Self> {
        let dc = unsafe { CreateCompatibleDC(None) };
        if dc.is_invalid() {
            None
        } else {
            Some(Self(dc))
        }
    }

    pub fn dc(&self) -> HDC {
        self.dc_raw()
    }

    #[inline]
    fn dc_raw(&self) -> HDC {
        self.0
    }
}

impl Drop for MeasureDc {
    fn drop(&mut self) {
        unsafe {
            let _ = DeleteDC(self.0);
        }
    }
}

/// Top-down 32-bit premultiplied BGRA surface backed by a Win32 DIB section,
/// ready to present to a layered HWND via `UpdateLayeredWindow`.
pub struct LayeredSurface {
    dc: HDC,
    bitmap: HBITMAP,
    old_obj: HGDIOBJ,
    bits: *mut u32,
    width: i32,
    height: i32,
}

unsafe impl Send for LayeredSurface {}

impl LayeredSurface {
    pub fn new(width: i32, height: i32) -> Option<Self> {
        if width <= 0 || height <= 0 {
            return None;
        }
        unsafe {
            let dc = CreateCompatibleDC(None);
            if dc.is_invalid() {
                return None;
            }
            let info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: width,
                    biHeight: -height, // top-down DIB
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: DIB_RGB_COLORS.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut raw_bits: *mut core::ffi::c_void = std::ptr::null_mut();
            let Ok(bitmap) =
                CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut raw_bits, None, 0)
            else {
                let _ = DeleteDC(dc);
                return None;
            };
            if bitmap.is_invalid() || raw_bits.is_null() {
                if !bitmap.is_invalid() {
                    let _ = DeleteObject(HGDIOBJ(bitmap.0));
                }
                let _ = DeleteDC(dc);
                return None;
            }
            let old_obj = SelectObject(dc, HGDIOBJ(bitmap.0));
            Some(Self {
                dc,
                bitmap,
                old_obj,
                bits: raw_bits as *mut u32,
                width,
                height,
            })
        }
    }

    pub fn dc(&self) -> HDC {
        self.dc
    }

    pub fn width(&self) -> i32 {
        self.width
    }

    pub fn height(&self) -> i32 {
        self.height
    }

    pub fn pixels_mut(&mut self) -> &mut [u32] {
        let len = (self.width as usize) * (self.height as usize);
        unsafe { std::slice::from_raw_parts_mut(self.bits, len) }
    }

    pub fn bytes(&self) -> &[u8] {
        let len = (self.width as usize) * (self.height as usize) * 4;
        unsafe { std::slice::from_raw_parts(self.bits as *const u8, len) }
    }

    pub fn bytes_mut(&mut self) -> &mut [u8] {
        let len = (self.width as usize) * (self.height as usize) * 4;
        unsafe { std::slice::from_raw_parts_mut(self.bits as *mut u8, len) }
    }

    /// Presents this surface onto `hwnd` at screen position `(x, y)` with `alpha` (0..=255).
    pub fn present(&self, hwnd: HWND, x: i32, y: i32, alpha: u8) -> bool {
        let dst = POINT { x, y };
        let src = POINT { x: 0, y: 0 };
        let size = SIZE {
            cx: self.width,
            cy: self.height,
        };
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: alpha,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        unsafe {
            UpdateLayeredWindow(
                hwnd,
                None,
                Some(&dst),
                Some(&size),
                Some(self.dc),
                Some(&src),
                COLORREF(0),
                Some(&blend),
                ULW_ALPHA,
            )
            .is_ok()
        }
    }

    /// Presents this surface onto `hwnd` with an optional client-coordinate `dirty`
    /// rectangle (`[left, right) x [top, bottom)`) via `UpdateLayeredWindowIndirect`.
    ///
    /// Pass `dirty = None` on the first present after creating/resizing the surface
    /// so DWM initializes the full redirection surface; subsequent frames can pass
    /// only the changed region while still updating `SourceConstantAlpha` hardware-side.
    pub fn present_dirty(
        &self,
        hwnd: HWND,
        x: i32,
        y: i32,
        alpha: u8,
        dirty: Option<RECT>,
    ) -> bool {
        let dst = POINT { x, y };
        let src = POINT { x: 0, y: 0 };
        let size = SIZE {
            cx: self.width,
            cy: self.height,
        };
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: alpha,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        let clamped_dirty = dirty.and_then(|r| {
            let left = r.left.clamp(0, self.width);
            let top = r.top.clamp(0, self.height);
            let right = r.right.clamp(0, self.width);
            let bottom = r.bottom.clamp(0, self.height);
            (left < right && top < bottom).then_some(RECT {
                left,
                top,
                right,
                bottom,
            })
        });
        let info = UPDATELAYEREDWINDOWINFO {
            cbSize: std::mem::size_of::<UPDATELAYEREDWINDOWINFO>() as u32,
            hdcDst: HDC::default(),
            pptDst: &dst,
            psize: &size,
            hdcSrc: self.dc,
            pptSrc: &src,
            crKey: COLORREF(0),
            pblend: &blend,
            dwFlags: ULW_ALPHA,
            prcDirty: clamped_dirty
                .as_ref()
                .map_or(std::ptr::null(), |r| r as *const RECT),
        };
        unsafe { UpdateLayeredWindowIndirect(hwnd, &info).as_bool() }
    }
}

impl Drop for LayeredSurface {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.old_obj);
            let _ = DeleteObject(HGDIOBJ(self.bitmap.0));
            let _ = DeleteDC(self.dc);
        }
    }
}
