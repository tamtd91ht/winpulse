import { signal } from "@preact/signals";
import { F } from "./api";
import { type Filter, type Group, gpuTask, gpuTaskHint, impact, insights, killNote, matchesFilter, score, whatIs } from "./analysis";
import { fmtBytes, fmtDuration, fmtPct, fmtRate, fmtTime, t } from "./i18n";
import { groups, history, log, selectedKey, settings, snapshot, view } from "./store";
import { Avatar, gpuHot, HOT, Icon, Meter, RiskBadge, Section, Sparkline, StatusGlyph, Temp } from "./ui";
import { Detail, logText } from "./Detail";
import { ResButton, ResourceDialog } from "./Usage";

// ------------------------------------------------------------------ tiles

function Tiles() {
  const sys = snapshot.value!.sys;
  const hist = history.value;
  const memPct = sys.mem_total ? (sys.mem_used / sys.mem_total) * 100 : 0;
  const gh = gpuHot(settings.value?.gpu_temp_limit);
  return (
    <div class="tiles">
      <div class="tile">
        <div class="tile-head">
          <span class="tile-label">
            {t("tile.cpu")}
            <ResButton res="cpu" />
          </span>
          <span class="tile-value">{Math.round(sys.cpu)}%</span>
        </div>
        <Sparkline points={hist.map((p) => ({ t: p.t, v: p.cpu }))} now={sys.t} color="var(--series-1)" label={t("tile.cpu")} />
        <div class="cores" aria-hidden="true">
          {sys.cores.map((c, i) => (
            <span class="core" title={`#${i}: ${Math.round(c)}%`}>
              <i style={{ height: `${Math.max(4, c)}%` }} />
            </span>
          ))}
        </div>
        <div class="tile-sub">
          {t("tile.cores", { n: sys.cores.length })}
          {sys.temp_cpu != null && <> · <Temp v={sys.temp_cpu} warn={HOT.cpu[0]} crit={HOT.cpu[1]} /></>}
        </div>
      </div>

      <div class="tile">
        <div class="tile-head">
          <span class="tile-label">
            {t("tile.mem")}
            <ResButton res="mem" />
          </span>
          <span class="tile-value">{Math.round(memPct)}%</span>
        </div>
        <Sparkline points={hist.map((p) => ({ t: p.t, v: p.mem }))} now={sys.t} color="var(--series-2)" label={t("tile.mem")} />
        <Meter value={memPct} warn={80} crit={90} />
        <div class="tile-sub">
          {t("tile.memsub", { used: fmtBytes(sys.mem_used), total: fmtBytes(sys.mem_total), free: fmtBytes(sys.mem_total - sys.mem_used) })}
        </div>
        <div class="tile-sub">{t("tile.commit", { used: fmtBytes(sys.commit_used), limit: fmtBytes(sys.commit_limit) })}</div>
      </div>

      <div class="tile">
        <div class="tile-head">
          <span class="tile-label">
            {t("tile.gpu")}
            <ResButton res="gpu" label={sys.gpu_eng ? gpuTask(sys.gpu_eng) : undefined} />
          </span>
          <span class="tile-value">{sys.gpu_ok ? `${Math.round(sys.gpu)}%` : "–"}</span>
        </div>
        <Sparkline points={hist.map((p) => ({ t: p.t, v: p.gpu }))} now={sys.t} color="var(--series-3)" label={t("tile.gpu")} />
        <div class="tile-sub">{sys.gpu_ok ? t("tile.gpumem", { v: fmtBytes(sys.gpu_mem) }) : t("tile.gpuna")}</div>
        {sys.temp_gpu != null && (
          <div class="tile-sub">
            {t("tile.temp", { v: "" })}
            <Temp v={sys.temp_gpu} warn={gh[0]} crit={gh[1]} />
          </div>
        )}
      </div>

      <div class="tile">
        <div class="tile-head">
          <span class="tile-label">{t("tile.disk")}</span>
          <span class="tile-value">{sys.disk < 1024 ? "0 KB/s" : fmtRate(sys.disk)}</span>
        </div>
        <div class="tile-facts">
          <div class="tile-sub">{t("tile.procs", { p: sys.procs, t: sys.threads.toLocaleString() })}</div>
          <div class="tile-sub">{t("tile.uptime", { v: fmtDuration(sys.uptime_s) })}</div>
          {sys.temp_disk != null && (
            <div class="tile-sub">
              {t("tile.temp.disk", { v: "" })}
              <Temp v={sys.temp_disk} warn={HOT.disk[0]} crit={HOT.disk[1]} />
            </div>
          )}
          <div class="tile-sub muted">{t("tile.last3")}: CPU · RAM · GPU</div>
        </div>
      </div>
    </div>
  );
}

// ------------------------------------------------------------------ table

