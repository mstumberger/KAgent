//! The local speech engines (local-speech.md): whisper.cpp and Piper, programs the owner installs and KAgent runs; their model and voice
//! files, downloaded only by the owner's click on the Speech card, licence first. `engines.rs` is what can be installed, `store.rs`
//! where the files live and what is known of them.

pub mod egress;
pub mod engines;
pub mod http;
pub mod install;
pub mod program;
pub mod store;
#[cfg(test)]
mod tests_install;
#[cfg(test)]
mod tests_race;

use std::path::PathBuf;
use std::sync::{Arc, RwLock};

use serde_json::{json, Value};

use crate::settings::Settings;
use engines::{Catalog, Engine};
use kagent_core::models_folder::{ModelsRoot, Want};
use store::Store;

use crate::local_models::root::ModelsLink;

/// What a model or a caller reads when an engine is not installed: it can only point to the owner's card.
pub fn not_installed(name: &str) -> String {
    format!("{name} is not installed: the owner installs it in Settings -> Voice -> Speech.")
}

/// An engine ready to run: its program, the files of the model or voice set.
#[derive(Debug, Clone)]
pub struct Ready {
    pub engine: String,
    pub choice: String,
    pub program: PathBuf,
    /// The folder of the choice's files (bound read-only into the sandbox).
    pub dir: PathBuf,
    /// The main file: the whisper model, the Piper voice's `.onnx`.
    pub model: PathBuf,
}

pub struct LocalSpeech {
    pub catalog: Catalog,
    pub store: Store,
    /// The models folder: attached with the downloads (`connect`); the store holds the same link.
    pub(crate) link: ModelsLink,
    pub settings: Arc<RwLock<Settings>>,
    /// The downloads of the Local models page (attached at start).
    lm: std::sync::OnceLock<Arc<crate::local_models::LocalModels>>,
    /// The sandbox's probe, proven before a run (local-speech.md section 6).
    pub sandbox: Arc<kagent_core::sandbox::Cached>,
    /// KAgent's own folders: a program's folder may never be or hold one of them.
    own_dirs: Vec<PathBuf>,
    /// The rows (`<engine>/<choice>/<file>`) of a choice removed while they were still downloading: a row of these that finishes anyway
    /// has its file deleted and records nothing (security review 1, NIT 14).
    pub(super) removed: std::sync::Mutex<std::collections::HashSet<String>>,
}

impl LocalSpeech {
    /// `<data>/speech/` of the daemon; the catalog's host replaced by the debug seam `KAGENT_FAKE_SPEECH_HOST` in a test daemon only.
    pub fn new(config_dir: PathBuf, data_dir: PathBuf, settings: Arc<RwLock<Settings>>) -> Arc<Self> {
        let mut catalog = Catalog::shipped();
        if let Some(host) = crate::seams::seam("KAGENT_FAKE_SPEECH_HOST") {
            catalog = catalog.on_host(&host);
        }
        let mut me = Self::build(catalog, data_dir.join("speech"), settings, ModelsLink::default());
        me.own_dirs = vec![config_dir, data_dir];
        me.store.sweep_runs();
        Arc::new(me)
    }

    /// Tests: a models folder `models-folder` beside the records' folder `root`.
    #[cfg(test)]
    pub fn with(catalog: Catalog, root: PathBuf, settings: Arc<RwLock<Settings>>) -> Arc<Self> {
        let link = ModelsLink::at(&root.with_file_name("models-folder"));
        Arc::new(Self::build(catalog, root, settings, link))
    }

    fn build(catalog: Catalog, root: PathBuf, settings: Arc<RwLock<Settings>>, link: ModelsLink) -> Self {
        let own_dirs = vec![root.clone()];
        Self { catalog, store: Store::new(root, link.clone()), link, settings, lm: std::sync::OnceLock::new(), sandbox: Arc::new(kagent_core::sandbox::Cached::new()), own_dirs, removed: Default::default() }
    }

    /// The folders a program's folder may never be, hold or lie in: the sandbox's deny list and KAgent's own folders.
    pub fn forbidden(&self) -> kagent_core::sandbox::grants::Forbidden {
        kagent_core::sandbox::grants::Forbidden::of_this_user(&self.own_dirs)
    }

    /// The models folder, asked of the one guard before a model file is found, handed to a program or written; why not when it is not
    /// ready (nothing is loaded then).
    pub fn models_root(&self) -> Result<ModelsRoot, String> {
        self.link.models_root()
    }

    fn engine(&self, id: &str) -> Option<&Engine> {
        self.catalog.engine(id)
    }

    /// The program path set for an engine.
    pub fn program_setting(&self, engine: &str) -> String {
        let v = self.settings.read().unwrap().voice_config();
        if engine == "whisper" { v.whisper_program } else { v.piper_program }
    }

