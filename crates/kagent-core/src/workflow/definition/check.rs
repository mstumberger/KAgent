//! The rules of a definition: `check` and the rules of one step (moved from definition.rs).

use super::*;

impl Definition {
    /// The rules of workflows.md section 2.
    pub fn check(&self, known_profile: &dyn Fn(Kind, &str) -> bool) -> Result<(), String> {
        if !valid_name(&self.name) {
            return Err("name: lower case letters, digits and hyphens, at most 64, starting with a letter or digit".into());
        }
        if self.description.trim().is_empty() || self.description.chars().count() > 300 {
            return Err("description: 1 to 300 characters".into());
        }
        if self.steps.is_empty() || self.steps.len() > MAX_STEPS {
            return Err(format!("steps: 1 to {MAX_STEPS} steps, not {}", self.steps.len()));
        }
        let mut seen: Vec<&str> = Vec::new();
        for (i, s) in self.steps.iter().enumerate() {
            let at = format!("steps[{i}]");
            if !valid_name(&s.id) {
                return Err(format!("{at}.id: lower case letters, digits and hyphens"));
            }
            if seen.contains(&s.id.as_str()) {
                return Err(format!("{at}.id: `{}` is used by an earlier step", s.id));
            }
            seen.push(&s.id);
            // The orchestrator has one step per `do` (workflows.md section 30.4); every other role one step.
            if self.steps[..i].iter().any(|o| o.role == s.role && (s.role != Role::Orchestrator || o.r#do == s.r#do)) {
                return Err(format!("{at}.role: a second {} step; a workflow has one step per role", s.role.word()));
            }
            if self.steps[..i].iter().any(|o| rank(o.role) > rank(s.role) || (o.role == Role::Orchestrator && s.role == Role::Orchestrator && do_rank(o.r#do) > do_rank(s.r#do))) {
                return Err(format!("{at}.role: {} comes after a later role; the order is planner, implementer, reviewer, orchestrator", s.role.word()));
            }
            self.check_step(s, &at, known_profile)?;
        }
        let find = |role| self.steps.iter().find(|s| s.role == role);
        let (build, review) = (find(Role::Implementer), find(Role::Reviewer));
        // With a team the members are the workers, and a member never reviews its own tool (workflows.md section 26).
        if let (Some(b), Some(r), true) = (build, review, self.team.is_empty()) {
            let rw = r.worker.as_ref().unwrap();
            // Every worker the implementer step can give a task (the routine one and the hard one, workflows.md section 19.2).
            let mut implementers = vec![(b.worker.as_ref().unwrap(), &b.model)];
            implementers.extend(b.hard.iter().map(|h| (&h.worker, &h.model)));
            for (bw, model) in implementers {
                if bw.kind == rw.kind && bw.profile == rw.profile && *model == r.model {
                    return Err(format!("steps[{}].worker: the reviewer is the same as the implementer (profile {}, same model): a review by the same model is not a review", self.index(&r.id), rw.profile));
                }
            }
        }
        if let (Some(_), Some(r)) = (build, review) {
            if r.on_changes.is_none() {
                return Err(format!("steps[{}].on_changes: a reviewer after an implementer says where findings go back to", self.index(&r.id)));
            }
        }
        self.check_team(known_profile)?;
        self.check_budget()?;
        super::super::checks::check_all(&self.checks)
    }

    fn check_step(&self, s: &Step, at: &str, known_profile: &dyn Fn(Kind, &str) -> bool) -> Result<(), String> {
        let worker_role = s.role != Role::Orchestrator;
        // With a team the implementer and the reviewer are members (workflows.md section 26.1).
        let by_team = !self.team.is_empty() && matches!(s.role, Role::Implementer | Role::Reviewer);
        match (&s.worker, worker_role) {
            (Some(_), true) if by_team => return Err(format!("{at}.worker: with a team the members are the workers: leave `worker` out of the {} step", s.role.word())),
            (None, true) if by_team => {
                if s.model.is_some() {
                    return Err(format!("{at}.model: with a team the members are the workers: leave `model` out of the {} step", s.role.word()));
                }
            }
            (None, true) => return Err(format!("{at}.worker: a {} step needs {{kind: subagent, profile: <name>}}", s.role.word())),
            (Some(_), false) => return Err(format!("{at}.worker: the orchestrator step has no worker")),
            (Some(w), true) if !known_profile(w.kind, &w.profile) => {
                return Err(match w.kind {
                    Kind::Subagent => format!("{at}.worker.profile: no profile '{}' (Settings -> Subagents, or planner, implementer, reviewer, general, explore)", w.profile),
                    Kind::Coder => format!("{at}.worker.profile: no coding agent profile '{}' (Settings -> Coding agents: claude-plan, claude-edit, agy-plan, agy-edit, opencode-plan, opencode-edit)", w.profile),
                });
            }
            _ => {}
        }
        if let Some(m) = &s.model {
            if s.worker.as_ref().is_some_and(|w| w.kind == Kind::Coder) {
                if let Some(why) = coder_model_problem(m) {
                    return Err(format!("{at}.model: {why}"));
                }
            } else if !valid_model_ref(m) {
                return Err(format!("{at}.model: '{m}' is not a model ref (<providerId>::<modelId>)"));
            }
        }
        if let Some(h) = &s.hard {
            self.check_hard(s, h, at, known_profile)?;
        }
        if s.gate.is_some() && s.role != Role::Planner {
            return Err(format!("{at}.gate: only the planner step has a gate"));
        }
        if s.for_each.is_some() && !matches!(s.role, Role::Implementer | Role::Reviewer) {
            return Err(format!("{at}.for_each: only the implementer and reviewer steps run for each task"));
        }
        if s.role == Role::Implementer && s.for_each.is_none() {
            return Err(format!("{at}.for_each: the implementer step needs `for_each: task`"));
        }
        if let Some(p) = s.parallel {
            if s.role != Role::Implementer {
                return Err(format!("{at}.parallel: only the implementer step has `parallel`"));
            }
            if !(1..=MAX_PARALLEL).contains(&p) {
                return Err(format!("{at}.parallel: 1 to {MAX_PARALLEL}, not {p}"));
            }
        }
        if let Some(o) = &s.on_changes {
            if s.role != Role::Reviewer {
                return Err(format!("{at}.on_changes: only the reviewer step has `on_changes`"));
            }
            if !(1..=MAX_ROUNDS).contains(&o.max_rounds) {
                return Err(format!("{at}.on_changes.max_rounds: 1 to {MAX_ROUNDS}, not {}", o.max_rounds));
            }
            let target = self.steps.iter().position(|t| t.id == o.back_to);
            let here = self.steps.iter().position(|t| t.id == s.id).unwrap_or(0);
            match target {
                Some(t) if t < here && self.steps[t].role == Role::Implementer => {}
                Some(_) => return Err(format!("{at}.on_changes.back_to: '{}' must be an earlier implementer step", o.back_to)),
                None => return Err(format!("{at}.on_changes.back_to: no step '{}'", o.back_to)),
            }
        }
        if s.r#do.is_some() && s.role != Role::Orchestrator {
            return Err(format!("{at}.do: only the orchestrator step has `do`"));
        } else if s.r#do.is_none() && s.role == Role::Orchestrator {
            return Err(format!("{at}.do: the orchestrator step needs `do: summary` (or `push`, `pull_request`)"));
        }
        super::super::push_def::check_step(self, s, at)?;
        if let Some(o) = &s.output {
            if o != "plan" || s.role != Role::Planner {
                return Err(format!("{at}.output: only `plan` on the planner step"));
            }
        }
        if s.write_set.is_some() && s.role != Role::Implementer {
            return Err(format!("{at}.write_set: only the implementer step has `write_set`"));
        }
        if s.write_set.as_deref().is_some_and(|w| w != "required") {
            return Err(format!("{at}.write_set: `required` (not '{}')", s.write_set.as_deref().unwrap_or_default()));
        }
        if s.commit.is_some() && s.role != Role::Implementer {
            return Err(format!("{at}.commit: only the implementer step has `commit`"));
        }
        if let Some(why) = super::super::protect::step_problem(s) {
            return Err(format!("{at}.{why}"));
        }
        match s.isolation.as_deref() {
            None | Some("none") => {}
            Some("worktree") if s.role == Role::Implementer => {}
            Some("worktree") => return Err(format!("{at}.isolation: `worktree` is for the implementer step: the others work where the implementer's task is")),
            Some(other) => return Err(format!("{at}.isolation: `none` (not '{other}')")),
        }
        Ok(())
    }
}
