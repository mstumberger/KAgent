//! Starting a subagent, in a folder, and starting a finished one again; moved from agent/children/run.rs.

use super::*;

impl Agent {
    /// Start a subagent of `req.parent` for one job: a child session (origin `subagent`,
    /// the parent in its meta, the description as its title) whose turn runs now or waits
    /// for a free slot. A subagent cannot start subagents.
    pub async fn start_child(self: &Arc<Self>, req: ChildRequest) -> anyhow::Result<ChildView> {
        self.start_child_in(req, None, None).await
    }

    /// As `start_child`, in `folder` instead of the parent's (a workflow's worktree for one task, workflows.md section 13.6). The
    /// folder is where the child's prompt and its tools' defaults point; the caller checked it.
    /// `created` is called with the new session's id before its first turn can start (the workflow engine registers the worker there, so
    /// its first model request is already checked against a budget, workflows.md section 17.3).
    pub async fn start_child_in(self: &Arc<Self>, req: ChildRequest, folder: Option<String>, created: Option<super::CreatedHook>) -> anyhow::Result<ChildView> {
        let description = req.description.trim();
        let prompt = req.prompt.trim();
        if description.is_empty() || description.chars().count() > MAX_DESCRIPTION_CHARS {
            anyhow::bail!("the description of the job is needed: at most {MAX_DESCRIPTION_CHARS} characters");
        }
        if prompt.is_empty() || prompt.chars().count() > MAX_PROMPT_CHARS {
            anyhow::bail!("the prompt of the job is needed: at most {MAX_PROMPT_CHARS} characters");
        }
        let parent = self.store.meta(&req.parent).await.map_err(|_| anyhow::anyhow!("there is no session '{}' to start a subagent of", req.parent))?;
        // The depth limit (agents.md section 2), here and again when a call runs.
        if parent.origin == SessionOrigin::Subagent {
            anyhow::bail!("a subagent cannot start subagents: do the work with your own tools and end with a complete answer");
        }
        // Plan mode researches only, so its subagents do too (agents.md section 2).
        if parent.planning && !req.profile.read_only {
            anyhow::bail!(crate::plan::PLAN_SUBAGENT_DENIED);
        }
        // Never more than its parent holds (agents.md section 2c). A workflow worker's parent is the run's own session, which is not
        // restricted; the workers were tested against the session that started the run (`Engine::start_run_from`).
        self.load_left_out(&req.parent).await.map_err(anyhow::Error::msg)?;
        self.check_subagent(&req.parent, &req.profile.name, &req.profile.authority())?;
        // The model of the child (agents.md section 2a): the one the call named, else the profile's, else the worker model, else
        // the conversation's; empty = the chat model. One that is not a ref, or that the providers do not know (where they can be
        // asked), is refused here and not at the first request of the child. The local model passes a profile name here in about
        // half of its calls.
        let named = req.model.as_deref().map(str::trim).filter(|m| !m.is_empty()).unwrap_or_else(|| req.profile.model.trim());
        // A workflow worker keeps its role's model; a job marked strong skips the worker model.
        let worker_model = self.children.rules().worker_model.trim().to_string();
        let use_worker = named.is_empty() && !req.worker && req.strong.is_none() && !worker_model.is_empty();
        if use_worker && !(worker_model.contains("::") && self.children.model_window().is_none_or(|read| read(&worker_model).is_some())) {
            anyhow::bail!("the worker model '{worker_model}' (Settings -> Subagents) is not a model the providers know: the owner picks another there, or name a model ref in `model`");
        }
        // Else the model the conversation chose, when it can answer (context.md section 5).
        let inherited = (named.is_empty() && !req.worker && !use_worker).then(|| parent.model.clone()).flatten().filter(|m| self.model_usable(m).is_ok());
        let model = if use_worker { worker_model.as_str() } else { inherited.as_deref().unwrap_or(named) };
        if !model.is_empty() && !(model.contains("::") && self.children.model_window().is_none_or(|read| read(model).is_some())) {
            anyhow::bail!("model '{model}' is not a model the providers know: pass a model ref (<providerId>::<modelId>), or leave `model` out (the profile's model, else the chat model)");
        }
        // The project's provider rule (routes.md section 12.5): a model it refuses is refused before the child exists.
        if let Some(why) = self.rule_refuses_model(folder.as_deref().or(parent.project.as_deref()), model) {
            anyhow::bail!(why);
        }
        let state = self.state(&req.parent).await?;
        let digest = if req.no_digest || state.messages.lock().await.is_empty() { String::new() } else { self.store.digest(&req.parent, DIGEST_CHARS).await.unwrap_or_default() };
        let mut meta = self.store.create_with(description, SessionOrigin::Subagent, Some(req.parent.clone())).await?;
        // The child works in the folder of its parent (sidebar.md section 4.2), before its first turn.
        if folder.is_some() || parent.project.is_some() {
            meta.project = folder.or_else(|| parent.project.clone());
            self.store.save_meta(&meta).await?;
        }
        let id = meta.id;
        // The restriction is complete before anything can run in the session: first the profile's, then what the caller adds to it
        // (a workflow worker's box and write-set, workflows.md section 29.2), which keeps the rest.
        let restriction = Restriction { groups: (!req.profile.tool_groups.is_empty()).then(|| req.profile.tool_groups.clone()), read_only: req.profile.read_only, child: true, worker: req.worker, planner: req.worker && req.profile.name == crate::workflow::roles::PLANNER, answer_schema: None, write_guard: None, worker_box: None };
        self.children.restrict(&id, restriction);
        if let Some(created) = created {
            created(&id);
        }
        // The child of a planning session gets the plan restriction (plan-todo.md section 2):
        // the engine's flag for its own session id, without the prompt block of plan mode.
        self.state(&id).await?;
        self.permissions.set_planning(&id, parent.planning);
        let view = ChildView::new(id.clone(), description.into(), req.profile.name.clone(), ChildStatus::Queued);
        // The owner's memory for the brief (memory.md section 12.7): the core files and the project's map, gated by the child's
        // model (its window decides the caps). The daemon gates it by the project rule, so a model the rule refuses gets no project
        // memory; empty when memory is off or there is no daemon source.
        let context_tokens = self.children.model_window().and_then(|read| read(model)).map_or(0, |info| info.context_tokens);
        let memory = self.child_memory().map(|m| m.subagent_block(meta.project.as_deref(), model, context_tokens)).unwrap_or_default();
        // A workflow worker is not held to its profile's answer shape: the engine has its own (agents.md section 12).
        let contract = req.profile.output.clone().filter(|_| !req.worker);
        // The owner's paragraph for a job that changes things (agent-loop.md F.4a): a subagent's, not a workflow worker's.
        let mut block = subagent_block(description, &req.profile, !req.worker && req.profile.builds());
        if let Some(c) = &contract {
            block.push_str(&super::super::contract::shape_lines(c));
        }
        let job = Job {
            model_ref: model.to_string(),
            max_iterations: req.profile.max_iterations,
            block,
            contract,
            text: Some(job_text(&digest, prompt, &memory)),
            fixed_return: super::brief::wants_report(prompt),
            decisions: super::brief::wants_decisions(prompt),
            watched: !req.worker,
        };
        // Before it can ask anything: a child of unattended work is unattended to its end.
        self.permissions.child_starts(&req.parent, &view.id);
        let (run_now, view) = self.children.insert(Child { parent: req.parent.clone(), view, job, started: None, end: watch::channel(None).0, last_emit: None, interrupted: false, coder: None, watch: Default::default(), rows: Default::default(), remote: crate::audit::remote::current() });
        if run_now {
            self.launch_child(&id).await;
        } else {
            self.child_event(&req.parent, &view);
        }
        // A turn that could not start ended the child already.
        Ok(self.children.get(&id).map_or(view, |(_, view, _, _)| view))
    }

    /// Start child `id` again with `text` (workflows.md section 3.3): the same session, so it keeps its context. `Err` when it
    /// is unknown, belongs to another session or has not finished.
    pub async fn resume_child(self: &Arc<Self>, parent: &str, id: &str, text: &str) -> anyhow::Result<ChildView> {
        match self.children.get(id) {
            Some((owner, _, _, _)) if owner == parent => {}
            _ => anyhow::bail!("no worker '{id}' belongs to this session"),
        }
        let run_now = self.children.revive(id, text.to_string()).map_err(anyhow::Error::msg)?;
        if run_now {
            self.launch_child(id).await;
        } else if let Some((owner, view, _, _)) = self.children.get(id) {
            self.child_event(&owner, &view);
        }
        self.children.get(id).map(|(_, view, _, _)| view).ok_or_else(|| anyhow::anyhow!("the worker is gone"))
    }
}
