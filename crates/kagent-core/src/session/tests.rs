//! Unit tests of the session store; moved from session.rs.

use super::*;

#[tokio::test]
async fn the_chosen_workflow_round_trips_and_a_file_without_it_loads() {
    let dir = tempfile::tempdir().unwrap();
    let store = SessionStore::new(dir.path()).unwrap();
    let mut meta = store.create("t").await.unwrap();
    assert_eq!(meta.workflow, None, "a new session has none chosen");
    assert_eq!(serde_json::to_value(&meta).unwrap().get("workflow"), Some(&serde_json::Value::Null));
    meta.workflow = Some("plan-only".into());
    store.save_meta(&meta).await.unwrap();
    assert_eq!(store.meta(&meta.id).await.unwrap(), meta);
    // A meta file from before flows.md section 1 has no key.
    let mut old = serde_json::to_value(&meta).unwrap();
    old.as_object_mut().unwrap().remove("workflow");
    assert_eq!(serde_json::from_value::<SessionMeta>(old).unwrap().workflow, None);
}

#[tokio::test]
async fn roundtrip() {
    let dir = tempfile::tempdir().unwrap();
    let store = SessionStore::new(dir.path()).unwrap();
    let mut meta = store.create("t").await.unwrap();
    // The compaction fields (compaction.md section 4) round trip.
    assert_eq!((meta.summary, meta.summary_upto), (None, None), "a new session has no summary");
    assert!(!meta.planning && meta.approved_plan.is_none(), "a new session is not planning and has no approved plan");
    meta.summary = Some("The user asked about swap.".into());
    meta.summary_upto = Some(2);
    store.save_meta(&meta).await.unwrap();
    assert_eq!(store.meta(&meta.id).await.unwrap(), meta);
    // The plan fields (plan-todo.md section 2) round trip, under their JSON names.
    meta.planning = true;
    meta.approved_plan = Some(crate::plan::ApprovedPlan { path: "/data/plans/t-1.md".into(), text: "1. step".into(), approved_at: None });
    store.save_meta(&meta).await.unwrap();
    assert_eq!(store.meta(&meta.id).await.unwrap(), meta);
    let raw: serde_json::Value = serde_json::from_slice(&tokio::fs::read(dir.path().join(format!("{}.meta.json", meta.id))).await.unwrap()).unwrap();
    assert_eq!((raw["planning"].clone(), raw["approvedPlan"].clone()), (serde_json::json!(true), serde_json::json!({ "path": "/data/plans/t-1.md", "text": "1. step" })));
    // The picker fields (picker.md section 2) round trip, under their JSON names.
    assert!(meta.model.is_none() && meta.reasoning_level.is_none(), "a new session has no choice");
    meta.model = Some("anthropic::claude-opus-4-6".into());
    meta.reasoning_level = Some("high".into());
    store.save_meta(&meta).await.unwrap();
    assert_eq!(store.meta(&meta.id).await.unwrap(), meta);
    let raw: serde_json::Value = serde_json::from_slice(&tokio::fs::read(dir.path().join(format!("{}.meta.json", meta.id))).await.unwrap()).unwrap();
    assert_eq!((raw["model"].clone(), raw["reasoningLevel"].clone()), (serde_json::json!("anthropic::claude-opus-4-6"), serde_json::json!("high")));
    // A meta file from before S41 has neither key and loads with `None`.
    let mut old = raw.clone();
    old.as_object_mut().unwrap().remove("model");
    old.as_object_mut().unwrap().remove("reasoningLevel");
    let old: SessionMeta = serde_json::from_value(old).unwrap();
    assert!(old.model.is_none() && old.reasoning_level.is_none());
    // The sidebar fields (sidebar.md section 2) round trip, under their JSON names.
    assert!(meta.project.is_none() && !meta.pinned, "a new session has no folder and is not pinned");
    meta.project = Some("/home/me/code/app".into());
    meta.pinned = true;
    store.save_meta(&meta).await.unwrap();
    assert_eq!(store.meta(&meta.id).await.unwrap(), meta);
    let raw: serde_json::Value = serde_json::from_slice(&tokio::fs::read(dir.path().join(format!("{}.meta.json", meta.id))).await.unwrap()).unwrap();
    assert_eq!((raw["project"].clone(), raw["pinned"].clone()), (serde_json::json!("/home/me/code/app"), serde_json::json!(true)));
    // A meta file from before S42 has neither key and loads with `None` and `false`.
    let mut old = raw.clone();
    old.as_object_mut().unwrap().remove("project");
    old.as_object_mut().unwrap().remove("pinned");
    let old: SessionMeta = serde_json::from_value(old).unwrap();
    assert!(old.project.is_none() && !old.pinned);
    store.append(&meta.id, &[Message::user("hi"), Message::assistant("yo", vec![])]).await.unwrap();
    let msgs = store.load_messages(&meta.id).await.unwrap();
    assert_eq!(msgs.len(), 2);
    assert_eq!(store.list().await.unwrap().len(), 1);
    store.delete(&meta.id).await.unwrap();
    assert!(store.list().await.unwrap().is_empty());
}

