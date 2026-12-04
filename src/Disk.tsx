import { computed, signal } from "@preact/signals";
import { listen } from "@tauri-apps/api/event";
import { useEffect, useRef, useState } from "preact/hooks";
import { api, type CleanResult, type CleanTick, type DiskFinding, type DiskNode, type DiskRule, type DiskSummary, type Drive } from "./api";
import { fmtBytes, fmtDate, fmtNum, t } from "./i18n";
import { elevated, lang, showToast } from "./store";
import { AppsButton, AppsDialog } from "./Apps";
import { compressFiles, isMedia } from "./Compress";
import { Icon, RiskBadge, Section, StatusGlyph } from "./ui";

// ------------------------------------------------------------------ state

const drives = signal<Drive[]>([]);
/// Scan target: "C:" for a whole drive, or a folder at any depth inside one.
const target = signal<string>("");
const drive = computed(() => target.value.slice(0, 2));
const scanning = signal(false);
const progress = signal<{ files: number; bytes: number; path: string } | null>(null);
const summary = signal<DiskSummary | null>(null);
const tab = signal<"plan" | "tree" | "files">("plan");
const kids = signal<Map<number, DiskNode[]>>(new Map());
const expanded = signal<Set<number>>(new Set());
const selected = signal<{ rule?: string; node?: DiskNode } | null>(null);
/// Paths ticked for cleaning.
const picked = signal<Set<string>>(new Set());
/// path -> bytes freed in this session.
const cleaned = signal<Map<string, number>>(new Map());
const confirming = signal(false);
/** Files ticked in the largest-files list, to be compressed or deleted. */
const filePicked = signal<Set<string>>(new Set());
/** Files inside programs or Windows are left alone: they can be neither deleted nor usefully compressed. */
const deletable = (n: DiskNode) => n.file && n.verdict !== 4 && !cleaned.value.has(n.path);
const compressible = (n: DiskNode) => deletable(n) && isMedia(n.name);

function pickFiles(paths: string[], on: boolean) {
  const s = new Set(filePicked.value);
  for (const p of paths) on ? s.add(p) : s.delete(p);
  filePicked.value = s;
}

/** Only what is still in this list: a new scan may have dropped some. */
const chosenFiles = (s: DiskSummary) => s.top_files.filter((n) => filePicked.value.has(n.path) && deletable(n));

async function compressPicked(s: DiskSummary) {
  const paths = chosenFiles(s).filter(compressible).map((n) => n.path);
  if (paths.length === 0) return;
  pickFiles(paths, false);
  await compressFiles(paths);
}

/** The delete being confirmed: the files, and the code that has to be entered first. */
const deleting = signal<{ items: DiskNode[]; code: string; busy: boolean } | null>(null);
const typed = signal("");

async function askDelete(s: DiskSummary) {
  const items = chosenFiles(s);
  if (items.length === 0) return;
  try {
    const code = await api.diskDeletePrepare(items.map((n) => n.path));
    typed.value = "";
    deleting.value = { items, code, busy: false };
  } catch (e) {
    showToast(t("dk.del.err." + String(e)) === "dk.del.err." + String(e) ? String(e) : t("dk.del.err." + String(e)), "error");
  }
}

function cancelDelete() {
  if (deleting.value?.busy) return;
  deleting.value = null;
  api.diskCancelDelete();
}

const codeMatches = () => !!deleting.value && typed.value.trim().toUpperCase() === deleting.value.code;

async function runDelete() {
  const d = deleting.value;
  if (!d || d.busy || !codeMatches()) return;
  deleting.value = { ...d, busy: true };
  try {
    const r = await api.diskDelete(typed.value.trim().toUpperCase());
    const done = new Map(cleaned.value);
    for (const n of d.items) if (r.done.includes(n.path)) done.set(n.path, n.size);
    cleaned.value = done;
    pickFiles(r.done, false);
    deleting.value = null;
    if (selected.value?.node && r.done.includes(selected.value.node.path)) selected.value = null;
    if (r.failed.length) showToast(t("dk.del.partial", { n: fmtNum(r.done.length), f: fmtNum(r.failed.length) }), "error");
    else showToast(t("dk.del.done", { n: fmtNum(r.done.length), v: fmtBytes(r.freed) }));
    loadDrives();
  } catch (e) {
    const key = "dk.del.err." + String(e);
    showToast(t(key) === key ? String(e) : t(key), "error");
    // A wrong code keeps the dialog open; anything else means starting over.
    deleting.value = String(e) === "code" ? { ...d, busy: false } : null;
  }
}

interface CleanJob {
  items: { path: string; rule: DiskRule; size: number }[];
  results: (CleanResult | undefined)[];
  tick: CleanTick;
  started: number;
  /// Set when the run is over; the screen then stays until closed.
  ended: number;
  stopping: boolean;
  cancelled: boolean;
}
/// The clean in progress, or the one that just finished and is still on screen.
const job = signal<CleanJob | null>(null);
const busy = computed(() => !!job.value && !job.value.ended);

const rules = computed(() => new Map((summary.value?.rules ?? []).map((r) => [r.id, r])));
/// Every path the app is able to clean itself, with what it would free.
const cleanable = computed(() => {
  const m = new Map<string, { rule: DiskRule; size: number }>();
  for (const f of summary.value?.findings ?? []) {
    const r = rules.value.get(f.rule);
    if (!r || !canClean(r)) continue;
    for (const it of f.items) m.set(it.path, { rule: r, size: it.excl });
  }
  return m;
});

