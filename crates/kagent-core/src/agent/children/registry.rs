//! The registry behind the subagents (agents.md section 2): what a restricted session may
//! do (its tool groups, read-only, no tools over subagents) and the children of this daemon
//! run with their queue. The orchestration that uses it is `run.rs`.

use std::collections::{HashMap, VecDeque};
use std::sync::Mutex;
use std::time::Instant;

use chrono::Utc;
use tokio::sync::watch;

use super::*;
use crate::tool::CallAssessment;

/// Tools a subagent does not have: it cannot start or manage subagents (the depth limit).
const ORCHESTRATION: [&str; 10] = ["coder_run", "agent_run", "agent_wait", "agent_stop", "agent_list", "agent_tell", "workflow_run", "workflow_status", "workflow_stop", "workflow_answer"];

/// What a session may do beyond the enabled groups: a subagent's profile.
#[derive(Debug, Clone, Default)]
pub(crate) struct Restriction {
    /// The groups its tools must be in; `None` = every enabled group.
    pub groups: Option<Vec<String>>,
    /// Every call that is not read-only is refused (`explore`).
    pub read_only: bool,
    /// A subagent: it has no tools over subagents.
    pub child: bool,
    /// A worker of a workflow run: it has `report_progress` and `ask`.
    pub worker: bool,
    /// The planner of a run: a worker with no task, so `report_progress` has nothing to record for it (it has `ask`).
    pub planner: bool,
    /// The next answer must follow this JSON schema (workflows.md section 3.2): the request declares no tools, as a provider
    /// that is held to a schema cannot also call them.
    pub answer_schema: Option<serde_json::Value>,
}

impl Restriction {
    pub(crate) fn allows(&self, tool: &str) -> bool {
        !(self.child && ORCHESTRATION.contains(&tool))
            && (self.worker || !WORKER_ONLY.contains(&tool))
            && !(self.planner && tool == "report_progress")
            && self.groups.as_ref().map_or(!crate::tools::is_mcp(tool) || crate::tools::is_code_graph(tool), |groups| groups.iter().any(|g| g == crate::tools::group_of(tool)))
    }
}

#[derive(Clone)]
pub(super) struct Job {
    pub(super) model_ref: String,
    pub(super) max_iterations: usize,
    /// The block of the system prompt (agents.md section 2).
    pub(super) block: String,
    /// The message that starts the child; kept while the child waits its turn.
    pub(super) text: Option<String>,
    /// The job's text asks for the fixed shape of "What to return": its answer is parsed (agent-loop.md F.3).
    pub(super) fixed_return: bool,
}

pub(super) struct Child {
    pub(super) parent: String,
    pub(super) view: ChildView,
    pub(super) job: Job,
    pub(super) started: Option<Instant>,
    /// `Some` once the child ended; a late subscriber sees it at once.
    pub(super) end: watch::Sender<Option<End>>,
    /// When the progress of its tool calls was last announced (at most every `PROGRESS_EVERY`).
    pub(super) last_emit: Option<Instant>,
    /// The owner interrupted it: its cancelled turn is followed by one that holds the owner's message (steering.md section 4).
    pub(super) interrupted: bool,
    /// A coder run waiting for its slot, or ready to start: what the launcher gets.
    pub(super) coder: Option<CoderJob>,
}

/// The summary of a call without the name of the job `named` put in front of it.
fn plain(title: &str, summary: &str) -> String {
    summary.strip_prefix(&format!("subagent \"{title}\": ")).unwrap_or(summary).to_string()
}

/// Progress of a running tool call is announced at most this often per child; the end of a call never waits.
const PROGRESS_EVERY: std::time::Duration = std::time::Duration::from_millis(500);

#[derive(Default)]
struct Inner {
    max: usize,
    running: usize,
    /// Children waiting for a running slot, oldest first.
    queue: VecDeque<String>,
    order: Vec<String>,
    children: HashMap<String, Child>,
    restrictions: HashMap<String, Restriction>,
}

