//! The Interactions adapter against a fake server on loopback. Every answer is a fixture FROM DOCUMENTATION, NOT RECORDED
//! (`tests/fixtures/gemini-interactions/`); no request goes to Google and no real key is used.

use std::sync::{Arc, Mutex};

use base64::Engine;
use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use super::gemini::{create_body, interactions_base, is_gemini_host};
use super::*;

const KEY: &str = "AIzaFAKE-test-key-0123456789";

fn fixture(name: &str) -> String {
    std::fs::read_to_string(format!("{}/tests/fixtures/gemini-interactions/{name}", env!("CARGO_MANIFEST_DIR"))).unwrap()
}

#[derive(Debug, Clone)]
struct Seen {
    method: String,
    path: String,
    head: String,
    body: String,
}

/// One scripted answer: the status line, extra headers and the body.
type Answer = (String, String, Vec<u8>);
/// `(method, path)` and what the fake answers to it.
type Script = Vec<((String, String), Answer)>;

#[derive(Clone, Default)]
struct Fake {
    seen: Arc<Mutex<Vec<Seen>>>,
    /// `(method, path)` to the answer; anything else is a 404.
    script: Arc<Mutex<Script>>,
}

impl Fake {
    fn answer(&self, method: &str, path: &str, status: &str, body: impl Into<Vec<u8>>) {
        self.answer_with(method, path, status, "", body);
    }

    fn answer_with(&self, method: &str, path: &str, status: &str, headers: &str, body: impl Into<Vec<u8>>) {
        let mut s = self.script.lock().unwrap();
        s.retain(|(k, _)| k != &(method.to_string(), path.to_string()));
        s.push(((method.into(), path.into()), (status.into(), headers.into(), body.into())));
    }

    fn seen(&self) -> Vec<Seen> {
        self.seen.lock().unwrap().clone()
    }

    /// Starts on loopback and answers until the test ends. The address is `http://127.0.0.1:<port>/v1beta/openai`, like the template's.
    async fn start(&self) -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let me = self.clone();
        tokio::spawn(async move {
            while let Ok((mut s, _)) = listener.accept().await {
                let me = me.clone();
                tokio::spawn(async move {
                    let mut got = Vec::new();
                    let mut buf = [0u8; 8192];
                    let (head, body) = loop {
                        let Ok(n) = s.read(&mut buf).await else { return };
                        if n == 0 {
                            return;
                        }
                        got.extend_from_slice(&buf[..n]);
                        let text = String::from_utf8_lossy(&got).to_string();
                        if let Some(end) = text.find("\r\n\r\n") {
                            let len = text[..end].lines().find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length:").and_then(|v| v.trim().parse::<usize>().ok())).unwrap_or(0);
                            if got.len() >= end + 4 + len {
                                break (text[..end].to_string(), String::from_utf8_lossy(&got[end + 4..end + 4 + len]).to_string());
                            }
                        }
                    };
                    let first = head.lines().next().unwrap_or("").to_string();
                    let mut parts = first.split(' ');
                    let (method, path) = (parts.next().unwrap_or("").to_string(), parts.next().unwrap_or("").to_string());
                    me.seen.lock().unwrap().push(Seen { method: method.clone(), path: path.clone(), head: head.clone(), body });
                    let answer = me.script.lock().unwrap().iter().find(|(k, _)| k.0 == method && k.1 == path).map(|(_, a)| a.clone());
                    let (status, headers, body) = answer.unwrap_or(("404 Not Found".into(), String::new(), br#"{"error":{"code":404,"message":"not found","status":"NOT_FOUND"}}"#.to_vec()));
                    let head = format!("HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n{headers}Connection: close\r\n\r\n", body.len());
                    let _ = s.write_all(head.as_bytes()).await;
                    let _ = s.write_all(&body).await;
                });
            }
        });
        format!("http://{addr}/v1beta/openai")
    }
}

fn client() -> reqwest::Client {
    reqwest::Client::builder().redirect(reqwest::redirect::Policy::none()).build().unwrap()
}

fn sink(dir: &std::path::Path, decoded: u64, body: u64) -> Sink {
    Sink { dir: dir.to_path_buf(), stem: "mj_1a2b3c4d".into(), max_decoded: decoded, max_body: body, gate: None }
}

fn video(prompt: &str) -> JobRequest {
    JobRequest { kind: JobKind::Video, model: "gemini-omni-1.2-flash".into(), prompt: prompt.into(), seconds: Some(10), aspect: Some("9:16".into()), image: None, background: true }
}

fn files_in(dir: &std::path::Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir).map(|d| d.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect()).unwrap_or_default();
    names.sort();
    names
}

