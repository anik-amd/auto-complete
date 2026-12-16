//! Layered, click-through overlay window. Renders either ghost text at the
//! caret (same font as the field, semi-transparent) or a dark rounded pill
//! when text follows the caret or the field font is unknown.

use crate::uia::{CaretRect, FontInfo};
use crate::win;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub enum OverlayContent<'a> {
    Ghost {
        text: &'a str,
        caret: CaretRect,
        font: &'a FontInfo,
    },
    Pill {
        text: &'a str,
        caret: CaretRect,
        hint: Option<&'a str>,
    },
}

unsafe extern "system" fn overlay_wndproc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    DefWindowProcW(hwnd, msg, wparam, lparam)
}

pub struct Overlay {
    hwnd: HWND,
    visible: bool,
}

impl Overlay {
    pub fn create() -> Result<Self, String> {
        unsafe {
            let hinst = win::hinstance();
            let class_w = win::wide("GreywriteOverlay");
            let wc = WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                style: WNDCLASS_STYLES(0),
                lpfnWndProc: Some(overlay_wndproc),
                cbClsExtra: 0,
                cbWndExtra: 0,
                hInstance: hinst,
                hIcon: HICON(std::ptr::null_mut()),
                hCursor: HCURSOR(std::ptr::null_mut()),
                hbrBackground: HBRUSH(std::ptr::null_mut()),
                lpszMenuName: PCWSTR::null(),
                lpszClassName: PCWSTR(class_w.as_ptr()),
                hIconSm: HICON(std::ptr::null_mut()),
            };
            // Ignore failure: class may already be registered.
            RegisterClassExW(&wc);
            let ex_style = WS_EX_LAYERED
                | WS_EX_TRANSPARENT
                | WS_EX_NOACTIVATE
                | WS_EX_TOOLWINDOW
                | WS_EX_TOPMOST;
            let hwnd = CreateWindowExW(
                ex_style,
                PCWSTR(class_w.as_ptr()),
                PCWSTR(win::wide("GreywriteOverlay").as_ptr()),
                WS_POPUP,
                0,
                0,
                1,
                1,
                None,
                None,
                Some(hinst),
                None,
            )
            .map_err(|e| format!("overlay window: {e}"))?;
            let _ = SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE);
            Ok(Self {
                hwnd,
                visible: false,
            })
        }
    }

    pub fn show(&mut self, content: &OverlayContent<'_>) -> bool {
        let ok = match content {
            OverlayContent::Ghost { text, caret, font } => self.render_ghost(text, *caret, font),
            OverlayContent::Pill { text, caret, hint } => self.render_pill(text, *caret, *hint),
        };
        if ok {
            unsafe {
                let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
            }
            self.visible = true;
        }
        ok
    }

    pub fn hide(&mut self) {
        if self.visible {
            unsafe {
                let _ = ShowWindow(self.hwnd, SW_HIDE);
            }
            self.visible = false;
        }
    }

    pub fn is_visible(&self) -> bool {
        self.visible
    }

    pub fn hwnd(&self) -> HWND {
        self.hwnd
    }

    fn render_ghost(&self, text: &str, caret: CaretRect, font_info: &FontInfo) -> bool {
        let height = caret.h.clamp(10, 96);
        let face = if font_info.name.trim().is_empty() {
            "Segoe UI".to_string()
        } else {
            font_info.name.clone()
        };
        let weight = if font_info.weight > 0 {
            font_info.weight
        } else {
            400
        };
        let (color, alpha_scale) = if font_info.has_color {
            (colorref_to_rgb(font_info.color), 0.62f32)
        } else {
            ((128u8, 128u8, 128u8), 0.78f32)
        };
        unsafe {
            let font = make_font(&face, height, weight);
            if font.0.is_null() {
                return false;
            }
            let (tw, th) = match measure_text(font, text) {
                Some(v) => v,
                None => {
                    let _ = DeleteObject(HGDIOBJ(font.0));
                    return false;
                }
            };
            let _ = DeleteObject(HGDIOBJ(font.0));
            let w = (tw + 4 + 6).max(8);
            let h = (th.max(height) + 4).max(8);
            let mask = render_mask(w, h, |hdc| {
                let f = make_font(&face, height, weight);
                let old_f = SelectObject(hdc, HGDIOBJ(f.0));
                SetBkMode(hdc, TRANSPARENT);
                SetTextColor(hdc, COLORREF(0x00FF_FFFF));
                let wtext: Vec<u16> = text.encode_utf16().collect();
                let _ = TextOutW(hdc, 3, (h - th) / 2, &wtext);
                SelectObject(hdc, old_f);
                let _ = DeleteObject(HGDIOBJ(f.0));
            });
            let (sx, sy, sw, sh) = virtual_screen();
            let mut x = caret.x - 3;
            let mut y = caret.y - 2 + (height - h) / 2;
            x = x.clamp(sx, (sx + sw - w).max(sx));
            y = y.clamp(sy, (sy + sh - h).max(sy));
            let pixels = ghost_pixels(&mask, color, alpha_scale);
            update_layered(self.hwnd, x, y, w, h, &pixels)
        }
    }

    fn render_pill(&self, text: &str, caret: CaretRect, hint: Option<&str>) -> bool {
        let full = match hint {
            Some(h) if !h.is_empty() => format!("{text}   {h}"),
            _ => text.to_string(),
        };
        let face = "Segoe UI";
        let font_h = 15i32;
        unsafe {
            let font = make_font(face, font_h, 500);
            if font.0.is_null() {
                return false;
            }
            let (tw, th) = match measure_text(font, &full) {
                Some(v) => v,
                None => {
                    let _ = DeleteObject(HGDIOBJ(font.0));
                    return false;
                }
            };
            let _ = DeleteObject(HGDIOBJ(font.0));
            let pads_x = 10;
            let pads_y = 6;
            let w = (tw + pads_x * 2).max(24);
            let h = (th + pads_y * 2).max(26);
            let radius = 7i32;
            let bg = render_mask(w, h, |hdc| {
                let brush = CreateSolidBrush(COLORREF(0x00FF_FFFF));
                let pen = CreatePen(PS_SOLID, 1, COLORREF(0x00FF_FFFF));
                let old_b = SelectObject(hdc, HGDIOBJ(brush.0));
                let old_p = SelectObject(hdc, HGDIOBJ(pen.0));
                let _ = RoundRect(hdc, 0, 0, w, h, radius * 2, radius * 2);
                SelectObject(hdc, old_b);
                SelectObject(hdc, old_p);
                let _ = DeleteObject(HGDIOBJ(brush.0));
                let _ = DeleteObject(HGDIOBJ(pen.0));
            });
            let fg = render_mask(w, h, |hdc| {
                let f = make_font(face, font_h, 500);
                let old_f = SelectObject(hdc, HGDIOBJ(f.0));
                SetBkMode(hdc, TRANSPARENT);
                SetTextColor(hdc, COLORREF(0x00FF_FFFF));
                let wtext: Vec<u16> = full.encode_utf16().collect();
                let _ = TextOutW(hdc, pads_x, (h - th) / 2, &wtext);
                SelectObject(hdc, old_f);
                let _ = DeleteObject(HGDIOBJ(f.0));
            });

            let (mut x, mut y) = (caret.x, caret.bottom() + 5);
            if let Some((l, t, r, b)) = monitor_work_area(caret.x, caret.bottom()) {
                if y + h > b - 4 {
                    y = caret.y - h - 5;
                }
                if y < t + 4 {
                    y = t + 4;
                }
                if x + w > r - 4 {
                    x = r - 4 - w;
                }
                if x < l + 4 {
                    x = l + 4;
                }
            }
            let pixels = pill_pixels(&bg, &fg, (26, 28, 32), (244, 246, 250));
            update_layered(self.hwnd, x, y, w, h, &pixels)
        }
    }
}

