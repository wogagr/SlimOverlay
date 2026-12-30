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
        let mut buf = vec![0u8; size as usize];
        if GetIpAddrTable(buf.as_mut_ptr() as *mut c_void, &mut size, 0) != 0 {
            return None;
        }
        let count = *(buf.as_ptr() as *const DWORD) as usize;
        let rows_ptr = buf.as_ptr().add(4) as *const MIB_IPADDRROW;
        let max_rows = (buf.len().saturating_sub(4)) / size_of::<MIB_IPADDRROW>();
        let mut fallback: Option<String> = None;

        for i in 0..count.min(max_rows) {
            let row = *rows_ptr.add(i);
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
        let mut buf = vec![0u8; size as usize];
        if GetTcpTable(buf.as_mut_ptr() as *mut c_void, &mut size, 0) != 0 {
            return (0, 0);
        }
        let count = *(buf.as_ptr() as *const DWORD) as usize;
        let rows_ptr = buf.as_ptr().add(4) as *const MIB_TCPROW;
        let max_rows = (buf.len().saturating_sub(4)) / size_of::<MIB_TCPROW>();
        let mut est = 0u32;
        let actual = count.min(max_rows);
        for i in 0..actual {
            let row = *rows_ptr.add(i);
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
        let candidates = [
            "nvml.dll",
            "C:\\Program Files\\NVIDIA Corporation\\NVSMI\\nvml.dll",
        ];

        let mut module = null_mut();
        for path in candidates {
            let wide = to_wide(path);
            let h = LoadLibraryW(wide.as_ptr());
            if !h.is_null() {
                module = h;
                break;
            }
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

        let mut buf = vec![0u8; buf_size as usize];
        let items_ptr = buf.as_mut_ptr() as *mut PDH_FMT_COUNTERVALUE_ITEM_W;
        let status = PdhGetFormattedCounterArrayW(
            counter,
            PDH_FMT_DOUBLE,
            &mut buf_size,
            &mut item_count,
            items_ptr,
        );
        if status != 0 {
            return Vec::new();
        }

        let items = std::slice::from_raw_parts(items_ptr, item_count as usize);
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
            let gpu_pct = if !self.gpu_util.is_null() {
                let items = Self::read_counter_array(self.gpu_util);
                if items.is_empty() {
                    None
                } else {
                    let mut sum_3d = 0.0f64;
                    let mut sum_any = 0.0f64;
                    for (name, val) in items {
                        if val > 0.0 {
                            if name.contains("engtype_3D") {
                                sum_3d += val;
                            }
                            if val > sum_any {
                                sum_any = val;
                            }
                        }
                    }
                    let pct = if sum_3d > 0.0 { sum_3d } else { sum_any };
                    Some((pct as f32).clamp(0.0, 100.0))
                }
            } else {
                None
            };

            let vram_gb = if !self.gpu_vram.is_null() {
                let items = Self::read_counter_array(self.gpu_vram);
                let max_bytes = items.into_iter().map(|(_, v)| v).fold(0.0f64, f64::max);
                if max_bytes > 0.0 {
                    Some((max_bytes / (1024.0 * 1024.0 * 1024.0)) as f32)
                } else {
                    None
                }
            } else {
                None
            };

            (gpu_pct, vram_gb)
        }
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

        let header = std::ptr::read_unaligned(base as *const HwinfoHeader);
        let sig = header.signature;
        let offset_reading = header.offset_reading as usize;
        let size_reading = header.size_reading as usize;
        let num_readings = header.num_readings as usize;

        let mut result: Option<(u8, f32)> = None;

        // "HWiS" in little endian = 0x53695748
        if sig == 0x5369_5748 && size_reading >= size_of::<HwinfoReading>() && num_readings < 8192 {
            let base_bytes = base as *const u8;
            for i in 0..num_readings {
                let ptr = base_bytes.add(offset_reading + i * size_reading) as *const HwinfoReading;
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
                    Some((best_p, _)) if priority < best_p => result = Some((priority, val as f32)),
                    _ => {}
                }
            }
        }

        UnmapViewOfFile(base);
        CloseHandle(handle);
        result.map(|(_, v)| v)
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

        let hdr = std::ptr::read_unaligned(base as *const MahmHeader);
        let mut temp: Option<f32> = None;

        if hdr.signature == 0x4D41_484D
            && hdr.entry_size as usize >= size_of::<MahmEntry>()
            && hdr.num_entries < 512
        {
            let base_bytes = base as *const u8;
            for i in 0..hdr.num_entries as usize {
                let ptr = base_bytes.add(hdr.header_size as usize + i * hdr.entry_size as usize)
                    as *const MahmEntry;
                let entry = std::ptr::read_unaligned(ptr);
                let name = cstr_from_bytes(&entry.src_name).to_ascii_lowercase();
                if name == "cpu temperature" && (5.0..130.0).contains(&entry.data) {
                    temp = Some(entry.data);
                    break;
                }
            }
        }

        UnmapViewOfFile(base);
        CloseHandle(handle);
        temp
    }
}

// ============================================================================
// Direct Network (iphlpapi GetIfTable) & Disk I/O (ntdll) Trackers
// ============================================================================

struct NetTracker {
    prev: HashMap<u32, (u32, u32)>,
    cur: HashMap<u32, (u32, u32)>,
    buf: Vec<u8>,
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
            let mut size: ULONG = self.buf.len() as ULONG;
            let mut status = if size >= 4 {
                GetIfTable(self.buf.as_mut_ptr() as *mut c_void, &mut size, 0)
            } else {
                ERROR_INSUFFICIENT_BUFFER
            };
            if status == ERROR_INSUFFICIENT_BUFFER {
                if size < 4 {
                    return;
                }
                self.buf.resize(size as usize + 1024, 0);
                let mut buf_size = self.buf.len() as ULONG;
                status = GetIfTable(self.buf.as_mut_ptr() as *mut c_void, &mut buf_size, 0);
            }
            if status != 0 || self.buf.len() < 4 {
                return;
            }
            let num_entries = *(self.buf.as_ptr() as *const DWORD) as usize;
            let rows_ptr = self.buf.as_ptr().add(4) as *const MIB_IFROW;
            let max_rows = (self.buf.len().saturating_sub(4)) / size_of::<MIB_IFROW>();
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

        // 5. GPU & VRAM (NVML multi-GPU -> PDH fallback)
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
        } else if let Some(pdh) = self.pdh.as_ref() {
            let (gpu_pct, vram_used) = pdh.read_gpu_fallback();
            snap.gpu_usage_pct = gpu_pct;
            snap.vram_used_gb = vram_used;
            snap.gpus.push(GpuSnapshot {
                index: 0,
                name: "GPU 0".to_string(),
                usage_pct: gpu_pct,
                vram_used_gb: vram_used,
                vram_total_gb: None,
                temp_c: None,
                power_w: None,
            });
            snap.gpu_source = "PDH";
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
}
