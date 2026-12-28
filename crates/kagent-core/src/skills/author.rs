//! The `skill_save` and `skill_delete` tools (tools.md section 17; skills.md sections
//! 5 and 10). What is checked before anything is written, and the writing itself, is
//! `plan.rs`, which the skills API uses too.

use std::path::PathBuf;
use std::sync::{Arc, RwLock};

use async_trait::async_trait;
use serde::Deserialize;
use serde_json::{json, Value};

use crate::tool::{CallAssessment, Risk, SideEffect, Tool, ToolContext, ToolContract, ToolOutput};
use crate::tools::parse;

use super::file;
use super::library::SkillLibrary;

mod plan;
pub use plan::{plan_delete, plan_save, remove_skill, write_skill, DeletePlan, OnChange, SavePlan, MAX_SAVE_BODY_BYTES, RESERVED};

/// Body lines on an approval card.
const PREVIEW_LINES: usize = 30;
/// Files of a skill on an approval card.
const PREVIEW_FILES: usize = 20;

#[derive(Deserialize, Default)]
#[serde(default)]
struct SaveArgs {
    name: String,
    description: String,
    when_to_use: String,
    /// One text, or its lines (tools.md section 17): small models get an array of
    /// lines right where a long Markdown text inside JSON goes wrong.
    #[serde(deserialize_with = "text_or_lines")]
    body: String,
}

fn text_or_lines<'de, D: serde::Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    use serde::de::Error;
    match Value::deserialize(d)? {
        Value::String(text) => Ok(text),
        Value::Null => Ok(String::new()),
        Value::Array(items) => items
            .into_iter()
            .map(|item| item.as_str().map(str::to_string).ok_or_else(|| D::Error::custom("body: every line must be text")))
            .collect::<Result<Vec<_>, _>>()
            .map(|lines| lines.join("\n")),
        other => Err(D::Error::custom(format!("body: expected text or an array of lines, got {other}"))),
    }
}

/// The card (tools.md section 17): what happens, then the name, the description and the
/// first lines of the body.
fn save_preview(plan: &SavePlan, args: &SaveArgs) -> String {
    let mut out = format!("{} skill '{}'\ndescription: {}\n", if plan.overwrite { "Replace the" } else { "New" }, plan.name, one_line(&args.description));
    if !args.when_to_use.trim().is_empty() {
        out.push_str(&format!("when_to_use: {}\n", one_line(&args.when_to_use)));
    }
    out.push('\n');
    let mut lines = args.body.trim_end().lines();
    for line in lines.by_ref().take(PREVIEW_LINES) {
        out.push_str(line);
        out.push('\n');
    }
    let more = lines.count();
    if more > 0 {
        out.push_str(&format!("... {more} more lines\n"));
    }
    out
}

fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// `skill_save`: a skill for the merged library, written into the owner's root.
pub struct SkillSave {
    contract: ToolContract,
    library: Arc<RwLock<SkillLibrary>>,
    user_root: PathBuf,
    on_change: OnChange,
    /// The project rules (skills.md section 13): the save records the turn's project; the daemon always attaches them.
    guard: Option<super::SkillGuard>,
}

/// Why a save of `name` in the turn of project `turn` may not overwrite the skill there (skills.md section 13): it carries another
/// project (none counts as another), so the agent could change or clear it. `Err`: the record cannot be read.
fn other_project(guard: &super::SkillGuard, name: &str, overwrite: bool, turn: Option<&str>) -> Option<String> {
    if !overwrite {
        return None;
    }
    match guard.projects.project(name) {
        Ok(existing) if existing.as_deref() == turn => None,
        Ok(_) => Some(format!("a skill named '{name}' exists and belongs to another project: choose another name")),
        Err(e) => Some(format!("the projects of the skills cannot be read ({e}); nothing is saved")),
    }
}

