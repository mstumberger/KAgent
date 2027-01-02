//! Workflow runs in the daemon (workflows.md): the definitions of `<config>/workflows` with the shipped ones, the engine of
//! `kagent_core::workflow` wired to the agent, the profiles and the settings, and the routes (`http.rs`).

pub mod budget;
pub mod checks;
pub mod comments;
pub mod backtests;
pub mod compare;
pub mod evalsets;
pub mod defs;
pub mod export;
pub mod flow_run;
pub mod flows;
pub mod http;
pub mod key;
pub mod layout;
pub mod pins;
pub mod protect;
pub mod push;
pub mod schedule;
pub mod scorecard;
pub mod settings;
pub mod tickets;

#[cfg(test)]
mod pins_tests;
#[cfg(test)]
mod protect_tests;
#[cfg(test)]
mod push_tests;
#[cfg(test)]
mod budget_tests;
#[cfg(test)]
mod checks_tests;
#[cfg(test)]
mod comments_tests;
#[cfg(test)]
mod class_tests;
#[cfg(test)]
mod backtests_tests;
#[cfg(test)]
mod compare_tests;
#[cfg(test)]
mod flow_kinds_tests;
#[cfg(test)]
mod flow_run_tests;
#[cfg(test)]
mod flows_tests;
#[cfg(test)]
mod gated;
#[cfg(test)]
mod defs_tests;
#[cfg(test)]
mod layout_tests;
#[cfg(test)]
mod schedule_flow_tests;
#[cfg(test)]
mod schedule_tests;
#[cfg(test)]
mod scorecard_tests;
#[cfg(test)]
pub(crate) mod tests;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use kagent_core::agent::children::Profile;
use kagent_core::agent::Agent;
use kagent_core::tools::workflow::WorkflowAccess;
use kagent_core::agent::children::CoderLauncher;
use kagent_core::workflow::{roles, shipped, Definition, Engine, EngineConfig, Kind};
use serde::Serialize;

use crate::subagents::ProfileHub;

pub use schedule::Starter;
pub use settings::WorkflowsSection;

/// A file of `<config>/workflows` that is not a valid definition, with the reason.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InvalidWorkflow {
    pub file: String,
    pub reason: String,
}

pub struct Runs {
    pub engine: Arc<Engine>,
    dir: PathBuf,
    profiles: Arc<ProfileHub>,
    coders: Arc<crate::coders::Coders>,
    /// Writes of the definitions go one at a time (check, then write).
    lock: std::sync::Mutex<()>,
}

/// Whether a name is a profile of the kind: the owner's subagent profiles and the three roles, or a coding agent's.
pub fn known_profile(hub: &ProfileHub, coders: &crate::coders::Coders, kind: Kind, name: &str) -> bool {
    match kind {
        Kind::Subagent => profile_of(hub, name).is_some(),
        Kind::Coder => coders.profiles().iter().any(|p| p.name == name),
    }
}

/// The profile a name stands for: the owner's files and the built-ins of `agents.md`, then the three roles.
pub fn profile_of(hub: &ProfileHub, name: &str) -> Option<Profile> {
    hub.find(name).or_else(|| roles::profile(name))
}

/// The shipped definitions and the valid files of `dir`; the others with their reasons. A file cannot take a shipped name.
pub fn catalog(dir: &Path, known: &dyn Fn(Kind, &str) -> bool) -> (Vec<(Definition, bool)>, Vec<InvalidWorkflow>) {
    let mut out: Vec<(Definition, bool)> = shipped::all(known).into_iter().map(|d| (d, true)).collect();
    let mut invalid = Vec::new();
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir).map(|rd| rd.flatten().map(|e| e.path()).filter(|p| matches!(p.extension().and_then(|e| e.to_str()), Some("yaml" | "yml"))).collect()).unwrap_or_default();
    files.sort();
    for path in files {
        let file = path.file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default();
        let stem = path.file_stem().map(|f| f.to_string_lossy().to_string()).unwrap_or_default();
        if shipped::is_shipped(&stem) {
            invalid.push(InvalidWorkflow { file, reason: "a shipped workflow has this name: it cannot be a file".into() });
            continue;
        }
        match std::fs::read_to_string(&path).map_err(|e| format!("cannot be read: {e}")).and_then(|text| Definition::parse(&text, &stem, known)) {
            Ok(d) => out.push((d, false)),
            Err(reason) => {
                tracing::warn!("workflow {} is not used: {reason}", path.display());
                invalid.push(InvalidWorkflow { file, reason });
            }
        }
    }
    (out, invalid)
}

/// `<config>/check-approvals.json`, beside `<config>/workflows`.
pub fn approvals_path(workflows_dir: &Path) -> PathBuf {
    workflows_dir.parent().unwrap_or(workflows_dir).join("check-approvals.json")
}

