import type { ComponentChildren } from "preact";
import { api, F, type Rule, type Settings } from "./api";
import { fmtBytes, fmtPct, fmtTime, t } from "./i18n";
import { appVersion, applyUpdate, checkUpdate, elevated, groups, log, refreshLog, settings, update, updateChecking, updateReady, updateSettings, updating } from "./store";
import { detailText, errorText } from "./Detail";
import { Icon, Section, StatusGlyph, Toggle } from "./ui";

const names = (s: string) =>
  s
    .split(",")
    .map((x) => x.trim().toLowerCase())
    .filter(Boolean);

// ------------------------------------------------------------------ automation

function RuleCard({ rule, index }: { rule: Rule; index: number }) {
  const set = (mutate: (r: Rule) => void) => updateSettings((s) => mutate(s.rules[index]));
  const unit = rule.metric === "mem" ? "MB" : "%";
  const showTargets = rule.scope === "targets" || rule.action === "kill";
  return (
    <div class={`rule ${rule.enabled ? "" : "off"}`}>
      <div class="rule-head">
        <Toggle checked={rule.enabled} onChange={(v) => set((r) => (r.enabled = v))} label={rule.name} />
        <input class="rule-name" aria-label={t("au.name")} value={rule.name} onChange={(e) => set((r) => (r.name = (e.target as HTMLInputElement).value))} />
        <button type="button" class="icon-btn" aria-label={t("au.delete")} title={t("au.delete")} onClick={() => updateSettings((s) => s.rules.splice(index, 1))}>
          <Icon name="trash" />
        </button>
      </div>
      <div class="rule-line">
        <span>{t("au.when")}</span>
        <select
          value={rule.metric}
          onChange={(e) =>
            set((r) => {
              r.metric = (e.target as HTMLSelectElement).value as Rule["metric"];
              r.threshold = r.metric === "mem" ? 2048 : 30;
            })
          }
        >
          <option value="cpu">{t("m.cpu")}</option>
          <option value="mem">{t("m.mem")}</option>
          <option value="gpu">{t("m.gpu")}</option>
        </select>
        <span>{t("au.exceeds")}</span>
        <input type="number" class="num-input" min={1} value={rule.threshold} onChange={(e) => set((r) => (r.threshold = Number((e.target as HTMLInputElement).value) || r.threshold))} />
        <span>{unit}</span>
        <span>{t("au.for")}</span>
        <input type="number" class="num-input" min={5} value={rule.duration_s} onChange={(e) => set((r) => (r.duration_s = Number((e.target as HTMLInputElement).value) || r.duration_s))} />
        <span>{t("au.seconds")}</span>
      </div>
      <div class="rule-line">
        <span>{t("au.scope")}</span>
        <select value={rule.scope} onChange={(e) => set((r) => (r.scope = (e.target as HTMLSelectElement).value as Rule["scope"]))}>
          <option value="background">{t("sc.background")}</option>
          <option value="all">{t("sc.all")}</option>
          <option value="targets">{t("sc.targets")}</option>
        </select>
      </div>
      <div class="rule-line">
        <span>{t("au.then")}</span>
        <select value={rule.action} onChange={(e) => set((r) => (r.action = (e.target as HTMLSelectElement).value as Rule["action"]))}>
          <option value="notify">{t("a.notify")}</option>
          <option value="efficiency">{t("a.efficiency")}</option>
          <option value="trim">{t("a.trim")}</option>
          <option value="kill">{t("a.kill")}</option>
        </select>
        <span>· {t("au.cooldown")}</span>
        <input type="number" class="num-input" min={30} value={rule.cooldown_s} onChange={(e) => set((r) => (r.cooldown_s = Number((e.target as HTMLInputElement).value) || r.cooldown_s))} />
        <span>{t("au.seconds")}</span>
      </div>
      {showTargets && (
        <label class="field">
          <span>{t("au.targets")}</span>
          <input value={rule.targets.join(", ")} placeholder={t("au.targets.ph")} onChange={(e) => set((r) => (r.targets = names((e.target as HTMLInputElement).value)))} />
        </label>
      )}
      {rule.action === "kill" && (
        <p class="note">
          <StatusGlyph level={2} /> {t("au.killNeedsTargets")}
        </p>
      )}
      {rule.metric === "mem" && <p class="muted small">{t("au.memNote")}</p>}
      <label class="check">
        <input type="checkbox" checked={rule.pressure_only} onChange={(e) => set((r) => (r.pressure_only = (e.target as HTMLInputElement).checked))} />
        {t("au.pressure")}
      </label>
    </div>
  );
}

