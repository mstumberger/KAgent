//! What the tracker needs of the daemon beyond the desktop (time-tracker.md sections 6 and 7): KAgent's own tickets, a desktop
//! notification and a voice. The real one is here; the tests have a fake that records what was asked.

use std::sync::Arc;

use async_trait::async_trait;

use crate::notify::{Channel, Notification, Notifier, Urgency};
use crate::tickets::{Filter, State, Tickets};

#[async_trait]
pub trait Env: Send + Sync {
    /// The project's most recent in-progress ticket of KAgent's own store; `folder` is the project's folder or inside it.
    fn in_progress(&self, folder: &str) -> Option<String>;
    /// A desktop notification (no Telegram: nothing of the tracker leaves the machine).
    async fn notify(&self, title: &str, body: &str, urgency: Urgency);
    /// The name of the Brain's provider when the Brain is a cloud model.
    fn brain_cloud(&self) -> Option<String>;
    /// Says `text` aloud: through an open live voice session, else the text-to-speech provider. False when nothing can speak.
    async fn say(&self, text: &str) -> bool;
}

pub struct RealEnv {
    pub tickets: Arc<Tickets>,
    pub notifier: Arc<Notifier>,
    pub speech: Arc<crate::speech::Speech>,
    pub providers: Arc<kagent_providers::ProviderStore>,
    pub settings: Arc<std::sync::RwLock<crate::settings::Settings>>,
}

/// The ticket of the most recently updated in-progress ticket among those whose project is `folder` or holds it (the nearest folder wins).
pub fn pick_in_progress(rows: &[(Option<String>, String, chrono::DateTime<chrono::Utc>)], folder: &str) -> Option<String> {
    let path = std::path::Path::new(folder);
    let best = rows.iter().filter_map(|(p, _, _)| p.as_deref()).filter(|p| path.starts_with(p)).max_by_key(|p| p.len())?;
    rows.iter().filter(|(p, _, _)| p.as_deref() == Some(best)).max_by_key(|(_, _, at)| *at).map(|(_, key, _)| key.clone())
}

#[async_trait]
impl Env for RealEnv {
    fn in_progress(&self, folder: &str) -> Option<String> {
        let listing = self.tickets.list(&Filter { state: Some(State::InProgress), ..Default::default() });
        let rows: Vec<_> = listing.tickets.into_iter().map(|t| (t.project, t.key, t.updated_at)).collect();
        pick_in_progress(&rows, folder)
    }

    async fn notify(&self, title: &str, body: &str, urgency: Urgency) {
        let _ = self.notifier.send(Notification { title: title.into(), body: body.into(), urgency, channels: vec![Channel::Desktop] }).await;
    }

    fn brain_cloud(&self) -> Option<String> {
        let chat = self.settings.read().unwrap().chat_model.clone();
        let r = self.providers.resolve(&chat).ok()?;
        (!kagent_providers::is_local_url(&r.provider.api.base_url)).then(|| r.provider.name.clone())
    }

    async fn say(&self, text: &str) -> bool {
        if crate::screen_watch::say::speak("", text) {
            return true;
        }
        let Ok(audio) = self.speech.speak(text, kagent_providers::voice::AudioFormat::Pcm).await else { return false };
        play(&audio.bytes, audio.rate).await
    }
}

/// Plays raw 16-bit mono PCM on the default output: `paplay` (PulseAudio or PipeWire), else `aplay`.
pub(crate) async fn play(pcm: &[u8], rate: u32) -> bool {
    use tokio::io::AsyncWriteExt;
    let rate_arg = format!("--rate={rate}");
    let rate_plain = rate.to_string();
    let tools: [(&str, Vec<&str>); 2] = [("paplay", vec!["--raw", &rate_arg, "--channels=1", "--format=s16le"]), ("aplay", vec!["-q", "-t", "raw", "-f", "S16_LE", "-r", &rate_plain, "-c", "1"])];
    for (tool, args) in tools {
        if kagent_core::tools::xdg::which(tool).is_none() {
            continue;
        }
        let Ok(mut child) = kagent_core::footprint::tokio_command(tool).args(&args).stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn() else { continue };
        if let Some(mut stdin) = child.stdin.take() {
            if stdin.write_all(pcm).await.is_err() {
                continue;
            }
        }
        return child.wait().await.is_ok_and(|s| s.success());
    }
    false
}
