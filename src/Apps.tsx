import { signal } from "@preact/signals";
import { listen } from "@tauri-apps/api/event";
import { api, type InstalledApp } from "./api";
import { fmtBytes, fmtNum, t } from "./i18n";
import { showToast } from "./store";
import { Icon } from "./ui";

const open = signal(false);
const apps = signal<InstalledApp[] | null>(null);
const loading = signal(false);
const query = signal("");
const asking = signal<InstalledApp | null>(null);
const ack = signal(false);
/** Entries whose uninstaller is open right now. */
const running = signal<Set<string>>(new Set());

async function load() {
  loading.value = true;
  try {
    apps.value = await api.appsList();
  } finally {
    loading.value = false;
  }
}

let wired = false;
async function wire() {
  if (wired) return;
  wired = true;
  await listen<{ id: string; gone: boolean }>("apps-changed", (e) => {
    const next = new Set(running.value);
    next.delete(e.payload.id);
    running.value = next;
    const app = apps.value?.find((a) => a.id === e.payload.id);
    if (app) showToast(t(e.payload.gone ? "ap.done" : "ap.kept", { n: app.name }), e.payload.gone ? "ok" : "error");
    if (open.value) load();
  });
}

function show() {
  open.value = true;
  query.value = "";
  wire();
  load();
}

function close() {
  open.value = false;
  asking.value = null;
  // Nothing is kept once the list is closed.
  apps.value = null;
}

async function uninstall(a: InstalledApp) {
  asking.value = null;
  running.value = new Set(running.value).add(a.id);
  try {
    await api.appsUninstall(a.id);
  } catch (e) {
    const next = new Set(running.value);
    next.delete(a.id);
    running.value = next;
    const key = "ap.err." + String(e);
    showToast(t(key) === key ? String(e) : t(key), "error");
    if (String(e) === "gone") load();
  }
}

const fmtDay = (d: string) => (d.length === 8 ? `${d.slice(6, 8)}/${d.slice(4, 6)}/${d.slice(0, 4)}` : "");

/** The entry point shown on the Disk page. */
export function AppsButton() {
  return (
    <button type="button" class="btn" title={t("ap.open.d")} onClick={show}>
      <Icon name="window" size={13} /> {t("ap.open")}
    </button>
  );
}

function Confirm() {
  const a = asking.value;
  if (!a) return null;
  const cancel = () => (asking.value = null);
  return (
    <div class="overlay top" onClick={cancel}>
      <div class="dialog" role="alertdialog" aria-modal="true" onClick={(e) => e.stopPropagation()}>
        <h2>{t("ap.ask", { n: a.name })}</h2>
        <div class="callout risk-3">
          <p>{t("ap.warn")}</p>
          {a.shared && <p><b>{t("ap.warn.shared")}</b></p>}
        </div>
        <p class="muted small">
          {a.store ? t("ap.how.store") : t("ap.how")} {a.machine && t("ap.how.admin")}
        </p>
        <label class="check">
          <input type="checkbox" checked={ack.value} onChange={(e) => (ack.value = (e.target as HTMLInputElement).checked)} />
          {t("ap.ack")}
        </label>
        <div class="dialog-actions">
          <button type="button" class="btn" onClick={cancel} autoFocus>
            {t("confirm.cancel")}
          </button>
          <button type="button" class="btn danger" disabled={!ack.value} onClick={() => uninstall(a)}>
            <Icon name="trash" size={13} /> {t("ap.go")}
          </button>
        </div>
      </div>
    </div>
  );
}

export function AppsDialog() {
  if (!open.value) return null;
  const all = apps.value ?? [];
  const q = query.value.trim().toLowerCase();
  const rows = q ? all.filter((a) => a.name.toLowerCase().includes(q) || a.publisher.toLowerCase().includes(q)) : all;
  const total = all.reduce((s, a) => s + a.size, 0);
  return (
    <>
      <div class="overlay" onClick={close}>
        <div class="dialog apps" role="dialog" aria-modal="true" aria-busy={loading.value} onClick={(e) => e.stopPropagation()}>
          <div class="apps-head">
            <h2>{t("ap.title")}</h2>
            <span class="muted small">{apps.value ? t("ap.count", { n: fmtNum(all.length), v: fmtBytes(total) }) : t("ap.loading")}</span>
            <div class="grow" />
            <input type="search" class="apps-search" placeholder={t("ap.search")} value={query.value} onInput={(e) => (query.value = (e.target as HTMLInputElement).value)} />
            <button type="button" class="icon-btn" title={t("ap.refresh")} aria-label={t("ap.refresh")} disabled={loading.value} onClick={load}>
              <Icon name="refresh" size={14} />
            </button>
            <button type="button" class="icon-btn" title={t("confirm.cancel")} aria-label={t("confirm.cancel")} onClick={close}>
              <Icon name="close" size={14} />
            </button>
          </div>
          <p class="muted small">{t("ap.scope")}</p>
          <div class="apps-list">
            {!apps.value && (
              <div class="meter busy">
                <div class="fill" />
              </div>
            )}
            {apps.value && rows.length === 0 && <p class="muted">{t("ap.none")}</p>}
            {rows.map((a) => {
              const busy = running.value.has(a.id);
              const meta = [a.publisher, a.version, fmtDay(a.date)].filter(Boolean).join(" · ");
              return (
                <div class="apps-row" key={a.id}>
                  <div class="apps-name">
                    <div class="ellip" title={a.name}>
                      {a.name}
                      {a.shared && <span class="chip">{t("ap.shared")}</span>}
                      {a.store && <span class="chip">Store</span>}
                    </div>
                    <div class="muted small ellip" title={a.location || undefined}>
                      {meta || a.location}
                    </div>
                  </div>
                  <span class="num nowrap">{a.size ? fmtBytes(a.size) : "—"}</span>
                  {a.location ? (
                    <button type="button" class="icon-btn small" title={t("ai.reveal")} aria-label={t("ai.reveal")} onClick={() => api.diskReveal(a.location)}>
                      <Icon name="folder" size={13} />
                    </button>
                  ) : (
                    <span />
                  )}
                  <button
                    type="button"
                    class="btn small danger-outline"
                    disabled={busy}
                    onClick={() => {
                      ack.value = false;
                      asking.value = a;
                    }}
                  >
                    {busy ? (
                      <>
                        <span class="spinner" aria-hidden="true" /> {t("ap.running")}
                      </>
                    ) : (
                      <>
                        <Icon name="trash" size={12} /> {t("ap.remove")}
                      </>
                    )}
                  </button>
                </div>
              );
            })}
          </div>
        </div>
      </div>
      <Confirm />
    </>
  );
}
