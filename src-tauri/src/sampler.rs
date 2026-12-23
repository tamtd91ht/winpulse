//! Low-overhead system and process sampling.
//!
//! One `NtQuerySystemInformation(SystemProcessInformation)` call returns CPU times,
//! memory, I/O and thread counts for every process without opening a single handle.
//! Per-process handles are opened once, the first time a process is seen.

use serde::Serialize;
use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::Arc;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use windows_sys::Win32::System::ProcessStatus::{K32GetPerformanceInfo, PERFORMANCE_INFORMATION};
use windows_sys::Win32::System::SystemInformation::{GetSystemInfo, GetTickCount64, SYSTEM_INFO};

use crate::gpu::Gpu;
use crate::procinfo::{self, NtQuerySystemInformation, UnicodeString};
use crate::risk;

#[repr(C)]
struct Spi {
    next_entry_offset: u32,
    number_of_threads: u32,
    working_set_private_size: i64,
    hard_fault_count: u32,
    number_of_threads_high_watermark: u32,
    cycle_time: u64,
    create_time: i64,
    user_time: i64,
    kernel_time: i64,
    image_name: UnicodeString,
    base_priority: i32,
    unique_process_id: usize,
    inherited_from_unique_process_id: usize,
    handle_count: u32,
    session_id: u32,
    unique_process_key: usize,
    peak_virtual_size: usize,
    virtual_size: usize,
    page_fault_count: u32,
    peak_working_set_size: usize,
    working_set_size: usize,
    quota_peak_paged_pool_usage: usize,
    quota_paged_pool_usage: usize,
    quota_peak_non_paged_pool_usage: usize,
    quota_non_paged_pool_usage: usize,
    pagefile_usage: usize,
    peak_pagefile_usage: usize,
    private_page_count: usize,
    read_operation_count: i64,
    write_operation_count: i64,
    other_operation_count: i64,
    read_transfer_count: i64,
    write_transfer_count: i64,
    other_transfer_count: i64,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct CpuPerf {
    idle: i64,
    kernel: i64,
    user: i64,
    dpc: i64,
    interrupt: i64,
    interrupt_count: u32,
}

#[derive(Serialize, Clone)]
pub struct Proc {
    pub pid: u32,
    pub ppid: u32,
    pub name: Arc<str>,
    #[serde(skip)]
    pub lname: Arc<str>,
    pub desc: Option<Arc<str>>,
    #[serde(skip)]
    pub path: Option<Arc<str>>,
    /// % of total CPU capacity since the previous sample.
    pub cpu: f32,
    /// Smoothed CPU % (~30 s time constant).
    pub cpu_avg: f32,
    /// Private working set in bytes (what Task Manager shows).
    pub mem: u64,
    pub ws: u64,
    pub commit: u64,
    pub gpu: f32,
    pub gpu_mem: u64,
    /// What it is doing on the GPU: (engine type, %), busiest first.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub gpu_engs: Vec<(Arc<str>, f32)>,
    /// Disk I/O in bytes per second.
    pub disk: u64,
    pub threads: u32,
    pub handles: u32,
    pub session: u32,
    /// Start time, unix milliseconds.
    pub start: i64,
    pub risk: u8,
    pub cat: &'static str,
    pub flags: u16,
    pub window: bool,
    pub fg: bool,
    pub throttled: bool,
    pub suspended: bool,
}

#[derive(Serialize, Clone, Default)]
pub struct SysStat {
    pub t: i64,
    pub cpu: f32,
    pub cores: Vec<f32>,
    pub mem_total: u64,
    pub mem_used: u64,
    pub commit_used: u64,
    pub commit_limit: u64,
    pub cached: u64,
    pub gpu: f32,
    pub gpu_mem: u64,
    pub gpu_ok: bool,
    /// The busiest kind of GPU work ("3d", "cuda", "videodecode"...).
    pub gpu_eng: Option<Arc<str>>,
    /// Degrees Celsius; `None` where the machine offers no reading (see `temp.rs`).
    pub temp_cpu: Option<f32>,
    pub temp_gpu: Option<f32>,
    /// The hottest internal drive.
    pub temp_disk: Option<f32>,
    pub disk: u64,
    pub procs: u32,
    pub threads: u32,
    pub handles: u32,
    pub uptime_s: u64,
}

#[derive(Serialize, Clone, Default)]
pub struct Snapshot {
    pub sys: SysStat,
    pub procs: Vec<Proc>,
    /// False when process enumeration was skipped (nothing is watching).
    pub full: bool,
}

struct State {
    create_time: i64,
    name: Arc<str>,
    lname: Arc<str>,
    cpu_time: i64,
    io: u64,
    cpu_avg: f32,
    path: Option<Arc<str>>,
    desc: Option<Arc<str>>,
    desc_done: bool,
    risk: u8,
    cat: &'static str,
    flags: u16,
    tick: u64,
}

pub struct Sampler {
    buf: Vec<u64>,
    states: HashMap<u32, State>,
    last_procs: Option<Instant>,
    tick: u64,
    ncpu: u32,
    cpu_prev: Vec<CpuPerf>,
    desc_cache: HashMap<Arc<str>, Option<Arc<str>>>,
    self_pid: u32,
}

pub fn now_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

impl Sampler {
    pub fn new() -> Self {
        let ncpu = unsafe {
            let mut si: SYSTEM_INFO = std::mem::zeroed();
            GetSystemInfo(&mut si);
            si.dwNumberOfProcessors.max(1)
        };
        Sampler {
            buf: vec![0u64; 64 * 1024],
            states: HashMap::new(),
            last_procs: None,
            tick: 0,
            ncpu,
            cpu_prev: Vec::new(),
            desc_cache: HashMap::new(),
            self_pid: std::process::id(),
        }
    }