/// The subagents of this daemon run, and what each restricted session may do.
pub(crate) struct Children {
    inner: Mutex<Inner>,
    model_window: Mutex<Option<ModelWindow>>,
    usable_models: Mutex<Option<UsableModels>>,
    launcher: Mutex<Option<Arc<dyn CoderLauncher>>>,
}

impl Default for Children {
    /// Four slots, as `subagents.maxConcurrent` defaults (config.md section 11): the
    /// daemon sets what the owner chose.
    fn default() -> Self {
        Self { inner: Mutex::new(Inner { max: DEFAULT_MAX_CHILDREN, ..Default::default() }), model_window: Mutex::new(None), usable_models: Mutex::new(None), launcher: Mutex::new(None) }
    }
}

impl Children {
    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap()
    }

    pub(super) fn restriction(&self, session_id: &str) -> Option<Restriction> {
        self.lock().restrictions.get(session_id).cloned()
    }

    /// The job a session runs (a subagent's), for the start of each of its turns.
    pub(super) fn job(&self, session_id: &str) -> Option<Job> {
        self.lock().children.get(session_id).map(|c| c.job.clone())
    }

    /// Where the window of a profile's model is read (`None`: the chat model's is kept).
    pub(super) fn set_model_window(&self, source: ModelWindow) {
        *self.model_window.lock().unwrap() = Some(source);
    }

    pub(super) fn model_window(&self) -> Option<ModelWindow> {
        self.model_window.lock().unwrap().clone()
    }

    /// Where a conversation's choice of model is asked of (`None`: taken as it is).
    pub(crate) fn set_usable_models(&self, source: UsableModels) {
        *self.usable_models.lock().unwrap() = Some(source);
    }

    pub(crate) fn usable_models(&self) -> Option<UsableModels> {
        self.usable_models.lock().unwrap().clone()
    }

    pub(super) fn set_launcher(&self, launcher: Arc<dyn CoderLauncher>) {
        *self.launcher.lock().unwrap() = Some(launcher);
    }

    pub(super) fn launcher(&self) -> Option<Arc<dyn CoderLauncher>> {
        self.launcher.lock().unwrap().clone()
    }

    /// Hold the next answers of `session_id` to `schema` (`None`: free again). `false` when it has no restriction.
    pub(super) fn set_answer_schema(&self, session_id: &str, schema: Option<serde_json::Value>) -> bool {
        match self.lock().restrictions.get_mut(session_id) {
            Some(r) => {
                r.answer_schema = schema;
                true
            }
            None => false,
        }
    }

    pub(super) fn restrict(&self, session_id: &str, restriction: Restriction) {
        self.lock().restrictions.insert(session_id.to_string(), restriction);
    }

    pub(crate) fn forget(&self, session_id: &str) {
        let mut inner = self.lock();
        inner.restrictions.remove(session_id);
        if let Some(child) = inner.children.remove(session_id) {
            if child.view.status == ChildStatus::Running {
                inner.running = inner.running.saturating_sub(1);
            }
            inner.queue.retain(|id| id != session_id);
            inner.order.retain(|id| id != session_id);
        }
    }

    /// Why a call of `session_id` is refused, when its restriction refuses it.
    pub(super) fn refusal(&self, session_id: &str, tool: &str, call: &CallAssessment) -> Option<String> {
        let inner = self.lock();
        let Some(r) = inner.restrictions.get(session_id) else {
            return WORKER_ONLY.contains(&tool).then(|| format!("{tool} is for a worker of a workflow run"));
        };
        if WORKER_ONLY.contains(&tool) && !r.worker {
            return Some(format!("{tool} is for a worker of a workflow run"));
        }
        if r.planner && tool == "report_progress" {
            return Some("the planner has no task to report progress on: write the plan".into());
        }
        if r.child && ORCHESTRATION.contains(&tool) {
            return Some("a subagent cannot start or manage subagents: do the work with your own tools and end with a complete answer".into());
        }
        if r.groups.is_none() && crate::tools::is_mcp(tool) {
            return Some(format!("tool '{tool}' belongs to an MCP server: a subagent has it only when its tool groups name the server's group"));
        }
        if let Some(groups) = r.groups.as_ref() {
            if !groups.iter().any(|g| g == crate::tools::group_of(tool)) {
                return Some(format!("tool '{tool}' is not in this subagent's tool groups ({}): call only tools of those groups", groups.join(", ")));
            }
        }
        if r.read_only && !call.read_only && !WORKER_ONLY.contains(&tool) {
            return Some("explore is read-only: this call would change something. Research with read-only tools, then answer".into());
        }
        None
    }

    pub(super) fn insert(&self, mut child: Child) -> (bool, ChildView) {
        let mut inner = self.lock();
        let run_now = inner.running < inner.max;
        let id = child.view.id.clone();
        inner.order.push(id.clone());
        if run_now {
            // The slot is taken now, so a turn that never starts gives it back too.
            inner.running += 1;
            child.view.status = ChildStatus::Running;
        } else {
            inner.queue.push_back(id.clone());
        }
        let view = child.view.clone();
        inner.children.insert(id, child);
        (run_now, view)
    }

    /// A child that ended starts again with `text` in the same session (workflows.md section 3.3): its status is `queued`
    /// or `running` again, with a new end to wait for. `Err` says why not. Whether it runs now.
    pub(super) fn revive(&self, id: &str, text: String) -> Result<bool, String> {
        let mut inner = self.lock();
        let run_now = inner.running < inner.max;
        let child = inner.children.get_mut(id).ok_or_else(|| format!("no worker '{id}'"))?;
        // A worker that ended on a usage limit failed, and goes on in its own session when the limit has reset (workflows.md section 13.2).
        if !matches!(child.view.status, ChildStatus::Done | ChildStatus::Failed) {
            return Err(format!("the worker is {}, only a finished one can go on", child.view.status.label()));
        }
        child.view.status = if run_now { ChildStatus::Running } else { ChildStatus::Queued };
        child.view.started_at = None;
        child.view.ended_at = None;
        child.job.text = Some(text);
        child.end = watch::channel(None).0;
        child.interrupted = false;
        if run_now {
            inner.running += 1;
        } else {
            inner.queue.push_back(id.to_string());
        }
        Ok(run_now)
    }

    /// Whether `id` is a coder run.
    pub(super) fn is_coder(&self, id: &str) -> bool {
        self.lock().children.get(id).is_some_and(|c| c.view.tool.is_some())
    }

    /// The job of a coder run that has its slot (once).
    pub(super) fn take_coder(&self, id: &str) -> Option<CoderJob> {
        self.lock().children.get_mut(id)?.coder.take()
    }

    /// The coder runs that are running now.
    pub(super) fn running_coders(&self) -> Vec<String> {
        let inner = self.lock();
        inner.order.iter().filter_map(|id| inner.children.get(id)).filter(|c| c.view.tool.is_some() && c.view.status == ChildStatus::Running).map(|c| c.view.id.clone()).collect()
    }

    /// The coder runs that wait or run, with their parents.
    pub(super) fn coder_views(&self) -> Vec<(String, ChildView)> {
        let inner = self.lock();
        inner.order.iter().filter_map(|id| inner.children.get(id)).filter(|c| c.view.tool.is_some() && !c.view.status.ended()).map(|c| (c.parent.clone(), c.view.clone())).collect()
    }

    pub(super) fn take_text(&self, id: &str) -> Option<String> {
        self.lock().children.get_mut(id)?.job.text.take()
    }

    pub(super) fn started(&self, id: &str) -> Option<ChildView> {
        let mut inner = self.lock();
        let child = inner.children.get_mut(id)?;
        child.view.started_at = Some(Utc::now());
        child.started = Some(Instant::now());
        Some(child.view.clone())
    }

    /// Record how the child ended. `None` when it is unknown or had ended already.
    pub(super) fn finish(&self, id: &str, status: ChildStatus, error: Option<String>, output: String) -> Option<(String, ChildView, End)> {
        self.finish_with(id, status, error, output, String::new())
    }

    pub(super) fn finish_with(&self, id: &str, status: ChildStatus, error: Option<String>, output: String, detail: String) -> Option<(String, ChildView, End)> {
        let mut inner = self.lock();
        let (was_running, parent, view, end) = {
            let child = inner.children.get_mut(id)?;
            if child.view.status.ended() {
                return None;
            }
            let was_running = child.view.status == ChildStatus::Running;
            let seconds = child.started.map_or(0, |started| started.elapsed().as_secs());
            let returned = (child.job.fixed_return && !output.trim().is_empty()).then(|| super::brief::Returned::parse(&output));
            let end = End { status, seconds, output, error, detail, returned };
            child.view.status = status;
            child.view.ended_at = Some(Utc::now());
            let _ = child.end.send_replace(Some(end.clone()));
            (was_running, child.parent.clone(), child.view.clone(), end)
        };
        // Ended while it waited its turn (`agent_stop`, the kill switch): out of the queue.
        inner.queue.retain(|queued| queued != id);
        if was_running {
            inner.running = inner.running.saturating_sub(1);
        }
        Some((parent, view, end))
    }

    /// The child now: its parent, its view, how it ended, and a receiver that sees the end.
    pub(super) fn get(&self, id: &str) -> Option<(String, ChildView, Option<End>, watch::Receiver<Option<End>>)> {
        let inner = self.lock();
        let child = inner.children.get(id)?;
        let ended = child.end.borrow().clone();
        let receiver = child.end.subscribe();
        Some((child.parent.clone(), child.view.clone(), ended, receiver))
    }

    /// A running child of `parent` whose calls touched `path`: its title and id (context.md section 5).
    pub(super) fn clash(&self, parent: &str, path: &str) -> Option<(String, String)> {
        let inner = self.lock();
        inner.order.iter().filter_map(|id| inner.children.get(id)).find(|c| c.parent == parent && c.view.status == ChildStatus::Running && c.view.files.iter().any(|f| f.path == path)).map(|c| (c.view.title.clone(), c.view.id.clone()))
    }

    pub(super) fn views(&self, parent: &str) -> Vec<ChildView> {
        let inner = self.lock();
        inner
            .order
            .iter()
            .filter_map(|id| inner.children.get(id))
            .filter(|c| c.parent == parent)
            .map(|c| c.view.clone())
            .collect()
    }

    /// The children still waiting for a slot, oldest first.
    pub(super) fn queued(&self) -> Vec<String> {
        self.lock().queue.iter().cloned().collect()
    }

    /// The next child in turn, when a slot is free: it takes the slot.
    pub(super) fn next_queued(&self) -> Option<String> {
        let mut inner = self.lock();
        if inner.running >= inner.max {
            return None;
        }
        loop {
            // An entry that is gone, or was cancelled while it waited, is skipped.
            let id = inner.queue.pop_front()?;
            let Some(child) = inner.children.get_mut(&id) else { continue };
            if child.view.status != ChildStatus::Queued {
                continue;
            }
            child.view.status = ChildStatus::Running;
            inner.running += 1;
            return Some(id);
        }
    }

    pub(super) fn set_max(&self, max: usize) {
        self.lock().max = max;
    }

    /// A tool call of `session` started: when it is a running child, its last action and files are updated. The child to
    /// announce (`None` for a session that is no child, and while the last announcement is younger than 500 ms).
    pub(crate) fn note_call(&self, session: &str, name: &str, input: &serde_json::Value, summary: &str) -> Option<(String, ChildView)> {
        let mut inner = self.lock();
        let child = inner.children.get_mut(session)?;
        let summary = plain(&child.view.title, summary);
        child.view.last_action = Some(live::LastAction { tool: name.into(), summary, status: live::ActionStatus::Running, at: Utc::now() });
        if let Some((path, changed)) = live::touched(name, input) {
            live::add_touch(&mut child.view.files, path, changed);
        }
        if child.last_emit.is_some_and(|at| at.elapsed() < PROGRESS_EVERY) {
            return None;
        }
        child.last_emit = Some(Instant::now());
        Some((child.parent.clone(), child.view.clone()))
    }

    /// The owner's message to child `id`: a receipt `queued` on its view. Its id, the parent and the view to announce.
    pub(crate) fn steer_add(&self, id: &str, text: &str, interrupt: bool) -> Option<(String, String, ChildView)> {
        let mut inner = self.lock();
        let child = inner.children.get_mut(id)?;
        let steer_id = format!("st_{}", &uuid::Uuid::new_v4().simple().to_string()[..6]);
        child.view.steering.push(live::Steering { id: steer_id.clone(), text: text.into(), interrupt, state: live::SteerState::Queued, at: Utc::now(), delivered_at: None });
        if child.view.steering.len() > live::MAX_STEERING {
            // The oldest that was read goes first.
            let at = child.view.steering.iter().position(|s| s.state == live::SteerState::Delivered).unwrap_or(0);
            child.view.steering.remove(at);
        }
        Some((steer_id, child.parent.clone(), child.view.clone()))
    }

    /// The worker read these messages: the receipts become `delivered`. The view to announce, when any changed.
    pub(crate) fn steer_delivered(&self, id: &str, steer_ids: &[String]) -> Option<(String, ChildView)> {
        let mut inner = self.lock();
        let child = inner.children.get_mut(id)?;
        let mut changed = false;
        for s in child.view.steering.iter_mut().filter(|s| s.state == live::SteerState::Queued && steer_ids.contains(&s.id)) {
            s.state = live::SteerState::Delivered;
            s.delivered_at = Some(Utc::now());
            changed = true;
        }
        changed.then(|| (child.parent.clone(), child.view.clone()))
    }

    /// The ids of the receipts of an interrupt that wait to be read.
    pub(crate) fn queued_interrupts(&self, id: &str) -> Vec<String> {
        let inner = self.lock();
        inner.children.get(id).map(|c| c.view.steering.iter().filter(|s| s.interrupt && s.state == live::SteerState::Queued).map(|s| s.id.clone()).collect()).unwrap_or_default()
    }

    /// Mark (or unmark) child `id` as interrupted.
    pub(crate) fn mark_interrupt(&self, id: &str, yes: bool) {
        if let Some(child) = self.lock().children.get_mut(id) {
            child.interrupted = yes;
        }
    }

    /// Was `id` interrupted? Reading it clears it.
    pub(crate) fn take_interrupt(&self, id: &str) -> bool {
        self.lock().children.get_mut(id).is_some_and(|c| std::mem::take(&mut c.interrupted))
    }

    /// The call of `session` ended with `status` (also a call refused before it ran): always announced.
    pub(crate) fn note_result(&self, session: &str, name: &str, summary: &str, status: crate::protocol::ToolCallStatus) -> Option<(String, ChildView)> {
        let mut inner = self.lock();
        let child = inner.children.get_mut(session)?;
        let summary = plain(&child.view.title, summary);
        let now = live::ActionStatus::of(status);
        match child.view.last_action.as_mut() {
            Some(a) if a.tool == name && a.status == live::ActionStatus::Running => a.status = now,
            _ => child.view.last_action = Some(live::LastAction { tool: name.into(), summary, status: now, at: Utc::now() }),
        }
        child.last_emit = Some(Instant::now());
        Some((child.parent.clone(), child.view.clone()))
    }
}

