//! The buttons and the wizard of the runs (bots.md section 12): `/runs`, `/run`, the goal that follows, the plan's
//! Approve / Changes / Stop, a worker's question, a task's decision. Part of `Bot`. Each change goes through `BotRuns`.

use std::sync::Arc;

use super::runs::{Follow, Waiting};
use super::Bot;
use crate::bots::buttons::{Action, MENU_TTL};
use crate::bots::runs_tg::{self, RunAction};
use crate::bots::telegram_api::Markup;

const PER_PAGE: usize = 6;

type Rows = Vec<Vec<(String, Action)>>;

fn run_button(label: &str, a: RunAction) -> (String, Action) {
    (label.to_string(), Action::Run(a))
}

fn name_of(path: &str) -> String {
    path.trim_end_matches('/').rsplit('/').next().filter(|n| !n.is_empty()).unwrap_or(path).to_string()
}

fn cut(text: &str, max: usize) -> String {
    kagent_core::util::truncate_str(text, max).to_string()
}

impl Bot {
    /// `/runs`: running ones first, then the newest.
    pub(super) async fn show_runs(&self, chat: i64, page: usize, edit: Option<i64>) {
        let mut runs = self.agent.runs();
        runs.sort_by_key(|r| !r.state.is_active());
        let pages = runs.len().div_ceil(PER_PAGE).max(1);
        let page = page.min(pages - 1);
        let mut text = if runs.is_empty() { "No runs yet.".to_string() } else { format!("Runs ({}/{pages}):", page + 1) };
        let mut rows: Rows = Vec::new();
        for (i, r) in runs.iter().enumerate().skip(page * PER_PAGE).take(PER_PAGE) {
            text.push_str(&format!("\n{}. {}", i + 1, runs_tg::head(r)));
            rows.push(vec![run_button(&format!("{}. {}", i + 1, cut(&r.title, 40)), RunAction::Open(r.id.clone()))]);
        }
        let mut nav = Vec::new();
        if page > 0 {
            nav.push(run_button("Previous", RunAction::Runs(page - 1)));
        }
        if page + 1 < pages {
            nav.push(run_button("Next", RunAction::Runs(page + 1)));
        }
        rows.extend(Some(nav).filter(|n| !n.is_empty()));
        rows.push(vec![run_button("New run", RunAction::New)]);
        self.ask(chat, edit, &text, rows, MENU_TTL).await;
    }

    /// `/run`: the workflows as buttons.
    pub(super) async fn show_workflows(&self, chat: i64, edit: Option<i64>) {
        let workflows = self.agent.workflows();
        if workflows.is_empty() {
            return self.say(chat, "There is no workflow to start.").await;
        }
        let mut text = "Pick a workflow:".to_string();
        let mut rows: Rows = Vec::new();
        for (name, description) in &workflows {
            text.push_str(&format!("\n{name}: {}", cut(description, 100)));
            rows.push(vec![run_button(name, RunAction::Workflow { workflow: name.clone(), page: 0 })]);
        }
        rows.push(vec![run_button("Cancel", RunAction::Dismiss)]);
        self.ask(chat, edit, &text, rows, MENU_TTL).await;
    }

    async fn show_projects(&self, chat: i64, workflow: &str, page: usize, edit: Option<i64>) {
        let projects = self.agent.projects().await;
        if projects.is_empty() {
            return self.say(chat, "There is no project folder to run in. Add project folders in Settings > Desktop.").await;
        }
        let pages = projects.len().div_ceil(PER_PAGE).max(1);
        let page = page.min(pages - 1);
        let mut rows: Rows = projects
            .iter()
            .skip(page * PER_PAGE)
            .take(PER_PAGE)
            .map(|p| vec![run_button(&cut(&name_of(p), 40), RunAction::Project { workflow: workflow.to_string(), project: p.clone() })])
            .collect();
        let mut nav = Vec::new();
        if page > 0 {
            nav.push(run_button("Previous", RunAction::Workflow { workflow: workflow.to_string(), page: page - 1 }));
        }
        if page + 1 < pages {
            nav.push(run_button("Next", RunAction::Workflow { workflow: workflow.to_string(), page: page + 1 }));
        }
        rows.extend(Some(nav).filter(|n| !n.is_empty()));
        rows.push(vec![run_button("Cancel", RunAction::Dismiss)]);
        self.ask(chat, edit, &format!("{workflow}: pick the project ({}/{pages}):", page + 1), rows, MENU_TTL).await;
    }

