//! The daemon's side of the models folder (`models-folder.md` section 2): the setting `models.dir` against its pin
//! `<data>/models/root.json`. `models_root` is what every load asks first, `models_root_to_write` what every write asks first (it makes
//! the default `~/models` when it is missing, and nothing else). Neither ever falls back to the default when a configured folder is not
//! ready: the configured path is the only one ever looked at.

use std::path::PathBuf;

use kagent_core::fsperm::Owner;
use kagent_core::models_folder::{ModelsRoot, Pin, Unavailable, Why, PIN_FILE};

use super::LocalModels;

impl LocalModels {
    /// `<data>/models/root.json`.
    pub(crate) fn pin_file(&self) -> PathBuf {
        self.dirs.data.join("models").join(PIN_FILE)
    }

    /// The models folder, open and checked against its pin; else why it is not available. Nothing is created. A folder with no pin of its
    /// own (an upgrade, or the setting changed by hand) is pinned at this first sight when it exists and passes the trust rule.
    pub(crate) fn models_root(&self) -> Result<ModelsRoot, Unavailable> {
        self.root_with(false)
    }

    /// The same before a model file is written: the default `~/models` (and only it) is made, 0700, inside a home folder that exists.
    pub(crate) fn models_root_to_write(&self) -> Result<ModelsRoot, Unavailable> {
        self.root_with(true)
    }

    /// Before a download is queued: the folder's path when the folder is ready, or when it is the default `~/models` that is not made
    /// yet (the transfer makes it, `models_root_to_write`); else why not. Nothing is created.
    pub(crate) fn models_root_to_queue(&self) -> Result<PathBuf, Unavailable> {
        let cfg = self.settings.read().unwrap().models_config();
        let path = cfg.resolve(self.home().as_deref());
        if cfg.is_default() && std::fs::symlink_metadata(&path).is_err() && path.parent().is_some_and(|h| h.is_dir()) {
            return Ok(path);
        }
        self.models_root().map(|r| r.path().to_path_buf())
    }

    fn root_with(&self, make: bool) -> Result<ModelsRoot, Unavailable> {
        let cfg = self.settings.read().unwrap().models_config();
        let path = cfg.resolve(self.home().as_deref());
        let owner = Owner::of_this_process();
        let file = self.pin_file();
        let pin = Pin::load(&file).filter(|p| p.path == path);
        if make && cfg.is_default() && std::fs::symlink_metadata(&path).is_err() {
            ModelsRoot::make_default(&path).map_err(|e| Unavailable { path: path.clone(), why: Why::Unsafe(format!("{} could not be made ({e})", path.display())) })?;
        } else if let Some(pin) = pin {
            return ModelsRoot::open(&path, &pin, &owner);
        }
        let (root, pin) = ModelsRoot::first_sight(&path, &owner)?;
        if let Err(e) = pin.save(&file) {
            tracing::warn!("the models folder's pin could not be saved to {}: {e}", file.display());
        }
        Ok(root)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::super::tests::rig;

    #[tokio::test]
    async fn never_the_default_when_the_configured_folder_is_missing() {
        let r = rig(None, 64000).await;
        let home = r.lm.home().unwrap();
        // The default folder is there and full; the configured one is not.
        std::fs::create_dir_all(format!("{home}/models/a/b")).unwrap();
        std::fs::write(format!("{home}/models/a/b/m.gguf"), b"GGUF").unwrap();
        let other = r._dir.path().join("disk/models");
        r.settings.write().unwrap().extra.insert("models".into(), json!({"dir": other}));
        for u in [r.lm.models_root().unwrap_err(), r.lm.models_root_to_write().unwrap_err()] {
            assert_eq!(u.path, other);
            assert!(u.to_string().contains("is its disk mounted?"), "{u}");
        }
        assert!(!other.exists(), "a configured folder is never made");
        assert_eq!(r.lm.models_dir(), other, "the path stays the configured one");
    }

    #[tokio::test]
    async fn an_upgrade_pins_an_existing_folder_once() {
        let r = rig(None, 64000).await;
        let dir = r._dir.path().join("disk/models");
        std::fs::create_dir_all(&dir).unwrap();
        r.settings.write().unwrap().extra.insert("models".into(), json!({"dir": dir}));
        assert!(!r.lm.pin_file().exists());
        r.lm.models_root().unwrap();
        let pin = kagent_core::models_folder::Pin::load(&r.lm.pin_file()).unwrap();
        assert_eq!(pin.path, dir);
        // Later an empty folder at the same path (the disk not mounted, a folder made at its mount point): changed, not pinned again.
        std::fs::rename(&dir, r._dir.path().join("disk/was")).unwrap();
        std::fs::create_dir(&dir).unwrap();
        assert_eq!(r.lm.models_root().unwrap_err().state(), "changed");
        assert_eq!(kagent_core::models_folder::Pin::load(&r.lm.pin_file()).unwrap(), pin, "the pin stayed");
    }

    #[tokio::test]
    async fn the_default_is_made_at_the_first_write_and_only_then() {
        let r = rig(None, 64000).await;
        let dir = std::path::PathBuf::from(format!("{}/models", r.lm.home().unwrap()));
        assert_eq!(r.lm.models_root().unwrap_err().state(), "missing");
        assert!(!dir.exists(), "a read makes nothing");
        r.lm.models_root_to_write().unwrap();
        assert!(dir.is_dir());
        assert!(r.lm.models_root().is_ok());
    }
}
