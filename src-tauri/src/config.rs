//! Settings, shared state and persistence.

use serde::{Deserialize, Serialize};
use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};

use crate::sampler::Snapshot;

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default)]
pub struct Rule {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    /// "cpu" (% per process), "mem" (MB, summed per application), "gpu" (% per process)
    pub metric: String,
    pub threshold: f64,
    /// The threshold must be exceeded continuously for this long.
    pub duration_s: u32,
    /// "background" (no visible window), "all", "targets" (only the names listed)
    pub scope: String,
    pub targets: Vec<String>,
    /// "notify", "efficiency", "trim", "kill"
    pub action: String,
    /// Only act while the whole system is under pressure (CPU >= 80% or RAM >= 85%).
    pub pressure_only: bool,
    pub cooldown_s: u32,
}

impl Default for Rule {
    fn default() -> Self {
        Rule {
            id: String::new(),
            name: String::new(),
            enabled: true,
            metric: "cpu".into(),
            threshold: 30.0,
            duration_s: 60,
            scope: "background".into(),
            targets: Vec::new(),
            action: "notify".into(),
            pressure_only: false,
            cooldown_s: 300,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default)]
pub struct Settings {
    pub language: String,
    pub theme: String,
    pub autostart: bool,
    pub close_to_tray: bool,
    pub notifications: bool,
    pub active_interval_ms: u32,
    pub bg_interval_ms: u32,
    pub auto_enabled: bool,
    pub rules: Vec<Rule>,
    /// Process names background rules must never touch.
    pub exclusions: Vec<String>,
    pub tray_hint_shown: bool,
    /// The "hidden in the tray" note was shown once after hiding the window.
    pub hide_hint_shown: bool,
    /// Folders the clean-up assistant was let into.
    pub ai_folders: Vec<String>,
    /// Show the assistant small previews of images.
    pub ai_images: bool,
    /// Let the assistant open documents in a granted folder.
    pub ai_read: bool,
    /// Model passed to Claude Code; empty uses its own default.
    pub ai_model: String,
    /// balanced | small
    pub media_level: String,
    /// h264 | hevc
    pub media_vcodec: String,
    /// eco (half the cores) | fast (all cores) | gpu
    pub media_engine: String,
    /// mp3 | m4a | flac
    pub media_audio: String,
    /// What happens to an original once its smaller copy is made: ask | keep | recycle
    pub media_originals: String,
    /// "Compress with WinPulse" on the Explorer right-click menu.
    pub shell_menu: bool,
    /// Notify when the GPU stays at or above `gpu_temp_limit`, even from the tray.
    pub gpu_temp_alert: bool,
    /// Degrees Celsius.
    pub gpu_temp_limit: u32,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            language: "vi".into(),
            theme: "system".into(),
            autostart: false,
            close_to_tray: true,
            notifications: true,
            active_interval_ms: 2000,
            bg_interval_ms: 5000,
            auto_enabled: false,
            rules: default_rules(),
            exclusions: Vec::new(),
            tray_hint_shown: false,
            hide_hint_shown: false,
            ai_folders: Vec::new(),
            ai_images: true,
            ai_read: false,
            ai_model: "sonnet".into(),
            media_level: "balanced".into(),
            media_vcodec: "h264".into(),
            media_engine: "eco".into(),
            media_audio: "mp3".into(),
            media_originals: "ask".into(),
            shell_menu: false,
            gpu_temp_alert: true,
            gpu_temp_limit: 85,
        }
    }
}

pub fn default_rules() -> Vec<Rule> {
    vec![
        Rule {
            id: "bg-cpu".into(),
            name: "Tiến trình nền ngốn CPU / Background CPU hog".into(),
            metric: "cpu".into(),
            threshold: 25.0,
            duration_s: 60,
            scope: "background".into(),
            action: "efficiency".into(),
            ..Default::default()
        },
        Rule {
            id: "mem-notify".into(),
            name: "Ứng dụng dùng quá nhiều RAM / App using too much RAM".into(),
            metric: "mem".into(),
            threshold: 3072.0,
            duration_s: 120,
            scope: "all".into(),
            action: "notify".into(),
            cooldown_s: 1800,
            ..Default::default()
        },
        Rule {
            id: "mem-trim".into(),
            name: "Thu hồi RAM ứng dụng nền khi máy thiếu RAM / Trim background apps under memory pressure".into(),
            enabled: false,
            metric: "mem".into(),
            threshold: 500.0,
            duration_s: 30,
            scope: "background".into(),
            action: "trim".into(),
            pressure_only: true,
            cooldown_s: 600,
            ..Default::default()
        },
    ]
}

