use std::borrow::Cow;
use std::collections::{HashMap, VecDeque};
use std::ffi::c_void;
use std::mem::{size_of, zeroed};
use std::ptr::{null, null_mut};

use crate::config::{AppConfig, GpuSelection, PowerDisplayMode};
use crate::metrics::{DriveInfo, GpuSnapshot, SystemInfoSnapshot, TelemetrySnapshot};
use crate::monitors::DisplayMonitor;
use crate::win32::*;

pub const GRAPH_HISTORY_LEN: usize = 120;

#[derive(Debug, Clone, Default)]
pub struct UsageSample {
    pub cpu_pct: f32,
    pub ram_pct: f32,
    pub gpu_pct: Option<f32>,
    pub vram_pct: Option<f32>,
    pub gpus: Vec<(Option<f32>, Option<f32>)>,
    pub net_rx_bps: f64,
    pub net_tx_bps: f64,
    pub disk_read_bps: f64,
    pub disk_write_bps: f64,
}

#[derive(Debug, Clone)]
pub struct TelemetryHistory {
    samples: VecDeque<UsageSample>,
}

impl TelemetryHistory {
    pub fn new() -> Self {
        Self {
            samples: VecDeque::with_capacity(GRAPH_HISTORY_LEN + 1),
        }
    }

    pub fn push(&mut self, snap: &TelemetrySnapshot) {
        let vram_pct = match (snap.vram_used_gb, snap.vram_total_gb) {
            (Some(u), Some(t)) if t > 0.0 => Some(((u / t) * 100.0).clamp(0.0, 100.0)),
            _ => None,
        };
        let gpus = snap
            .gpus
            .iter()
            .map(|g| {
                let u = g.usage_pct.map(|v| v.clamp(0.0, 100.0));
                let vp = match (g.vram_used_gb, g.vram_total_gb) {
                    (Some(used), Some(tot)) if tot > 0.0 => {
                        Some(((used / tot) * 100.0).clamp(0.0, 100.0))
                    }
                    _ => None,
                };
                (u, vp)
            })
            .collect();
        let sample = UsageSample {
            cpu_pct: snap.cpu_usage_pct.clamp(0.0, 100.0),
            ram_pct: snap.ram_usage_pct.clamp(0.0, 100.0),
            gpu_pct: snap.gpu_usage_pct.map(|v| v.clamp(0.0, 100.0)),
            vram_pct,
            gpus,
            net_rx_bps: snap.net_rx_bps.max(0.0),
            net_tx_bps: snap.net_tx_bps.max(0.0),
            disk_read_bps: snap.disk_read_bps.max(0.0),
            disk_write_bps: snap.disk_write_bps.max(0.0),
        };
        if self.samples.len() >= GRAPH_HISTORY_LEN {
            self.samples.pop_front();
        }
        self.samples.push_back(sample);
    }

    pub fn latest(&self) -> Option<&UsageSample> {
        self.samples.back()
    }
}

struct Span {
    text: String,
    color: ARGB,
    bold: bool,
}

struct Group {
    template: Cow<'static, str>,
    spans: Vec<Span>,
    bar_pct: Option<f32>,
}

struct CachedSurface {
    mem_dc: HDC,
    dib: HBITMAP,
    old_bmp: HGDIOBJ,
    width: i32,
    height: i32,
}

impl CachedSurface {
    fn new() -> Self {
        Self {
            mem_dc: null_mut(),
            dib: null_mut(),
            old_bmp: null_mut(),
            width: 0,
            height: 0,
        }
    }

    unsafe fn ensure(&mut self, screen_dc: HDC, width: i32, height: i32) -> Option<HDC> {
        if width <= 0 || height <= 0 {
            return None;
        }
        if !self.mem_dc.is_null() && !self.dib.is_null() && self.width == width && self.height == height {
            return Some(self.mem_dc);
        }
        self.release_dib();
        if self.mem_dc.is_null() {
            self.mem_dc = CreateCompatibleDC(screen_dc);
            if self.mem_dc.is_null() {
                return None;
            }
        }
        let mut bmi: BITMAPINFO = zeroed();
        bmi.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as DWORD;
        bmi.bmiHeader.biWidth = width;
        bmi.bmiHeader.biHeight = -height; // top-down
        bmi.bmiHeader.biPlanes = 1;
        bmi.bmiHeader.biBitCount = 32;
        bmi.bmiHeader.biCompression = BI_RGB;

        let mut bits: *mut c_void = null_mut();
        let dib = CreateDIBSection(self.mem_dc, &bmi, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
        if dib.is_null() {
            return None;
        }
        self.old_bmp = SelectObject(self.mem_dc, dib);
        self.dib = dib;
        self.width = width;
        self.height = height;
        Some(self.mem_dc)
    }

    unsafe fn release_dib(&mut self) {
        if !self.dib.is_null() {
            if !self.mem_dc.is_null() && !self.old_bmp.is_null() {
                SelectObject(self.mem_dc, self.old_bmp);
            }
            DeleteObject(self.dib);
            self.dib = null_mut();
            self.old_bmp = null_mut();
            self.width = 0;
            self.height = 0;
        }
    }
}

impl Drop for CachedSurface {
    fn drop(&mut self) {
        unsafe {
            self.release_dib();
            if !self.mem_dc.is_null() {
                DeleteDC(self.mem_dc);
                self.mem_dc = null_mut();
            }
        }
    }
}

pub struct OverlayRenderer {
    gdip_token: usize,
    font_family: *mut GpFontFamily,
    string_format: *mut GpStringFormat,
    measure_dc: HDC,
    surfaces: HashMap<usize, CachedSurface>,
    font_cache: HashMap<(u16, bool), *mut GpFont>,
    pc_name: String,
}

impl OverlayRenderer {
    pub fn new() -> Result<Self, &'static str> {
        unsafe {
            let input = GdiplusStartupInput {
                GdiplusVersion: 1,
                DebugEventCallback: null(),
                SuppressBackgroundThread: 0,
                SuppressExternalCodecs: 0,
            };
            let mut token: usize = 0;
            if GdiplusStartup(&mut token, &input, null_mut()) != 0 {
                return Err("GdiplusStartup failed");
            }

            let mut font_family = null_mut();
            for name in ["Cascadia Mono", "Consolas", "Segoe UI"] {
                let w = to_wide(name);
                if GdipCreateFontFamilyFromName(w.as_ptr(), null(), &mut font_family) == 0
                    && !font_family.is_null()
                {
                    break;
                }
            }
            if font_family.is_null() {
                GdiplusShutdown(token);
                return Err("Failed to load font family");
            }

            let mut generic_fmt = null_mut();
            let mut string_format = null_mut();
            // Note: GdipStringFormatGetGenericTypographic returns a GDI+ shared singleton
            // that must not be freed; we clone it and only delete our clone in Drop.
            if GdipStringFormatGetGenericTypographic(&mut generic_fmt) == 0
                && !generic_fmt.is_null()
            {
                let _ = GdipCloneStringFormat(generic_fmt, &mut string_format);
                if !string_format.is_null() {
                    let _ = GdipSetStringFormatFlags(
                        string_format,
                        StringFormatFlagsMeasureTrailingSpaces | StringFormatFlagsNoWrap,
                    );
                }
            }

            let screen_dc = GetDC(null_mut());
            let measure_dc = CreateCompatibleDC(screen_dc);
            ReleaseDC(null_mut(), screen_dc);

            Ok(Self {
                gdip_token: token,
                font_family,
                string_format,
                measure_dc,
                surfaces: HashMap::with_capacity(6),
                font_cache: HashMap::with_capacity(8),
                pc_name: get_computer_name(),
            })
        }
    }

    pub fn release_surface(&mut self, hwnd: HWND) {
        if !hwnd.is_null() {
            self.surfaces.remove(&(hwnd as usize));
        }
    }

    unsafe fn get_font(&mut self, size: f32, bold: bool) -> *mut GpFont {
        let key = ((size * 10.0).round().clamp(10.0, 2000.0) as u16, bold);
        if let Some(&f) = self.font_cache.get(&key) {
            return f;
        }
        let mut font = null_mut();
        let style = if bold { FontStyleBold } else { FontStyleRegular };
        GdipCreateFont(self.font_family, size, style, UnitPixel, &mut font);
        if !font.is_null() {
            if self.font_cache.len() > 24 {
                for &old in self.font_cache.values() {
                    GdipDeleteFont(old);
                }
                self.font_cache.clear();
            }
            self.font_cache.insert(key, font);
        }
        font
    }

