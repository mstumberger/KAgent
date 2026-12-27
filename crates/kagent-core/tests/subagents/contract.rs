//! The output contract of a profile (agents.md section 12), with the scripted model: the answer checked when the child ends,
//! one retry with the schema and no tools, the report line, the answer fact, reading it again with no request. Part of
//! `tests/subagents`.

use super::rig::*;

use kagent_core::agent::children::{ChildRequest, ChildStatus, OutputContract, Profile};
use kagent_core::permission::PermissionMode;
use kagent_core::protocol::ToolCallStatus;
use serde_json::json;

fn contract() -> OutputContract {
    serde_json::from_value(json!({"format": "json", "fields": [
        {"name": "verdict", "pointer": "/verdict", "type": "string"},
        {"name": "risk", "pointer": "/risk", "type": "integer"},
    ]}))
    .unwrap()
}

fn judge() -> Profile {
    Profile { name: "judge".into(), output: Some(contract()), ..Profile::general() }
}

const GOOD: &str = "I looked.\n```json\n{\"verdict\": \"pass\", \"risk\": 2}\n```";
const BAD: &str = "I looked. ```json\nnot it\n```\n{\"verdict\": \"SECRET-WORDS\"}";

/// A parent that starts one `judge` job and waits for its end; the child's answers are `answers`.
async fn judged(answers: Vec<Step>) -> (Rig, String) {
    let r = rig(&[("parent", vec![say("ok")]), ("job-a", answers)], PermissionMode::Ask).await;
    r.access.set_profiles(vec![judge()]);
    let (text, status) = run_tool(&r, &r.session, "agent_run", json!({"done_when": ["it is done"], "checks": ["none"], "description": "job-a", "prompt": "look", "profile": "judge"})).await;
    assert_eq!(status, ToolCallStatus::Ok, "{text}");
    let id = kids(&r, 1).await[0].id.clone();
    wait_status(&r, &id, ChildStatus::Done).await;
    (r, id)
}

/// The report of the child's end as the parent stored it: the turn it starts writes it on its own time.
async fn report(r: &Rig) -> String {
    wait_turns(r, &r.session, 1).await;
    notes(r, &r.session).await.first().cloned().expect("a report")
}

#[tokio::test]
async fn a_valid_answer_needs_one_request_and_the_child_is_told_the_shape() {
    let (r, _id) = judged(vec![say(GOOD)]).await;
    let mine = r.model.of("job-a");
    assert_eq!(mine.len(), 1, "no retry");
    assert!(mine[0].system.contains("- /verdict: string (verdict)\n- /risk: integer (risk)\nEnd with one JSON value in a ```json block; nothing after it.\n"), "{}", mine[0].system);
    assert_eq!(mine[0].schema, None);
    assert!(!report(&r).await.contains("did not follow"));
}

#[tokio::test]
async fn an_invalid_answer_gets_one_retry_with_the_schema_and_no_tools() {
    let (r, id) = judged(vec![say("It passes."), say("{\"verdict\": \"pass\", \"risk\": 1}")]).await;
    let mine = r.model.of("job-a");
    assert_eq!(mine.len(), 2);
    assert!(mine[1].tools.is_empty(), "{:?}", mine[1].tools);
    assert_eq!(mine[1].schema.as_ref().unwrap()["required"], json!(["risk", "verdict"]));
    assert_eq!(mine[1].last_user, "Your answer did not follow the output shape of this job: the answer is not one JSON value. Answer again with only the JSON value, in that shape.");
    assert_eq!(statuses(&r, &id), [ChildStatus::Running, ChildStatus::Done], "running until the retry ended");
    let told = report(&r).await;
    assert!(told.contains("It passes."), "the first answer is what the parent reads: {told}");
    assert!(!told.contains("did not follow"), "{told}");
}

#[tokio::test]
async fn a_second_invalid_answer_ends_the_child_done_with_a_line_and_no_third_request() {
    let (r, _id) = judged(vec![say(BAD), say("{\"verdict\": 3, \"risk\": \"SECRET-WORDS\"}")]).await;
    assert_eq!(r.model.of("job-a").len(), 2);
    assert_eq!(children(&r)[0].status, ChildStatus::Done);
    let told = report(&r).await;
    let line = told.lines().find(|l| l.starts_with("The answer did not follow")).unwrap_or_else(|| panic!("{told}"));
    assert_eq!(line, "The answer did not follow the profile's output contract: verdict: expected string, found integer; risk: expected integer, found string");
}

#[tokio::test]
async fn a_tool_call_in_the_retry_is_refused() {
    let (r, id) = judged(vec![say("no json"), call("probe_a", json!({})), say(GOOD)]).await;
    let refused = results(&r, &id, "probe_a").await;
    assert_eq!(refused.len(), 1);
    assert!(refused[0].content.contains("answer in words"), "{}", refused[0].content);
}

#[tokio::test]
async fn a_workflow_worker_with_a_contract_profile_is_not_held_to_it() {
    let r = rig(&[("job-w", vec![say("no json at all")])], PermissionMode::Ask).await;
    let req = ChildRequest { parent: r.session.clone(), description: "job-w".into(), prompt: "look".into(), profile: judge(), model: None, worker: true, no_digest: false, strong: None };
    let view = r.agent.start_child(req).await.unwrap();
    wait_status(&r, &view.id, ChildStatus::Done).await;
    let mine = r.model.of("job-w");
    assert_eq!(mine.len(), 1, "no retry");
    assert!(!mine[0].system.contains("End with one JSON value"), "{}", mine[0].system);
}
