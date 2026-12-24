//! The memory store (memory.md section 1): the folder `<config>/memory/`, its files, the
//! two core files, the limits and the generated index `MEMORY.md`.

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use chrono::{DateTime, Utc};
use kagent_core::skills::frontmatter;

use super::file;
use super::tree::{is_regular_file, subfolder, walk_memory_files};
use super::{is_core, is_reserved_name, today, Memory, MemoryError, SaveMode, MACHINE, USER};

/// What a save was checked to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Planned {
    /// The memory to write.
    pub memory: Memory,
    /// A memory of that name exists already and is replaced.
    pub existed: bool,
    /// The memory named with `replaces`.
    pub old: Option<Memory>,
}

/// The folder `<config>/memory/`.
pub struct MemoryStore {
    dir: PathBuf,
    /// What a new `user.md` says: the address and the language of the persona.
    seed: Mutex<String>,
    /// Held during every change, so that two of them cannot interleave.
    lock: Mutex<()>,
}

impl MemoryStore {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self {
            dir: dir.into(),
            seed: Mutex::new(String::from("The owner writes Slovenian or English: answer in that language.")),
            lock: Mutex::new(()),
        }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// The file of the memory `name`: wherever it sits in the tree (memory.md section 13.1),
    /// or, when there is none, the place a flat lookup would use (an existence check or a
    /// test that writes a new file directly).
    pub fn path(&self, name: &str) -> PathBuf {
        self.find(name).unwrap_or_else(|| self.dir.join(format!("{name}.md")))
    }

    /// The existing file of `name`, looked up by name across the tree (memory.md section
    /// 13.1): the fixed folders and the root first, then every `projects/<project>/`. A
    /// name is one file, so the first hit is the file.
    fn find(&self, name: &str) -> Option<PathBuf> {
        let file = format!("{name}.md");
        for sub in ["core", "people", "feedback", "machine", "reference", ""] {
            let path = if sub.is_empty() { self.dir.join(&file) } else { self.dir.join(sub).join(&file) };
            if is_regular_file(&path) {
                return Some(path);
            }
        }
        if let Ok(rd) = std::fs::read_dir(self.dir.join("projects")) {
            for entry in rd.flatten() {
                if entry.file_type().is_ok_and(|t| t.is_dir()) {
                    let path = entry.path().join(&file);
                    if is_regular_file(&path) {
                        return Some(path);
                    }
                }
            }
        }
        None
    }