    pub fn render_to_monitor(
        &mut self,
        hwnd: HWND,
        monitor: &DisplayMonitor,
        snap: &TelemetrySnapshot,
        cfg: &AppConfig,
        is_hovered: bool,
    ) -> Option<RECT> {
        unsafe {
            let dpi = if monitor.dpi == 0 { 96 } else { monitor.dpi };
            let dpi_scale = dpi as f32 / 96.0;
            let user_scale = (cfg.ui_scale_pct.clamp(75, 250) as f32) / 100.0;
            let scale = dpi_scale * user_scale;

            let groups = build_groups(snap, cfg, &self.pc_name);

            // Title bar height calculation: cap to title bar at 100% scale,
            // allow growing larger freely when the user chooses a higher scale.
            let caption_h = GetSystemMetrics(SM_CYCAPTION)
                + GetSystemMetrics(SM_CYFRAME)
                + GetSystemMetrics(SM_CXPADDEDBORDER);
            let titlebar_h = if caption_h > 16 {
                caption_h as f32
            } else {
                30.0 * dpi_scale
            };
            let pill_h = if cfg.ui_scale_pct == 100 {
                (24.0 * dpi_scale).min((titlebar_h - 3.0 * dpi_scale).max(18.0 * dpi_scale))
            } else {
                (24.0 * scale).max(16.0 * dpi_scale)
            };
            let height = pill_h.round() as i32;

            let font_size = (11.5 * scale).min(pill_h * 0.56);
            let font_reg = self.get_font(font_size, false);
            let font_bold = self.get_font(font_size, true);
            if font_reg.is_null() || font_bold.is_null() {
                return None;
            }

            let screen_dc = GetDC(null_mut());
            let mem_dc = self.measure_dc;

            // Measure fixed slot widths from constant max-width templates so the pill never resizes
            let pad_x = 10.0 * scale;
            let divider_pad = 8.0 * scale;
            let bar_gap = 6.0 * scale;
            let bar_w = if cfg.compact { 26.0 * scale } else { 36.0 * scale };
            let bar_h = (6.0 * scale).min((height as f32) * 0.34);

            let mut measured_groups: Vec<(f32, f32, Option<f32>, Vec<(Vec<u16>, f32, ARGB, bool)>)> =
                Vec::with_capacity(groups.len());

            let mut total_w = pad_x * 2.0;
            {
                let mut tmp_g = null_mut();
                if GdipCreateFromHDC(mem_dc, &mut tmp_g) == 0 && !tmp_g.is_null() {
                    GdipSetTextRenderingHint(tmp_g, TextRenderingHintAntiAliasGridFit);
                    let layout = RectF {
                        X: 0.0,
                        Y: 0.0,
                        Width: 2000.0,
                        Height: pill_h,
                    };
                    for (gi, g) in groups.iter().enumerate() {
                        if gi > 0 {
                            total_w += divider_pad * 2.0 + 1.0 * scale;
                        }
                        let tmpl_wtext: Vec<u16> = g.template.encode_utf16().collect();
                        let mut tmpl_box = RectF::default();
                        GdipMeasureString(
                            tmp_g,
                            tmpl_wtext.as_ptr(),
                            tmpl_wtext.len() as i32,
                            font_bold,
                            &layout,
                            self.string_format,
                            &mut tmpl_box,
                            null_mut(),
                            null_mut(),
                        );
                        let text_slot_w = tmpl_box.Width.ceil();
                        let slot_w = if g.bar_pct.is_some() {
                            text_slot_w + bar_gap + bar_w
                        } else {
                            text_slot_w
                        };

                        let mut spans_out = Vec::with_capacity(g.spans.len());
                        for s in &g.spans {
                            let wtext: Vec<u16> = s.text.encode_utf16().collect();
                            let font = if s.bold { font_bold } else { font_reg };
                            let mut bbox = RectF::default();
                            GdipMeasureString(
                                tmp_g,
                                wtext.as_ptr(),
                                wtext.len() as i32,
                                font,
                                &layout,
                                self.string_format,
                                &mut bbox,
                                null_mut(),
                                null_mut(),
                            );
                            spans_out.push((wtext, bbox.Width, s.color, s.bold));
                        }
                        total_w += slot_w;
                        measured_groups.push((slot_w, text_slot_w, g.bar_pct, spans_out));
                    }
                    GdipDeleteGraphics(tmp_g);
                }
            }

            let width = total_w.ceil() as i32;
            let Some(draw_dc) = self
                .surfaces
                .entry(hwnd as usize)
                .or_insert_with(CachedSurface::new)
                .ensure(screen_dc, width, height)
            else {
                ReleaseDC(null_mut(), screen_dc);
                return None;
            };

            // Render with GDI+
            let mut g = null_mut();
            if GdipCreateFromHDC(draw_dc, &mut g) == 0 && !g.is_null() {
                GdipSetSmoothingMode(g, SmoothingModeAntiAlias);
                GdipSetTextRenderingHint(g, TextRenderingHintAntiAliasGridFit);
                GdipGraphicsClear(g, 0x0000_0000);

                // Rounded pill background
                let radius = (6.0 * scale).min((height as f32) * 0.45);
                let path = create_rounded_rect(
                    0.5,
                    0.5,
                    (width as f32) - 1.0,
                    (height as f32) - 1.0,
                    radius,
                );
                if !path.is_null() {
                    let mut bg_brush = null_mut();
                    GdipCreateSolidFill(argb(cfg.opacity, 15, 18, 25), &mut bg_brush);
                    if !bg_brush.is_null() {
                        GdipFillPath(g, bg_brush, path);
                        GdipDeleteBrush(bg_brush);
                    }

                    let mut border_pen = null_mut();
                    GdipCreatePen1(argb(42, 255, 255, 255), 1.0, UnitPixel, &mut border_pen);
                    if !border_pen.is_null() {
                        GdipDrawPath(g, border_pen, path);
                        GdipDeletePen(border_pen);
                    }
                    GdipDeletePath(path);
                }

                // Draw text groups and dividers
                let mut divider_pen = null_mut();
                GdipCreatePen1(argb(45, 255, 255, 255), 1.0, UnitPixel, &mut divider_pen);

                let text_y = ((height as f32) - font_size * 1.22) * 0.5;
                let mut x = pad_x;

                for (gi, (slot_w, text_slot_w, bar_pct, spans)) in
                    measured_groups.iter().enumerate()
                {
                    if gi > 0 {
                        x += divider_pad;
                        if !divider_pen.is_null() {
                            let div_top = 5.0 * scale;
                            let div_bot = (height as f32) - 5.0 * scale;
                            GdipDrawLine(g, divider_pen, x, div_top, x, div_bot);
                        }
                        x += 1.0 * scale + divider_pad;
                    }

                    let mut sx = x;
                    for (wtext, w, color, bold) in spans {
                        let mut brush = null_mut();
                        GdipCreateSolidFill(*color, &mut brush);
                        if !brush.is_null() {
                            let font = if *bold { font_bold } else { font_reg };
                            let rect = RectF {
                                X: sx,
                                Y: text_y,
                                Width: *w + 4.0,
                                Height: height as f32,
                            };
                            GdipDrawString(
                                g,
                                wtext.as_ptr(),
                                wtext.len() as i32,
                                font,
                                &rect,
                                self.string_format,
                                brush,
                            );
                            GdipDeleteBrush(brush);
                        }
                        sx += *w;
                    }

                    if let Some(pct) = *bar_pct {
                        let bx = x + *text_slot_w + bar_gap;
                        let by = ((height as f32) - bar_h) * 0.5;
                        draw_progress_bar(g, bx, by, bar_w, bar_h, pct);
                    }

                    x += *slot_w;
                }

                if !divider_pen.is_null() {
                    GdipDeletePen(divider_pen);
                }
                GdipDeleteGraphics(g);
            }

            // Position at top-right of the target monitor, avoiding Min/Max/Close buttons
            let mon_right = monitor.rect.right;
            let mon_top = monitor.rect.top;
            let right_offset = (cfg.right_offset_px as f32 * dpi_scale).round() as i32;
            let pos_x = (mon_right - right_offset - width).max(monitor.rect.left);
            let pos_y = if (height as f32) <= titlebar_h {
                mon_top + (((titlebar_h - height as f32) * 0.5).max(2.0 * dpi_scale)).round() as i32
            } else {
                mon_top + (3.0 * dpi_scale).round() as i32
            };

            let dst_pt = POINT { x: pos_x, y: pos_y };
            let win_sz = SIZE {
                cx: width,
                cy: height,
            };
            let src_pt = POINT { x: 0, y: 0 };
            let blend = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER,
                BlendFlags: 0,
                SourceConstantAlpha: 255,
                AlphaFormat: AC_SRC_ALPHA,
            };

            UpdateLayeredWindow(
                hwnd,
                screen_dc,
                &dst_pt,
                &win_sz,
                draw_dc,
                &src_pt,
                0,
                &blend,
                ULW_ALPHA,
            );

            // Keep topmost without stealing focus (only when not hidden by hover)
            if cfg.visible && !is_hovered {
                SetWindowPos(
                    hwnd,
                    HWND_TOPMOST,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                );
            }

            ReleaseDC(null_mut(), screen_dc);

            Some(RECT {
                left: pos_x,
                top: pos_y,
                right: pos_x + width,
                bottom: pos_y + height,
            })
        }
    }

    pub fn render_graph_to_monitor(
        &mut self,
        hwnd: HWND,
        monitor: &DisplayMonitor,
        overlay_rect: RECT,
        history: &TelemetryHistory,
        sys_info: Option<&SystemInfoSnapshot>,
        cfg: &AppConfig,
    ) -> Option<RECT> {
        unsafe {
            let dpi = if monitor.dpi == 0 { 96 } else { monitor.dpi };
            let scale = (dpi as f32 / 96.0) * (cfg.ui_scale_pct.clamp(75, 250) as f32 / 100.0);

            let ov_w = overlay_rect.right - overlay_rect.left;
            let has_row1 = cfg.show_graph
                && (cfg.graph_cpu || cfg.graph_ram || cfg.graph_gpu || cfg.graph_vram);
            let has_row2 = cfg.show_graph
                && (cfg.graph_net_in
                    || cfg.graph_net_out
                    || cfg.graph_disk_read
                    || cfg.graph_disk_write);
            let has_info = cfg.show_info_card && sys_info.is_some();
            let graph_rows = usize::from(has_row1) + usize::from(has_row2);
            if graph_rows == 0 && !has_info {
                return None;
            }

            let width = if cfg.graph_separate && !has_info {
                ov_w.max((160.0 * scale).round() as i32)
            } else {
                ov_w.max((360.0 * scale).round() as i32)
            };
            let row_h = (84.0 * scale).round() as i32;
            let info_h = (46.0 * scale).round() as i32;
            let row_gap = (6.0 * scale).round() as i32;

            let mut height = 0i32;
            if graph_rows > 0 {
                height += row_h * (graph_rows as i32) + row_gap * ((graph_rows as i32) - 1);
            }
            if has_info {
                if height > 0 {
                    height += row_gap;
                }
                height += info_h;
            }
            if width <= 0 || height <= 0 {
                return None;
            }

            let font_size = (9.5 * scale).max(8.0);
            let font_reg = self.get_font(font_size, false);
            let font_bold = self.get_font(font_size, true);
            if font_reg.is_null() || font_bold.is_null() {
                return None;
            }

            let screen_dc = GetDC(null_mut());
            let Some(mem_dc) = self
                .surfaces
                .entry(hwnd as usize)
                .or_insert_with(CachedSurface::new)
                .ensure(screen_dc, width, height)
            else {
                ReleaseDC(null_mut(), screen_dc);
                return None;
            };

            let mut g = null_mut();
            if GdipCreateFromHDC(mem_dc, &mut g) == 0 && !g.is_null() {
                GdipSetSmoothingMode(g, SmoothingModeAntiAlias);
                GdipSetTextRenderingHint(g, TextRenderingHintAntiAliasGridFit);
                GdipGraphicsClear(g, 0x0000_0000);

                type RateExtractor = fn(&UsageSample) -> f64;
                enum PctSource {
                    Cpu,
                    Ram,
                    Gpu(usize),
                    Vram(usize),
                }
                impl PctSource {
                    fn get(&self, s: &UsageSample) -> Option<f32> {
                        match *self {
                            PctSource::Cpu => Some(s.cpu_pct),
                            PctSource::Ram => Some(s.ram_pct),
                            PctSource::Gpu(idx) => s
                                .gpus
                                .get(idx)
                                .map(|g| g.0)
                                .unwrap_or(if idx == 0 { s.gpu_pct } else { None }),
                            PctSource::Vram(idx) => s
                                .gpus
                                .get(idx)
                                .map(|g| g.1)
                                .unwrap_or(if idx == 0 { s.vram_pct } else { None }),
                        }
                    }
                }
                struct PctSeries {
                    name: String,
                    rgb: (u8, u8, u8),
                    source: PctSource,
                }
                struct RateSeries {
                    name: &'static str,
                    rgb: (u8, u8, u8),
                    min_scale_bps: f64,
                    extract: RateExtractor,
                }

                let latest = history.latest().cloned().unwrap_or_default();
                let gpu_count = latest.gpus.len().max(1);
                let selected_gpu_indices: Vec<usize> = match cfg.gpu_selection {
                    GpuSelection::All => (0..gpu_count).collect(),
                    GpuSelection::Single(idx) => {
                        if idx < gpu_count {
                            vec![idx]
                        } else {
                            vec![0]
                        }
                    }
                };
                let multi_gpu = selected_gpu_indices.len() > 1;
                let gpu_palette: [(u8, u8, u8); 4] = [
                    (251, 191, 36), // Amber Gold
                    (248, 113, 113), // Coral Red
                    (163, 230, 53), // Lime
                    (244, 114, 182), // Pink
                ];
                let vram_palette: [(u8, u8, u8); 4] = [
                    (192, 132, 252), // Soft Violet
                    (129, 140, 248), // Indigo
                    (232, 121, 249), // Fuchsia
                    (56, 189, 248),  // Sky Cyan
                ];

                let mut row1_series: Vec<PctSeries> = Vec::with_capacity(8);
                if has_row1 {
                    if cfg.graph_cpu {
                        row1_series.push(PctSeries {
                            name: "CPU".to_string(),
                            rgb: (56, 189, 248), // Sky Cyan
                            source: PctSource::Cpu,
                        });
                    }
                    if cfg.graph_ram {
                        row1_series.push(PctSeries {
                            name: "RAM".to_string(),
                            rgb: (74, 222, 128), // Emerald Green
                            source: PctSource::Ram,
                        });
                    }
                    if cfg.graph_gpu {
                        for &gi in &selected_gpu_indices {
                            row1_series.push(PctSeries {
                                name: if multi_gpu {
                                    format!("G{}", gi)
                                } else {
                                    "GPU".to_string()
                                },
                                rgb: gpu_palette[gi % gpu_palette.len()],
                                source: PctSource::Gpu(gi),
                            });
                        }
                    }
                    if cfg.graph_vram {
                        for &gi in &selected_gpu_indices {
                            row1_series.push(PctSeries {
                                name: if multi_gpu {
                                    format!("V{}", gi)
                                } else {
                                    "VRAM".to_string()
                                },
                                rgb: vram_palette[gi % vram_palette.len()],
                                source: PctSource::Vram(gi),
                            });
                        }
                    }
                }

                let mut row2_series: Vec<RateSeries> = Vec::with_capacity(4);
                if has_row2 {
                    if cfg.graph_net_in {
                        row2_series.push(RateSeries {
                            name: "NET ↓",
                            rgb: (45, 212, 191), // Bright Teal
                            min_scale_bps: 64.0 * 1024.0,
                            extract: |s| s.net_rx_bps,
                        });
                    }
                    if cfg.graph_net_out {
                        row2_series.push(RateSeries {
                            name: "NET ↑",
                            rgb: (251, 113, 133), // Rose Pink
                            min_scale_bps: 64.0 * 1024.0,
                            extract: |s| s.net_tx_bps,
                        });
                    }
                    if cfg.graph_disk_read {
                        row2_series.push(RateSeries {
                            name: "DSK R",
                            rgb: (96, 165, 250), // Cornflower Blue
                            min_scale_bps: 1024.0 * 1024.0,
                            extract: |s| s.disk_read_bps,
                        });
                    }
                    if cfg.graph_disk_write {
                        row2_series.push(RateSeries {
                            name: "DSK W",
                            rgb: (251, 146, 60), // Warm Orange
                            min_scale_bps: 1024.0 * 1024.0,
                            extract: |s| s.disk_write_bps,
                        });
                    }
                }

                let radius = 6.0 * scale;
                let layout = RectF {
                    X: 0.0,
                    Y: 0.0,
                    Width: 400.0,
                    Height: 24.0 * scale,
                };

                let draw_card_frame = |x: f32, y: f32, w: f32, h: f32| {
                    let bg_path = create_rounded_rect(x + 0.5, y + 0.5, w - 1.0, h - 1.0, radius);
                    if !bg_path.is_null() {
                        let mut bg_brush = null_mut();
                        GdipCreateSolidFill(argb(cfg.opacity, 15, 18, 25), &mut bg_brush);
                        if !bg_brush.is_null() {
                            GdipFillPath(g, bg_brush, bg_path);
                            GdipDeleteBrush(bg_brush);
                        }
                        let mut border_pen = null_mut();
                        GdipCreatePen1(argb(42, 255, 255, 255), 1.0, UnitPixel, &mut border_pen);
                        if !border_pen.is_null() {
                            GdipDrawPath(g, border_pen, bg_path);
                            GdipDeletePen(border_pen);
                        }
                        GdipDeletePath(bg_path);
                    }
                };

                let draw_plot_backdrop = |plot_left: f32, plot_top: f32, plot_w: f32, plot_h: f32| {
                    let plot_path =
                        create_rounded_rect(plot_left, plot_top, plot_w, plot_h, 3.0 * scale);
                    if !plot_path.is_null() {
                        let mut plot_bg = null_mut();
                        GdipCreateSolidFill(argb(65, 5, 8, 14), &mut plot_bg);
                        if !plot_bg.is_null() {
                            GdipFillPath(g, plot_bg, plot_path);
                            GdipDeleteBrush(plot_bg);
                        }
                        GdipDeletePath(plot_path);
                    }

                    let plot_right = plot_left + plot_w;
                    let plot_bot = plot_top + plot_h;
                    let mut grid_pen = null_mut();
                    GdipCreatePen1(argb(26, 255, 255, 255), 1.0, UnitPixel, &mut grid_pen);
                    if !grid_pen.is_null() {
                        for pct in [25.0f32, 50.0, 75.0] {
                            let gy = plot_bot - (pct / 100.0) * plot_h;
                            GdipDrawLine(g, grid_pen, plot_left + 1.0, gy, plot_right - 1.0, gy);
                        }
                        GdipDeletePen(grid_pen);
                    }
                };

                let draw_norm_series = |plot_left: f32,
                                        plot_top: f32,
                                        plot_w: f32,
                                        plot_h: f32,
                                        rgb: (u8, u8, u8),
                                        norm_fn: &dyn Fn(&UsageSample) -> Option<f32>,
                                        fill_solid: bool| {
                    let len = history.samples.len();
                    if len < 2 {
                        return;
                    }
                    let plot_right = plot_left + plot_w;
                    let plot_bot = plot_top + plot_h;
                    let denom = (GRAPH_HISTORY_LEN - 1) as f32;

                    let mut segments: Vec<Vec<(f32, f32)>> = Vec::new();
                    let mut cur_seg: Vec<(f32, f32)> = Vec::new();
                    for (i, sample) in history.samples.iter().enumerate() {
                        let x = plot_right - ((len - 1 - i) as f32 / denom) * plot_w;
                        if let Some(norm) = norm_fn(sample) {
                            let y = plot_bot - norm.clamp(0.0, 1.0) * plot_h;
                            cur_seg.push((x, y));
                        } else if !cur_seg.is_empty() {
                            segments.push(std::mem::take(&mut cur_seg));
                        }
                    }
                    if !cur_seg.is_empty() {
                        segments.push(cur_seg);
                    }

                    let line_color = argb(255, rgb.0, rgb.1, rgb.2);
                    let fill_color = argb(190, rgb.0, rgb.1, rgb.2);

                    if fill_solid {
                        let mut fill_brush = null_mut();
                        GdipCreateSolidFill(fill_color, &mut fill_brush);
                        if !fill_brush.is_null() {
                            for seg in &segments {
                                if seg.len() < 2 {
                                    continue;
                                }
                                let mut path = null_mut();
                                if GdipCreatePath(FillModeAlternate, &mut path) == 0
                                    && !path.is_null()
                                {
                                    let first = seg[0];
                                    let last = seg[seg.len() - 1];
                                    GdipAddPathLine(path, first.0, plot_bot, first.0, first.1);
                                    for pair in seg.windows(2) {
                                        GdipAddPathLine(
                                            path, pair[0].0, pair[0].1, pair[1].0, pair[1].1,
                                        );
                                    }
                                    GdipAddPathLine(path, last.0, last.1, last.0, plot_bot);
                                    GdipClosePathFigure(path);
                                    GdipFillPath(g, fill_brush, path);
                                    GdipDeletePath(path);
                                }
                            }
                            GdipDeleteBrush(fill_brush);
                        }
                    }

                    let mut pen = null_mut();
                    GdipCreatePen1(line_color, 1.6 * scale, UnitPixel, &mut pen);
                    if !pen.is_null() {
                        for seg in &segments {
                            for pair in seg.windows(2) {
                                GdipDrawLine(g, pen, pair[0].0, pair[0].1, pair[1].0, pair[1].1);
                            }
                        }
                        GdipDeletePen(pen);
                    }
                };

                let draw_legend_text =
                    |lx: f32, legend_y: f32, txt: &str, rgb: (u8, u8, u8)| -> f32 {
                        let swatch_sz = 6.0 * scale;
                        let sw_y = legend_y + (font_size * 1.15 - swatch_sz) * 0.5;
                        let sw_path =
                            create_rounded_rect(lx, sw_y, swatch_sz, swatch_sz, 1.5 * scale);
                        if !sw_path.is_null() {
                            let mut sw_brush = null_mut();
                            GdipCreateSolidFill(argb(255, rgb.0, rgb.1, rgb.2), &mut sw_brush);
                            if !sw_brush.is_null() {
                                GdipFillPath(g, sw_brush, sw_path);
                                GdipDeleteBrush(sw_brush);
                            }
                            GdipDeletePath(sw_path);
                        }
                        let tx = lx + swatch_sz + 4.0 * scale;
                        let wtxt: Vec<u16> = txt.encode_utf16().collect();
                        let mut bbox = RectF::default();
                        GdipMeasureString(
                            g,
                            wtxt.as_ptr(),
                            wtxt.len() as i32,
                            font_bold,
                            &layout,
                            self.string_format,
                            &mut bbox,
                            null_mut(),
                            null_mut(),
                        );
                        let mut txt_brush = null_mut();
                        GdipCreateSolidFill(argb(235, 226, 232, 240), &mut txt_brush);
                        if !txt_brush.is_null() {
                            let rect = RectF {
                                X: tx,
                                Y: legend_y,
                                Width: bbox.Width + 4.0,
                                Height: 20.0 * scale,
                            };
                            GdipDrawString(
                                g,
                                wtxt.as_ptr(),
                                wtxt.len() as i32,
                                font_bold,
                                &rect,
                                self.string_format,
                                txt_brush,
                            );
                            GdipDeleteBrush(txt_brush);
                        }
                        tx + bbox.Width
                    };

                let row_h_f = row_h as f32;
                let row_gap_f = row_gap as f32;
                let mut cur_y = 0.0f32;

                // Row 1: CPU / RAM / GPU / VRAM (0..100%)
                if !row1_series.is_empty() {
                    if cfg.graph_separate {
                        let n = row1_series.len();
                        let card_gap = 6.0 * scale;
                        let card_w = ((width as f32) - card_gap * (n as f32 - 1.0)) / (n as f32);
                        let pad_x = 8.0 * scale;
                        let legend_y = cur_y + 4.0 * scale;
                        let plot_top = cur_y + 20.0 * scale;
                        let plot_h = (row_h_f - 27.0 * scale).max(1.0);

                        for (idx, s) in row1_series.iter().enumerate() {
                            let cx = idx as f32 * (card_w + card_gap);
                            draw_card_frame(cx, cur_y, card_w, row_h_f);
                            let txt = match s.source.get(&latest) {
                                Some(v) => format!("{} {:>3.0}%", s.name, v),
                                None => format!("{}  --%", s.name),
                            };
                            draw_legend_text(cx + pad_x, legend_y, &txt, s.rgb);

                            let plot_left = cx + pad_x;
                            let plot_w = (card_w - pad_x * 2.0).max(1.0);
                            draw_plot_backdrop(plot_left, plot_top, plot_w, plot_h);
                            draw_norm_series(
                                plot_left,
                                plot_top,
                                plot_w,
                                plot_h,
                                s.rgb,
                                &|sm| s.source.get(sm).map(|v| v / 100.0),
                                true,
                            );
                        }
                    } else {
                        draw_card_frame(0.0, cur_y, width as f32, row_h_f);
                        let pad_x = 10.0 * scale;
                        let legend_y = cur_y + 4.0 * scale;
                        let mut lx = pad_x;
                        for s in &row1_series {
                            let txt = match s.source.get(&latest) {
                                Some(v) => format!("{} {:>3.0}%", s.name, v),
                                None => format!("{}  --%", s.name),
                            };
                            let end_x = draw_legend_text(lx, legend_y, &txt, s.rgb);
                            lx = end_x + 12.0 * scale;
                        }

                        let plot_left = pad_x;
                        let plot_w = ((width as f32) - pad_x * 2.0).max(1.0);
                        let plot_top = cur_y + 20.0 * scale;
                        let plot_h = (row_h_f - 27.0 * scale).max(1.0);
                        draw_plot_backdrop(plot_left, plot_top, plot_w, plot_h);

                        for s in row1_series.iter().rev() {
                            draw_norm_series(
                                plot_left,
                                plot_top,
                                plot_w,
                                plot_h,
                                s.rgb,
                                &|sm| s.source.get(sm).map(|v| v / 100.0),
                                false,
                            );
                        }
                    }
                    cur_y += row_h_f + row_gap_f;
                }

                // Row 2: Network In / Network Out / Disk Read / Disk Write (auto-scaled throughput)
                if !row2_series.is_empty() {
                    if cfg.graph_separate {
                        let n = row2_series.len();
                        let card_gap = 6.0 * scale;
                        let card_w = ((width as f32) - card_gap * (n as f32 - 1.0)) / (n as f32);
                        let pad_x = 8.0 * scale;
                        let legend_y = cur_y + 4.0 * scale;
                        let plot_top = cur_y + 20.0 * scale;
                        let plot_h = (row_h_f - 27.0 * scale).max(1.0);

                        for (idx, s) in row2_series.iter().enumerate() {
                            let cx = idx as f32 * (card_w + card_gap);
                            draw_card_frame(cx, cur_y, card_w, row_h_f);
                            let cur_val = (s.extract)(&latest);
                            let txt = format!("{} {}", s.name, format_rate_compact(cur_val));
                            draw_legend_text(cx + pad_x, legend_y, &txt, s.rgb);

                            let peak = history
                                .samples
                                .iter()
                                .map(|sm| (s.extract)(sm))
                                .fold(0.0f64, f64::max);
                            let max_bps = (peak * 1.15).max(s.min_scale_bps);

                            let plot_left = cx + pad_x;
                            let plot_w = (card_w - pad_x * 2.0).max(1.0);
                            draw_plot_backdrop(plot_left, plot_top, plot_w, plot_h);
                            let ext = s.extract;
                            draw_norm_series(
                                plot_left,
                                plot_top,
                                plot_w,
                                plot_h,
                                s.rgb,
                                &move |sm| Some((ext(sm) / max_bps) as f32),
                                true,
                            );
                        }
                    } else {
                        draw_card_frame(0.0, cur_y, width as f32, row_h_f);
                        let pad_x = 10.0 * scale;
                        let legend_y = cur_y + 4.0 * scale;
                        let mut lx = pad_x;
                        let mut shared_peak = 0.0f64;
                        let mut shared_floor: f64 = 64.0 * 1024.0;
                        for s in &row2_series {
                            let cur_val = (s.extract)(&latest);
                            let txt = format!("{} {}", s.name, format_rate_compact(cur_val));
                            let end_x = draw_legend_text(lx, legend_y, &txt, s.rgb);
                            lx = end_x + 12.0 * scale;

                            shared_floor = shared_floor.max(s.min_scale_bps);
                            for sm in &history.samples {
                                shared_peak = shared_peak.max((s.extract)(sm));
                            }
                        }
                        let max_bps = (shared_peak * 1.15).max(shared_floor);

                        let plot_left = pad_x;
                        let plot_w = ((width as f32) - pad_x * 2.0).max(1.0);
                        let plot_top = cur_y + 20.0 * scale;
                        let plot_h = (row_h_f - 27.0 * scale).max(1.0);
                        draw_plot_backdrop(plot_left, plot_top, plot_w, plot_h);

                        for s in row2_series.iter().rev() {
                            let ext = s.extract;
                            draw_norm_series(
                                plot_left,
                                plot_top,
                                plot_w,
                                plot_h,
                                s.rgb,
                                &move |sm| Some((ext(sm) / max_bps) as f32),
                                false,
                            );
                        }
                    }
                    cur_y += row_h_f + row_gap_f;
                }

                // System Info Card (Time, Uptime, IP, TCP Connections, Tasks, Threads, Handles, Commit, C: Free)
                if let Some(info) = sys_info.filter(|_| has_info) {
                    let card_h_f = info_h as f32;
                    draw_card_frame(0.0, cur_y, width as f32, card_h_f);

                    let label_col = argb(255, 148, 163, 184); // slate-400
                    let val_col = argb(255, 241, 245, 249); // slate-100
                    let cyan_col = argb(255, 56, 189, 248);
                    let green_col = argb(255, 74, 222, 128);
                    let amber_col = argb(255, 251, 191, 36);

                    let mut div_pen = null_mut();
                    GdipCreatePen1(argb(38, 255, 255, 255), 1.0, UnitPixel, &mut div_pen);

                    let draw_kv_row = |ry: f32, items: &[(&str, String, ARGB)]| {
                        let pad_x = 10.0 * scale;
                        let div_pad = 8.0 * scale;
                        let max_x = (width as f32) - pad_x;
                        let mut rx = pad_x;

                        for (idx, (lbl, val, vcol)) in items.iter().enumerate() {
                            if idx > 0 {
                                rx += div_pad;
                                if rx >= max_x - 20.0 * scale {
                                    break;
                                }
                                if !div_pen.is_null() {
                                    GdipDrawLine(
                                        g,
                                        div_pen,
                                        rx,
                                        ry + 2.0 * scale,
                                        rx,
                                        ry + font_size * 1.15,
                                    );
                                }
                                rx += 1.0 * scale + div_pad;
                            }

                            let lbl_s = format!("{} ", lbl);
                            let w_lbl: Vec<u16> = lbl_s.encode_utf16().collect();
                            let w_val: Vec<u16> = val.encode_utf16().collect();
                            let mut b_lbl = RectF::default();
                            let mut b_val = RectF::default();
                            GdipMeasureString(
                                g,
                                w_lbl.as_ptr(),
                                w_lbl.len() as i32,
                                font_reg,
                                &layout,
                                self.string_format,
                                &mut b_lbl,
                                null_mut(),
                                null_mut(),
                            );
                            GdipMeasureString(
                                g,
                                w_val.as_ptr(),
                                w_val.len() as i32,
                                font_bold,
                                &layout,
                                self.string_format,
                                &mut b_val,
                                null_mut(),
                                null_mut(),
                            );
                            if rx + b_lbl.Width + b_val.Width > max_x && idx > 0 {
                                break;
                            }

                            let mut lb = null_mut();
                            GdipCreateSolidFill(label_col, &mut lb);
                            if !lb.is_null() {
                                let r = RectF {
                                    X: rx,
                                    Y: ry,
                                    Width: b_lbl.Width + 4.0,
                                    Height: 18.0 * scale,
                                };
                                GdipDrawString(
                                    g,
                                    w_lbl.as_ptr(),
                                    w_lbl.len() as i32,
                                    font_reg,
                                    &r,
                                    self.string_format,
                                    lb,
                                );
                                GdipDeleteBrush(lb);
                            }
                            rx += b_lbl.Width;

                            let mut vb = null_mut();
                            GdipCreateSolidFill(*vcol, &mut vb);
                            if !vb.is_null() {
                                let r = RectF {
                                    X: rx,
                                    Y: ry,
                                    Width: b_val.Width + 4.0,
                                    Height: 18.0 * scale,
                                };
                                GdipDrawString(
                                    g,
                                    w_val.as_ptr(),
                                    w_val.len() as i32,
                                    font_bold,
                                    &r,
                                    self.string_format,
                                    vb,
                                );
                                GdipDeleteBrush(vb);
                            }
                            rx += b_val.Width;
                        }
                    };

                    let time_val = format!("{} ({})", info.time_str, info.date_str);
                    let up_val = format_uptime(info.uptime_secs);
                    let tcp_val = format!("{} est ({})", info.tcp_established, info.tcp_total);
                    let row_top = [
                        ("TIME", time_val, cyan_col),
                        ("UP", up_val, val_col),
                        ("IP", info.ip_addr.clone(), green_col),
                        ("TCP", tcp_val, val_col),
                    ];

                    let handles_val = if info.handle_count >= 1000 {
                        format!("{:.1}k", info.handle_count as f64 / 1000.0)
                    } else {
                        info.handle_count.to_string()
                    };
                    let commit_val =
                        format!("{:.1}/{:.0}G", info.commit_used_gb, info.commit_limit_gb);
                    let c_val = match info.c_free_gb {
                        Some(f) if f >= 1000.0 => format!("{:.2}T free", f / 1024.0),
                        Some(f) => format!("{:.0}G free", f),
                        None => "--".to_string(),
                    };
                    let c_col = match info.c_free_gb {
                        Some(f) if f < 30.0 => amber_col,
                        _ => val_col,
                    };
                    let row_bot = [
                        ("TASKS", info.process_count.to_string(), val_col),
                        ("THREADS", info.thread_count.to_string(), val_col),
                        ("HANDLES", handles_val, val_col),
                        ("COMMIT", commit_val, val_col),
                        ("C:", c_val, c_col),
                    ];

                    let row1_y = cur_y + 6.0 * scale;
                    let row2_y = cur_y + 25.0 * scale;
                    draw_kv_row(row1_y, &row_top);
                    draw_kv_row(row2_y, &row_bot);

                    if !div_pen.is_null() {
                        GdipDeletePen(div_pen);
                    }
                }

                GdipDeleteGraphics(g);
            }

            let gap = (4.0 * scale).round() as i32;
            let pos_x = (overlay_rect.right - width).max(monitor.rect.left);
            let pos_y = overlay_rect.bottom + gap;

            let dst_pt = POINT { x: pos_x, y: pos_y };
            let win_sz = SIZE {
                cx: width,
                cy: height,
            };
            let src_pt = POINT { x: 0, y: 0 };
            let blend = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER,
                BlendFlags: 0,
                SourceConstantAlpha: 255,
                AlphaFormat: AC_SRC_ALPHA,
            };

            UpdateLayeredWindow(
                hwnd,
                screen_dc,
                &dst_pt,
                &win_sz,
                mem_dc,
                &src_pt,
                0,
                &blend,
                ULW_ALPHA,
            );

            let insert_after = if cfg.graph_always_on_top {
                HWND_TOPMOST
            } else {
                HWND_BOTTOM
            };
            SetWindowPos(
                hwnd,
                insert_after,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            );

            ReleaseDC(null_mut(), screen_dc);

            Some(RECT {
                left: pos_x,
                top: pos_y,
                right: pos_x + width,
                bottom: pos_y + height,
            })
        }
    }

    pub fn render_drives_to_monitor(
        &mut self,
        hwnd: HWND,
        monitor: &DisplayMonitor,
        anchor_rect: RECT,
        drives: &[DriveInfo],
        cfg: &AppConfig,
    ) -> Vec<(RECT, String)> {
        let mut hitboxes = Vec::new();
        if drives.is_empty() {
            return hitboxes;
        }

        unsafe {
            let dpi = if monitor.dpi == 0 { 96 } else { monitor.dpi };
            let scale = (dpi as f32 / 96.0) * (cfg.ui_scale_pct.clamp(75, 250) as f32 / 100.0);

            let font_bold_sz = (10.0 * scale).max(8.5);
            let font_sub_sz = (8.8 * scale).max(7.5);
            let font_bold = self.get_font(font_bold_sz, true);
            let font_sub = self.get_font(font_sub_sz, false);
            if font_bold.is_null() || font_sub.is_null() {
                return hitboxes;
            }

            let screen_dc = GetDC(null_mut());
            let mem_dc = self.measure_dc;

            let pad_x = 10.0 * scale;
            let pie_sz = 26.0 * scale;
            let pie_gap = 7.0 * scale;
            let slot_pad = 10.0 * scale;
            let div_w = 1.0 * scale;

            // Measure each drive slot width
            let mut slot_widths: Vec<(f32, String, String)> = Vec::with_capacity(drives.len());
            let mut content_w = pad_x * 2.0;
            {
                let mut tmp_g = null_mut();
                if GdipCreateFromHDC(mem_dc, &mut tmp_g) == 0 && !tmp_g.is_null() {
                    GdipSetTextRenderingHint(tmp_g, TextRenderingHintAntiAliasGridFit);
                    let layout = RectF {
                        X: 0.0,
                        Y: 0.0,
                        Width: 300.0,
                        Height: 24.0 * scale,
                    };
                    for (i, d) in drives.iter().enumerate() {
                        if i > 0 {
                            content_w += slot_pad * 2.0 + div_w;
                        }
                        let top_txt = format!("{}: {:>3.0}%", d.letter, d.used_pct);
                        let sub_txt = format!(
                            "{}/{}",
                            format_storage_gb(d.used_gb),
                            format_storage_gb(d.total_gb)
                        );
                        let w_top: Vec<u16> = top_txt.encode_utf16().collect();
                        let w_sub: Vec<u16> = sub_txt.encode_utf16().collect();
                        let mut b_top = RectF::default();
                        let mut b_sub = RectF::default();
                        GdipMeasureString(
                            tmp_g,
                            w_top.as_ptr(),
                            w_top.len() as i32,
                            font_bold,
                            &layout,
                            self.string_format,
                            &mut b_top,
                            null_mut(),
                            null_mut(),
                        );
                        GdipMeasureString(
                            tmp_g,
                            w_sub.as_ptr(),
                            w_sub.len() as i32,
                            font_sub,
                            &layout,
                            self.string_format,
                            &mut b_sub,
                            null_mut(),
                            null_mut(),
                        );
                        let text_w = b_top.Width.max(b_sub.Width).ceil();
                        let sw = pie_sz + pie_gap + text_w;
                        content_w += sw;
                        slot_widths.push((sw, top_txt, sub_txt));
                    }
                    GdipDeleteGraphics(tmp_g);
                }
            }

            let anchor_w = anchor_rect.right - anchor_rect.left;
            let mon_w = monitor.rect.right - monitor.rect.left;
            let width = (content_w.ceil() as i32).max(anchor_w).min(mon_w);
            let height = (42.0 * scale).round() as i32;
            let Some(draw_dc) = self
                .surfaces
                .entry(hwnd as usize)
                .or_insert_with(CachedSurface::new)
                .ensure(screen_dc, width, height)
            else {
                ReleaseDC(null_mut(), screen_dc);
                return hitboxes;
            };

            let mut g = null_mut();
            if GdipCreateFromHDC(draw_dc, &mut g) == 0 && !g.is_null() {
                GdipSetSmoothingMode(g, SmoothingModeAntiAlias);
                GdipSetTextRenderingHint(g, TextRenderingHintAntiAliasGridFit);
                GdipGraphicsClear(g, 0x0000_0000);

                // Rounded translucent bar matching overlay aesthetic
                let radius = 6.0 * scale;
                let bg_path = create_rounded_rect(
                    0.5,
                    0.5,
                    (width as f32) - 1.0,
                    (height as f32) - 1.0,
                    radius,
                );
                if !bg_path.is_null() {
                    let mut bg_brush = null_mut();
                    GdipCreateSolidFill(argb(cfg.opacity, 15, 18, 25), &mut bg_brush);
                    if !bg_brush.is_null() {
                        GdipFillPath(g, bg_brush, bg_path);
                        GdipDeleteBrush(bg_brush);
                    }
                    let mut border_pen = null_mut();
                    GdipCreatePen1(argb(42, 255, 255, 255), 1.0, UnitPixel, &mut border_pen);
                    if !border_pen.is_null() {
                        GdipDrawPath(g, border_pen, bg_path);
                        GdipDeletePen(border_pen);
                    }
                    GdipDeletePath(bg_path);
                }

                let mut div_pen = null_mut();
                GdipCreatePen1(argb(38, 255, 255, 255), 1.0, UnitPixel, &mut div_pen);
                let mut free_brush = null_mut();
                GdipCreateSolidFill(argb(185, 38, 46, 62), &mut free_brush);
                let mut ring_pen = null_mut();
                GdipCreatePen1(argb(65, 255, 255, 255), 1.0, UnitPixel, &mut ring_pen);
                let mut sub_brush = null_mut();
                GdipCreateSolidFill(argb(220, 148, 163, 184), &mut sub_brush);

                // Distribute extra space evenly across slots when bar stretches to anchor_w
                let n = drives.len();
                let extra = ((width as f32) - content_w).max(0.0);
                let extra_per_slot = if n > 0 { extra / (n as f32) } else { 0.0 };

                let mut x = pad_x;
                let pie_y = ((height as f32) - pie_sz) * 0.5;
                let top_y = 6.0 * scale;
                let sub_y = 22.0 * scale;

                for (i, (d, (sw, top_txt, sub_txt))) in
                    drives.iter().zip(slot_widths.iter()).enumerate()
                {
                    if i > 0 {
                        x += slot_pad;
                        if !div_pen.is_null() {
                            GdipDrawLine(
                                g,
                                div_pen,
                                x,
                                8.0 * scale,
                                x,
                                (height as f32) - 8.0 * scale,
                            );
                        }
                        x += div_w + slot_pad;
                    }

                    let slot_start = x;
                    let slot_total_w = *sw + extra_per_slot;

                    // Pie chart: background circle (free) + filled slice (used) starting at 12 o'clock
                    let pie_x = x;
                    if !free_brush.is_null() {
                        GdipFillEllipse(g, free_brush, pie_x, pie_y, pie_sz, pie_sz);
                    }
                    let slice_col = color_usage(d.used_pct);
                    let sweep = (d.used_pct.clamp(0.0, 100.0) / 100.0) * 360.0;
                    if sweep > 0.5 {
                        let mut slice_brush = null_mut();
                        GdipCreateSolidFill(slice_col, &mut slice_brush);
                        if !slice_brush.is_null() {
                            GdipFillPie(
                                g,
                                slice_brush,
                                pie_x,
                                pie_y,
                                pie_sz,
                                pie_sz,
                                -90.0,
                                sweep,
                            );
                            GdipDeleteBrush(slice_brush);
                        }
                    }
                    if !ring_pen.is_null() {
                        GdipDrawEllipse(g, ring_pen, pie_x, pie_y, pie_sz, pie_sz);
                    }

                    // Two-line drive text: "C:  62%" and "584G/931G"
                    let tx = pie_x + pie_sz + pie_gap;
                    let w_top: Vec<u16> = top_txt.encode_utf16().collect();
                    let w_sub: Vec<u16> = sub_txt.encode_utf16().collect();
                    let mut top_brush = null_mut();
                    GdipCreateSolidFill(argb(255, 241, 245, 249), &mut top_brush);
                    if !top_brush.is_null() {
                        let r = RectF {
                            X: tx,
                            Y: top_y,
                            Width: slot_total_w,
                            Height: 16.0 * scale,
                        };
                        GdipDrawString(
                            g,
                            w_top.as_ptr(),
                            w_top.len() as i32,
                            font_bold,
                            &r,
                            self.string_format,
                            top_brush,
                        );
                        GdipDeleteBrush(top_brush);
                    }
                    if !sub_brush.is_null() {
                        let r = RectF {
                            X: tx,
                            Y: sub_y,
                            Width: slot_total_w,
                            Height: 16.0 * scale,
                        };
                        GdipDrawString(
                            g,
                            w_sub.as_ptr(),
                            w_sub.len() as i32,
                            font_sub,
                            &r,
                            self.string_format,
                            sub_brush,
                        );
                    }

                    hitboxes.push((
                        RECT {
                            left: (slot_start - slot_pad * 0.5).max(0.0).round() as i32,
                            top: 0,
                            right: (slot_start + slot_total_w + slot_pad * 0.5)
                                .min(width as f32)
                                .round() as i32,
                            bottom: height,
                        },
                        d.root.clone(),
                    ));

                    x += slot_total_w;
                }

                if !div_pen.is_null() {
                    GdipDeletePen(div_pen);
                }
                if !free_brush.is_null() {
                    GdipDeleteBrush(free_brush);
                }
                if !ring_pen.is_null() {
                    GdipDeletePen(ring_pen);
                }
                if !sub_brush.is_null() {
                    GdipDeleteBrush(sub_brush);
                }
                GdipDeleteGraphics(g);
            }

            let gap = (6.0 * scale).round() as i32;
            let pos_x = (anchor_rect.right - width).max(monitor.rect.left);
            let pos_y = anchor_rect.bottom + gap;

            let dst_pt = POINT { x: pos_x, y: pos_y };
            let win_sz = SIZE {
                cx: width,
                cy: height,
            };
            let src_pt = POINT { x: 0, y: 0 };
            let blend = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER,
                BlendFlags: 0,
                SourceConstantAlpha: 255,
                AlphaFormat: AC_SRC_ALPHA,
            };

            UpdateLayeredWindow(
                hwnd,
                screen_dc,
                &dst_pt,
                &win_sz,
                draw_dc,
                &src_pt,
                0,
                &blend,
                ULW_ALPHA,
            );

            let insert_after = if cfg.graph_always_on_top {
                HWND_TOPMOST
            } else {
                HWND_BOTTOM
            };
            SetWindowPos(
                hwnd,
                insert_after,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            );

            ReleaseDC(null_mut(), screen_dc);
        }

        hitboxes
    }
}

