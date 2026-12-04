import { computed, signal } from "@preact/signals";
import { listen } from "@tauri-apps/api/event";
import { api, type HistPoint, type KbItem, type LogEntry, type Settings, type Snapshot } from "./api";
import { buildGroups } from "./analysis";

export const ready = signal(false);
export const snapshot = signal<Snapshot | null>(null);
export const history = signal<HistPoint[]>([]);
export const settings = signal<Settings | null>(null);
export const elevated = signal(false);
export const appVersion = signal("");
export const kb = new Map<string, KbItem>();
export const log = signal<LogEntry[]>([]);

export type View = "dashboard" | "disk" | "assistant" | "compress" | "automation" | "log" | "settings";
export const view = signal<View>("dashboard");
export const selectedKey = signal<string | null>(null);
export const toast = signal<{ text: string; kind: "ok" | "error" } | null>(null);

export const lang = computed(() => settings.value?.language ?? "vi");
export const groups = computed(() => (snapshot.value ? buildGroups(snapshot.value.procs) : []));

let toastTimer = 0;
export function showToast(text: string, kind: "ok" | "error" = "ok") {
  toast.value = { text, kind };
  clearTimeout(toastTimer);
  toastTimer = window.setTimeout(() => (toast.value = null), 4500);
}

/** Applies a change to the settings and persists it. */
export async function updateSettings(mutate: (s: Settings) => void) {
  if (!settings.value) return;
  const next: Settings = JSON.parse(JSON.stringify(settings.value));
  mutate(next);
  settings.value = next; // optimistic
  try {
    settings.value = await api.saveSettings(next);
  } catch (e) {
    showToast(String(e), "error");
  }
}

export async function refreshLog() {
  log.value = await api.getLog();
}

function applyTheme() {
  const theme = settings.value?.theme ?? "system";
  if (theme === "system") delete document.documentElement.dataset.theme;
  else document.documentElement.dataset.theme = theme;
  document.documentElement.lang = lang.value;
}

const HISTORY_MS = 3 * 60 * 1000;

export async function init() {
  const b = await api.bootstrap();
  for (const item of b.kb) kb.set(item.name, item);
  settings.value = b.settings;
  elevated.value = b.elevated;
  appVersion.value = b.version;
  history.value = b.history;
  if (b.snapshot.full) snapshot.value = b.snapshot;
  settings.subscribe(applyTheme);

  await listen<Snapshot>("snapshot", (e) => {
    const s = e.payload;
    if (!s.full) return;
    snapshot.value = s;
    const cutoff = s.sys.t - HISTORY_MS;
    const mem = s.sys.mem_total ? (s.sys.mem_used / s.sys.mem_total) * 100 : 0;
    history.value = [...history.value.filter((p) => p.t >= cutoff), { t: s.sys.t, cpu: s.sys.cpu, mem, gpu: s.sys.gpu }];
  });
  await listen<Settings>("settings-changed", (e) => (settings.value = e.payload));
  await listen("log-changed", () => {
    if (view.value === "log" || view.value === "dashboard") refreshLog();
  });
  refreshLog();
  ready.value = true;
}
