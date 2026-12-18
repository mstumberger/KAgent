//! The owner's mirror of one ticket (tickets.md sections 16.3 to 16.5): the only code that uses the hub's `Mirror`. Every check comes before
//! the first request to Jira; a create writes its marker first and makes one issue per ticket, ever; an update needs what the owner saw on
//! both sides; a read changes nothing.

use std::collections::HashSet;
use std::sync::{Arc, Mutex};

use chrono::Utc;
use kagent_core::audit::{AuditKind, AuditLog};
use serde::Deserialize;
use serde_json::{json, Value};

use super::record::{new_label, preview, remote_digest, Record, RecordState};
use super::settings::JiraMirror;
use crate::tickets::{By, Entry, Ticket, TicketError, Tickets};
use crate::tracker::jira::config::JiraSection;
use crate::tracker::jira::hub::Hub;
use crate::tracker::jira::{IssueText, JiraError, NewIssue};

/// What a mirror route works with, read when the request came: the hub, the two settings, the token redactor and the audit log.
pub(super) struct Env {
    pub(super) hub: Arc<Hub>,
    pub(super) jira: JiraSection,
    pub(super) mirror: JiraMirror,
    pub(super) redact: Box<dyn Fn(&str) -> String + Send + Sync>,
    pub(super) audit: Option<Arc<AuditLog>>,
}

/// `POST /api/tickets/:key/jira/create`.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct CreateReq {
    pub(super) digest: String,
    pub(super) site: String,
}

/// `POST /api/tickets/:key/jira/update`.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct UpdateReq {
    pub(super) digest: String,
    pub(super) site: String,
    pub(super) remote_digest: String,
}

/// Why nothing (more) was sent; each has its status and code in `http.rs`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum MirrorError {
    Off,
    Busy,
    Already(String),
    NotMirrored,
    Changed,
    RemoteChanged,
    SiteChanged,
    /// The issue the ticket points at does not carry its label, or is of another project (a ticket file edited by hand, a project setting
    /// changed): never written.
    NotOurs(String),
    Unsupported,
    Jira(JiraError),
    Ticket(TicketError),
}

impl From<TicketError> for MirrorError {
    fn from(e: TicketError) -> Self {
        Self::Ticket(e)
    }
}

impl From<JiraError> for MirrorError {
    fn from(e: JiraError) -> Self {
        Self::Jira(e)
    }
}

/// Whether `issue` is the ticket's own: it carries the record's label, and it and the record are of the configured project.
fn ours(issue: &IssueText, r: &Record, project: &str) -> bool {
    let of_project = issue.key.split_once('-').is_some_and(|(p, _)| p == project);
    issue.labels.iter().any(|l| *l == r.label) && of_project && r.project == project && Some(issue.key.as_str()) == r.mirrored_key()
}

/// The tickets a mirror request runs for now: a second request for one of them is `Busy`.
#[derive(Default)]
pub(in crate::tickets) struct Busy(Mutex<HashSet<String>>);

pub(super) struct Held<'a>(&'a Busy, String);

impl Drop for Held<'_> {
    fn drop(&mut self) {
        self.0 .0.lock().unwrap().remove(&self.1);
    }
}

impl Busy {
    fn hold(&self, key: &str) -> Result<Held<'_>, MirrorError> {
        if !self.0.lock().unwrap().insert(key.to_string()) {
            return Err(MirrorError::Busy);
        }
        Ok(Held(self, key.to_string()))
    }
}

fn audit(env: &Env, action: &str, ticket: &str, issue: Option<&str>, site: &str, result: &str) {
    if let Some(a) = &env.audit {
        let record = json!({"via": "owner window", "action": action, "ticket": ticket, "issue": issue, "site": site, "result": result});
        if let Err(err) = a.append(AuditKind::Change, "owner", record) {
            tracing::warn!("the audit log did not take a mirror record: {err:#}");
        }
    }
}

impl Tickets {
    /// Change only the ticket's `jira` record (and its history): under the store's lock, announced. `updatedAt` stays: the ticket's own
    /// content did not change.
    fn set_jira(&self, key: &str, f: impl FnOnce(&mut Ticket)) -> Result<Ticket, TicketError> {
        let _guard = self.lock.lock().unwrap();
        let mut file = self.locate(key)?;
        let t = file.tickets.iter_mut().find(|t| t.key == key).expect("located");
        f(t);
        crate::tickets::ops::cap_history(t);
        let out = t.clone();
        self.save(&file)?;
        self.announce(key, out.project.as_deref(), false);
        Ok(out)
    }

    /// `GET /api/tickets/:key/jira`: the setting, the target, what would be sent and the stored record. No request to Jira.
    pub(super) async fn jira_view(&self, key: &str, env: &Env) -> Result<Value, MirrorError> {
        let t = self.get(key)?;
        let (chosen, _, _) = env.hub.choice(&env.jira).await;
        let why = match chosen {
            None => Some("no Jira backend is connected: Settings -> Time tracker -> Jira"),
            Some("rest") => None,
            Some(_) => Some("this backend cannot: create or edit an issue (use REST)"),
        };
        let mut v = json!({"enabled": env.mirror.enabled, "project": env.mirror.project, "issueType": env.mirror.issue_type, "site": env.hub.site(&env.jira).await,
                           "backend": chosen, "canWrite": chosen == Some("rest"), "preview": preview(&t, &env.mirror, &env.redact), "jira": t.jira});
        if let Some(w) = why {
            v["why"] = json!(w);
        }
        Ok(v)
    }

