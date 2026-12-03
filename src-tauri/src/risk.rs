//! Knowledge base of well-known processes and the kill-risk classifier.

use std::collections::HashMap;
use std::sync::OnceLock;

pub const SAFE: u8 = 0;
pub const LOW: u8 = 1;
pub const MEDIUM: u8 = 2;
pub const HIGH: u8 = 3;
pub const CRITICAL: u8 = 4;

/// Windows marked the process as critical (terminating it bug-checks the machine).
pub const F_CRITICAL_FLAG: u16 = 1;
/// The executable lives under the Windows directory.
pub const F_WINDIR: u16 = 2;
/// Runs in session 0 (services / system).
pub const F_SERVICE: u16 = 4;
/// Uses a system process name but runs from outside the Windows directory.
pub const F_SUSPICIOUS: u16 = 8;
/// The process could not be opened (protected process or insufficient rights).
pub const F_PROTECTED: u16 = 16;
/// Part of this application.
pub const F_SELF: u16 = 32;
/// Found in the knowledge base.
pub const F_KNOWN: u16 = 64;
/// Security software.
pub const F_SECURITY: u16 = 128;

pub struct Entry {
    pub cat: &'static str,
    pub risk: u8,
    pub sys: bool,
    pub vi: &'static str,
    pub en: &'static str,
    pub kvi: &'static str,
    pub ken: &'static str,
}

static KB_TEXT: &str = include_str!("kb.txt");

pub fn kb() -> &'static HashMap<&'static str, Entry> {
    static KB: OnceLock<HashMap<&'static str, Entry>> = OnceLock::new();
    KB.get_or_init(|| {
        let mut map = HashMap::new();
        for line in KB_TEXT.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let f: Vec<&'static str> = line.split('|').collect();
            if f.len() < 6 {
                continue;
            }
            let risk = match f[2] {
                "C" => CRITICAL,
                "H" => HIGH,
                "M" => MEDIUM,
                "L" => LOW,
                _ => SAFE,
            };
            map.insert(
                f[0],
                Entry {
                    cat: f[1],
                    risk,
                    sys: f[3] == "1",
                    vi: f[4],
                    en: f[5],
                    kvi: f.get(6).copied().unwrap_or(""),
                    ken: f.get(7).copied().unwrap_or(""),
                },
            );
        }
        map
    })
}

/// Lower-cased Windows directory with a trailing backslash, e.g. `c:\windows\`.
pub fn windir() -> &'static str {
    static DIR: OnceLock<String> = OnceLock::new();
    DIR.get_or_init(|| {
        let mut d = std::env::var("SystemRoot")
            .unwrap_or_else(|_| "C:\\Windows".into())
            .to_ascii_lowercase();
        if !d.ends_with('\\') {
            d.push('\\');
        }
        d
    })
}

/// Returns `(risk, category, flags)` for a process. This is the static part of the
/// assessment; the sampler raises unknown processes that own a visible window to MEDIUM.
pub fn classify(
    lname: &str,
    path: Option<&str>,
    critical: bool,
    session: u32,
    protected: bool,
    is_self: bool,
) -> (u8, &'static str, u16) {
    let mut flags = 0u16;
    let in_windir = path
        .map(|p| p.to_ascii_lowercase().starts_with(windir()))
        .unwrap_or(false);
    if in_windir {
        flags |= F_WINDIR;
    }
    if session == 0 {
        flags |= F_SERVICE;
    }
    if protected {
        flags |= F_PROTECTED;
    }
    if is_self {
        return (CRITICAL, "self", flags | F_SELF);
    }
    if critical {
        flags |= F_CRITICAL_FLAG;
    }

    if let Some(e) = kb().get(lname) {
        flags |= F_KNOWN;
        if e.cat == "security" {
            flags |= F_SECURITY;
        }
        let mut risk = e.risk;
        if e.sys && path.is_some() && !in_windir {
            // A system name running from somewhere else is not the system component.
            flags |= F_SUSPICIOUS;
            risk = MEDIUM;
        }
        if critical {
            risk = CRITICAL;
        }
        return (risk, e.cat, flags);
    }

    let risk = if critical {
        CRITICAL
    } else if in_windir {
        if session == 0 {
            HIGH
        } else {
            MEDIUM
        }
    } else if session == 0 {
        if protected {
            HIGH
        } else {
            MEDIUM
        }
    } else {
        LOW
    };
    let cat = if in_windir {
        "system"
    } else if session == 0 {
        "service"
    } else {
        "app"
    };
    (risk, cat, flags)
}
