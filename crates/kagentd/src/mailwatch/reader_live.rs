//! The reader's two doors to the rest of the daemon (mail-watch.md sections 6 and 8): the model, behind the reserve, the spending rules
//! and a time limit; and the conversation and the notifications an answer goes to.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use chrono::{DateTime, Local};
use kagent_core::agent::routes::{Routes, WalkAsk};
use kagent_core::agent::spend::rules::{input_cost, judge, Judge, Verdict};
use kagent_core::agent::spend::{Priced, Spend};
use kagent_core::agent::Agent;
use kagent_core::atomic::{write_with, Options};
use kagent_core::model::{CallSource, ModelClient, ModelOptions, ModelRequest, ModelResponse, CALL_SOURCE};
use kagent_core::protocol::{AgentEvent, Message, Via};
use kagent_core::session::SessionOrigin;
use serde::{Deserialize, Serialize};
use tokio::sync::{broadcast, mpsc};
use tokio_util::sync::CancellationToken;

use super::reader::{Ask, Brain, Desk};
use super::{Deliver, Watch};
use crate::notify::{Channel, Notification, Urgency};
use crate::tasks::runner::Deliverer;

pub const NO_MODEL_NOW: &str = "the watch's model is off, unknown or out of its limit";
pub const NO_PRICE: &str = "the price of the watch's model is unknown and it is not a local model";
pub const SPENDING: &str = "the spending rules do not allow the request";
pub const NOT_ANSWERED: &str = "the model did not answer";
pub const TOO_SLOW: &str = "the model did not answer in time";
pub const NOT_STORED: &str = "the answer could not be stored in a conversation";
/// How long one request of a reader may take.
pub const LIMIT: Duration = Duration::from_secs(600);

pub struct LiveBrain {
    pub model: Arc<dyn ModelClient>,
    pub spend: Arc<dyn Spend>,
    pub routes: Arc<dyn Routes>,
    /// How long one request may take.
    pub limit: Duration,
}

#[async_trait]
impl Brain for LiveBrain {
    async fn ask(&self, ask: &Ask<'_>) -> Result<ModelResponse, &'static str> {
        // What the money is counted against: the watch, never a conversation of the owner's.
        let conversation = format!("mail-watch-{}", ask.watch);
        // Unattended: the reserve applies (routes.md section 6.2). Nothing is recorded by asking.
        let walk = self.routes.peek(&WalkAsk { session_id: &conversation, turn_id: "", model_ref: ask.model, fallback_ref: "", unattended: true, project: None });
        let step = walk.steps.into_iter().next().ok_or(NO_MODEL_NOW)?;
        match self.spend.price(&step.model_ref) {
            Priced::Free => {}
            Priced::Unseen(_) => return Err(NO_PRICE),
            Priced::Input(per_m) => {
                let chars = ask.system.chars().count() + ask.messages.iter().map(|m| m.content.chars().count()).sum::<usize>();
                let tokens = (chars as u64).div_ceil(3);
                let caps = self.spend.caps();
                // Nobody can answer a card: over the ask line it is not sent.
                let asked = Judge { caps: &caps, estimate: input_cost(tokens, per_m), spent: self.spend.spent(&conversation), attended: false, cover: None, wrapping: true };
                if judge(&asked) != Verdict::Send {
                    return Err(SPENDING);
                }
            }
        }
        let request = ModelRequest {
            model_ref: step.model_ref.clone(),
            system: ask.system.clone(),
            messages: ask.messages.clone(),
            // Exactly what the reader declared: for a sender without tools, none.
            tools: ask.tools.clone(),
            // The limit of an answer is the route's own, if it has one; what is kept of the answer is cut by the reader.
            options: ModelOptions { max_output_tokens: step.max_output_tokens, ..ModelOptions::default() },
            layout: Default::default(),
        };
        let cancel = CancellationToken::new();
        let _end = cancel.clone().drop_guard();
        let (deltas, _) = mpsc::unbounded_channel();
        let call = CALL_SOURCE.scope(CallSource::Task, self.model.complete(request, deltas, cancel.clone()));
        let answer = match tokio::time::timeout(self.limit, call).await {
            Err(_) => return Err(TOO_SLOW),
            Ok(Err(e)) => {
                tracing::warn!(watch = %ask.watch, "the reader's model failed: {e:#}");
                return Err(NOT_ANSWERED);
            }
            Ok(Ok(answer)) => answer,
        };
        self.spend.answered(&conversation, &step.model_ref, &answer.usage);
        Ok(answer)
    }
}

/// Which conversation holds a watch's answers of one local day: `<data>/mail-watch/sessions/<watch>.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Today {
    day: String,
    session: String,
}

