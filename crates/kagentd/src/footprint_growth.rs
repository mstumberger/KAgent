//! The growth sweep of the daemon (docs/specs/footprint.md section 7.2): the loop that runs `kagent_core::footprint::growth::sweep` every
//! `footprint.sweepHours`, folds big write-ahead logs into their databases, keeps the last report, and the two routes. The sweep is
//! the daemon's own timer and the owner's button: no tool and no agent route reaches it.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;

use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use kagent_core::footprint::growth::{self, Report, Trimmed};
use serde_json::json;

use crate::settings::Settings;
use crate::AppState;

/// The first sweep is this long after the start (nothing walks the disk in the first minutes, `startup_order.rs`).
pub const FIRST_AFTER: Duration = Duration::from_secs(600);
/// A sweep that has been waiting for the daemon to be idle goes anyway after this long.
pub const IDLE_WAIT_SECS: i64 = 6 * 3600;

pub struct Growth {
    data: PathBuf,
    settings: Arc<RwLock<Settings>>,
    last: Mutex<Option<Report>>,
    running: AtomicBool,
    clock: Arc<dyn Fn() -> i64 + Send + Sync>,
}

pub struct Busy;

impl Growth {
    pub fn new(data: PathBuf, settings: Arc<RwLock<Settings>>) -> Arc<Self> {
        let last = std::fs::read(data.join("footprint-sweep.json")).ok().and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok()).and_then(report_of);
        Arc::new(Self { data, settings, last: Mutex::new(last), running: AtomicBool::new(false), clock: Arc::new(|| chrono::Utc::now().timestamp()) })
    }

    #[cfg(test)]
    pub fn with_clock(self: Arc<Self>, clock: Arc<dyn Fn() -> i64 + Send + Sync>) -> Arc<Self> {
        let me = Arc::try_unwrap(self).ok().expect("one owner");
        Arc::new(Self { clock, ..me })
    }

    pub fn now(&self) -> i64 {
        (self.clock)()
    }

    pub fn last(&self) -> Option<Report> {
        self.last.lock().unwrap().clone()
    }

    pub fn running(&self) -> bool {
        self.running.load(Ordering::SeqCst)
    }

    pub fn data(&self) -> &std::path::Path {
        &self.data
    }

    pub fn config(&self) -> crate::footprint_settings::FootprintSection {
        self.settings.read().unwrap().footprint_config()
    }

    /// One sweep now. `Err(Busy)` while another runs. The report is kept, saved and logged.
    pub async fn sweep_now(self: &Arc<Self>) -> Result<Report, Busy> {
        if self.running.swap(true, Ordering::SeqCst) {
            return Err(Busy);
        }
        let (data, caps, now) = (self.data.clone(), self.config().caps(), self.now());
        let report = tokio::task::spawn_blocking(move || {
            let mut r = growth::sweep(&data, &caps, now);
            fold_logs(&data, &mut r);
            r.stores = growth::measure(&data, &caps);
            r
        })
        .await
        .unwrap_or_default();
        *self.last.lock().unwrap() = Some(report.clone());
        let _ = std::fs::write(self.data.join("footprint-sweep.json"), serde_json::to_vec(&report).unwrap_or_default());
        tracing::info!("growth sweep: {}", report.line());
        for e in &report.errors {
            tracing::warn!("growth sweep: {}: {}", e.store, e.why);
        }
        self.running.store(false, Ordering::SeqCst);
        Ok(report)
    }
}

fn report_of(v: serde_json::Value) -> Option<Report> {
    let at = v.get("at")?.as_i64()?;
    let list = |k: &str| -> Vec<growth::Skipped> { v.get(k).and_then(|a| a.as_array()).into_iter().flatten().filter_map(|i| Some(growth::Skipped { store: i.get("store")?.as_str()?.into(), why: i.get("why")?.as_str()?.into() })).collect() };
    let trimmed = v.get("trimmed").and_then(|a| a.as_array()).into_iter().flatten().filter_map(|t| Some(Trimmed { store: t.get("store")?.as_str()?.into(), files: t.get("files")?.as_u64()?, bytes: t.get("bytes")?.as_u64()? })).collect();
    Some(Report { at, trimmed, skipped: list("skipped"), errors: list("errors"), stores: Vec::new() })
}

