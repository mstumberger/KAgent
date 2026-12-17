//! The routes of the owner's coder profiles (coders.md sections 3.1 and 6): `PUT` and `DELETE /api/coders/:name`, and the view of the
//! profiles and the fixed tables for `GET /api/coders`. Only the owner's token reaches these routes; the agent has none, and the files
//! are protected against its file tools (`protect.rs`).

use std::sync::Arc;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use kagent_core::agent::children::{CoderMode, CoderTool};
use kagent_core::workflow::Kind;
use serde::Deserialize;
use serde_json::{json, Value};

use super::owner::{env_table, flag_table, FlagUse, OwnerProfile, MAX_PROFILES, SKIP_SENTENCE};
use super::settings::valid_profile_name;
use super::Coders;
use crate::server::{bad_request, not_found, ApiResult};
use crate::AppState;

/// The fixed tables of every tool, for the form: what may be chosen, and nothing else.
pub fn tables() -> Value {
    let mut out = serde_json::Map::new();
    for tool in CoderTool::ALL {
        let flags: Vec<Value> = flag_table(tool).iter().map(|f| json!({"flag": f.flag, "values": f.values})).collect();
        out.insert(tool.id().into(), json!({"flags": flags, "env": env_table(tool)}));
    }
    Value::Object(out)
}

