//! What the page reads (training.md section 14): the runs, and one run in full.

use serde_json::{json, Value};

use super::store::Store;
use super::types::State;
use super::Training;

impl Training {
    /// `GET /api/training`: what the page needs before any run is open.
    pub async fn overview(&self) -> Value {
        let cfg = self.settings.read().unwrap().training_config();
        let env = self.validator_env().await;
        let (loaded, vram, now) = (self.host.loaded().await, self.host.vram().await, self.host.now());
        let card = vram.map(|(total, free)| kagent_core::platform::gpu::Gpu { name: "card".into(), vram_total_mb: total, vram_free_mb: free, source: "probe".into() });
        json!({
            "settings": cfg,
            "validator": {
                "available": env.unavailable().is_none(),
                "sandbox": env.probe,
                "cargo": env.toolchain.as_ref().ok().map(|t| json!({"path": t.cargo, "clippy": t.has_clippy})),
                "cargoMissing": env.toolchain.as_ref().err(),
                "requireClippy": env.require_clippy,
            },
            "window": {"from": cfg.window_from, "to": cfg.window_to},
            "taxonomy": super::taxonomy::shipped("rust").map(|t| t.summary()),
            "students": super::students::view(card.as_ref()),
            "env": self.env_view(),
            "card": {"loaded": loaded, "vramTotalMb": vram.map(|v| v.0), "vramFreeMb": vram.map(|v| v.1), "now": now, "inWindow": super::card::in_window(now, &cfg.window_from, &cfg.window_to)},
            "runs": self.summaries(),
            "going": self.live_id(),
        })
    }

    /// One line per run for the list, newest first.
    pub fn summaries(&self) -> Vec<Value> {
        let mut ids = self.store.ids();
        ids.reverse();
        ids.iter().filter_map(|id| self.summary(id)).collect()
    }

    fn summary(&self, id: &str) -> Option<Value> {
        let s = self.state(id)?;
        let c = self.store.config(id)?;
        Some(json!({
            "id": id, "name": c.name, "version": s.version, "label": format!("{}-v{}", c.name, s.version), "state": s.state, "stage": s.stage, "pause": s.pause,
            "error": s.error, "teacher": c.teacher, "student": c.student, "tryPipeline": c.try_pipeline, "counts": s.counts, "spend": s.spend,
            "createdAt": s.created_at, "updatedAt": s.updated_at, "model": s.model, "going": self.live_id().as_deref() == Some(id),
        }))
    }

    /// `GET /runs/<id>`: the run in full.
    pub fn run_view(&self, id: &str) -> Option<Value> {
        let s: State = self.state(id)?;
        let config = self.store.config(id)?;
        let mut v = self.summary(id)?;
        let loss: Vec<Value> = self.store.read_lines(id, "loss.jsonl");
        let eval: Value = std::fs::read_to_string(self.store.file(id, "eval.json")).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or(Value::Null);
        v["config"] = json!(config);
        v["train"] = json!(s.train);
        v["loss"] = json!(loss);
        v["eval"] = eval;
        v["log"] = json!(self.store.log_tail(id, 40));
        v["files"] = json!(self.files_of(id));
        v["topRejections"] = json!(top(&s.counts.rejections, 10));
        v["topDropped"] = json!(top(&s.counts.dropped, 10));
        v["sources"] = std::fs::read_to_string(self.store.file(id, "sources.json")).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or(Value::Null);
        Some(v)
    }

    /// The files of a run's folder with their sizes (names only, never a path outside the folder).
    fn files_of(&self, id: &str) -> Vec<Value> {
        let mut out: Vec<Value> = std::fs::read_dir(self.store.run_dir(id)).into_iter().flatten().flatten().filter_map(|e| {
            let m = e.metadata().ok()?;
            Some(json!({"name": e.file_name().to_string_lossy(), "bytes": m.len(), "dir": m.is_dir()}))
        }).collect();
        out.sort_by_key(|v| v["name"].as_str().unwrap_or("").to_string());
        out
    }

    /// The valid id of a path segment, or none.
    pub fn id_ok(id: &str) -> bool {
        Store::valid_id(id)
    }
}

/// The `n` largest entries of a count map, as `{reason, count}`.
fn top(map: &std::collections::BTreeMap<String, u32>, n: usize) -> Vec<Value> {
    let mut v: Vec<(&String, &u32)> = map.iter().collect();
    v.sort_by(|a, b| b.1.cmp(a.1).then(a.0.cmp(b.0)));
    v.into_iter().take(n).map(|(k, c)| json!({"reason": k, "count": c})).collect()
}
