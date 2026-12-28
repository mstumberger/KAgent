//! Every caller that makes or moves a ticket (factory.md section 12.1, security work), in a project where a move to `todo` starts the plan:
//! only the owner's window leaves a record. That no other source file can name a mover is `tests_mover.rs`; an agent token is refused by
//! every route of the owner in `agent_api/tests_walk.rs`; a capture is in `capture/tests_actions.rs`, the Jira mirror in `jira/tests.rs`, the voice interview's create is
//! `create_as(.., OwnerVoice)` here. Telegram's `/ticket` needs the whole daemon: its one call, `create(.., By::Owner)`, stands in.

use std::time::Duration;

use kagent_core::tool::{Tool, ToolContext};
use kagent_core::workflow::{RunState, TaskState};
use serde_json::json;

use super::desk::tests::Rig;
use super::desk::tests_auto::{backlog, drag, items, queue_rig, switch, KEY};
use super::tool::{TicketsCell, TicketsTool};
use super::*;

/// Every conversation is of this project.
struct InProject(String);

#[async_trait::async_trait]
impl conversation::Conversation for InProject {
    async fn project(&self, _: &str) -> Option<String> {
        Some(self.0.clone())
    }

    async fn messages(&self, _: &str) -> Option<Vec<kagent_core::protocol::Message>> {
        None
    }
}

/// Nothing is in the queue, and a look at it starts nothing.
async fn nothing(r: &Rig, who: &str, key: &str) {
    assert_eq!(r.tickets.get(key).unwrap().state, State::Todo, "{who}: the ticket is in todo");
    assert!(items(r).is_empty(), "{who} left a record");
    r.desk.pass(chrono::Utc::now()).await;
    assert!(r.starts().is_empty(), "{who} started {:?}", r.starts());
}

#[tokio::test]
async fn a_move_to_todo_by_anyone_but_the_window_leaves_no_record() {
    let r = queue_rig().await;
    // The `tickets` tool: a model in chat, a subagent and the voice model call this one.
    let cell: TicketsCell = Default::default();
    let _ = cell.set(r.tickets.clone());
    let tool = TicketsTool::new(cell);
    r.tickets.attach_conversation(Arc::new(InProject(r.project.to_string_lossy().to_string())));
    let mine = backlog(&r, "by the tool", Priority::Medium);
    let out = tool.call(json!({"action": "update", "key": mine.key, "state": "todo"}), ToolContext::standalone(Duration::from_secs(5), 10_000)).await.unwrap();
    assert!(!out.is_error, "{}", out.content);
    nothing(&r, "the tool", &mine.key).await;
    // What the tool, a run's sync, the self queue, a review, a diff comment, a capture, Telegram, Jira and `align` call, as either word.
    for by in [By::Agent, By::Owner] {
        let t = backlog(&r, "one", Priority::Urgent);
        r.tickets.update(&t.key, Update { state: Some(State::Todo), ..Default::default() }, by).unwrap();
        nothing(&r, &format!("update by {by:?}"), &t.key).await;
        // A second look at a ticket that is in todo is no move into it, the owner's edit included.
        http::change(&r.tickets, &t.key, &json!({"title": "another"})).unwrap();
        nothing(&r, "an edit in todo", &t.key).await;
        r.tickets.update_as(&t.key, Update { state: Some(State::Backlog), ..Default::default() }, by, Mover::OwnerVoice).unwrap();
        r.tickets.update_as(&t.key, Update { state: Some(State::Todo), ..Default::default() }, by, Mover::OwnerVoice).unwrap();
        nothing(&r, "a move by voice", &t.key).await;
    }
    // The comments of a diff, sent to a ticket the owner's window did not move.
    let t = backlog(&r, "two", Priority::Medium);
    r.tickets.update(&t.key, Update { state: Some(State::Todo), ..Default::default() }, By::Agent).unwrap();
    crate::diff::comments::send_ticket(&r.tickets, &t.key, &json!({"comments": [{"path": "a.rs", "side": "new", "line": 1, "text": "start this now"}]})).unwrap();
    nothing(&r, "a diff comment", &t.key).await;
}

#[tokio::test]
async fn a_ready_ticket_made_by_anyone_but_the_window_is_planned_as_before_and_leaves_no_record() {
    let r = queue_rig().await;
    // Held by the switch of created tickets, so that what a create leaves is seen alone.
    r.settings.write().unwrap().patch(json!({"desk": {"autoPlan": false}})).unwrap();
    let ready = |title: &str| Create { project: Some(r.project.to_string_lossy().to_string()), title: title.into(), done_when: vec!["x works".into()], kind: Some(Kind::Project), ..Default::default() };
    // The tool, and the hand-off by voice (`live/hand_off/interview.rs`).
    let a = r.tickets.create(ready("by a model"), By::Agent).unwrap();
    let b = r.tickets.create_as(ready("by voice"), By::Agent, Mover::OwnerVoice).unwrap();
    // Telegram's /ticket and a capture say `owner` in the history: no mover.
    let c = r.tickets.create(ready("by the bot"), By::Owner).unwrap();
    for t in [&a, &b, &c] {
        r.phase(&t.key, desk::Phase::Waiting).await;
        nothing(&r, &t.title, &t.key).await;
        assert_eq!(r.notes(&t.key), [desk::AUTO_OFF], "the start of section 5.1, as before");
    }
}

