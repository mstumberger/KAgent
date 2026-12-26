//! Install and Remove of a whisper model or a Piper voice (local-speech.md section 5): the owner's click on the Speech card only, the
//! licence tick checked here, every file through the downloads of the Local models page as a capped row (group `speech`), its hash
//! pinned, recorded on first use, or compared with the first; Remove deletes exactly what Install put there.

use std::path::PathBuf;
use std::sync::{Arc, Weak};

use serde_json::{json, Value};

use super::store::{InstalledFile, Known};
use super::LocalSpeech;
use crate::local_models::download::{DlState, DownloadRow};
use crate::local_models::pull::{Outcome, Refusal};
use crate::local_models::LocalModels;

/// The group the rows are listed under.
pub const GROUP: &str = "speech";

/// The key of a row: `<engine>/<choice>/<file>`.
fn key(engine: &str, choice: &str, file: &str) -> String {
    format!("{engine}/{choice}/{file}")
}

impl LocalSpeech {
    /// Join the downloads: a finished speech row is recorded here.
    pub fn connect(self: &Arc<Self>, lm: Arc<LocalModels>) {
        let me: Weak<LocalSpeech> = Arc::downgrade(self);
        lm.set_done_hook(Arc::new(move |row| {
            if let (Some(local), true) = (me.upgrade(), row.repo == GROUP) {
                local.finished(&row);
            }
        }));
        self.link.attach(lm.clone());
        let _ = self.lm.set(lm);
    }

    fn lm(&self) -> Outcome<&Arc<LocalModels>> {
        self.lm.get().ok_or_else(|| Refusal::Conflict("downloads are not ready yet".into()))
    }

    fn rows_of(&self, engine: &str, choice: &str) -> Vec<DownloadRow> {
        let prefix = key(engine, choice, "");
        self.lm.get().map(|lm| lm.download_rows().into_iter().filter(|r| r.repo == GROUP && r.file.starts_with(&prefix)).collect()).unwrap_or_default()
    }

    /// `POST /api/voice/local/{engine}/install {choice, licenceAccepted}`: the owner's click. Every check passes before anything is
    /// fetched or written.
    pub async fn install(&self, engine: &str, choice: &str, licence_accepted: bool) -> Outcome<()> {
        let e = self.catalog.engine(engine).ok_or_else(|| Refusal::Missing(format!("no local engine '{engine}': whisper or piper")))?.clone();
        let c = e.choice(choice).ok_or_else(|| Refusal::Missing(format!("{choice} is not one of the choices of {}", e.name)))?.clone();
        if !licence_accepted {
            return Err(Refusal::Invalid(format!("read the licences of {} and {choice} first and tick \"I have read the licences\" (licenceAccepted: true)", e.name)));
        }
        let lm = self.lm()?.clone();
        if let Some(why) = lm.models_busy() {
            return Err(Refusal::Conflict(why));
        }
        if self.installed(engine, choice) {
            return Err(Refusal::Conflict(format!("{choice} is already installed")));
        }
        if self.rows_of(engine, choice).iter().any(|r| !matches!(r.state, DlState::Failed | DlState::Paused)) {
            return Err(Refusal::Conflict(format!("{choice} is being downloaded")));
        }
        // A file of it in the old folder: the Move brings it, a download would be a second copy (models-folder.md section 13).
        let waiting = lm.waiting_now(true).await;
        if let Some(from) = c.files.iter().find_map(|f| self.store.dest(engine, choice, &f.name).ok().and_then(|d| waiting.at(&d).map(PathBuf::from))) {
            return Err(Refusal::Conflict(crate::local_models::move_root::waiting::Waiting::refusal(choice, &from)));
        }
        self.store.make_choice_dir(engine, choice).map_err(Refusal::Conflict)?;
        let recorded = self.store.installed().map_err(Refusal::Conflict)?.into_iter().find(|x| x.engine == engine && x.choice == choice).map(|x| x.files).unwrap_or_default();
        // First every check, then the downloads: (file, its address, its pin) of what must come down.
        let mut plan = Vec::new();
        for f in &c.files {
            let dest = self.store.dest(engine, choice, &f.name).map_err(Refusal::Invalid)?;
            let url = e.url(&c, f);
            // The published hash, else the one of the first download of this address, else none: what comes is recorded. A known.json
            // that cannot be read stops the install (it is never taken as empty).
            let known = self.store.known(&url).map_err(Refusal::Conflict)?.map(|k| k.sha256);
            let pin = f.sha256.clone().or(known);
            let have = recorded.iter().find(|r| r.name == f.name);
            if have.is_some_and(|r| std::fs::metadata(&dest).is_ok_and(|m| m.is_file() && m.len() == r.size)) {
                continue;
            }
            match std::fs::symlink_metadata(&dest) {
                Err(_) => plan.push((f.clone(), dest, url, pin, false)),
                Ok(m) if !m.file_type().is_file() => return Err(Refusal::Conflict(format!("{} is there and is not a plain file: move it away first", dest.display()))),
                // A file at the catalog's own path that installed.json does not list (the daemon stopped between the rename and the
                // record): taken as installed when its hash is the pinned one, downloaded again over it when nothing is pinned, and
                // refused when it differs from the pin (local-speech.md section 5).
                Ok(_) => {
                    let p = dest.clone();
                    let hash = tokio::task::spawn_blocking(move || crate::local_models::download_run::sha256_file(&p)).await.ok().and_then(Result::ok).ok_or_else(|| Refusal::Conflict(format!("{} cannot be read", dest.display())))?;
                    match &pin {
                        Some(p) if *p == hash => {
                            let size = std::fs::metadata(&dest).map(|m| m.len()).unwrap_or(0);
                            self.store.add_file(engine, choice, InstalledFile { name: f.name.clone(), size, sha256: hash }).map_err(Refusal::Conflict)?;
                        }
                        Some(_) => return Err(Refusal::Conflict(format!("{} is already there and differs from the file KAgent downloaded before: move it away first", dest.display()))),
                        None => plan.push((f.clone(), dest, url, pin, true)),
                    }
                }
            }
        }
        let keys: Vec<String> = c.files.iter().map(|f| key(engine, choice, &f.name)).collect();
        self.removed.lock().unwrap().retain(|k| !keys.contains(k));
        for (f, dest, url, pin, over) in plan {
            let k = key(engine, choice, &f.name);
            if let Some(old) = lm.url_row(GROUP, &k) {
                let _ = lm.cancel_download(&old.id);
            }
            let file = crate::local_models::download_url::CappedFile { url: &url, dest, cap: f.max_bytes, sha256: pin.as_deref(), over };
            lm.start_capped_download(GROUP, &k, file).await?;
        }
        Ok(())
    }