    /// A plain file at the catalog path of `name` that `installed.json` does not list: with nothing pinned or recorded, Install downloads
    /// over it, and the card says so (local-speech.md section 5, review 2 N9).
    fn unrecorded_file(&self, engine: &str, choice: &str, name: &str) -> bool {
        let Ok(dest) = self.store.dest(engine, choice, name) else { return false };
        let recorded = self.store.installed().unwrap_or_default().iter().any(|c| c.engine == engine && c.choice == choice && c.files.iter().any(|f| f.name == name));
        !recorded && std::fs::symlink_metadata(dest).is_ok_and(|m| m.is_file())
    }

    /// Whether a choice is installed (its record is complete and its files are there with their sizes).
    pub fn installed(&self, engine: &str, choice: &str) -> bool {
        let Some(c) = self.engine(engine).and_then(|e| e.choice(choice)) else { return false };
        let names: Vec<&str> = c.files.iter().map(|f| f.name.as_str()).collect();
        self.store.complete(engine, choice, &names).is_some()
    }

    /// The engine of `provider` with the model or voice `choice`, ready to run, or the sentence that says what is missing.
    pub fn ready(&self, provider: &str, choice: &str) -> Result<Ready, String> {
        let e = self.catalog.of_provider(provider).ok_or_else(|| format!("{provider} is not a local engine"))?;
        let name = kagent_providers::voice::catalog::find(provider).map(|p| p.name).unwrap_or_else(|| e.name.clone());
        let c = e.choice(choice).ok_or_else(|| format!("{choice} is not one of the choices of {name}"))?;
        if !self.installed(&e.id, choice) {
            return Err(not_installed(&format!("{name} ({choice})")));
        }
        let program = self.program_setting(&e.id);
        if program.is_empty() {
            return Err(format!("{name} needs its program: install {} and type its path in Settings -> Voice -> Speech.", e.program));
        }
        // The files the program reads: asked of the models folder's guard, by their real paths (a link out of the folder is refused).
        let root = self.models_root()?;
        let dir = root.admit(&self.store.choice_dir(&e.id, choice)?, Want::Folder).map_err(|r| r.to_string())?.real;
        let main = c.files.iter().find(|f| f.name.ends_with(".bin") || f.name.ends_with(".onnx")).unwrap_or(&c.files[0]);
        let model = root.admit(&dir.join(&main.name), Want::File).map_err(|r| r.to_string())?.real;
        // Piper reads the voice's `.onnx.json` beside it by name: every file of the choice is admitted (fix round S4).
        for f in &c.files {
            root.admit(&dir.join(&f.name), Want::File).map_err(|r| r.to_string())?;
        }
        Ok(Ready { engine: e.id.clone(), choice: choice.into(), program: PathBuf::from(program), model, dir })
    }

    /// `GET /api/voice/local` (local-speech.md section 8): per engine the program, the licence, and per choice its licence, files and state.
    pub fn view(&self) -> Value {
        // What the Move would bring from the old folder is not offered as Install (models-folder.md section 13).
        let waiting = self.lm.get().map(|lm| lm.waiting_for_move()).unwrap_or_default();
        let engines: Vec<Value> = self
            .catalog
            .engines
            .iter()
            .map(|e| {
                let choices: Vec<Value> = e
                    .choices
                    .iter()
                    .map(|c| {
                        let files: Vec<Value> = c
                            .files
                            .iter()
                            .map(|f| {
                                let url = e.url(c, f);
                                let host = reqwest::Url::parse(&url).ok().and_then(|u| u.host_str().map(String::from)).unwrap_or_default();
                                                let known = self.store.known(&url).ok().flatten().map(|k| k.sha256);
                                json!({"name": f.name, "url": url, "host": host, "documented": f.documented, "maxBytes": f.max_bytes, "sha256": f.sha256, "replaces": f.sha256.is_none() && known.is_none() && self.unrecorded_file(&e.id, &c.id, &f.name), "known": known})
                            })
                            .collect();
                        let mut v = self.choice_state(&e.id, &c.id);
                        v["installed"] = json!(v["state"] == "installed");
                        v["inOldFolder"] = json!((v["state"] != "installed").then(|| c.files.iter().find_map(|f| self.store.dest(&e.id, &c.id, &f.name).ok().and_then(|d| waiting.at(&d).map(PathBuf::from)))).flatten());
                        // Whether a fingerprint is recorded for a file of the choice: the card then offers to forget it, also when
                        // nothing is installed (security review 2, S2).
                        v["fingerprint"] = json!(c.files.iter().any(|f| self.store.known(&e.url(c, f)).ok().flatten().is_some()));
                        v["id"] = json!(c.id);
                        v["licence"] = json!(c.licence);
                        v["files"] = json!(files);
                        v
                    })
                    .collect();
                let path = self.program_setting(&e.id);
                let checked = if path.is_empty() { Err(String::new()) } else { program::check(&path, &e.program, &self.forbidden(), e.id == "piper").map(|_| ()) };
                json!({"id": e.id, "provider": e.provider, "name": e.name, "program": {"what": e.program, "path": path, "install": e.install, "ok": checked.is_ok(), "why": checked.err().unwrap_or_default()}, "projectUrl": e.project_url, "licence": e.licence, "choices": choices, "downloadsProgram": false})
            })
            .collect();
        json!({"engines": engines, "checksumNote": CHECKSUM_NOTE})
    }

