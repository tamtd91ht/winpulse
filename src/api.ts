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
  diskDrives: () => invoke<Drive[]>("disk_drives"),
  diskScan: (path: string) => invoke<void>("disk_scan", { path }),
  diskPick: (start: string) => invoke<string | null>("disk_pick", { start }),
  diskCancel: () => invoke<void>("disk_cancel"),
  diskSummary: () => invoke<DiskSummary | null>("disk_summary"),
  diskChildren: (id: number) => invoke<DiskNode[]>("disk_children", { id }),
  diskClean: (paths: string[]) => invoke<void>("disk_clean", { paths }),
  diskCleanCancel: () => invoke<void>("disk_clean_cancel"),
  diskReveal: (path: string) => invoke<boolean>("disk_reveal", { path }),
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
