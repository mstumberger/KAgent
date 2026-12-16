//! The bot of the paired chat (bots.md sections 2 and 3): pairing, the commands, the
//! turns and their answers, and the buttons of the cards. It reaches Telegram through
//! `TelegramApi` and the agent through `BotAgent`, so its tests use fakes, and its
//! clock is passed in.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock, RwLock};
use std::time::{Duration, SystemTime};

use kagent_core::audit::AuditLog;
use kagent_core::protocol::AgentEvent;
use tokio::sync::broadcast;

use super::buttons::{Action, Buttons, CARD_TTL};
pub use commands::{command, Command, COMMANDS, HELP};
pub use runs::Follow;
use super::format;
use super::outgoing::{Outgoing, Redact};
use super::settings::{Pairing, PairingCode, CODE_TTL};
use super::strangers::Strangers;
use super::telegram_api::{Clock, Markup, RateLimiter, TelegramApi, Update};
use super::BotAgent;

/// At most this many turns a minute in the paired chat.
const TURNS_PER_MINUTE: usize = 3;
/// The session of the chat is titled so.
pub const SESSION_TITLE: &str = "Telegram";
/// How many sent cards a press may still refer to.
const CARDS_KEPT: usize = 256;
/// After this many wrong pairing codes the code is replaced and pairing is locked
/// (bots.md section 2, decision of 2026-11-27).
pub const WRONG_CODES: u32 = 5;
/// How long pairing stays locked after `WRONG_CODES` wrong codes.
pub const PAIRING_LOCK: Duration = Duration::from_secs(600);

const WORKING: &str = "Working on it...";
const NO_ANSWER: &str = "The agent gave no answer.";
/// `/status`: the doctor score, the open alerts and the running turns.
pub fn status_text(status: &super::Status) -> String {
    let doctor = match status.doctor {
        Some(score) => format!("Health: {score}/100"),
        None => "Health: not checked now".to_string(),
    };
    let runs = if status.runs > 0 { format!("\nActive runs: {}", status.runs) } else { String::new() };
    format!("{doctor}\nOpen alerts: {}\nRunning turns: {}{runs}", status.open_alerts, status.running)
}


/// A card this bot sent to the chat, so a press on its buttons can be answered.
struct Card {
    text: String,
}

/// The turn of one session that the chat waits for: its placeholder, and how many more messages were queued behind it.
#[derive(Default)]
struct Working {
    /// The message that says "Working on it...", when one could be sent.
    message: Option<i64>,
    queued: usize,
    /// The turn was asked for by a voice note (bots.md section 3.1): its answer may go back as a voice note.
    spoken: bool,
}

#[derive(Default)]
struct Inner {
    pairing: Option<Pairing>,
    /// The username of the bot the token belongs to.
    username: String,
    /// The session of the chat: `None` until its first message and after `/new`.
    session: Option<String>,
    code: Option<PairingCode>,
    /// Wrong pairing codes since the last lock or pairing.
    wrong_codes: u32,
    /// No code is checked before this time.
    locked_until: Option<SystemTime>,
    turns: RateLimiter,
    strangers: Option<Strangers>,
    /// The buttons that may still be pressed.
    buttons: Buttons,
    /// The chat the "/" menu was set for.
    commands_for: Option<i64>,
    /// The runs this chat follows (bots.md section 12).
    runs: HashMap<String, runs::RunChat>,
    /// What the next message of the owner is for.
    waiting: Option<runs::Waiting>,
    /// The questions of workers by the message that asks them: a reply to it is the answer.
    answers: HashMap<i64, (String, String)>,
    /// The whole of the last answer that was cut (redacted), for "more" (bots.md section 3).
    more: Option<String>,
    /// By session: the turn the chat is waiting for.
    working: HashMap<String, Working>,
    /// By key (a request id, or what `cards::ack_data` makes): the cards a press may still answer.
    cards: HashMap<String, Card>,
    /// The next update Telegram may send: the last one's id plus one.
    offset: Option<i64>,
    /// The messages the bot pinned, kept over a restart.
    pins: pinned::Pins,
}

/// What the daemon wires into the bot after it is made: the audit log, the events (toasts), the redactor.
#[derive(Default, Clone)]
pub(super) struct Wiring {
    pub audit: Option<Arc<AuditLog>>,
    pub events: Option<broadcast::Sender<AgentEvent>>,
    pub redact: Option<Redact>,
}

