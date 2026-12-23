//! Steps 6 to 8 of apply (local-models.md section 13D.3): references rewritten only for a model that passed the files, the router and
//! the load test, and whose router row has what the place needs; the settings through the owner's settings path in one patch, a profile
//! or workflow line by line; the router id added after the Ollama id in project rules; a migrated Ollama provider turned off only when
//! nothing names it any more. Every change is journaled before and after. `memory.embeddingModel` is never touched.

use serde_json::{json, Value};

use super::apply::{jfail, End, Work};
use super::plan::refusal;
use super::preview_refs::{ref_files, rules_naming};
use super::refs::{self, Need, Place};
use super::rewrite;

const EMBEDDING: &str = "memory.embeddingModel";

impl Work {
    /// What the router row of a preset lacks for a place of this kind; `None` when the ref can move.
    fn row_lacks(&self, need: Need, preset: &str) -> Option<String> {
        let p = self.lm.providers.kagent_router()?;
        let Some(row) = p.models.iter().find(|m| m.id == preset) else { return Some("the router has no row for it".into()) };
        let has = |r: &str| row.roles.iter().any(|x| x == r);
        match need {
            Need::Vision if !has("vision") => Some("the router row of the model reads no images".into()),
            Need::Chat if !has("chat") => Some("the router row of the model is not a chat model".into()),
            _ => None,
        }
    }

    fn settings_value(&self) -> Value {
        serde_json::to_value(&*self.lm.settings.read().unwrap()).unwrap_or(Value::Null)
    }

    /// Step 6.
    pub async fn refs(&mut self) -> Result<(), End> {
        let router = self.lm.providers.kagent_router().map(|p| p.id);
        let before = self.settings_value();
        let mut after = before.clone();
        let mut settings_seqs: Vec<(u64, usize)> = Vec::new();
        let found = self.p.found.clone();
        let mut out: Vec<Value> = vec![Value::Null; found.len()];
        for (k, (f, row)) in found.iter().enumerate() {
            let at_text = match &f.place {
                Place::Settings { path } => refs::path_text(path),
                Place::File { .. } => String::new(),
            };
            let new = match (row, &router) {
                _ if at_text == EMBEDDING || f.need == Need::Embedding => Err("embeddings stay on Ollama in this version (local-models.md section 13D.6)".to_string()),
                (None, _) => Err(refusal(f.need, None).unwrap_or_default()),
                (_, None) => Err("KAgent's router has no provider".into()),
                (Some(i), Some(router)) => {
                    let (m, o) = (&self.p.models[*i], &self.outs[*i]);
                    match (refusal(f.need, Some(m)), o.preset_id.as_deref()) {
                        (Some(why), _) => Err(why),
                        _ if !o.ready || o.loaded != Some(true) => Err(o.reason.clone().unwrap_or_else(|| "the model was not moved".into())),
                        (None, Some(id)) => match self.row_lacks(f.need, id) {
                            Some(why) => Err(why),
                            None => Ok(format!("{router}::{id}")),
                        },
                        (None, None) => Err("the router has no preset for it".into()),
                    }
                }
            };
            let new = match new {
                Ok(n) => n,
                Err(why) => {
                    out[k] = json!({"at": f.at, "old": f.old, "new": null, "result": "kept", "why": why});
                    continue;
                }
            };
            match &f.place {
                Place::Settings { path } => {
                    if !rewrite::set_if(&mut after, path, &f.old, &new) {
                        out[k] = json!({"at": f.at, "old": f.old, "new": new, "result": "left", "why": "changed since the preview: left as it is"});
                        continue;
                    }
                    let seq = self.j.intent("ref", json!({"at": f.at, "path": path, "old": f.old, "new": new})).map_err(jfail)?;
                    settings_seqs.push((seq, k));
                    out[k] = json!({"at": f.at, "old": f.old, "new": new, "result": "rewritten", "why": "the router loaded it"});
                }
                Place::File { file, line } => {
                    let seq = self.j.intent("ref", json!({"at": f.at, "file": file, "line": line, "old": f.old, "new": new})).map_err(jfail)?;
                    match rewrite::file_line(file, *line, &f.old, &new) {
                        Ok(()) => {
                            self.j.done(seq, "ref", json!({})).map_err(jfail)?;
                            out[k] = json!({"at": f.at, "old": f.old, "new": new, "result": "rewritten", "why": "the router loaded it"});
                        }
                        Err(e) => {
                            self.j.failed(seq, "ref", json!({"error": e})).map_err(jfail)?;
                            out[k] = json!({"at": f.at, "old": f.old, "new": new, "result": "left", "why": e});
                        }
                    }
                }
            }
        }
        if !settings_seqs.is_empty() {
            let patch = rewrite::patch_of(&before, &after);
            #[cfg(test)]
            self.lm.migrations.cfg.run_between();
            // A key the owner changed since the snapshot is left as it is.
            let (patch, changed) = rewrite::keep_unchanged(&before, &self.settings_value(), patch);
            let mut kept: Vec<(u64, usize)> = Vec::new();
            for (seq, k) in settings_seqs {
                let top = match &found[k].0.place {
                    Place::Settings { path } => path.first().and_then(Value::as_str).unwrap_or_default().to_string(),
                    Place::File { .. } => String::new(),
                };
                if changed.contains(&top) {
                    self.j.failed(seq, "ref", json!({"error": "changed meanwhile"})).map_err(jfail)?;
                    out[k]["result"] = json!("left");
                    out[k]["why"] = json!("changed meanwhile: the setting was changed while the move ran, so it was left as it is");
                } else {
                    kept.push((seq, k));
                }
            }
            let settings_seqs = kept;
            let written = if settings_seqs.is_empty() { Ok(()) } else { self.host.write_settings(patch).await };
            match written {
                Ok(()) => {
                    for (seq, _) in &settings_seqs {
                        self.j.done(*seq, "ref", json!({})).map_err(jfail)?;
                    }
                }
                Err(e) => {
                    for (seq, k) in &settings_seqs {
                        self.j.failed(*seq, "ref", json!({"error": e})).map_err(jfail)?;
                        out[*k]["result"] = json!("left");
                        out[*k]["why"] = json!(format!("the settings were not saved: {e}"));
                    }
                }
            }
        }
        self.report.refs = out;
        Ok(())
    }