type SortKey = "score" | "name" | "risk" | "cpu" | "mem" | "gpu" | "disk";
const sortKey = signal<SortKey>("score");
const sortDesc = signal(true);
const filter = signal<Filter>("all");
const query = signal("");
const hover = signal<{ key: string; top: number; left: number; above: boolean } | null>(null);
let hoverTimer = 0;
// While the pointer is over the table the row order is frozen, so a row never moves
// out from under the cursor between samples. Values keep updating.
const pointerInTable = signal(false);
let frozen: { sig: string; order: Map<string, number> } | null = null;

function setSort(k: SortKey) {
  if (sortKey.value === k) sortDesc.value = !sortDesc.value;
  else {
    sortKey.value = k;
    sortDesc.value = k !== "name";
  }
}

function heat(intensity: number) {
  const a = Math.max(0, Math.min(1, intensity));
  return a < 0.02 ? undefined : { background: `color-mix(in srgb, var(--heat) ${Math.round(8 + a * 47)}%, transparent)` };
}

function Th({ k, label, num }: { k: SortKey; label: string; num?: boolean }) {
  const active = sortKey.value === k;
  return (
    <th class={num ? "num" : ""} aria-sort={active ? (sortDesc.value ? "descending" : "ascending") : "none"}>
      <button type="button" onClick={() => setSort(k)}>
        {label}
        <span class="sort">{active ? (sortDesc.value ? "▾" : "▴") : ""}</span>
      </button>
    </th>
  );
}

function Row({ g, memTotal, imp }: { g: Group; memTotal: number; imp: number }) {
  const selected = selectedKey.value === g.key;
  const enter = (e: MouseEvent) => {
    const r = (e.currentTarget as HTMLElement).getBoundingClientRect();
    clearTimeout(hoverTimer);
    hoverTimer = window.setTimeout(() => {
      const above = r.bottom + 190 > window.innerHeight;
      hover.value = { key: g.key, top: above ? r.top - 6 : r.bottom + 6, left: r.left + 44, above };
    }, 450);
  };
  const leave = () => {
    clearTimeout(hoverTimer);
    hover.value = null;
  };
  return (
    <tr
      class={`${selected ? "selected" : ""} imp-${imp}`}
      tabIndex={0}
      onClick={() => (selectedKey.value = selected ? null : g.key)}
      onKeyDown={(e) => e.key === "Enter" && (selectedKey.value = g.key)}
      onMouseEnter={enter}
      onMouseLeave={leave}
    >
      <td class="name">
        <div class="name-cell">
        <Avatar g={g} />
        <div class="name-text">
          <div class="title">
            {g.title}
            {g.procs.length > 1 && <span class="count">{g.procs.length}</span>}
          </div>
          <div class="sub">
            {g.name}
            {g.fg && <span class="chip">{t("badge.fg")}</span>}
            {g.throttled && <span class="chip">{t("badge.eco")}</span>}
            {g.suspended && <span class="chip">{t("badge.suspended")}</span>}
            {(g.flags & F.SUSPICIOUS) !== 0 && <span class="chip warn">{t("badge.suspicious")}</span>}
          </div>
        </div>
        </div>
      </td>
      <td>
        <RiskBadge risk={g.risk} />
      </td>
      <td class="num" style={heat(g.cpu / 60)}>
        {fmtPct(g.cpu)}
      </td>
      <td class="num" style={heat(memTotal ? g.mem / memTotal / 0.3 : 0)}>
        {fmtBytes(g.mem)}
      </td>
      <td class="num" style={heat(g.gpu / 80)}>
        {g.gpuEngs.length > 0 && (
          <span class="gtag" title={gpuTaskHint(g.gpuEngs[0][0])}>
            <ResButton res="gpu" label={gpuTask(g.gpuEngs[0][0])} />
          </span>
        )}
        {fmtPct(g.gpu)}
      </td>
      <td class="num" style={heat(g.disk / 52428800)}>
        {fmtRate(g.disk)}
      </td>
    </tr>
  );
}

function HoverCard() {
  const h = hover.value;
  if (!h) return null;
  const g = groups.value.find((x) => x.key === h.key);
  if (!g) return null;
  return (
    <div class={`hovercard ${h.above ? "above" : ""}`} style={{ top: `${h.top}px`, left: `${h.left}px` }} role="tooltip">
      <div class="hc-title">
        {g.title}
        <span class="muted">
          {" "}
          · {g.name}
          {g.procs.length > 1 ? ` · ${t("procs.n", { n: g.procs.length })}` : ""}
        </span>
      </div>
      <p>{whatIs(g)}</p>
      <div class="hc-usage">
        CPU <b>{fmtPct(g.cpu)}</b> · RAM <b>{fmtBytes(g.mem)}</b> · GPU <b>{fmtPct(g.gpu)}</b>
      </div>
      <div class="hc-kill">
        <RiskBadge risk={g.risk} />
        <span>{killNote(g)}</span>
      </div>
    </div>
  );
}

