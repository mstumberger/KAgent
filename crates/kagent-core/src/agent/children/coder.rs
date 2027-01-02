//! Coder runs on `Agent` (coders.md section 2): start one as a child under the same queue and limit, show what the tool does on
//! its card, end it (the adapter's verdict) and stop it. The process is the launcher's; tested in `tests/subagents/coder.rs` with
//! a fake launcher.

use std::sync::Arc;

use tokio::sync::watch;

use super::super::Agent;
use super::registry::{Child, Job};
use super::*;
use crate::audit::remote::{is_out, scope, Pick, REVOKED};
use crate::protocol::AgentEvent;
use crate::session::SessionOrigin;

/// A coder run that may edit says why it cannot start in plan mode: only a plan profile is research.
pub const PLAN_CODER_DENIED: &str = "plan mode researches only: this profile may edit the project folder. Use the -plan profile of the tool (it reads and answers), or hand the plan to the owner with plan_exit first";

impl Agent {
    /// The daemon's launcher of coder runs; the first call wins nothing, the last one is kept (tests replace it).
    pub fn set_coder_launcher(&self, launcher: Arc<dyn CoderLauncher>) {
        self.children.set_launcher(launcher);
    }

    pub fn coder_launcher(&self) -> Option<Arc<dyn CoderLauncher>> {
        self.children.launcher()
    }

    /// A coder profile by name, from the launcher.
    pub fn coder_profile(&self, name: &str) -> Option<CoderProfile> {
        self.coder_launcher()?.profiles().into_iter().find(|p| p.name == name)
    }

    /// Start a coder run of `req.parent` (coders.md section 2): a child session whose "turn" is a process of the launcher.
    pub async fn start_coder(self: &Arc<Self>, req: CoderRequest) -> anyhow::Result<ChildView> {
        self.start_coder_tagged(req, None).await
    }

