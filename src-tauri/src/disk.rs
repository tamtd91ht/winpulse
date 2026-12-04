//! On-demand disk analysis: what a drive holds, and what can be cleaned, moved,
//! shrunk or must be left alone.
//!
//! Nothing here runs unless the user starts a scan. The result lives in memory
//! only while the window is open.

use serde::Serialize;
use std::collections::HashMap;
use std::ffi::c_void;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU64, Ordering::Relaxed, Ordering::SeqCst};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, SystemTime};

use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
use windows_sys::Win32::Storage::FileSystem::{
    FindClose, FindExInfoBasic, FindExSearchNameMatch, FindFirstFileExW, FindNextFileW, GetCompressedFileSizeW,
    GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDrives, GetVolumeInformationW, FIND_FIRST_EX_LARGE_FETCH,
    WIN32_FIND_DATAW,
};
use windows_sys::Win32::System::Threading::{GetCurrentThread, SetThreadPriority};
use windows_sys::Win32::UI::Shell::{
    SHChangeNotify, SHGetKnownFolderPath, FOLDERID_Desktop, FOLDERID_Documents, FOLDERID_Downloads,
    FOLDERID_Music, FOLDERID_Pictures, FOLDERID_Videos,
};

#[link(name = "advapi32")]
extern "system" {
    fn ConvertSidToStringSidW(sid: *const c_void, out: *mut *mut u16) -> i32;
}

/// The signed-in user's SID as text ("S-1-5-21-..."): the name of their folder in every Recycle Bin.
fn own_sid() -> Option<String> {
    use windows_sys::Win32::Foundation::{CloseHandle, LocalFree};
    use windows_sys::Win32::Security::{GetTokenInformation, TokenUser, TOKEN_QUERY, TOKEN_USER};
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
    unsafe {
        let mut tok = std::mem::zeroed();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut tok) == 0 {
            return None;
        }
        // u64 storage keeps the TOKEN_USER header aligned.
        let mut buf = [0u64; 32];
        let mut len = 0u32;
        let ok = GetTokenInformation(tok, TokenUser, buf.as_mut_ptr() as *mut c_void, 256, &mut len);
        CloseHandle(tok);
        if ok == 0 {
            return None;
        }
        let user = &*(buf.as_ptr() as *const TOKEN_USER);
        let mut text: *mut u16 = std::ptr::null_mut();
        if ConvertSidToStringSidW(user.User.Sid as *const c_void, &mut text) == 0 || text.is_null() {
            return None;
        }
        let n = (0..).take_while(|&i| *text.add(i) != 0).count();
        let sid = String::from_utf16_lossy(std::slice::from_raw_parts(text, n));
        LocalFree(text as _);
        sid.starts_with("S-1-").then_some(sid)
    }
}

#[link(name = "ole32")]
extern "system" {
    fn CoTaskMemFree(p: *const c_void);
}

pub const V_USER: u8 = 0;
pub const V_CLEAN: u8 = 1;
pub const V_MOVE: u8 = 2;
pub const V_SHRINK: u8 = 3;
pub const V_KEEP: u8 = 4;

const ATTR_READONLY: u32 = 0x1;
const ATTR_DIR: u32 = 0x10;
const ATTR_REPARSE: u32 = 0x400;
/// Sparse, compressed, offline or cloud placeholder: logical size is not what is on disk.
const ATTR_ODD_SIZE: u32 = 0x200 | 0x400 | 0x800 | 0x1000 | 0x40000 | 0x400000;

/// Files at least this big become nodes of their own.
const BIG_FILE: u64 = 50 << 20;
/// Sub-trees smaller than this keep no children.
const PRUNE: u64 = 1 << 20;
/// Folders smaller than this are folded into their parent.
const KEEP_MIN: u64 = 256 << 10;
const NONE: u16 = u16::MAX;

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

// ------------------------------------------------------------------ rules

pub struct Rule {
    pub id: &'static str,
    /// One entry per path component, each a list of alternatives.
    pat: Vec<Vec<&'static str>>,
    deep: bool,
    known: Option<&'static str>,
    sibling: Option<&'static str>,
    pub verdict: u8,
    pub risk: u8,
    pub method: &'static str,
    pub flags: &'static str,
    vi_title: &'static str,
    en_title: &'static str,
    vi: &'static str,
    en: &'static str,
    cmd: &'static str,
}

impl Rule {
    pub fn has(&self, f: char) -> bool {
        self.flags.contains(f)
    }
}

pub fn rules() -> &'static [Rule] {
    static RULES: OnceLock<Vec<Rule>> = OnceLock::new();
    RULES.get_or_init(|| {
        include_str!("diskkb.txt")
            .lines()
            .filter(|l| !l.trim().is_empty() && !l.starts_with('#'))
            .filter_map(|l| {
                let f: Vec<&str> = l.split('|').collect();
                if f.len() < 11 {
                    return None;
                }
                let (mut pat, sibling) = match f[1].split_once('?') {
                    Some((p, s)) => (p, Some(s)),
                    None => (f[1], None),
                };
                let known = pat.strip_prefix('@');
                let deep = pat.starts_with("**\\");
                if deep {
                    pat = &pat[3..];
                }
                Some(Rule {
                    id: f[0],
                    pat: if known.is_some() { Vec::new() } else { pat.split('\\').map(|c| c.split(',').collect()).collect() },
                    deep,
                    known,
                    sibling,
                    verdict: match f[2] {
                        "clean" => V_CLEAN,
                        "move" => V_MOVE,
                        "shrink" => V_SHRINK,
                        _ => V_KEEP,
                    },
                    risk: f[3].parse().unwrap_or(2),
                    method: f[4],
                    flags: f[5],
                    vi_title: f[6],
                    en_title: f[7],
                    vi: f[8],
                    en: f[9],
                    cmd: f[10],
                })
            })
            .collect()
    })
}

#[derive(Serialize, Clone)]
pub struct RuleInfo {
    id: &'static str,
    verdict: u8,
    risk: u8,
    method: &'static str,
    flags: &'static str,
    vi_title: &'static str,
    en_title: &'static str,
    vi: &'static str,
    en: &'static str,
    cmd: &'static str,
}

fn glob(p: &str, s: &str) -> bool {
    match p.find('*') {
        None => p == s,
        Some(i) => {
            let (a, b) = (&p[..i], &p[i + 1..]);
            s.len() >= a.len() + b.len() && s.starts_with(a) && s.ends_with(b)
        }
    }
}

fn comp_match(alts: &[&str], s: &str) -> bool {
    alts.iter().any(|p| glob(p, s))
}

/// Project rules (node_modules, target) must never fire inside system or app folders.
fn protected(parents: &[String]) -> bool {
    parents.iter().any(|c| {
        c.starts_with('.')
            || matches!(c.as_str(), "windows" | "program files" | "program files (x86)" | "programdata" | "appdata" | "$recycle.bin")
    })
}

