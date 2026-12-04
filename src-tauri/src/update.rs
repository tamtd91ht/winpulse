//! Updating the installed build from the source repo it was built from.
//!
//! `pnpm desktop:install` leaves `source-path.txt` beside the executable. With it the app asks
//! the repo's own scripts whether the source has moved on, and runs the build + reinstall.

use serde::{Deserialize, Serialize};
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::Command;

const NO_WINDOW: u32 = 0x0800_0000;
const NEW_CONSOLE: u32 = 0x0000_0010;

#[derive(Serialize, Deserialize, Default)]
#[serde(default)]
pub struct UpdateInfo {
    /// False when this copy was not installed from a repo that is still there.
    pub supported: bool,
    /// Commits on the remote that the repo does not have yet.
    pub behind: u32,
    /// The repo's source differs from what this build was made from.
    pub local: bool,
    /// The remote could not be reached; `behind` is as of the last fetch.
    pub offline: bool,
}

fn install_dir() -> Option<PathBuf> {
    Some(std::env::current_exe().ok()?.parent()?.to_path_buf())
}

/// A script in the repo this copy was installed from.
fn script(name: &str) -> Option<PathBuf> {
    let text = std::fs::read_to_string(install_dir()?.join("source-path.txt")).ok()?;
    let repo = text.trim_start_matches('\u{feff}').trim();
    let path = PathBuf::from(repo).join("scripts").join(name);
    path.exists().then_some(path)
}

fn powershell(script: &PathBuf) -> Command {
    let mut c = Command::new("powershell");
    c.args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File"]).arg(script);
    c
}

#[tauri::command(async)]
pub fn update_check() -> UpdateInfo {
    let (Some(script), Some(dir)) = (script("check-update.ps1"), install_dir()) else {
        return UpdateInfo::default();
    };
    let out = powershell(&script).arg("-InstallDir").arg(dir).creation_flags(NO_WINDOW).output().ok();
    let info = out.and_then(|o| serde_json::from_str::<UpdateInfo>(String::from_utf8_lossy(&o.stdout).trim()).ok());
    match info {
        Some(i) => UpdateInfo { supported: true, ..i },
        None => UpdateInfo::default(),
    }
}

/// Pulls, builds and reinstalls in a console window of its own. The install step stops this
/// process and the script starts the new build, so the app stays usable while it compiles.
#[tauri::command]
pub fn update_apply() -> bool {
    let Some(script) = script("update-desktop.ps1") else { return false };
    powershell(&script).args(["-Pull", "-Relaunch"]).creation_flags(NEW_CONSOLE).spawn().is_ok()
}
