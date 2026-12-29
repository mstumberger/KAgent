//! The keys of `PUT /api/providers/:id` (models.md section 4): one plan over a copy
//! of the entry, every check before anything is written. The model keys are checked in
//! the order of the spec: `addModels`, `models`, `removeModels`, `modelOrder`.

use std::collections::BTreeMap;

use serde::{Deserialize, Deserializer};

use crate::config::{ApiType, BuiltinCatalog, Machine, ModelConfigPatch, ModelEntry, ProviderEntry};
use crate::discovery::same_model;
use crate::rules::resolve;

use super::Named;

/// Why a patch was refused. Nothing was written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refused {
    /// 400 `invalid_input`; the message names the field.
    Invalid(String),
    /// 409 `conflict`: a model that a setting names.
    Conflict(String),
    /// 404: there is no provider with that id.
    UnknownProvider,
    /// 500: the file could not be written.
    NotSaved(String),
}

/// The body of `PUT /api/providers/:id`. A key left out keeps its value.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ProviderPatch {
    pub name: Option<String>,
    pub base_url: Option<String>,
    /// A string replaces the key ("" keeps the stored one), `null` clears it.
    #[serde(default, deserialize_with = "key_option")]
    pub api_key: Option<Option<String>>,
    pub headers: Option<BTreeMap<String, String>>,
    pub enabled: Option<bool>,
    pub api_type: Option<ApiType>,
    #[serde(default)]
    pub add_models: Vec<ModelAdd>,
    #[serde(default)]
    pub models: Vec<ModelChange>,
    #[serde(default)]
    pub remove_models: Vec<String>,
    pub model_order: Option<Vec<String>>,
    /// `"own"`: the owner's tick "This is my own machine" on a llama.cpp router; `null` clears it (chooser.md section 2).
    #[serde(default, deserialize_with = "key_option_machine")]
    pub machine: Option<Option<Machine>>,
}

fn key_option_machine<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Option<Machine>>, D::Error> {
    Ok(Some(Option::<Machine>::deserialize(d)?))
}

fn key_option_type<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Option<ApiType>>, D::Error> {
    Ok(Some(Option::<ApiType>::deserialize(d)?))
}

fn key_option<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Option<String>>, D::Error> {
    Ok(Some(Option::<String>::deserialize(d)?))
}

/// One new row of `addModels`: disabled, smart, with the roles of its id.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModelAdd {
    pub id: String,
}

/// One changed row of `models`; `config` replaces the patch, `roles` the roles.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ModelChange {
    pub id: String,
    pub enabled: Option<bool>,
    pub roles: Option<Vec<String>>,
    pub smart: Option<bool>,
    pub config: Option<ModelConfigPatch>,
    /// What the owner says the model takes and makes (media.md section 1); replaces the stored override, `{}` clears it.
    pub capabilities: Option<crate::capabilities::CapabilitiesPatch>,
    /// A format sets the model's own API, `null` goes back to the provider's (models.md section 11).
    #[serde(default, deserialize_with = "key_option_type")]
    pub api_type: Option<Option<ApiType>>,
    /// The owner's own tags, and the listed or automatic ones not to show (models.md section 14.0); each replaces the stored list.
    pub own_tags: Option<Vec<String>>,
    pub hidden_tags: Option<Vec<String>>,
}

