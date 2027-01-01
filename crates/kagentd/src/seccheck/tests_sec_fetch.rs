//! The real fetcher of a proof (security-checks.md section 5.2) against listeners on this machine: no other host is contacted.

use std::net::{IpAddr, SocketAddr};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use reqwest::Url;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

use super::proof::{Answer, Fetcher, PinnedFetcher, BODY_MAX};
use crate::web::guard::address_blocked;

/// The test's judge: this machine passes, everything else as in the daemon.
fn loopback_too(ip: IpAddr) -> bool {
    !ip.is_loopback() && address_blocked(ip)
}

struct Server {
    at: SocketAddr,
    accepted: Arc<AtomicUsize>,
}

/// Answers every connection with `head`, then `drip` again and again when there is one.
async fn server(head: Vec<u8>, drip: Option<&'static [u8]>) -> Server {
    let listener = TcpListener::bind(("127.0.0.1", kagent_core::testkit::spare_port())).await.unwrap();
    let at = listener.local_addr().unwrap();
    let accepted = Arc::new(AtomicUsize::new(0));
    let count = accepted.clone();
    tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            count.fetch_add(1, Ordering::SeqCst);
            let head = head.clone();
            tokio::spawn(async move {
                let mut request = [0; 2048];
                let _ = socket.read(&mut request).await;
                let _ = socket.write_all(&head).await;
                while let Some(more) = drip {
                    tokio::time::sleep(Duration::from_millis(50)).await;
                    if socket.write_all(more).await.is_err() {
                        break;
                    }
                }
            });
        }
    });
    Server { at, accepted }
}

fn reply(status: &str, headers: &str, body: &str) -> Vec<u8> {
    format!("HTTP/1.1 {status}\r\n{headers}content-length: {}\r\nconnection: close\r\n\r\n{body}", body.len()).into_bytes()
}

/// A name that resolves to nothing: only the pinned address can be connected to.
async fn ask(fetcher: &PinnedFetcher, at: SocketAddr) -> Result<Answer, String> {
    let url = Url::parse(&format!("http://site.invalid:{}/.well-known/kagent-check.txt", at.port())).unwrap();
    fetcher.get(&url, &[at]).await
}

fn fetcher() -> PinnedFetcher {
    PinnedFetcher::plain(loopback_too, Duration::from_secs(2))
}

#[tokio::test]
async fn the_connection_goes_to_the_judged_address() {
    let s = server(reply("200 OK", "", "kagent-check=abc"), None).await;
    assert_eq!(ask(&fetcher(), s.at).await.unwrap().body, b"kagent-check=abc");
    assert_eq!(s.accepted.load(Ordering::SeqCst), 1);
    // The daemon's judge refuses this address: nothing is sent.
    let daemons = PinnedFetcher::plain(address_blocked, Duration::from_secs(2));
    assert!(ask(&daemons, s.at).await.unwrap_err().contains("not public"));
    assert_eq!(s.accepted.load(Ordering::SeqCst), 1);
    // And the daemon's own fetcher speaks https only.
    assert!(ask(&PinnedFetcher::new(), s.at).await.is_err());
    assert_eq!(s.accepted.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn a_redirect_is_recorded_and_not_followed() {
    let other = server(reply("200 OK", "", "x"), None).await;
    let to = format!("http://127.0.0.1:{}/x", other.at.port());
    let s = server(reply("302 Found", &format!("location: {to}\r\n"), ""), None).await;
    let answer = ask(&fetcher(), s.at).await.unwrap();
    assert_eq!((answer.status, answer.location.as_deref()), (302, Some(to.as_str())));
    assert_eq!(other.accepted.load(Ordering::SeqCst), 0, "not followed");
}

#[tokio::test]
async fn a_body_over_4_kib_fails() {
    let s = server(reply("200 OK", "", &"a".repeat(BODY_MAX + 1)), None).await;
    let answer = ask(&fetcher(), s.at).await.unwrap();
    assert!(answer.too_long && answer.body.len() <= BODY_MAX);
}

#[tokio::test]
async fn a_body_that_never_ends_fails_within_the_limit() {
    let s = server(b"HTTP/1.1 200 OK\r\ntransfer-encoding: chunked\r\n\r\n".to_vec(), Some(b"1\r\na\r\n")).await;
    let began = Instant::now();
    let fetcher = PinnedFetcher::plain(loopback_too, Duration::from_millis(500));
    assert!(ask(&fetcher, s.at).await.is_err());
    assert!(began.elapsed() < Duration::from_secs(5), "{:?}", began.elapsed());
}

const CHILD: &str = "KAGENT_SC_PROXY_CHILD";

/// Run by the next test, in a process of its own whose environment names a proxy.
/// The half that runs in that process; in the ordinary run of the tests there is nothing for it to do.
#[tokio::test]
async fn with_a_proxy_in_the_environment() {
    let Ok(proxy) = std::env::var(CHILD) else { return };
    let s = server(reply("200 OK", "", "direct"), None).await;
    assert_eq!(ask(&fetcher(), s.at).await.unwrap().body, b"direct", "{proxy}");
}

#[tokio::test]
async fn the_proxy_of_the_environment_is_not_used() {
    let proxy = server(reply("200 OK", "", "from the proxy"), None).await;
    let address = format!("http://{}", proxy.at);
    let mut child = tokio::process::Command::new(std::env::current_exe().unwrap());
    child.args(["--exact", "seccheck::tests_sec_fetch::with_a_proxy_in_the_environment"]).kill_on_drop(true);
    for name in ["http_proxy", "HTTP_PROXY", "https_proxy", "HTTPS_PROXY", "all_proxy", "ALL_PROXY"] {
        child.env(name, &address);
    }
    child.env(CHILD, &address);
    let out = child.env_remove("no_proxy").env_remove("NO_PROXY").output().await.unwrap();
    let said = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success() && said.contains("1 passed"), "{said}");
    assert_eq!(proxy.accepted.load(Ordering::SeqCst), 0);
}
