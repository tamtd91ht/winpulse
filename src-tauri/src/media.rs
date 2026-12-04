//! Shrinks pictures, videos and audio into a new, smaller file next to the original.
//!
//! Pictures are re-encoded in-process with the codecs Windows ships. Video and
//! audio go through FFmpeg, which is not bundled: it is fetched once, on request,
//! and runs as a separate low-priority process only while a job is running.
//! Originals are never overwritten or removed here; a result that is not clearly
//! smaller is thrown away.

use serde::Serialize;
use std::io::{BufRead, Read};
use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager, State};

use crate::config::{LogEntry, Shared};
use crate::junk::{fit, Wic};
use crate::sampler::now_ms;

const NO_WINDOW: u32 = 0x0800_0000;
const BELOW_NORMAL: u32 = 0x0000_4000;
const FFMPEG_URL: &str = "https://www.gyan.dev/ffmpeg/builds/ffmpeg-release-essentials.zip";
const FFMPEG_RELEASES: &str = "https://api.github.com/repos/GyanD/codexffmpeg/releases/latest";
const MAX_JOBS: usize = 2000;

const IMAGE: [&str; 8] = ["jpg", "jpeg", "png", "bmp", "tif", "tiff", "heic", "webp"];
const VIDEO: [&str; 13] = ["mp4", "mov", "mkv", "avi", "wmv", "webm", "m4v", "mts", "m2ts", "ts", "flv", "3gp", "mpg"];
const AUDIO: [&str; 10] = ["wav", "flac", "aiff", "aif", "mp3", "m4a", "aac", "ogg", "opus", "wma"];

fn ext(path: &str) -> String {
    Path::new(path).extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default()
}

pub fn kind(path: &str) -> Option<&'static str> {
    let e = ext(path);
    let e = e.as_str();
    if IMAGE.contains(&e) {
        Some("image")
    } else if VIDEO.contains(&e) {
        Some("video")
    } else if AUDIO.contains(&e) {
        Some("audio")
    } else {
        None
    }
}

// ------------------------------------------------------------------ state

#[derive(Serialize, Clone)]
pub struct Job {
    path: String,
    name: String,
    kind: &'static str,
    size: u64,
    /// wait | run | done | skip | fail | stop
    status: &'static str,
    pct: f32,
    out: String,
    out_size: u64,
    /// Why it was skipped or failed, or a remark on a finished job.
    note: String,
    /// The original went to the Recycle Bin afterwards.
    recycled: bool,
}

#[derive(Serialize, Clone, Default)]
pub struct Ffmpeg {
    found: bool,
    /// Installed by this app (and removable by it), as opposed to found on PATH.
    own: bool,
    version: String,
    downloading: bool,
    got: u64,
    total: u64,
    error: String,
}

#[derive(Default)]
pub struct MediaState {
    jobs: Mutex<Vec<Job>>,
    running: AtomicBool,
    paused: AtomicBool,
    cancel: AtomicBool,
    /// This run sends each original to the Recycle Bin as soon as its smaller copy is safely on disk.
    recycle: AtomicBool,
    child: Mutex<Option<std::process::Child>>,
    ff: Mutex<Ffmpeg>,
    ff_busy: AtomicBool,
    /// Working hardware encoder per codec, once tested ("" = none).
    gpu: Mutex<std::collections::HashMap<String, String>>,
    /// Files arrived from Explorer: the window should open on this page.
    focus: AtomicBool,
    last_emit: AtomicU64,
}

type Media = Arc<MediaState>;
type SharedState = Arc<Shared>;

#[derive(Serialize)]
pub struct View {
    jobs: Vec<Job>,
    running: bool,
    paused: bool,
    ffmpeg: Ffmpeg,
    focus: bool,
}

fn changed(app: &AppHandle) {
    let _ = app.emit_to("main", "media-changed", ());
}

impl MediaState {
    /// Adds files (and the media directly inside dropped folders). Returns how many were new.
    pub fn add(&self, paths: &[String]) -> usize {
        let mut files = Vec::new();
        for p in paths {
            let path = Path::new(p);
            if path.is_dir() {
                if let Ok(rd) = std::fs::read_dir(path) {
                    files.extend(rd.flatten().map(|e| e.path()).filter(|f| f.is_file()).map(|f| f.to_string_lossy().to_string()));
                }
            } else {
                files.push(p.clone());
            }
        }
        let mut jobs = self.jobs.lock().unwrap();
        let mut n = 0;
        for f in files {
            let Some(k) = kind(&f) else { continue };
            let Ok(md) = std::fs::metadata(&f) else { continue };
            if !md.is_file() || jobs.len() >= MAX_JOBS || jobs.iter().any(|j| j.path.eq_ignore_ascii_case(&f)) {
                continue;
            }
            jobs.push(Job {
                name: f.rsplit('\\').next().unwrap_or("").to_string(),
                path: f,
                kind: k,
                size: md.len(),
                status: "wait",
                pct: 0.0,
                out: String::new(),
                out_size: 0,
                note: String::new(),
                recycled: false,
            });
            n += 1;
        }
        n
    }
}

// ------------------------------------------------------------------ files from Explorer

fn inbox() -> Option<PathBuf> {
    Some(Path::new(&std::env::var_os("APPDATA")?).join("com.winpulse.desktop").join("compress-inbox.txt"))
}

/// Called by a second launch (`winpulse --compress <file>`): leaves the path for the running app.
pub fn inbox_push(path: &str) {
    use std::io::Write;
    let Some(file) = inbox() else { return };
    let _ = std::fs::create_dir_all(file.parent().unwrap());
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(file) {
        let _ = writeln!(f, "{}", path);
    }
}

/// Takes whatever second launches left. The file is renamed first so nothing written meanwhile is lost.
pub fn inbox_drain(app: &AppHandle) {
    let Some(file) = inbox() else { return };
    let taken = file.with_extension(format!("{}.tmp", now_ms()));
    if std::fs::rename(&file, &taken).is_err() {
        return;
    }
    let text = std::fs::read_to_string(&taken).unwrap_or_default();
    let _ = std::fs::remove_file(&taken);
    let paths: Vec<String> = text.lines().map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).collect();
    if let Some(state) = app.try_state::<Media>() {
        if state.add(&paths) > 0 || !paths.is_empty() {
            state.focus.store(true, Relaxed);
            let _ = app.emit_to("main", "media-open", ());
            changed(app);
        }
    }
}

