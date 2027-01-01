use std::mem::{size_of, zeroed};
use std::ptr::null;

use crate::config::{AppConfig, GpuSelection, MonitorSelection, PowerDisplayMode};
use crate::metrics::TelemetrySnapshot;
use crate::monitors::{is_monitor_active, DisplayMonitor};
use crate::rgb::{RgbPreset, RgbSupport};
use crate::win32::*;

pub const WM_TRAY_ICON: UINT = WM_APP + 1;
const TRAY_ICON_ID: UINT = 1001;

// Menu command IDs
pub const CMD_TOGGLE_VISIBLE: usize = 2001;
pub const CMD_TOGGLE_COMPACT: usize = 2002;
pub const CMD_TOGGLE_MEM_BARS: usize = 2003;
pub const CMD_TOGGLE_NET: usize = 2004;
pub const CMD_TOGGLE_DISK: usize = 2005;
pub const CMD_POWER_OFF: usize = 2019;
pub const CMD_POWER_TOTAL: usize = 2023;
pub const CMD_POWER_FULL: usize = 2024;
pub const CMD_TOGGLE_AUTOSTART: usize = 2006;
pub const CMD_TOGGLE_HIDE_ON_HOVER: usize = 2007;
pub const CMD_TOGGLE_TASKBAR_ICONS: usize = 2008;
pub const CMD_TOGGLE_GRAPH: usize = 2009;
pub const CMD_TOGGLE_GRAPH_TOPMOST: usize = 2013;
pub const CMD_GRAPH_CPU: usize = 2014;
pub const CMD_GRAPH_RAM: usize = 2015;
pub const CMD_GRAPH_GPU: usize = 2016;
pub const CMD_GRAPH_VRAM: usize = 2017;
pub const CMD_GRAPH_SEPARATE: usize = 2018;
pub const CMD_GRAPH_NET_IN: usize = 2080;
pub const CMD_GRAPH_NET_OUT: usize = 2081;
pub const CMD_GRAPH_DISK_READ: usize = 2082;
pub const CMD_GRAPH_DISK_WRITE: usize = 2083;
pub const CMD_TOGGLE_INFO_CARD: usize = 2084;
pub const CMD_TOGGLE_DRIVES_BAR: usize = 2085;
pub const CMD_GPU_ALL: usize = 2086;
pub const CMD_TOGGLE_PC_NAME: usize = 2087;
pub const CMD_GPU_SINGLE_BASE: usize = 2100;
pub const CMD_GPU_SINGLE_MAX: usize = 2107;
pub const CMD_OFFSET_DEFAULT: usize = 2010;
pub const CMD_OFFSET_WIDE: usize = 2011;
pub const CMD_OFFSET_EDGE: usize = 2012;
pub const CMD_OFFSET_CUSTOM: usize = 2025;
pub const CMD_OPACITY_HIGH: usize = 2020;
pub const CMD_OPACITY_MED: usize = 2021;
pub const CMD_OPACITY_LOW: usize = 2022;
pub const CMD_SCALE_100: usize = 2026;
pub const CMD_SCALE_125: usize = 2027;
pub const CMD_SCALE_150: usize = 2028;
pub const CMD_SCALE_175: usize = 2029;
pub const CMD_SCALE_200: usize = 2033;
pub const CMD_RATE_500: usize = 2030;
pub const CMD_RATE_1000: usize = 2031;
pub const CMD_RATE_2000: usize = 2032;
pub const CMD_MON_PRIMARY: usize = 2040;
pub const CMD_MON_ALL: usize = 2041;
pub const CMD_MON_TOGGLE_BASE: usize = 2050;
pub const CMD_MON_TOGGLE_MAX: usize = 2065;
pub const CMD_RGB_OFF: usize = 2070;
pub const CMD_RGB_RED: usize = 2071;
pub const CMD_RGB_GREEN: usize = 2072;
pub const CMD_RGB_BLUE: usize = 2073;
pub const CMD_RGB_COPY_STATUS: usize = 2074;
pub const CMD_RGB_BRIGHT_20: usize = 2075;
pub const CMD_RGB_BRIGHT_50: usize = 2076;
pub const CMD_RGB_BRIGHT_100: usize = 2077;
pub const CMD_RGB_REAPPLY: usize = 2078;
pub const CMD_RESTART_ADMIN: usize = 2090;
pub const CMD_EXIT: usize = 2099;