impl Runs {
    /// Once the agent exists: the engine over `<data>/runs`, the runs on disk read back, the tools attached.
    pub fn start(agent: Arc<Agent>, access: WorkflowAccess, profiles: Arc<ProfileHub>, coders: Arc<crate::coders::Coders>, data_runs: PathBuf, dir: PathBuf, max_runs: u32, continue_after_limit: bool, project_check: kagent_core::tools::workflow::ProjectCheck) -> Arc<Self> {
        let data_runs_parent = data_runs.parent().map(Path::to_path_buf);
        let (lookup_hub, def_hub, def_dir, def_coders) = (profiles.clone(), profiles.clone(), dir.clone(), coders.clone());
        let engine = Engine::new(
            agent,
            data_runs,
            Arc::new(move |name: &str| profile_of(&lookup_hub, name)),
            Arc::new(move |name: &str| {
                let (hub, coders) = (def_hub.clone(), def_coders.clone());
                let (defs, _) = catalog(&def_dir, &move |kind, p| known_profile(&hub, &coders, kind, p));
                defs.into_iter().map(|(d, _)| d).find(|d| d.name == name).ok_or_else(|| format!("no workflow '{name}': call GET /api/workflows for the list"))
            }),
        );
        // The owner's graph flows, read and checked again at each start (flows.md section 2.3).
        {
            let (hub, coders, dir) = (profiles.clone(), coders.clone(), dir.clone());
            let weak = Arc::downgrade(&engine);
            engine.set_flows(Arc::new(move |name: &str| {
                let engine = weak.upgrade().ok_or("KAgent is stopping")?;
                flows::read(&dir, &|kind, p| known_profile(&hub, &coders, kind, p), &engine, name)
            }));
        }
        // What is cut from a worker's first request before it is kept (workflows.md section 33.3).
        engine.set_prompt_filter(Arc::new(export::left_out::prompt));
        // The pins of a run are signed with a key of the daemon that no tool can read (workflows.md section 28.5); without it no run is re-run.
        match dir.parent().map(|c| key::load_or_create(&c.join("runs.secret"))) {
            Some(Ok(k)) => engine.set_pin_key(k),
            Some(Err(e)) => tracing::warn!("the key of the runs cannot be used, so no run can be re-run: {e}"),
            None => {}
        }
        engine.set_config(EngineConfig { max_runs: max_runs as usize, ..Default::default() });
        engine.set_config(EngineConfig { continue_after_limit, ..engine.config() });
        // The owner's approvals of check commands live in the config folder, never in a project (workflows.md section 16.3).
        // A sandboxed check never sees KAgent's own config and data folders: they are on the deny list of grants (section 23.4).
        let own: Vec<PathBuf> = [dir.parent().map(Path::to_path_buf), data_runs_parent.clone()].into_iter().flatten().collect();
        let forbidden = kagent_core::sandbox::grants::Forbidden::of_this_user(&own);
        engine.set_approvals(Arc::new(kagent_core::workflow::checks::ApprovalStore::new(approvals_path(&dir)).with_forbidden(forbidden)));
        // The scorecard of facts per role and model sits beside the runs, never inside a run's folder (workflows.md section 18.4).
        if let Some(data) = data_runs_parent {
            engine.set_scorecard(Arc::new(kagent_core::workflow::scorecard::Scorecard::new(data.join("scorecard.jsonl"))));
            // Runs that ended before scorecards existed get a row once (workflows.md section 18.8).
            let added = engine.backfill_scorecard();
            if added > 0 {
                tracing::info!("{added} scorecard row(s) made from older runs");
            }
        }
        let n = engine.recover();
        if n > 0 {
            tracing::info!("{n} workflow run(s) read back");
        }
        access.attach(&engine);
        access.set_project_check(project_check);
        Arc::new(Self { engine, dir, profiles, coders, lock: std::sync::Mutex::new(()) })
    }

    /// The library a flow's skill nodes name skills of (flows.md section 3.6).
    pub fn set_skills(&self, hub: Arc<crate::skills::SkillHub>) {
        self.engine.set_skills(Arc::new(move |name: &str| hub.for_a_flow(name)));
    }

    #[cfg(test)]
    pub(crate) fn profile_hub(&self) -> &ProfileHub {
        &self.profiles
    }

    pub fn set_max_runs(&self, max: u32) {
        let mut cfg = self.engine.config();
        cfg.max_runs = max as usize;
        self.engine.set_config(cfg);
    }

    /// `workflows.continueAfterLimit` (workflows.md section 13.3).
    pub fn set_continue_after_limit(&self, on: bool) {
        let mut cfg = self.engine.config();
        cfg.continue_after_limit = on;
        self.engine.set_config(cfg);
    }

    /// `workflows.backtest.minFreeGb` (workflows.md section 32.5).
    pub fn set_backtest_min_free_gb(&self, gb: u32) {
        let mut cfg = self.engine.config();
        cfg.backtest_min_free_gb = gb;
        self.engine.set_config(cfg);
    }

    /// `workflows.push` (workflows.md section 30.3).
    pub fn set_push(&self, push: kagent_core::workflow::push_names::PushPolicy) {
        let mut cfg = self.engine.config();
        cfg.push = push;
        self.engine.set_config(cfg);
    }

    /// The definitions now, and the files that are not valid. A file with a push step while pushing is off is not valid (section 30.3).
    pub fn workflows(&self) -> (Vec<(Definition, bool)>, Vec<InvalidWorkflow>) {
        let (hub, coders) = (self.profiles.clone(), self.coders.clone());
        let (defs, mut invalid) = catalog(&self.dir, &move |kind, p| known_profile(&hub, &coders, kind, p));
        let push = self.engine.config().push;
        let mut ok = Vec::new();
        for (d, shipped) in defs {
            match kagent_core::workflow::push_def::setting_problem(&d, &push) {
                Some(reason) => invalid.push(InvalidWorkflow { file: format!("{}.yaml", d.name), reason }),
                None => ok.push((d, shipped)),
            }
        }
        (ok, invalid)
    }
}