/// Adds or removes "Compress with WinPulse" on the right-click menu of media files (current user only).
pub fn shell_menu(on: bool, vi: bool) {
    use windows_sys::Win32::System::Registry::{RegDeleteTreeW, RegSetKeyValueW, HKEY_CURRENT_USER, REG_SZ};
    let Ok(exe) = std::env::current_exe() else { return };
    let exe = exe.to_string_lossy().to_string();
    let wide = |s: &str| -> Vec<u16> { s.encode_utf16().chain(std::iter::once(0)).collect() };
    let set = |key: &str, name: Option<&str>, value: &str| unsafe {
        let (k, v) = (wide(key), wide(value));
        let n = name.map(wide);
        RegSetKeyValueW(HKEY_CURRENT_USER, k.as_ptr(), n.as_ref().map(|n| n.as_ptr()).unwrap_or(std::ptr::null()), REG_SZ, v.as_ptr() as *const _, (v.len() * 2) as u32);
    };
    for e in IMAGE.iter().chain(VIDEO.iter()).chain(AUDIO.iter()) {
        let key = format!(r"Software\Classes\SystemFileAssociations\.{}\shell\WinPulse.Compress", e);
        if on {
            set(&key, None, if vi { "Nén bằng WinPulse" } else { "Compress with WinPulse" });
            set(&key, Some("Icon"), &format!("\"{}\",0", exe));
            set(&key, Some("MultiSelectModel"), "Player");
            set(&format!(r"{}\command", key), None, &format!("\"{}\" --compress \"%1\"", exe));
        } else {
            unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, wide(&key).as_ptr()) };
        }
    }
}

// ------------------------------------------------------------------ FFmpeg: find, fetch, remove

fn own_ffmpeg(shared: &Shared) -> PathBuf {
    shared.dir.join("ffmpeg").join("ffmpeg.exe")
}

fn system_tool(name: &str) -> PathBuf {
    let root = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
    Path::new(&root).join("System32").join(name)
}

/// Ties a helper process to this one: if WinPulse quits or is killed, Windows ends the helper too,
/// so no download or encode keeps running (and filling the disk) with nobody watching it.
fn tie(child: &std::process::Child) {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::System::JobObjects::*;
    static JOB: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    let job = *JOB.get_or_init(|| unsafe {
        let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
        let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        SetInformationJobObject(job, JobObjectExtendedLimitInformation, &info as *const _ as *const _, std::mem::size_of_val(&info) as u32);
        job as usize
    });
    unsafe { AssignProcessToJobObject(job as _, child.as_raw_handle() as _) };
}

fn quiet(program: impl AsRef<std::ffi::OsStr>) -> std::process::Command {
    let mut c = std::process::Command::new(program);
    c.creation_flags(NO_WINDOW);
    c
}

fn find_ffmpeg(shared: &Shared) -> Option<(PathBuf, bool)> {
    let own = own_ffmpeg(shared);
    if own.is_file() {
        return Some((own, true));
    }
    let out = quiet(system_tool("where.exe")).arg("ffmpeg.exe").output().ok()?;
    String::from_utf8_lossy(&out.stdout).lines().map(|l| PathBuf::from(l.trim())).find(|p| p.is_file()).map(|p| (p, false))
}

fn refresh_ffmpeg(state: &MediaState, shared: &Shared) {
    if !state.ff.lock().unwrap().downloading {
        let dir = shared.dir.join("ffmpeg");
        let _ = std::fs::remove_file(dir.join("ffmpeg.zip.part"));
        let _ = std::fs::remove_dir_all(dir.join("unpack"));
    }
    let found = find_ffmpeg(shared);
    let version = found
        .as_ref()
        .and_then(|(p, _)| quiet(p).arg("-version").output().ok())
        .map(|o| String::from_utf8_lossy(&o.stdout).lines().next().unwrap_or("").split(" Copyright").next().unwrap_or("").replace("ffmpeg version ", "").split('-').next().unwrap_or("").to_string())
        .unwrap_or_default();
    let mut ff = state.ff.lock().unwrap();
    ff.found = found.is_some();
    ff.own = found.map(|(_, own)| own).unwrap_or(false);
    ff.version = version.chars().take(40).collect();
}

/// Where to fetch the encoder: the publisher's GitHub mirror (fast everywhere, and the release lists
/// each archive's SHA-256), else the publisher's own site. Returns (url, sha256 or "", size or 0).
fn source(curl: &Path) -> (String, String, u64) {
    let api = quiet(curl).args(["-sL", "--fail", "--max-time", "20", "-H", "User-Agent: winpulse", FFMPEG_RELEASES]).output().ok();
    let found = api.and_then(|o| serde_json::from_slice::<serde_json::Value>(&o.stdout).ok()).and_then(|v| {
        let asset = v["assets"].as_array()?.iter().find(|a| a["name"].as_str().is_some_and(|n| n.ends_with("essentials_build.zip")))?;
        let url = asset["browser_download_url"].as_str()?.to_string();
        let sha = asset["digest"].as_str().and_then(|d| d.strip_prefix("sha256:")).unwrap_or("").to_lowercase();
        // Only a GitHub download link is accepted from this answer.
        url.starts_with("https://github.com/GyanD/codexffmpeg/releases/download/").then(|| (url, sha, asset["size"].as_u64().unwrap_or(0)))
    });
    if let Some(found) = found {
        return found;
    }
    let head = quiet(curl).args(["-sIL", "--max-time", "30", FFMPEG_URL]).output().ok();
    let total = head
        .map(|h| String::from_utf8_lossy(&h.stdout).lines().filter_map(|l| l.to_lowercase().strip_prefix("content-length:").and_then(|v| v.trim().parse::<u64>().ok())).last().unwrap_or(0))
        .unwrap_or(0);
    (FFMPEG_URL.to_string(), String::new(), total)
}

