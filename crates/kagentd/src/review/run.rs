//! The review run (factory.md section 9.3): a `claude-plan` coder run in the project KAgent under a session nobody is at (its report is
//! stored, never a turn), and its end.

use kagent_core::agent::children::{ChildStatus, CoderRequest};
use kagent_core::session::SessionOrigin;

use super::Review;
use crate::tickets::desk::PLAN_PROFILE;
use crate::tickets::kind::SELF_PROJECT;
use crate::tickets::resolve::{resolve, Resolved};

/// How a run ended: its final message, or why there is none.
pub enum Ended {
    Answer(String),
    Failed(String),
}

impl Review {
    /// The folder of the project KAgent, where the run reads (the registry's, config.md section 30).
    fn kagent_folder(&self) -> Result<String, String> {
        match resolve(&self.tickets, SELF_PROJECT) {
            Resolved::Found(path, _) => Ok(path),
            _ => Err(format!("there is no project named {SELF_PROJECT} in the registry")),
        }
    }

    /// Start the run that reads `title` with `job`: the ids of its parent session and of the run.
    pub(super) async fn launch(&self, title: &str, job: String) -> Result<(String, String), String> {
        let project = self.kagent_folder()?;
        if let Some(why) = self.agent.rule_refuses_coder(&project, PLAN_PROFILE) {
            return Err(why);
        }
        let profile = self.agent.coder_profile(PLAN_PROFILE).ok_or_else(|| format!("there is no coder profile {PLAN_PROFILE}"))?;
        let launcher = self.agent.coder_launcher().ok_or("coding agents are not available in this process")?;
        let folder = launcher.resolve_project(&project, None)?;
        let store = self.agent.store();
        let mut meta = store.create_with(&cut(&format!("Review: {title}"), 80), SessionOrigin::Run, None).await.map_err(|e| e.to_string())?;
        meta.project = Some(folder.to_string_lossy().to_string());
        store.save_meta(&meta).await.map_err(|e| e.to_string())?;
        let description = cut(&format!("Review: {title}"), kagent_core::agent::children::MAX_DESCRIPTION_CHARS);
        let req = CoderRequest { parent: meta.id.clone(), description, prompt: job, profile, project: folder, model: None, resume: None, isolation: Default::default(), no_digest: false };
        match self.agent.start_coder(req).await {
            Ok(view) => Ok((meta.id, view.id)),
            Err(e) => {
                let _ = self.agent.delete_session(&meta.id).await;
                Err(e.to_string())
            }
        }
    }

    /// Wait for the end of the run.
    pub(super) async fn wait(&self, session: &str, run: &str) -> Ended {
        let Some((_, _, mut rx)) = self.agent.child_of(session, run) else { return Ended::Failed("the run is not known".into()) };
        let end = loop {
            if let Some(end) = rx.borrow().clone() {
                break end;
            }
            if rx.changed().await.is_err() {
                return Ended::Failed("the run went away".into());
            }
        };
        match end.status {
            ChildStatus::Done => Ended::Answer(end.output),
            ChildStatus::Cancelled => Ended::Failed("the run was stopped".into()),
            _ => Ended::Failed(format!("the run failed: {}", end.error.unwrap_or_else(|| "no reason given".into()))),
        }
    }
}

fn cut(text: &str, n: usize) -> String {
    kagent_core::agent::children::cut(text, n).to_string()
}