    /// `GET /api/tickets/:key/jira/remote`: the issue now, as untrusted text. Changes nothing: no field, no note, no history, no event.
    pub(super) async fn jira_remote(&self, key: &str, env: &Env) -> Result<Value, MirrorError> {
        if !env.mirror.enabled {
            return Err(MirrorError::Off);
        }
        let t = self.get(key)?;
        let r = t.jira.as_ref().filter(|r| r.mirrored_key().is_some()).ok_or(MirrorError::NotMirrored)?;
        if env.hub.site(&env.jira).await != r.site {
            return Err(MirrorError::SiteChanged);
        }
        let issue = env.hub.mirror(&env.jira, &super::Pass::new()).await?.read(r.mirrored_key().unwrap_or("")).await?;
        let ours = ours(&issue, r, &env.mirror.project);
        Ok(json!({"key": issue.key, "summary": issue.summary, "status": issue.status, "description": issue.description, "digest": remote_digest(&issue.summary, &issue.description), "ours": ours}))
    }

    /// The checks both writes share (tickets.md section 16.3 steps 2 to 4): the ticket, the backend that can write, the site.
    async fn jira_ready(&self, key: &str, site: &str, env: &Env) -> Result<(crate::tracker::jira::mirror::Mirror, String), MirrorError> {
        if !env.mirror.enabled {
            return Err(MirrorError::Off);
        }
        self.get(key)?;
        let m = env.hub.mirror(&env.jira, &super::Pass::new()).await?;
        if !m.writes() {
            return Err(MirrorError::Unsupported);
        }
        let now = env.hub.site(&env.jira).await;
        if site != now {
            return Err(MirrorError::SiteChanged);
        }
        Ok((m, now))
    }

    /// `POST /api/tickets/:key/jira/create`: one issue per ticket, ever (section 16.4).
    pub(super) async fn jira_create(&self, key: &str, req: &CreateReq, env: &Env) -> Result<Ticket, MirrorError> {
        let (m, site) = self.jira_ready(key, &req.site, env).await?;
        let _held = self.jira_busy.hold(key)?;
        let t = self.get(key)?;
        if let Some(k) = t.jira.as_ref().and_then(Record::mirrored_key) {
            return Err(MirrorError::Already(k.to_string()));
        }
        let p = preview(&t, &env.mirror, &env.redact);
        if p.digest != req.digest {
            return Err(MirrorError::Changed);
        }
        let label = t.jira.as_ref().map(|r| r.label.clone()).unwrap_or_else(|| new_label(key));
        let project = env.mirror.project.clone();
        // The marker goes to disk before the first request: a retry, a restart or another window looks its label up first.
        let marker = Record { state: RecordState::Creating, label: label.clone(), site: site.clone(), project: project.clone(), key: None, url: String::new(), at: Utc::now(), sent_digest: String::new() };
        self.set_jira(key, |t| {
            if t.jira.is_none() {
                t.jira = Some(marker);
            }
        })?;
        let issue = NewIssue { project: project.clone(), issue_type: env.mirror.issue_type.clone(), summary: p.summary.clone(), description: p.description.clone(), label: label.clone() };
        let made = match m.create_once(&issue).await {
            Ok(made) => made,
            Err(e) => {
                audit(env, "jira_create", key, None, &site, e.state());
                return Err(e.into());
            }
        };
        let issue_key = made.key().to_string();
        let url = env.hub.issue_url(&env.jira, &issue_key).await;
        let record = Record { state: RecordState::Mirrored, label, site: site.clone(), project, key: Some(issue_key.clone()), url, at: Utc::now(), sent_digest: p.digest };
        let out = self.set_jira(key, |t| {
            t.jira = Some(record);
            t.history.push(Entry { at: Utc::now(), by: By::Owner, what: format!("jira: mirrored as {issue_key}") });
        });
        audit(env, "jira_create", key, Some(&issue_key), &site, if out.is_ok() { "mirrored" } else { "made, but the ticket could not be written" });
        Ok(out?)
    }

    /// `POST /api/tickets/:key/jira/update`: the summary and the description again, when both sides are what the owner saw (section 16.5).
    pub(super) async fn jira_update(&self, key: &str, req: &UpdateReq, env: &Env) -> Result<Ticket, MirrorError> {
        let (m, site) = self.jira_ready(key, &req.site, env).await?;
        let _held = self.jira_busy.hold(key)?;
        let t = self.get(key)?;
        let r = t.jira.clone().filter(|r| r.mirrored_key().is_some()).ok_or(MirrorError::NotMirrored)?;
        if r.site != site {
            return Err(MirrorError::SiteChanged);
        }
        let p = preview(&t, &env.mirror, &env.redact);
        if p.digest != req.digest {
            return Err(MirrorError::Changed);
        }
        let issue_key = r.mirrored_key().unwrap_or("").to_string();
        let now = m.read(&issue_key).await?;
        if !ours(&now, &r, &env.mirror.project) {
            audit(env, "jira_update", key, Some(&issue_key), &site, "refused: not the ticket's issue");
            return Err(MirrorError::NotOurs(issue_key));
        }
        if remote_digest(&now.summary, &now.description) != req.remote_digest {
            return Err(MirrorError::RemoteChanged);
        }
        if let Err(e) = m.push_issue_text(&issue_key, &p.summary, &p.description).await {
            audit(env, "jira_update", key, Some(&issue_key), &site, e.state());
            return Err(e.into());
        }
        let out = self.set_jira(key, |t| {
            if let Some(rec) = t.jira.as_mut() {
                rec.sent_digest = p.digest;
                rec.at = Utc::now();
            }
            t.history.push(Entry { at: Utc::now(), by: By::Owner, what: format!("jira: updated {issue_key}") });
        });
        audit(env, "jira_update", key, Some(&issue_key), &site, if out.is_ok() { "updated" } else { "updated, but the ticket could not be written" });
        Ok(out?)
    }
}
