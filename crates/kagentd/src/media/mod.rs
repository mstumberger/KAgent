//! Models that make things (media.md sections 3, 4 and 9): the tools `create_image`, `create_audio`, `transcribe`, `create_video` and `create_music`, the services they
//! share and the cell the daemon fills once everything exists. Every result is an Artifact of the conversation; nothing here sends a
//! file anywhere.

pub mod audio;
pub mod budget;
pub mod estimate;
pub mod fetch;
pub mod image;
pub mod jobs;
pub mod jobs_api;
pub mod jobtool;
pub mod music;
pub mod recipe;
pub mod recipe_run;
pub mod recipes_api;
pub mod settings;
pub mod video;
#[cfg(test)]
mod fake;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_audio;
#[cfg(test)]
mod tests_budget;
#[cfg(test)]
mod tests_jobs;
#[cfg(test)]
mod tests_jobs_more;
#[cfg(test)]
mod tests_jobs_books;
#[cfg(test)]
mod tests_jobs_safe;
#[cfg(test)]
mod tests_jobs_start;
#[cfg(test)]
mod tests_jobs_moves;
#[cfg(test)]
mod tests_jobs_keep;
#[cfg(test)]
mod tests_jobs_said;
#[cfg(test)]
mod tests_jobs_gone;
#[cfg(test)]
mod tests_jobs_third;
#[cfg(test)]
mod tests_jobs_fourth;
#[cfg(test)]
mod tests_jobtools;
#[cfg(test)]
mod tests_jobs_api;
#[cfg(test)]
mod tests_conversation;
#[cfg(test)]
mod tests_local_speech;
#[cfg(test)]
mod tests_recipe;
#[cfg(test)]
mod tests_rule;

use std::sync::{Arc, OnceLock, RwLock};

use kagent_core::model::CallSource;
use kagent_core::protocol::Usage;
use kagent_core::session::artifacts::ArtifactRef;
use kagent_core::session::SessionStore;
use kagent_providers::usage::UsageSink;
use kagent_providers::ProviderStore;

use crate::settings::Settings;
use crate::speech::Speech;
use crate::usage::UsageHub;
use crate::web::transport::Transport;

pub type MediaCell = Arc<OnceLock<Arc<Media>>>;

/// What the tools of this module share.
pub struct Media {
    pub providers: Arc<ProviderStore>,
    pub settings: Arc<RwLock<Settings>>,
    pub sessions: SessionStore,
    pub usage: Arc<UsageHub>,
    /// The speech providers of `voice-providers.md`: `create_audio` and `transcribe` go through them.
    pub speech: Arc<Speech>,
    /// The web tools' transport: a URL in an answer of an image provider is fetched through its guard.
    pub transport: Transport,
    /// For the requests to a provider: no redirect, so a key in a header never travels to another host.
    pub http: reqwest::Client,
    /// The skills library: recipes are skills (media.md section 8.5). Set once by the daemon (and by a test that runs recipes).
    pub skills: OnceLock<Arc<crate::skills::SkillHub>>,
    /// The daemon's events: the notice of a conversation limit (media.md section 8.8), the changes of a media job (section 9.2). Set once;
    /// a test without it sends none.
    pub events: OnceLock<tokio::sync::broadcast::Sender<kagent_core::protocol::AgentEvent>>,
    /// The adapter of media jobs by provider id: Gemini's Interactions API unless a test sets a fake.
    pub job_adapter: OnceLock<jobs::AdapterFn>,
    /// Tells a session that its media job ended (`Agent::notify`). Set once by the daemon.
    pub job_notify: OnceLock<jobs::NotifyFn>,
    /// One lock per job: a poll, a keep, a submit that finished at once and the forgetting of a conversation take it, so a long download
    /// of one job never holds up another (review M1).
    pub job_locks: std::sync::Mutex<std::collections::HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
    /// The jobs whose submit is on its way now (review 2, SH1): the sweep of old `submitting` rows leaves them to their own task.
    pub submits_in_flight: std::sync::Mutex<std::collections::HashSet<String>>,
    /// One answer of a media job read and decoded at a time, for the whole daemon (review 2: a 140 MB answer is held as text while it
    /// is decoded, so 4 jobs at once could hold about 1 GB).
    pub downloads: Arc<tokio::sync::Semaphore>,
    /// Jobs of a deleted conversation whose lock a poll still held: the runner forgets them when it is free (review 2, SH5).
    pub doomed: std::sync::Mutex<std::collections::HashMap<String, jobs::Doomed>>,
}

impl Media {
    pub fn new(providers: Arc<ProviderStore>, settings: Arc<RwLock<Settings>>, sessions: SessionStore, usage: Arc<UsageHub>, speech: Arc<Speech>, transport: Transport) -> Arc<Self> {
        let http = reqwest::Client::builder().redirect(reqwest::redirect::Policy::none()).connect_timeout(std::time::Duration::from_secs(10)).build().expect("reqwest client");
        Arc::new(Self { providers, settings, sessions, usage, speech, transport, http, skills: OnceLock::new(), events: OnceLock::new(), job_adapter: OnceLock::new(), job_notify: OnceLock::new(), job_locks: Default::default(), submits_in_flight: Default::default(), downloads: Arc::new(tokio::sync::Semaphore::new(1)), doomed: Default::default() })
    }

    /// `imageModel` of the settings: a model ref, or empty.
    pub fn image_model(&self) -> String {
        self.settings.read().unwrap().extra.get("imageModel").and_then(serde_json::Value::as_str).unwrap_or("").to_string()
    }

    /// `videoModel` of the settings: a model ref, or empty (media.md section 9.4).
    pub fn video_model(&self) -> String {
        self.settings.read().unwrap().extra.get("videoModel").and_then(serde_json::Value::as_str).unwrap_or("").to_string()
    }

    /// `musicModel` of the settings: a model ref, or empty.
    pub fn music_model(&self) -> String {
        self.settings.read().unwrap().extra.get("musicModel").and_then(serde_json::Value::as_str).unwrap_or("").to_string()
    }

    /// The windows hear of every change of a job (`mediaJob`, api.md section 19.1).
    pub(crate) fn job_event(&self, row: &crate::usage::media_jobs::JobRow) {
        if let Some(tx) = self.events.get() {
            let artifact = (row.state == "done").then(|| row.artifact.clone()).flatten();
            let _ = tx.send(kagent_core::protocol::AgentEvent::MediaJob { job_id: row.id.clone(), session_id: row.session.clone(), state: row.state.clone(), artifact });
        }
    }

    /// One request of a model through KAgent (usage.md): the provider, the model, and no tokens.
    pub fn count(&self, provider: &str, model: &str) {
        self.usage.counted(provider, model, CallSource::Chat, &Usage::default());
    }
}

/// The line of markers a result ends with (media.md section 2), one per artifact.
pub fn markers(artifacts: &[ArtifactRef]) -> String {
    artifacts.iter().map(ArtifactRef::marker).collect::<Vec<_>>().join("\n")
}

/// "a" or the count as a word of the result: `1 image`, `2 images`.
pub fn plural(n: usize, one: &str) -> String {
    if n == 1 { format!("1 {one}") } else { format!("{n} {one}s") }
}
