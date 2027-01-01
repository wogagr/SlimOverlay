#![allow(
    non_camel_case_types,
    non_snake_case,
    non_upper_case_globals,
    dead_code,
    clippy::upper_case_acronyms
)]

use std::ffi::c_void;

pub type BOOL = i32;
pub type BYTE = u8;
pub type WORD = u16;
pub type DWORD = u32;
pub type LONG = i32;
pub type ULONG = u32;
pub type UINT = u32;
pub type INT = i32;
pub type WPARAM = usize;
pub type LPARAM = isize;
pub type LRESULT = isize;
pub type HANDLE = *mut c_void;
pub type HWND = *mut c_void;
pub type HINSTANCE = *mut c_void;
pub type HMODULE = *mut c_void;
pub type HDC = *mut c_void;
pub type HBITMAP = *mut c_void;
pub type HGDIOBJ = *mut c_void;
pub type HICON = *mut c_void;
pub type HCURSOR = *mut c_void;
pub type HBRUSH = *mut c_void;
pub type HMENU = *mut c_void;
pub type ATOM = u16;
pub type COLORREF = u32;
pub type WNDPROC = Option<unsafe extern "system" fn(HWND, UINT, WPARAM, LPARAM) -> LRESULT>;

// Window styles
pub const WS_POPUP: DWORD = 0x8000_0000;
pub const WS_CHILD: DWORD = 0x4000_0000;
pub const WS_VISIBLE: DWORD = 0x1000_0000;
pub const WS_BORDER: DWORD = 0x0080_0000;
pub const WS_CAPTION: DWORD = 0x00C0_0000;
pub const WS_SYSMENU: DWORD = 0x0008_0000;
pub const WS_TABSTOP: DWORD = 0x0001_0000;
pub const ES_AUTOHSCROLL: DWORD = 0x0080;
pub const ES_NUMBER: DWORD = 0x2000;
pub const BS_PUSHBUTTON: DWORD = 0x0000;
pub const BS_DEFPUSHBUTTON: DWORD = 0x0001;
pub const IDOK: usize = 1;
pub const IDCANCEL: usize = 2;
pub const DEFAULT_GUI_FONT: INT = 17;

pub const WS_EX_TOPMOST: DWORD = 0x0000_0008;
pub const WS_EX_TRANSPARENT: DWORD = 0x0000_0020;
pub const WS_EX_TOOLWINDOW: DWORD = 0x0000_0080;
pub const WS_EX_LAYERED: DWORD = 0x0008_0000;
pub const WS_EX_NOACTIVATE: DWORD = 0x0800_0000;

// Window messages
pub const WM_DESTROY: UINT = 0x0002;
pub const WM_CLOSE: UINT = 0x0010;
pub const WM_SETCURSOR: UINT = 0x0020;
pub const WM_SETFONT: UINT = 0x0030;
pub const WM_WINDOWPOSCHANGING: UINT = 0x0046;
pub const WM_DISPLAYCHANGE: UINT = 0x007E;
pub const EM_SETSEL: UINT = 0x00B1;
pub const WM_COMMAND: UINT = 0x0111;
pub const WM_TIMER: UINT = 0x0113;
pub const WM_LBUTTONUP: UINT = 0x0202;
pub const WM_DEVICECHANGE: UINT = 0x0219;
pub const WM_DPICHANGED: UINT = 0x02E0;
pub const WM_APP: UINT = 0x8000;
pub const WM_RBUTTONUP: UINT = 0x0205;
pub const WM_LBUTTONDBLCLK: UINT = 0x0203;
pub const WM_CONTEXTMENU: UINT = 0x007B;

// ShowWindow
pub const SW_HIDE: INT = 0;
pub const SW_SHOWNORMAL: INT = 1;
pub const SW_SHOWNOACTIVATE: INT = 4;

// Cursors
pub const IDC_HAND: usize = 32649;

// GetDriveTypeW
pub const DRIVE_REMOVABLE: UINT = 2;
pub const DRIVE_FIXED: UINT = 3;
pub const DRIVE_REMOTE: UINT = 4;

// SetWindowPos
pub const HWND_TOP: HWND = 0isize as HWND;
pub const HWND_BOTTOM: HWND = 1isize as HWND;
pub const HWND_TOPMOST: HWND = (-1isize) as HWND;
pub const HWND_NOTOPMOST: HWND = (-2isize) as HWND;
pub const SWP_NOSIZE: UINT = 0x0001;
pub const SWP_NOMOVE: UINT = 0x0002;
pub const SWP_NOZORDER: UINT = 0x0004;
pub const SWP_NOACTIVATE: UINT = 0x0010;
pub const SWP_SHOWWINDOW: UINT = 0x0040;

// System metrics
pub const SM_CXSCREEN: INT = 0;
pub const SM_CYSCREEN: INT = 1;
pub const SM_CYCAPTION: INT = 4;
pub const SM_CYFRAME: INT = 33;
pub const SM_CXSMICON: INT = 49;
pub const SM_CYSMICON: INT = 50;
pub const SM_CXPADDEDBORDER: INT = 92;

