//! Recipes (media.md section 8.5): a named way to make one kind of media, kept as a skill whose body holds a fenced `recipe` block of JSON.
//! This file is the format: the parse, the checks, the plain-text fill of the template and the text of the skill the page writes. The skill
//! files themselves are the skills library's (`skills.md`); nothing here reads or writes a file.

use std::collections::BTreeMap;

use kagent_providers::images::SIZES;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

/// The info string of the fenced block.
pub const BLOCK: &str = "recipe";
pub const MAX_TEMPLATE_CHARS: usize = 4000;
pub const MAX_VARIABLES: usize = 8;
pub const MAX_DEFAULT_CHARS: usize = 200;
pub const MAX_VALUE_CHARS: usize = 1000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RecipeTool {
    CreateImage,
    CreateAudio,
}

impl RecipeTool {
    pub fn name(self) -> &'static str {
        match self {
            Self::CreateImage => "create_image",
            Self::CreateAudio => "create_audio",
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RecipeSettings {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub n: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub voice: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Variable {
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub required: bool,
    #[serde(default)]
    pub default: String,
}

/// The recipe. It carries no price and no currency, and an unknown key is an error: what a call costs is the model's.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Recipe {
    pub tool: RecipeTool,
    /// A model reference for `create_image`; empty: the `imageModel` setting.
    #[serde(default)]
    pub model: String,
    #[serde(default)]
    pub settings: RecipeSettings,
    pub template: String,
    #[serde(default)]
    pub variables: Vec<Variable>,
}

/// The JSON of the first (and only) fenced `recipe` block of a skill body; `Ok(None)` when there is none.
pub fn extract(body: &str) -> Result<Option<String>, String> {
    let mut found: Option<String> = None;
    let mut inside: Option<Vec<&str>> = None;
    for line in body.lines() {
        let t = line.trim_end();
        match &mut inside {
            None if t == format!("```{BLOCK}") => inside = Some(Vec::new()),
            Some(lines) if t == "```" => {
                if found.is_some() {
                    return Err("the skill has two recipe blocks; keep one".into());
                }
                found = Some(lines.join("\n"));
                inside = None;
            }
            Some(lines) => lines.push(line),
            None => {}
        }
    }
    if inside.is_some() {
        return Err("the recipe block is not closed with ```".into());
    }
    Ok(found)
}

/// The recipe of a skill body: `Ok(None)` for an ordinary skill, `Err(problem)` for a block that is wrong.
pub fn parse(body: &str) -> Result<Option<Recipe>, String> {
    let Some(json) = extract(body)? else { return Ok(None) };
    let recipe: Recipe = serde_json::from_str(&json).map_err(|e| format!("the recipe block is not valid: {e}"))?;
    recipe.validate()?;
    Ok(Some(recipe))
}

fn valid_var(name: &str) -> bool {
    let b = name.as_bytes();
    matches!(b.first(), Some(c) if c.is_ascii_lowercase()) && b.len() <= 32 && b.iter().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == b'_')
}

/// The places of a template, in order: `{{name}}` with a valid name. Any other `{{` or `}}` is an error.
fn places(template: &str) -> Result<Vec<(usize, usize, &str)>, String> {
    let mut out = Vec::new();
    let mut at = 0;
    while let Some(open) = template[at..].find("{{").map(|i| i + at) {
        // A `}}` before this `{{` was not part of a place.
        if template[at..open].contains("}}") {
            return Err("a `}}` with no `{{` before it".into());
        }
        let close = template[open + 2..].find("}}").map(|i| i + open + 2).ok_or("a `{{` is never closed")?;
        let name = &template[open + 2..close];
        if !valid_var(name) {
            return Err(format!("`{{{{{name}}}}}` is not a place: a name is lowercase letters, digits and _, starting with a letter, at most 32 characters"));
        }
        out.push((open, close + 2, name));
        at = close + 2;
    }
    if template[at..].contains("}}") {
        return Err("a `}}` with no `{{` before it".into());
    }
    Ok(out)
}

impl Recipe {
    pub fn validate(&self) -> Result<(), String> {
        let chars = self.template.chars().count();
        if chars == 0 || chars > MAX_TEMPLATE_CHARS {
            return Err(format!("the template is 1 to {MAX_TEMPLATE_CHARS} characters, not {chars}"));
        }
        if self.variables.len() > MAX_VARIABLES {
            return Err(format!("a recipe has at most {MAX_VARIABLES} variables"));
        }
        for (i, v) in self.variables.iter().enumerate() {
            if !valid_var(&v.name) {
                return Err(format!("variable '{}': a name is lowercase letters, digits and _, starting with a letter, at most 32 characters", v.name));
            }
            if self.variables[..i].iter().any(|o| o.name == v.name) {
                return Err(format!("variable '{}' is declared twice", v.name));
            }
            if v.default.chars().count() > MAX_DEFAULT_CHARS || v.description.chars().count() > MAX_DEFAULT_CHARS {
                return Err(format!("variable '{}': the default and the description are at most {MAX_DEFAULT_CHARS} characters", v.name));
            }
        }
        for (_, _, name) in places(&self.template).map_err(|e| format!("the template: {e}"))? {
            if !self.variables.iter().any(|v| v.name == name) {
                return Err(format!("the template uses {{{{{name}}}}} but no variable '{name}' is declared"));
            }
        }
        let s = &self.settings;
        match self.tool {
            RecipeTool::CreateImage => {
                if s.voice.is_some() {
                    return Err("settings.voice is for create_audio".into());
                }
                if let Some(size) = s.size.as_deref().filter(|z| !SIZES.contains(z)) {
                    return Err(format!("settings.size {size} is not offered: {}", SIZES.join(", ")));
                }
                if s.n.is_some_and(|n| !(1..=4).contains(&n)) {
                    return Err("settings.n is 1 to 4".into());
                }
                if self.model.len() > 200 || self.model.chars().any(char::is_control) || (!self.model.is_empty() && !self.model.contains("::")) {
                    return Err("model is a reference like provider::model, or empty for the image model of the settings".into());
                }
            }
            RecipeTool::CreateAudio => {
                if s.size.is_some() || s.n.is_some() {
                    return Err("settings.size and settings.n are for create_image".into());
                }
                if !self.model.is_empty() {
                    return Err("model is for create_image: speech uses the provider set in Settings -> Voice -> Speech".into());
                }
                if s.voice.as_deref().is_some_and(|v| v.chars().count() > 64 || v.chars().any(char::is_control)) {
                    return Err("settings.voice is a voice name of at most 64 characters".into());
                }
            }
        }
        Ok(())
    }

