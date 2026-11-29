//! The bases that can be trained (training.md section 8): a shipped list with the memory each needs at 4 bit, filtered by the card.

use kagent_core::platform::gpu::Gpu;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

const SHIPPED: &str = include_str!("data/students.json");

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Student {
    pub id: String,
    pub name: String,
    /// The repository the trainer loads (4 bit).
    pub hf: String,
    /// The tag the base has in the local runtime: the evaluation asks it, so it must be installed there.
    pub ollama: String,
    pub params: String,
    pub need_mb: u64,
    pub download_gb: f64,
    pub gguf_gb: f64,
    /// The chat template family: it says where the assistant's turn starts, for the loss.
    pub template: String,
    pub tiny: bool,
    pub note: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct File {
    #[allow(dead_code)] // the shape of the file
    schema_version: u32,
    students: Vec<Student>,
}

pub fn shipped() -> Vec<Student> {
    serde_json::from_str::<File>(SHIPPED).map(|f| f.students).unwrap_or_default()
}

pub fn find(id: &str) -> Option<Student> {
    shipped().into_iter().find(|s| s.id == id)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Fit {
    Fits,
    Tight,
    TooBig,
    NoCard,
}

/// `fits` up to 80 % of the card's memory, `tight` up to all of it, else `tooBig`.
pub fn fit(need_mb: u64, total_mb: Option<u64>) -> Fit {
    match total_mb {
        None => Fit::NoCard,
        Some(t) if need_mb * 10 <= t * 8 => Fit::Fits,
        Some(t) if need_mb <= t => Fit::Tight,
        Some(_) => Fit::TooBig,
    }
}

/// The list for the page: each base with its fit; `offered` is false for those that cannot be trained here.
pub fn view(gpu: Option<&Gpu>) -> Vec<Value> {
    let total = gpu.map(|g| g.vram_total_mb);
    shipped()
        .into_iter()
        .map(|s| {
            let f = fit(s.need_mb, total);
            let note = match f {
                Fit::Tight => format!("tight on {} GB: nothing else may use the card", (total.unwrap_or(0) + 512) / 1024),
                Fit::TooBig => format!("needs about {} MB, the card has {} MB", s.need_mb, total.unwrap_or(0)),
                Fit::NoCard => "no graphics card was found".to_string(),
                Fit::Fits => String::new(),
            };
            json!({"student": s, "fit": f, "offered": matches!(f, Fit::Fits | Fit::Tight), "fitNote": note})
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn card(mb: u64) -> Gpu {
        Gpu { name: "x".into(), vram_total_mb: mb, vram_free_mb: mb, source: "test".into() }
    }

    #[test]
    fn the_shipped_list_loads_and_the_14b_is_tight_on_12_gb() {
        let all = shipped();
        assert_eq!(all.len(), 5);
        assert!(all.iter().filter(|s| s.tiny).count() == 1 && all.iter().all(|s| ["chatml", "llama3"].contains(&s.template.as_str())));
        let ids: std::collections::HashSet<&str> = all.iter().map(|s| s.id.as_str()).collect();
        assert_eq!(ids.len(), 5);
        let v = view(Some(&card(12288)));
        let by = |id: &str| v.iter().find(|x| x["student"]["id"] == id).unwrap().clone();
        assert_eq!(by("qwen2.5-coder-7b")["fit"], "fits");
        assert_eq!(by("qwen2.5-coder-14b")["fit"], "tight");
        assert!(by("qwen2.5-coder-14b")["fitNote"].as_str().unwrap().contains("tight on 12 GB"));
        assert!(v.iter().all(|x| x["offered"] == true));
    }

    #[test]
    fn a_smaller_card_loses_the_big_bases_and_no_card_loses_all() {
        let v = view(Some(&card(8192)));
        let offered: Vec<&str> = v.iter().filter(|x| x["offered"] == true).map(|x| x["student"]["id"].as_str().unwrap()).collect();
        assert_eq!(offered, ["qwen2.5-coder-1.5b", "qwen2.5-coder-7b"], "{offered:?}");
        assert!(view(None).iter().all(|x| x["offered"] == false && x["fit"] == "noCard"));
        assert_eq!(fit(8000, Some(10000)), Fit::Fits);
        assert_eq!(fit(9000, Some(10000)), Fit::Tight);
    }
}
