//! Per-process GPU usage through the Windows "GPU Engine" / "GPU Process Memory"
//! performance counters (vendor independent: NVIDIA, AMD and Intel).

use std::collections::HashMap;
use std::ptr::null_mut;
use std::sync::Arc;

use windows_sys::Win32::System::Performance::*;

const PDH_MORE_DATA_U: u32 = 0x800007D2;
const FMT_DOUBLE: u32 = 0x0000_0200;

pub struct GpuSample {
    /// pid -> (utilisation %, memory bytes)
    pub per_pid: HashMap<u32, (f32, u64)>,
    /// pid -> what it is doing on the GPU: (engine type, %), busiest first.
    pub engs: HashMap<u32, Vec<(Arc<str>, f32)>>,
    /// The engine type behind `total_util` ("3d", "cuda", "videodecode"...).
    pub top_eng: Option<Arc<str>>,
    pub total_util: f32,
    pub total_mem: u64,
}

pub struct Gpu {
    query: isize,
    util: isize,
    dedicated: isize,
    shared: isize,
    ok: bool,
    buf: Vec<u64>,
    /// Engine type id -> its lower-case name.
    names: HashMap<u64, Arc<str>>,
}

// The PDH handles are only ever used from the monitor thread.
unsafe impl Send for Gpu {}

