//! The REST backend (time-tracker.md section 12.2): KAgent's own client for Jira Cloud (`/rest/api/3`, Basic `email:token`) and for Server
//! and Data Center (`/rest/api/2`, Bearer personal access token). The address is checked like every outbound address, every URL is built
//! from it and a fixed path, a redirect is never followed, and the credential is held only in the header value.

use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use base64::Engine as _;
use reqwest::{Method, StatusCode, Url};
use serde_json::Value;

use super::shape::{self, Kind};
use super::time::Zone;
use super::{id_ok, key_ok, project_ok, with_retries, Backend, Clock, Issue, IssueText, JiraError, Me, NewIssue, NewWorklog, Raw, MAX_PAGES, PAGE};

/// An answer is read up to this many bytes.
const BODY_CAP: usize = 8 << 20;

pub struct Rest {
    kind: Kind,
    base: Url,
    auth: String,
    http: reqwest::Client,
    clock: Arc<dyn Clock>,
    zone: Arc<dyn Zone>,
}

impl Rest {
    /// `address` has passed `check_url`; `email` is for Cloud only.
    pub fn new(kind: Kind, address: Url, email: &str, token: &str, clock: Arc<dyn Clock>, zone: Arc<dyn Zone>) -> Result<Self, JiraError> {
        let auth = match kind {
            Kind::Cloud => format!("Basic {}", base64::engine::general_purpose::STANDARD.encode(format!("{email}:{token}"))),
            Kind::Server => format!("Bearer {token}"),
        };
        let http = reqwest::Client::builder().redirect(reqwest::redirect::Policy::none()).timeout(Duration::from_secs(20)).connect_timeout(Duration::from_secs(10)).user_agent(concat!("kagent/", env!("CARGO_PKG_VERSION"))).build().map_err(|_| JiraError::Unavailable("no http client".into()))?;
        let mut base = address;
        base.set_query(None);
        Ok(Self { kind, base, auth, http, clock, zone })
    }

    fn api(&self) -> &'static str {
        match self.kind {
            Kind::Cloud => "rest/api/3",
            Kind::Server => "rest/api/2",
        }
    }

    fn url(&self, path: &str, query: &[(&str, String)]) -> Url {
        let mut u = self.base.clone();
        let prefix = u.path().trim_end_matches('/').to_string();
        u.set_path(&format!("{prefix}/{}/{path}", self.api()));
        if !query.is_empty() {
            u.query_pairs_mut().extend_pairs(query.iter().map(|(k, v)| (*k, v.as_str())));
        }
        u
    }

    async fn once(&self, method: Method, url: Url, body: Option<&Value>) -> Result<Value, JiraError> {
        let mut req = self.http.request(method, url).header("Authorization", &self.auth).header("Accept", "application/json");
        if let Some(b) = body {
            req = req.json(b);
        }
        let resp = req.send().await.map_err(|e| JiraError::Unavailable(e.without_url().to_string().chars().take(120).collect()))?;
        let status = resp.status();
        let retry_after = resp.headers().get("retry-after").and_then(|v| v.to_str().ok()).and_then(|v| v.trim().parse::<u64>().ok()).unwrap_or(5);
        match status {
            s if s.is_redirection() => return Err(JiraError::Unavailable("the address redirects; set the final address".into())),
            StatusCode::UNAUTHORIZED => return Err(JiraError::Refused),
            StatusCode::FORBIDDEN => return Err(JiraError::Forbidden),
            StatusCode::NOT_FOUND => return Err(JiraError::NotFound),
            StatusCode::TOO_MANY_REQUESTS => return Err(JiraError::RateLimited { retry_after }),
            s if s.is_server_error() => return Err(JiraError::Server(s.as_u16())),
            s if !s.is_success() => return Err(JiraError::Malformed(format!("status {}", s.as_u16()))),
            _ => {}
        }
        let bytes = resp.bytes().await.map_err(|e| JiraError::Unavailable(e.without_url().to_string().chars().take(120).collect()))?;
        if bytes.len() > BODY_CAP {
            return Err(JiraError::Malformed("answer too large".into()));
        }
        if bytes.is_empty() {
            return Ok(Value::Null);
        }
        serde_json::from_slice(&bytes).map_err(|_| JiraError::Malformed("not JSON".into()))
    }

    async fn send(&self, method: Method, path: &str, query: &[(&str, String)], body: Option<&Value>) -> Result<Value, JiraError> {
        let url = self.url(path, query);
        with_retries(self.clock.as_ref(), || self.once(method.clone(), url.clone(), body)).await
    }
}

