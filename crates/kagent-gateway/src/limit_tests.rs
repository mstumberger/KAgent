//! The limits of a device and the waits of a source (remote.md sections 8.3 and 8.4), through the parts that hold them. The counting itself
//! is tested in `quota.rs`, `sessions.rs` and `waits.rs`.

use std::net::{IpAddr, Ipv4Addr};
use std::sync::Arc;
use std::time::Duration;

use kagent_core::remote::{Around, Mode, SourceRule};
use rustls::version::TLS13;
use serde_json::json;
use tokio::io::{AsyncWriteExt, DuplexStream};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{mpsc, watch};
use tokio::task::JoinSet;

use crate::counts::Counts;
use crate::pass::converse;
use crate::pass_tests::{connect, daemon, status, Phone as Connection};
use crate::quota::{BURST, EVENTS, RUNNING};
use crate::serve::{arrive, Hall};
use crate::sessions::{Sessions, LINGER};
use crate::test_rig::{ask, client, read_until, Allowed, Backend, Phone, Rig, DAEMON_PORT};
use crate::waits::OF_STRANGERS;

const HEALTH: &str = "GET /gateway/health HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n";

/// One more connection that shares what `first` may use.
fn beside(first: &Connection, port: u16) -> DuplexStream {
    let (io, ours) = tokio::io::duplex(64 * 1024);
    tokio::spawn(converse(ours, daemon(port), first.seat().presence(), Arc::default(), std::future::pending()));
    io
}

