//! What a Paired device does through the real Gateway at the real daemon (remote.md sections 6.6 and 8, scenario S-remote-05). The rig is
//! the one of the pairing: a phone that was paired as the owner does it.

use futures::StreamExt;
use tokio_rustls::client::TlsStream;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::{Error as WsError, Message};
use tokio_tungstenite::WebSocketStream;

use super::*;

const LONG: Duration = Duration::from_secs(20);

/// A phone that is paired, and what it keeps of it.
pub struct Paired {
    phone: Phone,
    cert: CertificateDer<'static>,
    pin: String,
    port: u16,
    pub id: String,
}

/// One answer as it came.
pub struct Answer {
    pub status: u16,
    /// The headers in lower case, sorted, without the time of day.
    headers: Vec<String>,
    pub body: Vec<u8>,
}

impl Answer {
    pub fn of(bytes: &[u8]) -> Self {
        let end = bytes.windows(4).position(|w| w == b"\r\n\r\n").expect("a whole head");
        let head = std::str::from_utf8(&bytes[..end]).unwrap();
        let mut headers: Vec<String> = head.lines().skip(1).map(str::to_lowercase).filter(|l| !l.starts_with("date:") && !l.starts_with("connection:")).collect();
        headers.sort();
        Self { status: head.split(' ').nth(1).unwrap().parse().unwrap(), headers, body: bytes[end + 4..].to_vec() }
    }

    pub fn json(&self) -> Value {
        serde_json::from_slice(&self.body).unwrap_or(Value::Null)
    }

    pub fn code(&self) -> (u16, String) {
        (self.status, self.json()["error"]["code"].as_str().unwrap_or("").to_string())
    }
}

pub fn request(line: &str, headers: &str, body: &[u8]) -> Vec<u8> {
    request_to("x", line, headers, body)
}

fn request_to(host: &str, line: &str, headers: &str, body: &[u8]) -> Vec<u8> {
    let head = format!("{line} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\nContent-Length: {}\r\n{headers}\r\n", body.len());
    [head.as_bytes(), body].concat()
}

async fn exchange(mut io: impl tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin, request: &[u8]) -> Vec<u8> {
    let talk = async {
        io.write_all(request).await.unwrap();
        // The TLS stream keeps the end of a large request until it is flushed, and reading does not send it: both sides would wait.
        let _ = io.flush().await;
        let mut out = Vec::new();
        let _ = io.read_to_end(&mut out).await;
        out
    };
    tokio::time::timeout(Duration::from_secs(60), talk).await.expect("an answer within a minute")
}

impl Paired {
    pub async fn new(s: &Stage) -> Self {
        let qr = s.code().await;
        let phone = Phone::new();
        let (status, paired) = s.pair(&qr, &phone.request(&qr, qr["c"].as_str().unwrap())).await;
        assert_eq!(status, 200, "{paired}");
        let cert = CertificateDer::from_pem_slice(paired["certificate"].as_str().unwrap().as_bytes()).unwrap();
        Self { phone, cert, pin: qr["f"].as_str().unwrap().into(), port: s.port, id: paired["deviceId"].as_str().unwrap().into() }
    }

    /// A connection to the Gateway; TLS 1.3 lets the client finish before the server judged its certificate.
    pub async fn connect(&self) -> std::io::Result<TlsStream<TcpStream>> {
        let builder = ClientConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider())).with_protocol_versions(&[&rustls::version::TLS13]).unwrap();
        let builder = builder.dangerous().with_custom_certificate_verifier(Arc::new(Pin(self.pin.clone())));
        let config = builder.with_client_auth_cert(vec![self.cert.clone()], PrivatePkcs8KeyDer::from(self.phone.device_pkcs8.clone()).into()).unwrap();
        let tcp = TcpStream::connect((Ipv4Addr::LOCALHOST, self.port)).await?;
        tokio_rustls::TlsConnector::from(Arc::new(config)).connect(ServerName::try_from("gateway.test").unwrap(), tcp).await
    }

    pub async fn ask(&self, line: &str, headers: &str, body: &[u8]) -> Answer {
        Answer::of(&exchange(self.connect().await.unwrap(), &request(line, headers, body)).await)
    }

    /// The owner's finger on the phone: the header of a Step-up for this answer of the challenge route.
    pub fn signs(&self, challenge: &Value) -> String {
        let signature = self.phone.step_up.sign(&SystemRandom::new(), challenge["statement"].as_str().unwrap().as_bytes()).unwrap();
        format!("X-KAgent-Step-Up: {}.{}\r\n", challenge["challengeId"].as_str().unwrap(), URL_SAFE_NO_PAD.encode(signature))
    }

    pub async fn ticket(&self, socket: &str) -> String {
        let answer = self.ask("POST /api/socket-ticket", "Content-Type: application/json\r\n", json!({"socket": socket}).to_string().as_bytes()).await;
        answer.json()["ticket"].as_str().unwrap_or_else(|| panic!("no ticket: {:?}", answer.code())).to_string()
    }

    pub async fn socket(&self, path: &str) -> Result<WebSocketStream<TlsStream<TcpStream>>, u16> {
        let request = format!("ws://gateway.test{path}").into_client_request().unwrap();
        match tokio_tungstenite::client_async(request, self.connect().await.unwrap()).await {
            Ok((ws, _)) => Ok(ws),
            Err(WsError::Http(answer)) => Err(answer.status().as_u16()),
            Err(e) => panic!("{path}: {e}"),
        }
    }
}

