import { signal } from "@preact/signals";
import { listen } from "@tauri-apps/api/event";
import { useEffect, useRef } from "preact/hooks";
import { api } from "./api";
import { fmtBytes, t } from "./i18n";
import { snapshot, view } from "./store";
import { Icon } from "./ui";

/** The assistant: a button that floats over every page and opens a chat. */

const FAB = 48;
const EDGE = 12;
const PANEL_W = 400;
const PANEL_H = 540;
const MIN_W = 300;
const MIN_H = 320;
const KEY = "winpulse.dock";
const SIZE_KEY = "winpulse.dock.size";

interface Msg {
  role: "user" | "assistant";
  text: string;
  /** What the question was sent with. */
  shot?: boolean;
  failed?: boolean;
}

function stored(): { x: number; y: number } | null {
  try {
    const v = JSON.parse(localStorage.getItem(KEY) || "null");
    return v && typeof v.x === "number" && typeof v.y === "number" ? v : null;
  } catch {
    return null;
  }
}

function storedSize(): { w: number; h: number } {
  try {
    const v = JSON.parse(localStorage.getItem(SIZE_KEY) || "null");
    if (v && typeof v.w === "number" && typeof v.h === "number") return { w: Math.max(MIN_W, v.w), h: Math.max(MIN_H, v.h) };
  } catch {
    // fall through to the default
  }
  return { w: PANEL_W, h: PANEL_H };
}

/** The size the user gave the panel; the window may still be too small for it. */
const psize = signal(storedSize());
/** Top-left corner of the button; null means "bottom right", wherever that is for this window size. */
const pos = signal<{ x: number; y: number } | null>(stored());
const size = signal({ w: window.innerWidth, h: window.innerHeight });
const open = signal(false);
const hidden = signal(false);
const msgs = signal<Msg[]>([]);
const busy = signal(false);
const looking = signal(false);
const draft = signal("");
const readScreen = signal(true);
const withShot = signal(false);
const claude = signal<{ found: boolean; version: string } | null>(null);

const clamp = (v: number, lo: number, hi: number) => Math.min(Math.max(v, lo), Math.max(lo, hi));

/** Where the user left the button. */
function spot() {
  const { w, h } = size.value;
  // By default just above the action bar most pages end with, so it never sits on their main button.
  const p = pos.value ?? { x: w - FAB - 24, y: h - FAB - 92 };
  return { x: clamp(p.x, EDGE, w - FAB - EDGE), y: clamp(p.y, EDGE, h - FAB - EDGE) };
}

/** How far the button is raised right now so it does not sit on a page's action buttons. */
const lift = signal(0);
/** While being dragged the button follows the pointer, wherever that is. */
const moving = signal(false);

/** Where the button is drawn. */
function place() {
  const p = spot();
  return moving.value ? p : { x: p.x, y: Math.max(EDGE, p.y - lift.value) };
}

/** Steps above the bottom action bar when the button would cover one of its buttons. The saved spot is kept. */
function dodge() {
  const p = spot();
  let top = p.y;
  for (const el of document.querySelectorAll<HTMLElement>(".clean-bar button")) {
    const r = el.getBoundingClientRect();
    if (r.width === 0 || p.x >= r.right + 6 || p.x + FAB <= r.left - 6 || p.y >= r.bottom + 6 || p.y + FAB <= r.top - 6) continue;
    const bar = el.closest(".clean-bar")!.getBoundingClientRect();
    top = Math.min(top, bar.top - FAB - 8);
  }
  const next = p.y - Math.max(EDGE, top);
  if (next !== lift.value) lift.value = next;
}

let dodging = 0;
/** At most one check per frame, however often the page changes. */
function scheduleDodge() {
  if (!dodging)
    dodging = requestAnimationFrame(() => {
      dodging = 0;
      dodge();
    });
}

/** The panel sits beside the button, on whichever side has room. */
function panelPlace(b: { x: number; y: number }) {
  const { w, h } = size.value;
  const pw = Math.min(psize.value.w, w - 2 * EDGE);
  const ph = Math.min(psize.value.h, h - 2 * EDGE);
  const fit = (left: number, top: number) => ({ left: clamp(left, EDGE, w - pw - EDGE), top: clamp(top, EDGE, h - ph - EDGE), width: pw, height: ph });
  const aligned = b.x + FAB / 2 > w / 2 ? b.x + FAB - pw : b.x;
  const above = b.y - ph - 10;
  if (above >= EDGE) return fit(aligned, above);
  const below = b.y + FAB + 10;
  if (below + ph <= h - EDGE) return fit(aligned, below);
  // No room above or below: stand next to the button instead of covering it.
  const right = b.x + FAB + 10;
  const side = right + pw <= w - EDGE ? right : b.x - pw - 10;
  return fit(side, b.y + FAB / 2 - ph / 2);
}

