//! Temperatures, from sources that need neither admin rights nor a kernel driver:
//!
//! * GPU   - NVIDIA's `nvml.dll` (ships with the driver), when present.
//! * Disk  - the storage stack's own temperature property (SATA / NVMe), hottest drive.
//! * CPU   - ACPI thermal zones. Many desktop boards report a fixed placeholder there,
//!           so a zone only counts once its reading has been seen to move.
//!
//! Real per-core CPU temperatures need a ring-0 driver to read MSRs; that is left out
//! on purpose. Everything here runs on its own thread, so a slow device can never
//! stall the sampler, and only while a window is showing the numbers.

use std::collections::HashMap;
use std::ffi::c_void;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicI32, AtomicU8, Ordering::Relaxed};
use std::sync::Arc;
use std::thread::Thread;
use std::time::Duration;

use windows_sys::Win32::System::Performance::*;

use crate::gpu::{w, Gpu};

#[link(name = "kernel32")]
extern "system" {
    fn CreateFileW(name: *const u16, access: u32, share: u32, sa: *const c_void, disp: u32, flags: u32, tpl: *mut c_void) -> *mut c_void;
    fn CloseHandle(h: *mut c_void) -> i32;
    fn DeviceIoControl(h: *mut c_void, code: u32, inb: *const c_void, inl: u32, outb: *mut c_void, outl: u32, ret: *mut u32, ov: *mut c_void) -> i32;
    fn GetDevicePowerState(h: *mut c_void, on: *mut i32) -> i32;
    fn GetSystemDirectoryW(buf: *mut u16, len: u32) -> u32;
    fn LoadLibraryW(name: *const u16) -> *mut c_void;
    fn GetProcAddress(lib: *mut c_void, name: *const u8) -> *const c_void;
}

/// Seconds between readings, and how many readings between disk checks (disks change slowly).
const PERIOD_S: u64 = 3;
const DISK_EVERY: u32 = 20;

/// Tenths of a degree Celsius; `NONE` when there is no reading.
const NONE: i32 = i32::MIN;

/// What to read: nothing, the GPU alone (cheap enough to watch from the tray), or everything.
#[derive(Clone, Copy, PartialEq)]
pub enum Mode {
    Off = 0,
    Gpu = 1,
    All = 2,
}

struct Inner {
    mode: AtomicU8,
    cpu: AtomicI32,
    gpu: AtomicI32,
    disk: AtomicI32,
}

pub struct Temps {
    inner: Arc<Inner>,
    thread: Thread,
}

fn put(slot: &AtomicI32, v: Option<f32>) {
    slot.store(v.map(|c| (c * 10.0).round() as i32).unwrap_or(NONE), Relaxed);
}

fn get(slot: &AtomicI32) -> Option<f32> {
    match slot.load(Relaxed) {
        NONE => None,
        v => Some(v as f32 / 10.0),
    }
}

impl Temps {
    pub fn start() -> Self {
        let inner = Arc::new(Inner {
            mode: AtomicU8::new(Mode::Off as u8),
            cpu: AtomicI32::new(NONE),
            gpu: AtomicI32::new(NONE),
            disk: AtomicI32::new(NONE),
        });
        let theirs = inner.clone();
        let thread = std::thread::spawn(move || run(&theirs)).thread().clone();
        Temps { inner, thread }
    }

    /// Readings are only taken while somebody is looking at them or waiting on an alert.
    pub fn set_mode(&self, mode: Mode) {
        if self.inner.mode.swap(mode as u8, Relaxed) != mode as u8 && mode != Mode::Off {
            self.thread.unpark();
        }
    }

    /// (cpu, gpu, hottest disk) in degrees Celsius.
    pub fn read(&self) -> (Option<f32>, Option<f32>, Option<f32>) {
        (get(&self.inner.cpu), get(&self.inner.gpu), get(&self.inner.disk))
    }
}

