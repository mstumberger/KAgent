//! The life of a backtest (workflows.md sections 32.3 to 32.5): one at a time, one replay at a time in the set's order, the free space read
//! before each, the worktrees of a finished one removed. Nothing here merges, pushes or deletes a branch.

use std::path::Path;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;

use chrono::Utc;

use super::super::engine::{Engine, EngineError};
use super::super::evalset::SetRun;
use super::super::model::{Run, RunState};
use super::record::{Backtest, BacktestState, DiskWait, ItemState};
use super::GIB;
use crate::audit::remote;
use crate::protocol::AgentEvent;

impl Engine {
    pub fn backtest(&self, id: &str) -> Option<Backtest> {
        self.backtests.lock().unwrap().get(id).cloned()
    }

    /// Newest first.
    pub fn list_backtests(&self) -> Vec<Backtest> {
        let mut out: Vec<Backtest> = self.backtests.lock().unwrap().values().cloned().collect();
        out.sort_by(|a, b| b.created_at.cmp(&a.created_at).then(a.id.cmp(&b.id)));
        out
    }

    fn open_backtest(&self) -> Option<Backtest> {
        self.backtests.lock().unwrap().values().find(|b| b.state.is_open()).cloned()
    }

    pub(in crate::workflow) fn save_backtest(&self, b: &mut Backtest) -> Result<(), EngineError> {
        b.updated_at = Utc::now();
        self.backtest_store.save(b).map_err(|e| EngineError::Failed(format!("the backtest cannot be saved: {e}")))?;
        self.backtests.lock().unwrap().insert(b.id.clone(), b.clone());
        Ok(())
    }

    fn wanted(&self, id: &str) -> Result<Backtest, EngineError> {
        self.backtest(id).ok_or_else(|| EngineError::NotFound(format!("no backtest '{id}'")))
    }

    /// A run ended or let go of its slot: the running backtest looks again (no timer, an event).
    pub(in crate::workflow) fn kick_backtests(&self) {
        let Some(me) = self.me.upgrade() else { return };
        let Ok(handle) = tokio::runtime::Handle::try_current() else { return };
        let ids: Vec<String> = self.backtests.lock().unwrap().values().filter(|b| b.state == BacktestState::Running).map(|b| b.id.clone()).collect();
        for id in ids {
            let me = me.clone();
            handle.spawn(async move { me.advance_backtest(&id).await });
        }
    }

