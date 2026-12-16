//! A run in the chat (bots.md section 12): its live message, edited as it moves, and the messages that ask the owner
//! something, each once. Part of `Bot`; the presses and the wizard are in `run_press.rs`.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

use kagent_core::workflow::model::QuestionState;
use kagent_core::workflow::{RunState, TaskState};

use super::{pinned, Bot};
use crate::bots::buttons::{Action, CARD_TTL};
use crate::bots::runs_api::RunView;
use crate::bots::runs_tg::{self, RunAction, EDIT_GAP};
use crate::bots::telegram_api::{Keyboard, Markup};

/// The buttons of the plan, a question and a decision stay good this long: the owner may be away.
pub const RUN_TTL: Duration = Duration::from_secs(12 * 3600);
/// The live message's buttons are made again at every edit.
pub const LIVE_TTL: Duration = Duration::from_secs(3600);

/// Who is followed: a run started here always; another one only while the settings say so.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Follow {
    Started,
    IfSettingSays(bool),
}

/// What the bot waits for as the next message of the owner (`/cancel` leaves it).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Waiting {
    /// The goal of a run: workflow and project are picked.
    Goal { workflow: String, project: String },
    /// Why the plan of this run goes back.
    Reason { run: String },
}

struct Live {
    message: i64,
    text: String,
    shape: &'static str,
    keyboard: Option<Keyboard>,
    group: Option<u64>,
}

/// A message that asks the owner something and still waits for him.
pub(super) struct Open {
    pub message: i64,
    pub text: String,
}

#[derive(Default)]
pub(super) struct RunChat {
    live: Option<Live>,
    /// The needs that were told, whatever became of them.
    pub told: HashSet<String>,
    pub open: HashMap<String, Open>,
    busy: bool,
    dirty: bool,
    last_edit: Option<Instant>,
}

/// What asks the owner: its key (it is told once), its text and its buttons.
struct Need {
    key: String,
    text: String,
    rows: Vec<Vec<(String, RunAction)>>,
    /// The question it is about, for a reply.
    question: Option<String>,
}

fn needs_of(run: &RunView) -> Vec<Need> {
    let mut out = Vec::new();
    if run.state == RunState::AwaitingApproval {
        out.push(Need { key: format!("plan:{}", run.rejections), text: runs_tg::plan_text(run), rows: runs_tg::plan_rows(run), question: None });
    }
    for q in run.questions.iter().filter(|q| q.state == QuestionState::Escalated) {
        out.push(Need { key: format!("q:{}", q.id), text: runs_tg::question_text(run, q), rows: runs_tg::question_rows(run, q), question: Some(q.id.clone()) });
    }
    for t in run.tasks.iter().filter(|t| t.state == TaskState::NeedsOwner) {
        out.push(Need { key: format!("d:{}:{}", t.id, t.round), text: runs_tg::decision_text(run, t), rows: runs_tg::decision_rows(run, t), question: None });
    }
    out
}

fn actions(rows: Vec<Vec<(String, RunAction)>>) -> Vec<Vec<(String, Action)>> {
    rows.into_iter().map(|row| row.into_iter().map(|(label, a)| (label, Action::Run(a))).collect()).collect()
}

impl Bot {
    /// A run changed (or the owner started one here): its live message and the messages that ask him are brought up to date.
    /// A burst of changes folds into one pass; the live message is edited at most every `EDIT_GAP`.
    pub async fn run_changed(self: &Arc<Self>, id: &str, follow: Follow) {
        let Some(chat) = self.paired().map(|p| p.chat_id) else { return };
        {
            let mut inner = self.inner.lock().unwrap();
            if !inner.runs.contains_key(id) && !matches!(follow, Follow::Started | Follow::IfSettingSays(true)) {
                return;
            }
            let entry = inner.runs.entry(id.to_string()).or_default();
            if entry.busy {
                entry.dirty = true;
                return;
            }
            entry.busy = true;
        }
        loop {
            self.sync_run(chat, id).await;
            let mut inner = self.inner.lock().unwrap();
            let Some(entry) = inner.runs.get_mut(id) else { return };
            if !std::mem::take(&mut entry.dirty) {
                entry.busy = false;
                return;
            }
        }
    }

    async fn sync_run(&self, chat: i64, id: &str) {
        let Some(view) = self.agent.run(id) else { return };
        self.sync_live(chat, id, view).await;
        let Some(view) = self.agent.run(id) else { return };
        if view.state.is_final() {
            self.unpin_live(chat, id).await;
        }
        self.sync_needs(chat, &view).await;
    }

