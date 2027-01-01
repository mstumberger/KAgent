//! `<config>/mail-watch.json` (mail-watch.md section 2): read when the daemon starts. A file that cannot be read runs nothing and is never
//! overwritten; a watch whose signature does not hold is off until the owner saves it again. The owner's routes that write it are a later
//! part, so in this one nothing can make a watch.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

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
    /// The watches, or why the file cannot be used.
    inner: Mutex<Result<Vec<Watch>, String>>,
}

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

impl WatchStore {
    pub fn load(path: PathBuf, seal: &Seal) -> Self {
        let inner = read(&path, seal).map_err(|why| {
            tracing::warn!("{} is not used, no mailbox is watched: {why}", path.display());
            format!("{} cannot be used, so no mailbox is watched: {why}", path.display())
        });
        Self { inner: Mutex::new(inner) }
    }

    pub fn list(&self) -> Vec<Watch> {
        self.inner.lock().unwrap().as_ref().cloned().unwrap_or_default()
    }

    /// The watches that run: on, signed, with a model.
    pub fn on(&self) -> Vec<Watch> {
        self.list().into_iter().filter(|w| w.enabled && w.problem.is_none() && w.model.is_some()).collect()
    }
}