    /// As `start_coder`; `created` is called with the new session's id before the process can start (see `start_child_in`).
    pub async fn start_coder_tagged(self: &Arc<Self>, req: CoderRequest, created: Option<super::CreatedHook>) -> anyhow::Result<ChildView> {
        let description = req.description.trim();
        let prompt = req.prompt.trim();
        if description.is_empty() || description.chars().count() > MAX_DESCRIPTION_CHARS {
            anyhow::bail!("the description of the job is needed: at most {MAX_DESCRIPTION_CHARS} characters");
        }
        if prompt.is_empty() || prompt.chars().count() > MAX_PROMPT_CHARS {
            anyhow::bail!("the prompt of the job is needed: at most {MAX_PROMPT_CHARS} characters");
        }
        let launcher = self.coder_launcher().ok_or_else(|| anyhow::anyhow!("coding agents are not available in this process"))?;
        let parent = self.store.meta(&req.parent).await.map_err(|_| anyhow::anyhow!("there is no session '{}' to start a coder run of", req.parent))?;
        // The depth limit (coders.md section 2): a subagent cannot start a coder either.
        if parent.origin == SessionOrigin::Subagent {
            anyhow::bail!("a subagent cannot start a coder run: do the work with your own tools and end with a complete answer");
        }
        // Plan mode (plan-todo.md section 2): a plan profile reads and answers, so it is research; any other is refused.
        if parent.planning && (!req.profile.mode.reads_only() || req.profile.skip_permissions) {
            anyhow::bail!(PLAN_CODER_DENIED);
        }
        // Never more than its parent holds (agents.md section 2c).
        self.load_left_out(&req.parent).await.map_err(anyhow::Error::msg)?;
        self.check_within(&req.parent, &req.profile.name, &req.profile.authority())?;
        // A research run has no project (coders.md section 14.1): the launcher makes its empty folder.
        let research = req.profile.mode == CoderMode::Research;
        if research && !req.project.as_os_str().is_empty() {
            anyhow::bail!("a research run has no project; use claude-plan for a project");
        }
        // A coding agent talks to its own provider (routes.md section 12.1): under a project's rule only an explicit allow lets it start.
        if let Some(why) = (!research).then(|| self.rule_refuses_coder(&req.project.to_string_lossy(), &req.profile.name)).flatten() {
            anyhow::bail!(why);
        }
        // A resume (coders.md section 7.3): a strict id, and never a conversation a run of KAgent uses now.
        let resume = req.resume.map(|r| super::history::Resume { id: r.id.trim().to_ascii_lowercase(), stamp: r.stamp });
        let resume_id = resume.as_ref().map(|r| r.id.clone());
        if let Some(id) = resume_id.as_deref() {
            if research || !super::history::is_session_id(id) {
                anyhow::bail!("a resume names a whole conversation id (a UUID) of a coding tool, and a research run resumes nothing");
            }
            if self.coder_sessions_in_use().await.iter().any(|b| b == id) {
                anyhow::bail!(super::history::ALREADY_RUNNING);
            }
        }
        // A worktree is for a run that may write, in the folder it names (coders.md section 8.1).
        let isolation = if research || req.profile.mode.reads_only() { CoderIsolation::None } else { req.isolation };
        if resume_id.is_some() && isolation == CoderIsolation::Required {
            anyhow::bail!("a resumed conversation works in its own folder: it cannot have a worktree (leave out worktree)");
        }
        let isolation = if resume_id.is_some() { CoderIsolation::None } else { isolation };
        // The tool is installed and supported, and the rate cap: nothing exists yet when this fails.
        launcher.admit(&req.profile).map_err(anyhow::Error::msg)?;
        let tree = make_tree(&req.project, isolation, launcher.max_worktrees()).await?;
        let folder = tree.as_ref().map_or_else(|| req.project.clone(), |t| std::path::PathBuf::from(&t.path));
        let state = self.state(&req.parent).await?;
        let digest = if state.messages.lock().await.is_empty() { String::new() } else { self.store.digest(&req.parent, DIGEST_CHARS).await.unwrap_or_default() };
        let mut meta = self.store.create_with(description, SessionOrigin::Subagent, Some(req.parent.clone())).await?;
        // The run works in this folder (sidebar.md section 4.2: the card shows it), before anything is written.
        meta.project = (!research).then(|| folder.to_string_lossy().to_string());
        // A resumed conversation keeps its id (Claude Code reopens it under the same id): the run uses it from the start.
        meta.coder = Some(CoderMeta {
            tool: req.profile.tool,
            session_id: resume_id.clone(),
            profile: req.profile.name.clone(),
            // What `RunSpec::model` takes: the caller's, else the profile's.
            model_asked: req.model.as_deref().map(str::trim).filter(|m| !m.is_empty()).or_else(|| Some(req.profile.model.trim()).filter(|m| !m.is_empty())).map(str::to_string),
            model_used: None,
            project: req.project.to_string_lossy().to_string(),
            resume: resume_id,
            worktree: tree.as_ref().map(|t| t.path.clone()),
            branch: tree.as_ref().map(|t| t.branch.clone()),
            base: tree.as_ref().map(|t| t.base.clone()),
            dirty_project: tree.as_ref().is_some_and(|t| t.dirty_project),
            lfs: tree.as_ref().is_some_and(|t| t.lfs),
            review: None,
        });
        self.store.save_meta(&meta).await?;
        let id = meta.id;
        if let Some(created) = created {
            created(&id);
        }
        self.state(&id).await?;
        let mut view = ChildView::new(id.clone(), description.into(), req.profile.name.clone(), ChildStatus::Queued);
        view.tool = Some(req.profile.tool.id().to_string());
        // The owner's memory for the job (memory.md section 12.7): the feedback memories and, where this profile's rule allows them,
        // the project's own memories. The daemon gates it by the coder rule, the same decision made just above (`rule_refuses_coder`).
        let project = req.project.to_string_lossy();
        let memory = self.child_memory().map(|m| m.coder_block((!research).then_some(project.as_ref()), &req.profile.name)).unwrap_or_default();
        let text = coder_job_text(&digest, prompt, &memory);
        let job = CoderJob { id: id.clone(), parent: req.parent.clone(), title: description.into(), profile: req.profile, project: folder, text, model: req.model.filter(|m| !m.trim().is_empty()), sandbox: None, resume };
        let child = Child { parent: req.parent.clone(), view, job: Job { model_ref: String::new(), max_iterations: 1, block: String::new(), text: None, fixed_return: super::brief::wants_report(prompt), decisions: false, watched: false, contract: None }, started: None, end: watch::channel(None).0, last_emit: None, interrupted: false, coder: Some(job), watch: Default::default(), rows: Default::default(), remote: crate::audit::remote::current() };
        self.permissions.child_starts(&child.parent, &id);
        let (run_now, view) = self.children.insert(child);
        if run_now {
            self.launch_coder(&id).await;
        } else {
            self.child_event(&req.parent, &view);
        }
        // A start that failed ended the child already.
        Ok(self.children.get(&id).map_or(view, |(_, view, _, _)| view))
    }

