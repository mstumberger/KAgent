//! Step-up through the production door (remote.md section 9): the challenge, the signed request, once, and the card it allows.

use axum::extract::{Path as Segment, State};
use axum::routing::{delete, post, put};
use axum::{Extension, Json, Router};
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use kagent_core::permission::{ApprovalDecision, ApprovalRequest, PermissionBroker};
use kagent_core::remote::pair::P256;
use kagent_core::remote::step_up::{sha256, Now, StepUpProof};
use kagent_core::tool::Risk;
use ring::rand::SystemRandom;
use ring::signature::{EcdsaKeyPair, KeyPair, ECDSA_P256_SHA256_ASN1_SIGNING};
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;

use super::devices::Standing;
use super::failures::MOST_FAILURES;
use super::step_up::Ask;
use super::tests::{device, rig, Rig, PHONE};
use super::tests_door::{auth, Answer, OWNER};
use super::*;

pub const OTHER: &str = "d_00000002";
const SESSION: &str = "rs_00000001";
const CHALLENGE: &str = "/api/remote/step-up/challenge";

pub struct Key(EcdsaKeyPair);

impl Key {
    pub fn new() -> Self {
        let random = SystemRandom::new();
        let made = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_ASN1_SIGNING, &random).unwrap();
        Self(EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_ASN1_SIGNING, made.as_ref(), &random).unwrap())
    }

    pub fn public(&self) -> String {
        URL_SAFE_NO_PAD.encode([&P256[..], self.0.public_key().as_ref()].concat())
    }

    /// The header for a challenge as the daemon answered it.
    pub fn header(&self, challenge: &Value) -> String {
        let signature = self.0.sign(&SystemRandom::new(), challenge["statement"].as_str().unwrap().as_bytes()).unwrap();
        format!("{}.{}", challenge["challengeId"].as_str().unwrap(), URL_SAFE_NO_PAD.encode(signature))
    }
}

/// What the handlers did: each body as it came to them.
type Done = Arc<Mutex<Vec<String>>>;

pub struct Desk {
    r: Rig,
    /// The Gateway key in force.
    gateway: String,
    pub step_up: Key,
    pub device: Key,
    pub others: Key,
    pub broker: Arc<PermissionBroker>,
    done: Done,
    base: String,
    server: JoinHandle<()>,
}

impl Drop for Desk {
    fn drop(&mut self) {
        self.server.abort();
    }
}

async fn does(State(done): State<Done>, body: String) -> String {
    done.lock().unwrap().push(body.clone());
    body
}

async fn fails(State(done): State<Done>, body: String) -> axum::http::StatusCode {
    done.lock().unwrap().push(body);
    axum::http::StatusCode::INTERNAL_SERVER_ERROR
}

impl Desk {
    pub async fn new() -> Self {
        let r = rig();
        let (step_up, device_key, others) = (Key::new(), Key::new(), Key::new());
        r.list(|f| {
            (f.devices[0].step_up_key, f.devices[0].tls_key) = (step_up.public(), device_key.public());
            f.devices.push(super::devices::Device { step_up_key: others.public(), ..device(OTHER, "Tablet") });
        });
        let gateway = auth(&r.issue());
        let broker = PermissionBroker::new(broadcast::channel(16).0, Duration::from_secs(20));
        r.remote.answers_cards_of(broker.clone());
        let done = Done::default();
        let cards = broker.clone();
        // The body of the handler of the daemon, on a broker of its own.
        let approvals = move |Segment(id): Segment<String>, proof: Option<Extension<StepUpProof>>, Json(body): Json<Value>| async move { crate::api::answer_card(&cards, &id, &body, proof.as_ref().map(|p| &p.0)) };
        let api = Router::new()
            .route("/hooks", post(does).put(does))
            .route("/hooks/{id}", put(does).delete(does))
            .route("/sentinel/rebaseline", post(fails))
            .route("/settings", put(does))
            .route("/sessions", post(does))
            .route("/agents/{name}", delete(does))
            .with_state(done.clone())
            .route("/approvals/{id}", post(approvals))
            .merge(http::routes(r.remote.clone()));
        let app = Router::new().nest("/api", crate::server::guard_api(api, (Arc::new(OWNER.to_string()), r.remote.clone())));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        Self { r, gateway, step_up, device: device_key, others, broker, done, base, server }
    }

