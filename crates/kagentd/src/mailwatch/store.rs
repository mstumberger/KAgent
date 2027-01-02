//! `<config>/mail-watch.json` (mail-watch.md section 2): read when the daemon starts and written only by the owner's routes. A file that
//! cannot be read runs nothing and is never overwritten; a watch whose signature does not hold is off until the owner saves it again.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use kagent_core::atomic::{write_with, Options};
use serde::{Deserialize, Serialize};

use super::again::UNSIGNED as SAVE_FIRST;
use super::switch::{same, Switch};
use super::{Watch, MAX_WATCHES};
use crate::triggers::seal::Seal;

/// The kind of the signature (`Seal::of`): a watch is never taken for a trigger, nor a trigger for a watch.
pub const KIND: &str = "mail-watch";

#[derive(Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    watches: Vec<Watch>,
}

pub struct WatchStore {
    path: PathBuf,
    seal: Seal,
    /// The watches, or why the file cannot be used.
    inner: Mutex<Result<Vec<Watch>, String>>,
}

/// Why a change of the owner's was not made; the text is for him.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    Invalid(String),
    NotFound(String),
    Conflict(String),
    /// The owner looked at another state of the watch than the one that stands.
    Stale(String),
    Failed(String),
}

pub const NO_KEY: &str = "KAgent's signing key cannot be read, so no watch can be saved";

const UNSIGNED: &str = "it does not carry KAgent's signature: its file was changed by another program. It is off: open it, read it, and save it again";

/// What is signed: the watch without its signature.
pub fn bare(w: &Watch) -> Watch {
    Watch { mac: String::new(), problem: None, ..w.clone() }
}

/// `mw_` and 8 hex: it names files, so nothing else passes.
pub fn id_ok(id: &str) -> bool {
    id.strip_prefix("mw_").is_some_and(|h| h.len() == 8 && h.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)))
}

fn read(path: &Path, seal: &Seal) -> Result<Vec<Watch>, String> {
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e.to_string()),
    };
    let mut file: File = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    if file.watches.len() > MAX_WATCHES {
        return Err(format!("there are more than {MAX_WATCHES} watches"));
    }
    // A file changed by hand passes the rules of the routes, or nothing of it is used.
    for w in &file.watches {
        if !id_ok(&w.id) {
            return Err(format!("'{}' is not the id of a watch", w.id));
        }
        w.check().map_err(|why| format!("{}: {why}", w.name))?;
    }
    if file.watches.iter().enumerate().any(|(i, w)| file.watches[..i].iter().any(|o| o.id == w.id || o.name == w.name)) {
        return Err("two watches have the same id or name".into());
    }
    for w in file.watches.iter_mut().filter(|w| !seal.holds(KIND, &w.id, &bare(w), &w.mac)) {
        tracing::warn!(watch = %w.id, "the mailbox watch is off: its signature does not hold");
        (w.enabled, w.problem) = (false, Some(UNSIGNED.into()));
    }
    Ok(file.watches)
}

fn free_name(all: &[Watch], watch: &Watch) -> Result<(), Refusal> {
    match all.iter().any(|o| o.id != watch.id && o.name == watch.name) {
        true => Err(Refusal::Conflict(format!("there is a watch called {} already", watch.name))),
        false => Ok(()),
    }
}

impl WatchStore {
    pub fn load(path: PathBuf, seal: Seal) -> Self {
        let inner = read(&path, &seal).map_err(|why| {
            tracing::warn!("{} is not used, no mailbox is watched: {why}", path.display());
            format!("{} cannot be used, so no mailbox is watched: {why}", path.display())
        });
        Self { path, seal, inner: Mutex::new(inner) }
    }

    /// Why the file cannot be used; none: it can.
    pub fn problem(&self) -> Option<String> {
        self.inner.lock().unwrap().as_ref().err().cloned()
    }

    pub fn get(&self, id: &str) -> Option<Watch> {
        self.list().into_iter().find(|w| w.id == id)
    }

    /// Change the list and write the file; the list in memory changes only when the file was written.
    fn change<T>(&self, change: impl FnOnce(&mut Vec<Watch>) -> Result<T, Refusal>) -> Result<T, Refusal> {
        self.change_if(|all| Ok((change(all)?, true))).map(|(out, _)| out)
    }