pub struct Bot {
    api: RwLock<Arc<dyn TelegramApi>>,
    wiring: RwLock<Wiring>,
    agent: Arc<dyn BotAgent>,
    clock: Arc<dyn Clock>,
    config_dir: PathBuf,
    inner: Mutex<Inner>,
    /// Market watch, when the daemon has it: the commands `/markets` and `/events` and the buttons of its alerts.
    pub(super) markets: OnceLock<Arc<dyn crate::markets::port::MarketsPort>>,
}

impl Bot {
    pub fn new(api: Arc<dyn TelegramApi>, agent: Arc<dyn BotAgent>, clock: Arc<dyn Clock>, config_dir: impl Into<PathBuf>) -> Arc<Self> {
        let config_dir = config_dir.into();
        let strangers = Strangers::load(&config_dir);
        let pins = pinned::Pins::load(&config_dir);
        Arc::new(Self {
            api: RwLock::new(api),
            wiring: RwLock::new(Wiring::default()),
            agent,
            clock,
            config_dir,
            inner: Mutex::new(Inner { turns: RateLimiter::new(TURNS_PER_MINUTE, Duration::from_secs(60)), strangers: Some(strangers), pins, ..Default::default() }),
            markets: OnceLock::new(),
        })
    }

    pub fn set_markets(&self, port: Arc<dyn crate::markets::port::MarketsPort>) {
        let _ = self.markets.set(port);
    }

    /// The audit log, the event stream and the redactor of the daemon.
    pub fn wire(&self, audit: Option<Arc<AuditLog>>, events: broadcast::Sender<AgentEvent>, redact: Redact) {
        *self.wiring.write().unwrap() = Wiring { audit, events: Some(events), redact: Some(redact) };
    }

    /// Telegram as the bot talks to it now: the client of the current token, behind the layer that every text passes
    /// (bots.md section 10): secrets out, long text cut, and no chat but the paired one.
    pub fn api(&self) -> Arc<dyn TelegramApi> {
        let redact: Redact = self.wiring.read().unwrap().redact.clone().unwrap_or_else(|| Arc::new(|text: &str| text.to_string()));
        let owner_chat = self.inner.lock().unwrap().pairing.as_ref().map(|p| p.chat_id);
        Arc::new(Outgoing { inner: self.api.read().unwrap().clone(), owner_chat, redact })
    }

    /// A new token: the bot talks to Telegram through this from now on.
    pub fn set_api(&self, api: Arc<dyn TelegramApi>) {
        *self.api.write().unwrap() = api;
        self.inner.lock().unwrap().commands_for = None;
    }

    pub fn paired(&self) -> Option<Pairing> {
        self.inner.lock().unwrap().pairing.clone()
    }

    /// The username of the bot the token belongs to, as a new pairing records it.
    pub fn username(&self) -> String {
        self.inner.lock().unwrap().username.clone()
    }

    pub fn set_username(&self, username: &str) {
        self.inner.lock().unwrap().username = username.trim_start_matches('@').to_string();
    }

    /// Pair the chat for good: the file first, then memory.
    pub fn pair(&self, pairing: Pairing) -> anyhow::Result<()> {
        pairing.save(&self.config_dir)?;
        let mut inner = self.inner.lock().unwrap();
        inner.pairing = Some(pairing);
        inner.session = None;
        Ok(())
    }

    /// Forget the chat, its session and its cards.
    pub fn unpair(&self) -> anyhow::Result<()> {
        Pairing::forget(&self.config_dir)?;
        let mut inner = self.inner.lock().unwrap();
        inner.pairing = None;
        inner.session = None;
        inner.cards.clear();
        inner.buttons.forget_all();
        inner.commands_for = None;
        inner.runs.clear();
        inner.waiting = None;
        inner.answers.clear();
        // What a turn of his was waiting for goes with him: its answer is not sent (the send layer has no chat to send to).
        inner.working.clear();
        Ok(())
    }

    /// The pairing the daemon kept, read when the bot starts.
    pub fn restore(&self) -> Option<Pairing> {
        let pairing = Pairing::load(&self.config_dir);
        self.inner.lock().unwrap().pairing = pairing.clone();
        pairing
    }

    /// A new pairing code; it replaces the one before.
    /// While pairing is locked, the code is good for ten minutes from the end of the lock.
    pub fn ask_code(&self, now: SystemTime) -> PairingCode {
        let mut code = PairingCode::new(now);
        let mut inner = self.inner.lock().unwrap();
        if let Some(until) = inner.locked_until.filter(|t| *t > now) {
            code.expires_at = until + CODE_TTL;
        }
        inner.code = Some(code.clone());
        code
    }

