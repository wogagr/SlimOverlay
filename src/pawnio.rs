use std::arch::x86_64::__cpuid;
use std::ffi::c_void;
use std::ptr::null_mut;
use std::time::Instant;

use crate::win32::*;

const AMD_FAMILY_17_BIN: &[u8] = include_bytes!("../assets/pawnio/AMDFamily17.bin");
const INTEL_MSR_BIN: &[u8] = include_bytes!("../assets/pawnio/IntelMSR.bin");

// AMD Zen (Family 17h / 19h / 1Ah) Tctl/Tdie SMN register & RAPL MSRs
const AMD_THM_TCON_CUR_TMP: u64 = 0x0005_9800;
const MSR_AMD_RAPL_POWER_UNIT: u64 = 0xC001_0299;
const MSR_AMD_PKG_ENERGY_STATUS: u64 = 0xC001_029B;

// Intel Thermal & RAPL MSRs
const MSR_IA32_THERM_STATUS: u64 = 0x19C;
const MSR_TEMPERATURE_TARGET: u64 = 0x1A2;
const MSR_IA32_PACKAGE_THERM_STATUS: u64 = 0x1B1;
const MSR_INTEL_RAPL_POWER_UNIT: u64 = 0x606;
const MSR_INTEL_PKG_ENERGY_STATUS: u64 = 0x611;

