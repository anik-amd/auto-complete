//! "Start with Windows" via HKCU\...\Run (no admin rights required).

use crate::win;
use windows::core::PCWSTR;
use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::System::Registry::*;

const RUN_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
const VALUE_NAME: &str = "Greywrite";

pub fn is_enabled() -> bool {
    let sub = win::wide(RUN_KEY);
    let value = win::wide(VALUE_NAME);
    let rc = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            PCWSTR(sub.as_ptr()),
            PCWSTR(value.as_ptr()),
            RRF_RT_REG_SZ,
            None,
            None,
            None,
        )
    };
    rc == ERROR_SUCCESS
}

pub fn set_enabled(enabled: bool, exe: &str) -> Result<(), String> {
    let sub = win::wide(RUN_KEY);
    let value = win::wide(VALUE_NAME);
    unsafe {
        if enabled {
            let mut hkey = HKEY::default();
            let rc = RegCreateKeyExW(
                HKEY_CURRENT_USER,
                PCWSTR(sub.as_ptr()),
                None,
                PCWSTR::null(),
                REG_OPTION_NON_VOLATILE,
                KEY_SET_VALUE,
                None,
                &mut hkey,
                None,
            );
            if rc != ERROR_SUCCESS {
                return Err(format!("RegCreateKeyExW failed ({})", rc.0));
            }
            let data = win::wide(&format!("\"{exe}\""));
            let bytes = std::slice::from_raw_parts(data.as_ptr() as *const u8, data.len() * 2);
            let rc = RegSetValueExW(hkey, PCWSTR(value.as_ptr()), None, REG_SZ, Some(bytes));
            let _ = RegCloseKey(hkey);
            if rc != ERROR_SUCCESS {
                return Err(format!("RegSetValueExW failed ({})", rc.0));
            }
        } else {
            let mut hkey = HKEY::default();
            let rc = RegOpenKeyExW(
                HKEY_CURRENT_USER,
                PCWSTR(sub.as_ptr()),
                None,
                KEY_SET_VALUE,
                &mut hkey,
            );
            if rc == ERROR_SUCCESS {
                let _ = RegDeleteValueW(hkey, PCWSTR(value.as_ptr()));
                let _ = RegCloseKey(hkey);
            }
        }
    }
    Ok(())
}