    fn cpu(&mut self, sys: &mut SysStat) {
        let n = self.ncpu as usize;
        let mut cur = vec![CpuPerf::default(); n];
        let mut ret = 0u32;
        // 8 = SystemProcessorPerformanceInformation
        let st = unsafe {
            NtQuerySystemInformation(
                8,
                cur.as_mut_ptr() as *mut c_void,
                (n * std::mem::size_of::<CpuPerf>()) as u32,
                &mut ret,
            )
        };
        if st < 0 {
            return;
        }
        let got = (ret as usize / std::mem::size_of::<CpuPerf>()).min(n);
        cur.truncate(got);
        if self.cpu_prev.len() == cur.len() {
            let (mut idle_sum, mut total_sum) = (0i64, 0i64);
            sys.cores = cur
                .iter()
                .zip(&self.cpu_prev)
                .map(|(c, p)| {
                    let idle = c.idle - p.idle;
                    // Kernel time includes idle time.
                    let total = (c.kernel - p.kernel) + (c.user - p.user);
                    idle_sum += idle;
                    total_sum += total;
                    if total > 0 {
                        ((1.0 - idle as f64 / total as f64) * 100.0).clamp(0.0, 100.0) as f32
                    } else {
                        0.0
                    }
                })
                .collect();
            if total_sum > 0 {
                sys.cpu = ((1.0 - idle_sum as f64 / total_sum as f64) * 100.0).clamp(0.0, 100.0) as f32;
            }
        } else {
            sys.cores = vec![0.0; cur.len()];
        }
        self.cpu_prev = cur;
    }

    fn memory(sys: &mut SysStat) {
        unsafe {
            let mut pi: PERFORMANCE_INFORMATION = std::mem::zeroed();
            let size = std::mem::size_of::<PERFORMANCE_INFORMATION>() as u32;
            pi.cb = size;
            if K32GetPerformanceInfo(&mut pi, size) != 0 {
                let page = pi.PageSize as u64;
                sys.mem_total = pi.PhysicalTotal as u64 * page;
                sys.mem_used = (pi.PhysicalTotal as u64).saturating_sub(pi.PhysicalAvailable as u64) * page;
                sys.commit_used = pi.CommitTotal as u64 * page;
                sys.commit_limit = pi.CommitLimit as u64 * page;
                sys.cached = pi.SystemCache as u64 * page;
                sys.procs = pi.ProcessCount;
                sys.threads = pi.ThreadCount;
                sys.handles = pi.HandleCount;
            }
            sys.uptime_s = GetTickCount64() / 1000;
        }
    }

