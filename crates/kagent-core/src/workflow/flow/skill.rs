//! A `skill` node (flows.md section 3.6): a worker that also has the text of one skill of the library, whatever its profile may load. The text is
//! the library's, read when the worker starts; the definition holds the name.

use std::sync::Arc;

use super::definition::FlowDefinition;
use super::state::FlowRun;
use crate::workflow::engine::Engine;
use crate::workflow::pins::hash_of;

/// A skill that can be used now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FlowSkill {
    pub body: String,
    /// The project it carries (skills.md section 13): it is there only for a run in that project.
    pub project: Option<String>,
}

/// The skill a name stands for, when the library has it and it is switched on.
pub type SkillLookup = Arc<dyn Fn(&str) -> Option<FlowSkill> + Send + Sync>;

fn folder(path: &str) -> std::path::PathBuf {
    crate::content_rule::canonical(path)
}

impl Engine {
    pub fn set_skills(&self, skills: SkillLookup) {
        *self.skills.lock().unwrap() = Some(skills);
    }

    /// The text of the skill `name` for a run in `project` (`None`: the definition is saved, and no project is known yet).
    pub fn flow_skill(&self, name: &str, project: Option<&str>) -> Option<String> {
        let lookup = self.skills.lock().unwrap().clone()?;
        let skill = lookup(name)?;
        let here = match (&skill.project, project) {
            (Some(own), Some(project)) => folder(own) == folder(project),
            _ => true,
        };
        here.then_some(skill.body)
    }

    /// The skills of `def` as they are now, by the keys of an approval. One that is gone has no hash, so nothing matches it.
    pub(super) fn skill_parts(&self, def: &FlowDefinition) -> Vec<(String, String)> {
        def.nodes.iter().filter_map(|n| n.skill()).map(|s| (format!("skill/{s}"), self.flow_skill(s, None).map(|body| hash_of(&body)).unwrap_or_default())).collect()
    }

    /// The node of a skill that is not there for a run in `project`, as a sentence.
    pub(super) fn skill_gone(&self, def: &FlowDefinition, project: &str) -> Option<String> {
        def.nodes.iter().find_map(|n| n.skill().filter(|s| self.flow_skill(s, Some(project)).is_none()).map(|s| format!("node `{}`: there is no skill `{s}`", n.id())))
    }

    /// The text of `name` as the worker gets it. `Ok(Err(why))`: it changed since the run was approved, and the owner is asked first.
    pub(super) fn skill_now(&self, flow: &FlowRun, name: &str, project: &str) -> Result<Result<String, String>, String> {
        let body = self.flow_skill(name, Some(project)).ok_or_else(|| format!("the skill `{name}` is not there any more"))?;
        let changed = !flow.may_ask() && flow.approved.as_ref().is_some_and(|parts| parts.get(&format!("skill/{name}")) != Some(&hash_of(&body)));
        Ok(if changed { Err(format!("the skill `{name}` changed since you approved the start of this flow")) } else { Ok(text(name, &body)) })
    }
}

/// The part of a worker's instructions that is the skill.
fn text(name: &str, body: &str) -> String {
    format!("This step follows the skill `{name}` of the owner's library:\n\n{}", body.trim())
}