    pub async fn send(&self, headers: &[(&str, &str)], method: &str, target: &str, body: &str) -> Answer {
        let mut req = reqwest::Client::new().request(method.parse().unwrap(), format!("{}{target}", self.base)).header("content-type", "application/json").body(body.to_string());
        for (k, v) in headers {
            req = req.header(*k, *v);
        }
        let res = req.send().await.unwrap();
        let status = res.status().as_u16();
        let text = res.text().await.unwrap();
        Answer(status, serde_json::from_str(&text).unwrap_or(Value::String(text)))
    }

    pub async fn as_device(&self, id: &str, step_up: Option<&str>, method: &str, target: &str, body: &str) -> Answer {
        let mut headers = vec![("authorization", self.gateway.as_str()), ("x-kagent-device", id), ("x-kagent-remote-session", SESSION)];
        headers.extend(step_up.map(|s| (step_up::HEADER, s)));
        self.send(&headers, method, target, body).await
    }

    pub async fn phone(&self, step_up: Option<&str>, method: &str, target: &str, body: &str) -> Answer {
        self.as_device(PHONE, step_up, method, target, body).await
    }

    /// The daemon's challenge for this request.
    pub async fn asks(&self, method: &str, target: &str, body: &str) -> Value {
        let ask = json!({"kind": "request", "method": method, "target": target, "bodySha256": sha256(body.as_bytes())});
        let Answer(status, answer) = self.phone(None, "POST", CHALLENGE, &ask.to_string()).await;
        assert_eq!(status, 200, "{answer}");
        answer
    }

    pub async fn asks_card(&self, decision: &str) -> Value {
        let Answer(status, answer) = self.phone(None, "POST", CHALLENGE, &json!({"kind": "approval", "requestId": "r-1", "decision": decision}).to_string()).await;
        assert_eq!(status, 200, "{answer}");
        answer
    }

    pub async fn card_up(&self, request: ApprovalRequest) -> JoinHandle<(ApprovalDecision, kagent_core::permission::ApprovalVia, Option<kagent_core::audit::remote::RemoteOrigin>)> {
        let broker = self.broker.clone();
        let wait = tokio::spawn(async move { broker.request_answered(request, &CancellationToken::new()).await });
        while self.broker.pending().is_empty() {
            tokio::task::yield_now().await;
        }
        wait
    }

    pub fn ran(&self) -> Vec<String> {
        std::mem::take(&mut *self.done.lock().unwrap())
    }

    pub fn failures(&self) -> u32 {
        self.r.remote.devices.all().iter().find(|d| d.id == PHONE).map_or(0, |d| d.failures)
    }

    /// The count of failures begins again, so a test of many refusals is neither slowed nor unpaired.
    pub fn forgive(&self) {
        self.r.remote.step_up_accepted(PHONE);
    }

    pub fn step_ups(&self) -> Vec<Value> {
        self.r.notes().into_iter().filter(|n| n["event"] == "stepUp").collect()
    }
}

pub fn card() -> ApprovalRequest {
    ApprovalRequest {
        request_id: "r-1".into(), session_id: "s".into(), call_id: "c".into(), tool: "package".into(), kind: Default::default(), input: json!({"upgrade": true}), summary: "upgrade 3 packages".into(),
        reason: String::new(), risk: Risk::High, privileged: true, destructive: false, can_remember: false, rule_key: String::new(), preview: None, agent: None, root_action: false, voice_ok: false, click_only: false, widens: false,
    }
}