impl Drop for OverlayRenderer {
    fn drop(&mut self) {
        self.surfaces.clear();
        unsafe {
            for &font in self.font_cache.values() {
                GdipDeleteFont(font);
            }
            self.font_cache.clear();
            if !self.measure_dc.is_null() {
                DeleteDC(self.measure_dc);
                self.measure_dc = null_mut();
            }
            if !self.string_format.is_null() {
                GdipDeleteStringFormat(self.string_format);
            }
            if !self.font_family.is_null() {
                GdipDeleteFontFamily(self.font_family);
            }
            GdiplusShutdown(self.gdip_token);
        }
    }
}

unsafe fn create_rounded_rect(x: f32, y: f32, w: f32, h: f32, r: f32) -> *mut GpPath {
    let mut path = null_mut();
    if GdipCreatePath(FillModeAlternate, &mut path) != 0 || path.is_null() {
        return null_mut();
    }
    let d = r * 2.0;
    GdipAddPathArc(path, x, y, d, d, 180.0, 90.0);
    GdipAddPathArc(path, x + w - d, y, d, d, 270.0, 90.0);
    GdipAddPathArc(path, x + w - d, y + h - d, d, d, 0.0, 90.0);
    GdipAddPathArc(path, x, y + h - d, d, d, 90.0, 90.0);
    GdipClosePathFigure(path);
    path
}