fn known_folder(name: &str) -> Option<String> {
    let id = match name {
        "downloads" => &FOLDERID_Downloads,
        "documents" => &FOLDERID_Documents,
        "desktop" => &FOLDERID_Desktop,
        "pictures" => &FOLDERID_Pictures,
        "videos" => &FOLDERID_Videos,
        "music" => &FOLDERID_Music,
        _ => return None,
    };
    unsafe {
        let mut p: *mut u16 = std::ptr::null_mut();
        if SHGetKnownFolderPath(id, 0, std::ptr::null_mut(), &mut p) != 0 || p.is_null() {
            return None;
        }
        let mut len = 0;
        while *p.add(len) != 0 {
            len += 1;
        }
        let s = String::from_utf16_lossy(std::slice::from_raw_parts(p, len));
        CoTaskMemFree(p as *const c_void);
        Some(s)
    }
}

fn system_drive() -> String {
    std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into()).to_uppercase()
}

/// Rule matcher for one drive.
pub struct Ctx {
    /// "C:"
    root: String,
    known: Vec<(usize, Vec<String>)>,
    by_depth: HashMap<usize, Vec<usize>>,
    deep: Vec<usize>,
}

impl Ctx {
    pub fn new(root: &str) -> Ctx {
        let root = root.to_uppercase();
        let system = root == system_drive();
        let mut known = Vec::new();
        for (i, r) in rules().iter().enumerate() {
            let Some(path) = r.known.and_then(known_folder) else { continue };
            if path.len() > 3 && path[..2].eq_ignore_ascii_case(&root) {
                known.push((i, path[3..].to_lowercase().split('\\').map(String::from).collect()));
            }
        }
        Ctx::build(root, system, known)
    }

    fn build(root: String, system: bool, known: Vec<(usize, Vec<String>)>) -> Ctx {
        let mut by_depth: HashMap<usize, Vec<usize>> = HashMap::new();
        let mut deep = Vec::new();
        for (i, r) in rules().iter().enumerate() {
            if r.known.is_some() || !(system || r.has('x')) {
                continue;
            }
            if r.deep {
                deep.push(i);
            } else {
                by_depth.entry(r.pat.len()).or_default().push(i);
            }
        }
        Ctx { root, known, by_depth, deep }
    }

    /// `comps`: lower-cased path components relative to the drive root.
    pub fn find(&self, comps: &[String], is_file: bool) -> Option<usize> {
        let n = comps.len();
        let last = comps.last()?;
        let all = rules();
        if !is_file {
            if let Some((i, _)) = self.known.iter().find(|(_, k)| k[..] == comps[..]) {
                return Some(*i);
            }
        }
        if let Some(v) = self.by_depth.get(&n) {
            for &i in v {
                let r = &all[i];
                if r.has('f') == is_file && r.pat.iter().zip(comps).all(|(p, c)| comp_match(p, c)) {
                    return Some(i);
                }
            }
        }
        for &i in &self.deep {
            let r = &all[i];
            if r.has('f') != is_file || !comp_match(&r.pat[0], last) {
                continue;
            }
            if r.has('p') && protected(&comps[..n - 1]) {
                continue;
            }
            if let Some(sib) = r.sibling {
                let mut p = self.root.clone();
                for c in &comps[..n - 1] {
                    p.push('\\');
                    p.push_str(c);
                }
                p.push('\\');
                p.push_str(sib);
                if !Path::new(&p).exists() {
                    continue;
                }
            }
            return Some(i);
        }
        None
    }
}

// ------------------------------------------------------------------ drives

#[derive(Serialize, Clone)]
pub struct Drive {
    /// "C:"
    pub root: String,
    pub label: String,
    pub fs: String,
    pub total: u64,
    pub free: u64,
    pub system: bool,
}

fn space(root: &str) -> Option<(u64, u64)> {
    let w = wide(&format!("{}\\", root));
    let (mut avail, mut total, mut free) = (0u64, 0u64, 0u64);
    (unsafe { GetDiskFreeSpaceExW(w.as_ptr(), &mut avail, &mut total, &mut free) } != 0).then_some((total, free))
}

/// Fixed local drives only.
pub fn drives() -> Vec<Drive> {
    let mask = unsafe { GetLogicalDrives() };
    let sys = system_drive();
    let mut out = Vec::new();
    for i in 0..26u8 {
        if mask & (1 << i) == 0 {
            continue;
        }
        let root = format!("{}:", (b'A' + i) as char);
        let w = wide(&format!("{}\\", root));
        if unsafe { GetDriveTypeW(w.as_ptr()) } != 3 {
            continue;
        }
        let Some((total, free)) = space(&root) else { continue };
        let (mut label, mut fs) = ([0u16; 64], [0u16; 32]);
        unsafe {
            GetVolumeInformationW(
                w.as_ptr(),
                label.as_mut_ptr(),
                label.len() as u32,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                fs.as_mut_ptr(),
                fs.len() as u32,
            );
        }
        let s = |b: &[u16]| String::from_utf16_lossy(&b[..b.iter().position(|&c| c == 0).unwrap_or(0)]);
        out.push(Drive { system: root == sys, label: s(&label), fs: s(&fs), total, free, root });
    }
    out
}

// ------------------------------------------------------------------ walking

pub struct Progress {
    pub files: AtomicU64,
    pub bytes: AtomicU64,
    pub denied: AtomicU64,
    pub path: Mutex<String>,
    pub cancel: AtomicBool,
    slots: AtomicI32,
}

impl Progress {
    pub fn new() -> Progress {
        let cores = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(2) as i32;
        Progress {
            files: AtomicU64::new(0),
            bytes: AtomicU64::new(0),
            denied: AtomicU64::new(0),
            path: Mutex::new(String::new()),
            cancel: AtomicBool::new(false),
            // Extra walker threads: leave half the machine alone.
            slots: AtomicI32::new((cores / 2).clamp(1, 4) - 1),
        }
    }
}

const R_FILE: u8 = 1;
const R_DENIED: u8 = 2;

#[derive(Default)]
struct Raw {
    name: String,
    size: u64,
    files: u64,
    mtime: u64,
    flags: u8,
    kids: Vec<Raw>,
}

fn on_disk(path: &str, logical: u64) -> u64 {
    let w = wide(&format!(r"\\?\{}", path));
    let mut hi = 0u32;
    let lo = unsafe { GetCompressedFileSizeW(w.as_ptr(), &mut hi) };
    if lo == u32::MAX && std::io::Error::last_os_error().raw_os_error() != Some(0) {
        return logical;
    }
    ((hi as u64) << 32) | lo as u64
}

fn walk_child(parent: &str, name: String, depth: u32, p: &Progress) -> Raw {
    let mut r = walk(&format!("{}\\{}", parent, name), depth, p);
    r.name = name;
    r
}

