//! Undo, continue, the backup's removal and an interrupted run (local-models.md section 13D.4; a migration): undo walks the journal of
//! every attempt in reverse and puts back only what is still as the run left it; continue repeats apply on a fresh preview in the same
//! run folder; at the daemon's start a run with no `end` line is `interrupted` and only the temps its journal names are removed.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::Deserialize;
use serde_json::{json, Value};

use super::apply::{Host, Start};
use super::files;
use super::http::OwnerClick;
use super::journal::{self, Journal, Line, Lock};
use super::rewrite;
use super::run::{self, Active, Run, State};
use super::targets;
use super::super::pull::Refusal;
use super::super::LocalModels;

/// The body of `POST .../{id}/undo`.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct UndoReq {
    /// Also delete a target that is the last copy of its model (Ollama's own was removed since).
    #[serde(default)]
    pub delete_last_copy: bool,
}

/// The `done` actions of a journal, newest first.
fn done_actions(lines: &[Line]) -> Vec<&Line> {
    let mut v: Vec<&Line> = lines.iter().filter(|l| l.phase == "intent" && !matches!(l.step.as_str(), "begin" | "end" | "backup" | "router" | "load") && !l.step.starts_with("undo")).filter(|l| journal::outcome(lines, l.seq).is_some_and(|o| o.phase == "done")).collect();
    v.sort_by(|a, b| b.seq.cmp(&a.seq));
    v
}

impl LocalModels {
    fn not_active(&self) -> Result<(), Refusal> {
        if self.migrations.active.lock().unwrap().is_some() {
            return Err(Refusal::Conflict("a migration is running".into()));
        }
        Ok(())
    }

    fn stored(&self, id: &str) -> Result<(PathBuf, Run), Refusal> {
        let dir = self.run_dir(id).ok_or_else(|| Refusal::Missing("no such migration".into()))?;
        let run = run::load(&dir).ok_or_else(|| Refusal::Missing("the record of that migration cannot be read".into()))?;
        Ok((dir, run))
    }

    /// `POST .../{id}/continue`: apply again in the same run folder, with its folder and tick, on a fresh preview.
    pub async fn migrate_continue(self: &Arc<Self>, _click: OwnerClick, host: Arc<dyn Host>, id: &str) -> Result<String, Refusal> {
        self.not_active()?;
        let (dir, mut run) = self.stored(id)?;
        if !matches!(run.state, State::Interrupted | State::Cancelled | State::FilesOnly | State::Waiting | State::Failed) {
            return Err(Refusal::Conflict(format!("a {} run has nothing to continue", serde_json::to_value(run.state).unwrap_or_default().as_str().unwrap_or(""))));
        }
        let p = self.migrate_preview(Some(&run.folder.to_string_lossy())).await;
        if !p.folder_found {
            return Err(Refusal::Conflict(p.notes.first().cloned().unwrap_or_default()));
        }
        let lock = Lock::take(&self.dirs.data, id, true).map_err(Refusal::Conflict)?;
        run.state = State::Running;
        run.error = None;
        run.ended_at = None;
        let copy = run.copy;
        self.start_work(Start { host, dir, run, p, copy, lock, kind: "continue" }).map_err(Refusal::Conflict)?;
        Ok(id.to_string())
    }

    /// `DELETE .../{id}/backup`: the backup folder of a run that is not active.
    pub fn migrate_delete_backup(&self, id: &str) -> Result<(), Refusal> {
        if self.migrations.active.lock().unwrap().as_ref().is_some_and(|a| a.id == id) {
            return Err(Refusal::Conflict("the migration is running".into()));
        }
        let (dir, _) = self.stored(id)?;
        let b = dir.join("backup");
        match std::fs::symlink_metadata(&b) {
            Ok(m) if m.is_dir() => std::fs::remove_dir_all(&b).map_err(|e| Refusal::Conflict(format!("the backup could not be deleted: {e}"))),
            Ok(_) => Err(Refusal::Conflict("the backup is not a folder: left as it is".into())),
            Err(_) => Ok(()),
        }
    }

    /// `POST .../{id}/undo`: only the newest run that is not undone, and none while a run is active.
    pub async fn migrate_undo(self: &Arc<Self>, _click: OwnerClick, host: Arc<dyn Host>, id: &str, req: UndoReq) -> Result<String, Refusal> {
        self.not_active()?;
        let (dir, mut run) = self.stored(id)?;
        if run.state == State::Undone {
            return Err(Refusal::Conflict("that run is undone already".into()));
        }
        for newer in self.run_ids().iter().take_while(|n| n.as_str() != id) {
            if self.run_dir(newer).and_then(|d| run::load(&d)).is_some_and(|r| r.state != State::Undone) {
                return Err(Refusal::Conflict("undo the newer run first".into()));
            }
        }
        let lock = Lock::take(&self.dirs.data, id, true).map_err(Refusal::Conflict)?;
        let mut j = Journal::open(&dir).map_err(|e| Refusal::Conflict(format!("the journal could not be opened: {e}")))?;
        j.intent("begin", json!({"attempt": "undo", "deleteLastCopy": req.delete_last_copy})).map_err(Refusal::Conflict)?;
        run.state = State::Undoing;
        run.step = "undo".into();
        run.error = None;
        let a = Active::new(id.to_string(), dir, run);
        *self.migrations.active.lock().unwrap() = Some(a.clone());
        self.save_run(&a, false);
        let me = self.clone();
        tokio::spawn(async move { me.undo_work(a, j, lock, host, req.delete_last_copy).await });
        Ok(id.to_string())
    }