fn download(app: &AppHandle, state: &MediaState, shared: &Shared) -> Result<(), &'static str> {
    let dir = shared.dir.join("ffmpeg");
    std::fs::create_dir_all(&dir).map_err(|_| "write")?;
    let zip = dir.join("ffmpeg.zip.part");
    let _ = std::fs::remove_file(&zip);
    let curl = system_tool("curl.exe");
    let (url, mut want, total) = source(&curl);
    state.ff.lock().unwrap().total = total;
    let mut child = quiet(&curl).args(["-sL", "--fail", "--retry", "2", "-o"]).arg(&zip).arg(&url).spawn().map_err(|_| "network")?;
    tie(&child);
    let status = loop {
        if let Ok(Some(s)) = child.try_wait() {
            break s;
        }
        if state.cancel_download() {
            let _ = child.kill();
            let _ = child.wait();
            let _ = std::fs::remove_file(&zip);
            return Err("cancelled");
        }
        state.ff.lock().unwrap().got = std::fs::metadata(&zip).map(|m| m.len()).unwrap_or(0);
        changed(app);
        std::thread::sleep(Duration::from_millis(400));
    };
    if !status.success() {
        let _ = std::fs::remove_file(&zip);
        return Err("network");
    }
    // The publisher lists the SHA-256 of the archive next to it: a damaged download stops here.
    if want.is_empty() {
        let listed = quiet(&curl).args(["-sL", "--fail", "--max-time", "30", &format!("{}.sha256", url)]).output().ok();
        want = listed.map(|o| String::from_utf8_lossy(&o.stdout).trim().to_lowercase()).unwrap_or_default();
    }
    let got = quiet(system_tool("certutil.exe")).arg("-hashfile").arg(&zip).arg("SHA256").output().ok();
    let got = got.map(|o| String::from_utf8_lossy(&o.stdout).lines().nth(1).unwrap_or("").replace(' ', "").trim().to_lowercase()).unwrap_or_default();
    if want.len() != 64 || want != got {
        let _ = std::fs::remove_file(&zip);
        return Err("checksum");
    }
    // Only the encoder itself is kept: the rest of the package would triple the footprint.
    let unpack = dir.join("unpack");
    let _ = std::fs::remove_dir_all(&unpack);
    std::fs::create_dir_all(&unpack).map_err(|_| "write")?;
    let ok = quiet(system_tool("tar.exe")).arg("-xf").arg(&zip).arg("-C").arg(&unpack).args(["--strip-components", "2", "*/bin/ffmpeg.exe"]).status().map(|s| s.success()).unwrap_or(false);
    let _ = std::fs::remove_file(&zip);
    let exe = unpack.join("ffmpeg.exe");
    if !ok || !exe.is_file() {
        let _ = std::fs::remove_dir_all(&unpack);
        return Err("unpack");
    }
    let _ = std::fs::remove_file(dir.join("ffmpeg.exe"));
    let moved = std::fs::rename(&exe, dir.join("ffmpeg.exe")).is_ok();
    let _ = std::fs::remove_dir_all(&unpack);
    if moved {
        Ok(())
    } else {
        Err("write")
    }
}

impl MediaState {
    fn cancel_download(&self) -> bool {
        !self.ff.lock().unwrap().downloading
    }
}

#[tauri::command]
pub fn ffmpeg_install(app: AppHandle, state: State<'_, Media>, shared: State<'_, SharedState>) -> Result<(), String> {
    if state.ff_busy.swap(true, Relaxed) {
        return Err("busy".into());
    }
    {
        let mut ff = state.ff.lock().unwrap();
        *ff = Ffmpeg { downloading: true, ..ff.clone() };
        ff.error.clear();
        ff.got = 0;
    }
    let (state, shared) = (state.inner().clone(), shared.inner().clone());
    std::thread::spawn(move || {
        let res = download(&app, &state, &shared);
        {
            let mut ff = state.ff.lock().unwrap();
            ff.downloading = false;
            ff.error = match res {
                Err(e) if e != "cancelled" => e.to_string(),
                _ => String::new(),
            };
        }
        refresh_ffmpeg(&state, &shared);
        state.ff_busy.store(false, Relaxed);
        changed(&app);
    });
    Ok(())
}

/// Stops a download in progress, or removes the copy this app installed.
#[tauri::command]
pub fn ffmpeg_remove(app: AppHandle, state: State<'_, Media>, shared: State<'_, SharedState>) -> Result<(), String> {
    if state.running.load(Relaxed) {
        return Err("busy".into());
    }
    let downloading = state.ff.lock().unwrap().downloading;
    if downloading {
        state.ff.lock().unwrap().downloading = false;
    } else {
        let _ = std::fs::remove_dir_all(shared.dir.join("ffmpeg"));
        state.gpu.lock().unwrap().clear();
        refresh_ffmpeg(&state, &shared);
    }
    changed(&app);
    Ok(())
}

// ------------------------------------------------------------------ probing

#[derive(Default, Debug, PartialEq)]
struct Probe {
    dur: f64,
    kbps: u64,
    w: u32,
    h: u32,
    ten_bit: bool,
    video: bool,
    audio: bool,
    acodec: String,
    akbps: u64,
}

fn parse_probe(text: &str) -> Probe {
    let mut p = Probe::default();
    for line in text.lines() {
        let l = line.trim();
        if let Some(rest) = l.strip_prefix("Duration:") {
            let t = rest.trim().split(',').next().unwrap_or("");
            let parts: Vec<f64> = t.split(':').filter_map(|x| x.trim().parse().ok()).collect();
            if parts.len() == 3 {
                p.dur = parts[0] * 3600.0 + parts[1] * 60.0 + parts[2];
            }
            if let Some(b) = rest.split("bitrate:").nth(1) {
                p.kbps = b.trim().split(' ').next().and_then(|x| x.parse().ok()).unwrap_or(0);
            }
        } else if l.starts_with("Stream #") {
            let kbps = |s: &str| -> u64 {
                // "128 kb/s" may be followed by "(default)".
                s.split(',').filter_map(|f| f.split(" kb/s").next().filter(|_| f.contains(" kb/s")).and_then(|n| n.trim().parse().ok())).next().unwrap_or(0)
            };
            if let Some(v) = l.split("Video: ").nth(1) {
                if p.video || v.contains("attached pic") {
                    continue;
                }
                for field in v.split(',') {
                    let f = field.trim().split(' ').next().unwrap_or("");
                    if let Some((a, b)) = f.split_once('x') {
                        if let (Ok(w), Ok(h)) = (a.parse::<u32>(), b.parse::<u32>()) {
                            if w >= 16 && h >= 16 {
                                p.w = w;
                                p.h = h;
                                break;
                            }
                        }
                    }
                }
                p.video = p.w > 0;
                p.ten_bit = v.contains("p10le") || v.contains("p10be") || v.contains("p010");
            } else if let Some(a) = l.split("Audio: ").nth(1) {
                if !p.audio {
                    p.audio = true;
                    p.acodec = a.split([' ', ',']).next().unwrap_or("").to_string();
                    p.akbps = kbps(a);
                }
            }
        }
    }
    p
}

