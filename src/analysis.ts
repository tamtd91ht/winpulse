import { F, type HistPoint, type Proc, type SysStat } from "./api";
import { fmtBytes, t } from "./i18n";
import { kb, lang } from "./store";

/** Processes sharing an executable name, presented as one application. */
export interface Group {
  key: string;
  name: string;
  title: string;
  procs: Proc[];
  cpu: number;
  cpuAvg: number;
  mem: number;
  gpu: number;
  gpuMem: number;
  /** What it is doing on the GPU: [engine type, %], busiest first. */
  gpuEngs: [string, number][];
  disk: number;
  risk: number;
  cat: string;
  flags: number;
  window: boolean;
  fg: boolean;
  throttled: boolean;
  suspended: boolean;
  self: boolean;
}

/** Short name of a kind of GPU work, from the engine type Windows reports. */
export function gpuTask(eng: string): string {
  const k = eng.replace(/[_ ]\d+$/, "").replace(/[_ ]/g, "");
  const known = ["3d", "cuda", "compute", "videodecode", "videoencode", "videoprocessing", "copy"];
  return known.includes(k) ? t("gpu.t." + k) : eng;
}

/** One sentence on what that kind of work is; empty for kinds we cannot explain. */
export function gpuTaskHint(eng: string): string {
  const k = eng.replace(/[_ ]\d+$/, "").replace(/[_ ]/g, "");
  const known = ["3d", "cuda", "compute", "videodecode", "videoencode", "videoprocessing", "copy"];
  return known.includes(k) ? t("gpu.d." + k) : "";
}

export function buildGroups(procs: Proc[]): Group[] {
  const map = new Map<string, Group>();
  for (const p of procs) {
    const self = (p.flags & F.SELF) !== 0;
    const key = self ? "__self" : p.name.toLowerCase();
    let g = map.get(key);
    if (!g) {
      g = {
        key,
        name: p.name,
        title: p.desc || p.name,
        procs: [],
        cpu: 0,
        cpuAvg: 0,
        mem: 0,
        gpu: 0,
        gpuMem: 0,
        gpuEngs: [],
        disk: 0,
        risk: 0,
        cat: p.cat,
        flags: 0,
        window: false,
        fg: false,
        throttled: true,
        suspended: false,
        self,
      };
      map.set(key, g);
    }
    g.procs.push(p);
    if (g.title === g.name && p.desc) g.title = p.desc;
    g.cpu += p.cpu;
    g.cpuAvg += p.cpu_avg;
    g.mem += p.mem;
    g.gpu += p.gpu;
    g.gpuMem += p.gpu_mem;
    for (const [ty, v] of p.gpu_engs ?? []) {
      const e = g.gpuEngs.find((x) => x[0] === ty);
      if (e) e[1] = Math.min(100, e[1] + v);
      else g.gpuEngs.push([ty, v]);
    }
    g.disk += p.disk;
    g.risk = Math.max(g.risk, p.risk);
    g.flags |= p.flags;
    g.window ||= p.window;
    g.fg ||= p.fg;
    g.throttled &&= p.throttled;
    g.suspended ||= p.suspended;
  }
  const out = [...map.values()];
  for (const g of out) {
    g.gpu = Math.min(100, g.gpu);
    g.gpuEngs.sort((a, b) => b[1] - a[1]);
    g.cpu = Math.min(100, g.cpu);
    if (g.self) {
      g.name = "winpulse.exe";
      g.title = t("this.app");
    }
  }
  return out;
}

/** 0 light … 3 very heavy: how much of the machine this group is occupying. */
export function impact(g: Group, sys: SysStat): number {
  const memShare = sys.mem_total ? (g.mem / sys.mem_total) * 100 : 0;
  const cpu = Math.max(g.cpu, g.cpuAvg);
  if (cpu >= 50 || memShare >= 25 || g.gpu >= 70) return 3;
  if (cpu >= 25 || memShare >= 12 || g.gpu >= 40) return 2;
  if (cpu >= 10 || memShare >= 5 || g.gpu >= 15) return 1;
  return 0;
}

/** A single number used as the default sort: the largest normalised share. */
export function score(g: Group, sys: SysStat): number {
  const memShare = sys.mem_total ? g.mem / sys.mem_total : 0;
  return Math.max(Math.max(g.cpu, g.cpuAvg) / 50, memShare / 0.25, g.gpu / 70);
}

export type Filter = "all" | "apps" | "background" | "system";

export function matchesFilter(g: Group, f: Filter): boolean {
  const system = (g.flags & (F.WINDIR | F.SERVICE)) !== 0 || g.risk >= 3;
  switch (f) {
    case "apps":
      return g.window;
    case "background":
      return !g.window && !system;
    case "system":
      return system && !g.window;
    default:
      return true;
  }
}

