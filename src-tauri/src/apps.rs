//! Installed programs: lists what the user added to this PC and starts a program's own uninstaller.
//!
//! The list is the same one Windows keeps for "Installed apps" (the Uninstall registry keys).
//! Windows components, updates and the shared Microsoft runtimes are left out and cannot be
//! removed from here. Nothing is deleted by this module: removal is always done by the
//! uninstaller the program registered, shown to the user, never silently.

use serde::Serialize;
use std::path::{Path, PathBuf};
use std::time::Duration;
use tauri::{AppHandle, Emitter, State};
use windows_sys::Win32::System::Registry::*;

use crate::config::LogEntry;
use crate::sampler::now_ms;

type SharedState = std::sync::Arc<crate::config::Shared>;

const UNINSTALL: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall";
const VIEW_64: u32 = 0x0100; // KEY_WOW64_64KEY
const VIEW_32: u32 = 0x0200; // KEY_WOW64_32KEY

#[derive(Serialize, Clone, Default)]
pub struct App {
    /// "<hive>|<subkey>": the only thing the interface sends back.
    id: String,
    name: String,
    version: String,
    publisher: String,
    /// yyyymmdd, or empty.
    date: String,
    /// Bytes; 0 when unknown.
    size: u64,
    location: String,
    /// Installed for every user: its uninstaller will ask for administrator rights.
    machine: bool,
    /// Drivers and runtimes other programs may rely on: the warning says so.
    shared: bool,
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

struct Key(HKEY);

impl Key {
    fn open(root: HKEY, path: &str, view: u32) -> Option<Key> {
        let mut h: HKEY = std::ptr::null_mut();
        let ok = unsafe { RegOpenKeyExW(root, wide(path).as_ptr(), 0, KEY_READ | view, &mut h) } == 0;
        ok.then_some(Key(h))
    }

    fn text(&self, name: &str) -> String {
        let n = wide(name);
        let mut len = 0u32;
        unsafe {
            if RegGetValueW(self.0, std::ptr::null(), n.as_ptr(), RRF_RT_REG_SZ, std::ptr::null_mut(), std::ptr::null_mut(), &mut len) != 0 || len < 2 {
                return String::new();
            }
            let mut buf = vec![0u16; len as usize / 2 + 1];
            let mut len = (buf.len() * 2) as u32;
            if RegGetValueW(self.0, std::ptr::null(), n.as_ptr(), RRF_RT_REG_SZ, std::ptr::null_mut(), buf.as_mut_ptr() as *mut _, &mut len) != 0 {
                return String::new();
            }
            let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
            String::from_utf16_lossy(&buf[..end]).trim().to_string()
        }
    }

    fn number(&self, name: &str) -> u32 {
        let (mut v, mut len) = (0u32, 4u32);
        let ok = unsafe { RegGetValueW(self.0, std::ptr::null(), wide(name).as_ptr(), RRF_RT_REG_DWORD, std::ptr::null_mut(), &mut v as *mut u32 as *mut _, &mut len) } == 0;
        if ok {
            v
        } else {
            0
        }
    }

