import { signal } from "@preact/signals";
import { listen } from "@tauri-apps/api/event";
import { useEffect } from "preact/hooks";
import { api, type MediaJob, type MediaView } from "./api";
import { fmtBytes, fmtNum, t } from "./i18n";
import { settings, showToast, updateSettings, view } from "./store";
import { Icon } from "./ui";

const state = signal<MediaView | null>(null);
const dragging = signal(false);
const confirming = signal(false);
/** Asking what to do with the originals before a run starts. */
const asking = signal(false);

function start(recycle: boolean) {
  asking.value = false;
  api.mediaStart(recycle).catch((e) => showToast(String(e), "error"));
}

async function refresh() {
  const s = await api.mediaState();
  state.value = s;
  if (s.focus) view.value = "compress";
}

let wired = false;
/** Called once at start-up, so files sent from Explorer open this page even before it was visited. */
export async function wireCompress() {
  if (wired) return;
  wired = true;
  await listen("media-changed", refresh);
  await listen("media-open", () => (view.value = "compress"));
  await listen<{ paths: string[] }>("tauri://drag-drop", async (e) => {
    dragging.value = false;
    if (view.value !== "compress" || !e.payload.paths?.length) return;
    const n = await api.mediaAdd(e.payload.paths);
    if (n === 0) showToast(t("cp.none"), "error");
  });
  await listen("tauri://drag-enter", () => (dragging.value = view.value === "compress"));
  await listen("tauri://drag-leave", () => (dragging.value = false));
  await refresh();
}

/** The same file types the compressor accepts. */
export const isMedia = (name: string) =>
  /\.(jpe?g|png|bmp|tiff?|heic|webp|mp4|mov|mkv|avi|wmv|webm|m4v|mts|m2ts|ts|flv|3gp|mpg|wav|flac|aiff?|mp3|m4a|aac|ogg|opus|wma)$/i.test(name);

/** Lets other pages hand files over. */
export async function compressFiles(paths: string[]) {
  await api.mediaAdd(paths);
  view.value = "compress";
}

const noteText = (j: MediaJob) => {
  if (!j.note) return "";
  const key = "cp.note." + j.note;
  const text = t(key);
  return text === key ? j.note : text;
};

function Choice<T extends string>({ label, value, options, onPick, disabled }: { label: string; value: T; options: [T, string, string?][]; onPick: (v: T) => void; disabled: boolean }) {
  return (
    <div class="choice">
      <span class="muted small">{label}</span>
      <div class="pick" role="radiogroup" aria-label={label}>
        {options.map(([v, text, hint]) => (
          <button type="button" role="radio" aria-checked={value === v} class={value === v ? "on" : ""} title={hint} disabled={disabled} onClick={() => onPick(v)}>
            {text}
          </button>
        ))}
      </div>
    </div>
  );
}

function Engine({ s }: { s: MediaView }) {
  const f = s.ffmpeg;
  const need = s.jobs.some((j) => j.kind !== "image");
  if (f.downloading) {
    const pct = f.total ? Math.min(100, (f.got / f.total) * 100) : 0;
    return (
      <div class="ff" role="status">
        <div class="grow">
          <div>{t("cp.ff.downloading", { a: fmtBytes(f.got), b: f.total ? fmtBytes(f.total) : "?" })}</div>
          <div class={`meter ${f.total ? "" : "busy"}`}>
            <div class="fill" style={f.total ? { width: `${pct}%` } : undefined} />
          </div>
        </div>
        <button type="button" class="btn small" onClick={() => api.ffmpegRemove()}>
          {t("dk.cancel")}
        </button>
      </div>
    );
  }
  if (f.found)
    return (
      <div class="ff muted small">
        <span class="grow">{t(f.own ? "cp.ff.own" : "cp.ff.system", { v: f.version })}</span>
        {f.own && (
          <button type="button" class="btn small" disabled={s.running} title={t("cp.ff.remove.d")} onClick={() => api.ffmpegRemove().catch(() => {})}>
            <Icon name="trash" size={12} /> {t("cp.ff.remove")}
          </button>
        )}
      </div>
    );
  return (
    <div class={`ff ${need ? "callout risk-2" : "muted small"}`}>
      <span class="grow">
        {t("cp.ff.missing")}
        {f.error && <b> {t("cp.ff.err." + f.error) === "cp.ff.err." + f.error ? f.error : t("cp.ff.err." + f.error)}</b>}
      </span>
      <button type="button" class={`btn small ${need ? "primary" : ""}`} onClick={() => api.ffmpegInstall().catch((e) => showToast(String(e), "error"))}>
        {t("cp.ff.get")}
      </button>
    </div>
  );
}

