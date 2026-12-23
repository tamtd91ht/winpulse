import { signal } from "@preact/signals";
import { useEffect, useState } from "preact/hooks";
import { api, F, type ActionName, type Details, type LogEntry } from "./api";
import { type Group, impact, killNote, whatIs } from "./analysis";
import { fmtBytes, fmtPct, fmtRate, fmtTime, t } from "./i18n";
import { selectedKey, settings, showToast, snapshot, updateSettings } from "./store";
import type { ComponentChildren } from "preact";
import { Avatar, Icon, Meter, RiskBadge, Section, StatusGlyph } from "./ui";

export function detailText(detail: string): string {
  const [k, v] = detail.split(":");
  if (k === "cpu") return `CPU ${v}%`;
  if (k === "gpu") return `GPU ${v}%`;
  if (k === "temp") return `${v}°C`;
  if (k === "mem") return `RAM ${fmtBytes(Number(v) * 1048576)}`;
  if (k === "foreground") return t("log.fgRestore");
  if (k === "freed") return t("dk.freed", { v: fmtBytes(Number(v)) });
  return "";
}

export function errorText(code: string): string {
  const known = ["access_denied", "gone", "critical", "self", "system", "not_allowed"];
  return known.includes(code) ? t("err." + code) : t("err.other", { code });
}

export function logText(e: LogEntry): string {
  const what = e.action === "notify" ? t("a.notify") : t("a." + e.action);
  const why = e.ok ? detailText(e.detail) : errorText(e.detail);
  return `${what}: ${e.name}${why ? ` (${why})` : ""}`;
}

// ------------------------------------------------------------------ actions

interface Pending {
  name: string;
  pids: number[];
  risk: number;
  note: string;
  /// Extra warning that must be acknowledged whatever the risk level.
  warn?: string;
}
const pending = signal<Pending | null>(null);
const busy = signal(false);

async function run(name: string, pids: number[], action: ActionName) {
  busy.value = true;
  try {
    const res = await api.action(pids, action);
    // A process that vanished while being ended is a success.
    const ok = res.filter((r) => r.ok || (action === "kill" && r.error === "gone")).length;
    const firstErr = res.find((r) => !r.ok && !(action === "kill" && r.error === "gone"));
    if (ok === res.length) showToast(t("res.ok." + action, { name }));
    else if (ok === 0) showToast(errorText(firstErr!.error), "error");
    else showToast(t("res.partial", { ok, n: res.length, err: errorText(firstErr!.error) }), "error");
  } catch (e) {
    showToast(String(e), "error");
  } finally {
    busy.value = false;
  }
}

export function ConfirmDialog() {
  const p = pending.value;
  const [ack, setAck] = useState(false);
  useEffect(() => setAck(false), [p]);
  if (!p) return null;
  const needAck = p.risk >= 3 || !!p.warn;
  const close = () => (pending.value = null);
  return (
    <div class="overlay" onClick={close}>
      <div class={`dialog risk-${p.risk}`} role="alertdialog" aria-modal="true" onClick={(e) => e.stopPropagation()}>
        <h2>{t("confirm.title", { name: p.name })}</h2>
        <div class={`callout risk-${p.risk}`}>
          <RiskBadge risk={p.risk} />
          <p>{p.note}</p>
        </div>
        {p.warn && (
          <div class="callout risk-3" role="alert">
            <b>{t("confirm.shared.title")}</b>
            <p>{p.warn}</p>
          </div>
        )}
        {p.pids.length > 1 && <p>{t("confirm.n", { n: p.pids.length })}</p>}
        <p class="muted">{t("confirm.irreversible")}</p>
        {needAck && (
          <label class="check">
            <input type="checkbox" checked={ack} onChange={(e) => setAck((e.target as HTMLInputElement).checked)} />
            {t("confirm.ack")}
          </label>
        )}
        <div class="dialog-actions">
          <button type="button" class="btn" onClick={close} autoFocus>
            {t("confirm.cancel")}
          </button>
          <button
            type="button"
            class="btn danger"
            disabled={needAck && !ack}
            onClick={() => {
              close();
              run(p.name, p.pids, "kill");
            }}
          >
            {t("act.kill")}
          </button>
        </div>
      </div>
    </div>
  );
}

// ------------------------------------------------------------------ panel

function Fact({ label, children, mono }: { label: string; children: ComponentChildren; mono?: boolean }) {
  return (
    <div class="fact">
      <dt>{label}</dt>
      <dd class={mono ? "mono" : ""}>{children}</dd>
    </div>
  );
}

function Usage({ label, value, pct, note }: { label: string; value: string; pct: number; note?: string }) {
  return (
    <div class="usage">
      <div class="usage-head">
        <span>{label}</span>
        <span>
          <b>{value}</b>
          {note && <span class="muted"> · {note}</span>}
        </span>
      </div>
      <Meter value={pct} warn={50} crit={80} />
    </div>
  );
}