#[tokio::test]
async fn origin_and_parent_load_with_defaults_and_filter_listings() {
    let dir = tempfile::tempdir().unwrap();
    let store = SessionStore::new(dir.path()).unwrap();
    // A meta file from before the fields existed.
    let old = r#"{"id":"old","title":"Old","createdAt":"2026-11-01T10:00:00Z","updatedAt":"2026-11-01T10:00:00Z"}"#;
    tokio::fs::write(dir.path().join("old.meta.json"), old).await.unwrap();
    let m = store.meta("old").await.unwrap();
    assert_eq!((m.origin, m.parent.as_deref()), (SessionOrigin::Chat, None));
    assert_eq!((m.summary, m.summary_upto), (None, None), "a meta from before the compaction fields loads");
    assert!(m.todo.is_empty(), "and before the todo field");
    assert!(!m.planning && m.approved_plan.is_none(), "and before the plan fields");

    let plain = store.create("chat").await.unwrap();
    assert_eq!(plain.origin, SessionOrigin::Chat, "create makes a chat session");

    let chat = store.create_with("c", SessionOrigin::Chat, None).await.unwrap();
    let child = store.create_with("child", SessionOrigin::Subagent, Some(chat.id.clone())).await.unwrap();
    store.create_with("grandchild", SessionOrigin::Subagent, Some(child.id.clone())).await.unwrap();
    let task = store.create_with("task", SessionOrigin::Task, None).await.unwrap();
    // Written and read back with the phase 4 fields.
    assert_eq!(store.meta(&child.id).await.unwrap(), child);

    let all = store.list().await.unwrap();
    let ids = |v: Vec<SessionMeta>| v.into_iter().map(|m| m.id).collect::<Vec<_>>();
    let mut listed = ids(SessionStore::visible(all.clone(), None));
    listed.sort();
    let mut top_level = vec![plain.id, chat.id.clone(), "old".to_string(), task.id.clone()];
    top_level.sort();
    assert_eq!(listed, top_level, "subagent sessions are hidden unless a parent is asked for");
    assert_eq!(ids(SessionStore::visible(all.clone(), Some(&chat.id))), vec![child.id.clone()], "only direct children");
    assert_eq!(ids(SessionStore::visible(all, Some("nobody"))), Vec::<String>::new());
}

#[tokio::test]
async fn digest_is_the_summary_or_the_last_user_and_assistant_lines() {
    let dir = tempfile::tempdir().unwrap();
    let store = SessionStore::new(dir.path()).unwrap();
    let meta = store.create("t").await.unwrap();
    store
        .append(&meta.id, &[Message::user("first question"), Message::assistant("first answer", vec![]), Message::user("second question"), Message::assistant("second answer", vec![])])
        .await
        .unwrap();
    assert_eq!(store.digest(&meta.id, 2000).await.unwrap(), "User: second question\nAssistant: second answer", "without a summary: the last user and the last assistant message, oldest first");

    // The last assistant message with text, not a step that only called tools.
    store
        .append(&meta.id, &[Message::assistant("", vec![]), Message::user("third question"), Message::user("x".repeat(900))])
        .await
        .unwrap();
    assert_eq!(
        store.digest(&meta.id, 2000).await.unwrap(),
        format!("Assistant: second answer\nUser: {}", "x".repeat(600)),
        "each message is cut to 600 chars and ordered as the session has them"
    );
    assert_eq!(store.digest(&meta.id, 40).await.unwrap().chars().count(), 40, "max_chars caps the whole digest");

    // With a summary: the summary alone.
    let mut with = store.create_with("s", SessionOrigin::Chat, None).await.unwrap();
    with.summary = Some("  The user asked about swap twice. ".into());
    with.summary_upto = Some(4);
    store.save_meta(&with).await.unwrap();
    assert_eq!(store.digest(&with.id, 2000).await.unwrap(), "The user asked about swap twice.");
    assert_eq!(store.digest(&with.id, 10).await.unwrap(), "The user a");

    // A session with no message and no summary: an empty digest.
    let empty = store.create("e").await.unwrap();
    assert_eq!(store.digest(&empty.id, 2000).await.unwrap(), "");
}
