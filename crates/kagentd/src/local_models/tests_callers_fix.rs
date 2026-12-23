//! Fixes after the security review of the callers (local-models.md section 13C): the rows follow their projector, a look is refused
//! without `supportsImage`, a stopped look is cut, `router_serve` waits for a deferred restart, and an error says no address and no body.

use std::sync::Arc;
use std::time::Duration;

use tokio_util::sync::CancellationToken;

use super::router::Hook;
use super::tests_router::{put_model, router_rig, wait_for, STAYS};
use crate::screen_watch::vision;

fn row_of(r: &super::tests::Rig, id: &str) -> (Vec<String>, Option<bool>) {
    let p = r.providers.kagent_router().unwrap();
    let m = p.models.iter().find(|m| m.id == id).unwrap();
    (m.roles.clone(), m.config.supports_image)
}

#[tokio::test]
async fn vision_follows_the_projector_file_at_every_router_start_and_a_row_without_it_is_never_picked() {
    let (r, fake, _log, _bins) = router_rig(STAYS, &["eyes"], Duration::ZERO).await;
    put_model(&r, "x/eyes.gguf");
    let proj = put_model(&r, "x/mmproj-F16.gguf");
    r.providers.set_local_router(Arc::new(Hook(Arc::downgrade(&r.lm))));
    r.lm.ensure_router().await.unwrap();
    let (roles, image) = row_of(&r, "eyes");
    assert!(roles.contains(&"vision".to_string()) && image == Some(true), "{roles:?} {image:?}");
    assert_eq!(r.lm.router_pick("vision", true).as_deref(), Some("local::eyes"));
    // The projector is deleted: the next start takes vision away, and the row is not picked.
    std::fs::remove_file(&proj).unwrap();
    r.lm.restart_router().await;
    let (roles, image) = row_of(&r, "eyes");
    assert!(!roles.contains(&"vision".to_string()) && image == Some(false), "{roles:?} {image:?}");
    assert_eq!(r.lm.router_pick("vision", true), None);
    // A look at it is refused before any request is made.
    let e = vision::look_router(&r.providers, "local::eyes", b"jpeg", "a goal", &CancellationToken::new()).await.unwrap_err();
    assert!(e.contains("does not read images"), "{e}");
    assert!(fake.bodies().is_empty() && !fake.seen().iter().any(|(w, _)| w.contains("chat/completions")), "no request was sent: {:?}", fake.seen());
    // The projector comes back later: vision is on again without a hand edit.
    put_model(&r, "x/mmproj-F16.gguf");
    r.lm.restart_router().await;
    let (roles, image) = row_of(&r, "eyes");
    assert!(roles.contains(&"vision".to_string()) && image == Some(true), "{roles:?} {image:?}");
    assert_eq!(r.lm.router_pick("vision", true).as_deref(), Some("local::eyes"));
    r.lm.shutdown().await;
}

#[tokio::test]
async fn a_stale_vision_role_without_supports_image_is_not_picked_and_an_owners_value_is_kept_across_a_start() {
    let (r, _fake, _log, _bins) = router_rig(STAYS, &["eyes"], Duration::ZERO).await;
    put_model(&r, "x/eyes.gguf");
    r.lm.library_ids(&r.lm.found());
    r.providers.set_local_router(Arc::new(Hook(Arc::downgrade(&r.lm))));
    let p = r.providers.put_kagent_router(&[kagent_providers::store::RouterModel { id: "eyes".into(), roles: vec!["chat".into(), "vision".into()], context: 8192 }]).unwrap();
    r.providers.update(&p.id, |p| p.models[0].config.supports_image = Some(false)).unwrap();
    assert_eq!(r.lm.router_pick("vision", true), None, "the role says vision, the flag says no: not picked");
    // KAgent wrote a row without a projector; the owner switches `supportsImage` on: that value survives the next start.
    r.providers.put_kagent_router(&[kagent_providers::store::RouterModel { id: "eyes".into(), roles: vec!["chat".into()], context: 8192 }]).unwrap();
    r.providers.update(&p.id, |p| p.models[0].config.supports_image = Some(true)).unwrap();
    r.lm.ensure_router().await.unwrap();
    assert_eq!(row_of(&r, "eyes").1, Some(true), "the owner's choice stays: it differs from what KAgent wrote");
    r.lm.shutdown().await;
}

