use std::sync::Arc;

use axum::extract::{Path, State};
use axum::routing::get;
use axum::Router;
use kagent_core::session::SessionStore;

use super::*;
use crate::bots::fakes::{FakeAgent, FakeApi, GateClock};
use crate::bots::settings::Pairing;

fn png() -> Vec<u8> {
    let img = image::RgbImage::from_fn(40, 20, |x, _| if x % 5 < 2 { image::Rgb([0, 0, 0]) } else { image::Rgb([255, 255, 255]) });
    let mut out = Vec::new();
    image::DynamicImage::ImageRgb8(img).write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png).unwrap();
    out
}

fn ogg() -> Vec<u8> {
    let mut v = b"OggS\0\x02".to_vec();
    v.resize(64, 1);
    v
}

pub(super) async fn file_route(State(store): State<Arc<SessionStore>>, Path((id, aid)): Path<(String, String)>, headers: axum::http::HeaderMap) -> ApiResult<Response> {
    serve_file(&store, &id, &aid, &headers).await
}

async fn meta_route(State(store): State<Arc<SessionStore>>, Path((id, aid)): Path<(String, String)>) -> ApiResult<Response> {
    serve_meta(&store, &id, &aid).await
}

pub(super) async fn serve(store: Arc<SessionStore>) -> String {
    let app = Router::new().route("/sessions/{id}/artifacts/{aid}", get(file_route)).route("/sessions/{id}/artifacts/{aid}/meta", get(meta_route)).with_state(store);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    url
}

#[tokio::test]
async fn an_upload_takes_audio_and_pdf_documents_and_serves_the_pdf_back_as_it_came() {
    let dir = tempfile::tempdir().unwrap();
    let store = Arc::new(SessionStore::new(dir.path()).unwrap());
    let meta = store.create("t").await.unwrap();
    let pdf = b"%PDF-1.4\n% a document\n%%EOF\n".to_vec();
    let a = upload(&store, &meta.id, pdf.clone(), Some("report.pdf".into())).await.unwrap();
    assert_eq!((a.kind, a.mime.as_str(), a.name.as_deref()), (ArtifactKind::Document, "application/pdf", Some("report.pdf")));
    assert_eq!(store.artifact_file(&meta.id, &a.id).await.unwrap().0, pdf, "kept as it came");
    // 40 MB is the limit; the body limit of the route leaves room to say so.
    let big = [b"%PDF-1.7\n".to_vec(), vec![0u8; 40 * 1024 * 1024]].concat();
    assert_eq!(upload(&store, &meta.id, big, None).await.unwrap_err().0, StatusCode::PAYLOAD_TOO_LARGE);
    const _: () = assert!(UPLOAD_BODY_BYTES > 40 * 1024 * 1024);
    // Telegram gets it as a document.
    let api = FakeApi::new();
    let bot = Bot::new(api.clone(), Arc::new(FakeAgent::default()), GateClock::new(), dir.path().join("c"));
    bot.set_username("kagent_bot");
    bot.pair(Pairing { bot_username: "kagent_bot".into(), chat_id: 77, user_id: 1, first_name: "O".into(), paired_at: "2026-11-29T10:00:00+00:00".into() }).unwrap();
    let sent = send_to_telegram(&store, &bot, &meta.id, &a.id).await.unwrap();
    assert_eq!(sent["as"], "document");
}

#[tokio::test]
async fn an_upload_takes_audio_only_and_an_artifact_is_served_private() {
    let dir = tempfile::tempdir().unwrap();
    let store = Arc::new(SessionStore::new(dir.path()).unwrap());
    let meta = store.create("t").await.unwrap();
    let a = upload(&store, &meta.id, ogg(), Some("note.ogg".into())).await.unwrap();
    assert_eq!((a.mime.as_str(), a.made_by.provider.as_str(), a.name.as_deref()), ("audio/ogg", "upload", Some("note.ogg")));
    assert_eq!(upload(&store, &meta.id, png(), None).await.unwrap_err().0, StatusCode::UNSUPPORTED_MEDIA_TYPE, "images go to the images route");
    assert_eq!(upload(&store, &meta.id, b"hello".to_vec(), None).await.unwrap_err().0, StatusCode::UNSUPPORTED_MEDIA_TYPE);
    assert_eq!(upload(&store, "no-such", ogg(), None).await.unwrap_err().0, StatusCode::NOT_FOUND);

    let url = serve(store.clone()).await;
    let r = reqwest::get(format!("{url}/sessions/{}/artifacts/{}", meta.id, a.id)).await.unwrap();
    assert_eq!((r.status().as_u16(), r.headers()["cache-control"].to_str().unwrap(), r.headers()["content-type"].to_str().unwrap()), (200, "private", "audio/ogg"));
    assert_eq!(r.bytes().await.unwrap().len(), 64);
    let r = reqwest::get(format!("{url}/sessions/{}/artifacts/{}/meta", meta.id, a.id)).await.unwrap();
    assert_eq!((r.status().as_u16(), r.headers()["cache-control"].to_str().unwrap()), (200, "private"));
    let m: serde_json::Value = r.json().await.unwrap();
    assert_eq!((m["kind"].as_str(), m["madeBy"]["provider"].as_str()), (Some("audio"), Some("upload")));
    assert_eq!(reqwest::get(format!("{url}/sessions/{}/artifacts/nope", meta.id)).await.unwrap().status().as_u16(), 404);
    assert_eq!(reqwest::get(format!("{url}/sessions/{}/artifacts/..%2F..%2Fx", meta.id)).await.unwrap().status().as_u16(), 404);
}

