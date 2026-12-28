//! The two WebSockets through the Gateway (remote.md section 6.6): the upgrade, whose it is, and when it ends.

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::mpsc;

use crate::door_tests::{closes, list, up_before, ID, OTHER};
use crate::pass_tests::{connect, lines, once, status};
use crate::test_rig::{key_text, read_until, Backend};

const TAKEN: &str = "HTTP/1.1 101 Switching Protocols\r\nconnection: Upgrade\r\nupgrade: websocket\r\nsec-websocket-accept: abc=\r\n\r\n";
const UPGRADE: &str = "Upgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: a2V5\r\nSec-WebSocket-Version: 13\r\n";

fn open(path: &str) -> String {
    format!("GET {path} HTTP/1.1\r\nHost: x\r\n{UPGRADE}Sec-WebSocket-Extensions: permessage-deflate\r\nAuthorization: Bearer x\r\nX-KAgent-Device: {OTHER}\r\n\r\n")
}

/// Takes every socket and sends back what comes; `ended` hears of each end.
async fn echo(ended: mpsc::UnboundedSender<()>) -> Backend {
    Backend::new(move |_, mut tcp: TcpStream| {
        let ended = ended.clone();
        async move {
            // Said with the first bytes of the socket behind it: none may be lost.
            tcp.write_all(&[TAKEN.as_bytes(), &[0x81, 1, b'!']].concat()).await.unwrap();
            let mut buf = [0u8; 1024];
            while let Ok(n @ 1..) = tcp.read(&mut buf).await {
                if tcp.write_all(&buf[..n]).await.is_err() {
                    break;
                }
            }
            let _ = ended.send(());
        }
    })
    .await
}

#[tokio::test]
async fn an_upgrade_carries_the_ticket_and_the_gateways_word_of_the_device() {
    let (ended, mut ends) = mpsc::unbounded_channel();
    let b = echo(ended).await;
    for path in ["/ws?ticket=0a0b", "/live?ticket=0a0b&session=s_1"] {
        let mut phone = connect(b.port);
        let session = phone.seat().presence().session().to_string();
        phone.io.write_all(open(path).as_bytes()).await.unwrap();
        let answer = read_until(&mut phone.io, |t| t.ends_with('!')).await;
        assert!(answer.starts_with("HTTP/1.1 101 "), "{answer}");
        let mut names = lines(&answer);
        names.retain(|l| !l.starts_with("date:"));
        assert_eq!(names, ["connection: Upgrade", "sec-websocket-accept: abc=", "upgrade: websocket"]);
        let seen = b.seen().pop().unwrap();
        assert!(seen.starts_with(&format!("GET {path} HTTP/1.1\r\n")));
        let want = [
            format!("authorization: Bearer {}", key_text()),
            "connection: Upgrade".into(),
            format!("host: 127.0.0.1:{}", b.port),
            "sec-websocket-key: a2V5".into(),
            "sec-websocket-version: 13".into(),
            "upgrade: websocket".into(),
            format!("x-kagent-device: {ID}"),
            format!("x-kagent-remote-session: {session}"),
        ];
        assert_eq!(lines(&seen), want);
        let frame = [0x81, 0x82, 1, 2, 3, 4, b'h', b'i'];
        phone.io.write_all(&frame).await.unwrap();
        let mut got = [0; 8];
        phone.io.read_exact(&mut got).await.unwrap();
        assert_eq!(got, frame, "as it is, its mask too");
        drop(phone);
        ends.recv().await.unwrap();
    }
}

#[tokio::test]
async fn a_socket_the_daemon_refuses_is_an_ordinary_answer() {
    let b = Backend::saying("HTTP/1.1 401 Unauthorized\r\ncontent-length: 33\r\n\r\n{\"error\":{\"code\":\"unauthorized\"}}").await;
    let mut phone = connect(b.port);
    for n in 1..=2 {
        phone.io.write_all(open("/ws?ticket=old").as_bytes()).await.unwrap();
        let answer = read_until(&mut phone.io, |t| t.ends_with("}}")).await;
        assert_eq!((status(&answer), b.seen().len()), (401, n), "and the connection goes on");
    }
}

#[tokio::test]
async fn only_the_two_sockets_leave_http() {
    let b = Backend::saying(TAKEN).await;
    for line in ["GET /api/state", "POST /ws", "GET /api/gateway/control"] {
        let answer = connect(b.port).ask(&format!("{line} HTTP/1.1\r\nConnection: close, Upgrade\r\nUpgrade: websocket\r\nSec-WebSocket-Key: a\r\n\r\n")).await;
        assert!([404, 503].contains(&status(&answer)), "{line}: {answer}");
    }
    assert_eq!(status(&once(b.port, "GET /ws", "").await), 503, "a 101 nobody asked for");
    assert!(b.seen().iter().all(|r| !r.to_lowercase().contains("websocket")), "{:?}", b.seen());
}

#[tokio::test]
async fn a_socket_ends_with_its_device_and_with_the_daemon() {
    let (ended, mut ends) = mpsc::unbounded_channel();
    let b = echo(ended).await;
    let r = up_before(b.port).await;
    let ((phone, key), (other, other_key)) = (r.phone(ID), r.phone(OTHER));
    r.daemon.list(list(&[(ID, &key), (OTHER, &other_key)], &[]));
    let mut sockets = Vec::new();
    for p in [&phone, &other] {
        let mut io = r.open(p).await;
        io.write_all(open("/ws?ticket=1").as_bytes()).await.unwrap();
        read_until(&mut io, |t| t.ends_with('!')).await;
        sockets.push(io);
    }
    let (mut others, mut own) = (sockets.pop().unwrap(), sockets.pop().unwrap());
    r.daemon.list(list(&[(OTHER, &other_key)], &[ID]));
    assert!(closes(&mut own).await, "removed from the list");
    ends.recv().await.unwrap();
    others.write_all(&[0x81, 0x80, 0, 0, 0, 0]).await.unwrap();
    others.read_exact(&mut [0; 6]).await.unwrap();
    r.daemon.stop();
    assert!(closes(&mut others).await, "the control connection is lost");
    ends.recv().await.unwrap();
}
