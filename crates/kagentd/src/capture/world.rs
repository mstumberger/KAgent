//! What the capture routes need to know about the rest of the daemon, behind one trait so the tests need no daemon: the projects the
//! owner may name, and which provider the Brain's text goes to.

use std::sync::{Arc, RwLock};

use async_trait::async_trait;
use kagent_providers::ProviderStore;
use serde::Serialize;

use crate::settings::Settings;
use crate::tickets::{Filter, Tickets};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectRef {
    pub name: String,
    pub path: String,
}

/// Who sees the text of a conversation that starts from a capture (extension.md section 5.3).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Brain {
    pub provider_id: String,
    pub provider: String,
    pub model: String,
    pub local: bool,
}

#[async_trait]
pub trait World: Send + Sync {
    /// The projects by name, the first of two with one name wins.
    async fn projects(&self) -> Vec<ProjectRef>;
    /// The Brain of a new conversation, or `None` when `chatModel` names no provider that exists.
    fn brain(&self) -> Option<Brain>;
}

/// The daemon's own: the projects with tickets, then the folders that look like projects (`GET /api/projects`).
pub struct DaemonWorld {
    pub tickets: Arc<Tickets>,
    pub settings: Arc<RwLock<Settings>>,
    pub providers: Arc<ProviderStore>,
}

#[async_trait]
impl World for DaemonWorld {
    async fn projects(&self) -> Vec<ProjectRef> {
        let mut out: Vec<ProjectRef> = Vec::new();
        let mut add = |name: String, path: String| {
            if !name.is_empty() && !name.eq_ignore_ascii_case("inbox") && !out.iter().any(|p| p.name == name) {
                out.push(ProjectRef { name, path });
            }
        };
        for p in self.tickets.list(&Filter::default()).projects {
            if let Some(path) = p.path {
                add(p.name, path);
            }
        }
        let settings = self.settings.read().unwrap().clone();
        let found = crate::project_api::projects(&settings).await;
        for p in found["projects"].as_array().into_iter().flatten() {
            add(p["name"].as_str().unwrap_or("").to_string(), p["path"].as_str().unwrap_or("").to_string());
        }
        out
    }

    fn brain(&self) -> Option<Brain> {
        let model_ref = self.settings.read().unwrap().chat_model.clone();
        let (provider_id, model) = kagent_providers::store::split_ref(&model_ref)?;
        let p = self.providers.provider(provider_id)?;
        Some(Brain { provider_id: p.id.clone(), provider: p.name.clone(), model: model.to_string(), local: kagent_providers::is_local_url(&p.api.base_url) })
    }
}