unsafe fn draw_progress_bar(
    g: *mut GpGraphics,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    pct: f32,
) {
    let pct = pct.clamp(0.0, 100.0);
    let r = (h * 0.45).max(1.0);

    // Track background
    let track = create_rounded_rect(x, y, w, h, r);
    if !track.is_null() {
        let mut bg = null_mut();
        GdipCreateSolidFill(argb(42, 255, 255, 255), &mut bg);
        if !bg.is_null() {
            GdipFillPath(g, bg, track);
            GdipDeleteBrush(bg);
        }
        GdipDeletePath(track);
    }

    // Filled portion
    let fill_w = (w * (pct / 100.0)).min(w);
    if fill_w >= 1.0 {
        let fill_r = r.min(fill_w * 0.5);
        let fill = create_rounded_rect(x, y, fill_w, h, fill_r);
        if !fill.is_null() {
            let mut fg = null_mut();
            GdipCreateSolidFill(color_bar(pct), &mut fg);
            if !fg.is_null() {
                GdipFillPath(g, fg, fill);
                GdipDeleteBrush(fg);
            }
            GdipDeletePath(fill);
        }
    }
}

fn color_bar(pct: f32) -> ARGB {
    if pct >= 90.0 {
        argb(245, 248, 113, 113) // coral red
    } else if pct >= 75.0 {
        argb(245, 251, 191, 36) // amber
    } else {
        argb(235, 56, 189, 248) // sky cyan
    }
}

