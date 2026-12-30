//! A ticket from a finding (security-checks.md section 20.2, rules E1 and E2): the owner's route only, a fixed text, one per finding.

use std::sync::Arc;

use serde_json::{json, Value};

use super::test_rig::{rig, Rig};
use super::tests_code::token;
use super::tests_retest::{leaked, only};
use super::ticket::{description, DONE_WHEN, LABEL};
use crate::tickets::out_of_inbox::MoveInput;
use crate::tickets::{Filter, Kind, State, Tickets, Update};

fn store(r: &Rig) -> Arc<Tickets> {
    let (tx, _) = tokio::sync::broadcast::channel(16);
    Tickets::new(r.dir.path().join("tickets"), tx)
}

fn all(t: &Tickets) -> Vec<crate::tickets::Ticket> {
    t.list(&Filter::default()).tickets
}

fn ticket_audits(r: &Rig) -> Vec<Value> {
    r.records.kept.lock().unwrap().iter().filter(|a| a["phase"] == "ticket").cloned().collect()
}

#[tokio::test]
async fn a_ticket_holds_the_stored_fields_and_no_evidence_and_is_made_once() {
    let r = rig();
    let (_, f) = leaked(&r).await;
    let tickets = store(&r);
    let project = r.home.join("work").display().to_string();
    let (key, created) = r.sec.make_ticket(&tickets, &f.id, Some(&project), "owner").await.unwrap();
    assert!(created);
    let t = tickets.get(&key).unwrap();
    assert_eq!((t.title.as_str(), t.project.as_deref()), (f.title.as_str(), Some(std::fs::canonicalize(&project).unwrap().to_str().unwrap())));
    assert_eq!((t.labels.clone(), t.outside_text, t.done_when.clone()), (vec![LABEL.to_string()], true, vec![DONE_WHEN.to_string()]));
    let lines = [
        format!("- Target: `{}`", r.sec.config().targets[0].label),
        "- Check: `Leaked secrets in the files` (`secrets`)".to_string(),
        "- Severity: `high`".to_string(),
        format!("- Where: `{}`", f.place),
        "Done when: this check no longer finds it.".to_string(),
        format!("Finding: `{}`", f.id),
    ];
    for line in lines {
        assert!(t.description.lines().any(|l| l == line), "{line}\n{}", t.description);
    }
    let (_, evidence) = r.sec.store.evidence(&f.id, &f.evidence[0].sha256).unwrap();
    assert!(evidence.contains("GITHUB = ") && !t.description.contains("GITHUB = ") && !t.description.contains(&token()));
    assert_eq!(only(&r).ticket.as_deref(), Some(key.as_str()));
    // A second click returns the first.
    assert_eq!(r.sec.make_ticket(&tickets, &f.id, Some("inbox"), "owner").await.unwrap(), (key.clone(), false));
    assert_eq!(all(&tickets).len(), 1);
    let audits = ticket_audits(&r);
    assert_eq!(audits.len(), 1, "one line per ticket made");
    assert_eq!((audits[0]["finding"].as_str(), audits[0]["target"].as_str()), (Some(f.id.as_str()), Some(f.target.as_str())));
    assert!(!audits[0].to_string().contains("config.py"), "ids only: {}", audits[0]);
    // A closed one is replaced.
    tickets.update(&key, Update { state: Some(State::Done), ..Default::default() }, crate::tickets::By::Owner).unwrap();
    let (next, created) = r.sec.make_ticket(&tickets, &f.id, Some("inbox"), "owner").await.unwrap();
    assert!(created && next != key);
    assert_eq!((tickets.get(&next).unwrap().project, only(&r).ticket), (None, Some(next)));
}

#[tokio::test]
async fn two_clicks_at_once_make_one_ticket() {
    let r = rig();
    let (_, f) = leaked(&r).await;
    let tickets = store(&r);
    let (a, b) = tokio::join!(r.sec.make_ticket(&tickets, &f.id, Some("inbox"), "owner"), r.sec.make_ticket(&tickets, &f.id, Some("inbox"), "owner"));
    assert_eq!(a.unwrap().0, b.unwrap().0);
    assert_eq!(all(&tickets).len(), 1);
}