const VERDICTS = [1, 3, 2, 4, 0]; // display order: clean, shrink, move, keep, yours
const title = (r: DiskRule) => (lang.value === "en" ? r.en_title : r.vi_title);
const text = (r: DiskRule) => (lang.value === "en" ? r.en : r.vi);
const canClean = (r: DiskRule) => r.verdict === 1 && (r.method === "delete" || r.method === "recycle");
const needsAdmin = (r: DiskRule) => r.flags.includes("a") && !elevated.value;

async function loadDrives() {
  drives.value = await api.diskDrives();
  if (!target.value) target.value = (drives.value.find((d) => d.system) ?? drives.value[0])?.root ?? "";
}

async function adopt(s: DiskSummary | null) {
  summary.value = s;
  selected.value = null;
  cleaned.value = new Map();
  expanded.value = new Set();
  kids.value = new Map();
  picked.value = new Set();
  filePicked.value = new Set();
  deleting.value = null;
  if (!s) return;
  target.value = s.target;
  kids.value = new Map([[0, await api.diskChildren(0)]]);
  // Pre-tick only what is harmless and what the app is actually allowed to remove.
  const pre = new Set<string>();
  for (const f of s.findings) {
    const r = rules.value.get(f.rule);
    if (r && canClean(r) && r.flags.includes("s") && !needsAdmin(r)) for (const it of f.items) pre.add(it.path);
  }
  picked.value = pre;
}

let wired = false;
async function wire() {
  if (wired) return;
  wired = true;
  await listen<{ files: number; bytes: number; path: string }>("disk-progress", (e) => (progress.value = e.payload));
  await listen<{ ok: boolean; cancelled: boolean }>("disk-done", async (e) => {
    scanning.value = false;
    progress.value = null;
    if (e.payload.ok) await adopt(await api.diskSummary());
    else showToast(t(e.payload.cancelled ? "dk.cancelled" : "dk.failed"), e.payload.cancelled ? "ok" : "error");
    loadDrives();
  });
  await listen<CleanTick>("clean-progress", (e) => {
    if (job.value && !job.value.ended) job.value = { ...job.value, tick: e.payload };
  });
  await listen<{ index: number; result: CleanResult }>("clean-item", (e) => {
    const j = job.value;
    if (!j) return;
    const results = j.results.slice();
    results[e.payload.index] = e.payload.result;
    job.value = { ...j, results };
  });
  await listen<boolean>("clean-done", (e) => finishClean(e.payload));
  await loadDrives();
  const existing = await api.diskSummary();
  if (existing) await adopt(existing);
}

async function startScan() {
  if (!target.value || scanning.value) return;
  scanning.value = true;
  progress.value = { files: 0, bytes: 0, path: "" };
  summary.value = null;
  selected.value = null;
  try {
    await api.diskScan(target.value);
  } catch (e) {
    scanning.value = false;
    progress.value = null;
    showToast(String(e) === "bad_target" ? t("dk.badTarget") : String(e), "error");
  }
}

function scanFolder(path: string) {
  target.value = path.replace(/\\+$/, "");
  startScan();
}

async function pickFolder() {
  try {
    const picked = await api.diskPick(target.value);
    if (picked) scanFolder(picked);
  } catch (e) {
    showToast(String(e) === "bad_target" ? t("dk.badTarget") : String(e), "error");
  }
}

/** Last component of the target, for button labels. */
const targetName = computed(() => {
  const parts = target.value.split("\\");
  return parts.length > 1 ? parts[parts.length - 1] : target.value;
});

/** The scan scope as clickable levels: C: > Users > me > AppData. */
function Scope() {
  const parts = target.value.split("\\");
  return (
    <div class="scope">
      <span class="muted">{t("dk.scope")}</span>
      <div class="crumbs" title={parts.length > 1 ? t("dk.scope.hint") : undefined}>
        {parts.map((name, i) => {
          const path = parts.slice(0, i + 1).join("\\");
          const last = i === parts.length - 1;
          return (
            <>
              {i > 0 && <Icon name="arrow" size={11} />}
              <button type="button" class={`crumb ${last ? "current" : ""}`} disabled={scanning.value || last} onClick={() => (target.value = path)}>
                {name}
              </button>
            </>
          );
        })}
      </div>
      <button type="button" class="btn small" disabled={scanning.value} onClick={pickFolder}>
        <Icon name="folder" size={13} /> {t("dk.pickFolder")}
      </button>
    </div>
  );
}

async function toggle(n: DiskNode) {
  const ex = new Set(expanded.value);
  if (ex.has(n.id)) ex.delete(n.id);
  else {
    ex.add(n.id);
    if (!kids.value.has(n.id)) {
      const rows = await api.diskChildren(n.id);
      kids.value = new Map(kids.value).set(n.id, rows);
    }
  }
  expanded.value = ex;
}

function pick(paths: string[], on: boolean) {
  const s = new Set(picked.value);
  for (const p of paths) {
    if (on && cleanable.value.has(p) && !cleaned.value.has(p)) s.add(p);
    else s.delete(p);
  }
  picked.value = s;
}

const pickedSize = computed(() => {
  let v = 0;
  for (const p of picked.value) v += cleanable.value.get(p)?.size ?? 0;
  return v;
});

async function runClean() {
  const items = [...picked.value].flatMap((path) => {
    const c = cleanable.value.get(path);
    return c ? [{ path, rule: c.rule, size: c.size }] : [];
  });
  confirming.value = false;
  if (items.length === 0) return;
  job.value = {
    items,
    results: [],
    tick: { index: 0, path: items[0].path, freed: 0, removed: 0, skipped: 0, kept: 0 },
    started: Date.now(),
    ended: 0,
    stopping: false,
    cancelled: false,
  };
  try {
    await api.diskClean(items.map((i) => i.path));
  } catch (e) {
    job.value = null;
    showToast(String(e) === "busy" ? t("dk.job.busy") : String(e), "error");
  }
}