    /// A message with buttons: new, or in place of `edit`.
    async fn ask(&self, chat: i64, edit: Option<i64>, text: &str, rows: Rows, ttl: std::time::Duration) {
        let sent = match edit {
            Some(message) => self.edit_buttons(chat, message, text, Markup::None, rows, ttl).await,
            None => self.send_buttons(chat, text, Markup::None, rows, ttl).await.map(|_| ()),
        };
        if let Err(e) = sent {
            tracing::warn!("telegram: a message was not sent: {e}");
        }
    }

    async fn finish_run_message(&self, chat: i64, message: i64, text: &str) {
        if let Err(e) = self.edit_buttons(chat, message, text, Markup::None, Vec::new(), MENU_TTL).await {
            tracing::warn!("telegram: a message could not show how it ended: {e}");
        }
    }

    /// The next message of the owner is what the bot waits for (or a reply to a question). `true` when it was taken.
    pub(super) async fn take_waiting(self: &Arc<Self>, chat: i64, text: &str, reply_to: Option<i64>) -> bool {
        let answer = reply_to.and_then(|m| self.inner.lock().unwrap().answers.get(&m).cloned());
        if let Some((run, question)) = answer {
            let said = self.answer_question(chat, &run, &question, text).await;
            self.say(chat, &said).await;
            return true;
        }
        let waiting = self.inner.lock().unwrap().waiting.take();
        match waiting {
            None => false,
            Some(Waiting::Goal { workflow, project }) => {
                let goal = cut(text.trim(), 4000);
                if goal.is_empty() {
                    self.inner.lock().unwrap().waiting = Some(Waiting::Goal { workflow, project });
                    return true;
                }
                let rows: Rows = vec![vec![
                    run_button("Start", RunAction::Start { workflow: workflow.clone(), project: project.clone(), goal: goal.clone() }),
                    run_button("Cancel", RunAction::Dismiss),
                ]];
                self.ask(chat, None, &format!("Start {workflow} in {}?\n\nGoal: {}", name_of(&project), cut(&goal, 1500)), rows, MENU_TTL).await;
                true
            }
            Some(Waiting::Reason { run }) => {
                let said = match self.agent.reject_plan(&run, text.trim()) {
                    Ok(()) => "The plan goes back to the planner with your words.".to_string(),
                    Err(why) => format!("Not sent back: {why}"),
                };
                self.say(chat, &said).await;
                self.run_changed(&run, Follow::Started).await;
                true
            }
        }
    }

    /// An answer typed as a reply: the same function as the board's.
    async fn answer_question(self: &Arc<Self>, chat: i64, run: &str, question: &str, text: &str) -> String {
        match self.agent.answer(run, question, text.trim()) {
            Ok(()) => {
                if let Some((key, message, shown)) = self.open_of(run, &format!("q:{question}")) {
                    self.close_open(chat, run, &key, message, &shown, &format!("Answered from Telegram: {}", cut(text.trim(), 200))).await;
                }
                "Answered.".to_string()
            }
            Err(why) => format!("Not answered: {why}"),
        }
    }

    /// `/cancel`: leave what the bot waits for.
    pub(super) async fn cancel_waiting(self: &Arc<Self>, chat: i64) {
        let waiting = self.inner.lock().unwrap().waiting.take();
        match waiting {
            None => self.say(chat, "Nothing is waiting for an answer.").await,
            Some(Waiting::Goal { .. }) => self.say(chat, "Cancelled: no run was started.").await,
            Some(Waiting::Reason { run }) => {
                // The plan still waits: it is asked again, with its buttons.
                if let Some(entry) = self.inner.lock().unwrap().runs.get_mut(&run) {
                    entry.told.retain(|k| !k.starts_with("plan:"));
                    entry.open.retain(|k, _| !k.starts_with("plan:"));
                }
                self.say(chat, "Cancelled: the plan is still waiting.").await;
                self.run_changed(&run, Follow::Started).await;
            }
        }
    }