    fn children(&self) -> Vec<String> {
        let mut out = Vec::new();
        for i in 0.. {
            let mut buf = [0u16; 260];
            let mut len = buf.len() as u32;
            let r = unsafe { RegEnumKeyExW(self.0, i, buf.as_mut_ptr(), &mut len, std::ptr::null(), std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut()) };
            if r != 0 {
                break;
            }
            out.push(String::from_utf16_lossy(&buf[..len as usize]));
        }
        out
    }
}

impl Drop for Key {
    fn drop(&mut self) {
        unsafe { RegCloseKey(self.0) };
    }
}

fn hives() -> [(&'static str, HKEY, u32); 3] {
    [("hklm64", HKEY_LOCAL_MACHINE, VIEW_64), ("hklm32", HKEY_LOCAL_MACHINE, VIEW_32), ("hkcu", HKEY_CURRENT_USER, 0)]
}

fn open_id(id: &str) -> Option<(Key, String, bool)> {
    let (hive, sub) = id.split_once('|')?;
    // A plain key name only: nothing that could walk elsewhere in the registry.
    if sub.is_empty() || sub.contains(['\\', '/']) {
        return None;
    }
    let (_, root, view) = hives().into_iter().find(|h| h.0 == hive)?;
    Key::open(root, &format!(r"{}\{}", UNINSTALL, sub), view).map(|k| (k, sub.to_string(), hive != "hkcu"))
}

/// What Windows itself hides from "Installed apps", plus the parts of Windows that do appear there.
fn is_windows_part(name: &str, publisher: &str, system_component: bool, parent: &str, release_type: &str) -> bool {
    let (n, p) = (name.to_lowercase(), publisher.to_lowercase());
    if system_component || !parent.is_empty() {
        return true;
    }
    let rt = release_type.to_lowercase();
    if rt.contains("update") || rt.contains("hotfix") || n.starts_with("security update for") || n.starts_with("update for ") || n.starts_with("hotfix for") || n.contains("(kb") {
        return true;
    }
    if !p.starts_with("microsoft") {
        return false;
    }
    // Ships with Windows, or is a runtime Windows programs share.
    n.starts_with("windows ")
        || n.starts_with("microsoft windows")
        || n.starts_with("microsoft edge")
        || n.starts_with("microsoft onedrive")
        || n == "copilot"
        || n.starts_with("microsoft copilot")
        || n.starts_with("microsoft update health")
        || n.starts_with("microsoft .net")
        || n.starts_with("microsoft asp.net")
        || n.starts_with("microsoft visual c++")
        || n.contains("webview2")
}

/// Removing these can break hardware or other programs.
fn is_shared(name: &str) -> bool {
    let n = name.to_lowercase();
    ["driver", "redistributable", "runtime", "chipset", "firmware", "graphics software", "audio console"].iter().any(|w| n.contains(w))
}

fn folder_size(dir: &Path) -> u64 {
    // Only a real program folder: never a drive root or one level below it.
    if dir.components().count() < 3 || !dir.is_dir() {
        return 0;
    }
    let (mut total, mut seen) = (0u64, 0u32);
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        for e in rd.flatten() {
            seen += 1;
            if seen > 60_000 {
                return 0; // too big to measure in passing: unknown rather than wrong
            }
            let Ok(ft) = e.file_type() else { continue };
            if ft.is_symlink() {
                continue;
            }
            if ft.is_dir() {
                stack.push(e.path());
            } else if let Ok(m) = e.metadata() {
                total += m.len();
            }
        }
    }
    total
}

fn read(key: &Key, id: String, machine: bool) -> Option<(App, String)> {
    let name = key.text("DisplayName");
    let command = key.text("UninstallString");
    if name.is_empty() || command.is_empty() || name.eq_ignore_ascii_case("winpulse") {
        return None;
    }
    let publisher = key.text("Publisher");
    if is_windows_part(&name, &publisher, key.number("SystemComponent") == 1, &key.text("ParentKeyName"), &key.text("ReleaseType")) {
        return None;
    }
    // OneDrive registers its parts (such as "Photos") under other names; they share its uninstaller.
    if publisher.to_lowercase().starts_with("microsoft") && command.to_lowercase().contains("onedrivesetup.exe") {
        return None;
    }
    let location = key.text("InstallLocation").trim_matches('"').trim_end_matches('\\').to_string();
    let date = key.text("InstallDate");
    let app = App {
        id,
        shared: is_shared(&name),
        version: key.text("DisplayVersion"),
        publisher,
        date: if date.len() == 8 && date.chars().all(|c| c.is_ascii_digit()) { date } else { String::new() },
        size: key.number("EstimatedSize") as u64 * 1024,
        location,
        machine,
        name,
    };
    Some((app, command))
}

#[tauri::command(async)]
pub fn apps_list() -> Vec<App> {
    crate::disk::low_priority();
    let mut out: Vec<App> = Vec::new();
    for (hive, root, view) in hives() {
        let Some(top) = Key::open(root, UNINSTALL, view) else { continue };
        for sub in top.children() {
            let Some(key) = Key::open(root, &format!(r"{}\{}", UNINSTALL, sub), view) else { continue };
            let Some((mut app, _)) = read(&key, format!("{}|{}", hive, sub), hive != "hkcu") else { continue };
            // The same program listed in two places shows once.
            if out.iter().any(|a| a.name == app.name && a.version == app.version) {
                continue;
            }
            if app.size == 0 && !app.location.is_empty() {
                app.size = folder_size(Path::new(&app.location));
            }
            out.push(app);
        }
    }
    crate::disk::normal_priority();
    out.sort_by(|a, b| b.size.cmp(&a.size).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())));
    out
}

