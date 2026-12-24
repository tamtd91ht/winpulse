import { invoke } from "@tauri-apps/api/core";

export interface Proc {
  pid: number;
  ppid: number;
  name: string;
  desc: string | null;
  cpu: number;
  cpu_avg: number;
  mem: number;
  ws: number;
  commit: number;
  gpu: number;
  gpu_mem: number;
  /** What it is doing on the GPU: [engine type, %], busiest first. Absent when idle. */
  gpu_engs?: [string, number][];
  disk: number;
  threads: number;
  handles: number;
  session: number;
  start: number;
  risk: number;
  cat: string;
  flags: number;
  window: boolean;
  fg: boolean;
  throttled: boolean;
  suspended: boolean;
}

export interface SysStat {
  t: number;
  cpu: number;
  cores: number[];
  mem_total: number;
  mem_used: number;
  commit_used: number;
  commit_limit: number;
  cached: number;
  gpu: number;
  gpu_mem: number;
  gpu_ok: boolean;
  /** The busiest kind of GPU work ("3d", "cuda", "videodecode"...). */
  gpu_eng: string | null;
  /** Degrees Celsius; null where the machine offers no reading. */
  temp_cpu: number | null;
  temp_gpu: number | null;
  /** The hottest internal drive. */
  temp_disk: number | null;
  disk: number;
  procs: number;
  threads: number;
  handles: number;
  uptime_s: number;
}

export interface Snapshot {
  sys: SysStat;
  procs: Proc[];
  full: boolean;
}

export interface Rule {
  id: string;
  name: string;
  enabled: boolean;
  metric: "cpu" | "mem" | "gpu";
  threshold: number;
  duration_s: number;
  scope: "background" | "all" | "targets";
  targets: string[];
  action: "notify" | "efficiency" | "trim" | "kill";
  pressure_only: boolean;
  cooldown_s: number;
}

export interface Settings {
  language: "vi" | "en";
  theme: "system" | "dark" | "light";
  autostart: boolean;
  close_to_tray: boolean;
  notifications: boolean;
  active_interval_ms: number;
  bg_interval_ms: number;
  auto_enabled: boolean;
  rules: Rule[];
  exclusions: string[];
  tray_hint_shown: boolean;
  hide_hint_shown: boolean;
  ai_folders: string[];
  ai_images: boolean;
  ai_read: boolean;
  ai_model: string;
  media_level: string;
  media_vcodec: string;
  media_engine: string;
  media_audio: string;
  media_originals: string;
  shell_menu: boolean;
  gpu_temp_alert: boolean;
  /** Degrees Celsius. */
  gpu_temp_limit: number;
}

export interface UpdateInfo {
  /** False when this copy was not installed from a source repo that is still there. */
  supported: boolean;
  /** Commits on the remote that the repo does not have yet. */
  behind: number;
  /** The repo's source differs from what this build was made from. */
  local: boolean;
  offline: boolean;
}

export interface InstalledApp {
  id: string;
  name: string;
  version: string;
  publisher: string;
  date: string;
  size: number;
  location: string;
  machine: boolean;
  shared: boolean;
  store: boolean;
}

export interface MediaJob {
  path: string;
  name: string;
  kind: "image" | "video" | "audio";
  size: number;
  status: "wait" | "run" | "done" | "skip" | "fail" | "stop";
  pct: number;
  out: string;
  out_size: number;
  note: string;
  recycled: boolean;
}

export interface MediaView {
  jobs: MediaJob[];
  running: boolean;
  paused: boolean;
  ffmpeg: { found: boolean; own: boolean; version: string; downloading: boolean; got: number; total: number; error: string };
  focus: boolean;
}

export interface JunkItem {
  id: number;
  path: string;
  name: string;
  size: number;
  mtime: number;
  w: number;
  h: number;
  image: boolean;
  blank: number;
  keep: boolean;
}

export interface JunkGroup {
  kind: "dup" | "similar" | "blank" | "broken" | "empty";
  items: JunkItem[];
  reclaim: number;
}