function Row({ j }: { j: MediaJob }) {
  const saved = j.status === "done" ? 1 - j.out_size / j.size : 0;
  return (
    <tr class={`cp-row st-${j.status}`}>
      <td class="cp-kind">
        <span class={`chip kind-${j.kind}`}>{t("cp.kind." + j.kind)}</span>
      </td>
      <td class="cp-name">
        <div class="ellip" title={j.path}>
          {j.name}
          {j.recycled && <span class="chip">{t("cp.recycled")}</span>}
        </div>
        <div class="muted small ellip">{j.status === "done" ? j.out.split("\\").pop() : j.path.slice(0, j.path.length - j.name.length - 1)}</div>
      </td>
      <td class="num nowrap">{fmtBytes(j.size)}</td>
      <td class="cp-state">
        {j.status === "run" && (
          <>
            <div class="meter">
              <div class="fill" style={{ width: `${j.kind === "image" ? 50 : j.pct}%` }} />
            </div>
            <span class="muted small">{j.kind === "image" ? t("cp.st.run") : `${Math.round(j.pct)}%`}</span>
          </>
        )}
        {j.status === "wait" && <span class="muted small">{t("cp.st.wait")}</span>}
        {j.status === "done" && (
          <span class="nowrap">
            <b>{fmtBytes(j.out_size)}</b> <span class="good">−{Math.round(saved * 100)}%</span>
            {j.note && <span class="muted small"> · {noteText(j)}</span>}
          </span>
        )}
        {(j.status === "skip" || j.status === "fail") && (
          <span class={j.status === "fail" ? "bad small" : "muted small"} title={noteText(j)}>
            {t("cp.st." + j.status)}: {noteText(j)}
          </span>
        )}
      </td>
      <td class="cp-act">
        {j.status === "done" && (
          <button type="button" class="icon-btn small" title={t("ai.reveal")} aria-label={t("ai.reveal")} onClick={() => api.diskReveal(j.out)}>
            <Icon name="folder" size={13} />
          </button>
        )}
        {j.status !== "run" && (
          <button type="button" class="icon-btn small" title={t("cp.remove")} aria-label={t("cp.remove")} onClick={() => api.mediaRemove(j.path)}>
            <Icon name="close" size={12} />
          </button>
        )}
      </td>
    </tr>
  );
}

function Confirm({ n, size }: { n: number; size: number }) {
  if (!confirming.value) return null;
  const close = () => (confirming.value = false);
  return (
    <div class="overlay" onClick={close}>
      <div class="dialog" role="alertdialog" aria-modal="true" onClick={(e) => e.stopPropagation()}>
        <h2>{t("cp.recycle.title", { n: fmtNum(n), v: fmtBytes(size) })}</h2>
        <p>{t("cp.recycle.note")}</p>
        <div class="dialog-actions">
          <button type="button" class="btn" onClick={close} autoFocus>
            {t("confirm.cancel")}
          </button>
          <button
            type="button"
            class="btn danger"
            onClick={async () => {
              close();
              const done = await api.mediaRecycle();
              showToast(t("cp.recycle.done", { n: fmtNum(done) }));
            }}
          >
            <Icon name="trash" size={13} /> {t("ai.recycle")}
          </button>
        </div>
      </div>
    </div>
  );
}

