//! The owner decides (factory.md section 9.5): Accept makes exactly one `self` ticket in the backlog with label `from-review` and starts
//! nothing; Drop and "Same as KA-n"; a decided finding cannot be decided again; the model's tool cannot decide one, but starts a review.

use std::time::Duration;

use kagent_core::tool::{Tool, ToolContext};
use serde_json::json;

use super::findings::State;
use super::fixture;
use super::tests::review_rig;
use super::ReviewError;
use crate::tickets::tool::{TicketsCell, TicketsTool};
use crate::tickets::{By, Create, Filter, Kind, LinkKind};

async fn reviewed() -> super::tests::R {
    let x = review_rig().await;
    fixture::cf7e90a7(x.store(), &x.audit()).await;
    x.answers(json!({"findings": []}));
    x.review.review_sessions(vec![fixture::CF.into()], 10, false).await.unwrap();
    x
}

#[tokio::test]
async fn accept_makes_exactly_one_backlog_ticket_and_starts_nothing() {
    let x = reviewed().await;
    let runs_before = x.r.starts().len();
    let all = x.review.files.findings();
    let f = all.iter().find(|f| f.kind == super::detect::Kind::DoubleApproval).unwrap();
    let a = x.review.accept(&f.id).unwrap();
    let t = &a.ticket;
    assert_eq!((t.kind, t.state, t.ready), (Some(Kind::SelfWork), crate::tickets::State::Backlog, true));
    assert!(t.labels.iter().any(|l| l == "from-review") && t.labels.iter().any(|l| l == "self"), "{:?}", t.labels);
    assert_eq!(t.project.as_deref(), Some(x.r.project.to_string_lossy().as_ref()), "the project KAgent of the registry");
    assert_eq!(t.done_when, f.ticket.done_when);
    assert!(t.description.contains("#10: \""), "the evidence is in the description: {}", t.description);
    assert!(t.links.iter().any(|l| l.kind == LinkKind::Conversation && l.value == fixture::CF));
    assert_eq!(t.history[0].by, By::Owner);
    assert_eq!((a.finding.state, a.finding.ticket_key.as_deref()), (State::Accepted, Some(t.key.as_str())));
    // Exactly one ticket, and nothing started: no run of the fake, no state of the desk.
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(x.r.tickets.list(&Filter::default()).tickets.len(), 1);
    assert_eq!(x.r.starts().len(), runs_before, "no plan run");
    assert!(!x.r.dir.path().join(format!("data/desk/{}.json", t.key)).exists(), "the desk never saw it");
    // A second Accept of the same finding is refused, and so is a Drop of it.
    assert!(matches!(x.review.accept(&f.id), Err(ReviewError::Conflict(_))));
    assert!(matches!(x.review.drop_finding(&f.id), Err(ReviewError::Conflict(_))));
    assert_eq!(x.r.tickets.list(&Filter::default()).tickets.len(), 1);
    assert!(matches!(x.review.accept("f-nothing"), Err(ReviewError::NotFound(_))));
}

#[tokio::test]
async fn without_the_project_kagent_accept_is_refused_by_the_store_and_the_finding_stays_proposed() {
    let x = review_rig().await;
    fixture::cf7e90a7(x.store(), &x.audit()).await;
    x.answers(json!({"findings": []}));
    x.review.review_sessions(vec![fixture::CF.into()], 10, false).await.unwrap();
    // Another tickets hub with no registry: the self ticket has no project and is not ready.
    let bare = crate::tickets::Tickets::new(x.r.dir.path().join("data/bare-tickets"), x.r.events.clone());
    let other = super::Review::new(x.r.agent.clone(), bare.clone(), x.r.settings.clone(), x.r.dir.path().join("data/review"), x.audit(), std::sync::Arc::new(|t: &str| t.to_string()));
    let f = other.files.findings()[0].clone();
    assert!(matches!(other.accept(&f.id), Err(ReviewError::NotReady(_))));
    assert_eq!(other.files.findings()[0].state, State::Proposed);
    assert!(bare.list(&Filter::default()).tickets.is_empty());
}

#[tokio::test]
async fn drop_stays_dropped_and_same_as_joins_a_ticket_with_a_note() {
    let x = reviewed().await;
    let all = x.review.files.findings();
    let dropped = x.review.drop_finding(&all[0].id).unwrap();
    assert_eq!(dropped.state, State::Dropped);
    let t = x.r.tickets.create(Create { project: Some(x.r.project.to_string_lossy().to_string()), title: "Coder starts".into(), kind: Some(Kind::Note), state: Some(crate::tickets::State::Backlog), ..Default::default() }, By::Owner).unwrap();
    let joined = x.review.join(&all[1].id, &t.key).unwrap();
    assert_eq!((joined.state, joined.ticket_key.as_deref()), (State::Joined, Some(t.key.as_str())));
    let t = x.r.tickets.get(&t.key).unwrap();
    assert!(t.notes.iter().any(|n| n.by == By::Owner && n.text.starts_with("The session review found this again in \"Voice 2026-12-06\"")), "{:?}", t.notes);
    assert!(t.links.iter().any(|l| l.value == fixture::CF));
    assert!(matches!(x.review.join(&all[2].id, "KA-999"), Err(ReviewError::NotFound(_))));
    assert_eq!(x.review.files.findings()[2].state, State::Proposed);
    assert_eq!(x.r.tickets.list(&Filter::default()).tickets.len(), 1, "no ticket was made");
}

#[tokio::test]
async fn the_models_tool_cannot_decide_a_finding_but_starts_a_review_of_today() {
    let x = reviewed().await;
    let cell: TicketsCell = Default::default();
    let _ = cell.set(x.r.tickets.clone());
    let tool = TicketsTool::new(cell);
    let ctx = || ToolContext::standalone(Duration::from_secs(5), 10_000);
    let id = x.review.files.findings()[0].id.clone();
    for action in ["accept", "drop", "join"] {
        let out = tool.call(json!({"action": action, "key": id}), ctx()).await.unwrap();
        assert!(out.is_error && out.content.contains("unknown action") && out.content.contains("only the owner decides a finding"), "{action}: {}", out.content);
    }
    assert!(x.review.files.findings().iter().all(|f| f.state == State::Proposed));
    assert!(x.r.tickets.list(&Filter::default()).tickets.is_empty());
    // The owner's word: `review` asks (a card) and starts the review of today's sessions without `force`.
    assert!(tool.assess(&json!({"action": "review"})).always_ask);
    fixture::clean(x.store(), "clean-today").await;
    let out = tool.call(json!({"action": "review"}), ctx()).await.unwrap();
    assert!(!out.is_error && out.content.starts_with("The session review of 1 sessions started"), "{}", out.content);
    x.done().await;
    let last = x.review.files.last().unwrap();
    assert_eq!((last.sessions.len(), last.sessions[0].outcome), (1, super::store::Outcome::Clean), "{last:?}");
}
