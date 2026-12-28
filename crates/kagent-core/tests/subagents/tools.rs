//! The tools over the subagents and the wait of `agent_run`: `agent_wait` and `agent_list` speak of the children of their session; `agent_stop` cancels a running child and a queued one; `background: false` waits for the answer, then lets the child go on. Part of `tests/subagents`.

use super::rig::*;

/// agent-loop.md B.2 question 2: a stop is a request, not "stopped".
const STOPPED: &str = "stop requested: a waiting subagent never starts, a running one ends at its next step; agent_list shows its state";
use std::sync::Arc;
use std::time::Duration;

use kagent_core::agent::children::ChildStatus;
use kagent_core::permission::PermissionMode;
use kagent_core::protocol::{ToolCallStatus, TurnStatus};
use serde_json::{json, Value};
use tokio::sync::Notify;

#[tokio::test]
async fn agent_wait_and_agent_list_speak_of_the_children_of_their_session() {
    let release = Arc::new(Notify::new());
    let r = rig(&[("parent", vec![run("job-w"), call("agent_wait", json!({})), call("agent_list", json!({})), say("done"), say("after")]), ("job-w", vec![gated(&release, "waited for")])], PermissionMode::Ask).await;
    let handle = started(&r, "one job").await;
    tokio::time::timeout(Duration::from_secs(10), r.waiting.notified()).await.expect("agent_wait waits for the running child");
    let child = children(&r).remove(0);
    release.notify_one();
    let result = handle.wait().await;
    assert_eq!(result.status, TurnStatus::Completed, "{:?}", result.error);
    let waited = results(&r, &r.session, "agent_wait").await.remove(0).content;
    assert!(waited.starts_with("[Agent \"job-w\" done in ") && waited.ends_with(&format!(" s]\nagent {}, profile general\nResult: waited for\nVerified: not stated\nNot verified: not stated\nDecisions taken: not stated\nOpen questions: not stated\n", child.id)), "{waited}");
    let listed = results(&r, &r.session, "agent_list").await.remove(0).content;
    assert!(listed.starts_with(&format!("[1] {} general done (", child.id)) && listed.ends_with(" s)"), "{listed}");
    // Scoped to the session, and to what there is.
    let (text, status) = run_tool(&r, &r.session, "agent_wait", json!({"ids": ["nope"]})).await;
    assert_eq!((status, text.as_str()), (ToolCallStatus::Error, "no subagent of this session has the id 'nope': agent_list names them"));
    assert_eq!(run_tool(&r, "elsewhere", "agent_list", json!({})).await.0, "this session started no subagents");
    assert_eq!(run_tool(&r, "elsewhere", "agent_wait", json!({})).await.0, "this session started no subagents: start one with agent_run");
    assert!(run_tool(&r, &r.session, "agent_wait", json!({"ids": (0..9).map(|i| i.to_string()).collect::<Vec<_>>()})).await.0.contains("at most 8"), "nine at a time is one too many");
    // The child ended and reported (context.md section 4.6): with no ids it is one line, its id gives the whole answer again.
    let (again, _) = run_tool(&r, &r.session, "agent_wait", json!({})).await;
    assert!(again.starts_with("[Agent \"job-w\" done in ") && again.ends_with(&format!(" s] agent {}: reported earlier (agent_wait with its id repeats it)", child.id)), "{again}");
    let (named, _) = run_tool(&r, &r.session, "agent_wait", json!({"ids": [child.id.clone()]})).await;
    assert!(named.contains("Result: waited for"), "{named}");
}

