import { signal } from "@preact/signals";
import { useEffect } from "preact/hooks";
import { type Group, gpuTask, gpuTaskHint } from "./analysis";
import { fmtBytes, fmtPct, t } from "./i18n";
import { groups, selectedKey, settings, setCompact, snapshot, view } from "./store";
import { Avatar, gpuHot, Icon, Meter, Temp } from "./ui";

/** "What is using it" for one resource: the heaviest applications, and for the GPU the kind of work. */
export type Res = "cpu" | "mem" | "gpu";
const NAME: Record<Res, string> = { cpu: "CPU", mem: "RAM", gpu: "GPU" };

export const resView = signal<Res | null>(null);

/** Opens the breakdown; from the widget this also brings the full window back. */
export function openRes(res: Res) {
  resView.value = res;
  selectedKey.value = null;
  view.value = "dashboard";
  setCompact(false);
}

/** The small button that opens the breakdown. `label` replaces the default "Details". */
export function ResButton({ res, label, open }: { res: Res; label?: string; open?: () => void }) {
  return (
    <button
      type="button"
      class="resbtn"
      title={t("res.open", { r: NAME[res] })}
      aria-label={t("res.open", { r: NAME[res] })}
      onClick={(e) => {
        e.stopPropagation();
        open ? open() : (resView.value = res);
      }}
    >
      {label ?? t("res.detail")}
      <Icon name="arrow" size={9} />
    </button>
  );
}

function rows(res: Res, list: Group[]): Group[] {
  const v = (g: Group) => (res === "cpu" ? Math.max(g.cpu, g.cpuAvg) : res === "mem" ? g.mem : g.gpu * 1e12 + g.gpuMem);
  const floor = (g: Group) => (res === "cpu" ? Math.max(g.cpu, g.cpuAvg) >= 0.5 : res === "mem" ? g.mem > 0 : g.gpu >= 0.5 || g.gpuMem > 16 * 1048576);
  return list
    .filter(floor)
    .sort((a, b) => v(b) - v(a))
    .slice(0, 8);
}

export function ResourceDialog() {
  const res = resView.value;
  useEffect(() => {
    if (!res) return;
    const key = (e: KeyboardEvent) => e.key === "Escape" && (resView.value = null);
    window.addEventListener("keydown", key);
    return () => window.removeEventListener("keydown", key);
  }, [res]);
  const sys = snapshot.value?.sys;
  if (!res || !sys) return null;

  const close = () => (resView.value = null);
  const list = rows(res, groups.value);
  const memPct = sys.mem_total ? (sys.mem_used / sys.mem_total) * 100 : 0;
  const gh = gpuHot(settings.value?.gpu_temp_limit);
  const total = res === "cpu" ? sys.cpu : res === "mem" ? memPct : sys.gpu;

  return (
    <div class="overlay" onClick={close}>
      <div class="dialog res-dialog" role="dialog" aria-modal="true" onClick={(e) => e.stopPropagation()}>
        <div class="res-head">
          <div class="tabs" role="tablist">
            {(["cpu", "mem", "gpu"] as Res[]).map((r) => (
              <button type="button" role="tab" aria-selected={res === r} class={res === r ? "active" : ""} onClick={() => (resView.value = r)}>
                {NAME[r]}
              </button>
            ))}
          </div>
          <button type="button" class="wbtn" title={t("res.close")} aria-label={t("res.close")} onClick={close}>
            <Icon name="close" size={13} />
          </button>
        </div>

        <div class="res-sum">
          <b>{res === "gpu" && !sys.gpu_ok ? "–" : `${Math.round(total)}%`}</b>
          <span class="muted">
            {res === "cpu" && t("tile.cores", { n: sys.cores.length })}
            {res === "mem" && `${fmtBytes(sys.mem_used)} / ${fmtBytes(sys.mem_total)}`}
            {res === "gpu" && (sys.gpu_ok ? t("tile.gpumem", { v: fmtBytes(sys.gpu_mem) }) : t("tile.gpuna"))}
            {res === "cpu" && sys.temp_cpu != null && <> · <Temp v={sys.temp_cpu} warn={80} crit={95} /></>}
            {res === "gpu" && sys.temp_gpu != null && <> · <Temp v={sys.temp_gpu} warn={gh[0]} crit={gh[1]} /></>}
          </span>
        </div>
        {res === "gpu" && sys.gpu_eng && (
          <p class="res-note">
            <b>{t("res.gpu.main", { v: gpuTask(sys.gpu_eng) })}</b>
            {gpuTaskHint(sys.gpu_eng) && <> – {gpuTaskHint(sys.gpu_eng)}</>}
          </p>
        )}

        {list.length === 0 ? (
          <p class="muted">{t("res.none")}</p>
        ) : (
          <div class="res-list">
            {list.map((g) => {
              const pct = res === "cpu" ? g.cpu : res === "mem" ? (sys.mem_total ? (g.mem / sys.mem_total) * 100 : 0) : g.gpu;
              return (
                <button
                  type="button"
                  class="res-row"
                  onClick={() => {
                    selectedKey.value = g.key;
                    close();
                  }}
                >
                  <Avatar g={g} />
                  <span class="res-name">
                    <span class="res-title">{g.title}</span>
                    <span class="res-sub">
                      {res === "cpu" && t("res.cpu.avg", { v: fmtPct(g.cpuAvg) })}
                      {res === "mem" && fmtPct(pct)}
                      {res === "gpu" &&
                        g.gpuEngs.map(([ty, v]) => (
                          <span class="chip" title={gpuTaskHint(ty)}>
                            {gpuTask(ty)} {fmtPct(v)}
                          </span>
                        ))}
                      {res === "gpu" && g.gpuMem > 0 && <span>{fmtBytes(g.gpuMem)}</span>}
                    </span>
                  </span>
                  <b class="res-value">{res === "mem" ? fmtBytes(g.mem) : fmtPct(pct)}</b>
                  <Meter value={pct} warn={res === "mem" ? 25 : 50} crit={res === "mem" ? 50 : 85} />
                </button>
              );
            })}
          </div>
        )}
        <p class="muted small">{t("res.hint")}</p>
      </div>
    </div>
  );
}