    /// The view with the sandbox's state (proven by the probe, at most once a minute).
    pub async fn view_now(&self) -> Value {
        let mut v = self.view();
        let probe = self.sandbox.get().await;
        use kagent_core::sandbox::speech::{prlimit, NO_BWRAP, NO_PRLIMIT};
        let why = if probe.mechanism != Some(kagent_core::sandbox::Mechanism::Bwrap) {
            NO_BWRAP
        } else if prlimit().is_none() {
            NO_PRLIMIT
        } else {
            ""
        };
        v["sandbox"] = json!({"ok": why.is_empty(), "why": why});
        v
    }
}

/// Said on the card for a file with no published checksum.
pub const CHECKSUM_NOTE: &str = "No published checksum: KAgent records the SHA-256 of what it downloads and refuses a different file later.";

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn local(dir: &std::path::Path) -> Arc<LocalSpeech> {
        LocalSpeech::with(Catalog::shipped(), dir.join("speech"), Arc::new(RwLock::new(Settings::defaults())))
    }

    #[test]
    fn nothing_is_installed_by_default_and_the_engines_say_where_to_install() {
        let dir = tempfile::tempdir().unwrap();
        let l = local(dir.path());
        for (p, c) in [("local-whisper", "base"), ("local-piper", "sl_SI-artur-medium")] {
            let why = l.ready(p, c).unwrap_err();
            assert!(why.contains("is not installed") && why.contains("Settings -> Voice -> Speech"), "{why}");
        }
        assert!(l.ready("local-whisper", "large-v3").unwrap_err().contains("not one of the choices"));
        let v = l.view();
        assert!(v["engines"].as_array().unwrap().iter().all(|e| e["choices"].as_array().unwrap().iter().all(|c| c["installed"] == false)));
        assert_eq!(v["engines"][1]["licence"]["name"], "GPL-3.0");
        assert_eq!(v["engines"][0]["choices"][0]["files"][0]["host"], "huggingface.co");
        assert!(!l.store.root.exists(), "looking creates nothing");
        assert!(v["engines"][0]["choices"].as_array().unwrap().iter().all(|c| c["fingerprint"] == false));
        // A recorded fingerprint is reported (as a yes, for the card's forget offer) also when nothing is installed (review 2, S2).
        let url = l.catalog.engines[0].url(l.catalog.engines[0].choice("tiny").unwrap(), &l.catalog.engines[0].choice("tiny").unwrap().files[0]);
        l.store.remember(&url, store::Known { sha256: "aa".into(), size: 1 }).unwrap();
        let tiny = l.view()["engines"][0]["choices"].as_array().unwrap().iter().find(|c| c["id"] == "tiny").cloned().unwrap();
        assert_eq!((tiny["fingerprint"].clone(), tiny["state"].clone()), (json!(true), json!("notInstalled")));
        // N9: a plain file at a catalog path, not recorded, with no fingerprint: the card says Install replaces it.
        let base_of = |v: &Value| v["engines"][0]["choices"].as_array().unwrap().iter().find(|c| c["id"] == "base").cloned().unwrap();
        assert_eq!(base_of(&l.view())["files"][0]["replaces"], false);
        let d = l.store.make_choice_dir("whisper", "base").unwrap();
        std::fs::write(d.join("ggml-base.bin"), b"the owner's own copy").unwrap();
        assert_eq!(base_of(&l.view())["files"][0]["replaces"], true);
        let dt = l.store.make_choice_dir("whisper", "tiny").unwrap();
        std::fs::write(dt.join("ggml-tiny.bin"), b"a copy").unwrap();
        let tiny = l.view()["engines"][0]["choices"].as_array().unwrap().iter().find(|c| c["id"] == "tiny").cloned().unwrap();
        assert_eq!(tiny["files"][0]["replaces"], false, "a recorded fingerprint decides instead (taken or refused, never replaced)");
    }

    #[test]
    fn an_installed_choice_still_needs_its_program() {
        let dir = tempfile::tempdir().unwrap();
        let l = local(dir.path());
        let d = l.store.make_choice_dir("whisper", "tiny").unwrap();
        std::fs::write(d.join("ggml-tiny.bin"), b"model").unwrap();
        l.store.add_file("whisper", "tiny", store::InstalledFile { name: "ggml-tiny.bin".into(), size: 5, sha256: "x".into() }).unwrap();
        assert!(l.ready("local-whisper", "tiny").unwrap_err().contains("needs its program"));
        l.settings.write().unwrap().patch(json!({"voice": {"whisperProgram": "/usr/bin/whisper-cli"}})).unwrap();
        let r = l.ready("local-whisper", "tiny").unwrap();
        assert_eq!((r.program.to_str().unwrap(), r.model.file_name().unwrap().to_str().unwrap()), ("/usr/bin/whisper-cli", "ggml-tiny.bin"));
    }
}
