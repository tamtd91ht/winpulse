import { computed, signal } from "@preact/signals";
import { listen } from "@tauri-apps/api/event";
import { useEffect, useRef, useState } from "preact/hooks";
import { api, type AiDone, type JunkGroup, type JunkItem, type JunkSummary, type Proposal } from "./api";
import { fmtBytes, fmtDate, fmtNum, t } from "./i18n";
import { settings, showToast, updateSettings } from "./store";
import { compressFiles } from "./Compress";
import { Icon, Section } from "./ui";

// ------------------------------------------------------------------ state

const folder = signal("");
const scanning = signal(false);
const progress = signal<{ phase: number; done: number; total: number } | null>(null);
const summary = signal<JunkSummary | null>(null);
const tab = signal<"found" | "claude">("found");
const picked = signal<Set<number>>(new Set());
const focus = signal<JunkItem | null>(null);
const shown = signal<Record<string, number>>({});
const confirming = signal(false);
const applying = signal(false);

const claude = signal<{ found: boolean; version: string } | null>(null);
const wish = signal("");
const asking = signal(false);
const stopping = signal(false);
const feed = signal<string[]>([]);
const answer = signal<AiDone | null>(null);
const proposals = signal<Proposal[]>([]);

const folders = computed(() => settings.value?.ai_folders ?? []);
const items = computed(() => {
  const m = new Map<number, JunkItem>();
  for (const g of summary.value?.groups ?? []) for (const it of g.items) m.set(it.id, it);
  for (const p of proposals.value) if (!m.has(p.id)) m.set(p.id, p.item);
  return m;
});
const verdicts = computed(() => new Map(proposals.value.map((p) => [p.id, p])));
const pickedSize = computed(() => {
  let v = 0;
  for (const id of picked.value) v += items.value.get(id)?.size ?? 0;
  return v;
});
const busy = computed(() => scanning.value || applying.value || asking.value);

const MEDIA = /\.(jpe?g|png|bmp|tiff?|mp4|mov|mkv|avi|wmv|webm|m4v|wav|flac|aiff?|mp3|m4a)$/i;
const KINDS = ["dup", "similar", "blank", "broken", "empty"] as const;
const COPIES = new Set(["dup", "similar"]);
const tail = (p: string) => p.split("\\").pop() ?? p;
const parent = (it: JunkItem) => {
  const root = summary.value?.root ?? "";
  const dir = it.path.slice(0, it.path.length - it.name.length - 1);
  return dir.length > root.length ? dir.slice(root.length + 1) : ".";
};

function errorText(e: unknown) {
  const code = String(e);
  const key = "ai.err." + code;
  const text = t(key);
  return text === key ? code : text;
}

function adopt(s: JunkSummary | null, fresh: boolean) {
  summary.value = s;
  if (!fresh) return;
  thumbs.clear();
  focus.value = null;
  proposals.value = [];
  answer.value = null;
  feed.value = [];
  shown.value = {};
  tab.value = "found";
  // Pre-tick only what is certain: surplus identical copies, flat images, empty files.
  const pre = new Set<number>();
  for (const g of s?.groups ?? []) {
    if (g.kind === "dup") for (const it of g.items) if (!it.keep) pre.add(it.id);
    if (g.kind === "blank" || g.kind === "empty") for (const it of g.items) pre.add(it.id);
  }
  picked.value = pre;
}

