use std::collections::HashMap;
use std::ffi::c_void;
use std::mem::{size_of, zeroed};
use std::ptr::{null, null_mut};
use std::time::Instant;

use crate::pawnio::{PawnIoCpuTemp, PawnIoInitError};
use crate::win32::*;

#[derive(Debug, Clone, Default)]
pub struct GpuSnapshot {
    pub index: usize,
    pub name: String,
    pub usage_pct: Option<f32>,
    pub vram_used_gb: Option<f32>,
    pub vram_total_gb: Option<f32>,
    pub temp_c: Option<f32>,
    pub power_w: Option<f32>,
}

#[derive(Debug, Clone, Default)]
pub struct TelemetrySnapshot {
    pub cpu_usage_pct: f32,
    pub cpu_temp_c: Option<f32>,
    pub cpu_power_w: Option<f32>,
    pub cpu_temp_source: &'static str,
    pub cpu_temp_needs_admin: bool,
    pub ram_used_gb: f32,
    pub ram_total_gb: f32,
    pub ram_usage_pct: f32,
    pub gpu_usage_pct: Option<f32>,
    pub vram_used_gb: Option<f32>,
    pub vram_total_gb: Option<f32>,
    pub gpu_temp_c: Option<f32>,
    pub gpu_power_w: Option<f32>,
    pub gpus: Vec<GpuSnapshot>,
    pub gpu_source: &'static str,
    pub net_rx_bps: f64,
    pub net_tx_bps: f64,
    pub disk_read_bps: f64,
    pub disk_write_bps: f64,
    pub disk_total_bps: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DriveInfo {
    pub letter: char,
    pub root: String,
    pub used_gb: f64,
    pub total_gb: f64,
    pub used_pct: f32,
}

pub fn sample_mounted_drives(include_remote: bool) -> Vec<DriveInfo> {
    let mut drives = Vec::new();
    let mask = unsafe { GetLogicalDrives() };
    let gb = 1024.0 * 1024.0 * 1024.0;

    for i in 0..26u32 {
        if (mask & (1u32 << i)) == 0 {
            continue;
        }
        let letter = (b'A' + i as u8) as char;
        let root = format!("{}:\\", letter);
        let wide = to_wide(&root);
        unsafe {
            let dtype = GetDriveTypeW(wide.as_ptr());
            let wanted = dtype == DRIVE_FIXED
                || dtype == DRIVE_REMOVABLE
                || (include_remote && dtype == DRIVE_REMOTE);
            if !wanted {
                continue;
            }
            let (mut avail, mut total, mut free) = (0u64, 0u64, 0u64);
            if GetDiskFreeSpaceExW(wide.as_ptr(), &mut avail, &mut total, &mut free) == 0
                || total == 0
            {
                continue;
            }
            let used = total.saturating_sub(free);
            let used_gb = used as f64 / gb;
            let total_gb = total as f64 / gb;
            let used_pct = ((used as f64 / total as f64) * 100.0).clamp(0.0, 100.0) as f32;
            drives.push(DriveInfo {
                letter,
                root,
                used_gb,
                total_gb,
                used_pct,
            });
        }
    }
    drives
}

#[derive(Debug, Clone, Default)]
pub struct SystemInfoSnapshot {
    pub ip_addr: String,
    pub tcp_established: u32,
    pub tcp_total: u32,
    pub process_count: u32,
    pub thread_count: u32,
    pub handle_count: u32,
    pub commit_used_gb: f32,
    pub commit_limit_gb: f32,
    pub time_str: String,
    pub date_str: String,
    pub uptime_secs: u64,
    pub c_free_gb: Option<f32>,
    pub c_total_gb: Option<f32>,
}

pub fn sample_system_info() -> SystemInfoSnapshot {
    let mut info = SystemInfoSnapshot {
        ip_addr: read_primary_ipv4().unwrap_or_else(|| "--".to_string()),
        ..Default::default()
    };

    let (est, tot) = read_tcp_counts();
    info.tcp_established = est;
    info.tcp_total = tot;

    unsafe {
        let mut perf: PERFORMANCE_INFORMATION = zeroed();
        perf.cb = size_of::<PERFORMANCE_INFORMATION>() as DWORD;
        if K32GetPerformanceInfo(&mut perf, perf.cb) != 0 {
            info.process_count = perf.ProcessCount;
            info.thread_count = perf.ThreadCount;
            info.handle_count = perf.HandleCount;
            let page = perf.PageSize as f64;
            let gb = 1024.0 * 1024.0 * 1024.0;
            info.commit_used_gb = ((perf.CommitTotal as f64) * page / gb) as f32;
            info.commit_limit_gb = ((perf.CommitLimit as f64) * page / gb) as f32;
        }

        let mut st: SYSTEMTIME = zeroed();
        GetLocalTime(&mut st);
        let dow = match st.wDayOfWeek {
            0 => "Sun",
            1 => "Mon",
            2 => "Tue",
            3 => "Wed",
            4 => "Thu",
            5 => "Fri",
            6 => "Sat",
            _ => "",
        };
        let mon = match st.wMonth {
            1 => "Jan",
            2 => "Feb",
            3 => "Mar",
            4 => "Apr",
            5 => "May",
            6 => "Jun",
            7 => "Jul",
            8 => "Aug",
            9 => "Sep",
            10 => "Oct",
            11 => "Nov",
            12 => "Dec",
            _ => "",
        };
        info.time_str = format!("{:02}:{:02}:{:02}", st.wHour, st.wMinute, st.wSecond);
        info.date_str = format!("{} {:02} {}", dow, st.wDay, mon);

        info.uptime_secs = GetTickCount64() / 1000;

        let root = to_wide("C:\\");
        let (mut avail, mut total, mut free) = (0u64, 0u64, 0u64);
        if GetDiskFreeSpaceExW(root.as_ptr(), &mut avail, &mut total, &mut free) != 0 && total > 0 {
            let gb = 1024.0 * 1024.0 * 1024.0;
            info.c_free_gb = Some((avail as f64 / gb) as f32);
            info.c_total_gb = Some((total as f64 / gb) as f32);
        }
    }

    info
}

fn read_primary_ipv4() -> Option<String> {
    unsafe {
        let mut size: ULONG = 0;
        let _ = GetIpAddrTable(null_mut(), &mut size, 0);
        if size < 4 || size > 1_048_576 {
            return None;
        }
        let mut buf = vec![0u32; (size as usize).div_ceil(size_of::<u32>())];
        let mut buf_bytes = (buf.len() * size_of::<u32>()) as ULONG;
        if GetIpAddrTable(buf.as_mut_ptr() as *mut c_void, &mut buf_bytes, 0) != 0 {
            return None;
        }
        let count = buf[0] as usize;
        let byte_len = buf.len() * size_of::<u32>();
        let rows_ptr = (buf.as_ptr() as *const u8).add(4) as *const MIB_IPADDRROW;
        let max_rows = byte_len.saturating_sub(4) / size_of::<MIB_IPADDRROW>();
        let mut fallback: Option<String> = None;

        for i in 0..count.min(max_rows) {
            let row = std::ptr::read_unaligned(rows_ptr.add(i));
            let b = row.dwAddr.to_le_bytes();
            if b[0] == 0 || b[0] == 127 {
                continue; // skip 0.0.0.0 and 127.x.x.x loopback
            }
            if b[0] == 169 && b[1] == 254 {
                continue; // skip link-local APIPA
            }
            let ip = format!("{}.{}.{}.{}", b[0], b[1], b[2], b[3]);
            // Prefer standard LAN ranges (192.168.x.x, 10.x.x.x, 172.16-31.x.x)
            if b[0] == 192 && b[1] == 168
                || b[0] == 10
                || (b[0] == 172 && (16..=31).contains(&b[1]))
            {
                return Some(ip);
            }
            if fallback.is_none() {
                fallback = Some(ip);
            }
        }
        fallback
    }
}

fn read_tcp_counts() -> (u32, u32) {
    unsafe {
        let mut size: ULONG = 0;
        let _ = GetTcpTable(null_mut(), &mut size, 0);
        if size < 4 || size > 4_194_304 {
            return (0, 0);
        }
        let mut buf = vec![0u32; (size as usize).div_ceil(size_of::<u32>())];
        let mut buf_bytes = (buf.len() * size_of::<u32>()) as ULONG;
        if GetTcpTable(buf.as_mut_ptr() as *mut c_void, &mut buf_bytes, 0) != 0 {
            return (0, 0);
        }
        let count = buf[0] as usize;
        let byte_len = buf.len() * size_of::<u32>();
        let rows_ptr = (buf.as_ptr() as *const u8).add(4) as *const MIB_TCPROW;
        let max_rows = byte_len.saturating_sub(4) / size_of::<MIB_TCPROW>();
        let mut est = 0u32;
        let actual = count.min(max_rows);
        for i in 0..actual {
            let row = std::ptr::read_unaligned(rows_ptr.add(i));
            if row.dwState == MIB_TCP_STATE_ESTAB {
                est += 1;
            }
        }
        (est, actual as u32)
    }
}

// ============================================================================
// NVIDIA NVML dynamic bindings
// ============================================================================

#[repr(C)]
struct NvmlUtilization {
    gpu: u32,
    memory: u32,
}

#[repr(C)]
struct NvmlMemory {
    total: u64,
    free: u64,
    used: u64,
}

type FnNvmlInit = unsafe extern "C" fn() -> i32;
type FnNvmlShutdown = unsafe extern "C" fn() -> i32;
type FnNvmlDeviceGetCount = unsafe extern "C" fn(*mut u32) -> i32;
type FnNvmlDeviceGetHandleByIndex = unsafe extern "C" fn(u32, *mut *mut c_void) -> i32;
type FnNvmlDeviceGetName = unsafe extern "C" fn(*mut c_void, *mut u8, u32) -> i32;
type FnNvmlDeviceGetUtilizationRates =
    unsafe extern "C" fn(*mut c_void, *mut NvmlUtilization) -> i32;
type FnNvmlDeviceGetMemoryInfo = unsafe extern "C" fn(*mut c_void, *mut NvmlMemory) -> i32;
type FnNvmlDeviceGetTemperature = unsafe extern "C" fn(*mut c_void, u32, *mut u32) -> i32;
type FnNvmlDeviceGetPowerUsage = unsafe extern "C" fn(*mut c_void, *mut u32) -> i32;

const NVML_TEMPERATURE_GPU: u32 = 0;

struct NvmlBackend {
    module: HMODULE,
    devices: Vec<(*mut c_void, String)>,
    shutdown: FnNvmlShutdown,
    get_util: FnNvmlDeviceGetUtilizationRates,
    get_mem: FnNvmlDeviceGetMemoryInfo,
    get_temp: FnNvmlDeviceGetTemperature,
    get_power: Option<FnNvmlDeviceGetPowerUsage>,
}

impl NvmlBackend {
    unsafe fn try_init() -> Option<Self> {
        let mut module = load_system_dll("nvml.dll");
        if module.is_null() {
            module = load_dll_from_path("C:\\Program Files\\NVIDIA Corporation\\NVSMI\\nvml.dll");
        }
        if module.is_null() {
            return None;
        }

        let load_fn = |name: &[u8]| -> Option<*const c_void> {
            let p = GetProcAddress(module, name.as_ptr());
            if p.is_null() {
                None
            } else {
                Some(p)
            }
        };

        let init: FnNvmlInit = match load_fn(b"nvmlInit_v2\0").or_else(|| load_fn(b"nvmlInit\0")) {
            Some(p) => std::mem::transmute(p),
            None => {
                FreeLibrary(module);
                return None;
            }
        };
        let shutdown: FnNvmlShutdown = match load_fn(b"nvmlShutdown\0") {
            Some(p) => std::mem::transmute(p),
            None => {
                FreeLibrary(module);
                return None;
            }
        };
        let get_handle: FnNvmlDeviceGetHandleByIndex =
            match load_fn(b"nvmlDeviceGetHandleByIndex_v2\0")
                .or_else(|| load_fn(b"nvmlDeviceGetHandleByIndex\0"))
            {
                Some(p) => std::mem::transmute(p),
                None => {
                    FreeLibrary(module);
                    return None;
                }
            };
        let get_util: FnNvmlDeviceGetUtilizationRates =
            match load_fn(b"nvmlDeviceGetUtilizationRates\0") {
                Some(p) => std::mem::transmute(p),
                None => {
                    FreeLibrary(module);
                    return None;
                }
            };
        let get_mem: FnNvmlDeviceGetMemoryInfo = match load_fn(b"nvmlDeviceGetMemoryInfo\0") {
            Some(p) => std::mem::transmute(p),
            None => {
                FreeLibrary(module);
                return None;
            }
        };
        let get_temp: FnNvmlDeviceGetTemperature = match load_fn(b"nvmlDeviceGetTemperature\0") {
            Some(p) => std::mem::transmute(p),
            None => {
                FreeLibrary(module);
                return None;
            }
        };

        let get_count: Option<FnNvmlDeviceGetCount> = load_fn(b"nvmlDeviceGetCount_v2\0")
            .or_else(|| load_fn(b"nvmlDeviceGetCount\0"))
            .map(|p| std::mem::transmute(p));
        let get_name: Option<FnNvmlDeviceGetName> =
            load_fn(b"nvmlDeviceGetName\0").map(|p| std::mem::transmute(p));
        let get_power: Option<FnNvmlDeviceGetPowerUsage> =
            load_fn(b"nvmlDeviceGetPowerUsage\0").map(|p| std::mem::transmute(p));

        if init() != 0 {
            FreeLibrary(module);
            return None;
        }

        let mut count: u32 = 1;
        if let Some(gc) = get_count {
            let mut c = 0u32;
            if gc(&mut c) == 0 && c > 0 {
                count = c.min(8);
            }
        }

        let mut devices = Vec::with_capacity(count as usize);
        for idx in 0..count {
            let mut dev = null_mut();
            if get_handle(idx, &mut dev) == 0 && !dev.is_null() {
                let mut name = format!("GPU {}", idx);
                if let Some(gn) = get_name {
                    let mut buf = [0u8; 96];
                    if gn(dev, buf.as_mut_ptr(), buf.len() as u32) == 0 {
                        let s = cstr_from_bytes(&buf).trim().to_string();
                        if !s.is_empty() {
                            name = s;
                        }
                    }
                }
                devices.push((dev, name));
            }
        }

        if devices.is_empty() {
            shutdown();
            FreeLibrary(module);
            return None;
        }

        Some(Self {
            module,
            devices,
            shutdown,
            get_util,
            get_mem,
            get_temp,
            get_power,
        })
    }

