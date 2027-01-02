use super::*;
use crate::protocol::ToolCall;

fn user(t: &str) -> Message {
    Message::user(t)
}

fn assistant(t: &str) -> Message {
    Message::assistant(t, vec![])
}

fn tool_step() -> Vec<Message> {
    let c1 = ToolCall { id: "c1".into(), name: "shell".into(), input: serde_json::json!({}) };
    let c2 = ToolCall { id: "c2".into(), ..c1.clone() };
    let a = Message::assistant("looking", vec![c1.clone(), c2.clone()]);
    vec![a, Message::tool_result(&c1, "out1", false), Message::tool_result(&c2, "out2", false)]
}

#[test]
fn a_fork_keeps_the_message_and_a_step_whole_and_an_edit_stops_before_it() {
    let mut m = vec![user("q1")];
    m.extend(tool_step());
    m.push(assistant("done"));
    m.push(user("q2"));
    assert_eq!(copied(&m, 0, false).unwrap(), 1);
    assert_eq!(copied(&m, 1, false).unwrap(), 4, "the tool results of the step come along");
    assert_eq!(copied(&m, 2, false).unwrap(), 4, "a cut on a result keeps the rest of the step");
    assert_eq!(copied(&m, 5, false).unwrap(), 6);
    assert_eq!(copied(&m, 5, true).unwrap(), 5, "an edit keeps what came before the message");
    assert_eq!(copied(&m, 0, true).unwrap(), 0);
}

#[test]
fn an_edit_needs_a_message_of_the_owner_and_the_index_a_message() {
    let mut m = vec![user("q1"), assistant("a")];
    assert!(matches!(copied(&m, 1, true), Err(ForkError::NotOwners)));
    m[0].via = Via::Note;
    assert!(matches!(copied(&m, 0, true), Err(ForkError::NotOwners)), "a note of the daemon is not the owner's");
    m[0].via = Via::Agent;
    assert!(matches!(copied(&m, 0, true), Err(ForkError::NotOwners)));
    m[0].via = Via::Voice;
    assert_eq!(copied(&m, 0, true).unwrap(), 0, "a spoken message can be edited");
    assert!(matches!(copied(&m, 2, false), Err(ForkError::NoMessage { index: 2, len: 2 })));
}

#[tokio::test]
async fn the_meta_carries_the_folder_and_the_model_and_nothing_of_the_state() {
    let dir = tempfile::tempdir().unwrap();
    let store = SessionStore::new(dir.path()).unwrap();
    let mut src = store.create("Original").await.unwrap();
    src.project = Some("/work/acme".into());
    src.model = Some("p::m".into());
    src.reasoning_level = Some("high".into());
    src.pinned = true;
    src.planning = true;
    src.todo = vec![crate::todo::TodoItem { content: "x".into(), status: crate::todo::TodoStatus::Pending, priority: crate::todo::TodoPriority::Medium }];
    src.summary = Some("sum".into());
    src.summary_upto = Some(4);
    src.record_for_tests = true;
    src.archived = true;
    store.save_meta(&src).await.unwrap();
    store.append(&src.id, &[user("a"), assistant("b"), user("c"), assistant("d"), user("e")]).await.unwrap();

    let early = store.fork(&src.id, "Early", 1, false).await.unwrap();
    assert_eq!((early.title.as_str(), early.renamed, early.origin), ("Early", true, SessionOrigin::Chat));
    assert_eq!((early.project.as_deref(), early.model.as_deref(), early.reasoning_level.as_deref()), (Some("/work/acme"), Some("p::m"), Some("high")));
    assert!(!early.pinned && !early.planning && !early.archived && !early.record_for_tests);
    assert!(early.todo.is_empty() && early.approved_plan.is_none() && early.task.is_none() && early.tokens.is_none() && early.last_turn.is_none());
    assert_eq!(early.summary, None, "a summary of 4 messages does not fit in 2");
    assert_eq!(early.forked_from, Some(ForkedFrom { session: src.id.clone(), title: "Original".into(), message_index: 1 }));
    assert_eq!(store.load_messages(&early.id).await.unwrap().len(), 2);

    let late = store.fork(&src.id, "Late", 3, false).await.unwrap();
    assert_eq!((late.summary.as_deref(), late.summary_upto), (Some("sum"), Some(4)), "a summary that covers what was copied stays");
}

