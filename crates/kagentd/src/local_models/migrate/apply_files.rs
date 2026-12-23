//! Steps 2 and 3 of apply (local-models.md section 13D.3): the backup before the first write, then the files of each model, one at a
//! time, off the request thread, by hard link (a copy only with the owner's tick and the room for it). Every file is journaled before and
//! after and recorded in `shards.json`; a model that fails keeps every reference on Ollama.

use std::os::unix::fs::DirBuilderExt;
use std::path::PathBuf;

use serde_json::json;
use sha2::{Digest, Sha256};

use super::apply::{jfail, End, Work};
use super::files::{self, Fail, How, Io, Placed};
use super::journal;
use super::refs::Place;
use super::run::Progress;
use super::store::{self, Blob};
use super::targets::{self, Action};
use super::super::{library, Disk};

const MB: u64 = 1024 * 1024;

fn sha(b: &[u8]) -> Vec<u8> {
    Sha256::digest(b).to_vec()
}

impl Work {
    /// Step 2: KAgent's own files and the profiles and workflows the plan names, copied into `backup/` (0600) and read back. Done once
    /// per run: a continue keeps the first backup.
    pub fn backup(&mut self) -> Result<(), String> {
        let dir = self.a.dir.join("backup");
        let mut want: Vec<(String, PathBuf)> = vec![
            ("settings.json".into(), self.host.settings_file()),
            ("providers.json".into(), self.host.providers_file()),
            ("preset-ids.json".into(), self.lm.router_dir().join("preset-ids.json")),
            ("shards.json".into(), self.lm.shards_file()),
        ];
        for (f, _) in &self.p.found {
            if let Place::File { file, .. } = &f.place {
                let group = f.at.split('/').next().unwrap_or("files");
                let name = format!("{group}/{}", file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default());
                if !want.iter().any(|(n, _)| *n == name) {
                    want.push((name, file.clone()));
                }
            }
        }
        let lines = journal::read(&self.a.dir);
        if let Some(done) = lines.iter().find(|l| l.step == "backup" && l.phase == "done") {
            // A continue: the first attempt's backup holds the state before the run.
            self.backed = done.data["files"].as_array().into_iter().flatten().filter_map(|f| Some((f["name"].as_str()?.to_string(), PathBuf::from(f["original"].as_str()?)))).collect();
            return Ok(());
        }
        let names: Vec<&str> = want.iter().map(|(n, _)| n.as_str()).collect();
        let seq = self.j.intent("backup", json!({"files": names}))?;
        let mut kept = Vec::new();
        for (name, orig) in &want {
            let Ok(bytes) = std::fs::read(orig) else { continue };
            let to = dir.join(name);
            let made = to.parent().map_or(Ok(()), |p| std::fs::DirBuilder::new().recursive(true).mode(0o700).create(p));
            let ok = made.and_then(|()| journal::write_private(&to, &bytes)).and_then(|()| std::fs::read(&to)).map(|back| sha(&back) == sha(&bytes));
            match ok {
                Ok(true) => kept.push((name.clone(), orig.clone())),
                Ok(false) => {
                    let _ = self.j.failed(seq, "backup", json!({"file": name}));
                    return Err(format!("the backup of {name} did not read back the same: nothing was changed"));
                }
                Err(e) => {
                    let _ = self.j.failed(seq, "backup", json!({"file": name}));
                    return Err(format!("{name} could not be backed up ({e}): nothing was changed"));
                }
            }
        }
        let files: Vec<serde_json::Value> = kept.iter().map(|(n, o)| json!({"name": n, "original": o})).collect();
        self.j.done(seq, "backup", json!({"files": files}))?;
        self.backed = kept;
        Ok(())
    }

    async fn free_mb(&self) -> Option<u64> {
        match &self.lm.disk {
            Disk::Fixed(v) => *v,
            Disk::Probe => library::free_mb_at(&self.lm.models_dir()).await,
        }
    }

