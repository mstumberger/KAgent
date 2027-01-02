//! The masked secret request (secret-request.md): the agent asks, the owner types the value on a card in the window, the keyring keeps
//! it, and the model gets a reference. The value passes through here once: from the route to the redactor and the keyring.

pub mod http;
pub mod run;
pub mod tool;
#[cfg(test)]
pub(crate) mod tests;
#[cfg(test)]
mod tests_cut;
#[cfg(test)]
mod tests_door;
#[cfg(test)]
mod tests_one;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use kagent_core::audit::{AuditKind, AuditLog};
use kagent_core::permission::Origin;
use kagent_core::protocol::AgentEvent;
use kagent_core::tool::CallSite;
use serde_json::json;
use tokio::sync::{broadcast, oneshot};
use tokio_util::sync::CancellationToken;

use crate::secrets::all::{self, Kept};

/// The keyring kind of this feature: a reference can name nothing else of KAgent's.
pub const KIND: &str = "agent-secret";
pub const WAIT: Duration = Duration::from_secs(300);
pub const MAX_BYTES: usize = 4096;
/// Under this the redactor cannot mask a value reliably.
pub const MIN_CHARS: usize = 6;
const LABEL: &str = "KAgent secret for the agent";

/// Why a route refused: the status and fixed words, never the body.
pub type Refused = (u16, &'static str);
/// No keyring answers, or this instance has a home of its own and uses none: nothing is kept, so nothing is looked up.
pub const NO_KEYRING_HERE: Refused = (503, "no keyring answers, so no secret is kept here");
pub const NO_CARD: Refused = (404, "no card waits for a secret with this id");
pub const BAD_VALUE: Refused = (400, "the secret is text of 6 characters to 4096 bytes without a NUL character");
pub const BAD_NAME: Refused = (400, "a name is 1 to 40 characters of a-z, 0-9, - and _");

/// A typed value: its bytes are overwritten when it is dropped, and it never prints.
pub struct Value(String);

impl Drop for Value {
    fn drop(&mut self) {
        // SAFETY: zero bytes are valid UTF-8, and the pointers are into the string's own buffer.
        for b in unsafe { self.0.as_bytes_mut() } {
            unsafe { std::ptr::write_volatile(b, 0) };
        }
    }
}

/// Where the values are kept. The keyring; a table in a test.
#[async_trait]
pub trait Vault: Send + Sync {
    async fn ready(&self) -> bool;
    async fn has(&self, name: &str) -> anyhow::Result<bool>;
    /// The value, for the one program that is given it.
    async fn get(&self, name: &str) -> anyhow::Result<Option<String>>;
    async fn set(&self, name: &str, value: &str) -> anyhow::Result<()>;
    async fn delete(&self, name: &str) -> anyhow::Result<()>;
    /// Every name with its value, to tell the redactor at start.
    async fn all(&self) -> anyhow::Result<Vec<(String, String)>>;
}

pub struct Keyring;

fn item(name: &str, value: &str) -> Kept {
    // The name is in the label too: a keyring that replaced an entry by its label would else put one secret over another.
    Kept { kind: KIND.into(), id: name.into(), label: format!("{LABEL}: {name}"), value: value.into() }
}

#[async_trait]
impl Vault for Keyring {
    async fn ready(&self) -> bool {
        all::answers().await
    }

    async fn has(&self, name: &str) -> anyhow::Result<bool> {
        Ok(all::now(&item(name, "")).await?.is_some())
    }

    async fn get(&self, name: &str) -> anyhow::Result<Option<String>> {
        all::now(&item(name, "")).await
    }

    async fn set(&self, name: &str, value: &str) -> anyhow::Result<()> {
        all::keep(&item(name, value)).await
    }

    async fn delete(&self, name: &str) -> anyhow::Result<()> {
        all::forget(&item(name, "")).await
    }

    async fn all(&self) -> anyhow::Result<Vec<(String, String)>> {
        if !all::uses_keyring() {
            return Ok(Vec::new());
        }
        Ok(all::all().await?.unwrap_or_default().into_iter().filter(|k| k.kind == KIND).map(|k| (k.id, k.value)).collect())
    }
}

pub fn name_ok(name: &str) -> bool {
    (1..=40).contains(&name.len()) && name.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
}

/// How a request ended, for the tool.
#[derive(Debug, PartialEq, Eq)]
pub enum Asked {
    Stored,
    NotGiven,
    NoKeyring,
    Failed,
    /// Another card of this conversation waits: one at a time.
    Busy,
}

/// How long the keyring may take to store a typed value (it can wait to be unlocked): as a backup's keyring calls.
pub(super) const STORE_WAIT: Duration = Duration::from_secs(120);

/// A card that waits. Dropped, it is no longer waited for and the window is told to close it.
struct Card<'a> {
    of: &'a SecretRequests,
    session: &'a str,
    id: &'a str,
    name: &'a str,
    reason: &'a str,
    replace: bool,
}

