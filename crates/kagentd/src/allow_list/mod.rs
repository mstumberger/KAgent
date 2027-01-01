//! The store of the allow list of commands (allow-list.md section 6): `<config>/allow-list.json`, changed only through
//! the owner's routes (`http.rs`) and the owner's click on a card's Always (`AllowSink::remember`). Every entry is
//! checked again when the file is read; one that fails is kept, shown with the reason, and never matches.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use kagent_core::allowlist::{check_entry, entry_words, literal_entry, match_command, new_id, recheck, Entry, EntryInput, Source, MAX_ENTRIES};
use kagent_core::permission::PermissionEngine;

use crate::settings::Problem;

pub mod http;
pub mod migrate;


pub const FILE: &str = "allow-list.json";

/// An Always rule of the shell tool that was carried over, and the entry it became.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Carried {
    pub prefix: String,
    pub entry: String,
}

/// An Always rule that was not carried over, and why.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NotCarried {
    pub tool: String,
    pub prefix: String,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Migration {
    pub at: String,
    #[serde(default)]
    pub carried: Vec<Carried>,
    #[serde(default)]
    pub not_carried: Vec<NotCarried>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct AllowFile {
    #[serde(default)]
    pub version: u32,
    #[serde(default)]
    pub entries: Vec<Entry>,
    #[serde(default)]
    pub migration: Option<Migration>,
    /// Entries that cannot be read (a misspelt field): never matched, kept in the file as they are until the owner corrects or removes them.
    #[serde(skip)]
    unread: Vec<Unread>,
    /// Keys of the file nobody reads, kept as they are.
    #[serde(flatten)]
    extra: BTreeMap<String, Value>,
}

/// An entry of the file that cannot be read, and why.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Unread {
    raw: Value,
    why: String,
}

impl Unread {
    fn text(&self, key: &str) -> &str {
        self.raw.get(key).and_then(Value::as_str).unwrap_or("")
    }
}

/// The keys of the file.
const KEYS: [&str; 3] = ["version", "entries", "migration"];

/// Why an entry is not read, with the field it was probably meant to have.
fn why_unread(raw: &Value, e: &serde_json::Error) -> String {
    let known: Vec<String> = Entry::FIELDS.iter().map(|f| f.to_string()).collect();
    match raw.as_object().and_then(|m| m.keys().find(|k| !known.contains(k))) {
        Some(key) => format!("unknown field \"{key}\"{}", crate::settings::hint(key, &known)),
        None => e.to_string(),
    }
}

/// The file, entry by entry: one that cannot be read does not take the others with it.
fn parse(bytes: &[u8]) -> serde_json::Result<AllowFile> {
    let mut raw: Value = serde_json::from_slice(bytes)?;
    let (mut entries, mut unread) = (Vec::new(), Vec::new());
    if let Some(list) = raw.get_mut("entries").and_then(Value::as_array_mut) {
        for raw in std::mem::take(list) {
            match serde_json::from_value::<Entry>(raw.clone()) {
                Ok(e) => entries.push(e),
                Err(e) => unread.push(Unread { why: why_unread(&raw, &e), raw }),
            }
        }
    }
    let file: AllowFile = serde_json::from_value(raw)?;
    Ok(AllowFile { entries, unread, ..file })
}

pub struct AllowStore {
    path: PathBuf,
    file: Mutex<AllowFile>,
    engine: OnceLock<Arc<PermissionEngine>>,
    /// Why the whole file was set aside at the start, when it was.
    set_aside: Option<String>,
}

pub(crate) fn now() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}

impl AllowStore {
    /// Read `<config>/allow-list.json`; missing: empty. A file that cannot be read is kept aside (`.bad`), never lost.
    pub fn open(config: &Path) -> Arc<Self> {
        let path = config.join(FILE);
        let mut set_aside = None;
        let file = match std::fs::read(&path) {
            Ok(bytes) => parse(&bytes).unwrap_or_else(|e| {
                tracing::warn!("allow list: {} cannot be read ({e}); kept as {FILE}.bad, starting empty", path.display());
                let _ = std::fs::rename(&path, config.join(format!("{FILE}.bad")));
                set_aside = Some(e.to_string());
                AllowFile::default()
            }),
            Err(_) => AllowFile::default(),
        };
        for u in &file.unread {
            tracing::warn!("allow list: the entry '{}' is not loaded: {}", u.text("id"), u.why);
        }
        Arc::new(Self { path, file: Mutex::new(file), engine: OnceLock::new(), set_aside })
    }

    /// What of the file cannot be read, for the owner (config.md section 2.1).
    pub fn problems(&self) -> Vec<Problem> {
        let file = self.snapshot();
        let known: Vec<String> = KEYS.iter().map(|k| k.to_string()).collect();
        let aside = self.set_aside.iter().map(|e| Problem::new(FILE, "", format!("the file cannot be read ({e}). It is kept as {FILE}.bad, and the list started empty.")));
        let keys = file.extra.keys().map(|k| Problem::new(FILE, k, format!("\"{k}\" is not a key of the file{}. It is not used.", crate::settings::hint(k, &known))));
        let entries = file.unread.iter().map(|u| {
            let name = [u.text("id"), u.text("program"), "without an id"].into_iter().find(|t| !t.is_empty()).unwrap_or_default().to_string();
            Problem::new(FILE, &name, format!("the entry {name} is not loaded: {}. It allows nothing until it is corrected.", u.why))
        });
        aside.chain(keys).chain(entries).collect()
    }

    /// The engine follows this store from now on: its active entries, and this store as its sink.
    pub fn attach(self: &Arc<Self>, engine: Arc<PermissionEngine>) {
        engine.allow_list().set_sink(self.clone());
        let _ = self.engine.set(engine);
        self.publish();
    }