fn run(inner: &Inner) {
    let nvml = Nvml::load();
    // Zone name -> (first reading, has it moved since).
    let mut seen: HashMap<Vec<u16>, (f64, bool)> = HashMap::new();
    let mut zones: Option<Zones> = None;
    // `tick` counts readings since waking up, `full` those that included CPU and disks.
    let (mut tick, mut full) = (0u32, 0u32);
    loop {
        let mode = inner.mode.load(Relaxed);
        if mode == Mode::Off as u8 {
            if tick != 0 {
                if let Some(n) = &nvml {
                    n.stop();
                }
                zones = None;
                for slot in [&inner.cpu, &inner.gpu, &inner.disk] {
                    slot.store(NONE, Relaxed);
                }
                (tick, full) = (0, 0);
            }
            std::thread::park();
            continue;
        }
        put(&inner.gpu, nvml.as_ref().and_then(|n| n.read()));
        if mode == Mode::All as u8 {
            if full == 0 {
                zones = Zones::open();
            }
            put(&inner.cpu, zones.as_mut().and_then(|z| z.read(&mut seen)));
            if full % DISK_EVERY == 0 {
                put(&inner.disk, disks());
            }
            full = full.wrapping_add(1).max(1);
        } else if full != 0 {
            // Hidden: thermal zones and drives are left alone.
            zones = None;
            inner.cpu.store(NONE, Relaxed);
            inner.disk.store(NONE, Relaxed);
            full = 0;
        }
        tick = tick.wrapping_add(1).max(1);
        std::thread::park_timeout(Duration::from_secs(PERIOD_S));
    }
}

fn plausible(c: f64) -> bool {
    c > 0.0 && c < 125.0
}

// ---------------------------------------------------------------- GPU (NVIDIA)

struct Nvml {
    init: unsafe extern "C" fn() -> i32,
    shutdown: unsafe extern "C" fn() -> i32,
    count: unsafe extern "C" fn(*mut u32) -> i32,
    handle: unsafe extern "C" fn(u32, *mut *mut c_void) -> i32,
    temp: unsafe extern "C" fn(*mut c_void, u32, *mut u32) -> i32,
    up: std::cell::Cell<bool>,
}

impl Nvml {
    /// Loads the driver's own library by full path; `None` on machines without NVIDIA.
    fn load() -> Option<Self> {
        unsafe {
            let mut dir = [0u16; 260];
            let n = GetSystemDirectoryW(dir.as_mut_ptr(), dir.len() as u32) as usize;
            if n == 0 || n >= dir.len() {
                return None;
            }
            let path = format!("{}\\nvml.dll", String::from_utf16_lossy(&dir[..n]));
            let lib = LoadLibraryW(w(&path).as_ptr());
            if lib.is_null() {
                return None;
            }
            let sym = |name: &[u8]| {
                let p = GetProcAddress(lib, name.as_ptr());
                (!p.is_null()).then_some(p)
            };
            Some(Nvml {
                init: std::mem::transmute(sym(b"nvmlInit_v2\0")?),
                shutdown: std::mem::transmute(sym(b"nvmlShutdown\0")?),
                count: std::mem::transmute(sym(b"nvmlDeviceGetCount_v2\0")?),
                handle: std::mem::transmute(sym(b"nvmlDeviceGetHandleByIndex_v2\0")?),
                temp: std::mem::transmute(sym(b"nvmlDeviceGetTemperature\0")?),
                up: std::cell::Cell::new(false),
            })
        }
    }

    fn read(&self) -> Option<f32> {
        unsafe {
            if !self.up.get() {
                if (self.init)() != 0 {
                    return None;
                }
                self.up.set(true);
            }
            let mut n = 0u32;
            if (self.count)(&mut n) != 0 {
                return None;
            }
            let mut best: Option<f32> = None;
            for i in 0..n.min(8) {
                let mut dev = null_mut();
                let mut t = 0u32;
                // Sensor 0 = the GPU die.
                if (self.handle)(i, &mut dev) == 0 && (self.temp)(dev, 0, &mut t) == 0 && plausible(t as f64) {
                    best = Some(best.map_or(t as f32, |b| b.max(t as f32)));
                }
            }
            best
        }
    }

    /// Lets go of the driver while nothing is displayed.
    fn stop(&self) {
        if self.up.replace(false) {
            unsafe {
                (self.shutdown)();
            }
        }
    }
}

// ---------------------------------------------------------------- CPU (ACPI thermal zones)

struct Zones {
    query: isize,
    counter: isize,
    /// Kelvin per counter unit.
    scale: f64,
    buf: Vec<u64>,
}