pub(crate) fn w(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn digits(s: &[u16]) -> u32 {
    let mut v = 0u32;
    for &c in s {
        if (48..=57).contains(&c) {
            v = v.wrapping_mul(10).wrapping_add((c - 48) as u32);
        } else {
            break;
        }
    }
    v
}

/// Instance names look like `pid_1234_luid_0x0_0xD3A5_phys_0_eng_0_engtype_3D`.
fn parse_instance(name: &[u16]) -> Option<(u32, u64, &[u16])> {
    const PID: [u16; 4] = [b'p' as u16, b'i' as u16, b'd' as u16, b'_' as u16];
    if name.len() < 5 || name[..4] != PID {
        return None;
    }
    let pid = digits(&name[4..]);
    // Hash everything after the last "engtype_" as the engine type id.
    const TAG: [u16; 8] = [101, 110, 103, 116, 121, 112, 101, 95]; // "engtype_"
    let mut eng = 0u64;
    let mut ty: &[u16] = &[];
    if let Some(pos) = name.windows(8).rposition(|wd| wd == TAG) {
        ty = &name[pos + 8..];
        for &c in ty {
            eng = eng.wrapping_mul(131).wrapping_add(c as u64 + 1);
        }
    }
    Some((pid, eng, ty))
}

impl Gpu {
    pub fn new() -> Self {
        unsafe {
            let mut g = Gpu {
                query: std::mem::zeroed(),
                util: std::mem::zeroed(),
                dedicated: std::mem::zeroed(),
                shared: std::mem::zeroed(),
                ok: false,
                buf: Vec::new(),
                names: HashMap::new(),
            };
            if PdhOpenQueryW(std::ptr::null(), 0, &mut g.query) as u32 != 0 {
                return g;
            }
            let a = PdhAddEnglishCounterW(
                g.query,
                w("\\GPU Engine(*)\\Utilization Percentage").as_ptr(),
                0,
                &mut g.util,
            ) as u32;
            let b = PdhAddEnglishCounterW(
                g.query,
                w("\\GPU Process Memory(*)\\Dedicated Usage").as_ptr(),
                0,
                &mut g.dedicated,
            ) as u32;
            let c = PdhAddEnglishCounterW(
                g.query,
                w("\\GPU Process Memory(*)\\Shared Usage").as_ptr(),
                0,
                &mut g.shared,
            ) as u32;
            g.ok = a == 0;
            if b != 0 {
                g.dedicated = std::mem::zeroed();
            }
            if c != 0 {
                g.shared = std::mem::zeroed();
            }
            if g.ok {
                // Rate counters need a baseline sample.
                PdhCollectQueryData(g.query);
            }
            g
        }
    }

    pub(crate) unsafe fn read(counter: isize, buf: &mut Vec<u64>, mut f: impl FnMut(&[u16], f64)) {
        if counter as usize == 0 {
            return;
        }
        let mut size: u32 = 0;
        let mut count: u32 = 0;
        let st = PdhGetFormattedCounterArrayW(counter, FMT_DOUBLE as _, &mut size, &mut count, null_mut());
        if st as u32 != PDH_MORE_DATA_U || size == 0 {
            return;
        }
        buf.clear();
        buf.resize(size as usize / 8 + 2, 0);
        let items = buf.as_mut_ptr() as *mut PDH_FMT_COUNTERVALUE_ITEM_W;
        let st = PdhGetFormattedCounterArrayW(counter, FMT_DOUBLE as _, &mut size, &mut count, items);
        if st as u32 != 0 {
            return;
        }
        for i in 0..count as usize {
            let it = &*items.add(i);
            // 0 = PDH_CSTATUS_VALID_DATA, 1 = PDH_CSTATUS_NEW_DATA
            if it.FmtValue.CStatus > 1 || it.szName.is_null() {
                continue;
            }
            let mut len = 0usize;
            while *it.szName.add(len) != 0 && len < 256 {
                len += 1;
            }
            let name = std::slice::from_raw_parts(it.szName, len);
            f(name, it.FmtValue.Anonymous.doubleValue);
        }
    }

    pub fn collect(&mut self) -> Option<GpuSample> {
        if !self.ok {
            return None;
        }
        unsafe {
            if PdhCollectQueryData(self.query) as u32 != 0 {
                return None;
            }
            let mut by_engine: HashMap<(u32, u64), f64> = HashMap::new();
            let mut buf = std::mem::take(&mut self.buf);
            let names = &mut self.names;
            Self::read(self.util, &mut buf, |name, v| {
                if v > 0.0 {
                    if let Some((pid, eng, ty)) = parse_instance(name) {
                        names.entry(eng).or_insert_with(|| String::from_utf16_lossy(ty).to_lowercase().into());
                        *by_engine.entry((pid, eng)).or_insert(0.0) += v;
                    }
                }
            });
            let mut per_pid: HashMap<u32, (f32, u64)> = HashMap::new();
            let mut engine_total: HashMap<u64, f64> = HashMap::new();
            let mut engs: HashMap<u32, Vec<(Arc<str>, f32)>> = HashMap::new();
            for ((pid, eng), v) in by_engine {
                if v >= 0.5 {
                    if let Some(n) = self.names.get(&eng) {
                        engs.entry(pid).or_default().push((n.clone(), v.min(100.0) as f32));
                    }
                }
                *engine_total.entry(eng).or_insert(0.0) += v;
                let e = per_pid.entry(pid).or_insert((0.0, 0));
                // Like Task Manager: a process's GPU % is its busiest engine.
                if v as f32 > e.0 {
                    e.0 = (v as f32).min(100.0);
                }
            }
            let mut total_mem = 0u64;
            for counter in [self.dedicated, self.shared] {
                Self::read(counter, &mut buf, |name, v| {
                    if v > 0.0 {
                        if let Some((pid, _, _)) = parse_instance(name) {
                            per_pid.entry(pid).or_insert((0.0, 0)).1 += v as u64;
                            total_mem += v as u64;
                        }
                    }
                });
            }
            self.buf = buf;
            for list in engs.values_mut() {
                list.sort_by(|a, b| b.1.total_cmp(&a.1));
            }
            let top = engine_total.iter().max_by(|a, b| a.1.total_cmp(b.1));
            let top_eng = top.filter(|(_, v)| **v >= 0.5).and_then(|(eng, _)| self.names.get(eng).cloned());
            let total_util = engine_total.values().cloned().fold(0.0, f64::max).min(100.0) as f32;
            Some(GpuSample { per_pid, engs, top_eng, total_util, total_mem })
        }
    }
}

impl Drop for Gpu {
    fn drop(&mut self) {
        unsafe {
            if self.query as usize != 0 {
                PdhCloseQuery(self.query);
            }
        }
    }
}