function finishClean(cancelled: boolean) {
  const j = job.value;
  if (!j || j.ended) return;
  const done = new Map(cleaned.value);
  const left = new Set(picked.value);
  j.results.forEach((r, i) => {
    if (!r) return;
    if (!r.error) done.set(r.path, r.freed);
    if (r.error !== "cancelled") left.delete(j.items[i].path);
  });
  cleaned.value = done;
  picked.value = left;
  job.value = { ...j, ended: Date.now(), cancelled };
  loadDrives();
}

function stopClean() {
  if (!job.value || job.value.ended) return;
  job.value = { ...job.value, stopping: true };
  api.diskCleanCancel();
}

async function copy(cmd: string, said = "dk.copied") {
  try {
    await navigator.clipboard.writeText(cmd);
    showToast(t(said));
  } catch {
    /* the command stays selectable on screen */
  }
}

// ------------------------------------------------------------------ pieces

function Verdict({ v }: { v: number }) {
  return (
    <span class={`vchip v-${v}`}>
      <i />
      {t("dk.v." + v)}
    </span>
  );
}

/** One bar for the whole drive: what the used space is made of, by verdict. */
function Composition({ s }: { s: DiskSummary }) {
  const d = s.drive;
  const used = d.total - d.free;
  // Hard links make the measured total overshoot: scale it back into the used space.
  const over = s.whole && s.measured > used;
  const k = over ? used / s.measured : 1;
  const parts = VERDICTS.map((v) => ({ key: "v-" + v, label: t("dk.v." + v), size: s.roll[v] * k, tip: t("dk.vd." + v) }));
  if (s.whole) {
    const other = over ? 0 : used - s.measured;
    if (other > d.total * 0.002) parts.push({ key: "other", label: t("dk.other"), size: other, tip: t("dk.other.d") });
    parts.push({ key: "free", label: t("dk.free"), size: d.free, tip: "" });
  }
  // A folder scan shows what that folder is made of; a drive scan shows the whole drive.
  const whole = s.whole ? d.total : Math.max(1, s.measured);
  const legend = s.whole ? parts : parts.filter((p) => p.size > 0);
  return (
    <div class="compo">
      <div class="compo-bar" role="img" aria-label={parts.map((p) => `${p.label} ${fmtBytes(p.size)}`).join(", ")}>
        {parts
          .filter((p) => p.size / whole > 0.003)
          .map((p) => (
            <div class={`seg ${p.key}`} style={{ flexGrow: p.size }} title={`${p.label}: ${fmtBytes(p.size)}${p.tip ? "\n" + p.tip : ""}`} />
          ))}
      </div>
      <ul class="compo-legend">
        {legend.map((p) => (
          <li title={p.tip}>
            <span class={`vchip ${p.key}`}>
              <i />
              {p.label}
            </span>
            <b>{fmtBytes(p.size)}</b>
          </li>
        ))}
      </ul>
      <p class="muted small">
        {!s.whole && <>{t("dk.folderTotal", { v: fmtBytes(s.measured), p: ((s.measured / Math.max(1, used)) * 100).toFixed(1), d: d.root })} · </>}
        {t("dk.meta", { n: fmtNum(s.files), s: (s.elapsed_ms / 1000).toFixed(0) })}
        {s.denied > 0 && <> · {t("dk.denied", { n: fmtNum(s.denied) })}</>}
        {over && <> · {t("dk.over")}</>}
      </p>
    </div>
  );
}

function DriveCard({ d }: { d: Drive }) {
  const pct = ((d.total - d.free) / d.total) * 100;
  const sev = pct >= 92 ? "crit" : pct >= 80 ? "warn" : "ok";
  return (
    <button type="button" class={`drive ${drive.value === d.root ? "active" : ""}`} disabled={scanning.value} onClick={() => (target.value = d.root)} aria-pressed={drive.value === d.root}>
      <span class="drive-name">
        <b>{d.root}</b> {d.label || (d.system ? t("dk.system") : "")}
      </span>
      <span class={`meter ${sev}`}>
        <span class="fill" style={{ width: `${pct}%` }} />
      </span>
      <span class="muted small">{t("dk.freeOf", { free: fmtBytes(d.free), total: fmtBytes(d.total) })}</span>
    </button>
  );
}

function Check({ paths }: { paths: string[] }) {
  const usable = paths.filter((p) => cleanable.value.has(p) && !cleaned.value.has(p));
  const on = usable.filter((p) => picked.value.has(p)).length;
  return (
    <input
      type="checkbox"
      aria-label={t("dk.selectAll")}
      title={t("dk.selectAll")}
      disabled={usable.length === 0 || busy.value}
      checked={on > 0 && on === usable.length}
      ref={(el) => {
        if (el) el.indeterminate = on > 0 && on < usable.length;
      }}
      onClick={(e) => e.stopPropagation()}
      onChange={(e) => pick(usable, (e.target as HTMLInputElement).checked)}
    />
  );
}

// ------------------------------------------------------------------ plan