    fn read_all(&self) -> Vec<GpuSnapshot> {
        let gb = 1024.0 * 1024.0 * 1024.0;
        let mut out = Vec::with_capacity(self.devices.len());
        unsafe {
            for (index, (dev, name)) in self.devices.iter().enumerate() {
                let mut util = NvmlUtilization { gpu: 0, memory: 0 };
                let usage_pct = if (self.get_util)(*dev, &mut util) == 0 {
                    Some((util.gpu as f32).clamp(0.0, 100.0))
                } else {
                    None
                };

                let mut mem = NvmlMemory {
                    total: 0,
                    free: 0,
                    used: 0,
                };
                let (vram_used_gb, vram_total_gb) = if (self.get_mem)(*dev, &mut mem) == 0 {
                    (
                        Some((mem.used as f64 / gb) as f32),
                        Some((mem.total as f64 / gb) as f32),
                    )
                } else {
                    (None, None)
                };

                let mut temp = 0u32;
                let temp_c = if (self.get_temp)(*dev, NVML_TEMPERATURE_GPU, &mut temp) == 0 {
                    Some(temp as f32)
                } else {
                    None
                };

                let power_w = self.get_power.and_then(|gp| {
                    let mut mw = 0u32;
                    if gp(*dev, &mut mw) == 0 {
                        Some(mw as f32 / 1000.0)
                    } else {
                        None
                    }
                });

                out.push(GpuSnapshot {
                    index,
                    name: name.clone(),
                    usage_pct,
                    vram_used_gb,
                    vram_total_gb,
                    temp_c,
                    power_w,
                });
            }
        }
        out
    }
}

impl Drop for NvmlBackend {
    fn drop(&mut self) {
        unsafe {
            (self.shutdown)();
            FreeLibrary(self.module);
        }
    }
}

// ============================================================================
// DXGI Hardware Adapter Enumeration (VRAM Total, Name, LUID for PDH matching)
// ============================================================================

const DXGI_ADAPTER_FLAG_REMOTE: u32 = 1;
const DXGI_ADAPTER_FLAG_SOFTWARE: u32 = 2;
const IID_IDXGIFACTORY1: GUID = GUID {
    data1: 0x770a_ae78,
    data2: 0xf26f,
    data3: 0x4dba,
    data4: [0xa8, 0x29, 0x25, 0x3c, 0x83, 0xd1, 0xb3, 0x87],
};

#[repr(C)]
#[allow(non_snake_case)]
struct DxgiAdapterDesc1 {
    Description: [u16; 128],
    VendorId: u32,
    DeviceId: u32,
    SubSysId: u32,
    Revision: u32,
    DedicatedVideoMemory: usize,
    DedicatedSystemMemory: usize,
    SharedSystemMemory: usize,
    AdapterLuidLow: u32,
    AdapterLuidHigh: i32,
    Flags: u32,
}

#[derive(Debug, Clone)]
struct DxgiAdapterInfo {
    name: String,
    vendor_id: u32,
    vram_total_gb: Option<f32>,
    dedicated_bytes: usize,
    luid_low: u32,
    luid_high: i32,
    luid_tag: String,
}

type FnCreateDxgiFactory1 =
    unsafe extern "system" fn(*const GUID, *mut *mut c_void) -> i32;
type FnComRelease = unsafe extern "system" fn(*mut c_void) -> u32;
type FnDxgiEnumAdapters1 =
    unsafe extern "system" fn(*mut c_void, u32, *mut *mut c_void) -> i32;
type FnDxgiGetDesc1 =
    unsafe extern "system" fn(*mut c_void, *mut DxgiAdapterDesc1) -> i32;

fn is_known_gpu_vendor(vendor_id: u32) -> bool {
    matches!(vendor_id, 0x1002 | 0x10DE | 0x8086 | 0x5143 | 0x4D4F)
}

fn is_virtual_adapter_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.contains("microsoft basic")
        || lower.contains("virtual")
        || lower.contains("remote")
        || lower.contains("parsec")
        || lower.contains("indirect")
        || lower.contains("spacedesk")
        || lower.contains("citrix")
        || lower.contains("mirror")
}

fn is_integrated_gpu_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    if lower.contains("rx ")
        || lower.contains("arc ")
        || lower.contains("pro ")
        || lower.contains("vega")
        || lower.contains("vii")
        || lower.contains("geforce")
        || lower.contains("rtx ")
        || lower.contains("gtx ")
        || lower.contains("quadro")
    {
        return false;
    }
    lower == "amd radeon(tm) graphics"
        || lower == "amd radeon graphics"
        || lower == "radeon(tm) graphics"
        || lower.contains("uhd graphics")
        || lower.contains("iris(r) xe")
        || lower == "intel(r) graphics"
}

fn filter_dxgi_adapters(raw: Vec<DxgiAdapterInfo>) -> Vec<DxgiAdapterInfo> {
    const DISCRETE_MIN_BYTES: usize = 2 * 1024 * 1024 * 1024; // 2 GiB

    let mut adapters: Vec<DxgiAdapterInfo> = raw
        .iter()
        .filter(|a| is_known_gpu_vendor(a.vendor_id) && !is_virtual_adapter_name(&a.name))
        .cloned()
        .collect();

    if adapters.is_empty() {
        adapters = raw
            .into_iter()
            .filter(|a| !is_virtual_adapter_name(&a.name))
            .collect();
    }

    if adapters.iter().any(|a| a.dedicated_bytes > 0) {
        adapters.retain(|a| a.dedicated_bytes > 0);
    }

    let has_discrete = adapters
        .iter()
        .any(|a| a.dedicated_bytes >= DISCRETE_MIN_BYTES && !is_integrated_gpu_name(&a.name));
    if has_discrete {
        adapters.retain(|a| {
            a.dedicated_bytes >= DISCRETE_MIN_BYTES && !is_integrated_gpu_name(&a.name)
        });
    }

    // Sort discrete GPUs (larger DedicatedVideoMemory) before integrated GPUs
    adapters.sort_by(|a, b| b.dedicated_bytes.cmp(&a.dedicated_bytes));
    adapters.truncate(8);
    adapters
}

fn has_live_gpu_telemetry(g: &GpuSnapshot) -> bool {
    g.usage_pct.is_some() || g.vram_used_gb.is_some_and(|v| v > 0.001)
}

fn prune_inactive_gpus(gpus: &mut Vec<GpuSnapshot>, luids: Option<&mut Vec<(u32, i32)>>) {
    if gpus.len() > 1 && gpus.iter().any(has_live_gpu_telemetry) {
        if let Some(luid_vec) = luids {
            let mut keep = Vec::with_capacity(gpus.len());
            let mut keep_luids = Vec::with_capacity(luid_vec.len());
            for (g, luid) in gpus.drain(..).zip(luid_vec.drain(..)) {
                if has_live_gpu_telemetry(&g) {
                    keep.push(g);
                    keep_luids.push(luid);
                }
            }
            *gpus = keep;
            *luid_vec = keep_luids;
        } else {
            gpus.retain(has_live_gpu_telemetry);
        }
    }
    for (i, g) in gpus.iter_mut().enumerate() {
        g.index = i;
    }
}

fn enumerate_dxgi_adapters() -> Vec<DxgiAdapterInfo> {
    let mut adapters = Vec::new();
    let mut seen_luids: Vec<(i32, u32)> = Vec::new();
    let gb = 1024.0 * 1024.0 * 1024.0;

    unsafe {
        let module = load_system_dll("dxgi.dll");
        if module.is_null() {
            return adapters;
        }
        let proc = GetProcAddress(module, b"CreateDXGIFactory1\0".as_ptr());
        if proc.is_null() {
            FreeLibrary(module);
            return adapters;
        }
        let create_factory: FnCreateDxgiFactory1 = std::mem::transmute(proc);
        let mut factory: *mut c_void = null_mut();
        if create_factory(&IID_IDXGIFACTORY1, &mut factory) < 0 || factory.is_null() {
            FreeLibrary(module);
            return adapters;
        }

        let factory_vtbl = *(factory as *const *const *const c_void);
        let factory_release: FnComRelease = std::mem::transmute(*factory_vtbl.add(2));
        let enum_adapters1: FnDxgiEnumAdapters1 = std::mem::transmute(*factory_vtbl.add(12));

        let mut idx = 0u32;
        while idx < 16 {
            let mut adapter: *mut c_void = null_mut();
            let hr = enum_adapters1(factory, idx, &mut adapter);
            idx += 1;
            if hr < 0 || adapter.is_null() {
                break;
            }

            let adapter_vtbl = *(adapter as *const *const *const c_void);
            let adapter_release: FnComRelease = std::mem::transmute(*adapter_vtbl.add(2));
            let get_desc1: FnDxgiGetDesc1 = std::mem::transmute(*adapter_vtbl.add(10));

            let mut desc: DxgiAdapterDesc1 = zeroed();
            if get_desc1(adapter, &mut desc) >= 0
                && (desc.Flags & (DXGI_ADAPTER_FLAG_REMOTE | DXGI_ADAPTER_FLAG_SOFTWARE)) == 0
            {
                let luid_key = (desc.AdapterLuidHigh, desc.AdapterLuidLow);
                if !seen_luids.contains(&luid_key) {
                    seen_luids.push(luid_key);
                    let len = desc
                        .Description
                        .iter()
                        .position(|&c| c == 0)
                        .unwrap_or(desc.Description.len());
                    let raw_name = String::from_utf16_lossy(&desc.Description[..len]);
                    let name = raw_name.trim().to_string();
                    let vram_total_gb = if desc.DedicatedVideoMemory > 0 {
                        Some((desc.DedicatedVideoMemory as f64 / gb) as f32)
                    } else {
                        None
                    };
                    let luid_tag = format!(
                        "luid_0x{:08x}_0x{:08x}",
                        desc.AdapterLuidHigh as u32, desc.AdapterLuidLow
                    );
                    adapters.push(DxgiAdapterInfo {
                        name: if name.is_empty() {
                            format!("GPU {}", adapters.len())
                        } else {
                            name
                        },
                        vendor_id: desc.VendorId,
                        vram_total_gb,
                        dedicated_bytes: desc.DedicatedVideoMemory,
                        luid_low: desc.AdapterLuidLow,
                        luid_high: desc.AdapterLuidHigh,
                        luid_tag,
                    });
                }
            }

            adapter_release(adapter);
        }

        factory_release(factory);
        FreeLibrary(module);
    }

    filter_dxgi_adapters(adapters)
}

// ============================================================================
// Windows WDDM D3DKMT GPU Temperature Query (KMTQAITYPE_ADAPTERPERFDATA)
// ============================================================================

const KMTQAITYPE_ADAPTERPERFDATA: u32 = 62;

#[repr(C)]
struct D3dkmtOpenAdapterFromLuid {
    adapter_luid_low: u32,
    adapter_luid_high: i32,
    h_adapter: u32,
}

#[repr(C)]
struct D3dkmtQueryAdapterInfo {
    h_adapter: u32,
    info_type: u32,
    private_driver_data: *mut c_void,
    private_driver_data_size: u32,
}

#[repr(C)]
struct D3dkmtCloseAdapter {
    h_adapter: u32,
}

#[repr(C)]
struct D3dkmtAdapterPerfData {
    physical_adapter_index: u32,
    memory_frequency: u64,
    max_memory_frequency: u64,
    max_memory_frequency_oc: u64,
    memory_bandwidth: u64,
    pcie_bandwidth: u64,
    fan_rpm: u32,
    power: u32,
    temperature: u32, // deci-Celsius (e.g. 502 = 50.2 C)
    power_state_override: u8,
}