pub struct TrayIcon {
    hwnd: HWND,
    icon: HICON,
    added: bool,
    last_tip: String,
}

impl TrayIcon {
    pub fn new(hwnd: HWND) -> Self {
        let icon = unsafe {
            let hinst = GetModuleHandleW(null());
            let cx = GetSystemMetrics(SM_CXSMICON).max(16);
            let cy = GetSystemMetrics(SM_CYSMICON).max(16);
            let loaded = LoadImageW(hinst, 1usize as *const u16, IMAGE_ICON, cx, cy, 0);
            if !loaded.is_null() {
                loaded
            } else {
                create_programmatic_icon()
            }
        };

        let mut tray = Self {
            hwnd,
            icon,
            added: false,
            last_tip: "Slim Overlay 2".to_string(),
        };
        tray.ensure_added();
        tray
    }

    pub fn re_add(&mut self) {
        self.added = false;
        self.ensure_added();
    }

    fn ensure_added(&mut self) -> bool {
        if self.added {
            return true;
        }
        let mut nid: NOTIFYICONDATAW = unsafe { zeroed() };
        nid.cbSize = size_of::<NOTIFYICONDATAW>() as DWORD;
        nid.hWnd = self.hwnd;
        nid.uID = TRAY_ICON_ID;
        nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
        nid.uCallbackMessage = WM_TRAY_ICON;
        nid.hIcon = self.icon;
        write_tip(&mut nid.szTip, &self.last_tip);

        let ok = unsafe { Shell_NotifyIconW(NIM_ADD, &nid) != 0 };
        self.added = ok;
        ok
    }

    pub fn update_tooltip(&mut self, snap: &TelemetrySnapshot) {
        let cpu_t = snap
            .cpu_temp_c
            .map_or_else(|| "--".to_string(), |t| format!("{:.0}°C", t));
        let gpu_line = if snap.gpus.len() > 1 {
            snap.gpus
                .iter()
                .map(|g| {
                    let u = g
                        .usage_pct
                        .map_or_else(|| "--".to_string(), |p| format!("{:.0}%", p));
                    let t = g
                        .temp_c
                        .map_or_else(|| "--".to_string(), |c| format!("{:.0}°C", c));
                    format!("G{} {} {}", g.index, u, t)
                })
                .collect::<Vec<_>>()
                .join(" | ")
        } else {
            let gpu_u = snap
                .gpu_usage_pct
                .map_or_else(|| "--".to_string(), |p| format!("{:.0}%", p));
            let gpu_t = snap
                .gpu_temp_c
                .map_or_else(|| "--".to_string(), |t| format!("{:.0}°C", t));
            format!("GPU {} ({}, {})", gpu_u, gpu_t, snap.gpu_source)
        };
        let new_tip = format!(
            "Slim Overlay 2\nCPU {:.0}% ({}, {}) | RAM {:.1}/{:.0}G\n{}",
            snap.cpu_usage_pct,
            cpu_t,
            snap.cpu_temp_source,
            snap.ram_used_gb,
            snap.ram_total_gb,
            gpu_line,
        );

        if !self.added {
            self.last_tip = new_tip;
            self.ensure_added();
            return;
        }
        if new_tip == self.last_tip {
            return;
        }
        self.last_tip = new_tip;

        let mut nid: NOTIFYICONDATAW = unsafe { zeroed() };
        nid.cbSize = size_of::<NOTIFYICONDATAW>() as DWORD;
        nid.hWnd = self.hwnd;
        nid.uID = TRAY_ICON_ID;
        nid.uFlags = NIF_TIP;
        write_tip(&mut nid.szTip, &self.last_tip);
        let ok = unsafe { Shell_NotifyIconW(NIM_MODIFY, &nid) != 0 };
        if !ok {
            // Explorer likely restarted or dropped the tray icon — re-register immediately
            self.added = false;
            self.ensure_added();
        }
    }
}