/// Fold the write-ahead log of each database over its cap into the database (`PRAGMA wal_checkpoint(TRUNCATE)`): no row is removed.
fn fold_logs(data: &std::path::Path, report: &mut Report) {
    let mut done = Trimmed { store: "database logs".into(), ..Default::default() };
    for (wal, len) in growth::wal_files(data) {
        if len <= growth::WAL_MAX {
            continue;
        }
        let db = PathBuf::from(wal.to_string_lossy().trim_end_matches("-wal").to_string());
        let folded = rusqlite::Connection::open_with_flags(&db, rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE).and_then(|c| {
            c.busy_timeout(Duration::from_secs(2))?;
            c.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))
        });
        match folded {
            Ok(()) => {
                done.files += 1;
                done.bytes += len;
            }
            Err(e) => report.errors.push(growth::Skipped { store: "database logs".into(), why: format!("{}: {e}", db.display()) }),
        }
    }
    if done.files > 0 {
        report.trimmed.push(done);
    }
}

/// When the next sweep is due: `sweepHours` after the last one, or `first` after the start when there is none. Pure.
pub fn next_due(last_at: Option<i64>, started_at: i64, hours: u32, first: i64) -> i64 {
    match last_at {
        Some(at) => at + i64::from(hours) * 3600,
        None => started_at + first,
    }
}

/// A due sweep goes when the daemon is idle, or when it has waited `IDLE_WAIT_SECS` for that. Pure.
pub fn may_run(due: i64, now: i64, idle: bool) -> bool {
    idle || now - due >= IDLE_WAIT_SECS
}

/// A due sweep on battery waits (mains is `true`), until it is `BATTERY_WAIT_SECS` late. Pure.
pub fn postponed(due: i64, now: i64, mains: bool) -> bool {
    !mains && now - due < BATTERY_WAIT_SECS
}

/// Is the sweep due at `due` postponed now (battery)?
pub fn sweep_postponed(due: i64, now: i64) -> bool {
    postponed(due, now, kagent_core::power::allow(kagent_core::power::Consumer::Sweep))
}

/// The longest a sweep waits for mains.
pub const BATTERY_WAIT_SECS: i64 = 3 * 86_400;

/// The loop: one sleep to the next due time (re-read from the settings and the clock each time it wakes, at most an hour at a time).
pub fn start(st: &Arc<AppState>) {
    let (growth, started) = (st.growth.clone(), st.growth.now());
    tokio::spawn(async move {
        loop {
            let due = next_due(growth.last().map(|r| r.at), started, growth.config().sweep_hours, FIRST_AFTER.as_secs() as i64);
            let wait = (due - growth.now()).clamp(0, 3600) as u64;
            if wait > 0 {
                tokio::time::sleep(Duration::from_secs(wait)).await;
                continue;
            }
            if !may_run(due, growth.now(), kagent_core::idle::idle_now()) {
                tokio::time::sleep(Duration::from_secs(60)).await;
                continue;
            }
            // On battery the sweep waits for mains, at most 3 days past its time (footprint.md section 7.3).
            if sweep_postponed(due, growth.now()) {
                tokio::time::sleep(Duration::from_secs(300)).await;
                continue;
            }
            let _ = growth.sweep_now().await;
            // The next due time comes from this sweep.
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
    });
}

/// After a settings change: the audit log's seal size follows `auditRotateMb`.
pub fn after_settings(st: &Arc<AppState>) {
    st.audit.set_rotate_at(u64::from(st.growth.config().audit_rotate_mb) * growth::MB);
}

pub async fn get(State(st): State<Arc<AppState>>) -> Response {
    let (growth, cfg) = (st.growth.clone(), st.growth.config());
    let stores = tokio::task::spawn_blocking({
        let (data, caps) = (growth.data().to_path_buf(), cfg.caps());
        move || growth::measure(&data, &caps)
    })
    .await
    .unwrap_or_default();
    let (tracked, notes) = st.keeper.snapshot();
    let power = kagent_core::power::snapshot();
    let slowed: Vec<_> = kagent_core::power::CONSUMERS.iter().map(|(c, what, rate)| json!({"consumer": c, "what": what, "onBattery": rate, "slowed": power.on_battery})).collect();
    Json(json!({
        "power": {"onBattery": power.on_battery, "since": power.since, "enabled": power.enabled, "reading": power.reading, "consumers": slowed},
        "stores": stores,
        "sweep": growth.last(),
        "running": growth.running(),
        "models": {"keepAliveMinutes": cfg.keep_alive_minutes, "unloadIdle": cfg.unload_idle, "tracked": tracked, "notes": notes},
    }))
    .into_response()
}

/// The owner's click. Not an agent route: nothing in `/api/agent/*` or the tools reaches it.
pub async fn post_sweep(State(st): State<Arc<AppState>>) -> Response {
    match st.growth.sweep_now().await {
        Ok(r) => Json(r).into_response(),
        Err(Busy) => (StatusCode::CONFLICT, Json(json!({"error": {"code": "conflict", "message": "a sweep is running"}}))).into_response(),
    }
}

#[cfg(test)]
mod tests;
