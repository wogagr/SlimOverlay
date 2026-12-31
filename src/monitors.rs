use std::mem::{size_of, zeroed};
use std::ptr::{null, null_mut};

use crate::config::MonitorSelection;
use crate::win32::*;

#[derive(Debug, Clone)]
pub struct DisplayMonitor {
    pub device_name: String,
    pub rect: RECT,
    pub is_primary: bool,
    pub dpi: u32,
}

impl DisplayMonitor {
    pub fn width(&self) -> i32 {
        self.rect.right - self.rect.left
    }

    pub fn height(&self) -> i32 {
        self.rect.bottom - self.rect.top
    }

    pub fn label(&self, index: usize) -> String {
        if self.is_primary {
            format!(
                "Monitor {} ({}x{}) [Primary]",
                index + 1,
                self.width(),
                self.height()
            )
        } else {
            format!("Monitor {} ({}x{})", index + 1, self.width(), self.height())
        }
    }
}

unsafe extern "system" fn enum_proc(
    hmon: HANDLE,
    _hdc: HDC,
    _rect: *mut RECT,
    lparam: LPARAM,
) -> BOOL {
    let list = &mut *(lparam as *mut Vec<DisplayMonitor>);
    let mut info: MONITORINFOEXW = zeroed();
    info.cbSize = size_of::<MONITORINFOEXW>() as DWORD;
    if GetMonitorInfoW(hmon, &mut info as *mut MONITORINFOEXW as *mut MONITORINFO) != 0 {
        let len = info
            .szDevice
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(info.szDevice.len());
        let device_name = String::from_utf16_lossy(&info.szDevice[..len]);
        let is_primary = (info.dwFlags & MONITORINFOF_PRIMARY) != 0;

        let mut dpi_x: UINT = 96;
        let mut dpi_y: UINT = 96;
        if GetDpiForMonitor(hmon, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y) != 0 || dpi_x == 0 {
            dpi_x = 96;
        }

        list.push(DisplayMonitor {
            device_name,
            rect: info.rcMonitor,
            is_primary,
            dpi: dpi_x,
        });
    }
    1
}

pub fn enumerate_monitors() -> Vec<DisplayMonitor> {
    let mut list: Vec<DisplayMonitor> = Vec::new();
    unsafe {
        EnumDisplayMonitors(
            null_mut(),
            null(),
            Some(enum_proc),
            &mut list as *mut Vec<DisplayMonitor> as LPARAM,
        );
    }

    // Sort: primary first, then left-to-right, top-to-bottom
    list.sort_by(|a, b| {
        b.is_primary
            .cmp(&a.is_primary)
            .then_with(|| a.rect.left.cmp(&b.rect.left))
            .then_with(|| a.rect.top.cmp(&b.rect.top))
    });

    if list.is_empty() {
        let w = unsafe { GetSystemMetrics(SM_CXSCREEN) }.max(1920);
        let h = unsafe { GetSystemMetrics(SM_CYSCREEN) }.max(1080);
        list.push(DisplayMonitor {
            device_name: "\\\\.\\DISPLAY1".to_string(),
            rect: RECT {
                left: 0,
                top: 0,
                right: w,
                bottom: h,
            },
            is_primary: true,
            dpi: 96,
        });
    }

    list
}

pub fn is_monitor_active(mon: &DisplayMonitor, sel: &MonitorSelection) -> bool {
    match sel {
        MonitorSelection::Primary => mon.is_primary,
        MonitorSelection::All => true,
        MonitorSelection::Custom(names) => names.iter().any(|n| n == &mon.device_name),
    }
}

pub fn active_monitors(
    all: &[DisplayMonitor],
    sel: &MonitorSelection,
) -> Vec<DisplayMonitor> {
    let selected: Vec<DisplayMonitor> = all
        .iter()
        .filter(|m| is_monitor_active(m, sel))
        .cloned()
        .collect();

    if selected.is_empty() && !matches!(sel, MonitorSelection::Custom(v) if v.is_empty()) {
        // Fallback to primary if saved custom monitor was disconnected
        if let Some(first) = all.first() {
            return vec![first.clone()];
        }
    }
    selected
}

pub fn toggle_monitor(all: &[DisplayMonitor], sel: &MonitorSelection, device_name: &str) -> MonitorSelection {
    let mut current: Vec<String> = all
        .iter()
        .filter(|m| is_monitor_active(m, sel))
        .map(|m| m.device_name.clone())
        .collect();

    if let Some(pos) = current.iter().position(|n| n == device_name) {
        if current.len() > 1 {
            current.remove(pos);
        }
    } else {
        current.push(device_name.to_string());
    }

    if current.len() == all.len() && all.len() > 1 {
        MonitorSelection::All
    } else if current.len() == 1
        && all
            .iter()
            .any(|m| m.is_primary && m.device_name == current[0])
    {
        MonitorSelection::Primary
    } else {
        MonitorSelection::Custom(current)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_monitors() -> Vec<DisplayMonitor> {
        vec![
            DisplayMonitor {
                device_name: "\\\\.\\DISPLAY1".to_string(),
                rect: RECT {
                    left: 0,
                    top: 0,
                    right: 2560,
                    bottom: 1440,
                },
                is_primary: true,
                dpi: 96,
            },
            DisplayMonitor {
                device_name: "\\\\.\\DISPLAY2".to_string(),
                rect: RECT {
                    left: 2560,
                    top: 0,
                    right: 4480,
                    bottom: 1080,
                },
                is_primary: false,
                dpi: 144,
            },
        ]
    }

    #[test]
    fn active_monitors_selection_and_fallback() {
        let mons = sample_monitors();

        let prim = active_monitors(&mons, &MonitorSelection::Primary);
        assert_eq!(prim.len(), 1);
        assert!(prim[0].is_primary);

        let all = active_monitors(&mons, &MonitorSelection::All);
        assert_eq!(all.len(), 2);

        let custom = active_monitors(
            &mons,
            &MonitorSelection::Custom(vec!["\\\\.\\DISPLAY2".to_string()]),
        );
        assert_eq!(custom.len(), 1);
        assert_eq!(custom[0].device_name, "\\\\.\\DISPLAY2");

        // Disconnected saved monitor falls back to primary
        let fallback = active_monitors(
            &mons,
            &MonitorSelection::Custom(vec!["\\\\.\\DISPLAY9".to_string()]),
        );
        assert_eq!(fallback.len(), 1);
        assert!(fallback[0].is_primary);
    }

    #[test]
    fn toggle_monitor_transitions_and_preserves_last_active() {
        let mons = sample_monitors();

        // Primary -> enable DISPLAY2 -> All
        let sel = toggle_monitor(&mons, &MonitorSelection::Primary, "\\\\.\\DISPLAY2");
        assert_eq!(sel, MonitorSelection::All);

        // All -> disable DISPLAY1 -> Custom([DISPLAY2])
        let sel = toggle_monitor(&mons, &sel, "\\\\.\\DISPLAY1");
        assert_eq!(
            sel,
            MonitorSelection::Custom(vec!["\\\\.\\DISPLAY2".to_string()])
        );

        // Cannot disable the last remaining active monitor
        let sel_unchanged = toggle_monitor(&mons, &sel, "\\\\.\\DISPLAY2");
        assert_eq!(sel_unchanged, sel);

        // All -> disable DISPLAY2 -> Primary
        let back_to_primary = toggle_monitor(&mons, &MonitorSelection::All, "\\\\.\\DISPLAY2");
        assert_eq!(back_to_primary, MonitorSelection::Primary);
    }
}