let wired = false;
async function wire() {
  if (wired) return;
  wired = true;
  await listen<{ phase: number; done: number; total: number }>("junk-progress", (e) => (progress.value = e.payload));
  await listen<{ ok: boolean; cancelled: boolean }>("junk-done", async (e) => {
    scanning.value = false;
    progress.value = null;
    if (e.payload.ok) adopt(await api.junkSummary(), true);
    else showToast(t(e.payload.cancelled ? "ai.scan.stopped" : "ai.scan.failed"), e.payload.cancelled ? "ok" : "error");
  });
  await listen<{ kind: string; text: string }>("ai-event", (e) => {
    const { kind, text } = e.payload;
    const line = kind === "prepare" ? t("ai.feed.prepare", { n: text }) : kind === "start" ? t("ai.feed.start") : kind === "read" ? t("ai.feed.read", { f: text }) : text;
    feed.value = [...feed.value.slice(-60), line];
  });
  await listen<AiDone>("ai-done", (e) => {
    asking.value = false;
    stopping.value = false;
    const d = e.payload;
    if (!d.ok) {
      if (!d.cancelled) showToast(errorText(d.error), "error");
      feed.value = [...feed.value, d.cancelled ? t("ai.feed.stopped") : errorText(d.error)];
      return;
    }
    answer.value = d;
    // A later run adds to what is already proposed; a new verdict replaces the old one.
    const merged = new Map(proposals.value.map((p) => [p.id, p]));
    for (const p of d.proposals) merged.set(p.id, p);
    proposals.value = [...merged.values()];
    tab.value = "claude";
  });
  api.aiStatus().then((s) => (claude.value = s));
  const existing = await api.junkSummary();
  if (existing) {
    folder.value = existing.root;
    adopt(existing, true);
  }
  if (!folder.value) folder.value = folders.value[0] ?? "";
}

async function grant() {
  try {
    const f = await api.junkGrant();
    if (!f) return;
    const s = settings.value!;
    if (!s.ai_folders.some((x) => x.toLowerCase() === f.toLowerCase())) settings.value = { ...s, ai_folders: [...s.ai_folders, f] };
    folder.value = f;
  } catch (e) {
    showToast(errorText(e), "error");
  }
}

async function revoke(f: string) {
  const list = await api.junkRevoke(f);
  settings.value = { ...settings.value!, ai_folders: list };
  if (summary.value && summary.value.root.toLowerCase() === f.toLowerCase()) adopt(null, true);
  if (folder.value === f) folder.value = list[0] ?? "";
}

async function startScan() {
  if (!folder.value || busy.value) return;
  scanning.value = true;
  progress.value = { phase: 0, done: 0, total: 0 };
  adopt(null, true);
  try {
    await api.junkScan(folder.value);
  } catch (e) {
    scanning.value = false;
    progress.value = null;
    showToast(errorText(e), "error");
  }
}

function pick(ids: number[], on: boolean) {
  const s = new Set(picked.value);
  for (const id of ids) on ? s.add(id) : s.delete(id);
  picked.value = s;
}

async function apply(action: "recycle" | "move") {
  confirming.value = false;
  let dest: string | null = null;
  if (action === "move") {
    try {
      dest = await api.junkPickDest();
    } catch (e) {
      showToast(errorText(e), "error");
    }
    if (!dest) return;
  }
  applying.value = true;
  try {
    const list = [...picked.value].map((id) => ({ id, to: action === "move" ? verdicts.value.get(id)?.to || null : null }));
    const res = await api.junkApply(list, action, dest);
    const ok = res.filter((r) => r.ok);
    const bad = res.filter((r) => !r.ok);
    const gone = new Set(ok.map((r) => r.id));
    picked.value = new Set([...picked.value].filter((id) => !gone.has(id) && !bad.some((b) => b.id === id && b.error === "last_copy")));
    proposals.value = proposals.value.filter((p) => !gone.has(p.id));
    if (focus.value && gone.has(focus.value.id)) focus.value = null;
    adopt(await api.junkSummary(), false);
    const freed = fmtBytes(ok.reduce((a, r) => a + r.size, 0));
    let msg = t(action === "move" ? "ai.done.move" : "ai.done.recycle", { n: fmtNum(ok.length), v: freed });
    if (bad.length) msg += " " + t("ai.done.bad", { n: fmtNum(bad.length), why: errorText(bad[0].error) });
    showToast(msg, ok.length === 0 && bad.length ? "error" : "ok");
  } catch (e) {
    showToast(errorText(e), "error");
  } finally {
    applying.value = false;
  }
}

