//! Getting the OCR engines (ocr.md sections 10.3 and 10.4): the owner's click starts the download of the `lit` tarball through
//! the machinery of the Local models page, then the daemon unpacks it, runs `lit models pull` and checks every file against the pins.
//! Nothing here runs by itself.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Weak};
use std::time::Duration;

use kagent_core::protocol::AgentEvent;
use serde_json::{json, Value};
use tokio::sync::broadcast;

use super::locations::Dir;
use super::pins::{MODEL_NAME, MODEL_PAGE, MODEL_SPEC};
use kagent_core::models_folder::Want;
use super::run::Program;
use super::{unpack, Ocr};
use crate::local_models::download::{DlState, DownloadRow};
use crate::local_models::download_run::sha256_file;
use crate::local_models::pull::{Outcome, Refusal};
use crate::local_models::LocalModels;

/// The group the downloads are listed under on the Local models page.
pub const GROUP: &str = "ocr";
/// The model package's own licence, in one sentence of ours (the text is the file `LICENSE` of the package).
pub const LICENCE_SUMMARY: &str = "OCRia-nano-1 is not open source: it is free for personal use and research, and for commercial use only under 2 million USD of revenue and funding; anything that competes with LlamaParse is excluded; its output may not train another model; the publisher may restrict it later. KAgent downloads it from the publisher when you click, and never bundles it.";
/// The licence text is cut here (bytes).
pub const LICENCE_CAP: usize = 200 * 1024;
const PULL_TIMEOUT: Duration = Duration::from_secs(30 * 60);
const TOP: &str = "lit-linux-x64";

/// What the daemon is doing between the download and a working install.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Phase {
    Idle,
    Unpacking,
    Pulling,
    Verifying,
    Failed(String),
}

pub struct Link {
    lm: Arc<LocalModels>,
    events: broadcast::Sender<AgentEvent>,
}

fn rows(lm: &LocalModels, names: &[&str]) -> Vec<DownloadRow> {
    lm.download_rows().into_iter().filter(|r| r.repo == GROUP && names.contains(&r.file.as_str())).collect()
}

/// `{state, progress, error}` of the rows of one group of downloads.
fn download_view(rows: &[DownloadRow]) -> Value {
    if rows.is_empty() {
        return json!({"state": "notInstalled", "progress": null, "error": null});
    }
    let (done, total) = (rows.iter().map(|r| r.done_bytes).sum::<u64>(), rows.iter().map(|r| r.size_bytes).sum::<u64>().max(1));
    let failed = rows.iter().find(|r| r.state == DlState::Failed);
    let state = if failed.is_some() { "failed" } else if rows.iter().any(|r| r.state == DlState::Paused) { "paused" } else { "downloading" };
    json!({"state": state, "progress": done as f64 / total as f64, "error": failed.and_then(|r| r.error.clone())})
}

impl Ocr {
    /// Join the downloads and the events of the daemon: the owner's clicks need them.
    pub fn connect(self: &Arc<Self>, lm: Arc<LocalModels>, events: broadcast::Sender<AgentEvent>) {
        let me: Weak<Ocr> = Arc::downgrade(self);
        lm.set_done_hook(Arc::new(move |row| {
            if let (Some(ocr), true) = (me.upgrade(), row.repo == GROUP) {
                tokio::spawn(async move { ocr.after_download(row).await });
            }
        }));
        self.loc.folder.attach(lm.clone());
        let _ = self.link.set(Link { lm, events });
    }

    pub(crate) fn changed(&self) {
        if let Some(link) = self.link.get() {
            let _ = link.events.send(AgentEvent::OcrChanged {});
        }
    }

    fn lm(&self) -> Outcome<&Arc<LocalModels>> {
        self.link.get().map(|l| &l.lm).ok_or_else(|| Refusal::Conflict("downloads are not ready yet".into()))
    }

    fn lit_dir(&self) -> PathBuf {
        self.loc.lit.parent().map(Path::to_path_buf).unwrap_or_default()
    }

