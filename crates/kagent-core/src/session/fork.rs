//! A conversation forked at a message (fork.md): the copy of the history up to a cut, in a new session that is linked to the
//! original. The rules of the route (nothing running, no subagent session) are in `kagentd/src/fork_api.rs`; this is the copy.

use std::path::Path;

use chrono::Utc;
use serde::{Deserialize, Serialize};

use crate::protocol::{Message, Role, Via};

use super::{SessionMeta, SessionOrigin, SessionStore};

/// Where a fork came from (fork.md section 2).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ForkedFrom {
    /// The original conversation.
    pub session: String,
    /// Its title when the fork was made.
    pub title: String,
    /// The index of the message the fork was made at (the first message not copied, for an edit).
    pub message_index: usize,
}

#[derive(Debug, thiserror::Error)]
pub enum ForkError {
    #[error("the conversation has {len} messages: there is no message {index}")]
    NoMessage { index: usize, len: usize },
    #[error("only a message the owner sent can be edited")]
    NotOwners,
    #[error("{0:#}")]
    Io(#[from] anyhow::Error),
}

/// How many stored messages the fork copies. A fork keeps messages `0..=index` and, so that no call is left without its
/// result, the tool results that follow; an edit keeps `0..index` and needs the message at `index` to be the owner's.
pub fn copied(messages: &[Message], index: usize, edit: bool) -> Result<usize, ForkError> {
    let Some(at) = messages.get(index) else { return Err(ForkError::NoMessage { index, len: messages.len() }) };
    if edit {
        return if at.is_user_turn() && matches!(at.via, Via::Text | Via::Voice) { Ok(index) } else { Err(ForkError::NotOwners) };
    }
    let mut end = index + 1;
    while messages.get(end).is_some_and(|m| m.role == Role::Tool) {
        end += 1;
    }
    Ok(end)
}

/// The meta of the fork of `src`: what is carried (folder, model, effort, a summary that fits) and nothing of the state of the
/// original (todo list, plan, pin, task, counters). `title` is already checked by the caller. A fork is a chat, but the copy of a
/// mailbox watch's conversation stays `Mail`: it holds the same text from outside, and what guards against it hangs on the origin.
/// Whether the copied messages end in a turn nobody attended: the last message that started a turn is a task's or a report's,
/// not the owner's. The original's mark says what is true there now; a fork at an earlier message is judged by what it holds.
pub fn ends_unattended(copied: &[Message]) -> bool {
    let started = copied.iter().rev().find(|m| m.role == Role::User && m.via != Via::Note);
    matches!(started.map(|m| m.via), Some(Via::Task | Via::Agent))
}

pub fn fork_meta(src: &SessionMeta, id: String, title: &str, index: usize, copied: usize) -> SessionMeta {
    let origin = if src.origin == SessionOrigin::Mail { SessionOrigin::Mail } else { SessionOrigin::Chat };
    let mut meta = SessionMeta::new(id, title, origin, None, Utc::now());
    meta.message_count = copied;
    meta.renamed = true;
    meta.model = src.model.clone();
    meta.reasoning_level = src.reasoning_level.clone();
    meta.project = src.project.clone();
    // A fork at a goal turn's message can be tried again: it stays work nobody attends until the owner's own turn there.
    meta.after_unattended = src.after_unattended;
    meta.imported = src.imported.clone();
    meta.context_off = src.context_off.clone();
    if src.summary_upto.is_some_and(|upto| upto <= copied) {
        meta.summary = src.summary.clone();
        meta.summary_upto = src.summary_upto;
    }
    meta.forked_from = Some(ForkedFrom { session: src.id.clone(), title: src.title.clone(), message_index: index });
    meta
}

/// The files of a directory (images, artifacts) into another; a missing source is nothing to copy.
async fn copy_dir(from: &Path, to: &Path) -> anyhow::Result<()> {
    let Ok(mut entries) = tokio::fs::read_dir(from).await else { return Ok(()) };
    tokio::fs::create_dir_all(to).await?;
    while let Some(entry) = entries.next_entry().await? {
        if entry.file_type().await?.is_file() {
            tokio::fs::copy(entry.path(), to.join(entry.file_name())).await?;
        }
    }
    Ok(())
}

impl SessionStore {
    /// Make the fork of session `from` at message `index` under `title` and save it: the messages, the images and artifacts they
    /// name, then the meta last, so a failed copy leaves no session in the list (the files are removed). The original is only read.
    pub async fn fork(&self, from: &str, title: &str, index: usize, edit: bool) -> Result<SessionMeta, ForkError> {
        let src = self.meta(from).await?;
        let messages = self.load_messages(from).await.map_err(ForkError::Io)?;
        let count = copied(&messages, index, edit)?;
        let mut meta = fork_meta(&src, uuid::Uuid::new_v4().to_string(), title, index, count);
        meta.after_unattended |= ends_unattended(&messages[..count]);
        let made: anyhow::Result<()> = async {
            tokio::fs::write(self.log_path(&meta.id), b"").await?;
            self.append(&meta.id, &messages[..count]).await?;
            copy_dir(&self.images_dir(from), &self.images_dir(&meta.id)).await?;
            copy_dir(&self.artifacts_dir(from), &self.artifacts_dir(&meta.id)).await?;
            self.save_meta(&meta).await
        }
        .await;
        if let Err(e) = made {
            let _ = self.delete(&meta.id).await;
            return Err(ForkError::Io(e));
        }
        Ok(meta)
    }
}

#[cfg(test)]
mod tests;