function Plan({ s }: { s: DiskSummary }) {
  const max = Math.max(1, ...s.findings.filter((f) => rules.value.get(f.rule)?.verdict !== 4).map((f) => f.size));
  return (
    <div class="table-wrap plan">
      {[1, 3, 2, 4].map((v) => {
        const list = s.findings.filter((f) => rules.value.get(f.rule)?.verdict === v);
        const total = list.reduce((a, f) => a + f.size, 0);
        return (
          <section class="plan-group">
            <header>
              <Verdict v={v} />
              <b>{fmtBytes(total)}</b>
              <span class="muted">{t("dk.vd." + v)}</span>
            </header>
            {list.length === 0 && <p class="muted pad-row">{t("dk.plan.none")}</p>}
            {list.map((f) => {
              const r = rules.value.get(f.rule)!;
              const done = f.items.length > 0 && f.items.every((it) => cleaned.value.has(it.path));
              return (
                <div class={`plan-row ${selected.value?.rule === f.rule ? "selected" : ""} ${done ? "done" : ""}`} onClick={() => (selected.value = { rule: f.rule })}>
                  <span class="plan-check">{canClean(r) && !needsAdmin(r) && <Check paths={f.items.map((it) => it.path)} />}</span>
                  <span class="plan-title">
                    {title(r)}
                    {f.count > 1 && <span class="count">{t("dk.items", { n: f.count })}</span>}
                    {done && <span class="chip">{t("dk.cleaned")}</span>}
                    {needsAdmin(r) && r.verdict !== 4 && (
                      <span class="chip" title={t("dk.needAdmin")}>
                        <Icon name="shield" size={11} /> {t("admin.on")}
                      </span>
                    )}
                  </span>
                  <RiskBadge risk={r.risk} />
                  <span class="plan-bar">{v !== 4 && <i class={`v-${v}`} style={{ width: `${Math.max(1.5, (f.size / max) * 100)}%` }} />}</span>
                  <span class="plan-size">{fmtBytes(f.size)}</span>
                </div>
              );
            })}
          </section>
        );
      })}
    </div>
  );
}

// ------------------------------------------------------------------ tree

function Share({ n, of }: { n: DiskNode; of: number }) {
  const total = n.roll.reduce((a, b) => a + b, 0) || 1;
  const pct = of > 0 ? (n.size / of) * 100 : 0;
  return (
    <div class="share" title={VERDICTS.filter((v) => n.roll[v] > 0).map((v) => `${t("dk.v." + v)}: ${fmtBytes(n.roll[v])}`).join("\n")}>
      <div class="share-track">
        <div class="share-fill" style={{ width: `${Math.max(pct, 0.8)}%` }}>
          {VERDICTS.filter((v) => n.roll[v] / total > 0.01).map((v) => (
            <i class={`v-${v}`} style={{ flexGrow: n.roll[v] }} />
          ))}
        </div>
      </div>
      <span class="share-pct">{pct >= 10 ? pct.toFixed(0) : pct.toFixed(1)}%</span>
    </div>
  );
}

function TreeRows({ parent, depth }: { parent: DiskNode; depth: number }) {
  const rows = kids.value.get(parent.id) ?? [];
  const rest = parent.size - rows.reduce((a, r) => a + r.size, 0);
  return (
    <>
      {rows.map((n) => {
        const open = expanded.value.has(n.id);
        return (
          <>
            <tr class={selected.value?.node?.id === n.id ? "selected" : ""} onClick={() => (selected.value = { node: n })} onDblClick={() => n.kids > 0 && toggle(n)}>
              <td class="name">
                <div class="tree-cell" style={{ paddingLeft: `${depth * 16}px` }}>
                  {n.kids > 0 ? (
                    <button
                      type="button"
                      class={`icon-btn small twist ${open ? "open" : ""}`}
                      aria-expanded={open}
                      aria-label={n.name}
                      onClick={(e) => {
                        e.stopPropagation();
                        toggle(n);
                      }}
                    >
                      <Icon name="arrow" size={12} />
                    </button>
                  ) : (
                    <span class="twist-gap" />
                  )}
                  <span class="muted">
                    <Icon name={n.file ? "file" : "folder"} size={14} />
                  </span>
                  <span class="title">{n.name}</span>
                  {n.direct && <Verdict v={n.verdict} />}
                  {n.denied && <span class="chip warn">{t("dk.unreadable")}</span>}
                  {cleaned.value.has(n.path) && <span class="chip">{t("dk.cleaned")}</span>}
                </div>
              </td>
              <td class="num">{fmtBytes(n.size)}</td>
              <td class="share-col">
                <Share n={n} of={parent.size} />
              </td>
              <td class="num">{n.file ? "" : fmtNum(n.files)}</td>
              <td class="num">{fmtDate(n.mtime)}</td>
            </tr>
            {open && <TreeRows parent={n} depth={depth + 1} />}
          </>
        );
      })}
      {rows.length > 0 && rest > parent.size * 0.005 && (
        <tr class="rest">
          <td class="name">
            <div class="tree-cell muted" style={{ paddingLeft: `${depth * 16}px` }}>
              <span class="twist-gap" />
              {t("dk.rest")}
              {rows.length >= 400 && <> · {t("dk.capped")}</>}
            </div>
          </td>
          <td class="num muted">{fmtBytes(rest)}</td>
          <td />
          <td />
          <td />
        </tr>
      )}
    </>
  );
}

function Tree({ s }: { s: DiskSummary }) {
  return (
    <div class="table-wrap">
      <table class="tree">
        <thead>
          <tr>
            <th class="pad-h">{t("dk.col.name")}</th>
            <th class="num pad-h">{t("dk.col.size")}</th>
            <th class="pad-h w-share">{t("dk.col.share")}</th>
            <th class="num pad-h">{t("dk.col.files")}</th>
            <th class="num pad-h">{t("dk.col.mod")}</th>
          </tr>
        </thead>
        <tbody>
          <TreeRows parent={s.root} depth={0} />
        </tbody>
      </table>
    </div>
  );
}