pub struct LiveDesk {
    pub agent: Arc<Agent>,
    pub deliver: Arc<dyn Deliverer>,
    pub redact: Arc<dyn Fn(&str) -> String + Send + Sync>,
    pub events: broadcast::Sender<AgentEvent>,
    /// `<data>/mail-watch/sessions`.
    pub dir: PathBuf,
    pub now: Arc<dyn Fn() -> DateTime<Local> + Send + Sync>,
}

impl LiveDesk {
    /// Today's conversation of the watch, made when there is none (or the owner deleted it).
    async fn session(&self, watch: &Watch) -> anyhow::Result<String> {
        let path = self.dir.join(format!("{}.json", watch.id));
        let day = (self.now)().format("%Y-%m-%d").to_string();
        let known: Option<Today> = std::fs::read(&path).ok().and_then(|raw| serde_json::from_slice(&raw).ok());
        if let Some(today) = known.filter(|t| t.day == day) {
            if self.agent.store().meta(&today.session).await.is_ok_and(|m| m.origin == SessionOrigin::Mail) {
                return Ok(today.session);
            }
        }
        let title = format!("Mail: {}", watch.name);
        let made = self.agent.store().create_with(&title, SessionOrigin::Mail, None).await?;
        std::fs::create_dir_all(&self.dir)?;
        write_with(&path, &serde_json::to_vec_pretty(&Today { day, session: made.id.clone() })?, Options::PRIVATE_SYNCED)?;
        let _ = self.events.send(AgentEvent::SessionUpdated { session_id: made.id.clone(), title });
        Ok(made.id)
    }
}

#[async_trait]
impl Desk for LiveDesk {
    fn redact(&self, text: &str) -> String {
        (self.redact)(text)
    }

    async fn keep(&self, watch: &Watch, text: &str) -> Result<String, &'static str> {
        let stored = async {
            let session = self.session(watch).await?;
            // A turn the owner started there ends first; the answer itself starts none.
            while self.agent.is_running(&session).await {
                let _ = self.agent.wait_idle(&session).await;
            }
            let text = format!("{}\nA mailbox watch read a message. {text}", crate::web::fetch::UNTRUSTED);
            self.agent.append_external(&session, vec![Message::user(text).with_via(Via::Agent)]).await?;
            anyhow::Ok(session)
        };
        match stored.await {
            Ok(session) => {
                let _ = self.events.send(AgentEvent::MailRead { watch: watch.id.clone(), session: session.clone() });
                Ok(session)
            }
            Err(e) => {
                tracing::warn!(watch = %watch.id, "a reader's answer could not be stored: {e:#}");
                Err(NOT_STORED)
            }
        }
    }

    async fn notify(&self, channel: Deliver, title: &str, body: &str) {
        let channel = match channel {
            Deliver::Desktop => Channel::Desktop,
            Deliver::Telegram => Channel::Telegram,
            Deliver::Session => return,
        };
        self.deliver.deliver(Notification { title: title.into(), body: body.into(), urgency: Urgency::Normal, channels: vec![channel] }).await;
    }
}
