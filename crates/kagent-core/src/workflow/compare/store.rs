//! Where comparisons are kept: `<data>/comparisons/<id>.json`, mode 0600, written atomically (a temporary file, then rename).

use std::path::{Path, PathBuf};

use super::Comparison;

pub struct CompareStore {
    dir: PathBuf,
}

/// `cmp_` and 8 lowercase hex digits: the only shape of an id that becomes a file name.
pub fn valid_id(id: &str) -> bool {
    id.strip_prefix("cmp_").is_some_and(|h| h.len() == 8 && h.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)))
}

impl CompareStore {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into() }
    }

    fn file(&self, id: &str) -> PathBuf {
        self.dir.join(format!("{id}.json"))
    }

    pub fn save(&self, c: &Comparison) -> std::io::Result<()> {
        if !valid_id(&c.id) {
            return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "not a comparison id"));
        }
        std::fs::create_dir_all(&self.dir)?;
        write_atomic(&self.file(&c.id), &serde_json::to_vec_pretty(c).map_err(std::io::Error::other)?)
    }

    /// The record's file is removed; a record that is not there is already removed.
    pub fn remove(&self, id: &str) -> std::io::Result<()> {
        if !valid_id(id) {
            return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "not a comparison id"));
        }
        match std::fs::remove_file(self.file(id)) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        }
    }

    /// Every readable comparison; a file that cannot be read is skipped with a warning and left on disk.
    pub fn load_all(&self) -> Vec<Comparison> {
        let Ok(rd) = std::fs::read_dir(&self.dir) else { return Vec::new() };
        let mut out = Vec::new();
        for e in rd.flatten() {
            let path = e.path();
            if path.extension().and_then(|x| x.to_str()) != Some("json") {
                continue;
            }
            match std::fs::read(&path).map_err(|e| e.to_string()).and_then(|b| serde_json::from_slice::<Comparison>(&b).map_err(|e| e.to_string())) {
                Ok(c) if valid_id(&c.id) => out.push(c),
                Ok(_) => tracing::warn!("comparison {} has a wrong id: skipped", path.display()),
                Err(why) => tracing::warn!("comparison {} could not be read: {why}", path.display()),
            }
        }
        out
    }
}

fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    crate::atomic::write_with(path, bytes, crate::atomic::Options::PRIVATE_SYNCED)
}
