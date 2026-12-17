//! The recipe routes (api.md, media.md section 8.5): the owner's recipes are skills, so each write goes through the skills API's own
//! functions and rules. The work is in functions over `Media`, tested without a server; the handlers wrap them.

use std::collections::BTreeMap;
use std::sync::Arc;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use kagent_core::skills::SkillSource;
use serde::Deserialize;
use serde_json::{json, Value};

use super::recipe::{self, Recipe, RecipeTool};
use super::recipe_run::prepare;
use super::{audio, image, Media};
use crate::server::{bad_request, not_found, ApiResult, HttpError};
use crate::skills_api::{self, Refusal};
use crate::AppState;

fn hub(media: &Media) -> Result<&Arc<crate::skills::SkillHub>, Refusal> {
    media.skills.get().ok_or_else(|| skills_api::broken("the skills library is not available".into()))
}

/// Every skill that holds a recipe block: its name, what it is, and the recipe or why it cannot be read.
pub fn list(media: &Media) -> Result<Value, Refusal> {
    let hub = hub(media)?;
    let library = hub.library().read().map_err(|_| skills_api::broken("skills library lock poisoned".into()))?;
    let mut out = Vec::new();
    for e in library.all() {
        let parsed = recipe::parse(&e.body);
        if matches!(parsed, Ok(None)) {
            continue;
        }
        let (recipe, problem) = match parsed {
            Ok(r) => (r, None),
            Err(why) => (None, Some(why)),
        };
        out.push(json!({"name": e.name, "description": e.description, "source": e.source, "enabled": e.enabled, "shadowed": e.shadowed, "recipe": recipe, "problem": problem}));
    }
    Ok(json!({ "recipes": out }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Body {
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    recipe: Option<Value>,
}

fn body_of(value: &Value) -> Result<Body, Refusal> {
    serde_json::from_value(value.clone()).map_err(|e| skills_api::invalid(format!("expected name, description and recipe: {e}")))
}

fn recipe_of(value: &Value) -> Result<Recipe, Refusal> {
    let recipe: Recipe = serde_json::from_value(value.clone()).map_err(|e| skills_api::invalid(format!("the recipe is not valid: {e}")))?;
    recipe.validate().map_err(skills_api::invalid)?;
    Ok(recipe)
}

/// POST: a new recipe, as a skill of the owner.
pub async fn create(media: &Media, value: &Value) -> Result<Value, Refusal> {
    let b = body_of(value)?;
    let name = b.name.as_deref().ok_or_else(|| skills_api::invalid("name is required".into()))?;
    let recipe = recipe_of(b.recipe.as_ref().ok_or_else(|| skills_api::invalid("recipe is required".into()))?)?;
    let description = b.description.unwrap_or_default();
    let view = skills_api::create(hub(media)?, &json!({"name": name, "description": description, "body": recipe.skill_body(name, &description)})).await?;
    Ok(json!({"name": view.name, "description": view.description, "source": view.source, "enabled": view.enabled, "recipe": recipe}))
}

/// PUT: the description or the recipe of a recipe of the owner; what is left out stays.
pub async fn update(media: &Media, name: &str, value: &Value) -> Result<Value, Refusal> {
    let b = body_of(value)?;
    let hub = hub(media)?;
    let current = hub.view(name, true).ok_or_else(|| Refusal(StatusCode::NOT_FOUND, "not_found", format!("unknown recipe '{name}'")))?;
    let old = recipe::parse(&current.body.clone().unwrap_or_default()).map_err(skills_api::invalid)?.ok_or_else(|| skills_api::invalid(format!("'{name}' is not a recipe")))?;
    let recipe = match &b.recipe {
        Some(v) => recipe_of(v)?,
        None => old,
    };
    let description = b.description.unwrap_or(current.description);
    let view = skills_api::update(hub, name, &json!({"description": description, "body": recipe.skill_body(name, &description)})).await?;
    Ok(json!({"name": view.name, "description": view.description, "source": view.source, "enabled": view.enabled, "recipe": recipe}))
}

/// DELETE: a recipe of the owner (an imported or bundled one is removed or switched off on the Skills page).
pub async fn delete(media: &Media, name: &str) -> Result<(), Refusal> {
    let hub = hub(media)?;
    let view = hub.view(name, true).ok_or_else(|| Refusal(StatusCode::NOT_FOUND, "not_found", format!("unknown recipe '{name}'")))?;
    if !matches!(recipe::extract(&view.body.clone().unwrap_or_default()), Ok(Some(_))) {
        return Err(skills_api::invalid(format!("'{name}' is not a recipe; remove it on the Skills page")));
    }
    if view.source != SkillSource::User {
        return Err(skills_api::conflict(format!("'{name}' is a {} skill: change or remove it on the Skills page", view.source.label())));
    }
    skills_api::delete(hub, name).await
}

/// POST `.../render`: the prompt, the input of the tool and the estimate with what is left of the budget. Nothing is sent or spent.
pub fn render(media: &Media, name: &str, value: &Value) -> Result<Value, Refusal> {
    let vars: BTreeMap<String, Value> = match value.get("variables") {
        None | Some(Value::Null) => BTreeMap::new(),
        Some(v) => serde_json::from_value(v.clone()).map_err(|e| skills_api::invalid(format!("variables is an object of text values: {e}")))?,
    };
    let p = prepare(media, name, &vars).map_err(skills_api::invalid)?;
    let estimate = match p.recipe.tool {
        RecipeTool::CreateImage => image::estimate_input(media, &p.input, Some(&p.recipe.model)),
        RecipeTool::CreateAudio => audio::estimate_input(media, &p.input),
    };
    let left = match &estimate {
        Some(super::estimate::Estimate::Priced { currency, .. }) => media.budget_left_line(currency),
        _ => None,
    };
    Ok(json!({"name": name, "tool": p.recipe.tool.name(), "prompt": p.prompt, "input": p.input, "estimate": estimate.map(|e| e.json()), "budgetLeft": left}))
}

fn refused(r: Refusal) -> HttpError {
    r.into()
}

pub async fn list_recipes(State(st): State<Arc<AppState>>) -> ApiResult<Response> {
    Ok(Json(list(&st.media).map_err(refused)?).into_response())
}

pub async fn create_recipe(State(st): State<Arc<AppState>>, Json(body): Json<Value>) -> ApiResult<Response> {
    Ok((StatusCode::CREATED, Json(create(&st.media, &body).await.map_err(refused)?)).into_response())
}

pub async fn update_recipe(State(st): State<Arc<AppState>>, Path(name): Path<String>, Json(body): Json<Value>) -> ApiResult<Response> {
    Ok(Json(update(&st.media, &name, &body).await.map_err(refused)?).into_response())
}

pub async fn delete_recipe(State(st): State<Arc<AppState>>, Path(name): Path<String>) -> ApiResult<Response> {
    delete(&st.media, &name).await.map_err(refused)?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

pub async fn render_recipe(State(st): State<Arc<AppState>>, Path(name): Path<String>, Json(body): Json<Value>) -> ApiResult<Response> {
    if st.skills.view(&name, false).is_none() {
        return Err(not_found(format!("unknown recipe '{name}'")));
    }
    if !body.is_object() {
        return Err(bad_request("send an object with `variables`"));
    }
    Ok(Json(render(&st.media, &name, &body).map_err(refused)?).into_response())
}