export function whatIs(g: Group): string {
  if (g.self) return t("what.self");
  const e = kb.get(g.key);
  if (e && !(g.flags & F.SUSPICIOUS)) return lang.value === "en" ? e.en : e.vi;
  if (g.flags & F.WINDIR) return t("what.system");
  if (g.flags & F.SERVICE) return t("what.service");
  return g.window ? t("what.app") : t("what.bg");
}

export function killNote(g: Group): string {
  if (g.self) return t("kill.self");
  const e = kb.get(g.key);
  if (e && !(g.flags & F.SUSPICIOUS)) {
    const note = lang.value === "en" ? e.ken : e.kvi;
    if (note) return note;
  }
  if (g.risk === 2) {
    if (g.window) return t("kill.2.window");
    if (g.flags & F.SERVICE) return t("kill.2.service");
  }
  return t("kill." + g.risk);
}

export function advice(g: Group): string {
  if (g.risk >= 3) return t("adv.system");
  if (g.window) return t("adv.window");
  if (g.risk === 2) return t("adv.medium") + " " + t("adv.eco");
  return g.risk === 0 ? t("adv.safe") : t("adv.low");
}

export interface Insight {
  /** 1 warning, 2 serious, 3 critical */
  level: number;
  text: string;
  advice?: string;
  key?: string;
}

export function insights(groups: Group[], sys: SysStat, hist: HistPoint[], gpuLimit = 85): Insight[] {
  const out: Insight[] = [];
  if (sys.temp_gpu != null && sys.temp_gpu >= gpuLimit - 10) {
    const over = sys.temp_gpu >= gpuLimit;
    out.push({
      level: over ? 3 : 1,
      text: t(over ? "ins.gputemp.crit" : "ins.gputemp.warn", { v: Math.round(sys.temp_gpu), l: gpuLimit }),
      advice: over ? t("ins.gputemp.advice") : undefined,
    });
  }
  const memPct = sys.mem_total ? (sys.mem_used / sys.mem_total) * 100 : 0;
  if (memPct >= 90) out.push({ level: 3, text: t("ins.mem.crit", { p: Math.round(memPct) }) });
  else if (memPct >= 80) out.push({ level: 1, text: t("ins.mem.warn", { p: Math.round(memPct) }) });
  const commitPct = sys.commit_limit ? (sys.commit_used / sys.commit_limit) * 100 : 0;
  if (commitPct >= 90) out.push({ level: 2, text: t("ins.commit", { p: Math.round(commitPct) }) });
  const recent = hist.slice(-8);
  if (recent.length >= 5) {
    const avg = recent.reduce((a, p) => a + p.cpu, 0) / recent.length;
    if (avg >= 85) out.push({ level: avg >= 95 ? 3 : 2, text: t("ins.cpu", { p: Math.round(avg) }) });
  }

  for (const g of groups) {
    if (g.flags & F.SUSPICIOUS) {
      out.push({ level: 2, text: t("ins.suspicious", { name: g.title }), key: g.key });
    }
  }

  const heavy = groups
    .filter((g) => !g.self)
    .map((g) => ({ g, i: impact(g, sys), s: score(g, sys) }))
    .filter((x) => x.i >= 2)
    .sort((a, b) => b.s - a.s)
    .slice(0, 4);
  for (const { g, i } of heavy) {
    const memShare = sys.mem_total ? (g.mem / sys.mem_total) * 100 : 0;
    let text: string;
    if (memShare >= 12 && memShare / 25 >= g.cpuAvg / 50) {
      text = t("ins.g.mem", {
        name: g.title,
        v: fmtBytes(g.mem),
        p: Math.round(memShare),
        n: g.procs.length > 1 ? t("ins.g.n", { n: g.procs.length }) : "",
      });
    } else if (g.gpu >= 40 && g.gpu / 70 > Math.max(g.cpu, g.cpuAvg) / 50) {
      text = t("ins.g.gpu", { name: g.title, p: Math.round(g.gpu) });
    } else {
      text = t("ins.g.cpu", { name: g.title, p: Math.round(Math.max(g.cpuAvg, g.cpu)) });
    }
    out.push({ level: i === 3 ? 2 : 1, text, advice: advice(g), key: g.key });
  }
  return out.sort((a, b) => b.level - a.level).slice(0, 6);
}

/** 0 ok, 1 busy, 2 high, 3 critical */
export function health(sys: SysStat): number {
  const mem = sys.mem_total ? (sys.mem_used / sys.mem_total) * 100 : 0;
  if (mem >= 92 || sys.cpu >= 95) return 3;
  if (mem >= 85 || sys.cpu >= 85) return 2;
  if (mem >= 75 || sys.cpu >= 60) return 1;
  return 0;
}
