//! A Move as it runs (models-folder.md section 8.1): the checks before the start, the work off the request thread, file after file, and
//! what the page reads. The work takes the migration's lock, so a Move and a migration never run at once, also not from a second daemon.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use kagent_core::fsperm::Owner;
use kagent_core::models_folder::{ModelsRoot, Pin};
use kagent_core::protocol::AgentEvent;
use serde_json::{json, Value};

use super::http::MoveClick;
use super::journal::{self, Base, Journal, RunState, Step};
use super::step::{Ctx, Stop};
use super::super::migrate::journal::{self as lock, Lock};
use super::super::pull::{Outcome, Refusal};
use super::super::router::RState;
use super::super::LocalModels;

const MB: u64 = 1024 * 1024;

/// The run that is active in this daemon: its id, its stop, and the file it is on.
pub struct Active {
    pub id: String,
    pub cancel: AtomicBool,
    pub current: Mutex<Option<usize>>,
}

/// Clears `active` when the work ends, however it ends.
struct ActiveGuard(Arc<LocalModels>);

impl Drop for ActiveGuard {
    fn drop(&mut self) {
        *self.0.moves.active.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = None;
        self.0.moves.generation.fetch_add(1, std::sync::atomic::Ordering::SeqCst); // the pages read the plan again
    }
}

impl LocalModels {
    /// The previous folder (`root.json.previous`), open and checked by the guard; `None` when there is none or it is not available.
    pub(crate) fn previous_root(&self) -> Option<ModelsRoot> {
        let prev = Pin::load(&self.previous_pin_file())?;
        ModelsRoot::open(&prev.path, &prev, &Owner::of_this_process(), &self.refused_places()).ok()
    }

    /// Whether KAgent's own router runs (the one it started; never another llama-server).
    fn router_runs(&self) -> bool {
        let st = self.router.st.lock().unwrap();
        st.proc.is_some() || st.state == RState::Running
    }

    /// Why a Move cannot start now (the daemon adds a training run and an OCR install, `http`).
    /// Why nothing may be written into the models folder now: a Move or a migration runs, here or in another KAgent on this data folder.
    /// Asked by every start that writes a model file (a Hub download, speech and OCR installs, a training run) and by the transfer
    /// itself, the other direction of `move_busy` (fix round S5).
    pub(crate) fn models_busy(&self) -> Option<String> {
        if self.moves.active.lock().unwrap().is_some() {
            return Some("a Move of the models is going: wait for it to end".into());
        }
        if self.migrations.active.lock().unwrap().is_some() {
            return Some("a migration is going: wait for it to end".into());
        }
        lock::held_elsewhere(&self.dirs.data).then(|| "a migration or a Move runs in another KAgent on this data folder".into())
    }

    pub(crate) fn move_busy(&self) -> Option<String> {
        if let Some(why) = self.folder_busy() {
            return Some(why.into());
        }
        lock::held_elsewhere(&self.dirs.data).then(|| "a migration or a Move runs in another KAgent on this data folder".into())
    }

    /// `GET /api/local-models/folder/move`: the plan; it reads only.
    pub(crate) async fn move_view(self: &Arc<Self>, busy: Option<String>) -> Value {
        let path = self.models_dir();
        let run = self.move_status()["run"].clone();
        let root = match self.models_root() {
            Ok(r) => r,
            Err(u) => return json!({"planId": null, "folder": {"path": path, "state": u.state(), "message": u.to_string()}, "previous": null, "files": [], "skipped": [], "totalBytes": 0, "copyBytes": 0, "neededMb": 0, "freeMb": null, "enoughRoom": false, "stopsRouter": false, "busy": u.to_string(), "run": run}),
        };
        let me = self.clone();
        let plan = tokio::task::spawn_blocking(move || me.move_plan(&root)).await.unwrap_or_default();
        let (copy, needed) = plan.copy_bytes();
        let free = self.models_free_mb().await;
        let enough = free.is_none_or(|f| f.saturating_mul(MB) >= needed);
        let busy = busy.or_else(|| self.move_busy()).or_else(|| plan.files.is_empty().then(|| "nothing to move".to_string())).or_else(|| (!enough).then(|| "not enough room on the folder's disk".to_string()));
        let files: Vec<Value> = plan.files.iter().map(|f| json!({"from": f.from, "to": f.to, "sizeBytes": f.size_bytes, "how": f.how, "kind": f.kind, "base": f.base})).collect();
        let skipped: Vec<Value> = plan.skipped.iter().map(|(p, why)| json!({"path": p, "why": why})).collect();
        json!({
            "planId": plan.id(), "folder": {"path": path, "state": "ready", "message": null}, "previous": plan.previous, "files": files, "skipped": skipped,
            "totalBytes": plan.files.iter().map(|f| f.size_bytes).sum::<u64>(), "copyBytes": copy, "neededMb": needed.div_ceil(MB), "freeMb": free,
            "enoughRoom": enough, "stopsRouter": self.router_runs(), "busy": busy, "run": run,
        })
    }