function ProcessTable() {
  const sys = snapshot.value!.sys;
  const q = query.value.trim().toLowerCase();
  const key = sortKey.value;
  const list = groups.value
    .filter((g) => matchesFilter(g, filter.value))
    .filter((g) => !q || g.title.toLowerCase().includes(q) || g.name.toLowerCase().includes(q) || g.procs.some((p) => String(p.pid) === q));
  const val = (g: Group): number | string =>
    key === "name" ? g.title.toLowerCase() : key === "score" ? score(g, sys) : key === "risk" ? g.risk : g[key];
  list.sort((a, b) => {
    const [x, y] = [val(a), val(b)];
    const c = x < y ? -1 : x > y ? 1 : a.key < b.key ? -1 : 1;
    return sortDesc.value ? -c : c;
  });
  const sig = `${key}|${sortDesc.value}|${filter.value}|${q}`;
  if (!pointerInTable.value) frozen = null;
  else if (frozen && frozen.sig === sig) {
    const order = frozen.order;
    const at = (g: Group) => order.get(g.key) ?? Number.MAX_SAFE_INTEGER;
    list.sort((a, b) => at(a) - at(b));
  } else frozen = { sig, order: new Map(list.map((g, i) => [g.key, i])) };
  const tabs: Filter[] = ["all", "apps", "background", "system"];
  return (
    <div class="panel table-panel">
      <div class="toolbar">
        <div class="tabs" role="tablist">
          {tabs.map((f) => (
            <button type="button" role="tab" aria-selected={filter.value === f} class={filter.value === f ? "active" : ""} onClick={() => (filter.value = f)}>
              {t("tab." + f)}
            </button>
          ))}
        </div>
        <label class="search">
          <Icon name="search" size={14} />
          <input type="search" placeholder={t("search")} value={query.value} onInput={(e) => (query.value = (e.target as HTMLInputElement).value)} />
        </label>
      </div>
      <div class="table-wrap" onScroll={() => (hover.value = null)} onMouseEnter={() => (pointerInTable.value = true)} onMouseLeave={() => (pointerInTable.value = false)}>
        <table>
          <thead>
            <tr>
              <Th k="name" label={t("col.name")} />
              <Th k="risk" label={t("col.risk")} />
              <Th k="cpu" label={t("col.cpu")} num />
              <Th k="mem" label={t("col.mem")} num />
              <Th k="gpu" label={t("col.gpu")} num />
              <Th k="disk" label={t("col.disk")} num />
            </tr>
          </thead>
          <tbody>
            {list.map((g) => (
              <Row key={g.key} g={g} memTotal={sys.mem_total} imp={impact(g, sys)} />
            ))}
          </tbody>
        </table>
        {list.length === 0 && <div class="empty">{t("empty")}</div>}
      </div>
      <HoverCard />
    </div>
  );
}

// ------------------------------------------------------------------ side panel

function Side() {
  const sys = snapshot.value!.sys;
  const list = insights(groups.value, sys, history.value, settings.value?.gpu_temp_limit);
  const recent = log.value.slice(0, 4);
  return (
    <aside class="panel side">
      <Section title={t("insights.title")}>
        {list.length === 0 ? (
          <div class="ok-state">
            <StatusGlyph level={0} />
            <p>{t("insights.none")}</p>
          </div>
        ) : (
          <ul class="insights">
            {list.map((i) => (
              <li class={`insight lvl-${i.level + 1}`}>
                <StatusGlyph level={i.level + 1} />
                <div>
                  <p>{i.text}</p>
                  {i.advice && <p class="muted">{i.advice}</p>}
                  {i.key && (
                    <button type="button" class="link" onClick={() => (selectedKey.value = i.key!)}>
                      {t("insights.view")} <Icon name="arrow" size={12} />
                    </button>
                  )}
                </div>
              </li>
            ))}
          </ul>
        )}
      </Section>
      <Section
        title={t("recent.title")}
        extra={
          recent.length > 0 && (
            <button type="button" class="link" onClick={() => (view.value = "log")}>
              {t("recent.all")}
            </button>
          )
        }
      >
        {recent.length === 0 ? (
          <p class="muted">{t("recent.none")}</p>
        ) : (
          <ul class="recent">
            {recent.map((e) => (
              <li>
                <span class="muted">{fmtTime(e.t)}</span> {logText(e)}
              </li>
            ))}
          </ul>
        )}
      </Section>
    </aside>
  );
}

export function Dashboard() {
  if (!snapshot.value) return <div class="loading">{t("loading")}</div>;
  const selected = selectedKey.value ? groups.value.find((g) => g.key === selectedKey.value) : undefined;
  return (
    <div class="dashboard">
      <Tiles />
      <div class="body">
        <ProcessTable />
        {selectedKey.value ? <Detail g={selected} /> : <Side />}
      </div>
      <ResourceDialog />
    </div>
  );
}