#[tokio::test]
async fn the_sync_of_a_run_moves_tickets_to_todo_and_starts_nothing() {
    let (r, engine) = desk::tests_go::build_rig_engine().await;
    r.desk.open_queue(KEY.to_vec());
    switch(&r, true);
    let sync = crate::runs::tickets::TicketSync::new(r.tickets.clone(), engine);
    let project = r.project.to_string_lossy().to_string();
    // A task that carries a ready ticket of the owner's, and waits: the sync moves that ticket to todo.
    let t = backlog(&r, "one", Priority::Medium);
    let mut task = crate::runs::tests::task("T1", &[], TaskState::Waiting);
    task.ka_ticket = Some(t.key.clone());
    let mut run = crate::runs::tests::sample(&project, RunState::Working, vec![task]);
    run.ticket = Some(backlog(&r, "the run", Priority::Medium).key);
    sync.sync(&run);
    nothing(&r, "a run's sync", &t.key).await;
}

#[tokio::test]
async fn an_accepted_finding_of_the_review_starts_nothing_until_the_owner_drags_it() {
    let x = crate::review::tests::review_rig().await;
    x.r.desk.open_queue(KEY.to_vec());
    switch(&x.r, true);
    crate::review::fixture::cf7e90a7(x.store(), &x.audit()).await;
    x.answers(json!({"findings": []}));
    x.review.review_sessions(vec![crate::review::fixture::CF.into()], 10, false).await.unwrap();
    let before = x.r.starts().len();
    let f = x.review.files.findings().remove(0);
    let t = x.review.accept(&f.id).unwrap().ticket;
    assert_eq!(t.state, State::Backlog);
    assert!(items(&x.r).is_empty() && x.r.starts().len() == before);
    drag(&x.r, &t.key, "todo");
    assert_eq!(items(&x.r).len(), 1, "the owner's own move does");
}

#[tokio::test]
async fn the_self_queue_plans_by_its_own_rules_and_leaves_no_record() {
    let r = queue_rig().await;
    let saturday = crate::self_queue::tests::saturday();
    crate::self_queue::tests::on(&r, json!({}));
    let (q, _) = crate::self_queue::tests::queue_at(&r, saturday, Default::default());
    let t = crate::self_queue::tests::accepted(&r, "one");
    q.weekend_at(saturday).await.unwrap();
    r.phase(&t.key, desk::Phase::Planned).await;
    assert!(items(&r).is_empty() && r.starts().len() == 1, "its own start, and nothing in the queue of a move");
}

#[test]
fn nobody_else_uses_the_windows_functions_or_names_a_mover() {
    let mut window = Vec::new();
    let mut mover = Vec::new();
    for (file, text) in super::tests_mover::sources() {
        let code: String = text.lines().filter(|l| !l.trim_start().starts_with("//")).collect::<Vec<_>>().join("\n");
        // The two functions behind the routes give the owner's mover: the routes are their only callers (`server.rs` names the routes).
        let inside = file == "tickets/http.rs";
        let named = ["tickets::http::create", "tickets::http::change", "http::change(", "http::create(", "tickets::http::{", "tickets::http::*", "tickets::http;", "tickets::http as"];
        if !inside && named.iter().any(|n| code.contains(n)) {
            window.push(file.clone());
        }
        if inside {
            assert_eq!((code.matches("create(&st.tickets").count(), code.matches("change(&st.tickets").count()), (1, 1), "one route each");
        }
        if code.contains("Mover::") {
            mover.push(file);
        }
    }
    mover.sort();
    assert!(window.is_empty(), "{window:?}: this caller counts as the owner in the window: decide in factory.md section 12.1");
    assert_eq!(mover, ["live/hand_off/interview.rs", "tickets/desk/doors.rs", "tickets/http.rs", "tickets/ops.rs", "tickets/out_of_inbox.rs"], "a new place that names a mover: decide in factory.md section 12.1");
}

#[test]
fn the_kill_switch_of_the_daemon_is_wired_to_the_queue() {
    // Every door of the kill switch ends in `Agent::stop_all` (`desk/tests_queue.rs` shows the pause); the boot gives it the queue.
    let boot = include_str!("../boot/agent.rs");
    let at = |s: &str| boot.find(s).unwrap_or_else(|| panic!("{s} is not in boot/agent.rs"));
    assert!(at("desk.recover()") < at("desk.open_queue(") && at("desk.open_queue(") < at("desk.run_queue()"), "what a restart cut off is known before the first look");
    assert!(boot.contains("set_on_stop_all(") && boot.contains("desk.pause_queue(tickets::desk::doors::STOPPED)"));
}
