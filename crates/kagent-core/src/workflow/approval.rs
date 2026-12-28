//! What the owner approves when a trigger is saved (triggers.md section 2, rule 4, security work): the definition of the workflow and every
//! profile a worker of it can have, each by the hash the pins of a run use. One hash over the parts decides; the parts only say what changed.

use std::collections::BTreeMap;

use super::definition::{Definition, Kind, WorkerRef};
use super::engine::Engine;
use super::pins::{hash_of, workers_of, PinnedProfile, Pins};
use super::roles::REVIEWER;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Approval {
    /// The SHA-256 of `parts`.
    pub hash: String,
    /// `workflow/<name>`, `subagent/<profile>` and `coder/<profile>` with the hash of each; an empty one: there is no such profile.
    pub parts: BTreeMap<String, String>,
}

fn part(kind: Kind, name: &str) -> String {
    let kind = match kind {
        Kind::Subagent => "subagent",
        Kind::Coder => "coder",
    };
    format!("{kind}/{name}")
}

impl Approval {
    fn of(parts: BTreeMap<String, String>) -> Self {
        Self { hash: hash_of(&parts), parts }
    }

    /// Why this is not what was approved with the parts `approved`: it names the workflow or the profile that changed.
    pub fn changed_since(&self, approved: &BTreeMap<String, String>) -> String {
        if approved.is_empty() {
            return "the approval of this trigger does not cover the profiles of its workers: open it and save it again".into();
        }
        let changed: Vec<String> = self
            .parts
            .iter()
            .filter(|(k, hash)| approved.get(*k).is_some_and(|old| old != *hash))
            .map(|(k, _)| match k.split_once('/') {
                Some(("subagent", name)) => format!("the profile '{name}'"),
                Some(("coder", name)) => format!("the coding agent profile '{name}'"),
                _ => "the workflow".into(),
            })
            .rev()
            .collect();
        let what = if changed.is_empty() { "the workflow or a profile of it".into() } else { changed.join(" and ") };
        format!("{what} changed since you approved this trigger: open it and save it again")
    }

    /// Whether a run with these pins runs with what was hashed here.
    pub(super) fn covers(&self, pins: &Pins) -> bool {
        pins.profiles.iter().all(|p| self.parts.get(&part(p.kind, &p.name)) == Some(&p.hash))
    }
}

impl Engine {
    /// `def` and the profiles of its workers as they are now.
    pub fn approval(&self, def: &Definition) -> Approval {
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
        Approval::of(profiles.chain([(format!("workflow/{}", def.name), hash_of(def))]).collect())
    }
}
