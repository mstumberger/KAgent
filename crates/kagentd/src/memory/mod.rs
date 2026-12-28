//! Memory (memory.md): what a memory is, the typed `memory` settings section, and the hub
//! the prompt, the tools and the API share. The kinds of a memory, a memory to write and
//! what the API shows of one are `types.rs`; the store is `store.rs`, the file format
//! `file.rs`, the secret guard `guard.rs`, recall `recall.rs`, the tools `tools.rs` and
//! `session_search.rs`, the routes `http.rs`.

mod children;
mod embedder;
mod entry;
mod file;
mod guard;
pub mod map;
pub(crate) mod http;
pub mod recall;
mod recalled;
mod semantic;
mod rule;
mod session_search;
mod store;
mod tools;
mod tree;
mod types;
pub mod vectors;

pub(crate) use guard::find_secret;
#[cfg(test)]
pub(crate) use guard::SECRET_IN_PROSE;
pub use children::{ChildMemorySource, CODER_HEADING};
pub use embedder::ProviderEmbedder;
pub use entry::{is_core, today, Memory, Origin};
pub use recalled::HubRecall;
pub use rule::{ProviderGate, RecallScope};
pub use semantic::Embedder;

pub use store::MemoryStore;
pub use types::{MemoryError, MemorySource, MemoryType, MemoryView, NewMemory, SaveMode};

use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock, RwLock};

use serde::{Deserialize, Serialize};
use tokio::sync::broadcast;

use kagent_core::protocol::AgentEvent;

use crate::sections::SectionError;
use crate::settings::Settings;

#[cfg(test)]
mod held_accept_tests;
#[cfg(test)]
mod held_tests;
#[cfg(test)]
mod held_walk_tests;
#[cfg(test)]
mod hub_tests;
#[cfg(test)]
mod map_gated;
#[cfg(test)]
mod live_rule_tests;
#[cfg(test)]
mod migration_tests;
#[cfg(test)]
mod recall_rule_tests;
#[cfg(test)]
mod rule_tests;
#[cfg(test)]
mod semantic_tests;
#[cfg(test)]
mod tests;

/// At most this many memory files, the two core files included (memory.md section 1).
pub const MAX_FILES: usize = 200;
/// At most this many captures of the browser extension wait for the owner's review at once (memory.md section 11), as the
/// import's `MAX_WAITING`: a page cannot fill the store with candidates.
pub const MAX_WAITING_CAPTURES: usize = 50;
/// At most this many characters in the body of one memory.
pub const MAX_BODY_CHARS: usize = 4000;
/// At most this many characters in the description of one memory.
pub const MAX_DESCRIPTION_CHARS: usize = 1024;
/// The first line of the content stands in for a missing description, cut here.
const LINE_DESCRIPTION_CHARS: usize = 140;
/// The core files (memory.md section 1): who the owner is, and what no tool can derive
/// about this machine.
pub const USER: &str = "user";
pub const MACHINE: &str = "machine";
/// The first line of a new `machine.md`: a comment that says what belongs there.
const MACHINE_SEED: &str = "<!-- What belongs here: what no tool can derive. Devices, addresses, services you run, pinned versions and why, past fixes and decisions. -->";
/// The generated flat index at the root, and the name a topic memory must not take (it
/// would be that file on a case-insensitive disk).
const INDEX: &str = "MEMORY.md";
const INDEX_NAME: &str = "memory";
/// The generated per-folder map (memory.md section 13.2), written by the store, never by
/// a model; and the name a topic memory must not take, for the same reason.
pub(crate) const INDEX_MAP: &str = "INDEX.md";
const INDEX_MAP_NAME: &str = "index";

/// Whether `name` would collide with a generated index file (memory.md section 13.2): a
/// model may not write it, and the loader skips it.
pub(crate) fn is_reserved_name(name: &str) -> bool {
    name.eq_ignore_ascii_case(INDEX_NAME) || name.eq_ignore_ascii_case(INDEX_MAP_NAME)
}
/// The five types of a topic memory, as a message lists them.
pub const TYPE_NAMES: &str = "user, feedback, machine, project or reference";
/// What every memory tool answers while `memory.enabled` is false.
pub const OFF: &str = "memory is off";