#[tokio::test]
async fn an_artifact_goes_to_telegram_only_on_a_call_and_only_to_the_paired_chat() {
    let dir = tempfile::tempdir().unwrap();
    let store = SessionStore::new(dir.path().join("s")).unwrap();
    let meta = store.create("t").await.unwrap();
    let image = store.put_artifact(&meta.id, png(), MadeBy { provider: "p".into(), model: "m".into() }, Some("x".into()), None).await.unwrap();
    let voice = upload(&store, &meta.id, ogg(), None).await.unwrap();
    let api = FakeApi::new();
    let bot = Bot::new(api.clone(), Arc::new(FakeAgent::default()), GateClock::new(), dir.path().join("c"));
    let e = send_to_telegram(&store, &bot, &meta.id, &image.id).await.unwrap_err();
    assert_eq!(e.0, StatusCode::CONFLICT, "{}", e.2);
    assert!(api.files.lock().unwrap().is_empty(), "nothing was sent");
    bot.set_username("kagent_bot");
    bot.pair(Pairing { bot_username: "kagent_bot".into(), chat_id: 77, user_id: 1, first_name: "O".into(), paired_at: "2026-11-29T10:00:00+00:00".into() }).unwrap();
    assert_eq!(send_to_telegram(&store, &bot, &meta.id, &image.id).await.unwrap()["as"], "photo");
    assert_eq!(send_to_telegram(&store, &bot, &meta.id, &voice.id).await.unwrap()["as"], "voice");
    let files = api.files.lock().unwrap().clone();
    assert_eq!(files.iter().map(|f| (f.0, f.1.as_str(), f.3.as_str())).collect::<Vec<_>>(), vec![(77, "photo", "image/png"), (77, "voice", "audio/ogg")]);
    assert_eq!(send_to_telegram(&store, &bot, &meta.id, "nope").await.unwrap_err().0, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn a_file_over_telegrams_cap_is_not_sent_and_the_answer_says_where_it_is() {
    use kagent_core::session::artifacts::{ArtifactKind, JobFile, MadeBy};
    let dir = tempfile::tempdir().unwrap();
    let store = SessionStore::new(dir.path().join("s")).unwrap();
    let meta = store.create("t").await.unwrap();
    let mut film = b"\0\0\0\x18ftypisom\0\0\x02\0isomiso2".to_vec();
    film.resize(4096, 7);
    let part = dir.path().join("x.part");
    std::fs::write(&part, &film).unwrap();
    let job = JobFile { expect: ArtifactKind::Video, made_by: MadeBy { provider: "gemini".into(), model: "omni".into() }, prompt: None, seconds: Some(6.0), aspect: None };
    let video = store.put_artifact_file(&meta.id, &part, job).await.unwrap();
    let api = FakeApi::new();
    let bot = Bot::new(api.clone(), Arc::new(FakeAgent::default()), GateClock::new(), dir.path().join("c"));
    bot.set_username("kagent_bot");
    bot.pair(Pairing { bot_username: "kagent_bot".into(), chat_id: 77, user_id: 1, first_name: "O".into(), paired_at: "2026-11-29T10:00:00+00:00".into() }).unwrap();
    // A cap of 1 KB stands for the 50 MB of the Bot API (a 51 MB file in a test would be RAM on this machine).
    let e = super::send_within(&store, &bot, &meta.id, &video.id, 1024).await.unwrap_err();
    assert_eq!(e.0, StatusCode::PAYLOAD_TOO_LARGE);
    let (path, _, _) = store.artifact_path(&meta.id, &video.id).await.unwrap();
    assert!(e.2.contains("this video is 1 MB") && e.2.contains(&path.display().to_string()), "{}", e.2);
    assert!(api.files.lock().unwrap().is_empty(), "nothing was sent");
    assert_eq!(super::send_within(&store, &bot, &meta.id, &video.id, 8192).await.unwrap()["as"], "document");
    assert_eq!(super::TELEGRAM_MAX_BYTES, 50 * 1024 * 1024);
}
