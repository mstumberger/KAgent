//! The REST client against the fake (home-assistant.md section 4): the token only in the header to the configured origin, a redirect never
//! followed, errors without the token, a size cap, an entity id checked before it is sent.

use std::sync::{Arc, Mutex};

use serde_json::json;

use super::client::{entity_ok, Client, HaError};
use super::fake::{self, Fault, Model};
use super::tests::TOKEN;

async fn fake() -> (fake::Server, fake::Shared) {
    let m: fake::Shared = Arc::new(Mutex::new(Model::default()));
    m.lock().unwrap().add("light.kitchen", "off", json!({"friendly_name": "Kitchen lamp"}));
    (fake::start(m.clone(), TOKEN).await, m)
}

fn client(base: &str) -> Client {
    Client::new(super::settings::check_url(base).unwrap(), TOKEN).unwrap()
}

#[tokio::test]
async fn the_documented_reads_with_the_token_in_the_header_only() {
    let (srv, m) = fake().await;
    let c = client(&srv.base);
    assert_eq!(c.check().await.unwrap()["message"], "API running.");
    assert_eq!(c.config().await.unwrap()["version"], "2026.10.0");
    assert_eq!(c.states().await.unwrap().len(), 1);
    assert_eq!(c.state("light.kitchen").await.unwrap().unwrap()["attributes"]["friendly_name"], "Kitchen lamp");
    assert_eq!(c.state("light.cellar").await.unwrap(), None, "a 404 is an unknown entity");
    let seen = m.lock().unwrap().seen.clone();
    assert_eq!(seen.iter().map(|s| format!("{} {}", s.method, s.path)).collect::<Vec<_>>(), ["GET /api/", "GET /api/config", "GET /api/states", "GET /api/states/light.kitchen", "GET /api/states/light.cellar"]);
    assert!(seen.iter().all(|s| s.auth == format!("Bearer {TOKEN}")), "the token goes in the Authorization header");
    assert!(seen.iter().all(|s| !s.path.contains("SECRET") && !s.body.contains("SECRET")), "and nowhere else");
}

#[tokio::test]
async fn a_service_call_is_the_documented_flat_body() {
    let (srv, m) = fake().await;
    let c = client(&srv.base);
    let mut data = serde_json::Map::new();
    data.insert("brightness_pct".into(), json!(40));
    c.call("light", "turn_on", "light.kitchen", &data).await.unwrap();
    assert_eq!(m.lock().unwrap().calls(), [r#"light/turn_on {"brightness_pct":40,"entity_id":"light.kitchen"}"#]);
    // An id of another domain, or of the wrong shape, is never sent.
    for bad in ["switch.kitchen", "light.Kitchen", "light./../config", "light"] {
        assert!(matches!(c.call("light", "turn_on", bad, &data).await, Err(HaError::Invalid(_))), "{bad}");
    }
    assert!(matches!(c.state("../config").await, Err(HaError::Invalid(_))));
    assert_eq!(m.lock().unwrap().calls().len(), 1, "nothing more reached the server");
}

#[tokio::test]
async fn a_redirect_is_refused_and_its_target_sees_nothing() {
    let (srv, m) = fake().await;
    let (elsewhere, em) = fake().await;
    m.lock().unwrap().fault = Some(Fault::Redirect(format!("{}/api/", elsewhere.base)));
    let e = client(&srv.base).check().await.unwrap_err();
    assert_eq!(e, HaError::Redirect);
    assert!(em.lock().unwrap().seen.is_empty(), "the redirect target was never contacted");
}

#[tokio::test]
async fn errors_hold_no_token_and_are_cut() {
    let (srv, m) = fake().await;
    m.lock().unwrap().fault = Some(Fault::Echo);
    let e = client(&srv.base).check().await.unwrap_err();
    let text = e.to_string();
    assert!(!text.contains("SECRET-HOME-TOKEN") && text.contains("[token]"), "{text}");
    assert!(!text.contains('\u{202e}'), "hidden characters are removed: {text:?}");
    m.lock().unwrap().fault = Some(Fault::Server);
    assert_eq!(client(&srv.base).check().await.unwrap_err(), HaError::Server(500));
    m.lock().unwrap().fault = Some(Fault::NotJson);
    assert!(matches!(client(&srv.base).check().await.unwrap_err(), HaError::Malformed(_)));
    m.lock().unwrap().fault = Some(Fault::Huge);
    assert_eq!(client(&srv.base).states().await.unwrap_err(), HaError::TooLarge);
    m.lock().unwrap().fault = None;
    let wrong = Client::new(super::settings::check_url(&srv.base).unwrap(), "another-token").unwrap();
    assert_eq!(wrong.check().await.unwrap_err(), HaError::Refused);
    // Nothing listens: the reason, without the address or the token.
    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let e = client(&format!("http://127.0.0.1:{port}")).check().await.unwrap_err().to_string();
    assert!(e.starts_with("cannot reach Home Assistant") && !e.contains("SECRET"), "{e}");
}

#[test]
fn entity_ids_have_the_documented_shape() {
    for ok in ["light.kitchen", "sensor.living_room_2", "alarm_control_panel.home"] {
        assert!(entity_ok(ok), "{ok}");
    }
    for bad in ["", "light", ".x", "x.", "Light.kitchen", "light.kit chen", "light.kitchen/x", "light.a.b", "light.ä", &format!("light.{}", "a".repeat(250))] {
        assert!(!entity_ok(bad), "{bad}");
    }
}
