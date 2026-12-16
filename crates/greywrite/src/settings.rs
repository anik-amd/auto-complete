//! Native Win32 settings window, built programmatically (no .rc resources).

use crate::app::App;
use crate::win;
use greywrite_core::OpenAiClient;
use std::cell::RefCell;
use std::rc::Rc;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::SetFocus;
use windows::Win32::UI::WindowsAndMessaging::*;

const CLASS: &str = "GreywriteSettings";
const BASE_W: i32 = 540;
const BASE_H: i32 = 330;

const IDC_BASE_URL: i32 = 101;
const IDC_API_KEY: i32 = 102;
const IDC_MODEL: i32 = 103;
const IDC_DEBOUNCE: i32 = 104;
const IDC_MAX_WORDS: i32 = 105;
const IDC_ENABLED: i32 = 106;
const IDC_TYPOS: i32 = 107;
const IDC_STYLE: i32 = 108;
const IDC_AUTOSTART: i32 = 109;
const IDC_FETCH: i32 = 110;
const IDC_TEST: i32 = 111;
const IDC_SAVE: i32 = 112;
const IDC_CANCEL: i32 = 113;
const IDC_STATS: i32 = 114;
const IDC_STATUS: i32 = 115;

struct Controls {
    base_url: HWND,
    api_key: HWND,
    model: HWND,
    debounce: HWND,
    max_words: HWND,
    chk_enabled: HWND,
    chk_typos: HWND,
    chk_style: HWND,
    chk_autostart: HWND,
    btn_fetch: HWND,
    btn_test: HWND,
    btn_save: HWND,
    btn_cancel: HWND,
    lbl_stats: HWND,
    lbl_status: HWND,
}

struct SettingsUi {
    app: Rc<RefCell<App>>,
    hwnd: HWND,
    font: HFONT,
    controls: Controls,
}

fn px(v: i32, scale: f32) -> i32 {
    (v as f32 * scale).round() as i32
}

fn scale_factor() -> f32 {
    unsafe {
        let dc = GetDC(None);
        let dpi = GetDeviceCaps(Some(dc), LOGPIXELSX).max(96);
        ReleaseDC(None, dc);
        dpi as f32 / 96.0
    }
}

fn set_text(hwnd: HWND, text: &str) {
    let w = win::wide(text);
    unsafe {
        let _ = SetWindowTextW(hwnd, PCWSTR(w.as_ptr()));
    }
}

fn get_text(hwnd: HWND) -> String {
    unsafe {
        let len = GetWindowTextLengthW(hwnd).max(0) as usize;
        let mut buf = vec![0u16; len + 2];
        let n = GetWindowTextW(hwnd, &mut buf);
        if n <= 0 {
            String::new()
        } else {
            String::from_utf16_lossy(&buf[..(n as usize).min(buf.len())])
        }
    }
}

fn is_checked(hwnd: HWND) -> bool {
    unsafe { SendMessageW(hwnd, BM_GETCHECK, None, None).0 == 1 }
}

fn set_checked(hwnd: HWND, checked: bool) {
    unsafe {
        let _ = SendMessageW(
            hwnd,
            BM_SETCHECK,
            Some(WPARAM(if checked { 1 } else { 0 })),
            None,
        );
    }
}

fn make_font(scale: f32) -> HFONT {
    unsafe {
        let face = win::wide("Segoe UI");
        CreateFontW(
            -(px(12, scale)),
            0,
            0,
            0,
            400,
            0,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_DEFAULT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            DEFAULT_QUALITY,
            0,
            PCWSTR(face.as_ptr()),
        )
    }
}

unsafe fn child(
    parent: HWND,
    class: &str,
    id: i32,
    text: &str,
    style: u32,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    font: HFONT,
) -> HWND {
    let class_w = win::wide(class);
    let text_w = win::wide(text);
    let hwnd = CreateWindowExW(
        WINDOW_EX_STYLE(0),
        PCWSTR(class_w.as_ptr()),
        PCWSTR(text_w.as_ptr()),
        WINDOW_STYLE(style | WS_CHILD.0 | WS_VISIBLE.0),
        x,
        y,
        w,
        h,
        Some(parent),
        Some(HMENU(id as isize as *mut core::ffi::c_void)),
        Some(win::hinstance()),
        None,
    )
    .unwrap_or_default();
    if !hwnd.0.is_null() {
        let _ = SendMessageW(
            hwnd,
            WM_SETFONT,
            Some(WPARAM(font.0 as usize)),
            Some(LPARAM(1)),
        );
    }
    hwnd
}