/// What a coder's stream tells the card (`Agent::coder_call`, `coder_said`): the call it started or ended, and what it wrote.
impl Children {
    /// A call of the coder started (`status` `None`) or ended (`Some`): its last action and files. The child to announce, at
    /// most every `PROGRESS_EVERY`, and always at the end of a call.
    pub(crate) fn note_external(&self, id: &str, tool: &str, summary: &str, touched: Option<(String, bool)>, status: Option<live::ActionStatus>) -> Option<(String, ChildView)> {
        let mut inner = self.lock();
        let child = inner.children.get_mut(id)?;
        if child.view.status != ChildStatus::Running {
            return None;
        }
        child.view.last_action = Some(live::LastAction { tool: tool.into(), summary: summary.into(), status: status.unwrap_or(live::ActionStatus::Running), at: Utc::now() });
        if let Some((path, changed)) = touched {
            live::add_touch(&mut child.view.files, path, changed);
        }
        if status.is_none() && child.last_emit.is_some_and(|at| at.elapsed() < PROGRESS_EVERY) {
            return None;
        }
        child.last_emit = Some(Instant::now());
        Some((child.parent.clone(), child.view.clone()))
    }

    /// A line the coder wrote: the tail of its card.
    pub(crate) fn push_tail(&self, id: &str, text: &str) -> Option<(String, ChildView)> {
        let mut inner = self.lock();
        let child = inner.children.get_mut(id)?;
        if child.view.status != ChildStatus::Running {
            return None;
        }
        let line = cut(text.trim(), live::MAX_TAIL_LINE).replace('\n', " ");
        if line.is_empty() {
            return None;
        }
        child.view.tail.push(line);
        let extra = child.view.tail.len().saturating_sub(live::MAX_TAIL);
        child.view.tail.drain(..extra);
        child.last_emit = Some(Instant::now());
        Some((child.parent.clone(), child.view.clone()))
    }
}

