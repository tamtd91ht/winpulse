//! Compact mode: the main window shrinks to a small, borderless, always-on-top
//! widget showing only CPU, RAM, GPU and disk, and grows back on request.
//! The window stays the same one, so nothing has to be rebuilt or resubscribed.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use tauri::{AppHandle, Emitter, LogicalSize, Manager, PhysicalPosition, PhysicalSize, Size, State, WebviewWindow};

/// Default widget size in logical pixels; the user can resize it from its edges and corners.
const W: f64 = 240.0;
const H: f64 = 148.0;
/// Smallest it may get: one row, or one narrow column, of bare numbers.
const MIN_W: f64 = 72.0;
const MIN_H: f64 = 56.0;
const MARGIN: i32 = 16;

/// The full window's geometry, kept while the widget is shown.
struct Saved {
    pos: PhysicalPosition<i32>,
    size: PhysicalSize<u32>,
    maximized: bool,
}

#[derive(Default)]
pub struct Widget {
    saved: Mutex<Option<Saved>>,
}

impl Widget {
    pub fn active(&self) -> bool {
        self.saved.lock().unwrap().is_some()
    }
    /// The window is gone: a new one starts at full size.
    pub fn forget(&self) {
        *self.saved.lock().unwrap() = None;
    }
}

fn pos_file(dir: &Path) -> PathBuf {
    dir.join("widget.txt")
}

/// "x,y" or "x,y,w,h": where the widget was left and, when it was resized, its size.
fn load_geom(dir: &Path) -> (Option<PhysicalPosition<i32>>, Option<PhysicalSize<u32>>) {
    let Ok(s) = std::fs::read_to_string(pos_file(dir)) else { return (None, None) };
    let n: Vec<i64> = s.trim().split(',').filter_map(|v| v.trim().parse().ok()).collect();
    let pos = (n.len() >= 2).then(|| PhysicalPosition::new(n[0] as i32, n[1] as i32));
    let size = (n.len() >= 4 && n[2] > 0 && n[3] > 0).then(|| PhysicalSize::new(n[2] as u32, n[3] as u32));
    (pos, size)
}

fn save_geom(dir: &Path, p: PhysicalPosition<i32>, s: PhysicalSize<u32>) {
    let _ = std::fs::create_dir_all(dir);
    let _ = std::fs::write(pos_file(dir), format!("{},{},{},{}", p.x, p.y, s.width, s.height));
}

/// Where the widget goes: where it was last left, if that is still on a screen,
/// otherwise the top-right corner of the screen the window is on.
fn place(win: &WebviewWindow, pos: Option<PhysicalPosition<i32>>, size: Option<PhysicalSize<u32>>) -> PhysicalPosition<i32> {
    let w = size.map(|s| s.width as i32).unwrap_or((W * win.scale_factor().unwrap_or(1.0)) as i32);
    if let Some(p) = pos {
        let visible = win.available_monitors().unwrap_or_default().iter().any(|m| {
            let (mp, ms) = (m.position(), m.size());
            // At least the top strip must be reachable to grab it again.
            p.x + w > mp.x + 40 && p.x < mp.x + ms.width as i32 - 40 && p.y >= mp.y && p.y < mp.y + ms.height as i32 - 40
        });
        if visible {
            return p;
        }
    }
    match win.current_monitor().ok().flatten().or_else(|| win.primary_monitor().ok().flatten()) {
        Some(m) => {
            let area = m.work_area();
            let w = size.map(|s| s.width as i32).unwrap_or((W * m.scale_factor()) as i32);
            PhysicalPosition::new(area.position.x + area.size.width as i32 - w - MARGIN, area.position.y + MARGIN)
        }
        None => PhysicalPosition::new(MARGIN, MARGIN),
    }
}