    /// The models folder, asked of the guard before the model package or the language data is written, read or removed (the default
    /// `~/models` is made when it is missing; a folder that is not ready makes every install, and every read, say why).
    fn models_root(&self) -> Result<kagent_core::models_folder::ModelsRoot, String> {
        self.loc.folder.models_root_to_write()
    }

    fn set_phase(&self, p: Phase) {
        *self.phase.lock().unwrap() = p;
        self.changed();
    }

    /// `POST /api/ocr/install`: the owner's click.
    pub async fn install(self: &Arc<Self>, what: &str, licence_accepted: bool) -> Outcome<()> {
        if what == "ocria" && !licence_accepted {
            return Err(Refusal::Invalid("OCRia-nano-1 has its own licence: read it and tick \"I have read the licence\" first (licenceAccepted: true)".into()));
        }
        if self.loc.fake {
            return Err(Refusal::Conflict("this daemon runs on the test seam KAGENT_FAKE_OCR: nothing is installed".into()));
        }
        if let Some(why) = self.lm()?.models_busy() {
            return Err(Refusal::Conflict(why));
        }
        match what {
            "ocria" => self.install_ocria().await,
            "tessdata" => self.install_tessdata().await,
            other => Err(Refusal::Invalid(format!("\"{other}\" is not something to install: ocria or tessdata"))),
        }
    }

    async fn install_ocria(self: &Arc<Self>) -> Outcome<()> {
        let lm = self.lm()?.clone();
        if self.ocria_installed() {
            return Err(Refusal::Conflict("OCRia-nano-1 is already installed".into()));
        }
        // The model package goes into the models folder: nothing is downloaded when there is no place for it.
        self.models_root().map_err(Refusal::Conflict)?;
        self.not_in_old_folder(&lm, Dir::Models, MODEL_NAME).await?;
        if matches!(*self.phase.lock().unwrap(), Phase::Unpacking | Phase::Pulling | Phase::Verifying) {
            return Err(Refusal::Conflict("OCRia-nano-1 is being installed".into()));
        }
        *self.phase.lock().unwrap() = Phase::Idle;
        let dir = self.lit_dir();
        std::fs::create_dir_all(&dir).map_err(|e| Refusal::Conflict(format!("{} could not be made ({e})", dir.display())))?;
        let tarball = dir.join(&self.loc.pins.tarball.name);
        // A tarball an earlier run left (the daemon ended between the download and the unpacking): go on from it.
        if tarball.is_file() {
            let me = self.clone();
            tokio::spawn(async move { me.finish_ocria().await });
            self.changed();
            return Ok(());
        }
        let pin = &self.loc.pins.tarball;
        lm.start_url_download(GROUP, &pin.name, &self.loc.pins.lit_url, tarball, pin.size, &pin.sha256).await?;
        self.changed();
        Ok(())
    }

    async fn install_tessdata(self: &Arc<Self>) -> Outcome<()> {
        let lm = self.lm()?.clone();
        if self.loc.own_tessdata() {
            return Err(Refusal::Conflict("the language data is already downloaded".into()));
        }
        let root = self.models_root().map_err(Refusal::Conflict)?;
        self.not_in_old_folder(&lm, Dir::Tessdata, "the language data").await?;
        let tessdata = root.own(Path::new(Dir::Tessdata.rel())).map_err(|r| Refusal::Conflict(r.to_string()))?;
        for pin in &self.loc.pins.tessdata {
            let dest = tessdata.join(&pin.name);
            if std::fs::metadata(&dest).is_ok_and(|m| m.len() == pin.size) {
                continue;
            }
            match lm.start_url_download(GROUP, &pin.name, &format!("{}{}", self.loc.pins.tessdata_url, pin.name), dest, pin.size, &pin.sha256).await {
                Ok(_) | Err(Refusal::Conflict(_)) => {}
                Err(e) => return Err(e),
            }
        }
        self.changed();
        Ok(())
    }