fn register_class() {
    unsafe {
        let class_w = win::wide(CLASS);
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: WNDCLASS_STYLES(0),
            lpfnWndProc: Some(settings_wndproc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: win::hinstance(),
            hIcon: HICON(std::ptr::null_mut()),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            hbrBackground: CreateSolidBrush(COLORREF(0x00F0F0F0)),
            lpszMenuName: PCWSTR::null(),
            lpszClassName: PCWSTR(class_w.as_ptr()),
            hIconSm: HICON(std::ptr::null_mut()),
        };
        RegisterClassExW(&wc);
    }
}

/// Open (or focus) the settings window for the running app.
pub fn open(app: &Rc<RefCell<App>>) {
    let existing = app.borrow().settings_hwnd;
    if let Some(h) = existing {
        unsafe {
            if IsWindow(Some(h)).as_bool() {
                let _ = ShowWindow(h, SW_RESTORE);
                let _ = SetForegroundWindow(h);
                return;
            }
        }
    }
    register_class();
    let scale = scale_factor();
    let cfg = app.borrow().config.clone();
    let stats_text = app.borrow().stats.summary();

    unsafe {
        // Outer window size from desired client size.
        let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX;
        let mut rc = windows::Win32::Foundation::RECT {
            left: 0,
            top: 0,
            right: px(BASE_W, scale),
            bottom: px(BASE_H, scale),
        };
        let _ = AdjustWindowRectEx(&mut rc, style, false, WINDOW_EX_STYLE(0));
        let title = win::wide("Greywrite Settings");
        let class_w = win::wide(CLASS);
        let Ok(hwnd) = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            PCWSTR(class_w.as_ptr()),
            PCWSTR(title.as_ptr()),
            style,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            rc.right - rc.left,
            rc.bottom - rc.top,
            None,
            None,
            Some(win::hinstance()),
            None,
        ) else {
            return;
        };

        let font = make_font(scale);
        let p = |v: i32| px(v, scale);
        let lw = p(80);
        let edit_x = p(128);
        let edit_w = p(BASE_W - 14) - edit_x;
        let edit_h = p(24);

        let add_label = |id: i32, text: &str, x: i32, y: i32, w: i32, h: i32| {
            child(
                hwnd,
                "STATIC",
                id,
                text,
                0,
                p(x),
                p(y),
                p(w),
                p(h),
                font,
            )
        };
        let _ = add_label(0, "API base URL", 14, 17, 112, 20);
        let base_url = child(
            hwnd,
            "EDIT",
            IDC_BASE_URL,
            "",
            WS_BORDER.0 | WS_TABSTOP.0 | ES_AUTOHSCROLL as u32,
            edit_x,
            p(13),
            edit_w,
            edit_h,
            font,
        );
        let _ = add_label(0, "API key (optional)", 14, 51, 112, 20);
        let api_key = child(
            hwnd,
            "EDIT",
            IDC_API_KEY,
            "",
            WS_BORDER.0 | WS_TABSTOP.0 | ES_AUTOHSCROLL as u32 | ES_PASSWORD as u32,
            edit_x,
            p(47),
            edit_w,
            edit_h,
            font,
        );
        let _ = add_label(0, "Model", 14, 85, 112, 20);
        let model = child(
            hwnd,
            "COMBOBOX",
            IDC_MODEL,
            "",
            WS_TABSTOP.0 | WS_VSCROLL.0 | CBS_DROPDOWN as u32 | CBS_AUTOHSCROLL as u32,
            edit_x,
            p(81),
            p(260),
            p(240),
            font,
        );
        let btn_fetch = child(
            hwnd,
            "BUTTON",
            IDC_FETCH,
            "Fetch models",
            WS_TABSTOP.0 | BS_PUSHBUTTON as u32,
            edit_x,
            p(112),
            p(108),
            p(26),
            font,
        );
        let btn_test = child(
            hwnd,
            "BUTTON",
            IDC_TEST,
            "Test connection",
            WS_TABSTOP.0 | BS_PUSHBUTTON as u32,
            edit_x + p(116),
            p(112),
            p(118),
            p(26),
            font,
        );

        let _ = add_label(0, "Timing", 14, 153, 112, 20);
        let debounce = child(
            hwnd,
            "EDIT",
            IDC_DEBOUNCE,
            "",
            WS_BORDER.0 | WS_TABSTOP.0 | ES_AUTOHSCROLL as u32 | ES_NUMBER as u32,
            edit_x,
            p(149),
            p(64),
            edit_h,
            font,
        );
        let _ = add_label(
            0,
            "ms pause before suggesting",
            edit_x + p(72),
            153,
            180,
            20,
        );

        let _ = add_label(0, "Length", 14, 185, 112, 20);
        let max_words = child(
            hwnd,
            "EDIT",
            IDC_MAX_WORDS,
            "",
            WS_BORDER.0 | WS_TABSTOP.0 | ES_AUTOHSCROLL as u32 | ES_NUMBER as u32,
            edit_x,
            p(181),
            p(64),
            edit_h,
            font,
        );
        let _ = add_label(0, "max words per suggestion", edit_x + p(72), 185, 180, 20);

        let chk_enabled = child(
            hwnd,
            "BUTTON",
            IDC_ENABLED,
            "Enabled",
            WS_TABSTOP.0 | BS_AUTOCHECKBOX as u32,
            edit_x,
            p(215),
            p(120),
            p(22),
            font,
        );
        let chk_typos = child(
            hwnd,
            "BUTTON",
            IDC_TYPOS,
            "Fix typos",
            WS_TABSTOP.0 | BS_AUTOCHECKBOX as u32,
            edit_x + p(126),
            p(215),
            p(120),
            p(22),
            font,
        );
        let chk_style = child(
            hwnd,
            "BUTTON",
            IDC_STYLE,
            "Learn my style",
            WS_TABSTOP.0 | BS_AUTOCHECKBOX as u32,
            edit_x + p(252),
            p(215),
            p(140),
            p(22),
            font,
        );
        let chk_autostart = child(
            hwnd,
            "BUTTON",
            IDC_AUTOSTART,
            "Start with Windows",
            WS_TABSTOP.0 | BS_AUTOCHECKBOX as u32,
            edit_x,
            p(241),
            p(180),
            p(22),
            font,
        );

        let _ = add_label(
            0,
            "→ or Tab accepts · Shift+→ changes · Ctrl+→ / Shift+Tab one word · Esc dismisses",
            14,
            272,
            BASE_W - 28,
            18,
        );
        let lbl_stats = child(
            hwnd,
            "STATIC",
            IDC_STATS,
            "",
            0,
            p(14),
            p(292),
            p(BASE_W - 28),
            p(18),
            font,
        );
        let lbl_status = child(
            hwnd,
            "STATIC",
            IDC_STATUS,
            "",
            0,
            p(14),
            p(306),
            p(250),
            p(20),
            font,
        );

        let btn_cancel = child(
            hwnd,
            "BUTTON",
            IDC_CANCEL,
            "Cancel",
            WS_TABSTOP.0 | BS_PUSHBUTTON as u32,
            p(BASE_W - 14 - 180),
            p(300),
            p(86),
            p(26),
            font,
        );
        let btn_save = child(
            hwnd,
            "BUTTON",
            IDC_SAVE,
            "Save",
            WS_TABSTOP.0 | BS_DEFPUSHBUTTON as u32,
            p(BASE_W - 14 - 88),
            p(300),
            p(88),
            p(26),
            font,
        );

        let ui = Box::new(SettingsUi {
            app: Rc::clone(app),
            hwnd,
            font,
            controls: Controls {
                base_url,
                api_key,
                model,
                debounce,
                max_words,
                chk_enabled,
                chk_typos,
                chk_style,
                chk_autostart,
                btn_fetch,
                btn_test,
                btn_save,
                btn_cancel,
                lbl_stats,
                lbl_status,
            },
        });
        let ptr = Box::into_raw(ui);
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, ptr as isize);

        // Populate from the current config.
        let c = &(*ptr).controls;
        set_text(c.base_url, &cfg.base_url);
        set_text(c.api_key, &cfg.api_key);
        set_text(c.model, &cfg.model);
        set_text(c.debounce, &cfg.debounce_ms.to_string());
        set_text(c.max_words, &cfg.max_words.to_string());
        set_checked(c.chk_enabled, cfg.enabled);
        set_checked(c.chk_typos, cfg.fix_typos);
        set_checked(c.chk_style, cfg.learn_style);
        set_checked(c.chk_autostart, cfg.autostart);
        set_text(c.lbl_stats, &format!("Stats — {stats_text}"));
        set_text(c.lbl_status, "Ready.");

        app.borrow_mut().settings_hwnd = Some(hwnd);
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
        let _ = SetFocus(Some(model));
    }
}