    /// Delete a downloaded file that must not stay: only a plain file inside the models folder, by its real path.
    fn discard(&self, dest: &str) {
        if let Ok(a) = self.models_root().map_err(|e| e.to_string()).and_then(|r| r.admit(std::path::Path::new(dest), kagent_core::models_folder::Want::File).map_err(|e| e.to_string())) {
            let _ = std::fs::remove_file(a.real);
        }
    }

    /// A speech row finished: its bytes passed the size rules and the pinned hash, if there was one. Record the hash on first use, and
    /// the file as installed; a hash that differs from the one recorded first deletes the file.
    pub(super) fn finished(&self, row: &DownloadRow) {
        let mut parts = row.file.splitn(3, '/');
        let (Some(engine), Some(choice), Some(name)) = (parts.next(), parts.next(), parts.next()) else { return };
        // Removed while it was still coming down, or a row without a hash (it can only be a transfer that did not finish as its row):
        // the file goes and nothing is recorded. The mark is held while the file is recorded, so a Remove cannot fall in between.
        let mut removed = self.removed.lock().unwrap();
        if removed.remove(&row.file) || row.sha256.is_empty() {
            self.discard(&row.dest);
            return;
        }
        let Some(url) = row.url.clone() else { return };
        let size = std::fs::metadata(&row.dest).map(|m| m.len()).unwrap_or(0);
        if let Err(why) = self.store.remember(&url, Known { sha256: row.sha256.clone(), size }) {
            tracing::warn!("local speech: {name}: {why}");
            self.discard(&row.dest);
            return;
        }
        if let Err(why) = self.store.add_file(engine, choice, InstalledFile { name: name.into(), size, sha256: row.sha256.clone() }) {
            tracing::warn!("local speech: {name} could not be recorded: {why}");
        }
    }

    /// `DELETE /api/voice/local/{engine}/{choice}[?forgetFingerprint=true]`: stop its downloads (a row that still finishes deletes its
    /// file and records nothing), delete exactly the files Install put there, and the folder if it is then empty. The recorded
    /// fingerprints stay unless the owner ticked "also forget the recorded fingerprint". Answers the bytes freed.
    pub fn remove(&self, engine: &str, choice: &str, forget: bool) -> Outcome<u64> {
        let e = self.catalog.engine(engine).ok_or_else(|| Refusal::Missing(format!("no local engine '{engine}'")))?;
        let c = e.choice(choice).ok_or_else(|| Refusal::Missing(format!("{choice} is not one of the choices of {}", e.name)))?;
        // Every file of the choice is marked (not only the rows in the list: a transfer may be between its row and its hook); the next
        // Install clears the marks. Held until the files are deleted, so a finishing row records either before or not at all.
        let mut removed = self.removed.lock().unwrap();
        removed.extend(c.files.iter().map(|f| key(engine, choice, &f.name)));
        if let Some(lm) = self.lm.get() {
            for r in self.rows_of(engine, choice) {
                let _ = lm.cancel_download(&r.id);
            }
        }
        if forget {
            for f in &c.files {
                self.store.forget(&e.url(c, f)).map_err(Refusal::Conflict)?;
            }
        }
        let names: Vec<&str> = c.files.iter().map(|f| f.name.as_str()).collect();
        let freed = self.store.remove_choice(engine, choice, &names).map_err(Refusal::Conflict);
        drop(removed);
        freed
    }

    /// The state of a choice for the card: `installed`, `downloading` (with the progress), `failed` (with the sentence), `notInstalled`.
    pub(super) fn choice_state(&self, engine: &str, choice: &str) -> Value {
        if self.installed(engine, choice) {
            return json!({"state": "installed", "progress": null, "error": null});
        }
        let rows = self.rows_of(engine, choice);
        if rows.is_empty() {
            return json!({"state": "notInstalled", "progress": null, "error": null});
        }
        let failed = rows.iter().find(|r| r.state == DlState::Failed);
        let (done, total) = (rows.iter().map(|r| r.done_bytes).sum::<u64>(), rows.iter().map(|r| r.size_bytes).sum::<u64>().max(1));
        let state = if failed.is_some() { "failed" } else { "downloading" };
        json!({"state": state, "progress": (done as f64 / total as f64).min(1.0), "error": failed.and_then(|r| r.error.clone())})
    }
}
