//! The mailbox watches as the owner's routes use them (mail-watch.md sections 2 and 10): saving, the password, Check, and which watches
//! run. A watch runs only when it is on; it can be switched on only with a password, a model and a Check that passed for this account.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use chrono::{DateTime, Local};
use kagent_core::atomic::{write_with, Options};
use kagent_core::audit::{AuditKind, AuditLog};
use kagent_core::protocol::AgentEvent;
use kagent_core::workflow::event::sha256_hex;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio::sync::broadcast;
use tokio::task::JoinHandle;

use super::check::{check, Checked};
use super::look::Shelf;
use super::run::{follow, seen_or_new, Passwords, REFUSALS};
use super::store::{Refusal, WatchStore};
use super::switch::revision;
use super::wire::Dial;
use super::{Account, Auth, Deliver, Sender, Watch, WatchPolicy};
use crate::tasks::store::policy::{Decision, Word};

pub const NOT_THERE: &str = "there is no such watch";
/// What a plain delete says when the password stays where it is; the page offers the way out by these words.
pub const NOT_CLEARED: &str = "the password could not be cleared, so the watch was not deleted";
pub const UNSIGNED_OFF: &str = "the watch does not carry KAgent's signature: look at it and save it switched off first, then switch it on";
pub const NEEDS: &str = "a watch can be switched on when it has a password, a model and a Check that passed for this account and this server name";
const MAX_PASSWORD: usize = 1024;
/// How many receipts the page is given.
const SHOWN: usize = 50;

/// The whole form the owner sends, to make a watch or to change one. A new watch is off, whatever `enabled` says.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Form {
    #[serde(default)]
    pub enabled: bool,
    pub name: String,
    pub account: Account,
    pub senders: Vec<Sender>,
    pub auth: Auth,
    pub what: String,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub deliver: Vec<Deliver>,
    #[serde(default)]
    pub max_bytes: Option<u32>,
    #[serde(default)]
    pub policy: WatchPolicy,
}

/// The Check that passed: of which account and server name.
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Passed {
    mark: String,
    at: DateTime<Local>,
}

pub type Running = HashMap<String, JoinHandle<()>>;

/// Whether a connection of this watch is there and has not ended by itself.
pub fn follows(running: &Running, id: &str) -> bool {
    running.get(id).is_some_and(|task| !task.is_finished())
}

pub struct MailWatches {
    pub store: WatchStore,
    pub shelf: Arc<Shelf>,
    pub passwords: Arc<dyn Passwords>,
    pub dial: Dial,
    /// `<data>/mail-watch`.
    pub dir: PathBuf,
    pub events: broadcast::Sender<AgentEvent>,
    pub audit: Option<Arc<AuditLog>>,
    /// One for each watch that is on, also when it ended; none for one whose switching off could not be saved. Taken before the store's lock.
    pub running: Mutex<Running>,
}

/// What a Check is of: another account or server name needs a new one.
fn checked_mark(watch: &Watch) -> String {
    sha256_hex(serde_json::to_vec(&(&watch.account, &watch.auth.server)).unwrap_or_default().as_slice())
}

fn new_id() -> String {
    format!("mw_{}", &uuid::Uuid::new_v4().simple().to_string()[..8])
}

/// `deliver` with `session` always in it, each way once.
fn ways(mut deliver: Vec<Deliver>) -> Vec<Deliver> {
    if !deliver.contains(&Deliver::Session) {
        deliver.push(Deliver::Session);
    }
    deliver
}

fn built(id: String, enabled: bool, form: Form) -> Watch {
    let senders = form.senders.into_iter().map(|s| Sender { address: s.address.trim().to_ascii_lowercase(), tools: s.tools }).collect();
    Watch {
        id,
        name: form.name,
        enabled,
        account: form.account,
        senders,
        auth: Auth { server: form.auth.server.trim().to_ascii_lowercase() },
        what: form.what,
        model: form.model.filter(|m| !m.trim().is_empty()),
        deliver: ways(form.deliver),
        max_bytes: form.max_bytes.unwrap_or(20_000),
        policy: form.policy,
        mac: String::new(),
        problem: None,
    }
}