pub fn view_of(p: &OwnerProfile) -> Value {
    json!({"name": p.name, "description": p.description, "builtIn": false, "source": "owner", "tool": p.tool.id(), "mode": p.mode.id(), "model": p.model, "flags": p.flags, "env": p.env, "skipPermissions": p.skip_permissions})
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Body {
    description: String,
    tool: CoderTool,
    mode: CoderMode,
    #[serde(default)]
    model: String,
    #[serde(default)]
    flags: Vec<FlagUse>,
    #[serde(default)]
    env: Vec<String>,
    #[serde(default)]
    skip_permissions: bool,
    #[serde(default)]
    confirm_skip: Option<String>,
    #[serde(default)]
    rename: Option<String>,
}

/// Where a profile is named: a workflow definition, a project's rule, the default profile of the settings.
pub fn used_in(defs: &[(kagent_core::workflow::Definition, bool)], settings: &crate::settings::Settings, name: &str) -> Vec<Value> {
    let mut out = Vec::new();
    for (def, shipped) in defs {
        if def.steps.iter().any(|s| s.worker.as_ref().is_some_and(|w| w.kind == Kind::Coder && w.profile == name)) {
            out.push(json!({"kind": "workflow", "where": format!("the {} workflow {}", if *shipped { "shipped" } else { "own" }, def.name)}));
        }
    }
    if let Ok(rules) = settings.section::<crate::project_rules::ProjectRulesSection>(crate::project_rules::KEY) {
        for folder in rules.rules.iter().filter(|(_, r)| r.coders.iter().any(|c| c.profile == name)).map(|(f, _)| f) {
            out.push(json!({"kind": "projectRule", "where": format!("the rule of the project {folder}")}));
        }
    }
    if settings.coders_config().default_profile == name {
        out.push(json!({"kind": "setting", "where": "the setting coders.defaultProfile"}));
    }
    out
}

/// Where a profile is named now (the workflows are read from their files).
pub fn used_by(st: &AppState, name: &str) -> Vec<Value> {
    let defs = st.runs.workflows().0;
    let settings = st.settings.read().unwrap();
    used_in(&defs, &settings, name)
}

/// Why a request was refused.
#[derive(Debug)]
pub enum Refusal {
    Bad(String),
    NotFound(String),
    Conflict(String, Vec<Value>),
}

impl Refusal {
    fn response(self) -> ApiResult<Response> {
        match self {
            Self::Bad(m) => Err(bad_request(m)),
            Self::NotFound(m) => Err(not_found(m)),
            Self::Conflict(message, used) => Ok((StatusCode::CONFLICT, Json(json!({"error": {"code": "conflict", "message": message}, "usedBy": used}))).into_response()),
        }
    }
}

fn used_message(used: &[Value], what: &str) -> String {
    let list: Vec<&str> = used.iter().filter_map(|u| u["where"].as_str()).collect();
    format!("{what}: it is used by {}; change those first", list.join("; "))
}

fn check_name(name: &str) -> Result<(), Refusal> {
    if valid_profile_name(name) {
        Ok(())
    } else {
        Err(Refusal::Bad(format!("'{name}' is not a profile name: lower case letters, digits and hyphens, at most 64")))
    }
}

/// `PUT /api/coders/:name`: make, replace or (with `rename`) rename the profile of the owner. `used` says where a name is used.
pub fn apply_put(coders: &Coders, used: &dyn Fn(&str) -> Vec<Value>, name: &str, body: Value) -> Result<Value, Refusal> {
    check_name(name)?;
    let body: Body = serde_json::from_value(body).map_err(|e| Refusal::Bad(format!("a profile is {{description, tool, mode, model?, flags?, env?, skipPermissions?, confirmSkip?, rename?}}: {e}")))?;
    let shipped = coders.shipped_names();
    if shipped.iter().any(|n| n == name) {
        return Err(Refusal::Conflict(format!("{name} is a shipped profile and read-only: duplicate it under another name"), Vec::new()));
    }
    if body.skip_permissions && body.confirm_skip.as_deref().map(str::trim) != Some(SKIP_SENTENCE) {
        return Err(Refusal::Bad(format!("skipPermissions needs confirmSkip: \"{SKIP_SENTENCE}\"")));
    }
    let target = body.rename.clone().filter(|r| r != name).unwrap_or_else(|| name.to_string());
    check_name(&target)?;
    let profile = OwnerProfile { name: target.clone(), description: body.description, tool: body.tool, mode: body.mode, model: body.model, flags: body.flags, env: body.env, skip_permissions: body.skip_permissions };
    profile.validate(&shipped).map_err(Refusal::Bad)?;
    let _guard = coders.owner.lock.lock().unwrap();
    let loaded = coders.owner.load(&shipped);
    let exists = |n: &str| loaded.profiles.iter().any(|p| p.name == n) || loaded.invalid.iter().any(|i| i.file == format!("{n}.json"));
    if target != name {
        if !exists(name) {
            return Err(Refusal::NotFound(format!("no profile '{name}'")));
        }
        if exists(&target) {
            return Err(Refusal::Conflict(format!("a profile named {target} exists already"), Vec::new()));
        }
        let used = used(name);
        if !used.is_empty() {
            return Err(Refusal::Conflict(used_message(&used, &format!("{name} was not renamed")), used));
        }
    } else if !exists(name) && loaded.profiles.len() >= MAX_PROFILES {
        return Err(Refusal::Bad(format!("at most {MAX_PROFILES} profiles")));
    }
    coders.owner.save(&profile).map_err(|e| Refusal::Bad(format!("the profile was not saved: {e}")))?;
    if target != name {
        coders.owner.delete(name).map_err(|e| Refusal::Bad(format!("the old file was not removed: {e}")))?;
    }
    Ok(view_of(&profile))
}

/// `DELETE /api/coders/:name`.
pub fn apply_delete(coders: &Coders, used: &dyn Fn(&str) -> Vec<Value>, name: &str) -> Result<Value, Refusal> {
    check_name(name)?;
    let shipped = coders.shipped_names();
    if shipped.iter().any(|n| n == name) {
        return Err(Refusal::Conflict(format!("{name} is a shipped profile and read-only"), Vec::new()));
    }
    let _guard = coders.owner.lock.lock().unwrap();
    let loaded = coders.owner.load(&shipped);
    if !loaded.profiles.iter().any(|p| p.name == name) && !loaded.invalid.iter().any(|i| i.file == format!("{name}.json")) {
        return Err(Refusal::NotFound(format!("no profile '{name}'")));
    }
    let used = used(name);
    if !used.is_empty() {
        return Err(Refusal::Conflict(used_message(&used, &format!("{name} was not deleted")), used));
    }
    coders.owner.delete(name).map_err(|e| Refusal::Bad(format!("the profile was not deleted: {e}")))?;
    Ok(json!({"deleted": name}))
}

pub async fn put(State(st): State<Arc<AppState>>, Path(name): Path<String>, Json(body): Json<Value>) -> ApiResult<Response> {
    let used = |n: &str| used_by(&st, n);
    match apply_put(&st.coders, &used, &name, body) {
        Ok(v) => Ok(Json(v).into_response()),
        Err(r) => r.response(),
    }
}

pub async fn delete(State(st): State<Arc<AppState>>, Path(name): Path<String>) -> ApiResult<Response> {
    let used = |n: &str| used_by(&st, n);
    match apply_delete(&st.coders, &used, &name) {
        Ok(v) => Ok(Json(v).into_response()),
        Err(r) => r.response(),
    }
}
