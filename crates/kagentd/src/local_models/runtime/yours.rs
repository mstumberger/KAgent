//! The owner's own llama-server and whether llama.cpp counts as available (local-models.md section 13.1a). Everything comes from what
//! `detect` read of the process list and the unit files: nothing is sent to that server, and it is never started or stopped.

use kagent_providers::local::is_this_machine;
use kagent_providers::ProviderStore;
use serde_json::{json, Value};

use super::detect::{plain_unit, Foreign, UnitFile};
use crate::local_models::router_proc::NOT_INSTALLED;

/// Where KAgent looked when it found nothing.
const LOOKED: &str = "KAgent looked for its own build, for llama-server on PATH, for a running llama-server and for a unit file that starts one, and found none.";

/// Why KAgent runs no router itself although the owner's server is there.
const OWN_ONLY: &str = "KAgent has no llama-server of its own, so it runs no second one next to your own server. Only Load in the library and the models for llama.cpp below need KAgent's: press Set up llama.cpp for that.";

/// Whether two base URLs name the same server: the same port, and the same host or both this machine.
fn same_server(a: &str, b: &str) -> bool {
    let (Ok(x), Ok(y)) = (reqwest::Url::parse(a.trim()), reqwest::Url::parse(b.trim())) else { return false };
    x.port_or_known_default() == y.port_or_known_default() && (x.host_str() == y.host_str() || (is_this_machine(a) && is_this_machine(b)))
}

/// The owner's provider at `url`: `{id, name, enabled}`.
pub(super) fn provider_at(store: &ProviderStore, url: &str) -> Value {
    let file = store.providers();
    let found = file.order.iter().filter_map(|id| file.providers.get(id)).find(|p| same_server(&p.api.base_url, url));
    found.map(|p| json!({"id": p.id, "name": p.name, "enabled": p.enabled})).unwrap_or(Value::Null)
}

fn from_unit(f: &Foreign) -> String {
    f.unit.as_ref().map(|u| format!(" from {u}")).unwrap_or_default()
}

fn running(f: &Foreign, url: &str, provider: &Value) -> String {
    let runs = format!("Your own llama-server runs{} at {url}.", from_unit(f));
    let next = match provider["name"].as_str() {
        Some(name) if provider["enabled"] == true => format!("KAgent uses it as the provider {name} (Settings, Models)."),
        Some(name) => format!("It is the provider {name}, which is switched off in Settings, Models."),
        None => {
            let template = if f.router { "llama.cpp router" } else { "Custom" };
            let key = if f.wants_key { ", and the API key it was started with" } else { "" };
            format!("KAgent does not use it yet: add it in Settings, Models, Add provider, {template}, with that address{key}.")
        }
    };
    format!("{runs} {next}")
}

/// `yours`: the owner's server that listens (a router first), else one without a port, else a stopped unit, else null.
pub fn yours(foreign: &[Foreign], units: &[UnitFile], store: &ProviderStore) -> Value {
    let listens = || foreign.iter().filter(|f| f.url.is_some());
    if let Some(f) = listens().find(|f| f.router).or_else(|| listens().next()).or_else(|| foreign.first()) {
        let provider = f.url.as_deref().map(|u| provider_at(store, u)).unwrap_or(Value::Null);
        let (state, text) = match &f.url {
            Some(url) => ("running", running(f, url, &provider)),
            None => ("noPort", format!("Your own llama-server runs{} (pid {}), but no port it listens on is seen: it is still starting, or it belongs to another user. Press Refresh in a moment.", from_unit(f), f.pid)),
        };
        return json!({"state": state, "unit": f.unit, "scope": f.scope, "url": f.url, "router": f.router, "wantsKey": f.wants_key, "provider": provider, "text": text});
    }
    let Some(u) = units.iter().find(|u| !u.running) else { return Value::Null };
    let text = if plain_unit(&u.unit) {
        let start = if u.scope == "user" { "systemctl --user start" } else { "sudo systemctl start" };
        format!("{} starts a llama-server and is not running. Start it yourself in a terminal, then press Refresh (KAgent never runs it): {start} {}", u.unit, u.unit)
    } else {
        "A unit with an unusual name starts a llama-server and is not running: start it yourself, then press Refresh.".into()
    };
    json!({"state": "stopped", "unit": u.unit, "scope": u.scope, "url": null, "router": false, "wantsKey": false, "provider": null, "text": text})
}

/// Whether llama.cpp is available: KAgent can start its own, or the owner's runs and listens.
pub fn available(installed: bool, yours: &Value) -> bool {
    installed || yours["state"] == "running"
}

/// `hint` when KAgent has no program of its own and none was refused.
pub fn missing_hint(yours: &Value) -> String {
    if yours["state"] == "running" { OWN_ONLY.into() } else { format!("{NOT_INSTALLED} {LOOKED}") }
}