pub fn show_tray_context_menu(
    hwnd: HWND,
    cfg: &AppConfig,
    monitors: &[DisplayMonitor],
    gpu_names: &[String],
    needs_admin_for_cpu_temp: bool,
    autostart_enabled: bool,
    rgb_support: RgbSupport,
    rgb_hint: Option<&str>,
) {
    unsafe {
        let menu = CreatePopupMenu();
        if menu.is_null() {
            return;
        }

        let add_item = |m: HMENU, id: usize, text: &str, checked: bool| {
            let w = to_wide(text);
            let flags = MF_STRING | if checked { MF_CHECKED } else { MF_UNCHECKED };
            AppendMenuW(m, flags, id, w.as_ptr());
        };

        if needs_admin_for_cpu_temp {
            add_item(
                menu,
                CMD_RESTART_ADMIN,
                "Restart as Admin (Enable CPU Temp)",
                false,
            );
            AppendMenuW(menu, MF_SEPARATOR, 0, null());
        }

        add_item(menu, CMD_TOGGLE_VISIBLE, "Show Overlay", cfg.visible);
        add_item(menu, CMD_TOGGLE_COMPACT, "Compact Mode", cfg.compact);
        add_item(menu, CMD_TOGGLE_PC_NAME, "Show PC Name", cfg.show_pc_name);
        add_item(
            menu,
            CMD_TOGGLE_MEM_BARS,
            "Show RAM/VRAM Bars",
            cfg.show_mem_bars,
        );
        add_item(menu, CMD_TOGGLE_NET, "Show Network", cfg.show_net);
        add_item(menu, CMD_TOGGLE_DISK, "Show Disk", cfg.show_disk);
        let pwr_menu = CreatePopupMenu();
        add_item(
            pwr_menu,
            CMD_POWER_OFF,
            "Off",
            cfg.power_mode == PowerDisplayMode::Off,
        );
        add_item(
            pwr_menu,
            CMD_POWER_TOTAL,
            "Total Power Only",
            cfg.power_mode == PowerDisplayMode::TotalOnly,
        );
        add_item(
            pwr_menu,
            CMD_POWER_FULL,
            "CPU + GPU + Total",
            cfg.power_mode == PowerDisplayMode::Full,
        );
        let pwr_label = to_wide("Power (W)");
        AppendMenuW(menu, MF_POPUP, pwr_menu as usize, pwr_label.as_ptr());
        add_item(
            menu,
            CMD_TOGGLE_INFO_CARD,
            "Show System Info Card",
            cfg.show_info_card,
        );
        add_item(
            menu,
            CMD_TOGGLE_DRIVES_BAR,
            "Show Drives Bar",
            cfg.show_drives_bar,
        );
        add_item(
            menu,
            CMD_TOGGLE_HIDE_ON_HOVER,
            "Hide on Mouse Hover",
            cfg.hide_on_hover,
        );
        AppendMenuW(menu, MF_SEPARATOR, 0, null());

        // Usage Graph submenu
        let graph_menu = CreatePopupMenu();
        add_item(graph_menu, CMD_TOGGLE_GRAPH, "Show Usage Graph", cfg.show_graph);
        add_item(
            graph_menu,
            CMD_TOGGLE_GRAPH_TOPMOST,
            "Always on Top",
            cfg.graph_always_on_top,
        );
        add_item(
            graph_menu,
            CMD_GRAPH_SEPARATE,
            "Separate Mini Graphs",
            cfg.graph_separate,
        );
        AppendMenuW(graph_menu, MF_SEPARATOR, 0, null());
        add_item(graph_menu, CMD_GRAPH_CPU, "CPU", cfg.graph_cpu);
        add_item(graph_menu, CMD_GRAPH_RAM, "RAM", cfg.graph_ram);
        add_item(graph_menu, CMD_GRAPH_GPU, "GPU", cfg.graph_gpu);
        add_item(graph_menu, CMD_GRAPH_VRAM, "VRAM", cfg.graph_vram);
        AppendMenuW(graph_menu, MF_SEPARATOR, 0, null());
        add_item(graph_menu, CMD_GRAPH_NET_IN, "Network In", cfg.graph_net_in);
        add_item(graph_menu, CMD_GRAPH_NET_OUT, "Network Out", cfg.graph_net_out);
        add_item(graph_menu, CMD_GRAPH_DISK_READ, "Disk Read", cfg.graph_disk_read);
        add_item(
            graph_menu,
            CMD_GRAPH_DISK_WRITE,
            "Disk Write",
            cfg.graph_disk_write,
        );
        let graph_label = to_wide("Usage Graph");
        AppendMenuW(menu, MF_POPUP, graph_menu as usize, graph_label.as_ptr());

        // Monitors submenu
        let mon_menu = CreatePopupMenu();
        add_item(
            mon_menu,
            CMD_MON_PRIMARY,
            "Primary Only",
            cfg.monitors == MonitorSelection::Primary,
        );
        add_item(
            mon_menu,
            CMD_MON_ALL,
            "All Monitors",
            cfg.monitors == MonitorSelection::All,
        );
        AppendMenuW(mon_menu, MF_SEPARATOR, 0, null());
        for (i, m) in monitors.iter().take(16).enumerate() {
            add_item(
                mon_menu,
                CMD_MON_TOGGLE_BASE + i,
                &m.label(i),
                is_monitor_active(m, &cfg.monitors),
            );
        }
        let mon_label = to_wide("Monitors");
        AppendMenuW(menu, MF_POPUP, mon_menu as usize, mon_label.as_ptr());

        // GPUs submenu (shown when 2+ GPUs are detected)
        if gpu_names.len() > 1 {
            let gpu_menu = CreatePopupMenu();
            add_item(
                gpu_menu,
                CMD_GPU_ALL,
                "All GPUs",
                cfg.gpu_selection == GpuSelection::All,
            );
            AppendMenuW(gpu_menu, MF_SEPARATOR, 0, null());
            for (i, name) in gpu_names.iter().take(8).enumerate() {
                let label = format!("GPU {}: {}", i, name);
                add_item(
                    gpu_menu,
                    CMD_GPU_SINGLE_BASE + i,
                    &label,
                    cfg.gpu_selection == GpuSelection::Single(i),
                );
            }
            let gpu_label = to_wide("GPUs");
            AppendMenuW(menu, MF_POPUP, gpu_menu as usize, gpu_label.as_ptr());
        }

        // Position submenu
        let pos_menu = CreatePopupMenu();
        add_item(
            pos_menu,
            CMD_OFFSET_DEFAULT,
            "Clear Window Buttons (152px)",
            cfg.right_offset_px == 152,
        );
        add_item(
            pos_menu,
            CMD_OFFSET_WIDE,
            "Extra Margin (184px)",
            cfg.right_offset_px == 184,
        );
        add_item(
            pos_menu,
            CMD_OFFSET_EDGE,
            "Near Right Edge (12px)",
            cfg.right_offset_px == 12,
        );
        AppendMenuW(pos_menu, MF_SEPARATOR, 0, null());
        let is_custom =
            cfg.right_offset_px != 152 && cfg.right_offset_px != 184 && cfg.right_offset_px != 12;
        let custom_label = if is_custom {
            format!("Custom Offset... ({}px)", cfg.right_offset_px)
        } else {
            "Custom Offset...".to_string()
        };
        add_item(pos_menu, CMD_OFFSET_CUSTOM, &custom_label, is_custom);
        let pos_label = to_wide("Position");
        AppendMenuW(menu, MF_POPUP, pos_menu as usize, pos_label.as_ptr());

        // Opacity submenu
        let op_menu = CreatePopupMenu();
        add_item(op_menu, CMD_OPACITY_HIGH, "95% (Solid)", cfg.opacity >= 235);
        add_item(
            op_menu,
            CMD_OPACITY_MED,
            "84% (Default)",
            cfg.opacity >= 190 && cfg.opacity < 235,
        );
        add_item(op_menu, CMD_OPACITY_LOW, "65% (Subtle)", cfg.opacity < 190);
        let op_label = to_wide("Opacity");
        AppendMenuW(menu, MF_POPUP, op_menu as usize, op_label.as_ptr());

        // Scale submenu
        let scale_menu = CreatePopupMenu();
        add_item(
            scale_menu,
            CMD_SCALE_100,
            "100% (Title Bar Fit)",
            cfg.ui_scale_pct == 100,
        );
        add_item(scale_menu, CMD_SCALE_125, "125%", cfg.ui_scale_pct == 125);
        add_item(scale_menu, CMD_SCALE_150, "150%", cfg.ui_scale_pct == 150);
        add_item(scale_menu, CMD_SCALE_175, "175%", cfg.ui_scale_pct == 175);
        add_item(scale_menu, CMD_SCALE_200, "200%", cfg.ui_scale_pct == 200);
        let scale_label = to_wide("Scale");
        AppendMenuW(menu, MF_POPUP, scale_menu as usize, scale_label.as_ptr());

        // Refresh Rate submenu
        let rate_menu = CreatePopupMenu();
        add_item(rate_menu, CMD_RATE_500, "0.5s (Fast)", cfg.refresh_ms == 500);
        add_item(
            rate_menu,
            CMD_RATE_1000,
            "1.0s (Default)",
            cfg.refresh_ms == 1000,
        );
        add_item(
            rate_menu,
            CMD_RATE_2000,
            "2.0s (Low Power)",
            cfg.refresh_ms == 2000,
        );
        let rate_label = to_wide("Refresh Rate");
        AppendMenuW(menu, MF_POPUP, rate_menu as usize, rate_label.as_ptr());

        // RGB Lighting submenu (disabled if no compatible native RGB hardware is detected)
        match rgb_support {
            RgbSupport::Supported => {
                let rgb_menu = CreatePopupMenu();
                add_item(
                    rgb_menu,
                    CMD_RGB_OFF,
                    "Off",
                    cfg.rgb_preset == Some(RgbPreset::Off),
                );
                add_item(
                    rgb_menu,
                    CMD_RGB_RED,
                    "Red",
                    cfg.rgb_preset == Some(RgbPreset::Red),
                );
                add_item(
                    rgb_menu,
                    CMD_RGB_GREEN,
                    "Green",
                    cfg.rgb_preset == Some(RgbPreset::Green),
                );
                add_item(
                    rgb_menu,
                    CMD_RGB_BLUE,
                    "Blue",
                    cfg.rgb_preset == Some(RgbPreset::Blue),
                );
                AppendMenuW(rgb_menu, MF_SEPARATOR, 0, null());
                add_item(
                    rgb_menu,
                    CMD_RGB_BRIGHT_20,
                    "Brightness: 20%",
                    cfg.rgb_brightness <= 30,
                );
                add_item(
                    rgb_menu,
                    CMD_RGB_BRIGHT_50,
                    "Brightness: 50%",
                    cfg.rgb_brightness > 30 && cfg.rgb_brightness <= 75,
                );
                add_item(
                    rgb_menu,
                    CMD_RGB_BRIGHT_100,
                    "Brightness: 100%",
                    cfg.rgb_brightness > 75,
                );
                if cfg.rgb_preset.is_some() {
                    AppendMenuW(rgb_menu, MF_SEPARATOR, 0, null());
                    add_item(rgb_menu, CMD_RGB_REAPPLY, "Re-apply Current", false);
                }
                if let Some(hint) = rgb_hint {
                    AppendMenuW(rgb_menu, MF_SEPARATOR, 0, null());
                    let label = format!("{} (Click to copy)", hint);
                    let w_hint = to_wide(&label);
                    AppendMenuW(rgb_menu, MF_STRING, CMD_RGB_COPY_STATUS, w_hint.as_ptr());
                }
                let rgb_label = to_wide("RGB Lighting");
                AppendMenuW(menu, MF_POPUP, rgb_menu as usize, rgb_label.as_ptr());
            }
            RgbSupport::NeedsAdmin => {
                let rgb_label = to_wide("RGB Lighting (Run as Admin for RAM)");
                AppendMenuW(menu, MF_STRING | MF_GRAYED, 0, rgb_label.as_ptr());
            }
            RgbSupport::Unsupported => {
                let rgb_label = to_wide("RGB Lighting (Incompatible Hardware)");
                AppendMenuW(menu, MF_STRING | MF_GRAYED, 0, rgb_label.as_ptr());
            }
        }

        AppendMenuW(menu, MF_SEPARATOR, 0, null());
        add_item(
            menu,
            CMD_TOGGLE_TASKBAR_ICONS,
            "Always Show All Taskbar Icons",
            cfg.always_show_all_taskbar_icons,
        );
        add_item(
            menu,
            CMD_TOGGLE_AUTOSTART,
            "Start with Windows",
            autostart_enabled,
        );
        AppendMenuW(menu, MF_SEPARATOR, 0, null());
        add_item(menu, CMD_EXIT, "Exit", false);

        let mut pt = POINT::default();
        GetCursorPos(&mut pt);
        SetForegroundWindow(hwnd);
        TrackPopupMenu(
            menu,
            TPM_RIGHTALIGN | TPM_BOTTOMALIGN | TPM_RIGHTBUTTON,
            pt.x,
            pt.y,
            0,
            hwnd,
            null(),
        );
        PostMessageW(hwnd, 0, 0, 0);
        DestroyMenu(menu);
    }
}

