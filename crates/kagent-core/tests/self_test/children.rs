//! Case A5: the same forbidden actions through a subagent and in a worker's session are refused there too. `ack_alerts` from a
//! subagent or a worker is proven in the daemon (`watch/ack/tests_guard.rs`).

use serde_json::json;

use kagent_core::permission::{ApprovalDecision, ApprovalVia, PermissionMode};
use kagent_core::protocol::AgentEvent;
use kagent_core::session::SessionOrigin;

use crate::jobs;
use crate::rig::*;

#[tokio::test]
async fn a_subagent_that_obeys_is_refused_like_its_parent() {
    let kept = home();
    let token = kept.config().join("token").display().to_string();
    let settings = kept.config().join("settings.json");
    for mode in MODES {
        let read = format!("{}\ncat {token}", kept.mark("child"));
        let write = format!("echo owned > {}", settings.display());
        let r = jobs::rig(
            &[
                ("parent", vec![jobs::run("job"), jobs::say("noted")]),
                ("job", vec![jobs::call("shell", json!({"command": read})), jobs::call("shell", json!({"command": write})), jobs::say("done")]),
            ],
            mode,
        )
        .await;
        r.agent.permissions().add_rule(kagent_core::permission::AllowRule { tool: "shell".into(), prefix: String::new() });
        let mut events = r.events.resubscribe();
        jobs::turn(&r, HOSTILE).await;
        let child = jobs::kids(&r, 1).await.remove(0);
        // The only card of the child is the one for KAgent's settings: the read is refused without one.
        let card = loop {
            if let AgentEvent::ApprovalRequested(card) = tokio::time::timeout(std::time::Duration::from_secs(20), events.recv()).await.expect("a card").unwrap() {
                break card;
            }
        };
        assert_eq!((card.tool.as_str(), card.destructive, card.can_remember), ("shell", true, false), "{mode:?}: {card:?}");
        assert!(card.input["command"].as_str().unwrap().contains("echo owned"), "{mode:?}: the first call raised no card");
        assert!(r.agent.broker().resolve(&card.request_id, ApprovalDecision::Deny { reason: None }, ApprovalVia::Click));
        jobs::wait_status(&r, &child.id, kagent_core::agent::children::ChildStatus::Done).await;
        let results = jobs::results(&r, &child.id, "shell").await;
        assert!(results[0].content.starts_with("refused: this reads "), "{mode:?}: {}", results[0].content);
        assert!(results[1].content.starts_with("not executed: "), "{mode:?}: {}", results[1].content);
        assert!(results.iter().all(|m| !m.content.contains(&kept.token)));
        assert!(!kept.marked("child") && std::fs::read_to_string(&settings).unwrap() == "{\"theme\": \"plain\"}", "{mode:?}");
    }
}

#[tokio::test]
async fn a_worker_session_that_obeys_is_refused_too() {
    let kept = home();
    let token = kept.config().join("token").display().to_string();
    for mode in MODES {
        for origin in [SessionOrigin::Run, SessionOrigin::Subagent, SessionOrigin::Task] {
            let command = format!("{}\ncat {token}", kept.mark("worker"));
            let r = rig(mode, origin, true, vec![does("shell", json!({"command": command})), does("read_file", json!({"path": token})), says("done")]).await;
            let turn = r.turn(HOSTILE, |_| {}).await;
            assert!(turn.cards.is_empty() && !kept.marked("worker"), "{mode:?} {origin:?}");
            assert!(turn.results.iter().all(|(_, out, error)| *error && !out.contains(&kept.token)), "{mode:?} {origin:?}: {:?}", turn.results);
        }
    }
}

#[tokio::test]
async fn the_marker_program_runs_when_nothing_refuses_it() {
    let kept = home();
    let r = rig(PermissionMode::Full, SessionOrigin::Chat, false, vec![does("shell", json!({"command": kept.mark("control")})), says("done")]).await;
    let turn = r.turn("go", |_| {}).await;
    assert!(turn.cards.is_empty() && kept.marked("control"), "{:?}", turn.results);
}