fn populate_models(combo: HWND, models: &[String], current: &str) {
    unsafe {
        let _ = SendMessageW(combo, CB_RESETCONTENT, None, None);
        for m in models {
            let w = win::wide(m);
            let _ = SendMessageW(combo, CB_ADDSTRING, None, Some(LPARAM(w.as_ptr() as isize)));
        }
        let _ = SendMessageW(combo, CB_SETCURSEL, Some(WPARAM(usize::MAX)), None);
        set_text(combo, current);
    }
}

fn current_client(ui: &SettingsUi) -> OpenAiClient {
    let c = &ui.controls;
    OpenAiClient::new(
        &get_text(c.base_url),
        &get_text(c.api_key),
        &get_text(c.model),
        5000,
    )
}

fn truncate_status(s: &str) -> String {
    let compact: String = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if compact.chars().count() > 120 {
        let mut out: String = compact.chars().take(119).collect();
        out.push('…');
        out
    } else {
        compact
    }
}

unsafe fn on_command(ui: &SettingsUi, wparam: WPARAM) {
    let id = (wparam.0 & 0xFFFF) as i32;
    let code = ((wparam.0 >> 16) & 0xFFFF) as u32;
    if code != 0 {
        // Only button clicks (BN_CLICKED == 0) matter.
        return;
    }
    let c = &ui.controls;
    match id {
        IDC_FETCH => {
            let client = current_client(ui);
            match client.list_models() {
                Ok(models) if !models.is_empty() => {
                    let current = get_text(c.model);
                    let keep = if current.trim().is_empty() {
                        models.first().cloned().unwrap_or_default()
                    } else {
                        current
                    };
                    populate_models(c.model, &models, &keep);
                    let preview: Vec<&str> = models.iter().take(6).map(|s| s.as_str()).collect();
                    let more = if models.len() > 6 {
                        format!(", +{} more", models.len() - 6)
                    } else {
                        String::new()
                    };
                    set_text(
                        c.lbl_status,
                        &truncate_status(&format!(
                            "Found {} models: {}{}",
                            models.len(),
                            preview.join(", "),
                            more
                        )),
                    );
                }
                Ok(_) => set_text(
                    c.lbl_status,
                    "Connected, but the server returned no models.",
                ),
                Err(e) => set_text(
                    c.lbl_status,
                    &truncate_status(&format!("Fetch failed: {e}")),
                ),
            }
        }
        IDC_TEST => {
            let client = current_client(ui);
            match client.list_models() {
                Ok(models) => {
                    let model = get_text(c.model);
                    let listed = models.iter().any(|m| m == &model);
                    let suffix = if models.is_empty() {
                        "no models listed"
                    } else if listed {
                        "model is available"
                    } else {
                        "model not listed (may still work)"
                    };
                    set_text(
                        c.lbl_status,
                        &truncate_status(&format!("Connection OK — {suffix}.")),
                    );
                }
                Err(e) => set_text(c.lbl_status, &truncate_status(&format!("Test failed: {e}"))),
            }
        }
        IDC_SAVE => {
            let mut cfg = ui.app.borrow().config.clone();
            let old_debounce = cfg.debounce_ms;
            let old_max = cfg.max_words;
            cfg.base_url = get_text(c.base_url);
            cfg.api_key = get_text(c.api_key);
            cfg.model = get_text(c.model);
            cfg.debounce_ms = get_text(c.debounce)
                .trim()
                .parse::<u64>()
                .unwrap_or(old_debounce);
            cfg.max_words = get_text(c.max_words)
                .trim()
                .parse::<u32>()
                .unwrap_or(old_max);
            cfg.enabled = is_checked(c.chk_enabled);
            cfg.fix_typos = is_checked(c.chk_typos);
            cfg.learn_style = is_checked(c.chk_style);
            cfg.autostart = is_checked(c.chk_autostart);
            let result = ui.app.borrow_mut().apply_config(cfg);
            match result {
                Ok(()) => {
                    let _ = DestroyWindow(ui.hwnd);
                }
                Err(e) => set_text(c.lbl_status, &truncate_status(&format!("Save failed: {e}"))),
            }
        }
        IDC_CANCEL => {
            let _ = DestroyWindow(ui.hwnd);
        }
        _ => {}
    }
}

unsafe extern "system" fn settings_wndproc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut SettingsUi;
    if ptr.is_null() {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    let ui = &*ptr;
    match msg {
        WM_COMMAND => {
            on_command(ui, wparam);
            LRESULT(0)
        }
        WM_CLOSE => {
            let _ = DestroyWindow(hwnd);
            LRESULT(0)
        }
        WM_DESTROY => {
            ui.app.borrow_mut().settings_closed();
            LRESULT(0)
        }
        WM_NCDESTROY => {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            let boxed = Box::from_raw(ptr);
            let _ = DeleteObject(HGDIOBJ(boxed.font.0));
            drop(boxed);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}
