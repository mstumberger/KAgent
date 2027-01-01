//! What a conversation leaves out, as the loop holds it (context.md section 10): the meta's `contextOff` of every loaded session
//! and of its parents, the refusal of a call of something left out, and the owner's change of it.

use std::collections::HashMap;
use std::sync::Mutex;

use serde_json::Value;

use super::Agent;
use crate::protocol::{AgentEvent, ToolCall, ToolCallStatus};
use crate::session::context_off::ContextOff;
use crate::session::SessionMeta;
use crate::tool::ToolSpec;
use crate::util::normalize_input;

/// What a call of something left out is answered with.
pub const LEFT_OUT: &str = "This tool is left out of this conversation by the owner. Do not call it again: use another tool or tell the owner.";

/// What every call is answered with while the list of the conversation, or of a parent of it, cannot be read.
pub const UNREADABLE: &str = "not executed: what this conversation leaves out could not be read (the file of the conversation, or of the one that started it, is damaged), so no tool runs. Tell the owner.";

tokio::task_local! {
    /// What the conversation of the running tool call leaves out, its parents' too: for a tool that starts or stores work which no longer
    /// belongs to that conversation (`tasks`, `tickets`).
    static CALLER: ContextOff;
}

/// What the conversation of the tool call that runs now leaves out; nothing outside a call.
pub fn of_caller() -> ContextOff {
    CALLER.try_with(Clone::clone).unwrap_or_default()
}

/// Run `call` as a tool call of a conversation that leaves out `off`.
pub(crate) async fn as_caller<F: std::future::Future>(off: ContextOff, call: F) -> F::Output {
    CALLER.scope(off, call).await
}

/// A chain of parents longer than this is a loop in the files.
const MAX_CHAIN: usize = 16;

/// Per session: its parent and what it leaves out itself.
#[derive(Default)]
pub(crate) struct LeftOut(Mutex<HashMap<String, (Option<String>, ContextOff)>>);

#[derive(Debug, thiserror::Error)]
pub enum LeftOutError {
    /// It names what the loop needs.
    #[error("{0}")]
    Protected(String),
    #[error("a turn of this conversation is running: stop it or wait for it to end")]
    Running,
    #[error("{0:#}")]
    Failed(#[from] anyhow::Error),
}

impl Agent {
    /// What `session_id` may not use: its own list and every parent's (a child never holds more than its parent, agents.md 2c).
    pub(crate) fn left_out(&self, session_id: &str) -> ContextOff {
        let map = self.left_out.0.lock().unwrap();
        let mut out = ContextOff::default();
        let mut next = Some(session_id);
        for _ in 0..MAX_CHAIN {
            let Some((parent, off)) = next.and_then(|id| map.get(id)) else { break };
            out.join(off);
            next = parent.as_deref();
        }
        out
    }

    /// What `session_id` leaves out itself, without its parents' (what the owner can put back there).
    pub(crate) fn own_left_out(&self, session_id: &str) -> ContextOff {
        self.left_out.0.lock().unwrap().get(session_id).map(|(_, off)| off.clone()).unwrap_or_default()
    }

    /// Read `session_id` and its parents that are not known yet. A session that has no meta leaves nothing out; one whose meta is there
    /// and cannot be read is an error (`UNREADABLE`), kept nowhere: it is read again at the next call.
    pub(crate) async fn load_left_out(&self, session_id: &str) -> Result<(), &'static str> {
        let mut next = Some(session_id.to_string());
        for _ in 0..MAX_CHAIN {
            let Some(id) = next.take() else { break };
            let known = self.left_out.0.lock().unwrap().get(&id).map(|(parent, _)| parent.clone());
            next = match known {
                Some(parent) => parent,
                None => {
                    let meta = match self.store.meta(&id).await {
                        Ok(meta) => meta,
                        Err(e) if e.downcast_ref::<std::io::Error>().is_some_and(|e| e.kind() == std::io::ErrorKind::NotFound) => break,
                        Err(e) => {
                            tracing::warn!(session = %id, "what the conversation leaves out cannot be read: {e:#}");
                            return Err(UNREADABLE);
                        }
                    };
                    let parent = meta.parent.clone();
                    // A change made meanwhile is newer than this read.
                    self.left_out.0.lock().unwrap().entry(id).or_insert((meta.parent, meta.context_off.unwrap_or_default()));
                    parent
                }
            };
        }
        Ok(())
    }