impl Drop for Overlay {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.hwnd);
        }
    }
}

fn colorref_to_rgb(c: u32) -> (u8, u8, u8) {
    (
        (c & 0xFF) as u8,
        ((c >> 8) & 0xFF) as u8,
        ((c >> 16) & 0xFF) as u8,
    )
}

unsafe fn make_font(face: &str, height_px: i32, weight: i32) -> HFONT {
    let face_w = win::wide(face);
    CreateFontW(
        -height_px.abs().clamp(8, 128),
        0,
        0,
        0,
        weight.clamp(100, 900),
        0,
        0,
        0,
        DEFAULT_CHARSET,
        OUT_DEFAULT_PRECIS,
        CLIP_DEFAULT_PRECIS,
        ANTIALIASED_QUALITY,
        (DEFAULT_PITCH.0 | FF_DONTCARE.0) as u32,
        PCWSTR(face_w.as_ptr()),
    )
}

unsafe fn measure_text(font: HFONT, text: &str) -> Option<(i32, i32)> {
    let wtext: Vec<u16> = text.encode_utf16().collect();
    let dc = CreateCompatibleDC(None);
    if dc.0.is_null() {
        return None;
    }
    let old = SelectObject(dc, HGDIOBJ(font.0));
    let mut size = SIZE::default();
    let ok = GetTextExtentPoint32W(dc, &wtext, &mut size).as_bool();
    SelectObject(dc, old);
    let _ = DeleteDC(dc);
    if ok {
        Some((size.cx.max(1), size.cy.max(1)))
    } else {
        None
    }
}

