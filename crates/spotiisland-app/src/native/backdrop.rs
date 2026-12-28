#![cfg_attr(not(windows), allow(dead_code))]
//! Desktop pixel color sampler around the Dynamic Island for Frosted Adaptive Glass tinting.

use crate::native::process_watcher::ScreenRectPx;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RgbColor {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl Default for RgbColor {
    fn default() -> Self {
        Self { r: 18, g: 20, b: 28 }
    }
}

pub struct BackdropColorSampler {
    current_smoothed: RgbColor,
}

impl Default for BackdropColorSampler {
    fn default() -> Self {
        Self::new()
    }
}

impl BackdropColorSampler {
    pub fn new() -> Self {
        Self {
            current_smoothed: RgbColor::default(),
        }
    }

    #[allow(dead_code)]
    pub fn current_color(&self) -> RgbColor {
        self.current_smoothed
    }

    /// Samples 6 perimeter pixels immediately outside `island_rect_px` and smoothly lerps
    /// `current_smoothed` toward their average RGB value.
    pub fn sample_around_rect(&mut self, island_rect_px: ScreenRectPx) -> RgbColor {
        if island_rect_px.width() <= 0 || island_rect_px.height() <= 0 {
            return self.current_smoothed;
        }

        #[cfg(windows)]
        {
            if let Some(target) = win_impl::sample_perimeter_average(island_rect_px) {
                self.current_smoothed = RgbColor {
                    r: lerp_u8(self.current_smoothed.r, target.r, 0.16),
                    g: lerp_u8(self.current_smoothed.g, target.g, 0.16),
                    b: lerp_u8(self.current_smoothed.b, target.b, 0.16),
                };
            }
        }

        #[cfg(not(windows))]
        {
            let _ = island_rect_px;
        }

        self.current_smoothed
    }
}

#[cfg(windows)]
fn lerp_u8(from: u8, to: u8, t: f64) -> u8 {
    let val = (from as f64) + ((to as f64 - from as f64) * t);
    val.round().clamp(0.0, 255.0) as u8
}

#[cfg(windows)]
mod win_impl {
    use std::ffi::c_void;
    use std::mem::size_of;

    use windows::Win32::Foundation::{HANDLE, HWND};
    use windows::Win32::Graphics::Gdi::{
        BitBlt, CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GetDC, ReleaseDC,
        SelectObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HGDIOBJ, SRCCOPY,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        GetSystemMetrics, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN,
        SM_YVIRTUALSCREEN,
    };

    use super::RgbColor;
    use crate::native::process_watcher::ScreenRectPx;

    pub fn sample_perimeter_average(rect: ScreenRectPx) -> Option<RgbColor> {
        unsafe {
            let v_left = GetSystemMetrics(SM_XVIRTUALSCREEN);
            let v_top = GetSystemMetrics(SM_YVIRTUALSCREEN);
            let v_width = GetSystemMetrics(SM_CXVIRTUALSCREEN).max(1);
            let v_height = GetSystemMetrics(SM_CYVIRTUALSCREEN).max(1);
            let v_right = v_left + v_width;
            let v_bottom = v_top + v_height;

            let w = rect.width() as f64;
            let h = rect.height() as f64;
            let left = rect.left as f64;
            let top = rect.top as f64;
            let right = rect.right as f64;
            let bottom = rect.bottom as f64;

            let points = [
                ((left - 8.0).round() as i32, (top + h * 0.5).round() as i32),
                ((right + 8.0).round() as i32, (top + h * 0.5).round() as i32),
                ((left + w * 0.25).round() as i32, (bottom + 8.0).round() as i32),
                ((left + w * 0.50).round() as i32, (bottom + 8.0).round() as i32),
                ((left + w * 0.75).round() as i32, (bottom + 8.0).round() as i32),
                ((left + w * 0.50).round() as i32, (top - 6.0).round() as i32),
            ];

            let screen_dc = GetDC(HWND::default());
            if screen_dc.is_invalid() {
                return None;
            }

            let mem_dc = CreateCompatibleDC(screen_dc);
            if mem_dc.is_invalid() {
                let _ = ReleaseDC(HWND::default(), screen_dc);
                return None;
            }

            let bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: 1,
                    biHeight: -1,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    biSizeImage: 0,
                    biXPelsPerMeter: 0,
                    biYPelsPerMeter: 0,
                    biClrUsed: 0,
                    biClrImportant: 0,
                },
                bmiColors: [Default::default(); 1],
            };

            let mut bits_ptr: *mut c_void = std::ptr::null_mut();
            let dib = match CreateDIBSection(
                mem_dc,
                &bmi,
                DIB_RGB_COLORS,
                &mut bits_ptr,
                HANDLE::default(),
                0,
            ) {
                Ok(h) if !h.is_invalid() && !bits_ptr.is_null() => h,
                _ => {
                    let _ = DeleteDC(mem_dc);
                    let _ = ReleaseDC(HWND::default(), screen_dc);
                    return None;
                }
            };

            let prev_obj = SelectObject(mem_dc, HGDIOBJ(dib.0));

            let mut sum_r: u64 = 0;
            let mut sum_g: u64 = 0;
            let mut sum_b: u64 = 0;
            let mut count: u64 = 0;

            for (x, y) in points {
                let px = x.clamp(v_left, v_right - 1);
                let py = y.clamp(v_top, v_bottom - 1);
                if BitBlt(mem_dc, 0, 0, 1, 1, screen_dc, px, py, SRCCOPY).is_ok() {
                    let bgra = std::ptr::read_unaligned(bits_ptr as *const u32);
                    sum_b += (bgra & 0xFF) as u64;
                    sum_g += ((bgra >> 8) & 0xFF) as u64;
                    sum_r += ((bgra >> 16) & 0xFF) as u64;
                    count += 1;
                }
            }

            if !prev_obj.is_invalid() {
                let _ = SelectObject(mem_dc, prev_obj);
            }
            let _ = DeleteObject(HGDIOBJ(dib.0));
            let _ = DeleteDC(mem_dc);
            let _ = ReleaseDC(HWND::default(), screen_dc);

            if count > 0 {
                Some(RgbColor {
                    r: (sum_r / count) as u8,
                    g: (sum_g / count) as u8,
                    b: (sum_b / count) as u8,
                })
            } else {
                None
            }
        }
    }
}
