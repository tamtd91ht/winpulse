//! Actions on processes and the hard safety guard every action passes through.

use std::ffi::c_void;

use windows_sys::Win32::Foundation::GetLastError;
use windows_sys::Win32::System::ProcessStatus::K32EmptyWorkingSet;
use windows_sys::Win32::System::Threading::*;

use crate::procinfo::{Handle, NtResumeProcess, NtSuspendProcess, QUERY_LIMITED};
use crate::risk;
use crate::sampler::Proc;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Action {
    Kill,
    Suspend,
    Resume,
    /// Idle priority + EcoQoS ("Efficiency mode").
    Efficiency,
    /// Undo `Efficiency`.
    Restore,
    /// Release the working set back to the system.
    Trim,
}

impl Action {
    pub fn parse(s: &str) -> Option<Action> {
        Some(match s {
            "kill" => Action::Kill,
            "suspend" => Action::Suspend,
            "resume" => Action::Resume,
            "efficiency" => Action::Efficiency,
            "restore" => Action::Restore,
            "trim" => Action::Trim,
            _ => return None,
        })
    }
    pub fn as_str(&self) -> &'static str {
        match self {
            Action::Kill => "kill",
            Action::Suspend => "suspend",
            Action::Resume => "resume",
            Action::Efficiency => "efficiency",
            Action::Restore => "restore",
            Action::Trim => "trim",
        }
    }
}

/// The non-negotiable rules. `auto` = triggered by a background rule rather than the user.
/// Returns the reason code when the action must not happen.
pub fn guard(p: &Proc, action: Action, auto: bool) -> Result<(), &'static str> {
    if p.flags & risk::F_SELF != 0 {
        return Err("self");
    }
    if p.risk >= risk::CRITICAL {
        // Windows would crash, log off or reboot.
        return Err("critical");
    }
    if matches!(action, Action::Resume | Action::Restore) {
        return Ok(());
    }
    if auto {
        if p.risk >= risk::HIGH {
            return Err("system");
        }
        if p.flags & risk::F_SECURITY != 0 {
            return Err("security");
        }
        if p.fg {
            return Err("foreground");
        }
        if action == Action::Suspend {
            return Err("not_allowed");
        }
    } else if action == Action::Suspend && p.risk >= risk::HIGH {
        // A frozen system component can hang the whole desktop.
        return Err("system");
    }
    Ok(())
}

fn last_error() -> String {
    match unsafe { GetLastError() } {
        5 => "access_denied".into(),
        87 => "gone".into(),
        e => format!("os_error_{}", e),
    }
}

fn open(pid: u32, access: u32) -> Result<Handle, String> {
    Handle::open(pid, access).ok_or_else(last_error)
}

#[repr(C)]
struct PowerThrottling {
    version: u32,
    control_mask: u32,
    state_mask: u32,
}

unsafe fn set_eco(h: &Handle, on: bool) {
    // ProcessPowerThrottling = 4, PROCESS_POWER_THROTTLING_EXECUTION_SPEED = 1
    let st = PowerThrottling {
        version: 1,
        control_mask: if on { 1 } else { 0 },
        state_mask: if on { 1 } else { 0 },
    };
    SetProcessInformation(
        h.0,
        4,
        &st as *const _ as *const c_void,
        std::mem::size_of::<PowerThrottling>() as u32,
    );
}