#[tokio::test]
async fn agent_stop_cancels_a_running_child_and_a_queued_one() {
    // One slot: the first job runs, the other two wait.
    let rp = Arc::new(Notify::new());
    let r = rig(
        &[
            ("parent", vec![run("job-s1"), run("job-s2"), run("job-s3"), gated(&rp, "working"), say("after")]),
            ("job-s1", vec![hold()]),
            ("job-s2", vec![hold()]),
            ("job-s3", vec![hold()]),
        ],
        PermissionMode::Ask,
    )
    .await;
    r.agent.set_max_concurrent_children(1).await;
    let handle = started(&r, "three jobs").await;
    let kids = kids(&r, 3).await;
    let (first, waiting, last) = (kids[0].id.clone(), kids[1].id.clone(), kids[2].id.clone());
    until(10, "the parent's fourth request, held", || r.model.of("parent").len() == 4).await;
    assert_eq!(statuses(&r, &first), [ChildStatus::Running]);
    assert_eq!(statuses(&r, &waiting), [ChildStatus::Queued]);

    // A queued child: cancelled, and never started. The others are not touched.
    assert_eq!(run_tool(&r, &r.session, "agent_stop", json!({"id": waiting})).await, (STOPPED.to_string(), ToolCallStatus::Ok));
    // The log of the rig is filled by a task of its own: wait for the event, then read.
    wait_status(&r, &waiting, ChildStatus::Cancelled).await;
    assert_eq!(statuses(&r, &waiting), [ChildStatus::Queued, ChildStatus::Cancelled]);
    assert!(r.model.of("job-s2").is_empty(), "it never made a request");
    assert_eq!(statuses(&r, &first), [ChildStatus::Running], "one is stopped, not the others");
    assert_eq!(statuses(&r, &last), [ChildStatus::Queued]);

    // A running child: its turn is cancelled; the slot it frees goes to the next in turn.
    assert_eq!(run_tool(&r, &r.session, "agent_stop", json!({"id": first})).await, (STOPPED.to_string(), ToolCallStatus::Ok));
    wait_status(&r, &first, ChildStatus::Cancelled).await;
    wait_status(&r, &last, ChildStatus::Running).await;
    assert_eq!(statuses(&r, &waiting), [ChildStatus::Queued, ChildStatus::Cancelled], "the cancelled one stays where it is");
    assert_eq!(run_tool(&r, &r.session, "agent_stop", json!({"id": last})).await, (STOPPED.to_string(), ToolCallStatus::Ok));
    wait_status(&r, &last, ChildStatus::Cancelled).await;
    until(10, "the cancelled turns ended", || finished(&r, &first) == 1 && finished(&r, &last) == 1).await;

    // Only children of the calling session, and only while they run or wait.
    let (text, status) = run_tool(&r, "elsewhere", "agent_stop", json!({"id": first})).await;
    assert_eq!((status, text.as_str()), (ToolCallStatus::Error, format!("no subagent '{first}' belongs to this session").as_str()));
    assert_eq!(run_tool(&r, &r.session, "agent_stop", json!({"id": "nope"})).await.1, ToolCallStatus::Error);
    assert!(run_tool(&r, &r.session, "agent_stop", json!({"id": waiting})).await.0.contains("the subagent already ended (cancelled)"));
    assert!(notes(&r, &r.session).await.is_empty(), "a stopped child reports nothing");
    rp.notify_one();
    assert_eq!(handle.wait().await.status, TurnStatus::Completed);
}

#[tokio::test]
async fn background_false_waits_for_the_answer_and_past_the_wait_the_child_goes_on() {
    let (slow, rp) = (Arc::new(Notify::new()), Arc::new(Notify::new()));
    let r = rig(
        &[
            ("parent", vec![pair(("agent_run", json!({"done_when": ["it is done"], "checks": ["cargo test: 1 passed"], "description": "job-f", "prompt": "quick", "background": false})), ("agent_run", json!({"done_when": ["it is done"], "checks": ["cargo test: 1 passed"], "description": "job-slow", "prompt": "slow", "background": false}))), gated(&rp, "working"), say("after")]),
            ("job-f", vec![say("fast answer")]),
            ("job-slow", vec![gated(&slow, "slow answer")]),
        ],
        PermissionMode::Ask,
    )
    .await;
    // 120 s in the daemon (tools.md section 21).
    r.access.set_run_wait(Duration::from_millis(300));
    let handle = started(&r, "two jobs, one slow").await;
    until(10, "both calls answered", || r.model.of("parent").len() == 2).await;
    // The calls ran next to each other, so the children are looked up by their job.
    let by_title = |title: &str| children(&r).into_iter().find(|c| c.title == title).expect(title);
    let answers = results(&r, &r.session, "agent_run").await;
    assert!(answers[0].content.starts_with("[Agent \"job-f\" done in ") && answers[0].content.ends_with(&format!(" s]\nagent {}, profile general\nResult: fast answer\nVerified: not stated\nNot verified: not stated\nDecisions taken: not stated\nOpen questions: not stated\n", by_title("job-f").id)), "{}", answers[0].content);
    let still: Value = serde_json::from_str(&answers[1].content).unwrap();
    assert_eq!(still["agentId"], json!(by_title("job-slow").id));
    assert_eq!(still["status"], json!("running"));
    assert!(still["note"].as_str().unwrap().contains("still running in the background"), "{still}");
    let slow_id = by_title("job-slow").id;
    assert!(r.agent.is_running(&slow_id).await, "the slow one goes on");

    slow.notify_one();
    wait_status(&r, &slow_id, ChildStatus::Done).await;
    rp.notify_one();
    let result = handle.wait().await;
    assert_eq!(result.status, TurnStatus::Completed, "{:?}", result.error);
    let seen = r.model.of("parent");
    assert_eq!(seen.len(), 3, "the held request, then one that carries the notifications");
    assert!(seen[2].last_user.starts_with("[Agent \"job-slow\" done in "), "its answer came as steering: {}", seen[2].last_user);
    assert_eq!(notes(&r, &r.session).await.len(), 2, "the first arrived in the call, and as a message too");
}