fn probe(ffmpeg: &Path, file: &str) -> Probe {
    let out = quiet(ffmpeg).args(["-hide_banner", "-i", file]).output();
    out.map(|o| parse_probe(&String::from_utf8_lossy(&o.stderr))).unwrap_or_default()
}

// ------------------------------------------------------------------ deciding what to do

#[derive(Clone)]
struct Opts {
    small: bool,
    hevc: bool,
    /// eco | fast | gpu
    engine: String,
    /// mp3 | m4a | flac
    audio: String,
    vi: bool,
}

#[derive(Debug, PartialEq)]
enum Plan {
    Skip(&'static str),
    Go { args: Vec<String>, ext: &'static str, note: &'static str },
}

fn cores() -> usize {
    std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4)
}

fn s(v: &[&str]) -> Vec<String> {
    v.iter().map(|x| x.to_string()).collect()
}

/// Video: same picture, modern settings; "small" also steps the resolution down once.
fn plan_video(p: &Probe, o: &Opts, gpu: &str) -> Plan {
    if !p.video || p.dur <= 0.0 {
        return Plan::Skip("unreadable");
    }
    let long = p.w.max(p.h);
    let cap = match (o.small, long > 1920) {
        (true, true) => 1920,
        (true, false) => 1280,
        (false, _) => 0,
    };
    let scaled = cap > 0 && long > cap;
    // Already at a bitrate a careful encode would produce: nothing to win, quality to lose.
    let (ow, oh) = if scaled { (p.w as u64 * cap as u64 / long as u64, p.h as u64 * cap as u64 / long as u64) } else { (p.w as u64, p.h as u64) };
    let lean = ow * oh * 12 / 10_000;
    if p.kbps > 0 && p.kbps < lean {
        return Plan::Skip("already");
    }
    // 10-bit (HDR) only survives in HEVC; squeezing it into 8-bit H.264 would wash the colours out.
    let hevc = o.hevc || p.ten_bit;
    let mut a = s(&["-map", "0:v:0", "-map", "0:a?", "-sn", "-dn", "-map_metadata", "0"]);
    let filter = if scaled {
        format!("scale=w='min({c},iw)':h='min({c},ih)':force_original_aspect_ratio=decrease:force_divisible_by=2", c = cap)
    } else {
        "scale=trunc(iw/2)*2:trunc(ih/2)*2".to_string()
    };
    a.extend(["-vf".to_string(), filter]);
    let q = match (hevc, o.small) {
        (false, false) => 23,
        (false, true) => 25,
        (true, false) => 26,
        (true, true) => 28,
    };
    let depth = if p.ten_bit { "yuv420p10le" } else { "yuv420p" };
    let mut note = if p.ten_bit && !o.hevc { "hdr_hevc" } else { "" };
    if !gpu.is_empty() {
        let hw = if p.ten_bit { "p010le" } else { "nv12" };
        let gq = (q + 2).to_string();
        a.extend(s(&["-c:v", gpu, "-pix_fmt", hw]));
        if gpu.ends_with("nvenc") {
            a.extend(s(&["-preset", "p5", "-rc", "vbr", "-cq", &gq, "-b:v", "0"]));
        } else if gpu.ends_with("qsv") {
            a.extend(s(&["-preset", "medium", "-global_quality", &gq]));
        } else {
            a.extend(s(&["-quality", "balanced", "-rc", "cqp", "-qp_i", &gq, "-qp_p", &gq]));
        }
    } else {
        if o.engine == "gpu" {
            note = "gpu_fallback";
        }
        let threads = if o.engine == "fast" { 0 } else { (cores() / 2).max(2) };
        if hevc {
            a.extend(s(&["-c:v", "libx265", "-preset", "medium", "-crf", &q.to_string(), "-pix_fmt", depth]));
            let pools = if threads > 0 { format!("log-level=error:pools={}", threads) } else { "log-level=error".to_string() };
            a.extend(["-x265-params".to_string(), pools]);
        } else {
            a.extend(s(&["-c:v", "libx264", "-preset", "medium", "-crf", &q.to_string(), "-pix_fmt", depth]));
            if threads > 0 {
                a.extend(["-threads".to_string(), threads.to_string()]);
            }
        }
    }
    if hevc {
        a.extend(s(&["-tag:v", "hvc1"])); // or Apple players refuse the file
    }
    // Sound that is already lean AAC is carried over untouched.
    if p.acodec == "aac" && p.akbps > 0 && p.akbps <= 192 {
        a.extend(s(&["-c:a", "copy"]));
    } else {
        a.extend(s(&["-c:a", "aac", "-b:a", if o.small { "112k" } else { "144k" }]));
    }
    a.extend(s(&["-movflags", "+faststart", "-f", "mp4"]));
    Plan::Go { args: a, ext: "mp4", note }
}

fn plan_audio(p: &Probe, o: &Opts, src_ext: &str) -> Plan {
    if !p.audio || p.dur <= 0.0 {
        return Plan::Skip("unreadable");
    }
    let lossless = matches!(src_ext, "wav" | "aiff" | "aif" | "flac");
    if o.audio == "flac" {
        // Lossless only makes sense from an uncompressed source.
        return if matches!(src_ext, "wav" | "aiff" | "aif") {
            Plan::Go { args: s(&["-map", "0:a:0", "-vn", "-map_metadata", "0", "-c:a", "flac", "-compression_level", "8", "-f", "flac"]), ext: "flac", note: "lossless" }
        } else {
            Plan::Skip(if lossless { "already" } else { "lossy_source" })
        };
    }
    // Re-encoding lossy audio costs quality every time; only worth it when the source is lavish.
    if !lossless && p.akbps.max(if p.video { 0 } else { p.kbps }) <= 224 {
        return Plan::Skip("already");
    }
    if o.audio == "m4a" {
        let rate = if o.small { "128k" } else { "192k" };
        Plan::Go { args: s(&["-map", "0:a:0", "-vn", "-map_metadata", "0", "-c:a", "aac", "-b:a", rate, "-movflags", "+faststart", "-f", "ipod"]), ext: "m4a", note: "" }
    } else {
        let q = if o.small { "4" } else { "2" };
        Plan::Go {
            // Cover art, when there is one, rides along.
            args: s(&["-map", "0:a:0", "-map", "0:v?", "-c:v", "copy", "-map_metadata", "0", "-id3v2_version", "3", "-c:a", "libmp3lame", "-q:a", q, "-f", "mp3"]),
            ext: "mp3",
            note: "",
        }
    }
}

