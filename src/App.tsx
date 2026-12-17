import { health } from "./analysis";
import { api } from "./api";
import { Dashboard } from "./Dashboard";
import { Assistant } from "./Assistant";
import { Compress } from "./Compress";
import { ConfirmDialog } from "./Detail";
import { Disk } from "./Disk";
import { Dock } from "./Dock";
import { t } from "./i18n";
import { Automation, LogView, SettingsView } from "./Pages";
import { applyUpdate, compact, elevated, ready, refreshLog, settings, snapshot, toast, update, updateReady, setCompact, updateSettings, updating, view, type View } from "./store";
import { Icon, StatusGlyph, Toggle } from "./ui";
import { Widget } from "./Widget";

const HEALTH = ["health.ok", "health.busy", "health.high", "health.critical"];
// health level -> status glyph level (good, warning, serious, critical)
const HEALTH_GLYPH = [0, 2, 3, 4];

function Header() {
  const s = settings.value!;
  const sys = snapshot.value?.sys;
  const h = sys ? health(sys) : 0;
  // The assistant is the floating button, not a tab; its folder clean-up page opens from there.
  const tabs: View[] = ["dashboard", "disk", "compress", "automation", "log", "settings"];
  return (
    <header class="topbar">
      <div class="brand">
        <svg width="22" height="22" viewBox="0 0 24 24" aria-hidden="true">
          <rect x="1" y="1" width="22" height="22" rx="6" fill="var(--accent)" />
          <path d="M5 12.5h3.5l2-5 3 9.5 2-6 1 1.5H19" fill="none" stroke="#fff" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" />
        </svg>
        <span>WinPulse</span>
      </div>
      <nav class="nav">
        {tabs.map((v) => (
          <button
            type="button"
            class={view.value === v ? "active" : ""}
            onClick={() => {
              view.value = v;
              if (v === "log") refreshLog();
            }}
          >
            {t("nav." + v)}
          </button>
        ))}
      </nav>
      <div class="grow" />
      {updateReady.value && (
        <button
          type="button"
          class="btn small primary"
          disabled={updating.value}
          title={`${update.value!.behind > 0 ? t("upd.remote", { n: update.value!.behind }) : t("upd.local")} ${t("upd.hint")}`}
          onClick={applyUpdate}
        >
          <Icon name="refresh" size={13} /> {updating.value ? t("upd.busy") : t("upd.btn")}
        </button>
      )}
      {sys && (
        <span class={`pill health-${h}`}>
          <StatusGlyph level={HEALTH_GLYPH[h]} />
          {t(HEALTH[h])}
        </span>
      )}
      <label class="auto-switch" title={t("au.desc")}>
        <span>{t("auto.label")}</span>
        <Toggle checked={s.auto_enabled} onChange={(v) => updateSettings((x) => (x.auto_enabled = v))} label={t("auto.label")} />
      </label>
      {elevated.value ? (
        <span class="pill" title={t("admin.hint")}>
          <Icon name="shield" size={13} /> {t("admin.on")}
        </span>
      ) : (
        <button type="button" class="btn small" title={t("admin.hint")} onClick={() => api.relaunchAdmin()}>
          <Icon name="shield" size={13} /> {t("admin.off")}
        </button>
      )}
      <button type="button" class="btn small btn-icon" title={t("widget.hide")} aria-label={t("widget.hide")} onClick={() => api.hide()}>
        <Icon name="tray" size={14} />
      </button>
      <button type="button" class="btn small btn-icon" title={t("widget.btn")} aria-label={t("widget.btn")} onClick={() => setCompact(true)}>
        <Icon name="shrink" size={14} />
      </button>
    </header>
  );
}

export function App() {
  if (!ready.value || !settings.value) {
    return (
      <>
        <div class="loading">WinPulse…</div>
        {toast.value && <div class={`toast ${toast.value.kind}`}>{toast.value.text}</div>}
      </>
    );
  }
  document.documentElement.classList.toggle("compact", compact.value);
  if (compact.value) return <Widget />;
  return (
    <>
      <Header />
      <main>
        {view.value === "dashboard" && <Dashboard />}
        {view.value === "disk" && <Disk />}
        {view.value === "assistant" && <Assistant />}
        {view.value === "compress" && <Compress />}
        {view.value === "automation" && <Automation />}
        {view.value === "log" && <LogView />}
        {view.value === "settings" && <SettingsView />}
      </main>
      <ConfirmDialog />
      <Dock />
      {toast.value && (
        <div class={`toast ${toast.value.kind}`} role="status">
          {toast.value.text}
        </div>
      )}
    </>
  );
}