    /// Step 7: the router id right after the Ollama id in each project rule that names it, when a model moved.
    pub async fn rules(&mut self) -> Result<(), End> {
        let Some(router) = self.lm.providers.kagent_router().map(|p| p.id) else { return Ok(()) };
        if !self.outs.iter().any(|o| o.ready && o.loaded != Some(false) && o.preset_id.is_some()) {
            return Ok(());
        }
        let ids = self.lm.local_ollama_ids();
        let s = self.settings_value();
        let rows = rules_naming(&s, &ids, &router);
        if rows.is_empty() {
            return Ok(());
        }
        let mut value = s.get(crate::project_rules::KEY).cloned().unwrap_or(Value::Null);
        for r in &rows {
            let Some(list) = value.get_mut("rules").and_then(|x| x.get_mut(&r.folder)).and_then(|x| x.get_mut("providers")).and_then(Value::as_array_mut) else { continue };
            let at = list.iter().position(|p| p.as_str().is_some_and(|p| ids.iter().any(|i| kagent_providers::split_account(p).0 == i.as_str()))).map_or(list.len(), |i| i + 1);
            list.insert(at, json!(router));
        }
        let added: Vec<Value> = rows.iter().map(|r| json!({"folder": r.folder, "added": router})).collect();
        let seq = self.j.intent("rules", json!({"rules": added})).map_err(jfail)?;
        #[cfg(test)]
        self.lm.migrations.cfg.run_between();
        let written = if self.settings_value().get(crate::project_rules::KEY) == s.get(crate::project_rules::KEY) { self.host.write_settings(json!({crate::project_rules::KEY: value})).await } else { Err("changed meanwhile: the project rules were changed while the move ran, so they were left as they are".to_string()) };
        match written {
            Ok(()) => {
                self.j.done(seq, "rules", json!({})).map_err(jfail)?;
                self.report.project_rules = added;
            }
            Err(e) => {
                self.j.failed(seq, "rules", json!({"error": e})).map_err(jfail)?;
                self.report.project_rules = rows.iter().map(|r| json!({"folder": r.folder, "added": null, "why": e})).collect();
            }
        }
        Ok(())
    }

