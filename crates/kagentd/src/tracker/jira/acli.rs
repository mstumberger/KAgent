//! The `acli` backend (time-tracker.md section 12.2): the Atlassian command line, run with `--json`. The commands and the shape of what
//! they print are "from documentation, not recorded": not verified against a real `acli`. A program that is not there, that fails or that
//! is not logged in is a state, never an empty answer.

use std::sync::Arc;

use async_trait::async_trait;
use serde_json::Value;

use super::shape::{self, classify, Kind};
use super::time::Zone;
use super::{id_ok, key_ok, no_issue_writes, with_retries, Backend, Clock, Issue, IssueText, JiraError, Me, NewIssue, NewWorklog, Raw};

pub enum RunFail {
    Missing,
    Timeout,
    Exit(String),
}

/// Runs `acli args` and gives what it printed.
#[async_trait]
pub trait Runner: Send + Sync {
    async fn run(&self, args: &[String]) -> Result<String, RunFail>;
}

/// The real program, through the evidence collectors' `Sys` (a time limit, an output limit, the spawn counter).
pub struct SysRunner(pub crate::tracker::evidence::sys::Sys);

#[async_trait]
impl Runner for SysRunner {
    async fn run(&self, args: &[String]) -> Result<String, RunFail> {
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        match self.0.run("acli", &args, None).await {
            Ok(out) => Ok(out),
            Err(e) if e.contains("not installed") => Err(RunFail::Missing),
            Err(e) if e.contains("took longer") => Err(RunFail::Timeout),
            Err(e) => Err(RunFail::Exit(e)),
        }
    }
}

pub struct Acli {
    runner: Arc<dyn Runner>,
    clock: Arc<dyn Clock>,
    zone: Arc<dyn Zone>,
}

fn strings(args: &[&str]) -> Vec<String> {
    args.iter().map(|a| a.to_string()).collect()
}

impl Acli {
    pub fn new(runner: Arc<dyn Runner>, clock: Arc<dyn Clock>, zone: Arc<dyn Zone>) -> Self {
        Self { runner, clock, zone }
    }

    async fn json(&self, args: Vec<String>) -> Result<Value, JiraError> {
        let out = with_retries(self.clock.as_ref(), || async {
            self.runner.run(&args).await.map_err(|f| match f {
                RunFail::Missing => JiraError::Unavailable("acli is not installed".into()),
                RunFail::Timeout => JiraError::Unavailable("acli took too long".into()),
                RunFail::Exit(why) => classify(&why),
            })
        })
        .await?;
        if out.trim().is_empty() {
            return Ok(Value::Null);
        }
        serde_json::from_str(out.trim()).map_err(|_| JiraError::Malformed("acli did not print JSON".into()))
    }

    /// The values of a write go as one argument each, `--name=value` (time-tracker.md section 13.9): a comment that starts with `-` is never
    /// read as an option. The key and the id were checked before (`key_ok`, `id_ok`), so neither can start with `-`.
    fn write_args(&self, mut head: Vec<String>, w: &NewWorklog) -> Vec<String> {
        head.push(format!("--started={}", super::time::format_started(self.zone.as_ref(), w.start)));
        head.push(format!("--time-spent-seconds={}", w.seconds));
        if !w.comment.is_empty() {
            head.push(format!("--comment={}", w.comment));
        }
        head.push("--json".into());
        head
    }
}

#[async_trait]
impl Backend for Acli {
    fn name(&self) -> &'static str {
        "acli"
    }

    async fn whoami(&self) -> Result<Me, JiraError> {
        shape::me(Kind::Cloud, &self.json(strings(&["jira", "auth", "status", "--json"])).await?)
    }

    async fn issue(&self, key: &str) -> Result<Issue, JiraError> {
        let key = key_ok(key)?;
        shape::issue(&self.json(strings(&["jira", "workitem", "view", &key, "--fields", "key,summary,status", "--json"])).await?)
    }

    async fn search(&self, jql: &str, limit: usize) -> Result<Vec<Issue>, JiraError> {
        let v = self.json(strings(&["jira", "workitem", "search", "--jql", jql, "--fields", "key,summary,status", "--paginate", "--json"])).await?;
        let mut all = shape::issues(if v["issues"].is_array() { &v["issues"] } else { &v })?;
        all.truncate(limit);
        Ok(all)
    }

    async fn issue_worklogs(&self, key: &str) -> Result<Vec<Raw>, JiraError> {
        let key = key_ok(key)?;
        let v = self.json(strings(&["jira", "workitem", "worklog", "list", &key, "--json"])).await?;
        let list = if v["worklogs"].is_array() { &v["worklogs"] } else { &v };
        list.as_array().ok_or_else(|| JiraError::Malformed("no worklogs list".into()))?.iter().map(|w| shape::raw(Kind::Cloud, w)).collect()
    }

    async fn add_worklog(&self, issue: &str, w: &NewWorklog) -> Result<Raw, JiraError> {
        let key = key_ok(issue)?;
        shape::raw(Kind::Cloud, &self.json(self.write_args(strings(&["jira", "workitem", "worklog", "add", &key]), w)).await?)
    }

    async fn update_worklog(&self, issue: &str, id: &str, w: &NewWorklog) -> Result<Raw, JiraError> {
        let (key, id) = (key_ok(issue)?, id_ok(id)?);
        shape::raw(Kind::Cloud, &self.json(self.write_args(strings(&["jira", "workitem", "worklog", "update", &key, id]), w)).await?)
    }

    async fn delete_worklog(&self, issue: &str, id: &str) -> Result<(), JiraError> {
        let (key, id) = (key_ok(issue)?, id_ok(id)?);
        self.json(strings(&["jira", "workitem", "worklog", "delete", &key, id, "--yes", "--json"])).await.map(|_| ())
    }

    async fn get_issue(&self, key: &str) -> Result<IssueText, JiraError> {
        let key = key_ok(key)?;
        shape::issue_text(&self.json(strings(&["jira", "workitem", "view", &key, "--fields", "key,summary,status,description,labels", "--json"])).await?)
    }

    /// acli's command for this is not known (tickets.md section 16.6): never guessed.
    async fn create_issue(&self, _issue: &NewIssue) -> Result<String, JiraError> {
        Err(no_issue_writes())
    }

    async fn update_issue(&self, _key: &str, _summary: &str, _description: &str) -> Result<(), JiraError> {
        Err(no_issue_writes())
    }
}