impl Zones {
    fn open() -> Option<Self> {
        unsafe {
            let mut z = Zones { query: std::mem::zeroed(), counter: std::mem::zeroed(), scale: 0.1, buf: Vec::new() };
            if PdhOpenQueryW(null(), 0, &mut z.query) as u32 != 0 {
                return None;
            }
            // Tenths of a kelvin where available, whole kelvins otherwise.
            let hi = w("\\Thermal Zone Information(*)\\High Precision Temperature");
            if PdhAddEnglishCounterW(z.query, hi.as_ptr(), 0, &mut z.counter) as u32 != 0 {
                let lo = w("\\Thermal Zone Information(*)\\Temperature");
                if PdhAddEnglishCounterW(z.query, lo.as_ptr(), 0, &mut z.counter) as u32 != 0 {
                    return None; // dropping `z` closes the query
                }
                z.scale = 1.0;
            }
            Some(z)
        }
    }

    fn read(&mut self, seen: &mut HashMap<Vec<u16>, (f64, bool)>) -> Option<f32> {
        unsafe {
            if PdhCollectQueryData(self.query) as u32 != 0 {
                return None;
            }
            let scale = self.scale;
            let mut best: Option<f32> = None;
            Gpu::read(self.counter, &mut self.buf, |name, v| {
                let c = v * scale - 273.15;
                if !plausible(c) {
                    return;
                }
                let e = seen.entry(name.to_vec()).or_insert((c, false));
                if (c - e.0).abs() >= 0.05 {
                    e.1 = true;
                }
                if e.1 {
                    best = Some(best.map_or(c as f32, |b| b.max(c as f32)));
                }
            });
            best
        }
    }
}

impl Drop for Zones {
    fn drop(&mut self) {
        unsafe {
            if self.query as usize != 0 {
                PdhCloseQuery(self.query);
            }
        }
    }
}

// ---------------------------------------------------------------- disks

const IOCTL_STORAGE_QUERY_PROPERTY: u32 = 0x002D_1400;

/// One `IOCTL_STORAGE_QUERY_PROPERTY` standard query into a 4-byte aligned buffer.
unsafe fn query(h: *mut c_void, property: u32, out: &mut [u32; 128]) -> bool {
    let q = [property, 0u32, 0u32];
    let mut ret = 0u32;
    out.fill(0);
    DeviceIoControl(
        h,
        IOCTL_STORAGE_QUERY_PROPERTY,
        q.as_ptr() as *const c_void,
        12,
        out.as_mut_ptr() as *mut c_void,
        (out.len() * 4) as u32,
        &mut ret,
        null_mut(),
    ) != 0
}

unsafe fn disk_temp(h: *mut c_void) -> Option<f32> {
    // Never wake a drive that has spun down just to ask how warm it is.
    let mut on = 1i32;
    if GetDevicePowerState(h, &mut on) != 0 && on == 0 {
        return None;
    }
    let mut out = [0u32; 128];
    // 0 = StorageDeviceProperty; BusType sits at byte 28 of STORAGE_DEVICE_DESCRIPTOR.
    if !query(h, 0, &mut out) {
        return None;
    }
    // Internal drives only (ATA, RAID, SAS, SATA, NVMe): leave USB and card readers alone.
    if !matches!(out[7], 3 | 8 | 10 | 11 | 17) {
        return None;
    }
    // 52 = StorageDeviceTemperatureProperty -> STORAGE_TEMPERATURE_DATA_DESCRIPTOR.
    if !query(h, 52, &mut out) {
        return None;
    }
    let bytes = std::slice::from_raw_parts(out.as_ptr() as *const u8, out.len() * 4);
    let count = u16::from_le_bytes([bytes[12], bytes[13]]) as usize;
    let mut best: Option<f32> = None;
    // 24-byte header, then 16-byte STORAGE_TEMPERATURE_INFO entries (temperature at +2).
    for k in 0..count.min(16) {
        let at = 24 + k * 16 + 2;
        let t = i16::from_le_bytes([bytes[at], bytes[at + 1]]);
        if plausible(t as f64) {
            best = Some(best.map_or(t as f32, |b| b.max(t as f32)));
        }
    }
    best
}

/// The hottest internal drive. Handles are opened without any access right and closed
/// straight away, so nothing is held open against a device.
fn disks() -> Option<f32> {
    let mut best: Option<f32> = None;
    for i in 0..16 {
        unsafe {
            let h = CreateFileW(w(&format!("\\\\.\\PhysicalDrive{}", i)).as_ptr(), 0, 3, null(), 3, 0, null_mut());
            if h.is_null() || h as isize == -1 {
                continue;
            }
            if let Some(t) = disk_temp(h) {
                best = Some(best.map_or(t, |b| b.max(t)));
            }
            CloseHandle(h);
        }
    }
    best
}