    pub(crate) fn forget_left_out(&self, session_id: &str) {
        self.left_out.0.lock().unwrap().remove(session_id);
    }

    /// Why a call of `tool` is not run: it, or the skill it would load, is left out. Checked where the call runs.
    pub(crate) fn left_out_refusal(&self, session_id: &str, tool: &str, input: &Value) -> Option<&'static str> {
        let off = self.left_out(session_id);
        let skill = (tool == "load_skill").then(|| input.get("name").and_then(Value::as_str)).flatten();
        (off.hides_tool(tool) || skill.is_some_and(|name| off.hides_skill(name.trim()))).then_some(LEFT_OUT)
    }

    /// Why this call is not run, before anything is looked up or asked for it: the one check every way to a tool makes first (the loop,
    /// live voice before its questions, a lookup). It reads the list when it is not known yet.
    pub async fn left_out_check(&self, session_id: &str, call: &ToolCall) -> Option<&'static str> {
        if let Err(why) = self.load_left_out(session_id).await {
            return Some(why);
        }
        let input = self.tools.get(&call.name).map(|t| normalize_input(&t.contract().input_schema, call.input.clone()));
        self.left_out_refusal(session_id, &call.name, input.as_ref().unwrap_or(&call.input))
    }

    /// `left_out_refusal` for a call of the loop, as its result. It is counted like any result, so the same call made again and again
    /// meets the rule against repeats (agent-loop.md I.3).
    pub(crate) fn left_out_result(&self, session_id: &str, turn_id: &str, call: &ToolCall) -> Option<(ToolCallStatus, String)> {
        let why = self.left_out_refusal(session_id, &call.name, &call.input)?;
        Some(match self.same_call_refusal(session_id, turn_id, call, true) {
            Some(repeated) => (ToolCallStatus::NotDone, repeated),
            None => (ToolCallStatus::Denied, why.to_string()),
        })
    }

    /// The tools live voice may declare in `session_id` (voice.md section 3): none that is left out, and none at all while the list
    /// cannot be read, as every call is refused then.
    pub async fn voice_specs(&self, session_id: &str) -> Vec<ToolSpec> {
        if self.load_left_out(session_id).await.is_err() {
            return Vec::new();
        }
        let off = self.left_out(session_id);
        self.advertised_specs().into_iter().filter(|t| !off.hides_tool(&t.name)).collect()
    }

    /// Leave `more` out of a conversation too, beside what it leaves out already (a run of a scheduled task, automations.md section 1).
    pub async fn add_context_off(&self, id: &str, more: &ContextOff) -> Result<(), LeftOutError> {
        let own = self.store.meta(id).await?.context_off.unwrap_or_default().normalized();
        let mut all = own.clone();
        all.join(more);
        if all != own {
            self.set_context_off(id, &all).await?;
        }
        Ok(())
    }

    /// The owner leaves things out of a conversation, or puts them back (the daemon's route; no tool calls this). Refused for what the
    /// loop needs and while a turn runs. The kept context view and the kept declared tools start again.
    pub async fn set_context_off(&self, id: &str, off: &ContextOff) -> Result<SessionMeta, LeftOutError> {
        if let Some(why) = off.protected() {
            return Err(LeftOutError::Protected(why));
        }
        let off = off.normalized();
        self.load_left_out(id).await.map_err(anyhow::Error::msg)?;
        let state = self.state(id).await?;
        let mut meta = state.meta.lock().await;
        if state.running.lock().unwrap().is_some() {
            return Err(LeftOutError::Running);
        }
        let new = (!off.is_empty()).then(|| off.clone());
        if meta.context_off == new {
            return Ok(meta.clone());
        }
        let before = std::mem::replace(&mut meta.context_off, new);
        if let Err(e) = self.store.save_meta(&meta).await {
            meta.context_off = before;
            return Err(e.into());
        }
        self.left_out.0.lock().unwrap().insert(id.to_string(), (meta.parent.clone(), off));
        *state.context.lock().unwrap() = None;
        // A removed tool must not come back from the kept set of the prompt cache (context.md section 6.3).
        self.clear_cache_state(id);
        let meta = meta.clone();
        let _ = self.events.send(AgentEvent::SessionMetaChanged { session_id: id.into(), meta: Box::new(meta.clone()) });
        Ok(meta)
    }
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_read;