/// The fields a manual model holds in `config` (models.md section 2).
type FieldIsUnset = (&'static str, fn(&ModelConfigPatch) -> bool);
const MANUAL_FIELDS: [FieldIsUnset; 5] = [
    ("contextWindow", |c| c.context_window.is_none()),
    ("maxOutputTokens", |c| c.max_output_tokens.is_none()),
    ("reasoningLevels", |c| c.reasoning_levels.is_none()),
    ("supportsToolCall", |c| c.supports_tool_call.is_none()),
    ("supportsImage", |c| c.supports_image.is_none()),
];

/// A base URL is an `http` or `https` address with a host.
pub(super) fn check_base_url(base: &str) -> Result<(), String> {
    let bad = || format!("baseUrl: '{}' is not an http or https address", base.trim());
    let url = reqwest::Url::parse(base.trim()).map_err(|_| bad())?;
    if !matches!(url.scheme(), "http" | "https") || url.host_str().is_none_or(str::is_empty) {
        return Err(bad());
    }
    Ok(())
}

/// The first entry of a list that comes twice.
fn repeated<T: PartialEq>(items: &[T]) -> Option<&T> {
    items.iter().enumerate().find(|(i, x)| items[..*i].contains(x)).map(|(_, x)| x)
}

/// The entry as `patch` leaves it, or why the patch is refused.
pub(super) fn plan(catalog: &BuiltinCatalog, entry: &ProviderEntry, patch: &ProviderPatch, named: &Named<'_>) -> Result<ProviderEntry, Refused> {
    let mut out = entry.clone();
    if let Some(m) = patch.machine {
        // `kagent` is the daemon's own router and is set by the daemon only: never by a patch, and never taken away by one.
        if m == Some(Machine::Kagent) || entry.machine == Some(Machine::Kagent) {
            return Err(Refused::Invalid("machine: only KAgent marks its own router".into()));
        }
        if m.is_some() && !crate::local::is_router(entry) {
            return Err(Refused::Invalid("machine: \"This is my own machine\" is for a llama.cpp router".into()));
        }
        out.machine = m;
    }
    if entry.machine == Some(Machine::Kagent) {
        // Its address and key are the live router's, given at every request (local-models.md section 13.5): a value saved here would
        // only be shown, never used. An unchanged value (a form that sends everything) is no change.
        let base = patch.base_url.as_deref().is_some_and(|b| b.trim() != entry.api.base_url);
        let key = matches!(&patch.api_key, Some(Some(k)) if !k.is_empty()) || matches!(&patch.api_key, Some(None) if !entry.api_key.is_empty());
        let headers = patch.headers.as_ref().is_some_and(|h| *h != entry.api.headers);
        if let Some(field) = [(base, "baseUrl"), (key, "apiKey"), (headers, "headers")].into_iter().find_map(|(c, f)| c.then_some(f)) {
            return Err(Refused::Invalid(format!("{field}: KAgent's own router gets its address and key from the daemon at every request")));
        }
    }
    if let Some(t) = patch.api_type {
        out.api.api_type = t;
    }
    if let Some(name) = &patch.name {
        if name.trim().is_empty() {
            return Err(Refused::Invalid("name: a provider needs a name".into()));
        }
        out.name = name.trim().to_string();
    }
    if let Some(base) = &patch.base_url {
        check_base_url(base).map_err(Refused::Invalid)?;
        out.api.base_url = base.trim().to_string();
        // "This is my own machine" was said of a host: another host is not that machine, unless this patch ticks it again.
        let host = |u: &str| reqwest::Url::parse(u.trim()).ok().and_then(|u| u.host_str().map(str::to_ascii_lowercase));
        if out.machine == Some(Machine::Own) && patch.machine.is_none() && host(&out.api.base_url) != host(&entry.api.base_url) {
            out.machine = None;
        }
    }
    match &patch.api_key {
        Some(Some(key)) if !key.is_empty() => out.api_key = key.clone(),
        Some(None) => out.api_key = String::new(),
        _ => {}
    }
    if let Some(h) = &patch.headers {
        out.api.headers = h.clone();
    }
    if let Some(e) = patch.enabled {
        out.enabled = e;
    }
    add_models(&mut out, &patch.add_models)?;
    for change in &patch.models {
        change_model(catalog, &mut out, change)?;
    }
    remove_models(&mut out, &patch.remove_models, named)?;
    if let Some(order) = &patch.model_order {
        reorder(&mut out, order)?;
    }
    Ok(out)
}

fn add_models(out: &mut ProviderEntry, adds: &[ModelAdd]) -> Result<(), Refused> {
    for add in adds {
        let id = &add.id;
        if id.is_empty() || id.chars().count() > 200 || id.chars().any(char::is_whitespace) {
            return Err(Refused::Invalid("addModels: an id is 1 to 200 characters without whitespace".into()));
        }
        if let Some(row) = out.models.iter().find(|m| same_model(&m.id, id)) {
            let twin = if row.id == *id { String::new() } else { format!(" (as '{}')", row.id) };
            return Err(Refused::Invalid(format!("addModels: model '{id}' already exists{twin}")));
        }
        let mut row = ModelEntry { id: id.clone(), name: String::new(), enabled: false, roles: Vec::new(), smart: true, config: ModelConfigPatch::default(), api_type: None, details: None, capabilities: Default::default(), roles_pinned: false, router_wrote: None, tags: Default::default() };
        row.refresh_roles();
        out.models.push(row);
    }
    Ok(())
}

fn change_model(catalog: &BuiltinCatalog, provider: &mut ProviderEntry, change: &ModelChange) -> Result<(), Refused> {
    let before = provider
        .models
        .iter()
        .find(|m| m.id == change.id)
        .cloned()
        .ok_or_else(|| Refused::Invalid(format!("models: unknown model '{}'", change.id)))?;
    let mut after = before.clone();
    if let Some(e) = change.enabled {
        after.enabled = e;
    }
    if let Some(s) = change.smart {
        after.smart = s;
    }
    if let Some(t) = change.api_type {
        after.api_type = t;
    }
    let tags = |list: &[String]| crate::tags::checked(list).map_err(|e| Refused::Invalid(format!("tags of '{}': {e}", change.id)));
    if let Some(own) = &change.own_tags {
        after.tags.own = tags(own)?;
    }
    if let Some(hidden) = &change.hidden_tags {
        after.tags.hidden = tags(hidden)?;
    }
    // The patch the row ends with: the one of the request, else the stored one.
    let config = change.config.as_ref().unwrap_or(&before.config);
    let field = |what: &str| format!("config.{what} of '{}'", change.id);
    if config.context_window == Some(0) {
        return Err(Refused::Invalid(format!("{}: a whole number above 0", field("contextWindow"))));
    }
    if config.max_output_tokens == Some(0) {
        return Err(Refused::Invalid(format!("{}: a whole number above 0", field("maxOutputTokens"))));
    }
    if let Some(levels) = &config.reasoning_levels {
        if levels.iter().any(|l| l.trim().is_empty()) {
            return Err(Refused::Invalid(format!("{}: no blank entry", field("reasoningLevels"))));
        }
        if let Some(repeated) = repeated(levels) {
            return Err(Refused::Invalid(format!("{}: '{repeated}' is a repeat", field("reasoningLevels"))));
        }
    }
    if change.config.is_some() || change.smart.is_some() || change.api_type.is_some() {
        if let Some(patches) = &config.reasoning_patches {
            let effective = resolve(catalog, &after.id, after.api_type.unwrap_or(provider.api.api_type).as_str(), &provider.api.base_url, &provider.template_id, config, after.smart);
            if let Some(key) = patches.keys().find(|k| !effective.reasoning_levels.contains(k)) {
                let levels = effective.reasoning_levels.join(", ");
                return Err(Refused::Invalid(format!("{}: '{key}' is not one of the reasoning levels ({levels})", field("reasoningPatches"))));
            }
            if patches.values().any(|v| !v.is_object()) {
                return Err(Refused::Invalid(format!("{}: every value is an object", field("reasoningPatches"))));
            }
        }
    }
    if let Some(roles) = &change.roles {
        if let Some(bad) = roles.iter().find(|r| r.as_str() != "chat" && r.as_str() != "live") {
            return Err(Refused::Invalid(format!("models: '{}': role '{bad}' is not one of chat, live", change.id)));
        }
        if let Some(repeated) = repeated(roles) {
            return Err(Refused::Invalid(format!("models: '{}': role '{repeated}' is repeated", change.id)));
        }
        if after.is_decision() && !roles.is_empty() {
            return Err(Refused::Invalid(format!("models: '{}' is a decision model: it cannot have the role {}", change.id, roles.join(" or "))));
        }
        after.roles = roles.clone();
        // Roles the owner sets are kept as set: the capabilities no longer derive `chat` and `live` (`image` still follows the outputs).
        after.roles_pinned = true;
    }
    if let Some(caps) = &change.capabilities {
        // What a model costs is for the media tools: an image model's price is per image or per megapixel (media.md section 8.1).
        if let Some(price) = caps.price.as_ref().filter(|p| !p.fits("create_image")) {
            return Err(Refused::Invalid(format!("models: '{}': a price of an image model is per image or per megapixel, not per {:?}", change.id, price.unit).to_lowercase()));
        }
        after.capabilities = caps.clone().normalised();
    }
    if change.roles.is_some() || change.capabilities.is_some() {
        after.refresh_roles();
    }
    // A manual model holds the six editable fields, `reasoningPatches` excepted.
    if (change.smart.is_some() || change.config.is_some()) && !after.smart {
        if let Some((name, _)) = MANUAL_FIELDS.iter().find(|(_, missing)| missing(config)) {
            return Err(Refused::Invalid(format!("{}: required while smart is false", field(name))));
        }
    }
    if let Some(config) = &change.config {
        after.config = config.clone();
    }
    *provider.models.iter_mut().find(|m| m.id == change.id).expect("found above") = after;
    Ok(())
}

fn remove_models(out: &mut ProviderEntry, ids: &[String], named: &Named<'_>) -> Result<(), Refused> {
    for id in ids {
        if !out.models.iter().any(|m| m.id == *id) {
            return Err(Refused::Invalid(format!("removeModels: unknown model '{id}'")));
        }
        let reference = format!("{}::{id}", out.id);
        if let Some((setting, _)) = named.iter().find(|(_, r)| *r == reference) {
            return Err(Refused::Conflict(format!("removeModels: '{reference}' is the {setting}")));
        }
        out.models.retain(|m| m.id != *id);
    }
    Ok(())
}

fn reorder(out: &mut ProviderEntry, order: &[String]) -> Result<(), Refused> {
    let once = |id: &String| order.iter().filter(|o| *o == id).count() == 1;
    let every = out.models.len() == order.len() && out.models.iter().all(|m| once(&m.id));
    if !every {
        return Err(Refused::Invalid("modelOrder: name every model exactly once".into()));
    }
    let position = |id: &str| order.iter().position(|o| o == id).expect("checked above");
    out.models.sort_by_key(|m| position(&m.id));
    Ok(())
}