const E_ACCESSDENIED: i32 = 0x8007_0005u32 as i32;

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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CpuVendor {
    Amd,
    Intel,
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PawnIoInitError {
    NotInstalled,
    NeedsAdmin,
    UnsupportedOrFailed,
}

pub struct PawnIoCpuTemp {
    module: HMODULE,
    handle: HANDLE,
    vendor: CpuVendor,
    intel_tj_max: f32,
    rapl_energy_unit: Option<f64>,
    prev_energy_raw: Option<u32>,
    prev_energy_time: Option<Instant>,
    execute: FnPawnIoExecute,
    close: FnPawnIoClose,
}

fn detect_cpu_vendor() -> CpuVendor {
    let res = __cpuid(0);
    let mut vendor = [0u8; 12];
    vendor[0..4].copy_from_slice(&res.ebx.to_le_bytes());
    vendor[4..8].copy_from_slice(&res.edx.to_le_bytes());
    vendor[8..12].copy_from_slice(&res.ecx.to_le_bytes());
    match &vendor {
        b"AuthenticAMD" => CpuVendor::Amd,
        b"GenuineIntel" => CpuVendor::Intel,
        _ => CpuVendor::Other,
    }
}

pub(crate) unsafe fn load_pawnio_dll() -> HMODULE {
    let h = load_system_dll("PawnIOLib.dll");
    if !h.is_null() {
        return h;
    }

    let mut tried_default = false;
    if let Some(pf) = std::env::var_os("ProgramFiles") {
        let path = std::path::PathBuf::from(pf)
            .join("PawnIO")
            .join("PawnIOLib.dll");
        if let Some(s) = path.to_str() {
            if s.eq_ignore_ascii_case("C:\\Program Files\\PawnIO\\PawnIOLib.dll") {
                tried_default = true;
            }
            let h = load_dll_from_path(s);
            if !h.is_null() {
                return h;
            }
        }
    }

    if !tried_default {
        let h = load_dll_from_path("C:\\Program Files\\PawnIO\\PawnIOLib.dll");
        if !h.is_null() {
            return h;
        }
    }

    null_mut()
}

impl PawnIoCpuTemp {
    pub fn try_init() -> Result<Self, PawnIoInitError> {
        let vendor = detect_cpu_vendor();
        if vendor == CpuVendor::Other {
            return Err(PawnIoInitError::UnsupportedOrFailed);
        }

        unsafe {
            let module = load_pawnio_dll();
            if module.is_null() {
                return Err(PawnIoInitError::NotInstalled);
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
                    return Err(PawnIoInitError::UnsupportedOrFailed);
                }
            };

            let mut handle: HANDLE = null_mut();
            let hr = open(&mut handle);
            if hr < 0 || handle.is_null() {
                FreeLibrary(module);
                if hr == E_ACCESSDENIED {
                    return Err(PawnIoInitError::NeedsAdmin);
                }
                return Err(PawnIoInitError::UnsupportedOrFailed);
            }

            let blob = match vendor {
                CpuVendor::Amd => AMD_FAMILY_17_BIN,
                CpuVendor::Intel => INTEL_MSR_BIN,
                CpuVendor::Other => unreachable!(),
            };

            if load(handle, blob.as_ptr(), blob.len()) < 0 {
                close(handle);
                FreeLibrary(module);
                return Err(PawnIoInitError::UnsupportedOrFailed);
            }

            let mut intel_tj_max = 100.0f32;
            if vendor == CpuVendor::Intel {
                let input = [MSR_TEMPERATURE_TARGET];
                let mut out = [0u64; 1];
                let mut ret = 0usize;
                if execute(
                    handle,
                    b"ioctl_read_msr\0".as_ptr(),
                    input.as_ptr(),
                    1,
                    out.as_mut_ptr(),
                    1,
                    &mut ret,
                ) >= 0
                {
                    let tj = ((out[0] >> 16) & 0xFF) as f32;
                    if (60.0..=125.0).contains(&tj) {
                        intel_tj_max = tj;
                    }
                }
            }

            // Read RAPL energy unit (bits 12:8 = Energy Status Units, 1 / 2^ESU Joules per tick)
            let unit_msr = match vendor {
                CpuVendor::Amd => Some(MSR_AMD_RAPL_POWER_UNIT),
                CpuVendor::Intel => Some(MSR_INTEL_RAPL_POWER_UNIT),
                CpuVendor::Other => None,
            };
            let mut rapl_energy_unit = None;
            if let Some(msr) = unit_msr {
                let input = [msr];
                let mut out = [0u64; 1];
                let mut ret = 0usize;
                if execute(
                    handle,
                    b"ioctl_read_msr\0".as_ptr(),
                    input.as_ptr(),
                    1,
                    out.as_mut_ptr(),
                    1,
                    &mut ret,
                ) >= 0
                    && ret > 0
                {
                    let esu = ((out[0] >> 8) & 0x1F) as i32;
                    if (1..=31).contains(&esu) {
                        rapl_energy_unit = Some(0.5f64.powi(esu));
                    }
                }
            }

            let mut inst = Self {
                module,
                handle,
                vendor,
                intel_tj_max,
                rapl_energy_unit,
                prev_energy_raw: None,
                prev_energy_time: None,
                execute,
                close,
            };
            // Prime initial RAPL energy counter so the first visible sample already has Watts
            let _ = inst.read_power_w();
            Ok(inst)
        }
    }

    pub fn read_power_w(&mut self) -> Option<f32> {
        let unit = self.rapl_energy_unit?;
        let msr = match self.vendor {
            CpuVendor::Amd => MSR_AMD_PKG_ENERGY_STATUS,
            CpuVendor::Intel => MSR_INTEL_PKG_ENERGY_STATUS,
            CpuVendor::Other => return None,
        };
        unsafe {
            let input = [msr];
            let mut out = [0u64; 1];
            let mut ret = 0usize;
            let hr = (self.execute)(
                self.handle,
                b"ioctl_read_msr\0".as_ptr(),
                input.as_ptr(),
                1,
                out.as_mut_ptr(),
                1,
                &mut ret,
            );
            if hr < 0 || ret == 0 {
                return None;
            }
            let raw = out[0] as u32;
            let now = Instant::now();
            let watts = match (self.prev_energy_raw, self.prev_energy_time) {
                (Some(prev), Some(t_prev)) => {
                    let dt = now.duration_since(t_prev).as_secs_f64();
                    if dt > 0.05 && dt < 30.0 {
                        let delta = raw.wrapping_sub(prev) as f64;
                        let w = (delta * unit / dt) as f32;
                        if (0.0..=600.0).contains(&w) {
                            Some(w)
                        } else {
                            None
                        }
                    } else {
                        None
                    }
                }
                _ => None,
            };
            self.prev_energy_raw = Some(raw);
            self.prev_energy_time = Some(now);
            watts
        }
    }

    pub fn read_temp_c(&self) -> Option<f32> {
        unsafe {
            match self.vendor {
                CpuVendor::Amd => {
                    let input = [AMD_THM_TCON_CUR_TMP];
                    let mut out = [0u64; 1];
                    let mut ret = 0usize;
                    let hr = (self.execute)(
                        self.handle,
                        b"ioctl_read_smn\0".as_ptr(),
                        input.as_ptr(),
                        1,
                        out.as_mut_ptr(),
                        1,
                        &mut ret,
                    );
                    if hr < 0 || ret == 0 {
                        return None;
                    }
                    let raw = out[0] as u32;
                    let mut temp = ((raw >> 21) & 0x7FF) as f32 * 0.125;
                    if (raw & 0x0008_0000) != 0 {
                        temp -= 49.0;
                    }
                    if (5.0..130.0).contains(&temp) {
                        Some(temp)
                    } else {
                        None
                    }
                }
                CpuVendor::Intel => {
                    for msr in [MSR_IA32_PACKAGE_THERM_STATUS, MSR_IA32_THERM_STATUS] {
                        let input = [msr];
                        let mut out = [0u64; 1];
                        let mut ret = 0usize;
                        let hr = (self.execute)(
                            self.handle,
                            b"ioctl_read_msr\0".as_ptr(),
                            input.as_ptr(),
                            1,
                            out.as_mut_ptr(),
                            1,
                            &mut ret,
                        );
                        if hr >= 0 && ret > 0 {
                            let val = out[0];
                            // Bit 31 = Reading Valid
                            if (val & (1u64 << 31)) != 0 {
                                let delta = ((val >> 16) & 0x7F) as f32;
                                let temp = self.intel_tj_max - delta;
                                if (5.0..130.0).contains(&temp) {
                                    return Some(temp);
                                }
                            }
                        }
                    }
                    None
                }
                CpuVendor::Other => None,
            }
        }
    }
}

impl Drop for PawnIoCpuTemp {
    fn drop(&mut self) {
        unsafe {
            (self.close)(self.handle);
            FreeLibrary(self.module);
        }
    }
}