let wired = false;
async function wire() {
  if (wired) return;
  wired = true;
  window.addEventListener("resize", () => {
    size.value = { w: window.innerWidth, h: window.innerHeight };
    scheduleDodge();
  });
  // Action bars come and go with pages, scans and selections.
  new MutationObserver(scheduleDodge).observe(document.body, { childList: true, subtree: true });
  scheduleDodge();
  await listen<{ kind: string; text: string }>("chat-event", (e) => {
    if (e.payload.kind === "look") {
      looking.value = true;
      return;
    }
    looking.value = false;
    const list = msgs.value.slice();
    const last = list[list.length - 1];
    if (last?.role === "assistant" && !last.failed) list[list.length - 1] = { ...last, text: last.text + e.payload.text };
    else list.push({ role: "assistant", text: e.payload.text });
    msgs.value = list;
  });
  await listen<{ ok: boolean; text: string; error: string; cancelled: boolean }>("chat-done", (e) => {
    const d = e.payload;
    const list = msgs.value.slice();
    const last = list[list.length - 1];
    const streaming = last?.role === "assistant" && busy.value;
    if (d.ok) {
      // The final text replaces what streamed: it is the complete answer.
      if (streaming) list[list.length - 1] = { role: "assistant", text: d.text };
      else list.push({ role: "assistant", text: d.text });
    } else if (!d.cancelled) {
      const key = "ch.err." + d.error;
      const text = t(key) === key ? t("ch.err", { e: d.error }) : t(key);
      if (streaming) list[list.length - 1] = { role: "assistant", text, failed: true };
      else list.push({ role: "assistant", text, failed: true });
    }
    msgs.value = list;
    busy.value = false;
    looking.value = false;
  });
}

function screenText() {
  const main = document.querySelector("main") as HTMLElement | null;
  const overlay = document.querySelector(".overlay .dialog") as HTMLElement | null;
  const s = snapshot.value?.sys;
  const facts = s ? `CPU ${Math.round(s.cpu)}% · RAM ${fmtBytes(s.mem_used)} / ${fmtBytes(s.mem_total)} · GPU ${Math.round(s.gpu)}%\n` : "";
  // A dialog on top is what the user is actually looking at.
  const body = (overlay ? `[dialog]\n${overlay.innerText}\n\n[page behind it]\n` : "") + (main?.innerText ?? "");
  return facts + body.replace(/\n{3,}/g, "\n\n");
}

const frame = () => new Promise((r) => requestAnimationFrame(() => r(null)));

async function send(text: string) {
  const question = text.trim();
  if (!question || busy.value) return;
  const history = msgs.value.filter((m) => !m.failed).map((m) => ({ role: m.role, text: m.text }));
  const screen = readScreen.value ? screenText() : "";
  let shot = false;
  if (withShot.value) {
    // The picture should show the app, not this panel.
    hidden.value = true;
    await frame();
    await frame();
    await new Promise((r) => setTimeout(r, 60));
    try {
      shot = await api.chatShot();
    } catch {
      shot = false;
    }
    hidden.value = false;
  }
  msgs.value = [...msgs.value, { role: "user", text: question, shot }];
  draft.value = "";
  busy.value = true;
  try {
    await api.chatAsk({ question, history, page: view.value, screen, shot });
  } catch (e) {
    busy.value = false;
    const key = "ch.err." + String(e);
    msgs.value = [...msgs.value, { role: "assistant", text: t(key) === key ? t("ch.err", { e: String(e) }) : t(key), failed: true }];
  }
}

