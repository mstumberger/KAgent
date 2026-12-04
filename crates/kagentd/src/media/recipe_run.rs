//! `recipe_run` (media.md section 8.5): a recipe, which is a skill, runs through the code of the tool it names. The assessment, the card,
//! the limits, the estimate, the budget and the artifacts are the tool's own, so a recipe is never a way round any of them.

use std::collections::BTreeMap;
use std::sync::Arc;

use async_trait::async_trait;
use kagent_core::tool::{CallAssessment, Risk, SideEffect, Tool, ToolContext, ToolContract, ToolOutput};
use serde::Deserialize;
use serde_json::{json, Value};

use super::recipe::{self, Recipe, RecipeTool};
use super::{audio, image, Media, MediaCell};

pub struct RecipeRun {
    contract: ToolContract,
    cell: MediaCell,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Input {
    name: String,
    #[serde(default)]
    variables: BTreeMap<String, Value>,
}

impl RecipeRun {
    pub fn new(cell: MediaCell) -> Self {
        let contract = ToolContract::read_only(
            "recipe_run",
            "Run a media recipe of the skills library (a skill whose text holds a recipe block) with its variables: it makes a picture or speech the way the recipe says, through create_image or create_audio, with the same card, estimate and budget as a direct call. Use it when the owner types /<recipe-name> or asks for a recipe by name. `variables` holds text values only.",
            json!({"type":"object","properties":{
                "name":{"type":"string","description":"The name of the recipe (its skill)."},
                "variables":{"type":"object","additionalProperties":{"type":"string"},"description":"The recipe's variables, as text."}
            },"required":["name"],"additionalProperties":false}),
        )
        .mutating(SideEffect::Network, Risk::Medium)
        .timeout(200_000, 300_000);
        Self { contract, cell }
    }
}

/// A recipe ready to run: its name, the recipe, the text it renders to and the input of the tool it names.
pub struct Prepared {
    pub recipe: Recipe,
    pub prompt: String,
    pub input: Value,
}

/// The recipe `name` of the library with `variables` filled: the skill must be enabled and not hidden by another, the block valid, the
/// model (if the recipe names one) a model the owner has set up and enabled that makes images, the variables acceptable.
pub fn prepare(media: &Media, name: &str, variables: &BTreeMap<String, Value>) -> Result<Prepared, String> {
    let hub = media.skills.get().ok_or("the skills library is not available yet")?;
    let (body, available) = {
        let library = hub.library().read().map_err(|_| "the skills library is busy".to_string())?;
        let entry = library.get(name).ok_or_else(|| format!("there is no recipe '{name}'"))?;
        (entry.body.clone(), entry.available())
    };
    let recipe = recipe::parse(&body)?.ok_or_else(|| format!("the skill '{name}' is not a recipe: it has no recipe block"))?;
    if !available {
        return Err(format!("the recipe '{name}' is switched off: the owner turns a recipe on in Settings -> Skills before it can run"));
    }
    if recipe.tool == RecipeTool::CreateImage && !recipe.model.is_empty() {
        let ok = media.providers.resolve(&recipe.model).is_ok_and(|r| r.provider.enabled && r.model.enabled && r.model.roles.iter().any(|x| x == "image"));
        if !ok {
            return Err(format!("the recipe '{name}' names the model {}, which is not an image model the owner has set up", recipe.model));
        }
    }
    let mut values = BTreeMap::new();
    for (k, v) in variables {
        let Some(text) = v.as_str() else { return Err(format!("variable '{k}' must be text")) };
        values.insert(k.clone(), text.to_string());
    }
    let prompt = recipe.render(&values)?;
    let input = recipe.tool_input(&prompt);
    Ok(Prepared { recipe, prompt, input })
}

fn parse(input: &Value) -> Result<Input, String> {
    kagent_core::tools::parse(input.clone()).map_err(|e| format!("the arguments are wrong ({e})"))
}

#[async_trait]
impl Tool for RecipeRun {
    fn contract(&self) -> &ToolContract {
        &self.contract
    }

    fn assess(&self, input: &Value) -> CallAssessment {
        let name = input.get("name").and_then(Value::as_str).unwrap_or("?").to_string();
        let problem = |why: String| {
            let mut a = CallAssessment::from_contract(&self.contract, format!("run recipe {name} (it cannot run: {why})"), format!("recipe_run {name}"));
            a.needs_approval = true;
            a
        };
        let (Some(media), Ok(args)) = (self.cell.get(), parse(input)) else { return problem("the arguments are wrong".into()) };
        let p = match prepare(media, &args.name, &args.variables) {
            Ok(p) => p,
            Err(why) => return problem(why),
        };
        let mut a = match p.recipe.tool {
            RecipeTool::CreateImage => image::assess_call(&self.contract, Some(media), &p.input, Some(&p.recipe.model)),
            RecipeTool::CreateAudio => audio::CreateAudio::new(self.cell.clone()).assess(&p.input),
        };
        a.summary = format!("recipe {name}: {}", a.summary);
        a.rule_key = format!("recipe_run {name} {}", a.rule_key);
        a
    }

    async fn preview(&self, input: &Value, ctx: &ToolContext) -> Option<String> {
        let media = self.cell.get()?;
        let args = parse(input).ok()?;
        let p = prepare(media, &args.name, &args.variables).ok()?;
        let text = match p.recipe.tool {
            RecipeTool::CreateImage => image::preview_call(media, &p.input, Some(&p.recipe.model))?,
            RecipeTool::CreateAudio => audio::CreateAudio::new(self.cell.clone()).preview(&p.input, ctx).await?,
        };
        Some(format!("Recipe: {}\n{text}", args.name))
    }

    async fn call(&self, input: Value, ctx: ToolContext) -> anyhow::Result<ToolOutput> {
        let Some(media) = self.cell.get().cloned() else { return Ok(ToolOutput::error("recipes are not available yet")) };
        let args = match parse(&input) {
            Ok(a) => a,
            Err(why) => return Ok(ToolOutput::not_done(&why, "give `name` and optionally `variables` as text")),
        };
        let p = match prepare(&media, &args.name, &args.variables) {
            Ok(p) => p,
            Err(why) => return Ok(ToolOutput::not_done(&why, "fix the variables, or tell the owner what is wrong with the recipe")),
        };
        Ok(run_prepared(&media, &p, &ctx).await)
    }
}

/// The tool the recipe names, run on its rendered input.
pub async fn run_prepared(media: &Arc<Media>, p: &Prepared, ctx: &ToolContext) -> ToolOutput {
    match p.recipe.tool {
        RecipeTool::CreateImage => match kagent_core::tools::parse::<image::Input>(p.input.clone()) {
            Ok(input) => image::run(media, input, ctx, Some(&p.recipe.model)).await,
            Err(e) => ToolOutput::not_done(&format!("the recipe's settings are wrong ({e})"), "tell the owner"),
        },
        RecipeTool::CreateAudio => match kagent_core::tools::parse::<audio::SpeakInput>(p.input.clone()) {
            Ok(input) => audio::say(media, input, ctx).await,
            Err(e) => ToolOutput::not_done(&format!("the recipe's settings are wrong ({e})"), "tell the owner"),
        },
    }
}