export interface JunkSummary {
  root: string;
  files: number;
  images: number;
  bytes: number;
  elapsed_ms: number;
  truncated: boolean;
  groups: JunkGroup[];
}

export interface Proposal {
  id: number;
  action: "delete" | "move" | "keep";
  reason: string;
  to: string;
  item: JunkItem;
}

export interface AiDone {
  ok: boolean;
  cancelled: boolean;
  error: string;
  summary: string;
  proposals: Proposal[];
  looked: number;
  unseen: number;
}

export interface ApplyResult {
  id: number;
  ok: boolean;
  size: number;
  error: string;
}

export interface HistPoint {
  t: number;
  cpu: number;
  mem: number;
  gpu: number;
}

export interface KbItem {
  name: string;
  cat: string;
  vi: string;
  en: string;
  kvi: string;
  ken: string;
}

export interface Bootstrap {
  settings: Settings;
  history: HistPoint[];
  snapshot: Snapshot;
  elevated: boolean;
  self_pid: number;
  version: string;
  kb: KbItem[];
}

export interface Details {
  pid: number;
  path: string | null;
  cmdline: string | null;
  desc: string | null;
  company: string | null;
  product: string | null;
  version: string | null;
  signature: "embedded" | "catalog" | "none" | "unknown";
  priority: string;
  title: string | null;
  services: [string, string][];
  parent: [number, string] | null;
}

export interface LogEntry {
  t: number;
  rule: string;
  name: string;
  pid: number;
  action: string;
  ok: boolean;
  detail: string;
  auto: boolean;
}

export interface ActionResult {
  pid: number;
  ok: boolean;
  error: string;
}

export interface Drive {
  root: string;
  label: string;
  fs: string;
  total: number;
  free: number;
  system: boolean;
}

export interface DiskNode {
  id: number;
  name: string;
  path: string;
  size: number;
  /** Bytes governed by this item's own rule (nested findings excluded). */
  excl: number;
  files: number;
  mtime: number;
  file: boolean;
  denied: boolean;
  kids: number;
  /** 0 yours/unknown, 1 clean, 2 move, 3 shrink, 4 keep */
  verdict: number;
  rule: string | null;
  /** The rule matched this very item rather than an ancestor. */
  direct: boolean;
  /** Bytes inside, per verdict. */
  roll: number[];
}

export interface DiskRule {
  id: string;
  verdict: number;
  risk: number;
  method: "delete" | "recycle" | "guide" | "none";
  flags: string;
  vi_title: string;
  en_title: string;
  vi: string;
  en: string;
  cmd: string;
}

export interface DiskFinding {
  rule: string;
  size: number;
  count: number;
  items: DiskNode[];
}

export interface DiskSummary {
  drive: Drive;
  /** What was scanned: "C:" or a folder inside a drive. */
  target: string;
  whole: boolean;
  measured: number;
  files: number;
  denied: number;
  elapsed_ms: number;
  roll: number[];
  root: DiskNode;
  findings: DiskFinding[];
  top_files: DiskNode[];
  rules: DiskRule[];
}

export interface CleanResult {
  path: string;
  rule: string;
  freed: number;
  removed: number;
  skipped: number;
  kept: number;
  error: string;
}

/** Live counters of the item being cleaned right now. */
export interface CleanTick {
  index: number;
  path: string;
  freed: number;
  removed: number;
  skipped: number;
  kept: number;
}

export type ActionName = "kill" | "suspend" | "resume" | "efficiency" | "restore" | "trim";

