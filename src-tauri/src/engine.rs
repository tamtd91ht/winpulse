//! Background automation: evaluates the user's rules against each sample.
//!
//! Safety comes first and is not configurable: every action goes through
//! `actions::guard`, the app in the foreground is never touched, automatic kills need
//! the process to be named explicitly in the rule, and kills are rate limited.

use std::collections::{HashMap, HashSet, VecDeque};
use std::time::{Duration, Instant};

use crate::actions::{self, Action};
use crate::config::{LogEntry, Rule, Settings, Shared};
use crate::risk;
use crate::sampler::{now_ms, Proc, Snapshot};

const MAX_KILLS_PER_MIN: usize = 3;

pub struct Engine {
    over: HashMap<String, Instant>,
    cool: HashMap<String, Instant>,
    kills: VecDeque<Instant>,
}

struct Candidate<'a> {
    key: String,
    name: String,
    procs: Vec<&'a Proc>,
    value: f64,
}

fn eligible(p: &Proc, rule: &Rule, action: Action, excl: &HashSet<&str>) -> bool {
    if actions::guard(p, action, true).is_err() {
        return false;
    }
    if p.suspended || excl.contains(&*p.lname) || (action == Action::Efficiency && p.throttled) {
        return false;
    }
    match rule.scope.as_str() {
        "background" => !p.window,
        "targets" => rule.targets.iter().any(|t| t == &*p.lname),
        _ => true,
    }
}

impl Engine {
    pub fn new() -> Self {
        Engine { over: HashMap::new(), cool: HashMap::new(), kills: VecDeque::new() }
    }