    /// The live message: sent once, then edited when its words or its buttons change.
    async fn sync_live(&self, chat: i64, id: &str, mut view: RunView) {
        let now = self.clock.now();
        let known = {
            let inner = self.inner.lock().unwrap();
            let entry = inner.runs.get(id);
            entry.and_then(|e| e.live.as_ref().map(|l| (l.message, l.text.clone(), l.shape, l.keyboard.clone(), l.group))).map(|l| (l, entry.and_then(|e| e.last_edit)))
        };
        let Some(((message, old_text, old_shape, old_keyboard, old_group), last_edit)) = known else {
            return self.send_live(chat, id, &view).await;
        };
        let unchanged = |view: &RunView| runs_tg::live_text(view) == old_text && runs_tg::live_shape(view) == old_shape;
        let buttons_alive = old_shape == "none" || old_group.is_some_and(|g| self.inner.lock().unwrap().buttons.live(g, now));
        if unchanged(&view) && buttons_alive {
            return;
        }
        // At most one edit every few seconds: wait, then take the newest state, so a burst is one edit.
        if let Some(wait) = last_edit.map(|t| EDIT_GAP.saturating_sub(now.saturating_duration_since(t))).filter(|w| !w.is_zero()) {
            self.clock.sleep(wait).await;
            let Some(newest) = self.agent.run(id) else { return };
            view = newest;
            if unchanged(&view) && buttons_alive {
                return;
            }
        }
        let (text, shape) = (runs_tg::live_text(&view), runs_tg::live_shape(&view));
        let (keyboard, group) = if shape == old_shape && buttons_alive {
            (old_keyboard, old_group)
        } else {
            self.inner.lock().unwrap().buttons.forget_message(chat, message);
            self.mint_live(chat, message, &view)
        };
        let sent = self.api().edit_message_text(chat, message, &text, Markup::None, keyboard.clone()).await;
        let mut inner = self.inner.lock().unwrap();
        let Some(entry) = inner.runs.get_mut(id) else { return };
        match sent {
            Ok(_) => {
                entry.last_edit = Some(self.clock.now());
                entry.live = Some(Live { message, text, shape, keyboard, group });
            }
            Err(e) => {
                tracing::warn!("telegram: the live message of a run was not edited: {e}");
                if let Some(g) = group {
                    inner.buttons.forget(g);
                }
            }
        }
    }

    /// The buttons of the live message of `view`, minted for `message`.
    fn mint_live(&self, chat: i64, message: i64, view: &RunView) -> (Option<Keyboard>, Option<u64>) {
        let rows = actions(runs_tg::live_rows(view));
        if rows.is_empty() {
            return (None, None);
        }
        let mut inner = self.inner.lock().unwrap();
        let (keyboard, group) = inner.buttons.mint(chat, LIVE_TTL, self.clock.now(), rows);
        inner.buttons.attach(group, message);
        (Some(keyboard), Some(group))
    }

    async fn send_live(&self, chat: i64, id: &str, view: &RunView) {
        let (text, shape) = (runs_tg::live_text(view), runs_tg::live_shape(view));
        let rows = actions(runs_tg::live_rows(view));
        let (keyboard, group) = self.inner.lock().unwrap().buttons.mint(chat, LIVE_TTL, self.clock.now(), rows);
        let keyboard = (!keyboard.0.is_empty()).then_some(keyboard);
        match self.api().send_message(chat, &text, Markup::None, keyboard.clone()).await {
            Ok(sent) => {
                {
                    let mut inner = self.inner.lock().unwrap();
                    inner.buttons.attach(group, sent.message_id);
                    let entry = inner.runs.entry(id.to_string()).or_default();
                    entry.last_edit = Some(self.clock.now());
                    entry.live = Some(Live { message: sent.message_id, text, shape, group: keyboard.is_some().then_some(group), keyboard });
                }
                if !view.state.is_final() {
                    self.pin_live(chat, id, sent.message_id).await;
                }
            }
            Err(e) => {
                tracing::warn!("telegram: the live message of a run was not sent: {e}");
                self.inner.lock().unwrap().buttons.forget(group);
            }
        }
    }

    /// The live message is pinned, without a push, when the setting says so. A refusal (no right, a deleted message) is only logged.
    async fn pin_live(&self, chat: i64, id: &str, message: i64) {
        if !self.agent.pin_run_message() {
            return;
        }
        match self.api().pin_chat_message(chat, message).await {
            // Written down at once: the bot's own pin, the only kind it unpins, even after a restart.
            Ok(_) => self.inner.lock().unwrap().pins.add(id, chat, message),
            Err(e) => tracing::warn!("telegram: the live message of a run was not pinned: {e}"),
        }
    }

    /// The pins the bot made for this run are removed: those messages only, by id, never the newest pin and never all of them.
    pub(super) async fn unpin_live(&self, chat: i64, id: &str) {
        let pins = self.inner.lock().unwrap().pins.of(id);
        for pin in pins {
            self.unpin_one(chat, &pin).await;
        }
    }