#[cfg(test)]
mod clash_tests {
    use super::*;

    fn child(parent: &str, id: &str, title: &str, status: ChildStatus) -> Child {
        Child {
            parent: parent.into(),
            view: ChildView::new(id.into(), title.into(), "general".into(), status),
            job: Job { model_ref: String::new(), max_iterations: 3, block: String::new(), text: None, fixed_return: false },
            started: None,
            end: watch::channel(None).0,
            last_emit: None,
            interrupted: false,
            coder: None,
        }
    }

    #[test]
    fn a_running_child_that_touched_a_file_is_a_clash_for_its_parent() {
        let c = Children::default();
        let mut one = child("p", "c1", "job-a", ChildStatus::Running);
        one.view.files.push(live::TouchedFile { path: "/w/a.cpp".into(), changed: true });
        c.insert(one);
        c.insert(child("p", "c2", "job-b", ChildStatus::Queued));
        assert_eq!(c.clash("p", "/w/a.cpp"), Some(("job-a".into(), "c1".into())), "context.md section 5: the parent is told before it writes over the child");
        assert_eq!(c.clash("p", "/w/b.cpp"), None);
        assert_eq!(c.clash("q", "/w/a.cpp"), None, "only a child of that session");
        c.finish("c1", ChildStatus::Done, None, "done".into());
        assert_eq!(c.clash("p", "/w/a.cpp"), None, "a child that ended is no writer anymore");
    }
}