// ------------------------------------------------------------------ doing it

struct Outcome {
    status: &'static str,
    out: String,
    out_size: u64,
    note: String,
}

impl Outcome {
    fn skip(why: &str) -> Outcome {
        Outcome { status: "skip", out: String::new(), out_size: 0, note: why.to_string() }
    }
    fn fail(why: &str) -> Outcome {
        Outcome { status: "fail", out: String::new(), out_size: 0, note: why.to_string() }
    }
}

/// `<folder>\<name> (nén).<ext>`, numbered when taken: an existing file is never replaced.
fn target(src: &Path, ext: &str, vi: bool) -> PathBuf {
    let dir = src.parent().unwrap_or(Path::new("."));
    let stem = src.file_stem().map(|x| x.to_string_lossy().to_string()).unwrap_or_default();
    let tag = if vi { "nén" } else { "small" };
    let mut t = dir.join(format!("{} ({}).{}", stem, tag, ext));
    let mut n = 2;
    while t.exists() {
        t = dir.join(format!("{} ({} {}).{}", stem, tag, n, ext));
        n += 1;
    }
    t
}

/// Keeps a result only when it is clearly smaller, and gives it the original's date.
fn settle(src: &Path, tmp: &Path, ext: &str, vi: bool, size: u64, note: &str) -> Outcome {
    let out_size = std::fs::metadata(tmp).map(|m| m.len()).unwrap_or(0);
    if out_size == 0 {
        let _ = std::fs::remove_file(tmp);
        return Outcome::fail("encode");
    }
    if out_size as f64 > size as f64 * 0.9 {
        let _ = std::fs::remove_file(tmp);
        return Outcome::skip("nogain");
    }
    let dest = target(src, ext, vi);
    if std::fs::rename(tmp, &dest).is_err() {
        let _ = std::fs::remove_file(tmp);
        return Outcome::fail("write");
    }
    if let (Ok(md), Ok(f)) = (std::fs::metadata(src), std::fs::OpenOptions::new().write(true).open(&dest)) {
        if let Ok(t) = md.modified() {
            let _ = f.set_modified(t);
        }
    }
    Outcome { status: "done", out: dest.to_string_lossy().to_string(), out_size, note: note.to_string() }
}

fn temp_for(src: &Path, ext: &str) -> PathBuf {
    let dir = src.parent().unwrap_or(Path::new("."));
    dir.join(format!(".winpulse-{}-{}.{}", std::process::id(), now_ms(), ext))
}

fn image(path: &str, size: u64, o: &Opts) -> Outcome {
    let e = ext(path);
    if matches!(e.as_str(), "heic" | "webp") {
        return Outcome::skip("efficient");
    }
    let Some(wic) = Wic::new() else { return Outcome::fail("wic") };
    let Ok((frame, w, h)) = wic.frame(path) else { return Outcome::skip("unreadable") };
    let Ok(px) = wic.pixels(&frame, 64, 64) else { return Outcome::skip("unreadable") };
    if px.chunks_exact(4).any(|p| p[3] < 250) {
        return Outcome::skip("alpha"); // JPEG has no transparency
    }
    let (tw, th) = fit(w, h, if o.small { 1920 } else { 2560 });
    let jpeg = matches!(e.as_str(), "jpg" | "jpeg");
    let src = Path::new(path);
    if !jpeg {
        // Few distinct colours means drawings, text, screenshots: JPEG would smear them.
        let mut colours: Vec<u32> = px.chunks_exact(4).map(|p| (p[0] as u32 >> 2) | (p[1] as u32 >> 2) << 6 | (p[2] as u32 >> 2) << 12).collect();
        colours.sort_unstable();
        colours.dedup();
        if colours.len() < 900 {
            if e == "png" {
                return Outcome::skip("graphic");
            }
            // Uncompressed formats still shrink a lot as lossless PNG.
            let tmp = temp_for(src, "png");
            return match wic.save_png(&frame, w, h, &tmp) {
                Ok(()) => settle(src, &tmp, "png", o.vi, size, "lossless"),
                Err(_) => {
                    let _ = std::fs::remove_file(&tmp);
                    Outcome::fail("encode")
                }
            };
        }
    } else if (tw, th) == (w, h) && (size as f64) / (w as f64 * h as f64) < if o.small { 0.20 } else { 0.28 } {
        return Outcome::skip("already");
    }
    // A fresh decoder: after the small sampling read above, the JPEG decoder refuses a metadata copy.
    let Ok((frame, _, _)) = wic.frame(path) else { return Outcome::skip("unreadable") };
    let tmp = temp_for(src, "jpg");
    match wic.save_jpeg(&frame, tw, th, &tmp, Some(if o.small { 0.74 } else { 0.82 }), jpeg) {
        Ok(()) => settle(src, &tmp, "jpg", o.vi, size, if (tw, th) != (w, h) { "resized" } else { "" }),
        Err(_) => {
            let _ = std::fs::remove_file(&tmp);
            Outcome::fail("encode")
        }
    }
}

/// Tries each hardware encoder once with a tiny clip; drivers lie, an actual encode does not.
fn gpu_encoder(state: &MediaState, ffmpeg: &Path, hevc: bool) -> String {
    let codec = if hevc { "hevc" } else { "h264" };
    if let Some(found) = state.gpu.lock().unwrap().get(codec) {
        return found.clone();
    }
    let mut found = String::new();
    for hw in ["nvenc", "qsv", "amf"] {
        let name = format!("{}_{}", codec, hw);
        let child = quiet(ffmpeg)
            .args(["-hide_banner", "-nostdin", "-v", "error", "-f", "lavfi", "-i", "color=c=black:s=320x240:r=30:d=0.2", "-c:v", &name, "-pix_fmt", "nv12", "-f", "null", "-"])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn();
        let Ok(mut child) = child else { continue };
        tie(&child);
        // A driver that is not there can take its time to say so: no more than a few seconds each.
        let began = std::time::Instant::now();
        let ok = loop {
            match child.try_wait() {
                Ok(Some(s)) => break s.success(),
                Ok(None) if began.elapsed() < Duration::from_secs(6) && !state.cancel.load(Relaxed) => std::thread::sleep(Duration::from_millis(50)),
                _ => {
                    let _ = child.kill();
                    let _ = child.wait();
                    break false;
                }
            }
        };
        if state.cancel.load(Relaxed) {
            return String::new(); // interrupted: nothing learnt, ask again next time
        }
        if ok {
            found = name;
            break;
        }
    }
    state.gpu.lock().unwrap().insert(codec.to_string(), found.clone());
    found
}

