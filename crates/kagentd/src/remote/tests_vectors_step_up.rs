//! The part `stepUp` of `docs/specs/remote-vectors.json` (remote-app.md section 3.3): one signed request, one signed approval, and what the
//! daemon says when one byte of each part is another. The daemon's own check judges every one of them.

use axum::body::Body;
use axum::extract::{OriginalUri, Request};
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use chrono::DateTime;
use kagent_core::audit::remote::RemoteOrigin;
use kagent_core::permission::PermissionBroker;
use kagent_core::remote::step_up::{content, sha256, Allow, Challenge, Now, Subject};
use ring::rand::SystemRandom;
use tokio_util::sync::CancellationToken;

use super::tests::{rig, PHONE};
use super::tests_step_up::card;
use super::tests_vectors::{key, on_disk, public, DEVICE_KEY, MACHINE, STEP_UP_KEY};
use super::*;

const NONCE: &str = "000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f";
/// When both were asked: 2027-01-01T00:00:00Z.
const ASKED: i64 = 1_798_761_600;
const METHOD: &str = "PUT";
const TARGET: &str = "/api/hooks/h1?note=a%20b";
/// Not ASCII only, and spaced as no serializer would: the bytes are hashed as they are sent.
const BODY: &str = "{\"name\": \"\u{17e}\",  \"on\": true}";
const YES: &str = r#"{"decision":"allowOnce"}"#;
const REQUEST: &str = "su_0000000000000001";
const APPROVAL: &str = "su_0000000000000002";

fn now() -> Now {
    Now { wall: DateTime::from_timestamp(ASKED, 0).unwrap(), steady: std::time::Instant::now() }
}

fn phone() -> RemoteOrigin {
    RemoteOrigin { device: PHONE.into(), name: "Pixel".into(), remote_session: Some("rs_5e6f7a8b".into()), ..Default::default() }
}

fn shown() -> String {
    content(&card()).unwrap()
}

fn challenge(id: &str) -> Challenge {
    let (subject, digest) = match id {
        REQUEST => (Subject::Request { method: METHOD.into(), target: TARGET.into() }, sha256(BODY.as_bytes())),
        _ => (Subject::Approval { request_id: card().request_id, decision: Allow::AllowOnce }, sha256(shown().as_bytes())),
    };
    Challenge::fixed(subject, digest, &phone(), now(), id.into(), NONCE.into()).unwrap()
}

/// Another character in the place of the one at `at`.
fn other(text: &str, at: usize) -> String {
    let mut bytes = text.as_bytes().to_vec();
    bytes[at] = if bytes[at] == b'A' { b'B' } else { b'A' };
    String::from_utf8(bytes).unwrap()
}

