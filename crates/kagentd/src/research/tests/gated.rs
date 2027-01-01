//! research.md section 10, gated: how often a real local model copies a quote that is really on the page. Three saved pages, no network but
//! the local Ollama. `KAGENT_IT=1 cargo test -p kagentd research_quotes_gated -- --nocapture`; `KAGENT_RESEARCH_MODEL` names another of
//! its models. Under half found, research with such a model is of no use.

use kagent_core::research::report::Gathered;
use kagent_core::research::{run, Found, Job, Page, Progress, Tools, Web};
use kagent_providers::config::{ModelConfigPatch, ModelEntry};
use kagent_providers::ProvidersClient;

use super::*;
use crate::web::fake::SAVED;

/// One for each page of `SAVED`.
const QUESTIONS: [&str; 3] = [
    "Which Linux kernel versions are the latest stable and longterm releases?",
    "What does this article report, and who is named in it?",
    "What does ripgrep do by default with ignored and binary files?",
];

struct Saved(usize);

#[async_trait]
impl Web for Saved {
    async fn search(&self, _: &str) -> Result<Vec<Found>, String> {
        Ok(vec![Found { title: "page".into(), url: SAVED[self.0].0.into() }])
    }
    async fn page(&self, url: &str, _: &SiteRules) -> Result<Page, String> {
        let page = crate::web::html::to_text(SAVED[self.0].1, &reqwest::Url::parse(url).unwrap());
        Ok(Page { url: url.into(), title: page.title, text: page.text })
    }
}

#[tokio::test]
async fn research_quotes_gated() {
    if std::env::var("KAGENT_IT").as_deref() != Ok("1") {
        eprintln!("skipped: KAGENT_IT=1 runs it against the local Ollama");
        return;
    }
    let id = std::env::var("KAGENT_RESEARCH_MODEL").unwrap_or_else(|_| "qwen2.5:7b-instruct".into());
    let dir = tempfile::tempdir().unwrap();
    let store = Arc::new(ProviderStore::load(dir.path().join("providers.json"), ProviderStore::builtin_catalog().unwrap(), &[]).unwrap());
    if store.provider("ollama").is_none() {
        store.add_from_template("ollama", None, None, None, Default::default(), None).unwrap();
    }
    let entry = ModelEntry { config: ModelConfigPatch { context_window: Some(16_384), max_output_tokens: Some(2_048), ..Default::default() }, ..crate::project_rules::tests::row(&id) };
    store.update("ollama", |p| p.models = vec![entry]).unwrap();
    let model = format!("ollama::{id}");
    let models = Models { main: model.clone(), reader: model, at_once: 1, page_chars: 36_000, main_thinks: false, reader_thinks: false };
    let (mut kept, mut lost) = (0, 0);
    for (n, ((url, _), question)) in SAVED.iter().zip(QUESTIONS).enumerate() {
        let found: Arc<Mutex<Gathered>> = Arc::default();
        let seen = found.clone();
        let tools = Tools {
            model: Arc::new(ProvidersClient::new(store.clone())),
            web: Arc::new(Saved(n)),
            spend: None,
            redact: Arc::new(str::to_string),
            progress: Arc::new(|_: &Progress| {}),
            found: Arc::new(move |g: &Gathered| *seen.lock().unwrap() = g.clone()),
        };
        let job = Job { question: question.into(), depth: Depth::Quick, sites: SiteRules::default(), max_cost: None, conversation: "s".into() };
        let started = std::time::Instant::now();
        let outcome = run(&job, &models, &tools, &Stops::default()).await;
        let g = found.lock().unwrap().clone();
        eprintln!("{url}: {} quotes on the page, {} not, {} findings, {:?}", g.claims.len(), g.lost_quotes, outcome.report.map_or(0, |r| r.findings.len()), started.elapsed());
        (kept, lost) = (kept + g.claims.len(), lost + g.lost_quotes);
    }
    eprintln!("gated total: {kept} of {} quotes are on their page", kept + lost);
    assert!(kept > 0 && kept >= lost, "under half of the quotes are real");
}