/// Wait for the end of a connection that was stopped. It can be storing its place at that moment, which must not come after what the next
/// one starts from.
pub(super) async fn ended(old: Option<JoinHandle<()>>) {
    if let Some(old) = old {
        let _ = old.await;
    }
}

impl MailWatches {
    fn passed_path(&self, id: &str) -> PathBuf {
        self.dir.join("checks").join(format!("{id}.json"))
    }

    /// Whether a Check of this account and server name passed.
    fn checked(&self, watch: &Watch) -> bool {
        let passed: Option<Passed> = std::fs::read(self.passed_path(&watch.id)).ok().and_then(|raw| serde_json::from_slice(&raw).ok());
        passed.is_some_and(|p| p.mark == checked_mark(watch))
    }

    /// One change line of the owner's: ids and fixed words only.
    pub(super) fn change_line(&self, id: &str, act: &str) {
        if let Some(e) = self.audit.as_ref().and_then(|a| a.append(AuditKind::Change, "mail-watch", json!({"mailWatch": {"id": id, "act": act}})).err()) {
            tracing::warn!(watch = %id, "the change could not be written to the audit log: {e}");
        }
        let _ = self.events.send(AgentEvent::MailWatchChanged);
    }

    /// Stop the watch's connection, and start one when it is on.
    pub fn restart(&self, id: &str) {
        self.run_again(&mut self.running.lock().unwrap(), id);
    }

    /// Save a change and let the connection follow it, both under the lock of the connections, so what runs is always what the last save
    /// says. `save` also answers whether the connection starts anew. The old one has ended when this returns.
    pub(super) async fn saved<T>(&self, id: &str, save: impl FnOnce(&Running) -> Result<(T, bool), Refusal>) -> Result<T, Refusal> {
        let (out, old) = {
            let mut running = self.running.lock().unwrap();
            let (out, again) = save(&running)?;
            (out, if again { self.run_again(&mut running, id) } else { None })
        };
        ended(old).await;
        Ok(out)
    }

    /// A watch that is switched on reads what comes from then on (section 4 rule 1). Called under the lock of the connections and before the
    /// save: when it cannot be stored nothing is switched on. One that is on and runs is not switched on, and keeps its place.
    pub(super) fn begin_anew(&self, running: &Running, id: &str) -> Result<(), Refusal> {
        if running.contains_key(id) && self.store.get(id).is_some_and(|w| w.enabled) {
            return Ok(());
        }
        self.shelf.states.start_anew(id).map_err(|e| Refusal::Failed(format!("where the watch starts could not be stored, so it was not switched on: {e}")))
    }

    /// A watch that is on and whose connection has ended by itself (three refused logins, run.rs) follows its mailbox again, from
    /// where it stood: it was not switched on, so what came meanwhile is read. Whether it was started. One that still follows is
    /// left alone, and so is one with no connection listed: the owner switched that one off, also when the Off could not be saved.
    pub fn revive(&self, id: &str) -> bool {
        let mut running = self.running.lock().unwrap();
        if !running.get(id).is_some_and(|task| task.is_finished()) {
            return false;
        }
        self.run_again(&mut running, id);
        running.contains_key(id)
    }

    /// The connection that was there and is being stopped.
    fn run_again(&self, running: &mut Running, id: &str) -> Option<JoinHandle<()>> {
        let old = running.remove(id);
        if let Some(old) = &old {
            old.abort();
        }
        if let Some(watch) = self.store.on().into_iter().find(|w| w.id == id) {
            running.insert(id.to_string(), tokio::spawn(follow(watch, self.dial.clone(), self.passwords.clone(), self.shelf.clone())));
        }
        old
    }

    /// Start the watches that are on; how many. No watch on: nothing is spawned and nothing connects.
    pub fn start(&self) -> usize {
        let removed = self.shelf.receipts.trim((self.shelf.now)());
        if removed > 0 {
            tracing::info!("{removed} old receipts of the mailbox watches were removed");
        }
        let on = self.store.on();
        on.iter().for_each(|w| self.restart(&w.id));
        on.len()
    }