    /// The owner's click: the Move of the plan the owner saw. 202 with the run's id; it runs in the background.
    pub(crate) async fn move_start(self: &Arc<Self>, _click: MoveClick, plan_id: &str) -> Outcome<String> {
        if let Some(why) = self.move_busy() {
            return Err(Refusal::Conflict(why));
        }
        let root = self.models_root().map_err(|u| Refusal::Conflict(u.to_string()))?;
        // A Move the daemon stopped in and could not recover yet (its folder was not there at the start): now, or not at all.
        if journal::load(&self.dirs.data).map_err(Refusal::Conflict)?.is_some_and(|j| j.ended_at.is_none()) {
            self.recover_moves();
            if journal::load(&self.dirs.data).map_err(Refusal::Conflict)?.is_some_and(|j| j.ended_at.is_none()) {
                return Err(Refusal::Conflict("the last Move did not end and cannot be recovered yet: look at the log".into()));
            }
        }
        let me = self.clone();
        let r2 = root.clone();
        let plan = tokio::task::spawn_blocking(move || me.move_plan(&r2)).await.map_err(|e| Refusal::Upstream(e.to_string()))?;
        if plan.id() != plan_id {
            return Err(Refusal::Conflict("the list changed since you looked: look again".into()));
        }
        if plan.files.is_empty() {
            return Err(Refusal::Conflict("nothing to move".into()));
        }
        let (_, needed) = plan.copy_bytes();
        if let Some(free) = self.models_free_mb().await.filter(|f| f.saturating_mul(MB) < needed) {
            return Err(Refusal::Conflict(format!("not enough room on the folder's disk: {free} MB free, {} MB needed", needed.div_ceil(MB))));
        }
        let id = chrono::Local::now().format("move-%Y%m%d-%H%M%S").to_string();
        let held = Lock::take(&self.dirs.data, &id).map_err(|_| Refusal::Conflict("a migration or a Move is running".into()))?;
        let active = Arc::new(Active { id: id.clone(), cancel: AtomicBool::new(false), current: Mutex::new(None) });
        {
            let mut slot = self.moves.active.lock().unwrap();
            if slot.is_some() {
                return Err(Refusal::Conflict("a Move is going: wait for it to end".into()));
            }
            *slot = Some(active.clone());
        }
        let guard = ActiveGuard(self.clone());
        // Set first, then looked at: a download that started after the check above is seen here (its transfer refuses once the slot is
        // set), so the two never run at once (fix round S5). The guard clears the slot.
        if self.download_rows().iter().any(|r| !matches!(r.state, super::super::download::DlState::Failed)) {
            return Err(Refusal::Conflict("a download is going or waiting (this includes speech and OCR files): finish or stop the downloads first".into()));
        }
        let j = Journal { schema_version: 1, id: id.clone(), plan_id: plan.id(), root: root.path().to_path_buf(), started_at: chrono::Utc::now().to_rfc3339(), ended_at: None, state: RunState::Running, error: None, files: plan.files };
        j.save(&self.dirs.data).map_err(Refusal::Upstream)?;
        // A file the router holds may be moved: KAgent's own router stops first (never another program).
        let router_ran = self.router_runs();
        self.stop_router().await;
        let me = self.clone();
        tokio::spawn(async move {
            let _guard = guard;
            let work = me.clone();
            let ended = polite(move || work.move_work(&active, root, j, held)).await;
            match ended {
                Ok(Some(text)) => {
                    let _ = me.events.send(AgentEvent::keyed_notice("info", text, "local-models:move"));
                    if router_ran || me.settings.read().unwrap().models_config().router_at_start {
                        me.start_again_if_asked().await;
                    }
                }
                Ok(None) => {} // a test's kill: nothing after it runs
                Err(e) => {
                    tracing::warn!("the Move stopped unexpectedly ({e}): every file is recovered now");
                    me.recover_moves();
                }
            }
        });
        Ok(id)
    }

