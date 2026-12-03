//! On-demand facts about a process: image path, version info, signature,
//! command line, hosted services, windows, privileges.

use std::collections::HashSet;
use std::ffi::c_void;
use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Dwm::DwmGetWindowAttribute;
use windows_sys::Win32::Security::Cryptography::Catalog::*;
use windows_sys::Win32::Security::WinTrust::*;
use windows_sys::Win32::Security::*;
use windows_sys::Win32::Storage::FileSystem::*;
use windows_sys::Win32::System::Services::*;
use windows_sys::Win32::System::Threading::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

#[link(name = "ntdll")]
extern "system" {
    pub fn NtQuerySystemInformation(class: u32, info: *mut c_void, len: u32, ret: *mut u32) -> i32;
    pub fn NtQueryInformationProcess(h: HANDLE, class: u32, info: *mut c_void, len: u32, ret: *mut u32) -> i32;
    pub fn NtSuspendProcess(h: HANDLE) -> i32;
    pub fn NtResumeProcess(h: HANDLE) -> i32;
}

#[repr(C)]
pub struct UnicodeString {
    pub length: u16,
    pub maximum_length: u16,
    pub buffer: *mut u16,
}

pub const QUERY_LIMITED: u32 = 0x1000;

pub fn w(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Owned process handle, closed on drop.
pub struct Handle(pub HANDLE);
impl Handle {
    pub fn open(pid: u32, access: u32) -> Option<Handle> {
        let h = unsafe { OpenProcess(access, 0, pid) };
        if h as usize == 0 {
            None
        } else {
            Some(Handle(h))
        }
    }
}
impl Drop for Handle {
    fn drop(&mut self) {
        unsafe {
            CloseHandle(self.0);
        }
    }
}

pub struct BasicInfo {
    pub path: Option<String>,
    pub critical: bool,
    pub opened: bool,
}

/// Cheap one-time lookup done the first time a process is seen.
pub fn basic_info(pid: u32) -> BasicInfo {
    let Some(h) = Handle::open(pid, QUERY_LIMITED) else {
        return BasicInfo { path: None, critical: false, opened: false };
    };
    unsafe {
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let path = if QueryFullProcessImageNameW(h.0, 0, buf.as_mut_ptr(), &mut len) != 0 {
            Some(String::from_utf16_lossy(&buf[..len as usize]))
        } else {
            None
        };
        let mut crit: BOOL = 0;
        let critical = IsProcessCritical(h.0, &mut crit) != 0 && crit != 0;
        BasicInfo { path, critical, opened: true }
    }
}

#[derive(Default)]
pub struct FileMeta {
    pub desc: Option<String>,
    pub company: Option<String>,
    pub product: Option<String>,
    pub version: Option<String>,
}

pub fn file_meta(path: &str) -> FileMeta {
    let mut meta = FileMeta::default();
    unsafe {
        let wp = w(path);
        let mut dummy = 0u32;
        let size = GetFileVersionInfoSizeW(wp.as_ptr(), &mut dummy);
        if size == 0 {
            return meta;
        }
        let mut buf = vec![0u8; size as usize];
        if GetFileVersionInfoW(wp.as_ptr(), 0, size, buf.as_mut_ptr() as *mut c_void) == 0 {
            return meta;
        }
        let mut langs: Vec<(u16, u16)> = Vec::new();
        let mut p: *mut c_void = null_mut();
        let mut len = 0u32;
        if VerQueryValueW(buf.as_ptr() as *const c_void, w("\\VarFileInfo\\Translation").as_ptr(), &mut p, &mut len) != 0
            && len >= 4
            && !p.is_null()
        {
            let t = p as *const u16;
            langs.push((t.read_unaligned(), t.add(1).read_unaligned()));
        }
        langs.push((0x0409, 0x04B0));
        langs.push((0x0409, 0x04E4));
        langs.push((0x0000, 0x04B0));
        let query = |key: &str| -> Option<String> {
            for (l, c) in &langs {
                let sub = w(&format!("\\StringFileInfo\\{:04x}{:04x}\\{}", l, c, key));
                let mut p: *mut c_void = null_mut();
                let mut len = 0u32;
                if VerQueryValueW(buf.as_ptr() as *const c_void, sub.as_ptr(), &mut p, &mut len) != 0
                    && len > 0
                    && !p.is_null()
                {
                    let s = std::slice::from_raw_parts(p as *const u16, len as usize);
                    let s = String::from_utf16_lossy(s);
                    let s = s.trim_matches(|c: char| c == '\0' || c.is_whitespace());
                    if !s.is_empty() {
                        return Some(s.to_string());
                    }
                }
            }
            None
        };
        meta.desc = query("FileDescription");
        meta.company = query("CompanyName");
        meta.product = query("ProductName");
        meta.version = query("ProductVersion").or_else(|| query("FileVersion"));
    }
    meta
}

/// "embedded" = valid Authenticode signature in the file, "catalog" = hash present in an
/// installed Windows catalog, "none" = unsigned or invalid.
pub fn signature(path: &str) -> &'static str {
    unsafe {
        let wp = w(path);
        let mut fi: WINTRUST_FILE_INFO = std::mem::zeroed();
        fi.cbStruct = std::mem::size_of::<WINTRUST_FILE_INFO>() as u32;
        fi.pcwszFilePath = wp.as_ptr();
        let mut wd: WINTRUST_DATA = std::mem::zeroed();
        wd.cbStruct = std::mem::size_of::<WINTRUST_DATA>() as u32;
        wd.dwUIChoice = 2 as _; // WTD_UI_NONE
        wd.fdwRevocationChecks = 0 as _; // WTD_REVOKE_NONE
        wd.dwUnionChoice = 1 as _; // WTD_CHOICE_FILE
        wd.Anonymous.pFile = &mut fi;
        wd.dwStateAction = 1 as _; // WTD_STATEACTION_VERIFY
        wd.dwProvFlags = 0x1000 as _; // WTD_CACHE_ONLY_URL_RETRIEVAL: never touch the network
        let mut action = WINTRUST_ACTION_GENERIC_VERIFY_V2;
        let r = WinVerifyTrust(null_mut(), &mut action, &mut wd as *mut _ as *mut c_void);
        wd.dwStateAction = 2 as _; // WTD_STATEACTION_CLOSE
        WinVerifyTrust(null_mut(), &mut action, &mut wd as *mut _ as *mut c_void);
        if r == 0 {
            return "embedded";
        }

        // Most Windows components are catalog-signed instead.
        let mut found = false;
        let mut admin = std::mem::zeroed();
        if CryptCATAdminAcquireContext2(&mut admin, null(), w("SHA256").as_ptr(), null(), 0) != 0 {
            let file = CreateFileW(wp.as_ptr(), GENERIC_READ, FILE_SHARE_READ, null(), OPEN_EXISTING, 0, null_mut());
            if file != INVALID_HANDLE_VALUE {
                let mut hash = [0u8; 64];
                let mut hlen = hash.len() as u32;
                if CryptCATAdminCalcHashFromFileHandle2(admin, file, &mut hlen, hash.as_mut_ptr(), 0) != 0 {
                    let info = CryptCATAdminEnumCatalogFromHash(admin, hash.as_ptr(), hlen, 0, null_mut());
                    if info as usize != 0 {
                        found = true;
                        CryptCATAdminReleaseCatalogContext(admin, info, 0);
                    }
                }
                CloseHandle(file);
            }
            CryptCATAdminReleaseContext(admin, 0);
        }
        if found {
            "catalog"
        } else {
            "none"
        }
    }
}

