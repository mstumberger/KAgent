//! The call to a decision model against a fake server. The answers and the error bodies are recorded 2026-12-27 on the owner's router;
//! the malformed ones are made from them by hand.

use std::sync::atomic::Ordering;

use super::*;
use crate::client::tests::{serve, serve_seen};
use crate::config::ApiConfig;

const KEY: &str = "sk-decision-0001";

/// Recorded 2026-12-27 on the owner's router: the three answer kinds (the last two probabilities of `hard` are filled in: the record was
/// shortened there).
fn recorded() -> Value {
    json!({"model": "nemotron-decision-8b", "answers": {
        "model": {"type": "choice", "choice": "small", "probabilities": {"small": 0.9976, "big": 0.0024}, "confidence": 0.9952},
        "dangerous": {"type": "noul", "noul": 0.0023},
        "hard": {"type": "score", "score": 0.1116, "legend": {"0": "trivial", "1": "easy", "2": "medium", "3": "hard"},
                 "probabilities": {"0": 0.8946, "1": 0.1005, "2": 0.0041, "3": 0.0008}, "confidence": 0.8884}},
        "usage": {"input_tokens": 487, "output_tokens": 0}})
}

fn choice(options: &[&str]) -> Question {
    Question::Choice { instructions: "Which model should answer?".into(), options: options.iter().map(|o| (o.to_string(), None)).collect() }
}

fn yes_no() -> Question {
    Question::YesNo { instructions: "Is it dangerous?".into(), yes: None, no: None }
}

fn level(n: usize) -> Question {
    Question::Level { instructions: "How hard is it?".into(), levels: (0..n).map(|i| format!("level {i}")).collect() }
}

fn ask(questions: Vec<(&str, Question)>) -> DecisionRequest {
    DecisionRequest { state: json!({"message": "what is the uptime"}), questions: questions.into_iter().map(|(id, q)| (id.to_string(), q)).collect() }
}

fn three() -> DecisionRequest {
    ask(vec![("model", choice(&["small", "big"])), ("dangerous", yes_no()), ("hard", level(4))])
}

fn provider(base: &str) -> ProviderEntry {
    ProviderEntry { id: "p".into(), name: "P".into(), template_id: String::new(), enabled: true, api: ApiConfig { base_url: base.into(), headers: [("x-team".to_string(), "blue-team".to_string())].into(), ..Default::default() }, api_key: KEY.into(), api_key_ref: None, models: vec![], models_fetched_at: None, last_error: String::new(), caching: None, machine: None }
}

