//! The daemon's side of the models folder (`models-folder.md` section 2): the setting `models.dir` against its pin
//! `<data>/models/root.json`. `models_root` is what every load asks first, `models_root_to_write` what every write asks first (it makes
//! the default `~/models` when it is missing, and nothing else). Neither ever falls back to the default when a configured folder is not
//! ready: the configured path is the only one ever looked at.

use std::path::PathBuf;
use std::sync::{Arc, RwLock};

use kagent_core::fsperm::Owner;
use kagent_core::models_folder::refuse::Places;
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
        let cfg = self.models_section()?;
        let path = cfg.resolve(self.home().as_deref());
        let pinned = Pin::load(&self.pin_file()).is_some_and(|p| p.path == path);
        if cfg.is_default() && !pinned && std::fs::symlink_metadata(&path).is_err() && path.parent().is_some_and(|h| h.is_dir()) {
            return Ok(path);
        }
        self.models_root().map(|r| r.path().to_path_buf())
    }

    /// What the folder is compared with (the refused values): this daemon's own folders, the home folder, the source checkout.
    pub(crate) fn refused_places(&self) -> Places {
        let mut p = super::settings::places(self.home().as_deref());
        p.kagent = vec![self.dirs.config.clone(), self.dirs.data.clone()];
        p.allow_temp = self.temp_folders_ok;
        p
    }

    fn root_with(&self, make: bool) -> Result<ModelsRoot, Unavailable> {
        let cfg = self.models_section()?;
        let path = cfg.resolve(self.home().as_deref());
        let owner = Owner::of_this_process();
        let places = self.refused_places();
        let file = self.pin_file();
        let pin = Pin::load(&file).filter(|p| p.path == path);
        // The default `~/models` is made only at its very first use: once a pin of it exists, a missing folder is `missing` (an
        // unmounted home, a folder removed by hand), never made again and pinned anew without the owner (fix round S13).
        if make && cfg.is_default() && pin.is_none() && std::fs::symlink_metadata(&path).is_err() {
            ModelsRoot::make_default(&path).map_err(|e| Unavailable { path: path.clone(), why: Why::Unsafe(format!("{} could not be made ({e})", path.display())) })?;
        } else if let Some(pin) = pin {
            let root = ModelsRoot::open(&path, &pin, &owner, &places)?;
            // A pin without a mark (schema 1, or pinned at a look) gets the folder's mark at a write into the folder it matched by its
            // numbers: never at an open that found another folder (fix round S1).
            if make && pin.marker.is_none() {
                self.save_marked(&root, pin, &file);
            }
            return Ok(root);
        }
        let (root, pin) = ModelsRoot::first_sight(&path, &owner, &places)?;
        // The mark is written at a write into the folder (here, or the next one): a look at a folder makes nothing in it.
        if make {
            self.save_marked(&root, pin, &file);
        } else if let Err(e) = pin.save(&file) {
            tracing::warn!("the models folder's pin could not be saved to {}: {e}", file.display());
        }
        Ok(root)
    }

    /// The pin with the folder's mark (made when the folder has none), saved. A mark that cannot be made leaves the pin by its numbers.
    fn save_marked(&self, root: &ModelsRoot, mut pin: Pin, file: &std::path::Path) {
        match root.mark() {
            Ok(m) => pin.marker = Some(m),
            Err(e) => tracing::warn!("the models folder's mark could not be made: {e}"),
        }
        if let Err(e) = pin.save(file) {
            tracing::warn!("the models folder's pin could not be saved to {}: {e}", file.display());
        }
    }

    /// `settings.models` as it reads; a section that does not read makes the folder `unsafe`, never the default `~/models` (fix round
    /// S12: section 2 forbids a fallback).
    pub(crate) fn models_section(&self) -> Result<super::settings::ModelsSection, Unavailable> {
        let read = self.settings.read().unwrap().section::<super::settings::ModelsSection>("models");
        read.map_err(|e| {
            let path = super::settings::ModelsSection::default().resolve(self.home().as_deref());
            Unavailable { path, why: Why::Unsafe(format!("the setting models does not read ({e}): fix it in Settings -> Models -> Local models")) }
        })
    }
}

/// How a part of the daemon that is not `LocalModels` (local speech, OCR) reaches the models folder: it asks the one guard every time,
/// never keeps a path. Made empty, attached to the downloads once the daemon has made them; until then every answer is "not ready".
#[derive(Clone, Default)]
pub struct ModelsLink(Arc<RwLock<Option<Ask>>>);

