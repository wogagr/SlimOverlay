use std::fs;
use std::path::PathBuf;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MonitorSelection {
    Primary,
    All,
    Custom(Vec<String>),
}

#[derive(Debug, Clone)]
pub struct AppConfig {
    pub visible: bool,
    pub compact: bool,
    pub show_mem_bars: bool,
    pub show_net: bool,
    pub show_disk: bool,
    pub hide_on_hover: bool,
    pub always_show_all_taskbar_icons: bool,
    pub opacity: u8,         // 0..=255 background alpha
    pub right_offset_px: i32, // logical pixels from right screen edge (default 152px clears Min/Max/Close)
    pub refresh_ms: u32,     // polling interval in milliseconds
    pub monitors: MonitorSelection,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            visible: true,
            compact: false,
            show_mem_bars: true,
            show_net: true,
            show_disk: true,
            hide_on_hover: true,
            always_show_all_taskbar_icons: false,
            opacity: 215,
            right_offset_px: 152,
            refresh_ms: 1000,
            monitors: MonitorSelection::Primary,
        }
    }
}

impl AppConfig {
    fn ini_path() -> Option<PathBuf> {
        let mut exe = std::env::current_exe().ok()?;
        exe.set_file_name("slim-overlay-2.ini");
        Some(exe)
    }

    pub fn load() -> Self {
        let mut cfg = Self::default();
        let Some(path) = Self::ini_path() else {
            return cfg;
        };
        let Ok(content) = fs::read_to_string(path) else {
            return cfg;
        };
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
                    "right_offset_px" => {
                        if let Ok(px) = v.parse::<i32>() {
                            cfg.right_offset_px = px.clamp(0, 600);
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
                    _ => {}
                }
            }
        }
        cfg
    }

    pub fn save(&self) {
        let Some(path) = Self::ini_path() else {
            return;
        };
        let mon_str = match &self.monitors {
            MonitorSelection::Primary => "primary".to_string(),
            MonitorSelection::All => "all".to_string(),
            MonitorSelection::Custom(list) => list.join(","),
        };
        let content = format!(
            "# Slim Overlay 2 portable configuration\nvisible={}\ncompact={}\nshow_mem_bars={}\nshow_net={}\nshow_disk={}\nhide_on_hover={}\nalways_show_all_taskbar_icons={}\nopacity={}\nright_offset_px={}\nrefresh_ms={}\nmonitors={}\n",
            self.visible, self.compact, self.show_mem_bars, self.show_net, self.show_disk, self.hide_on_hover, self.always_show_all_taskbar_icons, self.opacity, self.right_offset_px, self.refresh_ms, mon_str
        );
        let _ = fs::write(path, content);
    }
}