    pub fn create(&self, form: Form) -> Result<Watch, Refusal> {
        // The mark of where its password may be comes first (`none`): a watch without one could not be cleared on a machine
        // where no keyring answers (section 2 rule 9).
        let id = new_id();
        self.passwords.begin(&id).map_err(|e| Refusal::Failed(format!("the watch could not be made: {e}")))?;
        let made = self.store.put(built(id.clone(), false, form)).inspect_err(|_| self.passwords.forget(&id))?;
        self.change_line(&made.id, "created");
        Ok(made)
    }

    /// Whether the watch can be switched on.
    pub(super) async fn ready(&self, watch: &Watch) -> bool {
        watch.model.is_some() && self.checked(watch) && self.passwords.get(watch).await.is_some()
    }

    /// Save the whole form. Another server, port or user clears the password first (mail-watch.md section 2 rule 10): when that fails nothing
    /// is saved, and a form that would be refused is refused before it.
    pub async fn update(&self, id: &str, form: Form) -> Result<Watch, Refusal> {
        let old = self.store.get(id).ok_or_else(|| Refusal::NotFound(NOT_THERE.into()))?;
        let new = built(old.id.clone(), form.enabled, form);
        self.store.takes(&new)?;
        // A watch whose signature does not hold may be another program's text: saving it is the owner's look at it, and it is saved off.
        // On comes after, by the switch, for the watch he then sees (section 2 rules 8 and 11).
        if new.enabled && old.problem.is_some() {
            return Err(Refusal::Conflict(UNSIGNED_OFF.into()));
        }
        if new.enabled && !self.ready(&new).await {
            return Err(Refusal::Conflict(NEEDS.into()));
        }
        if new.account.login() != old.account.login() {
            self.passwords.clear(id).await.map_err(|e| Refusal::Failed(format!("the password of the old account could not be cleared, so nothing was saved: {e:#}")))?;
            self.change_line(id, "password cleared");
        }
        let saved = self.saved(id, |running| {
            if new.enabled {
                self.begin_anew(running, id)?;
            }
            Ok((self.store.put(new)?, true))
        })
        .await?;
        self.change_line(id, if saved.enabled { "saved, on" } else { "saved, off" });
        Ok(saved)
    }

    /// The password goes first (section 2 rule 9): when it cannot be cleared the watch stays, so no password is left without its watch.
    /// `leave_password`: the owner's way out when the keyring is gone for good. The watch is deleted although its password could not be
    /// cleared, and the audit log says that it may still be in the keyring.
    pub async fn delete(&self, id: &str, leave_password: bool) -> Result<(), Refusal> {
        self.store.get(id).ok_or_else(|| Refusal::NotFound(NOT_THERE.into()))?;
        let left = match self.passwords.clear(id).await {
            Ok(()) => false,
            Err(e) if leave_password => {
                tracing::warn!(watch = id, "a mailbox watch is deleted and its password could not be cleared: {e:#}");
                true
            }
            Err(e) => return Err(Refusal::Failed(format!("{NOT_CLEARED}: {e:#}"))),
        };
        self.store.remove(id)?;
        self.passwords.forget(id);
        self.restart(id);
        let _ = std::fs::remove_file(self.passed_path(id));
        self.change_line(id, if left { "deleted; its password could not be cleared and may still be in the keyring" } else { "deleted" });
        Ok(())
    }

    /// Keep the password, for the account the watch has now. The count of refused logins starts again, and so does the watch.
    pub async fn set_password(&self, id: &str, password: &str) -> Result<(), Refusal> {
        let watch = self.store.get(id).ok_or_else(|| Refusal::NotFound(NOT_THERE.into()))?;
        if password.is_empty() || password.len() > MAX_PASSWORD || password.chars().any(char::is_control) {
            return Err(Refusal::Invalid(format!("a password has 1 to {MAX_PASSWORD} characters and no line break")));
        }
        self.passwords.set(&watch, password).await.map_err(|e| Refusal::Failed(format!("the password could not be kept: {e:#}")))?;
        let mut seen = seen_or_new(&self.shelf.states, &watch);
        seen.refused = 0;
        let _ = self.shelf.states.save(id, &seen);
        self.change_line(id, "password saved");
        // A watch that was stopped while that could not be saved stays stopped.
        self.saved(id, |running| Ok(((), running.contains_key(id)))).await?;
        Ok(())
    }

