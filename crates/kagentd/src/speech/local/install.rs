//! Install and Remove of a whisper model or a Piper voice (local-speech.md section 5): the owner's click on the Speech card only, the
//! licence tick checked here, every file through the downloads of the Local models page as a capped row (group `speech`), its hash
//! pinned, recorded on first use, or compared with the first; Remove deletes exactly what Install put there.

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
        if self.installed(engine, choice) {
            return Err(Refusal::Conflict(format!("{choice} is already installed")));
        }
        if self.rows_of(engine, choice).iter().any(|r| !matches!(r.state, DlState::Failed | DlState::Paused)) {
            return Err(Refusal::Conflict(format!("{choice} is being downloaded")));
        }
        self.store.make_choice_dir(engine, choice).map_err(Refusal::Conflict)?;
        let recorded = self.store.installed().into_iter().find(|x| x.engine == engine && x.choice == choice).map(|x| x.files).unwrap_or_default();
        for f in &c.files {
            let dest = self.store.dest(engine, choice, &f.name).map_err(Refusal::Invalid)?;
            let have = recorded.iter().find(|r| r.name == f.name);
            if have.is_some_and(|r| std::fs::metadata(&dest).is_ok_and(|m| m.is_file() && m.len() == r.size)) {
                continue;
            }
            // A file of that name KAgent did not record is never overwritten.
            if std::fs::symlink_metadata(&dest).is_ok() {
                return Err(Refusal::Conflict(format!("{} is already there and KAgent did not download it: move it away first", dest.display())));
            }
        }
        for f in &c.files {
            let dest = self.store.dest(engine, choice, &f.name).map_err(Refusal::Invalid)?;
            if std::fs::symlink_metadata(&dest).is_ok() {
                continue;
            }
            let url = e.url(&c, f);
            // The published hash, else the one of the first download of this address, else none: what comes is recorded.
            let pin = f.sha256.clone().or_else(|| self.store.known(&url).map(|k| k.sha256));
            let k = key(engine, choice, &f.name);
            if let Some(old) = lm.url_row(GROUP, &k) {
                let _ = lm.cancel_download(&old.id);
            }
            lm.start_capped_download(GROUP, &k, &url, dest, f.max_bytes, pin.as_deref()).await?;
        }
        Ok(())
    }

    /// A speech row finished: its bytes passed the size rules and the pinned hash, if there was one. Record the hash on first use, and
    /// the file as installed; a hash that differs from the one recorded first deletes the file.
    fn finished(&self, row: &DownloadRow) {
        let mut parts = row.file.splitn(3, '/');
        let (Some(engine), Some(choice), Some(name)) = (parts.next(), parts.next(), parts.next()) else { return };
        let Some(url) = row.url.clone() else { return };
        let size = std::fs::metadata(&row.dest).map(|m| m.len()).unwrap_or(0);
        if let Err(why) = self.store.remember(&url, Known { sha256: row.sha256.clone(), size }) {
            tracing::warn!("local speech: {name}: {why}");
            let _ = std::fs::remove_file(&row.dest);
            return;
        }
        if let Err(why) = self.store.add_file(engine, choice, InstalledFile { name: name.into(), size, sha256: row.sha256.clone() }) {
            tracing::warn!("local speech: {name} could not be recorded: {why}");
        }
    }

    /// `DELETE /api/voice/local/{engine}/{choice}`: stop its downloads, delete exactly the files Install put there, and the folder if it
    /// is then empty. Answers the bytes freed.
    pub fn remove(&self, engine: &str, choice: &str) -> Outcome<u64> {
        let e = self.catalog.engine(engine).ok_or_else(|| Refusal::Missing(format!("no local engine '{engine}'")))?;
        let c = e.choice(choice).ok_or_else(|| Refusal::Missing(format!("{choice} is not one of the choices of {}", e.name)))?;
        if let Some(lm) = self.lm.get() {
            for r in self.rows_of(engine, choice) {
                let _ = lm.cancel_download(&r.id);
            }
        }
        let names: Vec<&str> = c.files.iter().map(|f| f.name.as_str()).collect();
        self.store.remove_choice(engine, choice, &names).map_err(Refusal::Conflict)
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
