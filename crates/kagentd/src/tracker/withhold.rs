//! What the `time` tool keeps from a turn (routes.md section 12.12.6): a work block whose folder's project the turn may not receive is
//! counted, but its project name, its ticket key and its evidence are not given; the text says only that something was withheld.

use std::collections::BTreeSet;
use std::sync::Arc;

use kagent_core::content_rule::ContentRules;
use serde_json::Value;

/// The name the withheld part is given in every list.
pub const WITHHELD: &str = "withheld by a project's rule";

/// The decision for one call: the rules and the session of the call; none (a test, the owner's page): nothing is withheld.
#[derive(Default)]
pub struct Withhold {
    call: Option<(Arc<ContentRules>, String)>,
}

impl Withhold {
    pub fn of(rules: Option<Arc<ContentRules>>, session: &str) -> Self {
        Self { call: rules.map(|r| (r, session.to_string())) }
    }

    /// Whether the content of the project at `folder` may be named to the call. A block with no folder carries no project.
    pub fn folder_ok(&self, folder: &str) -> bool {
        match &self.call {
            Some((rules, session)) if !folder.trim().is_empty() => rules.may_receive_in(session, Some(folder)),
            _ => true,
        }
    }

    /// Whether what cannot be placed in a block (so its project cannot be told) may be given: only when every ruled project allows it.
    pub fn unplaced_ok(&self) -> bool {
        match &self.call {
            Some((rules, session)) => rules.may_receive_all(rules.scope_for_call(session).as_ref()),
            None => true,
        }
    }

    /// Whether a work block (as `Tracker::day_blocks` gives it) is withheld.
    pub fn block_hidden(&self, block: &Value) -> bool {
        !self.folder_ok(block["folder"].as_str().unwrap_or(""))
    }

    /// The ticket keys worked on in a withheld block of `blocks`: withheld wherever they appear.
    pub fn keys(&self, blocks: &[Value]) -> BTreeSet<String> {
        blocks.iter().filter(|b| self.block_hidden(b)).filter_map(|b| b["ticket"].as_str().map(str::to_string)).collect()
    }
}