/// Render white-on-black coverage using GDI into a 32bpp DIB and return the
/// per-pixel coverage (0..=255), row-major, top-down.
unsafe fn render_mask<F: FnOnce(HDC)>(w: i32, h: i32, draw: F) -> Vec<u8> {
    let w = w.max(1);
    let h = h.max(1);
    let screen = GetDC(None);
    let mem = CreateCompatibleDC(Some(screen));
    let bmi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w,
            biHeight: -h,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            biSizeImage: 0,
            biXPelsPerMeter: 0,
            biYPelsPerMeter: 0,
            biClrUsed: 0,
            biClrImportant: 0,
        },
        bmiColors: [RGBQUAD::default()],
    };
    let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
    let mut out = vec![0u8; (w * h) as usize];
    if let Ok(bmp) = CreateDIBSection(Some(screen), &bmi, DIB_RGB_COLORS, &mut bits, None, 0) {
        if !bits.is_null() && !mem.0.is_null() {
            let old = SelectObject(mem, HGDIOBJ(bmp.0));
            draw(mem);
            GdiFlush();
            let src = std::slice::from_raw_parts(bits as *const u8, (w * h * 4) as usize);
            for (i, px) in src.chunks_exact(4).enumerate() {
                let cov = px[0].max(px[1]).max(px[2]);
                out[i] = cov;
            }
            SelectObject(mem, old);
        }
        let _ = DeleteObject(HGDIOBJ(bmp.0));
    }
    let _ = DeleteDC(mem);
    ReleaseDC(None, screen);
    out
}

fn ghost_pixels(mask: &[u8], color: (u8, u8, u8), alpha_scale: f32) -> Vec<u8> {
    let mut out = vec![0u8; mask.len() * 4];
    for (i, &cov) in mask.iter().enumerate() {
        if cov == 0 {
            continue;
        }
        let a = ((cov as f32) * alpha_scale).round().clamp(0.0, 255.0) as u32;
        let o = i * 4;
        out[o] = ((color.2 as u32 * a) / 255) as u8;
        out[o + 1] = ((color.1 as u32 * a) / 255) as u8;
        out[o + 2] = ((color.0 as u32 * a) / 255) as u8;
        out[o + 3] = a as u8;
    }
    out
}