/// The clock stands still but for waits: no turn comes back by itself.
#[tokio::test(start_paused = true)]
async fn a_device_that_asks_too_fast_waits() {
    let mut phone = connect(DAEMON_PORT);
    let mut asks = 0;
    let answer = loop {
        phone.io.write_all(b"GET /gateway/health HTTP/1.1\r\n\r\n").await.unwrap();
        let answer = read_until(&mut phone.io, |t| t.ends_with('}')).await;
        if status(&answer) != 200 {
            break answer;
        }
        asks += 1;
    };
    assert_eq!(asks, BURST);
    assert!(status(&answer) == 429 && answer.contains(r#""code":"rate_limited""#) && answer.to_lowercase().contains("retry-after: 1\r\n"), "{answer}");
    tokio::time::advance(Duration::from_secs(1)).await;
    phone.io.write_all(b"GET /gateway/health HTTP/1.1\r\n\r\n").await.unwrap();
    assert_eq!(status(&read_until(&mut phone.io, |t| t.ends_with('}')).await), 200, "a second later, as it was told");
}

#[tokio::test]
async fn so_many_requests_and_sockets_at_once_and_a_place_that_ends_is_free() {
    let (go, wait) = watch::channel(false);
    let (tell, mut told) = mpsc::unbounded_channel();
    let b = Backend::new(move |request, mut tcp: TcpStream| {
        let (mut wait, tell) = (wait.clone(), tell.clone());
        async move {
            if request.starts_with("GET /ws") {
                tcp.write_all(b"HTTP/1.1 101 x\r\nconnection: upgrade\r\nupgrade: websocket\r\n\r\n!").await.unwrap();
                std::future::pending::<()>().await;
            }
            tell.send(()).unwrap();
            wait.wait_for(|go| *go).await.unwrap();
            tcp.write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 2\r\n\r\n{}").await.unwrap();
        }
    })
    .await;
    let first = connect(b.port);
    let mut running = Vec::new();
    for _ in 0..RUNNING {
        let mut io = beside(&first, b.port);
        io.write_all(b"GET /api/x HTTP/1.1\r\n\r\n").await.unwrap();
        told.recv().await.unwrap();
        running.push(io);
    }
    let mut more = beside(&first, b.port);
    more.write_all(b"GET /api/x HTTP/1.1\r\n\r\n").await.unwrap();
    assert_eq!(status(&read_until(&mut more, |t| t.ends_with('}')).await), 429);

    // Sockets have places of their own.
    let upgrade = b"GET /ws HTTP/1.1\r\nConnection: Upgrade\r\nUpgrade: websocket\r\n\r\n";
    let mut sockets = Vec::new();
    for _ in 0..EVENTS {
        let mut io = beside(&first, b.port);
        io.write_all(upgrade).await.unwrap();
        read_until(&mut io, |t| t.ends_with('!')).await;
        sockets.push(io);
    }
    more.write_all(upgrade).await.unwrap();
    assert_eq!(status(&read_until(&mut more, |t| t.ends_with('}')).await), 429);

    go.send_replace(true);
    for io in &mut running {
        assert_eq!(status(&read_until(io, |t| t.ends_with("{}")).await), 200);
    }
    more.write_all(b"GET /api/x HTTP/1.1\r\n\r\n").await.unwrap();
    assert_eq!(status(&read_until(&mut more, |t| t.ends_with("{}")).await), 200, "a place is free");
    assert_eq!(first.seat().presence().quota().place(crate::target::Way::Events, true).unwrap_err().status, 429, "the sockets still stand");
}

/// A listener whose callers come from where the test says.
struct Street {
    hall: Arc<Hall>,
    listener: TcpListener,
    pin: String,
    phone: Phone,
    open: JoinSet<()>,
    _list: watch::Sender<kagent_core::remote::wire::DeviceList>,
    _rig: Rig,
}

const HOME: IpAddr = IpAddr::V4(Ipv4Addr::new(198, 51, 100, 7));
const STRANGER: IpAddr = IpAddr::V4(Ipv4Addr::new(203, 0, 113, 5));

impl Street {
    async fn new() -> Self {
        let rig = Rig::new(json!({"mode": "lan", "address": "127.0.0.1"}));
        let (ready, phone) = (rig.prepare().unwrap(), Phone::new());
        let (_list, devices) = watch::channel(Default::default());
        let door = Arc::new(Allowed { certs: vec![phone.cert.clone()], optional: false });
        let hall = Hall::new(&ready, door, Arc::<Counts>::default(), devices, Sessions::new(mpsc::unbounded_channel().0, LINGER), DAEMON_PORT, Arc::default());
        let sources = SourceRule { mode: Mode::Public, around: Around { under_kagent_home: true, daemon_port: DAEMON_PORT } };
        let hall = Arc::new(Hall { sources, ..Arc::into_inner(hall).unwrap() });
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        Self { hall, listener, pin: ready.identity.fingerprint.clone(), phone, open: JoinSet::new(), _list, _rig: rig }
    }

    /// A connection that says nothing.
    async fn quiet(&mut self, from: IpAddr) -> TcpStream {
        let (theirs, ours) = tokio::join!(TcpStream::connect(self.listener.local_addr().unwrap()), self.listener.accept());
        arrive(ours.unwrap().0, from, &self.hall, &mut self.open);
        theirs.unwrap()
    }

    /// What the phone is answered when it comes from there; empty: closed.
    async fn health(&mut self, from: IpAddr) -> bool {
        let port = self.listener.local_addr().unwrap().port();
        let asked = ask(port, client(&self.pin, Some(&self.phone), &TLS13), HEALTH);
        let arrival = async {
            let stream = self.listener.accept().await.unwrap().0;
            arrive(stream, from, &self.hall, &mut self.open);
        };
        tokio::join!(asked, arrival).0.contains(r#"{"ok":true}"#)
    }

    async fn junk(&mut self, from: IpAddr, times: usize) {
        for _ in 0..times {
            let mut tcp = self.quiet(from).await;
            // Closed before TLS or after the first bytes: it ends in both cases.
            let _ = tcp.write_all(b"GET / HTTP/1.1\r\n\r\n").await;
            let _ = tokio::io::AsyncReadExt::read(&mut tcp, &mut [0; 8]).await;
        }
    }
}

#[tokio::test]
async fn a_stranger_who_hammers_shuts_out_himself_and_no_paired_device() {
    let mut s = Street::new().await;
    s.junk(STRANGER, 40).await;
    assert!(!s.health(STRANGER).await, "its source is shut out, whoever comes from there");
    assert!(s.health(HOME).await, "another address is not");
    // From the phone's own address, as behind a relay: slowed, and the phone still gets in.
    s.junk(HOME, 8).await;
    assert!(s.health(HOME).await);

    // Strangers who begin a handshake and say nothing take their places, never those of the phone.
    let mut held = Vec::new();
    for n in 0..OF_STRANGERS as u8 + 20 {
        held.push(s.quiet(IpAddr::from([203, 0, 114, n])).await);
    }
    assert!(!s.health(IpAddr::from([192, 0, 2, 1])).await, "no place for one nobody knows");
    assert!(s.health(HOME).await, "and one for the phone");
}

/// The Gateway stands in the network: it starts no program (section 2).
#[test]
fn the_crate_starts_no_program() {
    let word = ["Comm", "and"].concat();
    let mut files = 0;
    for e in std::fs::read_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/src")).unwrap().flatten() {
        assert!(e.file_type().unwrap().is_file(), "a folder is not read here");
        assert!(!std::fs::read_to_string(e.path()).unwrap().contains(&word), "{}", e.path().display());
        files += 1;
    }
    assert!(files > 20, "{files}");
}