/// The whole part with these signatures: of the request, the approval, and the request by the device key.
fn part([request, approval, by_device]: [&str; 3]) -> Value {
    let one = |id: &str, ask: Value, content: String, signature: &str, method: &str, target: &str, body: &str| {
        let c = challenge(id);
        json!({
            "ask": ask,
            "answer": {"challengeId": id, "content": content, "statement": c.statement(MACHINE), "expiresAt": c.expires()},
            "digest": c.digest(), "signature": signature, "header": format!("{id}.{signature}"),
            "send": {"method": method, "target": target, "body": body},
        })
    };
    let answer_at = format!("/api/approvals/{}", card().request_id);
    let ask = json!({"kind": "request", "method": METHOD, "target": TARGET, "bodySha256": sha256(BODY.as_bytes())});
    let of_request = one(REQUEST, ask, String::new(), request, METHOD, TARGET, BODY);
    let ask = json!({"kind": "approval", "requestId": card().request_id, "decision": "allowOnce"});
    let of_card = one(APPROVAL, ask, shown(), approval, "POST", &answer_at, YES);
    let case = |what: &str, of: &str, code: &str, change: Value| json!({"what": what, "of": of, "change": change, "code": code});
    let header = |id: &str, signature: &str| json!({"header": format!("{id}.{signature}")});
    json!({
        "inputs": {"machine": MACHINE, "device": PHONE, "nonce": NONCE, "askedAt": now().wall, "stepUpKey": public(&key(STEP_UP_KEY)), "deviceKey": public(&key(DEVICE_KEY))},
        "headerName": step_up::HEADER,
        "request": of_request,
        "approval": of_card,
        "refused": [
            case("another method", "request", "step_up_mismatch", json!({"method": "PUU"})),
            case("one byte of the path", "request", "step_up_mismatch", json!({"target": TARGET.replace("h1", "h2")})),
            case("one byte of the query", "request", "step_up_mismatch", json!({"target": TARGET.replace("a%20b", "a%20c")})),
            case("one byte of the body", "request", "step_up_mismatch", json!({"body": BODY.replace("  ", " \t")})),
            case("one character of the challenge id", "request", "step_up_unknown", header("su_0000000000000003", request)),
            case("one character of the signature", "request", "step_up_bad_signature", header(REQUEST, &other(request, 20))),
            case("signed by the device key", "request", "step_up_bad_signature", header(REQUEST, by_device)),
            case("the signature of the approval", "request", "step_up_bad_signature", header(REQUEST, approval)),
            case("padding after the signature", "request", "step_up_unknown", header(REQUEST, &format!("{request}="))),
            case("another decision", "approval", "step_up_mismatch", json!({"body": r#"{"decision":"allowAlways"}"#})),
            case("one byte of the request id", "approval", "step_up_mismatch", json!({"target": "/api/approvals/r-2"})),
            case("one byte of the card as it waits now", "approval", "step_up_mismatch", json!({"content": shown().replace("upgrade 3", "upgrade 4")})),
        ],
    })
}

fn sign(by: &str, id: &str) -> String {
    URL_SAFE_NO_PAD.encode(key(by).sign(&SystemRandom::new(), challenge(id).statement(MACHINE).as_bytes()).unwrap())
}

/// With new signatures, to be written.
pub fn made() -> Value {
    part([&sign(STEP_UP_KEY, REQUEST), &sign(STEP_UP_KEY, APPROVAL), &sign(DEVICE_KEY, REQUEST)])
}

/// What the code makes with the signatures of the file.
pub fn again(have: &Value) -> Value {
    let by_device = have["refused"].as_array().unwrap().iter().find(|c| c["what"] == "signed by the device key").unwrap()["change"]["header"].as_str().unwrap();
    part([have["request"]["signature"].as_str().unwrap(), have["approval"]["signature"].as_str().unwrap(), by_device.split_once('.').unwrap().1])
}

/// What the daemon's check says to `sent`, with this card waiting.
async fn judged(id: &str, sent: &Value, header: &str, waits: kagent_core::permission::ApprovalRequest) -> &'static str {
    let r = rig();
    r.list(|f| {
        f.machine = MACHINE.into();
        f.devices[0].step_up_key = public(&key(STEP_UP_KEY));
    });
    let broker = PermissionBroker::new(broadcast::channel(4).0, Duration::from_secs(20));
    r.remote.answers_cards_of(broker.clone());
    let cards = broker.clone();
    let waiting = tokio::spawn(async move { cards.request_answered(waits, &CancellationToken::new()).await });
    while broker.pending().is_empty() {
        tokio::task::yield_now().await;
    }
    r.remote.challenges.add(challenge(id));
    let target = sent["target"].as_str().unwrap();
    let mut req = Request::builder().method(sent["method"].as_str().unwrap()).uri(target).header(step_up::HEADER, header).body(Body::from(sent["body"].as_str().unwrap().to_string())).unwrap();
    req.extensions_mut().insert(OriginalUri(target.parse().unwrap()));
    let route = if target.starts_with("/api/approvals/") { "/api/approvals/{id}" } else { "/api/hooks/{id}" };
    let said = r.remote.step_up(&phone(), route, req, now()).await;
    waiting.abort();
    said.map_or_else(|why| why.code(), |_| "accepted")
}

#[tokio::test]
async fn the_daemon_judges_every_step_up_of_the_file_as_the_file_says() {
    let have = on_disk()["stepUp"].clone();
    for (name, id) in [("request", REQUEST), ("approval", APPROVAL)] {
        assert_eq!(judged(id, &have[name]["send"], have[name]["header"].as_str().unwrap(), card()).await, "accepted", "{name}");
    }
    let refused = have["refused"].as_array().unwrap();
    assert_eq!(refused.len(), 12);
    for case in refused {
        let of = case["of"].as_str().unwrap();
        let id = if of == "request" { REQUEST } else { APPROVAL };
        let (mut sent, change) = (have[of]["send"].clone(), &case["change"]);
        for part in ["method", "target", "body"] {
            if change[part].is_string() {
                sent[part] = change[part].clone();
            }
        }
        let header = change["header"].as_str().or(have[of]["header"].as_str()).unwrap();
        let mut waits = card();
        if let Some(text) = change["content"].as_str() {
            waits.summary = "upgrade 4 packages".into();
            assert_eq!(content(&waits).unwrap(), text);
        }
        assert_eq!(judged(id, &sent, header, waits).await, case["code"].as_str().unwrap(), "{}", case["what"]);
    }
}
