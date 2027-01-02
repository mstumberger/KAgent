//! `<config>/triggers.json` (triggers.md section 2): read when the daemon starts, written only by the owner's routes. A file that cannot be
//! read fires nothing and is never overwritten; a trigger whose signature does not hold is off until the owner saves it again.

use std::path::PathBuf;
use std::sync::Mutex;

use kagent_core::atomic::{write_with, Options};
use serde::{Deserialize, Serialize};

use super::loops::no_loop;
use super::seal::{Seal, NO_KEY};
use super::Trigger;

pub const MAX_TRIGGERS: usize = 50;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TriggerError {
    NotFound(String),
    Invalid(String),
    Conflict(String),
    Failed(String),
}

impl std::fmt::Display for TriggerError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let (Self::NotFound(m) | Self::Invalid(m) | Self::Conflict(m) | Self::Failed(m)) = self;
        f.write_str(m)
    }
}

#[derive(Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    triggers: Vec<Trigger>,
}

pub struct TriggerStore {
    path: PathBuf,
    seal: Seal,
    /// The triggers, or why the file cannot be used.
    inner: Mutex<Result<Vec<Trigger>, String>>,
}

const UNSIGNED: &str = "it does not carry KAgent's signature: its file was changed by another program, or it was saved before triggers were signed. It is off: open it, read it, and save it again";

fn bare(t: &Trigger) -> Trigger {
    Trigger { mac: String::new(), ..t.clone() }
}

fn read(path: &std::path::Path, seal: &Seal) -> Result<Vec<Trigger>, String> {
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e.to_string()),
    };
    let mut file: File = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    // A file changed by hand passes the rules of the routes, or nothing of it is used.
    for t in &file.triggers {
        if !id_ok(&t.id) {
            return Err(format!("'{}' is not the id of a trigger", t.id));
        }
        t.check().map_err(|why| format!("{}: {why}", t.name))?;
    }
    if file.triggers.iter().enumerate().any(|(i, t)| file.triggers[..i].iter().any(|o| o.id == t.id || o.name == t.name)) {
        return Err("two triggers have the same id or name".into());
    }
    for t in file.triggers.iter_mut().filter(|t| !seal.holds("trigger", &t.id, &bare(t), &t.mac)) {
        tracing::warn!(trigger = %t.id, "the trigger is off: its signature does not hold");
        (t.enabled, t.problem) = (false, Some(UNSIGNED.into()));
    }
    Ok(file.triggers)
}

/// `trg_` and 8 hex: it names files, so nothing else passes.
fn id_ok(id: &str) -> bool {
    id.strip_prefix("trg_").is_some_and(|h| h.len() == 8 && h.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)))
}

impl TriggerStore {
    pub fn load(path: PathBuf, seal: Seal) -> Self {
        let inner = read(&path, &seal).map_err(|why| {
            tracing::warn!("{} is not used, no trigger fires: {why}", path.display());
            format!("{} cannot be used, so no trigger fires: {why}", path.display())
        });
        Self { path, seal, inner: Mutex::new(inner) }
    }

    /// Why no trigger fires, when the file cannot be used.
    pub fn problem(&self) -> Option<String> {
        self.inner.lock().unwrap().as_ref().err().cloned()
    }

    pub fn list(&self) -> Vec<Trigger> {
        self.inner.lock().unwrap().as_ref().cloned().unwrap_or_default()
    }

    pub fn get(&self, id: &str) -> Result<Trigger, TriggerError> {
        self.list().into_iter().find(|t| t.id == id).ok_or_else(|| TriggerError::NotFound(format!("no trigger '{id}'")))
    }

    /// Change the list and save it; nothing changes in memory when it cannot be saved.
    fn change<R>(&self, f: impl FnOnce(&mut Vec<Trigger>) -> Result<R, TriggerError>) -> Result<R, TriggerError> {
        let mut inner = self.inner.lock().unwrap();
        let mut next = inner.as_ref().map_err(|why| TriggerError::Conflict(why.clone()))?.clone();
        let out = f(&mut next)?;
        let text = serde_json::to_vec_pretty(&File { triggers: next.clone() }).map_err(|e| TriggerError::Failed(e.to_string()))?;
        if let Some(dir) = self.path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| TriggerError::Failed(e.to_string()))?;
        }
        write_with(&self.path, &text, Options::PRIVATE_SYNCED).map_err(|e| TriggerError::Failed(format!("the trigger could not be saved: {e}")))?;
        *inner = Ok(next);
        Ok(out)
    }

    /// The trigger as the owner's route saves it: only here is one signed.
    fn signed(&self, trigger: Trigger) -> Result<Trigger, TriggerError> {
        trigger.check().map_err(TriggerError::Invalid)?;
        let t = Trigger { problem: None, ..bare(&trigger) };
        let mac = self.seal.of("trigger", &t.id, &t).ok_or_else(|| TriggerError::Failed(format!("the trigger could not be saved: {NO_KEY}")))?;
        Ok(Trigger { mac, ..t })
    }

    /// A new trigger: with its own id, and off whatever was asked (triggers.md section 2, rule 2).
    pub fn create(&self, trigger: Trigger) -> Result<Trigger, TriggerError> {
        let new = self.signed(Trigger { id: format!("trg_{}", &uuid::Uuid::new_v4().simple().to_string()[..8]), enabled: false, ..trigger })?;
        self.change(|all| {
            if all.len() >= MAX_TRIGGERS {
                return Err(TriggerError::Conflict(format!("there are {MAX_TRIGGERS} triggers already: delete one first")));
            }
            free(all, &new)?;
            no_loop(all, &new).map_err(TriggerError::Invalid)?;
            all.push(new.clone());
            Ok(new)
        })
    }

    /// Change trigger `id` as it is at this moment and sign it: what another save did meanwhile stands. The old one and the new one.
    pub fn update(&self, id: &str, f: impl FnOnce(&Trigger) -> Result<Trigger, TriggerError>) -> Result<(Trigger, Trigger), TriggerError> {
        self.change(|all| {
            let at = all.iter().position(|t| t.id == id).ok_or_else(|| TriggerError::NotFound(format!("no trigger '{id}'")))?;
            let old = all[at].clone();
            let new = self.signed(Trigger { id: old.id.clone(), ..f(&old)? })?;
            free(all, &new)?;
            // A switch is no new wire: a loop saved before the rule stays, ended by the chain limit.
            if (&new.workflow, &new.source, &new.project) != (&old.workflow, &old.source, &old.project) {
                no_loop(all, &new).map_err(TriggerError::Invalid)?;
            }
            all[at] = new.clone();
            Ok((old, new))
        })
    }

    #[cfg(test)]
    pub fn replace(&self, trigger: Trigger) -> Result<(), TriggerError> {
        let id = trigger.id.clone();
        self.update(&id, |_| Ok(trigger)).map(|_| ())
    }

    pub fn remove(&self, id: &str) -> Result<(), TriggerError> {
        self.change(|all| {
            let at = all.iter().position(|t| t.id == id).ok_or_else(|| TriggerError::NotFound(format!("no trigger '{id}'")))?;
            all.remove(at);
            Ok(())
        })
    }
}

fn free(all: &[Trigger], new: &Trigger) -> Result<(), TriggerError> {
    match all.iter().any(|t| t.name == new.name && t.id != new.id) {
        true => Err(TriggerError::Conflict(format!("a trigger named '{}' exists already", new.name))),
        false => Ok(()),
    }
}