function Files({ s }: { s: DiskSummary }) {
  const usable = s.top_files.filter(deletable).map((n) => n.path);
  const on = usable.filter((p) => filePicked.value.has(p)).length;
  return (
    <div class="table-wrap">
      <table class="tree">
        <thead>
          <tr>
            <th class="w-check">
              <input
                type="checkbox"
                aria-label={t("dk.media.all")}
                title={t("dk.media.all")}
                disabled={usable.length === 0}
                checked={on > 0 && on === usable.length}
                ref={(el) => {
                  if (el) el.indeterminate = on > 0 && on < usable.length;
                }}
                onChange={(e) => pickFiles(usable, (e.target as HTMLInputElement).checked)}
              />
            </th>
            <th class="pad-h">{t("dk.col.name")}</th>
            <th class="pad-h w-verdict">{t("dk.col.verdict")}</th>
            <th class="num pad-h">{t("dk.col.size")}</th>
            <th class="num pad-h">{t("dk.col.mod")}</th>
          </tr>
        </thead>
        <tbody>
          {s.top_files.map((n) => {
            const gone = cleaned.value.has(n.path);
            return (
              <tr class={`${selected.value?.node?.id === n.id ? "selected" : ""} ${gone ? "gone" : ""}`} onClick={() => (selected.value = { node: n })}>
                <td class="w-check">
                  {deletable(n) && (
                    <input
                      type="checkbox"
                      aria-label={t("dk.media.one", { n: n.name })}
                      checked={filePicked.value.has(n.path)}
                      onClick={(e) => e.stopPropagation()}
                      onChange={(e) => pickFiles([n.path], (e.target as HTMLInputElement).checked)}
                    />
                  )}
                </td>
                <td class="name">
                  <div class="title">
                    {n.name}
                    {gone && <span class="chip">{t("dk.del.gone")}</span>}
                  </div>
                  <div class="sub">{n.path.slice(0, n.path.length - n.name.length - 1)}</div>
                </td>
                <td>
                  <Verdict v={n.verdict} />
                </td>
                <td class="num">{fmtBytes(n.size)}</td>
                <td class="num">{fmtDate(n.mtime)}</td>
              </tr>
            );
          })}
        </tbody>
      </table>
    </div>
  );
}

/** Under the largest-files list: what is ticked, and what can be done with it. */
function FilesBar({ s }: { s: DiskSummary }) {
  const chosen = chosenFiles(s);
  const media = chosen.filter(compressible).length;
  return (
    <div class="clean-bar">
      <span class={chosen.length ? "" : "muted"}>
        {chosen.length ? t("dk.media.picked", { n: fmtNum(chosen.length), v: fmtBytes(chosen.reduce((a, n) => a + n.size, 0)) }) : t("dk.media.none")}
      </span>
      <span class="bar-actions">
        <button type="button" class="btn" disabled={media === 0} title={t("dk.media.d")} onClick={() => compressPicked(s)}>
          <Icon name="leaf" size={13} /> {t("dk.media.go", { n: fmtNum(media) })}
        </button>
        <button type="button" class="btn danger" disabled={chosen.length === 0} title={t("dk.del.d")} onClick={() => askDelete(s)}>
          <Icon name="trash" size={13} /> {t("dk.del.go", { n: fmtNum(chosen.length) })}
        </button>
      </span>
    </div>
  );
}

/** Deleting ticked files: nothing happens until the code shown here has been entered. */
function DeleteDialog() {
  const d = deleting.value;
  if (!d) return null;
  const total = d.items.reduce((a, n) => a + n.size, 0);
  const ok = codeMatches();
  const wrong = typed.value.trim().length >= d.code.length && !ok;
  return (
    <div class="overlay" onClick={cancelDelete}>
      <div class="dialog wide" role="alertdialog" aria-modal="true" aria-busy={d.busy} onClick={(e) => e.stopPropagation()}>
        <h2>{t("dk.del.title", { n: fmtNum(d.items.length), v: fmtBytes(total) })}</h2>
        <ul class="plain confirm-list del-list">
          {d.items.map((n) => (
            <li class="usage-head">
              <span class="mono wrap-any">{n.path}</span>
              <b class="nowrap">{fmtBytes(n.size)}</b>
            </li>
          ))}
        </ul>
        <div class="callout risk-3">
          <p>{t("dk.del.warn")}</p>
        </div>
        <p>{t("dk.del.code")}</p>
        <div class="cmd">
          <code class="mono del-code selectable">{d.code}</code>
          <button type="button" class="icon-btn" title={t("dk.copy")} aria-label={t("dk.copy")} onClick={() => copy(d.code, "dk.del.copied")}>
            <Icon name="copy" size={14} />
          </button>
        </div>
        <input
          type="text"
          class={`del-input mono ${wrong ? "wrong" : ""}`}
          placeholder={t("dk.del.input")}
          aria-label={t("dk.del.input")}
          aria-invalid={wrong}
          autocomplete="off"
          spellcheck={false}
          maxLength={12}
          value={typed.value}
          disabled={d.busy}
          autoFocus
          onInput={(e) => (typed.value = (e.target as HTMLInputElement).value)}
          onKeyDown={(e) => e.key === "Enter" && runDelete()}
        />
        {wrong && <p class="bad small">{t("dk.del.wrong")}</p>}
        <div class="dialog-actions">
          <button type="button" class="btn" disabled={d.busy} onClick={cancelDelete}>
            {t("confirm.cancel")}
          </button>
          <button type="button" class="btn danger" disabled={!ok || d.busy} onClick={runDelete}>
            {d.busy ? <span class="spinner" aria-hidden="true" /> : <Icon name="trash" size={13} />} {t("dk.del.submit", { n: fmtNum(d.items.length) })}
          </button>
        </div>
      </div>
    </div>
  );
}

// ------------------------------------------------------------------ detail

