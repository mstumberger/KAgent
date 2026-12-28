//! A project's rule at every door (routes.md section 12.12): each call is decided at execution by its tool's door (`crate::doors`).
//! `Outside` and `Screen` calls of a ruled conversation get the owner's card, allowed once only; KAgent's own data read by the file
//! tools is decided by its project; a tool with no decision does not run in a ruled conversation.

use crate::doors::{self, Door};
use crate::protocol::ToolCall;

use super::Agent;

/// A conversation is looked up through at most this many parents.
pub const MAX_PARENTS: usize = 8;

/// The rule of a conversation whose record cannot be read.
pub const UNTOLD: &str = "the project of this conversation cannot be told (its record cannot be read), so it is treated as under a rule";

/// What the door of a call says before the permission engine is asked.
pub(super) enum DoorGate {
    Pass,
    /// The owner's card, once only: its reason, and the sentence the call ends with when it is not allowed.
    Ask { reason: String, refusal: String },
    Refuse(String),
}

impl Agent {
    /// The rule of the conversation's folder in words, when it restricts anything: its own folder, else the nearest parent's. Rules
    /// that cannot be read give a sentence too, and so does a record (its own or a parent's) that cannot be read while any project has
    /// a rule: the door fails closed.
    pub async fn conversation_rule(&self, session_id: &str) -> Option<String> {
        match self.project_through_parents(session_id).await {
            Ok(project) => self.rule_of(project.as_deref()?),
            Err(()) if self.any_ruled() => Some(UNTOLD.to_string()),
            Err(()) => None,
        }
    }

    /// The folder of `session_id` or of its nearest parent that has one, at most `MAX_PARENTS` up; `Err` when a record on the way
    /// cannot be read or the chain is longer. An outside agent's calls (`agent:<token>`) have no conversation and no folder.
    async fn project_through_parents(&self, session_id: &str) -> Result<Option<String>, ()> {
        if session_id.starts_with("agent:") {
            return Ok(None);
        }
        let mut id = session_id.to_string();
        for _ in 0..=MAX_PARENTS {
            let meta = self.store.meta(&id).await.map_err(|_| ())?;
            if let Some(project) = meta.project.filter(|p| !p.trim().is_empty()) {
                return Ok(Some(project));
            }
            match meta.parent {
                Some(parent) if parent != id => id = parent,
                _ => return Ok(None),
            }
        }
        Err(())
    }

    /// Whether any project has a rule that restricts, or the rules cannot be read.
    fn any_ruled(&self) -> bool {
        self.services.as_ref().and_then(|s| s.content.read().ok().and_then(|c| c.clone())).is_some_and(|rules| rules.any_ruled())
    }

    /// The door of `call` (routes.md section 12.12). `unscoped`: a call of the live model or of an outside agent (12.11).
    pub(super) async fn door_gate(&self, session_id: &str, call: &ToolCall, unscoped: bool) -> DoorGate {
        match doors::door_of(&call.name, &call.input) {
            Some(Door::Inside | Door::Own | Door::Unbounded) => DoorGate::Pass,
            Some(Door::Files) => self.files_gate(session_id, call, unscoped),
            Some(door @ (Door::Outside(what) | Door::Screen(what))) => match self.conversation_rule(session_id).await {
                Some(rule) => {
                    let screen = matches!(door, Door::Screen(_));
                    DoorGate::Ask { reason: doors::ask_reason(&rule, &call.name, what, screen), refusal: doors::refusal(&rule, &call.name, what, screen) }
                }
                None => DoorGate::Pass,
            },
            None => match self.conversation_rule(session_id).await {
                Some(_) => DoorGate::Refuse(doors::undecided(&call.name)),
                None => DoorGate::Pass,
            },
        }
    }

    /// A file tool on KAgent's own data (12.12.4): decided by the project of what it reads, with the call's scope.
    fn files_gate(&self, session_id: &str, call: &ToolCall, unscoped: bool) -> DoorGate {
        let Some(rules) = self.services.as_ref().and_then(|s| s.content.read().ok().and_then(|c| c.clone())) else { return DoorGate::Pass };
        let Some(dirs) = rules.dirs().cloned() else { return DoorGate::Pass };
        let scope = if unscoped { None } else { rules.scope_of(session_id) };
        let search = call.name == "search_files";
        let rg = search && crate::tools::exec::which("rg");
        let own = self.worker_box(session_id).map(|b| b.root);
        for path in doors::data::paths_of(&call.name, &call.input, own.as_deref()) {
            if let Some(why) = doors::data::refusal(&rules, scope.as_ref(), &dirs, &path, search, rg) {
                return DoorGate::Refuse(why);
            }
        }
        DoorGate::Pass
    }
}