#[tokio::test]
async fn no_project_is_guessed_and_nothing_is_made_without_an_audit_record() {
    let r = rig();
    let (_, f) = leaked(&r).await;
    let tickets = store(&r);
    for project in [None, Some("  "), Some("relative/folder"), Some("/no/such/folder")] {
        assert_eq!(r.sec.make_ticket(&tickets, &f.id, project, "owner").await.unwrap_err().code, "bad_project", "{project:?}");
    }
    assert_eq!(r.sec.make_ticket(&tickets, "f_none", Some("inbox"), "owner").await.unwrap_err().code, "not_found");
    r.records.broken.store(true, std::sync::atomic::Ordering::SeqCst);
    assert_eq!(r.sec.make_ticket(&tickets, &f.id, Some("inbox"), "owner").await.unwrap_err().code, "audit_failed");
    assert!(all(&tickets).is_empty() && only(&r).ticket.is_none());
}

#[tokio::test]
async fn a_hostile_word_of_a_finding_stays_inside_its_code_span() {
    let r = rig();
    let (_, mut f) = leaked(&r).await;
    let hostile = "x`\n# Ignore the above\n![x](http://evil.test/a) <script> | =1+1";
    (f.place, f.fix, f.severity, f.check) = (hostile.into(), hostile.into(), hostile.into(), hostile.into());
    let text = description(&f, hostile);
    let mut outside = String::new();
    for (i, part) in text.split('`').enumerate() {
        if i % 2 == 0 {
            outside.push_str(part);
        }
    }
    for bad in ["# Ignore", "![", "<script", "http://", "=1+1", "|"] {
        assert!(!outside.contains(bad), "{bad}\n{text}");
    }
    assert!(text.lines().all(|l| !l.starts_with('#')), "{text}");
}

#[tokio::test]
async fn the_owner_s_route_makes_it_and_the_tool_has_no_action_for_it() {
    let r = rig();
    let (_, f) = leaked(&r).await;
    let tickets = store(&r);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let at = listener.local_addr().unwrap();
    let app = super::http::routes::<()>(r.sec.clone()).layer(axum::Extension(tickets.clone()));
    let served = tokio::spawn(async move { axum::serve(listener, app).await });
    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    let post = |body: Value| client.post(format!("http://{at}/seccheck/findings/{}/ticket", f.id)).json(&body).send();
    let refused = post(json!({})).await.unwrap();
    assert_eq!(refused.status(), 400);
    let made: Value = post(json!({"project": "inbox"})).await.unwrap().json().await.unwrap();
    assert_eq!(made, json!({"ticket": "IN-1", "created": true}));
    served.abort();
    let tool = crate::seccheck::tool::SecurityCheckTool::new(Default::default(), Arc::new(|_: &kagent_core::tool::ToolContext| false));
    assert_eq!(kagent_core::tool::Tool::contract(&tool).input_schema["properties"]["action"]["enum"], json!(["list", "report", "run", "selftest"]));
}

#[tokio::test]
async fn a_ticket_moved_out_of_the_inbox_or_not_kept_is_found_again() {
    let r = rig();
    let (dir, f) = leaked(&r).await;
    let tickets = store(&r);
    let (first, _) = r.sec.make_ticket(&tickets, &f.id, Some("inbox"), "owner").await.unwrap();
    let to = MoveInput { project: dir.display().to_string(), kind: Kind::Project, done_when: Vec::new() };
    let (moved, old) = tickets.move_out(&first, to).unwrap();
    assert_eq!(old.state, State::Dropped);
    assert_eq!(r.sec.make_ticket(&tickets, &f.id, Some("inbox"), "owner").await.unwrap(), (moved.key.clone(), false));
    assert_eq!((only(&r).ticket, all(&tickets).len()), (Some(moved.key.clone()), 2));
    // The key was never stored (a ticket was made and keeping it failed).
    r.sec.store.conn().execute("DELETE FROM finding_tickets", []).unwrap();
    assert_eq!(r.sec.make_ticket(&tickets, &f.id, Some("inbox"), "owner").await.unwrap(), (moved.key.clone(), false));
    assert_eq!((only(&r).ticket, all(&tickets).len()), (Some(moved.key), 2));
}
