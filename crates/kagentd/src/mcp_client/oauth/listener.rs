//! The one-time loopback listener of a sign-in (mcp-client.md section 9.7): on `127.0.0.1`, a random path, open only during one attempt
//! (at most its time limit), it takes exactly ONE request whose `state` is the attempt's and is closed at once after it. Any other
//! request is answered 400 and does not end the attempt, so a stray request on loopback can neither cancel the owner's sign-in nor
//! inject a code. The page it answers says "You can close this tab." and nothing else.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use rand::TryRngCore;
use reqwest::Url;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{mpsc, watch};
use tokio::task::JoinSet;

use super::super::untrusted;

/// How the listener ended.
#[derive(Debug, Clone, PartialEq)]
pub enum Outcome {
    Code(String),
    /// The authorization server's `error`, with the right `state`.
    Refused(String),
    TimedOut,
    Cancelled,
}

pub const PAGE: &str = "You can close this tab.";
const WRONG: &str = "This is not the sign-in answer KAgent waits for.";
const HEAD_MAX: usize = 8 * 1024;
const HEAD_TIME: Duration = Duration::from_secs(5);

/// `bytes` random bytes from the operating system, in base64url; `None` when the system has none to give.
pub fn random(bytes: usize) -> Option<String> {
    let mut raw = vec![0u8; bytes];
    rand::rngs::OsRng.try_fill_bytes(&mut raw).ok()?;
    Some(URL_SAFE_NO_PAD.encode(raw))
}