    async fn undo_work(self: Arc<Self>, a: Arc<Active>, mut j: Journal, lock: Lock, host: Arc<dyn Host>, delete_last: bool) {
        let lines = journal::read(&a.dir);
        let mut out: Vec<Value> = Vec::new();
        let settings_before = serde_json::to_value(&*self.settings.read().unwrap()).unwrap_or(Value::Null);
        let mut settings = settings_before.clone();
        let mut forget: Vec<PathBuf> = Vec::new();
        let presets: Vec<(String, String)> = lines.iter().filter(|l| l.step == "router" && l.phase == "done").flat_map(|l| l.data["presets"].as_array().cloned().unwrap_or_default()).filter_map(|p| Some((p["model"].as_str()?.to_string(), p["presetId"].as_str()?.to_string()))).collect();
        let intents: Vec<Line> = done_actions(&lines).into_iter().cloned().collect();
        let mut failed = None;
        for l in &intents {
            let d = &l.data;
            let r = match l.step.as_str() {
                "provider" => self.undo_provider(d),
                "rules" => undo_rules(&mut settings, d),
                "ref" => undo_ref(&mut settings, d),
                "file" => self.undo_file(l, &lines, &settings, &presets, delete_last, &mut forget),
                _ => continue,
            };
            out.push(r);
        }
        // The settings go back in one patch, through the owner's settings path.
        let patch = rewrite::patch_of(&settings_before, &settings);
        if patch.as_object().is_some_and(|o| !o.is_empty()) {
            let seq = j.intent("undo-settings", json!({"keys": patch.as_object().map(|o| o.keys().cloned().collect::<Vec<_>>())}));
            let written = host.write_settings(patch).await;
            if let Ok(seq) = seq {
                let _ = if written.is_ok() { j.done(seq, "undo-settings", json!({})) } else { j.failed(seq, "undo-settings", json!({})) };
            }
            if let Err(e) = written {
                failed = Some(format!("the settings were not put back: {e}"));
                for o in out.iter_mut().filter(|o| o["kind"] == "ref" || o["kind"] == "rules") {
                    if o["result"] == "undone" {
                        o["result"] = json!("left");
                        o["why"] = json!("the settings were not saved");
                    }
                }
            }
        }
        if !forget.is_empty() {
            self.forget_checked(&forget);
            self.presets_changed();
        }
        let state = if failed.is_some() { State::Failed } else { State::Undone };
        let seq = j.seq();
        let _ = j.done(seq, "end", json!({"state": state}));
        {
            let mut r = a.run.lock().unwrap();
            r.state = state;
            r.error = failed;
            r.step = "end".into();
            r.ended_at = Some(chrono::Utc::now().to_rfc3339());
            let mut rep = r.report.clone().unwrap_or_default();
            rep.undo = out;
            r.report = Some(rep);
        }
        self.save_run(&a, false);
        drop(lock);
        *self.migrations.active.lock().unwrap() = None;
    }

    fn undo_provider(&self, d: &Value) -> Value {
        let id = d["provider"].as_str().unwrap_or_default();
        let result = match self.providers.provider(id) {
            Some(p) if !p.enabled => match self.providers.update(id, |e| e.enabled = true) {
                Ok(_) => "undone",
                Err(_) => "left",
            },
            Some(_) => "left",
            None => "left",
        };
        json!({"kind": "provider", "what": id, "result": result})
    }

