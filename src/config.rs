use std::fs;
use std::path::PathBuf;

use crate::rgb::RgbPreset;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MonitorSelection {
    Primary,
    All,
    Custom(Vec<String>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GpuSelection {
    All,
    Single(usize),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PowerDisplayMode {
    Off,
    TotalOnly,
    Full,
}

impl PowerDisplayMode {
    pub fn as_str(self) -> &'static str {
        match self {
            PowerDisplayMode::Off => "off",
            PowerDisplayMode::TotalOnly => "total",
            PowerDisplayMode::Full => "full",
        }
    }

    pub fn from_str(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "off" | "false" | "none" => Some(PowerDisplayMode::Off),
            "total" | "total_only" => Some(PowerDisplayMode::TotalOnly),
            "full" | "true" | "all" => Some(PowerDisplayMode::Full),
            _ => None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct AppConfig {
    pub visible: bool,
    pub compact: bool,
    pub show_pc_name: bool,
    pub show_mem_bars: bool,
    pub show_net: bool,
    pub show_disk: bool,
    pub power_mode: PowerDisplayMode,
    pub show_graph: bool,
    pub graph_always_on_top: bool,
    pub graph_separate: bool,
    pub graph_cpu: bool,
    pub graph_ram: bool,
    pub graph_gpu: bool,
    pub graph_vram: bool,
    pub graph_net_in: bool,
    pub graph_net_out: bool,
    pub graph_disk_read: bool,
    pub graph_disk_write: bool,
    pub show_info_card: bool,
    pub show_drives_bar: bool,
    pub hide_on_hover: bool,
    pub always_show_all_taskbar_icons: bool,
    pub opacity: u8,         // 0..=255 background alpha
    pub ui_scale_pct: u16,   // 75..=250 percentage scale (100 = default title-bar fit)
    pub right_offset_px: i32, // logical pixels from right screen edge (default 152px clears Min/Max/Close)
    pub refresh_ms: u32,     // polling interval in milliseconds
    pub monitors: MonitorSelection,
    pub gpu_selection: GpuSelection,
    pub rgb_preset: Option<RgbPreset>,
    pub rgb_brightness: u8, // 20, 50, or 100
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            visible: true,
            compact: false,
            show_pc_name: false,
            show_mem_bars: true,
            show_net: true,
            show_disk: true,
            power_mode: PowerDisplayMode::Full,
            show_graph: false,
            graph_always_on_top: false,
            graph_separate: false,
            graph_cpu: true,
            graph_ram: true,
            graph_gpu: true,
            graph_vram: true,
            graph_net_in: false,
            graph_net_out: false,
            graph_disk_read: false,
            graph_disk_write: false,
            show_info_card: false,
            show_drives_bar: false,
            hide_on_hover: true,
            always_show_all_taskbar_icons: false,
            opacity: 215,
            ui_scale_pct: 100,
            right_offset_px: 152,
            refresh_ms: 1000,
            monitors: MonitorSelection::Primary,
            gpu_selection: GpuSelection::All,
            rgb_preset: None,
            rgb_brightness: 100,
        }
    }
}

impl AppConfig {
    pub fn has_graph_series(&self) -> bool {
        self.graph_cpu
            || self.graph_ram
            || self.graph_gpu
            || self.graph_vram
            || self.graph_net_in
            || self.graph_net_out
            || self.graph_disk_read
            || self.graph_disk_write
    }

    pub fn wants_panel_window(&self) -> bool {
        self.visible && ((self.show_graph && self.has_graph_series()) || self.show_info_card)
    }

    fn ini_path() -> Option<PathBuf> {
        let mut exe = std::env::current_exe().ok()?;
        exe.set_file_name("SlimOverlay.ini");
        Some(exe)
    }

    fn legacy_ini_path() -> Option<PathBuf> {
        let mut exe = std::env::current_exe().ok()?;
        exe.set_file_name("slim-overlay-2.ini");
        Some(exe)
    }

    pub fn load() -> Self {
        let content = Self::ini_path()
            .and_then(|p| fs::read_to_string(p).ok())
            .or_else(|| Self::legacy_ini_path().and_then(|p| fs::read_to_string(p).ok()));
        let Some(content) = content else {
            return Self::default();
        };
        Self::parse_ini(&content)
    }

    pub fn parse_ini(content: &str) -> Self {
        let mut cfg = Self::default();
        for line in content.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
                continue;
            }
            if let Some((k, v)) = line.split_once('=') {
                let k = k.trim();
                let v = v.trim();
                match k {
                    "visible" => {
                        if let Ok(b) = v.parse::<bool>() {
                            cfg.visible = b;
                        }
                    }
                    "compact" => {
                        if let Ok(b) = v.parse::<bool>() {
                            cfg.compact = b;
                        }
                    }
                    "show_pc_name" => {
                        if let Ok(b) = v.parse::<bool>() {
                            cfg.show_pc_name = b;
                        }
                    }
                    "show_mem_bars" => {
                        if let Ok(b) = v.parse::<bool>() {
                            cfg.show_mem_bars = b;
                        }
                    }
                    "show_net" => {
                        if let Ok(b) = v.parse::<bool>() {
                            cfg.show_net = b;
                        }
                    }
                    "show_disk" => {
                        if let Ok(b) = v.parse::<bool>() {
                            cfg.show_disk = b;
                        }
                    }
                    "show_power" | "power_mode" => {
                        if let Some(m) = PowerDisplayMode::from_str(v) {
                            cfg.power_mode = m;
                        }
                    }
                    "show_graph" => {
                        if let Ok(b) = v.parse::<bool>() {
                            cfg.show_graph = b;
                        }
                    }
                    "graph_always_on_top" => {
                        if let Ok(b) = v.parse::<bool>() {
                            cfg.graph_always_on_top = b;
                        }
                    }
                    "graph_separate" => {
                        if let Ok(b) = v.parse::<bool>() {
                            cfg.graph_separate = b;
                        }
                    }
                    "graph_cpu" => {
                        if let Ok(b) = v.parse::<bool>() {
                            cfg.graph_cpu = b;
                        }
                    }
                    "graph_ram" => {
                        if let Ok(b) = v.parse::<bool>() {
                            cfg.graph_ram = b;
                        }
                    }
                    "graph_gpu" => {
                        if let Ok(b) = v.parse::<bool>() {
                            cfg.graph_gpu = b;
                        }
                    }
                    "graph_vram" => {
                        if let Ok(b) = v.parse::<bool>() {
                            cfg.graph_vram = b;
                        }
                    }
                    "graph_net_in" => {
                        if let Ok(b) = v.parse::<bool>() {
                            cfg.graph_net_in = b;
                        }
                    }
                    "graph_net_out" => {
                        if let Ok(b) = v.parse::<bool>() {
                            cfg.graph_net_out = b;
                        }
                    }
                    "graph_disk_read" => {
                        if let Ok(b) = v.parse::<bool>() {
                            cfg.graph_disk_read = b;
                        }
                    }
                    "graph_disk_write" => {
                        if let Ok(b) = v.parse::<bool>() {
                            cfg.graph_disk_write = b;
                        }
                    }
                    "show_info_card" => {
                        if let Ok(b) = v.parse::<bool>() {
                            cfg.show_info_card = b;
                        }
                    }
                    "show_drives_bar" => {
                        if let Ok(b) = v.parse::<bool>() {
                            cfg.show_drives_bar = b;
                        }
                    }
                    "hide_on_hover" => {
                        if let Ok(b) = v.parse::<bool>() {
                            cfg.hide_on_hover = b;
                        }
                    }
                    "always_show_all_taskbar_icons" => {
                        if let Ok(b) = v.parse::<bool>() {
                            cfg.always_show_all_taskbar_icons = b;
                        }
                    }
                    "opacity" => {
                        if let Ok(o) = v.parse::<u8>() {
                            cfg.opacity = o.max(80);
                        }
                    }
                    "ui_scale_pct" => {
                        if let Ok(s) = v.parse::<u16>() {
                            cfg.ui_scale_pct = s.clamp(75, 250);
                        }
                    }
                    "right_offset_px" => {
                        if let Ok(px) = v.parse::<i32>() {
                            cfg.right_offset_px = px.clamp(0, 2000);
                        }
                    }
                    "refresh_ms" => {
                        if let Ok(ms) = v.parse::<u32>() {
                            cfg.refresh_ms = ms.clamp(250, 5000);
                        }
                    }
                    "monitors" => {
                        if v.eq_ignore_ascii_case("primary") {
                            cfg.monitors = MonitorSelection::Primary;
                        } else if v.eq_ignore_ascii_case("all") {
                            cfg.monitors = MonitorSelection::All;
                        } else {
                            let list: Vec<String> = v
                                .split(',')
                                .map(|s| s.trim().to_string())
                                .filter(|s| !s.is_empty())
                                .collect();
                            cfg.monitors = if list.is_empty() {
                                MonitorSelection::Primary
                            } else {
                                MonitorSelection::Custom(list)
                            };
                        }
                    }
                    "rgb_preset" => {
                        cfg.rgb_preset = RgbPreset::from_str(v);
                    }
                    "gpu" => {
                        if v.eq_ignore_ascii_case("all") {
                            cfg.gpu_selection = GpuSelection::All;
                        } else if let Ok(idx) = v.parse::<usize>() {
                            cfg.gpu_selection = GpuSelection::Single(idx);
                        }
                    }
                    "rgb_brightness" => {
                        if let Ok(b) = v.parse::<u8>() {
                            cfg.rgb_brightness = b.clamp(1, 100);
                        }
                    }
                    _ => {}
                }
            }
        }
        cfg
    }

    pub fn to_ini(&self) -> String {
        let mon_str = match &self.monitors {
            MonitorSelection::Primary => "primary".to_string(),
            MonitorSelection::All => "all".to_string(),
            MonitorSelection::Custom(list) => list.join(","),
        };
        let rgb_str = self.rgb_preset.map_or("none", RgbPreset::as_str);
        let gpu_str = match self.gpu_selection {
            GpuSelection::All => "all".to_string(),
            GpuSelection::Single(idx) => idx.to_string(),
        };
        format!(
            "# Slim Overlay 2 portable configuration\nvisible={}\ncompact={}\nshow_pc_name={}\nshow_mem_bars={}\nshow_net={}\nshow_disk={}\npower_mode={}\nshow_graph={}\ngraph_always_on_top={}\ngraph_separate={}\ngraph_cpu={}\ngraph_ram={}\ngraph_gpu={}\ngraph_vram={}\ngraph_net_in={}\ngraph_net_out={}\ngraph_disk_read={}\ngraph_disk_write={}\nshow_info_card={}\nshow_drives_bar={}\nhide_on_hover={}\nalways_show_all_taskbar_icons={}\nopacity={}\nui_scale_pct={}\nright_offset_px={}\nrefresh_ms={}\nmonitors={}\ngpu={}\nrgb_preset={}\nrgb_brightness={}\n",
            self.visible, self.compact, self.show_pc_name, self.show_mem_bars, self.show_net, self.show_disk, self.power_mode.as_str(), self.show_graph, self.graph_always_on_top, self.graph_separate, self.graph_cpu, self.graph_ram, self.graph_gpu, self.graph_vram, self.graph_net_in, self.graph_net_out, self.graph_disk_read, self.graph_disk_write, self.show_info_card, self.show_drives_bar, self.hide_on_hover, self.always_show_all_taskbar_icons, self.opacity, self.ui_scale_pct, self.right_offset_px, self.refresh_ms, mon_str, gpu_str, rgb_str, self.rgb_brightness
        )
    }

    pub fn save(&self) {
        let Some(path) = Self::ini_path() else {
            return;
        };
        let _ = fs::write(path, self.to_ini());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_ini_roundtrip() {
        let mut cfg = AppConfig::default();
        cfg.compact = true;
        cfg.show_pc_name = true;
        cfg.power_mode = PowerDisplayMode::TotalOnly;
        cfg.show_graph = true;
        cfg.graph_net_in = true;
        cfg.ui_scale_pct = 150;
        cfg.right_offset_px = 320;
        cfg.monitors = MonitorSelection::Custom(vec!["\\\\.\\DISPLAY2".to_string()]);
        cfg.gpu_selection = GpuSelection::Single(1);
        cfg.rgb_preset = Some(RgbPreset::Green);
        cfg.rgb_brightness = 50;

        let parsed = AppConfig::parse_ini(&cfg.to_ini());
        assert_eq!(parsed.compact, cfg.compact);
        assert_eq!(parsed.show_pc_name, true);
        assert_eq!(parsed.power_mode, PowerDisplayMode::TotalOnly);
        assert_eq!(parsed.show_graph, true);
        assert_eq!(parsed.graph_net_in, true);
        assert_eq!(parsed.ui_scale_pct, 150);
        assert_eq!(parsed.right_offset_px, 320);
        assert_eq!(parsed.monitors, cfg.monitors);
        assert_eq!(parsed.gpu_selection, GpuSelection::Single(1));
        assert_eq!(parsed.rgb_preset, Some(RgbPreset::Green));
        assert_eq!(parsed.rgb_brightness, 50);
    }

    #[test]
    fn parse_ini_clamps_and_handles_aliases() {
        let ini = "\
            # comment\n\
            ; another comment\n\
            opacity=10\n\
            ui_scale_pct=999\n\
            right_offset_px=-50\n\
            refresh_ms=50\n\
            show_power=true\n\
            monitors=all\n\
            gpu=all\n\
            rgb_brightness=0\n";
        let cfg = AppConfig::parse_ini(ini);
        assert_eq!(cfg.opacity, 80);
        assert_eq!(cfg.ui_scale_pct, 250);
        assert_eq!(cfg.right_offset_px, 0);
        assert_eq!(cfg.refresh_ms, 250);
        assert_eq!(cfg.power_mode, PowerDisplayMode::Full);
        assert_eq!(cfg.monitors, MonitorSelection::All);
        assert_eq!(cfg.gpu_selection, GpuSelection::All);
        assert_eq!(cfg.rgb_brightness, 1);
    }

    #[test]
    fn wants_panel_window_requires_active_series_or_info_card() {
        let mut cfg = AppConfig::default();
        cfg.show_graph = true;
        cfg.show_info_card = false;
        assert!(cfg.has_graph_series());
        assert!(cfg.wants_panel_window());

        cfg.graph_cpu = false;
        cfg.graph_ram = false;
        cfg.graph_gpu = false;
        cfg.graph_vram = false;
        assert!(!cfg.has_graph_series());
        assert!(!cfg.wants_panel_window());

        cfg.show_info_card = true;
        assert!(cfg.wants_panel_window());

        cfg.visible = false;
        assert!(!cfg.wants_panel_window());
    }
}
