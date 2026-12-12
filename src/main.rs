#![windows_subsystem = "windows"]

mod autostart;
mod config;
mod metrics;
mod monitors;
mod pawnio;
mod render;
mod taskbar_icons;
mod tray;
mod win32;

use std::cell::RefCell;
use std::mem::{size_of, zeroed};
use std::ptr::{null, null_mut};
use std::time::{Duration, Instant};

use config::{AppConfig, MonitorSelection};
use metrics::TelemetryCollector;
use monitors::{active_monitors, enumerate_monitors, toggle_monitor, DisplayMonitor};
use render::OverlayRenderer;
use tray::*;
use win32::*;

const TIMER_UPDATE: usize = 1;
const TIMER_HOVER: usize = 2;
const HOVER_POLL_MS: u32 = 60;
const HOVER_PAD_PX: i32 = 4;
const OVERLAY_CLASS_NAME: &str = "SlimOverlay2BarClass";
const CTRL_CLASS_NAME: &str = "SlimOverlay2CtrlClass";

struct OverlayInstance {
    hwnd: HWND,
    rect: RECT,
    hidden_by_hover: bool,
}

struct AppState {
    hinstance: HINSTANCE,
    ctrl_hwnd: HWND,
    overlays: Vec<OverlayInstance>,
    cached_monitors: Vec<DisplayMonitor>,
    mutex: HANDLE,
    config: AppConfig,
    collector: TelemetryCollector,
    renderer: OverlayRenderer,
    tray: TrayIcon,
    wm_taskbar_created: UINT,
    needs_admin_for_cpu_temp: bool,
    last_taskbar_enforce: Instant,
}

impl Drop for AppState {
    fn drop(&mut self) {
        unsafe {
            for ov in &self.overlays {
                if !ov.hwnd.is_null() {
                    DestroyWindow(ov.hwnd);
                }
            }
            self.overlays.clear();
            if !self.mutex.is_null() {
                CloseHandle(self.mutex);
                self.mutex = null_mut();
            }
        }
    }
}

thread_local! {
    static APP: RefCell<Option<AppState>> = const { RefCell::new(None) };
}

unsafe fn create_overlay_window(hinstance: HINSTANCE) -> HWND {
    let ex_style = WS_EX_TOPMOST
        | WS_EX_LAYERED
        | WS_EX_TRANSPARENT
        | WS_EX_TOOLWINDOW
        | WS_EX_NOACTIVATE;
    CreateWindowExW(
        ex_style,
        to_wide(OVERLAY_CLASS_NAME).as_ptr(),
        to_wide("Slim Overlay 2").as_ptr(),
        WS_POPUP | WS_VISIBLE,
        0,
        0,
        1,
        1,
        null_mut(),
        null_mut(),
        hinstance,
        null(),
    )
}

unsafe fn sync_overlay_windows(state: &mut AppState, target_count: usize) {
    while state.overlays.len() > target_count {
        if let Some(ov) = state.overlays.pop() {
            DestroyWindow(ov.hwnd);
        }
    }
    while state.overlays.len() < target_count {
        let h = create_overlay_window(state.hinstance);
        if h.is_null() {
            break;
        }
        state.overlays.push(OverlayInstance {
            hwnd: h,
            rect: RECT::default(),
            hidden_by_hover: false,
        });
    }
}

fn update_hover_state(state: &mut AppState) {
    if !state.config.visible || state.overlays.is_empty() {
        return;
    }

    if !state.config.hide_on_hover {
        unsafe {
            for ov in &mut state.overlays {
                if ov.hidden_by_hover {
                    ov.hidden_by_hover = false;
                    ShowWindow(ov.hwnd, SW_SHOWNOACTIVATE);
                }
            }
        }
        return;
    }

    let mut pt = POINT::default();
    unsafe {
        if GetCursorPos(&mut pt) == 0 {
            return;
        }
        for ov in &mut state.overlays {
            if ov.rect.right <= ov.rect.left || ov.rect.bottom <= ov.rect.top {
                continue;
            }
            let hovered = pt.x >= ov.rect.left - HOVER_PAD_PX
                && pt.x <= ov.rect.right + HOVER_PAD_PX
                && pt.y >= ov.rect.top - HOVER_PAD_PX
                && pt.y <= ov.rect.bottom + HOVER_PAD_PX;

            if hovered && !ov.hidden_by_hover {
                ov.hidden_by_hover = true;
                ShowWindow(ov.hwnd, SW_HIDE);
            } else if !hovered && ov.hidden_by_hover {
                ov.hidden_by_hover = false;
                ShowWindow(ov.hwnd, SW_SHOWNOACTIVATE);
                SetWindowPos(
                    ov.hwnd,
                    HWND_TOPMOST,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                );
            }
        }
    }
}

