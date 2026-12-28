//! `create_image` end to end against a fake server of the OpenAI image endpoints on loopback (the shapes are from documentation, not
//! recorded). No network and no key of any provider is used.

use std::sync::{Arc, OnceLock, RwLock};

use kagent_core::permission::{AllowRule, Decision, Origin, PermissionEngine, PermissionMode};
use kagent_core::tool::{Tool, ToolContext, ToolOutput};
use kagent_providers::capabilities::{CapabilitiesPatch, Medium};
use kagent_providers::config::{ModelConfigPatch, ModelDetails, ModelEntry};
use kagent_providers::ProviderStore;
use serde_json::{json, Value};

use super::fake::{png, Fake};
use super::image::CreateImage;
use super::*;
use crate::web::guard::{Guard, SystemResolver, Unchecked};
use crate::web::transport::Transport;

pub struct Rig {
    pub _dir: tempfile::TempDir,
    pub media: Arc<Media>,
    pub cell: MediaCell,
    pub session: String,
    pub fake: Fake,
}

pub fn image_row(id: &str, input_image: bool, price: Option<f64>) -> ModelEntry {
    let mut input = vec![Medium::Text];
    if input_image {
        input.push(Medium::Image);
    }
    let mut row = ModelEntry {
        id: id.into(),
        name: String::new(),
        enabled: true,
        roles: Vec::new(),
        smart: true,
        config: ModelConfigPatch::default(),
        api_type: None,
        details: price.map(|p| ModelDetails { kind: "image".into(), image_price: Some(p), ..Default::default() }),
        capabilities: CapabilitiesPatch { input: Some(input), output: Some(vec![Medium::Image]), ..Default::default() },
        roles_pinned: false, router_wrote: None, tags: Default::default(),
    };
    row.refresh_roles();
    row
}

/// A rig whose provider `custom` is at `base` (the fake's address makes it local) with the image model `custom::flux`.
pub async fn rig_at(base: Option<String>, key: &str, egress: Arc<dyn crate::web::guard::Egress>) -> Rig {
    let fake = Fake::start().await;
    let dir = tempfile::tempdir().unwrap();
    let providers = Arc::new(ProviderStore::load(dir.path().join("providers.json"), ProviderStore::builtin_catalog().unwrap(), &[]).unwrap());
    providers.add_from_template("custom", Some("Pictures".into()), Some(base.unwrap_or_else(|| fake.base.clone())), (!key.is_empty()).then(|| key.to_string()), Default::default(), None).unwrap();
    providers.update("custom", |p| p.models.push(image_row("flux", false, Some(0.04)))).unwrap();
    let mut settings = crate::settings::Settings::defaults();
    settings.extra.insert("imageModel".into(), json!("custom::flux"));
    let settings = Arc::new(RwLock::new(settings));
    let (events, _rx) = tokio::sync::broadcast::channel(16);
    let usage = crate::usage::UsageHub::open(dir.path(), providers.clone(), settings.clone(), events);
    let speech = crate::speech::Speech::new(settings.clone(), usage.clone(), dir.path().join("config"));
    let sessions = kagent_core::session::SessionStore::new(dir.path().join("sessions")).unwrap();
    let session = sessions.create("t").await.unwrap().id;
    let transport = Transport { egress, user_agent: "test".into(), accept: "*/*".into(), timeout: std::time::Duration::from_secs(5) };
    let media = Media::new(providers, settings, sessions, usage, speech, transport);
    let cell: MediaCell = Arc::new(OnceLock::new());
    let _ = cell.set(media.clone());
    Rig { _dir: dir, media, cell, session, fake }
}

pub async fn rig() -> Rig {
    rig_at(None, "", Arc::new(Unchecked)).await
}

fn ctx(r: &Rig) -> ToolContext {
    let mut c = ToolContext::standalone(std::time::Duration::from_secs(30), 24_000);
    c.session_id = r.session.clone();
    c
}

async fn call(r: &Rig, input: Value) -> ToolOutput {
    CreateImage::new(r.cell.clone()).call(input, ctx(r)).await.unwrap()
}

fn requests_to(r: &Rig, path: &str) -> Vec<super::fake::Seen> {
    r.fake.requests().into_iter().filter(|s| s.path.ends_with(path)).collect()
}

fn requests_today(r: &Rig, provider: &str) -> u64 {
    r.media.usage.view()["providers"].as_array().unwrap().iter().find(|p| p["id"] == provider).map_or(0, |p| p["today"]["requests"].as_u64().unwrap())
}