#[cfg(test)]
mod mcp_tests {
    use super::Restriction;

    #[test]
    fn a_subagent_has_the_tools_of_an_mcp_server_only_when_its_groups_name_the_server() {
        let free = Restriction { groups: None, read_only: false, child: true, worker: false, planner: false, answer_schema: None };
        assert!(free.allows("system_info") && !free.allows("mcp__files__read"), "no group list: every enabled built-in group, no server");
        let named = Restriction { groups: Some(vec!["mcp__files".into()]), ..free };
        assert!(named.allows("mcp__files__read") && !named.allows("mcp__other__read") && !named.allows("system_info"));
    }

    #[test]
    fn the_code_graph_is_in_a_profile_without_groups_and_in_one_that_names_it() {
        let free = Restriction { groups: None, read_only: true, child: true, worker: false, planner: false, answer_schema: None };
        assert!(free.allows("mcp__code-graph__query_graph"), "explore and general have it (the session's project decides the rest)");
        assert!(!free.allows("mcp__code-graphs__query_graph") && !free.allows("mcp__code-graph"), "only the group itself");
        let named = Restriction { groups: Some(vec!["files".into()]), ..free.clone() };
        assert!(!named.allows("mcp__code-graph__query_graph"), "a group list without it");
        let with = Restriction { groups: Some(vec![kagent_core_group()]), ..free };
        assert!(with.allows("mcp__code-graph__get_minimal_context"));
    }

    fn kagent_core_group() -> String {
        crate::tools::CODE_GRAPH_GROUP.to_string()
    }
}