impl Settings {
    pub fn sanitize(&mut self) {
        self.active_interval_ms = self.active_interval_ms.clamp(1000, 10_000);
        self.bg_interval_ms = self.bg_interval_ms.clamp(3000, 60_000);
        self.gpu_temp_limit = self.gpu_temp_limit.clamp(60, 100);
        if self.language != "en" {
            self.language = "vi".into();
        }
        for (i, r) in self.rules.iter_mut().enumerate() {
            if r.id.is_empty() {
                r.id = format!("rule-{}-{}", crate::sampler::now_ms(), i);
            }
            r.duration_s = r.duration_s.clamp(5, 3600);
            r.cooldown_s = r.cooldown_s.clamp(30, 86_400);
            r.threshold = match r.metric.as_str() {
                "mem" => r.threshold.clamp(50.0, 1_000_000.0),
                _ => r.threshold.clamp(1.0, 100.0),
            };
            r.targets = clean_names(&r.targets);
        }
        self.exclusions = clean_names(&self.exclusions);
    }
}

fn clean_names(v: &[String]) -> Vec<String> {
    let mut out: Vec<String> = v.iter().map(|s| s.trim().to_lowercase()).filter(|s| !s.is_empty()).collect();
    out.sort();
    out.dedup();
    out
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct LogEntry {
    pub t: i64,
    /// Rule name, empty for manual actions.
    pub rule: String,
    pub name: String,
    pub pid: u32,
    pub action: String,
    pub ok: bool,
    /// Why it triggered ("cpu:45", "mem:3200") or the error code.
    pub detail: String,
    pub auto: bool,
}

#[derive(Serialize, Clone, Copy)]
pub struct HistPoint {
    pub t: i64,
    pub cpu: f32,
    pub mem: f32,
    pub gpu: f32,
}

pub struct Shared {
    pub settings: Mutex<Settings>,
    pub last: Mutex<Arc<Snapshot>>,
    pub history: Mutex<VecDeque<HistPoint>>,
    pub log: Mutex<VecDeque<LogEntry>>,
    /// pid -> start time of processes we put in efficiency mode / suspended.
    pub throttled: Mutex<HashMap<u32, i64>>,
    pub suspended: Mutex<HashMap<u32, i64>>,
    /// Signature verdict per image path.
    pub sig_cache: Mutex<HashMap<String, &'static str>>,
    pub wake: Sender<()>,
    pub dir: PathBuf,
    pub elevated: bool,
}

impl Shared {
    pub fn load_settings(dir: &PathBuf) -> Settings {
        let mut s: Settings = std::fs::read(dir.join("settings.json"))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        s.sanitize();
        s
    }

    pub fn load_log(dir: &PathBuf) -> VecDeque<LogEntry> {
        std::fs::read(dir.join("log.json"))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    pub fn save_settings(&self) {
        let s = self.settings.lock().unwrap().clone();
        let _ = std::fs::create_dir_all(&self.dir);
        if let Ok(b) = serde_json::to_vec_pretty(&s) {
            let _ = std::fs::write(self.dir.join("settings.json"), b);
        }
    }

    pub fn add_log(&self, entries: &[LogEntry]) {
        if entries.is_empty() {
            return;
        }
        let mut log = self.log.lock().unwrap();
        for e in entries {
            log.push_front(e.clone());
        }
        log.truncate(300);
        let _ = std::fs::create_dir_all(&self.dir);
        if let Ok(b) = serde_json::to_vec(&*log) {
            let _ = std::fs::write(self.dir.join("log.json"), b);
        }
    }

    pub fn wake(&self) {
        let _ = self.wake.send(());
    }
}