/// Equal in constant time (for the `state`).
pub fn same(a: &str, b: &str) -> bool {
    if a.len() != b.len() {
        return false;
    }
    a.bytes().zip(b.bytes()).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// A listener on `127.0.0.1:<port>` (0: a free port the system picks).
pub async fn bind(port: u16) -> Result<(TcpListener, u16), String> {
    let l = TcpListener::bind(("127.0.0.1", port)).await.map_err(|_| if port == 0 { "no loopback port could be opened for the sign-in".to_string() } else { format!("the port {port} of your registered redirect is in use: close what uses it and try again") })?;
    let port = l.local_addr().map_err(|_| "the sign-in port could not be read".to_string())?.port();
    Ok((l, port))
}

async fn reply(sock: &mut TcpStream, status: &str, text: &str) {
    let resp = format!("HTTP/1.1 {status}\r\nContent-Type: text/plain; charset=utf-8\r\nCache-Control: no-store\r\nReferrer-Policy: no-referrer\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{text}", text.len());
    let _ = sock.write_all(resp.as_bytes()).await;
    let _ = sock.shutdown().await;
}

/// The request line's target, read within the limits.
async fn target(sock: &mut TcpStream) -> Option<String> {
    let mut head: Vec<u8> = Vec::new();
    let read = async {
        let mut buf = [0u8; 1024];
        while !head.windows(4).any(|w| w == b"\r\n\r\n") {
            let n = sock.read(&mut buf).await.ok()?;
            if n == 0 || head.len() + n > HEAD_MAX {
                return None;
            }
            head.extend_from_slice(&buf[..n]);
        }
        Some(())
    };
    tokio::time::timeout(HEAD_TIME, read).await.ok()??;
    let line = String::from_utf8_lossy(&head).lines().next()?.to_string();
    let mut parts = line.split(' ');
    match (parts.next(), parts.next()) {
        (Some("GET"), Some(t)) if t.starts_with('/') => Some(t.to_string()),
        _ => None,
    }
}

async fn one(mut sock: TcpStream, path: Arc<String>, state: Arc<String>, taken: Arc<AtomicBool>, tx: mpsc::Sender<Outcome>) {
    let Some(t) = target(&mut sock).await else { return reply(&mut sock, "400 Bad Request", WRONG).await };
    let Ok(url) = Url::parse(&format!("http://127.0.0.1{t}")) else { return reply(&mut sock, "400 Bad Request", WRONG).await };
    let get = |k: &str| url.query_pairs().find(|(n, _)| n == k).map(|(_, v)| v.to_string());
    let good = url.path() == path.as_str() && get("state").is_some_and(|s| same(&s, &state));
    let outcome = match (good, get("code"), get("error")) {
        (true, Some(code), _) if !code.is_empty() && code.len() <= 4096 => Outcome::Code(code),
        (true, None, Some(e)) => Outcome::Refused(untrusted::line(&e, 80)),
        _ => return reply(&mut sock, "400 Bad Request", WRONG).await,
    };
    if taken.swap(true, Ordering::SeqCst) {
        return reply(&mut sock, "400 Bad Request", WRONG).await;
    }
    reply(&mut sock, "200 OK", PAGE).await;
    let _ = tx.send(outcome).await;
}

/// Serve one attempt: the first good request, the time limit, or Cancel ends it. The listener is dropped (closed) when this returns,
/// and every connection still being read is ended with it.
pub async fn serve(listener: TcpListener, path: String, state: String, limit: Duration, mut cancel: watch::Receiver<bool>) -> Outcome {
    let (tx, mut rx) = mpsc::channel::<Outcome>(1);
    let (path, state, taken) = (Arc::new(path), Arc::new(state), Arc::new(AtomicBool::new(false)));
    let mut conns: JoinSet<()> = JoinSet::new();
    let deadline = tokio::time::sleep(limit);
    tokio::pin!(deadline);
    loop {
        tokio::select! {
            _ = &mut deadline => return Outcome::TimedOut,
            changed = cancel.changed() => {
                if changed.is_err() || *cancel.borrow() {
                    return Outcome::Cancelled;
                }
            }
            Some(o) = rx.recv() => return o,
            accepted = listener.accept() => {
                if let Ok((sock, _)) = accepted {
                    conns.spawn(one(sock, path.clone(), state.clone(), taken.clone(), tx.clone()));
                }
            }
            Some(_) = conns.join_next(), if !conns.is_empty() => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use super::super::sock_probe::{held, listening_inode};

    async fn up(limit: Duration) -> (u16, u64, watch::Sender<bool>, tokio::task::JoinHandle<Outcome>) {
        let (l, port) = bind(0).await.unwrap();
        let inode = listening_inode(port);
        let (cancel, rx) = watch::channel(false);
        let task = tokio::spawn(serve(l, "/kagent-oauth/p4th".into(), "st4te".into(), limit, rx));
        (port, inode, cancel, task)
    }

    async fn get(port: u16, target: &str) -> (u16, String) {
        let r = reqwest::get(format!("http://127.0.0.1:{port}{target}")).await.unwrap();
        (r.status().as_u16(), r.text().await.unwrap())
    }

    /// Our listening socket is gone. Not "a connect to the port fails": another test may bind the same number once it is free.
    fn closed(inode: u64) -> bool {
        !held(inode)
    }

    #[tokio::test]
    async fn a_stray_request_is_400_and_does_not_end_the_attempt_and_the_good_one_ends_it_and_closes_the_port() {
        let (port, inode, _cancel, task) = up(Duration::from_secs(10)).await;
        for stray in ["/kagent-oauth/p4th?code=evil&state=wrong", "/kagent-oauth/p4th?code=evil", "/other?code=c&state=st4te", "/kagent-oauth/p4th?state=st4te", "/kagent-oauth/p4th?code=c&state=st4tf"] {
            assert_eq!(get(port, stray).await, (400, WRONG.to_string()), "{stray}");
        }
        let mut raw = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        raw.write_all(b"POST /kagent-oauth/p4th?code=c&state=st4te HTTP/1.1\r\nHost: x\r\n\r\n").await.unwrap();
        let mut back = String::new();
        raw.read_to_string(&mut back).await.unwrap();
        assert!(back.starts_with("HTTP/1.1 400"), "only GET: {back}");
        assert!(!task.is_finished(), "the attempt goes on after strays");
        let (status, body) = get(port, "/kagent-oauth/p4th?code=the-code&state=st4te").await;
        assert_eq!((status, body.as_str()), (200, PAGE), "the page says only that: no code, no token");
        assert_eq!(task.await.unwrap(), Outcome::Code("the-code".into()));
        assert!(closed(inode), "closed at once after the one good request");
    }

    #[tokio::test]
    async fn the_time_limit_and_cancel_close_the_listener_and_an_error_with_the_right_state_ends_it() {
        let (_port, inode, _c, task) = up(Duration::from_millis(150)).await;
        assert_eq!(task.await.unwrap(), Outcome::TimedOut);
        assert!(closed(inode), "closed after the time limit");
        let (_port, inode, cancel, task) = up(Duration::from_secs(10)).await;
        cancel.send(true).unwrap();
        assert_eq!(task.await.unwrap(), Outcome::Cancelled);
        assert!(closed(inode), "closed by Cancel");
        let (port, _inode, _c, task) = up(Duration::from_secs(10)).await;
        assert_eq!(get(port, "/kagent-oauth/p4th?error=access_denied&state=st4te").await.0, 200);
        assert_eq!(task.await.unwrap(), Outcome::Refused("access_denied".into()));
    }

    #[tokio::test]
    async fn a_connection_that_sends_nothing_does_not_block_the_browser() {
        let (port, _inode, _c, task) = up(Duration::from_secs(10)).await;
        let _silent = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        let mut big = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        let _ = big.write_all(format!("GET /kagent-oauth/p4th?code=c&state=st4te&x={} HTTP/1.1\r\n\r\n", "a".repeat(9000)).as_bytes()).await;
        let mut back = Vec::new();
        let _ = big.read_to_end(&mut back).await;
        assert!(!String::from_utf8_lossy(&back).contains("200 OK"), "a head over 8 KiB is not taken");
        assert!(!task.is_finished());
        assert_eq!(get(port, "/kagent-oauth/p4th?code=c&state=st4te").await.0, 200);
        assert_eq!(task.await.unwrap(), Outcome::Code("c".into()));
    }

    #[test]
    fn random_values_are_fresh_and_the_compare_is_exact() {
        let (a, b) = (random(32).unwrap(), random(32).unwrap());
        assert_eq!(a.len(), 43);
        assert_ne!(a, b);
        assert!(same("abc", "abc") && !same("abc", "abd") && !same("abc", "ab"));
    }
}