/// settings.memory (config.md section 11).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct MemorySection {
    /// false: no memory block in the prompt, no recall, and the memory tools answer
    /// "memory is off". The files stay editable in the UI.
    pub enabled: bool,
    /// 0..=8: how many memories related to the message go into the prompt.
    pub recall_count: u8,
    /// 0..=8000: their size together, in characters.
    pub recall_chars: u32,
    /// The model that makes the vectors of memory search (`<providerId>::<modelId>`); empty: none, search by words only
    /// (memory.md section 9).
    pub embedding_model: String,
}

impl Default for MemorySection {
    fn default() -> Self {
        Self { enabled: true, recall_count: 3, recall_chars: 1500, embedding_model: String::new() }
    }
}

impl MemorySection {
    /// A count or a size outside its range makes the settings file invalid.
    pub fn validate(&self) -> Result<(), SectionError> {
        if self.recall_count > 8 {
            return Err(SectionError::Invalid { key: "memory".into(), message: "recallCount must be between 0 and 8".into() });
        }
        if self.recall_chars > 8000 {
            return Err(SectionError::Invalid { key: "memory".into(), message: "recallChars must be between 0 and 8000".into() });
        }
        Ok(())
    }
}

/// A hub over a temporary folder, for the tests of the module.
#[cfg(test)]
pub(super) mod testing {
    use super::*;

    pub fn hub_with(settings: Arc<OnceLock<Arc<RwLock<Settings>>>>) -> (Arc<MemoryHub>, tempfile::TempDir, broadcast::Sender<AgentEvent>) {
        let dir = tempfile::tempdir().unwrap();
        let (events, _) = broadcast::channel(64);
        let hub = Arc::new(MemoryHub::new(MemoryStore::new(dir.path().join("memory")), dir.path().join("sessions"), settings, events.clone()));
        (hub, dir, events)
    }

    /// With the default settings.
    pub fn hub() -> (Arc<MemoryHub>, tempfile::TempDir, broadcast::Sender<AgentEvent>) {
        hub_with(Arc::new(OnceLock::new()))
    }

    /// A hub whose settings say memory is off.
    pub fn hub_off() -> (Arc<MemoryHub>, tempfile::TempDir) {
        let settings = Arc::new(RwLock::new(Settings::defaults()));
        settings.write().unwrap().patch(serde_json::json!({"memory": {"enabled": false}})).unwrap();
        let (hub, dir, _) = hub_with(Arc::new(OnceLock::from(settings)));
        (hub, dir)
    }

    /// A memory the agent writes.
    pub fn new(name: &str, r#type: MemoryType, body: &str) -> NewMemory {
        NewMemory { name: name.into(), description: String::new(), r#type, body: body.into(), source: MemorySource::Agent, project: None, origin: None }
    }

    /// What a tool answers: whether it is an error, and the text.
    pub async fn call(tool: &dyn kagent_core::tool::Tool, input: serde_json::Value) -> (bool, String) {
        let out = tool.call(input, kagent_core::tool::ToolContext::standalone(std::time::Duration::from_secs(5), 200_000)).await.expect("the tool runs");
        (out.is_error, out.content)
    }
}

/// What a new `user.md` says (memory.md section 1): the address and the language of the persona.
fn seed_text(address: &str, language: &str) -> String {
    let address = address.trim();
    let lang = match language {
        "sl" => "The owner wants answers in Slovenian.",
        "en" => "The owner wants answers in English.",
        _ => "The owner writes Slovenian or English: answer in that language.",
    };
    format!("Address the owner as {}.\n{lang}", if address.is_empty() { "the owner" } else { address })
}

/// The memory of one daemon: the store, the settings the tools read, the sessions
/// `session_search` looks at, and the event every change sends.
#[derive(Clone)]
pub struct MemoryHub {
    store: Arc<MemoryStore>,
    sessions: PathBuf,
    /// The daemon's settings, set once they are loaded (as for the screen tool); until
    /// then, and in tests, the defaults.
    settings: Arc<OnceLock<Arc<RwLock<Settings>>>>,
    events: broadcast::Sender<AgentEvent>,
    vectors: Arc<vectors::VectorIndex>,
    embedder: Arc<OnceLock<Arc<dyn Embedder>>>,
    /// Which memories a project's rule lets into a turn (memory.md section 12.3).
    recall_rules: Arc<rule::RecallRules>,
}

impl MemoryHub {
    /// Makes the folder, readable by the owner only. `sessions` is `<data>/sessions`.
    pub fn new(store: MemoryStore, sessions: impl Into<PathBuf>, settings: Arc<OnceLock<Arc<RwLock<Settings>>>>, events: broadcast::Sender<AgentEvent>) -> Self {
        // On the first start of this build the flat store is moved into the tree, backed up
        // first (memory.md section 13.3); a store that is already a tree is left unchanged.
        match store.migrate() {
            Ok(true) => tracing::info!("memory: migrated the flat store into the tree in {}", store.dir().display()),
            Ok(false) => {}
            Err(e) => tracing::warn!("memory migration {}: {e}", store.dir().display()),
        }
        if let Err(e) = store.secure() {
            tracing::warn!("memory folder {}: {e}", store.dir().display());
        }
        Self { store: Arc::new(store), sessions: sessions.into(), settings, events, vectors: Arc::new(vectors::VectorIndex::new(None)), embedder: Default::default(), recall_rules: Default::default() }
    }