async function ask() {
  if (busy.value || !summary.value) return;
  asking.value = true;
  stopping.value = false;
  feed.value = [];
  try {
    await api.aiRun(wish.value);
  } catch (e) {
    asking.value = false;
    showToast(errorText(e), "error");
  }
}

// ------------------------------------------------------------------ thumbnails

const thumbs = new Map<number, Promise<ImageData | null>>();

function loadThumb(id: number): Promise<ImageData | null> {
  let p = thumbs.get(id);
  if (!p) {
    p = api
      .junkThumb(id, 320)
      .then((buf) => {
        const head = new DataView(buf);
        const [w, h] = [head.getUint16(0, true), head.getUint16(2, true)];
        return new ImageData(new Uint8ClampedArray(buf, 4, w * h * 4), w, h);
      })
      .catch(() => null);
    thumbs.set(id, p);
  }
  return p;
}

/** Preview drawn from pixels the core decoded; loads only once it scrolls into view. */
function Thumb({ it, size }: { it: JunkItem; size: number }) {
  const ref = useRef<HTMLCanvasElement>(null);
  const [state, setState] = useState<"wait" | "ok" | "none">(it.image ? "wait" : "none");
  useEffect(() => {
    const el = ref.current;
    if (!el || !it.image) return;
    let alive = true;
    const io = new IntersectionObserver((entries) => {
      if (!entries.some((e) => e.isIntersecting)) return;
      io.disconnect();
      loadThumb(it.id).then((img) => {
        if (!alive || !ref.current) return;
        if (!img) return setState("none");
        ref.current.width = img.width;
        ref.current.height = img.height;
        ref.current.getContext("2d")!.putImageData(img, 0, 0);
        setState("ok");
      });
    });
    io.observe(el);
    return () => {
      alive = false;
      io.disconnect();
    };
  }, [it.id]);
  return (
    <span class={`thumb ${state}`} style={{ width: `${size}px`, height: `${size}px` }}>
      {state === "none" ? <Icon name="file" size={Math.min(28, size / 2)} /> : <canvas ref={ref} />}
    </span>
  );
}

// ------------------------------------------------------------------ findings

function Tick({ ids, label }: { ids: number[]; label?: string }) {
  const on = ids.filter((id) => picked.value.has(id)).length;
  return (
    <input
      type="checkbox"
      aria-label={label ?? t("ai.select")}
      title={label ?? t("ai.select")}
      disabled={ids.length === 0 || applying.value}
      checked={on > 0 && on === ids.length}
      ref={(el) => {
        if (el) el.indeterminate = on > 0 && on < ids.length;
      }}
      onClick={(e) => e.stopPropagation()}
      onChange={(e) => pick(ids, (e.target as HTMLInputElement).checked)}
    />
  );
}

function Verdict({ id }: { id: number }) {
  const p = verdicts.value.get(id);
  if (!p) return null;
  return (
    <span class={`chip act-${p.action}`} title={p.reason}>
      Claude: {t("ai.act." + p.action)}
    </span>
  );
}

function Card({ it }: { it: JunkItem }) {
  const on = picked.value.has(it.id);
  return (
    <div class={`jcard ${on ? "on" : ""} ${focus.value?.id === it.id ? "focus" : ""}`} onClick={() => (focus.value = it)}>
      <Thumb it={it} size={112} />
      <div class="jcard-name" title={it.path}>
        {it.name}
      </div>
      <div class="muted small jcard-meta">
        {fmtBytes(it.size)}
        {it.w > 0 && ` · ${it.w}×${it.h}`}
      </div>
      <div class="jcard-foot">
        <Tick ids={[it.id]} />
        {it.keep && <span class="chip keep">{t("ai.keep")}</span>}
        <Verdict id={it.id} />
      </div>
    </div>
  );
}