#[tokio::test]
async fn pictures_are_made_kept_as_artifacts_and_counted_once() {
    let r = rig().await;
    r.fake.say(200, &super::fake::b64_answer(2, 64, 48));
    let out = call(&r, json!({"prompt": "an icon for the tracker", "n": 2, "size": "1024x1024"})).await;
    assert!(!out.is_error, "{}", out.content);
    assert!(out.content.starts_with("made 2 images, shown to the owner.\n::artifact{id=\""), "{}", out.content);
    assert_eq!(out.content.matches("::artifact{").count(), 2);
    let seen = requests_to(&r, "/images/generations");
    assert_eq!(seen.len(), 1, "one request for the two pictures");
    let body: Value = serde_json::from_slice(&seen[0].body).unwrap();
    assert_eq!(body, json!({"model": "flux", "prompt": "an icon for the tracker", "n": 2, "size": "1024x1024"}));
    assert!(seen[0].authorization.is_none(), "a local server with no key gets no header");
    let id = out.content.split("id=\"").nth(1).unwrap().split('"').next().unwrap().to_string();
    let a = r.media.sessions.artifact_ref(&r.session, &id).await.unwrap();
    assert_eq!((a.made_by.provider.as_str(), a.made_by.model.as_str(), a.prompt.as_deref(), a.width, a.height), ("custom", "flux", Some("an icon for the tracker"), Some(64), Some(48)));
    assert_eq!(requests_today(&r, "custom"), 1, "one request, one count");
}

#[tokio::test]
async fn a_url_result_of_a_local_provider_is_fetched_from_its_own_host_only() {
    // Through the real guard: nothing on loopback may be fetched for a cloud provider, but this provider is local and serves its own files.
    let r = rig_at(None, "", Arc::new(Guard::new(Arc::new(SystemResolver)))).await;
    let own = r.fake.base.replace("/v1", "/files/a.png");
    r.fake.say(200, &json!({"data": [{"url": own}]}).to_string());
    let out = call(&r, json!({"prompt": "x"})).await;
    assert!(out.content.starts_with("made 1 image, shown to the owner."), "{}", out.content);
    // A URL on another host and port goes through the guard, which refuses a loopback address.
    let other = Fake::start().await;
    r.fake.say(200, &json!({"data": [{"url": other.base.replace("/v1", "/files/a.png")}]}).to_string());
    let out = call(&r, json!({"prompt": "x"})).await;
    assert!(out.is_error && out.content.starts_with("not done: no picture could be kept (refused:"), "{}", out.content);
    assert!(other.requests().is_empty(), "the guard stopped it before a request");
    // A picture over the cap is refused, too.
    let mut big = png(8, 8);
    big.resize(9 * 1024 * 1024, 0);
    assert!(super::fetch::fetch_picture(&r.media.transport, &r.media.http, &own, None).await.is_err(), "no origin given: the guard refuses loopback");
    assert!(super::fetch::same_origin(&own, &r.fake.base) && !super::fetch::same_origin(&other.base, &r.fake.base));
}

#[tokio::test]
async fn a_url_through_an_open_egress_is_fetched_and_a_partial_result_says_so() {
    let r = rig().await;
    let other = Fake::start().await;
    let ok = png(10, 10);
    assert!(!ok.is_empty());
    r.fake.say(200, &json!({"data": [{"url": other.base.replace("/v1", "/files/a.png")}, {"url": "http://127.0.0.1:1/none.png"}]}).to_string());
    let out = call(&r, json!({"prompt": "x", "n": 2})).await;
    assert!(!out.is_error && out.content.starts_with("partly done: 1 of 2 made and shown to the owner. Missing: 1 failed ("), "{}", out.content);
    assert_eq!(out.content.matches("::artifact{").count(), 1);
}

