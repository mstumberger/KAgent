//! Which installed model reads screenshots (screen-watch.md section 2, step 3): the
//! recommendation of the list, and what Ollama has of it.

use super::fit::{self, Job};
use super::{ollama, LocalModels};

impl LocalModels {
    /// The installed models of the shipped list that read images, the recommended one first (else the
    /// largest first), and the id the list recommends for this machine (installed or not). Ollama
    /// not reachable: nothing is installed.
    pub async fn vision_picks(&self) -> (Vec<String>, Option<String>) {
        let machine = self.machine().await;
        let (gpu, ram) = (machine.largest(), machine.ram_total_mb);
        let fits: Vec<_> = self.list.iter().map(|e| fit::fit(e.vram_mb, gpu.as_ref(), ram)).collect();
        let language = self.settings.read().unwrap().persona.language.clone();
        let recommended = fit::recommend(&self.list, &fits, &language).get(&Job::Vision).cloned();
        let installed = ollama::tags(&self.base()).await.unwrap_or_default();
        let mut have: Vec<(&super::fit::Entry, String)> = self
            .list
            .iter()
            .filter(|e| e.has(Job::Vision) && e.downloadable())
            .filter_map(|e| installed.iter().find(|i| ollama::same_id(&e.id, &i.id)).map(|i| (e, i.id.clone())))
            .collect();
        have.sort_by(|(a, _), (b, _)| (Some(&b.id) == recommended.as_ref()).cmp(&(Some(&a.id) == recommended.as_ref())).then(b.size_mb.cmp(&a.size_mb)));
        (have.into_iter().map(|(_, id)| id).collect(), recommended)
    }
}

impl LocalModels {
    /// The installed model that reads headlines (markets.md section 6): a `chat` model of the shipped list, the smallest first (light and quick),
    /// else any installed model that is not an embedding model. `None`: Ollama is not reachable or nothing is installed. `(base, id)`.
    pub async fn text_pick(&self) -> Option<(String, String)> {
        let base = self.base();
        let installed = ollama::tags(&base).await.ok()?;
        let mut listed: Vec<(&super::fit::Entry, String)> = self
            .list
            .iter()
            .filter(|e| e.has(Job::Chat) && e.downloadable())
            .filter_map(|e| installed.iter().find(|i| ollama::same_id(&e.id, &i.id)).map(|i| (e, i.id.clone())))
            .collect();
        listed.sort_by_key(|(e, _)| e.size_mb);
        if let Some((_, id)) = listed.into_iter().next() {
            return Some((base, id));
        }
        installed.into_iter().find(|i| !i.id.to_lowercase().contains("embed")).map(|i| (base, i.id))
    }
}

impl LocalModels {
    /// An enabled row of KAgent's router provider with `role` and without the `embedding` role, whose preset is still a file of the
    /// library: its model ref. `largest`: the largest file first, else the smallest (local-models.md sections 13C.2 and 13C.3). The rows
    /// exist after the router's first start.
    pub fn router_pick(&self, role: &str, largest: bool) -> Option<String> {
        let p = self.providers.kagent_router().filter(|p| p.enabled)?;
        let mut rows: Vec<(u64, String)> = p
            .models
            .iter()
            .filter(|m| m.enabled && m.roles.iter().any(|r| r == role) && !m.roles.iter().any(|r| r == "embedding"))
            // A vision row must read images now: a stale role without its projector is never picked.
            .filter(|m| role != "vision" || m.config.supports_image == Some(true))
            .filter_map(|m| self.path_of_preset(&m.id).map(|path| (std::fs::metadata(path).map(|x| x.len()).unwrap_or(0), m.id.clone())))
            .collect();
        rows.sort();
        if largest {
            rows.reverse();
        }
        rows.first().map(|(_, id)| format!("{}::{id}", p.id))
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{gpu, rig};

    #[tokio::test]
    async fn the_recommended_installed_vision_model_comes_first() {
        let r = rig(gpu(12288, 10000), 64000).await;
        r.ollama.install("qwen2.5:7b-instruct", 4000 * super::super::tests::MB);
        r.ollama.install("gemma3:12b", 8000 * super::super::tests::MB);
        r.ollama.install("gemma3:4b", 3000 * super::super::tests::MB);
        let (installed, recommended) = r.lm.vision_picks().await;
        assert!(!installed.contains(&"qwen2.5:7b-instruct".to_string()), "a chat model does not read images: {installed:?}");
        assert_eq!(installed.first(), recommended.as_ref(), "the recommendation first: {installed:?} {recommended:?}");
        assert_eq!(installed.len(), 2);
    }

    #[tokio::test]
    async fn nothing_installed_is_an_empty_list_and_still_a_recommendation() {
        let r = rig(gpu(12288, 10000), 64000).await;
        let (installed, recommended) = r.lm.vision_picks().await;
        assert!(installed.is_empty());
        assert!(recommended.is_some());
    }

    #[tokio::test]
    async fn the_smallest_installed_chat_model_reads_headlines_and_an_embedding_model_does_not() {
        let r = rig(gpu(12288, 10000), 64000).await;
        assert_eq!(r.lm.text_pick().await, None, "nothing installed");
        r.ollama.install("nomic-embed-text", 300 * super::super::tests::MB);
        assert_eq!(r.lm.text_pick().await, None, "an embedding model is no reader of headlines");
        r.ollama.install("qwen2.5:14b-instruct", 9000 * super::super::tests::MB);
        r.ollama.install("qwen2.5:7b-instruct", 4000 * super::super::tests::MB);
        assert_eq!(r.lm.text_pick().await.map(|(_, id)| id), Some("qwen2.5:7b-instruct".to_string()));
    }
}
