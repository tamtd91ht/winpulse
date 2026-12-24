#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod actions;
mod config;
mod disk;
mod engine;
mod gpu;
mod apps;
mod chat;
mod junk;
mod media;
mod procinfo;
mod risk;
mod sampler;
mod temp;
mod update;
mod widget;

use std::collections::{HashMap, VecDeque};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::Serialize;
use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, RunEvent, State, WebviewWindowBuilder};
use tauri_plugin_autostart::ManagerExt as _;
use tauri_plugin_notification::NotificationExt as _;

use actions::Action;
use config::{HistPoint, LogEntry, Settings, Shared};
use sampler::{now_ms, Sampler, Snapshot};

type SharedState = Arc<Shared>;

// ---------------------------------------------------------------- window / tray

/// How the window comes back.
#[derive(Clone, Copy, PartialEq)]
enum Show {
    /// As it was: the widget if it was hidden as the widget.
    Keep,
    /// The full dashboard.
    Full,
    /// The compact widget.
    Widget,
}

fn show_main(app: &AppHandle, how: Show) {
    let app = app.clone();
    // Window creation must not run on the event-loop thread on Windows.
    std::thread::spawn(move || {
        let w = match app.get_webview_window("main") {
            Some(w) => Some(w),
            None => app
                .config()
                .app
                .windows
                .first()
                .and_then(|cfg| WebviewWindowBuilder::from_config(&app, cfg).ok())
                .and_then(|b| b.build().ok()),
        };
        if let Some(w) = w {
            let active = app.try_state::<widget::Widget>().is_some_and(|w| w.active());
            if (how == Show::Full && active) || (how == Show::Widget && !active) {
                widget::switch(&app, how == Show::Widget);
            }
            let _ = w.unminimize();
            let _ = w.show();
            let _ = w.set_focus();
        }
        if let Some(s) = app.try_state::<SharedState>() {
            s.wake();
        }
    });
}

fn build_menu(app: &AppHandle, s: &Settings) -> tauri::Result<Menu<tauri::Wry>> {
    let vi = s.language == "vi";
    let open = MenuItem::with_id(app, "open", if vi { "Mở bảng điều khiển" } else { "Open dashboard" }, true, None::<&str>)?;
    let widget = MenuItem::with_id(app, "widget", if vi { "Hiện widget thu gọn" } else { "Show compact widget" }, true, None::<&str>)?;
    let auto = CheckMenuItem::with_id(
        app,
        "auto",
        if vi { "Tự động tối ưu" } else { "Auto-optimize" },
        true,
        s.auto_enabled,
        None::<&str>,
    )?;
    let quit = MenuItem::with_id(app, "quit", if vi { "Thoát" } else { "Quit" }, true, None::<&str>)?;
    Menu::with_items(app, &[&open, &widget, &auto, &PredefinedMenuItem::separator(app)?, &quit])
}

fn refresh_tray(app: &AppHandle, s: &Settings) {
    if let Some(tray) = app.tray_by_id("tray") {
        if let Ok(menu) = build_menu(app, s) {
            let _ = tray.set_menu(Some(menu));
        }
    }
}

fn notify(app: &AppHandle, title: &str, body: &str) {
    let _ = app.notification().builder().title(title).body(body).show();
}

fn describe(e: &LogEntry, vi: bool) -> String {
    let why = match e.detail.split_once(':') {
        Some(("cpu", v)) => format!("CPU {}%", v),
        Some(("gpu", v)) => format!("GPU {}%", v),
        Some(("mem", v)) => {
            let mb: f64 = v.parse().unwrap_or(0.0);
            if mb >= 1024.0 {
                format!("RAM {:.1} GB", mb / 1024.0)
            } else {
                format!("RAM {} MB", mb as i64)
            }
        }
        _ => e.detail.clone(),
    };
    match (e.action.as_str(), vi) {
        ("notify", true) => format!("{} đang dùng nhiều tài nguyên ({}).", e.name, why),
        ("notify", false) => format!("{} is using a lot of resources ({}).", e.name, why),
        ("efficiency", true) => format!("Đã chuyển {} sang chế độ tiết kiệm ({}).", e.name, why),
        ("efficiency", false) => format!("Moved {} to efficiency mode ({}).", e.name, why),
        ("trim", true) => format!("Đã thu hồi bộ nhớ nhàn rỗi của {} ({}).", e.name, why),
        ("trim", false) => format!("Trimmed idle memory of {} ({}).", e.name, why),
        ("kill", true) => format!("Đã kết thúc {} ({}).", e.name, why),
        ("kill", false) => format!("Ended {} ({}).", e.name, why),
        _ => format!("{}: {}", e.name, e.action),
    }
}

// ---------------------------------------------------------------- GPU heat alert

/// The GPU has to stay hot this long before anyone is told; a spike is not news.
const HEAT_HOLD_MS: i64 = 30_000;
/// While it stays hot, say so again this often.
const HEAT_REPEAT_MS: i64 = 600_000;
/// An episode ends once the GPU is this many degrees below the limit.
const HEAT_COOL: f32 = 5.0;