fn walk(path: &str, depth: u32, p: &Progress) -> Raw {
    let mut out = Raw::default();
    if p.cancel.load(Relaxed) {
        return out;
    }
    if depth <= 2 {
        *p.path.lock().unwrap() = path.to_string();
    }
    let pat = wide(&format!(r"\\?\{}\*", path));
    let mut fd: WIN32_FIND_DATAW = unsafe { std::mem::zeroed() };
    let h = unsafe {
        FindFirstFileExW(
            pat.as_ptr(),
            FindExInfoBasic,
            &mut fd as *mut _ as *mut c_void,
            FindExSearchNameMatch,
            std::ptr::null(),
            FIND_FIRST_EX_LARGE_FETCH,
        )
    };
    if h == INVALID_HANDLE_VALUE {
        out.flags |= R_DENIED;
        p.denied.fetch_add(1, Relaxed);
        return out;
    }
    let mut subdirs: Vec<String> = Vec::new();
    let (mut own, mut files) = (0u64, 0u64);
    loop {
        let attrs = fd.dwFileAttributes;
        let len = fd.cFileName.iter().position(|&c| c == 0).unwrap_or(fd.cFileName.len());
        let name = &fd.cFileName[..len];
        if attrs & ATTR_DIR != 0 {
            // Never follow junctions or symlinks: they point at data counted elsewhere.
            if attrs & ATTR_REPARSE == 0 && name != [46] && name != [46, 46] {
                subdirs.push(String::from_utf16_lossy(name));
            }
        } else {
            let mut size = ((fd.nFileSizeHigh as u64) << 32) | fd.nFileSizeLow as u64;
            if attrs & ATTR_ODD_SIZE != 0 {
                size = on_disk(&format!("{}\\{}", path, String::from_utf16_lossy(name)), size);
            }
            let mtime = ((fd.ftLastWriteTime.dwHighDateTime as u64) << 32) | fd.ftLastWriteTime.dwLowDateTime as u64;
            own += size;
            files += 1;
            out.mtime = out.mtime.max(mtime);
            if size >= BIG_FILE || (depth == 0 && size >= 16 << 20) {
                out.kids.push(Raw { name: String::from_utf16_lossy(name), size, files: 1, mtime, flags: R_FILE, kids: Vec::new() });
            }
        }
        if unsafe { FindNextFileW(h, &mut fd) } == 0 {
            break;
        }
    }
    unsafe { FindClose(h) };
    p.files.fetch_add(files, Relaxed);
    p.bytes.fetch_add(own, Relaxed);

    let dirs: Vec<Raw> = if depth <= 5 && subdirs.len() > 1 {
        std::thread::scope(|s| {
            let mut pending = Vec::new();
            let mut done = Vec::new();
            for name in subdirs {
                if p.slots.fetch_sub(1, SeqCst) > 0 {
                    pending.push(s.spawn(move || {
                        unsafe { SetThreadPriority(GetCurrentThread(), -1) };
                        let r = walk_child(path, name, depth + 1, p);
                        p.slots.fetch_add(1, SeqCst);
                        r
                    }));
                } else {
                    p.slots.fetch_add(1, SeqCst);
                    done.push(walk_child(path, name, depth + 1, p));
                }
            }
            for h in pending {
                if let Ok(r) = h.join() {
                    done.push(r);
                }
            }
            done
        })
    } else {
        subdirs.into_iter().map(|n| walk_child(path, n, depth + 1, p)).collect()
    };

    out.size = own;
    out.files = files;
    for d in &dirs {
        out.size += d.size;
        out.files += d.files;
        out.mtime = out.mtime.max(d.mtime);
    }
    if out.size < PRUNE && depth > 0 {
        out.kids.clear();
    } else {
        out.kids.extend(dirs.into_iter().filter(|d| d.size >= KEEP_MIN || d.flags & R_DENIED != 0));
    }
    out
}

// ------------------------------------------------------------------ tree

const N_FILE: u8 = 1;
const N_DENIED: u8 = 2;
/// A rule matched this very node (as opposed to inheriting from an ancestor).
const N_DIRECT: u8 = 4;

struct Node {
    name: Box<str>,
    parent: u32,
    first: u32,
    count: u32,
    size: u64,
    files: u64,
    mtime: u64,
    flags: u8,
    rule: u16,
    /// Bytes governed by this node's own rule: its size minus nested findings.
    excl: u64,
    roll: [u64; 5],
}

impl Node {
    fn verdict(&self) -> u8 {
        if self.rule == NONE {
            V_USER
        } else {
            rules()[self.rule as usize].verdict
        }
    }
}

#[derive(Serialize, Clone)]
pub struct NodeRow {
    id: u32,
    name: String,
    path: String,
    size: u64,
    excl: u64,
    files: u64,
    /// Unix ms, 0 when unknown.
    mtime: i64,
    file: bool,
    denied: bool,
    kids: u32,
    verdict: u8,
    rule: Option<&'static str>,
    direct: bool,
    roll: [u64; 5],
}

#[derive(Serialize, Clone)]
pub struct Finding {
    rule: &'static str,
    size: u64,
    count: u32,
    /// Largest instances first.
    items: Vec<NodeRow>,
}

#[derive(Serialize, Clone)]
pub struct Summary {
    drive: Drive,
    /// What was scanned: "C:" or a folder such as "C:\Users\me\AppData".
    target: String,
    /// The whole drive was scanned, not a folder inside it.
    whole: bool,
    measured: u64,
    files: u64,
    denied: u64,
    elapsed_ms: u64,
    roll: [u64; 5],
    root: NodeRow,
    findings: Vec<Finding>,
    top_files: Vec<NodeRow>,
    rules: Vec<RuleInfo>,
}

pub struct Scan {
    nodes: Vec<Node>,
    pub summary: Summary,
}

fn unix_ms(filetime: u64) -> i64 {
    if filetime == 0 {
        0
    } else {
        (filetime / 10_000) as i64 - 11_644_473_600_000
    }
}

fn path_of(nodes: &[Node], mut i: usize) -> String {
    let mut parts = Vec::new();
    loop {
        parts.push(&*nodes[i].name);
        if nodes[i].parent == u32::MAX {
            break;
        }
        i = nodes[i].parent as usize;
    }
    parts.reverse();
    if parts.len() == 1 {
        // A bare drive ("C:") is shown as its root folder.
        if parts[0].len() == 2 { format!("{}\\", parts[0]) } else { parts[0].to_string() }
    } else {
        parts.join("\\")
    }
}

fn row(nodes: &[Node], i: usize) -> NodeRow {
    let n = &nodes[i];
    NodeRow {
        id: i as u32,
        name: n.name.to_string(),
        path: path_of(nodes, i),
        size: n.size,
        excl: n.excl,
        files: n.files,
        mtime: unix_ms(n.mtime),
        file: n.flags & N_FILE != 0,
        denied: n.flags & N_DENIED != 0,
        kids: n.count,
        verdict: n.verdict(),
        rule: (n.rule != NONE).then(|| rules()[n.rule as usize].id),
        direct: n.flags & N_DIRECT != 0,
        roll: n.roll,
    }
}

