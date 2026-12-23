//! Steps 4 and 5 of apply (local-models.md section 13D.3): the router started or restarted for the new files, the REAL preset id of each
//! read, and a load test of each model a reference will point at: load, wait for `loaded` (or `failed`), one token of chat for a chat
//! model, unload unless it was loaded before. A model that fails keeps every reference on Ollama. No key reaches the journal or a
//! message: the router's key is only sent to the router.

use std::time::{Duration, Instant};

use serde_json::json;

use super::apply::{jfail, said, End, Work};
use super::plan::refusal;
use super::run::State;
use super::super::LocalModels;

const NOT_INSTALLED: &str = "the files are ready; no reference changed: install llama-server, then Continue";

impl Work {
    /// Step 4.
    pub async fn router(&mut self) -> Result<(), End> {
        let ready: Vec<usize> = (0..self.outs.len()).filter(|i| self.outs[*i].ready).collect();
        if ready.is_empty() {
            return Ok(());
        }
        if self.lm.llama_binary().is_none() {
            return Err(End::State(State::FilesOnly, Some(NOT_INSTALLED.into())));
        }
        let seq = self.j.intent("router", json!({})).map_err(jfail)?;
        if let Err(e) = self.lm.ensure_router().await {
            let _ = self.j.failed(seq, "router", json!({"error": e}));
            return Err(End::State(State::Failed, Some(format!("the local router did not start: {e}"))));
        }
        let paths = |lm: &LocalModels| lm.library_ids(&lm.found());
        let mut ids = paths(&self.lm);
        let id_of = |ids: &[(String, std::path::PathBuf)], t: &std::path::Path| ids.iter().find(|(_, p)| p == t).map(|(i, _)| i.clone());
        let lacks = ready.iter().any(|i| self.p.models[*i].target.as_deref().and_then(|t| id_of(&ids, t)).is_none_or(|id| self.lm.router_row_ref(&id).is_none()));
        if lacks {
            // The router started before the files came: its presets are written again, after the requests in flight.
            self.lm.restart_router().await;
            if let Err(e) = self.lm.wait_for_restart().await {
                let _ = self.j.failed(seq, "router", json!({"error": e}));
                return Err(End::State(State::Waiting, Some(format!("{e}: press Continue when it is idle"))));
            }
            if let Err(e) = self.lm.ensure_router().await {
                let _ = self.j.failed(seq, "router", json!({"error": e}));
                return Err(End::State(State::Failed, Some(format!("the local router did not start: {e}"))));
            }
            ids = paths(&self.lm);
        }
        let mut presets = Vec::new();
        for i in ready {
            let id = self.p.models[i].target.as_deref().and_then(|t| id_of(&ids, t));
            match id.filter(|id| self.lm.router_row_ref(id).is_some()) {
                Some(id) => {
                    presets.push(json!({"model": self.p.models[i].name, "presetId": id}));
                    self.outs[i].preset_id = Some(id);
                }
                None => {
                    let notes = self.lm.router.st.lock().unwrap().skipped.join("; ");
                    self.outs[i].loaded = Some(false);
                    self.outs[i].reason = Some(format!("the router has no preset for it{}", if notes.is_empty() { String::new() } else { format!(": {notes}") }));
                }
            }
        }
        self.j.done(seq, "router", json!({"presets": presets})).map_err(jfail)?;
        Ok(())
    }

    /// The models a reference will point at: ready, with a preset, and a place that can take it.
    fn pointed_at(&self) -> Vec<usize> {
        let mut v: Vec<usize> = self.p.found.iter().filter_map(|(f, row)| row.filter(|i| refusal(f.need, Some(&self.p.models[*i])).is_none())).filter(|i| self.outs[*i].ready && self.outs[*i].preset_id.is_some()).collect();
        v.sort_unstable();
        v.dedup();
        v
    }

    /// Step 5.
    pub async fn load_tests(&mut self) -> Result<(), End> {
        for i in self.pointed_at() {
            if self.cancelled() {
                return Err(End::State(State::Cancelled, None));
            }
            let Some(id) = self.outs[i].preset_id.clone() else { continue };
            let chat = self.p.models[i].chat_template;
            let seq = self.j.intent("load", json!({"model": self.p.models[i].name, "presetId": id})).map_err(jfail)?;
            match load_test(&self.lm, &id, chat).await {
                Ok(()) => {
                    self.outs[i].loaded = Some(true);
                    self.j.done(seq, "load", json!({"loaded": true})).map_err(jfail)?;
                }
                Err(e) => {
                    let why = format!("the router could not run it ({e}); every reference stays on Ollama. An old-format file or a merged projector loads only in Ollama's own server");
                    self.outs[i].loaded = Some(false);
                    self.outs[i].reason = Some(why.clone());
                    self.j.failed(seq, "load", json!({"error": why})).map_err(jfail)?;
                }
            }
        }
        Ok(())
    }
}

/// Load `id`, wait for it, one token of chat when it is a chat model, and let it go unless it was loaded before.
pub(crate) async fn load_test(lm: &std::sync::Arc<LocalModels>, id: &str, chat: bool) -> Result<(), String> {
    let cfg = &lm.migrations.cfg;
    let status = |ms: &[super::super::router_view::ModelState]| ms.iter().find(|m| m.id == id).map(|m| (m.status.clone(), m.exit_code));
    let was_loaded = status(&lm.router_models().await).is_some_and(|(s, _)| s == "loaded");
    if !was_loaded {
        lm.router_load(id).await.map_err(said)?;
        let until = Instant::now() + cfg.load_wait;
        loop {
            match status(&lm.router_models().await) {
                Some((s, _)) if s == "loaded" => break,
                Some((s, code)) if s == "failed" => return Err(format!("it failed to load{}", code.map(|c| format!(", exit code {c}")).unwrap_or_default())),
                _ if Instant::now() >= until => return Err(format!("it did not load in {} s", cfg.load_wait.as_secs())),
                _ => tokio::time::sleep(cfg.poll).await,
            }
        }
    }
    let said_one = if chat { one_token(lm, id, cfg.load_wait).await } else { Ok(()) };
    if !was_loaded {
        let _ = lm.router_unload(id).await;
    }
    said_one
}

/// One chat request of one token to the router.
async fn one_token(lm: &LocalModels, id: &str, limit: Duration) -> Result<(), String> {
    let a = lm.router_access().ok_or("the router stopped")?;
    let client = reqwest::Client::builder().timeout(limit).build().map_err(|e| e.to_string())?;
    let body = json!({"model": id, "messages": [{"role": "user", "content": "Say OK."}], "max_tokens": 1, "stream": false});
    let r = client.post(format!("{}/chat/completions", a.base_url)).bearer_auth(&a.key).json(&body).send().await.map_err(|e| format!("the chat request got no answer: {}", e.without_url()))?;
    if r.status().is_success() {
        return Ok(());
    }
    let code = r.status().as_u16();
    let text = r.text().await.unwrap_or_default();
    let msg = serde_json::from_str::<serde_json::Value>(&text).ok().and_then(|v| v["error"]["message"].as_str().map(str::to_string)).unwrap_or_else(|| text.chars().take(200).collect());
    Err(format!("a chat request was refused ({code}: {msg})"))
}