type FnD3dkmtOpenAdapterFromLuid = unsafe extern "system" fn(*mut D3dkmtOpenAdapterFromLuid) -> i32;
type FnD3dkmtQueryAdapterInfo = unsafe extern "system" fn(*mut D3dkmtQueryAdapterInfo) -> i32;
type FnD3dkmtCloseAdapter = unsafe extern "system" fn(*const D3dkmtCloseAdapter) -> i32;

fn read_d3dkmt_gpu_temp(luid_low: u32, luid_high: i32) -> Option<f32> {
    unsafe {
        let module = load_system_dll("gdi32.dll");
        if module.is_null() {
            return None;
        }
        let load_fn = |name: &[u8]| -> Option<*const c_void> {
            let p = GetProcAddress(module, name.as_ptr());
            if p.is_null() { None } else { Some(p) }
        };
        let (open_fn, query_fn, close_fn): (
            FnD3dkmtOpenAdapterFromLuid,
            FnD3dkmtQueryAdapterInfo,
            FnD3dkmtCloseAdapter,
        ) = match (
            load_fn(b"D3DKMTOpenAdapterFromLuid\0"),
            load_fn(b"D3DKMTQueryAdapterInfo\0"),
            load_fn(b"D3DKMTCloseAdapter\0"),
        ) {
            (Some(a), Some(b), Some(c)) => (
                std::mem::transmute(a),
                std::mem::transmute(b),
                std::mem::transmute(c),
            ),
            _ => {
                FreeLibrary(module);
                return None;
            }
        };

        let mut open_args = D3dkmtOpenAdapterFromLuid {
            adapter_luid_low: luid_low,
            adapter_luid_high: luid_high,
            h_adapter: 0,
        };
        let mut temp_c = None;
        if open_fn(&mut open_args) >= 0 && open_args.h_adapter != 0 {
            let mut perf: D3dkmtAdapterPerfData = zeroed();
            let mut q = D3dkmtQueryAdapterInfo {
                h_adapter: open_args.h_adapter,
                info_type: KMTQAITYPE_ADAPTERPERFDATA,
                private_driver_data: &mut perf as *mut D3dkmtAdapterPerfData as *mut c_void,
                private_driver_data_size: size_of::<D3dkmtAdapterPerfData>() as u32,
            };
            if query_fn(&mut q) >= 0 && perf.temperature > 0 {
                let t = perf.temperature as f32 / 10.0;
                if (5.0..=130.0).contains(&t) {
                    temp_c = Some(t);
                }
            }
            let close_args = D3dkmtCloseAdapter {
                h_adapter: open_args.h_adapter,
            };
            let _ = close_fn(&close_args);
        }

        FreeLibrary(module);
        temp_c
    }
}

// ============================================================================
// AMD ADL2 Backend (atiadlxx.dll) for Live GPU Temp, Board Power & Activity
// ============================================================================

const DXGI_AMD_VENDOR_ID: u32 = 0x1002;
const ADL_MAX_PATH: usize = 256;
const ADL_PMLOG_MAX_SENSORS: usize = 256;

const ADL_PMLOG_TEMPERATURE_EDGE: usize = 8;
const ADL_PMLOG_INFO_ACTIVITY_GFX: usize = 19;
const ADL_PMLOG_ASIC_POWER: usize = 23;
const ADL_PMLOG_GFX_POWER: usize = 24;
const ADL_PMLOG_TEMPERATURE_HOTSPOT: usize = 27;
const ADL_PMLOG_TEMPERATURE_GFX: usize = 28;
const ADL_PMLOG_TEMPERATURE_SOC: usize = 29;
const ADL_PMLOG_BOARD_POWER: usize = 73;

fn is_adl_amd_vendor_id(vendor_id: i32) -> bool {
    // AMD's atiadlxx.dll historically sets iVendorID = 1002 (decimal), while some builds use 0x1002.
    vendor_id == 1002 || vendor_id == 0x1002
}

#[repr(C)]
#[derive(Clone, Copy)]
struct AdlAdapterInfo {
    i_size: i32,
    i_adapter_index: i32,
    str_udid: [u8; ADL_MAX_PATH],
    i_bus_number: i32,
    i_device_number: i32,
    i_function_number: i32,
    i_vendor_id: i32,
    str_adapter_name: [u8; ADL_MAX_PATH],
    str_display_name: [u8; ADL_MAX_PATH],
    i_present: i32,
    i_exist: i32,
    str_driver_path: [u8; ADL_MAX_PATH],
    str_driver_path_ext: [u8; ADL_MAX_PATH],
    str_pnp_string: [u8; ADL_MAX_PATH],
    i_os_display_index: i32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct AdlSingleSensorData {
    supported: i32,
    value: i32,
}

#[repr(C)]
struct AdlPmLogDataOutput {
    size: i32,
    sensors: [AdlSingleSensorData; ADL_PMLOG_MAX_SENSORS],
}

#[repr(C)]
struct AdlMemoryInfo {
    i_memory_size: i64,
    str_memory_type: [u8; ADL_MAX_PATH],
    i_memory_bandwidth: i64,
}

type FnAdlMalloc = unsafe extern "system" fn(i32) -> *mut c_void;
type FnAdl2MainControlCreate = unsafe extern "C" fn(FnAdlMalloc, i32, *mut *mut c_void) -> i32;
type FnAdl2MainControlDestroy = unsafe extern "C" fn(*mut c_void) -> i32;
type FnAdl2AdapterNumberOfAdaptersGet = unsafe extern "C" fn(*mut c_void, *mut i32) -> i32;
type FnAdl2AdapterAdapterInfoGet =
    unsafe extern "C" fn(*mut c_void, *mut AdlAdapterInfo, i32) -> i32;
type FnAdl2AdapterMemoryInfoGet =
    unsafe extern "C" fn(*mut c_void, i32, *mut AdlMemoryInfo) -> i32;
type FnAdl2NewQueryPmLogDataGet =
    unsafe extern "C" fn(*mut c_void, i32, *mut AdlPmLogDataOutput) -> i32;
type FnAdl2OverdriveNTemperatureGet =
    unsafe extern "C" fn(*mut c_void, i32, i32, *mut i32) -> i32;
type FnAdl2Overdrive6CurrentPowerGet =
    unsafe extern "C" fn(*mut c_void, i32, i32, *mut i32) -> i32;

unsafe extern "system" fn adl_malloc_cb(size: i32) -> *mut c_void {
    let bytes = size.max(1) as usize;
    HeapAlloc(GetProcessHeap(), 0, bytes)
}

struct AdlDevice {
    adapter_index: i32,
    name: String,
    vram_total_gb: Option<f32>,
}

struct AdlReading {
    name: String,
    is_integrated: bool,
    vram_total_gb: Option<f32>,
    vram_used_gb: Option<f32>,
    usage_pct: Option<f32>,
    temp_c: Option<f32>,
    power_w: Option<f32>,
}

const ADLX_GPU_TYPE_INTEGRATED: i32 = 1;

// ============================================================================
// AMD ADLX Backend (amdadlx64.dll) for RDNA 4 / Modern AMD Temp, Power & Usage
// Official C vtable indices from GPUOpen-LibrariesAndSDKs/ADLX SDK/Include:
//   IADLXInterface: 0=Acquire, 1=Release, 2=QueryInterface
//   IADLXSystem (no IADLXInterface): 1=GetGPUs, 9=GetPerformanceMonitoringServices
//   IADLXGPUList: 1=Release, 5=Begin, 6=End, 11=At_GPUList
//   IADLXGPU: 1=Release, 7=Name, 11=TotalVRAM
//   IADLXPerformanceMonitoringServices: 1=Release, 18=GetCurrentGPUMetrics
//   IADLXGPUMetrics: 1=Release, 4=GPUUsage, 7=GPUTemperature,
//                    8=GPUHotspotTemperature, 9=GPUPower, 10=GPUTotalBoardPower, 12=GPUVRAM
// ============================================================================

type FnAdlxQueryFullVersion = unsafe extern "system" fn(*mut u64) -> i32;
type FnAdlxInitialize = unsafe extern "system" fn(u64, *mut *mut c_void) -> i32;
type FnAdlxTerminate = unsafe extern "system" fn() -> i32;
type FnAdlxRelease = unsafe extern "system" fn(*mut c_void) -> i32;
type FnAdlxGetObj = unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> i32;
type FnAdlxListIndex = unsafe extern "system" fn(*mut c_void) -> u32;
type FnAdlxListAt = unsafe extern "system" fn(*mut c_void, u32, *mut *mut c_void) -> i32;
type FnAdlxGpuType = unsafe extern "system" fn(*mut c_void, *mut i32) -> i32;
type FnAdlxGpuName = unsafe extern "system" fn(*mut c_void, *mut *const u8) -> i32;
type FnAdlxGpuTotalVram = unsafe extern "system" fn(*mut c_void, *mut u32) -> i32;
type FnAdlxGetCurrentGpuMetrics =
    unsafe extern "system" fn(*mut c_void, *mut c_void, *mut *mut c_void) -> i32;
type FnAdlxMetricF64 = unsafe extern "system" fn(*mut c_void, *mut f64) -> i32;
type FnAdlxMetricI32 = unsafe extern "system" fn(*mut c_void, *mut i32) -> i32;

unsafe fn adlx_release(iface: *mut c_void) {
    if iface.is_null() {
        return;
    }
    let vtbl = *(iface as *const *const *const c_void);
    let rel: FnAdlxRelease = std::mem::transmute(*vtbl.add(1));
    let _ = rel(iface);
}

unsafe fn read_cstr_ptr(ptr: *const u8) -> String {
    if ptr.is_null() {
        return String::new();
    }
    let mut len = 0usize;
    while len < 256 && *ptr.add(len) != 0 {
        len += 1;
    }
    String::from_utf8_lossy(std::slice::from_raw_parts(ptr, len))
        .trim()
        .to_string()
}

struct AdlxDevice {
    gpu: *mut c_void,
    name: String,
    is_integrated: bool,
    vram_total_gb: Option<f32>,
}

struct AdlxBackend {
    module: HMODULE,
    perf_services: *mut c_void,
    devices: Vec<AdlxDevice>,
    terminate: FnAdlxTerminate,
}

impl AdlxBackend {
    unsafe fn try_init() -> Option<Self> {
        let module = load_system_dll("amdadlx64.dll");
        if module.is_null() {
            return None;
        }

        let load_fn = |name: &[u8]| -> Option<*const c_void> {
            let p = GetProcAddress(module, name.as_ptr());
            if p.is_null() { None } else { Some(p) }
        };

        let (query_ver, init_fn, terminate): (
            FnAdlxQueryFullVersion,
            FnAdlxInitialize,
            FnAdlxTerminate,
        ) = match (
            load_fn(b"ADLXQueryFullVersion\0"),
            load_fn(b"ADLXInitialize\0"),
            load_fn(b"ADLXTerminate\0"),
        ) {
            (Some(a), Some(b), Some(c)) => (
                std::mem::transmute(a),
                std::mem::transmute(b),
                std::mem::transmute(c),
            ),
            _ => {
                FreeLibrary(module);
                return None;
            }
        };
        let init_compat: Option<FnAdlxInitialize> =
            load_fn(b"ADLXInitializeWithIncompatibleDriver\0").map(|p| std::mem::transmute(p));

        let mut version: u64 = 0;
        if query_ver(&mut version) != 0 {
            FreeLibrary(module);
            return None;
        }

        let mut system: *mut c_void = null_mut();
        let mut res = init_fn(version, &mut system);
        if (res != 0 || system.is_null()) && init_compat.is_some() {
            res = init_compat.unwrap()(version, &mut system);
        }
        if res != 0 || system.is_null() {
            FreeLibrary(module);
            return None;
        }

        let sys_vtbl = *(system as *const *const *const c_void);
        let get_gpus: FnAdlxGetObj = std::mem::transmute(*sys_vtbl.add(1));
        let get_perf: FnAdlxGetObj = std::mem::transmute(*sys_vtbl.add(9));

        let mut perf_services: *mut c_void = null_mut();
        if get_perf(system, &mut perf_services) != 0 || perf_services.is_null() {
            let _ = terminate();
            FreeLibrary(module);
            return None;
        }

        let mut gpu_list: *mut c_void = null_mut();
        if get_gpus(system, &mut gpu_list) != 0 || gpu_list.is_null() {
            adlx_release(perf_services);
            let _ = terminate();
            FreeLibrary(module);
            return None;
        }

        let list_vtbl = *(gpu_list as *const *const *const c_void);
        let list_begin: FnAdlxListIndex = std::mem::transmute(*list_vtbl.add(5));
        let list_end: FnAdlxListIndex = std::mem::transmute(*list_vtbl.add(6));
        let list_at: FnAdlxListAt = std::mem::transmute(*list_vtbl.add(11));

        let start = list_begin(gpu_list);
        let end = list_end(gpu_list).min(start.saturating_add(16));
        let mut devices = Vec::new();
        for idx in start..end {
            let mut gpu: *mut c_void = null_mut();
            if list_at(gpu_list, idx, &mut gpu) != 0 || gpu.is_null() {
                continue;
            }
            let gpu_vtbl = *(gpu as *const *const *const c_void);
            let get_type: FnAdlxGpuType = std::mem::transmute(*gpu_vtbl.add(5));
            let get_name: FnAdlxGpuName = std::mem::transmute(*gpu_vtbl.add(7));
            let get_vram: FnAdlxGpuTotalVram = std::mem::transmute(*gpu_vtbl.add(11));

            let mut gpu_type: i32 = 0;
            let is_integrated =
                get_type(gpu, &mut gpu_type) == 0 && gpu_type == ADLX_GPU_TYPE_INTEGRATED;
            let mut name_ptr: *const u8 = null();
            let name = if get_name(gpu, &mut name_ptr) == 0 {
                read_cstr_ptr(name_ptr)
            } else {
                String::new()
            };
            let mut vram_mb: u32 = 0;
            let vram_total_gb = if get_vram(gpu, &mut vram_mb) == 0 && vram_mb > 0 {
                Some(vram_mb as f32 / 1024.0)
            } else {
                None
            };

            devices.push(AdlxDevice {
                gpu,
                name,
                is_integrated,
                vram_total_gb,
            });
        }
        adlx_release(gpu_list);

        if devices.is_empty() {
            adlx_release(perf_services);
            let _ = terminate();
            FreeLibrary(module);
            return None;
        }

        Some(Self {
            module,
            perf_services,
            devices,
            terminate,
        })
    }

