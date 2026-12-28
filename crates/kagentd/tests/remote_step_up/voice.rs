//! A phone's voice call (remote.md section 6.6, scenario S-remote-23): it opens no audio of the desktop, and it is the only voice session.
//! The audio programs are fakes in the test's own home that write down that they ran; a daemon of a debug build starts no other.

use futures::Stream;
use kagent_core::testkit::write_program;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::Error as WsError;

use super::*;

/// The end of a status frame, as `(status, detail)`.
type Status = (String, String);

fn busy() -> Status {
    ("error".into(), "busy".into())
}

fn live() -> Status {
    ("live".into(), String::new())
}

/// The first frame that says how the call went: it is live, or it is refused.
async fn verdict(ws: &mut (impl Stream<Item = Result<Message, WsError>> + Unpin)) -> Status {
    let said = async {
        loop {
            let m = ws.next().await.expect("the socket ended before it said how it went").unwrap();
            let Ok(frame) = serde_json::from_str::<Value>(m.to_text().unwrap_or("")) else { continue };
            if let (Some("status"), Some(status @ ("live" | "error"))) = (frame["type"].as_str(), frame["status"].as_str()) {
                return (status.to_string(), frame["detail"].as_str().unwrap_or("").to_string());
            }
        }
    };
    tokio::time::timeout(LONG, said).await.expect("the call says how it went")
}

/// The first frame of this type, or with this status.
async fn hears(ws: &mut (impl Stream<Item = Result<Message, WsError>> + Unpin), what: (&str, &str)) {
    let said = async {
        loop {
            let m = ws.next().await.expect("the socket ended").unwrap();
            if serde_json::from_str::<Value>(m.to_text().unwrap_or("")).is_ok_and(|f| f[what.0] == what.1) {
                return;
            }
        }
    };
    tokio::time::timeout(LONG, said).await.unwrap_or_else(|_| panic!("never {what:?}"));
}

