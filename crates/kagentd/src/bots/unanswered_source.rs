//! Who raised a card, as a kind (bots.md section 4.1): read from the record of its session, never guessed.

use kagent_core::agent::MAX_PARENTS;
use kagent_core::session::{SessionOrigin, SessionStore};

use super::unanswered::Source;

/// The kind of the session that raised a card. An outside agent's session is `agent:<id>` (it has no record of its own); a subagent is a
/// worker when any session above it, at most `MAX_PARENTS` up, is a workflow run; a record that cannot be read is `Unknown`, the least
/// specific word, never "a conversation" (the owner's own, the most trusted kind).
pub async fn source_in(store: &SessionStore, session: &str) -> Source {
    if session.starts_with("agent:") {
        return Source::OutsideAgent;
    }
    let Ok(meta) = store.meta(session).await else { return Source::Unknown };
    match meta.origin {
        SessionOrigin::Task => Source::Task,
        SessionOrigin::Run => Source::Worker,
        SessionOrigin::Subagent => {
            let mut parent = meta.parent;
            for _ in 0..MAX_PARENTS {
                let Some(up) = parent.take() else { break };
                let Ok(above) = store.meta(&up).await else { break };
                match above.origin {
                    SessionOrigin::Run => return Source::Worker,
                    SessionOrigin::Subagent => parent = above.parent,
                    _ => break,
                }
            }
            Source::Subagent
        }
        // A turn in a mail conversation is one the owner wrote there: the reader itself starts none.
        SessionOrigin::Chat | SessionOrigin::Voice | SessionOrigin::Alert | SessionOrigin::Telegram | SessionOrigin::Mail => Source::Conversation,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn make(store: &SessionStore, origin: SessionOrigin, parent: Option<&str>) -> String {
        store.create_with("t", origin, parent.map(str::to_string)).await.unwrap().id
    }

    #[tokio::test]
    async fn the_kind_comes_from_the_origin_and_the_parents_of_the_session() {
        let dir = tempfile::tempdir().unwrap();
        let store = SessionStore::new(dir.path()).unwrap();
        let chat = make(&store, SessionOrigin::Chat, None).await;
        let run = make(&store, SessionOrigin::Run, None).await;
        let worker = make(&store, SessionOrigin::Subagent, Some(&run)).await;
        let helper_of_worker = make(&store, SessionOrigin::Subagent, Some(&worker)).await;
        let helper_of_chat = make(&store, SessionOrigin::Subagent, Some(&chat)).await;
        let orphan = make(&store, SessionOrigin::Subagent, Some("gone")).await;
        let mut deep = run.clone();
        for _ in 0..MAX_PARENTS + 2 {
            deep = make(&store, SessionOrigin::Subagent, Some(&deep)).await;
        }
        let table = [
            ("a chat", chat.clone(), Source::Conversation),
            ("voice", make(&store, SessionOrigin::Voice, None).await, Source::Conversation),
            ("an alert investigation", make(&store, SessionOrigin::Alert, None).await, Source::Conversation),
            ("a telegram chat", make(&store, SessionOrigin::Telegram, None).await, Source::Conversation),
            ("the answers of a mailbox watch", make(&store, SessionOrigin::Mail, None).await, Source::Conversation),
            ("a scheduled task", make(&store, SessionOrigin::Task, None).await, Source::Task),
            ("the session of a run", run.clone(), Source::Worker),
            ("a worker", worker, Source::Worker),
            ("a subagent of a worker's subagent", helper_of_worker, Source::Worker),
            ("a subagent of a chat", helper_of_chat, Source::Subagent),
            ("a subagent whose parent is gone", orphan, Source::Subagent),
            ("a chain longer than the bound", deep, Source::Subagent),
            ("an outside agent's session without a record", "agent:7f3a".to_string(), Source::OutsideAgent),
            ("a session that does not exist", "no-such-session".to_string(), Source::Unknown),
        ];
        for (what, id, want) in table {
            assert_eq!(source_in(&store, &id).await, want, "{what}");
        }
    }

    #[tokio::test]
    async fn a_record_that_cannot_be_read_is_unknown_and_never_a_conversation() {
        let dir = tempfile::tempdir().unwrap();
        let store = SessionStore::new(dir.path()).unwrap();
        let id = make(&store, SessionOrigin::Chat, None).await;
        std::fs::write(store.files(&id).1, b"{ not json").unwrap();
        assert_eq!(source_in(&store, &id).await, Source::Unknown);
    }
}