fn color_usage(pct: f32) -> ARGB {
    if pct >= 90.0 {
        argb(255, 248, 113, 113) // coral red
    } else if pct >= 75.0 {
        argb(255, 251, 191, 36) // amber
    } else {
        argb(255, 241, 245, 249) // crisp off-white
    }
}

fn color_temp(temp_c: Option<f32>) -> ARGB {
    match temp_c {
        None => argb(255, 100, 116, 139), // muted
        Some(t) if t >= 85.0 => argb(255, 248, 113, 113), // coral red
        Some(t) if t >= 72.0 => argb(255, 251, 191, 36), // amber
        Some(_) => argb(255, 125, 211, 252), // cool sky blue
    }
}

fn format_rate(bytes_per_sec: f64) -> String {
    let kb = bytes_per_sec.max(0.0) / 1024.0;
    if kb < 1000.0 {
        format!("{:4.0}K", kb)
    } else {
        let mb = kb / 1024.0;
        if mb < 100.0 {
            format!("{:4.1}M", mb)
        } else if mb < 1000.0 {
            format!("{:4.0}M", mb)
        } else {
            let gb = mb / 1024.0;
            format!("{:4.1}G", gb)
        }
    }
}

fn build_groups(snap: &TelemetrySnapshot, cfg: &AppConfig, pc_name: &str) -> Vec<Group> {
    let compact = cfg.compact;
    let show_mem_bars = cfg.show_mem_bars;
    let label_col = argb(255, 148, 163, 184); // slate-400
    let dim_col = argb(255, 100, 116, 139); // slate-500

    let mut groups: Vec<Group> = Vec::with_capacity(10);

    // Optional Group 0: PC Name
    if cfg.show_pc_name && !pc_name.is_empty() {
        groups.push(Group {
            template: Cow::Owned(pc_name.to_string()),
            bar_pct: None,
            spans: vec![Span {
                text: pc_name.to_string(),
                color: argb(255, 56, 189, 248), // sky cyan
                bold: true,
            }],
        });
    }

    let fmt_temp = |t: Option<f32>| match t {
        Some(v) => format!("{:3.0}°C", v),
        None => " --°C".to_string(),
    };
    let fmt_watts = |w: Option<f32>| match w {
        Some(v) => format!(" {:3.0}W", v),
        None => "  --W".to_string(),
    };
    let power_col = argb(255, 250, 204, 21); // warm yellow-amber

    let show_per_device_power = cfg.power_mode == PowerDisplayMode::Full;
    let show_total_power = cfg.power_mode != PowerDisplayMode::Off;

    // Group 1: CPU Usage + CPU Temp (+ optional CPU Power)
    let mut cpu_spans = vec![
        Span {
            text: if compact { "C " } else { "CPU " }.to_string(),
            color: label_col,
            bold: false,
        },
        Span {
            text: format!("{:3.0}% ", snap.cpu_usage_pct),
            color: color_usage(snap.cpu_usage_pct),
            bold: true,
        },
        Span {
            text: fmt_temp(snap.cpu_temp_c),
            color: color_temp(snap.cpu_temp_c),
            bold: false,
        },
    ];
    if show_per_device_power {
        cpu_spans.push(Span {
            text: fmt_watts(snap.cpu_power_w),
            color: if snap.cpu_power_w.is_some() {
                power_col
            } else {
                dim_col
            },
            bold: false,
        });
    }
    let cpu_group = Group {
        template: Cow::Borrowed(match (compact, show_per_device_power) {
            (true, true) => "C 100% 100°C 999W",
            (true, false) => "C 100% 100°C",
            (false, true) => "CPU 100% 100°C 999W",
            (false, false) => "CPU 100% 100°C",
        }),
        bar_pct: None,
        spans: cpu_spans,
    };

    // Group 2: RAM Usage
    let ram_wide = snap.ram_total_gb >= 99.5;
    let ram_val = if compact {
        if ram_wide {
            format!("{:5.1}G", snap.ram_used_gb)
        } else {
            format!("{:4.1}G", snap.ram_used_gb)
        }
    } else if ram_wide {
        format!("{:5.1}/{:3.0}G", snap.ram_used_gb, snap.ram_total_gb)
    } else {
        format!("{:4.1}/{:2.0}G", snap.ram_used_gb, snap.ram_total_gb)
    };
    let ram_template = match (compact, ram_wide) {
        (true, true) => "R 999.9G",
        (true, false) => "R 99.9G",
        (false, true) => "RAM 999.9/999G",
        (false, false) => "RAM 99.9/99G",
    };
    let ram_group = Group {
        template: Cow::Borrowed(ram_template),
        bar_pct: if show_mem_bars {
            Some(snap.ram_usage_pct)
        } else {
            None
        },
        spans: vec![
            Span {
                text: if compact { "R " } else { "RAM " }.to_string(),
                color: label_col,
                bold: false,
            },
            Span {
                text: ram_val,
                color: color_usage(snap.ram_usage_pct),
                bold: true,
            },
        ],
    };

    groups.push(cpu_group);
    groups.push(ram_group);

    // Group 3 & 4: GPU Usage + Temp (+ optional Power) & VRAM (supports single or multi-GPU)
    let fallback_gpu = GpuSnapshot {
        index: 0,
        name: "GPU 0".to_string(),
        usage_pct: snap.gpu_usage_pct,
        vram_used_gb: snap.vram_used_gb,
        vram_total_gb: snap.vram_total_gb,
        temp_c: snap.gpu_temp_c,
        power_w: snap.gpu_power_w,
    };
    let selected_gpus: Vec<&GpuSnapshot> = if snap.gpus.is_empty() {
        vec![&fallback_gpu]
    } else {
        match cfg.gpu_selection {
            GpuSelection::All => snap.gpus.iter().collect(),
            GpuSelection::Single(idx) => {
                if let Some(g) = snap.gpus.get(idx) {
                    vec![g]
                } else {
                    vec![&snap.gpus[0]]
                }
            }
        }
    };
    let multi_gpu = selected_gpus.len() > 1;

    for gpu in selected_gpus {
        let gpu_pct_str = match gpu.usage_pct {
            Some(p) => format!("{:3.0}% ", p),
            None => " --% ".to_string(),
        };
        let gpu_pct_col = gpu.usage_pct.map_or(dim_col, color_usage);
        let gpu_label = if multi_gpu {
            if compact {
                format!("G{} ", gpu.index)
            } else {
                format!("GPU{} ", gpu.index)
            }
        } else if compact {
            "G ".to_string()
        } else {
            "GPU ".to_string()
        };
        let gpu_template = match (compact, multi_gpu, show_per_device_power) {
            (true, true, true) => "G0 100% 100°C 999W",
            (true, true, false) => "G0 100% 100°C",
            (true, false, true) => "G 100% 100°C 999W",
            (true, false, false) => "G 100% 100°C",
            (false, true, true) => "GPU0 100% 100°C 999W",
            (false, true, false) => "GPU0 100% 100°C",
            (false, false, true) => "GPU 100% 100°C 999W",
            (false, false, false) => "GPU 100% 100°C",
        };
        let mut gpu_spans = vec![
            Span {
                text: gpu_label,
                color: label_col,
                bold: false,
            },
            Span {
                text: gpu_pct_str,
                color: gpu_pct_col,
                bold: true,
            },
            Span {
                text: fmt_temp(gpu.temp_c),
                color: color_temp(gpu.temp_c),
                bold: false,
            },
        ];
        if show_per_device_power {
            gpu_spans.push(Span {
                text: fmt_watts(gpu.power_w),
                color: if gpu.power_w.is_some() {
                    power_col
                } else {
                    dim_col
                },
                bold: false,
            });
        }
        groups.push(Group {
            template: Cow::Borrowed(gpu_template),
            bar_pct: None,
            spans: gpu_spans,
        });

        let vram_wide = gpu.vram_total_gb.unwrap_or(0.0) >= 99.5;
        let (vram_str, vram_col, vram_pct) = match (gpu.vram_used_gb, gpu.vram_total_gb) {
            (Some(used), Some(total)) if total > 0.0 => {
                let pct = (used / total) * 100.0;
                let text = if compact {
                    if vram_wide {
                        format!("{:5.1}G", used)
                    } else {
                        format!("{:4.1}G", used)
                    }
                } else if vram_wide {
                    format!("{:5.1}/{:3.0}G", used, total)
                } else {
                    format!("{:4.1}/{:2.0}G", used, total)
                };
                (text, color_usage(pct), pct)
            }
            (Some(used), _) => (format!("{:4.1}G", used), color_usage(0.0), 0.0),
            _ => (
                if compact { " --.-G" } else { " --.-/--G" }.to_string(),
                dim_col,
                0.0,
            ),
        };
        let vram_label = if multi_gpu {
            if compact {
                format!("V{} ", gpu.index)
            } else {
                format!("VRAM{} ", gpu.index)
            }
        } else if compact {
            "V ".to_string()
        } else {
            "VRAM ".to_string()
        };
        let vram_template = match (compact, multi_gpu, vram_wide) {
            (true, true, true) => "V0 999.9G",
            (true, true, false) => "V0 99.9G",
            (true, false, true) => "V 999.9G",
            (true, false, false) => "V 99.9G",
            (false, true, true) => "VRAM0 999.9/999G",
            (false, true, false) => "VRAM0 99.9/99G",
            (false, false, true) => "VRAM 999.9/999G",
            (false, false, false) => "VRAM 99.9/99G",
        };
        groups.push(Group {
            template: Cow::Borrowed(vram_template),
            bar_pct: if show_mem_bars { Some(vram_pct) } else { None },
            spans: vec![
                Span {
                    text: vram_label,
                    color: label_col,
                    bold: false,
                },
                Span {
                    text: vram_str,
                    color: vram_col,
                    bold: true,
                },
            ],
        });
    }

    // Group 5: Network Datarate (Down / Up)
    if cfg.show_net {
        let rx_str = format_rate(snap.net_rx_bps);
        let tx_str = format_rate(snap.net_tx_bps);
        let net_down_col = if snap.net_rx_bps >= 1024.0 {
            argb(255, 74, 222, 128) // green
        } else {
            argb(255, 148, 163, 184) // muted when idle
        };
        let net_up_col = if snap.net_tx_bps >= 1024.0 {
            argb(255, 125, 211, 252) // sky blue
        } else {
            argb(255, 148, 163, 184) // muted when idle
        };
        groups.push(Group {
            template: Cow::Borrowed(if compact {
                "N ↓99.9M ↑99.9M"
            } else {
                "NET ↓99.9M ↑99.9M"
            }),
            bar_pct: None,
            spans: vec![
                Span {
                    text: if compact { "N " } else { "NET " }.to_string(),
                    color: label_col,
                    bold: false,
                },
                Span {
                    text: format!("↓{} ", rx_str),
                    color: net_down_col,
                    bold: snap.net_rx_bps >= 1024.0,
                },
                Span {
                    text: format!("↑{}", tx_str),
                    color: net_up_col,
                    bold: snap.net_tx_bps >= 1024.0,
                },
            ],
        });
    }

    // Group 6: Total Disk Read/Write Throughput
    if cfg.show_disk {
        let disk_str = format!("{}/s", format_rate(snap.disk_total_bps));
        let disk_col = if snap.disk_total_bps >= 100.0 * 1024.0 * 1024.0 {
            argb(255, 251, 191, 36) // amber when >= 100 MB/s
        } else if snap.disk_total_bps >= 1024.0 {
            argb(255, 241, 245, 249) // crisp off-white
        } else {
            argb(255, 148, 163, 184) // muted when idle
        };
        groups.push(Group {
            template: Cow::Borrowed(if compact { "D 99.9M/s" } else { "DSK 99.9M/s" }),
            bar_pct: None,
            spans: vec![
                Span {
                    text: if compact { "D " } else { "DSK " }.to_string(),
                    color: label_col,
                    bold: false,
                },
                Span {
                    text: disk_str,
                    color: disk_col,
                    bold: snap.disk_total_bps >= 1024.0,
                },
            ],
        });
    }

    // Group 7: Combined Measured Power (CPU + all GPUs)
    if show_total_power {
        let mut total_w = 0.0f32;
        let mut any_w = false;
        if let Some(cw) = snap.cpu_power_w {
            total_w += cw;
            any_w = true;
        }
        if snap.gpus.is_empty() {
            if let Some(gw) = snap.gpu_power_w {
                total_w += gw;
                any_w = true;
            }
        } else {
            for g in &snap.gpus {
                if let Some(gw) = g.power_w {
                    total_w += gw;
                    any_w = true;
                }
            }
        }
        let pwr_str = if any_w {
            format!("{:4.0}W", total_w)
        } else {
            "  --W".to_string()
        };
        let pwr_col = if !any_w {
            dim_col
        } else if total_w >= 650.0 {
            argb(255, 248, 113, 113) // coral red
        } else if total_w >= 400.0 {
            argb(255, 251, 191, 36) // amber
        } else {
            power_col
        };
        groups.push(Group {
            template: Cow::Borrowed(if compact { "P 9999W" } else { "PWR 9999W" }),
            bar_pct: None,
            spans: vec![
                Span {
                    text: if compact { "P " } else { "PWR " }.to_string(),
                    color: label_col,
                    bold: false,
                },
                Span {
                    text: pwr_str,
                    color: pwr_col,
                    bold: any_w,
                },
            ],
        });
    }

    groups
}

