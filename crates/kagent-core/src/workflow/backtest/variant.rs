//! What a backtest changes (workflows.md section 32.3): the model and the profile of the implementer and of the reviewer. Nothing else: a
//! replay uses the recorded plan, so the planner is named only to be refused.

use serde::{Deserialize, Serialize};

use super::super::definition::{Definition, Do, Kind, Role};
use super::super::pins::Pins;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct RoleNames {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub implementer: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reviewer: Option<String>,
    /// Refused: it is read so that the refusal can say why.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub planner: Option<String>,
}

impl RoleNames {
    fn of(&self, role: Role) -> Option<&str> {
        match role {
            Role::Implementer => self.implementer.as_deref(),
            Role::Reviewer => self.reviewer.as_deref(),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct Variant {
    /// Model refs, a route included.
    pub models: RoleNames,
    /// Names of worker profiles that exist.
    pub profiles: RoleNames,
}

const ROLES: [Role; 2] = [Role::Implementer, Role::Reviewer];

impl Variant {
    pub fn check(&self) -> Result<(), String> {
        if self.models.planner.is_some() || self.profiles.planner.is_some() {
            return Err("a variant cannot change the planner: a replay uses the recorded plan".into());
        }
        let named: Vec<&str> = [&self.models, &self.profiles].iter().flat_map(|n| ROLES.iter().filter_map(|r| n.of(*r))).collect();
        if named.is_empty() {
            return Err("the variant changes nothing: name another model or profile for the implementer or the reviewer".into());
        }
        if named.iter().any(|n| n.trim().is_empty() || n.trim() != *n) {
            return Err("a variant's model or profile is a name, without spaces around it".into());
        }
        Ok(())
    }

    fn changes(&self, role: Role) -> bool {
        self.models.of(role).is_some() || self.profiles.of(role).is_some()
    }

    /// The recorded definition with the variant applied and without what a replay never does: push and pull request steps.
    /// `known` says whether a profile of a kind exists.
    pub(in crate::workflow) fn apply(&self, recorded: &Definition, known: &dyn Fn(Kind, &str) -> bool) -> Result<Definition, String> {
        self.check()?;
        let mut def = recorded.clone();
        def.steps.retain(|s| !matches!(s.r#do, Some(Do::Push | Do::PullRequest)));
        for role in ROLES.into_iter().filter(|r| self.changes(*r)) {
            let word = role.word();
            if recorded.has_team() {
                return Err(format!("the team decides who is the {word}: a variant cannot change it (workflows.md section 26.1)"));
            }
            let step = def.steps.iter_mut().find(|s| s.role == role && s.worker.is_some()).ok_or_else(|| format!("the workflow {} has no {word} step with a worker", recorded.name))?;
            if let (Some(name), Some(worker)) = (self.profiles.of(role), step.worker.as_mut()) {
                let other = if worker.kind == Kind::Subagent { Kind::Coder } else { Kind::Subagent };
                worker.kind = [worker.kind, other].into_iter().find(|k| known(*k, name)).ok_or_else(|| format!("no profile '{name}'"))?;
                worker.profile = name.to_string();
                // One profile for every class of task (section 19.2).
                step.hard = None;
            }
            if let Some(model) = self.models.of(role) {
                step.model = Some(model.to_string());
                if let Some(hard) = step.hard.as_mut() {
                    hard.model = Some(model.to_string());
                }
            }
        }
        Ok(def)
    }

    /// The pins of a replay: the source's record for what the variant does not change, today's for what it does (`fresh`: the pins of
    /// the replay's definition as it is now).
    pub(in crate::workflow) fn pins(&self, source: &Pins, mut fresh: Pins) -> Pins {
        for p in fresh.profiles.iter_mut() {
            if let Some(recorded) = source.profile(p.kind, &p.name) {
                *p = recorded.clone();
            }
        }
        for m in fresh.models.iter_mut() {
            let changed = ROLES.into_iter().any(|r| self.changes(r) && m.who.strip_suffix(" (hard)").unwrap_or(&m.who) == r.word());
            if let Some(recorded) = source.models.iter().find(|s| s.who == m.who).filter(|_| !changed) {
                *m = recorded.clone();
            }
        }
        fresh
    }
}