fn update_overlay(state: &mut AppState) {
    let snap = state.collector.sample();
    state.needs_admin_for_cpu_temp = snap.cpu_temp_needs_admin && snap.cpu_temp_c.is_none();
    state.tray.update_tooltip(&snap);

    if state.config.always_show_all_taskbar_icons
        && state.last_taskbar_enforce.elapsed() >= Duration::from_secs(3)
    {
        taskbar_icons::enforce_always_show_all();
        state.last_taskbar_enforce = Instant::now();
    }

    state.cached_monitors = enumerate_monitors();
    if !state.config.visible {
        unsafe {
            sync_overlay_windows(state, 0);
        }
        return;
    }

    let targets = active_monitors(&state.cached_monitors, &state.config.monitors);
    unsafe {
        sync_overlay_windows(state, targets.len());
    }
    for (ov, mon) in state.overlays.iter_mut().zip(targets.iter()) {
        if let Some(rect) = state.renderer.render_to_monitor(
            ov.hwnd,
            mon,
            &snap,
            &state.config,
            ov.hidden_by_hover,
        ) {
            ov.rect = rect;
        }
    }
    update_hover_state(state);
}

unsafe extern "system" fn overlay_wnd_proc(
    hwnd: HWND,
    msg: UINT,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    DefWindowProcW(hwnd, msg, wparam, lparam)
}