/** Shown when a run is submitted: keep the originals, or bin each one once its copy is done? */
function AskOriginals({ n }: { n: number }) {
  if (!asking.value) return null;
  const close = () => (asking.value = false);
  return (
    <div class="overlay" onClick={close}>
      <div class="dialog" role="alertdialog" aria-modal="true" onClick={(e) => e.stopPropagation()}>
        <h2>{t("cp.ask.title")}</h2>
        <p>{t("cp.ask.note", { n: fmtNum(n) })}</p>
        <p class="muted small">{t("cp.ask.later")}</p>
        <div class="dialog-actions">
          <button type="button" class="btn" onClick={close}>
            {t("confirm.cancel")}
          </button>
          <button type="button" class="btn danger" onClick={() => start(true)}>
            <Icon name="trash" size={13} /> {t("cp.ask.recycle")}
          </button>
          <button type="button" class="btn primary" onClick={() => start(false)} autoFocus>
            {t("cp.ask.keep")}
          </button>
        </div>
      </div>
    </div>
  );
}

export function Compress() {
  useEffect(() => {
    wireCompress();
    refresh();
  }, []);
  const s = state.value;
  const cfg = settings.value!;
  if (!s) return <div class="dashboard" />;
  const jobs = s.jobs;
  const idle = !s.running;
  const waiting = jobs.filter((j) => j.status === "wait").length;
  const retry = jobs.filter((j) => j.status === "skip" || j.status === "fail").length;
  const done = jobs.filter((j) => j.status === "done");
  const before = done.reduce((a, j) => a + j.size, 0);
  const after = done.reduce((a, j) => a + j.out_size, 0);
  const originals = done.filter((j) => !j.recycled);
  const blocked = !s.ffmpeg.found && jobs.length > 0 && jobs.every((j) => j.kind !== "image" || j.status !== "wait");
  const set = (f: (x: typeof cfg) => void) => updateSettings(f);
  const pos = jobs.findIndex((j) => j.status === "run");

  return (
    <div class={`dashboard disk cp ${dragging.value ? "dropping" : ""}`}>
      <div class="panel disk-top">
        <div class="drives">
          <button type="button" class="btn primary" onClick={() => api.mediaPick()}>
            <Icon name="plus" size={13} /> {t("cp.add")}
          </button>
          <span class="muted small">{t("cp.drop")}</span>
          <div class="grow" />
          <label class="check" title={t("cp.shell.d")}>
            <input
              type="checkbox"
              checked={cfg.shell_menu}
              onChange={async (e) => {
                const on = (e.target as HTMLInputElement).checked;
                await api.shellMenuSet(on);
                settings.value = { ...settings.value!, shell_menu: on };
              }}
            />
            {t("cp.shell")}
          </label>
        </div>
        <div class="choices">
          <Choice
            label={t("cp.level")}
            value={cfg.media_level as "balanced" | "small"}
            disabled={!idle}
            options={[
              ["balanced", t("cp.level.balanced"), t("cp.level.balanced.d")],
              ["small", t("cp.level.small"), t("cp.level.small.d")],
            ]}
            onPick={(v) => set((x) => (x.media_level = v))}
          />
          <Choice
            label={t("cp.vcodec")}
            value={cfg.media_vcodec as "h264" | "hevc"}
            disabled={!idle}
            options={[
              ["h264", "H.264", t("cp.vcodec.h264.d")],
              ["hevc", "H.265", t("cp.vcodec.hevc.d")],
            ]}
            onPick={(v) => set((x) => (x.media_vcodec = v))}
          />
          <Choice
            label={t("cp.engine")}
            value={cfg.media_engine as "eco" | "fast" | "gpu"}
            disabled={!idle}
            options={[
              ["eco", t("cp.engine.eco"), t("cp.engine.eco.d")],
              ["fast", t("cp.engine.fast"), t("cp.engine.fast.d")],
              ["gpu", "GPU", t("cp.engine.gpu.d")],
            ]}
            onPick={(v) => set((x) => (x.media_engine = v))}
          />
          <Choice
            label={t("cp.audio")}
            value={cfg.media_audio as "mp3" | "m4a" | "flac"}
            disabled={!idle}
            options={[
              ["mp3", "MP3", t("cp.audio.mp3.d")],
              ["m4a", "M4A", t("cp.audio.m4a.d")],
              ["flac", "FLAC", t("cp.audio.flac.d")],
            ]}
            onPick={(v) => set((x) => (x.media_audio = v))}
          />
          <Choice
            label={t("cp.orig")}
            value={cfg.media_originals as "ask" | "keep" | "recycle"}
            disabled={!idle}
            options={[
              ["ask", t("cp.orig.ask"), t("cp.orig.ask.d")],
              ["keep", t("cp.orig.keep"), t("cp.orig.keep.d")],
              ["recycle", t("cp.orig.recycle"), t("cp.orig.recycle.d")],
            ]}
            onPick={(v) => set((x) => (x.media_originals = v))}
          />
        </div>
        <div class="muted small">
          {t("cp.level." + cfg.media_level + ".d")} {cfg.media_vcodec === "hevc" && t("cp.vcodec.hevc.d")} {t("cp.engine." + cfg.media_engine + ".d")}
        </div>
        <Engine s={s} />
      </div>

      <div class="panel table-panel cp-list">
        {jobs.length === 0 ? (
          <div class="cp-empty">
            <Icon name="file" size={28} />
            <p>{t("cp.empty")}</p>
            <p class="muted small">{t("cp.empty.safe")}</p>
          </div>
        ) : (
          <div class="jscroll">
            <table class="cp-table">
              <thead>
                <tr>
                  <th />
                  <th>{t("cp.col.file")}</th>
                  <th class="num">{t("cp.col.size")}</th>
                  <th>{t("cp.col.result")}</th>
                  <th />
                </tr>
              </thead>
              <tbody>
                {jobs.map((j) => (
                  <Row j={j} key={j.path} />
                ))}
              </tbody>
            </table>
          </div>
        )}
        <div class="clean-bar">
          <span class={jobs.length ? "" : "muted"}>
            {s.running
              ? t(s.paused ? "cp.bar.paused" : "cp.bar.running", { i: pos + 1, n: jobs.length })
              : done.length
                ? t("cp.bar.done", { n: fmtNum(done.length), a: fmtBytes(before), b: fmtBytes(after), v: fmtBytes(before - after) })
                : jobs.length
                  ? t("cp.bar.ready", { n: fmtNum(jobs.length), v: fmtBytes(jobs.reduce((a, j) => a + j.size, 0)) })
                  : t("cp.bar.none")}
          </span>
          <span class="bar-actions">
            {s.running ? (
              <>
                {!s.paused && <span class="spinner" aria-hidden="true" />}
                <button type="button" class="btn" onClick={() => api.mediaPause(!s.paused)}>
                  <Icon name={s.paused ? "play" : "pause"} size={13} /> {t(s.paused ? "cp.resume" : "cp.pause")}
                </button>
                <button type="button" class="btn danger" onClick={() => api.mediaCancel()}>
                  <Icon name="close" size={13} /> {t("dk.cancel")}
                </button>
              </>
            ) : (
              <>
                {jobs.length > 0 && (
                  <button type="button" class="btn" onClick={() => api.mediaRemove(null)}>
                    {t("cp.clear")}
                  </button>
                )}
                {originals.length > 0 && (
                  <button type="button" class="btn" onClick={() => (confirming.value = true)}>
                    <Icon name="trash" size={13} /> {t("cp.recycle", { n: fmtNum(originals.length) })}
                  </button>
                )}
                <button
                  type="button"
                  class="btn primary"
                  disabled={waiting + retry === 0}
                  title={blocked ? t("cp.ff.missing") : undefined}
                  onClick={() => (cfg.media_originals === "ask" ? (asking.value = true) : start(cfg.media_originals === "recycle"))}
                >
                  <Icon name="bolt" size={13} /> {t(waiting > 0 ? "cp.start" : retry > 0 ? "cp.retry" : "cp.start0", { n: fmtNum(waiting || retry) })}
                </button>
              </>
            )}
          </span>
        </div>
      </div>
      {dragging.value && <div class="drop-veil">{t("cp.dropHere")}</div>}
      <AskOriginals n={waiting || retry} />
      <Confirm n={originals.length} size={originals.reduce((a, j) => a + j.size, 0)} />
    </div>
  );
}