function Row({ it }: { it: JunkItem }) {
  return (
    <li class={`jrow ${focus.value?.id === it.id ? "focus" : ""}`} onClick={() => (focus.value = it)}>
      <Tick ids={[it.id]} />
      <Thumb it={it} size={36} />
      <div class="jrow-main">
        <div class="jrow-name">
          {it.name}
          {it.keep && <span class="chip keep">{t("ai.keep")}</span>}
          <Verdict id={it.id} />
        </div>
        <div class="muted small jrow-path">{parent(it)}</div>
      </div>
      <span class="muted small nowrap">{fmtDate(it.mtime)}</span>
      <b class="nowrap">{fmtBytes(it.size)}</b>
    </li>
  );
}

function KindSection({ kind, groups }: { kind: string; groups: JunkGroup[] }) {
  const copies = COPIES.has(kind);
  const all = groups.flatMap((g) => g.items);
  const surplus = all.filter((it) => !it.keep).map((it) => it.id);
  const reclaim = copies ? groups.reduce((a, g) => a + g.reclaim, 0) : all.reduce((a, it) => a + it.size, 0);
  const limit = shown.value[kind] ?? (copies ? 40 : 1);
  const grid = kind === "similar" || kind === "blank";
  return (
    <section class="jkind">
      <header class="jkind-head">
        <Tick ids={surplus} label={t(copies ? "ai.selectSurplus" : "ai.selectAll")} />
        <div class="grow">
          <b>{t("ai.kind." + kind)}</b>
          <span class="count">{copies ? t("ai.groups", { n: fmtNum(groups.length) }) : t("ai.files", { n: fmtNum(all.length) })}</span>
          <div class="muted small">{t("ai.kind." + kind + ".d")}</div>
        </div>
        <b class="nowrap">{fmtBytes(reclaim)}</b>
      </header>
      {groups.slice(0, limit).map((g) => {
        const list = copies ? g.items : g.items.slice(0, shown.value[kind + ".items"] ?? 120);
        return (
          <div class={copies ? "jgroup" : "jgroup flat"}>
            {grid ? (
              <div class="jgrid">
                {list.map((it) => (
                  <Card it={it} key={it.id} />
                ))}
              </div>
            ) : (
              <ul class="plain jlist">
                {list.map((it) => (
                  <Row it={it} key={it.id} />
                ))}
              </ul>
            )}
            {!copies && g.items.length > list.length && (
              <button type="button" class="btn small more" onClick={() => (shown.value = { ...shown.value, [kind + ".items"]: list.length + 240 })}>
                {t("ai.more", { n: fmtNum(g.items.length - list.length) })}
              </button>
            )}
          </div>
        );
      })}
      {groups.length > limit && (
        <button type="button" class="btn small more" onClick={() => (shown.value = { ...shown.value, [kind]: limit + 80 })}>
          {t("ai.moreGroups", { n: fmtNum(groups.length - limit) })}
        </button>
      )}
    </section>
  );
}

function Found({ s }: { s: JunkSummary }) {
  if (s.groups.length === 0) return <p class="muted pad">{t("ai.clean")}</p>;
  return (
    <div class="jscroll">
      {KINDS.map((k) => {
        const groups = s.groups.filter((g) => g.kind === k);
        return groups.length ? <KindSection kind={k} groups={groups} key={k} /> : null;
      })}
    </div>
  );
}