const ID: &str = "v1_ChdpbnRlcmFjdGlvbi0xMjM0NTY";

#[test]
fn the_base_drops_the_openai_path_and_only_googles_host_is_gemini() {
    assert_eq!(interactions_base("https://generativelanguage.googleapis.com/v1beta/openai/"), "https://generativelanguage.googleapis.com/v1beta");
    assert_eq!(interactions_base("https://generativelanguage.googleapis.com/v1beta"), "https://generativelanguage.googleapis.com/v1beta");
    assert!(is_gemini_host("https://generativelanguage.googleapis.com/v1beta/openai"));
    for other in ["https://generativelanguage.googleapis.com.evil.example/v1beta", "http://127.0.0.1:8080/v1beta", "https://api.openai.com/v1", "nonsense"] {
        assert!(!is_gemini_host(other), "{other}");
    }
}

#[test]
fn the_create_body_asks_for_720p_in_the_background_and_music_leaves_the_format_out() {
    assert_eq!(
        create_body(&video("a cat on a roof")),
        json!({"model": "gemini-omni-1.2-flash", "input": "a cat on a roof", "store": true, "background": true,
               "response_format": {"type": "video", "aspect_ratio": "9:16", "resolution": "720p", "duration": "10s"}})
    );
    let music = JobRequest { kind: JobKind::Music, model: "lyria-4".into(), prompt: "calm piano".into(), seconds: None, aspect: None, image: None, background: true };
    assert_eq!(create_body(&music), json!({"model": "lyria-4", "input": "calm piano", "store": true, "background": true}));
    let sync = JobRequest { background: false, image: Some((b"\x89PNG".to_vec(), "image/png".into())), ..video("x") };
    let b = create_body(&sync);
    assert!(b.get("background").is_none(), "the synchronous fallback sends no background");
    assert_eq!(b["input"][1], json!({"type": "image", "data": "iVBORw==", "mime_type": "image/png"}));
}

#[tokio::test]
async fn submit_sends_the_key_only_in_its_header_to_the_interactions_path_and_gets_the_id() {
    let fake = Fake::default();
    let base = fake.start().await;
    fake.answer("POST", "/v1beta/interactions", "200 OK", fixture("create_in_progress.json"));
    let dir = tempfile::tempdir().unwrap();
    let g = GeminiInteractions::new(client(), &base, KEY);
    assert!(!format!("{g:?}").contains(KEY), "the debug line hides the key");
    let out = g.submit(&video("a cat"), &sink(dir.path(), 1000, 10_000)).await.unwrap();
    assert_eq!(out, Submitted::Started { remote_id: ID.into() });
    let seen = fake.seen();
    assert_eq!((seen.len(), seen[0].method.as_str(), seen[0].path.as_str()), (1, "POST", "/v1beta/interactions"), "the base without /openai, no ?key=");
    let head = seen[0].head.to_ascii_lowercase();
    assert!(head.contains(&format!("x-goog-api-key: {}", KEY.to_ascii_lowercase())) && head.contains("api-revision: 2026-05-20"));
    assert!(!seen[0].path.contains(KEY) && !seen[0].body.contains(KEY) && !head.contains("authorization"));
    let body: Value = serde_json::from_str(&seen[0].body).unwrap();
    assert_eq!((body["model"].as_str(), body["background"].as_bool(), body["store"].as_bool()), (Some("gemini-omni-1.2-flash"), Some(true), Some(true)));
    assert!(files_in(dir.path()).is_empty(), "the answer's file is gone");
}