unsafe extern "system" fn ctrl_wnd_proc(
    hwnd: HWND,
    msg: UINT,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_TIMER if wparam == TIMER_UPDATE => {
            APP.with(|cell| {
                if let Ok(mut guard) = cell.try_borrow_mut() {
                    if let Some(state) = guard.as_mut() {
                        update_overlay(state);
                    }
                }
            });
            0
        }
        WM_TIMER if wparam == TIMER_HOVER => {
            APP.with(|cell| {
                if let Ok(mut guard) = cell.try_borrow_mut() {
                    if let Some(state) = guard.as_mut() {
                        update_hover_state(state);
                    }
                }
            });
            0
        }
        WM_DISPLAYCHANGE | WM_DPICHANGED => {
            APP.with(|cell| {
                if let Ok(mut guard) = cell.try_borrow_mut() {
                    if let Some(state) = guard.as_mut() {
                        update_overlay(state);
                    }
                }
            });
            0
        }
        WM_TRAY_ICON => {
            let event = (lparam & 0xFFFF) as UINT;
            if event == WM_RBUTTONUP || event == WM_CONTEXTMENU {
                // Release APP borrow BEFORE TrackPopupMenu's nested modal message loop
                let menu_ctx = APP.with(|cell| {
                    cell.try_borrow_mut().ok().and_then(|mut g| {
                        g.as_mut().map(|s| {
                            s.cached_monitors = enumerate_monitors();
                            (
                                s.ctrl_hwnd,
                                s.config.clone(),
                                s.cached_monitors.clone(),
                                s.needs_admin_for_cpu_temp,
                            )
                        })
                    })
                });
                if let Some((h, cfg, mons, needs_admin)) = menu_ctx {
                    let auto_on = autostart::is_enabled();
                    show_tray_context_menu(h, &cfg, &mons, needs_admin, auto_on);
                }
            } else if event == WM_LBUTTONDBLCLK {
                APP.with(|cell| {
                    if let Ok(mut guard) = cell.try_borrow_mut() {
                        if let Some(state) = guard.as_mut() {
                            toggle_visibility(state);
                        }
                    }
                });
            }
            0
        }
        WM_COMMAND => {
            let cmd = wparam & 0xFFFF;
            let mut should_quit = false;
            APP.with(|cell| {
                if let Ok(mut guard) = cell.try_borrow_mut() {
                    if let Some(state) = guard.as_mut() {
                        match cmd {
                            CMD_TOGGLE_VISIBLE => toggle_visibility(state),
                            CMD_TOGGLE_COMPACT => {
                                state.config.compact = !state.config.compact;
                                state.config.save();
                                update_overlay(state);
                            }
                            CMD_TOGGLE_MEM_BARS => {
                                state.config.show_mem_bars = !state.config.show_mem_bars;
                                state.config.save();
                                update_overlay(state);
                            }
                            CMD_TOGGLE_NET => {
                                state.config.show_net = !state.config.show_net;
                                state.config.save();
                                update_overlay(state);
                            }
                            CMD_TOGGLE_DISK => {
                                state.config.show_disk = !state.config.show_disk;
                                state.config.save();
                                update_overlay(state);
                            }
                            CMD_TOGGLE_HIDE_ON_HOVER => {
                                state.config.hide_on_hover = !state.config.hide_on_hover;
                                state.config.save();
                                update_hover_state(state);
                            }
                            CMD_TOGGLE_TASKBAR_ICONS => {
                                state.config.always_show_all_taskbar_icons =
                                    !state.config.always_show_all_taskbar_icons;
                                state.config.save();
                                if state.config.always_show_all_taskbar_icons {
                                    taskbar_icons::enforce_always_show_all();
                                    state.last_taskbar_enforce = Instant::now();
                                } else {
                                    taskbar_icons::disable_always_show_all();
                                }
                            }
                            CMD_TOGGLE_AUTOSTART => {
                                let currently_on = autostart::is_enabled();
                                autostart::set_enabled(!currently_on);
                            }
                            CMD_MON_PRIMARY => {
                                state.config.monitors = MonitorSelection::Primary;
                                state.config.save();
                                update_overlay(state);
                            }
                            CMD_MON_ALL => {
                                state.config.monitors = MonitorSelection::All;
                                state.config.save();
                                update_overlay(state);
                            }
                            c if (CMD_MON_TOGGLE_BASE..=CMD_MON_TOGGLE_MAX).contains(&c) => {
                                let idx = c - CMD_MON_TOGGLE_BASE;
                                if let Some(mon) = state.cached_monitors.get(idx) {
                                    let dev = mon.device_name.clone();
                                    state.config.monitors = toggle_monitor(
                                        &state.cached_monitors,
                                        &state.config.monitors,
                                        &dev,
                                    );
                                    state.config.save();
                                    update_overlay(state);
                                }
                            }
                            CMD_OFFSET_DEFAULT => {
                                state.config.right_offset_px = 152;
                                state.config.save();
                                update_overlay(state);
                            }
                            CMD_OFFSET_WIDE => {
                                state.config.right_offset_px = 184;
                                state.config.save();
                                update_overlay(state);
                            }
                            CMD_OFFSET_EDGE => {
                                state.config.right_offset_px = 12;
                                state.config.save();
                                update_overlay(state);
                            }
                            CMD_OPACITY_HIGH => {
                                state.config.opacity = 242;
                                state.config.save();
                                update_overlay(state);
                            }
                            CMD_OPACITY_MED => {
                                state.config.opacity = 215;
                                state.config.save();
                                update_overlay(state);
                            }
                            CMD_OPACITY_LOW => {
                                state.config.opacity = 165;
                                state.config.save();
                                update_overlay(state);
                            }
                            CMD_RATE_500 | CMD_RATE_1000 | CMD_RATE_2000 => {
                                let ms = match cmd {
                                    CMD_RATE_500 => 500,
                                    CMD_RATE_2000 => 2000,
                                    _ => 1000,
                                };
                                state.config.refresh_ms = ms;
                                state.config.save();
                                KillTimer(state.ctrl_hwnd, TIMER_UPDATE);
                                SetTimer(state.ctrl_hwnd, TIMER_UPDATE, ms, null());
                            }
                            CMD_RESTART_ADMIN => {
                                if let Ok(exe) = std::env::current_exe() {
                                    if let Some(exe_str) = exe.to_str() {
                                        if !state.mutex.is_null() {
                                            CloseHandle(state.mutex);
                                            state.mutex = null_mut();
                                        }
                                        let verb = to_wide("runas");
                                        let file = to_wide(exe_str);
                                        let res = ShellExecuteW(
                                            null_mut(),
                                            verb.as_ptr(),
                                            file.as_ptr(),
                                            null(),
                                            null(),
                                            SW_SHOWNOACTIVATE,
                                        );
                                        if (res as isize) > 32 {
                                            should_quit = true;
                                        }
                                    }
                                }
                            }
                            CMD_EXIT => {
                                should_quit = true;
                            }
                            _ => {}
                        }
                    }
                }
            });
            if should_quit {
                DestroyWindow(hwnd);
            }
            0
        }
        WM_DESTROY => {
            KillTimer(hwnd, TIMER_UPDATE);
            KillTimer(hwnd, TIMER_HOVER);
            APP.with(|cell| {
                *cell.borrow_mut() = None;
            });
            PostQuitMessage(0);
            0
        }
        _ => {
            let mut handled = false;
            APP.with(|cell| {
                if let Ok(mut guard) = cell.try_borrow_mut() {
                    if let Some(state) = guard.as_mut() {
                        if state.wm_taskbar_created != 0 && msg == state.wm_taskbar_created {
                            state.tray.re_add();
                            handled = true;
                        }
                    }
                }
            });
            if handled {
                0
            } else {
                DefWindowProcW(hwnd, msg, wparam, lparam)
            }
        }
    }
}