fn format_rate_compact(bps: f64) -> String {
    format!("{}/s", format_rate(bps).trim())
}

fn format_storage_gb(gb: f64) -> String {
    if gb >= 1000.0 {
        format!("{:.1}T", gb / 1024.0)
    } else if gb >= 100.0 {
        format!("{:.0}G", gb)
    } else {
        format!("{:.1}G", gb)
    }
}

fn format_uptime(secs: u64) -> String {
    let days = secs / 86_400;
    let hours = (secs % 86_400) / 3600;
    let mins = (secs % 3600) / 60;
    let rem_s = secs % 60;
    if days > 0 {
        format!("{}d {:02}h {:02}m", days, hours, mins)
    } else {
        format!("{:02}h {:02}m {:02}s", hours, mins, rem_s)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rate_storage_and_uptime_formatting() {
        assert_eq!(format_rate(0.0), "   0K");
        assert_eq!(format_rate(512.0 * 1024.0), " 512K");
        assert_eq!(format_rate(12.5 * 1024.0 * 1024.0), "12.5M");
        assert_eq!(format_rate(250.0 * 1024.0 * 1024.0), " 250M");
        assert_eq!(format_rate(2.5 * 1024.0 * 1024.0 * 1024.0), " 2.5G");
        assert_eq!(format_rate_compact(1024.0 * 1024.0), "1.0M/s");

        assert_eq!(format_storage_gb(42.3), "42.3G");
        assert_eq!(format_storage_gb(512.4), "512G");
        assert_eq!(format_storage_gb(2048.0), "2.0T");

        assert_eq!(format_uptime(3661), "01h 01m 01s");
        assert_eq!(format_uptime(90_061), "1d 01h 01m");
    }

    #[test]
    fn build_groups_respects_modes_and_multi_gpu() {
        let mut snap = TelemetrySnapshot::default();
        snap.cpu_usage_pct = 25.0;
        snap.cpu_temp_c = Some(55.0);
        snap.cpu_power_w = Some(65.0);
        snap.ram_used_gb = 16.0;
        snap.ram_total_gb = 64.0;
        snap.ram_usage_pct = 25.0;
        snap.gpus = vec![
            GpuSnapshot {
                index: 0,
                name: "GPU 0".to_string(),
                usage_pct: Some(40.0),
                vram_used_gb: Some(4.0),
                vram_total_gb: Some(16.0),
                temp_c: Some(60.0),
                power_w: Some(120.0),
            },
            GpuSnapshot {
                index: 1,
                name: "GPU 1".to_string(),
                usage_pct: Some(10.0),
                vram_used_gb: Some(1.0),
                vram_total_gb: Some(8.0),
                temp_c: Some(45.0),
                power_w: Some(30.0),
            },
        ];

        let mut cfg = AppConfig::default();
        cfg.gpu_selection = GpuSelection::All;
        cfg.power_mode = PowerDisplayMode::Full;
        // CPU + RAM + (GPU0 + VRAM0) + (GPU1 + VRAM1) + NET + DSK + PWR = 9
        let groups = build_groups(&snap, &cfg, "AMD-PC");
        assert_eq!(groups.len(), 9);
        assert!(groups[0].template.contains("999W"));
        assert!(groups.last().unwrap().template.starts_with("PWR"));

        // Enabling show_pc_name prepends the PC name as the first group
        cfg.show_pc_name = true;
        let groups_with_pc = build_groups(&snap, &cfg, "AMD-PC");
        assert_eq!(groups_with_pc.len(), 10);
        assert_eq!(groups_with_pc[0].template.as_ref(), "AMD-PC");
        assert_eq!(groups_with_pc[0].spans[0].text, "AMD-PC");

        // Empty PC name does not add an empty group
        let groups_empty_pc = build_groups(&snap, &cfg, "");
        assert_eq!(groups_empty_pc.len(), 9);

        cfg.show_pc_name = false;
        cfg.gpu_selection = GpuSelection::Single(1);
        cfg.power_mode = PowerDisplayMode::TotalOnly;
        cfg.show_net = false;
        cfg.show_disk = false;
        // CPU + RAM + GPU + VRAM + PWR = 5
        let groups_single = build_groups(&snap, &cfg, "AMD-PC");
        assert_eq!(groups_single.len(), 5);
        assert!(!groups_single[0].template.contains("999W"));

        cfg.power_mode = PowerDisplayMode::Off;
        cfg.compact = true;
        // CPU + RAM + GPU + VRAM = 4
        let groups_off = build_groups(&snap, &cfg, "AMD-PC");
        assert_eq!(groups_off.len(), 4);
        assert!(groups_off[0].template.starts_with("C "));
    }
}