export function Detail({ g }: { g?: Group }) {
  const [details, setDetails] = useState<Details | null>(null);
  const [failed, setFailed] = useState(false);
  // The process that best represents the group: the one with a window, else the largest.
  const main = g ? [...g.procs].sort((a, b) => Number(b.window) - Number(a.window) || b.mem - a.mem)[0] : undefined;
  const mainPid = main?.pid;

  useEffect(() => {
    setDetails(null);
    setFailed(false);
    if (mainPid === undefined) return;
    let live = true;
    api
      .details(mainPid)
      .then((d) => live && setDetails(d))
      .catch(() => live && setFailed(true));
    return () => {
      live = false;
    };
  }, [mainPid]);

  const close = () => (selectedKey.value = null);
  if (!g || !main) {
    return (
      <aside class="panel side detail">
        <div class="detail-head">
          <div class="grow" />
          <button type="button" class="icon-btn" onClick={close} aria-label={t("d.close")}>
            <Icon name="close" />
          </button>
        </div>
        <p class="muted pad">{t("d.gone")}</p>
      </aside>
    );
  }

  const sys = snapshot.value!.sys;
  const memShare = sys.mem_total ? (g.mem / sys.mem_total) * 100 : 0;
  const imp = impact(g, sys);
  const blocked = g.risk >= 4 || g.self;
  const pids = g.procs.map((p) => p.pid);
  const excluded = settings.value?.exclusions.includes(g.key) ?? false;
  const note = killNote(g);
  // WebView2 processes of many unrelated apps land in one group: ending them all blanks every one of those apps.
  const shared = g.name.toLowerCase() === "msedgewebview2.exe";
  const askKill = (name: string, list: number[]) =>
    (pending.value = { name, pids: list, risk: g.risk, note, warn: shared && list.length > 1 ? t("confirm.shared.webview2") : undefined });
  const members = [...g.procs].sort((a, b) => b.mem - a.mem);

  return (
    <aside class="panel side detail">
      <div class="detail-head">
        <Avatar g={g} />
        <div class="grow">
          <h2>{g.title}</h2>
          <div class="sub">
            {g.name}
            {g.procs.length > 1 ? ` · ${t("procs.n", { n: g.procs.length })}` : ` · PID ${main.pid}`}
          </div>
        </div>
        <button type="button" class="icon-btn" onClick={close} aria-label={t("d.close")}>
          <Icon name="close" />
        </button>
      </div>

      <div class="detail-scroll">
        <Section title={t("d.what")}>
          <p>{whatIs(g)}</p>
          {details?.company && !g.self && <p class="muted">{t("what.by", { c: details.company })}</p>}
          {details?.title && (
            <p class="muted">
              <Icon name="window" size={13} /> {details.title}
            </p>
          )}
          {(g.flags & F.SUSPICIOUS) !== 0 && (
            <div class="callout risk-3">
              <RiskBadge risk={3} />
              <p>{t("ins.suspicious", { name: g.name })}</p>
            </div>
          )}
        </Section>

        <Section
          title={t("d.usage")}
          extra={
            <span class={`badge impact imp-${imp}`}>
              {t("impact.label")}: {t("impact." + imp)}
            </span>
          }
        >
          <Usage label="CPU" value={fmtPct(g.cpu)} pct={g.cpu} note={t("d.avg", { p: Math.round(g.cpuAvg) })} />
          <Usage label="RAM" value={fmtBytes(g.mem)} pct={memShare} note={t("d.ofTotal", { p: memShare.toFixed(1) })} />
          <Usage label="GPU" value={fmtPct(g.gpu)} pct={g.gpu} note={g.gpuMem ? fmtBytes(g.gpuMem) : undefined} />
          <div class="usage-head">
            <span>{t("col.disk")}</span>
            <b>{g.disk < 1024 ? "0 KB/s" : fmtRate(g.disk)}</b>
          </div>
        </Section>

        <Section title={t("d.kill")}>
          <div class={`callout risk-${g.risk}`}>
            <RiskBadge risk={g.risk} />
            <p>{note}</p>
            {(g.flags & F.CRITICAL_FLAG) !== 0 && <p class="muted">{t("d.reason.flag")}</p>}
            {g.fg && <p class="muted">{t("d.reason.fg")}</p>}
          </div>
          <div class="actions">
            <button type="button" class="btn danger" disabled={blocked || busy.value} onClick={() => askKill(g.title, pids)}>
              <Icon name={blocked ? "lock" : "close"} size={14} />
              {blocked ? t("act.blocked") : g.procs.length > 1 ? t("act.killAll", { n: g.procs.length }) : t("act.kill")}
            </button>
            {g.throttled ? (
              <button type="button" class="btn" disabled={blocked || busy.value} onClick={() => run(g.title, pids, "restore")}>
                <Icon name="bolt" size={14} />
                {t("act.restore")}
              </button>
            ) : (
              <button type="button" class="btn" disabled={blocked || busy.value} title={t("act.efficiency.tip")} onClick={() => run(g.title, pids, "efficiency")}>
                <Icon name="leaf" size={14} />
                {t("act.efficiency")}
              </button>
            )}
            <button type="button" class="btn" disabled={blocked || busy.value} title={t("act.trim.tip")} onClick={() => run(g.title, pids, "trim")}>
              <Icon name="broom" size={14} />
              {t("act.trim")}
            </button>
            {g.suspended ? (
              <button type="button" class="btn" disabled={busy.value} onClick={() => run(g.title, pids, "resume")}>
                <Icon name="play" size={14} />
                {t("act.resume")}
              </button>
            ) : (
              <button type="button" class="btn" disabled={blocked || g.risk >= 3 || busy.value} title={t("act.suspend.tip")} onClick={() => run(g.title, pids, "suspend")}>
                <Icon name="pause" size={14} />
                {t("act.suspend")}
              </button>
            )}
          </div>
          {!blocked && (
            <label class="check">
              <input
                type="checkbox"
                checked={excluded}
                onChange={(e) => {
                  const on = (e.target as HTMLInputElement).checked;
                  updateSettings((s) => {
                    s.exclusions = s.exclusions.filter((x) => x !== g.key);
                    if (on) s.exclusions.push(g.key);
                  });
                }}
              />
              {t("act.exclude")}
            </label>
          )}
        </Section>

        {details && details.services.length > 0 && (
          <Section title={t("d.services")}>
            <ul class="plain">
              {details.services.map(([name, display]) => (
                <li>
                  {display} <span class="muted mono">{name}</span>
                </li>
              ))}
            </ul>
          </Section>
        )}

        <Section title={t("d.facts")}>
          {!details && !failed && <p class="muted">{t("d.loading")}</p>}
          {details && !details.path && <p class="muted">{t("d.protected")}</p>}
          <dl class="facts">
            {details?.path && (
              <Fact label={t("d.path")} mono>
                {details.path}
              </Fact>
            )}
            {details?.cmdline && details.cmdline.trim() !== details.path && (
              <Fact label={t("d.cmd")} mono>
                {details.cmdline.length > 400 ? details.cmdline.slice(0, 400) + "…" : details.cmdline}
              </Fact>
            )}
            {details?.product && (
              <Fact label={t("d.product")}>
                {details.product}
                {details.version ? ` ${details.version}` : ""}
              </Fact>
            )}
            {details?.path && (
              <Fact label={t("d.sig")}>
                <span class="sig">
                  <StatusGlyph level={details.signature === "none" ? 2 : details.signature === "unknown" ? 1 : 0} />
                  {t("d.sig." + details.signature)}
                </span>
              </Fact>
            )}
            <Fact label={t("d.started")}>{fmtTime(main.start, true)}</Fact>
            {details?.parent && (
              <Fact label={t("d.parent")}>
                {details.parent[1]} <span class="muted">(PID {details.parent[0]})</span>
              </Fact>
            )}
            {details && details.priority !== "unknown" && <Fact label={t("d.priority")}>{details.priority.replace("_", " ")}</Fact>}
            <Fact label={t("d.threads")}>
              {g.procs.reduce((a, p) => a + p.threads, 0)} / {g.procs.reduce((a, p) => a + p.handles, 0).toLocaleString()}
            </Fact>
            <Fact label={t("d.commit")}>{fmtBytes(g.procs.reduce((a, p) => a + p.commit, 0))}</Fact>
          </dl>
        </Section>

        {g.procs.length > 1 && (
          <Section title={t("d.members")}>
            <table class="members">
              <thead>
                <tr>
                  <th>PID</th>
                  <th class="num">CPU</th>
                  <th class="num">RAM</th>
                  <th class="num">GPU</th>
                  <th />
                </tr>
              </thead>
              <tbody>
                {members.map((p) => (
                  <tr key={p.pid}>
                    <td>
                      {p.pid}
                      {p.window && (
                        <span class="muted" title={t("d.window")}>
                          {" "}
                          <Icon name="window" size={12} />
                        </span>
                      )}
                    </td>
                    <td class="num">{fmtPct(p.cpu)}</td>
                    <td class="num">{fmtBytes(p.mem)}</td>
                    <td class="num">{fmtPct(p.gpu)}</td>
                    <td class="num">
                      <button
                        type="button"
                        class="icon-btn small"
                        disabled={blocked || busy.value}
                        aria-label={`${t("act.kill")} PID ${p.pid}`}
                        title={`${t("act.kill")} PID ${p.pid}`}
                        onClick={() => askKill(`${g.name} (PID ${p.pid})`, [p.pid])}
                      >
                        <Icon name="close" size={12} />
                      </button>
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </Section>
        )}
      </div>
    </aside>
  );
}