    /// What still names `<id>::`: settings places, then profile and workflow lines.
    fn naming(&self, id: &str) -> Vec<String> {
        let s = self.settings_value();
        let mut v: Vec<String> = Vec::new();
        strings(&s, &mut Vec::new(), &mut |path, text| {
            if rewrite::names_provider(text, id) {
                v.push(format!("{} ({text})", refs::path_text(path)));
            }
        });
        let (agents, workflows) = ref_files(&self.lm);
        for file in agents.iter().chain(&workflows) {
            let Ok(text) = std::fs::read_to_string(file) else { continue };
            for (i, line) in text.split('\n').enumerate() {
                if rewrite::names_provider(line, id) {
                    v.push(format!("{}:{} names {id}", file.display(), i + 1));
                }
            }
        }
        v
    }

    /// The models of the provider's rows that stay on Ollama after this run: a model that failed, cannot be moved, is an embedding model,
    /// or has no file here. They keep the provider on, or they would vanish from the chooser.
    fn models_that_stay(&self, p: &kagent_providers::config::ProviderEntry) -> Vec<String> {
        let mut v = Vec::new();
        for row in &p.models {
            let text = match self.p.models.iter().position(|m| refs::names(&row.id, &m.name)) {
                None => Some("no file of it on this machine".to_string()),
                Some(i) => {
                    let (m, o) = (&self.p.models[i], &self.outs[i]);
                    let moved = m.action.moves() && o.ready && o.loaded != Some(false) && !o.failed;
                    (!moved).then(|| o.reason.clone().or_else(|| m.reason.clone()).unwrap_or_else(|| "it was not moved".into()))
                }
            };
            if let Some(why) = text {
                v.push(format!("model {} stays on Ollama ({why})", row.id));
            }
        }
        v
    }

    /// Step 8: each migrated Ollama provider off when nothing names it; nothing is deleted from `providers.json`.
    pub fn provider(&mut self) -> Result<(), End> {
        let mut rows = Vec::new();
        for id in self.lm.local_ollama_ids() {
            let Some(p) = self.lm.providers.provider(&id) else { continue };
            let mut kept = self.naming(&id);
            kept.extend(self.models_that_stay(&p));
            if !kept.is_empty() || !p.enabled {
                rows.push(json!({"id": id, "disabled": false, "keptBy": kept}));
                continue;
            }
            let seq = self.j.intent("provider", json!({"provider": id, "enabledBefore": true})).map_err(jfail)?;
            match self.lm.providers.update(&id, |e| e.enabled = false) {
                Ok(_) => {
                    self.j.done(seq, "provider", json!({})).map_err(jfail)?;
                    rows.push(json!({"id": id, "disabled": true, "keptBy": []}));
                }
                Err(e) => {
                    self.j.failed(seq, "provider", json!({"error": e.to_string()})).map_err(jfail)?;
                    rows.push(json!({"id": id, "disabled": false, "keptBy": [format!("it could not be turned off: {e}")]}));
                }
            }
        }
        self.report.providers = rows;
        Ok(())
    }
}

/// Every string of a value with its path.
pub(super) fn strings(v: &Value, path: &mut Vec<Value>, f: &mut impl FnMut(&[Value], &str)) {
    match v {
        Value::String(s) => f(path, s),
        Value::Array(a) => {
            for (i, x) in a.iter().enumerate() {
                path.push(json!(i));
                strings(x, path, f);
                path.pop();
            }
        }
        Value::Object(o) => {
            for (k, x) in o {
                path.push(json!(k));
                strings(x, path, f);
                path.pop();
            }
        }
        _ => {}
    }
}
