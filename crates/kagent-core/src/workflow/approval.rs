//! What the owner approves when a trigger is saved (triggers.md section 2, rule 4, security work): the definition of the workflow, every
//! profile a worker of it can have, each by the hash the pins of a run use, the project's sandbox policy and the push setting. One hash over
//! the parts decides; the parts only say what changed. The permission mode is compared apart (`wider`): a narrower one is no change.

use std::collections::BTreeMap;

use super::definition::{Definition, Kind, WorkerRef};
use super::engine::Engine;
use super::pins::{hash_of, workers_of, PinnedProfile, Pins};
use super::roles::REVIEWER;
use crate::permission::PermissionMode;

const SANDBOX: &str = "setting/sandbox";
const PUSH: &str = "setting/push";

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Approval {
    /// The SHA-256 of `parts`.
    pub hash: String,
    /// `workflow/<name>`, `flow/<name>` of a graph flow, `subagent/<profile>`, `coder/<profile>` and the two settings with the hash of each; an empty one: there is no such
    /// profile.
    pub parts: BTreeMap<String, String>,
    /// The hash of the workflow and its profiles alone (`Engine::workflow_hash`): what the owner's page showed.
    pub shown: String,
}

/// Why the permission mode of today does not fit an approval given under `approved`: it allows more.
pub fn wider(now: PermissionMode, approved: PermissionMode) -> Option<String> {
    let word = |m: PermissionMode| serde_json::to_value(m).ok().and_then(|v| v.as_str().map(str::to_string)).unwrap_or_default();
    (now > approved).then(|| format!("the permission mode is '{}' now, wider than '{}' when you approved this trigger: open it and save it again, or narrow the mode", word(now), word(approved)))
}

fn part(kind: Kind, name: &str) -> String {
    let kind = match kind {
        Kind::Subagent => "subagent",
        Kind::Coder => "coder",
    };
    format!("{kind}/{name}")
}

impl Approval {
    /// Why this is not what was approved with the parts `approved`: it names the workflow or the profile that changed.
    pub fn changed_since(&self, approved: &BTreeMap<String, String>) -> String {
        if approved.is_empty() {
            return "the approval of this trigger does not cover the profiles of its workers: open it and save it again".into();
        }
        if [SANDBOX, PUSH].iter().any(|k| !approved.contains_key(*k)) {
            return "the approval of this trigger does not cover the project's sandbox and the push setting: open it and save it again".into();
        }
        let flow = self.parts.keys().any(|k| k.starts_with("flow/"));
        let changed: Vec<String> = self
            .parts
            .iter()
            .filter(|(k, hash)| approved.get(*k).is_some_and(|old| old != *hash))
            .map(|(k, _)| match k.split_once('/') {
                Some(("subagent", name)) => format!("the profile '{name}'"),
                Some(("coder", name)) => format!("the coding agent profile '{name}'"),
                _ if k == SANDBOX => "the project's sandbox settings".into(),
                _ if k == PUSH => "the push setting".into(),
                Some(("workflow", name)) if flow => format!("the workflow '{name}'"),
                Some(("flow", _)) => "the flow".into(),
                _ => "the workflow".into(),
            })
            .rev()
            .collect();
        let what = if changed.is_empty() { format!("the {} or a profile of it", if flow { "flow" } else { "workflow" }) } else { changed.join(" and ") };
        format!("{what} changed since you approved this trigger: open it and save it again")
    }

    /// Whether a run with these pins runs with what was hashed here.
    pub(super) fn covers(&self, pins: &Pins) -> bool {
        pins.profiles.iter().all(|p| self.parts.get(&part(p.kind, &p.name)) == Some(&p.hash))
    }
}

impl Engine {
    /// The hash of `def` and the profiles of its workers as they are now.
    pub fn workflow_hash(&self, def: &Definition) -> String {
        hash_of(&self.workflow_parts(def))
    }

    /// `def`, the profiles of its workers, the sandbox policy of `project` and the push setting as they are now.
    pub fn approval(&self, def: &Definition, project: &str) -> Approval {
        self.with_settings(self.workflow_parts(def), project)
    }

    pub(super) fn with_settings(&self, mut parts: BTreeMap<String, String>, project: &str) -> Approval {
        let shown = hash_of(&parts);
        // The path the run will have: the policies are kept under it.
        let project = std::fs::canonicalize(project).map_or_else(|_| project.to_string(), |p| p.to_string_lossy().to_string());
        let sandbox = self.approvals().map(|s| s.effective(&project).policy).map(|p| (p.mode, p.worker_network, p.coder_sandbox, p.grants, p.network));
        parts.insert(SANDBOX.into(), hash_of(&sandbox));
        parts.insert(PUSH.into(), hash_of(&self.config().push));
        Approval { hash: hash_of(&parts), parts, shown }
    }

    pub(super) fn workflow_parts(&self, def: &Definition) -> BTreeMap<String, String> {
        let mut workers = workers_of(def);
        // Who a team's members review with (`review_worker`), whether or not its program is there now: a missing one is no change.
        for m in &def.team {
            workers.push(match m.worker.kind {
                Kind::Subagent => WorkerRef { kind: Kind::Subagent, profile: REVIEWER.into() },
                Kind::Coder => match self.agent.coder_profile(&m.worker.profile) {
                    Some(own) => WorkerRef { kind: Kind::Coder, profile: format!("{}-plan", own.tool.id()) },
                    None => continue,
                },
            });
        }
        let profiles = workers.iter().map(|w| {
            let pin = match w.kind {
                Kind::Subagent => PinnedProfile::of_subagent(&w.profile, (self.profiles)(&w.profile).as_ref()),
                Kind::Coder => PinnedProfile::of_coder(&w.profile, self.agent.coder_profile(&w.profile).as_ref()),
            };
            (part(w.kind, &w.profile), pin.hash)
        });
        profiles.chain([(format!("workflow/{}", def.name), hash_of(def))]).collect()
    }
}
