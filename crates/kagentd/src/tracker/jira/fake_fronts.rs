//! The MCP and `acli` fronts of the fake Jira: the same model, answers in the Cloud shape, faults in the words a tool or a program uses.

use async_trait::async_trait;
use serde_json::{json, Value};

use super::acli::{RunFail, Runner};
use super::fake::{Fault, Shared, ME_CLOUD};
use super::mcp::{Call, Fail};
use super::shape::{self, Kind};

/// The words of a failure, or what a faulty tool prints; `None` when the call goes on.
fn fault_words(m: &mut super::fake::Model) -> Option<Result<String, String>> {
    match m.fault.clone()? {
        Fault::Unauthorized => Some(Err("HTTP 401 Unauthorized".into())),
        Fault::Forbidden => Some(Err("HTTP 403 Forbidden".into())),
        Fault::Server => Some(Err("HTTP 503 Service Unavailable".into())),
        Fault::Malformed => Some(Ok("<html>nope".into())),
        Fault::RateLimit { after, times } if times > 0 => {
            m.fault = Some(Fault::RateLimit { after, times: times - 1 });
            Some(Err(format!("HTTP 429 Too Many Requests, retry after {after} seconds")))
        }
        _ => None,
    }
}

pub struct FakeMcp(pub Shared);

#[async_trait]
impl Call for FakeMcp {
    async fn call(&self, tool: &str, args: Value) -> Result<String, Fail> {
        let mut m = self.0.lock().unwrap();
        m.requests.push(tool.to_string());
        if let Some(f) = fault_words(&mut m) {
            return f.map_err(Fail::Tool);
        }
        let key = args["issueIdOrKey"].as_str().unwrap_or("");
        let nf = || Fail::Tool("404 Issue does not exist".into());
        let out = match tool {
            "atlassianUserInfo" => json!({"accountId": ME_CLOUD, "displayName": "Me Tester", "emailAddress": "me@example.test"}),
            "getAccessibleAtlassianResources" => json!([{"id": "site-1", "name": "example"}]),
            "getJiraIssue" => m.issue_json(key).ok_or_else(nf)?,
            "searchJiraIssuesUsingJql" => m.search_page(args["jql"].as_str().unwrap_or(""), args["nextPageToken"].as_str(), Kind::Cloud, 0),
            "getJiraIssueWorklogs" if m.has_issue(key) => m.worklog_page(key, args["startAt"].as_u64().unwrap_or(0) as usize, Kind::Cloud),
            "addWorklogToJiraIssue" | "updateJiraWorklog" if m.has_issue(key) => {
                let id = args["worklogId"].as_str().and_then(|i| i.parse().ok());
                let w = m.write(key, id, args["started"].as_str().unwrap_or(""), args["timeSpentSeconds"].as_i64().unwrap_or(0), args["commentBody"].as_str().unwrap_or("")).ok_or_else(nf)?;
                if id.is_none() && m.lost() {
                    return Err(Fail::Down("the request timed out".into()));
                }
                m.worklog_json(&w, Kind::Cloud)
            }
            "deleteJiraWorklog" if m.has_issue(key) => {
                return if args["worklogId"].as_str().and_then(|i| i.parse().ok()).is_some_and(|i| m.remove(key, i)) { Ok(String::new()) } else { Err(nf()) };
            }
            _ => return Err(nf()),
        };
        Ok(out.to_string())
    }
}

pub struct FakeAcli(pub Shared);

/// A flag's value, written `--name value` or `--name=value`.
fn flag<'a>(args: &'a [String], name: &str) -> Option<&'a str> {
    let eq = format!("{name}=");
    if let Some(v) = args.iter().find_map(|a| a.strip_prefix(eq.as_str())) {
        return Some(v);
    }
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).map(String::as_str)
}

#[async_trait]
impl Runner for FakeAcli {
    async fn run(&self, args: &[String]) -> Result<String, RunFail> {
        let mut m = self.0.lock().unwrap();
        m.requests.push(args.join(" "));
        if let Some(f) = fault_words(&mut m) {
            return f.map_err(RunFail::Exit);
        }
        let nf = || RunFail::Exit("Error: 404 issue does not exist".into());
        let a: Vec<&str> = args.iter().map(String::as_str).collect();
        if a.len() > 4 && a[..3] == ["jira", "workitem", "worklog"] && !m.has_issue(a[4]) {
            return Err(nf());
        }
        let out = match a.as_slice() {
            ["jira", "auth", "status", ..] => json!({"accountId": ME_CLOUD, "displayName": "Me Tester", "emailAddress": "me@example.test"}),
            ["jira", "workitem", "view", key, ..] => m.issue_json(key).ok_or_else(nf)?,
            ["jira", "workitem", "search", ..] => {
                let found = m.search(flag(args, "--jql").unwrap_or(""));
                Value::Array(found.iter().filter_map(|i| m.issue_json(&i.key)).collect())
            }
            ["jira", "workitem", "worklog", "list", key, ..] => {
                let all: Vec<Value> = m.worklogs.iter().filter(|w| w.issue == *key).map(|w| m.worklog_json(w, Kind::Cloud)).collect();
                Value::Array(all)
            }
            ["jira", "workitem", "worklog", "add", key, ..] => {
                let w = m.write(key, None, flag(args, "--started").unwrap_or(""), flag(args, "--time-spent-seconds").and_then(|s| s.parse().ok()).unwrap_or(0), flag(args, "--comment").unwrap_or("")).ok_or_else(nf)?;
                if m.lost() {
                    return Err(RunFail::Timeout);
                }
                m.worklog_json(&w, Kind::Cloud)
            }
            ["jira", "workitem", "worklog", "update", key, id, ..] => {
                let w = m.write(key, id.parse().ok(), flag(args, "--started").unwrap_or(""), flag(args, "--time-spent-seconds").and_then(|s| s.parse().ok()).unwrap_or(0), flag(args, "--comment").unwrap_or("")).ok_or_else(nf)?;
                m.worklog_json(&w, Kind::Cloud)
            }
            ["jira", "workitem", "worklog", "delete", key, id, ..] => {
                return if id.parse().is_ok_and(|i| m.remove(key, i)) { Ok(String::new()) } else { Err(nf()) };
            }
            _ => return Err(RunFail::Exit("Error: unknown command".into())),
        };
        let _ = shape::Kind::Cloud;
        Ok(out.to_string())
    }
}
