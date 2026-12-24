//! The memory store (memory.md section 1): the folder `<config>/memory/`, its files, the
//! two core files, the limits and the generated index `MEMORY.md`.

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use chrono::{DateTime, Utc};
use kagent_core::skills::frontmatter;

use super::file;
use super::guard::{self, REFUSED};
use super::tree::{copy_dir_all, index_header, index_line, index_map_files, is_regular_file, project_files_section, subfolder, walk_memory_files};
use super::{is_core, is_reserved_name, today, Memory, MemoryError, MemorySource, MemoryType, SaveMode, INDEX, INDEX_MAP, MACHINE, MACHINE_SEED, MAX_BODY_CHARS, MAX_DESCRIPTION_CHARS, MAX_FILES, USER};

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

    /// Move a flat store into the folder tree (memory.md section 13.3), once. If any
    /// memory file sits directly under `memory/` the store is still flat: FIRST the whole
    /// folder is copied to `memory.bak-<YYYYMMDD>` beside it (never overwriting or deleting
    /// an existing backup), THEN each file is moved into the folder its type (and project)
    /// imply; a file whose frontmatter `type` is unknown goes to `reference/` and is marked
    /// `reviewed: false`. A store that is already a tree is left unchanged and no backup is
    /// made. Returns whether it migrated.
    pub fn migrate(&self) -> std::io::Result<bool> {
        let _guard = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        let flat = self.flat_files();
        if flat.is_empty() {
            return Ok(false);
        }
        self.backup()?;
        let today = today();
        for (name, path) in flat {
            let Ok(raw) = std::fs::read_to_string(&path) else { continue };
            let Some(mut m) = file::parse(&name, &raw, today) else { continue };
            let unknown_type = file::raw_type(&raw).is_some_and(|t| MemoryType::parse(&t).is_none());
            if unknown_type {
                m.r#type = MemoryType::Reference;
                m.reviewed = false;
            }
            let target = self.target_path(&m);
            if target == path {
                continue;
            }
            if let Some(parent) = target.parent() {
                if !parent.exists() {
                    std::fs::create_dir_all(parent)?;
                    std::fs::set_permissions(parent, std::fs::Permissions::from_mode(0o700))?;
                }
            }
            if unknown_type {
                // The type and the review flag changed, so the file is rewritten, not moved.
                file::write_private(&target, &file::render(&m))?;
                std::fs::remove_file(&path)?;
            } else {
                std::fs::rename(&path, &target)?;
            }
        }
        let all = self.load();
        self.write_index(&all)?;
        self.write_tree_index(&all)?;
        Ok(true)
    }

    /// The memory files directly under `memory/` (not in a folder): what a flat store has.
    fn flat_files(&self) -> Vec<(String, PathBuf)> {
        let Ok(rd) = std::fs::read_dir(&self.dir) else { return Vec::new() };
        rd.flatten()
            .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
            .map(|e| e.path())
            .filter_map(|path| {
                let name = path.file_name()?.to_str()?.strip_suffix(".md")?.to_string();
                (!is_reserved_name(&name) && frontmatter::valid_name(&name)).then_some((name, path))
            })
            .collect()
    }

    /// Copy `memory/` to `memory.bak-<YYYYMMDD>` beside it before the migration (the owner's
    /// rule: back up before a migrating build). An existing backup of the day is kept, never
    /// overwritten and never deleted.
    fn backup(&self) -> std::io::Result<()> {
        let Some(parent) = self.dir.parent() else { return Ok(()) };
        let stem = self.dir.file_name().and_then(|s| s.to_str()).unwrap_or("memory");
        let dest = parent.join(format!("{stem}.bak-{}", today().format("%Y%m%d")));
        if dest.exists() {
            return Ok(());
        }
        copy_dir_all(&self.dir, &dest)
    }

    /// The two core files, where one is missing: `user.md` with what the persona says
    /// about the owner, `machine.md` with a comment that says what belongs there.
    /// Nothing else is filled in (memory.md section 1).
    pub fn ensure_core(&self) -> std::io::Result<()> {
        let seed = self.seed.lock().unwrap_or_else(|e| e.into_inner()).clone();
        for (name, text) in [(USER, seed), (MACHINE, MACHINE_SEED.to_string())] {
            // The core files live in `core/` (memory.md section 13.1); write there, not at
            // the flat fallback the lookup returns for a name with no file yet.
            let path = self.dir.join("core").join(format!("{name}.md"));
            if !path.exists() {
                file::write_private(&path, &format!("{text}\n"))?;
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

    /// The generated maps: `MEMORY.md` (the flat root index) and the per-folder `INDEX.md`
    /// tree (memory.md section 13.2). A failed write names the file.
    fn index(&self, all: &[Memory]) -> Result<(), MemoryError> {
        self.write_index(all).map_err(|e| MemoryError::Io(format!("cannot write {}: {e}", self.dir.join(INDEX).display())))?;
        self.write_tree_index(all).map_err(|e| MemoryError::Io(format!("cannot write the folder indexes in {}: {e}", self.dir.display())))
    }

    /// The per-folder `INDEX.md` tree (memory.md section 13.2): a map of each folder's
    /// current files, written by the store, never by a model. The stale maps are removed
    /// first, then the root map (the non-`projects/` folders) and each folder's map are
    /// written, so a folder emptied by a delete keeps no map.
    fn write_tree_index(&self, all: &[Memory]) -> std::io::Result<()> {
        let today = today();
        for path in index_map_files(&self.dir) {
            let _ = std::fs::remove_file(path);
        }
        let mut groups: std::collections::BTreeMap<PathBuf, Vec<&Memory>> = std::collections::BTreeMap::new();
        for m in all.iter().filter(|m| m.recalled(today)) {
            groups.entry(subfolder(m.is_core(), m.r#type, m.project.as_deref())).or_default().push(m);
        }
        for list in groups.values_mut() {
            list.sort_by(|a, b| a.name.cmp(&b.name));
        }
        let mut root = index_header("Memory");
        for (folder, mems) in &groups {
            if folder.starts_with("projects") {
                continue;
            }
            root.push_str(&format!("\n## {}\n", folder.display()));
            for m in mems {
                root.push_str(&index_line(m));
            }
        }
        file::write_private(&self.dir.join(INDEX_MAP), &root)?;
        for (folder, mems) in &groups {
            let mut out = index_header(&folder.display().to_string());
            if folder.starts_with("projects") {
                if let Some(section) = project_files_section(mems) {
                    out.push_str(&section);
                }
            }
            out.push('\n');
            for m in mems {
                out.push_str(&index_line(m));
            }
            file::write_private(&self.dir.join(folder).join(INDEX_MAP), &out)?;
        }
        Ok(())
    }

    /// Write the file of `m` and keep `all` in step with it.
    fn write(&self, all: &mut Vec<Memory>, mut m: Memory) -> Result<Memory, MemoryError> {
        m.description = file::one_line(&m.description);
        let text = file::render(&m);
        let path = self.target_path(&m);
        // Where the file is now (if any): a changed type or project moves it to another
        // folder (memory.md section 13.1); the old file is removed so a name is one file.
        let existing = self.find(&m.name);
        file::write_private(&path, &text).map_err(|e| MemoryError::Io(format!("cannot write {}: {e}", path.display())))?;
        if let Some(old) = existing {
            if old != path {
                let _ = std::fs::remove_file(&old);
            }
        }
        m.bytes = text.len() as u64;
        m.modified = Some(Utc::now());
        match all.iter_mut().find(|x| x.name == m.name) {
            Some(slot) => *slot = m.clone(),
            None => all.push(m.clone()),
        }
        Ok(m)
    }

    /// `MEMORY.md` (memory.md section 1): one line per current memory, rewritten on
    /// every change. Editing it has no effect.
    pub fn write_index(&self, all: &[Memory]) -> std::io::Result<()> {
        let today = today();
        let mut out = String::from("# Memory\n\nGenerated by KAgent from the files in this folder. Editing it has no effect: it is rewritten on every change.\n\n");
        let mut current: Vec<&Memory> = all.iter().filter(|m| m.recalled(today)).collect();
        current.sort_by(|a, b| a.name.cmp(&b.name));
        for m in current {
            out.push_str(&format!("- [{}]({}.md) - {}\n", m.name, m.name, file::one_line(&m.description)));
        }
        file::write_private(&self.dir.join(INDEX), &out)
    }
}

fn unknown(name: &str) -> String {
    format!("there is no memory named '{name}'")
}

/// Check a new memory against what the store holds.
fn plan_new(all: &[Memory], new: &super::NewMemory, replaces: Option<&str>, mode: SaveMode, today: chrono::NaiveDate) -> Result<Planned, MemoryError> {
    use MemoryError as E;
    let name = new.name.trim();
    if !frontmatter::valid_name(name) {
        return Err(E::Invalid(format!("the name '{}' is not valid: lowercase letters, digits and hyphens, a letter or a digit first, at most 64 characters", new.name.trim())));
    }
    if is_core(name) {
        return Err(E::Core(format!("'{name}' is a core file: change its text in Settings -> Memory, or choose another name")));
    }
    if is_reserved_name(name) {
        let file = if name.eq_ignore_ascii_case("index") { INDEX_MAP } else { INDEX };
        return Err(E::Invalid(format!("'{name}' would overwrite the index {file}: choose another name")));
    }
    let body = new.body.trim();
    if body.is_empty() {
        return Err(E::Invalid("the content is empty: write the fact to remember".into()));
    }
    let description = file::one_line(&new.description);
    check_text(name, &description, body)?;
    let existing = all.iter().find(|m| m.name == name);
    // Create never writes over a file: the browser capture answers the name it found (extension.md section 7), the owner's POST and
    // the import say it exists.
    if mode == SaveMode::Create && existing.is_some() {
        return Err(E::Exists(format!("a memory named '{name}' exists already; change it instead")));
    }
    // A held memory (memory.md section 11.1: an import or a capture not accepted) is the owner's to accept or reject: no other writer
    // saves over it or replaces it, and the answer says no more than that the name cannot be used (replacing answers as for an
    // unknown name). Checked under the lock.
    let other_writer = !matches!(new.source, MemorySource::User | MemorySource::Import);
    if other_writer && existing.is_some_and(Memory::held) {
        return Err(E::Invalid(format!("the name '{name}' cannot be used: choose another name")));
    }
    // A page cannot fill the store with candidates: counted here, under the lock (memory.md section 11).
    if existing.is_none() && new.source == MemorySource::Capture && all.iter().filter(|m| m.source == MemorySource::Capture && m.held() && !m.superseded(today)).count() >= super::MAX_WAITING_CAPTURES {
        return Err(E::Waiting);
    }
    // A memory of one project is not overwritten from a turn of another, or of none (memory.md section 12.1).
    if existing.is_some_and(|m| m.project.is_some() && m.project != new.project) {
        return Err(E::Exists(format!("a memory named '{name}' exists and belongs to another project: choose another name")));
    }
    let old = match replaces.map(str::trim).filter(|r| !r.is_empty()) {
        Some(old) if old == name => return Err(E::Invalid("a memory cannot replace itself: save it under its own name, without replaces".into())),
        Some(old) if is_core(old) => return Err(E::Core(format!("'{old}' is a core file and is not replaced: change its text in Settings -> Memory"))),
        // No writer replaces a held memory, the owner's own save included (the owner rejects one with Delete or Forget): `save` never
        // hands a held memory back as the one it replaced (memory.md section 11.1).
        Some(old) => Some(all.iter().find(|m| m.name == old && !m.held()).cloned().ok_or_else(|| E::Unknown(format!("there is no memory named '{old}' to replace")))?),
        None => None,
    };
    if existing.is_none() && all.len() >= MAX_FILES {
        return Err(E::Full);
    }
    let description = if description.is_empty() { file::first_line(body, super::LINE_DESCRIPTION_CHARS) } else { description };
    Ok(Planned {
        memory: Memory {
            name: name.to_string(),
            description,
            body: body.to_string(),
            r#type: new.r#type,
            created: today,
            updated: today,
            source: new.source,
            reviewed: new.source == MemorySource::User,
            valid_until: None,
            superseded_by: None,
            project: new.project.clone(),
            modified: None,
            bytes: 0,
            origin: new.origin.clone(),
        },
        existed: existing.is_some(),
        old,
    })
}

/// What a stored memory must keep to: not empty (a core file may be cleared), within
/// the limits, and no secret (memory.md section 4).
fn check_stored(m: &Memory) -> Result<(), MemoryError> {
    if !m.is_core() && m.body.trim().is_empty() {
        return Err(MemoryError::Invalid("the content is empty: write the fact to remember".into()));
    }
    check_text(&m.name, &m.description, m.body.trim())
}

fn check_text(name: &str, description: &str, body: &str) -> Result<(), MemoryError> {
    if body.chars().count() > MAX_BODY_CHARS {
        return Err(MemoryError::Invalid(format!("the content has {} characters; at most {MAX_BODY_CHARS} are kept", body.chars().count())));
    }
    if description.chars().count() > MAX_DESCRIPTION_CHARS {
        return Err(MemoryError::Invalid(format!("the description has {} characters; at most {MAX_DESCRIPTION_CHARS} are kept", description.chars().count())));
    }
    if let Some(looks) = guard::find_secret(&format!("{description}\n{body}")) {
        return Err(MemoryError::Invalid(format!("memory '{name}': {REFUSED} (it looks like {looks})")));
    }
    Ok(())
}
