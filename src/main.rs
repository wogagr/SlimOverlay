#![windows_subsystem = "windows"]

mod autostart;
mod config;
mod metrics;
mod monitors;
mod pawnio;
mod render;
mod rgb;
mod taskbar_icons;
mod tray;
mod win32;

use std::cell::RefCell;
use std::mem::{size_of, zeroed};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use config::{AppConfig, GpuSelection, MonitorSelection, PowerDisplayMode};
use metrics::{sample_mounted_drives, sample_system_info, DriveInfo, TelemetryCollector};
use monitors::{active_monitors, enumerate_monitors, toggle_monitor, DisplayMonitor};
use render::{OverlayRenderer, TelemetryHistory};
use rgb::{RgbController, RgbPreset};
use tray::*;
use win32::*;

const TIMER_UPDATE: usize = 1;
const TIMER_HOVER: usize = 2;
const WM_DRIVES_READY: UINT = WM_APP + 2;
const HOVER_POLL_MS: u32 = 100;
const HOVER_PAD_PX: i32 = 4;
const MUTEX_NAME: &str = "Local\\SlimOverlay2SingleInstanceMutex";
const OVERLAY_CLASS_NAME: &str = "SlimOverlay2BarClass";
const GRAPH_CLASS_NAME: &str = "SlimOverlay2GraphClass";
const DRIVES_CLASS_NAME: &str = "SlimOverlay2DrivesClass";
const DIALOG_CLASS_NAME: &str = "SlimOverlay2OffsetDlgClass";
const CTRL_CLASS_NAME: &str = "SlimOverlay2CtrlClass";

struct OverlayInstance {
    hwnd: HWND,
    graph_hwnd: HWND,
    drives_hwnd: HWND,
    drive_hitboxes: Vec<(RECT, String)>,
    last_drives_key: Option<(RECT, u8, u16, bool, usize)>,
    rect: RECT,
    hidden_by_hover: bool,
}

struct AppState {
    hinstance: HINSTANCE,
    ctrl_hwnd: HWND,
    overlays: Vec<OverlayInstance>,
    cached_monitors: Vec<DisplayMonitor>,
    cached_gpu_names: Vec<String>,
    cached_drives: Arc<Mutex<Vec<DriveInfo>>>,
    drives_polling: Arc<AtomicBool>,
    drives_dirty: Arc<AtomicBool>,
    last_drives_poll: Instant,
    hover_timer_active: bool,
    mutex: HANDLE,
    config: AppConfig,
    collector: TelemetryCollector,
    history: TelemetryHistory,
    renderer: OverlayRenderer,
    rgb: RgbController,
    tray: TrayIcon,
    wm_taskbar_created: UINT,
    needs_admin_for_cpu_temp: bool,
    last_taskbar_enforce: Instant,
}