#[test]
fn a_binary_without_the_mmproj_option_takes_vision_from_every_row() {
    let mut built = super::router_presets::Built { presets: Vec::new(), rows: vec![super::router_presets::PresetRow { id: "eyes".into(), path: "/x/eyes.gguf".into(), roles: vec!["chat", "vision"], ctx: 8192 }], notes: Vec::new() };
    built.apply_probe(&[]);
    assert_eq!(built.rows[0].roles, vec!["chat"]);
}

#[tokio::test]
async fn a_stopped_look_is_cut_and_the_router_is_free_again() {
    let (r, fake, _log, _bins) = router_rig(STAYS, &["eyes"], Duration::ZERO).await;
    put_model(&r, "x/eyes.gguf");
    r.providers.set_local_router(Arc::new(Hook(Arc::downgrade(&r.lm))));
    r.providers.put_kagent_router(&[kagent_providers::store::RouterModel { id: "eyes".into(), roles: vec!["chat".into(), "vision".into()], context: 8192 }]).unwrap();
    fake.hold();
    let cancel = CancellationToken::new();
    let look = {
        let (p, c) = (r.providers.clone(), cancel.clone());
        tokio::spawn(async move { vision::look_router(&p, "local::eyes", b"jpeg", "a goal", &c).await })
    };
    wait_for("the request to arrive", || fake.bodies().len() == 1).await;
    assert_eq!(r.lm.router.st.lock().unwrap().in_flight, 1);
    cancel.cancel();
    let said = tokio::time::timeout(Duration::from_secs(10), look).await.expect("the look ended at once").unwrap();
    assert_eq!(said.unwrap_err(), "the request was stopped");
    wait_for("the flight to end", || r.lm.router.st.lock().unwrap().in_flight == 0).await;
    fake.release();
    r.lm.shutdown().await;
}

#[tokio::test]
async fn an_error_of_the_router_reaches_the_page_as_a_status_only() {
    let (r, fake, _log, _bins) = router_rig(STAYS, &["eyes"], Duration::ZERO).await;
    put_model(&r, "x/eyes.gguf");
    r.providers.set_local_router(Arc::new(Hook(Arc::downgrade(&r.lm))));
    r.providers.put_kagent_router(&[kagent_providers::store::RouterModel { id: "eyes".into(), roles: vec!["chat".into(), "vision".into()], context: 8192 }]).unwrap();
    fake.fail_chat("boom at http://10.9.8.7:1234/secret/path with /home/owner/models/eyes.gguf");
    let e = vision::look_router(&r.providers, "local::eyes", b"jpeg", "a goal", &CancellationToken::new()).await.unwrap_err();
    assert_eq!(e, "the local model answered 400");
    let base = r.lm.router_access().unwrap().base_url;
    for leak in ["http", "10.9.8.7", "secret", "/home", "127.0.0.1", base.as_str()] {
        assert!(!e.contains(leak), "{leak} in {e}");
    }
    r.lm.shutdown().await;
}

#[tokio::test]
async fn serving_waits_for_a_restart_that_waited_for_another_request_and_gives_up_after_the_limit() {
    let (mut r, _fake, _log, _bins) = router_rig(STAYS, &["other", "late", "later"], Duration::ZERO).await;
    Arc::get_mut(&mut r.lm).unwrap().router_cfg.gate_wait = Duration::from_secs(3);
    put_model(&r, "x/other.gguf");
    r.providers.set_local_router(Arc::new(Hook(Arc::downgrade(&r.lm))));
    r.lm.ensure_router().await.unwrap();
    // Another request is in flight when the training asks for its file.
    let busy = r.lm.router_flight().await.unwrap();
    let late = put_model(&r, "trained/late/late.gguf");
    let serve = {
        let lm = r.lm.clone();
        tokio::spawn(async move { lm.router_serve(&late).await })
    };
    wait_for("the restart to wait", || r.lm.router.st.lock().unwrap().pending_restart).await;
    assert!(!serve.is_finished(), "served only after the restart");
    drop(busy);
    let (id, model_ref) = tokio::time::timeout(Duration::from_secs(20), serve).await.expect("served").unwrap().unwrap();
    assert_eq!((id.as_str(), model_ref.as_str()), ("late", "local::late"));
    // Another request that never ends: a clear error after the limit, not "no preset".
    let busy = r.lm.router_flight().await.unwrap();
    let later = put_model(&r, "trained/later/later.gguf");
    let e = r.lm.router_serve(&later).await.unwrap_err();
    assert!(e.contains("could not restart for the new model") && !e.contains("no preset"), "{e}");
    drop(busy);
    r.lm.shutdown().await;
}