export function Automation() {
  const s = settings.value!;
  const addRule = () =>
    updateSettings((x) =>
      x.rules.push({
        id: "",
        name: t("au.add"),
        enabled: false,
        metric: "cpu",
        threshold: 30,
        duration_s: 60,
        scope: "background",
        targets: [],
        action: "notify",
        pressure_only: false,
        cooldown_s: 300,
      }),
    );
  return (
    <div class="page">
      <div class="panel hero">
        <div>
          <h2>{t("au.title")}</h2>
          <p class="muted">{t("au.desc")}</p>
        </div>
        <Toggle checked={s.auto_enabled} onChange={(v) => updateSettings((x) => (x.auto_enabled = v))} label={t("auto.label")} />
      </div>

      <div class="panel">
        <Section title={t("au.safety")}>
          <ul class="safety">
            {["au.s1", "au.s2", "au.s3", "au.s4", "au.s5"].map((k) => (
              <li>
                <Icon name="shield" size={14} /> {t(k)}
              </li>
            ))}
          </ul>
        </Section>
      </div>

      <div class="panel">
        <Section
          title={t("au.rules")}
          extra={
            <button type="button" class="btn small" onClick={addRule}>
              <Icon name="plus" size={13} /> {t("au.add")}
            </button>
          }
        >
          <div class="rules">
            {s.rules.map((r, i) => (
              <RuleCard key={r.id || i} rule={r} index={i} />
            ))}
          </div>
        </Section>
      </div>

      <div class="panel">
        <Section title={t("au.excl")}>
          <p class="muted">{t("au.excl.desc")}</p>
          <input class="wide" value={s.exclusions.join(", ")} placeholder={t("au.excl.ph")} onChange={(e) => updateSettings((x) => (x.exclusions = names((e.target as HTMLInputElement).value)))} />
        </Section>
      </div>
    </div>
  );
}

// ------------------------------------------------------------------ log