fn encode(state: &MediaState, ffmpeg: &Path, path: &str, tmp: &Path, args: &[String], dur: f64, on_pct: &dyn Fn(f32)) -> Result<(), String> {
    let mut cmd = std::process::Command::new(ffmpeg);
    cmd.creation_flags(NO_WINDOW | BELOW_NORMAL)
        .args(["-hide_banner", "-nostdin", "-y", "-v", "error", "-i", path])
        .args(args)
        .args(["-progress", "pipe:1", "-nostats"])
        .arg(tmp)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    let mut child = cmd.spawn().map_err(|_| "encode".to_string())?;
    tie(&child);
    let stdout = child.stdout.take().ok_or("encode")?;
    let mut stderr = child.stderr.take().ok_or("encode")?;
    *state.child.lock().unwrap() = Some(child);
    // Stop may have been pressed while this was being prepared, before there was anything to end.
    if state.cancel.load(Relaxed) {
        if let Some(c) = state.child.lock().unwrap().as_mut() {
            let _ = c.kill();
        }
    }
    let errors = std::thread::spawn(move || {
        let mut text = String::new();
        let _ = stderr.read_to_string(&mut text);
        text
    });
    for line in std::io::BufReader::new(stdout).lines().map_while(Result::ok) {
        if let Some(us) = line.strip_prefix("out_time_us=").or(line.strip_prefix("out_time_ms=")).and_then(|v| v.trim().parse::<f64>().ok()) {
            on_pct(((us / 1_000_000.0 / dur) * 100.0).clamp(0.0, 99.5) as f32);
        }
    }
    let status = state.child.lock().unwrap().take().and_then(|mut c| c.wait().ok());
    let text = errors.join().unwrap_or_default();
    if state.cancel.load(Relaxed) {
        return Err("stopped".into());
    }
    match status {
        Some(s) if s.success() => Ok(()),
        _ => Err(text.lines().last().unwrap_or("encode").chars().take(200).collect()),
    }
}

fn av(state: &MediaState, ffmpeg: Option<&Path>, job: &Job, o: &Opts, on_pct: &dyn Fn(f32)) -> Outcome {
    let Some(ffmpeg) = ffmpeg else { return Outcome::skip("no_ffmpeg") };
    let p = probe(ffmpeg, &job.path);
    let plan = if job.kind == "video" {
        let hevc = o.hevc || p.ten_bit;
        let gpu = if o.engine == "gpu" { gpu_encoder(state, ffmpeg, hevc) } else { String::new() };
        plan_video(&p, o, &gpu)
    } else {
        plan_audio(&p, o, &ext(&job.path))
    };
    let (args, out_ext, note) = match plan {
        Plan::Skip(why) => return Outcome::skip(why),
        Plan::Go { args, ext, note } => (args, ext, note),
    };
    if state.cancel.load(Relaxed) {
        return Outcome { status: "stop", out: String::new(), out_size: 0, note: String::new() };
    }
    let src = Path::new(&job.path);
    let tmp = temp_for(src, out_ext);
    if let Err(e) = encode(state, ffmpeg, &job.path, &tmp, &args, p.dur, on_pct) {
        let _ = std::fs::remove_file(&tmp);
        return if e == "stopped" { Outcome { status: "stop", out: String::new(), out_size: 0, note: String::new() } } else { Outcome::fail(&e) };
    }
    // A result that is not as long as the source is not a result.
    let got = probe(ffmpeg, &tmp.to_string_lossy()).dur;
    if (got - p.dur).abs() > (p.dur * 0.02).max(1.0) {
        let _ = std::fs::remove_file(&tmp);
        return Outcome::fail("verify");
    }
    settle(src, &tmp, out_ext, o.vi, job.size, note)
}

/// Sends an original to the Recycle Bin, but only while its smaller copy is on disk at the size it was written.
fn recycle_original(path: &str, out: &str, out_size: u64) -> bool {
    let intact = out_size > 0 && std::fs::metadata(out).map(|m| m.len() == out_size).unwrap_or(false);
    intact && Path::new(path).is_file() && crate::junk::recycle(path)
}

fn run_all(app: &AppHandle, state: &MediaState, shared: &Shared) {
    let o = {
        let s = shared.settings.lock().unwrap();
        Opts { small: s.media_level == "small", hevc: s.media_vcodec == "hevc", engine: s.media_engine.clone(), audio: s.media_audio.clone(), vi: s.language == "vi" }
    };
    let ffmpeg = find_ffmpeg(shared).map(|(p, _)| p);
    crate::disk::low_priority();
    let (mut saved, mut done) = (0u64, 0usize);
    loop {
        if state.cancel.load(Relaxed) {
            break;
        }
        let next = {
            let mut jobs = state.jobs.lock().unwrap();
            let i = jobs.iter().position(|j| j.status == "wait");
            if let Some(i) = i {
                jobs[i].status = "run";
                jobs[i].pct = 0.0;
            }
            i.map(|i| (i, jobs[i].clone()))
        };
        let Some((index, job)) = next else { break };
        changed(app);
        let on_pct = |pct: f32| {
            if let Some(j) = state.jobs.lock().unwrap().iter_mut().find(|j| j.path == job.path) {
                j.pct = pct;
            }
            // At most a few refreshes a second, however chatty the encoder is.
            let now = now_ms() as u64;
            if now.saturating_sub(state.last_emit.load(Relaxed)) > 300 {
                state.last_emit.store(now, Relaxed);
                changed(app);
            }
        };
        let r = if !Path::new(&job.path).is_file() {
            Outcome::fail("gone")
        } else if job.kind == "image" {
            image(&job.path, job.size, &o)
        } else {
            av(state, ffmpeg.as_deref(), &job, &o, &on_pct)
        };
        // Asked for at the start of this run: the original goes once its copy is verified and in place.
        let recycled = r.status == "done" && state.recycle.load(Relaxed) && recycle_original(&job.path, &r.out, r.out_size);
        let mut jobs = state.jobs.lock().unwrap();
        // The list may have been edited while this one was running.
        if let Some(j) = jobs.get_mut(index).filter(|j| j.path == job.path) {
            // A stopped job goes back in the queue for next time.
            j.status = if r.status == "stop" { "wait" } else { r.status };
            j.pct = if r.status == "done" { 100.0 } else { 0.0 };
            j.out = r.out;
            j.out_size = r.out_size;
            j.note = r.note;
            j.recycled = recycled;
            if r.status == "done" {
                saved += job.size.saturating_sub(j.out_size);
                done += 1;
            }
        }
        drop(jobs);
        changed(app);
    }
    crate::disk::normal_priority();
    state.running.store(false, Relaxed);
    state.paused.store(false, Relaxed);
    let stopped = state.cancel.swap(false, Relaxed);
    if done > 0 {
        let name = if o.vi { format!("nén {} tệp", done) } else { format!("compressed {} files", done) };
        shared.add_log(&[LogEntry { t: now_ms(), rule: String::new(), name: name.clone(), pid: 0, action: "clean".into(), ok: true, detail: format!("freed:{}", saved), auto: false }]);
        let _ = app.emit("log-changed", ());
    }
    // Nobody is looking: say it is finished.
    if !stopped && app.get_webview_window("main").map(|w| !w.is_focused().unwrap_or(false)).unwrap_or(true) {
        use tauri_plugin_notification::NotificationExt;
        let mb = saved as f64 / 1_048_576.0;
        let body = if o.vi { format!("Đã nén xong {} tệp, tiết kiệm {:.0} MB.", done, mb) } else { format!("Compressed {} files, saved {:.0} MB.", done, mb) };
        let _ = app.notification().builder().title("WinPulse").body(body).show();
    }
    changed(app);
}