function RuleBody({ r }: { r: DiskRule }) {
  return (
    <>
      <div class={`callout risk-${r.risk}`}>
        <div class="callout-head">
          <span class="muted small">{t(r.verdict === 4 ? "dk.risk.del" : "dk.risk.do")}</span>
          <RiskBadge risk={r.risk} />
        </div>
        <p class="selectable">{text(r)}</p>
      </div>
      {r.cmd && (
        <div class="cmd">
          <code class="mono">{r.cmd}</code>
          <button type="button" class="icon-btn" title={t("dk.copy")} aria-label={t("dk.copy")} onClick={() => copy(r.cmd)}>
            <Icon name="copy" size={14} />
          </button>
        </div>
      )}
      {r.method === "guide" && <p class="muted small">{t("dk.guideOnly")}</p>}
      {needsAdmin(r) && r.verdict !== 4 && (
        <p class="note">
          <StatusGlyph level={2} /> {t("dk.needAdmin")}
        </p>
      )}
    </>
  );
}

function Inside({ n }: { n: DiskNode }) {
  const parts = VERDICTS.filter((v) => n.roll[v] > 0);
  if (parts.length < 2) return null;
  return (
    <Section title={t("dk.inside")}>
      <ul class="plain">
        {parts.map((v) => (
          <li class="usage-head">
            <Verdict v={v} />
            <b>{fmtBytes(n.roll[v])}</b>
          </li>
        ))}
      </ul>
    </Section>
  );
}

function Item({ it, pickable }: { it: DiskNode; pickable: boolean }) {
  const freed = cleaned.value.get(it.path);
  return (
    <li class={`loc ${freed !== undefined ? "done" : ""}`}>
      {pickable && <Check paths={[it.path]} />}
      <div class="grow">
        <div class="mono">{it.path}</div>
        <div class="muted small">
          {fmtBytes(it.excl)} · {fmtDate(it.mtime)}
          {freed !== undefined && <> · {t("dk.freed", { v: fmtBytes(freed) })}</>}
        </div>
      </div>
      <button type="button" class="icon-btn" title={t("dk.reveal")} aria-label={t("dk.reveal")} onClick={() => api.diskReveal(it.path)}>
        <Icon name="folder" size={14} />
      </button>
    </li>
  );
}

function FindingDetail({ f, r }: { f: DiskFinding; r: DiskRule }) {
  const pickable = canClean(r) && !needsAdmin(r);
  return (
    <>
      <div class="detail-head">
        <div class="grow">
          <h2>{title(r)}</h2>
          <div class="sub">
            <Verdict v={r.verdict} /> <b>{fmtBytes(f.size)}</b>
          </div>
        </div>
        <button type="button" class="icon-btn" aria-label={t("d.close")} onClick={() => (selected.value = null)}>
          <Icon name="close" />
        </button>
      </div>
      <div class="detail-scroll">
        <Section title={t("dk.what")}>
          <RuleBody r={r} />
        </Section>
        <Section title={t("dk.where")}>
          <ul class="plain">
            {f.items.map((it) => (
              <Item it={it} pickable={pickable} />
            ))}
          </ul>
          {f.count > f.items.length && <p class="muted small">{t("dk.moreItems", { n: f.count - f.items.length })}</p>}
        </Section>
      </div>
    </>
  );
}

function NodeDetail({ n }: { n: DiskNode }) {
  const r = n.rule ? rules.value.get(n.rule) : undefined;
  return (
    <>
      <div class="detail-head">
        <div class="grow">
          <h2>{n.name}</h2>
          <div class="sub">
            <Verdict v={n.verdict} /> <b>{fmtBytes(n.size)}</b>
            {!n.file && <span>· {t("dk.nfiles", { n: fmtNum(n.files) })}</span>}
          </div>
        </div>
        <button type="button" class="icon-btn" aria-label={t("d.close")} onClick={() => (selected.value = null)}>
          <Icon name="close" />
        </button>
      </div>
      <div class="detail-scroll">
        <Section title={t("dk.what")}>
          {r ? (
            <>
              <p>
                <b>{n.direct ? title(r) : t("dk.inherit", { name: title(r) })}</b>
              </p>
              <RuleBody r={r} />
            </>
          ) : (
            <div class="callout">
              <b>{t("dk.unknown")}</b>
              <p>{t("dk.vd.0")}</p>
            </div>
          )}
          {n.denied && (
            <p class="note">
              <StatusGlyph level={2} /> {t("dk.unreadable")}. {t("dk.intro.admin")}
            </p>
          )}
        </Section>
        <Inside n={n} />
        <Section title={t("d.path")}>
          <div class="mono">{n.path}</div>
          <div class="muted small">
            {t("dk.col.mod")}: {fmtDate(n.mtime)}
          </div>
          <div class="actions">
            <button type="button" class="btn small" onClick={() => api.diskReveal(n.path)}>
              <Icon name="folder" size={13} /> {t("dk.reveal")}
            </button>
            {compressible(n) && (
              <button type="button" class="btn small" onClick={() => compressFiles([n.path])}>
                <Icon name="leaf" size={13} /> {t("cp.send")}
              </button>
            )}
            {!n.file && !n.denied && n.id !== 0 && (
              <button type="button" class="btn small" onClick={() => scanFolder(n.path)}>
                <Icon name="search" size={13} /> {t("dk.scanHere")}
              </button>
            )}
            {r && n.direct && (
              <button type="button" class="btn small" onClick={() => ((tab.value = "plan"), (selected.value = { rule: r.id }))}>
                {t("dk.tab.plan")} <Icon name="arrow" size={12} />
              </button>
            )}
          </div>
        </Section>
      </div>
    </>
  );
}

function Side({ s }: { s: DiskSummary }) {
  const sel = selected.value;
  const f = sel?.rule ? s.findings.find((x) => x.rule === sel.rule) : undefined;
  const r = f && rules.value.get(f.rule);
  if (f && r) return <FindingDetail f={f} r={r} />;
  if (sel?.node) return <NodeDetail n={sel.node} />;
  return (
    <Section title={t("insights.title")}>
      <p class="muted">{t("dk.sel.none")}</p>
      <ul class="plain">
        {VERDICTS.map((v) => (
          <li>
            <Verdict v={v} />
            <div class="muted small">{t("dk.vd." + v)}</div>
          </li>
        ))}
      </ul>
    </Section>
  );
}