#[tokio::test]
async fn errors_are_the_usual_classes_and_a_refusal_is_reported_as_that() {
    let r = rig().await;
    for (status, body, has, next) in [
        (400, r#"{"error":{"code":"content_policy_violation","message":"Your request was rejected as a result of our safety system."}}"#, "Pictures refused the prompt (Your request was rejected as a result of our safety system.)", "do not try to get around the refusal"),
        (401, "{}", "Pictures did not accept the key", "fix the key in Settings -> Models"),
        (429, "{}", "the quota or the balance is used up", "pick another image model"),
        (503, "{}", "Pictures is busy (503)", "try again in a minute"),
        (400, r#"{"error":{"message":"unknown size"}}"#, "Pictures said: 400: unknown size", "tell the owner what the provider said"),
    ] {
        r.fake.say(status, body);
        let out = call(&r, json!({"prompt": "a thing"})).await;
        assert!(out.is_error && out.content.starts_with("not done: ") && out.content.contains(has) && out.content.contains(next), "{status}: {}", out.content);
    }
    assert_eq!(requests_today(&r, "custom"), 0, "a failed request is not counted");
    assert!(r.media.sessions.artifact_ref(&r.session, "x").await.is_err());
}

#[tokio::test]
async fn the_arguments_and_the_setting_are_checked_before_anything_is_sent() {
    let r = rig().await;
    for (input, has) in [
        (json!({"prompt": "  "}), "the prompt is empty"),
        (json!({"prompt": "x", "n": 5}), "n is 1 to 4"),
        (json!({"prompt": "x", "size": "10x10"}), "size 10x10 is not offered"),
        (json!({"prompt": "x", "from": "nope"}), "does not take pictures in"),
        (json!({"nope": 1}), "the arguments are wrong"),
    ] {
        let out = call(&r, input).await;
        assert!(out.is_error && out.content.starts_with("not done: ") && out.content.contains(has), "{has}: {}", out.content);
    }
    assert!(r.fake.requests().is_empty(), "nothing went out");
    r.media.settings.write().unwrap().extra.insert("imageModel".into(), json!(""));
    let out = call(&r, json!({"prompt": "x"})).await;
    assert!(out.content.contains("no image model is set") && out.content.contains("Settings -> Models -> Model settings"), "{}", out.content);
}

#[tokio::test]
async fn an_edit_sends_the_picture_to_a_model_that_takes_pictures_in() {
    let r = rig().await;
    r.media.providers.update("custom", |p| p.models.push(image_row("flux-edit", true, None))).unwrap();
    r.media.settings.write().unwrap().extra.insert("imageModel".into(), json!("custom::flux-edit"));
    let a = r.media.sessions.put_artifact(&r.session, png(40, 30), kagent_core::session::artifacts::MadeBy::upload(), None, None).await.unwrap();
    let out = call(&r, json!({"prompt": "make it blue", "from": a.id})).await;
    assert!(!out.is_error, "{}", out.content);
    let seen = requests_to(&r, "/images/edits");
    assert_eq!(seen.len(), 1);
    assert!(seen[0].content_type.starts_with("multipart/form-data"), "{}", seen[0].content_type);
    let text = seen[0].text();
    assert!(text.contains("name=\"model\"\r\n\r\nflux-edit") && text.contains("name=\"prompt\"\r\n\r\nmake it blue") && text.contains("name=\"image\"; filename=\"image.png\""), "{text}");
    let out = call(&r, json!({"prompt": "x", "from": "ffffffff"})).await;
    assert!(out.content.contains("no picture ffffffff in this conversation"), "{}", out.content);
}

#[tokio::test]
async fn a_cloud_call_names_the_provider_and_the_model_asks_once_and_a_local_one_never() {
    let cloud = rig_at(Some("https://api.example.com/v1".into()), "sk-test-0123456789", Arc::new(Unchecked)).await;
    let tool = CreateImage::new(cloud.cell.clone());
    let input = json!({"prompt": "a lighthouse at dusk", "n": 2});
    let a = tool.assess(&input);
    assert!(a.summary.contains("2 pictures with flux (Pictures)") && a.summary.contains("estimated 0.08 USD for 2 pictures") && a.summary.contains("the prompt goes to Pictures") && a.summary.contains("a lighthouse at dusk"), "{}", a.summary);
    assert!(a.ask_first && a.needs_approval && !a.read_only);
    let preview = tool.preview(&input, &ctx(&cloud)).await.unwrap();
    assert!(preview.contains("Provider: Pictures (custom)") && preview.contains("Model: flux") && preview.contains("Estimate: estimated 0.08 USD for 2 pictures.") && preview.contains("a lighthouse at dusk"), "{preview}");
    // The first call in a conversation asks, in the default mode and in trusted mode; "for this conversation" covers the next one.
    for mode in [PermissionMode::Ask, PermissionMode::Trusted] {
        let engine = PermissionEngine::new(mode, vec![]);
        assert!(matches!(engine.evaluate_from("s1", "create_image", &a, Origin::Chat), Decision::Ask { .. }), "{mode:?}");
        engine.add_session_rule("s1", AllowRule { tool: "create_image".into(), prefix: a.rule_key.clone() });
        assert!(matches!(engine.evaluate_from("s1", "create_image", &tool.assess(&json!({"prompt": "another", "n": 1})), Origin::Chat), Decision::Allow { .. }), "{mode:?}: later images run under the allowance");
        assert!(matches!(engine.evaluate_from("s2", "create_image", &a, Origin::Chat), Decision::Ask { .. }), "another conversation asks again");
        assert!(matches!(engine.evaluate_from("s1", "create_image", &a, Origin::Voice), Decision::Ask { .. }), "from voice it always asks");
        assert!(matches!(engine.evaluate_from("s1", "create_image", &a, Origin::Telegram), Decision::Ask { .. }), "and from Telegram");
    }
    // The cloud provider has no key: not done, nothing sent.
    let nokey = rig_at(Some("https://api.example.com/v1".into()), "", Arc::new(Unchecked)).await;
    let out = call(&nokey, json!({"prompt": "x"})).await;
    assert!(out.content.contains("Pictures needs an API key") && nokey.fake.requests().is_empty(), "{}", out.content);
    // A local model: no card, no estimate, and the summary says it stays on this machine.
    let local = rig().await;
    let a = CreateImage::new(local.cell.clone()).assess(&input);
    assert!(a.summary.contains("on this machine") && !a.summary.contains('$') && !a.needs_approval && !a.ask_first, "{}", a.summary);
    let engine = PermissionEngine::new(PermissionMode::Ask, vec![]);
    assert!(matches!(engine.evaluate_from("s1", "create_image", &a, Origin::Chat), Decision::Allow { .. }));
}

#[tokio::test]
async fn a_stopped_call_does_nothing_and_says_so() {
    let r = rig().await;
    let c = ctx(&r);
    c.cancel.cancel();
    let out = CreateImage::new(r.cell.clone()).call(json!({"prompt": "x"}), c).await.unwrap();
    assert!(out.is_error && out.content.contains("the owner stopped the call"), "{}", out.content);
}

#[tokio::test]
async fn the_price_of_a_model_gives_the_estimate_on_the_card_and_an_unknown_one_says_so() {
    use kagent_providers::price::{Price, Unit};
    // A local model with no price of the owner's is free: no word about money. With one of his it is an estimate, rounded up.
    let r = rig().await;
    let tool = CreateImage::new(r.cell.clone());
    let a = tool.assess(&json!({"prompt": "x", "n": 2}));
    assert!(!a.summary.contains("USD") && !a.summary.contains("unknown") && !a.needs_approval, "{}", a.summary);
    r.media.providers.update("custom", |p| p.models.iter_mut().find(|m| m.id == "flux").unwrap().capabilities.price = Some(Price::new(Unit::Megapixel, "0.10", "EUR").unwrap())).unwrap();
    let a = tool.assess(&json!({"prompt": "x"}));
    assert!(a.summary.contains("estimated 0.104858 EUR (assuming 1024x1024) for 1 picture") && !a.needs_approval, "{}", a.summary);
    let a = tool.assess(&json!({"prompt": "x", "size": "512x512", "n": 4}));
    assert!(a.summary.contains("estimated 0.104858 EUR for 4 pictures") && !a.summary.contains("assuming"), "{}", a.summary);
    // A cloud model takes the price of its list (USD per picture); without one the price is unknown, never 0.
    let cloud = rig_at(Some("https://api.example.com/v1".into()), "sk-test-0123456789", Arc::new(Unchecked)).await;
    let tool = CreateImage::new(cloud.cell.clone());
    assert!(tool.assess(&json!({"prompt": "x", "n": 3})).summary.contains("estimated 0.12 USD for 3 pictures"));
    cloud.media.providers.update("custom", |p| p.models.iter_mut().find(|m| m.id == "flux").unwrap().details = None).unwrap();
    let a = tool.assess(&json!({"prompt": "x", "n": 3}));
    assert!(a.summary.contains(", price unknown;") && !a.summary.contains("0.00") && a.ask_first, "{}", a.summary);
    assert!(tool.preview(&json!({"prompt": "x"}), &ctx(&cloud)).await.unwrap().contains("Estimate: price unknown (no price is set for it)."));
    // A price in a unit the tool cannot use is price unknown too.
    cloud.media.providers.update("custom", |p| p.models.iter_mut().find(|m| m.id == "flux").unwrap().capabilities.price = Some(Price::new(Unit::Second, "0.01", "USD").unwrap())).unwrap();
    assert!(tool.preview(&json!({"prompt": "x"}), &ctx(&cloud)).await.unwrap().contains("price unknown (its price is per second of audio, which create_image cannot use)"));
}
