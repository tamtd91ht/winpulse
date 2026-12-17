//! Compact mode: the main window shrinks to a small, borderless, always-on-top
//! widget showing only CPU, RAM, GPU and disk, and grows back on request.
//! The window stays the same one, so nothing has to be rebuilt or resubscribed.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use tauri::{AppHandle, Emitter, LogicalSize, Manager, PhysicalPosition, PhysicalSize, Size, State, WebviewWindow};

/// Widget size in logical pixels.
const W: f64 = 300.0;
const H: f64 = 196.0;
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

fn load_pos(dir: &Path) -> Option<PhysicalPosition<i32>> {
    let s = std::fs::read_to_string(pos_file(dir)).ok()?;
    let (x, y) = s.trim().split_once(',')?;
    Some(PhysicalPosition::new(x.trim().parse().ok()?, y.trim().parse().ok()?))
}

fn save_pos(dir: &Path, p: PhysicalPosition<i32>) {
    let _ = std::fs::create_dir_all(dir);
    let _ = std::fs::write(pos_file(dir), format!("{},{}", p.x, p.y));
}

/// Where the widget goes: where it was last left, if that is still on a screen,
/// otherwise the top-right corner of the screen the window is on.
fn place(win: &WebviewWindow, dir: &Path) -> PhysicalPosition<i32> {
    let w = (W * win.scale_factor().unwrap_or(1.0)) as i32;
    if let Some(p) = load_pos(dir) {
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
            let w = (W * m.scale_factor()) as i32;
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

    let at = place(win, dir);
    win.set_min_size(None::<Size>)?;
    win.set_decorations(false)?;
    win.set_resizable(false)?;
    win.set_maximizable(false)?;
    win.set_size(LogicalSize::new(W, H))?;
    win.set_position(at)?;
    win.set_always_on_top(true)?;
    Ok(())
}

fn leave(app: &AppHandle, win: &WebviewWindow, state: &Widget, dir: &Path) -> tauri::Result<()> {
    let Some(saved) = state.saved.lock().unwrap().take() else { return Ok(()) };
    if let Ok(p) = win.outer_position() {
        save_pos(dir, p);
    }
    let min = app
        .config()
        .app
        .windows
        .first()
        .and_then(|c| Some(LogicalSize::new(c.min_width?, c.min_height?)));
    win.set_always_on_top(false)?;
    win.set_decorations(true)?;
    win.set_resizable(true)?;
    win.set_maximizable(true)?;
    win.set_min_size(min.map(Size::Logical))?;
    win.set_size(saved.size)?;
    win.set_position(saved.pos)?;
    if saved.maximized {
        win.maximize()?;
    }
    Ok(())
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