    /// The code still waiting at `now`; one that expired is dropped.
    pub fn code(&self, now: SystemTime) -> Option<PairingCode> {
        let mut inner = self.inner.lock().unwrap();
        if inner.code.as_ref().is_some_and(|c| c.expired(now)) {
            inner.code = None;
        }
        inner.code.clone()
    }

    /// Until when pairing is locked after too many wrong codes, while it is.
    pub fn pairing_locked_until(&self, now: SystemTime) -> Option<SystemTime> {
        self.inner.lock().unwrap().locked_until.filter(|t| *t > now)
    }

    /// The offset of the next `getUpdates`: in memory, so a restart reads what Telegram still holds.
    pub fn offset(&self) -> Option<i64> {
        self.inner.lock().unwrap().offset
    }

    /// `update` was handled: the next poll starts after it.
    pub fn handled(&self, update: &Update) {
        self.inner.lock().unwrap().offset = Some(update.update_id + 1);
    }

    /// Send a card (a forwarded approval, a pushed alert) with its buttons (a label and an action each), and keep it for a press.
    pub async fn card(&self, chat: i64, key: &str, text: &str, rows: Vec<Vec<(String, Action)>>) -> Result<(), super::telegram_api::ApiError> {
        let text = format::cut(text, format::MAX_INPUT).to_string();
        let message = self.send_buttons(chat, &text, Markup::None, rows, CARD_TTL).await?;
        let mut inner = self.inner.lock().unwrap();
        if inner.cards.len() >= CARDS_KEPT {
            inner.cards.clear();
        }
        inner.cards.insert(key.to_string(), Card { text });
        let _ = message;
        Ok(())
    }

    /// A new message with buttons: the keyboard is made first, and its token is told the message once it is sent.
    pub async fn send_buttons(&self, chat: i64, text: &str, markup: Markup, rows: Vec<Vec<(String, Action)>>, ttl: Duration) -> Result<i64, super::telegram_api::ApiError> {
        let (keyboard, group) = self.inner.lock().unwrap().buttons.mint(chat, ttl, self.clock.now(), rows);
        match self.api().send_message(chat, text, markup, Some(keyboard)).await {
            Ok(sent) => {
                self.inner.lock().unwrap().buttons.attach(group, sent.message_id);
                Ok(sent.message_id)
            }
            Err(e) => {
                self.inner.lock().unwrap().buttons.forget(group);
                Err(e)
            }
        }
    }

    /// The text of a message of the bot replaced, with new buttons (or none); the buttons it had are dead.
    pub async fn edit_buttons(&self, chat: i64, message: i64, text: &str, markup: Markup, rows: Vec<Vec<(String, Action)>>, ttl: Duration) -> Result<(), super::telegram_api::ApiError> {
        let (keyboard, group) = {
            let mut inner = self.inner.lock().unwrap();
            inner.buttons.forget_message(chat, message);
            let (keyboard, group) = inner.buttons.mint(chat, ttl, self.clock.now(), rows);
            inner.buttons.attach(group, message);
            (keyboard, group)
        };
        let keyboard = (!keyboard.0.is_empty()).then_some(keyboard);
        let sent = self.api().edit_message_text(chat, message, text, markup, keyboard).await;
        if sent.is_err() {
            self.inner.lock().unwrap().buttons.forget(group);
        }
        sent.map(|_| ())
    }

    /// The card is over (answered, or its turn ended): a later press is "Already resolved".
    pub fn card_gone(&self, key: &str) {
        self.inner.lock().unwrap().cards.remove(key);
    }

    /// A text of the bot's own, plain, in a new message.
    pub async fn say(&self, chat: i64, text: &str) {
        if let Err(e) = self.api().send_message(chat, format::cut(text, format::MAX_INPUT), Markup::None, None).await {
            tracing::warn!("telegram: not sent: {e}");
        }
    }
}

mod commands;
mod menu;
mod hear;
mod owner;
mod pairing;
mod pinned;
#[cfg(test)]
mod pinned_tests;
mod press;
mod run_press;
mod runs;
mod turns;

#[cfg(test)]
mod photo_tests;
#[cfg(test)]
mod voice_tests;
#[cfg(test)]
mod tests;

impl Bot {
    /// Whether a turn the chat started still runs in `session`: a call it makes was caused by the owner's words here.
    pub fn is_working(&self, session: &str) -> bool {
        self.inner.lock().unwrap().working.contains_key(session)
    }
}
