//! UI Automation reader thread. Owns the `IUIAutomation2` instance in an MTA
//! apartment, applies short COM timeouts, and reads the focused text field.

use crate::win;
use serde::Serialize;
use std::sync::mpsc::{Receiver, Sender};
use std::thread;
use windows::core::Interface;
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, SAFEARRAY,
};
use windows::Win32::System::Ole::{
    SafeArrayAccessData, SafeArrayDestroy, SafeArrayGetLBound, SafeArrayGetUBound,
    SafeArrayUnaccessData,
};
use windows::Win32::System::Variant::{VARIANT, VT_BOOL, VT_BSTR, VT_I2, VT_I4, VT_R4, VT_R8};
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, PostMessageW};

#[derive(Debug, Clone, Copy, Default, Serialize, PartialEq, Eq)]
pub struct CaretRect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl CaretRect {
    pub fn right(&self) -> i32 {
        self.x + self.w
    }
    pub fn bottom(&self) -> i32 {
        self.y + self.h
    }
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct FontInfo {
    pub name: String,
    pub size_pt: f32,
    pub weight: i32,
    /// COLORREF (0x00BBGGRR).
    pub color: u32,
    pub has_color: bool,
    pub has_font: bool,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Context {
    pub hwnd: isize,
    pub pid: u32,
    pub app_name: String,
    pub window_title: String,
    pub class_name: String,
    pub control_type: i32,
    pub before: String,
    pub after: String,
    pub is_password: bool,
    pub has_text_pattern: bool,
    pub caret: Option<CaretRect>,
    pub field_rect: Option<CaretRect>,
    pub font: FontInfo,
}

impl Context {
    /// Caret rectangle with pragmatic fallbacks for providers that do not
    /// report caret geometry.
    pub fn effective_caret(&self) -> Option<CaretRect> {
        if let Some(c) = self.caret {
            if c.h > 0 {
                return Some(c);
            }
        }
        let f = self.field_rect?;
        let h = if self.font.has_font {
            (self.font.size_pt * 96.0 / 72.0).round().clamp(12.0, 48.0) as i32
        } else {
            18
        };
        Some(CaretRect {
            x: f.x + 8,
            y: f.y + 6,
            w: 2,
            h,
        })
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Limits {
    pub context_chars: usize,
    pub after_chars: usize,
}

pub enum ReadCmd {
    Async {
        id: u64,
        hwnd: isize,
        msg: u32,
        limits: Limits,
    },
    Sync {
        reply: Sender<Result<Context, String>>,
        limits: Limits,
    },
}

/// Spawn the reader thread. Returns immediately; commands are queued on `rx`.
pub fn spawn_reader(rx: Receiver<ReadCmd>) {
    let _ = thread::Builder::new()
        .name("greywrite-uia".to_string())
        .spawn(move || {
            // UIA is COM: initialize this reader thread as a multi-threaded apartment.
            let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
            let automation: Result<IUIAutomation2, _> =
                unsafe { CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER) };
            let automation = match automation {
                Ok(a) => {
                    unsafe {
                        let _ = a.SetConnectionTimeout(450);
                        let _ = a.SetTransactionTimeout(900);
                    }
                    a
                }
                Err(e) => {
                    eprintln!("greywrite: failed to create UIAutomation: {e}");
                    // Drain commands so senders do not block forever.
                    while let Ok(cmd) = rx.recv() {
                        if let ReadCmd::Sync { reply, .. } = cmd {
                            let _ = reply.send(Err("UIAutomation unavailable".to_string()));
                        }
                    }
                    return;
                }
            };

            while let Ok(first) = rx.recv() {
                // Coalesce queued requests: the newest one wins.
                let mut cmd = first;
                while let Ok(next) = rx.try_recv() {
                    if let ReadCmd::Sync { reply, .. } = cmd {
                        let _ = reply.send(Err("superseded".to_string()));
                    }
                    cmd = next;
                }
                match cmd {
                    ReadCmd::Async {
                        id,
                        hwnd,
                        msg,
                        limits,
                    } => {
                        let result = read_context(&automation, limits);
                        let ptr = Box::into_raw(Box::new(result));
                        let h = win::hwnd_from_isize(hwnd);
                        if unsafe {
                            PostMessageW(Some(h), msg, WPARAM(id as usize), LPARAM(ptr as isize))
                        }
                        .is_err()
                        {
                            // Window gone: reclaim the box.
                            unsafe {
                                drop(Box::from_raw(ptr));
                            }
                        }
                    }
                    ReadCmd::Sync { reply, limits } => {
                        let result = read_context(&automation, limits);
                        let _ = reply.send(result);
                    }
                }
            }
        });
}

fn read_context(automation: &IUIAutomation2, limits: Limits) -> Result<Context, String> {
    unsafe {
        let fg = GetForegroundWindow();
        let mut ctx = Context {
            hwnd: win::isize_from_hwnd(fg),
            window_title: win::window_text(fg),
            ..Default::default()
        };
        let focused = automation
            .GetFocusedElement()
            .map_err(|e| format!("focused element: {e}"))?;
        ctx.pid = focused.CurrentProcessId().map(|p| p as u32).unwrap_or(0);
        ctx.app_name = win::process_exe_name(ctx.pid);
        ctx.control_type = focused.CurrentControlType().map(|t| t.0).unwrap_or(0);
        ctx.class_name = focused
            .CurrentClassName()
            .map(|b| b.to_string())
            .unwrap_or_default();
        ctx.is_password = focused
            .CurrentIsPassword()
            .map(|b| b.as_bool())
            .unwrap_or(false);
        if let Ok(r) = focused.CurrentBoundingRectangle() {
            ctx.field_rect = Some(CaretRect {
                x: r.left,
                y: r.top,
                w: r.right - r.left,
                h: r.bottom - r.top,
            });
        }
        if ctx.is_password {
            return Ok(ctx);
        }

        let pattern: IUIAutomationTextPattern = match focused.GetCurrentPatternAs(UIA_TextPatternId)
        {
            Ok(p) => p,
            Err(_) => return Ok(ctx),
        };
        let caret = match get_caret(&pattern) {
            Some(c) => c,
            None => {
                ctx.has_text_pattern = false;
                return Ok(ctx);
            }
        };
        ctx.has_text_pattern = true;
        let before = read_before(&caret, limits.context_chars).unwrap_or_default();
        let after = read_after(&caret, limits.after_chars).unwrap_or_default();
        // Providers occasionally ignore the range unit; enforce the caps here.
        let before_chars: Vec<char> = before.chars().collect();
        let skip = before_chars.len().saturating_sub(limits.context_chars);
        ctx.before = before_chars[skip..].iter().collect();
        ctx.after = after.chars().take(limits.after_chars).collect();
        ctx.caret = caret_rect(&caret);
        ctx.font = read_font(&caret);
        if !ctx.font.has_font {
            // Some providers only expose attributes on a non-degenerate range.
            if let Ok(r) = caret.Clone() {
                let _ = r.MoveEndpointByUnit(TextPatternRangeEndpoint_End, TextUnit_Character, 1);
                let expanded = read_font(&r);
                if expanded.has_font {
                    ctx.font.name = expanded.name;
                    ctx.font.size_pt = expanded.size_pt;
                    ctx.font.weight = expanded.weight;
                    ctx.font.has_font = true;
                }
                if !ctx.font.has_color && expanded.has_color {
                    ctx.font.color = expanded.color;
                    ctx.font.has_color = true;
                }
            }
        }
        Ok(ctx)
    }
}

unsafe fn get_caret(pattern: &IUIAutomationTextPattern) -> Option<IUIAutomationTextRange> {
    if let Ok(p2) = pattern.cast::<IUIAutomationTextPattern2>() {
        let mut active = windows::Win32::Foundation::BOOL(0);
        if let Ok(range) = p2.GetCaretRange(&mut active) {
            return Some(range);
        }
    }
    let selection = pattern.GetSelection().ok()?;
    if selection.Length().ok()? > 0 {
        selection.GetElement(0).ok()
    } else {
        None
    }
}

unsafe fn read_before(caret: &IUIAutomationTextRange, max_chars: usize) -> Option<String> {
    let range = caret.Clone().ok()?;
    range
        .MoveEndpointByRange(
            TextPatternRangeEndpoint_Start,
            caret,
            TextPatternRangeEndpoint_End,
        )
        .ok()?;
    let _ = range.MoveEndpointByUnit(
        TextPatternRangeEndpoint_Start,
        TextUnit_Character,
        -(max_chars as i32),
    );
    let text = range.GetText(-1).ok()?;
    Some(text.to_string())
}

unsafe fn read_after(caret: &IUIAutomationTextRange, max_chars: usize) -> Option<String> {
    let range = caret.Clone().ok()?;
    range
        .MoveEndpointByRange(
            TextPatternRangeEndpoint_Start,
            caret,
            TextPatternRangeEndpoint_End,
        )
        .ok()?;
    let _ = range.MoveEndpointByUnit(
        TextPatternRangeEndpoint_End,
        TextUnit_Character,
        max_chars as i32,
    );
    let text = range.GetText(-1).ok()?;
    Some(text.to_string())
}

fn plausible_rect(r: &(f64, f64, f64, f64)) -> bool {
    let (l, t, w, h) = *r;
    l.is_finite()
        && t.is_finite()
        && w.is_finite()
        && h.is_finite()
        && h >= 4.0
        && h <= 200.0
        && w >= 0.0
        && w <= 400.0
        && l.abs() < 100_000.0
        && t.abs() < 100_000.0
}

unsafe fn caret_rect(caret: &IUIAutomationTextRange) -> Option<CaretRect> {
    // 1. Rect of the next character: its left/top edge is the caret position.
    if let Ok(r) = caret.Clone() {
        if r.MoveEndpointByRange(
            TextPatternRangeEndpoint_Start,
            caret,
            TextPatternRangeEndpoint_End,
        )
        .is_ok()
        {
            if let Ok(moved) =
                r.MoveEndpointByUnit(TextPatternRangeEndpoint_End, TextUnit_Character, 1)
            {
                if moved > 0 {
                    if let Some(rects) = bounding_rects(&r) {
                        if let Some(rect) = rects.into_iter().find(plausible_rect) {
                            return Some(CaretRect {
                                x: rect.0.round() as i32,
                                y: rect.1.round() as i32,
                                w: 2,
                                h: rect.3.round().max(8.0) as i32,
                            });
                        }
                    }
                }
            }
        }
    }
    // 2. Directly ask the (possibly degenerate) caret range.
    if let Some(rects) = bounding_rects(caret) {
        if let Some(rect) = rects.into_iter().find(plausible_rect) {
            return Some(CaretRect {
                x: rect.0.round() as i32,
                y: rect.1.round() as i32,
                w: 2,
                h: rect.3.round().max(8.0) as i32,
            });
        }
    }
    // 3. Rect of the previous character: caret sits at its right edge.
    if let Ok(r) = caret.Clone() {
        if r.MoveEndpointByRange(
            TextPatternRangeEndpoint_End,
            caret,
            TextPatternRangeEndpoint_Start,
        )
        .is_ok()
        {
            if let Ok(moved) =
                r.MoveEndpointByUnit(TextPatternRangeEndpoint_Start, TextUnit_Character, -1)
            {
                if moved < 0 {
                    if let Some(rects) = bounding_rects(&r) {
                        if let Some(rect) = rects.into_iter().rev().find(plausible_rect) {
                            return Some(CaretRect {
                                x: (rect.0 + rect.2).round() as i32,
                                y: rect.1.round() as i32,
                                w: 2,
                                h: rect.3.round().max(8.0) as i32,
                            });
                        }
                    }
                }
            }
        }
    }
    None
}

/// Read `[left, top, width, height, ...]` doubles from a SAFEARRAY and always
/// destroy it afterwards.
unsafe fn bounding_rects(range: &IUIAutomationTextRange) -> Option<Vec<(f64, f64, f64, f64)>> {
    let raw = range.GetBoundingRectangles().ok()?;
    if raw.is_null() {
        return None;
    }
    let sa: *const SAFEARRAY = raw;
    let result = (|| -> Option<Vec<(f64, f64, f64, f64)>> {
        let lb = SafeArrayGetLBound(sa, 1).ok()?;
        let ub = SafeArrayGetUBound(sa, 1).ok()?;
        let count = (ub - lb + 1).max(0) as usize;
        let mut data: *mut core::ffi::c_void = std::ptr::null_mut();
        SafeArrayAccessData(sa, &mut data).ok()?;
        let mut rects = Vec::new();
        if !data.is_null() && count > 0 {
            let slice = std::slice::from_raw_parts(data as *const f64, count);
            for chunk in slice.chunks_exact(4) {
                rects.push((chunk[0], chunk[1], chunk[2], chunk[3]));
            }
        }
        let _ = SafeArrayUnaccessData(sa);
        Some(rects)
    })();
    let _ = SafeArrayDestroy(sa);
    result
}

unsafe fn read_font(range: &IUIAutomationTextRange) -> FontInfo {
    let mut info = FontInfo::default();
    if let Ok(v) = range.GetAttributeValue(UIA_FontNameAttributeId) {
        if let Some(s) = var_string(&v) {
            if !s.trim().is_empty() {
                info.name = s.trim().to_string();
                info.has_font = true;
            }
        }
    }
    if let Ok(v) = range.GetAttributeValue(UIA_FontSizeAttributeId) {
        if let Some(pt) = var_f64(&v) {
            if (4.0..=200.0).contains(&pt) {
                info.size_pt = pt as f32;
                info.has_font = true;
            }
        }
    }
    if let Ok(v) = range.GetAttributeValue(UIA_FontWeightAttributeId) {
        if let Some(w) = var_f64(&v) {
            if w > 0.0 {
                info.weight = w as i32;
            }
        }
    }
    if let Ok(v) = range.GetAttributeValue(UIA_ForegroundColorAttributeId) {
        if let Some(c) = var_f64(&v) {
            info.color = (c as u32) & 0x00FF_FFFF;
            info.has_color = true;
        }
    }
    info
}

unsafe fn variant_parts(v: &VARIANT) -> (u16, &windows::Win32::System::Variant::VARIANT_0_0) {
    let inner: &windows::Win32::System::Variant::VARIANT_0_0 = &v.Anonymous.Anonymous;
    (inner.vt.0, inner)
}

unsafe fn var_string(v: &VARIANT) -> Option<String> {
    let (vt, inner) = variant_parts(v);
    if vt == VT_BSTR.0 {
        Some(inner.Anonymous.bstrVal.to_string())
    } else {
        None
    }
}

unsafe fn var_f64(v: &VARIANT) -> Option<f64> {
    let (vt, inner) = variant_parts(v);
    if vt == VT_R8.0 {
        Some(inner.Anonymous.dblVal)
    } else if vt == VT_R4.0 {
        Some(inner.Anonymous.fltVal as f64)
    } else if vt == VT_I4.0 {
        Some(inner.Anonymous.lVal as f64)
    } else if vt == VT_I2.0 {
        Some(inner.Anonymous.iVal as f64)
    } else if vt == VT_BOOL.0 {
        Some(if inner.Anonymous.boolVal.0 != 0 {
            1.0
        } else {
            0.0
        })
    } else {
        None
    }
}