impl SkillSave {
    pub fn new(library: Arc<RwLock<SkillLibrary>>, user_root: impl Into<PathBuf>, on_change: OnChange) -> Self {
        Self {
            contract: ToolContract::read_only(
                "skill_save",
                "Save a skill: instructions KAgent loads later with load_skill when the description matches a \
                 request. Use it when the owner asks to remember how something was done, or agrees to your offer \
                 to save a fix that is likely to recur. name: lowercase words joined by hyphens. description: \
                 the requests it is for, as trigger words. Never write secrets or machine-specific paths into a \
                 skill. Replaces a skill of the owner with the same name; the skills KAgent ships with are never \
                 touched.",
                json!({"type":"object","required":["name","description","body"],"properties":{
                    "name":{"type":"string","description":"^[a-z0-9][a-z0-9-]{0,63}$, the folder name"},
                    "description":{"type":"string","description":"what it is for and when to use it, at most 1024 characters"},
                    "when_to_use":{"type":"string","description":"optional: the cases the description cannot hold"},
                    "body":{"description":"the instructions as Markdown, one line per item: the steps, naming the tools, and what a good answer looks like; at most 64 KB","anyOf":[{"type":"string"},{"type":"array","items":{"type":"string"}}]}
                }}),
            )
            .mutating(SideEffect::Workspace, Risk::Low),
            library,
            user_root: user_root.into(),
            on_change,
            guard: None,
        }
    }

    pub fn with_guard(mut self, guard: super::SkillGuard) -> Self {
        self.guard = Some(guard);
        self
    }

    /// The refusal of the project rules for this plan, if any.
    fn refusal(&self, plan: &SavePlan) -> Option<String> {
        other_project(self.guard.as_ref()?, &plan.name, plan.overwrite, super::projects::turn_project().as_deref())
    }
}

#[async_trait]
impl Tool for SkillSave {
    fn contract(&self) -> &ToolContract {
        &self.contract
    }

    fn assess(&self, input: &Value) -> CallAssessment {
        let name = input.get("name").and_then(Value::as_str).unwrap_or("?");
        let summary = format!("save skill {name}");
        // New instructions, on at once: what `POST /api/skills` does (remote.md section 9.2).
        CallAssessment::from_contract(&self.contract, summary.clone(), summary).widening()
    }

    async fn preview(&self, input: &Value, _ctx: &ToolContext) -> Option<String> {
        let args: SaveArgs = serde_json::from_value(input.clone()).ok()?;
        let library = self.library.read().ok()?;
        Some(match plan_save(&library, &self.user_root, &args.name, &args.description, &args.body) {
            Ok(plan) => match self.refusal(&plan) {
                Some(reason) => format!("Not possible: {reason}"),
                None => save_preview(&plan, &args),
            },
            Err(reason) => format!("Not possible: {reason}"),
        })
    }

    async fn call(&self, input: Value, _ctx: ToolContext) -> anyhow::Result<ToolOutput> {
        let args: SaveArgs = parse(input)?;
        let plan = {
            let library = self.library.read().map_err(|_| anyhow::anyhow!("skills library lock poisoned"))?;
            match plan_save(&library, &self.user_root, &args.name, &args.description, &args.body) {
                Ok(plan) => plan,
                Err(reason) => return Ok(ToolOutput::error(reason)),
            }
        };
        if let Some(reason) = self.refusal(&plan) {
            return Ok(ToolOutput::error(reason));
        }
        // The project is recorded before the text is written: the skill is never in a prompt without it (skills.md section 13).
        if let Some(guard) = &self.guard {
            if let Err(e) = guard.projects.set(&plan.name, super::projects::turn_project().as_deref()) {
                return Ok(ToolOutput::error(format!("the projects of the skills cannot be written ({e}); nothing is saved")));
            }
        }
        let text = file::render(&plan.name, &args.description, &args.when_to_use, &args.body);
        let path = write_skill(&plan, &text).await.map_err(|e| anyhow::anyhow!("cannot write {}/SKILL.md: {e}", plan.dir.display()))?;
        (self.on_change)();
        // How it is used, because the model otherwise invents a command for it.
        let mut out = format!(
            "Saved skill '{}' to {} ({}). The agent loads it later with load_skill, or the owner starts a message with /{}.",
            plan.name,
            path.display(),
            if plan.overwrite { "replaced the skill that was there" } else { "new skill" },
            plan.name
        );
        if let Some(source) = plan.shadows {
            out.push_str(&format!(" It hides the {} skill of the same name.", source.label()));
        }
        if plan.disabled {
            out.push_str(" It is switched off in settings (skills.disabled), so it is not in the prompt until the owner enables it in Settings -> Skills.");
        }
        if args.description.trim().is_empty() {
            out.push_str(" It has no description: the agent can only pick it by its name.");
        }
        Ok(ToolOutput::ok(out))
    }
}