    /// `change` for what may turn out to need no change: the second of the answer says whether there is one, and without it nothing is written.
    fn change_if<T>(&self, change: impl FnOnce(&mut Vec<Watch>) -> Result<(T, bool), Refusal>) -> Result<(T, bool), Refusal> {
        let mut inner = self.inner.lock().unwrap();
        let mut all = inner.as_ref().map_err(|why| Refusal::Failed(why.clone()))?.clone();
        let (out, changed) = change(&mut all)?;
        if !changed {
            return Ok((out, false));
        }
        let text = serde_json::to_vec_pretty(&File { watches: all.clone() }).map_err(|e| Refusal::Failed(e.to_string()))?;
        if let Some(dir) = self.path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| Refusal::Failed(e.to_string()))?;
        }
        write_with(&self.path, &text, Options::PRIVATE_SYNCED).map_err(|e| Refusal::Failed(format!("the watches could not be written: {e}")))?;
        *inner = Ok(all);
        Ok((out, true))
    }

    /// Whether `put` would take this change of a watch, without making it; only the writing itself can still fail.
    pub fn takes(&self, watch: &Watch) -> Result<(), Refusal> {
        watch.check().map_err(Refusal::Invalid)?;
        self.seal.of(KIND, &watch.id, &bare(watch)).ok_or_else(|| Refusal::Failed(NO_KEY.into()))?;
        free_name(self.inner.lock().unwrap().as_ref().map_err(|why| Refusal::Failed(why.clone()))?, watch)
    }

    /// Add the watch, or replace the one with its id. It is checked and signed here: what is stored is what the owner's route saw.
    pub fn put(&self, watch: Watch) -> Result<Watch, Refusal> {
        if !id_ok(&watch.id) {
            return Err(Refusal::Invalid("this is not the id of a watch".into()));
        }
        watch.check().map_err(Refusal::Invalid)?;
        let mut signed = bare(&watch);
        signed.mac = self.seal.of(KIND, &signed.id, &bare(&signed)).ok_or_else(|| Refusal::Failed(NO_KEY.into()))?;
        self.change(|all| {
            free_name(all, &signed)?;
            match all.iter().position(|o| o.id == signed.id) {
                Some(at) => all[at] = signed.clone(),
                None if all.len() >= MAX_WATCHES => return Err(Refusal::Invalid(format!("there are {MAX_WATCHES} watches at most"))),
                None => all.push(signed.clone()),
            }
            Ok(signed.clone())
        })
    }

    /// Change `enabled` and nothing else; the watch as it is then, and whether that was a change. The revision is compared under the lock
    /// the file is written under. A watch whose signature does not hold is off already and is never signed here: that would put KAgent's
    /// signature on what another program wrote.
    pub fn switch(&self, id: &str, to: &Switch) -> Result<(Watch, bool), Refusal> {
        self.change_if(|all| {
            let watch = all.iter_mut().find(|w| w.id == id).ok_or_else(|| Refusal::NotFound("there is no such watch".into()))?;
            let on = match to {
                Switch::Off => false,
                Switch::On(seen) => {
                    same(watch, seen)?;
                    if watch.problem.is_some() {
                        return Err(Refusal::Conflict(SAVE_FIRST.into()));
                    }
                    true
                }
            };
            if watch.problem.is_some() || watch.enabled == on {
                return Ok((watch.clone(), false));
            }
            let mut signed = Watch { enabled: on, ..bare(watch) };
            signed.mac = self.seal.of(KIND, id, &bare(&signed)).ok_or_else(|| Refusal::Failed(NO_KEY.into()))?;
            *watch = signed.clone();
            Ok((signed, true))
        })
    }

    pub fn remove(&self, id: &str) -> Result<(), Refusal> {
        self.change(|all| {
            let at = all.iter().position(|w| w.id == id).ok_or_else(|| Refusal::NotFound("there is no such watch".into()))?;
            all.remove(at);
            Ok(())
        })
    }

    pub fn list(&self) -> Vec<Watch> {
        self.inner.lock().unwrap().as_ref().cloned().unwrap_or_default()
    }

    /// The watches that run: on, signed, with a model.
    pub fn on(&self) -> Vec<Watch> {
        self.list().into_iter().filter(|w| w.enabled && w.problem.is_none() && w.model.is_some()).collect()
    }
}
