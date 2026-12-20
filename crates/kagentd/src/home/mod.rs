//! Home Assistant (docs/specs/home-assistant.md): the owner's own server, over its REST API with a long-lived access token. Off until the
//! owner switches it on, on the screen. The token is kept with the origin it was entered for (section 3) and never leaves this module
//! except in the `Authorization` header of a request to that origin.

pub mod budget;
pub mod card;
pub mod client;
pub mod http;
pub mod outcome;
pub mod settings;
pub mod table;
pub mod text;
pub mod tool;

use std::sync::Arc;

use serde_json::{json, Value};

use crate::secrets::TokenStore;
use client::{Client, HaError};
use crate::web::SettingsCell;
use settings::{origin_of, HomeSection};

/// The longest token accepted (a long-lived access token is a JWT of a few hundred characters).
pub const TOKEN_MAX: usize = 4096;

pub struct Home {
    settings: SettingsCell,
    store: TokenStore,
    /// `(origin, token)` once read from the store; `Some(None)`: none is stored.
    secret: tokio::sync::Mutex<Option<Option<(String, String)>>>,
}

impl Home {
    pub fn new(settings: SettingsCell, store: TokenStore) -> Arc<Self> {
        Arc::new(Self { settings, store, secret: tokio::sync::Mutex::new(None) })
    }

    /// The section as it is now; the defaults (off) before the settings are loaded.
    pub fn config(&self) -> HomeSection {
        self.settings.get().map(|s| s.read().unwrap().home_config()).unwrap_or_default()
    }

    pub fn enabled(&self) -> bool {
        self.config().enabled
    }

    async fn secret(&self) -> Option<(String, String)> {
        let mut cached = self.secret.lock().await;
        if cached.is_none() {
            let read = match self.store.get().await {
                Ok(v) => v.and_then(|s| s.split_once('\n').map(|(o, t)| (o.trim().to_string(), t.trim().to_string()))).filter(|(o, t)| !o.is_empty() && !t.is_empty()),
                Err(e) => {
                    tracing::warn!("the Home Assistant token could not be read: {}", e.root_cause().to_string().chars().take(80).collect::<String>());
                    None
                }
            };
            *cached = Some(read);
        }
        cached.clone().flatten()
    }

    /// The token for the address now set, when one was entered for that origin.
    pub async fn token(&self) -> Option<String> {
        let origin = origin_of(&self.config().url);
        match self.secret().await {
            Some((o, t)) if !origin.is_empty() && o == origin => Some(t),
            _ => None,
        }
    }

    /// A client for the address now set, with its token; `NotConfigured` without either. Read by the tool and by Test.
    pub async fn client(&self) -> Result<Client, HaError> {
        let origin = self.config().origin().ok_or(HaError::NotConfigured("no address is set in Settings -> Home Assistant"))?;
        let token = self.token().await.ok_or(HaError::NotConfigured("no token is stored for this address in Settings -> Home Assistant"))?;
        Client::new(origin, &token)
    }

    /// Test connection (section 8): the API, the server's version and location, the number of entities. Works while the switch is off.
    pub async fn test(&self) -> Value {
        let fail = |e: HaError| json!({"ok": false, "message": e.to_string()});
        let c = match self.client().await {
            Ok(c) => c,
            Err(e) => return fail(e),
        };
        if let Err(e) = c.check().await {
            return fail(e);
        }
        let config = match c.config().await {
            Ok(v) => v,
            Err(e) => return fail(e),
        };
        let entities = match c.states().await {
            Ok(list) => list.len(),
            Err(e) => return fail(e),
        };
        let clean = |v: &Value| crate::net::guard::clean::line(v.as_str().unwrap_or(""), 60);
        let (version, location) = (clean(&config["version"]), clean(&config["location_name"]));
        let message = format!("Connected to Home Assistant {}{}: {entities} entities.", if version.is_empty() { "(version unknown)" } else { &version }, if location.is_empty() { String::new() } else { format!(" at {location}") });
        json!({"ok": true, "version": version, "location": location, "entities": entities, "message": message})
    }

    /// The owner's token for the address now set (never the agent's: no tool and no agent route reaches this).
    pub async fn set_token(&self, token: &str) -> Result<(), String> {
        let token = check_token(token)?;
        let origin = origin_of(&self.config().url);
        if origin.is_empty() {
            return Err("set the Home Assistant address first: the token is kept for that address only".into());
        }
        self.store.set(&format!("{origin}\n{token}")).await.map_err(|_| "the token could not be stored".to_string())?;
        *self.secret.lock().await = Some(Some((origin, token.to_string())));
        Ok(())
    }

    pub async fn clear_token(&self) -> Result<(), String> {
        self.store.clear().await.map_err(|_| "the token could not be cleared".to_string())?;
        *self.secret.lock().await = Some(None);
        Ok(())
    }

    /// What the page shows: the section, whether a token is stored for this address, and for which origin one is stored. Never the token.
    pub async fn view(&self) -> Value {
        let cfg = self.config();
        let stored = self.secret().await.map(|(o, _)| o);
        let origin = origin_of(&cfg.url);
        json!({
            "enabled": cfg.enabled,
            "url": cfg.url,
            "maxEntities": cfg.max_entities,
            "hasToken": stored.as_deref().is_some_and(|o| !origin.is_empty() && o == origin),
            "tokenFor": stored.unwrap_or_default(),
        })
    }
}

/// The group `home` follows the switch: off, its tool is neither offered to a model nor run (the agent's group gate).
pub fn gate(agent: &kagent_core::agent::Agent, home: Arc<Home>) {
    agent.set_group_gate(tool::GROUP, Arc::new(move || home.enabled()));
}

/// What a token may look like: one line of visible characters, no spaces, not longer than `TOKEN_MAX`.
pub fn check_token(token: &str) -> Result<&str, String> {
    let token = token.trim();
    if token.is_empty() {
        return Err("the token is empty".into());
    }
    if token.len() > TOKEN_MAX || !token.bytes().all(|b| (0x21..0x7f).contains(&b)) {
        return Err("the token is one line of text without spaces (a long-lived access token from your Home Assistant profile)".into());
    }
    Ok(token)
}

#[cfg(test)]
pub mod fake;
#[cfg(test)]
mod client_tests;
#[cfg(test)]
pub mod tests;
#[cfg(test)]
mod table_tests;
#[cfg(test)]
pub mod tool_tests;
#[cfg(test)]
pub mod agent_tests;
#[cfg(test)]
mod perm_tests;
#[cfg(test)]
mod voice_tests;
#[cfg(test)]
mod rule_tests;
#[cfg(test)]
mod marks_tests;
#[cfg(test)]
mod card_tests;
#[cfg(test)]
mod hook_tests;
#[cfg(test)]
mod carry_tests;
#[cfg(test)]
mod budget_tests;
