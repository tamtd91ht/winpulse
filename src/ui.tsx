import { useRef, useState } from "preact/hooks";
import type { ComponentChildren } from "preact";
import { fmtTime, t } from "./i18n";

const ICONS: Record<string, string> = {
  // 16x16, stroke icons
  search: "M7 12A5 5 0 1 0 7 2a5 5 0 0 0 0 10Zm3.5-1.5L14 14",
  close: "M3.5 3.5l9 9m0-9l-9 9",
  shield: "M8 1.5l5 2v4c0 3.2-2.1 5.6-5 7-2.9-1.4-5-3.8-5-7v-4l5-2Z",
  bolt: "M9 1.5L3.5 9H8l-1 5.5L12.5 7H8l1-5.5Z",
  leaf: "M3 13c0-6 4-10 10.5-10C13.5 9.5 10 13 3 13Zm0 0l5-5",
  pause: "M5.5 3v10m5-10v10",
  play: "M4.5 2.5v11l9-5.5-9-5.5Z",
  broom: "M10 2l4 4-3 3-4-4 3-3ZM7 5L2.5 9.5c1 2.5 2.5 4 5 5L11 9",
  window: "M2 3.5h12v9H2v-9Zm0 3h12",
  gear: "M8 10.2a2.2 2.2 0 1 0 0-4.4 2.2 2.2 0 0 0 0 4.4Zm0-8.7v2m0 9v2M1.5 8h2m9 0h2M3.4 3.4l1.4 1.4m6.4 6.4l1.4 1.4m0-9.2l-1.4 1.4M4.8 11.2l-1.4 1.4",
  plus: "M8 3v10M3 8h10",
  trash: "M3 4.5h10M6.5 4.5v-2h3v2M4.5 4.5l.5 9h6l.5-9",
  lock: "M4 7.5h8v6H4v-6Zm1.5 0V5a2.5 2.5 0 0 1 5 0v2.5",
  arrow: "M6 3.5L10.5 8 6 12.5",
  ban: "M8 14A6 6 0 1 0 8 2a6 6 0 0 0 0 12ZM3.8 3.8l8.4 8.4",
  folder: "M1.5 4.5v8h13v-7H8l-1.5-2h-5v1Z",
  file: "M4 1.5h5l3 3v10H4v-13Zm5 0v3h3",
  copy: "M5.5 5.5h8v8h-8v-8Zm-3 5v-8h8",
  refresh: "M13 8a5 5 0 1 1-1.5-3.5M13 2.5v3h-3",
  shrink: "M9.5 2.5v4h4M6.5 13.5v-4h-4M9.5 6.5L14 2M6.5 9.5L2 14",
  expand: "M10 2h4v4M6 14H2v-4M14 2L9.5 6.5M2 14l4.5-4.5",
  tray: "M3.5 6.5L8 11l4.5-4.5M2 14h12",
  rotate: "M2.5 6.5h6v7h-6v-7ZM10.5 13.5h3v-3M13.5 10.5V6a3 3 0 0 0-3-3H8m0 0l1.8-1.8M8 3l1.8 1.8",
};

export function Icon({ name, size = 16 }: { name: string; size?: number }) {
  return (
    <svg class="icon" width={size} height={size} viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
      <path d={ICONS[name]} />
    </svg>
  );
}

/** Status glyphs: shape differs per level so meaning never rests on colour alone. */
export function StatusGlyph({ level }: { level: number }) {
  // 0 good (check), 1 low (dot), 2 warning (triangle), 3 serious (diamond), 4 critical (octagon)
  const shapes = [
    <path d="M8 14A6 6 0 1 0 8 2a6 6 0 0 0 0 12Z" fill="currentColor" />,
    <circle cx="8" cy="8" r="4" fill="currentColor" />,
    <path d="M8 2l6.5 11.5h-13L8 2Z" fill="currentColor" />,
    <path d="M8 1.5L14.5 8 8 14.5 1.5 8 8 1.5Z" fill="currentColor" />,
    <path d="M5.3 1.5h5.4l3.8 3.8v5.4l-3.8 3.8H5.3l-3.8-3.8V5.3l3.8-3.8Z" fill="currentColor" />,
  ];
  const marks = [
    <path d="M5 8.2l2 2 4-4.4" stroke="var(--on-status)" stroke-width="1.6" fill="none" stroke-linecap="round" stroke-linejoin="round" />,
    null,
    <path d="M8 6.2v3.4M8 11.6v.2" stroke="#0b0b0b" stroke-width="1.6" stroke-linecap="round" />,
    <path d="M8 4.8v4M8 11v.2" stroke="#0b0b0b" stroke-width="1.6" stroke-linecap="round" />,
    <path d="M5.8 5.8l4.4 4.4m0-4.4l-4.4 4.4" stroke="#fff" stroke-width="1.6" stroke-linecap="round" />,
  ];
  return (
    <svg class={`glyph lvl-${level}`} width="14" height="14" viewBox="0 0 16 16" aria-hidden="true">
      {shapes[level]}
      {marks[level]}
    </svg>
  );
}

export function RiskBadge({ risk }: { risk: number }) {
  return (
    <span class={`badge risk risk-${risk}`}>
      <StatusGlyph level={risk} />
      {t("risk." + risk)}
    </span>
  );
}