    pub async fn check(&self, id: &str) -> Result<Checked, Refusal> {
        let watch = self.store.get(id).ok_or_else(|| Refusal::NotFound(NOT_THERE.into()))?;
        let result = check(&watch, &self.dial, self.passwords.as_ref(), &self.shelf.states).await;
        let path = self.passed_path(id);
        if result.passed {
            let text = serde_json::to_vec_pretty(&Passed { mark: checked_mark(&watch), at: (self.shelf.now)() }).unwrap_or_default();
            std::fs::create_dir_all(self.dir.join("checks")).and_then(|()| write_with(&path, &text, Options::PRIVATE_SYNCED)).map_err(|e| Refusal::Failed(format!("the result could not be stored: {e}")))?;
        }
        // The login worked: a watch that had stopped after refused logins (its count was set back by this login) goes on.
        if result.connected && self.revive(id) {
            self.change_line(id, "follows its mailbox again");
        }
        self.change_line(id, if result.passed { "checked, passed" } else { "checked, not passed" });
        Ok(result)
    }

    pub fn decisions(&self, id: &str) -> Result<Vec<Decision>, Refusal> {
        self.store.get(id).ok_or_else(|| Refusal::NotFound(NOT_THERE.into()))?;
        Ok(self.shelf.log.list(id))
    }

    fn dismissed_path(&self, id: &str) -> PathBuf {
        self.dir.join("dismissed").join(id)
    }

    /// The owner saw the warning of a message whose number came again with other headers.
    pub fn dismiss(&self, id: &str) -> Result<(), Refusal> {
        self.store.get(id).ok_or_else(|| Refusal::NotFound(NOT_THERE.into()))?;
        let at = (self.shelf.now)().to_rfc3339();
        std::fs::create_dir_all(self.dir.join("dismissed")).and_then(|()| write_with(&self.dismissed_path(id), at.as_bytes(), Options::PRIVATE)).map_err(|e| Refusal::Failed(e.to_string()))?;
        self.change_line(id, "mismatch dismissed");
        Ok(())
    }

    fn mismatch(&self, id: &str) -> bool {
        let dismissed = std::fs::read_to_string(self.dismissed_path(id)).ok().and_then(|t| DateTime::parse_from_rfc3339(t.trim()).ok());
        self.shelf.log.list(id).iter().any(|d| d.decision == Word::PayloadMismatch && dismissed.is_none_or(|at| d.at > at))
    }

    /// One watch for the page. Never the password; of the receipts no word of a message.
    pub async fn view(&self, watch: &Watch) -> Value {
        let receipts: Vec<Value> = self
            .shelf
            .receipts
            .list(&watch.id)
            .iter()
            .take(SHOWN)
            .map(|r| json!({"hash": sha256_hex(r.key.as_bytes()), "at": r.at, "state": r.state, "reason": r.reason, "session": r.session, "reading": self.shelf.reading.has(&r.key)}))
            .collect();
        let mut v = serde_json::to_value(watch).unwrap_or_default();
        if let Some(o) = v.as_object_mut() {
            o.remove("mac");
            o.insert("revision".into(), json!(revision(watch)));
            o.insert("problem".into(), json!(watch.problem));
            o.insert("hasPassword".into(), json!(self.passwords.get(watch).await.is_some()));
            o.insert("checked".into(), json!(self.checked(watch)));
            o.insert("passwordRefused".into(), json!(seen_or_new(&self.shelf.states, watch).refused >= REFUSALS));
            o.insert("mismatch".into(), json!(self.mismatch(&watch.id)));
            o.insert("receipts".into(), json!(receipts));
        }
        v
    }

    pub async fn list(&self) -> Value {
        let mut watches = Vec::new();
        for w in self.store.list() {
            watches.push(self.view(&w).await);
        }
        json!({"watches": watches, "problem": self.store.problem()})
    }
}