    /// What the run left (coders.md section 8.3), on `coder.review`: the page and `GET /api/coders/:id/review` read it.
    pub async fn coder_review(&self, id: &str, review: crate::workflow::coder_tree::CoderReview) {
        let Ok(state) = self.state(id).await else { return };
        let mut meta = state.meta.lock().await;
        if let Some(coder) = meta.coder.as_mut() {
            coder.review = Some(review);
            let _ = self.store.save_meta(&meta).await;
            let _ = self.events.send(AgentEvent::SessionMetaChanged { session_id: id.into(), meta: Box::new(meta.clone()) });
        }
    }

    /// The process of a child that has its slot starts; one that cannot start ends as failed (the queue goes on where the
    /// caller loops).
    pub(super) async fn launch_coder(self: &Arc<Self>, id: &str) {
        let Some(mut job) = self.children.take_coder(id) else { return };
        // The box was set when the worker's session was made, before this (workflows.md section 29.7).
        job.sandbox = self.worker_box(id).filter(|b| b.coder_files);
        if let Some(view) = self.children.started(id) {
            if let Some((parent, _, _, _)) = self.children.get(id) {
                self.child_event(&parent, &view);
            }
        }
        let behind = self.children.behind(id);
        let outcome = match self.coder_launcher() {
            _ if is_out(&behind) => Err(REVOKED.into()),
            Some(launcher) => launcher.start(job),
            None => Err("coding agents are not available in this process".into()),
        };
        // Its device went out while the program started: the search for its work saw the run, and there was no program to stop yet.
        if outcome.is_ok() && is_out(&behind) {
            if let Some((parent, view, _)) = self.children.finish(id, ChildStatus::Cancelled, None, String::new()) {
                self.child_event(&parent, &view);
            }
            if let Some(launcher) = self.coder_launcher() {
                launcher.stop(id);
            }
            return;
        }
        if let Err(error) = outcome {
            tracing::warn!(child = id, "coder run could not start: {error}");
            // As a subagent whose turn cannot start: no `pump_children` here, the caller loops.
            if let Some((parent, view, end)) = self.children.finish(id, ChildStatus::Failed, Some(error), String::new()) {
                self.child_event(&parent, &view);
                let _ = self.notify(&parent, &render(&view, Some(&end), MAX_OUTPUT_CHARS)).await;
            }
        }
    }

    /// The run ended as `end` says (coders.md section 2): the registry, the next of the queue, the parent, the event. A run
    /// that is unknown, or ended already (stopped, then its last output arrived), changes nothing.
    pub async fn coder_ended(self: &Arc<Self>, id: &str, end: CoderEnd) {
        let status = if end.status == ChildStatus::Done { ChildStatus::Done } else { ChildStatus::Failed };
        // What the tool said it used is counted before the end is announced, so the run holds it when its worker's end is read.
        if self.children.get(id).is_some_and(|(_, _, ended, _)| ended.is_none()) {
            self.tap_usage(id, end.usage.clone());
        }
        let Some((parent, view, report)) = self.children.finish_with(id, status, end.error, end.text.trim().to_string(), end.detail) else { return };
        self.pump_children().await;
        scope(self.children.behind(id), async {
            let _ = self.notify(&parent, &render(&view, Some(&report), MAX_OUTPUT_CHARS)).await;
        })
        .await;
        self.child_event(&parent, &view);
    }

    /// Stop a running coder run: it ends as cancelled at once (the slot is free, the event goes), reports nothing, and the
    /// launcher kills the process group.
    pub(super) async fn stop_coder(self: &Arc<Self>, id: &str) {
        let Some((parent, view, _)) = self.children.finish(id, ChildStatus::Cancelled, None, String::new()) else { return };
        if let Some(launcher) = self.coder_launcher() {
            launcher.stop(id);
        }
        self.pump_children().await;
        self.child_event(&parent, &view);
    }

    /// The kill switch: every running coder run ends as cancelled and is killed. How many.
    pub(crate) async fn cancel_running_coders(self: &Arc<Self>) -> usize {
        let running = self.children.running_coders();
        for id in &running {
            self.stop_coder(id).await;
        }
        running.len()
    }