function Proposals() {
  const list = proposals.value;
  if (list.length === 0) return <p class="muted pad">{t(asking.value ? "ai.claude.working" : "ai.claude.none")}</p>;
  const order = { delete: 0, move: 1, keep: 2 } as Record<string, number>;
  const sorted = [...list].sort((a, b) => order[a.action] - order[b.action] || b.item.size - a.item.size);
  const del = list.filter((p) => p.action === "delete").map((p) => p.id);
  const mov = list.filter((p) => p.action === "move").map((p) => p.id);
  return (
    <div class="jscroll">
      <div class="jkind-head sticky">
        <span class="grow muted small">{t("ai.claude.note")}</span>
        {del.length > 0 && (
          <button type="button" class="btn small" onClick={() => (picked.value = new Set(del))}>
            {t("ai.claude.pickDelete", { n: del.length })}
          </button>
        )}
        {mov.length > 0 && (
          <button type="button" class="btn small" onClick={() => (picked.value = new Set(mov))}>
            {t("ai.claude.pickMove", { n: mov.length })}
          </button>
        )}
      </div>
      <ul class="plain jlist">
        {sorted.map((p) => (
          <li class={`jrow tall ${focus.value?.id === p.id ? "focus" : ""}`} key={p.id} onClick={() => (focus.value = p.item)}>
            {p.action === "keep" ? <span class="tick-gap" /> : <Tick ids={[p.id]} />}
            <Thumb it={p.item} size={56} />
            <div class="jrow-main">
              <div class="jrow-name">
                <span class={`chip act-${p.action}`}>{t("ai.act." + p.action)}</span>
                {p.item.name}
                {p.to && (
                  <span class="muted small">
                    <Icon name="arrow" size={10} /> {p.to}
                  </span>
                )}
              </div>
              <div class="jreason">{p.reason}</div>
              <div class="muted small jrow-path">{parent(p.item)}</div>
            </div>
            <b class="nowrap">{fmtBytes(p.item.size)}</b>
          </li>
        ))}
      </ul>
    </div>
  );
}

// ------------------------------------------------------------------ side panel

function Preview({ it }: { it: JunkItem }) {
  const p = verdicts.value.get(it.id);
  return (
    <Section title={t("ai.preview")}>
      {it.image && (
        <div class="jpreview">
          <Thumb it={it} size={260} key={it.id} />
        </div>
      )}
      <b class="wrap-any">{it.name}</b>
      <div class="muted small mono">{it.path}</div>
      <div class="muted small">
        {fmtBytes(it.size)}
        {it.w > 0 && ` · ${it.w}×${it.h}`} · {fmtDate(it.mtime)}
      </div>
      {p && (
        <div class={`callout ${p.action === "delete" ? "risk-3" : p.action === "move" ? "risk-2" : "risk-0"}`}>
          <b>
            Claude: {t("ai.act." + p.action)}
            {p.to && ` → ${p.to}`}
          </b>
          <p>{p.reason}</p>
        </div>
      )}
      <div class="actions">
        <button type="button" class="btn small" onClick={() => api.diskReveal(it.path)}>
          <Icon name="folder" size={13} /> {t("ai.reveal")}
        </button>
        {MEDIA.test(it.name) && (
          <button type="button" class="btn small" onClick={() => compressFiles([it.path])}>
            <Icon name="leaf" size={13} /> {t("cp.send")}
          </button>
        )}
      </div>
    </Section>
  );
}

