//! The fake agent as the workflow runs of the bot see it: `BotRuns` for FakeAgent (moved from agent.rs).

use async_trait::async_trait;
use kagent_core::workflow::model::QuestionState;
use kagent_core::workflow::{Decision, RunState, TaskState};

use super::FakeAgent;
use crate::bots::runs_api::{BotRuns, RunView};

#[async_trait]
impl BotRuns for FakeAgent {
    fn workflows(&self) -> Vec<(String, String)> {
        self.flows.workflows.lock().unwrap().clone()
    }

    async fn projects(&self) -> Vec<String> {
        self.flows.projects.lock().unwrap().clone()
    }

    fn runs(&self) -> Vec<RunView> {
        self.flows.runs.lock().unwrap().clone()
    }

    fn run(&self, id: &str) -> Option<RunView> {
        self.flows.runs.lock().unwrap().iter().find(|r| r.id == id).cloned()
    }

    async fn start_run(&self, workflow: &str, project: &str, goal: &str) -> Result<String, String> {
        self.flows.change(format!("start {workflow} {project} {goal}"), |_| {})?;
        let mut runs = self.flows.runs.lock().unwrap();
        let id = format!("run_{}", runs.len() + 1);
        let mut run = crate::bots::runs_tg::fixtures::run(&id, RunState::Planning, Vec::new());
        run.title = goal.to_string();
        run.workflow = workflow.to_string();
        run.project = project.to_string();
        runs.insert(0, run);
        Ok(id)
    }

    async fn pause_run(&self, id: &str) -> Result<(), String> {
        self.flows.change(format!("pause {id}"), |_| {})?;
        self.flows.edit(id, |r| r.state = RunState::Paused);
        Ok(())
    }

    async fn continue_run(&self, id: &str) -> Result<(), String> {
        self.flows.change(format!("continue {id}"), |_| {})?;
        self.flows.edit(id, |r| r.state = RunState::Working);
        Ok(())
    }

    async fn stop_run(&self, id: &str) -> Result<(), String> {
        self.flows.change(format!("stop {id}"), |_| {})?;
        self.flows.edit(id, |r| {
            r.state = RunState::Stopped;
            r.reason = "stopped by the owner".into();
        });
        Ok(())
    }

    fn approve_plan(&self, id: &str) -> Result<(), String> {
        let state = self.run(id).map(|r| r.state);
        if state != Some(RunState::AwaitingApproval) {
            return Err("there is no plan to approve".into());
        }
        self.flows.change(format!("approve {id}"), |_| {})?;
        self.flows.edit(id, |r| r.state = RunState::Working);
        Ok(())
    }

    fn reject_plan(&self, id: &str, reason: &str) -> Result<(), String> {
        if self.run(id).map(|r| r.state) != Some(RunState::AwaitingApproval) {
            return Err("there is no plan to reject".into());
        }
        self.flows.change(format!("reject {id} {reason}"), |_| {})?;
        self.flows.edit(id, |r| {
            r.state = RunState::Planning;
            r.rejections += 1;
        });
        Ok(())
    }

    async fn decide(&self, id: &str, task: &str, choice: Decision) -> Result<(), String> {
        let needs = self.run(id).and_then(|r| r.tasks.iter().find(|t| t.id == task).map(|t| t.state == TaskState::NeedsOwner));
        if needs != Some(true) {
            return Err(format!("task {task} does not need a decision"));
        }
        self.flows.change(format!("decide {id} {task} {choice:?}"), |_| {})?;
        self.flows.edit(id, |r| {
            if let Some(t) = r.tasks.iter_mut().find(|t| t.id == task) {
                t.state = match choice {
                    Decision::MoreRound => TaskState::Changes,
                    Decision::Accept => TaskState::Done,
                    Decision::Drop => TaskState::Dropped,
                };
            }
        });
        Ok(())
    }

    fn answer(&self, id: &str, question: &str, text: &str) -> Result<(), String> {
        let open = self.run(id).and_then(|r| r.questions.iter().find(|q| q.id == question).map(|q| q.state != QuestionState::Answered));
        if open != Some(true) {
            return Err("the question was answered already".into());
        }
        self.flows.change(format!("answer {id} {question} {text}"), |_| {})?;
        self.flows.edit(id, |r| {
            if let Some(q) = r.questions.iter_mut().find(|q| q.id == question) {
                q.state = QuestionState::Answered;
            }
        });
        Ok(())
    }
}
