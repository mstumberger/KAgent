//! Named credentials (routes.md section 4) and the route source (routes.md section 2): the store's part of routes. A credential is
//! a key with a name beside the provider's own; a concrete ref may name one (`gemini#work::model`). Keys stay in the keyring and are
//! never in a view, a log line or a `Debug`.

use std::sync::Arc;

use super::{ProviderStore, SECRET_SERVICE};
use crate::config::Credential;

/// The provider id a route ref carries: `route::<name>`.
pub const ROUTE_PROVIDER: &str = "route";

/// A route name to its ordered concrete refs, as the daemon's route book gives them now.
pub type RouteSource = Arc<dyn Fn(&str) -> Option<Vec<String>> + Send + Sync>;

/// `gemini#work` is the provider `gemini` and its credential `work`.
pub fn split_account(part: &str) -> (&str, Option<&str>) {
    match part.split_once('#') {
        Some((p, c)) if !c.is_empty() => (p, Some(c)),
        _ => (part, None),
    }
}

/// A credential's or a route's name: 1 to 32 characters of `A-Z a-z 0-9 . _ -`.
pub fn valid_name(name: &str) -> bool {
    !name.is_empty() && name.chars().count() <= 32 && name.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
}

/// The id of a credential's keyring entry.
pub(super) fn keyring_id(provider: &str, name: &str) -> String {
    format!("{provider}#{name}")
}

impl ProviderStore {
    /// The daemon's routes: asked for the entries of a route name.
    pub fn set_route_source(&self, source: RouteSource) {
        *self.routes.write().unwrap() = Some(source);
    }

    /// The concrete refs of a route ref, `None` when `model_ref` is not a route ref, an error for a route that is not known.
    pub(crate) fn route_entries(&self, model_ref: &str) -> anyhow::Result<Option<Vec<String>>> {
        let Some((ROUTE_PROVIDER, name)) = super::split_ref(model_ref) else { return Ok(None) };
        let source = self.routes.read().unwrap().clone();
        let entries = source.and_then(|f| f(name)).ok_or_else(|| anyhow::anyhow!("unknown route '{name}' in '{model_ref}'"))?;
        Ok(Some(entries))
    }

    /// Put a credential's key loaded from the keyring back into memory (no save).
    pub fn restore_credential_key(&self, provider: &str, name: &str, key: String) {
        if let Some(c) = self.file.write().unwrap().credentials.get_mut(provider).and_then(|l| l.iter_mut().find(|c| c.name == name)) {
            c.api_key = key;
        }
    }

    /// `[{name, hasKey}]` of a provider: never a key, not even masked.
    pub fn credentials(&self, provider: &str) -> Vec<serde_json::Value> {
        let file = self.file.read().unwrap();
        file.credentials.get(provider).into_iter().flatten().map(|c| serde_json::json!({"name": c.name, "hasKey": !c.api_key.is_empty()})).collect()
    }

    /// The names of a provider's credentials.
    pub fn credential_names(&self, provider: &str) -> Vec<String> {
        self.file.read().unwrap().credentials.get(provider).into_iter().flatten().map(|c| c.name.clone()).collect()
    }

    /// Add a credential: a valid name, not held yet, and a key.
    pub fn add_credential(&self, provider: &str, name: &str, key: &str) -> anyhow::Result<()> {
        anyhow::ensure!(valid_name(name), "a name is 1 to 32 characters of letters, digits, '.', '_' and '-'");
        anyhow::ensure!(!key.trim().is_empty(), "the key is empty");
        {
            let mut file = self.file.write().unwrap();
            anyhow::ensure!(file.providers.contains_key(provider), "unknown provider {provider}");
            let list = file.credentials.entry(provider.to_string()).or_default();
            anyhow::ensure!(!list.iter().any(|c| c.name == name), "provider {provider} has a credential named '{name}'");
            anyhow::ensure!(list.len() < 8, "a provider holds at most 8 credentials");
            list.push(Credential { name: name.to_string(), api_key: key.trim().to_string(), api_key_ref: None });
        }
        if let Err(e) = self.save() {
            self.drop_credential(provider, name);
            return Err(e);
        }
        Ok(())
    }

    /// Remove a credential and its keyring entry. `Ok(false)`: there was none.
    pub fn remove_credential(&self, provider: &str, name: &str) -> anyhow::Result<bool> {
        let removed = self.drop_credential(provider, name);
        let Some(c) = removed else { return Ok(false) };
        if c.api_key_ref.as_deref() == Some(SECRET_SERVICE) {
            if let Some(sink) = self.secrets.read().unwrap().as_ref() {
                sink.delete(&keyring_id(provider, name));
            }
        }
        self.save()?;
        Ok(true)
    }

    fn drop_credential(&self, provider: &str, name: &str) -> Option<Credential> {
        let mut file = self.file.write().unwrap();
        let list = file.credentials.get_mut(provider)?;
        let at = list.iter().position(|c| c.name == name)?;
        let c = list.remove(at);
        if list.is_empty() {
            file.credentials.remove(provider);
        }
        Some(c)
    }
}

#[cfg(test)]
mod tests;