impl Drop for Card<'_> {
    fn drop(&mut self) {
        self.of.waiting.lock().unwrap().remove(self.id);
        self.of.asked.lock().unwrap().remove(self.id);
        self.of.send(self.session, self.id, self.name, self.reason, self.replace, "closed");
    }
}

pub struct SecretRequests {
    waiting: Mutex<HashMap<String, oneshot::Sender<Value>>>,
    /// The cards that wait, as their event says them: for a window that opens or loads again while one waits. Never a value.
    asked: Mutex<HashMap<String, (u64, serde_json::Value)>>,
    /// Counts the cards, so they are listed in the order they were asked.
    order: std::sync::atomic::AtomicU64,
    vault: Arc<dyn Vault>,
    events: broadcast::Sender<AgentEvent>,
    audit: Option<Arc<AuditLog>>,
    pub wait: Duration,
    /// Where the words of a call came from and what started its turn, as the agent said it when the call was assessed (`saw`).
    seen: Mutex<HashMap<(String, String), Turn>>,
    /// The names whose value is on its way into the keyring.
    storing: Arc<Mutex<std::collections::HashSet<String>>>,
}

/// Where the words of a turn came from, and what started it when that was not a message of the owner.
type Turn = (Origin, Option<&'static str>);

impl SecretRequests {
    pub fn new(vault: Arc<dyn Vault>, events: broadcast::Sender<AgentEvent>, audit: Option<Arc<AuditLog>>) -> Self {
        Self { waiting: Mutex::default(), asked: Mutex::default(), order: Default::default(), vault, events, audit, wait: WAIT, seen: Mutex::default(), storing: Default::default() }
    }

    /// The agent assessed a call of one of the two tools: what its turn is, is kept for the call (`Tool::assess_for`).
    pub fn saw(&self, site: &CallSite<'_>) {
        let mut seen = self.seen.lock().unwrap();
        if seen.len() > 256 {
            seen.clear();
        }
        seen.insert((site.session_id.to_string(), site.call_id.to_string()), (site.origin, site.started_by));
    }

    /// Whether the call is of a turn the owner himself started by typing at the machine: not Telegram, not voice, not an outside
    /// agent, not a turn that a report, an alert, a captured page, a search from the desktop or a review comment started. A call
    /// the agent never assessed is none of his.
    pub fn owners_own(&self, session: &str, call: &str) -> bool {
        matches!(self.seen.lock().unwrap().get(&(session.to_string(), call.to_string())), Some((Origin::Chat, None)))
    }

    fn send(&self, session: &str, id: &str, name: &str, reason: &str, replace: bool, state: &str) {
        let _ = self.events.send(AgentEvent::SecretRequest { session_id: session.into(), id: id.into(), name: name.into(), reason: reason.into(), replace, state: state.into() });
    }

    fn note(&self, session: &str, what: &str, name: &str) {
        Self::write_note(self.audit.as_deref(), session, what, name);
    }

    fn write_note(audit: Option<&AuditLog>, session: &str, what: &str, name: &str) {
        if let Some(e) = audit.and_then(|a| a.append(AuditKind::Change, session, json!({"agentSecret": what, "name": name})).err()) {
            tracing::warn!("a change of an agent's secret could not be written to the audit log: {e}");
        }
    }

    /// Every stored value is told to the redactor, so it is masked from the first output after a start.
    pub async fn recover(&self) {
        match self.vault.all().await {
            Ok(all) => all.iter().for_each(|(name, value)| kagent_core::redact::note_raw(&format!("secret:{name}"), value)),
            Err(e) => tracing::warn!("the agent's secrets could not be read from the keyring at start, so they are not masked yet: {e:#}"),
        }
    }

    /// Ask the owner of `session` for the secret `name` on a card. The value never comes back from here.
    pub async fn ask(&self, session: &str, name: &str, reason: &str, cancel: &CancellationToken) -> Asked {
        if !self.vault.ready().await {
            return Asked::NoKeyring;
        }
        let Ok(replace) = self.vault.has(name).await else { return Asked::Failed };
        let id = uuid::Uuid::new_v4().simple().to_string();
        let (tx, rx) = oneshot::channel();
        {
            // One card a conversation: a second one (two calls of one answer of the model run side by side) could take the rest of
            // what the owner types for the first, under another name. Checked and put in one step.
            let mut asked = self.asked.lock().unwrap();
            // Nor two cards for one name, in whatever conversations: the second would not say that it replaces.
            // Nor for a name that is being stored: a Stop of the turn frees the card while the store still runs.
            if asked.values().any(|(_, card)| card["sessionId"] == session || card["name"] == name) || self.storing.lock().unwrap().contains(name) {
                return Asked::Busy;
            }
            let order = self.order.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            asked.insert(id.clone(), (order, serde_json::json!({"sessionId": session, "id": id, "name": name, "reason": reason, "replace": replace})));
        }
        self.waiting.lock().unwrap().insert(id.clone(), tx);
        self.send(session, &id, name, reason, replace, "asked");
        // From here the card is taken down however this ends: also when the call is dropped (a stopped turn, the call's time limit).
        let _card = Card { of: self, session, id: &id, name, reason, replace };
        let value = tokio::select! {
            v = rx => v.ok(),
            () = tokio::time::sleep(self.wait) => None,
            () = cancel.cancelled() => None,
        };
        // No answer is taken from now on: one that comes later is refused, not lost.
        self.waiting.lock().unwrap().remove(&id);
        match value {
            None => Asked::NotGiven,
            Some(value) => {
                // Known to the redactor before anything else can happen with it, and before the call returns.
                kagent_core::redact::note_raw(&format!("secret:{name}"), &value.0);
                // The owner typed it and the page was told "taken": it is stored in a task of its own, so a Stop of the turn or the
                // call's limit between his click and the keyring's answer does not lose it. The record and, when the keyring
                // refused, the word to the window are written there too.
                let (vault, audit, events, storing) = (self.vault.clone(), self.audit.clone(), self.events.clone(), self.storing.clone());
                storing.lock().unwrap().insert(name.to_string());
                let (session, id, name, reason) = (session.to_string(), id.clone(), name.to_string(), reason.to_string());
                let stored = tokio::spawn(async move {
                    // A keyring that waits to be unlocked does not hold the value for ever, and what it says it stored is read back:
                        // an entry that another item's label or attributes took would be found here, not at the first use.
                    let kept = async {
                        vault.set(&name, &value.0).await?;
                        match vault.get(&name).await? {
                            Some(now) if now == value.0 => Ok(()),
                            _ => anyhow::bail!("the keyring does not give back what was stored"),
                        }
                    };
                    let kept = tokio::time::timeout(STORE_WAIT, kept).await.unwrap_or_else(|_| Err(anyhow::anyhow!("the keyring gave no answer in {} seconds", STORE_WAIT.as_secs())));
                    // The name is free again only now: a card asked for it while this ran could not say that it replaces.
                    storing.lock().unwrap().remove(&name);
                    match kept {
                        Ok(()) => {
                            Self::write_note(audit.as_deref(), &session, if replace { "replaced" } else { "stored" }, &name);
                            true
                        }
                        Err(e) => {
                            tracing::warn!("a secret could not be stored in the keyring: {e:#}");
                            // The keyring was asked to store it. Whether it did is not known from an error, a time that ran out
                            // or a read-back that differs: it may hold the new value, and the record says so.
                            Self::write_note(audit.as_deref(), &session, "store not confirmed", &name);
                            let _ = events.send(AgentEvent::SecretRequest { session_id: session, id, name, reason, replace, state: "failed".into() });
                            false
                        }
                    }
                });
                match stored.await {
                    Ok(true) => Asked::Stored,
                    _ => Asked::Failed,
                }
            }
        }
    }

    /// The cards that wait for the owner now, each as its `secretRequest` event says it, without `state`. For the machine's own window
    /// only (`ws.rs`): a paired phone never gets a card.
    pub fn pending(&self) -> Vec<serde_json::Value> {
        let mut cards: Vec<(u64, serde_json::Value)> = self.asked.lock().unwrap().values().cloned().collect();
        // In the order they were asked, so a window that loads again shows the same card first.
        cards.sort_by_key(|(order, _)| *order);
        cards.into_iter().map(|(_, card)| card).collect()
    }

    /// `POST /api/secret-request/:id`: the body is the value itself, as bytes.
    pub fn answer(&self, id: &str, body: &[u8]) -> Result<(), Refused> {
        let text = std::str::from_utf8(body).map_err(|_| BAD_VALUE)?;
        if body.len() > MAX_BYTES || body.contains(&0) || text.chars().count() < MIN_CHARS || text.trim().is_empty() {
            return Err(BAD_VALUE);
        }
        let tx = self.waiting.lock().unwrap().remove(id).ok_or(NO_CARD)?;
        // The call that asked is gone: the value is dropped here, and the page is told that no card took it.
        tx.send(Value(text.to_string())).map_err(|_| NO_CARD)
    }

    /// `DELETE /api/secret-request/:id`: the owner dismissed the card.
    pub fn dismiss(&self, id: &str) -> Result<(), Refused> {
        self.waiting.lock().unwrap().remove(id).map(drop).ok_or(NO_CARD)
    }

    /// The value of `name` for the one program that is given it; told to the redactor again on the way.
    pub async fn value(&self, name: &str) -> Option<String> {
        let value = self.vault.get(name).await.ok().flatten()?;
        kagent_core::redact::note_raw(&format!("secret:{name}"), &value);
        Some(value)
    }

    pub fn used(&self, session: &str, name: &str) {
        self.note(session, "used", name);
    }

    /// The names, never a value.
    pub async fn list(&self) -> anyhow::Result<Vec<String>> {
        let mut names: Vec<String> = self.vault.all().await?.into_iter().map(|(name, _)| name).collect();
        names.sort();
        Ok(names)
    }

    pub async fn delete(&self, name: &str) -> Result<(), Refused> {
        if !name_ok(name) {
            return Err(BAD_NAME);
        }
        if !self.vault.ready().await {
            return Err(NO_KEYRING_HERE);
        }
        match self.vault.has(name).await {
            Ok(true) => {}
            Ok(false) => return Err((404, "no secret has this name")),
            Err(_) => return Err((500, "the keyring did not answer")),
        }
        self.vault.delete(name).await.map_err(|_| (500, "the keyring did not answer"))?;
        self.note("", "deleted", name);
        Ok(())
    }
}