#[tokio::test]
async fn the_original_is_not_touched_and_its_images_are_copied() {
    let dir = tempfile::tempdir().unwrap();
    let store = SessionStore::new(dir.path()).unwrap();
    let src = store.create("Original").await.unwrap();
    store.append(&src.id, &[user("a"), assistant("b")]).await.unwrap();
    let images = store.images_dir(&src.id);
    std::fs::create_dir_all(&images).unwrap();
    std::fs::write(images.join("i1.png"), b"png").unwrap();
    let before_meta = std::fs::read(store.files(&src.id).1).unwrap();
    let before_log = std::fs::read(store.files(&src.id).0).unwrap();

    let fork = store.fork(&src.id, "Copy", 0, false).await.unwrap();
    assert_eq!(std::fs::read(store.files(&src.id).1).unwrap(), before_meta);
    assert_eq!(std::fs::read(store.files(&src.id).0).unwrap(), before_log);
    assert_eq!(std::fs::read(store.images_dir(&fork.id).join("i1.png")).unwrap(), b"png");
    assert_eq!(store.list().await.unwrap().len(), 2);
}

#[tokio::test]
async fn a_refused_cut_makes_no_session() {
    let dir = tempfile::tempdir().unwrap();
    let store = SessionStore::new(dir.path()).unwrap();
    let src = store.create("Original").await.unwrap();
    store.append(&src.id, &[user("a")]).await.unwrap();
    assert!(store.fork(&src.id, "x", 5, false).await.is_err());
    assert_eq!(store.list().await.unwrap().len(), 1);
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 2, "only the original's two files");
}

/// fork.md section 2, "Text from outside stays marked": the copy holds the same words of a stranger as the original.
#[tokio::test]
async fn a_fork_an_edit_and_a_fork_of_a_fork_of_a_mail_conversation_stay_mail() {
    let dir = tempfile::tempdir().unwrap();
    let store = SessionStore::new(dir.path()).unwrap();
    let src = store.create_with("Mail: invoices", SessionOrigin::Mail, None).await.unwrap();
    store.append(&src.id, &[user("from outside").with_via(Via::Agent), user("what is it?"), assistant("an invoice")]).await.unwrap();
    let fork = store.fork(&src.id, "Copy", 2, false).await.unwrap();
    let edit = store.fork(&src.id, "Edit", 1, true).await.unwrap();
    let again = store.fork(&fork.id, "Copy of the copy", 0, false).await.unwrap();
    for made in [&fork, &edit, &again] {
        assert_eq!(made.origin, SessionOrigin::Mail, "{}", made.title);
        assert_eq!(store.meta(&made.id).await.unwrap().origin, SessionOrigin::Mail, "{}, as stored", made.title);
    }
}

#[tokio::test]
async fn a_fork_of_any_other_conversation_is_a_chat() {
    let dir = tempfile::tempdir().unwrap();
    let store = SessionStore::new(dir.path()).unwrap();
    for origin in [SessionOrigin::Chat, SessionOrigin::Voice, SessionOrigin::Task, SessionOrigin::Alert, SessionOrigin::Telegram] {
        let src = store.create_with("x", origin, None).await.unwrap();
        store.append(&src.id, &[user("a")]).await.unwrap();
        assert_eq!(store.fork(&src.id, "f", 0, false).await.unwrap().origin, SessionOrigin::Chat, "{origin:?}");
    }
}

/// A fork can be tried again, so it carries whether its last turn was attended: the original's mark as it is now, and, for a fork
/// at an earlier message, what the copied messages end in.
#[test]
fn a_fork_is_marked_by_the_originals_mark_and_by_the_turn_it_ends_in() {
    let mut src = SessionMeta::new("s".into(), "t", SessionOrigin::Chat, None, Utc::now());
    assert!(!fork_meta(&src, "f".into(), "fork", 0, 0).after_unattended);
    src.after_unattended = true;
    assert!(fork_meta(&src, "f".into(), "fork", 0, 0).after_unattended);
    // A goal turn, then the owner types: the original is not marked now, and a fork at the goal turn's message still is.
    let mut goal = user("go on with the goal");
    goal.via = Via::Task;
    let mut note = user("a note of the daemon");
    note.via = Via::Note;
    let m = vec![user("q1"), assistant("a"), goal, assistant("worked"), note, user("my own"), assistant("ok")];
    assert!(ends_unattended(&m[..4]) && ends_unattended(&m[..5]), "a note starts no turn");
    assert!(!ends_unattended(&m[..2]) && !ends_unattended(&m) && !ends_unattended(&[]));
    let mut report = user("the child's report");
    report.via = Via::Agent;
    assert!(ends_unattended(&[user("q"), assistant("a"), report]));
}