    /// Where a memory's file belongs, derived from its type and project (memory.md section
    /// 13.1): the folder the model never gives.
    fn target_path(&self, m: &Memory) -> PathBuf {
        self.dir.join(subfolder(m.is_core(), m.r#type, m.project.as_deref())).join(format!("{}.md", m.name))
    }

    /// What a new `user.md` says (the persona).
    pub fn set_seed(&self, text: impl Into<String>) {
        *self.seed.lock().unwrap_or_else(|e| e.into_inner()) = text.into();
    }

    /// The folder and every folder under it are 0700, and every file is 0600 (memory.md
    /// section 8). The tree (section 13) is walked; a symlink is left untouched.
    pub fn secure(&self) -> std::io::Result<()> {
        std::fs::create_dir_all(&self.dir)?;
        std::fs::set_permissions(&self.dir, std::fs::Permissions::from_mode(0o700))?;
        let mut stack = vec![self.dir.clone()];
        while let Some(dir) = stack.pop() {
            for entry in std::fs::read_dir(&dir)?.flatten() {
                let Ok(ft) = entry.file_type() else { continue };
                if ft.is_dir() {
                    std::fs::set_permissions(entry.path(), std::fs::Permissions::from_mode(0o700))?;
                    stack.push(entry.path());
                } else if ft.is_file() {
                    std::fs::set_permissions(entry.path(), std::fs::Permissions::from_mode(0o600))?;
                }
            }
        }
        Ok(())
    }

    /// Every memory file by name, the superseded and the HELD ones included. Skipped: the
    /// index, a name that is not valid, a link, anything that is not a regular file, and a
    /// file that cannot be read or parsed. Only the memory module calls it: everything else
    /// reads through `MemoryHub::all`, which leaves a held memory out (memory.md section 11.1).
    pub(super) fn load(&self) -> Vec<Memory> {
        let today = today();
        let mut files = walk_memory_files(&self.dir);
        // By name (as a flat store listed), and a name is one file: if the same name is in
        // two folders (not produced by a write) the first by path wins.
        files.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
        files.dedup_by(|a, b| a.0 == b.0);
        files.into_iter().filter_map(|(name, path)| self.read(&name, &path, today)).collect()
    }

    /// Every memory file, after the two core files exist: a change to the store is a
    /// first use too, so the index it rewrites names them.
    fn files(&self) -> Result<Vec<Memory>, MemoryError> {
        self.ensure_core().map_err(|e| MemoryError::Io(format!("cannot create the core files in {}: {e}", self.dir.display())))?;
        Ok(self.load())
    }

    /// One memory by name, a superseded or a held one too. Only the memory module calls it
    /// (`MemoryHub::get` leaves a held memory out).
    pub(super) fn get(&self, name: &str) -> Option<Memory> {
        if is_reserved_name(name) || !frontmatter::valid_name(name) {
            return None;
        }
        let path = self.path(name);
        if !std::fs::symlink_metadata(&path).ok()?.file_type().is_file() {
            return None;
        }
        self.read(name, &path, today())
    }

    fn read(&self, name: &str, path: &Path, today: chrono::NaiveDate) -> Option<Memory> {
        let raw = std::fs::read_to_string(path).ok()?;
        let mut m = file::parse(name, &raw, today)?;
        m.bytes = raw.len() as u64;
        m.modified = std::fs::metadata(path).ok().and_then(|md| md.modified().ok()).map(DateTime::<Utc>::from);
        Some(m)
    }

    /// Check a save against the store, without writing: what the card of `memory_save`
    /// shows. A save of the agent's may take the name of a memory that exists.
    pub fn plan(&self, new: &super::NewMemory, replaces: Option<&str>) -> Result<Planned, MemoryError> {
        let _guard = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        plan_new(&self.load(), new, replaces, SaveMode::Overwrite, today())
    }

    /// Write a memory. With `replaces`, that memory gets `validUntil: today` and
    /// `supersededBy`, and is returned. The index is rewritten.
    pub fn save(&self, new: &super::NewMemory, replaces: Option<&str>, mode: SaveMode) -> Result<(Memory, Option<Memory>), MemoryError> {
        let _guard = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        let today = today();
        let mut all = self.files()?;
        let plan = plan_new(&all, new, replaces, mode, today)?;
        let created = all.iter().find(|m| m.name == plan.memory.name).map_or(today, |m| m.created);
        let memory = self.write(&mut all, Memory { created, ..plan.memory })?;
        let replaced = match plan.old {
            Some(old) => {
                let old = Memory { valid_until: Some(today), superseded_by: Some(memory.name.clone()), updated: today, ..old };
                Some(self.write(&mut all, old)?)
            }
            None => None,
        };
        self.index(&all)?;
        Ok((memory, replaced))
    }

    /// Change one memory; `edit` gets its current state. What it leaves is checked like a
    /// new memory. `updated` becomes today.
    pub fn update(&self, name: &str, mut edit: impl FnMut(&mut Memory) -> Result<(), MemoryError>) -> Result<Memory, MemoryError> {
        let _guard = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        let mut all = self.files()?;
        let mut memory = all.iter().find(|m| m.name == name).cloned().ok_or_else(|| MemoryError::Unknown(unknown(name)))?;
        edit(&mut memory)?;
        check_stored(&memory)?;
        memory.updated = today();
        let memory = self.write(&mut all, memory)?;
        self.index(&all)?;
        Ok(memory)
    }

    /// Mark a topic memory `validUntil: today`: it stays on disk and is no longer
    /// recalled. One that is out of recall already is left as it is.
    /// `held_too` false (every caller but the owner's route): a held memory answers as one that does not exist, checked under the
    /// lock, so its text is never handed back (memory.md section 11.1).
    pub fn forget(&self, name: &str, held_too: bool) -> Result<Memory, MemoryError> {
        let _guard = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        let mut all = self.files()?;
        let mut memory = all.iter().find(|m| m.name == name && (held_too || !m.held())).cloned().ok_or_else(|| MemoryError::Unknown(unknown(name)))?;
        if memory.is_core() {
            return Err(MemoryError::Core(format!("the core files '{USER}' and '{MACHINE}' are not forgotten: edit them in Settings -> Memory")));
        }
        if memory.valid_until.is_none() {
            memory.valid_until = Some(today());
            memory = self.write(&mut all, memory)?;
            self.index(&all)?;
        }
        Ok(memory)
    }

    /// Delete the file of a topic memory.
    pub fn remove(&self, name: &str) -> Result<(), MemoryError> {
        let _guard = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        if is_core(name) {
            return Err(MemoryError::Core(format!("'{name}' is a core file and is not deleted: clear its text in Settings -> Memory instead")));
        }
        let path = self.path(name);
        if !std::fs::symlink_metadata(&path).is_ok_and(|m| m.file_type().is_file()) {
            return Err(MemoryError::Unknown(unknown(name)));
        }
        std::fs::remove_file(&path).map_err(|e| MemoryError::Io(format!("cannot remove {}: {e}", path.display())))?;
        self.index(&self.files()?)?;
        Ok(())
    }
}

mod index;
mod migrate;
mod plan;

use plan::{check_stored, plan_new, unknown};