    /// The store: private to `memory/`, so no other module can write past the hub (memory.md section 11.1, the walk of `held_walk_tests.rs`).
    fn store(&self) -> &Arc<MemoryStore> {
        &self.store
    }

    pub fn sessions_dir(&self) -> &Path {
        &self.sessions
    }

    /// settings.memory; the defaults until the daemon's settings are loaded.
    pub fn section(&self) -> MemorySection {
        self.settings.get().and_then(|s| s.read().ok().map(|s| s.memory_config())).unwrap_or_default()
    }

    pub fn enabled(&self) -> bool {
        self.section().enabled
    }

    fn changed(&self, name: &str, removed: bool) {
        let _ = self.events.send(AgentEvent::MemoryChanged { name: name.to_string(), removed });
        self.sync_in_background();
    }

    /// Every memory file by name, the superseded ones included, but never a HELD one (memory.md section 11.1): this and `get` are
    /// the choke point every path to a model reads through. The two core files exist afterwards (first use creates them).
    pub fn all(&self) -> Vec<Memory> {
        self.owner_all().into_iter().filter(|m| !m.held()).collect()
    }

    /// One memory by name, a superseded one too; a held one is not there.
    pub fn get(&self, name: &str) -> Option<Memory> {
        self.owner_get(name).filter(|m| !m.held())
    }

    /// Every memory file, the held ones included: for the owner's routes only (the Memory page, the import). The source walk of
    /// `held_walk_tests.rs` fails on a caller that is not on its list.
    pub(crate) fn owner_all(&self) -> Vec<Memory> {
        if let Some(settings) = self.settings.get().and_then(|s| s.read().ok()) {
            let persona = &settings.persona;
            self.store.set_seed(seed_text(&persona.address, &persona.language));
        }
        if let Err(e) = self.store.ensure_core() {
            tracing::warn!("memory: {e}");
        }
        self.store.load()
    }

    /// One memory by name, a held one included: for the owner's routes only, as `owner_all`.
    pub(crate) fn owner_get(&self, name: &str) -> Option<Memory> {
        self.store.get(name)
    }

    /// Whether `name` is a held memory: the tools refuse to touch one and answer as for an unknown name (memory.md section 11.1).
    /// A yes or no, never the text.
    pub(crate) fn is_held(&self, name: &str) -> bool {
        self.owner_get(name).is_some_and(|m| m.held())
    }

    /// Check a save without writing: what the card of `memory_save` shows.
    pub fn plan(&self, new: &NewMemory, replaces: Option<&str>) -> Result<store::Planned, MemoryError> {
        self.store.plan(new, replaces)
    }

    /// The current memories that match `query`, best first (the recall scorer). A search
    /// does not need memory to be on: the owner may look through the files.
    pub fn search(&self, query: &str, limit: usize) -> Vec<Memory> {
        self.search_for(query, limit, &|_| true)
    }

    /// `search` over the memories `keep` lets through.
    pub fn search_for(&self, query: &str, limit: usize, keep: &dyn Fn(&Memory) -> bool) -> Vec<Memory> {
        let all = self.all();
        recall::rank(all.iter().filter(|m| keep(m)), query, limit, today()).into_iter().map(|hit| hit.memory.clone()).collect()
    }