/// The other end hangs up, and the daemon says goodbye: `true` when the session was still running (`idle` is its last word).
async fn hang_up<S>(mut ws: S) -> bool
where
    S: Stream<Item = Result<Message, WsError>> + futures::Sink<Message, Error = WsError> + Unpin,
{
    let _ = ws.send(Message::Text(json!({"type": "stop"}).to_string().into())).await;
    let ends = async {
        let mut idle = false;
        while let Some(Ok(m)) = ws.next().await {
            idle |= m.to_text().is_ok_and(|t| t.contains(r#""status":"idle""#));
        }
        idle
    };
    tokio::time::timeout(LONG, ends).await.expect("the socket ends")
}

type OnPhone = tokio_tungstenite::WebSocketStream<tokio_rustls::client::TlsStream<TcpStream>>;
type AtDesktop = tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<TcpStream>>;

impl Paired {
    /// `/live` in this conversation, or in a new one. The Gateway counts one call for each phone and may learn a moment late that the last is over.
    async fn calls(&self, session: Option<&str>) -> OnPhone {
        let body = json!({"socket": "live", "session": session}).to_string();
        for _ in 0..100 {
            let ticket = self.ask("POST /api/socket-ticket", JSON, body.as_bytes()).await.json()["ticket"].as_str().expect("a ticket").to_string();
            let of = session.map(|s| format!("&session={s}")).unwrap_or_default();
            match self.socket(&format!("/live?ticket={ticket}{of}")).await {
                Ok(ws) => return ws,
                Err(refused) => assert_eq!(refused, 429),
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        panic!("the Gateway still counts the last call");
    }
}

impl Stage {
    /// A daemon whose voice works as far as `live`. No media of this machine is paused, and nothing listens where the models would be.
    async fn with_voice(engine: &str, audio: &str) -> Self {
        let s = Self::up().await;
        let dead = format!("http://127.0.0.1:{}/v1", spare_port());
        s.provider(json!({"templateId": "gemini", "apiKey": "fake-gemini-key-123456", "baseUrl": dead})).await;
        let voice = json!({"engine": engine, "audio": audio, "brain": "live", "pauseMedia": false, "sttProvider": "local", "sttUrl": dead, "ttsProvider": "local", "ttsUrl": dead, "ttsVoice": "alloy"});
        s.settings(json!({"chatModel": "gemini::gemini-3.8-flash", "liveModel": "gemini::gemini-3.8-live", "voice": voice})).await;
        s
    }

    /// Voice in the owner's window.
    async fn page_calls(&self, session: &str) -> AtDesktop {
        let (_, made) = self.daemon.window(Method::POST, "/api/socket-ticket", json!({"socket": "live", "session": session})).await;
        let host = format!("127.0.0.1:{}", self.daemon.port);
        let mut request = format!("ws://{host}/live?ticket={}&session={session}", made["ticket"].as_str().unwrap()).into_client_request().unwrap();
        request.headers_mut().insert("origin", format!("http://{host}").parse().unwrap());
        tokio_tungstenite::connect_async(request).await.expect("voice opens in the window").0
    }

    fn audio_bin(&self) -> PathBuf {
        self.daemon.home.path().join("audio-bin")
    }

    /// The fake programs. Each writes its name down first. The recorder ends when nobody reads it, the player when nobody feeds it.
    fn fake_audio(&self) {
        let dir = self.audio_bin();
        std::fs::create_dir(&dir).unwrap();
        let fake = |name: &str, does: &str| write_program(dir.join(name), format!("#!/bin/sh\necho {name} >> \"$(dirname \"$0\")/ran\"\n{does}\n"));
        fake("pw-record", "while head -c 1280 /dev/zero; do sleep 0.04; done");
        fake("pw-play", "exec cat > /dev/null");
        fake("pactl", "case \"$1\" in\n  load-module) echo 42 ;;\n  list) printf '7\\tkagent_aec_source\\tPipeWire\\n8\\tkagent_aec_sink\\tPipeWire\\n' ;;\nesac");
    }

    /// The names of the audio programs that ran.
    fn ran(&self) -> String {
        std::fs::read_to_string(self.audio_bin().join("ran")).unwrap_or_default()
    }

    async fn records(&self) -> bool {
        self.daemon.window(Method::GET, "/api/voice/state", Value::Null).await.1["running"].as_bool().expect("the state of the daemon's audio")
    }

    async fn conversations(&self) -> usize {
        self.daemon.window(Method::GET, "/api/sessions", Value::Null).await.1["sessions"].as_array().expect("a list").len()
    }
}

/// A call with `voice.audio = daemon`, and then the owner's own start at the machine: the same fakes run for him.
async fn opens_no_audio_of_the_desktop(s: &Stage, answers: impl std::future::Future<Output = ()>) {
    s.fake_audio();
    let p = Paired::new(s).await;
    let mut call = p.calls(None).await;
    let (went, ()) = tokio::join!(verdict(&mut call), answers);
    let silence = json!({"type": "audio", "data": "AAAA".repeat(320)}).to_string();
    for _ in 0..5 {
        // A refused call has no socket any more: what matters first is whether a program ran.
        let _ = call.send(Message::Text(silence.clone().into())).await;
        tokio::time::sleep(Duration::from_millis(40)).await;
    }
    assert_eq!((s.ran().as_str(), s.records().await), ("", false), "a phone's call ran a program of the desktop's audio");
    assert_eq!(went, live());

    // The owner's start beside the call.
    let (status, refused) = s.daemon.window(Method::POST, "/api/voice/start", json!({})).await;
    assert_eq!((status, &refused["error"]["code"], s.ran().as_str()), (409, &json!("busy"), ""), "{refused}");
    assert!(hang_up(call).await, "the call went on");

    // And after it: now they run, so the test would have seen them. The phone is refused while they do.
    let (status, started) = s.daemon.window(Method::POST, "/api/voice/start", json!({})).await;
    assert_eq!(status, 200, "{started}");
    for _ in 0..500 {
        if s.ran().contains("pw-record") {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(s.ran().contains("pw-record") && s.ran().contains("pactl"), "{}", s.ran());
    assert_eq!(verdict(&mut p.calls(None).await).await, busy());
    assert!(s.records().await, "and the owner's session goes on");
    assert_eq!(s.daemon.window(Method::POST, "/api/voice/stop", json!({})).await.0, 204);
    for _ in 0..500 {
        if !s.records().await {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("the daemon's session never ended");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_phones_live_call_opens_no_audio_of_the_desktop() {
    let model = Live::new().await;
    let s = Stage::with_voice("live", "daemon").await;
    let answers = async {
        model.hears("setup").await;
        model.says.send(json!({"setupComplete": {}})).unwrap();
    };
    opens_no_audio_of_the_desktop(&s, answers).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_phones_pipeline_call_opens_no_audio_of_the_desktop() {
    let s = Stage::with_voice("pipeline", "daemon").await;
    opens_no_audio_of_the_desktop(&s, async {}).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_phones_call_is_the_only_one_and_the_window_is_not_refused_for_it() {
    let s = Stage::with_voice("pipeline", "page").await;
    let (a, b) = (Paired::new(&s).await, Paired::new(&s).await);
    let (desk, other) = (s.new_session().await, s.new_session().await);

    // Beside the window: refused, in another conversation and in a new one, of which nothing is left.
    let mut page = s.page_calls(&desk).await;
    assert_eq!(verdict(&mut page).await, live());
    let before = s.conversations().await;
    for session in [None, Some(other.as_str()), Some(desk.as_str())] {
        assert_eq!(verdict(&mut a.calls(session).await).await, busy(), "{session:?}");
    }
    assert_eq!(s.conversations().await, before, "a refused call makes no conversation");
    assert!(hang_up(page).await, "the window's session went on");

    // Beside a phone: another phone is refused, the window is not, and the call goes on.
    let mut call = a.calls(Some(&other)).await;
    assert_eq!(verdict(&mut call).await, live());
    assert_eq!(verdict(&mut b.calls(None).await).await, busy());
    let mut page = s.page_calls(&desk).await;
    assert_eq!(verdict(&mut page).await, live(), "the owner at the machine");
    assert_eq!(verdict(&mut s.page_calls(&other).await).await, busy(), "but not in the conversation of the call");
    assert!(hang_up(call).await, "the call went on beside the window");
    assert_eq!(verdict(&mut b.calls(None).await).await, busy(), "the window is still there");
    assert!(hang_up(page).await);
    let mut call = b.calls(None).await;
    assert_eq!(verdict(&mut call).await, live(), "free again");
    assert!(hang_up(call).await);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn of_two_phones_that_call_at_once_one_gets_in() {
    let s = Stage::with_voice("pipeline", "page").await;
    let (a, b) = (Paired::new(&s).await, Paired::new(&s).await);
    for round in 0..5 {
        let (mut one, mut two) = tokio::join!(a.calls(None), b.calls(None));
        let (first, second) = tokio::join!(verdict(&mut one), verdict(&mut two));
        let (winner, loser) = if first == live() { (one, second) } else { (two, first.clone()) };
        assert_eq!(loser, busy(), "round {round}");
        assert!(hang_up(winner).await, "round {round}: nobody got in");
    }
}

/// How a client goes: it says so, it closes its socket, or its connection is just gone.
#[derive(Debug, Clone, Copy)]
enum Goes {
    Stops,
    Closes,
    IsLost,
}

/// A client goes while the live engine has no server: the daemon's audio and another phone find the place free within 2 s.
async fn a_client_that_goes_frees_its_place(s: &Stage, a: &Paired, b: &Paired, how: Goes, after: Duration) {
    let mut call = a.calls(None).await;
    hears(&mut call, ("status", "connecting")).await;
    let start = || async { s.daemon.window(Method::POST, "/api/voice/start", json!({})).await.1["error"]["code"].as_str().unwrap_or("").to_string() };
    assert_eq!(start().await, "busy");
    tokio::time::sleep(after).await;
    // Kept open where the client only says so.
    let mut held = None;
    match how {
        Goes::Stops => {
            call.send(Message::Text(json!({"type": "stop"}).to_string().into())).await.unwrap();
            held = Some(call);
        }
        Goes::Closes => call.close(None).await.unwrap(),
        Goes::IsLost => drop(call),
    }
    let since = std::time::Instant::now();
    // There are no audio programs here: a start that is not busy says so.
    while start().await != "unavailable" {
        assert!(since.elapsed() < Duration::from_secs(2), "{how:?}: the place is still taken");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let mut next = b.calls(None).await;
    hears(&mut next, ("type", "engine")).await;
    assert!(hang_up(next).await, "{how:?}: the second phone was in");
    drop(held);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_client_that_goes_while_the_server_is_away_frees_its_place_at_once() {
    let _one = ONE_LIVE.lock().await;
    let s = Stage::with_voice("live", "daemon").await;
    let (a, b) = (Paired::new(&s).await, Paired::new(&s).await);
    // Nobody listens: the engine waits to try again, 2.4 s from the third time on.
    for how in [Goes::Stops, Goes::Closes, Goes::IsLost] {
        a_client_that_goes_frees_its_place(&s, &a, &b, how, Duration::from_millis(2600)).await;
    }
    // A server that takes the connection and never answers: the engine is in its connect.
    let silent = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, live_port())).await.unwrap();
    for how in [Goes::Stops, Goes::Closes, Goes::IsLost] {
        a_client_that_goes_frees_its_place(&s, &a, &b, how, Duration::from_millis(300)).await;
    }
    drop(silent);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_client_that_stays_is_connected_when_the_server_is_back() {
    let one = ONE_LIVE.lock().await;
    let s = Stage::with_voice("live", "page").await;
    let p = Paired::new(&s).await;
    let mut call = p.calls(None).await;
    // The second time: the first one failed and its wait is over.
    hears(&mut call, ("status", "connecting")).await;
    hears(&mut call, ("status", "connecting")).await;
    call.send(Message::Text(json!({"type": "text", "text": "typed while it waits"}).to_string().into())).await.unwrap();
    let model = Live::on(one).await;
    model.hears("setup").await;
    model.says.send(json!({"setupComplete": {}})).unwrap();
    assert_eq!(verdict(&mut call).await, live());
    model.hears("typed while it waits").await;
    assert!(hang_up(call).await);
}