impl Drop for AppState {
    fn drop(&mut self) {
        unsafe {
            for ov in &self.overlays {
                if !ov.drives_hwnd.is_null() {
                    DestroyWindow(ov.drives_hwnd);
                }
                if !ov.graph_hwnd.is_null() {
                    DestroyWindow(ov.graph_hwnd);
                }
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
    static OFFSET_DLG_STATE: RefCell<OffsetDlgState> = const { RefCell::new(OffsetDlgState::new()) };
}

struct OffsetDlgState {
    open: bool,
    dlg_hwnd: HWND,
    edit_hwnd: HWND,
    done: bool,
    result: Option<i32>,
}

impl OffsetDlgState {
    const fn new() -> Self {
        Self {
            open: false,
            dlg_hwnd: null_mut(),
            edit_hwnd: null_mut(),
            done: false,
            result: None,
        }
    }
}

unsafe extern "system" fn offset_dlg_wnd_proc(
    hwnd: HWND,
    msg: UINT,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_COMMAND => {
            let cmd = wparam & 0xFFFF;
            if cmd == IDOK {
                let val = OFFSET_DLG_STATE.with(|cell| {
                    let st = cell.borrow();
                    if st.edit_hwnd.is_null() {
                        return None;
                    }
                    let mut buf = [0u16; 32];
                    let len = GetWindowTextW(st.edit_hwnd, buf.as_mut_ptr(), buf.len() as INT);
                    if len <= 0 {
                        return None;
                    }
                    let s = String::from_utf16_lossy(&buf[..len as usize]);
                    s.trim().parse::<i32>().ok().map(|v| v.clamp(0, 2000))
                });
                OFFSET_DLG_STATE.with(|cell| {
                    let mut st = cell.borrow_mut();
                    st.result = val;
                    st.done = true;
                });
                DestroyWindow(hwnd);
                0
            } else if cmd == IDCANCEL {
                OFFSET_DLG_STATE.with(|cell| {
                    let mut st = cell.borrow_mut();
                    st.result = None;
                    st.done = true;
                });
                DestroyWindow(hwnd);
                0
            } else {
                DefWindowProcW(hwnd, msg, wparam, lparam)
            }
        }
        WM_CLOSE => {
            OFFSET_DLG_STATE.with(|cell| {
                let mut st = cell.borrow_mut();
                st.result = None;
                st.done = true;
            });
            DestroyWindow(hwnd);
            0
        }
        WM_DESTROY => {
            OFFSET_DLG_STATE.with(|cell| {
                let mut st = cell.borrow_mut();
                st.done = true;
                st.dlg_hwnd = null_mut();
                st.edit_hwnd = null_mut();
            });
            0
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

unsafe fn prompt_custom_offset(hinstance: HINSTANCE, current_px: i32) -> Option<i32> {
    // Guard against re-entrant invocations while the modal dialog is already open
    let existing = OFFSET_DLG_STATE.with(|cell| {
        let st = cell.borrow();
        if st.open && !st.dlg_hwnd.is_null() {
            Some(st.dlg_hwnd)
        } else {
            None
        }
    });
    if let Some(hwnd) = existing {
        SetForegroundWindow(hwnd);
        return None;
    }

    // Query active monitor under cursor for DPI scaling and centering
    let mut pt = POINT::default();
    GetCursorPos(&mut pt);
    let hmon = MonitorFromPoint(pt, MONITOR_DEFAULTTOPRIMARY);
    let mut dpi_x: UINT = 96;
    let mut dpi_y: UINT = 96;
    if hmon.is_null()
        || GetDpiForMonitor(hmon, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y) != 0
        || dpi_x == 0
    {
        dpi_x = 96;
    }
    let scale = dpi_x as f32 / 96.0;
    let s = |v: i32| ((v as f32) * scale).round() as i32;

    let dlg_w = s(290);
    let dlg_h = s(136);
    let mut mon_info: MONITORINFO = zeroed();
    mon_info.cbSize = size_of::<MONITORINFO>() as DWORD;
    let (x, y) = if !hmon.is_null() && GetMonitorInfoW(hmon, &mut mon_info) != 0 {
        let work = mon_info.rcWork;
        let cx = work.left + ((work.right - work.left - dlg_w) / 2).max(0);
        let cy = work.top + ((work.bottom - work.top - dlg_h) / 2).max(0);
        (cx, cy)
    } else {
        let scr_w = GetSystemMetrics(SM_CXSCREEN);
        let scr_h = GetSystemMetrics(SM_CYSCREEN);
        (((scr_w - dlg_w) / 2).max(0), ((scr_h - dlg_h) / 2).max(0))
    };

    let dlg = CreateWindowExW(
        WS_EX_TOPMOST,
        to_wide(DIALOG_CLASS_NAME).as_ptr(),
        to_wide("Overlay Right Offset").as_ptr(),
        WS_POPUP | WS_CAPTION | WS_SYSMENU | WS_VISIBLE,
        x,
        y,
        dlg_w,
        dlg_h,
        null_mut(),
        null_mut(),
        hinstance,
        null(),
    );
    if dlg.is_null() {
        return None;
    }

    let owned_font = CreateFontW(
        -s(12),
        0,
        0,
        0,
        400, // FW_NORMAL
        0,
        0,
        0,
        1, // DEFAULT_CHARSET
        0, // OUT_DEFAULT_PRECIS
        0, // CLIP_DEFAULT_PRECIS
        5, // CLEARTYPE_QUALITY
        0, // DEFAULT_PITCH
        to_wide("Segoe UI").as_ptr(),
    );
    let font = if !owned_font.is_null() {
        owned_font as WPARAM
    } else {
        GetStockObject(DEFAULT_GUI_FONT) as WPARAM
    };

    let lbl = CreateWindowExW(
        0,
        to_wide("STATIC").as_ptr(),
        to_wide("Right offset (logical px, 0 - 2000):").as_ptr(),
        WS_CHILD | WS_VISIBLE,
        s(14),
        s(14),
        s(248),
        s(18),
        dlg,
        null_mut(),
        hinstance,
        null(),
    );
    let edit = CreateWindowExW(
        0,
        to_wide("EDIT").as_ptr(),
        to_wide(&current_px.to_string()).as_ptr(),
        WS_CHILD | WS_VISIBLE | WS_BORDER | WS_TABSTOP | ES_NUMBER | ES_AUTOHSCROLL,
        s(14),
        s(36),
        s(248),
        s(24),
        dlg,
        null_mut(),
        hinstance,
        null(),
    );
    let ok_btn = CreateWindowExW(
        0,
        to_wide("BUTTON").as_ptr(),
        to_wide("OK").as_ptr(),
        WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_DEFPUSHBUTTON,
        s(98),
        s(70),
        s(78),
        s(26),
        dlg,
        IDOK as HMENU,
        hinstance,
        null(),
    );
    let cancel_btn = CreateWindowExW(
        0,
        to_wide("BUTTON").as_ptr(),
        to_wide("Cancel").as_ptr(),
        WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_PUSHBUTTON,
        s(184),
        s(70),
        s(78),
        s(26),
        dlg,
        IDCANCEL as HMENU,
        hinstance,
        null(),
    );

    for ctrl in [lbl, edit, ok_btn, cancel_btn] {
        if !ctrl.is_null() {
            SendMessageW(ctrl, WM_SETFONT, font, 1);
        }
    }

    OFFSET_DLG_STATE.with(|cell| {
        let mut st = cell.borrow_mut();
        st.open = true;
        st.dlg_hwnd = dlg;
        st.edit_hwnd = edit;
        st.done = false;
        st.result = None;
    });

    SetForegroundWindow(dlg);
    if !edit.is_null() {
        SetFocus(edit);
        SendMessageW(edit, EM_SETSEL, 0, -1);
    }

    let mut got_quit: Option<INT> = None;
    let mut msg: MSG = zeroed();
    while !OFFSET_DLG_STATE.with(|c| c.borrow().done) {
        let ret = GetMessageW(&mut msg, null_mut(), 0, 0);
        if ret == 0 {
            got_quit = Some(msg.wParam as INT);
            break;
        }
        if ret < 0 {
            break;
        }
        if IsDialogMessageW(dlg, &msg) == 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }

    if IsWindow(dlg) != 0 {
        DestroyWindow(dlg);
    }
    if !owned_font.is_null() {
        DeleteObject(owned_font);
    }

    let res = OFFSET_DLG_STATE.with(|cell| {
        let mut st = cell.borrow_mut();
        st.open = false;
        st.dlg_hwnd = null_mut();
        st.edit_hwnd = null_mut();
        st.done = false;
        st.result.take()
    });

    if let Some(code) = got_quit {
        PostQuitMessage(code);
    }

    res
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

unsafe fn create_graph_window(hinstance: HINSTANCE, always_on_top: bool) -> HWND {
    let mut ex_style = WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
    if always_on_top {
        ex_style |= WS_EX_TOPMOST;
    }
    CreateWindowExW(
        ex_style,
        to_wide(GRAPH_CLASS_NAME).as_ptr(),
        to_wide("Slim Overlay 2 Graph").as_ptr(),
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

unsafe fn create_drives_window(hinstance: HINSTANCE, always_on_top: bool) -> HWND {
    // Clickable (no WS_EX_TRANSPARENT) so clicking a drive pie chart opens it in Explorer
    let mut ex_style = WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
    if always_on_top {
        ex_style |= WS_EX_TOPMOST;
    }
    CreateWindowExW(
        ex_style,
        to_wide(DRIVES_CLASS_NAME).as_ptr(),
        to_wide("Slim Overlay 2 Drives").as_ptr(),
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

unsafe fn apply_graph_zorder(hwnd: HWND, always_on_top: bool) {
    if hwnd.is_null() {
        return;
    }
    if always_on_top {
        SetWindowPos(
            hwnd,
            HWND_TOPMOST,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
        );
    } else {
        // Clear WS_EX_TOPMOST first so HWND_BOTTOM places it behind all normal desktop windows
        SetWindowPos(
            hwnd,
            HWND_NOTOPMOST,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
        );
        SetWindowPos(
            hwnd,
            HWND_BOTTOM,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
        );
    }
}

unsafe fn sync_overlay_windows(state: &mut AppState, target_count: usize) {
    while state.overlays.len() > target_count {
        if let Some(ov) = state.overlays.pop() {
            if !ov.drives_hwnd.is_null() {
                state.renderer.release_surface(ov.drives_hwnd);
                DestroyWindow(ov.drives_hwnd);
            }
            if !ov.graph_hwnd.is_null() {
                state.renderer.release_surface(ov.graph_hwnd);
                DestroyWindow(ov.graph_hwnd);
            }
            state.renderer.release_surface(ov.hwnd);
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
            graph_hwnd: null_mut(),
            drives_hwnd: null_mut(),
            drive_hitboxes: Vec::new(),
            last_drives_key: None,
            rect: RECT::default(),
            hidden_by_hover: false,
        });
    }

    let want_panel = state.config.wants_panel_window();
    let want_drives = state.config.visible && state.config.show_drives_bar;
    for ov in &mut state.overlays {
        if want_panel {
            if ov.graph_hwnd.is_null() {
                ov.graph_hwnd =
                    create_graph_window(state.hinstance, state.config.graph_always_on_top);
            }
        } else if !ov.graph_hwnd.is_null() {
            state.renderer.release_surface(ov.graph_hwnd);
            DestroyWindow(ov.graph_hwnd);
            ov.graph_hwnd = null_mut();
        }

        if want_drives {
            if ov.drives_hwnd.is_null() {
                ov.drives_hwnd =
                    create_drives_window(state.hinstance, state.config.graph_always_on_top);
                ov.last_drives_key = None;
            }
        } else if !ov.drives_hwnd.is_null() {
            state.renderer.release_surface(ov.drives_hwnd);
            DestroyWindow(ov.drives_hwnd);
            ov.drives_hwnd = null_mut();
            ov.drive_hitboxes.clear();
            ov.last_drives_key = None;
        }
    }
}

fn sync_hover_timer(state: &mut AppState) {
    let want = state.config.visible && state.config.hide_on_hover;
    if want && !state.hover_timer_active {
        unsafe {
            SetTimer(state.ctrl_hwnd, TIMER_HOVER, HOVER_POLL_MS, null());
        }
        state.hover_timer_active = true;
    } else if !want && state.hover_timer_active {
        unsafe {
            KillTimer(state.ctrl_hwnd, TIMER_HOVER);
        }
        state.hover_timer_active = false;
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

fn trigger_drives_poll_async(state: &mut AppState) {
    if state
        .drives_polling
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return;
    }
    state.last_drives_poll = Instant::now();
    let cache = Arc::clone(&state.cached_drives);
    let flag = Arc::clone(&state.drives_polling);
    let dirty = Arc::clone(&state.drives_dirty);
    let ctrl_hwnd_raw = state.ctrl_hwnd as usize;
    std::thread::spawn(move || {
        // Phase 1: fast local/removable drives first (<1ms) so the bar appears immediately
        let local = sample_mounted_drives(false);
        if let Ok(mut guard) = cache.lock() {
            if guard.is_empty() && !local.is_empty() {
                *guard = local;
                dirty.store(true, Ordering::SeqCst);
                unsafe {
                    PostMessageW(ctrl_hwnd_raw as HWND, WM_DRIVES_READY, 0, 0);
                }
            }
        }
        // Phase 2: full list including mapped network drives (may take longer if offline)
        let all = sample_mounted_drives(true);
        let changed = if let Ok(mut guard) = cache.lock() {
            if *guard != all {
                *guard = all;
                true
            } else {
                false
            }
        } else {
            false
        };
        flag.store(false, Ordering::SeqCst);
        if changed {
            dirty.store(true, Ordering::SeqCst);
            unsafe {
                PostMessageW(ctrl_hwnd_raw as HWND, WM_DRIVES_READY, 0, 0);
            }
        }
    });
}

fn update_overlay(state: &mut AppState) {
    let snap = state.collector.sample();
    state.history.push(&snap);
    state.cached_gpu_names = snap.gpus.iter().map(|g| g.name.clone()).collect();
    state.needs_admin_for_cpu_temp = snap.cpu_temp_needs_admin && snap.cpu_temp_c.is_none();
    state.tray.update_tooltip(&snap);

    if state.config.always_show_all_taskbar_icons
        && state.last_taskbar_enforce.elapsed() >= Duration::from_secs(3)
    {
        taskbar_icons::enforce_always_show_all();
        state.last_taskbar_enforce = Instant::now();
    }

    if state.cached_monitors.is_empty() {
        state.cached_monitors = enumerate_monitors();
    }
    sync_hover_timer(state);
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
    let sys_info = if state.config.show_info_card {
        Some(sample_system_info())
    } else {
        None
    };
    if state.config.show_drives_bar
        && (state
            .cached_drives
            .lock()
            .map(|g| g.is_empty())
            .unwrap_or(true)
            || state.last_drives_poll.elapsed() >= Duration::from_secs(5))
    {
        trigger_drives_poll_async(state);
    }
    let drives_changed = state.drives_dirty.swap(false, Ordering::SeqCst);
    let drives_snapshot = if state.config.show_drives_bar {
        state
            .cached_drives
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default()
    } else {
        Vec::new()
    };
    for (ov, mon) in state.overlays.iter_mut().zip(targets.iter()) {
        // Skip rasterizing the top bar while it is hidden under the mouse cursor
        let bar_rect = if ov.hidden_by_hover && ov.rect.right > ov.rect.left {
            Some(ov.rect)
        } else {
            state.renderer.render_to_monitor(
                ov.hwnd,
                mon,
                &snap,
                &state.config,
                ov.hidden_by_hover,
            )
        };
        if let Some(rect) = bar_rect {
            ov.rect = rect;
            let mut anchor_rect = rect;
            if state.config.wants_panel_window() && !ov.graph_hwnd.is_null() {
                if let Some(grect) = state.renderer.render_graph_to_monitor(
                    ov.graph_hwnd,
                    mon,
                    rect,
                    &state.history,
                    sys_info.as_ref(),
                    &state.config,
                ) {
                    anchor_rect = grect;
                }
            }
            if state.config.show_drives_bar
                && !ov.drives_hwnd.is_null()
                && !drives_snapshot.is_empty()
            {
                let key = (
                    anchor_rect,
                    state.config.opacity,
                    state.config.ui_scale_pct,
                    state.config.graph_always_on_top,
                    drives_snapshot.len(),
                );
                if drives_changed || ov.last_drives_key != Some(key) {
                    ov.drive_hitboxes = state.renderer.render_drives_to_monitor(
                        ov.drives_hwnd,
                        mon,
                        anchor_rect,
                        &drives_snapshot,
                        &state.config,
                    );
                    ov.last_drives_key = Some(key);
                }
            }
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

unsafe extern "system" fn graph_wnd_proc(
    hwnd: HWND,
    msg: UINT,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_WINDOWPOSCHANGING && lparam != 0 {
        let keep_bottom = APP.with(|cell| {
            cell.try_borrow()
                .ok()
                .and_then(|g| g.as_ref().map(|s| !s.config.graph_always_on_top))
                .unwrap_or(false)
        });
        if keep_bottom {
            let wp = &mut *(lparam as *mut WINDOWPOS);
            if (wp.flags & SWP_NOZORDER) == 0 && wp.hwndInsertAfter != HWND_NOTOPMOST {
                wp.hwndInsertAfter = HWND_BOTTOM;
            }
        }
    }
    DefWindowProcW(hwnd, msg, wparam, lparam)
}

unsafe extern "system" fn drives_wnd_proc(
    hwnd: HWND,
    msg: UINT,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_WINDOWPOSCHANGING if lparam != 0 => {
            let keep_bottom = APP.with(|cell| {
                cell.try_borrow()
                    .ok()
                    .and_then(|g| g.as_ref().map(|s| !s.config.graph_always_on_top))
                    .unwrap_or(false)
            });
            if keep_bottom {
                let wp = &mut *(lparam as *mut WINDOWPOS);
                if (wp.flags & SWP_NOZORDER) == 0 && wp.hwndInsertAfter != HWND_NOTOPMOST {
                    wp.hwndInsertAfter = HWND_BOTTOM;
                }
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_SETCURSOR => {
            let hand = LoadCursorW(null_mut(), IDC_HAND as *const u16);
            if !hand.is_null() {
                SetCursor(hand);
                return 1;
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_LBUTTONUP => {
            let x = (lparam & 0xFFFF) as i16 as i32;
            let y = ((lparam >> 16) & 0xFFFF) as i16 as i32;
            let target_root = APP.with(|cell| {
                cell.try_borrow().ok().and_then(|g| {
                    g.as_ref().and_then(|s| {
                        s.overlays
                            .iter()
                            .find(|ov| ov.drives_hwnd == hwnd)
                            .and_then(|ov| {
                                ov.drive_hitboxes.iter().find_map(|(r, root)| {
                                    if x >= r.left && x <= r.right && y >= r.top && y <= r.bottom {
                                        Some(root.clone())
                                    } else {
                                        None
                                    }
                                })
                            })
                    })
                })
            });
            if let Some(root) = target_root {
                let verb = to_wide("open");
                let path = to_wide(&root);
                ShellExecuteW(
                    null_mut(),
                    verb.as_ptr(),
                    path.as_ptr(),
                    null(),
                    null(),
                    SW_SHOWNORMAL,
                );
            }
            0
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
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
                        state.cached_monitors = enumerate_monitors();
                        update_overlay(state);
                    }
                }
            });
            0
        }
        WM_DEVICECHANGE => {
            APP.with(|cell| {
                if let Ok(mut guard) = cell.try_borrow_mut() {
                    if let Some(state) = guard.as_mut() {
                        if state.config.show_drives_bar {
                            trigger_drives_poll_async(state);
                        }
                    }
                }
            });
            0
        }
        WM_DRIVES_READY => {
            APP.with(|cell| {
                if let Ok(mut guard) = cell.try_borrow_mut() {
                    if let Some(state) = guard.as_mut() {
                        if state.config.show_drives_bar {
                            update_overlay(state);
                        }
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
                            let rgb_support = s.rgb.support_state();
                            let rgb_hint = s.rgb.status_hint();
                            (
                                s.ctrl_hwnd,
                                s.config.clone(),
                                s.cached_monitors.clone(),
                                s.cached_gpu_names.clone(),
                                s.needs_admin_for_cpu_temp,
                                rgb_support,
                                rgb_hint,
                            )
                        })
                    })
                });
                if let Some((h, cfg, mons, gpu_names, needs_admin, rgb_support, rgb_hint)) =
                    menu_ctx
                {
                    let auto_on = autostart::is_enabled();
                    show_tray_context_menu(
                        h,
                        &cfg,
                        &mons,
                        &gpu_names,
                        needs_admin,
                        auto_on,
                        rgb_support,
                        rgb_hint.as_deref(),
                    );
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
            let mut custom_offset_ctx: Option<(HINSTANCE, i32)> = None;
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
                            CMD_TOGGLE_PC_NAME => {
                                state.config.show_pc_name = !state.config.show_pc_name;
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
                            CMD_POWER_OFF | CMD_POWER_TOTAL | CMD_POWER_FULL => {
                                state.config.power_mode = match cmd {
                                    CMD_POWER_OFF => PowerDisplayMode::Off,
                                    CMD_POWER_TOTAL => PowerDisplayMode::TotalOnly,
                                    _ => PowerDisplayMode::Full,
                                };
                                state.config.save();
                                update_overlay(state);
                            }
                            CMD_TOGGLE_GRAPH => {
                                state.config.show_graph = !state.config.show_graph;
                                state.config.save();
                                update_overlay(state);
                            }
                            CMD_TOGGLE_GRAPH_TOPMOST => {
                                state.config.graph_always_on_top =
                                    !state.config.graph_always_on_top;
                                state.config.save();
                                let top = state.config.graph_always_on_top;
                                for ov in &state.overlays {
                                    apply_graph_zorder(ov.graph_hwnd, top);
                                    apply_graph_zorder(ov.drives_hwnd, top);
                                }
                                update_overlay(state);
                            }
                            CMD_GRAPH_CPU => {
                                state.config.graph_cpu = !state.config.graph_cpu;
                                state.config.save();
                                update_overlay(state);
                            }
                            CMD_GRAPH_RAM => {
                                state.config.graph_ram = !state.config.graph_ram;
                                state.config.save();
                                update_overlay(state);
                            }
                            CMD_GRAPH_GPU => {
                                state.config.graph_gpu = !state.config.graph_gpu;
                                state.config.save();
                                update_overlay(state);
                            }
                            CMD_GRAPH_VRAM => {
                                state.config.graph_vram = !state.config.graph_vram;
                                state.config.save();
                                update_overlay(state);
                            }
                            CMD_GRAPH_SEPARATE => {
                                state.config.graph_separate = !state.config.graph_separate;
                                state.config.save();
                                update_overlay(state);
                            }
                            CMD_GRAPH_NET_IN => {
                                state.config.graph_net_in = !state.config.graph_net_in;
                                state.config.save();
                                update_overlay(state);
                            }
                            CMD_GRAPH_NET_OUT => {
                                state.config.graph_net_out = !state.config.graph_net_out;
                                state.config.save();
                                update_overlay(state);
                            }
                            CMD_GRAPH_DISK_READ => {
                                state.config.graph_disk_read = !state.config.graph_disk_read;
                                state.config.save();
                                update_overlay(state);
                            }
                            CMD_GRAPH_DISK_WRITE => {
                                state.config.graph_disk_write = !state.config.graph_disk_write;
                                state.config.save();
                                update_overlay(state);
                            }
                            CMD_TOGGLE_INFO_CARD => {
                                state.config.show_info_card = !state.config.show_info_card;
                                state.config.save();
                                update_overlay(state);
                            }
                            CMD_TOGGLE_DRIVES_BAR => {
                                state.config.show_drives_bar = !state.config.show_drives_bar;
                                state.config.save();
                                if state.config.show_drives_bar {
                                    trigger_drives_poll_async(state);
                                }
                                update_overlay(state);
                            }
                            CMD_GPU_ALL => {
                                state.config.gpu_selection = GpuSelection::All;
                                state.config.save();
                                update_overlay(state);
                            }
                            c if (CMD_GPU_SINGLE_BASE..=CMD_GPU_SINGLE_MAX).contains(&c) => {
                                let idx = c - CMD_GPU_SINGLE_BASE;
                                state.config.gpu_selection = GpuSelection::Single(idx);
                                state.config.save();
                                update_overlay(state);
                            }
                            CMD_TOGGLE_HIDE_ON_HOVER => {
                                state.config.hide_on_hover = !state.config.hide_on_hover;
                                state.config.save();
                                sync_hover_timer(state);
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
                            CMD_OFFSET_CUSTOM => {
                                custom_offset_ctx =
                                    Some((state.hinstance, state.config.right_offset_px));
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
                            CMD_SCALE_100
                            | CMD_SCALE_125
                            | CMD_SCALE_150
                            | CMD_SCALE_175
                            | CMD_SCALE_200 => {
                                let pct = match cmd {
                                    CMD_SCALE_125 => 125,
                                    CMD_SCALE_150 => 150,
                                    CMD_SCALE_175 => 175,
                                    CMD_SCALE_200 => 200,
                                    _ => 100,
                                };
                                state.config.ui_scale_pct = pct;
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
                            CMD_RGB_OFF | CMD_RGB_RED | CMD_RGB_GREEN | CMD_RGB_BLUE => {
                                if state.rgb.is_supported() {
                                    let preset = match cmd {
                                        CMD_RGB_RED => RgbPreset::Red,
                                        CMD_RGB_GREEN => RgbPreset::Green,
                                        CMD_RGB_BLUE => RgbPreset::Blue,
                                        _ => RgbPreset::Off,
                                    };
                                    state.config.rgb_preset = Some(preset);
                                    state.config.save();
                                    state.rgb.apply_async(preset, state.config.rgb_brightness);
                                }
                            }
                            CMD_RGB_BRIGHT_20 | CMD_RGB_BRIGHT_50 | CMD_RGB_BRIGHT_100 => {
                                if state.rgb.is_supported() {
                                    let pct = match cmd {
                                        CMD_RGB_BRIGHT_20 => 20,
                                        CMD_RGB_BRIGHT_50 => 50,
                                        _ => 100,
                                    };
                                    state.config.rgb_brightness = pct;
                                    state.config.save();
                                    if let Some(preset) = state.config.rgb_preset {
                                        state.rgb.apply_async(preset, pct);
                                    }
                                }
                            }
                            CMD_RGB_REAPPLY => {
                                if state.rgb.is_supported() {
                                    if let Some(preset) = state.config.rgb_preset {
                                        state.rgb.apply_async(preset, state.config.rgb_brightness);
                                    }
                                }
                            }
                            CMD_RGB_COPY_STATUS => {
                                if let Some(status) = state.rgb.status_hint() {
                                    copy_to_clipboard(state.ctrl_hwnd, &status);
                                }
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
                                        } else {
                                            // UAC was cancelled or ShellExecuteW failed — restore single-instance mutex
                                            let mutex_name = to_wide(MUTEX_NAME);
                                            let m = CreateMutexW(null(), 0, mutex_name.as_ptr());
                                            if !m.is_null() {
                                                state.mutex = m;
                                            }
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
            if let Some((hinst, cur_px)) = custom_offset_ctx {
                if let Some(new_px) = prompt_custom_offset(hinst, cur_px) {
                    APP.with(|cell| {
                        if let Ok(mut guard) = cell.try_borrow_mut() {
                            if let Some(state) = guard.as_mut() {
                                state.config.right_offset_px = new_px;
                                state.config.save();
                                update_overlay(state);
                            }
                        }
                    });
                }
            }
            if should_quit {
                DestroyWindow(hwnd);
            }
            0
        }
        WM_DESTROY => {
            KillTimer(hwnd, TIMER_UPDATE);
            KillTimer(hwnd, TIMER_HOVER);
            OFFSET_DLG_STATE.with(|cell| {
                let mut st = cell.borrow_mut();
                if st.open && !st.dlg_hwnd.is_null() {
                    let dlg = st.dlg_hwnd;
                    st.done = true;
                    drop(st);
                    if IsWindow(dlg) != 0 {
                        DestroyWindow(dlg);
                    }
                }
            });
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
        let mutex_name = to_wide(MUTEX_NAME);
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

        let graph_class = to_wide(GRAPH_CLASS_NAME);
        let wc_graph = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as UINT,
            style: 0,
            lpfnWndProc: Some(graph_wnd_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinstance,
            hIcon: null_mut(),
            hCursor: null_mut(),
            hbrBackground: null_mut(),
            lpszMenuName: null(),
            lpszClassName: graph_class.as_ptr(),
            hIconSm: null_mut(),
        };

        let drives_class = to_wide(DRIVES_CLASS_NAME);
        let wc_drives = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as UINT,
            style: 0,
            lpfnWndProc: Some(drives_wnd_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinstance,
            hIcon: null_mut(),
            hCursor: null_mut(),
            hbrBackground: null_mut(),
            lpszMenuName: null(),
            lpszClassName: drives_class.as_ptr(),
            hIconSm: null_mut(),
        };

        let dlg_class = to_wide(DIALOG_CLASS_NAME);
        let wc_dlg = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as UINT,
            style: 0,
            lpfnWndProc: Some(offset_dlg_wnd_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinstance,
            hIcon: null_mut(),
            hCursor: null_mut(),
            hbrBackground: (15usize + 1) as HBRUSH, // COLOR_BTNFACE + 1
            lpszMenuName: null(),
            lpszClassName: dlg_class.as_ptr(),
            hIconSm: null_mut(),
        };

        if RegisterClassExW(&wc_ctrl) == 0
            || RegisterClassExW(&wc_ov) == 0
            || RegisterClassExW(&wc_graph) == 0
            || RegisterClassExW(&wc_drives) == 0
            || RegisterClassExW(&wc_dlg) == 0
        {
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
        let history = TelemetryHistory::new();
        let rgb = RgbController::new();
        let tray = TrayIcon::new(ctrl_hwnd);
        let refresh_ms = config.refresh_ms;

        APP.with(|cell| {
            let mut state = AppState {
                hinstance,
                ctrl_hwnd,
                overlays: Vec::new(),
                cached_monitors: enumerate_monitors(),
                cached_gpu_names: Vec::new(),
                cached_drives: Arc::new(Mutex::new(Vec::new())),
                drives_polling: Arc::new(AtomicBool::new(false)),
                drives_dirty: Arc::new(AtomicBool::new(false)),
                last_drives_poll: Instant::now() - Duration::from_secs(10),
                hover_timer_active: false,
                mutex,
                config,
                collector,
                history,
                renderer,
                rgb,
                tray,
                wm_taskbar_created,
                needs_admin_for_cpu_temp: false,
                last_taskbar_enforce: Instant::now(),
            };
            update_overlay(&mut state);
            *cell.borrow_mut() = Some(state);
        });

        SetTimer(ctrl_hwnd, TIMER_UPDATE, refresh_ms, null());
        // Trim unused startup pages from working set to keep memory footprint minimal
        SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX);

        let mut msg: MSG = zeroed();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}