/// Performs the action. Callers must have run [`guard`] first.
pub fn apply(pid: u32, action: Action) -> Result<(), String> {
    unsafe {
        match action {
            Action::Kill => {
                let h = open(pid, 0x0001)?; // PROCESS_TERMINATE
                if TerminateProcess(h.0, 1) == 0 {
                    return Err(last_error());
                }
            }
            Action::Suspend | Action::Resume => {
                let h = open(pid, 0x0800)?; // PROCESS_SUSPEND_RESUME
                let st = if action == Action::Suspend { NtSuspendProcess(h.0) } else { NtResumeProcess(h.0) };
                if st < 0 {
                    return Err(format!("nt_error_{:x}", st as u32));
                }
            }
            Action::Efficiency => {
                let h = open(pid, 0x0200)?; // PROCESS_SET_INFORMATION
                if SetPriorityClass(h.0, 0x40) == 0 {
                    return Err(last_error());
                }
                set_eco(&h, true);
            }
            Action::Restore => {
                let h = open(pid, 0x0200)?;
                if SetPriorityClass(h.0, 0x20) == 0 {
                    return Err(last_error());
                }
                set_eco(&h, false);
            }
            Action::Trim => {
                let h = open(pid, 0x0100 | QUERY_LIMITED)?; // PROCESS_SET_QUOTA
                if K32EmptyWorkingSet(h.0) == 0 {
                    return Err(last_error());
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sampler::Sampler;
    use std::collections::HashMap;
    use std::os::windows::process::CommandExt;
    use std::process::Command;

    fn dummy() -> std::process::Child {
        Command::new("ping")
            .args(["-n", "120", "127.0.0.1"])
            .creation_flags(0x0800_0000) // CREATE_NO_WINDOW
            .stdout(std::process::Stdio::null())
            .spawn()
            .expect("spawn ping")
    }

    fn sample() -> crate::sampler::Snapshot {
        Sampler::new().sample(true, true, None, &HashMap::new(), &HashMap::new())
    }

    #[test]
    fn reversible_actions_then_kill() {
        let mut child = dummy();
        let pid = child.id();
        for a in [Action::Efficiency, Action::Restore, Action::Trim, Action::Suspend, Action::Resume] {
            apply(pid, a).unwrap_or_else(|e| panic!("{:?} failed: {}", a, e));
        }
        assert!(child.try_wait().unwrap().is_none(), "still running after reversible actions");
        apply(pid, Action::Kill).expect("kill");
        let status = child.wait().unwrap();
        assert_eq!(status.code(), Some(1));
        assert!(apply(pid, Action::Kill).is_err(), "killing a dead pid reports an error");
    }

    #[test]
    fn guard_protects_windows_and_self() {
        let snap = sample();
        assert!(snap.full && snap.procs.len() > 20);
        let find = |n: &str| snap.procs.iter().find(|p| &*p.lname == n);
        for name in ["csrss.exe", "lsass.exe", "wininit.exe", "services.exe", "system"] {
            let p = find(name).unwrap_or_else(|| panic!("{} not found", name));
            assert_eq!(p.risk, risk::CRITICAL, "{}", name);
            for a in [Action::Kill, Action::Suspend, Action::Efficiency, Action::Trim] {
                assert!(guard(p, a, false).is_err(), "{} {:?} must be blocked", name, a);
                assert!(guard(p, a, true).is_err());
            }
        }
        let me = snap.procs.iter().find(|p| p.pid == std::process::id()).unwrap();
        assert_eq!(guard(me, Action::Kill, false), Err("self"));
        // High-risk system components: the user may end them, automation may not.
        let svc = find("svchost.exe").unwrap();
        assert_eq!(svc.risk, risk::HIGH);
        assert!(guard(svc, Action::Kill, false).is_ok());
        assert!(guard(svc, Action::Kill, true).is_err());
        assert!(guard(svc, Action::Efficiency, true).is_err());
    }

    #[test]
    fn sampler_measures_cpu_and_memory() {
        let mut s = Sampler::new();
        let none = HashMap::new();
        s.sample(true, false, None, &none, &none);
        // Burn some CPU so this process shows up.
        let t = std::time::Instant::now();
        let mut x = 0u64;
        while t.elapsed().as_millis() < 400 {
            x = x.wrapping_mul(31).wrapping_add(7);
        }
        std::hint::black_box(x);
        let snap = s.sample(true, false, None, &none, &none);
        let me = snap.procs.iter().find(|p| p.pid == std::process::id()).unwrap();
        assert!(me.cpu > 0.5, "own cpu {}", me.cpu);
        assert!(me.mem > 500_000);
        assert!(snap.sys.mem_total > snap.sys.mem_used && snap.sys.mem_used > 0);
        assert!(snap.sys.cpu > 0.0 && snap.sys.cpu <= 100.0);
        assert!(!snap.sys.cores.is_empty());
    }
}