#[derive(Deserialize, Default)]
struct NameArgs {
    name: String,
}

/// `skill_delete`: removes a skill of the owner.
pub struct SkillDelete {
    contract: ToolContract,
    library: Arc<RwLock<SkillLibrary>>,
    user_root: PathBuf,
    on_change: OnChange,
    /// The project rules (skills.md section 13): a skill the turn may not receive is an unknown name here.
    guard: Option<super::SkillGuard>,
}

impl SkillDelete {
    pub fn new(library: Arc<RwLock<SkillLibrary>>, user_root: impl Into<PathBuf>, on_change: OnChange) -> Self {
        Self {
            contract: ToolContract::read_only(
                "skill_delete",
                "Delete a skill the owner or the agent wrote, by name, with its folder. The skills KAgent ships \
                 with cannot be deleted (switch them off instead). The owner approves each delete.",
                json!({"type":"object","required":["name"],"properties":{"name":{"type":"string"}}}),
            )
            .mutating(SideEffect::Workspace, Risk::Low),
            library,
            user_root: user_root.into(),
            on_change,
            guard: None,
        }
    }

    pub fn with_guard(mut self, guard: super::SkillGuard) -> Self {
        self.guard = Some(guard);
        self
    }

    /// `plan_delete`, where a skill the turn of `session_id` may not receive answers exactly as an unknown one.
    fn plan(&self, library: &SkillLibrary, name: &str, session_id: &str) -> Result<DeletePlan, String> {
        let hidden = self.guard.as_ref().is_some_and(|g| library.get(name.trim()).is_some_and(|e| !g.allows_in(e, session_id)));
        if hidden {
            return Err(format!("unknown skill '{}'", name.trim()));
        }
        plan_delete(library, &self.user_root, name, false)
    }
}

#[async_trait]
impl Tool for SkillDelete {
    fn contract(&self) -> &ToolContract {
        &self.contract
    }

    fn assess(&self, input: &Value) -> CallAssessment {
        let name = input.get("name").and_then(Value::as_str).unwrap_or("?");
        let summary = format!("delete skill {name}");
        CallAssessment::from_contract(&self.contract, summary.clone(), summary)
    }

    async fn preview(&self, input: &Value, ctx: &ToolContext) -> Option<String> {
        let args: NameArgs = serde_json::from_value(input.clone()).ok()?;
        let library = self.library.read().ok()?;
        Some(match self.plan(&library, &args.name, &ctx.session_id) {
            Ok(plan) if plan.link => format!("Remove the link {}", plan.dir.display()),
            Ok(plan) => {
                let mut out = format!("Delete skill '{}' and its folder {}:", plan.name, plan.dir.display());
                for (file, len) in plan.files.iter().take(PREVIEW_FILES) {
                    out.push_str(&format!("\n  {file} ({len} bytes)"));
                }
                if plan.files.len() > PREVIEW_FILES {
                    out.push_str(&format!("\n  ... {} more", plan.files.len() - PREVIEW_FILES));
                }
                out
            }
            Err(reason) => format!("Not possible: {reason}"),
        })
    }

    async fn call(&self, input: Value, ctx: ToolContext) -> anyhow::Result<ToolOutput> {
        let args: NameArgs = parse(input)?;
        let plan = {
            let library = self.library.read().map_err(|_| anyhow::anyhow!("skills library lock poisoned"))?;
            match self.plan(&library, &args.name, &ctx.session_id) {
                Ok(plan) => plan,
                Err(reason) => return Ok(ToolOutput::error(reason)),
            }
        };
        remove_skill(&plan).await.map_err(|e| anyhow::anyhow!("cannot remove {}: {e}", plan.dir.display()))?;
        // Its project goes with its text: a later skill of that name is a new one.
        if let Some(guard) = &self.guard {
            if let Err(e) = guard.projects.set(&plan.name, None) {
                tracing::warn!("the project of skill {} stays recorded: {e}", plan.name);
            }
        }
        (self.on_change)();
        let mut out = format!("Deleted skill '{}' ({}).", plan.name, plan.dir.display());
        if let Some(source) = plan.unshadows {
            out.push_str(&format!(" The {} skill of that name is in use again.", source.label()));
        }
        Ok(ToolOutput::ok(out))
    }
}

#[cfg(test)]
mod tests;