pub fn command_line(h: &Handle) -> Option<String> {
    unsafe {
        let mut buf = vec![0u64; 4096];
        let mut ret = 0u32;
        // 60 = ProcessCommandLineInformation
        let st = NtQueryInformationProcess(h.0, 60, buf.as_mut_ptr() as *mut c_void, (buf.len() * 8) as u32, &mut ret);
        if st < 0 {
            return None;
        }
        let us = &*(buf.as_ptr() as *const UnicodeString);
        if us.buffer.is_null() || us.length == 0 {
            return None;
        }
        let s = std::slice::from_raw_parts(us.buffer, us.length as usize / 2);
        Some(String::from_utf16_lossy(s))
    }
}

pub fn priority_name(h: &Handle) -> &'static str {
    match unsafe { GetPriorityClass(h.0) } {
        0x40 => "idle",
        0x4000 => "below_normal",
        0x20 => "normal",
        0x8000 => "above_normal",
        0x80 => "high",
        0x100 => "realtime",
        _ => "unknown",
    }
}

/// Services (name, display name) hosted by the given process.
pub fn services_of(pid: u32) -> Vec<(String, String)> {
    let mut out = Vec::new();
    unsafe {
        let scm = OpenSCManagerW(null(), null(), 0x0004);
        if scm as usize == 0 {
            return out;
        }
        let mut needed = 0u32;
        let mut count = 0u32;
        let mut resume = 0u32;
        // SC_ENUM_PROCESS_INFO = 0, SERVICE_WIN32 = 0x30, SERVICE_ACTIVE = 1
        EnumServicesStatusExW(scm, 0, 0x30, 1, null_mut(), 0, &mut needed, &mut count, &mut resume, null());
        if needed > 0 {
            let mut buf = vec![0u64; needed as usize / 8 + 512];
            resume = 0;
            if EnumServicesStatusExW(
                scm,
                0,
                0x30,
                1,
                buf.as_mut_ptr() as *mut u8,
                (buf.len() * 8) as u32,
                &mut needed,
                &mut count,
                &mut resume,
                null(),
            ) != 0
            {
                let items = buf.as_ptr() as *const ENUM_SERVICE_STATUS_PROCESSW;
                for i in 0..count as usize {
                    let it = &*items.add(i);
                    if it.ServiceStatusProcess.dwProcessId == pid {
                        out.push((pwstr(it.lpServiceName), pwstr(it.lpDisplayName)));
                    }
                }
            }
        }
        CloseServiceHandle(scm);
    }
    out
}