/// `prefix`: lower-cased components of the scanned folder relative to the drive
/// root (empty for a whole drive), so rules keep matching on full paths.
fn build(root_name: &str, root: Raw, ctx: &Ctx, prefix: &[String]) -> Vec<Node> {
    let all = rules();
    // The scanned folder inherits whatever verdict its own location has.
    let (mut root_rule, mut root_flags) = (NONE, 0u8);
    for n in 1..=prefix.len() {
        if root_rule != NONE && all[root_rule as usize].verdict == V_CLEAN {
            root_flags = 0;
            break;
        }
        root_flags = 0;
        if let Some(r) = ctx.find(&prefix[..n], false) {
            root_rule = r as u16;
            root_flags = N_DIRECT;
        }
    }
    let mut nodes = vec![Node {
        name: root_name.into(),
        parent: u32::MAX,
        first: 0,
        count: 0,
        size: root.size,
        files: root.files,
        mtime: root.mtime,
        flags: root_flags,
        rule: root_rule,
        excl: root.size,
        roll: [0; 5],
    }];
    let mut pending = vec![root.kids];
    let mut i = 0;
    while i < nodes.len() {
        let mut kids = std::mem::take(&mut pending[i]);
        if !kids.is_empty() {
            kids.sort_by(|a, b| b.size.cmp(&a.size));
            let mut comps: Vec<String> = Vec::new();
            let mut j = i;
            while nodes[j].parent != u32::MAX {
                comps.push(nodes[j].name.to_lowercase());
                j = nodes[j].parent as usize;
            }
            comps.extend(prefix.iter().rev().cloned());
            comps.reverse();
            let prule = nodes[i].rule;
            // Everything inside something cleanable is part of it: no finer verdicts.
            let stop = prule != NONE && all[prule as usize].verdict == V_CLEAN;
            nodes[i].first = nodes.len() as u32;
            nodes[i].count = kids.len() as u32;
            for k in kids {
                let is_file = k.flags & R_FILE != 0;
                let mut flags = if is_file { N_FILE } else { 0 };
                if k.flags & R_DENIED != 0 {
                    flags |= N_DENIED;
                }
                let mut rule = prule;
                if !stop {
                    comps.push(k.name.to_lowercase());
                    if let Some(r) = ctx.find(&comps, is_file) {
                        rule = r as u16;
                        flags |= N_DIRECT;
                    }
                    comps.pop();
                }
                nodes.push(Node {
                    name: k.name.into(),
                    parent: i as u32,
                    first: 0,
                    count: 0,
                    size: k.size,
                    files: k.files,
                    mtime: k.mtime,
                    flags,
                    rule,
                    excl: k.size,
                    roll: [0; 5],
                });
                pending.push(k.kids);
            }
        }
        i += 1;
    }
    // Roll verdict totals up: children always come after their parent.
    let mut kid_sum = vec![0u64; nodes.len()];
    for n in nodes.iter().skip(1) {
        kid_sum[n.parent as usize] += n.size;
    }
    for i in (0..nodes.len()).rev() {
        let v = nodes[i].verdict() as usize;
        nodes[i].roll[v] += nodes[i].size.saturating_sub(kid_sum[i]);
        if nodes[i].parent != u32::MAX {
            let (roll, p) = (nodes[i].roll, nodes[i].parent as usize);
            for k in 0..5 {
                nodes[p].roll[k] += roll[k];
            }
        }
    }
    // A finding nested in another (cargo registry inside the Cargo home) is counted once.
    for i in 1..nodes.len() {
        if nodes[i].flags & N_DIRECT == 0 {
            continue;
        }
        let mut j = nodes[i].parent as usize;
        while j != 0 && nodes[j].flags & N_DIRECT == 0 {
            j = nodes[j].parent as usize;
        }
        if nodes[j].flags & N_DIRECT != 0 {
            nodes[j].excl = nodes[j].excl.saturating_sub(nodes[i].size);
        }
    }
    nodes
}

fn summarize(nodes: &[Node], drive: Drive, target: &str, p: &Progress, elapsed_ms: u64) -> Summary {
    let all = rules();
    let mut by_rule: HashMap<u16, Vec<usize>> = HashMap::new();
    let mut files: Vec<usize> = Vec::new();
    for (i, n) in nodes.iter().enumerate() {
        if n.flags & N_DIRECT != 0 {
            by_rule.entry(n.rule).or_default().push(i);
        }
        if n.flags & N_FILE != 0 {
            files.push(i);
        }
    }
    let mut findings: Vec<Finding> = by_rule
        .into_iter()
        .map(|(r, mut ids)| {
            ids.sort_by(|a, b| nodes[*b].excl.cmp(&nodes[*a].excl));
            Finding {
                rule: all[r as usize].id,
                size: ids.iter().map(|&i| nodes[i].excl).sum(),
                count: ids.len() as u32,
                items: ids.iter().take(60).map(|&i| row(nodes, i)).collect(),
            }
        })
        .filter(|f| f.size >= 1 << 20)
        .collect();
    findings.sort_by(|a, b| b.size.cmp(&a.size));
    files.sort_by(|a, b| nodes[*b].size.cmp(&nodes[*a].size));
    Summary {
        drive,
        target: target.to_string(),
        whole: target.len() == 2,
        measured: nodes[0].size,
        files: nodes[0].files,
        denied: p.denied.load(Relaxed),
        elapsed_ms,
        roll: nodes[0].roll,
        root: row(nodes, 0),
        findings,
        top_files: files.iter().take(100).map(|&i| row(nodes, i)).collect(),
        rules: all
            .iter()
            .map(|r| RuleInfo {
                id: r.id,
                verdict: r.verdict,
                risk: r.risk,
                method: r.method,
                flags: r.flags,
                vi_title: r.vi_title,
                en_title: r.en_title,
                vi: r.vi,
                en: r.en,
                cmd: r.cmd,
            })
            .collect(),
    }
}

/// Turns user input into a scan target: "C:" for a drive, or an existing folder
/// on a fixed drive, at any depth, without a trailing separator. Links are refused.
/// Puts the calling thread below normal priority, for work nobody is waiting on.
pub fn low_priority() {
    unsafe { SetThreadPriority(GetCurrentThread(), -1) };
}

pub fn normal_priority() {
    unsafe { SetThreadPriority(GetCurrentThread(), 0) };
}

pub fn normalize(input: &str) -> Option<String> {
    let t = input.trim().replace('/', "\\");
    let t = t.trim_end_matches('\\');
    let b = t.as_bytes();
    if b.len() < 2 || !b[0].is_ascii_alphabetic() || b[1] != b':' {
        return None;
    }
    let root = t[..2].to_uppercase();
    if !drives().iter().any(|d| d.root == root) {
        return None;
    }
    if t.len() == 2 {
        return Some(root);
    }
    let path = format!("{}{}", root, &t[2..]);
    split(&path)?;
    let md = std::fs::symlink_metadata(format!(r"\\?\{}", path)).ok()?;
    (md.is_dir() && md.file_attributes() & ATTR_REPARSE == 0).then_some(path)
}

