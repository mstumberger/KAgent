//! What the page sees of the router, and the owner's Load and Unload (local-models.md section 13.7). Reading never starts the router
//! and never wakes a model: only `GET /models` is read, which the router does not count as activity.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use serde_json::{json, Value};

use super::pull::{Outcome, Refusal};
use super::router::RState;
use super::router_proc::NOT_INSTALLED;
use super::router_binary::Binary;
use super::LocalModels;

/// A model of the router as the page shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelState {
    pub id: String,
    pub path: Option<PathBuf>,
    /// `loaded`, `sleeping`, `loading`, `unloaded`, `failed` (an unloaded row that says `failed: true`), or what the router said.
    pub status: String,
    pub exit_code: Option<i64>,
}

impl ModelState {
    fn json(&self) -> Value {
        json!({"id": self.id, "path": self.path, "status": self.status, "failed": self.status == "failed", "exitCode": self.exit_code})
    }
}

/// The models of a `GET /models` answer.
pub fn parse_models(list: &Value, paths: &[(String, PathBuf)]) -> Vec<ModelState> {
    let Some(data) = list["data"].as_array() else { return Vec::new() };
    data.iter()
        .filter_map(|m| {
            let id = m["id"].as_str()?.to_string();
            let s = &m["status"];
            let mut status = s["value"].as_str().unwrap_or("unknown").to_string();
            if status == "unloaded" && s["failed"] == true {
                status = "failed".into();
            }
            let path = paths.iter().find(|(i, _)| *i == id).map(|(_, p)| p.clone()).or_else(|| m["path"].as_str().map(PathBuf::from));
            Some(ModelState { id, path, status, exit_code: s["exit_code"].as_i64() })
        })
        .collect()
}

fn http() -> reqwest::Client {
    reqwest::Client::builder().timeout(Duration::from_secs(10)).build().unwrap_or_default()
}

/// The message of a router's error body.
fn message(body: &str) -> String {
    serde_json::from_str::<Value>(body).ok().and_then(|v| v["error"]["message"].as_str().map(str::to_string)).unwrap_or_else(|| body.chars().take(300).collect())
}

impl LocalModels {
    /// The ids and paths the router has (its last presets), else those the library would give.
    fn known_ids(&self) -> Vec<(String, PathBuf)> {
        let rows = self.router.st.lock().unwrap().rows.clone();
        if rows.is_empty() {
            self.library_ids(&self.found())
        } else {
            rows.into_iter().map(|r| (r.id, r.path)).collect()
        }
    }

    /// Every model of the router with its status: from the router while it runs, else `unloaded`.
    pub async fn router_models(&self) -> Vec<ModelState> {
        let ids = self.known_ids();
        if let Some(a) = self.router_access() {
            let root = kagent_providers::router::root_of(&a.base_url);
            let answer = http().get(format!("{root}/models")).bearer_auth(&a.key).send().await;
            if let Ok(list) = async { answer?.error_for_status()?.json::<Value>().await }.await {
                return parse_models(&list, &ids);
            }
        }
        ids.into_iter().map(|(id, path)| ModelState { id, path: Some(path), status: "unloaded".into(), exit_code: None }).collect()
    }

    /// `GET /api/local-models/router`, and `runtimes.llamaServer.router`.
    pub async fn router_view(&self) -> Value {
        let (mut state, port, error, restarts, skipped) = {
            let st = self.router.st.lock().unwrap();
            (st.state, st.proc.as_ref().map(|p| p.port), st.error.clone(), st.crashes.len(), st.skipped.clone())
        };
        let mut error = error;
        match self.llama_lookup() {
            Binary::Found(_) => {}
            // A router started before the binary was refused (or removed) still runs: its state stays, the reason is shown.
            Binary::Missing if port.is_none() => state = RState::NotInstalled,
            Binary::Missing => {}
            Binary::Refused { why, .. } => {
                if port.is_none() {
                    state = RState::Failed;
                }
                error = Some(why);
            }
        }
        let models: Vec<Value> = self.router_models().await.iter().map(ModelState::json).collect();
        json!({"state": state, "port": port, "error": error, "restarts": restarts, "skipped": skipped, "models": models})
    }

    /// `runtimes.llamaServer` of `GET /api/local-models`.
    pub async fn llama_info(&self) -> Value {
        let lookup = self.llama_lookup();
        let found = matches!(lookup, Binary::Found(_));
        // The setup's read-only fields (section 13F.8) and the owner's own server (13.1a).
        let fields = self.setup_fields(found).await;
        let mut info = match lookup {
            Binary::Found(bin) => {
                let have = super::llama_args::probe(&self.llama_help(&bin).await);
                let missing: Vec<&str> = super::llama_args::Opt::ALL.iter().filter(|o| !have.iter().any(|(h, _)| h == *o)).map(|o| o.names()[0]).collect();
                let options: Vec<&str> = have.iter().map(|(_, n)| *n).collect();
                json!({"installed": true, "path": bin, "source": self.llama_source(&bin), "options": options, "missing": missing, "hint": null, "router": self.router_view().await})
            }
            // Refused: the page shows the path and the plain reason.
            Binary::Refused { path, why } => json!({"installed": false, "path": path, "source": null, "options": [], "missing": [], "hint": why, "router": self.router_view().await}),
            Binary::Missing => json!({"installed": false, "path": null, "source": null, "options": [], "missing": [], "hint": super::runtime::yours::missing_hint(&fields["yours"]), "router": self.router_view().await}),
        };
        if let Value::Object(m) = &mut info {
            m.extend(fields);
        }
        info
    }

