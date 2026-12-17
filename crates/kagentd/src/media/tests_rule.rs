//! The media tools under a project's rule (routes.md section 12.12.3): a conversation of a project whose rule does not allow the media
//! model is refused before anything is sent or counted, with one sentence naming the rule and not the prompt; a conversation with no
//! project, and a rule that allows the provider, are as before.

use kagent_core::tool::{Tool, ToolContext};
use serde_json::json;

use super::fake::b64_answer;
use super::image::CreateImage;
use super::tests::rig;

const PROMPT: &str = "the acme logo next to the globex one";

fn ctx(session: &str) -> ToolContext {
    let mut c = ToolContext::standalone(std::time::Duration::from_secs(30), 24_000);
    c.session_id = session.to_string();
    c
}

#[tokio::test]
async fn create_image_of_a_ruled_project_is_refused_before_anything_is_sent() {
    let r = rig().await;
    let folder = tempfile::tempdir().unwrap();
    let acme = std::fs::canonicalize(folder.path()).unwrap().display().to_string();
    r.media.settings.write().unwrap().patch(json!({"projectRules": {"rules": {&acme: {"mode": "allow", "providers": ["ollama"]}}}})).unwrap();
    crate::project_rules::install(&r.media.providers, r.media.settings.clone());
    let mut meta = r.media.sessions.meta(&r.session).await.unwrap();
    meta.project = Some(acme.clone());
    r.media.sessions.save_meta(&meta).await.unwrap();
    let sent = || r.fake.requests().iter().filter(|s| s.path.ends_with("/images/generations")).count();
    let out = CreateImage::new(r.cell.clone()).call(json!({"prompt": PROMPT}), ctx(&r.session)).await.unwrap();
    assert!(out.is_error && out.content.contains("not sent: project") && out.content.contains("Settings -> Projects"), "{}", out.content);
    assert!(!out.content.contains("globex"), "{}", out.content);
    assert_eq!(sent(), 0, "nothing reached the provider");
    // The rule allows the provider: sent as before.
    r.media.settings.write().unwrap().patch(json!({"projectRules": {"rules": {&acme: {"mode": "allow", "providers": ["custom"]}}}})).unwrap();
    r.fake.say(200, &b64_answer(1, 64, 48));
    let out = CreateImage::new(r.cell.clone()).call(json!({"prompt": PROMPT}), ctx(&r.session)).await.unwrap();
    assert!(!out.is_error, "{}", out.content);
    assert_eq!(sent(), 1);
    // A conversation with no project: as before.
    let other = r.media.sessions.create("t2").await.unwrap().id;
    r.media.settings.write().unwrap().patch(json!({"projectRules": {"rules": {&acme: {"mode": "allow", "providers": ["ollama"]}}}})).unwrap();
    r.fake.say(200, &b64_answer(1, 64, 48));
    let out = CreateImage::new(r.cell.clone()).call(json!({"prompt": PROMPT}), ctx(&other)).await.unwrap();
    assert!(!out.is_error, "{}", out.content);
    assert_eq!(sent(), 2);
}
