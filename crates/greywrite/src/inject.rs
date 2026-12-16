//! Synthetic input via SendInput. No global keyboard hook is installed.

use windows::Win32::UI::Input::KeyboardAndMouse::*;

fn send(inputs: &[INPUT]) {
    if inputs.is_empty() {
        return;
    }
    unsafe {
        let _ = SendInput(inputs, std::mem::size_of::<INPUT>() as i32);
    }
}

fn vk_input(vk: VIRTUAL_KEY, up: bool) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                wScan: 0,
                dwFlags: if up {
                    KEYEVENTF_KEYUP
                } else {
                    KEYBD_EVENT_FLAGS(0)
                },
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}

fn unicode_input(unit: u16, up: bool) -> INPUT {
    let mut flags = KEYEVENTF_UNICODE;
    if up {
        flags |= KEYEVENTF_KEYUP;
    }
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(0),
                wScan: unit,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}

/// Type arbitrary Unicode text as KEYEVENTF_UNICODE keystrokes.
pub fn send_unicode(text: &str) {
    let mut inputs = Vec::with_capacity(text.len() * 2);
    for unit in text.encode_utf16() {
        inputs.push(unicode_input(unit, false));
        inputs.push(unicode_input(unit, true));
    }
    send(&inputs);
}

pub fn send_backspaces(count: usize) {
    let mut inputs = Vec::with_capacity(count * 2);
    for _ in 0..count {
        inputs.push(vk_input(VK_BACK, false));
        inputs.push(vk_input(VK_BACK, true));
    }
    send(&inputs);
}

/// Press a key with optional modifiers help down simultaneously.
pub fn tap_key(vk: VIRTUAL_KEY, ctrl: bool, shift: bool, alt: bool) {
    let mut inputs = Vec::new();
    if ctrl {
        inputs.push(vk_input(VK_CONTROL, false));
    }
    if shift {
        inputs.push(vk_input(VK_SHIFT, false));
    }
    if alt {
        inputs.push(vk_input(VK_MENU, false));
    }
    inputs.push(vk_input(vk, false));
    inputs.push(vk_input(vk, true));
    if alt {
        inputs.push(vk_input(VK_MENU, true));
    }
    if shift {
        inputs.push(vk_input(VK_SHIFT, true));
    }
    if ctrl {
        inputs.push(vk_input(VK_CONTROL, true));
    }
    send(&inputs);
}

/// Replay a hotkey press that belonged to the application (stale suggestion).
pub fn forward_hotkey(hotkey_id: i32) {
    match hotkey_id {
        crate::hotkeys::HOTKEY_TAB => tap_key(VK_TAB, false, false, false),
        crate::hotkeys::HOTKEY_SHIFT_TAB => tap_key(VK_TAB, false, true, false),
        crate::hotkeys::HOTKEY_CTRL_RIGHT => tap_key(VK_RIGHT, true, false, false),
        crate::hotkeys::HOTKEY_RIGHT => tap_key(VK_RIGHT, false, false, false),
        crate::hotkeys::HOTKEY_SHIFT_RIGHT => tap_key(VK_RIGHT, false, true, false),
        crate::hotkeys::HOTKEY_ESC => tap_key(VK_ESCAPE, false, false, false),
        _ => {}
    }
}

/// Replace `teh ` with `the `: delete the typed word (and the trailing space
/// that triggered the pill), then type the correction followed by a space.
pub fn apply_typo_fix(backspaces: usize, replacement: &str) {
    send_backspaces(backspaces);
    send_unicode(replacement);
    send_unicode(" ");
}