    /// `POST /api/local-models/router/load {model}`: the router is started when needed, then asked to load the preset.
    pub async fn router_load(self: &Arc<Self>, model: &str) -> Outcome<()> {
        if !self.known_ids().iter().any(|(id, _)| id == model) {
            return Err(Refusal::Missing(format!("{model} is not a model of the library")));
        }
        match self.llama_lookup() {
            Binary::Found(_) => {}
            Binary::Refused { why, .. } => return Err(Refusal::Conflict(why)),
            Binary::Missing => return Err(Refusal::Conflict(NOT_INSTALLED.into())),
        }
        // In flight while it loads: a restart for changed presets waits for it.
        let _flight = self.router_flight().await.map_err(Refusal::Upstream)?;
        let a = self.ensure_router().await.map_err(Refusal::Upstream)?;
        // Only a preset of the router that runs now (models-folder.md section 3).
        self.router_admits(model).map_err(Refusal::Missing)?;
        let root = kagent_providers::router::root_of(&a.base_url);
        let r = http().post(format!("{root}/models/load")).bearer_auth(&a.key).json(&json!({"model": model})).send().await.map_err(|e| Refusal::Upstream(format!("the router did not answer: {e}")))?;
        let status = r.status();
        if !status.is_success() {
            let body = r.text().await.unwrap_or_default();
            return Err(if status.as_u16() == 404 { Refusal::Missing(message(&body)) } else { Refusal::Upstream(format!("the router answered {}: {}", status.as_u16(), message(&body))) });
        }
        self.emit_pulls();
        Ok(())
    }

    /// `POST /api/local-models/router/unload {model}`: the answer comes once the model's process ended (`?wait=1`).
    pub async fn router_unload(&self, model: &str) -> Outcome<()> {
        let a = self.router_access().ok_or_else(|| Refusal::Conflict("the router is not running".into()))?;
        self.router_admits(model).map_err(Refusal::Missing)?;
        let root = kagent_providers::router::root_of(&a.base_url);
        let r = http().post(format!("{root}/models/unload?wait=1")).bearer_auth(&a.key).json(&json!({"model": model})).send().await.map_err(|e| Refusal::Upstream(format!("the router did not answer: {e}")))?;
        let status = r.status();
        if !status.is_success() {
            let body = r.text().await.unwrap_or_default();
            return Err(if status.as_u16() == 400 { Refusal::Conflict(message(&body)) } else { Refusal::Upstream(format!("the router answered {}: {}", status.as_u16(), message(&body))) });
        }
        self.emit_pulls();
        Ok(())
    }

    /// The preset of a file of the library, for its row: `{id, status, failed, exitCode}`.
    pub(crate) fn router_row(models: &[ModelState], path: &std::path::Path) -> Value {
        models.iter().find(|m| m.path.as_deref() == Some(path)).map(|m| json!({"id": m.id, "status": m.status, "failed": m.status == "failed", "exitCode": m.exit_code})).unwrap_or(Value::Null)
    }

    /// The preset id of a file, when the router has one for it.
    pub(crate) fn preset_of(&self, path: &str) -> Option<String> {
        self.known_ids().into_iter().find(|(_, p)| p.to_string_lossy() == path).map(|(id, _)| id)
    }

    /// The file of a preset id.
    pub(crate) fn path_of_preset(&self, id: &str) -> Option<String> {
        self.known_ids().into_iter().find(|(i, _)| i == id).map(|(_, p)| p.to_string_lossy().into_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_models_answer_is_read_with_a_failed_row_as_failed() {
        // FROM the observed answers (plans/facts-llama-router-observed.md Q2, Q5, Q9), trimmed to the fields read.
        let list = json!({"data": [
            {"id": "a", "path": "/m/a.gguf", "status": {"value": "loaded"}},
            {"id": "b", "status": {"value": "unloaded", "failed": true, "exit_code": 1}},
            {"id": "c", "status": {"value": "sleeping"}},
            {"id": "d", "status": {"value": "loading"}}
        ]});
        let m = parse_models(&list, &[("b".into(), PathBuf::from("/m/b.gguf"))]);
        let s: Vec<(&str, &str)> = m.iter().map(|x| (x.id.as_str(), x.status.as_str())).collect();
        assert_eq!(s, vec![("a", "loaded"), ("b", "failed"), ("c", "sleeping"), ("d", "loading")]);
        assert_eq!((m[1].exit_code, m[1].path.clone()), (Some(1), Some(PathBuf::from("/m/b.gguf"))));
        assert_eq!(m[0].path, Some(PathBuf::from("/m/a.gguf")));
        assert!(parse_models(&json!({}), &[]).is_empty());
    }
}