export const api = {
  bootstrap: () => invoke<Bootstrap>("bootstrap"),
  details: (pid: number) => invoke<Details>("process_details", { pid }),
  action: (pids: number[], action: ActionName) => invoke<ActionResult[]>("process_action", { pids, action }),
  saveSettings: (settings: Settings) => invoke<Settings>("save_settings", { settings }),
  getLog: () => invoke<LogEntry[]>("get_log"),
  clearLog: () => invoke<void>("clear_log"),
  relaunchAdmin: () => invoke<boolean>("relaunch_admin"),
  quit: () => invoke<void>("quit_app"),
  hide: () => invoke<void>("hide_main"),
  updateCheck: () => invoke<UpdateInfo>("update_check"),
  updateApply: () => invoke<boolean>("update_apply"),
  compactSet: (on: boolean) => invoke<boolean>("compact_set", { on }),
  compactState: () => invoke<boolean>("compact_state"),
  compactRotate: () => invoke<void>("compact_rotate"),
  diskDrives: () => invoke<Drive[]>("disk_drives"),
  diskScan: (path: string) => invoke<void>("disk_scan", { path }),
  diskPick: (start: string) => invoke<string | null>("disk_pick", { start }),
  diskCancel: () => invoke<void>("disk_cancel"),
  diskSummary: () => invoke<DiskSummary | null>("disk_summary"),
  diskChildren: (id: number) => invoke<DiskNode[]>("disk_children", { id }),
  diskClean: (paths: string[]) => invoke<void>("disk_clean", { paths }),
  diskCleanCancel: () => invoke<void>("disk_clean_cancel"),
  diskDeletePrepare: (paths: string[]) => invoke<string>("disk_delete_prepare", { paths }),
  diskDelete: (code: string) => invoke<{ done: string[]; failed: string[]; freed: number }>("disk_delete", { code }),
  diskCancelDelete: () => invoke<void>("disk_cancel_delete"),
  diskReveal: (path: string) => invoke<boolean>("disk_reveal", { path }),
  junkGrant: () => invoke<string | null>("junk_grant"),
  junkRevoke: (path: string) => invoke<string[]>("junk_revoke", { path }),
  junkPickDest: () => invoke<string | null>("junk_pick_dest"),
  junkScan: (path: string) => invoke<void>("junk_scan", { path }),
  junkCancel: () => invoke<void>("junk_cancel"),
  junkSummary: () => invoke<JunkSummary | null>("junk_summary"),
  junkThumb: (id: number, max: number) => invoke<ArrayBuffer>("junk_thumb", { id, max }),
  junkApply: (items: { id: number; to: string | null }[], action: "recycle" | "move", dest: string | null) =>
    invoke<ApplyResult[]>("junk_apply", { items, action, dest }),
  aiStatus: () => invoke<{ found: boolean; version: string }>("ai_status"),
  aiRun: (wish: string) => invoke<void>("ai_run", { wish }),
  aiCancel: () => invoke<void>("ai_cancel"),
  chatAsk: (ask: { question: string; history: { role: string; text: string }[]; page: string; screen: string; shot: boolean }) => invoke<void>("chat_ask", { ask }),
  chatCancel: () => invoke<void>("chat_cancel"),
  chatShot: () => invoke<boolean>("chat_shot"),
  appsList: () => invoke<InstalledApp[]>("apps_list"),
  appsUninstall: (id: string) => invoke<void>("apps_uninstall", { id }),
  mediaState: () => invoke<MediaView>("media_state"),
  mediaPick: () => invoke<number>("media_pick"),
  mediaAdd: (paths: string[]) => invoke<number>("media_add", { paths }),
  mediaRemove: (path: string | null) => invoke<void>("media_remove", { path }),
  mediaStart: (recycle: boolean) => invoke<void>("media_start", { recycle }),
  mediaPause: (on: boolean) => invoke<void>("media_pause", { on }),
  mediaCancel: () => invoke<void>("media_cancel"),
  mediaRecycle: () => invoke<number>("media_recycle"),
  ffmpegInstall: () => invoke<void>("ffmpeg_install"),
  ffmpegRemove: () => invoke<void>("ffmpeg_remove"),
  shellMenuSet: (on: boolean) => invoke<void>("shell_menu_set", { on }),
};

// Flags mirrored from src-tauri/src/risk.rs
export const F = {
  CRITICAL_FLAG: 1,
  WINDIR: 2,
  SERVICE: 4,
  SUSPICIOUS: 8,
  PROTECTED: 16,
  SELF: 32,
  KNOWN: 64,
  SECURITY: 128,
};