function ClaudePanel() {
  const c = claude.value;
  const s = settings.value!;
  const a = answer.value;
  const log = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (log.current) log.current.scrollTop = log.current.scrollHeight;
  }, [feed.value.length]);
  return (
    <Section title={t("ai.claude.title")}>
      {c && !c.found ? (
        <div class="callout risk-2">
          <b>{t("ai.claude.missing")}</b>
          <p>{t("ai.claude.missing.d")}</p>
        </div>
      ) : (
        <div class="muted small">{c ? t("ai.claude.found", { v: c.version }) : "…"}</div>
      )}
      <label class="check">
        <input type="checkbox" checked={s.ai_images} disabled={asking.value} onChange={(e) => updateSettings((x) => (x.ai_images = (e.target as HTMLInputElement).checked))} />
        <span>
          {t("ai.opt.images")}
          <div class="muted small">{t("ai.opt.images.d")}</div>
        </span>
      </label>
      <label class="check">
        <input type="checkbox" checked={s.ai_read} disabled={asking.value} onChange={(e) => updateSettings((x) => (x.ai_read = (e.target as HTMLInputElement).checked))} />
        <span>
          {t("ai.opt.read")}
          <div class="muted small">{t("ai.opt.read.d")}</div>
        </span>
      </label>
      <label class="field-row">
        <span class="muted small">{t("ai.opt.model")}</span>
        <select value={s.ai_model} disabled={asking.value} onChange={(e) => updateSettings((x) => (x.ai_model = (e.target as HTMLSelectElement).value))}>
          <option value="haiku">Haiku — {t("ai.model.fast")}</option>
          <option value="sonnet">Sonnet — {t("ai.model.balanced")}</option>
          <option value="opus">Opus — {t("ai.model.best")}</option>
          <option value="">{t("ai.model.default")}</option>
        </select>
      </label>
      <textarea class="wish" rows={3} placeholder={t("ai.wish")} value={wish.value} disabled={asking.value} onInput={(e) => (wish.value = (e.target as HTMLTextAreaElement).value)} />
      <div class="actions">
        {asking.value ? (
          <button
            type="button"
            class="btn danger"
            disabled={stopping.value}
            onClick={() => {
              stopping.value = true;
              api.aiCancel();
            }}
          >
            <Icon name="close" size={13} /> {t("ai.claude.stop")}
          </button>
        ) : (
          <button type="button" class="btn primary" disabled={!summary.value || busy.value || !c?.found} onClick={ask}>
            <Icon name="bolt" size={13} /> {t(a && a.unseen > 0 ? "ai.claude.askMore" : "ai.claude.ask", { n: a?.unseen ?? 0 })}
          </button>
        )}
      </div>
      {(asking.value || feed.value.length > 0) && (
        <div class="feed" ref={log} role="log">
          {feed.value.map((line) => (
            <div>{line}</div>
          ))}
          {asking.value && (
            <div>
              <span class="spinner" aria-hidden="true" /> {t("ai.claude.working")}
            </div>
          )}
        </div>
      )}
      {a && !asking.value && (
        <div class="callout risk-0">
          <p>{a.summary}</p>
          <p class="muted small">{t(a.unseen > 0 ? "ai.claude.looked.more" : "ai.claude.looked", { n: fmtNum(a.looked), m: fmtNum(a.unseen) })}</p>
        </div>
      )}
    </Section>
  );
}

function Confirm() {
  if (!confirming.value) return null;
  const close = () => (confirming.value = false);
  const kept = [...picked.value].filter((id) => verdicts.value.get(id)?.action === "keep").length;
  return (
    <div class="overlay" onClick={close}>
      <div class="dialog" role="alertdialog" aria-modal="true" onClick={(e) => e.stopPropagation()}>
        <h2>{t("ai.confirm.title", { n: fmtNum(picked.value.size), v: fmtBytes(pickedSize.value) })}</h2>
        <p>{t("ai.confirm.note")}</p>
        {kept > 0 && (
          <div class="callout risk-2">
            <p>{t("ai.confirm.kept", { n: kept })}</p>
          </div>
        )}
        <p class="muted small">{t("ai.confirm.guard")}</p>
        <div class="dialog-actions">
          <button type="button" class="btn" onClick={close} autoFocus>
            {t("confirm.cancel")}
          </button>
          <button type="button" class="btn danger" onClick={() => apply("recycle")}>
            <Icon name="trash" size={13} /> {t("ai.recycle")}
          </button>
        </div>
      </div>
    </div>
  );
}

// ------------------------------------------------------------------ page