fn pill_pixels(bg_mask: &[u8], fg_mask: &[u8], bg: (u8, u8, u8), fg: (u8, u8, u8)) -> Vec<u8> {
    let n = bg_mask.len();
    let mut out = vec![0u8; n * 4];
    for i in 0..n {
        let cb = bg_mask[i] as u32;
        let ct = fg_mask.get(i).copied().unwrap_or(0) as u32;
        let a_bg = (cb * 244) / 255;
        let a_fg = (ct * 255) / 255;
        let out_a = a_fg + (a_bg * (255 - a_fg)) / 255;
        if out_a == 0 {
            continue;
        }
        let ch = |fg_c: u8, bg_c: u8| -> u8 {
            let premul_fg = (fg_c as u32 * a_fg) / 255;
            let premul_bg = (bg_c as u32 * a_bg) / 255;
            let total = premul_fg + (premul_bg * (255 - a_fg)) / 255;
            total.min(255) as u8
        };
        let o = i * 4;
        out[o] = ch(fg.2, bg.2);
        out[o + 1] = ch(fg.1, bg.1);
        out[o + 2] = ch(fg.0, bg.0);
        out[o + 3] = out_a.min(255) as u8;
    }
    out
}

unsafe fn virtual_screen() -> (i32, i32, i32, i32) {
    (
        GetSystemMetrics(SM_XVIRTUALSCREEN),
        GetSystemMetrics(SM_YVIRTUALSCREEN),
        GetSystemMetrics(SM_CXVIRTUALSCREEN).max(1),
        GetSystemMetrics(SM_CYVIRTUALSCREEN).max(1),
    )
}

unsafe fn monitor_work_area(x: i32, y: i32) -> Option<(i32, i32, i32, i32)> {
    let pt = POINT { x, y };
    let mon = MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST);
    if mon.0.is_null() {
        return None;
    }
    let mut mi = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        rcMonitor: RECT::default(),
        rcWork: RECT::default(),
        dwFlags: 0,
    };
    if GetMonitorInfoW(mon, &mut mi).as_bool() {
        let r: RECT = mi.rcWork;
        Some((r.left, r.top, r.right, r.bottom))
    } else {
        None
    }
}

/// Push premultiplied BGRA pixels (top-down) into a layered window.
unsafe fn update_layered(hwnd: HWND, x: i32, y: i32, w: i32, h: i32, pixels: &[u8]) -> bool {
    if w <= 0 || h <= 0 || pixels.len() < (w * h * 4) as usize {
        return false;
    }
    let screen = GetDC(None);
    let mem = CreateCompatibleDC(Some(screen));
    let bmi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w,
            biHeight: -h,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            biSizeImage: 0,
            biXPelsPerMeter: 0,
            biYPelsPerMeter: 0,
            biClrUsed: 0,
            biClrImportant: 0,
        },
        bmiColors: [RGBQUAD::default()],
    };
    let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
    let mut ok = false;
    if let Ok(bmp) = CreateDIBSection(Some(screen), &bmi, DIB_RGB_COLORS, &mut bits, None, 0) {
        if !bits.is_null() {
            let len = (w * h * 4) as usize;
            std::ptr::copy_nonoverlapping(pixels.as_ptr(), bits as *mut u8, len);
            GdiFlush();
            let old = SelectObject(mem, HGDIOBJ(bmp.0));
            let dst = POINT { x, y };
            let size = SIZE { cx: w, cy: h };
            let src = POINT { x: 0, y: 0 };
            let blend = BLENDFUNCTION {
                BlendOp: 0, // AC_SRC_OVER
                BlendFlags: 0,
                SourceConstantAlpha: 255,
                AlphaFormat: 1, // AC_SRC_ALPHA
            };
            let _ = SetWindowPos(
                hwnd,
                Some(HWND_TOPMOST),
                x,
                y,
                w,
                h,
                SWP_NOACTIVATE | SWP_NOREDRAW,
            );
            ok = UpdateLayeredWindow(
                hwnd,
                Some(screen),
                Some(&dst as *const POINT),
                Some(&size as *const SIZE),
                Some(mem),
                Some(&src as *const POINT),
                COLORREF(0),
                Some(&blend as *const BLENDFUNCTION),
                ULW_ALPHA,
            )
            .is_ok();
            SelectObject(mem, old);
        }
        let _ = DeleteObject(HGDIOBJ(bmp.0));
    }
    let _ = DeleteDC(mem);
    ReleaseDC(None, screen);
    ok
}
