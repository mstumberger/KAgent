//! A 402 or 403 that names the limit it hit (usage.md section 15.4): one sentence for the owner and the fallback, the limit for the
//! usage module, and no retry. FIXTURES: from documentation (limits page, 2026-12-04), not recorded.
use super::tests::{request_for, serve, store_at};
use super::*;

#[derive(Default)]
struct Observed(std::sync::Mutex<Vec<crate::usage::Observation>>);
impl UsageSink for Observed {
    fn counted(&self, _p: &str, _m: &str, _s: kagent_core::model::CallSource, _u: &kagent_core::protocol::Usage) {}
    fn observed(&self, _p: &str, o: crate::usage::Observation) {
        self.0.lock().unwrap().push(o);
    }
}

async fn failing(status: &str, source: &str) -> (String, Vec<crate::usage::Observation>, usize) {
    let body = format!(r#"{{"error":{{"code":{},"message":"SECRET-DETAIL","metadata":{{"limit_source":"{source}"}}}}}}"#, &status[..3]);
    let (base, hits) = serve(format!("HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len())).await;
    let dir = tempfile::tempdir().unwrap();
    let sink = Arc::new(Observed::default());
    let client = ProvidersClient::new(store_at(dir.path(), &base)).with_usage(sink.clone());
    let (tx, _rx) = mpsc::unbounded_channel();
    let err = client.complete(request_for("ollama::m"), tx, CancellationToken::new()).await.unwrap_err();
    let seen = sink.0.lock().unwrap().clone();
    (format!("{err:#}"), seen, hits.load(std::sync::atomic::Ordering::SeqCst))
}

#[tokio::test]
async fn a_402_that_names_its_limit_is_a_sentence_and_an_out_limit_without_a_retry() {
    for (status, source, id, want) in [
        ("402 Payment Required", "openrouter_key_limit", "credit", "out of credit on this key"),
        ("402 Payment Required", "openrouter_credits", "account-credits", "credits of the account"),
        ("402 Payment Required", "openrouter_in_flight_budget", "in-flight", "still running"),
        ("403 Forbidden", "openrouter_guardrail_budget", "guardrail", "guardrail budget"),
        ("403 Forbidden", "openrouter_workspace_budget", "workspace", "workspace"),
        ("403 Forbidden", "openrouter_key_limit", "credit", "out of credit on this key"),
    ] {
        let (error, seen, hits) = failing(status, source).await;
        assert!(error.starts_with("OpenRouter: ") && error.contains(want), "{source}: {error}");
        assert!(!error.contains("SECRET-DETAIL"), "the body is not repeated: {error}");
        assert_eq!(hits, 1, "a spent limit is not retried");
        assert_eq!((seen.len(), seen[0].limits.len(), seen[0].limits[0].id.as_str(), seen[0].limits[0].level), (1, 1, id, crate::usage::Level::Out));
    }
}

#[tokio::test]
async fn an_unknown_source_keeps_the_plain_error() {
    let (error, seen, _) = failing("403 Forbidden", "something_new").await;
    assert!(error.starts_with("provider error 403") && seen[0].limits.is_empty(), "{error}");
}