export function Assistant() {
  useEffect(() => {
    wire();
  }, []);
  const s = summary.value;
  const p = progress.value;
  const n = picked.value.size;
  return (
    <div class="dashboard disk ai">
      <div class="panel disk-top">
        <div class="drives">
          <span class="muted">{t("ai.folders")}</span>
          {folders.value.map((f) => (
            <span class={`fchip ${folder.value === f ? "on" : ""}`} title={f}>
              <button type="button" class="fchip-name" disabled={busy.value} onClick={() => (folder.value = f)}>
                <Icon name="folder" size={13} /> {tail(f)}
              </button>
              <button type="button" class="fchip-x" disabled={busy.value} aria-label={t("ai.revoke")} title={t("ai.revoke")} onClick={() => revoke(f)}>
                <Icon name="close" size={10} />
              </button>
            </span>
          ))}
          <button type="button" class="btn small" disabled={busy.value} onClick={grant}>
            <Icon name="plus" size={13} /> {t("ai.grant")}
          </button>
          <div class="grow" />
          {scanning.value ? (
            <button type="button" class="btn" onClick={() => api.junkCancel()}>
              <Icon name="close" size={13} /> {t("dk.cancel")}
            </button>
          ) : (
            <button type="button" class="btn primary" disabled={!folder.value || busy.value} onClick={startScan}>
              <Icon name={s && s.root === folder.value ? "refresh" : "search"} size={13} /> {t(s && s.root === folder.value ? "ai.rescan" : "ai.scan", { d: tail(folder.value) })}
            </button>
          )}
        </div>
        {folder.value && <div class="muted small mono">{folder.value}</div>}
        {scanning.value && p && (
          <div class="scan-progress" role="status">
            <div class={`meter ${p.total ? "" : "busy"}`}>
              <div class="fill" style={p.total ? { width: `${Math.min(100, (p.done / p.total) * 100)}%` } : undefined} />
            </div>
            <div>{t("ai.phase." + p.phase, { n: fmtNum(p.done), m: fmtNum(p.total) })}</div>
          </div>
        )}
        {!scanning.value && !s && (
          <div class="disk-intro">
            <p>{t(folders.value.length ? "ai.intro" : "ai.intro.first")}</p>
            <p class="muted small">{t("ai.intro.safe")}</p>
          </div>
        )}
        {s && (
          <div class="muted small">
            {t("ai.summary", { n: fmtNum(s.files), v: fmtBytes(s.bytes), i: fmtNum(s.images), s: Math.max(1, Math.round(s.elapsed_ms / 1000)) })}
            {s.truncated && " " + t("ai.truncated")}
          </div>
        )}
      </div>

      {s && (
        <div class="body">
          <div class="panel table-panel">
            <div class="toolbar">
              <div class="tabs" role="tablist">
                <button type="button" role="tab" aria-selected={tab.value === "found"} class={tab.value === "found" ? "active" : ""} onClick={() => (tab.value = "found")}>
                  {t("ai.tab.found")}
                </button>
                <button type="button" role="tab" aria-selected={tab.value === "claude"} class={tab.value === "claude" ? "active" : ""} onClick={() => (tab.value = "claude")}>
                  {t("ai.tab.claude")}
                  {proposals.value.length > 0 && <span class="count">{proposals.value.length}</span>}
                </button>
              </div>
            </div>
            {tab.value === "found" ? <Found s={s} /> : <Proposals />}
            <div class="clean-bar">
              <span class={n ? "" : "muted"}>{n ? t("ai.picked", { n: fmtNum(n), v: fmtBytes(pickedSize.value) }) : t("ai.picked.none")}</span>
              <span class="bar-actions">
                {applying.value && <span class="spinner" aria-hidden="true" />}
                <button type="button" class="btn" disabled={n === 0 || busy.value} onClick={() => apply("move")}>
                  <Icon name="folder" size={13} /> {t("ai.move")}
                </button>
                <button type="button" class="btn primary" disabled={n === 0 || busy.value} onClick={() => (confirming.value = true)}>
                  <Icon name="trash" size={13} /> {t("ai.recycle")}
                </button>
              </span>
            </div>
          </div>
          <aside class="panel side detail">
            <div class="detail-scroll">
              <ClaudePanel />
              {focus.value && <Preview it={focus.value} />}
            </div>
          </aside>
        </div>
      )}
      <Confirm />
    </div>
  );
}
