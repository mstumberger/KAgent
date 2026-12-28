use std::net::Ipv4Addr;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};

use kagent_core::remote::{Around, Mode, Refusal, SourceRule};
use rustls::version::{TLS12, TLS13};
use serde_json::json;
use tokio::net::TcpStream;
use tokio::task::JoinHandle;

use crate::counts::Counts;
use crate::door::Door;
use crate::serve::{bind, public_warning, serve, Gateway, Hall, Timing};
use crate::sessions::{Sessions, LINGER};
use crate::test_rig::{ask, client, free_port, raw, until_port, Allowed, Daemon, Phone, Rig, DAEMON_PORT};

const HEALTH: &str = "GET /gateway/health HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n";

struct Running {
    port: u16,
    pin: String,
    counts: Arc<Counts>,
    daemon: Arc<Daemon>,
    task: JoinHandle<Refusal>,
    _rig: Rig,
}

fn start(daemon: Arc<Daemon>, door: Arc<dyn Door>, give_up: Duration) -> Running {
    let port = free_port();
    let rig = Rig::new(json!({"mode": "lan", "address": "127.0.0.1", "port": port}));
    let ready = rig.prepare().unwrap();
    let (pin, counts) = (ready.identity.fingerprint.clone(), Arc::<Counts>::default());
    let g = Gateway { ready, daemon_port: DAEMON_PORT, control: daemon.clone(), door, timing: Timing { retry: Duration::from_millis(20), give_up }, counts: counts.clone(), offer: Arc::default() };
    Running { port, pin, counts, daemon, task: tokio::spawn(async move { g.run().await }), _rig: rig }
}

const LONG: Duration = Duration::from_secs(60);

fn allowing(phone: &Phone) -> Arc<Allowed> {
    Arc::new(Allowed { certs: vec![phone.cert.clone()], optional: false })
}

async fn up(phone: &Phone) -> Running {
    let r = start(Daemon::standing(), allowing(phone), LONG);
    until_port(r.port, true).await;
    r
}