/// Splits a registered uninstall command into program and arguments.
fn split_command(command: &str) -> Option<(String, String)> {
    let c = command.trim();
    if let Some(rest) = c.strip_prefix('"') {
        let end = rest.find('"')?;
        return Some((rest[..end].to_string(), rest[end + 1..].trim().to_string()));
    }
    // Unquoted paths may contain spaces: the program ends at the first ".exe".
    let lower = c.to_lowercase();
    if let Some(i) = lower.find(".exe") {
        let end = i + 4;
        if c[end..].chars().next().is_none_or(|ch| ch == ' ') {
            return Some((c[..end].to_string(), c[end..].trim().to_string()));
        }
    }
    let (file, args) = c.split_once(' ').unwrap_or((c, ""));
    Some((file.to_string(), args.trim().to_string()))
}

fn product_code(text: &str) -> Option<&str> {
    let start = text.find('{')?;
    let end = start + text[start..].find('}')?;
    let code = &text[start..=end];
    (code.len() == 38 && code[1..37].chars().all(|c| c.is_ascii_hexdigit() || c == '-')).then_some(code)
}

/// What to run for this entry: Windows Installer packages go through msiexec's remove mode.
fn launch_plan(sub: &str, command: &str, windows_installer: bool) -> Option<(String, String)> {
    let system = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
    let msiexec = format!(r"{}\System32\msiexec.exe", system);
    if windows_installer || command.to_lowercase().contains("msiexec") {
        let code = product_code(sub).or_else(|| product_code(command))?;
        return Some((msiexec, format!("/x {}", code)));
    }
    let (file, args) = split_command(command)?;
    Some((file, args))
}

fn key_exists(id: &str) -> bool {
    open_id(id).is_some_and(|(k, _, _)| !k.text("UninstallString").is_empty())
}