unsafe fn pwstr(p: *const u16) -> String {
    if p.is_null() {
        return String::new();
    }
    let mut len = 0;
    while *p.add(len) != 0 {
        len += 1;
    }
    String::from_utf16_lossy(std::slice::from_raw_parts(p, len))
}

struct EnumCtx {
    pids: HashSet<u32>,
    /// When set, capture the title of the first window owned by this pid.
    want_title: u32,
    title: Option<String>,
}

unsafe extern "system" fn enum_cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let ctx = &mut *(lparam as *mut EnumCtx);
    if IsWindowVisible(hwnd) == 0 {
        return 1;
    }
    if GetWindow(hwnd, GW_OWNER) as usize != 0 {
        return 1;
    }
    if (GetWindowLongW(hwnd, GWL_EXSTYLE) as u32) & 0x80 != 0 {
        return 1; // tool window
    }
    let mut cloaked: u32 = 0;
    DwmGetWindowAttribute(hwnd, 14, &mut cloaked as *mut u32 as *mut c_void, 4); // DWMWA_CLOAKED
    if cloaked != 0 {
        return 1;
    }
    // GetWindowTextW reads the caption without messaging other processes, so it cannot hang.
    let mut buf = [0u16; 200];
    let n = GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32);
    if n <= 0 {
        return 1;
    }
    let mut pid = 0u32;
    GetWindowThreadProcessId(hwnd, &mut pid);
    ctx.pids.insert(pid);
    if ctx.want_title == pid && ctx.title.is_none() {
        ctx.title = Some(String::from_utf16_lossy(&buf[..n as usize]));
    }
    1
}

/// Pids that own a visible top-level window, plus the pid of the foreground window.
pub fn window_pids() -> (HashSet<u32>, u32) {
    let mut ctx = EnumCtx { pids: HashSet::new(), want_title: 0, title: None };
    let mut fg = 0u32;
    unsafe {
        EnumWindows(Some(enum_cb), &mut ctx as *mut EnumCtx as LPARAM);
        let h = GetForegroundWindow();
        if h as usize != 0 {
            GetWindowThreadProcessId(h, &mut fg);
        }
    }
    (ctx.pids, fg)
}

pub fn window_title(pid: u32) -> Option<String> {
    let mut ctx = EnumCtx { pids: HashSet::new(), want_title: pid, title: None };
    unsafe {
        EnumWindows(Some(enum_cb), &mut ctx as *mut EnumCtx as LPARAM);
    }
    ctx.title
}

pub fn is_elevated() -> bool {
    unsafe {
        let mut tok: HANDLE = std::mem::zeroed();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut tok) == 0 {
            return false;
        }
        let mut elev = TOKEN_ELEVATION { TokenIsElevated: 0 };
        let mut ret = 0u32;
        let ok = GetTokenInformation(tok, TokenElevation, &mut elev as *mut _ as *mut c_void, 4, &mut ret);
        CloseHandle(tok);
        ok != 0 && elev.TokenIsElevated != 0
    }
}

/// When elevated, SeDebugPrivilege lets us inspect and manage processes of other users.
pub fn enable_debug_privilege() {
    unsafe {
        let mut tok: HANDLE = std::mem::zeroed();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY | TOKEN_ADJUST_PRIVILEGES, &mut tok) == 0 {
            return;
        }
        let mut luid: LUID = std::mem::zeroed();
        if LookupPrivilegeValueW(null(), w("SeDebugPrivilege").as_ptr(), &mut luid) != 0 {
            let tp = TOKEN_PRIVILEGES {
                PrivilegeCount: 1,
                Privileges: [LUID_AND_ATTRIBUTES { Luid: luid, Attributes: SE_PRIVILEGE_ENABLED }],
            };
            AdjustTokenPrivileges(tok, 0, &tp, 0, null_mut(), null_mut());
        }
        CloseHandle(tok);
    }
}

pub fn relaunch_elevated() -> bool {
    let Ok(exe) = std::env::current_exe() else { return false };
    let exe = w(&exe.to_string_lossy());
    let r = unsafe {
        windows_sys::Win32::UI::Shell::ShellExecuteW(
            null_mut(),
            w("runas").as_ptr(),
            exe.as_ptr(),
            w("--relaunched").as_ptr(),
            null(),
            1,
        )
    };
    r as usize > 32
}
