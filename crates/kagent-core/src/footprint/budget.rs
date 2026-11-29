//! The budgets of docs/specs/footprint.md section 2 and the check of a measured window against them.

use serde::Serialize;

use super::procfs::{Cgroup, Sample};

/// What "optimised" means. A debug build is allowed more (`Budgets::debug`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Budgets {
    /// Percent of one core, averaged over the window.
    pub idle_cpu_pct: f64,
    pub rss_mb: f64,
    /// Helper programs started in one minute, all together.
    pub helpers_per_minute: u64,
    /// The window of the app (a browser in a scope of its own), idle, widget shown.
    pub window_mb: f64,
    pub window_cpu_pct: f64,
    /// The daemon's unit after an hour, page cache included.
    pub unit_mb: f64,
}

impl Budgets {
    pub const RELEASE: Budgets = Budgets { idle_cpu_pct: 0.5, rss_mb: 80.0, helpers_per_minute: 1, window_mb: 300.0, window_cpu_pct: 2.0, unit_mb: 300.0 };
    /// A debug build: no optimisation, so three times the CPU and twice the memory; the number of helpers is the same.
    pub const DEBUG: Budgets = Budgets { idle_cpu_pct: 1.5, rss_mb: 160.0, helpers_per_minute: 1, window_mb: 300.0, window_cpu_pct: 2.0, unit_mb: 300.0 };

    pub fn for_build() -> Budgets {
        if cfg!(debug_assertions) { Self::DEBUG } else { Self::RELEASE }
    }
}

/// Two readings of the daemon and the helpers started between them.
#[derive(Debug, Clone)]
pub struct Window {
    pub from: Sample,
    pub to: Sample,
    pub wall_secs: f64,
    pub helpers_started: u64,
    pub window: Option<Cgroup>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Check {
    pub name: &'static str,
    pub value: f64,
    pub limit: f64,
    pub unit: &'static str,
    pub ok: bool,
}

fn check(name: &'static str, value: f64, limit: f64, unit: &'static str) -> Check {
    Check { name, value, limit, unit, ok: value <= limit }
}

/// CPU of the daemon (own time and its helpers') as percent of one core over the window.
pub fn cpu_pct(w: &Window) -> f64 {
    if w.wall_secs <= 0.0 {
        return 0.0;
    }
    let used = (w.to.cpu_secs - w.from.cpu_secs) + (w.to.children_cpu_secs - w.from.children_cpu_secs);
    used.max(0.0) / w.wall_secs * 100.0
}

/// The measured window against `b`. The window's own rows are added only when the app window exists.
pub fn evaluate(w: &Window, b: &Budgets) -> Vec<Check> {
    let mut out = vec![
        check("idle CPU (daemon and its helpers)", cpu_pct(w), b.idle_cpu_pct, "% of a core"),
        check("daemon memory (RSS)", w.to.rss_kb as f64 / 1024.0, b.rss_mb, "MB"),
        check("helper programs started per minute", w.helpers_started as f64 * 60.0 / w.wall_secs.max(1.0), b.helpers_per_minute as f64, "per minute"),
    ];
    if let Some(c) = &w.window {
        out.push(check("app window memory", c.memory_bytes as f64 / 1_048_576.0, b.window_mb, "MB"));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(cpu: f64, kids: f64, rss: u64) -> Sample {
        Sample { cpu_secs: cpu, children_cpu_secs: kids, rss_kb: rss, threads: 30, open_files: 40, uptime_secs: 100.0 }
    }

    #[test]
    fn the_helpers_cpu_counts_against_the_daemon() {
        let w = Window { from: s(10.0, 0.0, 40_000), to: s(10.1, 0.5, 41_000), wall_secs: 60.0, helpers_started: 0, window: None };
        assert!((cpu_pct(&w) - 1.0).abs() < 1e-9, "0.1 s itself + 0.5 s of helpers in 60 s");
        let c = evaluate(&w, &Budgets::RELEASE);
        assert!(!c[0].ok, "1 percent is over the 0.5 budget");
        assert!(c[1].ok && c[2].ok);
        assert!(evaluate(&w, &Budgets::DEBUG).iter().all(|c| c.ok), "the debug allowance takes it");
    }

    #[test]
    fn helpers_are_a_rate_and_the_window_row_needs_a_window() {
        let w = Window { from: s(0.0, 0.0, 1), to: s(0.0, 0.0, 90_000), wall_secs: 60.0, helpers_started: 2, window: Some(Cgroup { memory_bytes: 400 << 20, ..Default::default() }) };
        let c = evaluate(&w, &Budgets::RELEASE);
        assert_eq!(c.len(), 4);
        assert_eq!(c.iter().filter(|c| !c.ok).map(|c| c.name).collect::<Vec<_>>(), ["daemon memory (RSS)", "helper programs started per minute", "app window memory"]);
        let none = Window { window: None, ..w };
        assert_eq!(evaluate(&none, &Budgets::RELEASE).len(), 3);
    }
}
