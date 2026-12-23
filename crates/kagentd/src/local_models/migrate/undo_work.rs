//! The work of an undo (local-models.md section 13D.4): the provider, the project rules and the references go back and the settings are
//! saved FIRST; only when they are saved are the files looked at, against the settings that are saved now. A save that fails leaves
//! every file, and the report says so.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde_json::{json, Value};

use super::apply::Host;
use super::journal::{self, Journal, Line, Lock};
use super::preview_refs::ref_files;
use super::rewrite;
use super::run::{Active, ActiveGuard, State};
use super::undo::undo_intents;
use super::undo_files::UndoCtx;
use super::super::LocalModels;

impl LocalModels {
    /// The settings as they are now, as a value.
    pub(crate) fn settings_json(&self) -> Value {
        serde_json::to_value(&*self.settings.read().unwrap()).unwrap_or(Value::Null)
    }

    pub(super) async fn undo_work(self: Arc<Self>, a: Arc<Active>, mut j: Journal, lock: Lock, host: Arc<dyn Host>, delete_last: bool) {
        let _guard = ActiveGuard::new(self.clone(), a.clone());
        let lines = journal::read(&a.dir);
        let (folder, prev) = {
            let r = a.run.lock().unwrap();
            (r.folder.clone(), r.report.as_ref().map(|x| x.undo.clone()).unwrap_or_default())
        };
        let mut out: Vec<Value> = Vec::new();
        let settings_before = self.settings_json();
        let mut settings = settings_before.clone();
        let presets: Vec<(String, String)> = lines.iter().filter(|l| l.step == "router" && l.phase == "done").flat_map(|l| l.data["presets"].as_array().cloned().unwrap_or_default()).filter_map(|p| Some((p["model"].as_str()?.to_string(), p["presetId"].as_str()?.to_string()))).collect();
        let intents: Vec<Line> = undo_intents(&lines).into_iter().cloned().collect();
        // 1. Provider, rules and references (the settings ones in memory, a profile or workflow line on disk).
        let (agents, workflows) = ref_files(&self);
        let owned: Vec<PathBuf> = agents.into_iter().chain(workflows).collect();
        for l in &intents {
            let d = &l.data;
            let applied = journal::outcome(&lines, l.seq).is_some();
            let row = match l.step.as_str() {
                "provider" => self.undo_provider(d),
                "rules" => undo_rules(&mut settings, d),
                "ref" => undo_ref(&mut settings, d, &owned),
                _ => continue,
            };
            // An intent with no line may never have run: it is listed only when it was undone (or refused).
            if applied || row["result"] == "undone" || row["refused"] == true {
                out.push(row);
            }
        }
        // 2. The settings go back in one patch, through the owner's settings path.
        let mut failed = None;
        let patch = rewrite::patch_of(&settings_before, &settings);
        #[cfg(test)]
        self.migrations.cfg.run_between();
        // A key the owner changed since the snapshot is left as it is.
        let (patch, changed) = rewrite::keep_unchanged(&settings_before, &self.settings_json(), patch);
        for o in out.iter_mut().filter(|o| o["result"] == "undone") {
            let key = match o["kind"].as_str() {
                Some("ref") => rewrite::top_key(o["what"].as_str().unwrap_or_default()).to_string(),
                Some("rules") => crate::project_rules::KEY.to_string(),
                _ => continue,
            };
            if changed.contains(&key) {
                o["result"] = json!("left");
                o["why"] = json!("changed meanwhile: the setting was changed while the undo ran, so it was left as it is");
            }
        }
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
        // 3. The files, against the settings that are saved now; none when the settings were not put back.
        let mut forget: Vec<PathBuf> = Vec::new();
        let saved = self.settings_json();
        let ctx = UndoCtx { lines: &lines, ollama: &folder, settings: &saved, presets: &presets, delete_last };
        for l in intents.iter().filter(|l| l.step == "file") {
            let r = if failed.is_some() { left_file(&lines, l, "the settings were not put back, so no file was removed") } else { self.undo_file(l, &ctx, &mut forget) };
            if !r.is_null() {
                out.push(r);
            }
        }
        if !forget.is_empty() {
            self.forget_checked(&forget);
            self.presets_changed();
        }
        keep_earlier(&mut out, &prev);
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
}

/// An undo that goes on after a failed or interrupted one: what the earlier attempt put back stays "undone" in the report, not "left".
fn keep_earlier(out: &mut [Value], prev: &[Value]) {
    for o in out.iter_mut().filter(|o| o["result"] == "left") {
        if let Some(p) = prev.iter().find(|p| p["result"] == "undone" && p["kind"] == o["kind"] && p["what"] == o["what"]) {
            *o = p.clone();
        }
    }
}

/// A file row that stays, with the reason.
fn left_file(lines: &[Line], l: &Line, why: &str) -> Value {
    let what = journal::outcome(lines, l.seq).and_then(|d| d.data["target"].as_str().map(str::to_string)).or_else(|| l.data["target"].as_str().map(str::to_string)).unwrap_or_default();
    json!({"kind": "file", "what": what, "result": "left", "why": why})
}

/// A reference gets its old value back when it still holds the new one. A file the journal names is rewritten only when it is one of
/// `owned` (the profile and workflow files KAgent lists): the journal is data.
pub(super) fn undo_ref(settings: &mut Value, d: &Value, owned: &[PathBuf]) -> Value {
    let (old, new) = (d["old"].as_str().unwrap_or_default(), d["new"].as_str().unwrap_or_default());
    let at = d["at"].clone();
    let ok = if let Some(path) = d["path"].as_array() {
        rewrite::set_if(settings, path, new, old)
    } else if let (Some(file), Some(line)) = (d["file"].as_str(), d["line"].as_u64()) {
        if !owned.iter().any(|o| o == Path::new(file)) {
            return json!({"kind": "ref", "what": at, "result": "left", "refused": true, "why": format!("the journal names {file}, which is not a profile or workflow of KAgent: refused")});
        }
        rewrite::file_line(Path::new(file), line as usize, new, old).is_ok()
    } else {
        false
    };
    if ok { json!({"kind": "ref", "what": at, "result": "undone"}) } else { json!({"kind": "ref", "what": at, "result": "left", "why": "changed since, left"}) }
}

pub(super) fn undo_rules(settings: &mut Value, d: &Value) -> Value {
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