/// agent-loop.md F.1 and F.2: a call without what done means is refused before anything starts, the job the child gets is the
/// template, and its answer reaches the parent in four parts (F.3).
#[tokio::test]
async fn agent_run_refuses_a_brief_without_what_done_means_and_hands_back_the_answer_in_four_parts() {
    let r = rig(
        &[("parent", vec![]), ("job-parts", vec![say("Result: /var holds 12 GB\nVerified: du -sh /var/*, it printed 12G\nNot verified: the docker folder\nOpen questions: none")]), ("job-bare", vec![say("it is 12 GB")])],
        PermissionMode::Ask,
    )
    .await;
    // No `done_when` (or only blank lines): not done, nothing started, and the answer says what to do.
    for input in [json!({"description": "d", "prompt": "find it", "checks": "ls"}), json!({"description": "d", "prompt": "find it", "done_when": ["  ", ""], "checks": "ls"})] {
        let (text, status) = run_tool(&r, &r.session, "agent_run", input).await;
        assert_eq!(status, ToolCallStatus::NotDone, "{text}");
        assert!(text.starts_with("not done: the brief lacks what done means (`done_when`). Next: add one or more checkable lines"), "{text}");
    }
    assert!(children(&r).is_empty(), "a refused brief starts no worker");

    // A full brief: every field reaches the job, in the order of the template.
    let (text, status) = run_tool(
        &r,
        &r.session,
        "agent_run",
        json!({"description": "job-parts", "prompt": "find what fills the disk", "done_when": "the three biggest folders with sizes", "checks": "du -sh /var/*: three lines", "known": ["/var is 80 percent full (source: df -h)"], "constraints": ["delete nothing"], "budget_calls": 15, "budget_minutes": 5, "background": false}),
    )
    .await;
    assert_eq!(status, ToolCallStatus::Ok, "{text}");
    let job = r.model.of("job-parts")[0].last_user.clone();
    for part in ["Goal: find what fills the disk", "- /var is 80 percent full (source: df -h)", "What done means (each line is checkable):\n- the three biggest folders with sizes", "- delete nothing", "Budget: at most 15 tool calls, about 5 minutes."] {
        assert!(job.contains(part), "`{part}` is in the job: {job}");
    }
    // The parent reads the parts, as the worker wrote them; the one it left out reads `not stated`.
    assert!(text.contains("Result: /var holds 12 GB\nVerified: du -sh /var/*, it printed 12G\nNot verified: the docker folder\nDecisions taken: not stated\nOpen questions: none"), "{text}");

    // A worker that did not say what it verified: the part reads `not stated`, the raw answer is the result.
    let (text, _) = run_tool(&r, &r.session, "agent_run", json!({"description": "job-bare", "prompt": "find it", "done_when": ["the size is named"], "checks": "du -sh /var", "background": false})).await;
    assert!(text.contains("Result: it is 12 GB\nVerified: not stated\n"), "{text}");
    let end = r.agent.child_of(&r.session, &children(&r).into_iter().find(|c| c.title == "job-bare").unwrap().id).unwrap().1.unwrap();
    let returned = end.returned.expect("a briefed job's answer is parsed");
    assert!(returned.unverified() && returned.raw == "it is 12 GB", "{returned:?}");
}