#[derive(Default)]
struct Heat {
    /// When the current stretch at or above the limit began.
    since: Option<i64>,
    /// When this episode was last reported; `None` between episodes.
    told: Option<i64>,
}

impl Heat {
    /// True when a notification is due for this reading.
    fn due(&mut self, temp: Option<f32>, limit: f32, now: i64) -> bool {
        let Some(t) = temp else {
            self.since = None;
            return false;
        };
        if t < limit {
            self.since = None;
            if t < limit - HEAT_COOL {
                self.told = None;
            }
            return false;
        }
        let since = *self.since.get_or_insert(now);
        let due = match self.told {
            None => now - since >= HEAT_HOLD_MS,
            Some(last) => now - last >= HEAT_REPEAT_MS,
        };
        if due {
            self.told = Some(now);
        }
        due
    }
}

fn heat_text(temp: f32, limit: u32, top: Option<&str>, vi: bool) -> (String, String) {
    let (title, mut body) = if vi {
        ("GPU đang quá nóng", format!("GPU {:.0}°C, vượt ngưỡng {}°C.", temp, limit))
    } else {
        ("The GPU is running hot", format!("GPU at {:.0}°C, over the {}°C limit.", temp, limit))
    };
    if let Some(name) = top {
        body += &if vi { format!(" Đang dùng GPU nhiều nhất: {}.", name) } else { format!(" Heaviest GPU user: {}.", name) };
    }
    (title.into(), body)
}

// ---------------------------------------------------------------- monitor loop