/// Asks the models folder; `true` before a write.
type Ask = Arc<dyn Fn(bool) -> Result<ModelsRoot, String> + Send + Sync>;

impl std::fmt::Debug for ModelsLink {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ModelsLink")
    }
}

impl ModelsLink {
    pub fn attach(&self, lm: Arc<LocalModels>) {
        let ask: Ask = Arc::new(move |write| if write { lm.models_root_to_write() } else { lm.models_root() }.map_err(|u| u.to_string()));
        *self.0.write().unwrap() = Some(ask);
    }

    fn ask(&self, write: bool) -> Result<ModelsRoot, String> {
        let ask = self.0.read().unwrap().clone();
        ask.ok_or_else(|| "the models folder is not ready yet: the daemon is still starting".to_string())?(write)
    }

    /// The models folder before a model file is read or handed to a program; nothing is made.
    pub fn models_root(&self) -> Result<ModelsRoot, String> {
        self.ask(false)
    }

    /// The same before a model file is written (the default `~/models` is made, and only it).
    pub fn models_root_to_write(&self) -> Result<ModelsRoot, String> {
        self.ask(true)
    }

    /// Tests: a link to a fixed folder in a temporary place (a temporary folder is not refused there).
    #[cfg(test)]
    pub(crate) fn at(dir: &std::path::Path) -> Self {
        let dir = dir.to_path_buf();
        let link = Self::default();
        let ask: Ask = Arc::new(move |_| {
            if !dir.exists() {
                std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
            }
            let places = Places { allow_temp: true, ..Places::default() };
            ModelsRoot::first_sight(&dir, &Owner::of_this_process(), &places).map(|(r, _)| r).map_err(|u| u.to_string())
        });
        *link.0.write().unwrap() = Some(ask);
        link
    }
}

/// Tests: the models folder `dir` opened as a root (made when missing).
#[cfg(test)]
pub(crate) fn test_root(dir: &std::path::Path) -> ModelsRoot {
    ModelsLink::at(dir).models_root().unwrap()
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

    #[tokio::test]
    async fn a_refused_folder_in_the_settings_file_loads_and_makes_the_folder_unsafe() {
        use crate::settings::Settings;
        let r = rig(None, 64000).await;
        let file = r._dir.path().join("settings.json");
        std::fs::write(&file, br#"{"models": {"dir": "/usr/share/models"}}"#).unwrap();
        // LOADING succeeds (the old behaviour failed the whole settings and the daemon had no settings), the rest of KAgent works...
        let mut s = Settings::load(&file).expect("a refused folder does not fail the load");
        assert_eq!(s.models_config().dir, "/usr/share/models");
        s.patch(json!({"startup": {"greeting": {"enabled": false}}})).expect("other changes still save");
        // ...but SAVING that value is refused, with the sentence.
        let e = s.patch(json!({"models": {"dir": "/usr/share/models"}})).unwrap_err();
        assert!(e.contains("system folder"), "{e}");
        // The folder is unsafe: no model is loaded, nothing is made or downloaded, and the page can say why.
        *r.settings.write().unwrap() = s;
        let u = r.lm.models_root().unwrap_err();
        assert_eq!(u.state(), "unsafe");
        assert!(u.to_string().contains("is a system folder") && u.to_string().contains("nothing is downloaded"), "{u}");
        assert_eq!(r.lm.models_root_to_write().unwrap_err().state(), "unsafe");
        assert_eq!(r.lm.models_root_to_queue().unwrap_err().state(), "unsafe");
    }

    #[tokio::test]
    async fn a_folder_that_got_into_the_file_by_hand_is_refused_at_use_even_with_a_pin() {
        let r = rig(None, 64000).await;
        let dir = r._dir.path().join("disk/models");
        std::fs::create_dir_all(&dir).unwrap();
        r.settings.write().unwrap().extra.insert("models".into(), json!({"dir": dir}));
        r.lm.models_root().unwrap();
        // The file is edited by hand: the pinned folder is now KAgent's own data folder.
        let data = r._dir.path().join("data");
        std::fs::create_dir_all(&data).unwrap();
        r.settings.write().unwrap().extra.insert("models".into(), json!({"dir": data}));
        let u = r.lm.models_root().unwrap_err();
        assert_eq!(u.state(), "unsafe");
        assert!(u.to_string().contains("KAgent's own folder"), "{u}");
    }
}
