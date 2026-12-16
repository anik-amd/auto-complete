//! Dynamic global hotkeys. Accept keys are registered only while a suggestion
//! is visible; the manual trigger stays registered while the app is running.

use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    RegisterHotKey, UnregisterHotKey, HOT_KEY_MODIFIERS, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT,
    VIRTUAL_KEY, VK_ESCAPE, VK_RIGHT, VK_SPACE, VK_TAB,
};

pub const HOTKEY_TAB: i32 = 1;
pub const HOTKEY_SHIFT_TAB: i32 = 2;
pub const HOTKEY_CTRL_RIGHT: i32 = 3;
pub const HOTKEY_ESC: i32 = 4;
pub const HOTKEY_MANUAL: i32 = 5;

#[derive(Default)]
pub struct Hotkeys {
    pub accept_registered: bool,
    pub manual_registered: bool,
}

fn register(hwnd: HWND, id: i32, mods: HOT_KEY_MODIFIERS, vk: VIRTUAL_KEY) -> bool {
    unsafe { RegisterHotKey(Some(hwnd), id, mods, vk.0 as u32).is_ok() }
}

fn unregister(hwnd: HWND, id: i32) {
    unsafe {
        let _ = UnregisterHotKey(Some(hwnd), id);
    }
}

impl Hotkeys {
    pub fn register_manual(&mut self, hwnd: HWND) -> bool {
        if self.manual_registered {
            return true;
        }
        self.manual_registered = register(
            hwnd,
            HOTKEY_MANUAL,
            MOD_CONTROL | MOD_SHIFT | MOD_NOREPEAT,
            VK_SPACE,
        );
        self.manual_registered
    }

    /// Try to grab Tab / Shift+Tab / Ctrl+Right / Esc. Tab is the primary
    /// accept key, so only report success when at least Tab was registered.
    pub fn register_accept(&mut self, hwnd: HWND) -> bool {
        if self.accept_registered {
            return true;
        }
        let tab = register(hwnd, HOTKEY_TAB, MOD_NOREPEAT, VK_TAB);
        let _ = register(hwnd, HOTKEY_SHIFT_TAB, MOD_SHIFT | MOD_NOREPEAT, VK_TAB);
        let _ = register(
            hwnd,
            HOTKEY_CTRL_RIGHT,
            MOD_CONTROL | MOD_NOREPEAT,
            VK_RIGHT,
        );
        let _ = register(hwnd, HOTKEY_ESC, MOD_NOREPEAT, VK_ESCAPE);
        self.accept_registered = tab;
        tab
    }

    pub fn unregister_accept(&mut self, hwnd: HWND) {
        for id in [HOTKEY_TAB, HOTKEY_SHIFT_TAB, HOTKEY_CTRL_RIGHT, HOTKEY_ESC] {
            unregister(hwnd, id);
        }
        self.accept_registered = false;
    }

    pub fn unregister_all(&mut self, hwnd: HWND) {
        self.unregister_accept(hwnd);
        if self.manual_registered {
            unregister(hwnd, HOTKEY_MANUAL);
            self.manual_registered = false;
        }
    }
}
