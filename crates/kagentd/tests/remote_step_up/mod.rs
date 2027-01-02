//! Step-up over the whole path (remote.md section 9, scenario S-remote-09): the real daemon, the real Gateway and paired phones that sign with
//! their Step-up keys. A fake model calls a tool that deletes a folder of the test; a fake live voice server does the same.

use std::path::Path;

use futures::{SinkExt, StreamExt};
use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::Message;

use super::remote_pass::{Answer, Paired};
use super::*;

const JSON: &str = "Content-Type: application/json\r\n";
const LONG: Duration = Duration::from_secs(20);

/// The alerts an intruder would like to see acknowledged.
mod alerts;
/// The routes of the ticket desk that start work by itself.
mod desk;
/// Graph flows: what a phone signs for, and the boot that answers for nobody.
mod flows;
/// Security checks: what a phone reads, what it signs for, and what is left of it.
mod seccheck;
/// The tool calls that do what a route with a Step-up does.
mod tools;
/// A voice call opens no audio of the desktop, and there is one at a time.
mod voice;

/// A model that makes this tool call, and says "Done." when it has a result.
struct Model {
    call: Arc<Mutex<(String, Value)>>,
    port: u16,
    server: JoinHandle<()>,
}

impl Drop for Model {
    fn drop(&mut self) {
        self.server.abort();
    }
}

impl Model {
    async fn new() -> Self {
        let call: Arc<Mutex<(String, Value)>> = Arc::default();
        let runs = call.clone();
        let answer = move |axum::Json(body): axum::Json<Value>| {
            let has_tools = body["tools"].as_array().is_some_and(|t| t.iter().any(|t| t["function"]["name"] == "shell"));
            let has_result = body["messages"].as_array().and_then(|m| m.last()).is_some_and(|m| m["role"] == "tool");
            let (delta, why) = if has_tools && !has_result {
                let (tool, args) = runs.lock().unwrap().clone();
                (json!({"role": "assistant", "tool_calls": [{"index": 0, "id": "call_1", "type": "function", "function": {"name": tool, "arguments": args.to_string()}}]}), "tool_calls")
            } else {
                (json!({"role": "assistant", "content": "Done."}), "stop")
            };
            let chunk = |delta: Value, why: Value| format!("data: {}\n\n", json!({"choices": [{"index": 0, "delta": delta, "finish_reason": why}]}));
            let text = chunk(delta, Value::Null) + &chunk(json!({}), json!(why)) + "data: [DONE]\n\n";
            async move { ([("content-type", "text/event-stream")], text) }
        };
        let listener = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let app = axum::Router::new()
            .route("/v1/chat/completions", axum::routing::post(answer))
            .route("/v1/models", axum::routing::get(|| async { axum::Json(json!({"object": "list", "data": [{"id": "tools", "object": "model"}]})) }));
        Self { call, port, server: tokio::spawn(async move { axum::serve(listener, app).await.unwrap() }) }
    }

    fn calls(&self, tool: &str, args: Value) {
        *self.call.lock().unwrap() = (tool.into(), args);
    }
}

fn sha256(bytes: &[u8]) -> String {
    digest::digest(&digest::SHA256, bytes).as_ref().iter().map(|b| format!("{b:02x}")).collect()
}

impl Paired {
    async fn challenge(&self, ask: Value) -> Value {
        let answer = self.ask("POST /api/remote/step-up/challenge", JSON, ask.to_string().as_bytes()).await;
        assert_eq!(answer.status, 200, "{}", answer.json());
        answer.json()
    }

    async fn for_request(&self, method: &str, target: &str, body: &[u8]) -> Value {
        self.challenge(json!({"kind": "request", "method": method, "target": target, "bodySha256": sha256(body)})).await
    }

    async fn answers(&self, card: &str, decision: &str, step_up: &str) -> Answer {
        self.ask(&format!("POST /api/approvals/{card}"), &format!("{JSON}{step_up}"), json!({"decision": decision}).to_string().as_bytes()).await
    }
}

impl Stage {
    async fn provider(&self, provider: Value) -> String {
        let (status, made) = self.daemon.window(Method::POST, "/api/providers", provider).await;
        assert_eq!(status, 201, "{made}");
        made["id"].as_str().unwrap().to_string()
    }

    async fn settings(&self, patch: Value) {
        let (status, answer) = self.daemon.window(Method::PUT, "/api/settings", patch).await;
        assert_eq!(status, 200, "{answer}");
    }