fn enter(win: &WebviewWindow, state: &Widget, dir: &Path) -> tauri::Result<()> {
    let mut saved = state.saved.lock().unwrap();
    if saved.is_some() {
        return Ok(());
    }
    let maximized = win.is_maximized().unwrap_or(false);
    if maximized {
        win.unmaximize()?;
    }
    *saved = Some(Saved { pos: win.outer_position()?, size: win.inner_size()?, maximized });
    drop(saved);

    let (pos, size) = load_geom(dir);
    let at = place(win, pos, size);
    win.set_min_size(Some(LogicalSize::new(MIN_W, MIN_H)))?;
    win.set_decorations(false)?;
    win.set_maximizable(false)?;
    match size {
        Some(s) => win.set_size(s)?,
        None => win.set_size(LogicalSize::new(W, H))?,
    }
    win.set_position(at)?;
    win.set_always_on_top(true)?;
    // Like a tray utility: the widget is not a taskbar button.
    win.set_skip_taskbar(true)?;
    Ok(())
}

fn leave(app: &AppHandle, win: &WebviewWindow, state: &Widget, dir: &Path) -> tauri::Result<()> {
    let Some(saved) = state.saved.lock().unwrap().take() else { return Ok(()) };
    if let (Ok(p), Ok(s)) = (win.outer_position(), win.inner_size()) {
        save_geom(dir, p, s);
    }
    let min = app
        .config()
        .app
        .windows
        .first()
        .and_then(|c| Some(LogicalSize::new(c.min_width?, c.min_height?)));
    win.set_always_on_top(false)?;
    win.set_skip_taskbar(false)?;
    win.set_decorations(true)?;
    win.set_maximizable(true)?;
    win.set_min_size(min.map(Size::Logical))?;
    win.set_size(saved.size)?;
    win.set_position(saved.pos)?;
    if saved.maximized {
        win.maximize()?;
    }
    Ok(())
}

/// Turns the widget on its side: width and height swap, so a strip becomes a column that
/// fits against the left or right edge of the screen, and back. It stays against the
/// side and corner it was sitting at, and on the screen.
fn rotate(win: &WebviewWindow) -> tauri::Result<()> {
    let (p, s) = (win.outer_position()?, win.inner_size()?);
    let k = win.scale_factor()?;
    let w = s.height.max((MIN_W * k).ceil() as u32) as i32;
    let h = s.width.max((MIN_H * k).ceil() as u32) as i32;
    let (ow, oh) = (s.width as i32, s.height as i32);
    let (mut x, mut y) = (p.x, p.y);
    if let Some(m) = win.current_monitor()? {
        let a = m.work_area();
        let (ax, ay, aw, ah) = (a.position.x, a.position.y, a.size.width as i32, a.size.height as i32);
        if p.x + ow / 2 > ax + aw / 2 {
            x = p.x + ow - w;
        }
        if p.y + oh / 2 > ay + ah / 2 {
            y = p.y + oh - h;
        }
        x = x.clamp(ax, (ax + aw - w).max(ax));
        y = y.clamp(ay, (ay + ah - h).max(ay));
    }
    win.set_size(PhysicalSize::new(w as u32, h as u32))?;
    win.set_position(PhysicalPosition::new(x, y))
}

#[tauri::command]
pub async fn compact_rotate(app: AppHandle) {
    if !app.state::<Widget>().active() {
        return;
    }
    if let Some(win) = app.get_webview_window("main") {
        let _ = rotate(&win);
    }
}

/// Switches between the widget and the full window. Returns whether the widget is shown.
pub fn switch(app: &AppHandle, on: bool) -> bool {
    let Some(win) = app.get_webview_window("main") else { return false };
    let state = app.state::<Widget>();
    let dir = app.state::<crate::SharedState>().dir.clone();
    let r = if on { enter(&win, &state, &dir) } else { leave(app, &win, &state, &dir) };
    if r.is_err() && on {
        // Half-applied: put the full window back rather than leave it stuck in between.
        let _ = leave(app, &win, &state, &dir);
    }
    let now = state.active();
    let _ = app.emit("compact", now);
    now
}

#[tauri::command]
pub async fn compact_set(on: bool, app: AppHandle) -> bool {
    switch(&app, on)
}

#[tauri::command]
pub fn compact_state(state: State<'_, Widget>) -> bool {
    state.active()
}
