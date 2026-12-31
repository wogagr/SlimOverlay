use std::ffi::c_void;
use std::mem::{size_of, zeroed};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicU64, AtomicU8, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use crate::pawnio::load_pawnio_dll;
use crate::win32::*;

const SMBUS_PIIX4_BIN: &[u8] = include_bytes!("../assets/pawnio/SmbusPIIX4.bin");

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RgbPreset {
    Off,
    Red,
    Green,
    Blue,
}

impl RgbPreset {
    pub fn rgb(self) -> (u8, u8, u8) {
        match self {
            RgbPreset::Off => (0, 0, 0),
            RgbPreset::Red => (255, 0, 0),
            RgbPreset::Green => (0, 255, 0),
            RgbPreset::Blue => (0, 0, 255),
        }
    }

    pub fn scaled_rgb(self, brightness_pct: u8) -> (u8, u8, u8) {
        let pct = brightness_pct.min(100) as u16;
        let (r, g, b) = self.rgb();
        (
            ((r as u16 * pct) / 100) as u8,
            ((g as u16 * pct) / 100) as u8,
            ((b as u16 * pct) / 100) as u8,
        )
    }

    pub fn as_str(self) -> &'static str {
        match self {
            RgbPreset::Off => "off",
            RgbPreset::Red => "red",
            RgbPreset::Green => "green",
            RgbPreset::Blue => "blue",
        }
    }

    pub fn from_str(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "off" => Some(RgbPreset::Off),
            "red" => Some(RgbPreset::Red),
            "green" => Some(RgbPreset::Green),
            "blue" => Some(RgbPreset::Blue),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RgbSupport {
    Unsupported,
    NeedsAdmin,
    Supported,
}

#[derive(Debug, Clone)]
pub struct RgbController {
    apply_lock: Arc<Mutex<()>>,
    generation: Arc<AtomicU64>,
    last_status: Arc<Mutex<Option<String>>>,
    cached_ram_slots: Arc<Mutex<Option<(u64, Vec<u8>)>>>,
    support_state: Arc<AtomicU8>,
}

impl RgbController {
    pub fn new() -> Self {
        let ctrl = Self {
            apply_lock: Arc::new(Mutex::new(())),
            generation: Arc::new(AtomicU64::new(0)),
            last_status: Arc::new(Mutex::new(None)),
            cached_ram_slots: Arc::new(Mutex::new(None)),
            support_state: Arc::new(AtomicU8::new(0)),
        };
        ctrl.probe_hardware_async();
        ctrl
    }

    pub fn support_state(&self) -> RgbSupport {
        match self.support_state.load(Ordering::Relaxed) {
            2 => RgbSupport::Supported,
            1 => RgbSupport::NeedsAdmin,
            _ => RgbSupport::Unsupported,
        }
    }

    pub fn is_supported(&self) -> bool {
        self.support_state() == RgbSupport::Supported
    }

    /// Runs a read-only probe on a background thread at startup to detect whether
    /// any supported native RGB hardware (Gigabyte IT5711 MB, ASUS ENE GPU, or
    /// Kingston FURY DDR5 RAM) is present on this machine.
    fn probe_hardware_async(&self) {
        let support_state = Arc::clone(&self.support_state);
        let ram_cache = Arc::clone(&self.cached_ram_slots);
        thread::spawn(move || {
            let state = if has_gigabyte_mobo_hid() || has_asus_gpu_nvapi() {
                2u8
            } else {
                match has_kingston_fury_ram_smbus(&ram_cache) {
                    RamProbe::Found => 2u8,
                    RamProbe::NeedsAdmin => 1u8,
                    RamProbe::NotFound => 0u8,
                }
            };
            support_state.store(state, Ordering::Relaxed);
        });
    }

    pub fn status_hint(&self) -> Option<String> {
        self.last_status.lock().ok().and_then(|g| g.clone())
    }

    /// Applies the requested preset directly to motherboard (Gigabyte IT5711 HID),
    /// GPU (ASUS ENE over NVAPI I2C), and RAM (Kingston FURY DDR5 over PawnIO SMBus)
    /// on a background thread so the overlay never stalls.
    pub fn apply_async(&self, preset: RgbPreset, brightness_pct: u8) {
        let pct = brightness_pct.clamp(1, 100);
        let gen = self.generation.fetch_add(1, Ordering::SeqCst) + 1;
        let lock = Arc::clone(&self.apply_lock);
        let gen_ref = Arc::clone(&self.generation);
        let status_ref = Arc::clone(&self.last_status);
        let ram_cache = Arc::clone(&self.cached_ram_slots);

        thread::spawn(move || {
            let _guard = match lock.lock() {
                Ok(g) => g,
                Err(poisoned) => poisoned.into_inner(),
            };
            if gen_ref.load(Ordering::SeqCst) != gen {
                return;
            }

            let summary = apply_all_native(preset, pct, &ram_cache);
            if let Ok(mut st) = status_ref.lock() {
                *st = Some(summary);
            }
        });
    }
}

fn apply_all_native(
    preset: RgbPreset,
    brightness_pct: u8,
    ram_cache: &Mutex<Option<(u64, Vec<u8>)>>,
) -> String {
    let mut ok_parts: Vec<String> = Vec::new();
    let mut notes: Vec<String> = Vec::new();

    if apply_gigabyte_mobo_hid(preset, brightness_pct) {
        ok_parts.push("MB".to_string());
    }

    if apply_asus_gpu_nvapi(preset, brightness_pct) {
        ok_parts.push("GPU".to_string());
    }

    match apply_kingston_fury_ram_smbus(preset, brightness_pct, ram_cache) {
        RamResult::Applied(n) if n > 0 => ok_parts.push(format!("RAM({})", n)),
        RamResult::NeedsAdmin => notes.push("RAM needs Admin".to_string()),
        RamResult::NoPawnIo => notes.push("RAM needs PawnIO".to_string()),
        RamResult::NotFound(detail) => notes.push(detail),
        _ => {}
    }

    if ok_parts.is_empty() {
        if notes.is_empty() {
            "No supported RGB hardware found".to_string()
        } else {
            format!("RGB: {}", notes.join(", "))
        }
    } else if notes.is_empty() {
        format!("Native RGB: {}", ok_parts.join(", "))
    } else {
        format!("Native RGB: {} ({})", ok_parts.join(", "), notes.join(", "))
    }
}

// ============================================================================
// 1. Motherboard: Gigabyte X870E AORUS PRO (ITE IT5711 / IT8297 USB HID)
// ============================================================================

const ITE_VID: u16 = 0x048D;
const ITE_PIDS: &[u16] = &[0x5711, 0x5702, 0x8297];
const ITE_USAGE_PAGE: u16 = 0xFF89;
const ITE_USAGE: u16 = 0xCC;

const DIGCF_PRESENT: DWORD = 0x0000_0002;
const DIGCF_DEVICEINTERFACE: DWORD = 0x0000_0010;
const GENERIC_READ: DWORD = 0x8000_0000;
const GENERIC_WRITE: DWORD = 0x4000_0000;
const FILE_SHARE_READ: DWORD = 0x0000_0001;
const FILE_SHARE_WRITE: DWORD = 0x0000_0002;
const OPEN_EXISTING: DWORD = 3;
const INVALID_HANDLE_VALUE: HANDLE = (-1isize) as HANDLE;

#[repr(C)]
#[allow(non_snake_case, non_camel_case_types)]
struct SP_DEVICE_INTERFACE_DATA {
    cbSize: DWORD,
    InterfaceClassGuid: GUID,
    Flags: DWORD,
    Reserved: usize,
}

#[repr(C)]
#[allow(non_snake_case, non_camel_case_types)]
struct HIDD_ATTRIBUTES {
    Size: ULONG,
    VendorID: u16,
    ProductID: u16,
    VersionNumber: u16,
}

#[repr(C)]
#[allow(non_snake_case, non_camel_case_types)]
struct HIDP_CAPS {
    Usage: u16,
    UsagePage: u16,
    InputReportByteLength: u16,
    OutputReportByteLength: u16,
    FeatureReportByteLength: u16,
    Reserved: [u16; 17],
    NumberLinkCollectionNodes: u16,
    NumberInputButtonCaps: u16,
    NumberInputValueCaps: u16,
    NumberInputDataIndices: u16,
    NumberOutputButtonCaps: u16,
    NumberOutputValueCaps: u16,
    NumberOutputDataIndices: u16,
    NumberFeatureButtonCaps: u16,
    NumberFeatureValueCaps: u16,
    NumberFeatureDataIndices: u16,
}

#[link(name = "kernel32")]
extern "system" {
    fn CreateFileW(
        lpFileName: *const u16,
        dwDesiredAccess: DWORD,
        dwShareMode: DWORD,
        lpSecurityAttributes: *const c_void,
        dwCreationDisposition: DWORD,
        dwFlagsAndAttributes: DWORD,
        hTemplateFile: HANDLE,
    ) -> HANDLE;
}

#[link(name = "setupapi")]
extern "system" {
    fn SetupDiGetClassDevsW(
        ClassGuid: *const GUID,
        Enumerator: *const u16,
        hwndParent: HWND,
        Flags: DWORD,
    ) -> HANDLE;
    fn SetupDiEnumDeviceInterfaces(
        DeviceInfoSet: HANDLE,
        DeviceInfoData: *const c_void,
        InterfaceClassGuid: *const GUID,
        MemberIndex: DWORD,
        DeviceInterfaceData: *mut SP_DEVICE_INTERFACE_DATA,
    ) -> BOOL;
    fn SetupDiGetDeviceInterfaceDetailW(
        DeviceInfoSet: HANDLE,
        DeviceInterfaceData: *const SP_DEVICE_INTERFACE_DATA,
        DeviceInterfaceDetailData: *mut c_void,
        DeviceInterfaceDetailDataSize: DWORD,
        RequiredSize: *mut DWORD,
        DeviceInfoData: *mut c_void,
    ) -> BOOL;
    fn SetupDiDestroyDeviceInfoList(DeviceInfoSet: HANDLE) -> BOOL;
}

#[link(name = "hid")]
extern "system" {
    fn HidD_GetHidGuid(HidGuid: *mut GUID);
    fn HidD_GetAttributes(HidDeviceObject: HANDLE, Attributes: *mut HIDD_ATTRIBUTES) -> u8;
    fn HidD_GetPreparsedData(HidDeviceObject: HANDLE, PreparsedData: *mut *mut c_void) -> u8;
    fn HidD_FreePreparsedData(PreparsedData: *mut c_void) -> u8;
    fn HidP_GetCaps(PreparsedData: *mut c_void, Capabilities: *mut HIDP_CAPS) -> i32;
    fn HidD_GetFeature(
        HidDeviceObject: HANDLE,
        ReportBuffer: *mut c_void,
        ReportBufferLength: ULONG,
    ) -> u8;
    fn HidD_SetFeature(
        HidDeviceObject: HANDLE,
        ReportBuffer: *const c_void,
        ReportBufferLength: ULONG,
    ) -> u8;
}

fn build_ite_effect_packet(
    zone: u8,
    preset: RgbPreset,
    brightness_pct: u8,
    report_len: usize,
) -> Vec<u8> {
    let len = report_len.max(64);
    let mut pkt = vec![0u8; len];
    let (r, g, b) = preset.rgb();
    let brightness = if preset == RgbPreset::Off {
        0x00
    } else {
        brightness_pct.clamp(1, 100)
    };
    let zone_mask: u32 = 1u32 << zone;

    pkt[0] = 0xCC; // Report ID
    pkt[1] = 0x20 + zone; // Header / LED channel (0x20..0x27)
    pkt[2..6].copy_from_slice(&zone_mask.to_le_bytes()); // zone0 bitmask
    pkt[11] = 0x01; // Effect type: Static
    pkt[12] = brightness; // max_brightness
    pkt[13] = 0x00; // min_brightness
    pkt[14] = b; // color0 (BGR0 little-endian)
    pkt[15] = g;
    pkt[16] = r;
    pkt[17] = 0x00;
    pkt[22] = 0x00; // period0 (512ms default)
    pkt[23] = 0x02;
    pkt[32] = 0x01; // effect_param2
    pkt
}

fn build_ite_init_packet(report_len: usize) -> Vec<u8> {
    let len = report_len.max(64);
    let mut pkt = vec![0u8; len];
    pkt[0] = 0xCC;
    pkt[1] = 0x60;
    pkt
}

fn build_ite_apply_packet(report_len: usize) -> Vec<u8> {
    let len = report_len.max(64);
    let mut pkt = vec![0u8; len];
    pkt[0] = 0xCC;
    pkt[1] = 0x28;
    pkt[2] = 0xFF;
    pkt
}

fn build_ite_disable_direct_packet(report_len: usize) -> Vec<u8> {
    let len = report_len.max(64);
    let mut pkt = vec![0u8; len];
    pkt[0] = 0xCC;
    pkt[1] = 0x32;
    pkt[2] = 0x00;
    pkt
}

const LAMP_ARRAY_USAGE_PAGE: u16 = 0x0059;
const LAMP_ARRAY_USAGE: u16 = 0x0001;

unsafe fn apply_lamparray_on_handle(
    handle: HANDLE,
    feat_len: usize,
    preset: RgbPreset,
    brightness_pct: u8,
) -> bool {
    let buf_len = feat_len.max(16);
    // Standard USB-IF HID LampArray Report IDs:
    //   1 = LampArrayAttributesReport (GetFeature -> u16 LampCount at bytes 1..3)
    //   5 = LampRangeUpdateReport (SetFeature: [id, flags, start_lo, start_hi, end_lo, end_hi, r, g, b, intensity])
    //   6 = LampArrayControlReport (SetFeature: [id, autonomous_mode])
    let mut attr_buf = vec![0u8; buf_len];
    attr_buf[0] = 1;
    let lamp_count: u16 = if HidD_GetFeature(
        handle,
        attr_buf.as_mut_ptr() as *mut c_void,
        buf_len as ULONG,
    ) != 0
    {
        u16::from_le_bytes([attr_buf[1], attr_buf[2]]).clamp(1, 512)
    } else {
        64
    };

    // Take host control (AutonomousMode = 0) on Report ID 6
    let mut ctrl_buf = vec![0u8; buf_len];
    ctrl_buf[0] = 6;
    ctrl_buf[1] = 0; // AutonomousMode = 0 (Host controls lighting)
    let _ = HidD_SetFeature(handle, ctrl_buf.as_ptr() as *const c_void, buf_len as ULONG);
    thread::sleep(Duration::from_millis(5));

    let (r, g, b) = preset.scaled_rgb(brightness_pct);
    let intensity: u8 = if preset == RgbPreset::Off {
        0x00
    } else {
        ((255u16 * brightness_pct.min(100) as u16) / 100) as u8
    };
    let end_id = lamp_count.saturating_sub(1);

    // Send LampRangeUpdateReport twice (5ms apart) so the IT5711 MCU never misses a frame
    let mut ok = false;
    for rep_id in [5u8, 4u8] {
        let mut range_buf = vec![0u8; buf_len];
        range_buf[0] = rep_id;
        range_buf[1] = 0x01; // LampUpdateComplete = 1
        range_buf[2..4].copy_from_slice(&0u16.to_le_bytes()); // LampIdStart = 0
        range_buf[4..6].copy_from_slice(&end_id.to_le_bytes()); // LampIdEnd = lamp_count - 1
        range_buf[6] = r;
        range_buf[7] = g;
        range_buf[8] = b;
        range_buf[9] = intensity;
        if HidD_SetFeature(handle, range_buf.as_ptr() as *const c_void, buf_len as ULONG) != 0 {
            thread::sleep(Duration::from_millis(5));
            let _ = HidD_SetFeature(handle, range_buf.as_ptr() as *const c_void, buf_len as ULONG);
            ok = true;
            break;
        }
    }
    ok
}

fn has_gigabyte_mobo_hid() -> bool {
    unsafe {
        let mut hid_guid: GUID = zeroed();
        HidD_GetHidGuid(&mut hid_guid);

        let dev_info = SetupDiGetClassDevsW(
            &hid_guid,
            null(),
            null_mut(),
            DIGCF_PRESENT | DIGCF_DEVICEINTERFACE,
        );
        if dev_info == INVALID_HANDLE_VALUE || dev_info.is_null() {
            return false;
        }

        let mut found = false;
        let mut idx: DWORD = 0;

        loop {
            let mut if_data: SP_DEVICE_INTERFACE_DATA = zeroed();
            if_data.cbSize = size_of::<SP_DEVICE_INTERFACE_DATA>() as DWORD;
            if SetupDiEnumDeviceInterfaces(dev_info, null(), &hid_guid, idx, &mut if_data) == 0 {
                break;
            }
            idx += 1;

            let mut req_size: DWORD = 0;
            SetupDiGetDeviceInterfaceDetailW(
                dev_info,
                &if_data,
                null_mut(),
                0,
                &mut req_size,
                null_mut(),
            );
            if req_size < 8 || req_size > 4096 {
                continue;
            }

            let mut detail_buf = vec![0u32; (req_size as usize).div_ceil(size_of::<u32>())];
            let cb_size: DWORD = if size_of::<usize>() == 8 { 8 } else { 6 };
            detail_buf[0] = cb_size;
            if SetupDiGetDeviceInterfaceDetailW(
                dev_info,
                &if_data,
                detail_buf.as_mut_ptr() as *mut c_void,
                req_size,
                null_mut(),
                null_mut(),
            ) == 0
            {
                continue;
            }

            let path_ptr = (detail_buf.as_ptr() as *const u8).add(4) as *const u16;
            let handle = CreateFileW(
                path_ptr,
                0,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                null(),
                OPEN_EXISTING,
                0,
                null_mut(),
            );
            if handle == INVALID_HANDLE_VALUE || handle.is_null() {
                continue;
            }

            let mut attrs: HIDD_ATTRIBUTES = zeroed();
            attrs.Size = size_of::<HIDD_ATTRIBUTES>() as ULONG;
            if HidD_GetAttributes(handle, &mut attrs) != 0
                && attrs.VendorID == ITE_VID
                && ITE_PIDS.contains(&attrs.ProductID)
            {
                found = true;
            }
            CloseHandle(handle);
            if found {
                break;
            }
        }

        SetupDiDestroyDeviceInfoList(dev_info);
        found
    }
}

fn apply_gigabyte_mobo_hid(preset: RgbPreset, brightness_pct: u8) -> bool {
    unsafe {
        let mut hid_guid: GUID = zeroed();
        HidD_GetHidGuid(&mut hid_guid);

        let dev_info = SetupDiGetClassDevsW(
            &hid_guid,
            null(),
            null_mut(),
            DIGCF_PRESENT | DIGCF_DEVICEINTERFACE,
        );
        if dev_info == INVALID_HANDLE_VALUE || dev_info.is_null() {
            return false;
        }

        let mut lamparray_ok = false;
        let mut ite_handles: Vec<(HANDLE, usize)> = Vec::new();
        let mut idx: DWORD = 0;

        loop {
            let mut if_data: SP_DEVICE_INTERFACE_DATA = zeroed();
            if_data.cbSize = size_of::<SP_DEVICE_INTERFACE_DATA>() as DWORD;
            if SetupDiEnumDeviceInterfaces(dev_info, null(), &hid_guid, idx, &mut if_data) == 0 {
                break;
            }
            idx += 1;

            let mut req_size: DWORD = 0;
            SetupDiGetDeviceInterfaceDetailW(
                dev_info,
                &if_data,
                null_mut(),
                0,
                &mut req_size,
                null_mut(),
            );
            if req_size < 8 || req_size > 4096 {
                continue;
            }

            let mut detail_buf = vec![0u32; (req_size as usize).div_ceil(size_of::<u32>())];
            // SP_DEVICE_INTERFACE_DETAIL_DATA_W.cbSize is 8 on 64-bit Windows (DWORD + WCHAR + padding)
            let cb_size: DWORD = if size_of::<usize>() == 8 { 8 } else { 6 };
            detail_buf[0] = cb_size;

            if SetupDiGetDeviceInterfaceDetailW(
                dev_info,
                &if_data,
                detail_buf.as_mut_ptr() as *mut c_void,
                req_size,
                null_mut(),
                null_mut(),
            ) == 0
            {
                continue;
            }

            let path_ptr = (detail_buf.as_ptr() as *const u8).add(4) as *const u16;
            let mut handle = CreateFileW(
                path_ptr,
                GENERIC_READ | GENERIC_WRITE,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                null(),
                OPEN_EXISTING,
                0,
                null_mut(),
            );
            if handle == INVALID_HANDLE_VALUE || handle.is_null() {
                handle = CreateFileW(
                    path_ptr,
                    0,
                    FILE_SHARE_READ | FILE_SHARE_WRITE,
                    null(),
                    OPEN_EXISTING,
                    0,
                    null_mut(),
                );
            }
            if handle == INVALID_HANDLE_VALUE || handle.is_null() {
                continue;
            }

            let mut attrs: HIDD_ATTRIBUTES = zeroed();
            attrs.Size = size_of::<HIDD_ATTRIBUTES>() as ULONG;
            let attrs_ok = HidD_GetAttributes(handle, &mut attrs) != 0;

            let mut keep_handle = false;
            if attrs_ok && attrs.VendorID == ITE_VID && ITE_PIDS.contains(&attrs.ProductID) {
                let mut preparsed: *mut c_void = null_mut();
                if HidD_GetPreparsedData(handle, &mut preparsed) != 0 && !preparsed.is_null() {
                    let mut caps: HIDP_CAPS = zeroed();
                    let caps_ok = HidP_GetCaps(preparsed, &mut caps) >= 0;
                    HidD_FreePreparsedData(preparsed);

                    let is_lamparray_iface = caps_ok
                        && caps.UsagePage == LAMP_ARRAY_USAGE_PAGE
                        && caps.Usage == LAMP_ARRAY_USAGE;

                    if is_lamparray_iface {
                        if apply_lamparray_on_handle(
                            handle,
                            caps.FeatureReportByteLength as usize,
                            preset,
                            brightness_pct,
                        ) {
                            lamparray_ok = true;
                        }
                    }

                    let is_rgb_iface = caps_ok
                        && caps.UsagePage == ITE_USAGE_PAGE
                        && (caps.Usage == ITE_USAGE || caps.FeatureReportByteLength >= 64);

                    if is_rgb_iface {
                        let report_len = if caps.FeatureReportByteLength >= 64 {
                            caps.FeatureReportByteLength as usize
                        } else {
                            64
                        };
                        ite_handles.push((handle, report_len));
                        keep_handle = true;
                    }
                }
            }

            if !keep_handle {
                CloseHandle(handle);
            }
        }

        // Only fall back to legacy 0xCC protocol if LampArray wasn't present/accepted,
        // so 0xCC init packets never conflict with or reset the LampArray state.
        let mut applied_any = lamparray_ok;
        for (handle, report_len) in ite_handles {
            if !lamparray_ok {
                let init_pkt = build_ite_init_packet(report_len);
                let _ = HidD_SetFeature(
                    handle,
                    init_pkt.as_ptr() as *const c_void,
                    init_pkt.len() as ULONG,
                );
                thread::sleep(Duration::from_millis(5));

                let disable_pkt = build_ite_disable_direct_packet(report_len);
                let _ = HidD_SetFeature(
                    handle,
                    disable_pkt.as_ptr() as *const c_void,
                    disable_pkt.len() as ULONG,
                );
                thread::sleep(Duration::from_millis(2));

                let mut zone_ok = false;
                for zone in 0..8u8 {
                    let pkt = build_ite_effect_packet(zone, preset, brightness_pct, report_len);
                    if HidD_SetFeature(
                        handle,
                        pkt.as_ptr() as *const c_void,
                        pkt.len() as ULONG,
                    ) != 0
                    {
                        zone_ok = true;
                    }
                    thread::sleep(Duration::from_millis(2));
                }

                let apply_pkt = build_ite_apply_packet(report_len);
                if HidD_SetFeature(
                    handle,
                    apply_pkt.as_ptr() as *const c_void,
                    apply_pkt.len() as ULONG,
                ) != 0
                    && zone_ok
                {
                    applied_any = true;
                }
            }
            CloseHandle(handle);
        }

        SetupDiDestroyDeviceInfoList(dev_info);
        applied_any
    }
}

// ============================================================================
// 2. GPU: ASUS RTX 5090 (ASUS ENE 6K582 Aura GPU via nvapi64.dll I2C)
// ============================================================================

const NVAPI_ID_INITIALIZE: u32 = 0x0150_E828;
const NVAPI_ID_ENUM_PHYSICAL_GPUS: u32 = 0xE5AC_921F;
const NVAPI_ID_GPU_GET_PCI_IDENTIFIERS: u32 = 0x2DDF_B66E;
const NVAPI_ID_I2C_WRITE_EX: u32 = 0x283A_C65A;
const NVAPI_ID_I2C_READ_EX: u32 = 0x4D7B_0709;

const NVAPI_MAX_PHYSICAL_GPUS: usize = 64;
const NVAPI_I2C_SPEED_DEPRECATED: u32 = 0xFFFF;
const NVAPI_I2C_SPEED_100KHZ: u32 = 4;

const ASUS_PCI_SUBVENDOR: u32 = 0x1043;
const ASUS_GPU_ENE_ADDR: u8 = 0x67;

// ENE 6K582 Aura GPU registers
const ENE_REG_DEVICE_NAME: u16 = 0x1000;
const ENE_REG_CONFIG_TABLE: u16 = 0x1C00;
const ENE_REG_COLORS_EFFECT_V1: u16 = 0x8010;
const ENE_REG_COLORS_EFFECT_V2: u16 = 0x8160;
const ENE_REG_DIRECT: u16 = 0x8020;
const ENE_REG_MODE: u16 = 0x8021;
const ENE_REG_APPLY: u16 = 0x80A0;

#[repr(C)]
#[allow(non_camel_case_types)]
struct NV_I2C_INFO_V3 {
    version: u32,
    display_mask: u32,
    b_is_ddc_port: u8,
    i2c_dev_address: u8,
    pb_i2c_reg_address: *mut u8,
    reg_addr_size: u32,
    pb_data: *mut u8,
    cb_size: u32,
    i2c_speed: u32,
    i2c_speed_khz: u32,
    port_id: u8,
    b_is_port_id_set: u32,
}

type FnNvApiQueryInterface = unsafe extern "C" fn(u32) -> *const c_void;
type FnNvApiInitialize = unsafe extern "C" fn() -> i32;
type FnNvApiEnumPhysicalGpus = unsafe extern "C" fn(*mut *mut c_void, *mut u32) -> i32;
type FnNvApiGetPciIds =
    unsafe extern "C" fn(*mut c_void, *mut u32, *mut u32, *mut u32, *mut u32) -> i32;
type FnNvApiI2cEx = unsafe extern "C" fn(*mut c_void, *mut NV_I2C_INFO_V3, *mut u32) -> i32;

unsafe fn nvapi_i2c_write(
    write_fn: FnNvApiI2cEx,
    gpu: *mut c_void,
    dev_addr_7bit: u8,
    port_id: Option<u8>,
    reg: u8,
    data: &mut [u8],
) -> bool {
    let mut reg_byte = reg;
    let mut unknown: u32 = 0;
    let mut info = NV_I2C_INFO_V3 {
        version: (size_of::<NV_I2C_INFO_V3>() as u32) | (3 << 16),
        display_mask: 0,
        b_is_ddc_port: 0,
        i2c_dev_address: dev_addr_7bit << 1,
        pb_i2c_reg_address: &mut reg_byte,
        reg_addr_size: 1,
        pb_data: data.as_mut_ptr(),
        cb_size: data.len() as u32,
        i2c_speed: NVAPI_I2C_SPEED_DEPRECATED,
        i2c_speed_khz: NVAPI_I2C_SPEED_100KHZ,
        port_id: port_id.unwrap_or(0),
        b_is_port_id_set: u32::from(port_id.is_some()),
    };
    write_fn(gpu, &mut info, &mut unknown) == 0
}

unsafe fn nvapi_i2c_read(
    read_fn: FnNvApiI2cEx,
    gpu: *mut c_void,
    dev_addr_7bit: u8,
    port_id: Option<u8>,
    reg: u8,
    data: &mut [u8],
) -> bool {
    let mut reg_byte = reg;
    let mut unknown: u32 = 0;
    let mut info = NV_I2C_INFO_V3 {
        version: (size_of::<NV_I2C_INFO_V3>() as u32) | (3 << 16),
        display_mask: 0,
        b_is_ddc_port: 0,
        i2c_dev_address: dev_addr_7bit << 1,
        pb_i2c_reg_address: &mut reg_byte,
        reg_addr_size: 1,
        pb_data: data.as_mut_ptr(),
        cb_size: data.len() as u32,
        i2c_speed: NVAPI_I2C_SPEED_DEPRECATED,
        i2c_speed_khz: NVAPI_I2C_SPEED_100KHZ,
        port_id: port_id.unwrap_or(0),
        b_is_port_id_set: u32::from(port_id.is_some()),
    };
    read_fn(gpu, &mut info, &mut unknown) == 0
}

unsafe fn ene_write_reg(
    write_fn: FnNvApiI2cEx,
    gpu: *mut c_void,
    addr: u8,
    port_id: Option<u8>,
    reg: u16,
    val: u8,
) -> bool {
    for _ in 0..2 {
        let mut reg_be = [(reg >> 8) as u8, (reg & 0xFF) as u8];
        if nvapi_i2c_write(write_fn, gpu, addr, port_id, 0x00, &mut reg_be) {
            let mut v = [val];
            if nvapi_i2c_write(write_fn, gpu, addr, port_id, 0x01, &mut v) {
                return true;
            }
        }
        thread::sleep(Duration::from_millis(2));
    }
    false
}

unsafe fn ene_read_reg(
    write_fn: FnNvApiI2cEx,
    read_fn: FnNvApiI2cEx,
    gpu: *mut c_void,
    addr: u8,
    port_id: Option<u8>,
    reg: u16,
) -> Option<u8> {
    let mut reg_be = [(reg >> 8) as u8, (reg & 0xFF) as u8];
    if !nvapi_i2c_write(write_fn, gpu, addr, port_id, 0x00, &mut reg_be) {
        return None;
    }
    let mut out = [0u8; 1];
    if nvapi_i2c_read(read_fn, gpu, addr, port_id, 0x81, &mut out) {
        Some(out[0])
    } else {
        None
    }
}

fn has_asus_gpu_nvapi() -> bool {
    unsafe {
        let module = load_system_dll("nvapi64.dll");
        if module.is_null() {
            return false;
        }

        let found = (|| -> bool {
            let qi_ptr = GetProcAddress(module, b"nvapi_QueryInterface\0".as_ptr());
            if qi_ptr.is_null() {
                return false;
            }
            let qi: FnNvApiQueryInterface = std::mem::transmute(qi_ptr);

            let (p_init, p_enum, p_pci, p_i2c_w, p_i2c_r) = (
                qi(NVAPI_ID_INITIALIZE),
                qi(NVAPI_ID_ENUM_PHYSICAL_GPUS),
                qi(NVAPI_ID_GPU_GET_PCI_IDENTIFIERS),
                qi(NVAPI_ID_I2C_WRITE_EX),
                qi(NVAPI_ID_I2C_READ_EX),
            );
            if p_init.is_null()
                || p_enum.is_null()
                || p_pci.is_null()
                || p_i2c_w.is_null()
                || p_i2c_r.is_null()
            {
                return false;
            }

            let nv_init: FnNvApiInitialize = std::mem::transmute(p_init);
            let nv_enum: FnNvApiEnumPhysicalGpus = std::mem::transmute(p_enum);
            let nv_pci: FnNvApiGetPciIds = std::mem::transmute(p_pci);
            let nv_i2c_w: FnNvApiI2cEx = std::mem::transmute(p_i2c_w);
            let nv_i2c_r: FnNvApiI2cEx = std::mem::transmute(p_i2c_r);

            if nv_init() != 0 {
                return false;
            }

            let mut handles = [null_mut::<c_void>(); NVAPI_MAX_PHYSICAL_GPUS];
            let mut count: u32 = 0;
            if nv_enum(handles.as_mut_ptr(), &mut count) != 0 || count == 0 {
                return false;
            }

            for &gpu in handles.iter().take(count as usize) {
                if gpu.is_null() {
                    continue;
                }
                let (mut dev_id, mut subsys_id, mut rev_id, mut ext_id) = (0u32, 0u32, 0u32, 0u32);
                if nv_pci(gpu, &mut dev_id, &mut subsys_id, &mut rev_id, &mut ext_id) != 0 {
                    continue;
                }
                if (subsys_id & 0xFFFF) != ASUS_PCI_SUBVENDOR {
                    continue;
                }
                for port in [Some(1u8), None, Some(0u8), Some(2u8)] {
                    if let Some(ch) = ene_read_reg(
                        nv_i2c_w,
                        nv_i2c_r,
                        gpu,
                        ASUS_GPU_ENE_ADDR,
                        port,
                        ENE_REG_DEVICE_NAME,
                    ) {
                        if ch.is_ascii_graphic() {
                            return true;
                        }
                    }
                }
            }
            false
        })();

        FreeLibrary(module);
        found
    }
}

fn apply_asus_gpu_nvapi(preset: RgbPreset, brightness_pct: u8) -> bool {
    unsafe {
        let module = load_system_dll("nvapi64.dll");
        if module.is_null() {
            return false;
        }

        let res = (|| -> bool {
            let qi_ptr = GetProcAddress(module, b"nvapi_QueryInterface\0".as_ptr());
            if qi_ptr.is_null() {
                return false;
            }
            let qi: FnNvApiQueryInterface = std::mem::transmute(qi_ptr);

            let p_init = qi(NVAPI_ID_INITIALIZE);
            let p_enum = qi(NVAPI_ID_ENUM_PHYSICAL_GPUS);
            let p_pci = qi(NVAPI_ID_GPU_GET_PCI_IDENTIFIERS);
            let p_i2c_w = qi(NVAPI_ID_I2C_WRITE_EX);
            let p_i2c_r = qi(NVAPI_ID_I2C_READ_EX);
            if p_init.is_null()
                || p_enum.is_null()
                || p_pci.is_null()
                || p_i2c_w.is_null()
                || p_i2c_r.is_null()
            {
                return false;
            }

            let nv_init: FnNvApiInitialize = std::mem::transmute(p_init);
            let nv_enum: FnNvApiEnumPhysicalGpus = std::mem::transmute(p_enum);
            let nv_pci: FnNvApiGetPciIds = std::mem::transmute(p_pci);
            let nv_i2c_w: FnNvApiI2cEx = std::mem::transmute(p_i2c_w);
            let nv_i2c_r: FnNvApiI2cEx = std::mem::transmute(p_i2c_r);

            if nv_init() != 0 {
                return false;
            }

            let mut handles = [null_mut::<c_void>(); NVAPI_MAX_PHYSICAL_GPUS];
            let mut count: u32 = 0;
            if nv_enum(handles.as_mut_ptr(), &mut count) != 0 || count == 0 {
                return false;
            }

            let (r, g, b) = preset.scaled_rgb(brightness_pct);
            let mut applied_any = false;

            for &gpu in handles.iter().take(count as usize) {
                if gpu.is_null() {
                    continue;
                }
                let (mut dev_id, mut subsys_id, mut rev_id, mut ext_id) = (0u32, 0u32, 0u32, 0u32);
                if nv_pci(gpu, &mut dev_id, &mut subsys_id, &mut rev_id, &mut ext_id) != 0 {
                    continue;
                }
                let sub_vendor = subsys_id & 0xFFFF;
                if sub_vendor != ASUS_PCI_SUBVENDOR {
                    continue;
                }

                // Probe ENE controller at 0x67 on internal GPU I2C bus (port 1 first, then default)
                let mut found_port: Option<Option<u8>> = None;
                for port in [Some(1u8), None, Some(0u8), Some(2u8)] {
                    if let Some(ch) = ene_read_reg(
                        nv_i2c_w,
                        nv_i2c_r,
                        gpu,
                        ASUS_GPU_ENE_ADDR,
                        port,
                        ENE_REG_DEVICE_NAME,
                    ) {
                        if ch.is_ascii_graphic() {
                            found_port = Some(port);
                            break;
                        }
                    }
                }

                let Some(port) = found_port else {
                    continue;
                };

                // Detect ENE V2 (e.g. "AUMA0-E6K5-1113" on RTX 5090) and LED count from config table
                let mut dev_name = String::new();
                for off in 0..16u16 {
                    if let Some(c) = ene_read_reg(
                        nv_i2c_w,
                        nv_i2c_r,
                        gpu,
                        ASUS_GPU_ENE_ADDR,
                        port,
                        ENE_REG_DEVICE_NAME + off,
                    ) {
                        if c == 0 {
                            break;
                        }
                        dev_name.push(c as char);
                    }
                }
                let is_v2 = dev_name.contains("E6K5");
                let led_count = ene_read_reg(
                    nv_i2c_w,
                    nv_i2c_r,
                    gpu,
                    ASUS_GPU_ENE_ADDR,
                    port,
                    ENE_REG_CONFIG_TABLE + 3,
                )
                .map(|n| (n as usize).clamp(1, 64))
                .unwrap_or(if is_v2 { 30 } else { 5 });

                // Switch to hardware Effect mode (0x8020 = 0x00)
                let mut ok =
                    ene_write_reg(nv_i2c_w, gpu, ASUS_GPU_ENE_ADDR, port, ENE_REG_DIRECT, 0x00);

                if preset == RgbPreset::Off {
                    ok &=
                        ene_write_reg(nv_i2c_w, gpu, ASUS_GPU_ENE_ADDR, port, ENE_REG_MODE, 0x00);
                } else {
                    ok &=
                        ene_write_reg(nv_i2c_w, gpu, ASUS_GPU_ENE_ADDR, port, ENE_REG_MODE, 0x01);
                }

                // Write every LED to the active Effect buffer using reliable single-byte ENE writes (R, B, G order)
                let color_base = if is_v2 {
                    ENE_REG_COLORS_EFFECT_V2
                } else {
                    ENE_REG_COLORS_EFFECT_V1
                };
                for led in 0..led_count {
                    let base = color_base + (led * 3) as u16;
                    ok &= ene_write_reg(nv_i2c_w, gpu, ASUS_GPU_ENE_ADDR, port, base, r);
                    ok &= ene_write_reg(nv_i2c_w, gpu, ASUS_GPU_ENE_ADDR, port, base + 1, b);
                    ok &= ene_write_reg(nv_i2c_w, gpu, ASUS_GPU_ENE_ADDR, port, base + 2, g);
                }

                // Apply changes twice (5ms apart) so the ENE MCU reliably latches the new frame
                thread::sleep(Duration::from_millis(5));
                ok &= ene_write_reg(nv_i2c_w, gpu, ASUS_GPU_ENE_ADDR, port, ENE_REG_APPLY, 0x01);
                thread::sleep(Duration::from_millis(5));
                let _ = ene_write_reg(nv_i2c_w, gpu, ASUS_GPU_ENE_ADDR, port, ENE_REG_APPLY, 0x01);
                if ok {
                    applied_any = true;
                }
            }

            applied_any
        })();

        FreeLibrary(module);
        res
    }
}

// ============================================================================
// 3. RAM: Kingston FURY DDR5 (AMD PIIX4 SMBus via embedded PawnIO SmbusPIIX4)
// ============================================================================

const E_ACCESSDENIED: i32 = 0x8007_0005u32 as i32;
const I2C_SMBUS_WRITE: u64 = 0;
const I2C_SMBUS_READ: u64 = 1;
const I2C_SMBUS_BYTE_DATA: u64 = 2;

// Kingston FURY DDR5 SMBus RGB addresses (never touches SPD EEPROM 0x50..0x57)
const FURY_ADDRS: &[u8] = &[0x60, 0x61, 0x62, 0x63, 0x64, 0x65, 0x66, 0x67];
const FURY_REG_APPLY: u8 = 0x08;
const FURY_BEGIN_TRNSFR: u8 = 0x53; // 'S'
const FURY_END_TRNSFR: u8 = 0x44; // 'D'
const FURY_REG_MODE: u8 = 0x09;
const FURY_REG_NUM_COLORS: u8 = 0x0C;
const FURY_REG_BRIGHTNESS: u8 = 0x20;
const FURY_REG_COLOR_R: u8 = 0x31;
const FURY_REG_COLOR_G: u8 = 0x32;
const FURY_REG_COLOR_B: u8 = 0x33;

type FnPawnIoOpen = unsafe extern "system" fn(*mut HANDLE) -> i32;
type FnPawnIoLoad = unsafe extern "system" fn(HANDLE, *const u8, usize) -> i32;
type FnPawnIoExecute = unsafe extern "system" fn(
    HANDLE,
    *const u8,
    *const u64,
    usize,
    *mut u64,
    usize,
    *mut usize,
) -> i32;
type FnPawnIoClose = unsafe extern "system" fn(HANDLE) -> i32;

enum RamResult {
    Applied(usize),
    NoPawnIo,
    NeedsAdmin,
    NotFound(String),
}

unsafe fn piix4_smbus_read_byte(
    execute: FnPawnIoExecute,
    handle: HANDLE,
    addr: u8,
    reg: u8,
) -> Option<u8> {
    // SmbusPIIX4 ioctl_smbus_xfer ABI: [addr, read_write, command, size, data[0..5]]
    let mut in_buf = [0u64; 9];
    in_buf[0] = addr as u64;
    in_buf[1] = I2C_SMBUS_READ;
    in_buf[2] = reg as u64;
    in_buf[3] = I2C_SMBUS_BYTE_DATA;

    let mut out_buf = [0u64; 5];
    let mut out_size: usize = 0;
    let hr = execute(
        handle,
        b"ioctl_smbus_xfer\0".as_ptr(),
        in_buf.as_ptr(),
        in_buf.len(),
        out_buf.as_mut_ptr(),
        out_buf.len(),
        &mut out_size,
    );
    if hr >= 0 && out_size >= 1 {
        Some((out_buf[0] & 0xFF) as u8)
    } else {
        None
    }
}

unsafe fn piix4_smbus_write_byte_hr(
    execute: FnPawnIoExecute,
    handle: HANDLE,
    addr: u8,
    reg: u8,
    val: u8,
) -> i32 {
    let mut in_buf = [0u64; 9];
    in_buf[0] = addr as u64;
    in_buf[1] = I2C_SMBUS_WRITE;
    in_buf[2] = reg as u64;
    in_buf[3] = I2C_SMBUS_BYTE_DATA;
    in_buf[4] = val as u64;

    let mut out_buf = [0u64; 5];
    let mut out_size: usize = 0;
    execute(
        handle,
        b"ioctl_smbus_xfer\0".as_ptr(),
        in_buf.as_ptr(),
        in_buf.len(),
        out_buf.as_mut_ptr(),
        out_buf.len(),
        &mut out_size,
    )
}

unsafe fn piix4_select_port(execute: FnPawnIoExecute, handle: HANDLE, port: u64) -> bool {
    let in_buf = [port];
    let mut out_size: usize = 0;
    execute(
        handle,
        b"ioctl_piix4_port_sel\0".as_ptr(),
        in_buf.as_ptr(),
        in_buf.len(),
        null_mut(),
        0,
        &mut out_size,
    ) >= 0
}

unsafe fn piix4_smbus_read_byte_retry(
    execute: FnPawnIoExecute,
    handle: HANDLE,
    addr: u8,
    reg: u8,
) -> Option<u8> {
    for _ in 0..3 {
        if let Some(v) = piix4_smbus_read_byte(execute, handle, addr, reg) {
            return Some(v);
        }
        thread::sleep(Duration::from_millis(4));
    }
    None
}

unsafe fn is_kingston_fury_slot(execute: FnPawnIoExecute, handle: HANDLE, addr: u8) -> bool {
    // Safety check: only target Kingston FURY DDR5 RGB addresses (0x60..=0x67, never SPD 0x50..=0x57),
    // and verify BOTH the RGB controller at `addr` AND the matching DIMM slot's SPD hub at `addr - 0x10` ACK.
    let Some(spd_addr) = addr.checked_sub(0x10) else {
        return false;
    };
    piix4_smbus_read_byte_retry(execute, handle, spd_addr, 0x00).is_some()
        && piix4_smbus_read_byte_retry(execute, handle, addr, 0x00).is_some()
}

enum RamProbe {
    Found,
    NeedsAdmin,
    NotFound,
}

fn has_kingston_fury_ram_smbus(ram_cache: &Mutex<Option<(u64, Vec<u8>)>>) -> RamProbe {
    unsafe {
        let module = load_pawnio_dll();
        if module.is_null() {
            return RamProbe::NotFound;
        }

        let load_fn = |name: &[u8]| -> Option<*const c_void> {
            let p = GetProcAddress(module, name.as_ptr());
            if p.is_null() { None } else { Some(p) }
        };

        let (open, load, execute, close): (
            FnPawnIoOpen,
            FnPawnIoLoad,
            FnPawnIoExecute,
            FnPawnIoClose,
        ) = match (
            load_fn(b"pawnio_open\0"),
            load_fn(b"pawnio_load\0"),
            load_fn(b"pawnio_execute\0"),
            load_fn(b"pawnio_close\0"),
        ) {
            (Some(a), Some(b), Some(c), Some(d)) => (
                std::mem::transmute(a),
                std::mem::transmute(b),
                std::mem::transmute(c),
                std::mem::transmute(d),
            ),
            _ => {
                FreeLibrary(module);
                return RamProbe::NotFound;
            }
        };

        let mut handle: HANDLE = null_mut();
        let hr_open = open(&mut handle);
        if hr_open < 0 || handle.is_null() {
            FreeLibrary(module);
            return if hr_open == E_ACCESSDENIED {
                RamProbe::NeedsAdmin
            } else {
                RamProbe::NotFound
            };
        }
        if load(handle, SMBUS_PIIX4_BIN.as_ptr(), SMBUS_PIIX4_BIN.len()) < 0 {
            close(handle);
            FreeLibrary(module);
            return RamProbe::NotFound;
        }

        let mut found = false;
        for port in 0..=4u64 {
            let _ = piix4_select_port(execute, handle, port);
            let mut addrs = Vec::new();
            for &addr in FURY_ADDRS {
                if is_kingston_fury_slot(execute, handle, addr) {
                    addrs.push(addr);
                }
            }
            if !addrs.is_empty() {
                if let Ok(mut g) = ram_cache.lock() {
                    *g = Some((port, addrs));
                }
                found = true;
                break;
            }
        }

        close(handle);
        FreeLibrary(module);
        if found {
            RamProbe::Found
        } else {
            RamProbe::NotFound
        }
    }
}

fn apply_kingston_fury_ram_smbus(
    preset: RgbPreset,
    brightness_pct: u8,
    ram_cache: &Mutex<Option<(u64, Vec<u8>)>>,
) -> RamResult {
    unsafe {
        let module = load_pawnio_dll();
        if module.is_null() {
            return RamResult::NoPawnIo;
        }

        let load_fn = |name: &[u8]| -> Option<*const c_void> {
            let p = GetProcAddress(module, name.as_ptr());
            if p.is_null() { None } else { Some(p) }
        };

        let (open, load, execute, close): (
            FnPawnIoOpen,
            FnPawnIoLoad,
            FnPawnIoExecute,
            FnPawnIoClose,
        ) = match (
            load_fn(b"pawnio_open\0"),
            load_fn(b"pawnio_load\0"),
            load_fn(b"pawnio_execute\0"),
            load_fn(b"pawnio_close\0"),
        ) {
            (Some(a), Some(b), Some(c), Some(d)) => (
                std::mem::transmute(a),
                std::mem::transmute(b),
                std::mem::transmute(c),
                std::mem::transmute(d),
            ),
            _ => {
                FreeLibrary(module);
                return RamResult::NoPawnIo;
            }
        };

        let mut handle: HANDLE = null_mut();
        let hr_open = open(&mut handle);
        if hr_open < 0 || handle.is_null() {
            FreeLibrary(module);
            return if hr_open == E_ACCESSDENIED {
                RamResult::NeedsAdmin
            } else {
                RamResult::NoPawnIo
            };
        }

        let hr_load = load(handle, SMBUS_PIIX4_BIN.as_ptr(), SMBUS_PIIX4_BIN.len());
        if hr_load < 0 {
            close(handle);
            FreeLibrary(module);
            return RamResult::NotFound(format!("RAM load err {:#x}", hr_load as u32));
        }

        // Scale RGB channels directly for reliable 20% / 50% / 100% brightness in Static mode
        let (r, g, b) = preset.scaled_rgb(brightness_pct);
        let brightness = if preset == RgbPreset::Off { 0x00 } else { 0x64 };
        let mut applied_sticks = 0usize;
        let mut last_write_err = String::new();

        // Reuse cached (port, [addrs...]) after first discovery so we never spam NACK probes
        // to empty DIMM slots on subsequent clicks (which can leave PIIX4 SMBus dirty).
        let cached = ram_cache.lock().ok().and_then(|g| g.clone());
        let target: Option<(u64, Vec<u8>)> = if let Some(c) = cached {
            Some(c)
        } else {
            let mut found = None;
            for port in 0..=4u64 {
                let _ = piix4_select_port(execute, handle, port);
                let mut addrs = Vec::new();
                for &addr in FURY_ADDRS {
                    if is_kingston_fury_slot(execute, handle, addr) {
                        addrs.push(addr);
                    }
                }
                if !addrs.is_empty() {
                    found = Some((port, addrs));
                    break;
                }
            }
            if let Some(ref f) = found {
                if let Ok(mut g) = ram_cache.lock() {
                    *g = Some(f.clone());
                }
            }
            found
        };

        if let Some((port, addrs)) = target {
            let _ = piix4_select_port(execute, handle, port);
            thread::sleep(Duration::from_millis(5));

            let writes = [
                (FURY_REG_APPLY, FURY_BEGIN_TRNSFR, 20u64),
                (FURY_REG_MODE, 0x00, 5u64),
                (FURY_REG_NUM_COLORS, 0x01, 5u64),
                (FURY_REG_BRIGHTNESS, brightness, 5u64),
                (FURY_REG_COLOR_R, r, 5u64),
                (FURY_REG_COLOR_G, g, 5u64),
                (FURY_REG_COLOR_B, b, 5u64),
                (FURY_REG_APPLY, FURY_END_TRNSFR, 20u64),
            ];

            for addr in addrs {
                let mut stick_ok = false;
                for _tx_attempt in 0..3 {
                    let mut ok = true;
                    for (reg, val, delay_ms) in writes {
                        let mut hr = -1i32;
                        for _attempt in 0..3 {
                            hr = piix4_smbus_write_byte_hr(execute, handle, addr, reg, val);
                            if hr >= 0 {
                                break;
                            }
                            thread::sleep(Duration::from_millis(10));
                        }
                        if hr < 0 {
                            if last_write_err.is_empty() {
                                last_write_err = format!(
                                    "RAM write fail p{} {:#04x} reg={:#04x} hr={:#x}",
                                    port, addr, reg, hr as u32
                                );
                            }
                            ok = false;
                            break;
                        }
                        thread::sleep(Duration::from_millis(delay_ms));
                    }
                    if ok {
                        stick_ok = true;
                        break;
                    }
                    thread::sleep(Duration::from_millis(25));
                }

                if stick_ok {
                    applied_sticks += 1;
                }
                thread::sleep(Duration::from_millis(25));
            }
        }

        let diag = if applied_sticks == 0 {
            if !last_write_err.is_empty() {
                last_write_err
            } else {
                "RAM: no 0x60-0x67 DIMM match".to_string()
            }
        } else {
            String::new()
        };

        close(handle);
        FreeLibrary(module);

        if applied_sticks > 0 {
            RamResult::Applied(applied_sticks)
        } else {
            RamResult::NotFound(diag)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preset_roundtrip_and_rgb() {
        assert_eq!(RgbPreset::from_str("off"), Some(RgbPreset::Off));
        assert_eq!(RgbPreset::from_str("RED"), Some(RgbPreset::Red));
        assert_eq!(RgbPreset::from_str("Green"), Some(RgbPreset::Green));
        assert_eq!(RgbPreset::from_str("blue"), Some(RgbPreset::Blue));
        assert_eq!(RgbPreset::from_str("none"), None);

        assert_eq!(RgbPreset::Off.rgb(), (0, 0, 0));
        assert_eq!(RgbPreset::Red.rgb(), (255, 0, 0));
        assert_eq!(RgbPreset::Green.rgb(), (0, 255, 0));
        assert_eq!(RgbPreset::Blue.rgb(), (0, 0, 255));
    }

    #[test]
    fn ite_effect_packet_layout() {
        let pkt = build_ite_effect_packet(2, RgbPreset::Red, 100, 64);
        assert_eq!(pkt.len(), 64);
        assert_eq!(pkt[0], 0xCC);
        assert_eq!(pkt[1], 0x22);
        assert_eq!(u32::from_le_bytes([pkt[2], pkt[3], pkt[4], pkt[5]]), 0x04);
        assert_eq!(pkt[11], 0x01); // Static
        assert_eq!(pkt[12], 0x64); // 100% brightness
        assert_eq!(&pkt[14..18], &[0x00, 0x00, 0xFF, 0x00]); // BGR0 for Red
        assert_eq!(pkt[32], 0x01);

        let dim = build_ite_effect_packet(0, RgbPreset::Green, 20, 64);
        assert_eq!(dim[12], 20);
        assert_eq!(RgbPreset::Red.scaled_rgb(20), (51, 0, 0));
        assert_eq!(RgbPreset::Green.scaled_rgb(50), (0, 127, 0));

        let off = build_ite_effect_packet(0, RgbPreset::Off, 100, 64);
        assert_eq!(off[12], 0x00);
        assert_eq!(&off[14..18], &[0x00, 0x00, 0x00, 0x00]);

        let apply = build_ite_apply_packet(64);
        assert_eq!(&apply[0..3], &[0xCC, 0x28, 0xFF]);
    }

    #[test]
    fn smbus_piix4_module_embedded() {
        assert!(SMBUS_PIIX4_BIN.len() > 10_000);
    }

    #[test]
    #[ignore]
    fn diag_rgb_hardware() {
        println!("=== 1. HID Probe (VID 0x048D) ===");
        unsafe {
            let mut hid_guid: GUID = zeroed();
            HidD_GetHidGuid(&mut hid_guid);
            let dev_info = SetupDiGetClassDevsW(
                &hid_guid,
                null(),
                null_mut(),
                DIGCF_PRESENT | DIGCF_DEVICEINTERFACE,
            );
            if !dev_info.is_null() && dev_info != INVALID_HANDLE_VALUE {
                let mut idx: DWORD = 0;
                let mut detail_ok = 0u32;
                let mut open_ok = 0u32;
                loop {
                    let mut if_data: SP_DEVICE_INTERFACE_DATA = zeroed();
                    if_data.cbSize = size_of::<SP_DEVICE_INTERFACE_DATA>() as DWORD;
                    if SetupDiEnumDeviceInterfaces(dev_info, null(), &hid_guid, idx, &mut if_data) == 0 {
                        break;
                    }
                    idx += 1;
                    let mut req_size: DWORD = 0;
                    SetupDiGetDeviceInterfaceDetailW(dev_info, &if_data, null_mut(), 0, &mut req_size, null_mut());
                    if req_size < 8 || req_size > 4096 { continue; }
                    let mut detail_buf = vec![0u8; req_size as usize];
                    let cb_size: DWORD = if size_of::<usize>() == 8 { 8 } else { 6 };
                    detail_buf[0..4].copy_from_slice(&cb_size.to_le_bytes());
                    if SetupDiGetDeviceInterfaceDetailW(dev_info, &if_data, detail_buf.as_mut_ptr() as *mut c_void, req_size, null_mut(), null_mut()) == 0 {
                        continue;
                    }
                    detail_ok += 1;
                    let path_ptr = detail_buf.as_ptr().add(4) as *const u16;
                    let path_len = (0..1024).take_while(|&i| *path_ptr.add(i) != 0).count();
                    let path_str = String::from_utf16_lossy(std::slice::from_raw_parts(path_ptr, path_len));
                    if path_str.to_ascii_lowercase().contains("vid_048d") {
                        println!("  Found 048D path: {}", path_str);
                    }
                    let handle = CreateFileW(path_ptr, GENERIC_READ | GENERIC_WRITE, FILE_SHARE_READ | FILE_SHARE_WRITE, null(), OPEN_EXISTING, 0, null_mut());
                    if handle == INVALID_HANDLE_VALUE || handle.is_null() {
                        if path_str.to_ascii_lowercase().contains("vid_048d") {
                            println!("    CreateFileW(RW) failed, err={}", GetLastError());
                        }
                        continue;
                    }
                    open_ok += 1;
                    let mut attrs: HIDD_ATTRIBUTES = zeroed();
                    attrs.Size = size_of::<HIDD_ATTRIBUTES>() as ULONG;
                    if HidD_GetAttributes(handle, &mut attrs) != 0 && attrs.VendorID == ITE_VID {
                        let mut preparsed: *mut c_void = null_mut();
                        let mut caps: HIDP_CAPS = zeroed();
                        if HidD_GetPreparsedData(handle, &mut preparsed) != 0 && !preparsed.is_null() {
                            let _ = HidP_GetCaps(preparsed, &mut caps);
                            HidD_FreePreparsedData(preparsed);
                        }
                        println!(
                            "  ITE HID (RW ok): VID={:#06x} PID={:#06x} UsagePage={:#06x} Usage={:#06x} FeatLen={} OutLen={}",
                            attrs.VendorID, attrs.ProductID, caps.UsagePage, caps.Usage, caps.FeatureReportByteLength, caps.OutputReportByteLength
                        );
                    }
                    CloseHandle(handle);
                }
                println!("  HID summary: total_ifaces={} detail_ok={} open_rw_ok={}", idx, detail_ok, open_ok);
                SetupDiDestroyDeviceInfoList(dev_info);
            }
        }

        println!("=== 2. NVAPI GPU I2C Probe ===");
        unsafe {
            let dll = to_wide("nvapi64.dll");
            let module = LoadLibraryW(dll.as_ptr());
            println!("  nvapi64.dll loaded: {}", !module.is_null());
            if !module.is_null() {
                let qi: FnNvApiQueryInterface = std::mem::transmute(GetProcAddress(module, b"nvapi_QueryInterface\0".as_ptr()));
                let nv_init: FnNvApiInitialize = std::mem::transmute(qi(NVAPI_ID_INITIALIZE));
                let nv_enum: FnNvApiEnumPhysicalGpus = std::mem::transmute(qi(NVAPI_ID_ENUM_PHYSICAL_GPUS));
                let nv_pci: FnNvApiGetPciIds = std::mem::transmute(qi(NVAPI_ID_GPU_GET_PCI_IDENTIFIERS));
                let nv_i2c_w: FnNvApiI2cEx = std::mem::transmute(qi(NVAPI_ID_I2C_WRITE_EX));
                let nv_i2c_r: FnNvApiI2cEx = std::mem::transmute(qi(NVAPI_ID_I2C_READ_EX));
                println!("  NvAPI_Initialize: {}", nv_init());
                let mut handles = [null_mut::<c_void>(); NVAPI_MAX_PHYSICAL_GPUS];
                let mut count: u32 = 0;
                println!("  NvAPI_EnumPhysicalGPUs: {} (count={})", nv_enum(handles.as_mut_ptr(), &mut count), count);
                for &gpu in handles.iter().take(count as usize) {
                    let (mut dev_id, mut subsys_id, mut rev_id, mut ext_id) = (0u32, 0u32, 0u32, 0u32);
                    let r = nv_pci(gpu, &mut dev_id, &mut subsys_id, &mut rev_id, &mut ext_id);
                    println!("  GPU PCI: res={} dev={:#010x} subsys={:#010x} (subvendor={:#06x})", r, dev_id, subsys_id, subsys_id & 0xFFFF);
                    for addr in [0x67u8, 0x4E, 0x29] {
                        for port in [Some(1u8), None, Some(0u8), Some(2u8)] {
                            if let Some(ch) = ene_read_reg(nv_i2c_w, nv_i2c_r, gpu, addr, port, ENE_REG_DEVICE_NAME) {
                                let mut name = String::new();
                                for off in 0..16u16 {
                                    if let Some(c) = ene_read_reg(nv_i2c_w, nv_i2c_r, gpu, addr, port, ENE_REG_DEVICE_NAME + off) {
                                        if c == 0 { break; }
                                        name.push(c as char);
                                    }
                                }
                                let mut cfg = [0u8; 16];
                                for off in 0..16u16 {
                                    cfg[off as usize] = ene_read_reg(nv_i2c_w, nv_i2c_r, gpu, addr, port, 0x1C00 + off).unwrap_or(0);
                                }
                                let cur_dir = ene_read_reg(nv_i2c_w, nv_i2c_r, gpu, addr, port, ENE_REG_DIRECT);
                                let cur_mode = ene_read_reg(nv_i2c_w, nv_i2c_r, gpu, addr, port, ENE_REG_MODE);
                                let mut c_eff = [0u8; 18];
                                for off in 0..18u16 {
                                    c_eff[off as usize] = ene_read_reg(nv_i2c_w, nv_i2c_r, gpu, addr, port, ENE_REG_COLORS_EFFECT_V2 + off).unwrap_or(0);
                                }
                                println!(
                                    "    HIT addr={:#04x} port={:?} ch={:#04x} name={:?} cfg={:02x?} dir={:?} mode={:?} eff_v2={:02x?}",
                                    addr, port, ch, name, cfg, cur_dir, cur_mode, c_eff
                                );
                            }
                        }
                    }
                }
                FreeLibrary(module);
            }
        }

        println!("=== 3. PawnIO SMBus Probe ===");
        unsafe {
            let candidates = ["PawnIOLib.dll", "C:\\Program Files\\PawnIO\\PawnIOLib.dll"];
            let mut module = null_mut();
            for p in candidates {
                let w = to_wide(p);
                let h = LoadLibraryW(w.as_ptr());
                if !h.is_null() {
                    println!("  Loaded {}", p);
                    module = h;
                    break;
                }
            }
            if !module.is_null() {
                let open: FnPawnIoOpen = std::mem::transmute(GetProcAddress(module, b"pawnio_open\0".as_ptr()));
                let load: FnPawnIoLoad = std::mem::transmute(GetProcAddress(module, b"pawnio_load\0".as_ptr()));
                let execute: FnPawnIoExecute = std::mem::transmute(GetProcAddress(module, b"pawnio_execute\0".as_ptr()));
                let close: FnPawnIoClose = std::mem::transmute(GetProcAddress(module, b"pawnio_close\0".as_ptr()));
                let mut handle: HANDLE = null_mut();
                let hr_open = open(&mut handle);
                println!("  pawnio_open: {:#010x}", hr_open as u32);
                if hr_open >= 0 && !handle.is_null() {
                    let hr_load = load(handle, SMBUS_PIIX4_BIN.as_ptr(), SMBUS_PIIX4_BIN.len());
                    println!("  pawnio_load(SmbusPIIX4): {:#010x}", hr_load as u32);
                    if hr_load >= 0 {
                        let mut id_out = [0u64; 4];
                        let mut id_sz = 0usize;
                        let hr_id = execute(handle, b"ioctl_identity\0".as_ptr(), null(), 0, id_out.as_mut_ptr(), id_out.len(), &mut id_sz);
                        println!("  ioctl_identity: hr={:#010x} out_sz={} out={:x?}", hr_id as u32, id_sz, &id_out[..id_sz.min(4)]);
                        for port in [0u64, 1u64] {
                            let ps = piix4_select_port(execute, handle, port);
                            println!("  port_sel({}): {}", port, ps);
                            for &addr in FURY_ADDRS {
                                let b1 = piix4_smbus_read_byte(execute, handle, addr, 0x01);
                                let b2 = piix4_smbus_read_byte(execute, handle, addr, 0x02);
                                let b3 = piix4_smbus_read_byte(execute, handle, addr, 0x03);
                                let b4 = piix4_smbus_read_byte(execute, handle, addr, 0x04);
                                println!("    addr={:#04x}: {:?} {:?} {:?} {:?}", addr, b1, b2, b3, b4);
                            }
                        }
                    }
                    close(handle);
                }
                FreeLibrary(module);
            } else {
                println!("  PawnIOLib.dll not found");
            }
        }
    }
}
