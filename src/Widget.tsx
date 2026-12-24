import { signal } from "@preact/signals";
import { getCurrentWindow } from "@tauri-apps/api/window";

type ResizeDirection = Parameters<ReturnType<typeof getCurrentWindow>["startResizeDragging"]>[0];
import { useEffect } from "preact/hooks";
import { api, type Drive } from "./api";
import { gpuTask, health } from "./analysis";
import { openRes, type Res, ResButton } from "./Usage";
import { fmtBytes, fmtPct, fmtRate, t } from "./i18n";
import { groups, setCompact, settings, snapshot } from "./store";
import { gpuHot, HOT, Icon, StatusGlyph, Temp } from "./ui";

const HEALTH = ["health.ok", "health.busy", "health.high", "health.critical"];
const HEALTH_GLYPH = [0, 2, 3, 4];

const sysDrive = signal<Drive | null>(null);

async function loadDrive() {
  const list = await api.diskDrives().catch(() => [] as Drive[]);
  sysDrive.value = list.find((d) => d.system) ?? list[0] ?? null;
}

type Sev = "ok" | "warn" | "crit";
const sev = (v: number, warn: number, crit: number): Sev => (v >= crit ? "crit" : v >= warn ? "warn" : "ok");

function Cell({
  label,
  value,
  pct,
  level,
  sub,
  title,
  temp,
  hot,
  res,
  tag,
}: {
  label: string;
  value: string;
  pct: number;
  level: Sev;
  sub: string;
  title?: string;
  temp?: number | null;
  hot?: readonly [number, number];
  /** Adds the small button that opens "what is using it"; `tag` is its text. */
  res?: Res;
  tag?: string;
}) {
  return (
    <div class={`wcell sev-${level}`} title={title}>
      <div class="wcell-head">
        <span class="wcell-label">
          {label}
          {temp != null && hot && <Temp v={temp} warn={hot[0]} crit={hot[1]} short />}
          {res && <ResButton res={res} label={tag ?? ""} open={() => openRes(res)} />}
        </span>
        <span class="wcell-value">{value}</span>
      </div>
      <div class="wbar">
        <i style={{ width: `${Math.max(0, Math.min(100, pct))}%` }} />
      </div>
      <div class="wcell-sub">{sub}</div>
    </div>
  );
}

/** Edges and corners you can pull to resize the widget; the corners show a small grip. */
const GRIPS: [string, ResizeDirection][] = [
  ["n", "North"],
  ["s", "South"],
  ["e", "East"],
  ["w", "West"],
  ["nw", "NorthWest"],
  ["ne", "NorthEast"],
  ["sw", "SouthWest"],
  ["se", "SouthEast"],
];

function Grips() {
  return (
    <>
      {GRIPS.map(([cls, dir]) => (
        <div
          class={`wgrip ${cls}`}
          aria-hidden="true"
          onMouseDown={(e) => {
            if (e.button !== 0) return;
            e.stopPropagation();
            getCurrentWindow().startResizeDragging(dir).catch(() => {});
          }}
        />
      ))}
    </>
  );
}

/** The heaviest app on one resource, as "Name 23%". */
function top(key: "cpu" | "gpu"): string {
  let best: { title: string; v: number } | null = null;
  for (const g of groups.value) if (!best || g[key] > best.v) best = { title: g.title, v: g[key] };
  return best && best.v >= 1 ? `${best.title} ${fmtPct(best.v)}` : "";
}