    /// A download of the group finished and its checksum matched (the hook of the downloads).
    async fn after_download(self: Arc<Self>, row: DownloadRow) {
        if row.file == self.loc.pins.tarball.name {
            self.finish_ocria().await;
        } else {
            self.changed();
        }
    }

    /// The tarball is here and checked by the download: unpack, pull the model, check the files.
    pub(crate) async fn finish_ocria(self: &Arc<Self>) {
        match self.unpack_and_pull().await {
            Ok(()) => self.set_phase(Phase::Idle),
            Err(why) => {
                tracing::warn!("OCRia install failed: {why}");
                self.remove_model_dir();
                let _ = std::fs::remove_file(self.lit_dir().join(&self.loc.pins.tarball.name));
                self.set_phase(Phase::Failed(why));
            }
        }
    }

    async fn unpack_and_pull(&self) -> Result<(), String> {
        let (dir, pins) = (self.lit_dir(), self.loc.pins.clone());
        let tarball = dir.join(&pins.tarball.name);
        self.set_phase(Phase::Unpacking);
        // The download checked the sum; it is checked again right before the file is opened.
        let t = tarball.clone();
        let sum = tokio::task::spawn_blocking(move || sha256_file(&t)).await.map_err(|e| e.to_string())?.map_err(|e| format!("the downloaded file could not be read ({e})"))?;
        if sum != pins.tarball.sha256 {
            let _ = std::fs::remove_file(&tarball);
            return Err("the downloaded helper did not match its checksum and was deleted: press Install to download it again".into());
        }
        unpack::extract(&tarball, &dir, TOP).await?;
        let _ = std::fs::remove_file(&tarball);
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&self.loc.lit, std::fs::Permissions::from_mode(0o755)).map_err(|e| format!("the helper is not where it should be ({e})"))?;
        }
        let said = Program::new(&self.loc.lit).arg("--version").run_with(Duration::from_secs(10), 64 * 1024).await.map_err(|e| format!("the helper does not run: {e}"))?;
        if !String::from_utf8_lossy(&said).contains(&format!("lit {}", pins.lit_version)) {
            return Err(format!("the helper is not the version that was checked (expected lit {})", pins.lit_version));
        }
        self.set_phase(Phase::Pulling);
        let root = self.models_root()?;
        let models = root.own(Path::new(Dir::Models.rel())).map_err(|r| r.to_string())?;
        let mut pull = Program::new(&self.loc.lit).args(["models", "pull", MODEL_SPEC, "-q"]).env("LITEPARSE_MODEL_DIR", &models);
        // Where the certificates are, when the owner's system says so: nothing else of the environment goes.
        for var in ["SSL_CERT_FILE", "SSL_CERT_DIR"] {
            if let Some(v) = std::env::var_os(var) {
                pull = pull.env(var, v);
            }
        }
        pull.run_with(PULL_TIMEOUT, 1024 * 1024).await.map_err(|e| format!("the model could not be downloaded: {e}"))?;
        self.set_phase(Phase::Verifying);
        self.verify_model().await
    }

    /// Every pinned file of the package is there with its size and its SHA-256.
    async fn verify_model(&self) -> Result<(), String> {
        let (dir, pins) = (self.loc.model_dir()?, self.loc.pins.model_files.clone());
        tokio::task::spawn_blocking(move || {
            for pin in &pins {
                let path = dir.join(&pin.name);
                let meta = std::fs::metadata(&path).map_err(|_| format!("{} is missing from the model package", pin.name))?;
                if meta.len() != pin.size || sha256_file(&path).map_err(|e| e.to_string())? != pin.sha256 {
                    return Err(format!("{} did not match its checksum: the model package was removed", pin.name));
                }
            }
            Ok(())
        })
        .await
        .map_err(|e| e.to_string())?
    }

    /// `DELETE /api/ocr/{what}`.
    pub async fn remove(&self, what: &str) -> Outcome<()> {
        if self.loc.fake {
            return Err(Refusal::Conflict("this daemon runs on the test seam KAGENT_FAKE_OCR: nothing is installed".into()));
        }
        let lm = self.lm()?.clone();
        let names: Vec<String> = match what {
            "ocria" => vec![self.loc.pins.tarball.name.clone()],
            "tessdata" => self.loc.pins.tessdata.iter().map(|p| p.name.clone()).collect(),
            other => return Err(Refusal::Invalid(format!("\"{other}\" is not something to remove: ocria or tessdata"))),
        };
        for row in rows(&lm, &names.iter().map(String::as_str).collect::<Vec<_>>()) {
            let _ = lm.cancel_download(&row.id);
        }
        // The folders of model files are asked of the guard: when the models folder is not ready nothing is deleted, and it says why.
        self.loc.folder.models_root().map_err(Refusal::Conflict)?;
        let gone = match what {
            "ocria" => (!self.lit_dir().exists() || std::fs::remove_dir_all(self.lit_dir()).is_ok()) && self.remove_folder(Dir::Models),
            _ => self.remove_folder(Dir::Tessdata),
        };
        if !gone {
            return Err(Refusal::Conflict("the files could not be deleted: check the folder's rights".into()));
        }
        if what == "ocria" {
            *self.phase.lock().unwrap() = Phase::Idle;
        }
        self.changed();
        Ok(())
    }

    /// Delete the model package's folder: only the folder of KAgent's own, inside the models folder, by its real path.
    fn remove_model_dir(&self) {
        let Ok(dir) = self.loc.model_dir() else { return };
        if let Some(real) = self.models_root().ok().and_then(|root| root.admit(&dir, Want::Folder).ok()).map(|a| a.real) {
            let _ = std::fs::remove_dir_all(real);
        }
    }

    /// Delete `which` (KAgent's own folder in the models folder, the whole of it). Nothing there is nothing to do; a folder that is not
    /// ready, or is not what it was, is not deleted and says so (false).
    fn remove_folder(&self, which: Dir) -> bool {
        let Ok(dir) = self.loc.path_of(which) else { return false };
        if std::fs::symlink_metadata(&dir).is_err() {
            return true;
        }
        match self.models_root().ok().and_then(|root| root.admit(&dir, Want::Folder).ok()) {
            Some(a) => std::fs::remove_dir_all(a.real).is_ok(),
            None => false,
        }
    }

    /// The text of the model's `LICENSE` once it is on disk.
    fn licence_text(&self) -> Option<String> {
        let file = self.loc.model_dir().ok()?.join("LICENSE");
        let file = self.loc.folder.models_root().ok()?.admit(&file, Want::File).ok()?.real;
        let text = std::fs::read_to_string(file).ok()?;
        Some(text.chars().take(100_000).collect())
    }

    /// `GET /api/ocr/licence` (ocr.md section 11.5): the licence in full, as plain text. The file of the package when it is on disk; else the
    /// publisher's file, fetched through the restricted client, only because the owner clicked. At most 200 KB.
    pub async fn licence(&self) -> Result<(String, &'static str), super::OcrError> {
        use super::OcrError::Failed;
        if let Some(text) = self.licence_text() {
            return Ok((cut_licence(text), "installed"));
        }
        let lm = self.lm().map_err(|_| Failed("downloads are not ready yet".into()))?;
        match lm.external.get_text_at(&self.loc.pins.licence_url, LICENCE_CAP).await {
            Ok(Some((text, cut))) => Ok((if cut { format!("{text}\n[the licence is longer: the rest is on the model page]") } else { text }, "huggingface")),
            Ok(None) => Err(Failed("the publisher's page has no licence file at the expected address: read it on the model page".into())),
            Err(e) => Err(Failed(format!("the licence could not be fetched ({e}): read it on the model page"))),
        }
    }

    /// Refused while the Move would bring a file of `which` from the old folder (models-folder.md section 13).
    async fn not_in_old_folder(&self, lm: &Arc<LocalModels>, which: Dir, what: &str) -> Outcome<()> {
        match lm.waiting_now(true).await.under(Path::new(which.rel())) {
            Some(from) => Err(Refusal::Conflict(crate::local_models::move_root::waiting::Waiting::refusal(what, from))),
            None => Ok(()),
        }
    }

    /// `GET /api/ocr`.
    pub async fn view(&self) -> Value {
        let ocria_installed = self.ocria_installed();
        let phase = self.phase.lock().unwrap().clone();
        let rows_lit = self.link.get().map(|l| rows(&l.lm, &[self.loc.pins.tarball.name.as_str()])).unwrap_or_default();
        let mut ocria = download_view(&rows_lit);
        let (state, step) = match (&phase, ocria_installed) {
            (Phase::Unpacking, _) => ("installing", Some("Unpacking the helper")),
            (Phase::Pulling, _) => ("installing", Some("Downloading the model")),
            (Phase::Verifying, _) => ("installing", Some("Checking the files")),
            (Phase::Failed(why), false) => {
                ocria["error"] = json!(why);
                ("failed", None)
            }
            (_, true) => ("installed", None),
            _ => (ocria["state"].as_str().unwrap_or("notInstalled"), None),
        };
        let size_mb = ocria_installed.then(|| (self.loc.pins.model_files.iter().map(|p| p.size).sum::<u64>() + std::fs::metadata(&self.loc.lit).map(|m| m.len()).unwrap_or(0)).div_ceil(1024 * 1024));
        ocria["state"] = json!(state);
        ocria["step"] = json!(step);
        ocria["installed"] = json!(ocria_installed);
        ocria["sizeMb"] = json!(size_mb);
        ocria["licence"] = json!(self.licence_text());
        ocria["licenceSummary"] = json!(LICENCE_SUMMARY);
        ocria["licenceUrl"] = json!(MODEL_PAGE);
        ocria["name"] = json!(MODEL_NAME);
        let waiting = match self.link.get() {
            Some(l) => l.lm.waiting_now(false).await,
            None => Default::default(),
        };
        ocria["inOldFolder"] = json!((!ocria_installed).then(|| waiting.under(Path::new(Dir::Models.rel()))).flatten());

        let names: Vec<&str> = self.loc.pins.tessdata.iter().map(|p| p.name.as_str()).collect();
        let rows_data = self.link.get().map(|l| rows(&l.lm, &names)).unwrap_or_default();
        let mut tessdata = download_view(&rows_data);
        let own = self.loc.own_tessdata();
        if own {
            tessdata["state"] = json!("installed");
        }
        tessdata["installed"] = json!(own);
        tessdata["inOldFolder"] = json!((!own).then(|| waiting.under(Path::new(Dir::Tessdata.rel()))).flatten());
        tessdata["sizeMb"] = json!(self.loc.pins.tessdata.iter().map(|p| p.size).sum::<u64>().div_ceil(1024 * 1024));
        let system_slv = self.loc.tesseract.is_some() && self.system_langs().await.iter().any(|l| l == "slv");
        let images = self.settings.read().unwrap().extra.get("vision").and_then(|v| v.get("images")).and_then(Value::as_str).unwrap_or("picture").to_string();
        json!({
            "engine": self.engine_setting(),
            "images": images,
            "canRead": self.any_installed(),
            "ocria": ocria,
            "tesseract": {
                "installed": self.tesseract_present(),
                "version": self.tesseract_version().await,
                "slv": self.slv_available().await,
                "slvInSystem": system_slv,
                "tessdata": tessdata,
            },
        })
    }
}

/// At most `LICENCE_CAP` bytes, cut on a character.
fn cut_licence(text: String) -> String {
    if text.len() <= LICENCE_CAP {
        return text;
    }
    let mut end = LICENCE_CAP;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    text[..end].to_string()
}