    fn read_all(&self) -> Vec<AdlReading> {
        let mut out = Vec::with_capacity(self.devices.len());
        unsafe {
            let perf_vtbl = *(self.perf_services as *const *const *const c_void);
            let get_cur: FnAdlxGetCurrentGpuMetrics = std::mem::transmute(*perf_vtbl.add(18));

            for dev in &self.devices {
                let mut metrics: *mut c_void = null_mut();
                let mut usage_pct = None;
                let mut temp_c = None;
                let mut power_w = None;
                let mut vram_used_gb = None;

                if get_cur(self.perf_services, dev.gpu, &mut metrics) == 0 && !metrics.is_null() {
                    let m_vtbl = *(metrics as *const *const *const c_void);
                    let m_usage: FnAdlxMetricF64 = std::mem::transmute(*m_vtbl.add(4));
                    let m_temp: FnAdlxMetricF64 = std::mem::transmute(*m_vtbl.add(7));
                    let m_hotspot: FnAdlxMetricF64 = std::mem::transmute(*m_vtbl.add(8));
                    let m_power: FnAdlxMetricF64 = std::mem::transmute(*m_vtbl.add(9));
                    let m_tbp: FnAdlxMetricF64 = std::mem::transmute(*m_vtbl.add(10));
                    let m_vram: FnAdlxMetricI32 = std::mem::transmute(*m_vtbl.add(12));

                    let mut v = 0.0f64;
                    if m_usage(metrics, &mut v) == 0 && v.is_finite() && (0.0..=100.0).contains(&v)
                    {
                        usage_pct = Some(v as f32);
                    }

                    for f in [m_temp, m_hotspot] {
                        let mut t = 0.0f64;
                        if f(metrics, &mut t) == 0 && t.is_finite() && (5.0..=130.0).contains(&t) {
                            temp_c = Some(t as f32);
                            break;
                        }
                    }

                    // Prefer Total Board Power (slot 10), fallback to GPUPower (slot 9)
                    for f in [m_tbp, m_power] {
                        let mut w = 0.0f64;
                        if f(metrics, &mut w) == 0 && w.is_finite() && (0.0..=1000.0).contains(&w) {
                            power_w = Some(w as f32);
                            break;
                        }
                    }

                    let mut vram_mb: i32 = 0;
                    if m_vram(metrics, &mut vram_mb) == 0 && vram_mb >= 0 {
                        vram_used_gb = Some(vram_mb as f32 / 1024.0);
                    }

                    adlx_release(metrics);
                }

                out.push(AdlReading {
                    name: dev.name.clone(),
                    is_integrated: dev.is_integrated,
                    vram_total_gb: dev.vram_total_gb,
                    vram_used_gb,
                    usage_pct,
                    temp_c,
                    power_w,
                });
            }
        }
        out
    }
}

impl Drop for AdlxBackend {
    fn drop(&mut self) {
        unsafe {
            for dev in &self.devices {
                adlx_release(dev.gpu);
            }
            self.devices.clear();
            adlx_release(self.perf_services);
            let _ = (self.terminate)();
            FreeLibrary(self.module);
        }
    }
}

struct AdlBackend {
    module: HMODULE,
    context: *mut c_void,
    devices: Vec<AdlDevice>,
    destroy: FnAdl2MainControlDestroy,
    query_pmlog: FnAdl2NewQueryPmLogDataGet,
    odn_temp: Option<FnAdl2OverdriveNTemperatureGet>,
    od6_power: Option<FnAdl2Overdrive6CurrentPowerGet>,
}

impl AdlBackend {
    unsafe fn try_init() -> Option<Self> {
        let module = load_system_dll("atiadlxx.dll");
        if module.is_null() {
            return None;
        }

        let load_fn = |name: &[u8]| -> Option<*const c_void> {
            let p = GetProcAddress(module, name.as_ptr());
            if p.is_null() { None } else { Some(p) }
        };

        let (create, destroy, get_num, get_info, query_pmlog): (
            FnAdl2MainControlCreate,
            FnAdl2MainControlDestroy,
            FnAdl2AdapterNumberOfAdaptersGet,
            FnAdl2AdapterAdapterInfoGet,
            FnAdl2NewQueryPmLogDataGet,
        ) = match (
            load_fn(b"ADL2_Main_Control_Create\0"),
            load_fn(b"ADL2_Main_Control_Destroy\0"),
            load_fn(b"ADL2_Adapter_NumberOfAdapters_Get\0"),
            load_fn(b"ADL2_Adapter_AdapterInfo_Get\0"),
            load_fn(b"ADL2_New_QueryPMLogData_Get\0"),
        ) {
            (Some(a), Some(b), Some(c), Some(d), Some(e)) => (
                std::mem::transmute(a),
                std::mem::transmute(b),
                std::mem::transmute(c),
                std::mem::transmute(d),
                std::mem::transmute(e),
            ),
            _ => {
                FreeLibrary(module);
                return None;
            }
        };

        let get_mem_info: Option<FnAdl2AdapterMemoryInfoGet> =
            load_fn(b"ADL2_Adapter_MemoryInfo_Get\0").map(|p| std::mem::transmute(p));
        let odn_temp: Option<FnAdl2OverdriveNTemperatureGet> =
            load_fn(b"ADL2_OverdriveN_Temperature_Get\0").map(|p| std::mem::transmute(p));
        let od6_power: Option<FnAdl2Overdrive6CurrentPowerGet> =
            load_fn(b"ADL2_Overdrive6_CurrentPower_Get\0").map(|p| std::mem::transmute(p));

        let mut context: *mut c_void = null_mut();
        if create(adl_malloc_cb, 1, &mut context) != 0 || context.is_null() {
            FreeLibrary(module);
            return None;
        }

        let mut num_adapters: i32 = 0;
        if get_num(context, &mut num_adapters) != 0 || num_adapters <= 0 {
            destroy(context);
            FreeLibrary(module);
            return None;
        }

        let count = (num_adapters as usize).min(64);
        let mut infos = vec![zeroed::<AdlAdapterInfo>(); count];
        let byte_size = (count * size_of::<AdlAdapterInfo>()) as i32;
        if get_info(context, infos.as_mut_ptr(), byte_size) != 0 {
            destroy(context);
            FreeLibrary(module);
            return None;
        }

        let gb = 1024.0 * 1024.0 * 1024.0;
        let mut devices = Vec::new();
        let mut seen_bdf: Vec<(i32, i32, i32)> = Vec::new();
        // Prefer active (i_present != 0) adapter indices before falling back to i_exist != 0
        for pass in 0..2 {
            for info in &infos {
                if !is_adl_amd_vendor_id(info.i_vendor_id) {
                    continue;
                }
                if pass == 0 && info.i_present == 0 {
                    continue;
                }
                if pass == 1 && info.i_exist == 0 {
                    continue;
                }
                let bdf = (info.i_bus_number, info.i_device_number, info.i_function_number);
                if seen_bdf.contains(&bdf) {
                    continue;
                }
                seen_bdf.push(bdf);
                let name = cstr_from_bytes(&info.str_adapter_name).trim().to_string();
                let vram_total_gb = get_mem_info.and_then(|gm| {
                    let mut mem: AdlMemoryInfo = zeroed();
                    if gm(context, info.i_adapter_index, &mut mem) == 0 && mem.i_memory_size > 0 {
                        Some((mem.i_memory_size as f64 / gb) as f32)
                    } else {
                        None
                    }
                });
                devices.push(AdlDevice {
                    adapter_index: info.i_adapter_index,
                    name,
                    vram_total_gb,
                });
            }
        }

        if devices.is_empty() {
            destroy(context);
            FreeLibrary(module);
            return None;
        }

        Some(Self {
            module,
            context,
            devices,
            destroy,
            query_pmlog,
            odn_temp,
            od6_power,
        })
    }

    fn read_all(&self) -> Vec<AdlReading> {
        let mut out = Vec::with_capacity(self.devices.len());
        unsafe {
            for dev in &self.devices {
                let mut data: AdlPmLogDataOutput = zeroed();
                data.size = size_of::<AdlPmLogDataOutput>() as i32;
                let mut usage_pct = None;
                let mut temp_c = None;
                let mut power_w = None;

                if (self.query_pmlog)(self.context, dev.adapter_index, &mut data) == 0 {
                    for idx in [
                        ADL_PMLOG_TEMPERATURE_EDGE,
                        ADL_PMLOG_TEMPERATURE_HOTSPOT,
                        ADL_PMLOG_TEMPERATURE_GFX,
                        ADL_PMLOG_TEMPERATURE_SOC,
                    ] {
                        let s = data.sensors[idx];
                        if s.supported != 0 && (5..=130).contains(&s.value) {
                            temp_c = Some(s.value as f32);
                            break;
                        }
                    }

                    for idx in [
                        ADL_PMLOG_BOARD_POWER,
                        ADL_PMLOG_ASIC_POWER,
                        ADL_PMLOG_GFX_POWER,
                    ] {
                        let s = data.sensors[idx];
                        if s.supported != 0 && (0..=1000).contains(&s.value) {
                            power_w = Some(s.value as f32);
                            break;
                        }
                    }

                    let act = data.sensors[ADL_PMLOG_INFO_ACTIVITY_GFX];
                    if act.supported != 0 && (0..=100).contains(&act.value) {
                        usage_pct = Some(act.value as f32);
                    }
                }

                // Fallback to OverdriveN temperature (millidegrees C) if PMLog omitted temp
                if temp_c.is_none() {
                    if let Some(odn) = self.odn_temp {
                        for sensor_type in [1, 2] {
                            let mut millideg: i32 = 0;
                            if odn(self.context, dev.adapter_index, sensor_type, &mut millideg) == 0
                            {
                                let t = millideg as f32 / 1000.0;
                                if (5.0..=130.0).contains(&t) {
                                    temp_c = Some(t);
                                    break;
                                }
                            }
                        }
                    }
                }

                // Fallback to Overdrive6 current power (1/256 W) if PMLog omitted power
                if power_w.is_none() {
                    if let Some(od6) = self.od6_power {
                        for power_type in [0, 1] {
                            let mut raw: i32 = 0;
                            if od6(self.context, dev.adapter_index, power_type, &mut raw) == 0 {
                                let w = raw as f32 / 256.0;
                                if (0.0..=1000.0).contains(&w) {
                                    power_w = Some(w);
                                    break;
                                }
                            }
                        }
                    }
                }

                out.push(AdlReading {
                    name: dev.name.clone(),
                    is_integrated: is_integrated_gpu_name(&dev.name),
                    vram_total_gb: dev.vram_total_gb,
                    vram_used_gb: None,
                    usage_pct,
                    temp_c,
                    power_w,
                });
            }
        }
        out
    }
}

impl Drop for AdlBackend {
    fn drop(&mut self) {
        unsafe {
            (self.destroy)(self.context);
            FreeLibrary(self.module);
        }
    }
}

// ============================================================================
// PDH Backend (Thermal Zone CPU Temp + Non-NVIDIA GPU fallback)
// ============================================================================

struct PdhBackend {
    query: PDH_HQUERY,
    thermal_hp: PDH_HCOUNTER,
    thermal_std: PDH_HCOUNTER,
    gpu_util: PDH_HCOUNTER,
    gpu_vram: PDH_HCOUNTER,
    net_rx: PDH_HCOUNTER,
    net_tx: PDH_HCOUNTER,
    disk_bytes: PDH_HCOUNTER,
    disk_read: PDH_HCOUNTER,
    disk_write: PDH_HCOUNTER,
    primed: bool,
}

impl PdhBackend {
    unsafe fn try_init(need_gpu: bool) -> Option<Self> {
        let mut query = null_mut();
        if PdhOpenQueryW(null(), 0, &mut query) != 0 || query.is_null() {
            return None;
        }

        let add = |path: &str| -> PDH_HCOUNTER {
            let mut h = null_mut();
            let w = to_wide(path);
            if PdhAddEnglishCounterW(query, w.as_ptr(), 0, &mut h) != 0 {
                null_mut()
            } else {
                h
            }
        };

        let thermal_hp = add("\\Thermal Zone Information(*)\\High Precision Temperature");
        let thermal_std = add("\\Thermal Zone Information(*)\\Temperature");
        let net_rx = add("\\Network Interface(*)\\Bytes Received/sec");
        let net_tx = add("\\Network Interface(*)\\Bytes Sent/sec");
        let disk_bytes = add("\\PhysicalDisk(_Total)\\Disk Bytes/sec");
        let disk_read = add("\\PhysicalDisk(_Total)\\Disk Read Bytes/sec");
        let disk_write = add("\\PhysicalDisk(_Total)\\Disk Write Bytes/sec");

        let (gpu_util, gpu_vram) = if need_gpu {
            (
                add("\\GPU Engine(*)\\Utilization Percentage"),
                add("\\GPU Adapter Memory(*)\\Dedicated Usage"),
            )
        } else {
            (null_mut(), null_mut())
        };

        if thermal_hp.is_null()
            && thermal_std.is_null()
            && gpu_util.is_null()
            && gpu_vram.is_null()
            && net_rx.is_null()
            && net_tx.is_null()
            && disk_bytes.is_null()
        {
            PdhCloseQuery(query);
            return None;
        }

        let _ = PdhCollectQueryData(query);

        Some(Self {
            query,
            thermal_hp,
            thermal_std,
            gpu_util,
            gpu_vram,
            net_rx,
            net_tx,
            disk_bytes,
            disk_read,
            disk_write,
            primed: false,
        })
    }