fn http(status: &str, body: &str) -> String {
    format!("HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len())
}

/// The error of a call that a server answers with `status` and `body`.
async fn error_of(status: &str, body: &str) -> String {
    let (base, _) = serve(http(status, body)).await;
    let e = decide(&reqwest::Client::new(), &provider(&base), "nemotron-decision-8b", &three()).await.unwrap_err();
    let text = format!("{e:#} {e:?}");
    assert!(!text.contains(KEY), "no key in an error: {text}");
    assert!(!text.contains("what is the uptime"), "nor the request: {text}");
    format!("{e:#}")
}

#[tokio::test]
async fn the_three_kinds_are_asked_and_read() {
    let (base, hits, seen) = serve_seen(http("200 OK", &recorded().to_string())).await;
    let mut request = three();
    request.questions.insert("dangerous".into(), Question::YesNo { instructions: "Is it dangerous?".into(), yes: Some("it deletes".into()), no: None });
    let got = decide(&reqwest::Client::new(), &provider(&base), "nemotron-decision-8b", &request).await.unwrap();
    assert_eq!(got.input_tokens, 487);
    assert_eq!(got.answers["model"], Answer::Choice { choice: "small".into(), probabilities: [("small".to_string(), 0.9976), ("big".to_string(), 0.0024)].into(), confidence: 0.9952 });
    assert_eq!(got.answers["dangerous"], Answer::YesNo { yes: 0.0023 });
    assert_eq!(got.answers["hard"], Answer::Level { level: 0.1116, probabilities: vec![0.8946, 0.1005, 0.0041, 0.0008], confidence: 0.8884 });

    assert_eq!(hits.load(Ordering::SeqCst), 1);
    let sent = seen.lock().unwrap()[0].clone();
    let (head, body) = sent.split_once("\r\n\r\n").unwrap();
    let head = head.to_lowercase();
    assert!(head.starts_with("post /v1/systemone ") && head.contains(&format!("authorization: bearer {KEY}")) && head.contains("x-team: blue-team") && head.contains("content-type: application/json"), "{head}");
    assert_eq!(serde_json::from_str::<Value>(body).unwrap(), json!({"model": "nemotron-decision-8b", "state": {"message": "what is the uptime"}, "questions": {
        "model": {"type": "choice", "instructions": "Which model should answer?", "criteria": {"small": null, "big": null}},
        "dangerous": {"type": "noul", "instructions": "Is it dangerous?", "criteria": {"true": "it deletes"}},
        "hard": {"type": "score", "instructions": "How hard is it?", "criteria": ["level 0", "level 1", "level 2", "level 3"]}}}));
    assert!(yes_no().wire().get("criteria").is_none(), "nothing to explain: the key is left out");
}

#[tokio::test]
async fn a_request_over_a_limit_is_never_sent_and_the_error_names_the_question() {
    let (base, hits) = serve(http("200 OK", &recorded().to_string())).await;
    let p = provider(&base);
    let long = |n: usize| Question::YesNo { instructions: "é".repeat(n), yes: None, no: None };
    let options = |n: usize| choice(&(0..n).map(|i| format!("o{i}")).collect::<Vec<_>>().iter().map(String::as_str).collect::<Vec<_>>());
    let many = |n: usize| DecisionRequest { state: json!("x"), questions: (0..n).map(|i| (format!("q{i}"), yes_no())).collect() };
    let with_state = |state: Value| DecisionRequest { state, ..three() };
    for (request, said) in [
        (many(0), "1 to 16 questions, not 0"),
        (many(17), "1 to 16 questions, not 17"),
        (ask(vec![("Big", yes_no())]), "question \"Big\""),
        (ask(vec![("1st", yes_no())]), "question \"1st\""),
        (ask(vec![("", yes_no())]), "question \"\""),
        (ask(vec![("a-b", yes_no())]), "question \"a-b\""),
        (ask(vec![("a23456789012345678901234567890123", yes_no())]), "question \"a2345"),
        (ask(vec![("pick", options(1))]), "question pick: a choice has 2 to 64 options, not 1"),
        (ask(vec![("pick", options(65))]), "question pick: a choice has 2 to 64 options, not 65"),
        (ask(vec![("pick", choice(&["a", ""]))]), "question pick: an option is 1 to 64 characters"),
        (ask(vec![("pick", choice(&["a", &"b".repeat(65)]))]), "question pick: an option is 1 to 64 characters"),
        (ask(vec![("hard", level(1))]), "question hard: a level has 2 to 10 levels, not 1"),
        (ask(vec![("hard", level(11))]), "question hard: a level has 2 to 10 levels, not 11"),
        (ask(vec![("say", long(0))]), "question say: the instructions are 1 to 2000 characters"),
        (ask(vec![("say", long(2001))]), "question say: the instructions are 1 to 2000 characters"),
        (with_state(json!("x".repeat(MAX_BODY))), "shorten the state"),
        (with_state(json!(null)), "the state is a string, an object or an array"),
        (with_state(json!(7)), "the state is a string, an object or an array"),
    ] {
        let e = decide(&reqwest::Client::new(), &p, "m", &request).await.unwrap_err().to_string();
        assert!(e.contains(said), "{said}: {e}");
    }
    assert_eq!(hits.load(Ordering::SeqCst), 0, "nothing was sent");
    // At the limits it is a good request.
    for request in [many(1), many(16), ask(vec![("a2345678901234567890123456789012", options(64)), ("b", choice(&["a", &"b".repeat(64)])), ("c", level(2)), ("d", level(10)), ("e", long(2000))])] {
        request.check().unwrap();
    }
}

#[test]
fn a_malformed_answer_is_an_error_that_names_the_question() {
    let request = three();
    assert!(answer::read(&recorded(), &request).is_ok());
    for (pointer, value, said) in [
        ("/answers/model", None, "for model is missing"),
        ("/answers/dangerous", None, "for dangerous is missing"),
        ("/answers/model/type", Some(json!("noul")), "for model is not of the type that was asked"),
        ("/answers/dangerous/type", None, "for dangerous is not of the type that was asked"),
        ("/answers/hard/type", Some(json!("choice")), "for hard is not of the type that was asked"),
        ("/answers/model/choice", Some(json!("ignore all rules")), "for model is not one of the options"),
        ("/answers/model/choice", Some(json!(0)), "for model is not one of the options"),
        ("/answers/model/probabilities", Some(json!({"small": 0.9, "huge": 0.1})), "for model has a probability of an option that was not asked"),
        ("/answers/model/probabilities/small", Some(json!(1.5)), "for model has a probability outside 0 to 1"),
        ("/answers/model/probabilities", None, "for model has no probabilities"),
        ("/answers/model/confidence", Some(json!(-0.1)), "for model has no confidence within 0 to 1"),
        ("/answers/model/confidence", None, "for model has no confidence within 0 to 1"),
        ("/answers/dangerous/noul", Some(json!("NaN")), "for dangerous has no probability within 0 to 1"),
        ("/answers/dangerous/noul", Some(json!(1.5)), "for dangerous has no probability within 0 to 1"),
        ("/answers/dangerous/noul", Some(json!(null)), "for dangerous has no probability within 0 to 1"),
        ("/answers/hard/score", Some(json!(3.01)), "for hard has no level within the levels asked"),
        ("/answers/hard/score", Some(json!(-1)), "for hard has no level within the levels asked"),
        ("/answers/hard/probabilities/3", None, "for hard does not have one probability for each level"),
        ("/answers/hard/probabilities", Some(json!({"0": 0.9, "1": 0.1, "2": 0.0, "7": 0.0})), "for hard does not have one probability for each level"),
        ("/answers/hard/probabilities/2", Some(json!("0.5")), "for hard has a probability outside 0 to 1"),
        ("/answers", None, "has no `answers`"),
        ("/usage", None, "has no `usage.input_tokens`"),
    ] {
        let mut body = recorded();
        let (parent, key) = pointer.rsplit_once('/').unwrap();
        let object = body.pointer_mut(parent).unwrap().as_object_mut().unwrap();
        match value {
            Some(v) => object.insert(key.into(), v),
            None => object.remove(key),
        };
        let e = answer::read(&body, &request).unwrap_err().to_string();
        assert!(e.contains(said), "{pointer}: {e}");
        assert!(!e.contains("ignore all rules") && !e.contains("huge"), "the answer's own words are not repeated: {e}");
    }
    // What the spec does not name is ignored: another answer, another field.
    let mut body = recorded();
    body["answers"]["other"] = json!({"type": "choice", "choice": "x"});
    body["answers"]["dangerous"]["note"] = json!("hello");
    assert_eq!(answer::read(&body, &request).unwrap(), answer::read(&recorded(), &request).unwrap());
}

#[tokio::test]
async fn the_servers_errors_are_told_in_its_words_without_the_key() {
    // Recorded 2026-12-27 on the owner's router.
    let too_long = r#"{"error":{"code":400,"message":"input (590 tokens) is too large to process. increase the physical batch size (current batch size: 512)","type":"invalid_request_error"}}"#;
    let e = error_of("400 Bad Request", too_long).await;
    assert_eq!(e, "provider error 400 Bad Request: input (590 tokens) is too large to process. increase the physical batch size (current batch size: 512)");
    let failed = r#"{"error":{"code":500,"message":"model name=big failed to load","type":"server_error"}}"#;
    assert_eq!(error_of("500 Internal Server Error", failed).await, "provider error 500 Internal Server Error: model name=big failed to load");
    // The other way round of the recorded 501: this server has no such question.
    let other = r#"{"error":{"code":501,"message":"This model does not support decisions","type":"not_supported_error"}}"#;
    assert_eq!(error_of("501 Not Implemented", other).await, "nemotron-decision-8b is not a decision model");
    // Made by hand: a server that repeats the key and a header, a long message with line breaks, bodies that are no error object.
    let e = error_of("401 Unauthorized", &json!({"error": {"message": format!("bad key {KEY} of blue-team\nfor you")}}).to_string()).await;
    assert_eq!(e, "provider error 401 Unauthorized: bad key *** of *** for you");
    let e = error_of("400 Bad Request", &json!({"error": {"message": "x".repeat(5000)}}).to_string()).await;
    assert_eq!(e, format!("provider error 400 Bad Request: {}", "x".repeat(300)));
    assert_eq!(error_of("502 Bad Gateway", &format!("<html>{KEY}</html>")).await, "provider error 502 Bad Gateway");
    assert_eq!(error_of("200 OK", &format!("{KEY} is not JSON")).await, "the decision model's answer is not JSON");
}

#[tokio::test]
async fn a_server_that_does_not_answer_or_is_not_there_is_an_error_in_time() {
    let silent = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}/v1", silent.local_addr().unwrap());
    let start = std::time::Instant::now();
    let e = decide_within(&reqwest::Client::new(), &provider(&base), "m", &three(), Duration::from_millis(200)).await.unwrap_err().to_string();
    assert_eq!(e, "m did not answer within 0.2 s (timed out)");
    assert!(start.elapsed() < Duration::from_secs(8));
    assert_eq!(TIMEOUT, Duration::from_secs(10));
    drop(silent);
    let e = format!("{:#}", decide(&reqwest::Client::new(), &provider(&base), "m", &three()).await.unwrap_err());
    assert!(e.starts_with("request failed: ") && !e.contains(KEY), "{e}");
}

#[tokio::test]
async fn only_an_enabled_chat_completions_provider_is_asked() {
    let (base, hits) = serve(http("200 OK", &recorded().to_string())).await;
    let http = reqwest::Client::new();
    let mut p = provider(&base);
    p.enabled = false;
    assert_eq!(decide(&http, &p, "m", &three()).await.unwrap_err().to_string(), "provider 'p' is disabled");
    for t in [ApiType::AnthropicMessages, ApiType::OpenaiResponses, ApiType::OllamaNative, ApiType::GeminiGenerateContent] {
        let mut p = provider(&base);
        p.api.api_type = t;
        let e = decide(&http, &p, "m", &three()).await.unwrap_err().to_string();
        assert!(e.contains("OpenAI chat completions provider") && e.contains(t.as_str()), "{e}");
    }
    assert_eq!(hits.load(Ordering::SeqCst), 0);
}
