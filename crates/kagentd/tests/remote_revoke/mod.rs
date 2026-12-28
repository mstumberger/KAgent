//! A Paired device goes out (remote.md section 10, scenario S-remote-06): the real daemon, the real Gateway, two phones and a model that
//! never ends its answer. What the phone had open closes within a second, what it had running stops, and all the others go on.

use std::time::Instant;

use futures::StreamExt;
use tokio_rustls::client::TlsStream;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::WebSocketStream;

use super::remote_pass::{request, Answer, Paired};
use super::*;

type Socket = WebSocketStream<TlsStream<TcpStream>>;

const JSON: &str = "Content-Type: application/json\r\n";

/// A model on a port of its own. It begins every answer and never ends one; what it was asked is kept.
struct Model {
    asked: Arc<Mutex<Vec<String>>>,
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
        let asked: Arc<Mutex<Vec<String>>> = Arc::default();
        let seen = asked.clone();
        let answer = move |body: String| {
            seen.lock().unwrap().push(body);
            let begins = futures::stream::iter([Ok::<_, std::io::Error>("data: {\"choices\":[{\"index\":0,\"delta\":{\"role\":\"assistant\",\"content\":\"Let me \"}}]}\n\n")]);
            async { ([("content-type", "text/event-stream")], axum::body::Body::from_stream(begins.chain(futures::stream::pending()))) }
        };
        let listener = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let app = axum::Router::new()
            .route("/v1/chat/completions", axum::routing::post(answer))
            .route("/v1/models", axum::routing::get(|| async { axum::Json(json!({"object": "list", "data": [{"id": "slow", "object": "model"}]})) }));
        Self { asked, port, server: tokio::spawn(async move { axum::serve(listener, app).await.unwrap() }) }
    }

    async fn was_asked(&self, text: &str) {
        for _ in 0..500 {
            if self.asked.lock().unwrap().iter().any(|body| body.contains(text)) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!("the model was never asked: {text}");
    }
}

impl Stage {
    /// A daemon whose conversations are answered by `model`.
    async fn with_model(model: &Model) -> Self {
        let s = Self::up().await;
        let provider = json!({"templateId": "custom", "name": "Fake", "baseUrl": format!("http://127.0.0.1:{}/v1", model.port)});
        let (status, made) = s.daemon.window(Method::POST, "/api/providers", provider).await;
        assert_eq!(status, 201, "{made}");
        let id = made["id"].as_str().unwrap();
        assert_eq!(s.daemon.window(Method::POST, &format!("/api/providers/{id}/fetch-models"), json!({})).await.0, 200);
        let models = json!({"models": [{"id": "slow", "enabled": true}]});
        assert_eq!(s.daemon.window(Method::PUT, &format!("/api/providers/{id}"), models).await.0, 200);
        let chosen = json!({"chatModel": format!("{id}::slow")});
        assert_eq!(s.daemon.window(Method::PUT, "/api/settings", chosen).await.0, 200);
        s
    }

    async fn session(&self, title: &str) -> String {
        let (_, made) = self.daemon.window(Method::POST, "/api/sessions", json!({"title": title})).await;
        made["id"].as_str().unwrap_or_else(|| panic!("{made}")).to_string()
    }

    async fn meta(&self, session: &str) -> Value {
        let (status, got) = self.daemon.window(Method::GET, &format!("/api/sessions/{session}"), Value::Null).await;
        assert_eq!(status, 200, "{got}");
        if got["meta"].is_object() { got["meta"].clone() } else { got }
    }