    /// Step 3: the files of every model that moves.
    pub async fn files(&mut self) -> Result<(), End> {
        let folder = self.p.ollama_folder.clone().unwrap_or_default();
        let st = match store::read(&folder) {
            Ok(s) => s,
            Err(e) => return Err(End::State(super::run::State::Failed, Some(e))),
        };
        // Room for every copy first.
        if self.copy {
            let need: u64 = self.p.models.iter().filter(|m| m.action == Action::CopyIfAllowed).map(|m| m.size_mb).sum();
            if let Some(free) = self.free_mb().await {
                if need > 0 && free < files::room_for(need) {
                    return Err(End::State(super::run::State::Failed, Some(format!("the copies need {} MB and {free} MB are free in the models folder", files::room_for(need)))));
                }
            }
        }
        // Nothing is moved when the models folder is not ready (models-folder.md section 2).
        let dir = match self.lm.models_root_to_write() {
            Ok(root) => root.path().to_path_buf(),
            Err(u) => return Err(End::State(super::run::State::Failed, Some(u.to_string()))),
        };
        for i in 0..self.p.models.len() {
            if self.cancelled() {
                return Err(End::State(super::run::State::Cancelled, None));
            }
            let row = self.p.models[i].clone();
            match row.action {
                Action::Skip => continue,
                Action::AlreadyInLibrary | Action::AlreadyMigrated => {
                    self.outs[i].ready = true;
                    continue;
                }
                Action::Link | Action::CopyIfAllowed => {}
            }
            let Some(m) = st.models.iter().find(|m| m.name == row.name) else {
                self.outs[i].reason = Some("the model is gone from Ollama's store since the preview: skipped".into());
                continue;
            };
            let Some(first) = row.target.clone() else { continue };
            let slug = first.parent().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let names = targets::file_names(&slug, m.shards.len(), m.projector.is_some());
            let tgts: Vec<PathBuf> = names.iter().map(|n| first.with_file_name(n)).collect();
            let blobs = targets::blobs_of(m);
            let total: u64 = blobs.iter().map(|b| b.size).sum();
            let mut placed: Vec<Placed> = Vec::new();
            let mut done_before = 0u64;
            let mut fail: Option<String> = None;
            for (t, b) in tgts.iter().zip(&blobs) {
                let known = self.lm.known_files();
                if targets::holds(t, b, targets::file_id(&b.path(&st.blobs)), &known, &dir) {
                    done_before += b.size;
                    continue;
                }
                let job = Job { model: row.name.clone(), blobs: st.blobs.clone(), blob: b.clone(), target: t.clone(), dir: dir.clone(), before: done_before, total };
                match self.one_file(&job).await? {
                    Ok(p) => {
                        self.outs[i].how = Some(if p.how == How::Copy || self.outs[i].how == Some(How::Copy) { How::Copy } else { How::Link });
                        placed.push(p);
                    }
                    Err(why) => {
                        fail = Some(why);
                        break;
                    }
                }
                done_before += b.size;
            }
            match fail {
                None => self.outs[i].ready = true,
                Some(why) => {
                    // A model is all its files or none: the ones placed in this attempt go again.
                    for p in &placed {
                        if targets::file_id(&p.target) == Some((p.dev, p.ino)) {
                            let _ = std::fs::remove_file(&p.target);
                        }
                    }
                    self.lm.forget_checked(&placed.iter().map(|p| p.target.clone()).collect::<Vec<_>>());
                    self.outs[i].failed = !why.starts_with("kept on Ollama");
                    self.outs[i].reason = Some(why);
                }
            }
        }
        self.a.run.lock().unwrap().progress = None;
        Ok(())
    }

    /// One blob to one target: a link, else a copy when allowed and there is room. `Ok(Err(why))`: the model is not moved.
    async fn one_file(&mut self, job: &Job) -> Result<Result<Placed, String>, End> {
        let (b, t) = (&job.blob, &job.target);
        let seq = self.j.intent("file", json!({"model": job.model, "target": t, "blob": b.hex})).map_err(jfail)?;
        let mut out = self.blocking(job, false).await;
        if let Err(Fail::NoLink(why)) = &out {
            if !self.copy {
                let why = format!("kept on Ollama: a link is not possible ({why}) and copying was not allowed");
                self.j.failed(seq, "file", json!({"target": t, "error": why})).map_err(jfail)?;
                return Ok(Err(why));
            }
            let room = files::room_for(b.size).div_ceil(MB);
            out = match self.free_mb().await {
                Some(free) if free < room => Err(Fail::NoSpace(format!("a copy needs {room} MB and {free} MB are free"))),
                _ => self.blocking(job, true).await,
            };
        }
        match out {
            Ok(p) => {
                self.j.done(seq, "file", json!(p)).map_err(jfail)?;
                self.lm.record_checked_as(&p.target, &p.sha256, super::super::shards::Origin::Migrate);
                Ok(Ok(p))
            }
            Err(Fail::Cancelled) => {
                let _ = self.j.failed(seq, "file", json!({"target": t, "error": "cancelled"}));
                Err(End::State(super::run::State::Cancelled, None))
            }
            Err(e) => {
                self.j.failed(seq, "file", json!({"target": t, "error": e.text()})).map_err(jfail)?;
                Ok(Err(e.text()))
            }
        }
    }

    /// The link or copy off the request thread, its progress sent at most twice a second.
    async fn blocking(&self, job: &Job, copy: bool) -> Result<Placed, Fail> {
        let (lm, a, job) = (self.lm.clone(), self.a.clone(), job.clone());
        let link = self.lm.migrations.cfg.link;
        tokio::task::spawn_blocking(move || {
            let progress = |n: u64| {
                a.run.lock().unwrap().progress = Some(Progress { model: job.model.clone(), done_bytes: job.before + n, total_bytes: job.total });
                lm.save_run(&a, true);
            };
            let io = Io { cancel: &a.cancel, progress: &progress, link };
            // The target through the models folder: its folders made only below the root, never through a link (models-folder.md section 3).
            lm.models_root().map_err(|u| Fail::Bad(u.to_string()))?.destination(&job.target).map_err(|r| Fail::Bad(r.to_string()))?;
            if copy { files::copy_one(&job.blobs, &job.blob, &job.target, &job.dir, &io) } else { files::link_one(&job.blobs, &job.blob, &job.target, &job.dir, &io) }
        })
        .await
        .unwrap_or_else(|e| Err(Fail::Bad(format!("the file step stopped: {e}"))))
    }
}

/// One file of a model: its blob, its target, and the bytes of the model done before it.
#[derive(Clone)]
struct Job {
    model: String,
    blobs: PathBuf,
    blob: Blob,
    target: PathBuf,
    dir: PathBuf,
    before: u64,
    total: u64,
}