    /// Remote access (remote.md section 10.2): the waiting children of a device `pick` names never start, first of all, so none of them does
    /// when a running one ends; its coder runs end as cancelled. How many coder runs. The turns of its subagents are the caller's.
    pub(crate) async fn stop_children_started_by(self: &Arc<Self>, pick: Pick<'_>) -> usize {
        self.cancel_waiting(|id| pick(self.children.behind(id).as_ref()));
        let running: Vec<String> = self.children.running_coders().into_iter().filter(|id| pick(self.children.behind(id).as_ref())).collect();
        for id in &running {
            self.stop_coder(id).await;
        }
        running.len()
    }

    /// The coder started a call (`ended` is `None`) or finished one: the card's last action and files. `touched` is the file
    /// the call names, with whether it changes it.
    pub fn coder_call(&self, id: &str, tool: &str, summary: &str, touched: Option<(String, bool)>, ended: Option<live::ActionStatus>) {
        if ended.is_none() {
            self.tap_call(id, tool, summary, touched.clone());
        }
        if let Some((parent, view)) = self.children.note_external(id, tool, summary, touched, ended) {
            self.child_event(&parent, &view);
        }
    }

    /// A line the coder wrote: the tail of its card.
    pub fn coder_said(&self, id: &str, text: &str) {
        if let Some((parent, view)) = self.children.push_tail(id, text) {
            self.child_event(&parent, &view);
        }
    }

    /// The tool's own conversation id, once it said it (`CoderMeta.session_id`).
    pub async fn coder_session_id(&self, id: &str, tool_session: &str) {
        let Ok(state) = self.state(id).await else { return };
        let mut meta = state.meta.lock().await;
        if let Some(coder) = meta.coder.as_mut() {
            if coder.session_id.as_deref() != Some(tool_session) {
                coder.session_id = Some(tool_session.to_string());
                let _ = self.store.save_meta(&meta).await;
                let _ = self.events.send(AgentEvent::SessionMetaChanged { session_id: id.into(), meta: Box::new(meta.clone()) });
            }
        }
    }

    /// The model the tool says it uses (`CoderMeta.model_used`): the caller checked its shape; the latest one wins.
    pub async fn coder_model_used(&self, id: &str, model: &str) {
        let Ok(state) = self.state(id).await else { return };
        let mut meta = state.meta.lock().await;
        if let Some(coder) = meta.coder.as_mut() {
            if coder.model_used.as_deref() != Some(model) {
                coder.model_used = Some(model.to_string());
                let _ = self.store.save_meta(&meta).await;
                let _ = self.events.send(AgentEvent::SessionMetaChanged { session_id: id.into(), meta: Box::new(meta.clone()) });
            }
        }
    }

    /// The coder runs that wait or run, for `GET /api/coders`: the child's view and its parent.
    pub fn coder_runs(&self) -> Vec<(String, ChildView)> {
        self.children.coder_views()
    }
}

/// The worktree of a run (coders.md sections 8.1 and 8.2), made off the async threads, and why a run the setting meant for one has
/// none: none for `None`, none for `IfRepo` in a folder that cannot have one (with the reason when it is a filter program of the
/// repository), an error for `Required` there.
async fn make_tree(project: &std::path::Path, isolation: CoderIsolation, max: usize) -> anyhow::Result<Option<crate::workflow::coder_tree::CoderTree>> {
    use crate::workflow::coder_tree;
    if isolation == CoderIsolation::None {
        return Ok(None);
    }
    let folder = project.to_string_lossy().to_string();
    let made = tokio::task::spawn_blocking(move || {
        // Only a folder that is no git repository at all runs in place by the setting. In a repository every reason for no worktree
        // is an error of the call (coders.md section 8.1): the run never goes to the owner's checkout without the in-place card.
        if isolation == CoderIsolation::IfRepo && !coder_tree::in_repo(&folder)? {
            return Ok(None);
        }
        coder_tree::create(&folder, max, coder_tree::new_tag).map(Some)
    })
    .await
    .map_err(|e| anyhow::anyhow!("the worktree could not be made: {e}"))?;
    made.map_err(|e: String| anyhow::anyhow!("no worktree: {e}; call again with `worktree: false` to run in your own checkout"))
}