    /// The work, file after file: the end's sentence, or `None` after a test's kill (the lock stays, the journal has no end).
    fn move_work(self: &Arc<Self>, active: &Active, root: ModelsRoot, mut j: Journal, held: Lock) -> Option<String> {
        let handle = tokio::runtime::Handle::current();
        let me = self.clone();
        let free = move || handle.block_on(me.models_free_mb());
        let previous = j.files.iter().any(|f| f.base == Base::Previous).then(|| self.previous_root()).flatten();
        for i in 0..j.files.len() {
            if j.files[i].state != Step::Planned {
                continue;
            }
            if active.cancel.load(Ordering::SeqCst) {
                j.state = RunState::Cancelled;
                break;
            }
            *active.current.lock().unwrap() = Some(i);
            let mut c = Ctx { lm: self, root: &root, previous: previous.as_ref(), journal: &mut j, i, free_mb: &free };
            match c.run() {
                Ok(()) => {}
                Err(Stop::Killed) => {
                    held.leak();
                    return None;
                }
                Err(Stop::Halt(why)) => {
                    j.state = RunState::Stopped;
                    j.error = Some(why);
                    break;
                }
            }
        }
        *active.current.lock().unwrap() = None;
        if j.state == RunState::Running {
            j.state = if active.cancel.load(Ordering::SeqCst) { RunState::Cancelled } else { RunState::Done };
        }
        j.ended_at = Some(chrono::Utc::now().to_rfc3339());
        if let Err(e) = j.save(&self.dirs.data) {
            tracing::warn!("{e}");
        }
        drop(held);
        let moved = j.files.iter().filter(|f| f.state == Step::Recorded).count();
        let left = j.files.len() - moved;
        Some(match &j.error {
            Some(e) => format!("The Move stopped: {moved} files moved, {left} not ({e})."),
            None => format!("The Move ended: {moved} files moved into the models folder, {left} not moved."),
        })
    }

    /// `GET /api/local-models/folder/move/status`: the last Move (the one running, or the last one that ran).
    pub(crate) fn move_status(&self) -> Value {
        let j = match journal::load(&self.dirs.data) {
            Ok(Some(j)) => j,
            Ok(None) => return json!({"run": null}),
            Err(e) => return json!({"run": {"id": null, "state": "failed", "error": e, "files": []}}),
        };
        let current = self.moves.active.lock().unwrap().as_ref().filter(|a| a.id == j.id).and_then(|a| *a.current.lock().unwrap());
        let current = current.and_then(|i| j.files.get(i)).map(|f| json!({"from": f.from, "to": f.to, "sizeBytes": f.size_bytes}));
        let files: Vec<Value> = j.files.iter().map(|f| json!({"from": f.from, "to": f.to, "sizeBytes": f.size_bytes, "how": f.how, "state": f.state, "why": f.why})).collect();
        json!({"run": {"id": j.id, "state": j.state, "startedAt": j.started_at, "endedAt": j.ended_at, "error": j.error, "current": current, "movedBytes": j.moved_bytes(), "files": files}})
    }

    /// `POST .../move/cancel`: the run stops after the file it is moving.
    pub(crate) fn move_cancel(&self) -> Outcome<()> {
        match self.moves.active.lock().unwrap().as_ref() {
            Some(a) => {
                a.cancel.store(true, Ordering::SeqCst);
                Ok(())
            }
            None => Err(Refusal::Conflict("no Move is running".into())),
        }
    }
}

/// Run `f` on a thread of its own at idle CPU and IO priority (`renice`, `ionice`), so hundreds of GB of copying or hashing do not slow
/// the owner's desktop (fix round S7). A thread of its own because a lowered priority cannot be raised again and must not stay on a
/// pool thread. Tests keep the normal priority (no helper program runs in them). An error when `f` panicked.
pub(crate) async fn polite<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> Result<T, String> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    // The work may wait on the runtime (the Move asks the free space): the thread runs inside the caller's runtime.
    let runtime = tokio::runtime::Handle::try_current().ok();
    std::thread::Builder::new()
        .name("kagent-polite".into())
        .spawn(move || {
            let _inside = runtime.as_ref().map(|h| h.enter());
            if !cfg!(test) {
                kagent_core::health::usage_state::be_polite();
            }
            let _ = tx.send(f());
        })
        .map_err(|e| e.to_string())?;
    rx.await.map_err(|_| "the work stopped unexpectedly".to_string())
}