export function Widget() {
  useEffect(() => {
    loadDrive();
    const id = window.setInterval(loadDrive, 30_000);
    return () => clearInterval(id);
  }, []);

  const sys = snapshot.value?.sys;
  const down = (e: MouseEvent) => {
    if (e.button !== 0 || (e.target as HTMLElement).closest("button, .wgrip")) return;
    // A double-click expands; a plain press starts a drag.
    if (e.detail === 2) setCompact(false);
    else getCurrentWindow().startDragging().catch(() => {});
  };
  const h = sys ? health(sys) : 0;
  const mem = sys && sys.mem_total ? (sys.mem_used / sys.mem_total) * 100 : 0;
  const d = sysDrive.value;
  const used = d && d.total ? ((d.total - d.free) / d.total) * 100 : 0;
  // A hot GPU colours its tile just like a busy one.
  const gh = gpuHot(settings.value?.gpu_temp_limit);
  const gpuUse: Sev = sys?.gpu_ok ? sev(sys.gpu, 80, 95) : "ok";
  const gpuHeat: Sev = sys?.temp_gpu != null ? sev(sys.temp_gpu, gh[0], gh[1]) : "ok";
  const gpuLevel: Sev = gpuUse === "crit" || gpuHeat === "crit" ? "crit" : gpuUse === "warn" || gpuHeat === "warn" ? "warn" : "ok";

  return (
    <div class={`widget health-${h}`} onMouseDown={down}>
      <div class="whead">
        <span class={`pill health-${h}`}>
          <StatusGlyph level={HEALTH_GLYPH[h]} />
          {t(HEALTH[h])}
        </span>
        <span class="wbrand" title={t("widget.drag")}>WinPulse</span>
        <button type="button" class="wbtn" title={t("widget.rotate")} aria-label={t("widget.rotate")} onClick={() => api.compactRotate()}>
          <Icon name="rotate" size={13} />
        </button>
        <button type="button" class="wbtn" title={t("widget.hide")} aria-label={t("widget.hide")} onClick={() => api.hide()}>
          <Icon name="tray" size={13} />
        </button>
        <button type="button" class="wbtn" title={t("widget.expand")} aria-label={t("widget.expand")} onClick={() => setCompact(false)}>
          <Icon name="expand" size={13} />
        </button>
      </div>
      {sys ? (
        <div class="wgrid">
          <Cell label="CPU" value={`${Math.round(sys.cpu)}%`} pct={sys.cpu} level={sev(sys.cpu, 60, 85)} sub={top("cpu") || t("tile.cores", { n: sys.cores.length })} temp={sys.temp_cpu} hot={HOT.cpu} res="cpu" />
          <Cell
            label="RAM"
            value={`${Math.round(mem)}%`}
            pct={mem}
            level={sev(mem, 80, 90)}
            sub={`${fmtBytes(sys.mem_used)} / ${fmtBytes(sys.mem_total)}`}
            res="mem"
          />
          <Cell
            label="GPU"
            value={sys.gpu_ok ? `${Math.round(sys.gpu)}%` : "–"}
            pct={sys.gpu_ok ? sys.gpu : 0}
            level={gpuLevel}
            sub={sys.gpu_ok ? top("gpu") || fmtBytes(sys.gpu_mem) : t("tile.gpuna")}
            temp={sys.temp_gpu}
            hot={gh}
            res="gpu"
            tag={sys.gpu_eng ? gpuTask(sys.gpu_eng) : undefined}
          />
          <Cell
            label={t("widget.disk", { d: d ? d.root.replace(/\\$/, "") : "" })}
            value={d ? `${Math.round(used)}%` : "–"}
            pct={used}
            level={d ? sev(used, 85, 95) : "ok"}
            sub={`${d ? t("widget.free", { v: fmtBytes(d.free) }) + " · " : ""}${sys.disk < 1024 ? "0 KB/s" : fmtRate(sys.disk)}`}
            title={sys.temp_disk != null ? `${t("tile.disk")} · ${t("tile.temp.disk", { v: `${Math.round(sys.temp_disk)}°C` })}` : t("tile.disk")}
            temp={sys.temp_disk}
            hot={HOT.disk}
          />
        </div>
      ) : (
        <div class="loading">{t("loading")}</div>
      )}
      <Grips />
    </div>
  );
}
