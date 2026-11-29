//! `GET /api/footprint` and `kagentd doctor --self` (docs/specs/footprint.md section 3): what the daemon costs now,
//! against the budgets.

use std::sync::Arc;

use axum::extract::State;
use axum::response::{IntoResponse, Response};
use axum::Json;
use kagent_core::footprint::{self, budget, procfs};
use serde_json::{json, Value};

use crate::AppState;

/// The numbers: the daemon, its helpers, the app window's scope when one is up, and the checks.
pub fn report(window_pid: Option<u32>) -> Value {
    let me = procfs::sample_self().unwrap_or_default();
    let spawns = footprint::spawn_report();
    let window = window_pid.and_then(|p| procfs::cgroup_of(std::path::Path::new("/proc"), std::path::Path::new("/sys/fs/cgroup"), &p.to_string()));
    let budgets = budget::Budgets::for_build();
    // Since the start for the CPU, the last hour for the helpers (a start spends its programs once).
    let w = budget::Window { from: procfs::Sample::default(), to: me.clone(), wall_secs: me.uptime_secs.max(1.0), helpers_started: spawns.hour_count(), window: window.clone() };
    let mut checks = budget::evaluate(&w, &budgets);
    // The helpers' budget is a rate over the last hour, not over the whole run.
    if let Some(c) = checks.iter_mut().find(|c| c.name.starts_with("helper")) {
        c.value = spawns.hour_count() as f64 * 60.0 / me.uptime_secs.clamp(1.0, 3600.0);
        c.ok = c.value <= c.limit;
    }
    json!({
        "build": if cfg!(debug_assertions) { "debug" } else { "release" },
        "idle": kagent_core::idle::idle_now(),
        "daemon": me, "window": window, "spawns": spawns, "budgets": budgets, "checks": checks,
    })
}

pub async fn get(State(st): State<Arc<AppState>>) -> Response {
    let pid = st.windows.pid();
    Json(report(pid)).into_response()
}

pub async fn get_unit() -> Response {
    Json(crate::startup::unit_status()).into_response()
}

/// The owner's click on "Update the unit".
pub async fn post_unit() -> Response {
    match crate::startup::update_unit() {
        Ok(added) => Json(json!({"added": added, "status": crate::startup::unit_status(), "note": "the limits apply at the next start of the daemon"})).into_response(),
        Err(e) => (axum::http::StatusCode::CONFLICT, Json(json!({"error": {"code": "conflict", "message": e}}))).into_response(),
    }
}

fn line(c: &Value) -> String {
    let (v, l) = (c["value"].as_f64().unwrap_or(0.0), c["limit"].as_f64().unwrap_or(0.0));
    format!("  {:<42} {:>9.1} / {:<7.1} {:<12} {}", c["name"].as_str().unwrap_or("?"), v, l, c["unit"].as_str().unwrap_or(""), if c["ok"].as_bool() == Some(true) { "ok" } else { "OVER" })
}

/// The text of `doctor --self` for a report.
pub fn render(r: &Value) -> String {
    let d = &r["daemon"];
    let mut out = format!("kagentd ({} build), up {:.0} s\n", r["build"].as_str().unwrap_or("?"), d["uptimeSecs"].as_f64().unwrap_or(0.0));
    out += &format!("  CPU time {:.1} s, helpers' CPU time {:.1} s, memory {:.1} MB, {} threads, {} open files\n", d["cpuSecs"].as_f64().unwrap_or(0.0), d["childrenCpuSecs"].as_f64().unwrap_or(0.0), d["rssKb"].as_f64().unwrap_or(0.0) / 1024.0, d["threads"], d["openFiles"]);
    let s = &r["spawns"];
    let top = |m: &Value| {
        let mut v: Vec<(String, u64)> = m.as_object().map(|o| o.iter().map(|(k, n)| (k.clone(), n.as_u64().unwrap_or(0))).collect()).unwrap_or_default();
        v.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        v.iter().take(8).map(|(k, n)| format!("{k} {n}")).collect::<Vec<_>>().join(", ")
    };
    let hour: u64 = s["lastHour"].as_object().map(|o| o.values().filter_map(Value::as_u64).sum()).unwrap_or(0);
    out += &format!("  programs started: {hour} in the last hour ({}), since start: {}\n", top(&s["lastHour"]), top(&s["total"]));
    match r["window"].as_object() {
        Some(w) => out += &format!("  app window: {:.0} MB, {:.1} s of CPU, {} processes\n", w["memoryBytes"].as_f64().unwrap_or(0.0) / 1_048_576.0, w["cpuSecs"].as_f64().unwrap_or(0.0), w["processes"]),
        None => out += "  app window: none\n",
    }
    out += &format!("  idle flag: {}\nBudgets:\n", if r["idle"].as_bool() == Some(true) { "idle" } else { "active" });
    for c in r["checks"].as_array().into_iter().flatten() {
        out += &line(c);
        out.push('\n');
    }
    out
}

/// `kagentd doctor --self`: asks the running daemon (its numbers are the daemon's, not this process's).
pub fn doctor_self() -> i32 {
    let paths = crate::paths::Paths::resolve();
    let token = std::fs::read_to_string(paths.token()).unwrap_or_default();
    let url = format!("http://127.0.0.1:{}/api/footprint", crate::paths::port());
    let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
    let got = rt.block_on(async { reqwest::Client::new().get(&url).bearer_auth(token.trim()).send().await?.error_for_status()?.json::<Value>().await });
    match got {
        Ok(r) => {
            print!("{}", render(&r));
            i32::from(r["checks"].as_array().is_some_and(|c| c.iter().any(|c| c["ok"].as_bool() == Some(false))))
        }
        Err(e) => {
            eprintln!("kagentd doctor --self: no answer from {url} ({e}). Is the daemon running?");
            2
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_report_has_the_daemon_the_programs_and_the_checks_and_renders() {
        footprint::note_spawn("nvidia-smi");
        let r = report(None);
        assert!(r["daemon"]["rssKb"].as_u64().unwrap() > 0);
        assert!(r["spawns"]["total"]["nvidia-smi"].as_u64().unwrap() >= 1);
        assert_eq!(r["checks"].as_array().unwrap().len(), 3, "no window: three rows");
        let text = render(&r);
        for want in ["programs started", "app window: none", "idle CPU", "helper programs started per minute", "daemon memory"] {
            assert!(text.contains(want), "{want}: {text}");
        }
    }

    #[test]
    fn a_row_over_budget_says_over() {
        let c = json!({"name": "x", "value": 3.0, "limit": 1.0, "unit": "MB", "ok": false});
        assert!(line(&c).ends_with("OVER"));
    }
}