/// Starts the program's own uninstaller and watches for the entry to disappear.
#[tauri::command(async)]
pub fn apps_uninstall(id: String, app: AppHandle, shared: State<'_, SharedState>) -> Result<(), String> {
    use windows_sys::Win32::Foundation::{CloseHandle, GetLastError};
    use windows_sys::Win32::System::Threading::WaitForSingleObject;
    use windows_sys::Win32::UI::Shell::{ShellExecuteExW, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW};

    // Everything is read again from the registry: the interface only names the entry.
    let (key, sub, machine) = open_id(&id).ok_or("gone")?;
    let (entry, command) = read(&key, id.clone(), machine).ok_or("protected")?;
    let (file, args) = launch_plan(&sub, &command, key.number("WindowsInstaller") == 1).ok_or("command")?;
    drop(key);
    let path = PathBuf::from(&file);
    if !path.is_file() {
        return Err("missing".into());
    }
    let (f, a) = (wide(&file), wide(&args));
    let dir = path.parent().map(|d| wide(&d.to_string_lossy()));
    let mut info: SHELLEXECUTEINFOW = unsafe { std::mem::zeroed() };
    info.cbSize = std::mem::size_of::<SHELLEXECUTEINFOW>() as u32;
    info.fMask = SEE_MASK_NOCLOSEPROCESS;
    info.lpFile = f.as_ptr();
    info.lpParameters = a.as_ptr();
    info.lpDirectory = dir.as_ref().map(|d| d.as_ptr()).unwrap_or(std::ptr::null());
    info.nShow = 1; // SW_SHOWNORMAL: the uninstaller's own window, so the user stays in charge
    if unsafe { ShellExecuteExW(&mut info) } == 0 {
        // 1223: the administrator prompt was declined.
        return Err(if unsafe { GetLastError() } == 1223 { "cancelled".into() } else { "launch".into() });
    }
    let process = info.hProcess as usize;
    let shared = shared.inner().clone();
    std::thread::spawn(move || {
        if process != 0 {
            unsafe {
                WaitForSingleObject(process as _, u32::MAX);
                CloseHandle(process as _);
            }
        }
        // Many uninstallers hand over to a copy of themselves and return at once: give the entry time to go.
        let mut gone = !key_exists(&id);
        for _ in 0..90 {
            if gone {
                break;
            }
            std::thread::sleep(Duration::from_secs(2));
            gone = !key_exists(&id);
        }
        if gone {
            shared.add_log(&[LogEntry { t: now_ms(), rule: entry.location.clone(), name: entry.name.clone(), pid: 0, action: "uninstall".into(), ok: true, detail: format!("freed:{}", entry.size), auto: false }]);
            let _ = app.emit("log-changed", ());
        }
        let _ = app.emit("apps-changed", serde_json::json!({ "id": id, "gone": gone }));
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_parts_are_hidden() {
        assert!(is_windows_part("Anything", "Vendor", true, "", ""));
        assert!(is_windows_part("Patch", "Vendor", false, "Office", ""));
        assert!(is_windows_part("Security Update for Microsoft Office (KB5002138)", "Microsoft", false, "", ""));
        assert!(is_windows_part("Microsoft Edge", "Microsoft Corporation", false, "", ""));
        assert!(is_windows_part("Microsoft Edge WebView2 Runtime", "Microsoft Corporation", false, "", ""));
        assert!(is_windows_part("Microsoft Visual C++ 2015-2022 Redistributable (x64) - 14.40", "Microsoft Corporation", false, "", ""));
        assert!(is_windows_part("Microsoft Windows Desktop Runtime - 8.0.4 (x64)", "Microsoft Corporation", false, "", ""));
        assert!(is_windows_part("Windows PC Health Check", "Microsoft Corporation", false, "", ""));
        assert!(is_windows_part("Microsoft OneDrive", "Microsoft Corporation", false, "", ""));
        assert!(is_windows_part("Copilot", "Microsoft Corporation", false, "", ""));
    }

    #[test]
    fn added_programs_are_listed() {
        assert!(!is_windows_part("Google Chrome", "Google LLC", false, "", ""));
        assert!(!is_windows_part("Microsoft Visual Studio Code (User)", "Microsoft Corporation", false, "", ""));
        assert!(!is_windows_part("Microsoft 365 Apps for enterprise - en-us", "Microsoft Corporation", false, "", ""));
        assert!(!is_windows_part("Windows Media Player Classic", "Someone Else", false, "", ""));
        assert!(!is_windows_part("7-Zip 24.08 (x64)", "Igor Pavlov", false, "", ""));
        assert!(is_shared("Intel(R) Graphics Driver"));
        assert!(!is_shared("Google Chrome"));
    }

    #[test]
    fn uninstall_commands_split() {
        assert_eq!(split_command(r#""C:\Program Files\App\unins000.exe" /SILENT"#), Some((r"C:\Program Files\App\unins000.exe".into(), "/SILENT".into())));
        assert_eq!(split_command(r"C:\Program Files\7-Zip\Uninstall.exe"), Some((r"C:\Program Files\7-Zip\Uninstall.exe".into(), String::new())));
        assert_eq!(split_command(r"C:\Program Files (x86)\App\uninst.exe /S _?=C:\x"), Some((r"C:\Program Files (x86)\App\uninst.exe".into(), r"/S _?=C:\x".into())));
        assert_eq!(split_command("rundll32.exe shell32.dll,Foo"), Some(("rundll32.exe".into(), "shell32.dll,Foo".into())));
    }

    #[test]
    fn msi_entries_use_remove_mode() {
        let code = "{90160000-008C-0000-1000-0000000FF1CE}";
        // Many packages register "/I", which would open the repair dialog instead.
        let (file, args) = launch_plan(code, &format!("MsiExec.exe /I{}", code), true).unwrap();
        assert!(file.to_lowercase().ends_with(r"\system32\msiexec.exe"));
        assert_eq!(args, format!("/x {}", code));
        assert_eq!(launch_plan("SomeName", &format!("MsiExec.exe /X{}", code), false).unwrap().1, format!("/x {}", code));
        assert!(launch_plan("SomeName", "msiexec.exe /x not-a-code", false).is_none());
        assert_eq!(product_code("{nope}"), None);
    }
}
