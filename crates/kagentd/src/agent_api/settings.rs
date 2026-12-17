//! settings.agents (agent-integration.md section 6): the default of what an outside agent's token may read and propose; and the
//! owner's rules for KAgent's own subagents (agents.md section 2a, plan T8): the worker model and the minutes of silence. The whole
//! key is protected from the `settings` tool (`settings_tool::keys::PROTECTED_KEYS`): the agent can never move its own children to
//! another model.

use kagent_core::agent::children::{WorkerRules, DEFAULT_SILENT_MINUTES};
use kagent_providers::ProviderStore;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::settings::Settings;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct AllowSection {
    /// Tool groups an agent may call (read-only calls). Empty: `settings.mcpToolGroups`, else the built-in default.
    pub read: Vec<String>,
    /// Tool groups an agent may propose changes in. Empty: the built-in default.
    pub propose: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct AgentsSection {
    /// Protected: only the screen changes it.
    pub allow: AllowSection,
    /// The model a subagent runs on when neither the call nor its profile names one; empty: its conversation's model.
    pub worker_model: String,
    /// A running subagent with no model request and no tool call for this long is reported to its parent: 1 to 120.
    pub silent_minutes: u32,
}

impl Default for AgentsSection {
    fn default() -> Self {
        Self { allow: AllowSection::default(), worker_model: String::new(), silent_minutes: DEFAULT_SILENT_MINUTES }
    }
}

impl AgentsSection {
    pub fn validate(&self) -> Result<(), crate::sections::SectionError> {
        let invalid = |message: String| crate::sections::SectionError::Invalid { key: "agents".into(), message };
        if !(1..=120).contains(&self.silent_minutes) {
            return Err(invalid(format!("silentMinutes must be between 1 and 120, not {}", self.silent_minutes)));
        }
        let model = self.worker_model.trim();
        if !model.is_empty() && (model != self.worker_model || !model.contains("::")) {
            return Err(invalid(format!("workerModel must be a model ref (<providerId>::<modelId>) or empty, not '{}'", self.worker_model)));
        }
        Ok(())
    }

    /// What the agent holds of it.
    pub fn worker_rules(&self) -> WorkerRules {
        WorkerRules { worker_model: self.worker_model.clone(), silent_minutes: self.silent_minutes }
    }
}

/// `agents.workerModel` of a settings patch against the providers, as a profile's model is (agents.md section 5) and with the role
/// checks of the other model settings (`api::check_model_roles`): a model they know, a chat model, not locked, not a live voice model.
pub fn check_worker_model(store: &ProviderStore, patch: &Value) -> Result<(), String> {
    let Some(r) = patch.get("agents").and_then(|a| a.get("workerModel")).and_then(Value::as_str).map(str::trim).filter(|r| !r.is_empty()) else { return Ok(()) };
    let Ok(m) = store.resolve(r) else {
        return Err(format!("agents.workerModel: {r} is not a model the providers know; pick one in Settings -> Subagents"));
    };
    if m.is_live() {
        return Err(format!("agents.workerModel: {r} is a live voice model and cannot do a subagent's work; pick a text model"));
    }
    if m.locked() {
        return Err(format!("agents.workerModel: {r}: {}; pick another model, or Test it in Settings -> Models first", kagent_providers::store::FREE_LOCKED));
    }
    if !m.model.roles.iter().any(|x| x == "chat") {
        let roles = if m.model.roles.is_empty() { "no role".to_string() } else { m.model.roles.join(", ") };
        return Err(format!("agents.workerModel: {r} is not a chat model (its roles: {roles}); give it the chat role in its model settings, or pick another"));
    }
    Ok(())
}

impl Settings {
    pub fn agents_config(&self) -> AgentsSection {
        self.section::<AgentsSection>("agents").unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_section_has_a_default_and_a_typo_check() {
        let mut s = Settings::defaults();
        assert_eq!(s.agents_config(), AgentsSection::default());
        s.patch(json!({"agents": {"allow": {"propose": ["services"]}}})).unwrap();
        assert_eq!(s.agents_config().allow.propose, ["services"]);
        for bad in [json!({"agents": {"alow": {}}}), json!({"agents": {"allow": {"read": "files"}}}), json!({"agents": 5})] {
            assert!(Settings::defaults().patch(bad.clone()).is_err(), "{bad}");
        }
    }

    #[test]
    fn the_worker_model_and_the_silent_minutes_have_defaults_and_ranges() {
        // agents.md section 2a: empty means the conversation's model; 10 minutes of silence before the parent is told.
        let mut s = Settings::defaults();
        assert_eq!(s.agents_config().worker_rules(), WorkerRules { worker_model: String::new(), silent_minutes: 10 });
        s.patch(json!({"agents": {"workerModel": "cheap::small", "silentMinutes": 120}})).unwrap();
        assert_eq!(s.agents_config().worker_rules(), WorkerRules { worker_model: "cheap::small".into(), silent_minutes: 120 });
        assert_eq!(s.agents_config().allow, AllowSection::default(), "the other half of the section is untouched");
        for (bad, says) in [
            (json!({"agents": {"silentMinutes": 0}}), "invalid settings.agents: silentMinutes must be between 1 and 120, not 0"),
            (json!({"agents": {"silentMinutes": 121}}), "invalid settings.agents: silentMinutes must be between 1 and 120, not 121"),
            (json!({"agents": {"workerModel": "general"}}), "invalid settings.agents: workerModel must be a model ref (<providerId>::<modelId>) or empty, not 'general'"),
            (json!({"agents": {"workerModel": " cheap::small"}}), "invalid settings.agents: workerModel must be a model ref (<providerId>::<modelId>) or empty, not ' cheap::small'"),
        ] {
            assert_eq!(s.patch(bad.clone()).unwrap_err(), says, "{bad}");
        }
        assert!(s.patch(json!({"agents": {"workerModl": "x::y"}})).unwrap_err().contains("did you mean \"workerModel\"?"), "a typo fails loudly");
        assert!(s.patch(json!({"agents": {"silentMinutes": "ten"}})).is_err());
        s.patch(json!({"agents": {"workerModel": ""}})).unwrap();
        assert_eq!(s.agents_config().worker_model, "", "empty again: the conversation's model");
    }

    #[test]
    fn the_worker_model_must_be_a_chat_model_the_providers_know() {
        let dir = tempfile::tempdir().unwrap();
        let store = ProviderStore::load(dir.path().join("providers.json"), ProviderStore::builtin_catalog().unwrap(), &[]).unwrap();
        let p = store.add_from_template("gemini", None, None, Some("k".into()), Default::default(), None).unwrap();
        let ok = format!("{}::{}", p.id, p.models[0].id);
        assert!(check_worker_model(&store, &json!({"agents": {"workerModel": ok}})).is_ok());
        assert!(check_worker_model(&store, &json!({"agents": {"workerModel": ""}})).is_ok(), "empty: nothing to check");
        assert!(check_worker_model(&store, &json!({"agents": {"silentMinutes": 5}})).is_ok(), "a patch without the model");
        assert_eq!(check_worker_model(&store, &json!({"agents": {"workerModel": "gemini::nope"}})).unwrap_err(), "agents.workerModel: gemini::nope is not a model the providers know; pick one in Settings -> Subagents");
    }
}
