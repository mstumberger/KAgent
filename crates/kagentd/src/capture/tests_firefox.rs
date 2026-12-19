//! The Firefox origin (extension.md section 12.2): `moz-extension://<uuid>` pairs like a Chrome extension, with the code, and its key works
//! from that one origin only. A web page, another Firefox extension, a Chrome key and an unpaired UUID are refused.

use reqwest::Method;
use serde_json::{json, Value};

use super::tests::{no_wildcard, origin, rig, OTHER_ID};
use super::{http, EXTENSION_ID};

/// The UUID of the Firefox extension that pairs, and of another one in the same browser.
const FF: &str = "2c127fa4-62c7-7e4f-90e5-472b45eecfdc";
const FF_OTHER: &str = "944cfddf-7a95-3c47-bd9a-663b3ce8d699";

fn ff_origin(uuid: &str) -> String {
    format!("moz-extension://{uuid}")
}

#[tokio::test]
async fn a_firefox_extension_pairs_with_the_code_and_its_key_works_from_its_origin() {
    let r = rig().await;
    assert_eq!(origin(FF), ff_origin(FF));
    let key = r.pair_as(FF).await;
    assert_eq!(http::view(&r.cap)["keys"][0]["extensionId"], FF, "the key is bound to the UUID");
    let res = r.with_key(Method::GET, "/api/capture/projects", &key, Some(&ff_origin(FF))).send().await.unwrap();
    assert_eq!(res.status(), 200);
    assert_eq!(res.headers()["access-control-allow-origin"], ff_origin(FF).as_str());
    no_wildcard(&res);
    let get = r.with_key(Method::GET, "/api/capture/projects", &key, None).header("x-kagent-extension", FF).send().await.unwrap();
    assert_eq!(get.status(), 200, "a GET without Origin and with its own UUID as the id header");
    let post = r.with_key(Method::POST, "/api/capture", &key, Some(&ff_origin(FF))).body("{}").send().await.unwrap();
    assert_eq!(post.status(), 400, "a POST from its origin passes the door (the empty body is then refused as a capture)");
    let pre = r.req(Method::OPTIONS, "/api/capture").header("origin", ff_origin(FF)).header("access-control-request-method", "POST").send().await.unwrap();
    assert_eq!(pre.status(), 204);
    assert_eq!(pre.headers()["access-control-allow-origin"], ff_origin(FF).as_str());
    no_wildcard(&pre);
}

#[tokio::test]
async fn a_firefox_key_is_refused_from_every_other_origin() {
    let r = rig().await;
    let key = r.pair_as(FF).await;
    let others = [
        None,
        Some("https://example.com".to_string()),
        Some("null".into()),
        Some("http://127.0.0.1:7878".into()),
        Some(ff_origin(FF_OTHER)),
        Some(format!("{}/", ff_origin(FF))),
        Some(ff_origin(&FF.to_uppercase())),
        Some(format!("chrome-extension://{FF}")),
        Some(origin(EXTENSION_ID)),
    ];
    for o in others {
        for method in [Method::GET, Method::POST] {
            let path = if method == Method::GET { "/api/capture/projects" } else { "/api/capture" };
            let res = r.with_key(method.clone(), path, &key, o.as_deref()).body("{}").send().await.unwrap();
            assert_eq!(res.status(), 403, "{method} {o:?}");
            assert!(!res.headers().contains_key("access-control-allow-origin"), "{method} {o:?}");
        }
    }
    let foreign_header = r.with_key(Method::GET, "/api/capture/projects", &key, None).header("x-kagent-extension", FF_OTHER).send().await.unwrap();
    assert_eq!(foreign_header.status(), 403, "another extension's UUID as the id header");
    let post = r.with_key(Method::POST, "/api/capture", &key, None).header("x-kagent-extension", FF).body("{}").send().await.unwrap();
    assert_eq!(post.status(), 403, "a POST needs the Origin, in Firefox too");
}

#[tokio::test]
async fn a_chrome_key_does_not_work_from_a_firefox_origin_and_an_unpaired_uuid_gets_nothing() {
    let r = rig().await;
    let chrome_key = r.pair_as(EXTENSION_ID).await;
    let res = r.with_key(Method::GET, "/api/capture/projects", &chrome_key, Some(&ff_origin(FF))).send().await.unwrap();
    assert_eq!(res.status(), 403, "a Chrome key from a Firefox origin");
    let pre = r.req(Method::OPTIONS, "/api/capture/projects").header("origin", ff_origin(FF)).header("access-control-request-headers", "x-kagent-extension").send().await.unwrap();
    assert_eq!(pre.status(), 403, "no preflight for a UUID that was never paired");
    assert!(!pre.headers().contains_key("access-control-allow-origin"));
    let no_key = r.req(Method::GET, "/api/capture/projects").header("origin", ff_origin(FF)).send().await.unwrap();
    assert_eq!(no_key.status(), 401, "a Firefox origin without a key");
}

#[tokio::test]
async fn pairing_from_firefox_needs_the_uuid_of_its_own_origin_and_a_well_formed_one() {
    let r = rig().await;
    let code = http::new_code(&r.cap).unwrap()["code"].as_str().unwrap().to_string();
    let pair = |o: String, id: &str| r.req(Method::POST, "/api/capture/pair").header("origin", o).json(&json!({"code": code, "extensionId": id})).send();
    assert_eq!(pair(ff_origin(FF_OTHER), FF).await.unwrap().status(), 403, "the body's UUID is not the origin's");
    assert_eq!(pair(ff_origin(FF), OTHER_ID).await.unwrap().status(), 403, "a Chrome id in the body from a Firefox origin");
    for bad in [ff_origin(&FF.to_uppercase()), format!("moz-extension://{{{FF}}}"), format!("chrome-extension://{FF}"), "moz-extension://short".into()] {
        let res = pair(bad.clone(), FF).await.unwrap();
        assert_eq!(res.status(), 403, "{bad}");
        assert!(!res.headers().contains_key("access-control-allow-origin"), "{bad}");
    }
    assert!(http::view(&r.cap)["pairing"].is_object(), "none of that used the code up");
    let res = pair(ff_origin(FF), FF).await.unwrap();
    assert_eq!(res.status(), 200);
    assert_eq!(res.headers()["access-control-allow-origin"], ff_origin(FF).as_str());
    let body: Value = res.json().await.unwrap();
    assert!(body["key"].as_str().unwrap().starts_with("kc_") && body["extensionId"] == FF);
}