// ------------------------------------------------------------------ commands

#[tauri::command(async)]
pub fn media_state(state: State<'_, Media>, shared: State<'_, SharedState>) -> View {
    if !state.ff.lock().unwrap().downloading && !state.running.load(Relaxed) {
        refresh_ffmpeg(&state, &shared);
    }
    View {
        jobs: state.jobs.lock().unwrap().clone(),
        running: state.running.load(Relaxed),
        paused: state.paused.load(Relaxed),
        ffmpeg: state.ff.lock().unwrap().clone(),
        focus: state.focus.swap(false, Relaxed),
    }
}

#[tauri::command]
pub async fn media_pick(app: AppHandle, state: State<'_, Media>) -> Result<usize, String> {
    use tauri_plugin_dialog::DialogExt;
    let all: Vec<&str> = IMAGE.iter().chain(VIDEO.iter()).chain(AUDIO.iter()).copied().collect();
    let picked = app.dialog().file().add_filter("Media", &all).add_filter("Image", &IMAGE).add_filter("Video", &VIDEO).add_filter("Audio", &AUDIO).blocking_pick_files();
    let paths: Vec<String> = picked.unwrap_or_default().into_iter().filter_map(|p| p.into_path().ok()).map(|p| p.to_string_lossy().to_string()).collect();
    let n = state.add(&paths);
    changed(&app);
    Ok(n)
}

#[tauri::command]
pub fn media_add(paths: Vec<String>, app: AppHandle, state: State<'_, Media>) -> usize {
    let n = state.add(&paths);
    changed(&app);
    n
}

/// Removes one entry, or with no index everything that is not being worked on.
#[tauri::command]
pub fn media_remove(path: Option<String>, app: AppHandle, state: State<'_, Media>) {
    state.jobs.lock().unwrap().retain(|j| j.status == "run" || path.as_ref().map(|p| &j.path != p).unwrap_or(false));
    changed(&app);
}

#[tauri::command]
pub fn media_start(recycle: bool, app: AppHandle, state: State<'_, Media>, shared: State<'_, SharedState>) -> Result<(), String> {
    if state.running.swap(true, Relaxed) {
        return Err("busy".into());
    }
    state.recycle.store(recycle, Relaxed);
    state.cancel.store(false, Relaxed);
    // Whatever failed or was skipped last time gets another go with the current settings.
    for j in state.jobs.lock().unwrap().iter_mut().filter(|j| matches!(j.status, "skip" | "fail" | "stop")) {
        j.status = "wait";
        j.note.clear();
    }
    let (state, shared) = (state.inner().clone(), shared.inner().clone());
    let spawned = std::thread::Builder::new().name("media".into()).spawn({
        let state = state.clone();
        move || run_all(&app, &state, &shared)
    });
    if spawned.is_err() {
        state.running.store(false, Relaxed);
        return Err("spawn".into());
    }
    Ok(())
}

fn freeze(state: &MediaState, on: bool) {
    if let Some(c) = state.child.lock().unwrap().as_ref() {
        unsafe {
            let h = c.as_raw_handle() as windows_sys::Win32::Foundation::HANDLE;
            if on {
                crate::procinfo::NtSuspendProcess(h);
            } else {
                crate::procinfo::NtResumeProcess(h);
            }
        }
    }
}

#[tauri::command]
pub fn media_pause(on: bool, app: AppHandle, state: State<'_, Media>) {
    if state.running.load(Relaxed) && state.paused.swap(on, Relaxed) != on {
        freeze(&state, on);
    }
    changed(&app);
}

#[tauri::command]
pub fn media_cancel(app: AppHandle, state: State<'_, Media>) {
    if !state.running.load(Relaxed) {
        return;
    }
    state.cancel.store(true, Relaxed);
    if let Some(c) = state.child.lock().unwrap().as_mut() {
        let _ = c.kill();
    }
    state.paused.store(false, Relaxed);
    changed(&app);
}

/// Sends the originals of finished jobs to the Recycle Bin, once the smaller copy is confirmed on disk.
#[tauri::command(async)]
pub fn media_recycle(app: AppHandle, state: State<'_, Media>) -> usize {
    let todo: Vec<(String, String, u64)> =
        state.jobs.lock().unwrap().iter().filter(|j| j.status == "done" && !j.recycled).map(|j| (j.path.clone(), j.out.clone(), j.out_size)).collect();
    let mut n = 0;
    for (path, out, out_size) in todo {
        if recycle_original(&path, &out, out_size) {
            if let Some(j) = state.jobs.lock().unwrap().iter_mut().find(|j| j.path == path) {
                j.recycled = true;
            }
            n += 1;
        }
    }
    changed(&app);
    n
}

#[tauri::command]
pub fn shell_menu_set(on: bool, shared: State<'_, SharedState>) {
    let vi = {
        let mut s = shared.settings.lock().unwrap();
        s.shell_menu = on;
        s.language == "vi"
    };
    shared.save_settings();
    shell_menu(on, vi);
}

#[cfg(test)]
mod tests {
    use super::*;

