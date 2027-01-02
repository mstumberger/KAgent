//! A `skill` node (flows.md section 3.6): a worker that also has the text of one skill of the library, whatever its profile may load. The text is
//! the library's, read when the worker starts; the definition holds the name.

use std::path::PathBuf;
use std::sync::Arc;

use super::definition::FlowDefinition;
use super::state::FlowRun;
use crate::workflow::engine::Engine;
use crate::workflow::pins::hash_of;

/// A skill that can be used now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FlowSkill {
    pub body: String,
    /// Its folder: the files in it are part of what is approved.
    pub dir: Option<PathBuf>,
    /// The project it carries (skills.md section 13): it is there only for a run in that project.
    pub project: Option<String>,
}

/// The skill a name stands for, when the library has it and it is switched on.
pub type SkillLookup = Arc<dyn Fn(&str) -> Option<FlowSkill> + Send + Sync>;

/// The hash of a skill, its text and the files of its folder. `None`: nobody can say what the files are (`folder_hash`).
fn part(skill: &FlowSkill) -> Option<String> {
    let files = match &skill.dir {
        Some(dir) => crate::skills::files::folder_hash(dir)?,
        None => String::new(),
    };
    Some(hash_of(&(&skill.body, files)))
}

fn folder(path: &str) -> std::path::PathBuf {
    crate::content_rule::canonical(path)
}

impl Engine {
    pub fn set_skills(&self, skills: SkillLookup) {
        *self.skills.lock().unwrap() = Some(skills);
    }

    /// The skill `name` for a run in `project` (`None`: the definition is saved, and no project is known yet).
    pub fn flow_skill(&self, name: &str, project: Option<&str>) -> Option<FlowSkill> {
        let lookup = self.skills.lock().unwrap().clone()?;
        let skill = lookup(name)?;
        let here = match (&skill.project, project) {
            (Some(own), Some(project)) => folder(own) == folder(project),
            _ => true,
        };
        here.then_some(skill)
    }

    /// The skills of `def` as they are now, by the keys of an approval. One that is gone, or whose files nobody can
    /// vouch for, has no hash, so nothing matches it.
    pub(super) fn skill_parts(&self, def: &FlowDefinition) -> Vec<(String, String)> {
        def.nodes.iter().filter_map(|n| n.skill()).map(|s| (format!("skill/{s}"), self.flow_skill(s, None).as_ref().and_then(part).unwrap_or_default())).collect()
    }

    /// The node of a skill that is not there for a run in `project`, as a sentence.
    pub(super) fn skill_gone(&self, def: &FlowDefinition, project: &str) -> Option<String> {
        def.nodes.iter().find_map(|n| n.skill().filter(|s| self.flow_skill(s, Some(project)).is_none()).map(|s| format!("node `{}`: there is no skill `{s}`", n.id())))
    }

    /// The text of `name` as the worker gets it. `Ok(Err(why))`: it, or a file of its folder, is not what the run was
    /// started with, and the owner is asked first.
    pub(super) fn skill_now(&self, flow: &FlowRun, name: &str, project: &str) -> Result<Result<String, String>, String> {
        let skill = self.flow_skill(name, Some(project)).ok_or_else(|| format!("the skill `{name}` is not there any more"))?;
        if let Some(parts) = flow.approved.as_ref().filter(|_| !flow.may_ask()) {
            match part(&skill) {
                None => return Ok(Err(format!("the files of the skill `{name}` are too many, too large or cannot be read, so nobody can say that they are the ones this flow was started with"))),
                now if now.as_ref() != parts.get(&format!("skill/{name}")) => return Ok(Err(format!("the skill `{name}` or a file of it is not the one this flow was started with"))),
                _ => {}
            }
        }
        Ok(Ok(text(name, &skill.body)))
    }
}

/// The part of a worker's instructions that is the skill.
fn text(name: &str, body: &str) -> String {
    format!("This step follows the skill `{name}` of the owner's library:\n\n{}", body.trim())
}