    fn collect(&mut self) {
        unsafe {
            let _ = PdhCollectQueryData(self.query);
            self.primed = true;
        }
    }

    unsafe fn read_counter_array(counter: PDH_HCOUNTER) -> Vec<(String, f64)> {
        if counter.is_null() {
            return Vec::new();
        }
        let mut buf_size: DWORD = 0;
        let mut item_count: DWORD = 0;
        let status = PdhGetFormattedCounterArrayW(
            counter,
            PDH_FMT_DOUBLE,
            &mut buf_size,
            &mut item_count,
            null_mut(),
        );
        if status != PDH_MORE_DATA || buf_size == 0 || item_count == 0 {
            return Vec::new();
        }

        let mut buf = vec![0u64; (buf_size as usize).div_ceil(size_of::<u64>())];
        let mut aligned_size = (buf.len() * size_of::<u64>()) as DWORD;
        let items_ptr = buf.as_mut_ptr() as *mut PDH_FMT_COUNTERVALUE_ITEM_W;
        let status = PdhGetFormattedCounterArrayW(
            counter,
            PDH_FMT_DOUBLE,
            &mut aligned_size,
            &mut item_count,
            items_ptr,
        );
        if status != 0 {
            return Vec::new();
        }

        let max_items = (buf.len() * size_of::<u64>()) / size_of::<PDH_FMT_COUNTERVALUE_ITEM_W>();
        let actual_count = (item_count as usize).min(max_items);
        let items = std::slice::from_raw_parts(items_ptr, actual_count);
        let mut out = Vec::with_capacity(items.len());
        for item in items {
            if item.FmtValue.CStatus == 0 {
                let name = if item.szName.is_null() {
                    String::new()
                } else {
                    let mut len = 0usize;
                    while *item.szName.add(len) != 0 {
                        len += 1;
                    }
                    String::from_utf16_lossy(std::slice::from_raw_parts(item.szName, len))
                };
                out.push((name, item.FmtValue.Value.doubleValue));
            }
        }
        out
    }

    fn read_acpi_temp(&self) -> Option<f32> {
        if !self.primed {
            return None;
        }
        unsafe {
            let mut best: Option<f32> = None;

            for (_name, val) in Self::read_counter_array(self.thermal_hp) {
                // Tenths of Kelvin
                let c = (val / 10.0) - 273.15;
                if c > 5.0 && c < 125.0 {
                    let c = c as f32;
                    best = Some(best.map_or(c, |prev| prev.max(c)));
                }
            }
            if best.is_some() {
                return best;
            }

            for (_name, val) in Self::read_counter_array(self.thermal_std) {
                // Kelvin
                let c = val - 273.15;
                if c > 5.0 && c < 125.0 {
                    let c = c as f32;
                    best = Some(best.map_or(c, |prev| prev.max(c)));
                }
            }
            best
        }
    }

    fn read_gpu_fallback(&self) -> (Option<f32>, Option<f32>) {
        if !self.primed {
            return (None, None);
        }
        unsafe {
            let util_items = Self::read_counter_array(self.gpu_util);
            let vram_items = Self::read_counter_array(self.gpu_vram);
            extract_gpu_metrics_for_luid(&util_items, &vram_items, "")
        }
    }

    fn read_gpus_for_adapters(&self, adapters: &[DxgiAdapterInfo]) -> Vec<GpuSnapshot> {
        let (util_items, vram_items) = if self.primed {
            unsafe {
                (
                    Self::read_counter_array(self.gpu_util),
                    Self::read_counter_array(self.gpu_vram),
                )
            }
        } else {
            (Vec::new(), Vec::new())
        };

        adapters
            .iter()
            .enumerate()
            .map(|(index, adapter)| {
                let (mut usage_pct, mut vram_used_gb) =
                    extract_gpu_metrics_for_luid(&util_items, &vram_items, &adapter.luid_tag);
                if adapters.len() == 1 && usage_pct.is_none() && vram_used_gb.is_none() {
                    let (u, v) = extract_gpu_metrics_for_luid(&util_items, &vram_items, "");
                    usage_pct = u;
                    vram_used_gb = v;
                }
                GpuSnapshot {
                    index,
                    name: adapter.name.clone(),
                    usage_pct,
                    vram_used_gb,
                    vram_total_gb: adapter.vram_total_gb,
                    temp_c: None,
                    power_w: None,
                }
            })
            .collect()
    }

    fn read_network_bps(&self) -> (f64, f64) {
        if !self.primed {
            return (0.0, 0.0);
        }
        unsafe {
            let sum_net = |counter: PDH_HCOUNTER| -> f64 {
                Self::read_counter_array(counter)
                    .into_iter()
                    .filter(|(name, v)| {
                        *v > 0.0 && !name.to_ascii_lowercase().contains("loopback")
                    })
                    .map(|(_, v)| v)
                    .sum()
            };
            (sum_net(self.net_rx), sum_net(self.net_tx))
        }
    }

    fn read_disk_bps(&self) -> f64 {
        self.read_scalar_counter(self.disk_bytes)
    }

    fn read_disk_rw_bps(&self) -> (f64, f64) {
        (
            self.read_scalar_counter(self.disk_read),
            self.read_scalar_counter(self.disk_write),
        )
    }