    /// One pin of the bot's own: forgotten when it is gone, kept for another try when Telegram refuses (`pinned::MAX_TRIES` in all).
    async fn unpin_one(&self, chat: i64, pin: &pinned::Pin) {
        // A pin in another chat than the paired one is not reachable (the send layer has no other chat): it is only forgotten.
        if pin.chat != chat {
            return self.inner.lock().unwrap().pins.done(pin);
        }
        match self.api().unpin_chat_message(chat, pin.message).await {
            Ok(_) => self.inner.lock().unwrap().pins.done(pin),
            Err(e) => {
                let gave_up = self.inner.lock().unwrap().pins.failed(pin);
                tracing::warn!("telegram: the live message of a run was not unpinned{}: {e}", if gave_up { ", given up" } else { " (tried again later)" });
            }
        }
    }

    /// Every pin of the bot whose run is over or gone is taken away: after a restart, and the retry of an unpin that failed.
    pub async fn sweep_pins(&self) {
        let Some(chat) = self.paired().map(|p| p.chat_id) else { return };
        let pins = self.inner.lock().unwrap().pins.all();
        for pin in pins {
            if self.agent.run(&pin.run).is_none_or(|v| v.state.is_final()) {
                self.unpin_one(chat, &pin).await;
            }
        }
    }

    /// What asks the owner, each once, and what he answered elsewhere; the end.
    async fn sync_needs(&self, chat: i64, run: &RunView) {
        let needs = needs_of(run);
        let current: HashSet<&str> = needs.iter().map(|n| n.key.as_str()).collect();
        // Answered somewhere else (the board, another message): the message says so and loses its buttons.
        let gone: Vec<(String, i64, String)> = {
            let inner = self.inner.lock().unwrap();
            inner.runs.get(&run.id).map(|e| e.open.iter().filter(|(k, _)| !current.contains(k.as_str())).map(|(k, o)| (k.clone(), o.message, o.text.clone())).collect()).unwrap_or_default()
        };
        for (key, message, text) in gone {
            self.close_open(chat, &run.id, &key, message, &text, "Handled.").await;
        }
        for need in needs {
            if self.inner.lock().unwrap().runs.get(&run.id).is_some_and(|e| e.told.contains(&need.key)) {
                continue;
            }
            match self.send_buttons(chat, &need.text, Markup::None, actions(need.rows), RUN_TTL).await {
                Ok(message) => {
                    let mut inner = self.inner.lock().unwrap();
                    if let Some(q) = need.question {
                        inner.answers.insert(message, (run.id.clone(), q));
                    }
                    if let Some(entry) = inner.runs.get_mut(&run.id) {
                        entry.told.insert(need.key.clone());
                        entry.open.insert(need.key, Open { message, text: need.text });
                    }
                }
                Err(e) => tracing::warn!("telegram: a run's message to the owner was not sent: {e}"),
            }
        }
        if run.state.is_final() {
            let first = self.inner.lock().unwrap().runs.get_mut(&run.id).is_some_and(|e| e.told.insert("end".into()));
            if first {
                self.say(chat, &runs_tg::end_text(run)).await;
            }
        }
    }

    /// A message that asked the owner is over: it says how, and its buttons are dead.
    pub(super) async fn close_open(&self, chat: i64, run: &str, key: &str, message: i64, text: &str, how: &str) {
        {
            let mut inner = self.inner.lock().unwrap();
            if let Some(entry) = inner.runs.get_mut(run) {
                if entry.open.remove(key).is_none() {
                    return;
                }
            }
            inner.answers.remove(&message);
        }
        if let Err(e) = self.edit_buttons(chat, message, &format!("{text}\n\n{how}"), Markup::None, Vec::new(), CARD_TTL).await {
            tracing::warn!("telegram: a message could not show it was handled: {e}");
        }
    }

    /// The open message of `run` whose key starts with `prefix`.
    pub(super) fn open_of(&self, run: &str, prefix: &str) -> Option<(String, i64, String)> {
        let inner = self.inner.lock().unwrap();
        inner.runs.get(run)?.open.iter().find(|(k, _)| k.starts_with(prefix)).map(|(k, o)| (k.clone(), o.message, o.text.clone()))
    }

    /// The live message is sent again as the newest message (`/runs` -> Open); the old one loses its buttons.
    pub(super) async fn reopen(self: &Arc<Self>, chat: i64, id: &str) {
        self.unpin_live(chat, id).await;
        {
            let mut inner = self.inner.lock().unwrap();
            let old = inner.runs.get_mut(id).and_then(|e| {
                e.last_edit = None;
                e.live.take()
            });
            if let Some(live) = old {
                inner.buttons.forget_message(chat, live.message);
            }
        }
        self.run_changed(id, Follow::Started).await;
    }

    /// The live message gets a fresh keyboard now (a press used the old one up).
    pub(super) async fn rearm(self: &Arc<Self>, id: &str) {
        if let Some(live) = self.inner.lock().unwrap().runs.get_mut(id).and_then(|e| e.live.as_mut()) {
            live.group = None;
        }
        self.run_changed(id, Follow::Started).await;
    }
}