/// Scans a drive ("C:") or any folder inside one. Returns `None` when cancelled
/// or when the target is not valid.
pub fn scan(target: &str, p: &Progress) -> Option<Scan> {
    let started = std::time::Instant::now();
    let target = normalize(target)?;
    let root = target[..2].to_string();
    let prefix: Vec<String> = if target.len() > 2 { split(&target)?.1 } else { Vec::new() };
    unsafe { SetThreadPriority(GetCurrentThread(), -1) };
    let raw = walk(&target, 0, p);
    unsafe { SetThreadPriority(GetCurrentThread(), 0) };
    if p.cancel.load(Relaxed) {
        return None;
    }
    let nodes = build(&target, raw, &Ctx::new(&root), &prefix);
    let drive = drives().into_iter().find(|d| d.root == root)?;
    let summary = summarize(&nodes, drive, &target, p, started.elapsed().as_millis() as u64);
    Some(Scan { nodes, summary })
}

impl Scan {
    pub fn children(&self, id: u32) -> Vec<NodeRow> {
        let Some(n) = self.nodes.get(id as usize) else { return Vec::new() };
        (n.first..n.first + n.count.min(400)).map(|i| row(&self.nodes, i as usize)).collect()
    }
}

#[derive(Default)]
pub struct DiskState {
    pub scan: Mutex<Option<Arc<Scan>>>,
    pub progress: Mutex<Option<Arc<Progress>>>,
    pub clean: Mutex<Option<Arc<CleanProgress>>>,
    /// Files waiting to be deleted, and the code that has to come back before they are.
    pub delete: Mutex<Option<(String, Vec<String>)>>,
}

// ------------------------------------------------------------------ deleting chosen files

impl Scan {
    /// Only files the last scan listed among the largest, and never ones Windows or a program needs.
    pub fn deletable(&self, path: &str) -> bool {
        self.summary.top_files.iter().any(|n| n.path == path && n.file && n.verdict != V_KEEP)
    }
}

/// Six characters with no look-alikes (no 0/O, 1/I), new every time.
pub fn delete_code() -> String {
    use std::hash::{BuildHasher, Hasher};
    const ALPHABET: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
    let mut v = std::collections::hash_map::RandomState::new().build_hasher().finish();
    (0..6)
        .map(|_| {
            let c = ALPHABET[(v % 32) as usize] as char;
            v /= 32;
            c
        })
        .collect()
}

// ------------------------------------------------------------------ cleaning

#[derive(Serialize, Default, Clone)]
pub struct CleanResult {
    pub path: String,
    pub rule: &'static str,
    pub title_vi: &'static str,
    pub title_en: &'static str,
    pub freed: u64,
    pub removed: u64,
    /// Files that could not be removed (in use, access denied).
    pub skipped: u64,
    /// Files left alone on purpose (too recent).
    pub kept: u64,
    pub error: &'static str,
}

/// Live state of a running clean, shared with whoever shows it. The counters
/// belong to the item being cleaned and start from zero for each one.
#[derive(Default)]
pub struct CleanProgress {
    pub cancel: AtomicBool,
    /// Index of the item being cleaned.
    pub index: AtomicU64,
    pub freed: AtomicU64,
    pub removed: AtomicU64,
    pub skipped: AtomicU64,
    pub kept: AtomicU64,
    /// What is being deleted right now.
    pub path: Mutex<String>,
}

impl CleanProgress {
    pub fn begin(&self, index: usize, path: &str) {
        for c in [&self.freed, &self.removed, &self.skipped, &self.kept] {
            c.store(0, Relaxed);
        }
        *self.path.lock().unwrap() = path.to_string();
        self.index.store(index as u64, Relaxed);
    }

    fn show(&self, p: &Path) {
        let s = p.to_string_lossy();
        let mut cur = self.path.lock().unwrap();
        cur.clear();
        cur.push_str(s.strip_prefix(r"\\?\").unwrap_or(&s));
    }
}

struct Wipe<'a> {
    min_age: Option<Duration>,
    now: SystemTime,
    freed: u64,
    removed: u64,
    skipped: u64,
    kept: u64,
    live: &'a CleanProgress,
}

impl Wipe<'_> {
    fn skip(&mut self) {
        self.skipped += 1;
        self.live.skipped.store(self.skipped, Relaxed);
    }

    fn file(&mut self, p: &Path, md: &std::fs::Metadata) -> bool {
        self.live.show(p);
        if let Some(age) = self.min_age {
            let recent = md.modified().ok().and_then(|m| self.now.duration_since(m).ok()).map(|d| d < age).unwrap_or(true);
            if recent {
                self.kept += 1;
                self.live.kept.store(self.kept, Relaxed);
                return false;
            }
        }
        if md.file_attributes() & ATTR_READONLY != 0 {
            let mut perm = md.permissions();
            perm.set_readonly(false);
            let _ = std::fs::set_permissions(p, perm);
        }
        if std::fs::remove_file(p).is_ok() {
            self.freed += md.len();
            self.removed += 1;
            self.live.freed.store(self.freed, Relaxed);
            self.live.removed.store(self.removed, Relaxed);
            true
        } else {
            self.skip();
            false
        }
    }

    /// Empties `dir`. Returns true when nothing is left inside.
    fn dir(&mut self, dir: &Path) -> bool {
        self.dir_except(dir, "")
    }

    /// Like `dir`, but an entry called `keep` directly inside `dir` is left alone.
    fn dir_except(&mut self, dir: &Path, keep: &str) -> bool {
        let Ok(rd) = std::fs::read_dir(dir) else {
            self.skip();
            return false;
        };
        let mut empty = true;
        for e in rd.flatten() {
            // Stopped by the user: whatever is left stays where it is.
            if self.live.cancel.load(Relaxed) {
                return false;
            }
            if !keep.is_empty() && e.file_name().to_string_lossy().eq_ignore_ascii_case(keep) {
                continue;
            }
            let p = e.path();
            let Ok(md) = e.metadata() else {
                self.skip();
                empty = false;
                continue;
            };
            let attrs = md.file_attributes();
            let gone = if attrs & ATTR_REPARSE != 0 && attrs & ATTR_DIR != 0 {
                // A junction or directory symlink: remove the link, never what it points to.
                std::fs::remove_dir(&p).is_ok()
            } else if attrs & ATTR_DIR != 0 {
                self.dir(&p) && std::fs::remove_dir(&p).is_ok()
            } else {
                self.file(&p, &md)
            };
            empty &= gone;
        }
        empty
    }
}

fn split(path: &str) -> Option<(String, Vec<String>)> {
    let b = path.as_bytes();
    if b.len() < 4 || !b[0].is_ascii_alphabetic() || b[1] != b':' || b[2] != b'\\' {
        return None;
    }
    let comps: Vec<String> = path[3..].split('\\').map(|c| c.to_lowercase()).collect();
    if comps.iter().any(|c| c.is_empty() || c == "." || c == ".." || c.contains('/')) {
        return None;
    }
    Some((path[..2].to_uppercase(), comps))
}