pub const MSGFLT_ALLOW: DWORD = 1;

// DPI Awareness Context
pub const DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2: isize = -4;

// UpdateLayeredWindow
pub const ULW_ALPHA: DWORD = 0x0000_0002;
pub const AC_SRC_OVER: BYTE = 0x00;
pub const AC_SRC_ALPHA: BYTE = 0x01;

// DIB
pub const BI_RGB: DWORD = 0;
pub const DIB_RGB_COLORS: UINT = 0;

// Tray icon
pub const NIM_ADD: DWORD = 0x0000_0000;
pub const NIM_MODIFY: DWORD = 0x0000_0001;
pub const NIM_DELETE: DWORD = 0x0000_0002;
pub const NIF_MESSAGE: UINT = 0x0000_0001;
pub const NIF_ICON: UINT = 0x0000_0002;
pub const NIF_TIP: UINT = 0x0000_0004;

// LoadImageW
pub const IMAGE_ICON: UINT = 1;
pub const LR_DEFAULTSIZE: UINT = 0x0040;

// Menu flags
pub const MF_STRING: UINT = 0x0000_0000;
pub const MF_GRAYED: UINT = 0x0000_0001;
pub const MF_SEPARATOR: UINT = 0x0000_0800;
pub const MF_CHECKED: UINT = 0x0000_0008;
pub const MF_UNCHECKED: UINT = 0x0000_0000;
pub const MF_POPUP: UINT = 0x0000_0010;
pub const TPM_RIGHTALIGN: UINT = 0x0008;
pub const TPM_BOTTOMALIGN: UINT = 0x0020;
pub const TPM_RIGHTBUTTON: UINT = 0x0002;

// File mapping
pub const FILE_MAP_READ: DWORD = 0x0004;

// MonitorFromPoint / EnumDisplayMonitors
pub const MONITOR_DEFAULTTOPRIMARY: DWORD = 0x0000_0001;
pub const MONITORINFOF_PRIMARY: DWORD = 0x0000_0001;
pub const MDT_EFFECTIVE_DPI: UINT = 0;

pub type MONITORENUMPROC =
    Option<unsafe extern "system" fn(HANDLE, HDC, *mut RECT, LPARAM) -> BOOL>;