#[tokio::test]
async fn a_completed_video_is_decoded_to_the_part_file_and_audio_too() {
    let fake = Fake::default();
    let base = fake.start().await;
    fake.answer("GET", &format!("/v1beta/interactions/{ID}"), "200 OK", fixture("get_completed_video.json"));
    fake.answer("GET", "/v1beta/interactions/v1_bXVzaWMtNjc4OQ", "200 OK", fixture("get_completed_audio.json"));
    let dir = tempfile::tempdir().unwrap();
    let g = GeminiInteractions::new(client(), &base, KEY);
    let s = sink(dir.path(), 100_000, 1_000_000);
    let Poll::Done { mime, file, bytes } = g.poll(ID, JobKind::Video, &s).await.unwrap() else { panic!("not done") };
    let kept = std::fs::read(&file).unwrap();
    assert_eq!((mime.as_str(), &kept[4..12], bytes as usize, file), ("video/mp4", &b"ftypisom"[..], kept.len(), s.part()));
    assert_eq!(files_in(dir.path()), ["mj_1a2b3c4d.part"], "only the result is left: no body, no piece");
    std::fs::remove_file(s.part()).unwrap();
    // Music: `output_audio.data`, no mime type in the documentation's shape; a video asked of it finds nothing.
    let Poll::Done { file, .. } = g.poll("v1_bXVzaWMtNjc4OQ", JobKind::Music, &s).await.unwrap() else { panic!("not done") };
    assert!(std::fs::read(&file).unwrap().starts_with(b"ID3"));
    std::fs::remove_file(s.part()).unwrap();
    let p = g.poll("v1_bXVzaWMtNjc4OQ", JobKind::Video, &s).await.unwrap();
    assert!(matches!(&p, Poll::Failed { code, .. } if code == "no_output"), "{p:?}");
    assert!(files_in(dir.path()).is_empty());
}

#[tokio::test]
async fn every_status_is_mapped_and_a_block_code_is_read_and_the_providers_words_are_cleaned() {
    let fake = Fake::default();
    let base = fake.start().await;
    let dir = tempfile::tempdir().unwrap();
    let g = GeminiInteractions::new(client(), &base, KEY);
    let s = sink(dir.path(), 1000, 100_000);
    let path = format!("/v1beta/interactions/{ID}");
    let poll = |body: String| {
        fake.answer("GET", &path, "200 OK", body);
        let g = g.clone();
        let s = s.clone();
        async move { g.poll(ID, JobKind::Music, &s).await }
    };
    assert_eq!(poll(fixture("create_in_progress.json")).await.unwrap(), Poll::Running);
    assert_eq!(poll(fixture("get_blocked.json")).await.unwrap(), Poll::Blocked { code: "prohibited_content".into() }, "the block code, not the message's words");
    let p = poll(fixture("get_failed.json")).await.unwrap();
    let Poll::Failed { code, message } = p else { panic!("{p:?}") };
    assert!(code.ends_with("/errors/internal") && message == "Generation failed. Please try again.", "control characters gone: {message:?}");
    assert_eq!(poll(json!({"id": ID, "status": "cancelled"}).to_string()).await.unwrap(), Poll::Cancelled);
    for status in ["incomplete", "requires_action", "requires_continuation"] {
        let p = poll(json!({"id": ID, "status": status}).to_string()).await.unwrap();
        assert!(matches!(&p, Poll::Failed { code, .. } if code == status), "{p:?}");
    }
    // A completed interaction with no media and a block code somewhere in it (where Lyria puts it is not said).
    assert_eq!(poll(json!({"id": ID, "status": "completed", "steps": [{"type": "model_output", "block_reason": "recitation"}]}).to_string()).await.unwrap(), Poll::Blocked { code: "recitation".into() });
    // A message that echoes the key and is long: cut out and cut short.
    let long = format!("bad key {KEY} {}", "x".repeat(500));
    let p = poll(json!({"id": ID, "status": "failed", "errors": [{"code": "e", "message": long}]}).to_string()).await.unwrap();
    let Poll::Failed { message, .. } = p else { panic!() };
    assert!(!message.contains(KEY) && message.contains("[key]") && message.chars().count() <= 303, "{message}");
    assert_eq!(poll(json!({"something": "else"}).to_string()).await.unwrap(), Poll::Failed { code: "no_status".into(), message: "the answer is not an interaction".into() });
}