    /// Write a memory; with `replaces`, the memory it supersedes is marked and returned.
    pub fn save(&self, new: &NewMemory, replaces: Option<&str>, mode: SaveMode) -> Result<(Memory, Option<Memory>), MemoryError> {
        let (memory, old) = self.store.save(new, replaces, mode)?;
        self.changed(&memory.name, false);
        if let Some(old) = &old {
            self.changed(&old.name, false);
        }
        Ok((memory, old))
    }

    /// Change one memory under the store's lock; `edit` sees its current state, a held memory too: private to `memory/`, so only the
    /// owner's route calls it (a walk test keeps it so).
    fn update(&self, name: &str, edit: impl FnMut(&mut Memory) -> Result<(), MemoryError>) -> Result<Memory, MemoryError> {
        let memory = self.store.update(name, edit)?;
        self.changed(&memory.name, false);
        Ok(memory)
    }

    /// Mark a memory `validUntil: today`: it stays on disk and is no longer recalled. A held memory answers as one that does not
    /// exist (memory.md section 11.1): this is the model's side; the owner's route uses `owner_forget`.
    pub fn forget(&self, name: &str) -> Result<Memory, MemoryError> {
        self.forget_as(name, false)
    }

    /// `forget`, a held memory too: for the owner's routes only (the walk of `held_walk_tests.rs` lists its callers).
    pub(crate) fn owner_forget(&self, name: &str) -> Result<Memory, MemoryError> {
        self.forget_as(name, true)
    }

    fn forget_as(&self, name: &str, held_too: bool) -> Result<Memory, MemoryError> {
        let memory = self.store.forget(name, held_too)?;
        self.changed(&memory.name, false);
        Ok(memory)
    }

    /// Delete the file of a topic memory.
    pub fn remove(&self, name: &str) -> Result<(), MemoryError> {
        self.store.remove(name)?;
        self.changed(name, true);
        Ok(())
    }

    /// What the prompt of a turn needs (memory.md section 2): the block after the skills
    /// index, and whether the rule about saving memories belongs in the working rules
    /// (memory is on and the model has the memory tools: `memory_tools`).
    /// Outside a turn's scope (`scope` None) a memory that carries a project is left out: only a turn's scope lets one in
    /// (memory.md section 12.3).
    pub fn prompt_parts(&self, section: &MemorySection, user_text: &str, context_tokens: usize, memory_tools: bool) -> (String, bool) {
        self.prompt_parts_in(section, user_text, context_tokens, memory_tools, None)
    }

    /// `prompt_parts` for a turn of `scope`: the related memories are those the scope allows; the ones withheld are counted.
    pub fn prompt_parts_in(&self, section: &MemorySection, user_text: &str, context_tokens: usize, memory_tools: bool, scope: Option<&RecallScope>) -> (String, bool) {
        if !section.enabled {
            return (String::new(), false);
        }
        let all = self.all();
        let caps = recall::Caps::new(context_tokens, section.recall_chars);
        let (user, machine) = core_parts(&all, caps.core);
        let (topics, held): (Vec<&Memory>, Vec<&Memory>) = all.iter().filter(|m| !m.is_core()).partition(|m| self.recall_allowed(m, scope));
        if section.recall_count > 0 {
            self.count_withheld(held, user_text);
        }
        let ranked = recall::rank(topics, user_text, usize::from(section.recall_count), today());
        (recall::prompt_block(&user, &machine, &recall::fit_related(ranked, caps.related)), memory_tools)
    }

    /// The bodies of the two core files, for the context message of a live voice session
    /// (voice.md section 4): together at most `cap_chars`.
    pub fn core_text(&self, cap_chars: usize) -> String {
        let all = self.all();
        let (user, machine) = core_parts(&all, cap_chars);
        [user, machine].iter().filter(|s| !s.is_empty()).cloned().collect::<Vec<_>>().join("\n")
    }
}

impl Settings {
    /// settings.memory: whether KAgent remembers across sessions, and how much it
    /// recalls for a message.
    pub fn memory_config(&self) -> MemorySection {
        self.section::<MemorySection>("memory").unwrap_or_default()
    }
}

/// The bodies of `user.md` and `machine.md`, without their comments, together within
/// `cap` characters.
fn core_parts(all: &[Memory], cap: usize) -> (String, String) {
    let body = |name: &str| all.iter().find(|m| m.name == name).map_or_else(String::new, |m| recall::strip_comments(&m.body));
    recall::core_texts(&body(USER), &body(MACHINE), cap)
}