    /// Takes a sample. `want_procs` enumerates processes, `want_meta` additionally resolves
    /// friendly names (only needed when a window is showing them).
    pub fn sample(
        &mut self,
        want_procs: bool,
        want_meta: bool,
        gpu: Option<&mut Gpu>,
        throttled: &HashMap<u32, i64>,
        suspended: &HashMap<u32, i64>,
    ) -> Snapshot {
        let mut sys = SysStat { t: now_ms(), ..Default::default() };
        self.cpu(&mut sys);
        Self::memory(&mut sys);

        let gpu_sample = gpu.and_then(|g| g.collect());
        if let Some(g) = &gpu_sample {
            sys.gpu = g.total_util;
            sys.gpu_mem = g.total_mem;
            sys.gpu_ok = true;
            sys.gpu_eng = g.top_eng.clone();
        }

        if !want_procs {
            return Snapshot { sys, procs: Vec::new(), full: false };
        }

        // --- process list -------------------------------------------------
        let mut ret = 0u32;
        loop {
            let st = unsafe {
                // 5 = SystemProcessInformation
                NtQuerySystemInformation(5, self.buf.as_mut_ptr() as *mut c_void, (self.buf.len() * 8) as u32, &mut ret)
            };
            if st as u32 == 0xC000_0004 {
                // STATUS_INFO_LENGTH_MISMATCH: grow with headroom and retry.
                let want = (ret as usize / 8 + 8 * 1024).max(self.buf.len() * 2);
                self.buf.resize(want, 0);
                continue;
            }
            if st < 0 {
                return Snapshot { sys, procs: Vec::new(), full: false };
            }
            break;
        }

        let now = Instant::now();
        let dt = self.last_procs.map(|l| now.duration_since(l).as_secs_f64()).unwrap_or(0.0);
        self.last_procs = Some(now);
        self.tick += 1;
        let tick = self.tick;
        let (windows, fg_pid) = procinfo::window_pids();
        let alpha = if dt > 0.0 { (1.0 - (-dt / 30.0).exp()) as f32 } else { 0.0 };
        let cpu_div = dt * 1e7 * self.ncpu as f64;
        let mut meta_budget = 40;

        let mut procs: Vec<Proc> = Vec::with_capacity(self.states.len() + 16);
        let base = self.buf.as_ptr() as *const u8;
        let mut offset = 0usize;
        loop {
            let e = unsafe { &*(base.add(offset) as *const Spi) };
            let pid = e.unique_process_id as u32;
            if pid != 0 {
                let cpu_time = e.user_time + e.kernel_time;
                let io = (e.read_transfer_count + e.write_transfer_count) as u64;
                let fresh = match self.states.get(&pid) {
                    Some(s) => s.create_time != e.create_time,
                    None => true,
                };
                if fresh {
                    let name: String = if e.image_name.buffer.is_null() || e.image_name.length == 0 {
                        format!("pid {}", pid)
                    } else {
                        let s = unsafe {
                            std::slice::from_raw_parts(e.image_name.buffer, e.image_name.length as usize / 2)
                        };
                        String::from_utf16_lossy(s)
                    };
                    let lname = name.to_lowercase();
                    let info = procinfo::basic_info(pid);
                    let (risk, cat, flags) = risk::classify(
                        &lname,
                        info.path.as_deref(),
                        info.critical,
                        e.session_id,
                        !info.opened,
                        pid == self.self_pid,
                    );
                    self.states.insert(
                        pid,
                        State {
                            create_time: e.create_time,
                            name: name.into(),
                            lname: lname.into(),
                            cpu_time,
                            io,
                            cpu_avg: 0.0,
                            path: info.path.map(Into::into),
                            desc: None,
                            desc_done: false,
                            risk,
                            cat,
                            flags,
                            tick,
                        },
                    );
                }
                let s = self.states.get_mut(&pid).unwrap();
                s.tick = tick;
                let (mut cpu, mut disk) = (0f32, 0u64);
                if !fresh && dt > 0.0 {
                    cpu = (((cpu_time - s.cpu_time).max(0) as f64 / cpu_div) * 100.0).clamp(0.0, 100.0) as f32;
                    disk = (io.saturating_sub(s.io) as f64 / dt) as u64;
                    s.cpu_avg += (cpu - s.cpu_avg) * alpha;
                }
                s.cpu_time = cpu_time;
                s.io = io;

                if want_meta && !s.desc_done {
                    match &s.path {
                        Some(path) => {
                            if let Some(d) = self.desc_cache.get(path) {
                                s.desc = d.clone();
                                s.desc_done = true;
                            } else if meta_budget > 0 {
                                // File reads are spread over a few ticks to keep each sample short.
                                meta_budget -= 1;
                                let d: Option<Arc<str>> = procinfo::file_meta(path).desc.map(Into::into);
                                self.desc_cache.insert(path.clone(), d.clone());
                                s.desc = d;
                                s.desc_done = true;
                            }
                        }
                        None => s.desc_done = true,
                    }
                }

                let window = windows.contains(&pid);
                let mut risk_now = s.risk;
                if window && risk_now < risk::MEDIUM && s.flags & risk::F_KNOWN == 0 {
                    // An open window may hold unsaved work.
                    risk_now = risk::MEDIUM;
                }
                let g = gpu_sample.as_ref().and_then(|g| g.per_pid.get(&pid)).copied().unwrap_or((0.0, 0));
                let start = (e.create_time - 116_444_736_000_000_000) / 10_000;
                let mem = if &*s.lname == "memory compression" {
                    e.working_set_size as u64
                } else {
                    e.working_set_private_size as u64
                };
                procs.push(Proc {
                    pid,
                    ppid: e.inherited_from_unique_process_id as u32,
                    name: s.name.clone(),
                    lname: s.lname.clone(),
                    desc: s.desc.clone(),
                    path: s.path.clone(),
                    cpu,
                    cpu_avg: s.cpu_avg,
                    mem,
                    ws: e.working_set_size as u64,
                    commit: e.private_page_count as u64,
                    gpu: g.0,
                    gpu_mem: g.1,
                    gpu_engs: gpu_sample.as_ref().and_then(|g| g.engs.get(&pid)).cloned().unwrap_or_default(),
                    disk,
                    threads: e.number_of_threads,
                    handles: e.handle_count,
                    session: e.session_id,
                    start,
                    risk: risk_now,
                    cat: s.cat,
                    flags: s.flags,
                    window,
                    fg: pid == fg_pid,
                    throttled: throttled.get(&pid) == Some(&start),
                    suspended: suspended.get(&pid) == Some(&start),
                });
            }
            if e.next_entry_offset == 0 {
                break;
            }
            offset += e.next_entry_offset as usize;
        }
        self.states.retain(|_, s| s.tick == tick);
        if self.desc_cache.len() > 2000 {
            self.desc_cache.clear();
        }

        // Our own WebView2 children belong to this app: never offer them as targets.
        let parents: HashMap<u32, u32> = procs.iter().map(|p| (p.pid, p.ppid)).collect();
        for p in procs.iter_mut() {
            if &*p.lname != "msedgewebview2.exe" {
                continue;
            }
            let mut cur = p.ppid;
            for _ in 0..6 {
                if cur == self.self_pid {
                    p.flags |= risk::F_SELF;
                    p.risk = risk::CRITICAL;
                    p.cat = "self";
                    break;
                }
                match parents.get(&cur) {
                    Some(&pp) if pp != cur => cur = pp,
                    _ => break,
                }
            }
        }

        sys.disk = procs.iter().map(|p| p.disk).sum();
        Snapshot { sys, procs, full: true }
    }
}