#[tokio::test]
async fn a_signed_request_is_carried_out_once_with_the_bytes_that_were_signed() {
    let d = Desk::new().await;
    let body = "{\"a\": 1,  \"\u{17e}\": [ ]}";
    assert_eq!(d.phone(None, "POST", "/api/hooks?x=%2F", body).await.code(), (403, "step_up_required"));
    let asked = d.asks("POST", "/api/hooks?x=%2F", body).await;
    assert_eq!(asked["content"], "");
    let statement = asked["statement"].as_str().unwrap();
    assert!(statement.contains(&format!("\ndevice: {PHONE}\nkind: request\nsubject: POST /api/hooks?x=%2F\ndecision: -\ndigest: {}\n", sha256(body.as_bytes()))), "{statement}");
    let header = d.step_up.header(&asked);
    let done = d.phone(Some(&header), "POST", "/api/hooks?x=%2F", body).await;
    assert_eq!((done.0, d.ran()), (200, vec![body.to_string()]), "the handler gets the signed bytes");
    assert_eq!(d.phone(Some(&header), "POST", "/api/hooks?x=%2F", body).await.code(), (403, "step_up_unknown"), "a replay");
    assert!(d.ran().is_empty());

    // Used up also when the action fails.
    let header = d.step_up.header(&d.asks("POST", "/api/sentinel/rebaseline", "{}").await);
    assert_eq!(d.phone(Some(&header), "POST", "/api/sentinel/rebaseline", "{}").await.0, 500);
    assert_eq!(d.phone(Some(&header), "POST", "/api/sentinel/rebaseline", "{}").await.code(), (403, "step_up_unknown"));
    assert_eq!(d.ran().len(), 1);

    // A body that is empty.
    let header = d.step_up.header(&d.asks("DELETE", "/api/agents/coder", "").await);
    assert_eq!(d.phone(Some(&header), "DELETE", "/api/agents/coder", "").await.0, 200);

    // Settings: a protected key needs it, over the exact bytes; an ordinary one does not, and a right Step-up on it is taken.
    assert_eq!(d.phone(None, "PUT", "/api/settings", r#"{"permissionMode":"full"}"#).await.code(), (403, "step_up_required"));
    for patch in [r#"{"permissionMode":"full"}"#, r#"{"theme":"dark"}"#] {
        let header = d.step_up.header(&d.asks("PUT", "/api/settings", patch).await);
        assert_eq!(d.phone(Some(&header), "PUT", "/api/settings", patch).await.0, 200, "{patch}");
    }
    d.ran();
    let lines = d.step_ups();
    assert_eq!(lines[0], json!({"event": "stepUp", "device": {"id": PHONE, "name": "Pixel"}, "remoteSession": SESSION, "given": true, "subject": "POST /api/hooks"}));
    assert_eq!((&lines[1]["given"], &lines[1]["code"]), (&json!(false), &json!("step_up_unknown")));
    let text = d.r.audit_text();
    let nonce = statement.split("nonce: ").nth(1).unwrap().split('\n').next().unwrap();
    for secret in [nonce, header.split('.').nth(1).unwrap(), asked["challengeId"].as_str().unwrap(), &sha256(body.as_bytes()), "x=%2F"] {
        assert!(!text.contains(secret), "the audit log holds {secret}");
    }
}

/// Every row of section 9.4. Nothing ran, and the challenge is used up by the try: the right request with it is refused after it.
#[tokio::test]
async fn each_wrong_step_up_has_its_code_and_uses_the_challenge_up() {
    let d = Desk::new().await;
    let (method, target, body) = ("PUT", "/api/hooks/h1?a=1", r#"{"a":1}"#);
    for (case, code) in [
        ("another method", "step_up_mismatch"),
        ("another path", "step_up_mismatch"),
        ("another query", "step_up_mismatch"),
        ("a path spelled otherwise", "step_up_mismatch"),
        ("another body", "step_up_mismatch"),
        ("the device key", "step_up_bad_signature"),
        ("another phone's key", "step_up_bad_signature"),
        ("a signature that is none", "step_up_bad_signature"),
        ("another phone", "step_up_unknown"),
        ("another Remote session", "step_up_unknown"),
    ] {
        let asked = d.asks(method, target, body).await;
        let right = d.step_up.header(&asked);
        let id = asked["challengeId"].as_str().unwrap();
        let refused = match case {
            "another method" => d.phone(Some(&right), "DELETE", target, body).await,
            "another path" => d.phone(Some(&right), method, "/api/hooks/h2?a=1", body).await,
            "another query" => d.phone(Some(&right), method, "/api/hooks/h1?a=2", body).await,
            "a path spelled otherwise" => d.phone(Some(&right), method, "/api/hooks/%681?a=1", body).await,
            "another body" => d.phone(Some(&right), method, target, r#"{"a":2}"#).await,
            "the device key" => d.phone(Some(&d.device.header(&asked)), method, target, body).await,
            "another phone's key" => d.phone(Some(&d.others.header(&asked)), method, target, body).await,
            "a signature that is none" => d.phone(Some(&format!("{id}.AAAA")), method, target, body).await,
            "another phone" => d.as_device(OTHER, Some(&d.others.header(&asked)), method, target, body).await,
            _ => {
                let headers = [("authorization", d.gateway.as_str()), ("x-kagent-device", PHONE), ("x-kagent-remote-session", "rs_00000002"), (step_up::HEADER, right.as_str())];
                d.send(&headers, method, target, body).await
            }
        };
        assert_eq!(refused.code(), (403, code), "{case}");
        assert_eq!(d.failures(), u32::from(case != "another phone"), "{case}: it counts for who tried");
        assert_eq!(d.phone(Some(&right), method, target, body).await.code(), (403, "step_up_unknown"), "{case}: used up");
        assert!(d.ran().is_empty(), "{case}");
        d.forgive();
    }
    // Headers that are none, also on a request that needs no Step-up; two of them.
    let right = d.step_up.header(&d.asks(method, target, body).await);
    for odd in ["", "x", "su_0123456789abcdef", "su_0123456789abcdef.AAAA", &"a".repeat(5000)] {
        assert_eq!(d.phone(Some(odd), "POST", "/api/sessions", "{}").await.code(), (403, "step_up_unknown"));
        d.forgive();
    }
    let twice = [("authorization", d.gateway.as_str()), ("x-kagent-device", PHONE), ("x-kagent-remote-session", SESSION), (step_up::HEADER, right.as_str()), (step_up::HEADER, right.as_str())];
    assert_eq!(d.send(&twice, method, target, body).await.code(), (403, "step_up_unknown"));
    assert!(d.ran().is_empty());
    d.forgive();
    // The try with two headers read none of them.
    assert_eq!(d.phone(Some(&right), method, target, body).await.0, 200);
}

#[tokio::test]
async fn the_window_and_a_phone_that_is_out_cannot_use_one() {
    let d = Desk::new().await;
    let asked = d.asks("POST", "/api/hooks", "{}").await;
    let header = d.step_up.header(&asked);
    let owner = auth(OWNER);
    // With the owner's token the header is nothing: no check, no use, no challenge.
    assert_eq!(d.send(&[("authorization", &owner), ("x-kagent-device", PHONE), (step_up::HEADER, &header)], "POST", "/api/hooks", "other").await.0, 200);
    assert_eq!(d.send(&[("authorization", &owner), (step_up::HEADER, "nonsense")], "POST", "/api/hooks", "{}").await.0, 200);
    assert_eq!(d.send(&[("authorization", &owner)], "POST", CHALLENGE, r#"{"kind":"request"}"#).await.code(), (403, "forbidden"));
    assert_eq!(d.send(&[("authorization", "Bearer at_0123"), (step_up::HEADER, &header)], "POST", "/api/hooks", "{}").await.code(), (403, "forbidden"));
    assert_eq!(d.send(&[(step_up::HEADER, &header)], "POST", "/api/hooks", "{}").await.0, 401);
    assert_eq!(d.ran().len(), 2);
    assert!(d.step_ups().is_empty());

    // Off and on again: what was asked before is forgotten.
    d.r.mode(json!("off"));
    assert_eq!(d.phone(Some(&header), "POST", "/api/hooks", "{}").await.code(), (403, "remote_off"));
    d.r.mode(json!("lan"));
    assert_eq!(d.phone(Some(&header), "POST", "/api/hooks", "{}").await.0, 200, "the settings alone were changed here, nothing was cut off");
    d.ran();
    let header = d.step_up.header(&d.asks("POST", "/api/hooks", "{}").await);
    d.r.remote.cut_off();
    assert_eq!(d.phone(Some(&header), "POST", "/api/hooks", "{}").await.code(), (403, "step_up_unknown"));
    let header = d.step_up.header(&d.asks("POST", "/api/hooks", "{}").await);
    d.r.remote.revoke_device(PHONE.into(), None).await.unwrap();
    assert_eq!(d.phone(Some(&header), "POST", "/api/hooks", "{}").await.code(), (403, "device_revoked"));
    assert!(d.ran().is_empty());
}

#[tokio::test]
async fn what_a_challenge_is_made_for() {
    let d = Desk::new().await;
    let empty = sha256(b"");
    let ask = |body: Value| {
        let d = &d;
        async move { d.phone(None, "POST", CHALLENGE, &body.to_string()).await.code().0 }
    };
    let request = |method: &str, target: &str| json!({"kind": "request", "method": method, "target": target, "bodySha256": empty});
    for (method, target) in [("POST", "/api/hooks"), ("DELETE", "/api/hooks/x?y=z"), ("PUT", "/api/settings"), ("POST", "/api/sentinel/rebaseline"), ("POST", "/api/sessions")] {
        assert_eq!(ask(request(method, target)).await, 200, "{method} {target}");
    }
    for (method, target) in [("GET", "/api/hooks"), ("POST", "/api/sessions/s/messages"), ("POST", "/api/remote/key"), ("POST", "/api/approvals/r-1"), ("PUT", "/api/hooks/"), ("PUT", "/api/hooks/a b"), ("PUT", "/api/hooks/a\nb"), ("PUT", "/hooks/a"), ("PUT", "http://x/api/hooks/a"), ("put", "/api/hooks/a"), ("POST", "")] {
        assert_eq!(ask(request(method, target)).await, 400, "{method} {target}");
    }
    for odd in [
        json!({"kind": "request", "method": "POST", "target": "/api/hooks", "bodySha256": empty.to_uppercase()}),
        json!({"kind": "request", "method": "POST", "target": "/api/hooks"}),
        json!({"kind": "request", "method": "POST", "target": "/api/hooks", "bodySha256": empty, "device": OTHER}),
        json!({"kind": "approval", "requestId": "r-1", "decision": "deny"}),
        json!({"kind": "approval", "requestId": "r-1", "decision": "answer"}),
        json!({"kind": "approval", "requestId": "r-1", "decision": "allowOnce", "digest": empty}),
        json!({"kind": "other"}),
        json!([]),
    ] {
        assert_eq!(ask(odd.clone()).await, 400, "{odd}");
    }
    assert_eq!(ask(json!({"kind": "approval", "requestId": "r-1", "decision": "allowOnce"})).await, 404, "no card waits");
    let wait = d.card_up(ApprovalRequest { privileged: false, ..card() }).await;
    assert_eq!(ask(json!({"kind": "approval", "requestId": "r-1", "decision": "allowOnce"})).await, 400, "an ordinary card needs none");
    assert_eq!(ask(json!({"kind": "approval", "requestId": "r-1", "decision": "allowSession"})).await, 400);
    assert_eq!(ask(json!({"kind": "approval", "requestId": "r-1", "decision": "allowAlways"})).await, 200, "a rule for ever does, on any card");
    wait.abort();
    assert_eq!(d.failures(), 0, "asking counts for nothing");
}

#[tokio::test]
async fn it_lives_sixty_seconds_and_eight_wait_at_most() {
    let d = Desk::new().await;
    let start = Now::read();
    let origin = kagent_core::audit::remote::RemoteOrigin { device: PHONE.into(), name: "Pixel".into(), remote_session: Some(SESSION.into()), ..Default::default() };
    let ask = || Ask::Request { method: "POST".into(), target: "/api/hooks".into(), body_sha256: sha256(b"") };
    let try_at = |header: String, seconds: u64| {
        let mut req = axum::extract::Request::builder().method("POST").uri("/hooks").header(step_up::HEADER, header).body(axum::body::Body::empty()).unwrap();
        req.extensions_mut().insert(axum::extract::OriginalUri("/api/hooks".parse().unwrap()));
        let (remote, origin) = (d.r.remote.clone(), origin.clone());
        let now = Now { wall: start.wall + chrono::TimeDelta::seconds(seconds as i64), steady: start.steady + Duration::from_secs(seconds) };
        async move { remote.step_up(&origin, "/api/hooks", req, now).await.map(|_| ()).map_err(|why| why.code()) }
    };
    let made = |o: &kagent_core::audit::remote::RemoteOrigin| d.r.remote.challenge(ask(), o, start).unwrap();
    assert_eq!(try_at(d.step_up.header(&made(&origin)), 58).await, Ok(()));
    let late = d.step_up.header(&made(&origin));
    assert_eq!(try_at(late.clone(), 61).await, Err("step_up_expired"));
    assert_eq!(try_at(late, 1).await, Err("step_up_unknown"), "used up");
    let others = made(&kagent_core::audit::remote::RemoteOrigin { device: OTHER.into(), ..origin.clone() });
    let nine: Vec<Value> = (0..9).map(|_| made(&origin)).collect();
    assert_eq!(try_at(d.step_up.header(&nine[0]), 1).await, Err("step_up_unknown"), "the ninth drops the oldest");
    for asked in &nine[1..] {
        assert_eq!(try_at(d.step_up.header(asked), 1).await, Ok(()));
    }
    assert_eq!(try_at(d.others.header(&others), 1).await, Err("step_up_unknown"), "it is the other phone's, and was still there for it");
}

#[tokio::test]
async fn wrong_ones_count_are_slowed_and_the_tenth_unpairs() {
    let d = Desk::new().await;
    let later = || d.r.list(|f| f.devices.iter_mut().filter(|p| p.id == PHONE).for_each(|p| p.failed_at = Some(chrono::Utc::now() - chrono::TimeDelta::minutes(6))));
    let wrong = || async { d.phone(Some("su_0123456789abcdef.AAAA"), "POST", "/api/hooks", "{}").await.code().1.to_string() };
    for n in 1..=3 {
        assert_eq!((wrong().await.as_str(), d.failures()), ("step_up_unknown", n));
    }
    // From the third on the challenge waits as the request does, and neither counts.
    let ask = json!({"kind": "request", "method": "POST", "target": "/api/hooks", "bodySha256": sha256(b"{}")}).to_string();
    assert_eq!(d.phone(None, "POST", CHALLENGE, &ask).await.code(), (429, "slow_down"));
    assert_eq!((wrong().await.as_str(), d.failures()), ("slow_down", 3));
    later();
    // One that is accepted begins the count again.
    let header = d.step_up.header(&d.asks("POST", "/api/hooks", "{}").await);
    assert_eq!((d.phone(Some(&header), "POST", "/api/hooks", "{}").await.0, d.failures()), (200, 0));
    for _ in 1..=MOST_FAILURES {
        assert_eq!(wrong().await, "step_up_unknown");
        later();
    }
    assert!(matches!(d.r.remote.devices.standing(PHONE), Standing::Revoked { .. }) && matches!(d.r.remote.devices.standing(OTHER), Standing::Paired { .. }));
    assert_eq!(d.phone(None, "GET", "/api/remote", "").await.code(), (403, "device_revoked"));
    assert!(d.r.notes().iter().any(|n| n["event"] == "revoked" && n["cause"] == "failures"));
}
