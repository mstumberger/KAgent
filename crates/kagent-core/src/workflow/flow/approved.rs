//! What the owner approves when a trigger starts a flow, and what a schedule or a chat with nobody there starts (flows.md section 3.3, security work): the parts of `workflow::approval` for everything
//! the flow's nodes use, and the same parts again when a node uses one later.

use std::collections::BTreeMap;

use super::definition::{FlowDefinition, Node};
use crate::workflow::approval::Approval;
use crate::workflow::definition::Definition;
use crate::workflow::engine::Engine;
use crate::workflow::pins::{hash_of, Pins};

impl Engine {
    /// The hash of `def` and everything its nodes use, as it is now.
    pub fn flow_hash(&self, def: &FlowDefinition) -> String {
        hash_of(&self.flow_parts(def))
    }

    /// `def`, everything its nodes use, the sandbox policy of `project` and the push setting as they are now.
    pub fn flow_approval(&self, def: &FlowDefinition, project: &str) -> Approval {
        self.with_settings(self.flow_parts(def), project)
    }

    pub(super) fn flow_parts(&self, def: &FlowDefinition) -> BTreeMap<String, String> {
        // The profiles of its workers, by the code of a workflow; the definition made for the run is not what the owner reads.
        let mut parts = self.workflow_parts(&def.as_run_definition());
        parts.remove(&format!("workflow/{}", def.name));
        parts.insert(format!("flow/{}", def.name), hash_of(def));
        parts.extend(self.skill_parts(def));
        for n in &def.nodes {
            if let Node::Workflow { workflow, .. } = n {
                match (self.definitions)(workflow) {
                    Ok(d) => parts.extend(self.workflow_parts(&d)),
                    // None of it is approved: the definition's own check says that it is gone.
                    Err(_) => drop(parts.insert(format!("workflow/{workflow}"), String::new())),
                }
            }
        }
        parts
    }

    /// Why `def`, which a node of a flow is about to start with `pins`, is not what the flow was approved or started with.
    pub(in crate::workflow) fn changed_in_flow(&self, def: &Definition, pins: &Pins, approved: &BTreeMap<String, String>) -> Option<String> {
        let now = self.workflow_parts(def);
        let same = now.iter().all(|(k, hash)| approved.get(k) == Some(hash));
        let pinned = Approval { parts: now, ..Default::default() }.covers(pins);
        (!same || !pinned).then(|| format!("the workflow {} or a profile of it is not the one this flow was started with", super::check::shown(&def.name)))
    }
}