    /// The conversations talk to this model.
    async fn answered_by(&self, model: &Model) {
        let id = self.provider(json!({"templateId": "custom", "name": "Fake", "baseUrl": format!("http://127.0.0.1:{}/v1", model.port)})).await;
        assert_eq!(self.daemon.window(Method::POST, &format!("/api/providers/{id}/fetch-models"), json!({})).await.0, 200);
        assert_eq!(self.daemon.window(Method::PUT, &format!("/api/providers/{id}"), json!({"models": [{"id": "tools", "enabled": true}]})).await.0, 200);
        self.settings(json!({"chatModel": format!("{id}::tools")})).await;
    }

    async fn timeout_setting(&self) -> Value {
        self.daemon.window(Method::GET, "/api/state", Value::Null).await.1["settings"]["approvalTimeoutSec"].clone()
    }

    async fn new_session(&self) -> String {
        self.daemon.window(Method::POST, "/api/sessions", json!({"title": "Of a phone"})).await.1["id"].as_str().unwrap().to_string()
    }

    /// A folder with a file in it, under the test's own home.
    fn victim(&self, name: &str) -> PathBuf {
        let folder = self.daemon.home.path().join(name);
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("keep.txt"), "x").unwrap();
        folder
    }

    /// The one card that waits.
    async fn card(&self) -> Value {
        for _ in 0..500 {
            let (_, state) = self.daemon.window(Method::GET, "/api/state", Value::Null).await;
            if let Some(card) = state["pendingApprovals"].as_array().and_then(|c| c.first()) {
                return card.clone();
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!("no card came up");
    }

    async fn no_card(&self) {
        for _ in 0..500 {
            let (_, state) = self.daemon.window(Method::GET, "/api/state", Value::Null).await;
            if state["pendingApprovals"].as_array().is_some_and(Vec::is_empty) && state["running"].as_array().is_none_or(Vec::is_empty) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!("a card still waits");
    }

    /// The audit records of approvals.
    fn approvals(&self) -> Vec<Value> {
        let text = std::fs::read_to_string(self.daemon.home.path().join("data/audit.jsonl")).unwrap();
        text.lines().map(|l| serde_json::from_str::<Value>(l).unwrap()).filter(|l| l["kind"] == "approval" && l["data"]["requestId"].is_string()).map(|l| l["data"].clone()).collect()
    }
}

async fn is_gone(folder: &Path) {
    for _ in 0..500 {
        if !folder.exists() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("the tool never ran");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_signed_request_is_carried_out_once_and_the_tenth_wrong_one_unpairs() {
    let mut s = Stage::up().await;
    let (a, b) = (Paired::new(&s).await, Paired::new(&s).await);
    let patch = br#"{"approvalTimeoutSec": 77}"#;
    let line = "PUT /api/settings";
    assert_eq!(a.ask(line, JSON, patch).await.code(), (403, "step_up_required".into()));
    assert_ne!(s.timeout_setting().await, 77);

    let signed = a.signs(&a.for_request("PUT", "/api/settings", patch).await);
    let headers = format!("{JSON}{signed}");
    assert_eq!(a.ask(line, &headers, patch).await.status, 200);
    assert_eq!(s.timeout_setting().await, 77, "the window sees the change");
    let again = br#"{"approvalTimeoutSec": 78}"#;
    assert_eq!(a.ask(line, &headers, patch).await.code(), (403, "step_up_unknown".into()), "the same proof again");

    // The challenge of the first phone, signed by the second, and by the first over another body.
    let of_a = a.for_request("PUT", "/api/settings", again).await;
    assert_eq!(b.ask(line, &format!("{JSON}{}", b.signs(&of_a)), again).await.code(), (403, "step_up_unknown".into()));
    let of_a = a.signs(&a.for_request("PUT", "/api/settings", again).await);
    assert_eq!(a.ask(line, &format!("{JSON}{of_a}"), br#"{"approvalTimeoutSec": 79}"#).await.code(), (403, "step_up_mismatch".into()));
    assert_eq!(s.timeout_setting().await, 77);

    let lines: Vec<Value> = s.audit().into_iter().filter(|l| l["event"] == "stepUp").collect();
    assert_eq!(lines.iter().map(|l| (l["given"].as_bool().unwrap(), l["code"].as_str().unwrap_or(""))).collect::<Vec<_>>(), [(true, ""), (false, "step_up_unknown"), (false, "step_up_unknown"), (false, "step_up_mismatch")]);
    assert!(lines.iter().all(|l| l["subject"] == "PUT /api/settings" && l["remoteSession"].is_string()), "{lines:?}");
    let signature = signed.trim_end().split('.').nth(1).unwrap();
    assert!(!s.daemon.written().contains(signature), "a signature was written to a file");

    // The first phone has nine failures, the last long enough ago that nothing waits: the tenth is a wrong Step-up.
    s.gateway.abort();
    s.daemon.stop();
    let file = s.daemon.config("remote-devices.json");
    let mut list: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    let of_a = list["devices"].as_array_mut().unwrap().iter_mut().find(|d| d["id"] == json!(a.id)).unwrap();
    assert_eq!(of_a["failures"], 2, "the replay and the other body");
    (of_a["failures"], of_a["failedAt"]) = (json!(9), json!(chrono::Utc::now() - chrono::TimeDelta::minutes(10)));
    std::fs::write(&file, list.to_string()).unwrap();
    s.daemon.restart().await;
    s.gateway = Stage::gateway(&s.daemon);
    s.daemon.until("running again", |v| v["gateway"]["state"] == "running").await;
    let tenth = a.ask(line, &headers, patch).await;
    assert_eq!(tenth.code(), (403, "step_up_unknown".into()), "a restart forgets every challenge");
    let view = s.daemon.until("one phone", |v| v["devices"].as_array().is_some_and(|d| d.len() == 1)).await;
    assert_eq!(view["devices"][0]["id"], json!(b.id));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_dangerous_tool_runs_only_with_the_signature_of_the_phone() {
    let model = Model::new().await;
    let s = Stage::up().await;
    s.answered_by(&model).await;
    s.settings(json!({"permissionMode": "ask"})).await;
    let (a, b) = (Paired::new(&s).await, Paired::new(&s).await);
    let folder = s.victim("victim");
    model.calls("shell", json!({"command": format!("rm -r {}", folder.display())}));
    let says = |text: &'static str| {
        let (s, a) = (&s, &a);
        async move {
            let session = s.new_session().await;
            let sent = a.ask(&format!("POST /api/sessions/{session}/messages"), JSON, json!({"text": text}).to_string().as_bytes()).await;
            assert!(sent.status < 300, "{}", sent.json());
            let card = s.card().await;
            assert_eq!((&card["tool"], &card["destructive"]), (&json!("shell"), &json!(true)), "{card}");
            card["requestId"].as_str().unwrap().to_string()
        }
    };

    // A no needs nothing.
    let card = says("delete it, first").await;
    assert_eq!(a.answers(&card, "deny", "").await.status, 204);
    s.no_card().await;
    assert!(folder.exists());

    let card = says("delete it, now").await;
    for decision in ["allowOnce", "allowSession", "allowAlways"] {
        assert_eq!(a.answers(&card, decision, "").await.code(), (403, "step_up_required".into()), "{decision}");
    }
    let ask = json!({"kind": "approval", "requestId": card, "decision": "allowOnce"});
    let of_a = a.challenge(ask.clone()).await;
    let content: Value = serde_json::from_str(of_a["content"].as_str().unwrap()).unwrap();
    assert_eq!(content["input"]["command"], json!(format!("rm -r {}", folder.display())), "the phone shows what will run");
    assert_eq!(b.answers(&card, "allowOnce", &b.signs(&of_a)).await.code(), (403, "step_up_unknown".into()), "the other phone");
    assert!(folder.exists() && s.card().await["requestId"] == json!(card), "nothing ran and it still waits");
    let signed = a.signs(&a.challenge(ask).await);
    assert_eq!(a.answers(&card, "allowOnce", &signed).await.status, 204);
    is_gone(&folder).await;
    s.no_card().await;
    assert_eq!(a.answers(&card, "allowOnce", &signed).await.code(), (403, "step_up_unknown".into()));
    let answered: Vec<Value> = s.approvals().iter().map(|l| json!([l["decision"], l["stepUp"], l["remote"]["device"]])).collect();
    assert_eq!(answered, [json!(["deny", false, a.id]), json!(["allowOnce", true, a.id])]);
}

/// What a live voice server says and hears: one connection, played by the test.
struct Live {
    says: mpsc::UnboundedSender<Value>,
    heard: Arc<Mutex<Vec<String>>>,
    server: JoinHandle<()>,
    /// Every daemon of this program knows one address for voice: one test at a time answers there.
    _one: tokio::sync::MutexGuard<'static, ()>,
}

static ONE_LIVE: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

impl Drop for Live {
    fn drop(&mut self) {
        self.server.abort();
    }
}

impl Live {
    async fn new() -> Self {
        Self::on(ONE_LIVE.lock().await).await
    }

    /// The server for the test that holds the address.
    async fn on(one: tokio::sync::MutexGuard<'static, ()>) -> Self {
        let listener = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, live_port())).await.unwrap();
        let (says, mut script) = mpsc::unbounded_channel::<Value>();
        let heard: Arc<Mutex<Vec<String>>> = Arc::default();
        let hears = heard.clone();
        let server = tokio::spawn(async move {
            let (tcp, _) = listener.accept().await.unwrap();
            let mut ws = tokio_tungstenite::accept_async(tcp).await.unwrap();
            loop {
                tokio::select! {
                    Some(m) = script.recv() => ws.send(Message::Text(m.to_string().into())).await.unwrap(),
                    m = ws.next() => match m {
                        Some(Ok(Message::Text(t))) => hears.lock().unwrap().push(t.to_string()),
                        Some(Ok(_)) => {}
                        _ => return,
                    },
                }
            }
        });
        Self { says, heard, server, _one: one }
    }

    async fn hears(&self, text: &str) {
        for _ in 0..500 {
            if self.heard.lock().unwrap().iter().any(|m| m.contains(text)) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        let heard: Vec<String> = self.heard.lock().unwrap().iter().map(|m| m.chars().take(400).collect()).collect();
        panic!("the voice model was never told: {text}: {heard:?}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_spoken_yes_from_a_phone_allows_nothing_dangerous_and_a_revoke_ends_the_call() {
    let live = Live::new().await;
    let s = Stage::up().await;
    let dead = format!("http://127.0.0.1:{}/v1", spare_port());
    s.provider(json!({"templateId": "gemini", "apiKey": "fake-gemini-key-123456", "baseUrl": dead})).await;
    s.settings(json!({"liveModel": "gemini::gemini-3.8-live", "permissionMode": "ask", "voice": {"brain": "live", "toolGroups": ["shell"]}})).await;
    let p = Paired::new(&s).await;
    let folder = s.victim("spoken");
    let session = s.new_session().await;
    let ticket = p.ask("POST /api/socket-ticket", JSON, json!({"socket": "live", "session": session}).to_string().as_bytes()).await.json()["ticket"].as_str().unwrap().to_string();
    let mut ws = p.socket(&format!("/live?ticket={ticket}&session={session}")).await.expect("voice opens for a phone");
    live.hears("setup").await;
    live.says.send(json!({"setupComplete": {}})).unwrap();
    live.says.send(json!({"serverContent": {"inputTranscription": {"text": "delete the folder spoken"}}})).unwrap();
    live.says.send(json!({"toolCall": {"functionCalls": [{"id": "f1", "name": "shell", "args": {"command": format!("rm -r {}", folder.display())}}]}})).unwrap();
    live.hears("It is on your phone: confirm it there.").await;
    let card = s.card().await["requestId"].as_str().unwrap().to_string();
    for word in ["confirm", "yes, approve", "potrdi"] {
        live.says.send(json!({"serverContent": {"inputTranscription": {"text": word}}})).unwrap();
        live.says.send(json!({"serverContent": {"turnComplete": true}})).unwrap();
    }
    // The page is told of each end of a turn after the words were offered to the card.
    let mut turns = 0;
    while turns < 3 {
        let m = tokio::time::timeout(LONG, ws.next()).await.unwrap().unwrap().unwrap();
        turns += usize::from(m.to_text().is_ok_and(|t| t.contains("turnComplete")));
    }
    assert!(folder.exists() && s.card().await["requestId"] == json!(card), "no word allowed it");

    // Its finger does.
    let signed = p.signs(&p.challenge(json!({"kind": "approval", "requestId": card, "decision": "allowOnce"})).await);
    assert_eq!(p.answers(&card, "allowOnce", &signed).await.status, 204);
    is_gone(&folder).await;

    // A second call waits for its card when the phone goes out: the socket closes with 4003, and nothing runs.
    let folder = s.victim("late");
    live.says.send(json!({"toolCall": {"functionCalls": [{"id": "f2", "name": "shell", "args": {"command": format!("rm -r {}", folder.display())}}]}})).unwrap();
    s.card().await;
    let since = std::time::Instant::now();
    assert_eq!(s.daemon.window(Method::DELETE, &format!("/api/remote/devices/{}", p.id), json!({})).await.0, 200);
    let code = tokio::time::timeout(LONG, async {
        loop {
            match ws.next().await {
                Some(Ok(Message::Close(why))) => return why.map(|c| u16::from(c.code)),
                Some(Ok(_)) => {}
                _ => return None,
            }
        }
    });
    assert_eq!(code.await.expect("its voice socket closes"), Some(4003));
    assert!(since.elapsed() < Duration::from_secs(1), "{:?}", since.elapsed());
    s.no_card().await;
    assert!(folder.exists(), "and what it asked for never ran");
}