#[async_trait]
impl Backend for Rest {
    fn name(&self) -> &'static str {
        "rest"
    }

    async fn whoami(&self) -> Result<Me, JiraError> {
        shape::me(self.kind, &self.send(Method::GET, "myself", &[], None).await?)
    }

    async fn issue(&self, key: &str) -> Result<Issue, JiraError> {
        let key = key_ok(key)?;
        shape::issue(&self.send(Method::GET, &format!("issue/{key}"), &[("fields", "summary,status".into())], None).await?)
    }

    async fn search(&self, jql: &str, limit: usize) -> Result<Vec<Issue>, JiraError> {
        let (mut out, mut token, mut start) = (Vec::new(), None::<String>, 0usize);
        for _ in 0..MAX_PAGES {
            let mut q = vec![("jql", jql.to_string()), ("fields", "summary,status".to_string()), ("maxResults", PAGE.to_string())];
            let path = match self.kind {
                Kind::Cloud => {
                    if let Some(t) = &token {
                        q.push(("nextPageToken", t.clone()));
                    }
                    "search/jql"
                }
                Kind::Server => {
                    q.push(("startAt", start.to_string()));
                    "search"
                }
            };
            let page = self.send(Method::GET, path, &q, None).await?;
            let got = shape::issues(&page["issues"])?;
            let n = got.len();
            out.extend(got);
            if out.len() >= limit {
                out.truncate(limit);
                return Ok(out);
            }
            match self.kind {
                Kind::Cloud => match page["nextPageToken"].as_str() {
                    Some(t) if page["isLast"] != true && n > 0 => token = Some(t.to_string()),
                    _ => return Ok(out),
                },
                Kind::Server => {
                    start += n;
                    if n == 0 || page["total"].as_u64().is_none_or(|t| start as u64 >= t) {
                        return Ok(out);
                    }
                }
            }
        }
        Err(JiraError::Malformed("too many pages".into()))
    }

    async fn issue_worklogs(&self, key: &str) -> Result<Vec<Raw>, JiraError> {
        let key = key_ok(key)?;
        let (mut out, mut start) = (Vec::new(), 0usize);
        for _ in 0..MAX_PAGES {
            let page = self.send(Method::GET, &format!("issue/{key}/worklog"), &[("startAt", start.to_string()), ("maxResults", PAGE.to_string())], None).await?;
            let list = page["worklogs"].as_array().ok_or_else(|| JiraError::Malformed("no worklogs list".into()))?;
            for w in list {
                out.push(shape::raw(self.kind, w)?);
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
        let body = shape::write_body(self.kind, self.zone.as_ref(), w);
        shape::raw(self.kind, &self.send(Method::POST, &format!("issue/{key}/worklog"), &[], Some(&body)).await?)
    }

    async fn update_worklog(&self, issue: &str, id: &str, w: &NewWorklog) -> Result<Raw, JiraError> {
        let (key, id) = (key_ok(issue)?, id_ok(id)?);
        let body = shape::write_body(self.kind, self.zone.as_ref(), w);
        shape::raw(self.kind, &self.send(Method::PUT, &format!("issue/{key}/worklog/{id}"), &[], Some(&body)).await?)
    }

    async fn delete_worklog(&self, issue: &str, id: &str) -> Result<(), JiraError> {
        let (key, id) = (key_ok(issue)?, id_ok(id)?);
        self.send(Method::DELETE, &format!("issue/{key}/worklog/{id}"), &[], None).await.map(|_| ())
    }

    async fn get_issue(&self, key: &str) -> Result<IssueText, JiraError> {
        let key = key_ok(key)?;
        let mut issue = shape::issue_text(&self.send(Method::GET, &format!("issue/{key}"), &[("fields", "summary,status,description,labels".into())], None).await?)?;
        if self.kind == shape::Kind::Server {
            issue.description = shape::unblock(&issue.description);
        }
        Ok(issue)
    }

    async fn create_issue(&self, issue: &NewIssue) -> Result<String, JiraError> {
        project_ok(&issue.project)?;
        super::label_ok(&issue.label)?;
        shape::created_key(&self.send(Method::POST, "issue", &[], Some(&shape::issue_body(self.kind, issue))).await?)
    }

    async fn update_issue(&self, key: &str, summary: &str, description: &str) -> Result<(), JiraError> {
        let key = key_ok(key)?;
        self.send(Method::PUT, &format!("issue/{key}"), &[], Some(&shape::update_body(self.kind, summary, description))).await.map(|_| ())
    }
}
