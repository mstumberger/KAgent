//! The migration of a flat store into the folder tree, its backup, and the core files (moved from store.rs).

use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;

use kagent_core::skills::frontmatter;

use super::super::file;
use super::super::tree::copy_dir_all;
use super::super::{is_reserved_name, today, MemoryType, MACHINE, MACHINE_SEED, USER};
use super::MemoryStore;

impl MemoryStore {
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
}