    async fn turn_ended(&self, session: &str) -> Value {
        for _ in 0..500 {
            let last = self.meta(session).await["lastTurn"].clone();
            if last["status"] != "running" && last.is_object() {
                return last;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!("the turn of {session} goes on: {}", self.meta(session).await);
    }

    fn revokes(&self) -> Vec<Value> {
        self.audit().into_iter().filter(|l| l["event"] == "revoked" || l["event"] == "keyRevoked").collect()
    }
}

impl Paired {
    async fn events(&self) -> Socket {
        self.socket(&format!("/ws?ticket={}", self.ticket("events").await)).await.expect("its own ticket opens it")
    }

    async fn says(&self, session: &str, text: &str) {
        let sent = self.ask(&format!("POST /api/sessions/{session}/messages"), JSON, json!({"text": text}).to_string().as_bytes()).await;
        assert!(sent.status < 300, "{} {}", sent.status, sent.json());
    }

    async fn is_in(&self) -> bool {
        let ask = async {
            let mut tls = self.connect().await?;
            tls.write_all(&request("GET /gateway/health", "", b"")).await?;
            tls.flush().await?;
            let mut out = Vec::new();
            tls.read_to_end(&mut out).await?;
            Ok::<_, std::io::Error>(out)
        };
        ask.await.is_ok_and(|out| !out.is_empty())
    }
}

/// The close code the socket ends with, if any, and how long after `since`.
async fn end_of(ws: &mut Socket, since: Instant) -> (Option<u16>, Duration) {
    let end = async {
        loop {
            match ws.next().await {
                Some(Ok(Message::Close(why))) => return why.map(|c| c.code.into()),
                None | Some(Err(_)) => return None,
                Some(Ok(_)) => {}
            }
        }
    };
    let code = tokio::time::timeout(Duration::from_secs(20), end).await.expect("its socket closes");
    (code, since.elapsed())
}

/// Whether the socket still gives an event, or rests, a moment later.
async fn is_open(ws: &mut Socket) -> bool {
    let end = async { while !matches!(ws.next().await, None | Some(Err(_)) | Some(Ok(Message::Close(_)))) {} };
    tokio::time::timeout(Duration::from_millis(300), end).await.is_err()
}

const SECOND: Duration = Duration::from_secs(1);

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_revoked_phone_is_out_at_once_and_all_the_others_go_on() {
    let model = Model::new().await;
    let mut s = Stage::with_model(&model).await;
    let (a, b) = (Paired::new(&s).await, Paired::new(&s).await);
    let (of_a, of_b, own) = (s.session("Of A").await, s.session("Of B").await, s.session("Of the window").await);
    a.says(&of_a, "question of A").await;
    b.says(&of_b, "question of B").await;
    assert_eq!(s.daemon.window(Method::POST, &format!("/api/sessions/{own}/messages"), json!({"text": "question of the window"})).await.0, 200);
    for who in ["question of A", "question of B", "question of the window"] {
        model.was_asked(who).await;
    }
    assert_eq!(s.meta(&of_a).await["lastTurn"]["startedBy"]["device"], json!(a.id));
    // A message of A waits behind the turn of the window.
    a.says(&own, "A writes into it").await;
    let (mut socket_a, mut socket_b) = (a.events().await, b.events().await);
    // A request of A is open: the daemon has its head and half of its body.
    let title = json!({"title": "Renamed by a phone that is out"}).to_string();
    let head = request(&format!("PUT /api/sessions/{own}/title"), JSON, title.as_bytes());
    let mut held = a.connect().await.unwrap();
    held.write_all(&head[..head.len() - 10]).await.unwrap();
    held.flush().await.unwrap();
    assert_eq!(a.ask("GET /api/state", "", b"").await.status, 200);

    let since = Instant::now();
    let (status, answer) = s.daemon.window(Method::DELETE, &format!("/api/remote/devices/{}", a.id), json!({})).await;
    assert_eq!((status, &answer), (200, &json!({"revoked": a.id, "stoppedTurns": 1, "stoppedRuns": 0})));
    let (code, after) = end_of(&mut socket_a, since).await;
    assert!(code == Some(4003) && after < SECOND, "{code:?} after {after:?}");
    let _ = held.write_all(&head[head.len() - 10..]).await;
    let _ = held.flush().await;
    let mut said = Vec::new();
    let _ = tokio::time::timeout(Duration::from_secs(20), held.read_to_end(&mut said)).await.expect("its connection closes");
    assert!(said.is_empty() || Answer::of(&said).code() == (403, "device_revoked".into()), "{}", String::from_utf8_lossy(&said));
    assert_eq!(s.meta(&own).await["title"], "Of the window", "the held request changed nothing");
    assert!(!a.is_in().await, "a new handshake fails");
    let last = s.turn_ended(&of_a).await;
    assert_eq!((&last["status"], &last["error"], &last["startedBy"]["name"]), (&json!("cancelled"), &json!("the phone that started this was revoked"), &json!("Pixel 9")));

    // B, its turn, and the turn of the window A wrote into go on.
    assert!(is_open(&mut socket_b).await && b.is_in().await);
    for session in [&of_b, &own] {
        assert_eq!(s.meta(session).await["lastTurn"]["status"], "running");
    }
    assert_eq!(b.ask(&format!("DELETE /api/remote/devices/{}", a.id), "", b"").await.code(), (404, "not_found".into()));
    // Nothing else of remote access is open to it.
    for line in ["DELETE /api/remote/key", "POST /api/remote/key", "PUT /api/remote/settings", "POST /api/remote/pairing-code", "DELETE /api/remote/pairing-code"] {
        assert_eq!(b.ask(line, "", b"").await.code(), (403, "machine_only".into()), "{line}");
    }

    // B revokes itself: it gets its answer, and is out as A is.
    let since = Instant::now();
    let itself = b.ask(&format!("DELETE /api/remote/devices/{}", b.id), "", b"").await;
    assert_eq!((itself.status, itself.json()), (200, json!({"revoked": b.id, "stoppedTurns": 1, "stoppedRuns": 0})));
    let (code, after) = end_of(&mut socket_b, since).await;
    assert!(code == Some(4003) && after < SECOND, "{code:?} after {after:?}");
    assert!(!b.is_in().await);
    assert_eq!(s.turn_ended(&of_b).await["status"], "cancelled");
    assert_eq!(s.meta(&own).await["lastTurn"]["status"], "running", "the window's turn still goes on");
    let line = |p: &Paired, cause: String| json!({"event": "revoked", "device": {"id": p.id, "name": "Pixel 9"}, "cause": cause, "stoppedTurns": 1, "stoppedRuns": 0});
    assert_eq!(s.revokes(), [line(&a, "window".into()), line(&b, format!("device:{}", b.id))]);

    // The daemon and the Gateway start again: both stay out.
    s.gateway.abort();
    s.daemon.restart().await;
    s.gateway = Stage::gateway(&s.daemon);
    let view = s.daemon.until("running again", |v| v["gateway"]["state"] == "running").await;
    assert_eq!(view["devices"], json!([]));
    assert!(!a.is_in().await && !b.is_in().await);
    let c = Paired::new(&s).await;
    assert!(c.is_in().await, "a phone that is paired now is in, so the Gateway does listen");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn off_closes_what_is_open_and_stops_no_work_and_the_end_of_the_key_stops_it() {
    let model = Model::new().await;
    let mut s = Stage::with_model(&model).await;
    let (a, b) = (Paired::new(&s).await, Paired::new(&s).await);
    let (of_a, own) = (s.session("Of A").await, s.session("Of the window").await);
    a.says(&of_a, "question of A").await;
    assert_eq!(s.daemon.window(Method::POST, &format!("/api/sessions/{own}/messages"), json!({"text": "question of the window"})).await.0, 200);
    model.was_asked("question of A").await;
    model.was_asked("question of the window").await;
    let (mut socket_a, mut socket_b) = (a.events().await, b.events().await);
    let mut rests = b.connect().await.unwrap();
    rests.write_all(b"GET /gateway/health HTTP/1.1\r\nHost: x\r\n\r\n").await.unwrap();
    rests.flush().await.unwrap();
    assert!(rests.read(&mut [0; 1024]).await.unwrap() > 0);

    let since = Instant::now();
    assert_eq!(s.daemon.window(Method::PUT, "/api/remote/settings", json!({"mode": "off"})).await.0, 200);
    for socket in [&mut socket_a, &mut socket_b] {
        let (_, after) = end_of(socket, since).await;
        assert!(after < SECOND, "{after:?}");
    }
    let closed = tokio::time::timeout(Duration::from_secs(20), rests.read(&mut [0; 64])).await.expect("a connection that rests closes too");
    assert!(matches!(closed, Ok(0) | Err(_)) && since.elapsed() < SECOND, "{closed:?} after {:?}", since.elapsed());
    assert!(!a.is_in().await && !b.is_in().await);
    for session in [&of_a, &own] {
        assert_eq!(s.meta(session).await["lastTurn"]["status"], "running", "off stops no work");
    }
    assert!(s.revokes().is_empty() && s.daemon.view().await["devices"].as_array().unwrap().len() == 2, "and unpairs nobody");
    let refusal = tokio::time::timeout(Duration::from_secs(20), &mut s.gateway).await.unwrap().unwrap();
    assert_eq!(refusal.status(), 26, "{refusal}");

    // The end of the key stops what the phones left running, and nothing else.
    assert_eq!(s.daemon.window(Method::DELETE, "/api/remote/key", json!({})).await, (200, json!({"stoppedTurns": 1, "stoppedRuns": 0})));
    assert_eq!(s.turn_ended(&of_a).await["status"], "cancelled");
    assert_eq!(s.meta(&own).await["lastTurn"]["status"], "running");
    assert_eq!(s.revokes(), [json!({"event": "keyRevoked", "stoppedTurns": 1, "stoppedRuns": 0})]);
}
