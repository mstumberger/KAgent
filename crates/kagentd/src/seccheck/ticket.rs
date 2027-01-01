//! A ticket from a finding (security-checks.md section 20.2, rules E1 and E2; security work): only by the owner's click, from a fixed
//! template and the finding's stored fields. No evidence text goes into it, one open ticket is kept per finding, and the finding keeps the
//! ticket's key and nothing else of it.

use std::sync::Arc;

use rusqlite::{params, OptionalExtension};
use serde_json::json;

use super::checks;
use super::findings::Finding;
use super::md::code;
use super::{internal, Refusal, SecCheck};
use crate::net::guard::clean;
use crate::tickets::{By, Create, Filter, State, Ticket, Tickets, MAX_TITLE};

/// The label that says where the ticket came from.
pub const LABEL: &str = "seccheck";
pub const DONE_WHEN: &str = "this check no longer finds it";

fn id_line(finding: &str) -> String {
    format!("Finding: `{finding}`")
}

fn open(t: &Ticket) -> bool {
    !matches!(t.state, State::Done | State::Dropped)
}

/// The fixed template. `label` is the target's.
pub fn description(finding: &Finding, label: &str) -> String {
    let title = checks::check(&finding.check).map_or(finding.check.as_str(), |c| c.title);
    [
        "Security check finding (source: seccheck).".to_string(),
        String::new(),
        format!("- Target: {}", code(label)),
        format!("- Check: {} ({})", code(title), code(&finding.check)),
        format!("- Severity: {}", code(&finding.severity)),
        format!("- Where: {}", code(&finding.place)),
        format!("- Fix: {}", code(&finding.fix)),
        String::new(),
        "Done when: this check no longer finds it.".to_string(),
        String::new(),
        id_line(&finding.id),
    ]
    .join("\n")
}

impl SecCheck {
    /// The open ticket of a finding: the one it keeps, or one of ours with its id line. A move out of the Inbox closes the kept one and
    /// copies it under a new key, and a key can fail to be kept.
    fn open_ticket(&self, tickets: &Tickets, finding: &str) -> Result<Option<String>, Refusal> {
        let kept: Option<String> = self.store.conn().query_row("SELECT ticket FROM finding_tickets WHERE finding=?1", [finding], |r| r.get(0)).optional().map_err(internal)?;
        if let Some(t) = kept.and_then(|k| tickets.get(&k).ok()).filter(open) {
            return Ok(Some(t.key));
        }
        let line = id_line(finding);
        let moved = tickets.list(&Filter::default()).tickets.into_iter().find(|t| open(t) && t.labels.iter().any(|l| l == LABEL) && t.description.lines().any(|l| l == line));
        Ok(moved.map(|t| t.key))
    }

    fn keep_ticket(&self, finding: &str, key: &str) -> Result<(), Refusal> {
        self.store.conn().execute("INSERT OR REPLACE INTO finding_tickets(finding,ticket) VALUES(?1,?2)", params![finding, key]).map_err(internal)?;
        Ok(())
    }

    /// The owner's Make a ticket. `project` is the folder he picked or `inbox`; none is guessed. Returns the key and whether it is new.
    pub async fn make_ticket(&self, tickets: &Arc<Tickets>, finding: &str, project: Option<&str>, who: &str) -> Result<(String, bool), Refusal> {
        let bad = |why: String| Refusal::new("bad_project", why);
        let project = match project.map(str::trim).filter(|p| !p.is_empty()) {
            None => return Err(bad("choose the project the ticket goes to".into())),
            Some("inbox") => None,
            Some(folder) => Some(crate::project_api::check(folder).await.map_err(|e| bad(e.2))?.to_string_lossy().to_string()),
        };
        // Two clicks at once make one ticket.
        let _one = self.ticketing.lock().await;
        let finding = self.store.finding(finding, self.now())?;
        if let Some(key) = self.open_ticket(tickets, &finding.id)? {
            self.keep_ticket(&finding.id, &key)?;
            return Ok((key, false));
        }
        let label = self.config().target(&finding.target).map_or_else(|| finding.target.clone(), |t| t.label.clone());
        self.audit(json!({"phase": "ticket", "finding": finding.id, "target": finding.target, "at": self.now(), "who": who}))?;
        let input = Create {
            project,
            title: clean::line(&finding.title, MAX_TITLE),
            description: description(&finding, &label),
            labels: vec![LABEL.into()],
            done_when: vec![DONE_WHEN.into()],
            // The text is from a checked thing: a brief fences it and no move starts it (tickets.md section 13).
            outside_text: true,
            ..Default::default()
        };
        let ticket = tickets.create(input, By::Owner).map_err(|e| Refusal::new("ticket_refused", e.message().to_string()))?;
        self.keep_ticket(&finding.id, &ticket.key)?;
        Ok((ticket.key, true))
    }
}