export function Toggle({ checked, onChange, label }: { checked: boolean; onChange: (v: boolean) => void; label?: string }) {
  return (
    <button type="button" role="switch" aria-checked={checked} aria-label={label} class={`toggle ${checked ? "on" : ""}`} onClick={() => onChange(!checked)}>
      <span class="knob" />
    </button>
  );
}

/** Meter: the fill carries severity, the track is a lighter step of the same hue. */
export function Meter({ value, warn = 75, crit = 90 }: { value: number; warn?: number; crit?: number }) {
  const sev = value >= crit ? "crit" : value >= warn ? "warn" : "ok";
  return (
    <div class={`meter ${sev}`} role="meter" aria-valuenow={Math.round(value)} aria-valuemin={0} aria-valuemax={100}>
      <div class="fill" style={{ width: `${Math.max(0, Math.min(100, value))}%` }} />
    </div>
  );
}

/** A temperature, coloured once it passes `warn` / `crit` (degrees Celsius). */
export function Temp({ v, warn, crit, short }: { v: number; warn: number; crit: number; short?: boolean }) {
  const sev = v >= crit ? " crit" : v >= warn ? " warn" : "";
  return <span class={`temp${sev}`}>{Math.round(v)}°{short ? "" : "C"}</span>;
}

/** Above these a part is running hot, or close to throttling: [warn, crit] in degrees Celsius. */
export const HOT = { cpu: [80, 95], disk: [50, 60] } as const;

/** The GPU turns amber 10 degrees under the alert limit the user picked, red at it. */
export const gpuHot = (limit: number | undefined): [number, number] => [(limit ?? 85) - 10, limit ?? 85];

export interface Point {
  t: number;
  v: number;
}

const SPAN = 3 * 60 * 1000;

/** Single-series trend with a crosshair + tooltip on hover. Y axis is fixed at 0–100 %. */
export function Sparkline({ points, now, color, label }: { points: Point[]; now: number; color: string; label: string }) {
  const ref = useRef<HTMLDivElement>(null);
  const [hover, setHover] = useState<Point | null>(null);
  const W = 300;
  const H = 48;
  const x = (tm: number) => ((tm - (now - SPAN)) / SPAN) * W;
  const y = (v: number) => H - 2 - (Math.max(0, Math.min(100, v)) / 100) * (H - 4);
  const pts = points.filter((p) => p.t >= now - SPAN);
  const line = pts.map((p, i) => `${i ? "L" : "M"}${x(p.t).toFixed(1)} ${y(p.v).toFixed(1)}`).join(" ");
  const area = pts.length > 1 ? `${line} L${x(pts[pts.length - 1].t).toFixed(1)} ${H} L${x(pts[0].t).toFixed(1)} ${H} Z` : "";
  const last = pts[pts.length - 1];

  const onMove = (e: MouseEvent) => {
    const r = ref.current!.getBoundingClientRect();
    const tm = now - SPAN + ((e.clientX - r.left) / r.width) * SPAN;
    let best: Point | null = null;
    for (const p of pts) if (!best || Math.abs(p.t - tm) < Math.abs(best.t - tm)) best = p;
    setHover(best);
  };

  return (
    <div class="spark" ref={ref} onMouseMove={onMove} onMouseLeave={() => setHover(null)} role="img" aria-label={`${label}: ${t("tile.last3")}`}>
      <svg viewBox={`0 0 ${W} ${H}`} preserveAspectRatio="none">
        <line x1="0" x2={W} y1={H - 0.5} y2={H - 0.5} class="baseline" />
        <line x1="0" x2={W} y1={y(50)} y2={y(50)} class="grid" />
        {area && <path d={area} fill={color} opacity="0.1" />}
        {line && <path d={line} fill="none" stroke={color} stroke-width="2" stroke-linejoin="round" stroke-linecap="round" vector-effect="non-scaling-stroke" />}
        {hover && <line x1={x(hover.t)} x2={x(hover.t)} y1="0" y2={H} class="cross" vector-effect="non-scaling-stroke" />}
      </svg>
      {last && !hover && <span class="dot" style={{ left: `${(x(last.t) / W) * 100}%`, top: `${(y(last.v) / H) * 100}%`, background: color }} />}
      {hover && (
        <>
          <span class="dot" style={{ left: `${(x(hover.t) / W) * 100}%`, top: `${(y(hover.v) / H) * 100}%`, background: color }} />
          <span class="spark-tip" style={{ left: `${Math.max(12, Math.min(88, (x(hover.t) / W) * 100))}%` }}>
            <b>{Math.round(hover.v)}%</b> · {fmtTime(hover.t)}
          </span>
        </>
      )}
    </div>
  );
}

export function Section({ title, children, extra }: { title: string; children: ComponentChildren; extra?: ComponentChildren }) {
  return (
    <section class="section">
      <header>
        <h3>{title}</h3>
        {extra}
      </header>
      {children}
    </section>
  );
}

export function Avatar({ g }: { g: { title: string; cat: string } }) {
  const ch = (g.title.match(/[\p{L}\p{N}]/u)?.[0] ?? "?").toUpperCase();
  return <span class={`avatar cat-${g.cat}`}>{ch}</span>;
}