    /// A button of a run. The answer is what the press is told.
    pub(super) async fn run_press(self: &Arc<Self>, chat: i64, message: i64, what: RunAction) -> String {
        match what {
            RunAction::Runs(page) => {
                self.show_runs(chat, page, Some(message)).await;
                String::new()
            }
            RunAction::New => {
                self.show_workflows(chat, None).await;
                String::new()
            }
            RunAction::Open(id) => {
                if self.agent.run(&id).is_none() {
                    return "That run is gone.".into();
                }
                self.reopen(chat, &id).await;
                String::new()
            }
            RunAction::Workflow { workflow, page } => {
                self.show_projects(chat, &workflow, page, Some(message)).await;
                String::new()
            }
            RunAction::Project { workflow, project } => {
                self.inner.lock().unwrap().waiting = Some(Waiting::Goal { workflow: workflow.clone(), project: project.clone() });
                self.finish_run_message(chat, message, &format!("{workflow} in {}.\nSend the goal as your next message. /cancel leaves.", name_of(&project))).await;
                String::new()
            }
            RunAction::Start { workflow, project, goal } => match self.agent.start_run(&workflow, &project, &goal).await {
                Ok(id) => {
                    self.finish_run_message(chat, message, &format!("Started {workflow} in {}: {}", name_of(&project), cut(&goal, 200))).await;
                    self.run_changed(&id, Follow::Started).await;
                    "Started".into()
                }
                Err(why) => {
                    self.finish_run_message(chat, message, &format!("Not started: {why}")).await;
                    cut(&format!("Not started: {why}"), 190)
                }
            },
            RunAction::Dismiss => {
                self.inner.lock().unwrap().waiting = None;
                self.finish_run_message(chat, message, "Cancelled.").await;
                String::new()
            }
            RunAction::Pause(id) => self.change(&id, "Paused", self.agent.pause_run(&id).await).await,
            RunAction::Resume(id) => self.change(&id, "Continuing", self.agent.continue_run(&id).await).await,
            RunAction::StopAsk(id) => {
                let title = self.agent.run(&id).map(|r| r.title).unwrap_or_default();
                let rows: Rows = vec![vec![run_button("Stop run", RunAction::StopYes(id.clone())), run_button("Cancel", RunAction::Dismiss)]];
                self.ask(chat, None, &format!("Stop the run \"{}\"? Its workers are cancelled and it cannot be continued.", cut(&title, 80)), rows, MENU_TTL).await;
                self.rearm(&id).await;
                String::new()
            }
            RunAction::StopYes(id) => {
                let result = self.agent.stop_run(&id).await;
                self.finish_run_message(chat, message, &match &result { Ok(()) => "Stopping the run.".to_string(), Err(why) => format!("Not stopped: {why}") }).await;
                self.change(&id, "Stopped", result).await
            }
            RunAction::Details(id) => {
                if let Some(view) = self.agent.run(&id) {
                    self.say(chat, &runs_tg::details_text(&view)).await;
                }
                self.rearm(&id).await;
                String::new()
            }
            RunAction::Approve(id) => {
                let result = self.agent.approve_plan(&id);
                if result.is_ok() {
                    self.resolve_open(chat, &id, "plan:", "Approved from Telegram.").await;
                }
                self.change(&id, "Approved", result).await
            }
            RunAction::Changes(id) => {
                self.inner.lock().unwrap().waiting = Some(Waiting::Reason { run: id.clone() });
                if let Some((_, msg, text)) = self.open_of(&id, "plan:") {
                    self.finish_run_message(chat, msg, &format!("{text}\n\nSend what should change as your next message. /cancel leaves.")).await;
                }
                String::new()
            }
            RunAction::Decide { run, task, choice } => {
                let result = self.agent.decide(&run, &task, choice).await;
                if result.is_ok() {
                    self.resolve_open(chat, &run, &format!("d:{task}:"), &format!("Decided from Telegram: {choice:?}.")).await;
                }
                // The answer of a button is short and the button is used up: a refusal (one names the protected paths a task changed, workflows.md
                // section 31.3) is written whole into the message, and the question is asked again with buttons that work.
                if let Err(why) = &result {
                    if let Some((key, message, text)) = self.open_of(&run, &format!("d:{task}:")) {
                        self.close_open(chat, &run, &key, message, &text, &format!("Not done: {why}")).await;
                        if let Some(entry) = self.inner.lock().unwrap().runs.get_mut(&run) {
                            entry.told.remove(&key);
                        }
                    }
                }
                self.change(&run, "Decided", result).await
            }
            RunAction::Answer { run, question, text } => {
                let said = self.answer_question(chat, &run, &question, &text).await;
                self.run_changed(&run, Follow::Started).await;
                said
            }
        }
    }

    async fn resolve_open(&self, chat: i64, run: &str, prefix: &str, how: &str) {
        if let Some((key, message, text)) = self.open_of(run, prefix) {
            self.close_open(chat, run, &key, message, &text, how).await;
        }
    }

    /// The outcome of a change to a run: what the press is told, and the run is looked at again.
    async fn change(self: &Arc<Self>, id: &str, done: &str, result: Result<(), String>) -> String {
        let answer = match result {
            Ok(()) => done.to_string(),
            Err(why) => cut(&format!("Not done: {why}"), 190),
        };
        self.rearm(id).await;
        answer
    }
}