    /// The template filled with `values` as plain text, in one pass: a value is never read again, so `{{x}}`, `../..` or `$HOME` in a
    /// value stay those characters. Control characters other than a newline are removed from a value.
    pub fn render(&self, values: &BTreeMap<String, String>) -> Result<String, String> {
        if let Some(extra) = values.keys().find(|k| !self.variables.iter().any(|v| &v.name == *k)) {
            return Err(format!("this recipe has no variable '{extra}'; it has {}", self.names()));
        }
        let mut filled: BTreeMap<&str, String> = BTreeMap::new();
        for v in &self.variables {
            let given = values.get(&v.name).map(|s| clean(s));
            let value = match given {
                Some(g) if !g.trim().is_empty() => g,
                _ => v.default.clone(),
            };
            if value.chars().count() > MAX_VALUE_CHARS {
                return Err(format!("variable '{}' is longer than {MAX_VALUE_CHARS} characters", v.name));
            }
            if v.required && value.trim().is_empty() {
                return Err(format!("variable '{}' is required: {}", v.name, if v.description.is_empty() { "give it a value" } else { &v.description }));
            }
            filled.insert(&v.name, value);
        }
        let mut out = String::new();
        let mut at = 0;
        for (open, end, name) in places(&self.template)? {
            out.push_str(&self.template[at..open]);
            out.push_str(filled.get(name).map(String::as_str).unwrap_or(""));
            at = end;
        }
        out.push_str(&self.template[at..]);
        Ok(out.trim().to_string())
    }

    fn names(&self) -> String {
        if self.variables.is_empty() { "none".into() } else { self.variables.iter().map(|v| v.name.as_str()).collect::<Vec<_>>().join(", ") }
    }

    /// The input of the tool this recipe runs, for a rendered `prompt`.
    pub fn tool_input(&self, prompt: &str) -> Value {
        match self.tool {
            RecipeTool::CreateImage => {
                let mut v = json!({"prompt": prompt});
                if let Some(size) = &self.settings.size {
                    v["size"] = json!(size);
                }
                if let Some(n) = self.settings.n {
                    v["n"] = json!(n);
                }
                v
            }
            RecipeTool::CreateAudio => {
                let mut v = json!({"text": prompt});
                if let Some(voice) = self.settings.voice.as_deref().filter(|v| !v.trim().is_empty()) {
                    v["voice"] = json!(voice);
                }
                v
            }
        }
    }

    /// The body of the skill the page writes: what the model is told to do, then the block (`skills.md` section 12).
    pub fn skill_body(&self, name: &str, description: &str) -> String {
        let vars = if self.variables.is_empty() {
            "It has no variables.".to_string()
        } else {
            let list: Vec<String> = self.variables.iter().map(|v| format!("`{}`{}{}", v.name, if v.required { " (required)" } else { "" }, if v.description.is_empty() { String::new() } else { format!(": {}", v.description) })).collect();
            format!("Variables: {}.", list.join("; "))
        };
        let what = if self.tool == RecipeTool::CreateImage { "a picture" } else { "speech" };
        format!(
            "{description}\n\nThis is a recipe for {what}. When the owner asks for it (`/{name} <what he wants>`), call the tool `recipe_run` with `name` \"{name}\" and the variables, \
             taken from his words. {vars} Ask for a required variable that is missing. Do not make it with another tool and do not change the recipe's text.\n\n```{BLOCK}\n{}\n```",
            serde_json::to_string_pretty(self).unwrap_or_default()
        )
    }
}

fn clean(s: &str) -> String {
    s.chars().filter(|c| *c == '\n' || !c.is_control()).collect()
}

#[cfg(test)]
#[path = "recipe/tests.rs"]
mod tests;