    /// A target goes when it is still the file the run placed, no setting names its preset, and it is not the last copy (unless ticked).
    fn undo_file(&self, l: &Line, lines: &[Line], settings: &Value, presets: &[(String, String)], delete_last: bool, forget: &mut Vec<PathBuf>) -> Value {
        let Some(done) = journal::outcome(lines, l.seq) else { return Value::Null };
        let t = PathBuf::from(done.data["target"].as_str().unwrap_or_default());
        let what = t.display().to_string();
        let id = (done.data["dev"].as_u64().unwrap_or(0), done.data["ino"].as_u64().unwrap_or(0));
        let size = done.data["size"].as_u64().unwrap_or(u64::MAX);
        let meta = std::fs::symlink_metadata(&t).ok();
        let same = meta.as_ref().is_some_and(|m| m.file_type().is_file() && targets::file_id(&t) == Some(id) && m.len() == size);
        if !same {
            return json!({"kind": "file", "what": what, "result": "left", "why": "changed or gone since the run"});
        }
        let model = l.data["model"].as_str().unwrap_or_default();
        if let Some((_, preset)) = presets.iter().find(|(m, _)| m == model) {
            let text = settings.to_string();
            if text.contains(&format!("::{preset}\"")) {
                return json!({"kind": "file", "what": what, "result": "left", "why": format!("a setting names {preset}")});
            }
        }
        let last = done.data["how"] == "link" && meta.as_ref().is_some_and(|m| std::os::unix::fs::MetadataExt::nlink(m) == 1);
        if last && !delete_last {
            return json!({"kind": "file", "what": what, "result": "left", "why": "Ollama's own copy is gone: this is the last copy (tick \"also delete the last copy\" to remove it)"});
        }
        match std::fs::remove_file(&t) {
            Ok(()) => {
                if let Some(folder) = t.parent() {
                    let _ = std::fs::remove_dir(folder);
                }
                forget.push(t);
                json!({"kind": "file", "what": what, "result": "undone"})
            }
            Err(e) => json!({"kind": "file", "what": what, "result": "left", "why": e.to_string()}),
        }
    }

    /// At the daemon's start: a run with no `end` line is `interrupted`; the temps its journal names go; a stale lock goes.
    pub fn recover_migrations(&self) {
        for id in self.run_ids() {
            let Some(dir) = self.run_dir(&id) else { continue };
            let lines = journal::read(&dir);
            if lines.is_empty() || lines.last().is_some_and(|l| l.step == "end") {
                continue;
            }
            let models = self.models_dir();
            for l in lines.iter().filter(|l| l.step == "file" && l.phase == "intent") {
                let Some(t) = l.data["target"].as_str().map(PathBuf::from) else { continue };
                remove_temp(&files::temp_of(&t), &models);
            }
            let last = lines.iter().rev().find(|l| l.phase == "intent").map(|l| l.step.clone()).unwrap_or_default();
            let mut run = run::load(&dir).unwrap_or(Run { id: id.clone(), state: State::Interrupted, step: last, started_at: String::new(), ended_at: None, folder: PathBuf::new(), copy: false, progress: None, error: None, report: None, backup: Value::Null, newest: false });
            let step = run.step.clone();
            run.state = State::Interrupted;
            run.progress = None;
            run.error = Some(format!("the daemon stopped during the {step} step: Continue or Undo"));
            run.ended_at = Some(chrono::Utc::now().to_rfc3339());
            if let Ok(mut j) = Journal::open(&dir) {
                let seq = j.seq();
                let _ = j.done(seq, "end", json!({"state": "interrupted"}));
            }
            let _ = journal::write_private(&dir.join("report.json"), &serde_json::to_vec_pretty(&run).unwrap_or_default());
            tracing::info!("migration {id} was interrupted during {step}");
        }
        let lock = journal::root(&self.dirs.data).join(journal::LOCK);
        if std::fs::symlink_metadata(&lock).is_ok() {
            tracing::info!("a stale migration lock was removed");
            let _ = std::fs::remove_file(&lock);
        }
    }
}

/// A temp the journal names, removed only when it is a regular file inside the models folder.
fn remove_temp(temp: &Path, models: &Path) {
    let ok = std::fs::symlink_metadata(temp).is_ok_and(|m| m.file_type().is_file()) && super::super::shards::inside(temp, models);
    if ok {
        let _ = std::fs::remove_file(temp);
    }
}

fn undo_ref(settings: &mut Value, d: &Value) -> Value {
    let (old, new) = (d["old"].as_str().unwrap_or_default(), d["new"].as_str().unwrap_or_default());
    let at = d["at"].clone();
    let ok = if let Some(path) = d["path"].as_array() {
        rewrite::set_if(settings, path, new, old)
    } else if let (Some(file), Some(line)) = (d["file"].as_str(), d["line"].as_u64()) {
        rewrite::file_line(Path::new(file), line as usize, new, old).is_ok()
    } else {
        false
    };
    if ok { json!({"kind": "ref", "what": at, "result": "undone"}) } else { json!({"kind": "ref", "what": at, "result": "left", "why": "changed since, left"}) }
}

fn undo_rules(settings: &mut Value, d: &Value) -> Value {
    let mut n = 0;
    for r in d["rules"].as_array().into_iter().flatten() {
        let (Some(folder), Some(added)) = (r["folder"].as_str(), r["added"].as_str()) else { continue };
        let Some(list) = settings.get_mut(crate::project_rules::KEY).and_then(|x| x.get_mut("rules")).and_then(|x| x.get_mut(folder)).and_then(|x| x.get_mut("providers")).and_then(Value::as_array_mut) else { continue };
        if let Some(i) = list.iter().position(|p| p == added) {
            list.remove(i);
            n += 1;
        }
    }
    json!({"kind": "rules", "what": d["rules"], "result": if n > 0 { "undone" } else { "left" }})
}
