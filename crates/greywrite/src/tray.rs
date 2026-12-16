//! Tray icon and popup menu. The icon is drawn at runtime so the binary ships
//! without an embedded .ico resource.

use crate::events::WM_APP_TRAY;
use crate::win;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{BOOL, HWND, POINT};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY,
    NOTIFYICONDATAW,
};
use windows::Win32::UI::WindowsAndMessaging::*;

pub const TRAY_ID: u32 = 1;
pub const ID_SETTINGS: u32 = 1001;
pub const ID_PAUSE: u32 = 1002;
pub const ID_AUTOSTART: u32 = 1003;
pub const ID_EXIT: u32 = 1004;

/// Build a 32x32 / 16x16 icon: dark rounded square with a light caret and
/// three text lines. Pixels are generated analytically (no font needed).
pub fn create_icon(size: i32) -> HICON {
    unsafe {
        let pixels = icon_pixels(size);
        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: size,
                biHeight: -size,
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
        let Ok(color_bmp) = CreateDIBSection(None, &bmi, DIB_RGB_COLORS, &mut bits, None, 0) else {
            return HICON(std::ptr::null_mut());
        };
        if bits.is_null() {
            let _ = DeleteObject(HGDIOBJ(color_bmp.0));
            return HICON(std::ptr::null_mut());
        }
        std::ptr::copy_nonoverlapping(pixels.as_ptr(), bits as *mut u8, (size * size * 4) as usize);
        GdiFlush();
        let mask_bmp = CreateBitmap(size, size, 1, 1, None);
        let info = ICONINFO {
            fIcon: BOOL(1),
            xHotspot: 0,
            yHotspot: 0,
            hbmMask: mask_bmp,
            hbmColor: color_bmp,
        };
        let icon = CreateIconIndirect(&info).unwrap_or(HICON(std::ptr::null_mut()));
        let _ = DeleteObject(HGDIOBJ(mask_bmp.0));
        let _ = DeleteObject(HGDIOBJ(color_bmp.0));
        icon
    }
}

fn icon_pixels(size: i32) -> Vec<u8> {
    let s = size as f32;
    let mut out = vec![0u8; (size * size * 4) as usize];
    let bg = (30u8, 33u8, 40u8);
    let caret = (245u8, 247u8, 250u8);
    let accent = (99u8, 199u8, 255u8);
    let dim = (176u8, 184u8, 196u8);

    for py in 0..size {
        for px in 0..size {
            // Sample in a 32-unit design space.
            let ux = (px as f32 + 0.5) / s * 32.0;
            let uy = (py as f32 + 0.5) / s * 32.0;
            let a_bg = rounded_rect_coverage(ux, uy, 1.0, 1.0, 31.0, 31.0, 7.0);
            if a_bg <= 0.0 {
                continue;
            }
            let mut rgb = (bg.0 as f32, bg.1 as f32, bg.2 as f32);
            // Caret bar.
            let c = rect_coverage(ux, uy, 10.0, 8.0, 14.0, 24.0);
            if c > 0.0 {
                rgb = mix(rgb, caret, c);
            }
            // Text lines.
            let l1 = rect_coverage(ux, uy, 17.0, 9.5, 25.0, 12.5);
            if l1 > 0.0 {
                rgb = mix(rgb, accent, l1);
            }
            let l2 = rect_coverage(ux, uy, 17.0, 14.75, 22.5, 17.25);
            if l2 > 0.0 {
                rgb = mix(rgb, dim, l2);
            }
            let l3 = rect_coverage(ux, uy, 17.0, 20.0, 25.0, 22.5);
            if l3 > 0.0 {
                rgb = mix(rgb, dim, l3);
            }
            let alpha = (a_bg * 255.0).round().clamp(0.0, 255.0);
            let o = ((py * size + px) * 4) as usize;
            out[o] = (rgb.2 * a_bg).round().clamp(0.0, 255.0) as u8;
            out[o + 1] = (rgb.1 * a_bg).round().clamp(0.0, 255.0) as u8;
            out[o + 2] = (rgb.0 * a_bg).round().clamp(0.0, 255.0) as u8;
            out[o + 3] = alpha as u8;
        }
    }
    out
}

