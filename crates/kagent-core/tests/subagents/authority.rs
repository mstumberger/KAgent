//! A child never holds more than its parent (agents.md section 2c, security work): the test at the start of a subagent and of a
//! coding agent, and what the child is refused when it calls.

use kagent_core::agent::children::{ChildRequest, ChildStatus, Profile};
use kagent_core::permission::{AllowRule, PermissionMode};
use kagent_core::protocol::{AgentEvent, ToolCallStatus};
use kagent_core::tool::Tool;
use kagent_core::tools::workflow::{WorkflowAccess, WorkflowAnswer, WorkflowRun, WorkflowStatus, WorkflowStop};
use kagent_core::tools::workflow_message::WorkflowMessage;
use serde_json::json;
use std::sync::Arc;

use super::coder;
use super::rig::*;

fn limited(name: &str, groups: &[&str]) -> Profile {
    Profile { name: name.into(), tool_groups: groups.iter().map(|g| g.to_string()).collect(), ..Profile::general() }
}

fn job(r: &Rig, profile: Profile) -> ChildRequest {
    ChildRequest { parent: r.session.clone(), description: "job".into(), prompt: "look around".into(), profile, model: None, worker: false, no_digest: false, strong: None }
}

fn limit(r: &Rig, groups: &[&str]) {
    r.agent.set_session_tool_groups(&r.session, Some(groups.iter().map(|g| g.to_string()).collect()));
}

async fn nothing_exists(r: &Rig) {
    assert!(children(r).is_empty(), "no child");
    assert_eq!(r.store.list().await.unwrap().len(), 1, "no session was made for it");
}

#[tokio::test]
async fn a_session_limited_to_two_groups_cannot_start_general() {
    let r = rig(&[("parent", vec![run("job"), say("noted")])], PermissionMode::Ask).await;
    limit(&r, &["agent", "files"]);
    turn(&r, "delegate").await;
    let answer = results(&r, &r.session, "agent_run").await.remove(0);
    assert!(answer.is_error && answer.content.contains("not started: profile 'general' holds every enabled tool group and this conversation holds only agent, files: use a profile within them"), "{}", answer.content);
    // Read-only does not make it fit, one group too many does not either, and the mark of a workflow worker is no way around.
    for profile in [Profile::explore(), limited("wide", &["files", "shell"])] {
        let e = r.agent.start_child(job(&r, profile.clone())).await.unwrap_err().to_string();
        assert!(e.starts_with(&format!("not started: profile '{}' holds ", profile.name)), "{e}");
        assert!(r.agent.start_child(ChildRequest { worker: true, ..job(&r, profile) }).await.is_err());
    }
    nothing_exists(&r).await;
}

#[tokio::test]
async fn it_can_start_a_profile_within_its_groups() {
    let r = rig(&[("job", vec![call("probe_a", json!({})), say("done")])], PermissionMode::Ask).await;
    limit(&r, &["agent", "files"]);
    let child = r.agent.start_child(job(&r, limited("reader", &["files"]))).await.unwrap();
    wait_status(&r, &child.id, ChildStatus::Done).await;
    let refused = results(&r, &child.id, "probe_a").await.remove(0);
    assert!(refused.content.contains("is not in this subagent's tool groups (files)"), "its own restriction holds as before: {}", refused.content);
}

#[tokio::test]
async fn a_read_only_session_starts_only_a_read_only_child() {
    let r = rig(&[("job", vec![say("done")])], PermissionMode::Ask).await;
    r.agent.set_session_read_only(&r.session, true);
    let e = r.agent.start_child(job(&r, Profile::general())).await.unwrap_err().to_string();
    assert_eq!(e, "not started: profile 'general' may change things and this conversation is read-only: use a read-only profile");
    nothing_exists(&r).await;
    let child = r.agent.start_child(job(&r, Profile::explore())).await.unwrap();
    wait_status(&r, &child.id, ChildStatus::Done).await;
}

#[tokio::test]
async fn a_limited_session_cannot_start_a_coder() {
    let (r, fake) = coder::with_launcher(&[]).await;
    limit(&r, &["agent", "coders", "files"]);
    let e = r.agent.start_coder(coder::req(&r.session, "job")).await.unwrap_err().to_string();
    assert_eq!(e, "not started: profile 'claude-edit' holds files, shell and this conversation holds only agent, coders, files: use a profile within them");
    r.agent.set_session_tool_groups(&r.session, None);
    r.agent.set_session_read_only(&r.session, true);
    let e = r.agent.start_coder(coder::req(&r.session, "job")).await.unwrap_err().to_string();
    assert!(e.contains("may change things and this conversation is read-only"), "{e}");
    nothing_exists(&r).await;
    assert_eq!(fake.launched(), 0, "no process");
    // With both groups it starts.
    r.agent.set_session_read_only(&r.session, false);
    limit(&r, &["coders", "files", "shell"]);
    r.agent.start_coder(coder::req(&r.session, "job")).await.unwrap();
    assert_eq!(fake.launched(), 1);
}

