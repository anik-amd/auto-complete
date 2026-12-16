//! Single-instance guard. A second launch asks the running instance to open
//! its Settings window.

use crate::events::WM_APP_SHOW_SETTINGS;
use crate::win;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{
    CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HANDLE, LPARAM, WPARAM,
};
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::WindowsAndMessaging::{FindWindowW, PostMessageW};

const MUTEX_NAME: &str = "Local\\GreywriteSingleInstance";
pub const HIDDEN_WINDOW_CLASS: &str = "GreywriteHiddenWnd";

pub struct SingleInstance {
    handle: HANDLE,
}

impl Drop for SingleInstance {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.handle);
        }
    }
}

/// Returns `Ok(Some(guard))` for the first instance, `Ok(None)` if another
/// instance already owns the mutex.
pub fn acquire() -> Result<Option<SingleInstance>, String> {
    unsafe {
        let name = win::wide(MUTEX_NAME);
        match CreateMutexW(None, false, PCWSTR(name.as_ptr())) {
            Ok(handle) => {
                if GetLastError() == ERROR_ALREADY_EXISTS {
                    let _ = CloseHandle(handle);
                    Ok(None)
                } else {
                    Ok(Some(SingleInstance { handle }))
                }
            }
            Err(e) => Err(format!("CreateMutexW failed: {e}")),
        }
    }
}

/// Ask the already-running instance to show Settings.
pub fn signal_existing() {
    unsafe {
        let class = win::wide(HIDDEN_WINDOW_CLASS);
        if let Ok(hwnd) = FindWindowW(PCWSTR(class.as_ptr()), PCWSTR::null()) {
            if !hwnd.0.is_null() {
                let _ = PostMessageW(
                    Some(hwnd),
                    WM_APP_SHOW_SETTINGS,
                    WPARAM(0),
                    LPARAM(0),
                );
            }
        }
    }
}
