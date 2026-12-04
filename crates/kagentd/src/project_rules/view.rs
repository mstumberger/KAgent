//! What the page of a project's provider rule shows (routes.md section 12.8): the rule, the providers with their address and whether
//! each is local and allowed, the coder profiles, what the rule does not cover, and what it would refuse right now.

use kagent_core::agent::project_rules::ProjectRules;
use kagent_core::workflow::{Definition, Engine};
use kagent_providers::project_rule::{allows, allows_coder, ProjectRule};
use kagent_providers::{is_local_url, ProviderStore};
use serde_json::{json, Value};

use super::Policy;

/// What the rule does not cover (routes.md section 12.1), with what each sends.
pub const NOT_COVERED: &[(&str, &str)] = &[
    ("Web search and web fetch", "the search query to the search engine, the address to the site"),
    ("MCP servers at an address", "the arguments of their tool calls"),
    ("Telegram", "the messages a conversation sends there"),
    ("Media tools (create_image, create_audio, transcribe)", "the prompt or the file, to the media provider"),
    ("The live voice model", "what is said on its socket"),
    ("A workflow run's status and its workers' questions", "read from a conversation of another project, they reach that conversation's model"),
    ("What is on the screen or in KAgent's page", "screen, ui snapshot and reading the screen's text send what is open, a conversation of this project included"),
    ("Coding agents not allowed below", "they are refused; an allowed one sends the project to its own provider, which KAgent cannot filter"),
];

/// What the rule does with the memories written in the project's turns (memory.md section 12.3).
pub const MEMORIES: &str = "Memories of this project are recalled only into conversations whose models this rule allows.";

/// What else of the project follows the rule when another conversation would get it (routes.md section 12.11).
pub const FOLLOWS: &str = "Also given to another conversation only where this rule allows its models: this project's conversations (the sessions tool and session_search), the skills the agent wrote in it, its tickets.";

/// `GET /api/project-rules/view?folder=`.
/// `workflows`: the engine and the definitions to check (the workers that run whatever the plan says).
pub fn view(policy: &Policy, workflows: Option<(&Engine, Vec<Definition>)>, coders: &[kagent_core::agent::children::external::CoderProfile], folder: &str) -> Value {
    let rule = super::applied(&policy.settings, folder).ok().flatten();
    // The rule set for exactly this folder, or the one it falls under.
    let own: Option<ProjectRule> = rule.as_ref().filter(|a| a.folder == folder).map(|a| a.rule.clone());
    let effective = rule.as_ref().map(|a| a.rule.clone()).unwrap_or_default();
    let providers = providers_of(&policy.providers, &effective);
    let coders: Vec<Value> = coders
        .iter()
        .map(|c| {
            let allowed = effective.coders.iter().find(|a| a.profile == c.name);
            json!({"profile": c.name, "tool": c.tool.id(), "allowed": allowed.is_some() && allows_coder(&effective, &c.name), "sendsTo": allowed.map(|a| a.sends_to.clone()).unwrap_or_default()})
        })
        .collect();
    let brain = policy.model(folder, "");
    let workflows: Vec<Value> = workflows
        .map(|(engine, defs)| {
            defs.iter()
                .filter_map(|d| {
                    let refused = engine.refused_at_start(d, folder);
                    (!refused.is_empty()).then(|| json!({"name": d.name, "refused": refused.iter().map(|r| json!({"role": r.role.word(), "worker": r.worker, "why": r.why})).collect::<Vec<_>>()}))
                })
                .collect()
        })
        .unwrap_or_default();
    json!({
        "folder": folder,
        "rule": own,
        "inherited": rule.as_ref().filter(|a| a.folder != folder).map(|a| a.folder.clone()),
        "text": policy.restricts(folder),
        "providers": providers,
        "coders": coders,
        "memories": MEMORIES,
        "follows": FOLLOWS,
        "notCovered": NOT_COVERED.iter().map(|(what, sends)| json!({"what": what, "sends": sends})).collect::<Vec<_>>(),
        "refusedNow": {"brain": brain, "workflows": workflows},
    })
}

/// The providers with their address, whether it is local, their credentials, and whether `rule` allows each (and each credential).
fn providers_of(store: &ProviderStore, rule: &ProjectRule) -> Vec<Value> {
    store
        .entries()
        .into_iter()
        .map(|p| {
            let credentials: Vec<Value> = store
                .credentials(&p.id)
                .into_iter()
                .filter_map(|c| c.get("name").and_then(Value::as_str).map(str::to_string))
                .map(|name| json!({"name": name, "allowed": allows(rule, &p, Some(&name))}))
                .collect();
            json!({"id": p.id, "name": p.name, "baseUrl": p.api.base_url, "local": is_local_url(&p.api.base_url), "enabled": p.enabled, "allowed": allows(rule, &p, None), "credentials": credentials})
        })
        .collect()
}
