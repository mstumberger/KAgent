//! Discovery against fakes (mcp-client.md sections 9.4 and 9.13): a fake MCP server that answers `401`, and a fake authorization server
//! on ANOTHER port, so another origin. Each rule has a test named after it.

use std::sync::{Arc, Mutex};

use serde_json::json;

use super::discover::{Approve, Confirm, Step};
use super::fake_as::{self, FakeAs};
use crate::mcp_client::config::{Auth, Kind, ServerConfig};
use crate::mcp_client::http_fake::{self, Fake, Style};
use crate::mcp_client::tests::{fast, rig_full, rig_with, Rig};

pub(crate) struct Two {
    pub r: Rig,
    pub mcp: Arc<Fake>,
    pub base: String,
    pub auth: Arc<FakeAs>,
}

pub(crate) fn entry(base: &str) -> ServerConfig {
    ServerConfig { name: "gozd".into(), kind: Kind::Http, url: format!("{base}/mcp"), local: true, auth: Auth::Oauth, enabled: false, ..Default::default() }
}

/// A server that asks for a sign-in the 2025-06-18 way, and its authorization server on another origin.
pub(crate) async fn two() -> Two {
    two_with(None).await
}

pub(crate) async fn two_with(admit: Option<Arc<dyn crate::mcp_client::http_wire::Admit>>) -> Two {
    let accept = Arc::new(Mutex::new(Vec::new()));
    let (mcp, base) = http_fake::start(Style::Json).await;
    let auth = fake_as::start(accept.clone()).await;
    let ab = auth.base.clone();
    mcp.with(|c| {
        c.accept = Some(accept);
        c.www_authenticate = Some(format!(r#"Bearer realm="mcp", resource_metadata="{base}/.well-known/oauth-protected-resource""#));
        c.prm = Some(json!({"resource": format!("{base}/mcp"), "authorization_servers": [ab]}));
    });
    let r = match admit {
        Some(a) => rig_full(vec![entry(&base)], fast(), vec![], a),
        None => rig_with(vec![entry(&base)], fast(), vec![]),
    };
    Two { r, mcp, base, auth }
}

pub(crate) fn yes(c: &Confirm) -> Option<Approve> {
    Some(Approve { origins: c.origins.clone(), local: false })
}

pub(crate) fn confirm_of(step: Step) -> Confirm {
    match step {
        Step::Confirm(c) => c,
        other => panic!("expected a confirmation, got {other:?}"),
    }
}

#[tokio::test]
async fn discovery_the_2025_06_18_way_asks_the_owner_before_any_request_to_the_other_origin() {
    let t = two().await;
    let c = confirm_of(t.r.mcp.oauth_prepare("gozd", None).await.unwrap());
    assert_eq!(t.auth.requests().len(), 0, "nothing was asked of the other origin before the yes");
    assert_eq!((c.origins.clone(), c.auth_origin.clone(), c.mcp_origin.clone()), (vec![t.auth.base.clone()], t.auth.base.clone(), t.base.clone()));
    assert_eq!(c.sentence, format!("Server gozd at {} asks you to sign in at {}. KAgent will open your browser there.", t.base, t.auth.base), "both origins in full");
    let probe = &t.mcp.requests()[0];
    assert!(probe.method == "POST" && !probe.headers.contains_key("authorization") && probe.body["method"] == "initialize", "the probe has no token");
    assert_eq!(t.mcp.requests()[1].path, "/.well-known/oauth-protected-resource", "the metadata on the server's own origin");
    let Step::Ready(meta) = t.r.mcp.oauth_prepare("gozd", yes(&c)).await.unwrap() else { panic!("ready after the yes") };
    assert_eq!((meta.token_endpoint.as_str(), meta.authorization_endpoint.as_str(), meta.version.as_str()), (format!("{}/token", t.auth.base).as_str(), format!("{}/authorize", t.auth.base).as_str(), "2025-06-18"));
    assert_eq!(meta.resource, format!("{}/mcp", t.base), "the canonical URI");
    let asked: Vec<String> = t.auth.requests().iter().map(|r| r.path.clone()).collect();
    assert_eq!(asked, ["/.well-known/oauth-authorization-server"], "after the yes: the metadata, and nothing else yet");
    let Step::Ready(_) = t.r.mcp.oauth_prepare("gozd", None).await.unwrap() else { panic!("the yes is remembered for that pair") };
}

#[tokio::test]
async fn discovery_the_2025_03_26_way_uses_the_base_url_and_falls_back_only_on_a_404() {
    let t = two().await;
    let b = t.base.clone();
    t.mcp.with(|c| {
        c.www_authenticate = Some(r#"Bearer realm="mcp""#.into());
        c.as_meta = Some(json!({"issuer": b, "authorization_endpoint": format!("{b}/oauth/authorize"), "token_endpoint": format!("{b}/oauth/token"), "code_challenge_methods_supported": ["S256"]}));
    });
    let c = confirm_of(t.r.mcp.oauth_prepare("gozd", None).await.unwrap());
    assert_eq!(c.origins, std::slice::from_ref(&t.base), "the first sign-in shows the confirmation even on the server's own origin");
    let meta_req = t.mcp.requests().into_iter().find(|r| r.path == "/.well-known/oauth-authorization-server").expect("metadata at the base URL");
    assert_eq!(meta_req.headers.get("mcp-protocol-version").map(String::as_str), Some("2025-03-26"), "the version is sent while discovering (SHOULD)");
    let Step::Ready(meta) = t.r.mcp.oauth_prepare("gozd", yes(&c)).await.unwrap() else { panic!() };
    assert_eq!((meta.token_endpoint, meta.version.as_str()), (format!("{b}/oauth/token"), "2025-03-26"));
    t.mcp.with(|c| c.as_meta = None);
    let Step::Ready(meta) = t.r.mcp.oauth_prepare("gozd", None).await.unwrap() else { panic!() };
    assert_eq!((meta.authorization_endpoint, meta.token_endpoint, meta.registration_endpoint), (format!("{b}/authorize"), format!("{b}/token"), Some(format!("{b}/register"))), "the fallbacks after a 404");
    t.mcp.with(|c| c.as_meta = Some(json!("not an object")));
    let e = t.r.mcp.oauth_prepare("gozd", None).await.unwrap_err();
    assert!(e.contains("not one JSON object"), "broken metadata is refused, never a guess: {e}");
    assert!(t.auth.requests().is_empty());
}

#[tokio::test]
async fn the_metadata_named_on_another_origin_is_refused_and_not_fetched() {
    let t = two().await;
    let ab = t.auth.base.clone();
    t.mcp.with(|c| c.www_authenticate = Some(format!(r#"Bearer resource_metadata="{ab}/.well-known/oauth-protected-resource""#)));
    let e = t.r.mcp.oauth_prepare("gozd", None).await.unwrap_err();
    assert!(e.contains("another address") && e.contains(&ab), "{e}");
    assert!(t.auth.requests().is_empty(), "the other origin got nothing");
    t.mcp.with(|c| {
        c.www_authenticate = Some(format!(r#"Bearer resource_metadata="{}/.well-known/oauth-protected-resource""#, "http://127.0.0.1:1"));
    });
    assert!(t.r.mcp.oauth_prepare("gozd", None).await.unwrap_err().contains("another address"), "another port is another origin");
}

#[tokio::test]
async fn an_issuer_that_differs_from_where_the_metadata_was_fetched_is_refused() {
    let t = two().await;
    let c = confirm_of(t.r.mcp.oauth_prepare("gozd", None).await.unwrap());
    t.auth.with(|a| {
        a.meta.insert("issuer".into(), json!("http://127.0.0.1:1"));
    });
    let e = t.r.mcp.oauth_prepare("gozd", yes(&c)).await.unwrap_err();
    assert!(e.contains("says it is http://127.0.0.1:1") && e.contains("refused"), "{e}");
    assert_eq!(t.auth.count("/register") + t.auth.count("/token"), 0);
}

#[tokio::test]
async fn an_http_endpoint_is_refused_without_the_test_seam() {
    let t = two().await;
    t.r.mcp.oauth.set_http_loopback(false);
    let e = t.r.mcp.oauth_prepare("gozd", None).await.unwrap_err();
    assert!(e.contains("not an https address"), "{e}");
    assert!(t.auth.requests().is_empty());
    t.r.mcp.oauth.set_http_loopback(true);
    let c = confirm_of(t.r.mcp.oauth_prepare("gozd", None).await.unwrap());
    t.auth.with(|a| {
        a.meta.insert("token_endpoint".into(), json!("http://auth.example/token"));
    });
    assert!(t.r.mcp.oauth_prepare("gozd", yes(&c)).await.unwrap_err().contains("token endpoint of the sign-in server is not an https address"), "an http endpoint of a public host, seam or not");
}

#[tokio::test]
async fn a_sign_in_server_without_s256_is_refused() {
    let t = two().await;
    let c = confirm_of(t.r.mcp.oauth_prepare("gozd", None).await.unwrap());
    t.auth.with(|a| {
        a.meta.insert("code_challenge_methods_supported".into(), json!(["plain"]));
    });
    assert!(t.r.mcp.oauth_prepare("gozd", yes(&c)).await.unwrap_err().contains("PKCE with S256"));
    t.auth.with(|a| {
        a.meta.insert("code_challenge_methods_supported".into(), serde_json::Value::Null);
    });
    assert!(matches!(t.r.mcp.oauth_prepare("gozd", None).await.unwrap(), Step::Ready(_)), "not listed at all: PKCE is still sent");
}

#[tokio::test]
async fn endpoints_on_a_third_origin_ask_again_naming_every_origin() {
    let t = two().await;
    let c = confirm_of(t.r.mcp.oauth_prepare("gozd", None).await.unwrap());
    t.auth.with(|a| {
        a.meta.insert("authorization_endpoint".into(), json!("http://localhost:1/authorize"));
    });
    let again = confirm_of(t.r.mcp.oauth_prepare("gozd", yes(&c)).await.unwrap());
    assert_eq!(again.origins, [t.auth.base.clone(), "http://localhost:1".to_string()]);
    assert_eq!((again.auth_origin.as_str(), again.token_origin.clone()), ("http://localhost:1", Some(t.auth.base.clone())), "the browser's origin, and the token's apart");
    assert!(again.sentence.contains("sign in at http://localhost:1") && again.sentence.contains(&format!("Tokens are fetched from {}.", t.auth.base)), "{}", again.sentence);
    assert!(again.local_hosts.contains(&"localhost".to_string()), "a local host is named for the tick");
    assert!(matches!(t.r.mcp.oauth_prepare("gozd", yes(&again)).await.unwrap(), Step::Ready(_)));
}

#[tokio::test]
async fn a_sign_in_server_on_a_local_address_needs_the_owners_tick_for_that_host() {
    let (guard, _) = crate::mcp_client::address::tests::guard(vec![vec!["93.184.216.34"]]);
    let t = two_with(Some(Arc::new(guard))).await;
    let c = confirm_of(t.r.mcp.oauth_prepare("gozd", None).await.unwrap());
    assert_eq!(c.local_hosts, ["127.0.0.1"], "the confirmation says the host needs the tick");
    let asked = confirm_of(t.r.mcp.oauth_prepare("gozd", yes(&c)).await.unwrap());
    assert_eq!(asked.origins, std::slice::from_ref(&t.auth.base), "a yes without the tick: refused by the guard and asked again");
    assert!(t.auth.requests().is_empty(), "no request reached it");
    let ticked = Some(Approve { origins: asked.origins.clone(), local: true });
    assert!(matches!(t.r.mcp.oauth_prepare("gozd", ticked).await.unwrap(), Step::Ready(_)));
}

#[tokio::test]
async fn scopes_come_from_the_challenge_else_from_the_resource_metadata() {
    let t = two().await;
    let (b, ab) = (t.base.clone(), t.auth.base.clone());
    t.mcp.with(|c| c.www_authenticate = Some(format!(r#"Bearer resource_metadata="{b}/.well-known/oauth-protected-resource", scope="files:read files:write""#)));
    assert_eq!(confirm_of(t.r.mcp.oauth_prepare("gozd", None).await.unwrap()).scopes, ["files:read", "files:write"]);
    t.mcp.with(|c| {
        c.www_authenticate = Some(format!(r#"Bearer resource_metadata="{b}/.well-known/oauth-protected-resource""#));
        c.prm = Some(json!({"authorization_servers": [ab], "scopes_supported": ["mcp"]}));
    });
    assert_eq!(confirm_of(t.r.mcp.oauth_prepare("gozd", None).await.unwrap()).scopes, ["mcp"]);
    t.mcp.with(|c| c.prm = Some(json!({"authorization_servers": [ab]})));
    assert!(confirm_of(t.r.mcp.oauth_prepare("gozd", None).await.unwrap()).scopes.is_empty(), "none named: none asked");
}

#[tokio::test]
async fn the_resource_metadata_must_be_for_this_server_and_name_an_authorization_server() {
    let t = two().await;
    let ab = t.auth.base.clone();
    t.mcp.with(|c| c.prm = Some(json!({"resource": "https://other.example/mcp", "authorization_servers": [ab]})));
    assert!(t.r.mcp.oauth_prepare("gozd", None).await.unwrap_err().contains("not for this server"));
    t.mcp.with(|c| c.prm = Some(json!({"authorization_servers": []})));
    assert!(t.r.mcp.oauth_prepare("gozd", None).await.unwrap_err().contains("authorization_servers"));
    t.mcp.with(|c| {
        c.accept = None;
        c.www_authenticate = None;
    });
    assert!(t.r.mcp.oauth_prepare("gozd", None).await.unwrap_err().contains("does not ask for a sign-in"));
    assert!(t.auth.requests().is_empty());
}