/// Deletes one path, but only if the knowledge base itself says it is cleanable.
/// The caller's word is never trusted.
pub fn clean_one(path: &str, ctxs: &mut HashMap<String, Ctx>, live: &CleanProgress) -> CleanResult {
    let mut res = CleanResult { path: path.to_string(), ..Default::default() };
    if live.cancel.load(Relaxed) {
        res.error = "cancelled";
        return res;
    }
    let Some((root, comps)) = split(path) else {
        res.error = "not_allowed";
        return res;
    };
    if !drives().iter().any(|d| d.root == root) {
        res.error = "not_allowed";
        return res;
    }
    let long = PathBuf::from(format!(r"\\?\{}", path));
    let Ok(md) = std::fs::symlink_metadata(&long) else {
        res.error = "gone";
        return res;
    };
    if md.file_attributes() & ATTR_REPARSE != 0 && md.is_dir() {
        res.error = "not_allowed";
        return res;
    }
    let is_file = !md.is_dir();
    let ctx = ctxs.entry(root.clone()).or_insert_with(|| Ctx::new(&root));
    let Some(r) = ctx.find(&comps, is_file).map(|i| &rules()[i]) else {
        res.error = "not_allowed";
        return res;
    };
    res.rule = r.id;
    res.title_vi = r.vi_title;
    res.title_en = r.en_title;
    if r.verdict != V_CLEAN {
        res.error = "not_allowed";
        return res;
    }
    match r.method {
        // Emptied by hand rather than through SHEmptyRecycleBinW: that call gives no
        // progress, cannot be stopped, and has been seen to spin forever off the UI thread.
        // Only this user's own folder in the bin is touched.
        "recycle" => match own_sid() {
            Some(sid) => {
                let mut w = Wipe { min_age: None, now: SystemTime::now(), freed: 0, removed: 0, skipped: 0, kept: 0, live };
                let bin = long.join(&sid);
                if bin.is_dir() {
                    w.dir_except(&bin, "desktop.ini");
                }
                // Tell Explorer the bin changed, so its icon and open windows catch up.
                let shown = wide(path);
                unsafe { SHChangeNotify(0x1000, 5, shown.as_ptr() as *const c_void, std::ptr::null()) };
                res.freed = w.freed;
                res.removed = w.removed;
                res.skipped = w.skipped;
                if live.cancel.load(Relaxed) {
                    res.error = "cancelled";
                } else if w.removed == 0 && w.skipped > 0 {
                    res.error = "access_denied";
                }
            }
            None => res.error = "failed",
        },
        "delete" => {
            let mut w = Wipe {
                min_age: r.has('o').then(|| Duration::from_secs(24 * 3600)),
                now: SystemTime::now(),
                freed: 0,
                removed: 0,
                skipped: 0,
                kept: 0,
                live,
            };
            if is_file {
                w.file(&long, &md);
            } else if w.dir(&long) && !r.has('k') {
                let _ = std::fs::remove_dir(&long);
            }
            res.freed = w.freed;
            res.removed = w.removed;
            res.skipped = w.skipped;
            res.kept = w.kept;
            if live.cancel.load(Relaxed) {
                res.error = "cancelled";
            } else if w.removed == 0 && w.skipped > 0 {
                res.error = "access_denied";
            }
        }
        _ => res.error = "not_allowed",
    }
    res
}