fn toggle_visibility(state: &mut AppState) {
    state.config.visible = !state.config.visible;
    state.config.save();
    update_overlay(state);
}

fn main() {
    unsafe {
        let mutex_name = to_wide("Local\\SlimOverlay2SingleInstanceMutex");
        let mutex = CreateMutexW(null(), 0, mutex_name.as_ptr());
        if !mutex.is_null() && GetLastError() == ERROR_ALREADY_EXISTS {
            CloseHandle(mutex);
            return;
        }

        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);

        let hinstance = GetModuleHandleW(null());

        let ctrl_class = to_wide(CTRL_CLASS_NAME);
        let wc_ctrl = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as UINT,
            style: 0,
            lpfnWndProc: Some(ctrl_wnd_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinstance,
            hIcon: null_mut(),
            hCursor: null_mut(),
            hbrBackground: null_mut(),
            lpszMenuName: null(),
            lpszClassName: ctrl_class.as_ptr(),
            hIconSm: null_mut(),
        };

        let ov_class = to_wide(OVERLAY_CLASS_NAME);
        let wc_ov = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as UINT,
            style: 0,
            lpfnWndProc: Some(overlay_wnd_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinstance,
            hIcon: null_mut(),
            hCursor: null_mut(),
            hbrBackground: null_mut(),
            lpszMenuName: null(),
            lpszClassName: ov_class.as_ptr(),
            hIconSm: null_mut(),
        };

        if RegisterClassExW(&wc_ctrl) == 0 || RegisterClassExW(&wc_ov) == 0 {
            if !mutex.is_null() {
                CloseHandle(mutex);
            }
            return;
        }

        // Hidden controller window owns the tray icon, timer, and display-change events
        let ctrl_hwnd = CreateWindowExW(
            WS_EX_TOOLWINDOW,
            ctrl_class.as_ptr(),
            to_wide("Slim Overlay 2 Controller").as_ptr(),
            WS_POPUP,
            0,
            0,
            0,
            0,
            null_mut(),
            null_mut(),
            hinstance,
            null(),
        );
        if ctrl_hwnd.is_null() {
            if !mutex.is_null() {
                CloseHandle(mutex);
            }
            return;
        }

        let renderer = match OverlayRenderer::new() {
            Ok(r) => r,
            Err(_) => {
                DestroyWindow(ctrl_hwnd);
                if !mutex.is_null() {
                    CloseHandle(mutex);
                }
                return;
            }
        };

        let wm_taskbar_created = RegisterWindowMessageW(to_wide("TaskbarCreated").as_ptr());
        if wm_taskbar_created != 0 {
            // Allow TaskbarCreated from Explorer even when running elevated (UIPI)
            ChangeWindowMessageFilterEx(ctrl_hwnd, wm_taskbar_created, MSGFLT_ALLOW, null_mut());
        }

        let config = AppConfig::load();
        if config.always_show_all_taskbar_icons {
            taskbar_icons::enforce_always_show_all();
        }
        let collector = TelemetryCollector::new();
        let tray = TrayIcon::new(ctrl_hwnd);
        let refresh_ms = config.refresh_ms;

        APP.with(|cell| {
            let mut state = AppState {
                hinstance,
                ctrl_hwnd,
                overlays: Vec::new(),
                cached_monitors: Vec::new(),
                mutex,
                config,
                collector,
                renderer,
                tray,
                wm_taskbar_created,
                needs_admin_for_cpu_temp: false,
                last_taskbar_enforce: Instant::now(),
            };
            update_overlay(&mut state);
            *cell.borrow_mut() = Some(state);
        });

        SetTimer(ctrl_hwnd, TIMER_UPDATE, refresh_ms, null());
        SetTimer(ctrl_hwnd, TIMER_HOVER, HOVER_POLL_MS, null());

        let mut msg: MSG = zeroed();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}