impl Stage {
    /// The same request from the owner's window, at the daemon itself.
    async fn directly(&self, line: &str) -> Answer {
        let headers = format!("Authorization: Bearer {}\r\n", self.daemon.token);
        let host = format!("127.0.0.1:{}", self.daemon.port);
        Answer::of(&exchange(TcpStream::connect(&host).await.unwrap(), &request_to(&host, line, &headers, b"")).await)
    }

    async fn window_ticket(&self) -> String {
        self.daemon.window(Method::POST, "/api/socket-ticket", json!({"socket": "events"})).await.1["ticket"].as_str().unwrap().to_string()
    }

    pub fn audit(&self) -> Vec<Value> {
        let text = std::fs::read_to_string(self.daemon.home.path().join("data/audit.jsonl")).unwrap();
        text.lines().map(|l| serde_json::from_str::<Value>(l).unwrap()).filter(|l| l["kind"] == "remote").map(|l| l["data"].clone()).collect()
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_phone_is_answered_as_the_window_is_and_never_names_who_it_is() {
    let s = Stage::up().await;
    let p = Paired::new(&s).await;
    let (_, made) = s.daemon.window(Method::POST, "/api/sessions", json!({})).await;
    let session = made["id"].as_str().or(made["session"]["id"].as_str()).unwrap_or_else(|| panic!("{made}")).to_string();

    for line in ["GET /api/sessions", &format!("GET /api/sessions/{session}"), "GET /api/providers", "GET /api/sessions/none%2Fsuch"] {
        let (own, theirs) = (s.directly(line).await, p.ask(line, "", b"").await);
        assert_eq!((theirs.status, &theirs.headers), (own.status, &own.headers), "{line}");
        assert!(theirs.body == own.body && !own.body.is_empty(), "{line}: {} and {}", String::from_utf8_lossy(&own.body), String::from_utf8_lossy(&theirs.body));
    }
    assert_eq!(p.ask("GET /api/state", "", b"").await.status, 200);
    assert_eq!(p.ask("GET /api/no-such-route", "", b"").await.code(), (404, "not_found".into()));

    // The classes of the daemon, whatever the phone says of itself.
    let owner = format!("Authorization: Bearer {}\r\nX-KAgent-Device: d_ffffffff\r\nX-KAgent-Remote-Session: rs_ffffffff\r\nCookie: a=b\r\n", s.daemon.token);
    for headers in ["", owner.as_str()] {
        assert_eq!(p.ask("POST /api/providers", headers, b"{}").await.code(), (403, "step_up_required".into()));
        assert_eq!(p.ask("DELETE /api/remote/key", headers, b"").await.code(), (403, "machine_only".into()));
    }
    let origin = format!("Origin: http://127.0.0.1:{}\r\n", s.daemon.port);
    assert_eq!(p.ask("GET /api/state", &origin, b"").await.code(), (403, "forbidden".into()));
    for path in ["/", "/index.html", "/api/agent/status", "/api/capture", "/api/gateway/control", "/api/ticket/redeem"] {
        assert_eq!(p.ask(&format!("GET {path}"), "", b"").await.status, 404, "{path}");
    }
    let audit = s.audit();
    let refused: Vec<&Value> = audit.iter().filter(|l| l["event"] == "refused").collect();
    assert_eq!(refused.len(), 2, "what the Gateway answers itself never came to the daemon: {refused:?}");
    assert!(refused.iter().all(|l| l["device"]["id"] == p.id && l["code"] == "machine_only"), "{refused:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_large_file_goes_up_and_a_part_of_it_comes_down() {
    let s = Stage::up().await;
    let p = Paired::new(&s).await;
    let made = p.ask("POST /api/sessions", "Content-Type: application/json\r\n", b"{}").await.json();
    let session = made["id"].as_str().or(made["session"]["id"].as_str()).unwrap_or_else(|| panic!("{made}")).to_string();
    let mut file = b"%PDF-1.7\n".to_vec();
    file.extend((0..20 * 1024 * 1024u32).map(|n| (n % 251) as u8));
    let head = b"--cut\r\nContent-Disposition: form-data; name=\"file\"; filename=\"a.pdf\"\r\nContent-Type: application/pdf\r\n\r\n";
    let body = [&head[..], &file, b"\r\n--cut--\r\n"].concat();
    let sent = p.ask(&format!("POST /api/sessions/{session}/artifacts"), "Content-Type: multipart/form-data; boundary=cut\r\n", &body).await;
    assert_eq!(sent.status, 200, "{}", String::from_utf8_lossy(&sent.body));
    let id = sent.json()["id"].as_str().unwrap().to_string();
    let line = format!("GET /api/sessions/{session}/artifacts/{id}");
    assert!(p.ask(&line, "", b"").await.body == file, "the whole of it");
    let part = p.ask(&line, "Range: bytes=1000-1999\r\n", b"").await;
    assert!(part.status == 206 && part.body == file[1000..2000] && part.headers.iter().any(|h| h.starts_with("content-range: bytes 1000-1999/")), "{} {:?}", part.status, part.headers);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_socket_belongs_to_its_phone_and_the_tenth_refusal_ends_all_it_has() {
    let s = Stage::up().await;
    let (p, other) = (Paired::new(&s).await, Paired::new(&s).await);
    let events = |t: String| format!("/ws?ticket={t}");
    let used = events(p.ticket("events").await);
    let mut ws = p.socket(&used).await.expect("its own ticket opens it");
    assert_eq!(p.socket(&used).await.err(), Some(401), "used");
    assert_eq!(p.socket(&events(other.ticket("events").await)).await.err(), Some(401), "another phone's");
    assert_eq!(p.socket(&events(s.window_ticket().await)).await.err(), Some(401), "the window's");
    let live = format!("/live?ticket={}", p.ticket("live").await);
    assert_eq!(other.socket(&live).await.err(), Some(401), "voice too");
    assert!(p.socket(&format!("/live?ticket={}", p.ticket("live").await)).await.is_ok(), "voice opens with its own ticket");

    // An event of the daemon, and the other phone's own socket beside it.
    let mut others = other.socket(&events(other.ticket("events").await)).await.unwrap();
    let (_, made) = s.daemon.window(Method::POST, "/api/sessions", json!({})).await;
    let session = made["id"].as_str().or(made["session"]["id"].as_str()).unwrap().to_string();
    assert_eq!(s.daemon.window(Method::PUT, &format!("/api/sessions/{session}/title"), json!({"title": "Heard through the Gateway"})).await.0, 200);
    let heard = async {
        while let Some(Ok(m)) = ws.next().await {
            if m.to_text().is_ok_and(|t| t.contains(&session)) {
                return true;
            }
        }
        false
    };
    assert!(tokio::time::timeout(LONG, heard).await.expect("an event comes"));

    // A connection that rests, and nine refusals: all of it stays. With the tenth all of it is gone.
    let mut rests = p.connect().await.unwrap();
    rests.write_all(b"GET /gateway/health HTTP/1.1\r\nHost: x\r\n\r\n").await.unwrap();
    assert!(rests.read(&mut [0; 1024]).await.unwrap() > 0);
    for n in 1..=9 {
        assert_eq!(p.ask("POST /api/voice/start", "", b"").await.code(), (403, "machine_only".into()), "{n}");
    }
    assert_eq!(p.ask("GET /api/state", "", b"").await.status, 200, "nine do not");
    // The answer of the tenth races with the end of its connection: either is right, a 200 is not.
    let last = exchange(p.connect().await.unwrap(), &request("POST /api/voice/start", "", b"")).await;
    assert!(last.is_empty() || Answer::of(&last).code() == (403, "machine_only".into()));
    let ended = async { while !matches!(ws.next().await, None | Some(Err(_)) | Some(Ok(Message::Close(_)))) {} };
    tokio::time::timeout(LONG, ended).await.expect("its socket closes");
    let closed = tokio::time::timeout(LONG, rests.read(&mut [0; 64])).await.expect("its connection closes");
    assert!(matches!(closed, Ok(0) | Err(_)), "{closed:?}");
    let again = async {
        let mut tls = p.connect().await?;
        tls.write_all(&request("GET /gateway/health", "", b"")).await?;
        let mut out = Vec::new();
        tls.read_to_end(&mut out).await?;
        Ok::<_, std::io::Error>(out)
    };
    assert!(again.await.map_or(true, |out| out.is_empty()), "a new handshake fails");

    // The other phone goes on, on the socket it had too.
    assert_eq!(other.ask("GET /api/state", "", b"").await.status, 200);
    let view = s.daemon.until("one phone", |v| v["devices"].as_array().is_some_and(|d| d.len() == 1)).await;
    assert_eq!((&view["devices"][0]["id"], &view["devices"][0]["connected"]), (&json!(other.id), &json!(true)));
    let still = tokio::time::timeout(LONG, async {
        while let Some(Ok(m)) = others.next().await {
            if m.to_text().is_ok_and(|t| t.contains("remoteChanged")) {
                return true;
            }
        }
        false
    });
    assert!(still.await.expect("an event for the other phone"), "its socket is open and hears of the change");

    let revoked: Vec<Value> = s.audit().into_iter().filter(|l| l["event"] == "revoked").collect();
    assert_eq!(revoked, [json!({"event": "revoked", "device": {"id": p.id, "name": "Pixel 9"}, "cause": "failures", "stoppedTurns": 0, "stoppedRuns": 0})]);
    assert!(s.audit().iter().any(|l| l["event"] == "sessionClosed" && l["device"]["id"] == p.id.as_str() && l["requests"].as_u64() > Some(10)), "{:?}", s.audit());
    let written = s.daemon.written();
    let ticket = used.split('=').nth(1).unwrap();
    assert!(!written.contains(ticket), "a ticket was written to a file");
}