function CleanDialog() {
  const [ack, setAck] = useState(false);
  useEffect(() => setAck(false), [confirming.value]);
  if (!confirming.value) return null;
  const byRule = new Map<string, { rule: DiskRule; size: number; n: number }>();
  for (const p of picked.value) {
    const c = cleanable.value.get(p);
    if (!c) continue;
    const e = byRule.get(c.rule.id) ?? { rule: c.rule, size: 0, n: 0 };
    e.size += c.size;
    e.n += 1;
    byRule.set(c.rule.id, e);
  }
  const groups = [...byRule.values()].sort((a, b) => b.size - a.size);
  const risk = Math.max(0, ...groups.map((g) => g.rule.risk));
  const close = () => (confirming.value = false);
  return (
    <div class="overlay" onClick={close}>
      <div class="dialog wide" role="alertdialog" aria-modal="true" onClick={(e) => e.stopPropagation()}>
        <h2>{t("dk.confirm.title", { n: picked.value.size, v: fmtBytes(pickedSize.value) })}</h2>
        <ul class="plain confirm-list">
          {groups.map((g) => (
            <li>
              <div class="usage-head">
                <span>
                  <b>{title(g.rule)}</b>
                  {g.n > 1 && <span class="count">{t("dk.items", { n: g.n })}</span>}
                </span>
                <span class="nowrap">
                  <RiskBadge risk={g.rule.risk} /> <b>{fmtBytes(g.size)}</b>
                </span>
              </div>
              {g.rule.risk > 0 && <div class="muted small">{text(g.rule)}</div>}
            </li>
          ))}
        </ul>
        <p class="muted">{t("dk.confirm.note")}</p>
        {risk >= 1 && (
          <label class="check">
            <input type="checkbox" checked={ack} onChange={(e) => setAck((e.target as HTMLInputElement).checked)} />
            {t("dk.confirm.ack")}
          </label>
        )}
        <div class="dialog-actions">
          <button type="button" class="btn" onClick={close} autoFocus>
            {t("confirm.cancel")}
          </button>
          <button type="button" class="btn danger" disabled={risk >= 1 && !ack} onClick={runClean}>
            {t("dk.clean")}
          </button>
        </div>
      </div>
    </div>
  );
}

function fmtElapsed(ms: number) {
  const sec = Math.max(0, Math.round(ms / 1000));
  return `${Math.floor(sec / 60)}:${String(sec % 60).padStart(2, "0")}`;
}

/** Live view of a clean: what is being deleted now, and how every item ended. */
function CleanProgress() {
  const j = job.value;
  const running = !!j && !j.ended;
  const [, setNow] = useState(0);
  const list = useRef<HTMLUListElement>(null);
  useEffect(() => {
    if (!running) return;
    const id = setInterval(() => setNow((n) => n + 1), 1000);
    return () => clearInterval(id);
  }, [running]);
  const current = j && running ? j.results.length : -1;
  useEffect(() => {
    list.current?.querySelector(".job-row.now")?.scrollIntoView({ block: "nearest" });
  }, [current]);
  if (!j) return null;

  // The live counters describe the current item only until its result arrives.
  const live = running && j.tick.index === current ? j.tick : null;
  const sum = { freed: live?.freed ?? 0, removed: live?.removed ?? 0, skipped: live?.skipped ?? 0, kept: live?.kept ?? 0 };
  let weight = 0;
  let total = 0;
  j.items.forEach((it, i) => {
    const r = j.results[i];
    total += it.size;
    if (r) {
      sum.freed += r.freed;
      sum.removed += r.removed;
      sum.skipped += r.skipped;
      sum.kept += r.kept;
      weight += it.size;
    } else if (i === current && live) weight += Math.min(live.freed, it.size);
  });
  const pct = j.ended ? 100 : Math.min(99, total > 0 ? (weight / total) * 100 : (j.results.length / j.items.length) * 100);
  const cur = current >= 0 ? j.items[current] : undefined;
  const heading = running
    ? j.stopping
      ? t("dk.job.stopping")
      : t("dk.job.running", { i: Math.min(current + 1, j.items.length), n: j.items.length })
    : t(j.cancelled ? "dk.job.stopped" : "dk.job.finished");

  return (
    <div class="overlay">
      <div class="dialog wide job" role="dialog" aria-modal="true" aria-busy={running}>
        <h2>
          {running && <span class="spinner" aria-hidden="true" />}
          {heading}
        </h2>
        <div class={`meter ${j.cancelled ? "warn" : ""}`} role="progressbar" aria-valuemin={0} aria-valuemax={100} aria-valuenow={Math.round(pct)}>
          <div class="fill" style={{ width: `${pct}%` }} />
        </div>
        <div class="job-stats">
          <div>
            <span class="muted small">{t("dk.job.freed")}</span>
            <b>{fmtBytes(sum.freed)}</b>
          </div>
          <div>
            <span class="muted small">{t("dk.job.removed")}</span>
            <b>{fmtNum(sum.removed)}</b>
          </div>
          <div>
            <span class="muted small">{t("dk.job.skipped")}</span>
            <b>{fmtNum(sum.skipped)}</b>
          </div>
          <div>
            <span class="muted small">{t("dk.job.kept")}</span>
            <b>{fmtNum(sum.kept)}</b>
          </div>
          <div>
            <span class="muted small">{t("dk.job.time")}</span>
            <b>{fmtElapsed((j.ended || Date.now()) - j.started)}</b>
          </div>
        </div>
        {running && (
          <div class="job-now" role="status">
            <span class="muted small">{t("dk.job.now")}</span>
            <div class="mono job-path">{cur?.rule.method === "recycle" ? t("dk.job.recycle") : live?.path || cur?.path}</div>
          </div>
        )}
        <ul class="plain job-list" ref={list}>
          {j.items.map((it, i) => {
            const r = j.results[i];
            const now = i === current;
            const partial = !!r && r.error === "cancelled" && r.removed > 0;
            const ok = !!r && !r.error;
            const n = r ?? (now ? live : null);
            const notes: string[] = [];
            if (r?.error) notes.push(t(partial ? "dk.job.err.partial" : "dk.job.err." + r.error));
            if (n?.skipped) notes.push(t("dk.job.nSkipped", { n: fmtNum(n.skipped) }));
            if (n?.kept) notes.push(t("dk.job.nKept", { n: fmtNum(n.kept) }));
            return (
              <li class={`job-row ${now ? "now" : ""} ${r ? "done" : ""}`}>
                <span class="job-state">{now ? <span class="spinner" aria-hidden="true" /> : <StatusGlyph level={!r ? 1 : ok && !r.skipped ? 0 : ok || partial ? 2 : r.error === "cancelled" ? 1 : 4} />}</span>
                <div class="job-main">
                  <div class="usage-head">
                    <b>{title(it.rule)}</b>
                    <span class="nowrap">
                      {n ? (
                        <>
                          <b>{fmtBytes(n.freed)}</b>
                          <span class="muted small"> · {t("dk.job.nFiles", { n: fmtNum(n.removed) })}</span>
                        </>
                      ) : (
                        <span class="muted small">
                          {t("dk.job.waiting")} · ~{fmtBytes(it.size)}
                        </span>
                      )}
                    </span>
                  </div>
                  <div class="muted mono job-path">{it.path}</div>
                  {notes.length > 0 && <div class="small job-note">{notes.join(" · ")}</div>}
                </div>
              </li>
            );
          })}
        </ul>
        {running && <p class="muted small">{t("dk.job.stopNote")}</p>}
        <div class="dialog-actions">
          {running ? (
            <button type="button" class="btn danger" disabled={j.stopping} onClick={stopClean}>
              <Icon name="close" size={13} /> {t(j.stopping ? "dk.job.stopping" : "dk.job.stop")}
            </button>
          ) : (
            <button type="button" class="btn primary" onClick={() => (job.value = null)} autoFocus>
              {t("dk.job.close")}
            </button>
          )}
        </div>
      </div>
    </div>
  );
}

