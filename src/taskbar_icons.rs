use std::ptr::null_mut;

use crate::win32::*;

const EXPLORER_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Explorer";
const ENABLE_AUTO_TRAY: &str = "EnableAutoTray";
const NOTIFY_ICON_SETTINGS_KEY: &str = "Control Panel\\NotifyIconSettings";
const IS_PROMOTED: &str = "IsPromoted";

/// Ensures all system tray / taskbar notification icons are shown (not hidden in the overflow chevron).
/// Handles both Windows 10 (`EnableAutoTray = 0`) and Windows 11 (`NotifyIconSettings\*\IsPromoted = 1`).
/// Returns the number of newly promoted icons.
pub fn enforce_always_show_all() -> usize {
    set_dword_if_needed(EXPLORER_KEY, ENABLE_AUTO_TRAY, 0);
    promote_all_win11_notify_icons()
}

/// Restores Windows' default auto-hide behavior when the user disables the option.
pub fn disable_always_show_all() {
    set_dword_if_needed(EXPLORER_KEY, ENABLE_AUTO_TRAY, 1);
}

fn read_dword(hkey: HKEY, value_name: &str) -> Option<DWORD> {
    unsafe {
        let wname = to_wide(value_name);
        let mut reg_type: DWORD = 0;
        let mut val: DWORD = 0;
        let mut size: DWORD = std::mem::size_of::<DWORD>() as DWORD;
        let status = RegQueryValueExW(
            hkey,
            wname.as_ptr(),
            null_mut(),
            &mut reg_type,
            &mut val as *mut DWORD as *mut BYTE,
            &mut size,
        );
        if status == 0 && reg_type == REG_DWORD && size == 4 {
            Some(val)
        } else {
            None
        }
    }
}

fn set_dword_if_needed(subkey: &str, value_name: &str, target: DWORD) -> bool {
    unsafe {
        let wsub = to_wide(subkey);
        let mut hkey: HKEY = null_mut();
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            wsub.as_ptr(),
            0,
            KEY_READ | KEY_WRITE,
            &mut hkey,
        ) != 0
        {
            return false;
        }

        let changed = if read_dword(hkey, value_name) != Some(target) {
            let wname = to_wide(value_name);
            RegSetValueExW(
                hkey,
                wname.as_ptr(),
                0,
                REG_DWORD,
                &target as *const DWORD as *const BYTE,
                std::mem::size_of::<DWORD>() as DWORD,
            ) == 0
        } else {
            false
        };

        RegCloseKey(hkey);
        changed
    }
}

fn promote_all_win11_notify_icons() -> usize {
    let mut promoted = 0usize;
    unsafe {
        let wroot = to_wide(NOTIFY_ICON_SETTINGS_KEY);
        let mut root_key: HKEY = null_mut();
        if RegOpenKeyExW(HKEY_CURRENT_USER, wroot.as_ptr(), 0, KEY_READ, &mut root_key) != 0 {
            return 0;
        }

        let mut index: DWORD = 0;
        let mut name_buf = [0u16; 256];
        loop {
            let mut name_len: DWORD = name_buf.len() as DWORD;
            let status = RegEnumKeyExW(
                root_key,
                index,
                name_buf.as_mut_ptr(),
                &mut name_len,
                null_mut(),
                null_mut(),
                null_mut(),
                null_mut(),
            );
            if status == ERROR_NO_MORE_ITEMS {
                break;
            }
            index += 1;
            if status != 0 || name_len == 0 {
                continue;
            }

            let sub_name = String::from_utf16_lossy(&name_buf[..name_len as usize]);
            let full_path = format!("{}\\{}", NOTIFY_ICON_SETTINGS_KEY, sub_name);
            if set_dword_if_needed(&full_path, IS_PROMOTED, 1) {
                promoted += 1;
            }
        }

        RegCloseKey(root_key);
    }
    promoted
}