    fn publish(&self) {
        if let Some(engine) = self.engine.get() {
            let active: Vec<Entry> = self.file.lock().unwrap().entries.iter().filter(|e| recheck(e).is_ok()).cloned().collect();
            engine.allow_list().set_entries(active);
        }
    }

    fn save(&self, file: &AllowFile) -> Result<(), String> {
        let mut f = file.clone();
        f.version = 1;
        let mut v = serde_json::to_value(&f).map_err(|e| e.to_string())?;
        if let Some(entries) = v.get_mut("entries").and_then(Value::as_array_mut) {
            entries.extend(f.unread.iter().map(|u| u.raw.clone()));
        }
        let bytes = serde_json::to_vec_pretty(&v).map_err(|e| e.to_string())?;
        kagent_core::atomic::write_with(&self.path, &bytes, kagent_core::atomic::Options::PRIVATE).map_err(|e| format!("{}: {e}", self.path.display()))
    }

    /// Change the file under its lock, save it, and give the engine the new active entries.
    fn change<T>(&self, f: impl FnOnce(&mut AllowFile) -> Result<T, String>) -> Result<T, String> {
        let out = {
            let mut file = self.file.lock().unwrap();
            let mut next = file.clone();
            let out = f(&mut next)?;
            self.save(&next)?;
            *file = next;
            out
        };
        self.publish();
        Ok(out)
    }

    pub fn snapshot(&self) -> AllowFile {
        self.file.lock().unwrap().clone()
    }

    /// `GET /api/allow-list`.
    pub fn view(&self) -> Value {
        let file = self.snapshot();
        let entries: Vec<Value> = file
            .entries
            .iter()
            .map(|e| {
                let refused = recheck(e).err();
                let mut v = serde_json::to_value(e).unwrap_or(Value::Null);
                v["words"] = json!(entry_words(e));
                v["active"] = json!(refused.is_none());
                v["refused"] = json!(refused);
                v
            })
            .chain(file.unread.iter().map(|u| {
                let program = u.text("program");
                json!({"id": u.text("id"), "program": program, "args": [], "note": u.text("note"), "source": "owner", "addedAt": u.text("addedAt"), "uses": 0,
                    "words": program, "active": false, "refused": format!("{}: correct it in {FILE} and restart KAgent, or remove it", u.why)})
            }))
            .collect();
        let migration = file.migration.as_ref();
        json!({
            "entries": entries,
            "notCarried": migration.map(|m| m.not_carried.clone()).unwrap_or_default(),
            "migratedAt": migration.map(|m| m.at.clone()),
        })
    }

    fn insert(file: &mut AllowFile, mut e: Entry, source: Source) -> Result<Entry, String> {
        if let Some(same) = file.entries.iter().find(|x| x.same_rule(&e)) {
            return Err(format!("already in the list as {}", same.id));
        }
        if file.entries.len() >= MAX_ENTRIES {
            return Err(format!("the list holds at most {MAX_ENTRIES} entries"));
        }
        e.id = new_id();
        e.source = source;
        e.added_at = now();
        file.entries.push(e.clone());
        Ok(e)
    }

    /// The owner adds an entry (`POST /api/allow-list`): checked, then saved.
    pub fn add(&self, input: &EntryInput) -> Result<Entry, String> {
        let e = check_entry(input)?;
        self.change(|f| Self::insert(f, e, Source::Owner))
    }

    /// The owner edits an entry: new patterns, the same id, date, source and counters.
    pub fn edit(&self, id: &str, input: &EntryInput) -> Result<Entry, String> {
        let checked = check_entry(input)?;
        self.change(|f| {
            if let Some(same) = f.entries.iter().find(|x| x.id != id && x.same_rule(&checked)) {
                return Err(format!("already in the list as {}", same.id));
            }
            let e = f.entries.iter_mut().find(|x| x.id == id).ok_or_else(|| format!("no entry {id}"))?;
            e.program = checked.program;
            e.args = checked.args;
            e.rest = checked.rest;
            e.note = checked.note;
            Ok(e.clone())
        })
    }

    pub fn remove(&self, id: &str) -> Result<(), String> {
        self.change(|f| {
            let before = f.entries.len() + f.unread.len();
            f.entries.retain(|e| e.id != id);
            f.unread.retain(|u| u.text("id") != id);
            if f.entries.len() + f.unread.len() == before {
                return Err(format!("no entry {id}"));
            }
            Ok(())
        })
    }

    /// `POST /api/allow-list/check`: the entry a command matches, or why none; nothing runs.
    pub fn check(&self, command: &str) -> Value {
        let active: Vec<Entry> = self.snapshot().entries.into_iter().filter(|e| recheck(e).is_ok()).collect();
        match match_command(&active, command, None) {
            Ok(m) => json!({"entry": m.id, "reason": format!("matches {}", m.id), "runs": m.argv}),
            Err(why) => json!({"entry": null, "reason": why}),
        }
    }
}

impl kagent_core::allowlist::AllowSink for AllowStore {
    fn used(&self, id: &str) {
        let r = self.change(|f| {
            if let Some(e) = f.entries.iter_mut().find(|e| e.id == id) {
                e.uses += 1;
                e.last_used = Some(now());
            }
            Ok(())
        });
        if let Err(e) = r {
            tracing::warn!("allow list: the use of {id} not saved: {e}");
        }
    }

    fn remember(&self, command: &str) -> Result<String, String> {
        let e = literal_entry(command)?;
        self.change(|f| match f.entries.iter().find(|x| x.same_rule(&e)) {
            Some(same) => Ok(same.id.clone()),
            None => Self::insert(f, e, Source::Card).map(|e| e.id),
        })
    }
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_migrate;