/** Bold and inline code only: answers are asked to be plain text. */
function Rich({ text }: { text: string }) {
  const parts = text.split(/(\*\*[^*\n]+\*\*|`[^`\n]+`)/g);
  return (
    <>
      {parts.map((p) => (p.startsWith("**") && p.endsWith("**") && p.length > 4 ? <b>{p.slice(2, -2)}</b> : p.startsWith("`") && p.endsWith("`") && p.length > 2 ? <code>{p.slice(1, -1)}</code> : p))}
    </>
  );
}

function Panel({ at }: { at: { x: number; y: number } }) {
  const list = useRef<HTMLDivElement>(null);
  const input = useRef<HTMLTextAreaElement>(null);
  useEffect(() => {
    if (!claude.value) api.aiStatus().then((s) => (claude.value = s));
    input.current?.focus();
  }, []);
  useEffect(() => {
    const el = list.current;
    if (el) el.scrollTop = el.scrollHeight;
  }, [msgs.value, busy.value]);
  const p = panelPlace(at);
  // The panel grows away from the button: only the edges on its far side can be dragged.
  const hx = p.left + p.width / 2 >= at.x + FAB / 2 ? 1 : -1;
  const hy = p.top + p.height / 2 >= at.y + FAB / 2 ? 1 : -1;
  const rs = useRef<{ left: number; top: number; right: number; bottom: number } | null>(null);
  const grip = (ax: boolean, ay: boolean) => ({
    class: `dock-grip ${ax ? (hx > 0 ? "e" : "w") : ""} ${ay ? (hy > 0 ? "s" : "n") : ""}`,
    title: t("ch.resize"),
    onPointerDown: (e: PointerEvent) => {
      if (e.button !== 0) return;
      e.preventDefault();
      (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
      rs.current = { left: p.left, top: p.top, right: p.left + p.width, bottom: p.top + p.height };
    },
    onPointerMove: (e: PointerEvent) => {
      const r = rs.current;
      if (!r) return;
      const { w, h } = size.value;
      // The dragged edge follows the pointer and stops at the window edge; the opposite edge stays put.
      const pw = ax ? clamp(hx > 0 ? e.clientX - r.left : r.right - e.clientX, MIN_W, hx > 0 ? w - EDGE - r.left : r.right - EDGE) : r.right - r.left;
      const ph = ay ? clamp(hy > 0 ? e.clientY - r.top : r.bottom - e.clientY, MIN_H, hy > 0 ? h - EDGE - r.top : r.bottom - EDGE) : r.bottom - r.top;
      psize.value = { w: Math.round(pw), h: Math.round(ph) };
    },
    onPointerUp: (e: PointerEvent) => {
      if (!rs.current) return;
      rs.current = null;
      (e.currentTarget as HTMLElement).releasePointerCapture(e.pointerId);
      localStorage.setItem(SIZE_KEY, JSON.stringify(psize.value));
    },
    onPointerCancel: () => (rs.current = null),
    onDblClick: () => {
      psize.value = { w: PANEL_W, h: PANEL_H };
      localStorage.removeItem(SIZE_KEY);
    },
  });
  const missing = claude.value && !claude.value.found;
  const last = msgs.value[msgs.value.length - 1];
  const waiting = busy.value && last?.role === "user";
  return (
    <section class="dock-panel" style={{ left: `${p.left}px`, top: `${p.top}px`, width: `${p.width}px`, height: `${p.height}px` }} role="dialog" aria-label={t("ch.title")}>
      <header class="dock-head">
        <b class="grow">{t("ch.title")}</b>
        <button
          type="button"
          class="btn small"
          title={t("ch.cleanup.d")}
          onClick={() => {
            view.value = "assistant";
            open.value = false;
          }}
        >
          <Icon name="broom" size={12} /> {t("ch.cleanup")}
        </button>
        {msgs.value.length > 0 && (
          <button type="button" class="icon-btn small" title={t("ch.clear")} aria-label={t("ch.clear")} disabled={busy.value} onClick={() => (msgs.value = [])}>
            <Icon name="trash" size={13} />
          </button>
        )}
        <button type="button" class="icon-btn small" title={t("d.close")} aria-label={t("d.close")} onClick={() => (open.value = false)}>
          <Icon name="close" size={13} />
        </button>
      </header>
      <div class="dock-msgs" ref={list} aria-live="polite">
        {missing && (
          <div class="callout risk-2">
            <b>{t("ai.claude.missing")}</b>
            <p>{t("ai.claude.missing.d")}</p>
          </div>
        )}
        {msgs.value.length === 0 && !missing && (
          <div class="dock-empty">
            <p>{t("ch.hello")}</p>
            {["ch.s1", "ch.s2", "ch.s3"].map((k) => (
              <button type="button" class="dock-suggest" onClick={() => send(t(k))}>
                {t(k)}
              </button>
            ))}
            <p class="muted small">{t("ch.privacy")}</p>
          </div>
        )}
        {msgs.value.map((m) => (
          <div class={`dock-msg ${m.role} ${m.failed ? "failed" : ""}`}>
            <Rich text={m.text} />
            {m.shot && <div class="dock-tag">{t("ch.sentShot")}</div>}
          </div>
        ))}
        {(waiting || looking.value) && (
          <div class="dock-msg assistant pending">
            <span class="spinner" aria-hidden="true" /> {t(looking.value ? "ch.looking" : "ch.thinking")}
          </div>
        )}
      </div>
      <footer class="dock-foot">
        <div class="dock-opts">
          <label class="check" title={t("ch.read.d")}>
            <input type="checkbox" checked={readScreen.value} onChange={(e) => (readScreen.value = (e.target as HTMLInputElement).checked)} />
            {t("ch.read")}
          </label>
          <label class="check" title={t("ch.shot.d")}>
            <input type="checkbox" checked={withShot.value} onChange={(e) => (withShot.value = (e.target as HTMLInputElement).checked)} />
            {t("ch.shot")}
          </label>
        </div>
        <div class="dock-input">
          <textarea
            ref={input}
            rows={2}
            placeholder={t("ch.placeholder")}
            value={draft.value}
            disabled={!!missing}
            onInput={(e) => (draft.value = (e.target as HTMLTextAreaElement).value)}
            onKeyDown={(e) => {
              // Enter sends; Shift+Enter is a new line. Not while an input method is composing a word.
              if (e.key === "Enter" && !e.shiftKey && !e.isComposing) {
                e.preventDefault();
                send(draft.value);
              }
            }}
          />
          {busy.value ? (
            <button type="button" class="btn danger" onClick={() => api.chatCancel()}>
              {t("ai.claude.stop")}
            </button>
          ) : (
            <button type="button" class="btn primary" disabled={!draft.value.trim() || !!missing} onClick={() => send(draft.value)}>
              {t("ch.send")}
            </button>
          )}
        </div>
      </footer>
      <div {...grip(true, false)} />
      <div {...grip(false, true)} />
      <div {...grip(true, true)} />
    </section>
  );
}

export function Dock() {
  useEffect(() => {
    wire();
  }, []);
  const at = place();
  const drag = useRef<{ dx: number; dy: number; sx: number; sy: number; moved: boolean } | null>(null);
  return (
    <div class={`dock ${hidden.value ? "hidden" : ""}`}>
      {open.value && <Panel at={at} />}
      <button
        type="button"
        class={`dock-fab ${open.value ? "on" : ""} ${busy.value ? "busy" : ""}`}
        style={{ left: `${at.x}px`, top: `${at.y}px` }}
        title={t("ch.fab")}
        aria-label={t("ch.fab")}
        aria-expanded={open.value}
        onPointerDown={(e) => {
          if (e.button !== 0) return;
          (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
          drag.current = { dx: e.clientX - at.x, dy: e.clientY - at.y, sx: e.clientX, sy: e.clientY, moved: false };
        }}
        onPointerMove={(e) => {
          const d = drag.current;
          if (!d) return;
          // A few pixels of wobble is still a click.
          if (!d.moved && Math.hypot(e.clientX - d.sx, e.clientY - d.sy) < 5) return;
          d.moved = true;
          moving.value = true;
          pos.value = { x: e.clientX - d.dx, y: e.clientY - d.dy };
        }}
        onPointerUp={(e) => {
          const d = drag.current;
          drag.current = null;
          (e.currentTarget as HTMLElement).releasePointerCapture(e.pointerId);
          if (!d) return;
          if (d.moved) {
            const p = spot();
            pos.value = p;
            localStorage.setItem(KEY, JSON.stringify(p));
            moving.value = false;
            dodge();
          } else open.value = !open.value;
        }}
        onPointerCancel={() => {
          drag.current = null;
          moving.value = false;
        }}
        onKeyDown={(e) => {
          if (e.key === "Enter" || e.key === " ") {
            e.preventDefault();
            open.value = !open.value;
          } else if (e.key === "Escape") open.value = false;
        }}
      >
        <svg width="24" height="24" viewBox="0 0 24 24" aria-hidden="true">
          <path d="M12 3l1.9 5.1L19 10l-5.1 1.9L12 17l-1.9-5.1L5 10l5.1-1.9L12 3Z" fill="currentColor" />
          <path d="M18.5 14.5l.8 2.2 2.2.8-2.2.8-.8 2.2-.8-2.2-2.2-.8 2.2-.8.8-2.2Z" fill="currentColor" opacity="0.75" />
        </svg>
      </button>
    </div>
  );
}