/// Shows a path in File Explorer.
pub fn reveal(path: &str) -> bool {
    use std::os::windows::process::CommandExt;
    if split(path).is_none() && !(path.len() == 3 && path.ends_with(":\\")) {
        return false;
    }
    if path.contains('"') || !Path::new(path).exists() {
        return false;
    }
    std::process::Command::new("explorer.exe").raw_arg(format!("/select,\"{}\"", path)).spawn().is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ctx() -> Ctx {
        Ctx::build("C:".into(), true, vec![(0, vec!["users".into(), "me".into(), "downloads".into()])])
    }

    fn find(c: &Ctx, path: &str, file: bool) -> Option<(&'static str, u8)> {
        let comps: Vec<String> = path.split('\\').map(String::from).collect();
        c.find(&comps, file).map(|i| (rules()[i].id, rules()[i].verdict))
    }

    #[test]
    fn knowledge_base_parses() {
        let all = rules();
        assert!(all.len() > 60, "only {} rules parsed", all.len());
        let lines = include_str!("diskkb.txt").lines().filter(|l| !l.trim().is_empty() && !l.starts_with('#')).count();
        assert_eq!(all.len(), lines, "a line has the wrong number of fields");
        let mut ids: Vec<&str> = all.iter().map(|r| r.id).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), all.len(), "duplicate rule id");
        for r in all {
            assert!(matches!(r.method, "delete" | "recycle" | "guide" | "none"), "{}", r.id);
            // Only cleanable things may ever be deleted by the app.
            if matches!(r.method, "delete" | "recycle") {
                assert_eq!(r.verdict, V_CLEAN, "{}", r.id);
            }
            if r.verdict == V_KEEP {
                assert_eq!(r.method, "none", "{}", r.id);
            }
        }
    }

    #[test]
    fn classifies_system_and_caches() {
        let c = ctx();
        assert_eq!(find(&c, "windows", false), Some(("win", V_KEEP)));
        assert_eq!(find(&c, r"windows\winsxs", false), Some(("winsxs", V_SHRINK)));
        assert_eq!(find(&c, r"windows\installer", false), Some(("wininstaller", V_KEEP)));
        assert_eq!(find(&c, r"windows\temp", false), Some(("wintemp", V_CLEAN)));
        assert_eq!(find(&c, r"windows\system32", false), None);
        assert_eq!(find(&c, "pagefile.sys", true), Some(("pagefile", V_MOVE)));
        assert_eq!(find(&c, "pagefile.sys", false), None);
        assert_eq!(find(&c, r"users\me\appdata\local\temp", false), Some(("usertemp", V_CLEAN)));
        assert_eq!(find(&c, r"users\me\appdata\local\google\chrome\user data\profile 1\code cache", false), Some(("chrome", V_CLEAN)));
        assert_eq!(find(&c, r"users\me\appdata\local\google\chrome\user data\default\login data", false), None);
        assert_eq!(find(&c, r"users\me\onedrive - acme", false), Some(("onedrive", V_MOVE)));
        assert_eq!(find(&c, r"users\me\documents", false), None);
        assert_eq!(find(&c, r"users\me\downloads", false).map(|x| x.1), Some(rules()[0].verdict));
        assert_eq!(find(&c, r"vms\dev.vhdx", true), Some(("vmdisk", V_MOVE)));
        assert_eq!(
            find(&c, r"users\me\appdata\local\packages\canonical.ubuntu\localstate\ext4.vhdx", true),
            Some(("wslvhd", V_MOVE))
        );
    }

    #[test]
    fn other_drives_only_get_portable_rules() {
        let d = Ctx::build("D:".into(), false, Vec::new());
        assert_eq!(find(&d, "windows", false), None);
        assert_eq!(find(&d, "program files", false), None);
        assert_eq!(find(&d, "$recycle.bin", false), Some(("recycle", V_CLEAN)));
    }

    fn temp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("do-disk-{}-{}", name, std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn project_rules_need_a_project_and_stay_out_of_app_folders() {
        let d = temp("proj");
        std::fs::create_dir_all(d.join("app").join("node_modules")).unwrap();
        std::fs::create_dir_all(d.join("loose").join("node_modules")).unwrap();
        std::fs::write(d.join("app").join("package.json"), "{}").unwrap();
        let s = d.to_string_lossy().to_string();
        let (root, comps) = split(&s).unwrap();
        let c = Ctx::build(root, true, Vec::new());
        let with = |tail: &[&str]| {
            let mut v = comps.clone();
            v.extend(tail.iter().map(|x| x.to_string()));
            c.find(&v, false).map(|i| rules()[i].id)
        };
        // The temp dir lives under AppData, so even a real project there is off limits.
        let under_appdata = comps.iter().any(|x| x == "appdata");
        assert_eq!(with(&["app", "node_modules"]).is_some(), !under_appdata);
        assert_eq!(with(&["loose", "node_modules"]), None);
        assert!(protected(&["users".into(), "me".into(), "appdata".into()]));
        assert!(protected(&["users".into(), "me".into(), ".vscode".into(), "extensions".into()]));
        assert!(!protected(&["works".into(), "site".into()]));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn walk_measures_and_skips_junctions() {
        let d = temp("walk");
        let outside = temp("walk-outside");
        std::fs::write(outside.join("big.bin"), vec![0u8; 3 << 20]).unwrap();
        std::fs::create_dir_all(d.join("a").join("b")).unwrap();
        std::fs::write(d.join("a").join("one.bin"), vec![1u8; 2 << 20]).unwrap();
        std::fs::write(d.join("a").join("b").join("two.bin"), vec![1u8; 1 << 20]).unwrap();
        let link = d.join("link");
        let made = std::process::Command::new("cmd").args(["/c", "mklink", "/J"]).arg(&link).arg(&outside).output().unwrap();
        assert!(made.status.success());

        let p = Progress::new();
        let raw = walk(&d.to_string_lossy(), 1, &p);
        assert_eq!(raw.size, 3 << 20, "the junction target must not be counted");
        assert_eq!(raw.files, 2);
        assert_eq!(raw.kids.len(), 1);
        assert_eq!(raw.kids[0].name, "a");

        // Wiping removes the link itself and leaves its target alone.
        let mut w = Wipe { min_age: None, now: SystemTime::now(), freed: 0, removed: 0, skipped: 0, kept: 0, live: &CleanProgress::default() };
        assert!(w.dir(&d));
        assert_eq!(w.freed, 3 << 20);
        assert!(!link.exists());
        assert!(outside.join("big.bin").exists(), "data behind a junction was deleted");

        // Recent files survive an age-limited wipe.
        std::fs::write(d.join("fresh.tmp"), b"x").unwrap();
        let mut w = Wipe { min_age: Some(Duration::from_secs(3600)), now: SystemTime::now(), freed: 0, removed: 0, skipped: 0, kept: 0, live: &CleanProgress::default() };
        assert!(!w.dir(&d));
        assert_eq!((w.kept, w.removed), (1, 0));

        let _ = std::fs::remove_dir_all(&d);
        let _ = std::fs::remove_dir_all(&outside);
    }

    #[test]
    fn clean_refuses_anything_the_knowledge_base_does_not_allow() {
        let mut ctxs = HashMap::new();
        for p in [r"C:\Windows", r"C:\Windows\System32", r"C:\Users", r"C:\Program Files", r"C:\Windows\Temp\..\System32", r"C:\", "relative"] {
            let r = clean_one(p, &mut ctxs, &CleanProgress::default());
            assert_eq!(r.error, "not_allowed", "{}", p);
            assert_eq!(r.removed, 0);
        }
        let d = temp("refuse");
        std::fs::write(d.join("keep.txt"), b"x").unwrap();
        let r = clean_one(&d.to_string_lossy(), &mut ctxs, &CleanProgress::default());
        assert_eq!(r.error, "not_allowed");
        assert!(d.join("keep.txt").exists());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn clean_removes_an_allowed_folder_and_nothing_else() {
        // A fake project inside the build directory: outside every protected folder.
        let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("target").join(format!("do-clean-{}", std::process::id()));
        let proj = base.join("proj");
        let nm = proj.join("node_modules");
        std::fs::create_dir_all(nm.join("pkg")).unwrap();
        std::fs::write(nm.join("pkg").join("index.js"), vec![b'x'; 4096]).unwrap();
        std::fs::write(proj.join("package.json"), "{}").unwrap();
        std::fs::write(proj.join("main.js"), "1").unwrap();

        let mut ctxs = HashMap::new();
        let source = clean_one(&proj.to_string_lossy(), &mut ctxs, &CleanProgress::default());
        assert_eq!(source.error, "not_allowed", "a project's own folder is never cleanable");
        let r = clean_one(&nm.to_string_lossy(), &mut ctxs, &CleanProgress::default());
        // Skip silently if the checkout itself lives under a protected folder.
        if r.error != "not_allowed" {
            assert_eq!((r.error, r.rule, r.removed, r.freed), ("", "nodemodules", 1, 4096));
            assert!(!nm.exists());
        }
        assert!(proj.join("package.json").exists() && proj.join("main.js").exists());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn delete_codes_are_typable_and_change() {
        let a = delete_code();
        assert_eq!(a.len(), 6);
        assert!(a.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit()));
        assert!(!a.contains(['0', 'O', '1', 'I']));
        assert!((0..8).any(|_| delete_code() != a));
    }

    #[test]
    fn tree_rolls_verdicts_up() {
        let f = |name: &str, size: u64, kids: Vec<Raw>| Raw { name: name.into(), size, files: 1, mtime: 0, flags: 0, kids };
        let root = f(
            "",
            100,
            vec![
                f("windows", 60, vec![f("temp", 10, vec![f("deep", 4, vec![])]), f("winsxs", 20, vec![])]),
                f("stuff", 30, vec![]),
            ],
        );
        let nodes = build("C:", root, &ctx(), &[]);
        let r = nodes[0].roll;
        assert_eq!(r[V_CLEAN as usize], 10);
        assert_eq!(r[V_SHRINK as usize], 20);
        assert_eq!(r[V_KEEP as usize], 30);
        assert_eq!(r[V_USER as usize], 40);
        let deep = nodes.iter().position(|n| &*n.name == "deep").unwrap();
        assert_eq!(nodes[deep].verdict(), V_CLEAN);
        assert_eq!(nodes[deep].flags & N_DIRECT, 0);
        assert_eq!(path_of(&nodes, deep), r"C:\windows\temp\deep");
        let win = nodes.iter().position(|n| &*n.name == "windows").unwrap();
        assert_eq!((nodes[win].size, nodes[win].excl), (60, 30));
    }

    #[test]
    fn a_sub_folder_scan_keeps_the_verdicts_of_its_location() {
        let f = |name: &str, size: u64, kids: Vec<Raw>| Raw { name: name.into(), size, files: 1, mtime: 0, flags: 0, kids };
        let pre = |p: &str| -> Vec<String> { p.split('\\').map(String::from).collect() };

        // Scanning C:\Windows: the folder itself is "keep", its Temp is still cleanable.
        let root = f("", 60, vec![f("temp", 10, vec![]), f("winsxs", 20, vec![]), f("system32", 30, vec![])]);
        let nodes = build(r"C:\Windows", root, &ctx(), &pre("windows"));
        assert_eq!(nodes[0].verdict(), V_KEEP);
        assert_eq!(nodes[0].roll[V_CLEAN as usize], 10);
        assert_eq!(nodes[0].roll[V_SHRINK as usize], 20);
        assert_eq!(nodes[0].roll[V_KEEP as usize], 30);
        let temp = nodes.iter().position(|n| &*n.name == "temp").unwrap();
        assert_eq!(path_of(&nodes, temp), r"C:\Windows\temp");
        assert_eq!(path_of(&nodes, 0), r"C:\Windows");

        // Several levels down, inside something cleanable: everything stays cleanable.
        let root = f("", 9, vec![f("x", 5, vec![])]);
        let nodes = build(r"C:\Windows\Temp\a\b", root, &ctx(), &pre(r"windows\temp\a\b"));
        assert_eq!(nodes[0].roll[V_CLEAN as usize], 9);
        assert_eq!(nodes[0].flags & N_DIRECT, 0, "only the Temp folder itself is the finding");

        // A user folder nothing is known about.
        let root = f("", 7, vec![]);
        let nodes = build(r"C:\Users\me\stuff\deep", root, &ctx(), &pre(r"users\me\stuff\deep"));
        assert_eq!(nodes[0].verdict(), V_USER);
    }

    #[test]
    fn scan_targets_are_validated() {
        let sys = system_drive();
        assert_eq!(normalize(&format!("{}\\", sys.to_lowercase())), Some(sys.clone()));
        assert_eq!(normalize(&format!("{}/Windows/System32/", sys)), Some(format!("{}\\Windows\\System32", sys)));
        for bad in ["", "relative\\path", r"\\server\share", &format!("{}\\Windows\\..\\Users", sys), &format!("{}\\no-such-folder-here", sys)] {
            assert_eq!(normalize(bad), None, "{}", bad);
        }
        // A real nested scan, end to end.
        let d = temp("sub");
        std::fs::create_dir_all(d.join("a").join("b")).unwrap();
        std::fs::write(d.join("a").join("b").join("f.bin"), vec![0u8; 2 << 20]).unwrap();
        let s = scan(&d.join("a").to_string_lossy(), &Progress::new()).unwrap();
        assert_eq!((s.summary.measured, s.summary.whole), (2 << 20, false));
        assert!(s.summary.target.ends_with("\\a"));
        assert_eq!(s.children(0)[0].name, "b");
        let _ = std::fs::remove_dir_all(&d);
    }

    /// Manual benchmark: cargo test --release bench_scan -- --ignored --nocapture
    #[test]
    #[ignore]
    fn bench_scan() {
        let p = Progress::new();
        let s = scan(&system_drive(), &p).unwrap();
        let m = &s.summary;
        println!("elapsed {} ms, files {}, nodes {}, denied {}", m.elapsed_ms, m.files, s.nodes.len(), m.denied);
        println!("measured {:.1} GB of {:.1} GB used", m.measured as f64 / 1e9, (m.drive.total - m.drive.free) as f64 / 1e9);
        let names = ["user", "clean", "move", "shrink", "keep"];
        for (i, n) in names.iter().enumerate() {
            println!("  {:7} {:8.2} GB", n, m.roll[i] as f64 / 1e9);
        }
        for f in &m.findings {
            println!("  {:14} {:8.2} GB  x{}", f.rule, f.size as f64 / 1e9, f.count);
        }
    }
}

#[cfg(test)]
mod clean_progress_tests {
    use super::*;

    fn wipe(live: &CleanProgress) -> Wipe<'_> {
        Wipe { min_age: None, now: SystemTime::now(), freed: 0, removed: 0, skipped: 0, kept: 0, live }
    }

    fn fill(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("winpulse-test-{}-{}", name, std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        std::fs::write(dir.join("a.bin"), [0u8; 100]).unwrap();
        std::fs::write(dir.join("sub").join("b.bin"), [0u8; 50]).unwrap();
        dir
    }

    #[test]
    fn wipe_reports_live_counters() {
        let dir = fill("live");
        let live = CleanProgress::default();
        live.begin(3, "x");
        let mut w = wipe(&live);
        assert!(w.dir(&dir));
        assert_eq!((w.removed, w.freed), (2, 150));
        assert_eq!(live.index.load(Relaxed), 3);
        assert_eq!(live.removed.load(Relaxed), 2);
        assert_eq!(live.freed.load(Relaxed), 150);
        assert!(live.path.lock().unwrap().ends_with(".bin"));
        live.begin(4, "y");
        assert_eq!(live.freed.load(Relaxed), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn cancelled_wipe_deletes_nothing() {
        let dir = fill("cancel");
        let live = CleanProgress::default();
        live.cancel.store(true, Relaxed);
        let mut w = wipe(&live);
        assert!(!w.dir(&dir));
        assert_eq!(w.removed, 0);
        assert!(dir.join("a.bin").exists() && dir.join("sub").join("b.bin").exists());
        let r = clean_one(r"C:\Windows\Temp", &mut HashMap::new(), &live);
        assert_eq!(r.error, "cancelled");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod recycle_tests {
    use super::*;

    #[test]
    fn own_sid_names_an_account() {
        let sid = own_sid().expect("no SID");
        assert!(sid.starts_with("S-1-5-") && sid.len() > 12, "{}", sid);
        assert!(sid.chars().all(|c| c.is_ascii_alphanumeric() || c == '-'));
    }

    #[test]
    fn dir_except_keeps_only_the_top_level_name() {
        let dir = std::env::temp_dir().join(format!("winpulse-test-bin-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("$RABC")).unwrap();
        std::fs::write(dir.join("desktop.ini"), b"x").unwrap();
        std::fs::write(dir.join("$IABC.txt"), [0u8; 30]).unwrap();
        std::fs::write(dir.join("$RABC").join("desktop.ini"), [0u8; 70]).unwrap();
        let live = CleanProgress::default();
        let mut w = Wipe { min_age: None, now: SystemTime::now(), freed: 0, removed: 0, skipped: 0, kept: 0, live: &live };
        w.dir_except(&dir, "desktop.ini");
        assert_eq!((w.removed, w.freed), (2, 100));
        let left: Vec<_> = std::fs::read_dir(&dir).unwrap().flatten().map(|e| e.file_name()).collect();
        assert_eq!(left, vec![std::ffi::OsString::from("desktop.ini")]);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
