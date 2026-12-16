//! Out-of-context WinEvent hooks. They never carry typed text; they only post
//! a lightweight "activity happened" message to the hidden app window.

use crate::win;
use std::cell::Cell;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::Accessibility::{
    SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK, WINEVENT_OUTOFCONTEXT, WINEVENT_SKIPOWNPROCESS,
};
use windows::Win32::UI::WindowsAndMessaging::{
    PostMessageW, EVENT_OBJECT_TEXTSELECTIONCHANGED, EVENT_OBJECT_VALUECHANGE,
    EVENT_SYSTEM_FOREGROUND, OBJID_CLIENT,
};

pub const WM_APP_ACTIVITY: u32 = 0x8000 + 1;
pub const WM_APP_CTX: u32 = 0x8000 + 2;
pub const WM_APP_API: u32 = 0x8000 + 3;
pub const WM_APP_TRAY: u32 = 0x8000 + 4;
pub const WM_APP_FOREGROUND: u32 = 0x8000 + 5;
pub const WM_APP_SHOW_SETTINGS: u32 = 0x8000 + 6;
pub const WM_APP_TIMER_TEST: u32 = 0x8000 + 7;

thread_local! {
    static HOOK_TARGET: Cell<isize> = const { Cell::new(0) };
}

unsafe extern "system" fn win_event_proc(
    _hook: HWINEVENTHOOK,
    event: u32,
    _hwnd: HWND,
    id_object: i32,
    _id_child: i32,
    _thread: u32,
    _time: u32,
) {
    let target = HOOK_TARGET.with(|t| t.get());
    if target == 0 {
        return;
    }
    let hwnd = win::hwnd_from_isize(target);
    let (msg, allow_object) = if event == EVENT_SYSTEM_FOREGROUND {
        (WM_APP_FOREGROUND, true)
    } else if event == EVENT_OBJECT_VALUECHANGE || event == EVENT_OBJECT_TEXTSELECTIONCHANGED {
        (
            WM_APP_ACTIVITY,
            id_object == OBJID_CLIENT.0 || id_object == 0,
        )
    } else {
        return;
    };
    if allow_object {
        let _ = unsafe { PostMessageW(Some(hwnd), msg, WPARAM(0), LPARAM(0)) };
    }
}

pub struct EventHooks {
    hooks: Vec<HWINEVENTHOOK>,
}

impl EventHooks {
    pub fn install(target: HWND) -> Self {
        HOOK_TARGET.with(|t| t.set(win::isize_from_hwnd(target)));
        let flags = WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS;
        let mut hooks = Vec::new();
        unsafe {
            let h = SetWinEventHook(
                EVENT_SYSTEM_FOREGROUND,
                EVENT_SYSTEM_FOREGROUND,
                None,
                Some(win_event_proc),
                0,
                0,
                flags,
            );
            if !h.0.is_null() {
                hooks.push(h);
            }
            for ev in [EVENT_OBJECT_VALUECHANGE, EVENT_OBJECT_TEXTSELECTIONCHANGED] {
                let h = SetWinEventHook(ev, ev, None, Some(win_event_proc), 0, 0, flags);
                if !h.0.is_null() {
                    hooks.push(h);
                }
            }
        }
        Self { hooks }
    }
}

impl Drop for EventHooks {
    fn drop(&mut self) {
        for h in self.hooks.drain(..) {
            unsafe {
                let _ = UnhookWinEvent(h);
            }
        }
        HOOK_TARGET.with(|t| t.set(0));
    }
}