export function LogView() {
  const entries = log.value;
  return (
    <div class="page">
      <div class="panel">
        <Section
          title={t("log.title")}
          extra={
            entries.length > 0 && (
              <button
                type="button"
                class="btn small"
                onClick={async () => {
                  await api.clearLog();
                  refreshLog();
                }}
              >
                <Icon name="trash" size={13} /> {t("log.clear")}
              </button>
            )
          }
        >
          {entries.length === 0 ? (
            <p class="muted">{t("log.empty")}</p>
          ) : (
            <table class="log">
              <thead>
                <tr>
                  <th>{t("log.time")}</th>
                  <th>{t("log.source")}</th>
                  <th>{t("log.proc")}</th>
                  <th>{t("log.action")}</th>
                  <th>{t("log.result")}</th>
                </tr>
              </thead>
              <tbody>
                {entries.map((e) => (
                  <tr>
                    <td class="nowrap">{fmtTime(e.t, true)}</td>
                    <td>
                      {e.auto ? t("log.auto") : t("log.manual")}
                      {e.rule && <div class="muted small wrap-any">{e.rule}</div>}
                    </td>
                    <td>
                      {e.name} {e.pid > 0 && <span class="muted">PID {e.pid}</span>}
                    </td>
                    <td>
                      {t("a." + e.action)}
                      {e.ok && detailText(e.detail) && <span class="muted"> · {detailText(e.detail)}</span>}
                    </td>
                    <td>
                      <span class="sig">
                        <StatusGlyph level={e.ok ? 0 : 4} />
                        {e.ok ? t("log.ok") : errorText(e.detail)}
                      </span>
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          )}
        </Section>
      </div>
    </div>
  );
}

// ------------------------------------------------------------------ settings

function Row({ title, desc, children }: { title: string; desc?: string; children: ComponentChildren }) {
  return (
    <div class="setting">
      <div>
        <div>{title}</div>
        {desc && <div class="muted small">{desc}</div>}
      </div>
      <div class="setting-control">{children}</div>
    </div>
  );
}

export function SettingsView() {
  const s = settings.value!;
  const set = (mutate: (x: Settings) => void) => updateSettings(mutate);
  const self = groups.value.find((g) => (g.flags & F.SELF) !== 0);
  return (
    <div class="page">
      <div class="panel">
        <Section title={t("set.general")}>
          <Row title={t("set.lang")}>
            <select value={s.language} onChange={(e) => set((x) => (x.language = (e.target as HTMLSelectElement).value as Settings["language"]))}>
              <option value="vi">Tiếng Việt</option>
              <option value="en">English</option>
            </select>
          </Row>
          <Row title={t("set.theme")}>
            <select value={s.theme} onChange={(e) => set((x) => (x.theme = (e.target as HTMLSelectElement).value as Settings["theme"]))}>
              <option value="system">{t("set.theme.system")}</option>
              <option value="dark">{t("set.theme.dark")}</option>
              <option value="light">{t("set.theme.light")}</option>
            </select>
          </Row>
          <Row title={t("set.autostart")} desc={t("set.autostart.d")}>
            <Toggle checked={s.autostart} onChange={(v) => set((x) => (x.autostart = v))} label={t("set.autostart")} />
          </Row>
          <Row title={t("set.tray")} desc={t("set.tray.d")}>
            <Toggle checked={s.close_to_tray} onChange={(v) => set((x) => (x.close_to_tray = v))} label={t("set.tray")} />
          </Row>
          <Row title={t("set.notif")}>
            <Toggle checked={s.notifications} onChange={(v) => set((x) => (x.notifications = v))} label={t("set.notif")} />
          </Row>
          <Row title={t("set.gputemp")} desc={t("set.gputemp.d")}>
            <select
              value={s.gpu_temp_limit}
              disabled={!s.gpu_temp_alert}
              aria-label={t("set.gputemp.limit")}
              onChange={(e) => set((x) => (x.gpu_temp_limit = Number((e.target as HTMLSelectElement).value)))}
            >
              {[70, 75, 80, 85, 90, 95].map((v) => (
                <option value={v}>{v}°C</option>
              ))}
            </select>
            <Toggle checked={s.gpu_temp_alert} onChange={(v) => set((x) => (x.gpu_temp_alert = v))} label={t("set.gputemp")} />
          </Row>
        </Section>
      </div>

      <div class="panel">
        <Section title={t("set.perf")}>
          <p class="muted">{t("set.perf.d")}</p>
          <Row title={t("set.active")}>
            <select value={s.active_interval_ms} onChange={(e) => set((x) => (x.active_interval_ms = Number((e.target as HTMLSelectElement).value)))}>
              {[1000, 2000, 3000, 5000].map((v) => (
                <option value={v}>{t("set.every", { n: v / 1000 })}</option>
              ))}
            </select>
          </Row>
          <Row title={t("set.bg")}>
            <select value={s.bg_interval_ms} onChange={(e) => set((x) => (x.bg_interval_ms = Number((e.target as HTMLSelectElement).value)))}>
              {[3000, 5000, 10000, 30000].map((v) => (
                <option value={v}>{t("set.every", { n: v / 1000 })}</option>
              ))}
            </select>
          </Row>
          {self && (
            <Row title={t("set.self")}>
              <b>
                CPU {fmtPct(self.cpuAvg)} · RAM {fmtBytes(self.mem)}
              </b>
            </Row>
          )}
        </Section>
      </div>

      <div class="panel">
        <Section title={elevated.value ? t("admin.on") : t("admin.off")}>
          <p class="muted">{t("admin.hint")}</p>
          <div class="actions">
            {!elevated.value && (
              <button type="button" class="btn" onClick={() => api.relaunchAdmin()}>
                <Icon name="shield" size={14} /> {t("admin.off")}
              </button>
            )}
            <button type="button" class="btn" onClick={() => api.quit()}>
              <Icon name="close" size={14} /> {t("set.quit")}
            </button>
          </div>
          <p class="muted small">{t("set.version", { v: appVersion.value })}</p>
          {update.value?.supported && (
            <>
              <p class="muted">
                {updateReady.value
                  ? `${update.value.behind > 0 ? t("upd.remote", { n: update.value.behind }) : t("upd.local")} ${t("upd.hint")}`
                  : update.value.offline
                    ? t("upd.offline")
                    : t("upd.none")}
              </p>
              <div class="actions">
                {updateReady.value && (
                  <button type="button" class="btn primary" disabled={updating.value} onClick={applyUpdate}>
                    <Icon name="refresh" size={14} /> {updating.value ? t("upd.busy") : t("upd.btn")}
                  </button>
                )}
                <button type="button" class="btn" disabled={updateChecking.value} onClick={checkUpdate}>
                  {updateChecking.value ? t("upd.checking") : t("upd.check")}
                </button>
              </div>
            </>
          )}
        </Section>
      </div>
    </div>
  );
}