#[tokio::test]
async fn http_errors_map_to_classes_and_a_400_that_names_background_is_its_own() {
    let fake = Fake::default();
    let base = fake.start().await;
    let dir = tempfile::tempdir().unwrap();
    let g = GeminiInteractions::new(client(), &base, KEY);
    let s = sink(dir.path(), 1000, 100_000);
    let cases: Vec<(&str, String, JobError)> = vec![
        ("400 Bad Request", fixture("error_400_invalid.json"), JobError::Invalid("Invalid duration: 20s. Duration must be between 3s and 15s.".into())),
        ("400 Bad Request", r#"{"error":{"code":400,"message":"background is not supported for this model","status":"INVALID_ARGUMENT"}}"#.into(), JobError::BackgroundRefused("background is not supported for this model".into())),
        ("400 Bad Request", r#"{"error":{"code":400,"message":"Request blocked: safety","status":"INVALID_ARGUMENT"}}"#.into(), JobError::Refused("safety".into())),
        // The documented field violation names `background`; a 400 that only mentions the word is an ordinary refusal (review NIT).
        ("400 Bad Request", r#"{"error":{"code":400,"message":"Invalid value","status":"INVALID_ARGUMENT","details":[{"fieldViolations":[{"field":"background","description":"not supported"}]}]}}"#.into(), JobError::BackgroundRefused("Invalid value".into())),
        ("400 Bad Request", r#"{"error":{"code":400,"message":"the background of the prompt is too long","status":"INVALID_ARGUMENT"}}"#.into(), JobError::Invalid("the background of the prompt is too long".into())),
        ("401 Unauthorized", "{}".into(), JobError::WrongKey),
        ("403 Forbidden", "{}".into(), JobError::WrongKey),
        ("429 Too Many Requests", "{}".into(), JobError::Quota),
        ("503 Service Unavailable", "{}".into(), JobError::Busy("503".into())),
    ];
    for (status, body, want) in cases {
        fake.answer("POST", "/v1beta/interactions", status, body);
        assert_eq!(g.submit(&video("x"), &s).await.unwrap_err(), want, "{status}");
    }
    assert_eq!(g.poll("missing", JobKind::Video, &s).await.unwrap_err(), JobError::NotFound);
    assert!(JobError::Busy("503".into()).transient() && !JobError::WrongKey.transient());
    assert_eq!(GeminiInteractions::new(client(), &base, "").submit(&video("x"), &s).await.unwrap_err(), JobError::NoKey);
    // An id with other characters stays one path segment: percent-encoded, never a way out of /interactions (review M2).
    let before = fake.seen().len();
    assert_eq!(g.poll("../../models?key=x", JobKind::Video, &s).await.unwrap_err(), JobError::NotFound);
    assert_eq!(fake.seen()[before].path, "/v1beta/interactions/..%2F..%2Fmodels%3Fkey%3Dx");
    // An id KAgent cannot keep is refused before any request.
    for bad in ["", "..", "a\nb"] {
        assert!(g.poll(bad, JobKind::Video, &s).await.is_err(), "{bad:?}");
    }
    assert_eq!(fake.seen().len(), before + 1);
}

#[tokio::test]
async fn an_accepted_create_is_followed_whatever_its_id_and_an_unreadable_one_is_said_to_be_sent() {
    let fake = Fake::default();
    let base = fake.start().await;
    let dir = tempfile::tempdir().unwrap();
    let g = GeminiInteractions::new(client(), &base, KEY);
    let s = sink(dir.path(), 1000, 100_000);
    // An id with a slash (its form is not documented) is kept and encoded when it is polled (review M2).
    fake.answer("POST", "/v1beta/interactions", "200 OK", json!({"id": "a/b", "status": "in_progress"}).to_string());
    assert_eq!(g.submit(&video("x"), &s).await.unwrap(), Submitted::Started { remote_id: "a/b".into() });
    fake.answer("GET", "/v1beta/interactions/a%2Fb", "200 OK", json!({"id": "a/b", "status": "in_progress"}).to_string());
    assert_eq!(g.poll("a/b", JobKind::Video, &s).await.unwrap(), Poll::Running);
    // A 2xx that is not JSON, and one that starts a job without an id: accepted, so the job may run and be billed.
    for body in ["<html>ok</html>".to_string(), json!({"status": "in_progress"}).to_string()] {
        fake.answer("POST", "/v1beta/interactions", "200 OK", body.clone());
        assert!(matches!(g.submit(&video("x"), &s).await.unwrap_err(), JobError::Accepted { remote_id: None, .. }), "{body}");
    }
    assert!(files_in(dir.path()).is_empty());
}

#[tokio::test]
async fn an_answer_over_its_cap_is_refused_and_leaves_no_file() {
    let fake = Fake::default();
    let base = fake.start().await;
    fake.answer("GET", &format!("/v1beta/interactions/{ID}"), "200 OK", fixture("get_completed_video.json"));
    let dir = tempfile::tempdir().unwrap();
    let g = GeminiInteractions::new(client(), &base, KEY);
    // The body is over its cap.
    assert_eq!(g.poll(ID, JobKind::Video, &sink(dir.path(), 100_000, 200)).await.unwrap_err(), JobError::TooLarge(200));
    assert!(files_in(dir.path()).is_empty());
    // The body fits, the decoded video does not.
    assert_eq!(g.poll(ID, JobKind::Video, &sink(dir.path(), 16, 1_000_000)).await.unwrap_err(), JobError::TooLarge(16));
    assert!(files_in(dir.path()).is_empty());
}

#[tokio::test]
async fn a_large_result_is_decoded_in_pieces_to_the_same_bytes() {
    let fake = Fake::default();
    let base = fake.start().await;
    // 300 KB: more than one piece of the decoder.
    let mut bytes = vec![0, 0, 0, 0x18];
    bytes.extend_from_slice(b"ftypisom");
    bytes.extend((0..300_000u32).map(|i| (i % 251) as u8));
    let b64 = base64::engine::general_purpose::STANDARD.encode(&bytes);
    fake.answer("GET", &format!("/v1beta/interactions/{ID}"), "200 OK", json!({"id": ID, "status": "completed", "steps": [{"content": [{"mime_type": "video/mp4", "data": b64}]}]}).to_string());
    let dir = tempfile::tempdir().unwrap();
    let g = GeminiInteractions::new(client(), &base, KEY);
    let Poll::Done { file, bytes: n, .. } = g.poll(ID, JobKind::Video, &sink(dir.path(), 1_000_000, 2_000_000)).await.unwrap() else { panic!() };
    assert_eq!((std::fs::read(file).unwrap(), n as usize), (bytes.clone(), bytes.len()));
}

#[tokio::test]
async fn a_redirect_is_not_followed_and_the_key_never_reaches_the_other_host() {
    let other = Fake::default();
    let other_base = other.start().await;
    let fake = Fake::default();
    let base = fake.start().await;
    let target = other_base.replace("/v1beta/openai", "/v1beta/interactions");
    fake.answer_with("POST", "/v1beta/interactions", "302 Found", &format!("Location: {target}\r\n"), "");
    let dir = tempfile::tempdir().unwrap();
    let g = GeminiInteractions::new(client(), &base, KEY);
    let e = g.submit(&video("x"), &sink(dir.path(), 1000, 10_000)).await.unwrap_err();
    assert!(matches!(&e, JobError::Other(why) if why.contains("redirect")), "{e:?}");
    assert!(other.seen().is_empty(), "the other host saw nothing");
}

#[tokio::test]
async fn cancel_and_delete_use_their_paths_and_a_finished_create_is_read_at_once() {
    let fake = Fake::default();
    let base = fake.start().await;
    fake.answer("POST", &format!("/v1beta/interactions/{ID}/cancel"), "200 OK", json!({"id": ID, "status": "cancelled"}).to_string());
    fake.answer("DELETE", &format!("/v1beta/interactions/{ID}"), "200 OK", "{}");
    let dir = tempfile::tempdir().unwrap();
    let g = GeminiInteractions::new(client(), &base, KEY);
    g.cancel(ID).await.unwrap();
    g.delete(ID).await.unwrap();
    let paths: Vec<(String, String)> = fake.seen().into_iter().map(|s| (s.method, s.path)).collect();
    assert_eq!(paths, [("POST".to_string(), format!("/v1beta/interactions/{ID}/cancel")), ("DELETE".to_string(), format!("/v1beta/interactions/{ID}"))]);
    // The synchronous fallback: the create answers completed with the video in it.
    fake.answer("POST", "/v1beta/interactions", "200 OK", fixture("get_completed_video.json"));
    let s = sink(dir.path(), 100_000, 1_000_000);
    let out = g.submit(&JobRequest { background: false, ..video("x") }, &s).await.unwrap();
    assert!(matches!(&out, Submitted::Finished { remote_id: Some(id), poll: Poll::Done { .. } } if id == ID), "{out:?}");
}

#[test]
fn block_codes_are_words_or_the_end_of_a_uri() {
    assert_eq!(block_code("prohibited_content"), Some("prohibited_content"));
    assert_eq!(block_code("https://example/errors/blocklist"), Some("blocklist"));
    assert_eq!(block_code("SAFETY"), Some("safety"));
    assert_eq!(block_code("safety_settings_invalid"), None);
    assert_eq!(clean_text("a\u{0}b\nc", ""), "a b c");
}

#[path = "tests/kept.rs"]
mod kept;