fn monitor(app: AppHandle, shared: SharedState, rx: Receiver<()>) {
    let mut sampler = Sampler::new();
    let mut gpu: Option<gpu::Gpu> = None;
    let temps = temp::Temps::start();
    let mut heat = Heat::default();
    let mut engine = engine::Engine::new();
    let mut was_visible = false;

    loop {
        let s = shared.settings.lock().unwrap().clone();
        let visible = app
            .get_webview_window("main")
            .map(|w| w.is_visible().unwrap_or(false) && !w.is_minimized().unwrap_or(false))
            .unwrap_or(false);

        // Do only the work somebody will look at or act on.
        let want_procs = visible || s.auto_enabled;
        let gpu_rule = s.auto_enabled && s.rules.iter().any(|r| r.enabled && r.metric == "gpu");
        let want_gpu = visible || gpu_rule;
        if want_gpu && gpu.is_none() {
            gpu = Some(gpu::Gpu::new());
        } else if !want_gpu && gpu.is_some() {
            gpu = None; // closes the PDH query
        }

        let throttled = shared.throttled.lock().unwrap().clone();
        let suspended = shared.suspended.lock().unwrap().clone();
        let mut snap = sampler.sample(want_procs, visible, gpu.as_mut(), &throttled, &suspended);
        // Read on their own thread: everything while a window shows it, the GPU alone
        // from the tray when its heat alert is on.
        temps.set_mode(if visible {
            temp::Mode::All
        } else if s.gpu_temp_alert {
            temp::Mode::Gpu
        } else {
            temp::Mode::Off
        });
        (snap.sys.temp_cpu, snap.sys.temp_gpu, snap.sys.temp_disk) = temps.read();

        {
            let mut h = shared.history.lock().unwrap();
            let mem = if snap.sys.mem_total > 0 {
                (snap.sys.mem_used as f64 / snap.sys.mem_total as f64 * 100.0) as f32
            } else {
                0.0
            };
            h.push_back(HistPoint { t: snap.sys.t, cpu: snap.sys.cpu, mem, gpu: snap.sys.gpu });
            while h.len() > 240 {
                h.pop_front();
            }
        }

        if !s.gpu_temp_alert {
            heat = Heat::default();
        } else if heat.due(snap.sys.temp_gpu, s.gpu_temp_limit as f32, snap.sys.t) {
            let t = snap.sys.temp_gpu.unwrap_or(0.0);
            let top = snap.procs.iter().filter(|p| p.gpu >= 5.0).max_by(|a, b| a.gpu.total_cmp(&b.gpu));
            let top = top.map(|p| p.desc.as_deref().unwrap_or(&p.name));
            let (title, body) = heat_text(t, s.gpu_temp_limit, top, s.language == "vi");
            notify(&app, &title, &body);
            shared.add_log(&[LogEntry {
                t: snap.sys.t,
                rule: String::new(),
                name: "GPU".into(),
                pid: 0,
                action: "notify".into(),
                ok: true,
                detail: format!("temp:{:.0}", t),
                auto: true,
            }]);
            let _ = app.emit("log-changed", ());
        }

        if s.auto_enabled {
            let entries = engine.run(&snap, &s, &shared);
            if !entries.is_empty() {
                shared.add_log(&entries);
                if s.notifications {
                    for e in entries.iter().filter(|e| e.action != "restore").take(2) {
                        notify(&app, "WinPulse", &describe(e, s.language == "vi"));
                    }
                }
                let _ = app.emit("log-changed", ());
            }
        }

        let snap = Arc::new(snap);
        *shared.last.lock().unwrap() = snap.clone();
        if visible {
            let _ = app.emit_to("main", "snapshot", &*snap);
        }

        if let Some(tray) = app.tray_by_id("tray") {
            let mem = if snap.sys.mem_total > 0 { snap.sys.mem_used * 100 / snap.sys.mem_total } else { 0 };
            let auto = match (s.auto_enabled, s.language == "vi") {
                (true, true) => "Tự động tối ưu: bật",
                (false, true) => "Tự động tối ưu: tắt",
                (true, false) => "Auto-optimize: on",
                (false, false) => "Auto-optimize: off",
            };
            let _ = tray.set_tooltip(Some(format!(
                "WinPulse\nCPU {:.0}% · RAM {}%\n{}",
                snap.sys.cpu, mem, auto
            )));
        }

        // CPU percentages need two samples: follow up quickly right after a window opens.
        let wait = if visible && !was_visible {
            700
        } else if visible {
            s.active_interval_ms
        } else {
            s.bg_interval_ms
        };
        was_visible = visible;
        match rx.recv_timeout(Duration::from_millis(wait as u64)) {
            Ok(()) => {
                while rx.try_recv().is_ok() {}
                // Let the trigger (kill, window open) settle before sampling again.
                std::thread::sleep(Duration::from_millis(150));
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
    }
}

// ---------------------------------------------------------------- commands

#[derive(Serialize)]
struct KbItem {
    name: &'static str,
    cat: &'static str,
    vi: &'static str,
    en: &'static str,
    kvi: &'static str,
    ken: &'static str,
}

#[derive(Serialize)]
struct Bootstrap {
    settings: Settings,
    history: Vec<HistPoint>,
    snapshot: Arc<Snapshot>,
    elevated: bool,
    self_pid: u32,
    version: String,
    kb: Vec<KbItem>,
}

#[tauri::command]
fn bootstrap(app: AppHandle, state: State<'_, SharedState>) -> Bootstrap {
    state.wake();
    Bootstrap {
        settings: state.settings.lock().unwrap().clone(),
        history: state.history.lock().unwrap().iter().copied().collect(),
        snapshot: state.last.lock().unwrap().clone(),
        elevated: state.elevated,
        self_pid: std::process::id(),
        version: app.package_info().version.to_string(),
        kb: risk::kb()
            .iter()
            .map(|(k, e)| KbItem { name: k, cat: e.cat, vi: e.vi, en: e.en, kvi: e.kvi, ken: e.ken })
            .collect(),
    }
}

#[derive(Serialize, Default)]
struct Details {
    pid: u32,
    path: Option<String>,
    cmdline: Option<String>,
    desc: Option<String>,
    company: Option<String>,
    product: Option<String>,
    version: Option<String>,
    signature: &'static str,
    priority: &'static str,
    title: Option<String>,
    services: Vec<(String, String)>,
    parent: Option<(u32, String)>,
}

#[tauri::command]
async fn process_details(pid: u32, state: State<'_, SharedState>) -> Result<Details, String> {
    let snap = state.last.lock().unwrap().clone();
    let p = snap.procs.iter().find(|p| p.pid == pid).ok_or("gone")?;
    let mut d = Details { pid, signature: "unknown", priority: "unknown", ..Default::default() };
    d.path = p.path.as_ref().map(|s| s.to_string());
    if let Some(path) = &d.path {
        let m = procinfo::file_meta(path);
        d.desc = m.desc;
        d.company = m.company;
        d.product = m.product;
        d.version = m.version;
        let mut cache = state.sig_cache.lock().unwrap();
        d.signature = match cache.get(path) {
            Some(s) => s,
            None => {
                let s = procinfo::signature(path);
                cache.insert(path.clone(), s);
                s
            }
        };
    }
    if let Some(h) = procinfo::Handle::open(pid, procinfo::QUERY_LIMITED) {
        d.cmdline = procinfo::command_line(&h);
        d.priority = procinfo::priority_name(&h);
    }
    if p.window {
        d.title = procinfo::window_title(pid);
    }
    if p.session == 0 {
        d.services = procinfo::services_of(pid);
    }
    d.parent = snap
        .procs
        .iter()
        .find(|x| x.pid == p.ppid && x.start <= p.start)
        .map(|x| (x.pid, x.name.to_string()));
    Ok(d)
}

#[derive(Serialize)]
struct ActionResult {
    pid: u32,
    ok: bool,
    error: String,
}

#[tauri::command]
async fn process_action(
    pids: Vec<u32>,
    action: String,
    app: AppHandle,
    state: State<'_, SharedState>,
) -> Result<Vec<ActionResult>, String> {
    let act = Action::parse(&action).ok_or("bad_action")?;
    let snap = state.last.lock().unwrap().clone();
    let mut results = Vec::new();
    let mut logs = Vec::new();
    for pid in pids {
        let Some(p) = snap.procs.iter().find(|p| p.pid == pid) else {
            results.push(ActionResult { pid, ok: false, error: "gone".into() });
            continue;
        };
        let res = match actions::guard(p, act, false) {
            Err(code) => Err(code.to_string()),
            Ok(()) => actions::apply(pid, act),
        };
        if res.is_ok() {
            match act {
                Action::Efficiency => {
                    state.throttled.lock().unwrap().insert(pid, p.start);
                }
                Action::Restore | Action::Kill => {
                    state.throttled.lock().unwrap().remove(&pid);
                    state.suspended.lock().unwrap().remove(&pid);
                }
                Action::Suspend => {
                    state.suspended.lock().unwrap().insert(pid, p.start);
                }
                Action::Resume => {
                    state.suspended.lock().unwrap().remove(&pid);
                }
                Action::Trim => {}
            }
        }
        logs.push(LogEntry {
            t: now_ms(),
            rule: String::new(),
            name: p.name.to_string(),
            pid,
            action: act.as_str().into(),
            ok: res.is_ok(),
            detail: res.clone().err().unwrap_or_default(),
            auto: false,
        });
        results.push(ActionResult { pid, ok: res.is_ok(), error: res.err().unwrap_or_default() });
    }
    state.add_log(&logs);
    let _ = app.emit("log-changed", ());
    state.wake();
    Ok(results)
}

#[tauri::command]
fn save_settings(mut settings: Settings, app: AppHandle, state: State<'_, SharedState>) -> Settings {
    settings.sanitize();
    let autostart_changed = {
        let mut cur = state.settings.lock().unwrap();
        let changed = cur.autostart != settings.autostart;
        settings.shell_menu = cur.shell_menu; // changed only by its own command, which also edits the registry
        // Folder grants only change through the folder picker, never through a settings save.
        settings.ai_folders = cur.ai_folders.clone();
        *cur = settings.clone();
        changed
    };
    state.save_settings();
    if autostart_changed {
        let al = app.autolaunch();
        let _ = if settings.autostart { al.enable() } else { al.disable() };
    }
    refresh_tray(&app, &settings);
    state.wake();
    settings
}

#[tauri::command]
fn get_log(state: State<'_, SharedState>) -> Vec<LogEntry> {
    state.log.lock().unwrap().iter().cloned().collect()
}

#[tauri::command]
fn clear_log(state: State<'_, SharedState>) {
    state.log.lock().unwrap().clear();
    let _ = std::fs::remove_file(state.dir.join("log.json"));
}

// ---------------------------------------------------------------- disk analysis

type DiskState = Arc<disk::DiskState>;

#[derive(Serialize, Clone)]
struct DiskProgress {
    files: u64,
    bytes: u64,
    path: String,
}

#[derive(Serialize, Clone)]
struct DiskDone {
    ok: bool,
    cancelled: bool,
}

#[tauri::command]
fn disk_drives() -> Vec<disk::Drive> {
    disk::drives()
}

/// Native folder picker. Returns a validated scan target, or nothing when cancelled.
#[tauri::command]
async fn disk_pick(start: String, app: AppHandle) -> Result<Option<String>, String> {
    use tauri_plugin_dialog::DialogExt;
    let mut dialog = app.dialog().file();
    if let Some(dir) = disk::normalize(&start) {
        dialog = dialog.set_directory(format!("{}\\", dir));
    }
    let Some(picked) = dialog.blocking_pick_folder() else { return Ok(None) };
    let path = picked.into_path().map_err(|e| e.to_string())?;
    disk::normalize(&path.to_string_lossy()).map(Some).ok_or_else(|| "bad_target".into())
}

#[tauri::command]
fn disk_scan(path: String, app: AppHandle, state: State<'_, DiskState>) -> Result<(), String> {
    let drive = disk::normalize(&path).ok_or("bad_target")?;
    let progress = {
        let mut cur = state.progress.lock().unwrap();
        if cur.is_some() {
            return Err("busy".into());
        }
        let p = Arc::new(disk::Progress::new());
        *cur = Some(p.clone());
        p
    };
    *state.scan.lock().unwrap() = None; // free the previous result before building a new one
    let state = state.inner().clone();
    std::thread::Builder::new()
        .name("disk-scan".into())
        .spawn(move || {
            let worker = {
                let (p, drive) = (progress.clone(), drive.clone());
                std::thread::spawn(move || disk::scan(&drive, &p))
            };
            while !worker.is_finished() {
                std::thread::sleep(Duration::from_millis(250));
                let _ = app.emit_to(
                    "main",
                    "disk-progress",
                    DiskProgress {
                        files: progress.files.load(std::sync::atomic::Ordering::Relaxed),
                        bytes: progress.bytes.load(std::sync::atomic::Ordering::Relaxed),
                        path: progress.path.lock().unwrap().clone(),
                    },
                );
            }
            let result = worker.join().ok().flatten();
            let cancelled = progress.cancel.load(std::sync::atomic::Ordering::Relaxed);
            let ok = result.is_some();
            // The window may have been closed meanwhile: then nobody wants the result.
            if app.get_webview_window("main").is_some() {
                *state.scan.lock().unwrap() = result.map(Arc::new);
            }
            *state.progress.lock().unwrap() = None;
            let _ = app.emit_to("main", "disk-done", DiskDone { ok, cancelled });
        })
        .map_err(|e| e.to_string())?;
    Ok(())
}

#[tauri::command]
fn disk_cancel(state: State<'_, DiskState>) {
    if let Some(p) = state.progress.lock().unwrap().as_ref() {
        p.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
    }
}

#[tauri::command]
fn disk_summary(state: State<'_, DiskState>) -> Option<disk::Summary> {
    state.scan.lock().unwrap().as_ref().map(|s| s.summary.clone())
}

#[tauri::command]
fn disk_children(id: u32, state: State<'_, DiskState>) -> Vec<disk::NodeRow> {
    state.scan.lock().unwrap().as_ref().map(|s| s.children(id)).unwrap_or_default()
}

#[derive(Serialize, Clone)]
struct CleanTick {
    index: u64,
    path: String,
    freed: u64,
    removed: u64,
    skipped: u64,
    kept: u64,
}

#[derive(Serialize, Clone)]
struct CleanItem {
    index: usize,
    result: disk::CleanResult,
}

/// Starts cleaning in the background. The window follows along through
/// `clean-progress` (live counters of the current item), `clean-item` (one
/// finished item) and `clean-done`.
#[tauri::command]
fn disk_clean(
    paths: Vec<String>,
    app: AppHandle,
    state: State<'_, SharedState>,
    disk: State<'_, DiskState>,
) -> Result<(), String> {
    use std::sync::atomic::Ordering::Relaxed;
    let live = {
        let mut cur = disk.clean.lock().unwrap();
        if cur.is_some() {
            return Err("busy".into());
        }
        let p = Arc::new(disk::CleanProgress::default());
        *cur = Some(p.clone());
        p
    };
    let (state, disk) = (state.inner().clone(), disk.inner().clone());
    let spawned = std::thread::Builder::new().name("disk-clean".into()).spawn({
        let disk = disk.clone();
        move || {
            let worker = {
                let (live, app) = (live.clone(), app.clone());
                std::thread::spawn(move || {
                    let mut ctxs = HashMap::new();
                    let mut results = Vec::with_capacity(paths.len());
                    for (index, path) in paths.iter().enumerate() {
                        live.begin(index, path);
                        let result = disk::clean_one(path, &mut ctxs, &live);
                        let _ = app.emit_to("main", "clean-item", CleanItem { index, result: result.clone() });
                        results.push(result);
                    }
                    results
                })
            };
            while !worker.is_finished() {
                std::thread::sleep(Duration::from_millis(150));
                let _ = app.emit_to(
                    "main",
                    "clean-progress",
                    CleanTick {
                        index: live.index.load(Relaxed),
                        path: live.path.lock().unwrap().clone(),
                        freed: live.freed.load(Relaxed),
                        removed: live.removed.load(Relaxed),
                        skipped: live.skipped.load(Relaxed),
                        kept: live.kept.load(Relaxed),
                    },
                );
            }
            let results = worker.join().unwrap_or_default();
            let vi = state.settings.lock().unwrap().language == "vi";
            let logs: Vec<LogEntry> = results
                .iter()
                // Items never started because the user stopped are not worth a log line.
                .filter(|r| r.error != "cancelled" || r.removed > 0)
                .map(|r| LogEntry {
                    t: now_ms(),
                    rule: r.path.clone(),
                    name: (if vi { r.title_vi } else { r.title_en }).to_string(),
                    pid: 0,
                    action: "clean".into(),
                    ok: r.error.is_empty() || r.removed > 0,
                    detail: if r.error.is_empty() || r.removed > 0 { format!("freed:{}", r.freed) } else { r.error.to_string() },
                    auto: false,
                })
                .collect();
            if !logs.is_empty() {
                state.add_log(&logs);
                let _ = app.emit("log-changed", ());
            }
            let cancelled = live.cancel.load(Relaxed);
            *disk.clean.lock().unwrap() = None;
            let _ = app.emit_to("main", "clean-done", cancelled);
        }
    });
    if let Err(e) = spawned {
        *disk.clean.lock().unwrap() = None;
        return Err(e.to_string());
    }
    Ok(())
}

#[tauri::command]
fn disk_clean_cancel(state: State<'_, DiskState>) {
    if let Some(p) = state.clean.lock().unwrap().as_ref() {
        p.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
    }
}

/// First half of deleting files picked in the largest-files list: checks them
/// against the scan and hands back the code the user has to enter.
#[tauri::command]
fn disk_delete_prepare(paths: Vec<String>, state: State<'_, DiskState>) -> Result<String, String> {
    let scan = state.scan.lock().unwrap().clone().ok_or("no_scan")?;
    if paths.is_empty() || !paths.iter().all(|p| scan.deletable(p)) {
        return Err("not_allowed".into());
    }
    let code = disk::delete_code();
    *state.delete.lock().unwrap() = Some((code.clone(), paths));
    Ok(code)
}

#[derive(Serialize)]
struct DeleteOutcome {
    done: Vec<String>,
    failed: Vec<String>,
    freed: u64,
}

/// Second half: only the matching code sends the prepared files to the Recycle Bin.
/// The list comes from what was prepared, never from this call.
#[tauri::command(async)]
fn disk_delete(code: String, app: AppHandle, state: State<'_, DiskState>, shared: State<'_, SharedState>) -> Result<DeleteOutcome, String> {
    let paths = {
        let mut slot = state.delete.lock().unwrap();
        match slot.as_ref() {
            None => return Err("expired".into()),
            Some((expected, _)) if *expected != code.trim() => return Err("code".into()),
            Some(_) => slot.take().unwrap().1,
        }
    };
    let mut out = DeleteOutcome { done: Vec::new(), failed: Vec::new(), freed: 0 };
    for p in paths {
        let size = std::fs::metadata(&p).ok().filter(|m| m.is_file()).map(|m| m.len());
        match size {
            Some(size) if junk::recycle(&p) => {
                out.freed += size;
                out.done.push(p);
            }
            _ => out.failed.push(p),
        }
    }
    if !out.done.is_empty() {
        let vi = shared.settings.lock().unwrap().language == "vi";
        let name = if vi { format!("xoá {} tệp lớn", out.done.len()) } else { format!("deleted {} large files", out.done.len()) };
        shared.add_log(&[LogEntry { t: now_ms(), rule: String::new(), name, pid: 0, action: "clean".into(), ok: true, detail: format!("freed:{}", out.freed), auto: false }]);
        let _ = app.emit("log-changed", ());
    }
    Ok(out)
}

#[tauri::command]
fn disk_cancel_delete(state: State<'_, DiskState>) {
    *state.delete.lock().unwrap() = None;
}

#[tauri::command]
fn disk_reveal(path: String) -> bool {
    disk::reveal(&path)
}

#[tauri::command]
fn relaunch_admin(app: AppHandle) -> bool {
    if procinfo::relaunch_elevated() {
        app.exit(0);
        true
    } else {
        false
    }
}

/// Tucks the window away into the tray, like closing it, but keeps it (and the widget) ready.
#[tauri::command]
fn hide_main(app: AppHandle, state: State<'_, SharedState>) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.hide();
    }
    let hint = {
        let mut s = state.settings.lock().unwrap();
        let first = !s.hide_hint_shown;
        s.hide_hint_shown = true;
        first.then(|| (s.language == "vi", s.clone()))
    };
    if let Some((vi, s)) = hint {
        state.save_settings();
        let _ = app.emit("settings-changed", &s);
        notify(
            &app,
            "WinPulse",
            if vi {
                "WinPulse đã ẩn vào khay hệ thống (mũi tên ^ cạnh đồng hồ). Nhấp vào biểu tượng để hiện lại."
            } else {
                "WinPulse is hidden in the system tray (the ^ arrow next to the clock). Click its icon to bring it back."
            },
        );
    }
    state.wake();
}

#[tauri::command]
fn quit_app(app: AppHandle) {
    app.exit(0);
}

// ---------------------------------------------------------------- wake-up channel
//
// The single-instance plugin wakes the running copy with a window message, and
// Windows drops messages sent from a normal process to an elevated one. So once
// the app ran as administrator, launching it again did nothing at all. A named
// event that any integrity level may signal does not have that problem.

const WAKE_EVENT: &str = "Local\\WinPulse.Show";

#[link(name = "advapi32")]
extern "system" {
    fn ConvertStringSecurityDescriptorToSecurityDescriptorW(
        sddl: *const u16,
        revision: u32,
        sd: *mut *mut std::ffi::c_void,
        size: *mut u32,
    ) -> i32;
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// True when another instance is already running. With `show`, asks it to open its window.
fn wake_running_instance(show: bool) -> bool {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{OpenEventW, SetEvent};
    let name = wide(WAKE_EVENT);
    unsafe {
        let h = OpenEventW(2 /* EVENT_MODIFY_STATE */, 0, name.as_ptr());
        if h.is_null() {
            return false;
        }
        if show {
            SetEvent(h);
        }
        CloseHandle(h);
        true
    }
}

fn listen_for_wake(app: AppHandle) {
    use windows_sys::Win32::Security::SECURITY_ATTRIBUTES;
    use windows_sys::Win32::System::Threading::{CreateEventW, WaitForSingleObject};
    std::thread::spawn(move || unsafe {
        // Authenticated users may signal it, from any integrity level.
        let sddl = wide("D:(A;;GA;;;AU)S:(ML;;NW;;;LW)");
        let mut sa: SECURITY_ATTRIBUTES = std::mem::zeroed();
        sa.nLength = std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32;
        let attrs = if ConvertStringSecurityDescriptorToSecurityDescriptorW(
            sddl.as_ptr(),
            1,
            &mut sa.lpSecurityDescriptor,
            std::ptr::null_mut(),
        ) != 0
        {
            &sa as *const SECURITY_ATTRIBUTES
        } else {
            std::ptr::null()
        };
        let name = wide(WAKE_EVENT);
        let h = CreateEventW(attrs, 0, 0, name.as_ptr());
        if h.is_null() {
            return;
        }
        while WaitForSingleObject(h, u32::MAX) == 0 {
            show_main(&app, Show::Keep);
            // A launch from the Explorer menu leaves its file here; give its siblings a moment.
            std::thread::sleep(Duration::from_millis(200));
            media::inbox_drain(&app);
        }
    });
}

// ---------------------------------------------------------------- entry point

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let background = args.iter().any(|a| a == "--background");
    // "Compress with WinPulse" from Explorer: hand the file to whichever instance ends up running.
    if let Some(file) = args.iter().position(|a| a == "--compress").and_then(|i| args.get(i + 1)) {
        media::inbox_push(file);
    }
    if args.iter().any(|a| a == "--relaunched") {
        // Give the non-elevated instance time to exit so single-instance does not bounce us.
        std::thread::sleep(Duration::from_millis(1500));
    } else if wake_running_instance(!background) {
        return;
    }

    let app = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| show_main(app, Show::Keep)))
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            Some(vec!["--background"]),
        ))
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_dialog::init())
        .invoke_handler(tauri::generate_handler![
            bootstrap,
            process_details,
            process_action,
            save_settings,
            get_log,
            clear_log,
            relaunch_admin,
            quit_app,
            hide_main,
            disk_drives,
            disk_scan,
            disk_pick,
            disk_cancel,
            disk_summary,
            disk_children,
            disk_clean,
            disk_clean_cancel,
            disk_delete_prepare,
            disk_delete,
            disk_cancel_delete,
            junk::junk_grant,
            junk::junk_revoke,
            junk::junk_pick_dest,
            junk::junk_scan,
            junk::junk_cancel,
            junk::junk_summary,
            junk::junk_thumb,
            junk::junk_apply,
            junk::ai_status,
            junk::ai_run,
            junk::ai_cancel,
            apps::apps_list,
            chat::chat_ask,
            chat::chat_cancel,
            chat::chat_shot,
            apps::apps_uninstall,
            media::media_state,
            media::media_pick,
            media::media_add,
            media::media_remove,
            media::media_start,
            media::media_pause,
            media::media_cancel,
            media::media_recycle,
            media::ffmpeg_install,
            media::ffmpeg_remove,
            media::shell_menu_set,
            disk_reveal,
            update::update_check,
            update::update_apply,
            widget::compact_set,
            widget::compact_state,
            widget::compact_rotate
        ])
        .on_window_event(|window, event| {
            // Closing the window drops the scan result and stops a running scan or clean.
            if let tauri::WindowEvent::Destroyed = event {
                if let Some(w) = window.app_handle().try_state::<widget::Widget>() {
                    w.forget();
                }
                if let Some(d) = window.app_handle().try_state::<DiskState>() {
                    *d.scan.lock().unwrap() = None;
                    *d.delete.lock().unwrap() = None;
                    if let Some(p) = d.progress.lock().unwrap().as_ref() {
                        p.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
                    }
                    if let Some(p) = d.clean.lock().unwrap().as_ref() {
                        p.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
                    }
                }
                if let Some(j) = window.app_handle().try_state::<Arc<junk::JunkState>>() {
                    j.release();
                }
                // Nobody is left to read an answer.
                if let Some(c) = window.app_handle().try_state::<chat::Chat>() {
                    c.stop();
                }
                // Hand the pages the UI session touched back to Windows.
                unsafe {
                    windows_sys::Win32::System::ProcessStatus::K32EmptyWorkingSet(
                        windows_sys::Win32::System::Threading::GetCurrentProcess(),
                    );
                }
            }
        })
        .setup(move |app| {
            let handle = app.handle().clone();
            let dir = app.path().app_config_dir()?;
            let elevated = procinfo::is_elevated();
            if elevated {
                procinfo::enable_debug_privilege();
            }
            // The app used to be called "Desktop Optimize": carry settings and log over once.
            if !dir.join("settings.json").exists() {
                if let Some(old) = dir.parent().map(|p| p.join("com.desktopoptimize.app")) {
                    for f in ["settings.json", "log.json"] {
                        if old.join(f).exists() {
                            let _ = std::fs::create_dir_all(&dir);
                            let _ = std::fs::copy(old.join(f), dir.join(f));
                        }
                    }
                }
            }
            let settings = Shared::load_settings(&dir);
            if settings.shell_menu {
                // Keeps the Explorer menu pointing at this executable too.
                media::shell_menu(true, settings.language == "vi");
            }
            if settings.autostart {
                // Keeps the start-up entry pointing at this executable after a rename or move.
                let _ = app.autolaunch().enable();
            }
            let (tx, rx) = channel();
            let shared: SharedState = Arc::new(Shared {
                settings: Mutex::new(settings.clone()),
                last: Mutex::new(Arc::new(Snapshot::default())),
                history: Mutex::new(VecDeque::new()),
                log: Mutex::new(Shared::load_log(&dir)),
                throttled: Mutex::new(HashMap::new()),
                suspended: Mutex::new(HashMap::new()),
                sig_cache: Mutex::new(HashMap::new()),
                wake: tx,
                dir,
                elevated,
            });
            app.manage(shared.clone());
            app.manage(DiskState::default());
            app.manage(widget::Widget::default());
            app.manage(Arc::new(junk::JunkState::default()));
            app.manage(Arc::new(media::MediaState::default()));
            app.manage(Arc::new(chat::ChatState::default()));

            let menu = build_menu(&handle, &settings)?;
            let mut tray = TrayIconBuilder::with_id("tray")
                .tooltip("WinPulse")
                .menu(&menu)
                .show_menu_on_left_click(false)
                .on_menu_event(|app, event| match event.id().as_ref() {
                    "open" => show_main(app, Show::Full),
                    "widget" => show_main(app, Show::Widget),
                    "quit" => app.exit(0),
                    "auto" => {
                        let state = app.state::<SharedState>();
                        let s = {
                            let mut s = state.settings.lock().unwrap();
                            s.auto_enabled = !s.auto_enabled;
                            s.clone()
                        };
                        state.save_settings();
                        refresh_tray(app, &s);
                        let _ = app.emit("settings-changed", &s);
                        state.wake();
                    }
                    _ => {}
                })
                .on_tray_icon_event(|tray, event| {
                    if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = event {
                        show_main(tray.app_handle(), Show::Keep);
                    }
                });
            if let Some(icon) = app.default_window_icon() {
                tray = tray.icon(icon.clone());
            }
            tray.build(app)?;

            let mon_app = handle.clone();
            std::thread::Builder::new()
                .name("monitor".into())
                .spawn(move || monitor(mon_app, shared, rx))?;

            listen_for_wake(handle.clone());
            media::inbox_drain(&handle);
            if !background {
                show_main(&handle, Show::Keep);
            }
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("failed to start WinPulse");

    app.run(|app, event| {
        if let RunEvent::ExitRequested { api, code, .. } = event {
            // The last window closing is not a reason to stop: keep running in the tray.
            if code.is_none() {
                let state = app.state::<SharedState>();
                let (keep, hint) = {
                    let mut s = state.settings.lock().unwrap();
                    let hint = s.close_to_tray && !s.tray_hint_shown;
                    if hint {
                        s.tray_hint_shown = true;
                    }
                    (s.close_to_tray, hint.then(|| s.language == "vi"))
                };
                if keep {
                    api.prevent_exit();
                    if let Some(vi) = hint {
                        state.save_settings();
                        notify(
                            app,
                            "WinPulse",
                            if vi {
                                "Ứng dụng vẫn chạy nền ở khay hệ thống. Nhấp chuột phải vào biểu tượng để thoát."
                            } else {
                                "Still running in the system tray. Right-click the icon to quit."
                            },
                        );
                    }
                    state.wake();
                }
            }
        }
    });
}

#[cfg(test)]
mod heat_tests {
    use super::Heat;

    #[test]
    fn waits_repeats_and_resets() {
        let mut h = Heat::default();
        assert!(!h.due(Some(90.0), 85.0, 0));
        assert!(!h.due(Some(90.0), 85.0, 29_000));
        assert!(h.due(Some(90.0), 85.0, 30_000));
        // Told once; quiet until the repeat interval.
        assert!(!h.due(Some(91.0), 85.0, 60_000));
        // Dipping just under the limit does not start a new episode.
        assert!(!h.due(Some(83.0), 85.0, 90_000));
        assert!(!h.due(Some(90.0), 85.0, 200_000));
        assert!(h.due(Some(90.0), 85.0, 630_000));
        // Cooled right down: the next heat-up is reported after the hold again.
        assert!(!h.due(Some(70.0), 85.0, 700_000));
        assert!(!h.due(Some(90.0), 85.0, 710_000));
        assert!(h.due(Some(90.0), 85.0, 740_000));
        // A lost reading never fires.
        assert!(!h.due(None, 85.0, 2_000_000));
    }

    #[test]
    fn a_spike_is_not_reported() {
        let mut h = Heat::default();
        assert!(!h.due(Some(90.0), 85.0, 0));
        assert!(!h.due(Some(80.0), 85.0, 10_000));
        assert!(!h.due(Some(90.0), 85.0, 35_000));
    }
}