#[tokio::test]
async fn an_allowance_given_in_the_parent_does_not_allow_the_childs_call() {
    let mut r = rig(&[("job", vec![call("probe_c", json!({})), say("done")])], PermissionMode::Ask).await;
    r.agent.permissions().add_session_rule(&r.session, AllowRule { tool: "probe_c".into(), prefix: String::new() });
    let (_, status) = run_tool(&r, &r.session, "probe_c", json!({})).await;
    assert_eq!(status, ToolCallStatus::Ok, "the parent is allowed without a card");
    let child = r.agent.start_child(job(&r, Profile::general())).await.unwrap();
    let card = tokio::time::timeout(std::time::Duration::from_secs(10), async {
        loop {
            if let AgentEvent::ApprovalRequested(card) = r.events.recv().await.unwrap() {
                return card;
            }
        }
    })
    .await
    .expect("the child's call asks");
    assert_eq!((card.session_id.as_str(), card.tool.as_str()), (child.id.as_str(), "probe_c"));
    r.agent.cancel_child(&r.session, &child.id).await.unwrap();
}

#[tokio::test]
async fn a_child_cannot_delegate_at_all() {
    let w = WorkflowAccess::default();
    let extra: Vec<Arc<dyn Tool>> = vec![Arc::new(WorkflowRun::new(w.clone())), Arc::new(kagent_core::tools::flow::FlowRunTool::new(w.clone())), Arc::new(WorkflowStatus::new(w.clone())), Arc::new(WorkflowStop::new(w.clone())), Arc::new(WorkflowAnswer::new(w.clone())), Arc::new(WorkflowMessage::new(w))];
    let r = rig_with(&[("job", vec![hold()])], PermissionMode::Full, extra).await;
    let child = r.agent.start_child(job(&r, Profile::general())).await.unwrap();
    for tool in ["coder_run", "agent_run", "agent_wait", "agent_stop", "agent_list", "agent_tell", "workflow_run", "flow_run", "workflow_status", "workflow_stop", "workflow_answer", "workflow_message"] {
        let (text, status) = run_tool(&r, &child.id, tool, json!({})).await;
        assert!(status == ToolCallStatus::Denied && text.contains("a subagent cannot start or manage subagents"), "{tool}: {text}");
    }
    r.agent.cancel_child(&r.session, &child.id).await.unwrap();
}

#[tokio::test]
async fn a_group_that_is_off_is_refused_in_a_child_whose_profile_names_it() {
    let r = rig(&[("job", vec![hold()])], PermissionMode::Full).await;
    r.agent.set_tool_groups(Some(vec!["agent".into(), "other".into()]));
    let child = r.agent.start_child(job(&r, limited("sheller", &["shell"]))).await.unwrap();
    let (text, status) = run_tool(&r, &child.id, "shell", json!({"command": "true"})).await;
    assert!(status == ToolCallStatus::Denied && text.contains("group 'shell' is off in settings"), "{text}");
    r.agent.cancel_child(&r.session, &child.id).await.unwrap();
}

/// context.md section 10: a coding agent cannot be held to what its parent leaves out, so it does not start when it holds some of it:
/// its files and its shell, and the web and MCP servers of its own, which KAgent never sees.
#[tokio::test]
async fn a_coder_does_not_start_while_something_it_holds_is_left_out() {
    use kagent_core::session::context_off::ContextOff;
    let (r, fake) = coder::with_launcher(&[]).await;
    let one = |s: &str| vec![s.to_string()];
    for (off, named) in [
        (ContextOff { tools: one("shell"), ..Default::default() }, "shell"),
        (ContextOff { tool_groups: one("web"), ..Default::default() }, "web"),
        (ContextOff { tools: one("web_search"), ..Default::default() }, "web"),
        (ContextOff { mcp_servers: one("docs"), ..Default::default() }, "mcp__docs"),
        (ContextOff { tools: one("mcp__docs__search"), ..Default::default() }, "mcp__docs"),
    ] {
        r.agent.set_context_off(&r.session, &off).await.unwrap();
        let e = r.agent.start_coder(coder::req(&r.session, "job")).await.map(|_| ()).unwrap_err().to_string();
        assert_eq!(e, format!("not started: profile 'claude-edit' would not be held to what this conversation leaves out ({named}): the owner puts it back first"));
    }
    nothing_exists(&r).await;
    assert_eq!(fake.launched(), 0, "no process");
    // What it does not hold does not stop it.
    r.agent.set_context_off(&r.session, &ContextOff { tool_groups: one("calendar"), skills: one("alpha"), ..Default::default() }).await.unwrap();
    r.agent.start_coder(coder::req(&r.session, "job")).await.unwrap();
    assert_eq!(fake.launched(), 1);
}