// ------------------------------------------------------------------ page

export function Disk() {
  useEffect(() => {
    wire();
  }, []);
  const s = summary.value;
  const p = progress.value;
  const freedTotal = [...cleaned.value.values()].reduce((a, b) => a + b, 0);
  return (
    <div class="dashboard disk">
      <div class="panel disk-top">
        <div class="drives">
          {drives.value.map((d) => (
            <DriveCard d={d} />
          ))}
          <div class="grow" />
          <AppsButton />
          {scanning.value ? (
            <button type="button" class="btn" onClick={() => api.diskCancel()}>
              <Icon name="close" size={13} /> {t("dk.cancel")}
            </button>
          ) : (
            <button type="button" class="btn primary" disabled={!target.value} onClick={startScan}>
              <Icon name={s && s.target === target.value ? "refresh" : "search"} size={13} /> {t(s && s.target === target.value ? "dk.rescan" : "dk.scan", { d: targetName.value })}
            </button>
          )}
        </div>
        <Scope />
        {scanning.value && p && (
          <div class="scan-progress" role="status">
            <div class="meter busy">
              <div class="fill" />
            </div>
            <div>{t("dk.scanning", { d: target.value, n: fmtNum(p.files), v: fmtBytes(p.bytes) })}</div>
            <div class="muted small mono">{p.path}</div>
          </div>
        )}
        {!scanning.value && !s && (
          <div class="disk-intro">
            <p>{t("dk.intro")}</p>
            {!elevated.value && <p class="muted small">{t("dk.intro.admin")}</p>}
          </div>
        )}
        {s && <Composition s={s} />}
      </div>

      {s && (
        <div class="body">
          <div class="panel table-panel">
            <div class="toolbar">
              <div class="tabs" role="tablist">
                {(["plan", "tree", "files"] as const).map((k) => (
                  <button type="button" role="tab" aria-selected={tab.value === k} class={tab.value === k ? "active" : ""} onClick={() => (tab.value = k)}>
                    {t("dk.tab." + k)}
                  </button>
                ))}
              </div>
              {freedTotal > 0 && <span class="muted small">{t("dk.stale", { v: fmtBytes(freedTotal) })}</span>}
            </div>
            {tab.value === "plan" && <Plan s={s} />}
            {tab.value === "tree" && <Tree s={s} />}
            {tab.value === "files" && <Files s={s} />}
            {tab.value === "files" ? (
              <FilesBar s={s} />
            ) : (
              <div class="clean-bar">
                <span class={picked.value.size ? "" : "muted"}>
                  {picked.value.size ? t("dk.picked", { n: picked.value.size, v: fmtBytes(pickedSize.value) }) : t("dk.picked.none")}
                </span>
                <button type="button" class="btn primary" disabled={picked.value.size === 0 || busy.value} onClick={() => (confirming.value = true)}>
                  <Icon name="broom" size={13} /> {t("dk.clean")}
                </button>
              </div>
            )}
          </div>
          <aside class="panel side detail">
            <Side s={s} />
          </aside>
        </div>
      )}
      <CleanDialog />
      <DeleteDialog />
      <CleanProgress />
      <AppsDialog />
    </div>
  );
}