/// The count is made just after the caller sees its connection end.
async fn counted(counts: &Counts, want: u64) {
    for _ in 0..1000 {
        if counts.handshakes.load(Ordering::Relaxed) >= want {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(counts.handshakes.load(Ordering::Relaxed), want);
}

#[test]
fn the_daemon_is_asked_for_a_minute() {
    let t = Timing::default();
    assert_eq!((t.retry, t.give_up), (Duration::from_secs(2), Duration::from_secs(60)));
}

#[tokio::test]
async fn the_health_answer_says_ok_and_nothing_else() {
    let phone = Phone::new();
    let r = up(&phone).await;
    let text = ask(r.port, client(&r.pin, Some(&phone), &TLS13), HEALTH).await;
    let (head, body) = text.split_once("\r\n\r\n").unwrap();
    assert_eq!(body, r#"{"ok":true}"#);
    let mut names: Vec<String> = head.lines().skip(1).map(|l| l.split(':').next().unwrap().to_lowercase()).collect();
    names.sort();
    assert!(head.starts_with("HTTP/1.1 200 "));
    assert_eq!(names, ["connection", "content-length", "content-type", "date"]);
    let lower = text.to_lowercase();
    for word in ["kagent", env!("CARGO_PKG_VERSION"), "server", "hyper", "lan"] {
        assert!(!lower.contains(word), "{word}: {text}");
    }
    for request in ["GET / HTTP/1.1", "GET /api/agent HTTP/1.1", "POST /gateway/health HTTP/1.1", "GET /gateway/health/ HTTP/1.1", "POST /gateway/version HTTP/1.1"] {
        let text = ask(r.port, client(&r.pin, Some(&phone), &TLS13), &format!("{request}\r\nHost: x\r\nConnection: close\r\n\r\n")).await;
        assert!(text.starts_with("HTTP/1.1 404 ") && text.contains("not_found") && !text.to_lowercase().contains("kagent"), "{request}: {text}");
    }
}

#[tokio::test]
async fn nobody_but_an_allowed_phone_gets_an_answer() {
    let phone = Phone::new();
    let r = up(&phone).await;
    assert_ne!(ask(r.port, client(&r.pin, Some(&phone), &TLS13), HEALTH).await, "", "a source a Paired device came from is not shut out by what follows");
    counted(&r.counts, 1).await; // `up` itself knocked once, with no hello
    assert_eq!(ask(r.port, client(&r.pin, None, &TLS13), HEALTH).await, "", "no certificate");
    assert_eq!(ask(r.port, client(&r.pin, Some(&Phone::new()), &TLS13), HEALTH).await, "", "a stranger's certificate");
    assert_eq!(ask(r.port, client(&r.pin, Some(&phone), &TLS12), HEALTH).await, "", "TLS 1.2, even of a phone that is allowed");
    assert_eq!(ask(r.port, client("another fingerprint", Some(&phone), &TLS13), HEALTH).await, "", "the app leaves another Gateway");
    counted(&r.counts, 5).await;
    assert_ne!(ask(r.port, client(&r.pin, Some(&phone), &TLS13), HEALTH).await, "", "the allowed one still does");
    assert_eq!(r.counts.handshakes.load(Ordering::Relaxed), 5, "and is no failure");
}

#[tokio::test]
async fn a_verifier_that_makes_the_certificate_optional_still_opens_nothing() {
    let r = start(Daemon::standing(), Arc::new(Allowed { certs: vec![], optional: true }), LONG);
    until_port(r.port, true).await;
    assert_eq!(ask(r.port, client(&r.pin, None, &TLS13), HEALTH).await, "");
}

#[tokio::test]
async fn bytes_that_are_no_tls_hello_get_no_reply_at_all() {
    let phone = Phone::new();
    let r = up(&phone).await;
    assert_ne!(ask(r.port, client(&r.pin, Some(&phone), &TLS13), HEALTH).await, "", "so that no wait answers for the check below");
    for bytes in [HEALTH.as_bytes(), b"SSH-2.0-x\r\n", &[0u8; 64], &[22, 3, 1, 0, 5, 2, 0, 0, 0, 0], &[21, 3, 3, 0, 2, 1, 0]] {
        assert_eq!(raw(r.port, bytes).await, b"", "{bytes:?}");
    }
    counted(&r.counts, 6).await;
}

#[tokio::test]
async fn a_source_the_mode_does_not_take_is_closed_before_tls_and_counted() {
    let phone = Phone::new();
    let rig = Rig::new(json!({"mode": "lan", "address": "127.0.0.1"}));
    let ready = rig.prepare().unwrap();
    let door = allowing(&phone);
    // Without KAGENT_HOME loopback is no private address: this very connection is of a class that `lan` does not take.
    for (mode, home, answered) in [(Mode::Lan, false, false), (Mode::Vpn, false, false), (Mode::Lan, true, true), (Mode::Public, false, true)] {
        let listener = bind((Ipv4Addr::LOCALHOST, 0).into()).unwrap();
        let port = listener.local_addr().unwrap().port();
        let sources = SourceRule { mode, around: Around { under_kagent_home: home, daemon_port: DAEMON_PORT } };
        let counts = Arc::<Counts>::default();
        let (stop, lost) = tokio::sync::oneshot::channel();
        let (_list, devices) = tokio::sync::watch::channel(Default::default());
        let hall = Hall { sources, ..Arc::into_inner(Hall::new(&ready, door.clone(), counts.clone(), devices, Sessions::new(tokio::sync::mpsc::unbounded_channel().0, LINGER), DAEMON_PORT, Arc::default())).unwrap() };
        let task = tokio::spawn(serve(listener, Arc::new(hall), lost));
        let got = ask(port, client(&ready.identity.fingerprint, Some(&phone), &TLS13), HEALTH).await;
        assert_eq!(!got.is_empty(), answered, "{mode} home={home}");
        assert_eq!(counts.sources.load(Ordering::Relaxed), u64::from(!answered), "{mode} home={home}");
        assert_eq!(counts.handshakes.load(Ordering::Relaxed), 0, "TLS never started");
        drop(stop);
        task.await.unwrap();
    }
}

#[tokio::test]
async fn no_daemon_is_26_and_the_port_was_never_open() {
    let r = start(Arc::default(), Arc::new(Allowed::default()), Duration::from_millis(400));
    let began = Instant::now();
    while !r.task.is_finished() {
        assert!(TcpStream::connect((Ipv4Addr::LOCALHOST, r.port)).await.is_err(), "a listener without a daemon");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    assert_eq!(r.task.await.unwrap(), Refusal::NoDaemon(DAEMON_PORT));
    assert!(began.elapsed() >= Duration::from_millis(350), "it was tried for the whole time");
    assert!(r.daemon.asked.load(Ordering::SeqCst) > 3, "and more than once");
}

#[tokio::test]
async fn a_key_that_is_not_taken_is_24_at_once() {
    let d = Daemon::standing();
    d.refuse.store(true, Ordering::SeqCst);
    let r = start(d, Arc::new(Allowed::default()), LONG);
    assert_eq!(r.task.await.unwrap(), Refusal::KeyRefused);
    assert_eq!(r.daemon.asked.load(Ordering::SeqCst), 1);
    assert!(TcpStream::connect((Ipv4Addr::LOCALHOST, r.port)).await.is_err());
}

#[tokio::test]
async fn a_port_that_is_taken_is_23_and_no_other_is_tried() {
    let held = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let port = held.local_addr().unwrap().port();
    let rig = Rig::new(json!({"mode": "lan", "address": "127.0.0.1", "port": port}));
    let g = Gateway { ready: rig.prepare().unwrap(), daemon_port: DAEMON_PORT, control: Daemon::standing(), door: Arc::new(Allowed::default()), timing: Timing::default(), counts: Arc::default(), offer: Arc::default() };
    let refusal = g.run().await;
    assert_eq!(refusal, Refusal::CannotListen(Ipv4Addr::LOCALHOST.into(), port, "address in use".into()));
}

#[tokio::test]
async fn a_lost_daemon_closes_everything_and_the_listener_comes_back_with_it() {
    let phone = Phone::new();
    let r = up(&phone).await;
    let mut idle = TcpStream::connect((Ipv4Addr::LOCALHOST, r.port)).await.unwrap();
    r.daemon.stop();
    until_port(r.port, false).await;
    let mut buf = Vec::new();
    // Closed or reset: over, in both cases, long before the 10 s of an unfinished handshake.
    let ended = tokio::time::timeout(Duration::from_secs(5), tokio::io::AsyncReadExt::read_to_end(&mut idle, &mut buf)).await;
    assert!(ended.is_ok() && buf.is_empty(), "an open connection outlived the daemon");
    assert!(!r.task.is_finished());
    r.daemon.up.store(true, Ordering::SeqCst);
    until_port(r.port, true).await;
    assert!(ask(r.port, client(&r.pin, Some(&phone), &TLS13), HEALTH).await.contains(r#"{"ok":true}"#));
    let hellos = r.daemon.hellos.lock().unwrap().clone();
    assert!(hellos.len() == 2 && hellos[0] == hellos[1], "it says the same hello again");
    // The daemon comes back and does not know the key any more (it was revoked): the Gateway ends.
    r.daemon.refuse.store(true, Ordering::SeqCst);
    r.daemon.stop();
    assert_eq!(r.task.await.unwrap(), Refusal::KeyRefused);
}

#[tokio::test]
async fn an_ipv6_socket_takes_no_ipv4_connection() {
    let Ok(l) = bind("[::]:0".parse().unwrap()) else {
        return; // this machine has no IPv6
    };
    let port = l.local_addr().unwrap().port();
    assert!(TcpStream::connect((Ipv4Addr::LOCALHOST, port)).await.is_err());
}

#[test]
fn the_public_warning_is_the_text_of_the_spec() {
    let rig = Rig::new(json!({"mode": "public", "address": "2001:db8::1", "publicAcknowledgement": kagent_core::remote::ACKNOWLEDGEMENT}));
    let text = public_warning(&rig.prepare().unwrap().listen);
    let spec = include_str!("../../../docs/specs/remote.md").replace("\n> ", " ");
    assert!(spec.contains(&text.replace("[2001:db8::1]:7443", "<address>:<port>")), "{text}");
}
