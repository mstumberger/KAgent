//! The MCP backend (time-tracker.md section 12.2): the tools of an Atlassian MCP server the owner added, called from code with no model in
//! between. The tool names and their arguments are "from documentation, not recorded": not verified against a real server. The answers are
//! read as the Cloud shape. A tool error is turned into the same errors as the other backends by its words.

use std::sync::Arc;

use async_trait::async_trait;
use serde_json::{json, Value};
use tokio::sync::Mutex;

use super::shape::{self, classify, Kind};
use super::time::Zone;
use super::{id_ok, key_ok, no_issue_writes, with_retries, Backend, Clock, Issue, IssueText, JiraError, Me, NewIssue, NewWorklog, Raw, MAX_PAGES, PAGE};

pub enum Fail {
    /// The tool answered with an error (its text).
    Tool(String),
    /// The server did not answer.
    Down(String),
}

/// One call of one tool; the answer is the tool's text.
#[async_trait]
pub trait Call: Send + Sync {
    async fn call(&self, tool: &str, args: Value) -> Result<String, Fail>;
}

pub struct McpJira {
    caller: Arc<dyn Call>,
    clock: Arc<dyn Clock>,
    zone: Arc<dyn Zone>,
    cloud: Mutex<Option<String>>,
}

impl McpJira {
    pub fn new(caller: Arc<dyn Call>, clock: Arc<dyn Clock>, zone: Arc<dyn Zone>) -> Self {
        Self { caller, clock, zone, cloud: Mutex::new(None) }
    }

    async fn tool(&self, tool: &str, args: Value) -> Result<Value, JiraError> {
        let text = with_retries(self.clock.as_ref(), || async {
            self.caller.call(tool, args.clone()).await.map_err(|f| match f {
                Fail::Tool(t) => classify(&t),
                Fail::Down(why) => JiraError::Unavailable(why.chars().take(120).collect()),
            })
        })
        .await?;
        if text.trim().is_empty() {
            return Ok(Value::Null);
        }
        serde_json::from_str(text.trim()).map_err(|_| JiraError::Malformed("the tool did not answer with JSON".into()))
    }

    /// The site the tools work on: the first the account can reach.
    async fn cloud_id(&self) -> Result<String, JiraError> {
        let mut held = self.cloud.lock().await;
        if let Some(id) = held.clone() {
            return Ok(id);
        }
        let sites = self.tool("getAccessibleAtlassianResources", json!({})).await?;
        let id = sites.as_array().and_then(|a| a.first()).and_then(|s| s["id"].as_str()).ok_or_else(|| JiraError::Malformed("no Atlassian site".into()))?.to_string();
        *held = Some(id.clone());
        Ok(id)
    }

    fn write_args(&self, cloud: &str, key: &str, w: &NewWorklog) -> Value {
        json!({"cloudId": cloud, "issueIdOrKey": key, "started": super::time::format_started(self.zone.as_ref(), w.start), "timeSpentSeconds": w.seconds, "commentBody": w.comment})
    }
}

#[async_trait]
impl Backend for McpJira {
    fn name(&self) -> &'static str {
        "mcp"
    }

    async fn whoami(&self) -> Result<Me, JiraError> {
        shape::me(Kind::Cloud, &self.tool("atlassianUserInfo", json!({})).await?)
    }

    async fn issue(&self, key: &str) -> Result<Issue, JiraError> {
        let key = key_ok(key)?;
        let cloud = self.cloud_id().await?;
        shape::issue(&self.tool("getJiraIssue", json!({"cloudId": cloud, "issueIdOrKey": key, "fields": ["summary", "status"]})).await?)
    }

    async fn search(&self, jql: &str, limit: usize) -> Result<Vec<Issue>, JiraError> {
        let cloud = self.cloud_id().await?;
        let (mut out, mut token) = (Vec::new(), None::<String>);
        for _ in 0..MAX_PAGES {
            let mut args = json!({"cloudId": cloud, "jql": jql, "fields": ["summary", "status"], "maxResults": PAGE});
            if let Some(t) = &token {
                args["nextPageToken"] = json!(t);
            }
            let page = self.tool("searchJiraIssuesUsingJql", args).await?;
            let got = shape::issues(&page["issues"])?;
            let n = got.len();
            out.extend(got);
            if out.len() >= limit {
                out.truncate(limit);
                return Ok(out);
            }
            match page["nextPageToken"].as_str() {
                Some(t) if n > 0 => token = Some(t.to_string()),
                _ => return Ok(out),
            }
        }
        Err(JiraError::Malformed("too many pages".into()))
    }

    async fn issue_worklogs(&self, key: &str) -> Result<Vec<Raw>, JiraError> {
        let key = key_ok(key)?;
        let cloud = self.cloud_id().await?;
        let (mut out, mut start) = (Vec::new(), 0usize);
        for _ in 0..MAX_PAGES {
            let page = self.tool("getJiraIssueWorklogs", json!({"cloudId": cloud, "issueIdOrKey": key, "startAt": start, "maxResults": PAGE})).await?;
            let list = page["worklogs"].as_array().ok_or_else(|| JiraError::Malformed("no worklogs list".into()))?;
            for w in list {
                out.push(shape::raw(Kind::Cloud, w)?);
            }
            start += list.len();
            if list.is_empty() || page["total"].as_u64().is_none_or(|t| start as u64 >= t) {
                return Ok(out);
            }
        }
        Err(JiraError::Malformed("too many pages".into()))
    }

    async fn add_worklog(&self, issue: &str, w: &NewWorklog) -> Result<Raw, JiraError> {
        let key = key_ok(issue)?;
        let cloud = self.cloud_id().await?;
        shape::raw(Kind::Cloud, &self.tool("addWorklogToJiraIssue", self.write_args(&cloud, &key, w)).await?)
    }

    async fn update_worklog(&self, issue: &str, id: &str, w: &NewWorklog) -> Result<Raw, JiraError> {
        let (key, id) = (key_ok(issue)?, id_ok(id)?);
        let cloud = self.cloud_id().await?;
        let mut args = self.write_args(&cloud, &key, w);
        args["worklogId"] = json!(id);
        shape::raw(Kind::Cloud, &self.tool("updateJiraWorklog", args).await?)
    }

    async fn delete_worklog(&self, issue: &str, id: &str) -> Result<(), JiraError> {
        let (key, id) = (key_ok(issue)?, id_ok(id)?);
        let cloud = self.cloud_id().await?;
        self.tool("deleteJiraWorklog", json!({"cloudId": cloud, "issueIdOrKey": key, "worklogId": id})).await.map(|_| ())
    }

    async fn get_issue(&self, key: &str) -> Result<IssueText, JiraError> {
        let key = key_ok(key)?;
        let cloud = self.cloud_id().await?;
        shape::issue_text(&self.tool("getJiraIssue", json!({"cloudId": cloud, "issueIdOrKey": key, "fields": ["summary", "status", "description", "labels"]})).await?)
    }

    /// The server's tool for this is not known (tickets.md section 16.6): never guessed.
    async fn create_issue(&self, _issue: &NewIssue) -> Result<String, JiraError> {
        Err(no_issue_writes())
    }

    async fn update_issue(&self, _key: &str, _summary: &str, _description: &str) -> Result<(), JiraError> {
        Err(no_issue_writes())
    }
}