    const PHONE: &str = "Input #0, mov,mp4,m4a,3gp,3g2,mj2, from 'a.mp4':\n  Duration: 00:01:02.50, start: 0.000000, bitrate: 17250 kb/s\n  Stream #0:0[0x1](und): Video: h264 (High) (avc1 / 0x31637661), yuv420p(tv, bt709, progressive), 1920x1080, 17000 kb/s, 30 fps, 30 tbr, 90k tbn (default)\n  Stream #0:1[0x2](und): Audio: aac (LC) (mp4a / 0x6134706D), 48000 Hz, stereo, fltp, 128 kb/s (default)\n";

    fn opts(small: bool, engine: &str, audio: &str) -> Opts {
        Opts { small, hevc: false, engine: engine.into(), audio: audio.into(), vi: true }
    }

    fn args(p: Plan) -> String {
        match p {
            Plan::Go { args, .. } => args.join(" "),
            Plan::Skip(why) => format!("SKIP {}", why),
        }
    }

    #[test]
    fn probe_output_is_understood() {
        let p = parse_probe(PHONE);
        assert_eq!((p.dur, p.kbps, p.w, p.h, p.ten_bit), (62.5, 17250, 1920, 1080, false));
        assert_eq!((p.video, p.audio, p.acodec.as_str(), p.akbps), (true, true, "aac", 128));
        let wav = parse_probe("  Duration: 00:03:00.00, bitrate: 1411 kb/s\n  Stream #0:0: Audio: pcm_s16le ([1][0][0][0] / 0x0001), 44100 Hz, 2 channels, s16, 1411 kb/s\n");
        assert_eq!((wav.video, wav.audio, wav.acodec.as_str(), wav.akbps, wav.dur), (false, true, "pcm_s16le", 1411, 180.0));
        let art = parse_probe("  Duration: 00:03:00.00, bitrate: 320 kb/s\n  Stream #0:0: Audio: mp3, 44100 Hz, stereo, fltp, 320 kb/s\n  Stream #0:1: Video: mjpeg, yuvj420p, 600x600, 90k tbr (attached pic)\n");
        assert!(!art.video && art.audio);
        let hdr = parse_probe("  Duration: 00:00:10.00, bitrate: 50000 kb/s\n  Stream #0:0: Video: hevc (Main 10), yuv420p10le(tv, bt2020nc/bt2020/arib-std-b67), 3840x2160, 49000 kb/s, 30 fps\n");
        assert!(hdr.ten_bit && hdr.w == 3840);
    }

    #[test]
    fn video_plans_follow_the_options() {
        let p = parse_probe(PHONE);
        let a = args(plan_video(&p, &opts(false, "fast", "mp3"), ""));
        assert!(a.contains("-c:v libx264") && a.contains("-crf 23") && a.contains("-c:a copy") && !a.contains("-threads") && !a.contains("min(1280"));
        let a = args(plan_video(&p, &opts(true, "eco", "mp3"), ""));
        assert!(a.contains("min(1280,iw)") && a.contains("-crf 25") && a.contains("-threads"));
        let a = args(plan_video(&p, &opts(false, "gpu", "mp3"), "h264_qsv"));
        assert!(a.contains("-c:v h264_qsv") && a.contains("-global_quality 25") && !a.contains("libx264"));
        assert!(matches!(plan_video(&p, &opts(false, "gpu", "mp3"), ""), Plan::Go { note: "gpu_fallback", .. }));
        // Already lean for its size: left alone. HDR: forced to HEVC so the colours survive.
        let lean = Probe { kbps: 1800, ..parse_probe(PHONE) };
        assert_eq!(plan_video(&lean, &opts(false, "eco", "mp3"), ""), Plan::Skip("already"));
        let hdr = Probe { ten_bit: true, ..parse_probe(PHONE) };
        let a = args(plan_video(&hdr, &opts(false, "fast", "mp3"), ""));
        assert!(a.contains("libx265") && a.contains("yuv420p10le") && a.contains("hvc1"));
    }

    #[test]
    fn audio_plans_avoid_pointless_reencodes() {
        let wav = Probe { audio: true, dur: 60.0, akbps: 1411, kbps: 1411, acodec: "pcm_s16le".into(), ..Default::default() };
        assert!(args(plan_audio(&wav, &opts(false, "eco", "mp3"), "wav")).contains("libmp3lame -q:a 2"));
        assert!(args(plan_audio(&wav, &opts(false, "eco", "flac"), "wav")).contains("-c:a flac"));
        assert!(args(plan_audio(&wav, &opts(true, "eco", "m4a"), "wav")).contains("-b:a 128k"));
        let mp3 = Probe { audio: true, dur: 60.0, akbps: 192, kbps: 192, acodec: "mp3".into(), ..Default::default() };
        assert_eq!(plan_audio(&mp3, &opts(false, "eco", "mp3"), "mp3"), Plan::Skip("already"));
        assert_eq!(plan_audio(&mp3, &opts(false, "eco", "flac"), "mp3"), Plan::Skip("lossy_source"));
        let fat = Probe { akbps: 320, kbps: 320, ..mp3 };
        assert!(matches!(plan_audio(&fat, &opts(false, "eco", "mp3"), "mp3"), Plan::Go { .. }));
    }

    #[test]
    fn results_never_replace_files_and_must_be_smaller() {
        let dir = std::env::temp_dir().join(format!("winpulse-media-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let src = dir.join("clip.mov");
        std::fs::write(&src, vec![0u8; 1000]).unwrap();
        std::fs::write(dir.join("clip (nén).mp4"), b"mine").unwrap();
        assert_eq!(target(&src, "mp4", true).file_name().unwrap().to_string_lossy(), "clip (nén 2).mp4");
        assert_eq!(target(&src, "mp4", false).file_name().unwrap().to_string_lossy(), "clip (small).mp4");
        let tmp = dir.join("t1.mp4");
        std::fs::write(&tmp, vec![0u8; 950]).unwrap();
        let r = settle(&src, &tmp, "mp4", true, 1000, "");
        assert_eq!((r.status, r.note.as_str(), tmp.exists()), ("skip", "nogain", false));
        std::fs::write(&tmp, vec![0u8; 400]).unwrap();
        let r = settle(&src, &tmp, "mp4", true, 1000, "");
        assert_eq!((r.status, r.out_size), ("done", 400));
        assert!(r.out.ends_with("clip (nén 2).mp4") && std::fs::read(dir.join("clip (nén).mp4")).unwrap() == b"mine");
        assert_eq!(kind(r"C:\a\x.WAV"), Some("audio"));
        assert_eq!(kind(r"C:\a\x.docx"), None);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