fn mix(base: (f32, f32, f32), top: (u8, u8, u8), cov: f32) -> (f32, f32, f32) {
    let c = cov.clamp(0.0, 1.0);
    (
        base.0 * (1.0 - c) + top.0 as f32 * c,
        base.1 * (1.0 - c) + top.1 as f32 * c,
        base.2 * (1.0 - c) + top.2 as f32 * c,
    )
}

fn rect_coverage(x: f32, y: f32, x0: f32, y0: f32, x1: f32, y1: f32) -> f32 {
    let dx = (x - (x0 + x1) * 0.5).abs() - (x1 - x0) * 0.5;
    let dy = (y - (y0 + y1) * 0.5).abs() - (y1 - y0) * 0.5;
    let d = dx.max(dy) + 0.5;
    (0.5 - d).clamp(0.0, 1.0)
}

/// Signed-distance coverage for a rounded rectangle.
fn rounded_rect_coverage(x: f32, y: f32, x0: f32, y0: f32, x1: f32, y1: f32, r: f32) -> f32 {
    let cx = (x0 + x1) * 0.5;
    let cy = (y0 + y1) * 0.5;
    let hx = (x1 - x0) * 0.5 - r;
    let hy = (y1 - y0) * 0.5 - r;
    let qx = (x - cx).abs() - hx;
    let qy = (y - cy).abs() - hy;
    let outside = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt();
    let inside = qx.max(qy).min(0.0);
    let dist = outside + inside - r;
    (0.5 - dist).clamp(0.0, 1.0)
}

fn fill_nid(hwnd: HWND, icon: HICON, tooltip: &str) -> NOTIFYICONDATAW {
    let mut nid = NOTIFYICONDATAW {
        cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: TRAY_ID,
        uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
        uCallbackMessage: WM_APP_TRAY,
        hIcon: icon,
        ..Default::default()
    };
    let tip: Vec<u16> = tooltip.encode_utf16().take(127).collect();
    nid.szTip[..tip.len()].copy_from_slice(&tip);
    nid
}

pub fn add(hwnd: HWND, icon: HICON, tooltip: &str) -> bool {
    let nid = fill_nid(hwnd, icon, tooltip);
    unsafe { Shell_NotifyIconW(NIM_ADD, &nid).as_bool() }
}

pub fn update_tooltip(hwnd: HWND, icon: HICON, tooltip: &str) {
    let nid = fill_nid(hwnd, icon, tooltip);
    unsafe {
        let _ = Shell_NotifyIconW(NIM_MODIFY, &nid);
    }
}

pub fn remove(hwnd: HWND) {
    let mut nid = NOTIFYICONDATAW {
        cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: TRAY_ID,
        ..Default::default()
    };
    nid.uFlags = NOTIFY_ICON_DATA_FLAGS(0);
    unsafe {
        let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
    }
}

/// Show the tray menu at the cursor and return the chosen command id.
pub fn show_menu(hwnd: HWND, paused: bool, autostart: bool) -> u32 {
    unsafe {
        let Ok(menu) = CreatePopupMenu() else {
            return 0;
        };
        let settings: Vec<u16> = "Settings…".encode_utf16().collect();
        let pause: Vec<u16> = if paused {
            "Resume".encode_utf16().collect()
        } else {
            "Pause".encode_utf16().collect()
        };
        let startup: Vec<u16> = "Start with Windows".encode_utf16().collect();
        let exit: Vec<u16> = "Exit".encode_utf16().collect();

        let _ = AppendMenuW(
            menu,
            MF_STRING,
            ID_SETTINGS as usize,
            PCWSTR(settings.as_ptr()),
        );
        let _ = AppendMenuW(menu, MF_STRING, ID_PAUSE as usize, PCWSTR(pause.as_ptr()));
        let startup_flags = if autostart {
            MF_STRING | MF_CHECKED
        } else {
            MF_STRING
        };
        let _ = AppendMenuW(
            menu,
            startup_flags,
            ID_AUTOSTART as usize,
            PCWSTR(startup.as_ptr()),
        );
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        let _ = AppendMenuW(menu, MF_STRING, ID_EXIT as usize, PCWSTR(exit.as_ptr()));

        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        let _ = SetForegroundWindow(hwnd);
        let cmd = TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_NONOTIFY,
            pt.x,
            pt.y,
            None,
            hwnd,
            None,
        );
        let _ = PostMessageW(Some(hwnd), WM_NULL, None, None);
        let _ = DestroyMenu(menu);
        cmd.0 as u32
    }
}
