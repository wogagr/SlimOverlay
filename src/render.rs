use std::ffi::c_void;
use std::mem::{size_of, zeroed};
use std::ptr::{null, null_mut};

use crate::config::AppConfig;
use crate::metrics::TelemetrySnapshot;
use crate::monitors::DisplayMonitor;
use crate::win32::*;

struct Span {
    text: String,
    color: ARGB,
    bold: bool,
}

struct Group {
    template: &'static str,
    spans: Vec<Span>,
    bar_pct: Option<f32>,
}

pub struct OverlayRenderer {
    gdip_token: usize,
    font_family: *mut GpFontFamily,
    string_format: *mut GpStringFormat,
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

            Ok(Self {
                gdip_token: token,
                font_family,
                string_format,
            })
        }
    }

    pub fn render_to_monitor(
        &self,
        hwnd: HWND,
        monitor: &DisplayMonitor,
        snap: &TelemetrySnapshot,
        cfg: &AppConfig,
        is_hovered: bool,
    ) -> Option<RECT> {
        unsafe {
            let dpi = if monitor.dpi == 0 { 96 } else { monitor.dpi };
            let scale = dpi as f32 / 96.0;

            let groups = build_groups(snap, cfg);

            // Title bar height calculation (ensure our pill is strictly <= title bar height)
            let caption_h = GetSystemMetrics(SM_CYCAPTION)
                + GetSystemMetrics(SM_CYFRAME)
                + GetSystemMetrics(SM_CXPADDEDBORDER);
            let titlebar_h = if caption_h > 16 {
                caption_h as f32
            } else {
                30.0 * scale
            };
            let pill_h = (24.0 * scale).min((titlebar_h - 3.0 * scale).max(18.0 * scale));
            let height = pill_h.round() as i32;

            let font_size = (11.5 * scale).min(pill_h * 0.56);
            let mut font_reg = null_mut();
            let mut font_bold = null_mut();
            GdipCreateFont(
                self.font_family,
                font_size,
                FontStyleRegular,
                UnitPixel,
                &mut font_reg,
            );
            GdipCreateFont(
                self.font_family,
                font_size,
                FontStyleBold,
                UnitPixel,
                &mut font_bold,
            );
            if font_reg.is_null() || font_bold.is_null() {
                if !font_reg.is_null() {
                    GdipDeleteFont(font_reg);
                }
                if !font_bold.is_null() {
                    GdipDeleteFont(font_bold);
                }
                return None;
            }

            let screen_dc = GetDC(null_mut());
            let mem_dc = CreateCompatibleDC(screen_dc);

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
            if width <= 0 || height <= 0 {
                GdipDeleteFont(font_reg);
                GdipDeleteFont(font_bold);
                DeleteDC(mem_dc);
                ReleaseDC(null_mut(), screen_dc);
                return None;
            }

            // Create 32-bit top-down premultiplied ARGB DIB section
            let mut bmi: BITMAPINFO = zeroed();
            bmi.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as DWORD;
            bmi.bmiHeader.biWidth = width;
            bmi.bmiHeader.biHeight = -height; // top-down
            bmi.bmiHeader.biPlanes = 1;
            bmi.bmiHeader.biBitCount = 32;
            bmi.bmiHeader.biCompression = BI_RGB;

            let mut bits: *mut c_void = null_mut();
            let dib = CreateDIBSection(mem_dc, &bmi, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
            if dib.is_null() {
                GdipDeleteFont(font_reg);
                GdipDeleteFont(font_bold);
                DeleteDC(mem_dc);
                ReleaseDC(null_mut(), screen_dc);
                return None;
            }

            let old_bmp = SelectObject(mem_dc, dib);

            // Render with GDI+
            let mut g = null_mut();
            if GdipCreateFromHDC(mem_dc, &mut g) == 0 && !g.is_null() {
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
            let right_offset = (cfg.right_offset_px as f32 * scale).round() as i32;
            let pos_x = (mon_right - right_offset - width).max(monitor.rect.left);
            let pos_y = mon_top
                + (((titlebar_h - height as f32) * 0.5).max(2.0 * scale)).round() as i32;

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

            SelectObject(mem_dc, old_bmp);
            DeleteObject(dib);
            GdipDeleteFont(font_reg);
            GdipDeleteFont(font_bold);
            DeleteDC(mem_dc);
            ReleaseDC(null_mut(), screen_dc);

            Some(RECT {
                left: pos_x,
                top: pos_y,
                right: pos_x + width,
                bottom: pos_y + height,
            })
        }
    }
}

impl Drop for OverlayRenderer {
    fn drop(&mut self) {
        unsafe {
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

fn build_groups(snap: &TelemetrySnapshot, cfg: &AppConfig) -> Vec<Group> {
    let compact = cfg.compact;
    let show_mem_bars = cfg.show_mem_bars;
    let label_col = argb(255, 148, 163, 184); // slate-400
    let dim_col = argb(255, 100, 116, 139); // slate-500

    let fmt_temp = |t: Option<f32>| match t {
        Some(v) => format!("{:3.0}°C", v),
        None => " --°C".to_string(),
    };

    // Group 1: CPU Usage + CPU Temp
    let cpu_group = Group {
        template: if compact { "C 100% 100°C" } else { "CPU 100% 100°C" },
        bar_pct: None,
        spans: vec![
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
        ],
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
        template: ram_template,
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

    // Group 3: GPU Usage + GPU Temp
    let gpu_pct_str = match snap.gpu_usage_pct {
        Some(p) => format!("{:3.0}% ", p),
        None => " --% ".to_string(),
    };
    let gpu_pct_col = snap.gpu_usage_pct.map_or(dim_col, color_usage);
    let gpu_group = Group {
        template: if compact { "G 100% 100°C" } else { "GPU 100% 100°C" },
        bar_pct: None,
        spans: vec![
            Span {
                text: if compact { "G " } else { "GPU " }.to_string(),
                color: label_col,
                bold: false,
            },
            Span {
                text: gpu_pct_str,
                color: gpu_pct_col,
                bold: true,
            },
            Span {
                text: fmt_temp(snap.gpu_temp_c),
                color: color_temp(snap.gpu_temp_c),
                bold: false,
            },
        ],
    };

    // Group 4: VRAM Usage
    let vram_wide = snap.vram_total_gb.unwrap_or(0.0) >= 99.5;
    let (vram_str, vram_col, vram_pct) = match (snap.vram_used_gb, snap.vram_total_gb) {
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
    let vram_template = match (compact, vram_wide) {
        (true, true) => "V 999.9G",
        (true, false) => "V 99.9G",
        (false, true) => "VRAM 999.9/999G",
        (false, false) => "VRAM 99.9/99G",
    };
    let vram_group = Group {
        template: vram_template,
        bar_pct: if show_mem_bars { Some(vram_pct) } else { None },
        spans: vec![
            Span {
                text: if compact { "V " } else { "VRAM " }.to_string(),
                color: label_col,
                bold: false,
            },
            Span {
                text: vram_str,
                color: vram_col,
                bold: true,
            },
        ],
    };

    let mut groups = vec![cpu_group, ram_group, gpu_group, vram_group];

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
            template: if compact {
                "N ↓99.9M ↑99.9M"
            } else {
                "NET ↓99.9M ↑99.9M"
            },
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
            template: if compact { "D 99.9M/s" } else { "DSK 99.9M/s" },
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

    groups
}