    fn read_scalar_counter(&self, counter: PDH_HCOUNTER) -> f64 {
        if !self.primed || counter.is_null() {
            return 0.0;
        }
        unsafe {
            let mut val: PDH_FMT_COUNTERVALUE = zeroed();
            let status =
                PdhGetFormattedCounterValue(counter, PDH_FMT_DOUBLE, null_mut(), &mut val);
            if status == 0 && val.CStatus == 0 {
                val.Value.doubleValue.max(0.0)
            } else {
                0.0
            }
        }
    }
}

impl Drop for PdhBackend {
    fn drop(&mut self) {
        unsafe {
            if !self.query.is_null() {
                PdhCloseQuery(self.query);
            }
        }
    }
}

fn extract_gpu_metrics_for_luid(
    util_items: &[(String, f64)],
    vram_items: &[(String, f64)],
    luid_tag: &str,
) -> (Option<f32>, Option<f32>) {
    let matches_luid = |name: &str| -> bool {
        luid_tag.is_empty() || name.to_ascii_lowercase().contains(luid_tag)
    };

    let mut found_util = false;
    let mut sum_3d = 0.0f64;
    let mut max_any = 0.0f64;
    for (name, val) in util_items {
        if !matches_luid(name) {
            continue;
        }
        found_util = true;
        if *val > 0.0 {
            if name.contains("engtype_3D") {
                sum_3d += *val;
            }
            if *val > max_any {
                max_any = *val;
            }
        }
    }
    let gpu_pct = if found_util {
        let pct = if sum_3d > 0.0 { sum_3d } else { max_any };
        Some((pct as f32).clamp(0.0, 100.0))
    } else {
        None
    };

    let mut found_vram = false;
    let mut max_bytes = 0.0f64;
    for (name, val) in vram_items {
        if !matches_luid(name) {
            continue;
        }
        found_vram = true;
        if *val > max_bytes {
            max_bytes = *val;
        }
    }
    let vram_gb = if found_vram && (max_bytes > 0.0 || !luid_tag.is_empty()) {
        Some((max_bytes / (1024.0 * 1024.0 * 1024.0)) as f32)
    } else {
        None
    };

    (gpu_pct, vram_gb)
}

// ============================================================================
// HWiNFO64 Shared Memory CPU Temp Reader (Global\HWiNFO_SENS_SM2)
// ============================================================================

#[repr(C, packed)]
struct HwinfoHeader {
    signature: u32,
    version: u32,
    revision: u32,
    poll_time: i64,
    offset_sensor: u32,
    size_sensor: u32,
    num_sensors: u32,
    offset_reading: u32,
    size_reading: u32,
    num_readings: u32,
}

#[repr(C, packed)]
struct HwinfoReading {
    reading_type: u32, // 1 = TEMP
    sensor_index: u32,
    reading_id: u32,
    label_orig: [u8; 128],
    label_user: [u8; 128],
    unit: [u8; 16],
    value: f64,
    value_min: f64,
    value_max: f64,
    value_avg: f64,
}

fn cstr_from_bytes(bytes: &[u8]) -> String {
    let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    String::from_utf8_lossy(&bytes[..end]).into_owned()
}

unsafe fn mapped_region_size(base: *const c_void) -> usize {
    let mut mbi: MEMORY_BASIC_INFORMATION = zeroed();
    let ret = VirtualQuery(base, &mut mbi, size_of::<MEMORY_BASIC_INFORMATION>());
    if ret == 0 {
        0
    } else {
        mbi.RegionSize
    }
}

fn read_hwinfo_cpu_temp() -> Option<f32> {
    unsafe {
        let mut handle = null_mut();
        for map_name in ["Global\\HWiNFO_SENS_SM2", "Local\\HWiNFO_SENS_SM2"] {
            let name = to_wide(map_name);
            let h = OpenFileMappingW(FILE_MAP_READ, 0, name.as_ptr());
            if !h.is_null() {
                handle = h;
                break;
            }
        }
        if handle.is_null() {
            return None;
        }
        let base = MapViewOfFile(handle, FILE_MAP_READ, 0, 0, 0);
        if base.is_null() {
            CloseHandle(handle);
            return None;
        }

        let region_size = mapped_region_size(base);
        let mut result: Option<(u8, f32)> = None;

        if region_size >= size_of::<HwinfoHeader>() {
            let header = std::ptr::read_unaligned(base as *const HwinfoHeader);
            let sig = header.signature;
            let offset_reading = header.offset_reading as usize;
            let size_reading = header.size_reading as usize;
            let num_readings = header.num_readings as usize;

            // "HWiS" in little endian = 0x53695748
            if sig == 0x5369_5748
                && size_reading >= size_of::<HwinfoReading>()
                && num_readings < 8192
            {
                let base_bytes = base as *const u8;
                for i in 0..num_readings {
                    let Some(entry_off) = i
                        .checked_mul(size_reading)
                        .and_then(|o| offset_reading.checked_add(o))
                    else {
                        break;
                    };
                    let Some(entry_end) = entry_off.checked_add(size_of::<HwinfoReading>()) else {
                        break;
                    };
                    if entry_end > region_size {
                        break;
                    }
                    let ptr = base_bytes.add(entry_off) as *const HwinfoReading;
                    let reading = std::ptr::read_unaligned(ptr);
                    if reading.reading_type != 1 {
                        continue;
                    }
                    let val = reading.value;
                    if !(5.0..130.0).contains(&val) {
                        continue;
                    }
                    let label = cstr_from_bytes(&reading.label_orig);
                    let lower = label.to_ascii_lowercase();

                    let priority = if lower.contains("cpu package")
                        || lower.contains("tctl/tdie")
                        || lower.contains("cpu (tdie)")
                    {
                        1
                    } else if lower.contains("core max") || lower.contains("cpu die") {
                        2
                    } else if lower == "cpu" || lower.starts_with("cpu ") {
                        3
                    } else {
                        continue;
                    };

                    match result {
                        None => result = Some((priority, val as f32)),
                        Some((best_p, _)) if priority < best_p => {
                            result = Some((priority, val as f32))
                        }
                        _ => {}
                    }
                }
            }
        }

        UnmapViewOfFile(base);
        CloseHandle(handle);
        result.map(|(_, v)| v)
    }
}

fn read_hwinfo_gpu_telemetry() -> (Option<f32>, Option<f32>) {
    unsafe {
        let mut handle = null_mut();
        for map_name in ["Global\\HWiNFO_SENS_SM2", "Local\\HWiNFO_SENS_SM2"] {
            let name = to_wide(map_name);
            let h = OpenFileMappingW(FILE_MAP_READ, 0, name.as_ptr());
            if !h.is_null() {
                handle = h;
                break;
            }
        }
        if handle.is_null() {
            return (None, None);
        }
        let base = MapViewOfFile(handle, FILE_MAP_READ, 0, 0, 0);
        if base.is_null() {
            CloseHandle(handle);
            return (None, None);
        }

        let region_size = mapped_region_size(base);
        let mut best_temp: Option<(u8, f32)> = None;
        let mut best_power: Option<(u8, f32)> = None;

        if region_size >= size_of::<HwinfoHeader>() {
            let header = std::ptr::read_unaligned(base as *const HwinfoHeader);
            let sig = header.signature;
            let offset_reading = header.offset_reading as usize;
            let size_reading = header.size_reading as usize;
            let num_readings = header.num_readings as usize;

            if sig == 0x5369_5748
                && size_reading >= size_of::<HwinfoReading>()
                && num_readings < 8192
            {
                let base_bytes = base as *const u8;
                for i in 0..num_readings {
                    let Some(entry_off) = i
                        .checked_mul(size_reading)
                        .and_then(|o| offset_reading.checked_add(o))
                    else {
                        break;
                    };
                    let Some(entry_end) = entry_off.checked_add(size_of::<HwinfoReading>()) else {
                        break;
                    };
                    if entry_end > region_size {
                        break;
                    }
                    let ptr = base_bytes.add(entry_off) as *const HwinfoReading;
                    let reading = std::ptr::read_unaligned(ptr);
                    let val = reading.value;
                    let label = cstr_from_bytes(&reading.label_orig).to_ascii_lowercase();

                    if reading.reading_type == 1 && (5.0..130.0).contains(&val) {
                        let prio = if label == "gpu temperature" || label.contains("gpu edge") {
                            1
                        } else if label.contains("gpu core") || label.contains("gpu thermal diode")
                        {
                            2
                        } else if label.contains("gpu hot spot") || label.contains("gpu hotspot") {
                            3
                        } else {
                            continue;
                        };
                        match best_temp {
                            None => best_temp = Some((prio, val as f32)),
                            Some((bp, _)) if prio < bp => best_temp = Some((prio, val as f32)),
                            _ => {}
                        }
                    } else if reading.reading_type == 5 && (0.0..=1000.0).contains(&val) {
                        let prio = if label.contains("total board power")
                            || label == "gpu power"
                            || label.contains("gpu power (total)")
                        {
                            1
                        } else if label.contains("gpu asic power")
                            || label.contains("gpu chip power")
                            || label.contains("gpu core power")
                        {
                            2
                        } else {
                            continue;
                        };
                        match best_power {
                            None => best_power = Some((prio, val as f32)),
                            Some((bp, _)) if prio < bp => best_power = Some((prio, val as f32)),
                            _ => {}
                        }
                    }
                }
            }
        }

        UnmapViewOfFile(base);
        CloseHandle(handle);
        (best_temp.map(|(_, v)| v), best_power.map(|(_, v)| v))
    }
}

// ============================================================================
// Core Temp Shared Memory CPU Temp Reader
// ============================================================================

#[repr(C)]
struct CoreTempSharedData {
    ui_load: [u32; 256],
    ui_tj_max: [u32; 128],
    ui_core_cnt: u32,
    ui_cpu_cnt: u32,
    f_temp: [f32; 256],
    f_vid: f32,
    f_cpu_speed: f32,
    f_fsb_speed: f32,
    f_multiplier: f32,
    s_cpu_name: [u8; 100],
    uc_fahrenheit: u8,
    uc_delta_to_tj_max: u8,
}

fn read_coretemp_cpu_temp() -> Option<f32> {
    unsafe {
        for map_name in ["CoreTempMappingObjectEx", "CoreTempMappingObject"] {
            let wide = to_wide(map_name);
            let handle = OpenFileMappingW(FILE_MAP_READ, 0, wide.as_ptr());
            if handle.is_null() {
                continue;
            }
            let base = MapViewOfFile(handle, FILE_MAP_READ, 0, 0, size_of::<CoreTempSharedData>());
            if base.is_null() {
                CloseHandle(handle);
                continue;
            }
            if mapped_region_size(base) < size_of::<CoreTempSharedData>() {
                UnmapViewOfFile(base);
                CloseHandle(handle);
                continue;
            }

            let data = std::ptr::read_unaligned(base as *const CoreTempSharedData);
            UnmapViewOfFile(base);
            CloseHandle(handle);

            let count = (data.ui_core_cnt as usize).min(256);
            if count == 0 {
                continue;
            }

            let mut max_temp: Option<f32> = None;
            for i in 0..count {
                let mut t = data.f_temp[i];
                if data.uc_delta_to_tj_max != 0 {
                    let tj = data.ui_tj_max[0] as f32;
                    if tj > 0.0 {
                        t = tj - t;
                    }
                }
                if data.uc_fahrenheit != 0 {
                    t = (t - 32.0) * (5.0 / 9.0);
                }
                if t > 5.0 && t < 130.0 {
                    max_temp = Some(max_temp.map_or(t, |p| p.max(t)));
                }
            }
            if max_temp.is_some() {
                return max_temp;
            }
        }
        None
    }
}

// ============================================================================
// MSI Afterburner Shared Memory CPU Temp Reader (MAHMSharedMemory)
// ============================================================================

#[repr(C)]
struct MahmHeader {
    signature: u32, // 'MAHM' = 0x4D41484D
    version: u32,
    header_size: u32,
    num_entries: u32,
    entry_size: u32,
    time: i32,
}

#[repr(C)]
struct MahmEntry {
    src_name: [u8; 260],
    src_units: [u8; 260],
    localized_name: [u8; 260],
    localized_units: [u8; 260],
    recommended_fmt: [u8; 260],
    data: f32,
    min_limit: f32,
    max_limit: f32,
    flags: u32,
}

fn read_afterburner_cpu_temp() -> Option<f32> {
    unsafe {
        let wide = to_wide("MAHMSharedMemory");
        let handle = OpenFileMappingW(FILE_MAP_READ, 0, wide.as_ptr());
        if handle.is_null() {
            return None;
        }
        let base = MapViewOfFile(handle, FILE_MAP_READ, 0, 0, 0);
        if base.is_null() {
            CloseHandle(handle);
            return None;
        }

        let region_size = mapped_region_size(base);
        let mut temp: Option<f32> = None;

        if region_size >= size_of::<MahmHeader>() {
            let hdr = std::ptr::read_unaligned(base as *const MahmHeader);
            let header_size = hdr.header_size as usize;
            let entry_size = hdr.entry_size as usize;
            let num_entries = hdr.num_entries as usize;

            if hdr.signature == 0x4D41_484D
                && entry_size >= size_of::<MahmEntry>()
                && num_entries < 512
            {
                let base_bytes = base as *const u8;
                for i in 0..num_entries {
                    let Some(entry_off) = i
                        .checked_mul(entry_size)
                        .and_then(|o| header_size.checked_add(o))
                    else {
                        break;
                    };
                    let Some(entry_end) = entry_off.checked_add(size_of::<MahmEntry>()) else {
                        break;
                    };
                    if entry_end > region_size {
                        break;
                    }
                    let ptr = base_bytes.add(entry_off) as *const MahmEntry;
                    let entry = std::ptr::read_unaligned(ptr);
                    let name = cstr_from_bytes(&entry.src_name).to_ascii_lowercase();
                    if name == "cpu temperature" && (5.0..130.0).contains(&entry.data) {
                        temp = Some(entry.data);
                        break;
                    }
                }
            }
        }

        UnmapViewOfFile(base);
        CloseHandle(handle);
        temp
    }
}

fn read_afterburner_gpu_telemetry() -> (Option<f32>, Option<f32>) {
    unsafe {
        let wide = to_wide("MAHMSharedMemory");
        let handle = OpenFileMappingW(FILE_MAP_READ, 0, wide.as_ptr());
        if handle.is_null() {
            return (None, None);
        }
        let base = MapViewOfFile(handle, FILE_MAP_READ, 0, 0, 0);
        if base.is_null() {
            CloseHandle(handle);
            return (None, None);
        }

        let region_size = mapped_region_size(base);
        let mut temp: Option<f32> = None;
        let mut power: Option<f32> = None;

        if region_size >= size_of::<MahmHeader>() {
            let hdr = std::ptr::read_unaligned(base as *const MahmHeader);
            let header_size = hdr.header_size as usize;
            let entry_size = hdr.entry_size as usize;
            let num_entries = hdr.num_entries as usize;

            if hdr.signature == 0x4D41_484D
                && entry_size >= size_of::<MahmEntry>()
                && num_entries < 512
            {
                let base_bytes = base as *const u8;
                for i in 0..num_entries {
                    let Some(entry_off) = i
                        .checked_mul(entry_size)
                        .and_then(|o| header_size.checked_add(o))
                    else {
                        break;
                    };
                    let Some(entry_end) = entry_off.checked_add(size_of::<MahmEntry>()) else {
                        break;
                    };
                    if entry_end > region_size {
                        break;
                    }
                    let ptr = base_bytes.add(entry_off) as *const MahmEntry;
                    let entry = std::ptr::read_unaligned(ptr);
                    let name = cstr_from_bytes(&entry.src_name).to_ascii_lowercase();
                    if temp.is_none()
                        && (name == "gpu temperature" || name == "gpu1 temperature")
                        && (5.0..130.0).contains(&entry.data)
                    {
                        temp = Some(entry.data);
                    } else if power.is_none()
                        && (name == "gpu power" || name == "gpu1 power")
                        && (0.0..=1000.0).contains(&entry.data)
                    {
                        power = Some(entry.data);
                    }
                }
            }
        }

        UnmapViewOfFile(base);
        CloseHandle(handle);
        (temp, power)
    }
}

// ============================================================================
// Direct Network (iphlpapi GetIfTable) & Disk I/O (ntdll) Trackers
// ============================================================================

struct NetTracker {
    prev: HashMap<u32, (u32, u32)>,
    cur: HashMap<u32, (u32, u32)>,
    buf: Vec<u32>,
    last_time: Instant,
}

impl NetTracker {
    fn new() -> Self {
        let mut t = Self {
            prev: HashMap::with_capacity(8),
            cur: HashMap::with_capacity(8),
            buf: Vec::new(),
            last_time: Instant::now(),
        };
        t.snapshot_into_cur();
        std::mem::swap(&mut t.prev, &mut t.cur);
        t
    }

    fn snapshot_into_cur(&mut self) {
        self.cur.clear();
        unsafe {
            let mut size: ULONG = (self.buf.len() * size_of::<u32>()) as ULONG;
            let mut status = if size >= 4 {
                GetIfTable(self.buf.as_mut_ptr() as *mut c_void, &mut size, 0)
            } else {
                ERROR_INSUFFICIENT_BUFFER
            };
            if status == ERROR_INSUFFICIENT_BUFFER {
                if size < 4 {
                    return;
                }
                let needed_bytes = size as usize + 1024;
                self.buf.resize(needed_bytes.div_ceil(size_of::<u32>()), 0);
                let mut buf_size = (self.buf.len() * size_of::<u32>()) as ULONG;
                status = GetIfTable(self.buf.as_mut_ptr() as *mut c_void, &mut buf_size, 0);
            }
            let byte_len = self.buf.len() * size_of::<u32>();
            if status != 0 || byte_len < 4 {
                return;
            }
            let num_entries = self.buf[0] as usize;
            let rows_ptr = (self.buf.as_ptr() as *const u8).add(4) as *const MIB_IFROW;
            let max_rows = byte_len.saturating_sub(4) / size_of::<MIB_IFROW>();
            let count = num_entries.min(max_rows);

            for i in 0..count {
                let row = std::ptr::read_unaligned(rows_ptr.add(i));
                if row.dwType == IF_TYPE_SOFTWARE_LOOPBACK {
                    continue;
                }
                if row.dwOperStatus != IF_OPER_STATUS_CONNECTED
                    && row.dwOperStatus != IF_OPER_STATUS_OPERATIONAL
                {
                    continue;
                }
                // Prefer physical Ethernet / Wi-Fi adapters (avoid double-counting filter miniports)
                if (row.dwType == IF_TYPE_ETHERNET_CSMACD || row.dwType == IF_TYPE_IEEE80211)
                    && row.dwPhysAddrLen == 6
                {
                    let descr = cstr_from_bytes(&row.bDescr[..(row.dwDescrLen as usize).min(256)])
                        .to_ascii_lowercase();
                    if descr.contains("filter")
                        || descr.contains("qos")
                        || descr.contains("wfp")
                        || descr.contains("lightweight")
                    {
                        continue;
                    }
                    self.cur
                        .insert(row.dwIndex, (row.dwInOctets, row.dwOutOctets));
                }
            }
        }
    }