impl Drop for TrayIcon {
    fn drop(&mut self) {
        unsafe {
            let mut nid: NOTIFYICONDATAW = zeroed();
            nid.cbSize = size_of::<NOTIFYICONDATAW>() as DWORD;
            nid.hWnd = self.hwnd;
            nid.uID = TRAY_ICON_ID;
            Shell_NotifyIconW(NIM_DELETE, &nid);
            if !self.icon.is_null() {
                DestroyIcon(self.icon);
            }
        }
    }
}

fn write_tip(dst: &mut [u16; 128], text: &str) {
    dst.fill(0);
    for (i, ch) in text.encode_utf16().take(127).enumerate() {
        dst[i] = ch;
    }
}

/// Generates a crisp 16x16 dark-pill + cyan-bar icon in memory so the app stays a single standalone .exe.
unsafe fn create_programmatic_icon() -> HICON {
    const W: usize = 16;
    const H: usize = 16;
    let mut pixels = [0u32; W * H];

    for y in 0..H {
        for x in 0..W {
            // Rounded square background
            let corner = (x == 0 || x == W - 1) && (y == 0 || y == H - 1);
            if corner {
                pixels[y * W + x] = 0x0000_0000;
                continue;
            }
            let border = x == 0 || x == W - 1 || y == 0 || y == H - 1;
            let mut c: u32 = if border { 0xFF38_465C } else { 0xFF10_141C };

            // Three mini telemetry bars inside the icon
            if (3..=5).contains(&x) && (7..=12).contains(&y) {
                c = 0xFF38_BDF8; // sky cyan
            } else if (7..=9).contains(&x) && (4..=12).contains(&y) {
                c = 0xFF4A_DE80; // green
            } else if (11..=13).contains(&x) && (6..=12).contains(&y) {
                c = 0xFFFB_BF24; // amber
            }
            pixels[y * W + x] = c;
        }
    }

    let hbm_color = CreateBitmap(W as INT, H as INT, 1, 32, pixels.as_ptr() as *const _);
    let mask_bits = [0u8; (W * H) / 8];
    let hbm_mask = CreateBitmap(W as INT, H as INT, 1, 1, mask_bits.as_ptr() as *const _);

    let info = ICONINFO {
        fIcon: 1,
        xHotspot: 0,
        yHotspot: 0,
        hbmMask: hbm_mask,
        hbmColor: hbm_color,
    };
    let icon = CreateIconIndirect(&info);
    DeleteObject(hbm_color);
    DeleteObject(hbm_mask);
    icon
}
