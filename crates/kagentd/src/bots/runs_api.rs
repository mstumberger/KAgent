//! What the bot needs from the workflow runs (bots.md section 12). Every change goes through the functions the board's
//! routes use (`runs/http.rs`), so there is one way to approve a plan or to answer a question. The tests use a fake.

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use kagent_core::workflow::model::QuestionState;
use kagent_core::workflow::{Decision, Run, RunState, TaskState};
use serde_json::json;

use super::agent::DaemonAgent;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskView {
    pub id: String,
    pub title: String,
    pub state: TaskState,
    pub round: u32,
    /// The report of the latest round.
    pub report: String,
    /// The `must` findings of the latest round, one line each.
    pub findings: Vec<String>,
    pub ticket: Option<String>,
    pub error: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuestionView {
    pub id: String,
    pub task: String,
    pub text: String,
    pub options: Vec<String>,
    pub state: QuestionState,
}

/// A run as the chat sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunView {
    pub id: String,
    pub title: String,
    pub workflow: String,
    pub project: String,
    pub state: RunState,
    pub reason: String,
    pub plan_summary: String,
    pub tasks: Vec<TaskView>,
    pub questions: Vec<QuestionView>,
    pub report: String,
    /// The run's ticket, when it has one.
    pub ticket: Option<String>,
    /// How many times the owner sent the plan back.
    pub rejections: u32,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl RunView {
    pub fn done(&self) -> usize {
        self.tasks.iter().filter(|t| t.state == TaskState::Done).count()
    }

    /// The run as the chat shows it; the daemon's `Run` is large and holds worker text the chat does not need.
    pub fn of(run: &Run) -> Self {
        Self {
            id: run.id.clone(),
            title: run.title.clone(),
            workflow: run.workflow.clone(),
            project: run.project.clone(),
            state: run.state,
            reason: run.reason.clone(),
            plan_summary: run.plan_summary.clone(),
            tasks: run
                .tasks
                .iter()
                .map(|t| TaskView {
                    id: t.id.clone(),
                    title: t.title.clone(),
                    state: t.state,
                    round: t.round,
                    report: t.last_report().to_string(),
                    findings: t.open_findings().iter().map(|f| format!("{}{} {}", f.file, if f.line > 0 { format!(":{}", f.line) } else { String::new() }, f.what).trim().to_string()).collect(),
                    ticket: t.ka_ticket.clone().or_else(|| t.ticket.clone()),
                    error: t.error.clone(),
                })
                .collect(),
            questions: run.questions.iter().map(|q| QuestionView { id: q.id.clone(), task: q.task.clone(), text: q.text.clone(), options: q.options.clone(), state: q.state }).collect(),
            // A flow's report quotes what its workers and commands said, and that does not leave the run (flows.md section 2.4).
            report: if run.flow.is_some() { kagent_core::workflow::ladder_words::outcome(run) } else { run.report.clone() },
            ticket: run.ticket.clone(),
            rejections: run.rejections,
            created_at: run.created_at,
            updated_at: run.updated_at,
        }
    }
}

#[async_trait]
pub trait BotRuns: Send + Sync {
    /// The workflows that can start: name and description.
    fn workflows(&self) -> Vec<(String, String)>;
    /// The folders runs may start in (the known projects).
    async fn projects(&self) -> Vec<String>;
    /// Every run, newest first.
    fn runs(&self) -> Vec<RunView>;
    fn run(&self, id: &str) -> Option<RunView>;
    /// `POST /api/runs`; the id of the run.
    async fn start_run(&self, workflow: &str, project: &str, goal: &str) -> Result<String, String>;
    async fn pause_run(&self, id: &str) -> Result<(), String>;
    async fn continue_run(&self, id: &str) -> Result<(), String>;
    async fn stop_run(&self, id: &str) -> Result<(), String>;
    fn approve_plan(&self, id: &str) -> Result<(), String>;
    fn reject_plan(&self, id: &str, reason: &str) -> Result<(), String>;
    async fn decide(&self, id: &str, task: &str, choice: Decision) -> Result<(), String>;
    fn answer(&self, id: &str, question: &str, text: &str) -> Result<(), String>;
}

fn why(e: crate::server::HttpError) -> String {
    e.2
}

#[async_trait]
impl BotRuns for DaemonAgent {
    fn workflows(&self) -> Vec<(String, String)> {
        self.runs.workflows().0.into_iter().map(|(d, _)| (d.name, d.description)).collect()
    }

    async fn projects(&self) -> Vec<String> {
        let settings = self.settings.read().unwrap().clone();
        let found = crate::project_api::projects(&settings).await;
        found["projects"].as_array().map(|list| list.iter().filter_map(|p| p["path"].as_str().map(str::to_string)).collect()).unwrap_or_default()
    }

    fn runs(&self) -> Vec<RunView> {
        // A run of a ruled project is followed in the window only (routes.md section 12.12.5).
        let mut runs: Vec<Run> = self.runs.engine.list(None).into_iter().filter(|r| !self.project_withheld(Some(&r.project))).collect();
        runs.sort_by_key(|a| std::cmp::Reverse(a.created_at));
        runs.iter().map(RunView::of).collect()
    }

    fn run(&self, id: &str) -> Option<RunView> {
        self.runs.engine.get(id).filter(|r| !self.project_withheld(Some(&r.project))).map(|r| RunView::of(&r))
    }

    async fn start_run(&self, workflow: &str, project: &str, goal: &str) -> Result<String, String> {
        let body = json!({"workflow": workflow, "project": project, "goal": goal});
        crate::runs::http::start(&self.runs.engine, &body, false).await.map(|r| r.id).map_err(why)
    }

    async fn pause_run(&self, id: &str) -> Result<(), String> {
        self.runs.engine.pause_run(id).await.map(|_| ()).map_err(|e| crate::server::HttpError::from(e).2)
    }

    async fn continue_run(&self, id: &str) -> Result<(), String> {
        self.runs.engine.continue_run(id).await.map(|_| ()).map_err(|e| crate::server::HttpError::from(e).2)
    }

    async fn stop_run(&self, id: &str) -> Result<(), String> {
        self.runs.engine.stop_run(id).await.map(|_| ()).map_err(|e| crate::server::HttpError::from(e).2)
    }

    fn approve_plan(&self, id: &str) -> Result<(), String> {
        crate::runs::http::plan(&self.runs.engine, id, &json!({"action": "approve"})).map(|_| ()).map_err(why)
    }

    fn reject_plan(&self, id: &str, reason: &str) -> Result<(), String> {
        crate::runs::http::plan(&self.runs.engine, id, &json!({"action": "reject", "reason": reason})).map(|_| ()).map_err(why)
    }

    async fn decide(&self, id: &str, task: &str, choice: Decision) -> Result<(), String> {
        let word = match choice {
            Decision::MoreRound => "more_round",
            Decision::Accept => "accept",
            Decision::Drop => "drop",
        };
        crate::runs::http::decision(&self.runs.engine, id, task, &json!({"choice": word})).await.map(|_| ()).map_err(why)
    }

    fn answer(&self, id: &str, question: &str, text: &str) -> Result<(), String> {
        crate::runs::http::answer(&self.runs.engine, id, question, &json!({"text": text})).map(|_| ()).map_err(why)
    }
}