    pub fn run(&mut self, snap: &Snapshot, s: &Settings, shared: &Shared) -> Vec<LogEntry> {
        let now = Instant::now();
        let mut out = Vec::new();
        if !snap.full {
            return out;
        }

        // An app the user switched to must not stay throttled.
        {
            let mut th = shared.throttled.lock().unwrap();
            let alive: HashMap<u32, i64> = snap.procs.iter().map(|p| (p.pid, p.start)).collect();
            th.retain(|pid, start| alive.get(pid) == Some(start));
            let fg_names: HashSet<&str> = snap.procs.iter().filter(|p| p.fg).map(|p| &*p.lname).collect();
            if !fg_names.is_empty() {
                for p in snap.procs.iter().filter(|p| p.throttled && fg_names.contains(&*p.lname)) {
                    let ok = actions::apply(p.pid, Action::Restore).is_ok();
                    th.remove(&p.pid);
                    out.push(LogEntry {
                        t: now_ms(),
                        rule: String::new(),
                        name: p.name.to_string(),
                        pid: p.pid,
                        action: "restore".into(),
                        ok,
                        detail: "foreground".into(),
                        auto: true,
                    });
                }
            }
        }

        let mem_ratio = if snap.sys.mem_total > 0 {
            snap.sys.mem_used as f64 / snap.sys.mem_total as f64
        } else {
            0.0
        };
        let pressure = snap.sys.cpu >= 80.0 || mem_ratio >= 0.85;
        let excl: HashSet<&str> = s.exclusions.iter().map(|x| x.as_str()).collect();
        let mut new_over: HashMap<String, Instant> = HashMap::new();

        for rule in s.rules.iter().filter(|r| r.enabled) {
            if rule.pressure_only && !pressure {
                continue;
            }
            let action = match rule.action.as_str() {
                "efficiency" => Some(Action::Efficiency),
                "trim" => Some(Action::Trim),
                "kill" => Some(Action::Kill),
                _ => None, // notify
            };
            // Notifications are harmless, but still respect the guard so we never nag about
            // things the user cannot act on.
            let probe = action.unwrap_or(Action::Trim);

            let mut cands: Vec<Candidate> = Vec::new();
            if rule.metric == "mem" {
                // Memory is judged per application: all processes sharing a name.
                let mut groups: HashMap<&str, Vec<&Proc>> = HashMap::new();
                for p in &snap.procs {
                    groups.entry(&*p.lname).or_default().push(p);
                }
                for (lname, members) in groups {
                    if members.iter().any(|p| p.fg) {
                        continue;
                    }
                    if !members.iter().all(|p| eligible(p, rule, probe, &excl)) {
                        continue;
                    }
                    let total: u64 = members.iter().map(|p| p.mem).sum();
                    cands.push(Candidate {
                        key: lname.to_string(),
                        name: members[0].name.to_string(),
                        value: total as f64 / 1_048_576.0,
                        procs: members,
                    });
                }
            } else {
                for p in &snap.procs {
                    let value = if rule.metric == "gpu" { p.gpu } else { p.cpu } as f64;
                    if value < rule.threshold || !eligible(p, rule, probe, &excl) {
                        continue;
                    }
                    cands.push(Candidate { key: p.pid.to_string(), name: p.name.to_string(), procs: vec![p], value });
                }
            }

            for c in cands {
                if c.value < rule.threshold {
                    continue;
                }
                let key = format!("{}|{}", rule.id, c.key);
                let since = self.over.get(&key).copied().unwrap_or(now);
                new_over.insert(key.clone(), since);
                if now.duration_since(since) < Duration::from_secs(rule.duration_s as u64) {
                    continue;
                }
                if let Some(t) = self.cool.get(&key) {
                    if now.duration_since(*t) < Duration::from_secs(rule.cooldown_s as u64) {
                        continue;
                    }
                }
                self.cool.insert(key, now);
                let detail = format!("{}:{}", rule.metric, c.value.round() as i64);

                let mut act = action;
                if act == Some(Action::Kill) {
                    let lname = &*c.procs[0].lname;
                    while self.kills.front().is_some_and(|t| now.duration_since(*t) > Duration::from_secs(60)) {
                        self.kills.pop_front();
                    }
                    let named = rule.targets.iter().any(|t| t == lname);
                    let known_safe = c.procs.iter().all(|p| p.risk <= risk::MEDIUM);
                    if !named || !known_safe || self.kills.len() >= MAX_KILLS_PER_MIN {
                        act = None; // downgrade to a notification
                    } else {
                        self.kills.push_back(now);
                    }
                }

                match act {
                    None => out.push(LogEntry {
                        t: now_ms(),
                        rule: rule.name.clone(),
                        name: c.name.clone(),
                        pid: c.procs[0].pid,
                        action: "notify".into(),
                        ok: true,
                        detail,
                        auto: true,
                    }),
                    Some(a) => {
                        let mut ok_any = false;
                        let mut err = String::new();
                        for p in &c.procs {
                            if a == Action::Efficiency && p.throttled {
                                continue;
                            }
                            match actions::apply(p.pid, a) {
                                Ok(()) => {
                                    ok_any = true;
                                    if a == Action::Efficiency {
                                        shared.throttled.lock().unwrap().insert(p.pid, p.start);
                                    }
                                }
                                Err(e) => err = e,
                            }
                        }
                        out.push(LogEntry {
                            t: now_ms(),
                            rule: rule.name.clone(),
                            name: c.name.clone(),
                            pid: c.procs[0].pid,
                            action: a.as_str().into(),
                            ok: ok_any,
                            detail: if ok_any { detail } else { err },
                            auto: true,
                        });
                    }
                }
            }
        }

        self.over = new_over;
        self.cool.retain(|_, t| now.duration_since(*t) < Duration::from_secs(86_400));
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sampler::SysStat;
    use std::sync::{Arc, Mutex};

    fn proc(pid: u32, name: &str, cpu: f32, mem_mb: u64) -> Proc {
        Proc {
            pid,
            ppid: 0,
            name: name.into(),
            lname: name.to_lowercase().into(),
            desc: None,
            path: None,
            cpu,
            cpu_avg: cpu,
            mem: mem_mb * 1_048_576,
            ws: 0,
            commit: 0,
            gpu: 0.0,
            gpu_mem: 0,
            gpu_engs: Vec::new(),
            disk: 0,
            threads: 1,
            handles: 1,
            session: 1,
            start: 1,
            risk: risk::LOW,
            cat: "app",
            flags: 0,
            window: false,
            fg: false,
            throttled: false,
            suspended: false,
        }
    }

    fn shared() -> Shared {
        let (tx, _rx) = std::sync::mpsc::channel();
        Shared {
            settings: Mutex::new(Settings::default()),
            last: Mutex::new(Arc::new(Snapshot::default())),
            history: Mutex::new(Default::default()),
            log: Mutex::new(Default::default()),
            throttled: Mutex::new(HashMap::new()),
            suspended: Mutex::new(HashMap::new()),
            sig_cache: Mutex::new(HashMap::new()),
            wake: tx,
            dir: std::env::temp_dir().join("winpulse-test"),
            elevated: false,
        }
    }

    fn rule(metric: &str, threshold: f64, action: &str) -> Rule {
        Rule {
            id: "t".into(),
            name: "test".into(),
            metric: metric.into(),
            threshold,
            duration_s: 0,
            scope: "all".into(),
            action: action.into(),
            ..Default::default()
        }
    }

    fn run(procs: Vec<Proc>, rules: Vec<Rule>, exclusions: Vec<String>) -> Vec<LogEntry> {
        let snap = Snapshot {
            sys: SysStat { mem_total: 16 << 30, mem_used: 8 << 30, ..Default::default() },
            procs,
            full: true,
        };
        let s = Settings { auto_enabled: true, rules, exclusions, ..Default::default() };
        Engine::new().run(&snap, &s, &shared())
    }

    #[test]
    fn never_touches_protected_foreground_or_excluded() {
        let mut system = proc(1, "svchost.exe", 90.0, 100);
        system.risk = risk::HIGH;
        let mut critical = proc(2, "csrss.exe", 90.0, 100);
        critical.risk = risk::CRITICAL;
        let mut security = proc(3, "avp.exe", 90.0, 100);
        security.flags = risk::F_SECURITY;
        let mut fg = proc(4, "game.exe", 90.0, 100);
        fg.fg = true;
        let mut me = proc(5, "winpulse.exe", 90.0, 100);
        me.flags = risk::F_SELF;
        let excluded = proc(6, "obs64.exe", 90.0, 100);
        let hog = proc(7, "hog.exe", 90.0, 100);
        let out = run(
            vec![system, critical, security, fg, me, excluded, hog],
            vec![rule("cpu", 20.0, "notify")],
            vec!["obs64.exe".into()],
        );
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].name, "hog.exe");
        assert_eq!(out[0].detail, "cpu:90");
    }

    #[test]
    fn kill_requires_an_explicitly_named_target() {
        // PIDs that do not exist, so even a kill attempt cannot hit anything real.
        let out = run(vec![proc(0xFFFF_FFF0, "hog.exe", 90.0, 100)], vec![rule("cpu", 20.0, "kill")], vec![]);
        assert_eq!(out[0].action, "notify", "unnamed process must only be reported");

        let mut named = rule("cpu", 20.0, "kill");
        named.targets = vec!["hog.exe".into()];
        let out = run(vec![proc(0xFFFF_FFF0, "hog.exe", 90.0, 100)], vec![named], vec![]);
        assert_eq!(out[0].action, "kill");
        assert!(!out[0].ok, "the pid does not exist");
    }

    #[test]
    fn memory_is_summed_per_app_and_duration_is_respected() {
        let procs = vec![proc(10, "chrome.exe", 0.0, 900), proc(11, "chrome.exe", 0.0, 900), proc(12, "small.exe", 0.0, 900)];
        let out = run(procs.clone(), vec![rule("mem", 1500.0, "notify")], vec![]);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].name, "chrome.exe");
        assert_eq!(out[0].detail, "mem:1800");

        let mut slow = rule("mem", 1500.0, "notify");
        slow.duration_s = 60;
        assert!(run(procs, vec![slow], vec![]).is_empty(), "must stay over the threshold for the duration");
    }

    #[test]
    fn pressure_only_rules_wait_for_pressure() {
        let mut r = rule("cpu", 20.0, "notify");
        r.pressure_only = true;
        assert!(run(vec![proc(7, "hog.exe", 90.0, 100)], vec![r], vec![]).is_empty());
    }
}
