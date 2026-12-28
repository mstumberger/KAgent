//! The real control connection against a stand-in for the daemon that speaks WebSocket. The real daemon: `kagentd/tests/remote_pairing.rs`.

use std::time::Duration;

use futures::{SinkExt, StreamExt};
use kagent_core::remote::wire::{DeviceKey, DeviceList, Hello, ToDaemon, ToGateway};
use kagent_core::remote::Mode;
use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::{accept_async, WebSocketStream};

use crate::control::{Control, ControlError, GatewayKey};
use crate::daemon::Daemon;
use crate::test_rig::key_text;

fn hello() -> Hello {
    Hello { version: "1".into(), mode: Mode::Lan, address: "127.0.0.1".into(), port: 7443, advertise: "127.0.0.1".into(), fingerprint: "f".into(), pid: 1 }
}

async fn listener() -> (TcpListener, Daemon) {
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = l.local_addr().unwrap().port();
    (l, Daemon { port })
}

/// Take one connection as the daemon does: the path and the key are right, no `Origin`.
async fn taken(l: &TcpListener) -> WebSocketStream<TcpStream> {
    let (tcp, _) = l.accept().await.unwrap();
    // Looked at and left in the socket for the handshake.
    let mut buf = [0u8; 4096];
    let head = loop {
        let n = tcp.peek(&mut buf).await.unwrap();
        let head = String::from_utf8_lossy(&buf[..n]).to_lowercase();
        if n == 0 || head.contains("\r\n\r\n") {
            break head;
        }
        tokio::task::yield_now().await;
    };
    assert!(head.starts_with("get /api/gateway/control http/1.1\r\n"), "{head}");
    assert!(head.contains(&format!("\r\nauthorization: bearer {}\r\n", key_text())) && !head.contains("\r\norigin:"));
    accept_async(tcp).await.unwrap()
}

async fn read(ws: &mut WebSocketStream<TcpStream>) -> Value {
    loop {
        if let Message::Text(t) = ws.next().await.unwrap().unwrap() {
            return serde_json::from_str(&t).unwrap();
        }
    }
}

fn list(ids: &[&str]) -> DeviceList {
    DeviceList { devices: ids.iter().map(|id| DeviceKey { id: id.to_string(), tls_key: "k".into() }).collect(), revoked: vec![] }
}

fn key() -> GatewayKey {
    GatewayKey::parse(key_text().as_bytes()).unwrap()
}

#[tokio::test]
async fn it_stands_from_the_device_list_on_and_carries_both_ways() {
    let (l, daemon) = listener().await;
    let served = tokio::spawn(async move {
        let mut ws = taken(&l).await;
        assert_eq!(read(&mut ws).await["type"], "hello");
        ws.send(Message::text(json!({"type": "devices", "devices": [{"id": "d_00000001", "tlsKey": "k"}], "revoked": []}).to_string())).await.unwrap();
        ws.send(Message::text(json!({"type": "drop", "device": "d_00000001"}).to_string())).await.unwrap();
        ws.send(Message::text(json!({"type": "devices", "devices": [], "revoked": []}).to_string())).await.unwrap();
        assert_eq!(read(&mut ws).await, json!({"type": "pairingState", "open": false}));
        // Gone without a word.
    });
    let mut link = daemon.connect(&key(), &hello()).await.unwrap();
    assert_eq!(link.orders.recv().await, Some(ToGateway::Drop { device: "d_00000001".into() }));
    link.devices.wait_for(|d| *d == list(&[])).await.unwrap();
    link.say.send(ToDaemon::PairingState { open: false, error: None }).unwrap();
    served.await.unwrap();
    let lost = tokio::time::timeout(Duration::from_secs(5), link.lost).await;
    assert!(lost.expect("a connection that ended is lost at once").is_err());
}

#[tokio::test]
async fn the_link_is_not_there_before_the_list() {
    // An order first, a message of no table, a close: none of them is a daemon that let the Gateway in.
    for first in [Message::text(r#"{"type":"drop","device":"d_00000001"}"#), Message::text(r#"{"type":"welcome"}"#), Message::Close(None)] {
        let (l, daemon) = listener().await;
        let served = tokio::spawn(async move {
            let mut ws = taken(&l).await;
            read(&mut ws).await;
            ws.send(first).await.unwrap();
        });
        assert_eq!(daemon.connect(&key(), &hello()).await.err(), Some(ControlError::Unreachable));
        served.await.unwrap();
    }
}

#[tokio::test]
async fn an_answer_that_is_no_socket_is_a_refused_key_only_when_it_is_401() {
    for (status, want) in [("401 Unauthorized", ControlError::KeyRefused), ("403 Forbidden", ControlError::Unreachable), ("200 OK", ControlError::Unreachable), ("302 Found", ControlError::Unreachable)] {
        let (l, daemon) = listener().await;
        let served = tokio::spawn(async move {
            let (mut tcp, _) = l.accept().await.unwrap();
            let mut buf = [0u8; 4096];
            let mut got = Vec::new();
            while !got.windows(4).any(|w| w == b"\r\n\r\n") {
                let n = tcp.read(&mut buf).await.unwrap();
                got.extend_from_slice(&buf[..n]);
            }
            tcp.write_all(format!("HTTP/1.1 {status}\r\nContent-Length: 0\r\n\r\n").as_bytes()).await.unwrap();
        });
        assert_eq!(daemon.connect(&key(), &hello()).await.err(), Some(want), "{status}");
        served.await.unwrap();
    }
    let (l, daemon) = listener().await;
    drop(l);
    assert_eq!(daemon.connect(&key(), &hello()).await.err(), Some(ControlError::Unreachable), "nobody there");
}

#[tokio::test]
async fn a_message_of_no_table_ends_it() {
    let (l, daemon) = listener().await;
    let served = tokio::spawn(async move {
        let mut ws = taken(&l).await;
        read(&mut ws).await;
        ws.send(Message::text(json!({"type": "devices", "devices": [], "revoked": []}).to_string())).await.unwrap();
        ws.send(Message::text(json!({"type": "devices", "devices": [], "revoked": [], "everybody": true}).to_string())).await.unwrap();
        while let Some(Ok(_)) = ws.next().await {}
    });
    let link = daemon.connect(&key(), &hello()).await.unwrap();
    assert!(tokio::time::timeout(Duration::from_secs(5), link.lost).await.expect("lost").is_err());
    served.await.unwrap();
}

#[tokio::test]
async fn silence_is_a_loss_after_ten_seconds() {
    let (l, daemon) = listener().await;
    let (keep, kept) = tokio::sync::oneshot::channel::<()>();
    let served = tokio::spawn(async move {
        let mut ws = taken(&l).await;
        read(&mut ws).await;
        ws.send(Message::text(json!({"type": "devices", "devices": [], "revoked": []}).to_string())).await.unwrap();
        // The socket stays open and nobody reads it: no pong comes.
        let _ = kept.await;
    });
    let link = daemon.connect(&key(), &hello()).await.unwrap();
    tokio::time::pause();
    let began = tokio::time::Instant::now();
    assert!(link.lost.await.is_err());
    let took = began.elapsed();
    assert!((Duration::from_secs(9)..=Duration::from_secs(11)).contains(&took), "{took:?}");
    drop(keep);
    served.await.unwrap();
}