    fn sample_bps(&mut self) -> (f64, f64) {
        let now = Instant::now();
        let dt = now.duration_since(self.last_time).as_secs_f64();
        self.snapshot_into_cur();
        let mut rx_bytes: u64 = 0;
        let mut tx_bytes: u64 = 0;

        if dt > 0.05 {
            for (&idx, &(in_oct, out_oct)) in &self.cur {
                if let Some(&(prev_in, prev_out)) = self.prev.get(&idx) {
                    rx_bytes = rx_bytes.saturating_add(in_oct.wrapping_sub(prev_in) as u64);
                    tx_bytes = tx_bytes.saturating_add(out_oct.wrapping_sub(prev_out) as u64);
                }
            }
            std::mem::swap(&mut self.prev, &mut self.cur);
            self.last_time = now;
            (rx_bytes as f64 / dt, tx_bytes as f64 / dt)
        } else {
            (0.0, 0.0)
        }
    }
}

struct DiskIoTracker {
    prev_read: u64,
    prev_write: u64,
    last_time: Instant,
}

impl DiskIoTracker {
    fn new() -> Self {
        let (r, w) = Self::read_io_bytes().unwrap_or((0, 0));
        Self {
            prev_read: r,
            prev_write: w,
            last_time: Instant::now(),
        }
    }

    fn read_io_bytes() -> Option<(u64, u64)> {
        unsafe {
            // SystemPerformanceInformation = 2
            // Offset 8: IoReadTransferCount (i64), Offset 16: IoWriteTransferCount (i64)
            let mut buf = [0u64; 64];
            let mut ret_len: ULONG = 0;
            let status = NtQuerySystemInformation(
                2,
                buf.as_mut_ptr() as *mut c_void,
                (buf.len() * size_of::<u64>()) as ULONG,
                &mut ret_len,
            );
            if status >= 0 && ret_len >= 24 {
                Some((buf[1], buf[2]))
            } else {
                None
            }
        }
    }

    fn sample_rw_bps(&mut self) -> (f64, f64) {
        let now = Instant::now();
        let dt = now.duration_since(self.last_time).as_secs_f64();
        let Some((cur_r, cur_w)) = Self::read_io_bytes() else {
            return (0.0, 0.0);
        };
        if dt > 0.05 {
            let dr = cur_r.saturating_sub(self.prev_read);
            let dw = cur_w.saturating_sub(self.prev_write);
            self.prev_read = cur_r;
            self.prev_write = cur_w;
            self.last_time = now;
            (dr as f64 / dt, dw as f64 / dt)
        } else {
            (0.0, 0.0)
        }
    }
}

// ============================================================================
// Main Telemetry Collector
// ============================================================================

pub struct TelemetryCollector {
    prev_idle: u64,
    prev_kernel: u64,
    prev_user: u64,
    nvml: Option<NvmlBackend>,
    dxgi_adapters: Vec<DxgiAdapterInfo>,
    adlx: Option<AdlxBackend>,
    adl: Option<AdlBackend>,
    pdh: Option<PdhBackend>,
    pawnio: Option<PawnIoCpuTemp>,
    pawnio_needs_admin: bool,
    net: NetTracker,
    disk: DiskIoTracker,
}

fn filetime_to_u64(ft: FILETIME) -> u64 {
    ((ft.dwHighDateTime as u64) << 32) | (ft.dwLowDateTime as u64)
}

impl TelemetryCollector {
    pub fn new() -> Self {
        let mut idle = FILETIME {
            dwLowDateTime: 0,
            dwHighDateTime: 0,
        };
        let mut kernel = idle;
        let mut user = idle;
        unsafe {
            GetSystemTimes(&mut idle, &mut kernel, &mut user);
        }

        let nvml = unsafe { NvmlBackend::try_init() };
        let (dxgi_adapters, adlx, adl) = if nvml.is_none() {
            let adapters = enumerate_dxgi_adapters();
            let adlx = unsafe { AdlxBackend::try_init() };
            let adl = if adlx.is_none() {
                unsafe { AdlBackend::try_init() }
            } else {
                None
            };
            (adapters, adlx, adl)
        } else {
            (Vec::new(), None, None)
        };
        let (pawnio, pawnio_needs_admin) = match PawnIoCpuTemp::try_init() {
            Ok(p) => (Some(p), false),
            Err(PawnIoInitError::NeedsAdmin) => (None, true),
            Err(_) => (None, false),
        };
        // Only initialize heavy Windows PDH counters if NVML or PawnIO isn't available;
        // NetTracker (iphlpapi) and DiskIoTracker (ntdll) already handle Net/Disk directly
        // with near-zero CPU and memory.
        let need_pdh = nvml.is_none() || pawnio.is_none();
        let pdh = if need_pdh {
            unsafe { PdhBackend::try_init(nvml.is_none()) }
        } else {
            None
        };

        Self {
            prev_idle: filetime_to_u64(idle),
            prev_kernel: filetime_to_u64(kernel),
            prev_user: filetime_to_u64(user),
            nvml,
            dxgi_adapters,
            adlx,
            adl,
            pdh,
            pawnio,
            pawnio_needs_admin,
            net: NetTracker::new(),
            disk: DiskIoTracker::new(),
        }
    }