#[repr(C)]
pub struct WINDOWPOS {
    pub hwnd: HWND,
    pub hwndInsertAfter: HWND,
    pub x: INT,
    pub y: INT,
    pub cx: INT,
    pub cy: INT,
    pub flags: UINT,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct POINT {
    pub x: LONG,
    pub y: LONG,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct SIZE {
    pub cx: LONG,
    pub cy: LONG,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RECT {
    pub left: LONG,
    pub top: LONG,
    pub right: LONG,
    pub bottom: LONG,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct FILETIME {
    pub dwLowDateTime: DWORD,
    pub dwHighDateTime: DWORD,
}

#[repr(C)]
pub struct MEMORYSTATUSEX {
    pub dwLength: DWORD,
    pub dwMemoryLoad: DWORD,
    pub ullTotalPhys: u64,
    pub ullAvailPhys: u64,
    pub ullTotalPageFile: u64,
    pub ullAvailPageFile: u64,
    pub ullTotalVirtual: u64,
    pub ullAvailVirtual: u64,
    pub ullAvailExtendedVirtual: u64,
}

#[repr(C)]
pub struct WNDCLASSEXW {
    pub cbSize: UINT,
    pub style: UINT,
    pub lpfnWndProc: WNDPROC,
    pub cbClsExtra: INT,
    pub cbWndExtra: INT,
    pub hInstance: HINSTANCE,
    pub hIcon: HICON,
    pub hCursor: HCURSOR,
    pub hbrBackground: HBRUSH,
    pub lpszMenuName: *const u16,
    pub lpszClassName: *const u16,
    pub hIconSm: HICON,
}

#[repr(C)]
pub struct MSG {
    pub hwnd: HWND,
    pub message: UINT,
    pub wParam: WPARAM,
    pub lParam: LPARAM,
    pub time: DWORD,
    pub pt: POINT,
}

#[repr(C)]
pub struct BLENDFUNCTION {
    pub BlendOp: BYTE,
    pub BlendFlags: BYTE,
    pub SourceConstantAlpha: BYTE,
    pub AlphaFormat: BYTE,
}

#[repr(C)]
pub struct BITMAPINFOHEADER {
    pub biSize: DWORD,
    pub biWidth: LONG,
    pub biHeight: LONG,
    pub biPlanes: WORD,
    pub biBitCount: WORD,
    pub biCompression: DWORD,
    pub biSizeImage: DWORD,
    pub biXPelsPerMeter: LONG,
    pub biYPelsPerMeter: LONG,
    pub biClrUsed: DWORD,
    pub biClrImportant: DWORD,
}

#[repr(C)]
pub struct RGBQUAD {
    pub rgbBlue: BYTE,
    pub rgbGreen: BYTE,
    pub rgbRed: BYTE,
    pub rgbReserved: BYTE,
}

#[repr(C)]
pub struct BITMAPINFO {
    pub bmiHeader: BITMAPINFOHEADER,
    pub bmiColors: [RGBQUAD; 1],
}

#[repr(C)]
pub struct ICONINFO {
    pub fIcon: BOOL,
    pub xHotspot: DWORD,
    pub yHotspot: DWORD,
    pub hbmMask: HBITMAP,
    pub hbmColor: HBITMAP,
}

#[repr(C)]
pub struct MONITORINFO {
    pub cbSize: DWORD,
    pub rcMonitor: RECT,
    pub rcWork: RECT,
    pub dwFlags: DWORD,
}

#[repr(C)]
pub struct MONITORINFOEXW {
    pub cbSize: DWORD,
    pub rcMonitor: RECT,
    pub rcWork: RECT,
    pub dwFlags: DWORD,
    pub szDevice: [u16; 32],
}

#[repr(C)]
pub struct NOTIFYICONDATAW {
    pub cbSize: DWORD,
    pub hWnd: HWND,
    pub uID: UINT,
    pub uFlags: UINT,
    pub uCallbackMessage: UINT,
    pub hIcon: HICON,
    pub szTip: [u16; 128],
    pub dwState: DWORD,
    pub dwStateMask: DWORD,
    pub szInfo: [u16; 256],
    pub uTimeoutOrVersion: UINT,
    pub szInfoTitle: [u16; 64],
    pub dwInfoFlags: DWORD,
    pub guidItem: [u8; 16],
    pub hBalloonIcon: HICON,
}

// GDI+ types
pub type GpStatus = i32;
pub type GpGraphics = c_void;
pub type GpBrush = c_void;
pub type GpSolidFill = c_void;
pub type GpPen = c_void;
pub type GpPath = c_void;
pub type GpFontFamily = c_void;
pub type GpFont = c_void;
pub type GpStringFormat = c_void;
pub type ARGB = u32;

pub const UnitPixel: i32 = 2;
pub const SmoothingModeAntiAlias: i32 = 4;
pub const TextRenderingHintAntiAliasGridFit: i32 = 3;
pub const FontStyleRegular: i32 = 0;
pub const FontStyleBold: i32 = 1;
pub const FillModeAlternate: i32 = 0;
pub const StringFormatFlagsMeasureTrailingSpaces: i32 = 0x0000_0800;
pub const StringFormatFlagsNoWrap: i32 = 0x0000_1000;

#[repr(C)]
pub struct GdiplusStartupInput {
    pub GdiplusVersion: u32,
    pub DebugEventCallback: *const c_void,
    pub SuppressBackgroundThread: BOOL,
    pub SuppressExternalCodecs: BOOL,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct RectF {
    pub X: f32,
    pub Y: f32,
    pub Width: f32,
    pub Height: f32,
}

// PDH types
pub type PDH_HQUERY = *mut c_void;
pub type PDH_HCOUNTER = *mut c_void;
pub type PDH_STATUS = i32;

pub const PDH_FMT_DOUBLE: DWORD = 0x0000_0200;
pub const PDH_MORE_DATA: PDH_STATUS = 0x8000_07D2u32 as i32;

#[repr(C)]
#[derive(Clone, Copy)]
pub union PDH_FMT_COUNTERVALUE_UNION {
    pub longValue: LONG,
    pub doubleValue: f64,
    pub largeValue: i64,
    pub AnsiStringValue: *mut u8,
    pub WideStringValue: *mut u16,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct PDH_FMT_COUNTERVALUE {
    pub CStatus: DWORD,
    pub Value: PDH_FMT_COUNTERVALUE_UNION,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct PDH_FMT_COUNTERVALUE_ITEM_W {
    pub szName: *mut u16,
    pub FmtValue: PDH_FMT_COUNTERVALUE,
}

pub const LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR: DWORD = 0x0000_0100;
pub const LOAD_LIBRARY_SEARCH_SYSTEM32: DWORD = 0x0000_0800;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct GUID {
    pub data1: u32,
    pub data2: u16,
    pub data3: u16,
    pub data4: [u8; 8],
}

#[repr(C)]
pub struct MEMORY_BASIC_INFORMATION {
    pub BaseAddress: *mut c_void,
    pub AllocationBase: *mut c_void,
    pub AllocationProtect: DWORD,
    #[cfg(target_pointer_width = "64")]
    pub PartitionId: WORD,
    pub RegionSize: usize,
    pub State: DWORD,
    pub Protect: DWORD,
    pub Type: DWORD,
}

#[link(name = "kernel32")]
extern "system" {
    pub fn GetModuleHandleW(lpModuleName: *const u16) -> HMODULE;
    pub fn GetSystemTimes(
        lpIdleTime: *mut FILETIME,
        lpKernelTime: *mut FILETIME,
        lpUserTime: *mut FILETIME,
    ) -> BOOL;
    pub fn GlobalMemoryStatusEx(lpBuffer: *mut MEMORYSTATUSEX) -> BOOL;
    pub fn LoadLibraryW(lpLibFileName: *const u16) -> HMODULE;
    pub fn LoadLibraryExW(
        lpLibFileName: *const u16,
        hFile: HANDLE,
        dwFlags: DWORD,
    ) -> HMODULE;
    pub fn FreeLibrary(hLibModule: HMODULE) -> BOOL;
    pub fn GetProcAddress(hModule: HMODULE, lpProcName: *const u8) -> *const c_void;
    pub fn OpenFileMappingW(dwDesiredAccess: DWORD, bInheritHandle: BOOL, lpName: *const u16) -> HANDLE;
    pub fn MapViewOfFile(
        hFileMappingObject: HANDLE,
        dwDesiredAccess: DWORD,
        dwFileOffsetHigh: DWORD,
        dwFileOffsetLow: DWORD,
        dwNumberOfBytesToMap: usize,
    ) -> *const c_void;
    pub fn UnmapViewOfFile(lpBaseAddress: *const c_void) -> BOOL;
    pub fn VirtualQuery(
        lpAddress: *const c_void,
        lpBuffer: *mut MEMORY_BASIC_INFORMATION,
        dwLength: usize,
    ) -> usize;
    pub fn CloseHandle(hObject: HANDLE) -> BOOL;
    pub fn GetProcessHeap() -> HANDLE;
    pub fn HeapAlloc(hHeap: HANDLE, dwFlags: DWORD, dwBytes: usize) -> *mut c_void;
    pub fn CreateMutexW(
        lpMutexAttributes: *const c_void,
        bInitialOwner: BOOL,
        lpName: *const u16,
    ) -> HANDLE;
    pub fn GetLastError() -> DWORD;
}

pub const ERROR_ALREADY_EXISTS: DWORD = 183;

#[link(name = "user32")]
extern "system" {
    pub fn SetProcessDpiAwarenessContext(value: isize) -> BOOL;
    pub fn RegisterClassExW(lpwcx: *const WNDCLASSEXW) -> ATOM;
    pub fn CreateWindowExW(
        dwExStyle: DWORD,
        lpClassName: *const u16,
        lpWindowName: *const u16,
        dwStyle: DWORD,
        X: INT,
        Y: INT,
        nWidth: INT,
        nHeight: INT,
        hWndParent: HWND,
        hMenu: HMENU,
        hInstance: HINSTANCE,
        lpParam: *const c_void,
    ) -> HWND;
    pub fn DestroyWindow(hWnd: HWND) -> BOOL;
    pub fn DefWindowProcW(hWnd: HWND, Msg: UINT, wParam: WPARAM, lParam: LPARAM) -> LRESULT;
    pub fn ShowWindow(hWnd: HWND, nCmdShow: INT) -> BOOL;
    pub fn SetWindowPos(
        hWnd: HWND,
        hWndInsertAfter: HWND,
        X: INT,
        Y: INT,
        cx: INT,
        cy: INT,
        uFlags: UINT,
    ) -> BOOL;
    pub fn UpdateLayeredWindow(
        hWnd: HWND,
        hdcDst: HDC,
        pptDst: *const POINT,
        psize: *const SIZE,
        hdcSrc: HDC,
        pptSrc: *const POINT,
        crKey: COLORREF,
        pblend: *const BLENDFUNCTION,
        dwFlags: DWORD,
    ) -> BOOL;
    pub fn GetMessageW(lpMsg: *mut MSG, hWnd: HWND, wMsgFilterMin: UINT, wMsgFilterMax: UINT) -> BOOL;
    pub fn TranslateMessage(lpMsg: *const MSG) -> BOOL;
    pub fn DispatchMessageW(lpMsg: *const MSG) -> LRESULT;
    pub fn PostQuitMessage(nExitCode: INT);
    pub fn SetTimer(hWnd: HWND, nIDEvent: usize, uElapse: UINT, lpTimerFunc: *const c_void) -> usize;
    pub fn KillTimer(hWnd: HWND, uIDEvent: usize) -> BOOL;
    pub fn GetSystemMetrics(nIndex: INT) -> INT;
    pub fn GetDpiForWindow(hwnd: HWND) -> UINT;
    pub fn GetDC(hWnd: HWND) -> HDC;
    pub fn ReleaseDC(hWnd: HWND, hDC: HDC) -> INT;
    pub fn GetCursorPos(lpPoint: *mut POINT) -> BOOL;
    pub fn SetForegroundWindow(hWnd: HWND) -> BOOL;
    pub fn CreatePopupMenu() -> HMENU;
    pub fn AppendMenuW(hMenu: HMENU, uFlags: UINT, uIDNewItem: usize, lpNewItem: *const u16) -> BOOL;
    pub fn TrackPopupMenu(
        hMenu: HMENU,
        uFlags: UINT,
        x: INT,
        y: INT,
        nReserved: INT,
        hWnd: HWND,
        prcRect: *const RECT,
    ) -> BOOL;
    pub fn DestroyMenu(hMenu: HMENU) -> BOOL;
    pub fn CreateIconIndirect(piconinfo: *const ICONINFO) -> HICON;
    pub fn LoadImageW(
        hInst: HINSTANCE,
        name: *const u16,
        r#type: UINT,
        cx: INT,
        cy: INT,
        fuLoad: UINT,
    ) -> HANDLE;
    pub fn DestroyIcon(hIcon: HICON) -> BOOL;
    pub fn MonitorFromPoint(pt: POINT, dwFlags: DWORD) -> HANDLE;
    pub fn GetMonitorInfoW(hMonitor: HANDLE, lpmi: *mut MONITORINFO) -> BOOL;
    pub fn EnumDisplayMonitors(
        hdc: HDC,
        lprcClip: *const RECT,
        lpfnEnum: MONITORENUMPROC,
        dwData: LPARAM,
    ) -> BOOL;
    pub fn PostMessageW(hWnd: HWND, Msg: UINT, wParam: WPARAM, lParam: LPARAM) -> BOOL;
    pub fn RegisterWindowMessageW(lpString: *const u16) -> UINT;
    pub fn ChangeWindowMessageFilterEx(
        hwnd: HWND,
        message: UINT,
        action: DWORD,
        pChangeFilterStruct: *mut c_void,
    ) -> BOOL;
}

#[link(name = "shcore")]
extern "system" {
    pub fn GetDpiForMonitor(
        hmonitor: HANDLE,
        dpiType: UINT,
        dpiX: *mut UINT,
        dpiY: *mut UINT,
    ) -> LONG;
}

#[link(name = "gdi32")]
extern "system" {
    pub fn CreateCompatibleDC(hdc: HDC) -> HDC;
    pub fn DeleteDC(hdc: HDC) -> BOOL;
    pub fn CreateDIBSection(
        hdc: HDC,
        pbmi: *const BITMAPINFO,
        usage: UINT,
        ppvBits: *mut *mut c_void,
        hSection: HANDLE,
        offset: DWORD,
    ) -> HBITMAP;
    pub fn SelectObject(hdc: HDC, h: HGDIOBJ) -> HGDIOBJ;
    pub fn DeleteObject(ho: HGDIOBJ) -> BOOL;
    pub fn CreateBitmap(
        nWidth: INT,
        nHeight: INT,
        nPlanes: UINT,
        nBitCount: UINT,
        lpBits: *const c_void,
    ) -> HBITMAP;
}

#[link(name = "shell32")]
extern "system" {
    pub fn Shell_NotifyIconW(dwMessage: DWORD, lpData: *const NOTIFYICONDATAW) -> BOOL;
    pub fn ShellExecuteW(
        hwnd: HWND,
        lpOperation: *const u16,
        lpFile: *const u16,
        lpParameters: *const u16,
        lpDirectory: *const u16,
        nShowCmd: INT,
    ) -> HINSTANCE;
}

#[link(name = "gdiplus")]
extern "system" {
    pub fn GdiplusStartup(
        token: *mut usize,
        input: *const GdiplusStartupInput,
        output: *mut c_void,
    ) -> GpStatus;
    pub fn GdiplusShutdown(token: usize);
    pub fn GdipCreateFromHDC(hdc: HDC, graphics: *mut *mut GpGraphics) -> GpStatus;
    pub fn GdipDeleteGraphics(graphics: *mut GpGraphics) -> GpStatus;
    pub fn GdipSetSmoothingMode(graphics: *mut GpGraphics, smoothingMode: i32) -> GpStatus;
    pub fn GdipSetTextRenderingHint(graphics: *mut GpGraphics, mode: i32) -> GpStatus;
    pub fn GdipGraphicsClear(graphics: *mut GpGraphics, color: ARGB) -> GpStatus;
    pub fn GdipCreateSolidFill(color: ARGB, brush: *mut *mut GpSolidFill) -> GpStatus;
    pub fn GdipDeleteBrush(brush: *mut GpBrush) -> GpStatus;
    pub fn GdipCreatePen1(color: ARGB, width: f32, unit: i32, pen: *mut *mut GpPen) -> GpStatus;
    pub fn GdipDeletePen(pen: *mut GpPen) -> GpStatus;
    pub fn GdipDrawLine(
        graphics: *mut GpGraphics,
        pen: *mut GpPen,
        x1: f32,
        y1: f32,
        x2: f32,
        y2: f32,
    ) -> GpStatus;
    pub fn GdipCreatePath(brushMode: i32, path: *mut *mut GpPath) -> GpStatus;
    pub fn GdipDeletePath(path: *mut GpPath) -> GpStatus;
    pub fn GdipAddPathLine(
        path: *mut GpPath,
        x1: f32,
        y1: f32,
        x2: f32,
        y2: f32,
    ) -> GpStatus;
    pub fn GdipAddPathArc(
        path: *mut GpPath,
        x: f32,
        y: f32,
        width: f32,
        height: f32,
        startAngle: f32,
        sweepAngle: f32,
    ) -> GpStatus;
    pub fn GdipClosePathFigure(path: *mut GpPath) -> GpStatus;
    pub fn GdipFillPath(graphics: *mut GpGraphics, brush: *mut GpBrush, path: *mut GpPath) -> GpStatus;
    pub fn GdipDrawPath(graphics: *mut GpGraphics, pen: *mut GpPen, path: *mut GpPath) -> GpStatus;
    pub fn GdipFillEllipse(
        graphics: *mut GpGraphics,
        brush: *mut GpBrush,
        x: f32,
        y: f32,
        width: f32,
        height: f32,
    ) -> GpStatus;
    pub fn GdipDrawEllipse(
        graphics: *mut GpGraphics,
        pen: *mut GpPen,
        x: f32,
        y: f32,
        width: f32,
        height: f32,
    ) -> GpStatus;
    pub fn GdipFillPie(
        graphics: *mut GpGraphics,
        brush: *mut GpBrush,
        x: f32,
        y: f32,
        width: f32,
        height: f32,
        startAngle: f32,
        sweepAngle: f32,
    ) -> GpStatus;
    pub fn GdipCreateFontFamilyFromName(
        name: *const u16,
        fontCollection: *const c_void,
        fontFamily: *mut *mut GpFontFamily,
    ) -> GpStatus;
    pub fn GdipDeleteFontFamily(fontFamily: *mut GpFontFamily) -> GpStatus;
    pub fn GdipCreateFont(
        fontFamily: *const GpFontFamily,
        emSize: f32,
        style: i32,
        unit: i32,
        font: *mut *mut GpFont,
    ) -> GpStatus;
    pub fn GdipDeleteFont(font: *mut GpFont) -> GpStatus;
    pub fn GdipStringFormatGetGenericTypographic(format: *mut *mut GpStringFormat) -> GpStatus;
    pub fn GdipCloneStringFormat(
        format: *const GpStringFormat,
        newFormat: *mut *mut GpStringFormat,
    ) -> GpStatus;
    pub fn GdipSetStringFormatFlags(format: *mut GpStringFormat, flags: i32) -> GpStatus;
    pub fn GdipDeleteStringFormat(format: *mut GpStringFormat) -> GpStatus;
    pub fn GdipMeasureString(
        graphics: *mut GpGraphics,
        string: *const u16,
        length: i32,
        font: *const GpFont,
        layoutRect: *const RectF,
        stringFormat: *const GpStringFormat,
        boundingBox: *mut RectF,
        codepointsFitted: *mut i32,
        linesFilled: *mut i32,
    ) -> GpStatus;
    pub fn GdipDrawString(
        graphics: *mut GpGraphics,
        string: *const u16,
        length: i32,
        font: *const GpFont,
        layoutRect: *const RectF,
        stringFormat: *const GpStringFormat,
        brush: *const GpBrush,
    ) -> GpStatus;
}

#[link(name = "pdh")]
extern "system" {
    pub fn PdhOpenQueryW(
        szDataSource: *const u16,
        dwUserData: usize,
        phQuery: *mut PDH_HQUERY,
    ) -> PDH_STATUS;
    pub fn PdhCloseQuery(hQuery: PDH_HQUERY) -> PDH_STATUS;
    pub fn PdhAddEnglishCounterW(
        hQuery: PDH_HQUERY,
        szFullCounterPath: *const u16,
        dwUserData: usize,
        phCounter: *mut PDH_HCOUNTER,
    ) -> PDH_STATUS;
    pub fn PdhCollectQueryData(hQuery: PDH_HQUERY) -> PDH_STATUS;
    pub fn PdhGetFormattedCounterValue(
        hCounter: PDH_HCOUNTER,
        dwFormat: DWORD,
        lpdwType: *mut DWORD,
        pValue: *mut PDH_FMT_COUNTERVALUE,
    ) -> PDH_STATUS;
    pub fn PdhGetFormattedCounterArrayW(
        hCounter: PDH_HCOUNTER,
        dwFormat: DWORD,
        lpdwBufferSize: *mut DWORD,
        lpdwItemCount: *mut DWORD,
        ItemBuffer: *mut PDH_FMT_COUNTERVALUE_ITEM_W,
    ) -> PDH_STATUS;
}

// IP Helper API (GetIfTable) for reliable network datarate
pub const IF_TYPE_ETHERNET_CSMACD: DWORD = 6;
pub const IF_TYPE_SOFTWARE_LOOPBACK: DWORD = 24;
pub const IF_TYPE_IEEE80211: DWORD = 71;
pub const IF_OPER_STATUS_CONNECTED: DWORD = 4;
pub const IF_OPER_STATUS_OPERATIONAL: DWORD = 5;
pub const ERROR_INSUFFICIENT_BUFFER: DWORD = 122;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct MIB_IFROW {
    pub wszName: [u16; 256],
    pub dwIndex: DWORD,
    pub dwType: DWORD,
    pub dwMtu: DWORD,
    pub dwSpeed: DWORD,
    pub dwPhysAddrLen: DWORD,
    pub bPhysAddr: [BYTE; 8],
    pub dwAdminStatus: DWORD,
    pub dwOperStatus: DWORD,
    pub dwLastChange: DWORD,
    pub dwInOctets: DWORD,
    pub dwInUcastPkts: DWORD,
    pub dwInNUcastPkts: DWORD,
    pub dwInDiscards: DWORD,
    pub dwInErrors: DWORD,
    pub dwInUnknownProtos: DWORD,
    pub dwOutOctets: DWORD,
    pub dwOutUcastPkts: DWORD,
    pub dwOutNUcastPkts: DWORD,
    pub dwOutDiscards: DWORD,
    pub dwOutErrors: DWORD,
    pub dwOutQLen: DWORD,
    pub dwDescrLen: DWORD,
    pub bDescr: [BYTE; 256],
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct MIB_IPADDRROW {
    pub dwAddr: DWORD,
    pub dwIndex: DWORD,
    pub dwMask: DWORD,
    pub dwBCastAddr: DWORD,
    pub dwReasmSize: DWORD,
    pub unused1: u16,
    pub wType: u16,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct MIB_TCPROW {
    pub dwState: DWORD,
    pub dwLocalAddr: DWORD,
    pub dwLocalPort: DWORD,
    pub dwRemoteAddr: DWORD,
    pub dwRemotePort: DWORD,
}

pub const MIB_TCP_STATE_ESTAB: DWORD = 5;

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct SYSTEMTIME {
    pub wYear: WORD,
    pub wMonth: WORD,
    pub wDayOfWeek: WORD,
    pub wDay: WORD,
    pub wHour: WORD,
    pub wMinute: WORD,
    pub wSecond: WORD,
    pub wMilliseconds: WORD,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct PERFORMANCE_INFORMATION {
    pub cb: DWORD,
    pub CommitTotal: usize,
    pub CommitLimit: usize,
    pub CommitPeak: usize,
    pub PhysicalTotal: usize,
    pub PhysicalAvailable: usize,
    pub SystemCache: usize,
    pub KernelTotal: usize,
    pub KernelPaged: usize,
    pub KernelNonpaged: usize,
    pub PageSize: usize,
    pub HandleCount: DWORD,
    pub ProcessCount: DWORD,
    pub ThreadCount: DWORD,
}

#[link(name = "iphlpapi")]
extern "system" {
    pub fn GetIfTable(pIfTable: *mut c_void, pdwSize: *mut ULONG, bOrder: BOOL) -> DWORD;
    pub fn GetIpAddrTable(pIpAddrTable: *mut c_void, pdwSize: *mut ULONG, bOrder: BOOL) -> DWORD;
    pub fn GetTcpTable(pTcpTable: *mut c_void, pdwSize: *mut ULONG, bOrder: BOOL) -> DWORD;
}

#[link(name = "user32")]
extern "system" {
    pub fn LoadCursorW(hInstance: HINSTANCE, lpCursorName: *const u16) -> HCURSOR;
    pub fn SetCursor(hCursor: HCURSOR) -> HCURSOR;
    pub fn SendMessageW(hWnd: HWND, Msg: UINT, wParam: WPARAM, lParam: LPARAM) -> LRESULT;
    pub fn GetWindowTextW(hWnd: HWND, lpString: *mut u16, nMaxCount: INT) -> INT;
    pub fn SetFocus(hWnd: HWND) -> HWND;
    pub fn IsDialogMessageW(hDlg: HWND, lpMsg: *const MSG) -> BOOL;
    pub fn EnableWindow(hWnd: HWND, bEnable: BOOL) -> BOOL;
    pub fn IsWindow(hWnd: HWND) -> BOOL;
}

#[link(name = "gdi32")]
extern "system" {
    pub fn GetStockObject(i: INT) -> HGDIOBJ;
    pub fn CreateFontW(
        cHeight: INT,
        cWidth: INT,
        cEscapement: INT,
        cOrientation: INT,
        cWeight: INT,
        bItalic: DWORD,
        bUnderline: DWORD,
        bStrikeOut: DWORD,
        iCharSet: DWORD,
        iOutPrecision: DWORD,
        iClipPrecision: DWORD,
        iQuality: DWORD,
        iPitchAndFamily: DWORD,
        pszFaceName: *const u16,
    ) -> HGDIOBJ;
}

#[link(name = "kernel32")]
extern "system" {
    pub fn GetCurrentProcess() -> HANDLE;
    pub fn SetProcessWorkingSetSize(
        hProcess: HANDLE,
        dwMinimumWorkingSetSize: usize,
        dwMaximumWorkingSetSize: usize,
    ) -> BOOL;
    pub fn GetLogicalDrives() -> DWORD;
    pub fn GetDriveTypeW(lpRootPathName: *const u16) -> UINT;
    pub fn GetLocalTime(lpSystemTime: *mut SYSTEMTIME);
    pub fn GetTickCount64() -> u64;
    pub fn GetComputerNameW(lpBuffer: *mut u16, nSize: *mut DWORD) -> BOOL;
    pub fn GetDiskFreeSpaceExW(
        lpDirectoryName: *const u16,
        lpFreeBytesAvailableToCaller: *mut u64,
        lpTotalNumberOfBytes: *mut u64,
        lpTotalNumberOfFreeBytes: *mut u64,
    ) -> BOOL;
    pub fn K32GetPerformanceInfo(
        pPerformanceInformation: *mut PERFORMANCE_INFORMATION,
        cb: DWORD,
    ) -> BOOL;
}

#[link(name = "ntdll")]
extern "system" {
    pub fn NtQuerySystemInformation(
        SystemInformationClass: ULONG,
        SystemInformation: *mut c_void,
        SystemInformationLength: ULONG,
        ReturnLength: *mut ULONG,
    ) -> i32;
}

// Registry (advapi32) for autostart
pub type HKEY = *mut c_void;
pub const HKEY_CURRENT_USER: HKEY = 0x8000_0001usize as HKEY;
pub const KEY_READ: DWORD = 0x0002_0019;
pub const KEY_WRITE: DWORD = 0x0002_0006;
pub const REG_SZ: DWORD = 1;
pub const REG_DWORD: DWORD = 4;
pub const ERROR_NO_MORE_ITEMS: LONG = 259;

#[link(name = "advapi32")]
extern "system" {
    pub fn RegOpenKeyExW(
        hKey: HKEY,
        lpSubKey: *const u16,
        ulOptions: DWORD,
        samDesired: DWORD,
        phkResult: *mut HKEY,
    ) -> LONG;
    pub fn RegQueryValueExW(
        hKey: HKEY,
        lpValueName: *const u16,
        lpReserved: *mut DWORD,
        lpType: *mut DWORD,
        lpData: *mut BYTE,
        lpcbData: *mut DWORD,
    ) -> LONG;
    pub fn RegSetValueExW(
        hKey: HKEY,
        lpValueName: *const u16,
        Reserved: DWORD,
        dwType: DWORD,
        lpData: *const BYTE,
        cbData: DWORD,
    ) -> LONG;
    pub fn RegDeleteValueW(hKey: HKEY, lpValueName: *const u16) -> LONG;
    pub fn RegEnumKeyExW(
        hKey: HKEY,
        dwIndex: DWORD,
        lpName: *mut u16,
        lpcchName: *mut DWORD,
        lpReserved: *mut DWORD,
        lpClass: *mut u16,
        lpcchClass: *mut DWORD,
        lpftLastWriteTime: *mut FILETIME,
    ) -> LONG;
    pub fn RegCloseKey(hKey: HKEY) -> LONG;
}

pub const CF_UNICODETEXT: UINT = 13;
pub const GMEM_MOVEABLE: UINT = 0x0002;

#[link(name = "user32")]
extern "system" {
    pub fn OpenClipboard(hWndNewOwner: HWND) -> BOOL;
    pub fn EmptyClipboard() -> BOOL;
    pub fn SetClipboardData(uFormat: UINT, hMem: HANDLE) -> HANDLE;
    pub fn CloseClipboard() -> BOOL;
}

#[link(name = "kernel32")]
extern "system" {
    pub fn GlobalAlloc(uFlags: UINT, dwBytes: usize) -> HANDLE;
    pub fn GlobalLock(hMem: HANDLE) -> *mut c_void;
    pub fn GlobalUnlock(hMem: HANDLE) -> BOOL;
    pub fn GlobalFree(hMem: HANDLE) -> HANDLE;
}

pub fn copy_to_clipboard(hwnd: HWND, text: &str) {
    let wide = to_wide(text);
    let bytes = wide.len() * 2;
    unsafe {
        if OpenClipboard(hwnd) == 0 {
            return;
        }
        EmptyClipboard();
        let hmem = GlobalAlloc(GMEM_MOVEABLE, bytes);
        if !hmem.is_null() {
            let ptr = GlobalLock(hmem) as *mut u16;
            if !ptr.is_null() {
                std::ptr::copy_nonoverlapping(wide.as_ptr(), ptr, wide.len());
                GlobalUnlock(hmem);
                if SetClipboardData(CF_UNICODETEXT, hmem).is_null() {
                    GlobalFree(hmem);
                }
            } else {
                GlobalFree(hmem);
            }
        }
        CloseClipboard();
    }
}

pub fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

pub fn get_computer_name() -> String {
    let mut buf = [0u16; 64];
    let mut len: DWORD = buf.len() as DWORD;
    let raw = unsafe {
        if GetComputerNameW(buf.as_mut_ptr(), &mut len) != 0 && len > 0 {
            let n = (len as usize).min(buf.len());
            String::from_utf16_lossy(&buf[..n])
        } else {
            std::env::var("COMPUTERNAME").unwrap_or_default()
        }
    };
    raw.trim().chars().take(24).collect()
}

/// Loads a system DLL strictly from System32 (never from the executable directory or CWD).
pub unsafe fn load_system_dll(name: &str) -> HMODULE {
    let w = to_wide(name);
    LoadLibraryExW(
        w.as_ptr(),
        std::ptr::null_mut(),
        LOAD_LIBRARY_SEARCH_SYSTEM32,
    )
}

/// Loads a DLL from an explicit absolute path, searching only its own directory and System32.
pub unsafe fn load_dll_from_path(abs_path: &str) -> HMODULE {
    let w = to_wide(abs_path);
    LoadLibraryExW(
        w.as_ptr(),
        std::ptr::null_mut(),
        LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32,
    )
}

pub const fn argb(a: u8, r: u8, g: u8, b: u8) -> ARGB {
    ((a as u32) << 24) | ((r as u32) << 16) | ((g as u32) << 8) | (b as u32)
}
