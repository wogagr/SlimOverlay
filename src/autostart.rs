use std::os::windows::process::CommandExt;
use std::process::Command;
use std::ptr::null_mut;

use crate::win32::*;

const RUN_SUBKEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
const VALUE_NAME: &str = "SlimOverlay2";
const TASK_NAME: &str = "SlimOverlay2";
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

pub fn is_enabled() -> bool {
    has_registry_run() || has_scheduled_task()
}

pub fn set_enabled(enable: bool) {
    if enable {
        let Ok(exe) = std::env::current_exe() else {
            return;
        };
        let Some(exe_str) = exe.to_str() else {
            return;
        };

        // Clean any existing entries first so we never launch duplicate instances
        let _ = remove_registry_run();
        let _ = remove_scheduled_task();

        // If running elevated, register an ONLOGON HIGHEST task so PawnIO CPU temp works on boot without a UAC prompt.
        // Otherwise fall back to the standard HKCU\...\Run key (no admin required).
        if !create_elevated_task(exe_str) {
            let _ = set_registry_run(exe_str);
        }
    } else {
        let _ = remove_registry_run();
        let _ = remove_scheduled_task();
    }
}

fn has_registry_run() -> bool {
    unsafe {
        let subkey = to_wide(RUN_SUBKEY);
        let mut hkey: HKEY = null_mut();
        if RegOpenKeyExW(HKEY_CURRENT_USER, subkey.as_ptr(), 0, KEY_READ, &mut hkey) != 0 {
            return false;
        }
        let val_name = to_wide(VALUE_NAME);
        let mut reg_type: DWORD = 0;
        let mut size: DWORD = 0;
        let status = RegQueryValueExW(
            hkey,
            val_name.as_ptr(),
            null_mut(),
            &mut reg_type,
            null_mut(),
            &mut size,
        );
        RegCloseKey(hkey);
        status == 0 && size > 0
    }
}

fn set_registry_run(exe_path: &str) -> bool {
    unsafe {
        let subkey = to_wide(RUN_SUBKEY);
        let mut hkey: HKEY = null_mut();
        if RegOpenKeyExW(HKEY_CURRENT_USER, subkey.as_ptr(), 0, KEY_WRITE, &mut hkey) != 0 {
            return false;
        }
        let val_name = to_wide(VALUE_NAME);
        let quoted = format!("\"{}\"", exe_path);
        let data = to_wide(&quoted);
        let status = RegSetValueExW(
            hkey,
            val_name.as_ptr(),
            0,
            REG_SZ,
            data.as_ptr() as *const BYTE,
            (data.len() * 2) as DWORD,
        );
        RegCloseKey(hkey);
        status == 0
    }
}

fn remove_registry_run() -> bool {
    unsafe {
        let subkey = to_wide(RUN_SUBKEY);
        let mut hkey: HKEY = null_mut();
        if RegOpenKeyExW(HKEY_CURRENT_USER, subkey.as_ptr(), 0, KEY_WRITE, &mut hkey) != 0 {
            return false;
        }
        let val_name = to_wide(VALUE_NAME);
        let status = RegDeleteValueW(hkey, val_name.as_ptr());
        RegCloseKey(hkey);
        status == 0
    }
}

fn has_scheduled_task() -> bool {
    Command::new("schtasks.exe")
        .args(["/Query", "/TN", TASK_NAME])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

fn create_elevated_task(exe_path: &str) -> bool {
    let tr = format!("\"{}\"", exe_path);
    Command::new("schtasks.exe")
        .args([
            "/Create",
            "/TN",
            TASK_NAME,
            "/TR",
            &tr,
            "/SC",
            "ONLOGON",
            "/RL",
            "HIGHEST",
            "/F",
        ])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

fn remove_scheduled_task() -> bool {
    Command::new("schtasks.exe")
        .args(["/Delete", "/TN", TASK_NAME, "/F"])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}