    /// The replay ended: its worktrees are removed by the rules of 13.7 (never forced), and what was kept is written on the item.
    async fn settle(self: &Arc<Self>, b: &mut Backtest, at: usize, state: ItemState) {
        let Some(replay) = b.items[at].replay.clone() else { return };
        // The driver leaves after the run's last change: no worker of it is writing when its worktrees are looked at.
        // However long that takes: a `git worktree add` under way ends by git's own limit, and its worktree is recorded then.
        if let Ok(cell) = self.cell(&replay) {
            while cell.driving.load(Ordering::SeqCst) {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        }
        if b.remove_worktrees {
            b.items[at].kept = match self.cleanup_worktrees(&replay).await {
                Ok(rows) => rows.into_iter().filter(|r| !r.removed).map(|r| format!("{}: {}", r.path, r.why)).collect(),
                Err(e) => vec![format!("the worktrees could not be removed: {e}")],
            };
        }
        b.items[at].state = state;
    }

    /// The next thing the backtest has to do. Returns when it waits: for its replay, a slot, the owner, or because it ended.
    pub(in crate::workflow) async fn advance_backtest(self: &Arc<Self>, id: &str) {
        let _one = self.backtest_lock.lock().await;
        loop {
            let Some(mut b) = self.backtest(id) else { return };
            if b.state != BacktestState::Running {
                return;
            }
            if remote::is_out(&b.started_by) {
                self.end_backtest(&mut b, remote::REVOKED).await;
                return;
            }
            if let Some(at) = b.items.iter().position(|i| i.state == ItemState::Running) {
                let run = b.items[at].replay.as_deref().and_then(|r| self.get(r));
                match run {
                    Some(run) if !run.state.is_final() => return,
                    Some(_) => self.settle(&mut b, at, ItemState::Done).await,
                    None => {
                        b.items[at].state = ItemState::Failed;
                        b.items[at].why = "its replay is gone".into();
                    }
                }
            } else if let Some(at) = b.items.iter().position(|i| i.state == ItemState::Queued) {
                if !self.start_item(&mut b, at).await {
                    return;
                }
                continue;
            } else {
                b.state = BacktestState::Done;
                self.agent.emit(AgentEvent::keyed_notice("info", format!("Backtest of the set {} ended", b.set), format!("backtest:{id}:end")));
            }
            if let Err(e) = self.save_backtest(&mut b) {
                tracing::warn!("{e}");
                return;
            }
        }
    }

    /// The replay of the first queued item that was started and never written down (the daemon stopped, or a save failed, between the two
    /// saves): the run that carries the item's tag. True when one was taken; an item never gets a second replay.
    fn adopt_orphan(&self, b: &mut Backtest) -> bool {
        if b.items.iter().any(|i| i.state == ItemState::Running) {
            return false;
        }
        let Some(at) = b.items.iter().position(|i| i.state == ItemState::Queued) else { return false };
        let runs = self.list(None);
        let Some(run) = runs.iter().find(|r| r.backtest.as_ref().is_some_and(|t| t.id == b.id && t.source == b.items[at].source)) else { return false };
        b.items[at].state = ItemState::Running;
        b.items[at].replay = Some(run.id.clone());
        true
    }

    /// The set's row of the item `at` and its source run, checked (section 32.4).
    async fn item_source(&self, b: &Backtest, at: usize) -> Result<(SetRun, Run), EngineError> {
        let row = match self.evalsets.get(&b.set, b.revision) {
            Ok(rev) => rev.and_then(|r| r.runs.into_iter().find(|k| k.run == b.items[at].source)).ok_or_else(|| "the set's revision no longer lists the run".to_string()),
            Err(e) => Err(e),
        }
        .map_err(EngineError::Invalid)?;
        let source = self.checked_source(&row).await?;
        Ok((row, source.run))
    }

    /// Start the replay of the item `at`. False: the backtest waits (and is saved).
    async fn start_item(self: &Arc<Self>, b: &mut Backtest, at: usize) -> bool {
        let id = b.id.clone();
        let unavailable = |b: &mut Backtest, why: String| {
            b.items[at].state = ItemState::Unavailable;
            b.items[at].why = why;
        };
        if self.adopt_orphan(b) {
            return self.save_backtest(b).is_ok();
        }
        // Everything about the source first: one that cannot be replayed asks for no disk space and shows no card (section 32.4).
        let (row, source) = match self.item_source(b, at).await {
            Ok(found) => found,
            Err(e) => {
                b.items[at].state = if matches!(e, EngineError::Failed(_)) { ItemState::Failed } else { ItemState::Unavailable };
                b.items[at].why = e.to_string();
                return self.save_backtest(b).is_ok();
            }
        };
        // The free space of the project's filesystem, read before every replay (section 32.5).
        let need = self.config().backtest_min_free_gb;
        let (disk, path) = (self.disk.lock().unwrap().clone(), source.project.clone());
        let free = tokio::task::spawn_blocking(move || disk.free_bytes(Path::new(&path))).await.ok().flatten();
        if free.is_none_or(|f| f < u64::from(need) * GIB) {
            let free_gb = free.map(|f| f / GIB);
            b.state = BacktestState::WaitingDisk;
            b.disk = Some(DiskWait { free_gb, need_gb: need });
            let have = free_gb.map_or_else(|| "the free space cannot be read".to_string(), |g| format!("{g} GB are free"));
            b.reason = format!("waiting for disk space: {have}, {need} GB are needed. Free space, then Continue");
            self.agent.emit(AgentEvent::keyed_notice("warn", format!("Backtest of the set {}: {}", b.set, b.reason), format!("backtest:{id}:disk")));
            let _ = self.save_backtest(b);
            return false;
        }
        // Checks that are not approved are asked before anything is made (section 22.3).
        let pending = self.replay_definition(&source, &b.variant).map_err(EngineError::Invalid).and_then(|def| self.pending_checks(&def, &source.project, true));
        match pending {
            Ok(pending) if !pending.is_empty() => {
                b.state = BacktestState::AwaitingChecks;
                b.pending_checks = pending;
                self.agent.emit(AgentEvent::keyed_notice("warn", format!("Backtest of the set {} needs you: approve its check commands for this project, they run after each round, as you", b.set), format!("backtest:{id}:checks")));
                let _ = self.save_backtest(b);
                return false;
            }
            Ok(_) => {}
            Err(e) => {
                unavailable(b, e.to_string());
                return self.save_backtest(b).is_ok();
            }
        }
        let started = remote::scope(b.started_by.clone(), self.replay(&row, &b.variant, &b.budget, &id, true)).await;
        match started {
            Ok(run) => {
                b.items[at].state = ItemState::Running;
                b.items[at].replay = Some(run.id.clone());
                if let Err(e) = self.save_backtest(b) {
                    self.halt_unsaved(b, at, &run.id, &e.to_string()).await;
                    return false;
                }
                // A replay that ended before it was written down is looked at now; else its end kicks.
                self.get(&run.id).is_some_and(|r| r.state.is_final())
            }
            // No free slot (`workflows.maxRuns`): it stays queued and starts when a run lets go of one.
            Err(EngineError::Conflict(_)) => false,
            Err(e) => {
                let state = if matches!(e, EngineError::Failed(_)) { ItemState::Failed } else { ItemState::Unavailable };
                unavailable(b, e.to_string());
                b.items[at].state = state;
                self.save_backtest(b).is_ok()
            }
        }
    }

    /// The record could not be written after a replay started: the replay is stopped and the backtest halts, in memory whatever the disk
    /// says, so that nothing more starts by itself.
    async fn halt_unsaved(self: &Arc<Self>, b: &mut Backtest, at: usize, replay: &str, why: &str) {
        tracing::warn!("{why}");
        b.state = BacktestState::Halted;
        b.reason = format!("{why}. Its replay was stopped; continue when the record can be written");
        let _ = self.stop_run(replay).await;
        self.settle(b, at, ItemState::Failed).await;
        b.items[at].why = "stopped: the backtest's record could not be saved".into();
        if self.save_backtest(b).is_err() {
            self.backtests.lock().unwrap().insert(b.id.clone(), b.clone());
        }
        self.agent.emit(AgentEvent::keyed_notice("warn", format!("Backtest of the set {}: {}", b.set, b.reason), format!("backtest:{}:save", b.id)));
    }

    /// Stop the running replay and start no more (section 32.5).
    async fn end_backtest(self: &Arc<Self>, b: &mut Backtest, why: &str) {
        self.adopt_orphan(b);
        b.state = BacktestState::Stopped;
        b.reason = why.into();
        b.pending_checks.clear();
        b.disk = None;
        for item in b.items.iter_mut().filter(|i| i.state == ItemState::Queued) {
            item.state = ItemState::Stopped;
        }
        if let Some(at) = b.items.iter().position(|i| i.state == ItemState::Running) {
            if let Some(replay) = b.items[at].replay.clone() {
                // A replay that ended already is only settled.
                let stopped = self.stop_run_for(&replay, why).await.is_ok();
                self.settle(b, at, if stopped { ItemState::Stopped } else { ItemState::Done }).await;
            }
        }
        if let Err(e) = self.save_backtest(b) {
            tracing::warn!("{e}");
        }
    }

    pub async fn stop_backtest(self: &Arc<Self>, id: &str) -> Result<Backtest, EngineError> {
        self.stop_backtest_for(id, "stopped by the owner").await
    }

    pub(in crate::workflow) async fn stop_backtest_for(self: &Arc<Self>, id: &str, why: &str) -> Result<Backtest, EngineError> {
        let _one = self.backtest_lock.lock().await;
        let mut b = self.wanted(id)?;
        if !b.state.is_open() {
            return Err(EngineError::Conflict("the backtest has ended already".into()));
        }
        self.end_backtest(&mut b, why).await;
        self.wanted(id)
    }

    /// After a wait for disk space or a restart: go on (and a paused replay with it).
    pub async fn continue_backtest(self: &Arc<Self>, id: &str) -> Result<Backtest, EngineError> {
        let paused = {
            let _one = self.backtest_lock.lock().await;
            let mut b = self.wanted(id)?;
            match b.state {
                BacktestState::AwaitingChecks => return Err(EngineError::Conflict("the backtest waits for its check commands to be approved".into())),
                BacktestState::Done | BacktestState::Stopped => return Err(EngineError::Conflict("the backtest has ended already".into())),
                _ => {}
            }
            b.state = BacktestState::Running;
            b.disk = None;
            b.reason.clear();
            self.adopt_orphan(&mut b);
            self.save_backtest(&mut b)?;
            b.items.iter().find(|i| i.state == ItemState::Running).and_then(|i| i.replay.clone())
        };
        if let Some(run) = paused.filter(|r| self.get(r).is_some_and(|r| r.state == RunState::Paused)) {
            self.continue_run(&run).await?;
        }
        self.advance_backtest(id).await;
        self.wanted(id)
    }

    /// The owner approves the commands the card listed (exactly that set); the next replay then starts.
    pub async fn approve_backtest_checks(self: &Arc<Self>, id: &str, hashes: &[String]) -> Result<Backtest, EngineError> {
        {
            let _one = self.backtest_lock.lock().await;
            let mut b = self.wanted(id)?;
            let next = b.items.iter().position(|i| i.state == ItemState::Queued).filter(|_| b.state == BacktestState::AwaitingChecks);
            let at = next.ok_or_else(|| EngineError::Conflict("the backtest does not wait for check commands to be approved".into()))?;
            // A source that can no longer be replayed shows no card and takes no approval: it goes on, and the item says why.
            let Ok((_, source)) = self.item_source(&b, at).await else {
                b.state = BacktestState::Running;
                b.pending_checks.clear();
                self.save_backtest(&mut b)?;
                drop(_one);
                self.advance_backtest(id).await;
                return self.wanted(id);
            };
            let def = self.replay_definition(&source, &b.variant).map_err(EngineError::Invalid)?;
            let store = self.approvals().ok_or_else(|| EngineError::Failed("check approvals are not available".into()))?;
            let checks = match crate::workflow::checks::step::match_card(&store, &source.project, &def.checks, &b.pending_checks, hashes) {
                Ok(checks) => checks,
                Err((card, why)) => {
                    b.pending_checks = card;
                    self.save_backtest(&mut b)?;
                    return Err(EngineError::Conflict(why));
                }
            };
            store.approve(&source.project, &checks, self.now()).map_err(|e| EngineError::Failed(format!("the approvals could not be saved: {e}")))?;
            b.state = BacktestState::Running;
            b.pending_checks.clear();
            self.save_backtest(&mut b)?;
        }
        self.advance_backtest(id).await;
        self.wanted(id)
    }

    /// The one that may be open already, for a start.
    pub(super) fn no_other_backtest(&self) -> Result<(), EngineError> {
        match self.open_backtest() {
            Some(b) => Err(EngineError::Conflict(format!("a backtest is open ({}): stop it or wait for it. One runs at a time", b.id))),
            None => Ok(()),
        }
    }

    /// At daemon start: the records are read back; a running one waits for Continue (nothing starts by itself after a restart).
    pub(in crate::workflow) fn recover_backtests(&self) {
        for mut b in self.backtest_store.load_all() {
            if b.state == BacktestState::Running {
                b.state = BacktestState::Halted;
                b.reason = "the daemon restarted: continue it to go on".into();
                if let Err(e) = self.backtest_store.save(&b) {
                    tracing::warn!("the backtest could not be saved: {e}");
                }
            }
            self.backtests.lock().unwrap().insert(b.id.clone(), b);
        }
    }
}