    pub fn sample(&mut self) -> TelemetrySnapshot {
        let mut snap = TelemetrySnapshot::default();
        snap.cpu_temp_needs_admin = self.pawnio_needs_admin;

        // 1. CPU Usage
        snap.cpu_usage_pct = self.sample_cpu_usage();

        // 2. RAM Usage
        let (ram_used, ram_total, ram_pct) = Self::sample_ram();
        snap.ram_used_gb = ram_used;
        snap.ram_total_gb = ram_total;
        snap.ram_usage_pct = ram_pct;

        // 3. Collect PDH once per tick
        if let Some(pdh) = self.pdh.as_mut() {
            pdh.collect();
        }

        // 4. CPU Temp & Power (PawnIO -> HWiNFO64 -> MSI Afterburner -> Core Temp -> ACPI PDH Thermal Zone)
        if let Some(p) = self.pawnio.as_mut() {
            snap.cpu_power_w = p.read_power_w();
        }
        if let Some(t) = self.pawnio.as_ref().and_then(|p| p.read_temp_c()) {
            snap.cpu_temp_c = Some(t);
            snap.cpu_temp_source = "PawnIO";
        } else if let Some(t) = read_hwinfo_cpu_temp() {
            snap.cpu_temp_c = Some(t);
            snap.cpu_temp_source = "HWiNFO";
        } else if let Some(t) = read_afterburner_cpu_temp() {
            snap.cpu_temp_c = Some(t);
            snap.cpu_temp_source = "Afterburner";
        } else if let Some(t) = read_coretemp_cpu_temp() {
            snap.cpu_temp_c = Some(t);
            snap.cpu_temp_source = "CoreTemp";
        } else if let Some(t) = self.pdh.as_ref().and_then(|p| p.read_acpi_temp()) {
            snap.cpu_temp_c = Some(t);
            snap.cpu_temp_source = "ACPI";
        } else if self.pawnio_needs_admin {
            snap.cpu_temp_source = "Run as Admin";
        } else {
            snap.cpu_temp_source = "N/A";
        }

        // 5. GPU & VRAM (NVML multi-GPU -> DXGI + AMD ADL2 / PDH fallback)
        if let Some(nvml) = self.nvml.as_ref() {
            let gpus = nvml.read_all();
            if let Some(first) = gpus.first() {
                snap.gpu_usage_pct = first.usage_pct;
                snap.vram_used_gb = first.vram_used_gb;
                snap.vram_total_gb = first.vram_total_gb;
                snap.gpu_temp_c = first.temp_c;
                snap.gpu_power_w = first.power_w;
            }
            snap.gpus = gpus;
            snap.gpu_source = "NVML";
        } else if !self.dxgi_adapters.is_empty() {
            let mut gpus = if let Some(pdh) = self.pdh.as_ref() {
                pdh.read_gpus_for_adapters(&self.dxgi_adapters)
            } else {
                self.dxgi_adapters
                    .iter()
                    .enumerate()
                    .map(|(index, a)| GpuSnapshot {
                        index,
                        name: a.name.clone(),
                        vram_total_gb: a.vram_total_gb,
                        ..Default::default()
                    })
                    .collect()
            };

            let (amd_readings, amd_src): (Vec<AdlReading>, &'static str) =
                if let Some(adlx) = self.adlx.as_ref() {
                    (adlx.read_all(), "ADLX+DXGI")
                } else if let Some(adl) = self.adl.as_ref() {
                    (adl.read_all(), "ADL+DXGI")
                } else {
                    (Vec::new(), "DXGI+PDH")
                };

            let mut integrated_flags: Vec<bool> = gpus
                .iter()
                .map(|g| is_integrated_gpu_name(&g.name))
                .collect();

            let mut used_amd = false;
            if !amd_readings.is_empty() {
                let mut matched = vec![false; gpus.len()];
                for r in &amd_readings {
                    let r_norm = r.name.to_ascii_lowercase();
                    // First try name match among AMD DXGI adapters
                    let target_idx = gpus
                        .iter()
                        .enumerate()
                        .find(|(i, g)| {
                            !matched[*i]
                                && self
                                    .dxgi_adapters
                                    .get(*i)
                                    .is_some_and(|a| a.vendor_id == DXGI_AMD_VENDOR_ID)
                                && !r_norm.is_empty()
                                && (g.name.to_ascii_lowercase().contains(&r_norm)
                                    || r_norm.contains(&g.name.to_ascii_lowercase()))
                        })
                        .map(|(i, _)| i)
                        .or_else(|| {
                            // Positional fallback among AMD DXGI adapters
                            gpus.iter()
                                .enumerate()
                                .find(|(i, _)| {
                                    !matched[*i]
                                        && self
                                            .dxgi_adapters
                                            .get(*i)
                                            .is_some_and(|a| a.vendor_id == DXGI_AMD_VENDOR_ID)
                                })
                                .map(|(i, _)| i)
                        });
                    if let Some(i) = target_idx {
                        matched[i] = true;
                        if r.is_integrated {
                            integrated_flags[i] = true;
                        }
                        if gpus[i].vram_total_gb.is_none() && r.vram_total_gb.is_some() {
                            gpus[i].vram_total_gb = r.vram_total_gb;
                            used_amd = true;
                        }
                        if gpus[i].vram_used_gb.is_none() && r.vram_used_gb.is_some() {
                            gpus[i].vram_used_gb = r.vram_used_gb;
                            used_amd = true;
                        }
                        if r.temp_c.is_some() {
                            gpus[i].temp_c = r.temp_c;
                            used_amd = true;
                        }
                        if r.power_w.is_some() {
                            gpus[i].power_w = r.power_w;
                            used_amd = true;
                        }
                        if gpus[i].usage_pct.is_none() && r.usage_pct.is_some() {
                            gpus[i].usage_pct = r.usage_pct;
                            used_amd = true;
                        }
                    }
                }
            }

            // Drop integrated GPUs when at least one discrete GPU is present
            let mut gpu_luids: Vec<(u32, i32)> = self
                .dxgi_adapters
                .iter()
                .map(|a| (a.luid_low, a.luid_high))
                .collect();
            if gpus.len() > 1 && integrated_flags.iter().any(|&ig| !ig) {
                let mut keep = Vec::with_capacity(gpus.len());
                let mut keep_luids = Vec::with_capacity(gpu_luids.len());
                for ((g, luid), is_ig) in gpus
                    .into_iter()
                    .zip(gpu_luids.into_iter())
                    .zip(integrated_flags.into_iter())
                {
                    if !is_ig {
                        keep.push(g);
                        keep_luids.push(luid);
                    }
                }
                gpus = keep;
                gpu_luids = keep_luids;
            }

            // Prune phantom secondary GPUs lacking live workload BEFORE D3DKMT temp fallback
            prune_inactive_gpus(&mut gpus, Some(&mut gpu_luids));

            // Native Windows WDDM D3DKMT temperature fallback for active GPUs still missing temp_c
            for (g, (luid_low, luid_high)) in gpus.iter_mut().zip(gpu_luids.into_iter()) {
                if g.temp_c.is_none() {
                    g.temp_c = read_d3dkmt_gpu_temp(luid_low, luid_high);
                }
            }

            // Fallback to HWiNFO64 / MSI Afterburner shared memory if primary GPU still lacks temp/power
            if let Some(first) = gpus.first_mut() {
                if first.temp_c.is_none() || first.power_w.is_none() {
                    let (ht, hp) = read_hwinfo_gpu_telemetry();
                    if first.temp_c.is_none() {
                        first.temp_c = ht;
                    }
                    if first.power_w.is_none() {
                        first.power_w = hp;
                    }
                }
                if first.temp_c.is_none() || first.power_w.is_none() {
                    let (at, ap) = read_afterburner_gpu_telemetry();
                    if first.temp_c.is_none() {
                        first.temp_c = at;
                    }
                    if first.power_w.is_none() {
                        first.power_w = ap;
                    }
                }
            }

            if let Some(first) = gpus.first() {
                snap.gpu_usage_pct = first.usage_pct;
                snap.vram_used_gb = first.vram_used_gb;
                snap.vram_total_gb = first.vram_total_gb;
                snap.gpu_temp_c = first.temp_c;
                snap.gpu_power_w = first.power_w;
            }
            snap.gpus = gpus;
            snap.gpu_source = if used_amd { amd_src } else { "DXGI+PDH" };
        } else if let Some(pdh) = self.pdh.as_ref() {
            let (mut gpu_pct, mut vram_used) = pdh.read_gpu_fallback();
            let amd_first = self
                .adlx
                .as_ref()
                .and_then(|a| a.read_all().into_iter().next())
                .or_else(|| self.adl.as_ref().and_then(|a| a.read_all().into_iter().next()));
            let (name, vram_total, temp_c, power_w, source) = if let Some(r) = amd_first {
                if gpu_pct.is_none() {
                    gpu_pct = r.usage_pct;
                }
                if vram_used.is_none() {
                    vram_used = r.vram_used_gb;
                }
                let n = if r.name.is_empty() {
                    "GPU 0".to_string()
                } else {
                    r.name
                };
                let src = if self.adlx.is_some() {
                    "ADLX+PDH"
                } else {
                    "ADL+PDH"
                };
                (n, r.vram_total_gb, r.temp_c, r.power_w, src)
            } else {
                ("GPU 0".to_string(), None, None, None, "PDH")
            };
            snap.gpu_usage_pct = gpu_pct;
            snap.vram_used_gb = vram_used;
            snap.vram_total_gb = vram_total;
            snap.gpu_temp_c = temp_c;
            snap.gpu_power_w = power_w;
            snap.gpus.push(GpuSnapshot {
                index: 0,
                name,
                usage_pct: gpu_pct,
                vram_used_gb: vram_used,
                vram_total_gb: vram_total,
                temp_c,
                power_w,
            });
            snap.gpu_source = source;
        } else {
            snap.gpu_source = "N/A";
        }

        // 6. Network & Disk Throughput (Direct Win32/NT APIs with PDH fallback)
        let (rx, tx) = self.net.sample_bps();
        if rx > 0.0 || tx > 0.0 {
            snap.net_rx_bps = rx;
            snap.net_tx_bps = tx;
        } else if let Some(pdh) = self.pdh.as_ref() {
            let (prx, ptx) = pdh.read_network_bps();
            snap.net_rx_bps = prx;
            snap.net_tx_bps = ptx;
        }

        let pdh_disk = self.pdh.as_ref().map_or(0.0, |p| p.read_disk_bps());
        let (pdh_r, pdh_w) = self
            .pdh
            .as_ref()
            .map_or((0.0, 0.0), |p| p.read_disk_rw_bps());
        let (nt_r, nt_w) = self.disk.sample_rw_bps();
        if pdh_r > 0.0 || pdh_w > 0.0 {
            snap.disk_read_bps = pdh_r;
            snap.disk_write_bps = pdh_w;
        } else {
            snap.disk_read_bps = nt_r;
            snap.disk_write_bps = nt_w;
        }
        snap.disk_total_bps = if pdh_disk > 0.0 {
            pdh_disk
        } else {
            snap.disk_read_bps + snap.disk_write_bps
        };

        snap
    }

    fn sample_cpu_usage(&mut self) -> f32 {
        let mut idle = FILETIME {
            dwLowDateTime: 0,
            dwHighDateTime: 0,
        };
        let mut kernel = idle;
        let mut user = idle;
        unsafe {
            if GetSystemTimes(&mut idle, &mut kernel, &mut user) == 0 {
                return 0.0;
            }
        }

        let cur_idle = filetime_to_u64(idle);
        let cur_kernel = filetime_to_u64(kernel);
        let cur_user = filetime_to_u64(user);

        let d_idle = cur_idle.saturating_sub(self.prev_idle);
        let d_kernel = cur_kernel.saturating_sub(self.prev_kernel);
        let d_user = cur_user.saturating_sub(self.prev_user);

        self.prev_idle = cur_idle;
        self.prev_kernel = cur_kernel;
        self.prev_user = cur_user;

        let total = d_kernel.saturating_add(d_user);
        if total == 0 {
            return 0.0;
        }
        let active = total.saturating_sub(d_idle);
        ((active as f64 / total as f64) * 100.0).clamp(0.0, 100.0) as f32
    }

    fn sample_ram() -> (f32, f32, f32) {
        unsafe {
            let mut ms: MEMORYSTATUSEX = zeroed();
            ms.dwLength = size_of::<MEMORYSTATUSEX>() as DWORD;
            if GlobalMemoryStatusEx(&mut ms) == 0 {
                return (0.0, 0.0, 0.0);
            }
            let gb = 1024.0 * 1024.0 * 1024.0;
            let total = (ms.ullTotalPhys as f64 / gb) as f32;
            let used = (ms.ullTotalPhys.saturating_sub(ms.ullAvailPhys) as f64 / gb) as f32;
            let pct = ms.dwMemoryLoad as f32;
            (used, total, pct)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn probe_live_telemetry() {
        let mut collector = TelemetryCollector::new();
        if let Some(pdh) = collector.pdh.as_ref() {
            println!(
                "PDH handles: net_rx={} net_tx={} disk={}",
                !pdh.net_rx.is_null(),
                !pdh.net_tx.is_null(),
                !pdh.disk_bytes.is_null()
            );
        }
        std::thread::sleep(std::time::Duration::from_millis(500));
        let snap = collector.sample();
        println!("Live telemetry snapshot: {:#?}", snap);
        assert!(snap.ram_total_gb > 0.0, "RAM total should be > 0");
        assert!(snap.cpu_usage_pct >= 0.0 && snap.cpu_usage_pct <= 100.0);
    }

    #[test]
    fn dxgi_and_adl_struct_layouts_and_live_probe() {
        #[cfg(target_pointer_width = "64")]
        assert_eq!(size_of::<DxgiAdapterDesc1>(), 312);
        assert_eq!(size_of::<AdlAdapterInfo>(), 1572);
        assert_eq!(size_of::<AdlMemoryInfo>(), 272);
        assert_eq!(size_of::<D3dkmtAdapterPerfData>(), 64);

        assert!(is_adl_amd_vendor_id(1002));
        assert!(is_adl_amd_vendor_id(0x1002));
        assert!(!is_adl_amd_vendor_id(0x10DE));

        let adapters = enumerate_dxgi_adapters();
        assert!(!adapters.is_empty(), "DXGI should detect at least 1 hardware GPU");
        let first = &adapters[0];
        assert!(!first.name.is_empty());
        assert!(first.luid_tag.starts_with("luid_0x"));
        assert!(first.vram_total_gb.unwrap_or(0.0) > 0.0);

        if let Some(t) = read_d3dkmt_gpu_temp(first.luid_low, first.luid_high) {
            assert!((5.0..=130.0).contains(&t));
        }
    }

    #[test]
    fn pdh_luid_matching_separates_multi_gpu() {
        let gb = 1024.0 * 1024.0 * 1024.0;
        let util_items = vec![
            (
                "pid_100_luid_0x00000000_0x00012A4B_phys_0_eng_0_engtype_3D".to_string(),
                42.5,
            ),
            (
                "pid_200_luid_0x00000000_0x00012A4B_phys_0_eng_0_engtype_3D".to_string(),
                10.0,
            ),
            (
                "pid_300_luid_0x00000000_0x00009999_phys_0_eng_0_engtype_3D".to_string(),
                5.0,
            ),
        ];
        let vram_items = vec![
            ("luid_0x00000000_0x00012A4B_phys_0".to_string(), 6.5 * gb),
            ("luid_0x00000000_0x00009999_phys_0".to_string(), 0.5 * gb),
        ];

        let (u0, v0) =
            extract_gpu_metrics_for_luid(&util_items, &vram_items, "luid_0x00000000_0x00012a4b");
        assert_eq!(u0, Some(52.5));
        assert!((v0.unwrap() - 6.5).abs() < 0.01);

        let (u1, v1) =
            extract_gpu_metrics_for_luid(&util_items, &vram_items, "luid_0x00000000_0x00009999");
        assert_eq!(u1, Some(5.0));
        assert!((v1.unwrap() - 0.5).abs() < 0.01);
    }

    #[test]
    fn dxgi_filter_drops_virtual_and_headless_igpu_adapters() {
        let gb: usize = 1024 * 1024 * 1024;
        let mb: usize = 1024 * 1024;

        let mk = |name: &str, vendor_id: u32, bytes: usize| DxgiAdapterInfo {
            name: name.to_string(),
            vendor_id,
            vram_total_gb: if bytes > 0 {
                Some((bytes as f64 / gb as f64) as f32)
            } else {
                None
            },
            dedicated_bytes: bytes,
            luid_low: 1,
            luid_high: 0,
            luid_tag: "luid_0x00000000_0x00000001".to_string(),
        };

        // RX 9070 + Ryzen iGPU (even with 2 GB UMA) + Microsoft Basic + Virtual -> only RX 9070
        let filtered = filter_dxgi_adapters(vec![
            mk("AMD Radeon RX 9070 XT", 0x1002, 16 * gb),
            mk("AMD Radeon(TM) Graphics", 0x1002, 2 * gb),
            mk("Microsoft Basic Render Driver", 0x1414, 0),
            mk("Parsec Virtual Display Adapter", 0x0000, 0),
        ]);
        assert_eq!(filtered.len(), 1);
        assert_eq!(filtered[0].name, "AMD Radeon RX 9070 XT");

        // Dual discrete GPUs (including headless compute GPU) -> both kept
        let dual = filter_dxgi_adapters(vec![
            mk("AMD Radeon RX 9070 XT", 0x1002, 16 * gb),
            mk("NVIDIA GeForce RTX 4060", 0x10DE, 8 * gb),
        ]);
        assert_eq!(dual.len(), 2);

        // iGPU-only system -> keeps the iGPU
        let igpu_only = filter_dxgi_adapters(vec![
            mk("AMD Radeon(TM) Graphics", 0x1002, 512 * mb),
            mk("Microsoft Basic Render Driver", 0x1414, 0),
        ]);
        assert_eq!(igpu_only.len(), 1);
        assert_eq!(igpu_only[0].name, "AMD Radeon(TM) Graphics");
    }

    #[test]
    fn prune_inactive_gpus_drops_phantom_entries_without_values() {
        let real_amd = GpuSnapshot {
            index: 0,
            name: "AMD Radeon RX 9070 XT".to_string(),
            usage_pct: Some(15.0),
            vram_used_gb: Some(4.2),
            vram_total_gb: Some(16.0),
            temp_c: Some(52.0),
            power_w: Some(85.0),
        };
        let phantom_none = GpuSnapshot {
            index: 1,
            name: "Phantom GPU".to_string(),
            vram_total_gb: Some(2.0),
            ..Default::default()
        };
        let phantom_zero = GpuSnapshot {
            index: 2,
            name: "Idle Ghost".to_string(),
            vram_used_gb: Some(0.0),
            vram_total_gb: Some(0.5),
            temp_c: Some(42.0),
            ..Default::default()
        };

        let mut gpus = vec![real_amd.clone(), phantom_none.clone(), phantom_zero];
        prune_inactive_gpus(&mut gpus, None);
        assert_eq!(gpus.len(), 1);
        assert_eq!(gpus[0].index, 0);
        assert_eq!(gpus[0].name, "AMD Radeon RX 9070 XT");

        // Real secondary GPU with active telemetry is kept and re-indexed
        let real_second = GpuSnapshot {
            index: 2,
            name: "Secondary GPU".to_string(),
            usage_pct: Some(0.0),
            vram_used_gb: Some(0.4),
            vram_total_gb: Some(8.0),
            temp_c: None,
            power_w: None,
        };
        let mut dual = vec![real_amd, phantom_none, real_second];
        prune_inactive_gpus(&mut dual, None);
        assert_eq!(dual.len(), 2);
        assert_eq!(dual[0].index, 0);
        assert_eq!(dual[1].index, 1);
        assert_eq!(dual[1].name, "Secondary GPU");

        // Single GPU with no values is never removed
        let mut single = vec![GpuSnapshot::default()];
        prune_inactive_gpus(&mut single, None);
        assert_eq!(single.len(), 1);
    }
}
