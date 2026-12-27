//! The pairing listener (remote.md section 7.3): open only while the daemon says that a code is in force. It asks for no client
//! certificate, so it takes one kind of request, `POST /pair`, from private addresses, four at a time, and answers nothing else at all.

use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;

use chrono::{DateTime, Utc};
use http_body_util::{BodyExt, Full, Limited};
use hyper::body::{Bytes, Incoming};
use hyper::header::{HeaderValue, CONTENT_TYPE};
use hyper::service::service_fn;
use hyper::{Method, Request, Response, StatusCode};
use hyper_util::rt::TokioIo;
use kagent_core::remote::pair::{PairRequest, Paired, CODE_SECS, MOST_REQUEST};
use kagent_core::remote::wire::{is_device_id, DeviceList, ToDaemon, ToGateway};
use kagent_core::remote::{Listen, Mode, SourceRule};
use rustls::ServerConfig;
use serde_json::{json, Value};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{mpsc, watch, Semaphore};
use tokio::task::JoinSet;
use tokio::time::{sleep, sleep_until, timeout, Instant};

use crate::authority::{as_pem, Authority};
use crate::control::{Control, GatewayKey};
use crate::serve::{bind, handshake, PATIENCE};

/// Phones that talk at the same time.
const SEATS: usize = 4;
/// The daemon sends the new list before it answers; the two come on different connections, so the list is waited for.
const LIST: Duration = Duration::from_secs(5);
/// What the daemon may say no with. Anything else is not for a phone.
const REFUSALS: [&str; 6] = ["no_code", "wrong_code", "wrong_key", "locked", "conflict", "invalid_input"];

/// All that a pairing needs.
pub struct Desk {
    pub listen: Listen,
    pub tls: Arc<ServerConfig>,
    pub authority: Arc<Authority>,
    pub control: Arc<dyn Control>,
    pub key: GatewayKey,
    pub devices: watch::Receiver<DeviceList>,
    pub say: mpsc::UnboundedSender<ToDaemon>,
}

/// The connection is closed without an answer.
#[derive(Debug)]
struct Closed;

impl std::fmt::Display for Closed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("closed without an answer")
    }
}

impl std::error::Error for Closed {}

struct Open {
    listener: TcpListener,
    until: Instant,
}

async fn accept(open: &Option<Open>) -> std::io::Result<(TcpStream, SocketAddr)> {
    match open {
        Some(o) => o.listener.accept().await,
        None => std::future::pending().await,
    }
}

async fn end_of(open: &Option<Open>) {
    match open {
        Some(o) => sleep_until(o.until).await,
        None => std::future::pending().await,
    }
}

impl Desk {
    fn state(&self, open: bool, error: Option<String>) {
        // A daemon that is gone hears nothing, and this ends with it.
        let _ = self.say.send(ToDaemon::PairingState { open, error });
    }

    /// Open for as long as the code lives, never longer than a code can.
    fn open(&self, until: Option<DateTime<Utc>>) -> Result<Open, String> {
        let address = self.listen.pairing.ok_or("there is no pairing address")?;
        let left = until.and_then(|u| (u - Utc::now()).to_std().ok()).ok_or("the code has ended")?;
        let listener = bind(SocketAddr::new(address, self.listen.pairing_port)).map_err(|e| e.kind().to_string())?;
        Ok(Open { listener, until: Instant::now() + left.min(Duration::from_secs(CODE_SECS as u64)) })
    }

    /// Follow the daemon's orders. Never returns: it is dropped with the control connection, and every connection here with it.
    pub async fn attend(self: Arc<Self>, mut orders: mpsc::UnboundedReceiver<ToGateway>, dropped: impl Fn(&str) -> u32) {
        // In every mode, `public` too: a phone is paired from a private address only.
        let sources = SourceRule { mode: Mode::Lan, ..self.listen.sources };
        let seats = Arc::new(Semaphore::new(SEATS));
        let mut talks = JoinSet::new();
        let mut open: Option<Open> = None;
        loop {
            tokio::select! {
                biased;
                order = orders.recv() => match order {
                    Some(ToGateway::Pairing { open: true, until }) => {
                        // The listener of the code before goes first: its port is needed again.
                        drop(open.take());
                        let opened = self.open(until);
                        self.state(opened.is_ok(), opened.as_ref().err().cloned());
                        open = opened.ok();
                    }
                    Some(ToGateway::Pairing { open: false, .. }) => {
                        open = None;
                        self.state(false, None);
                    }
                    Some(ToGateway::Drop { device }) => {
                        let connections = dropped(&device);
                        let _ = self.say.send(ToDaemon::Dropped { device, connections });
                    }
                    Some(ToGateway::Devices(_)) => {}
                    None => {
                        drop(open.take());
                        return std::future::pending().await;
                    }
                },
                _ = end_of(&open) => {
                    open = None;
                    self.state(false, None);
                }
                Some(_) = talks.join_next(), if !talks.is_empty() => {}
                got = accept(&open) => match got {
                    Ok((stream, from)) if sources.takes(from.ip()) => {
                        // No seat: closed at once.
                        if let Ok(seat) = seats.clone().try_acquire_owned() {
                            let desk = self.clone();
                            talks.spawn(async move {
                                let _ = timeout(PATIENCE, desk.talk(stream, from.ip())).await;
                                drop(seat);
                            });
                        }
                    }
                    Ok(_) => {}
                    // No descriptor left, or the caller went away: without a pause this would spin.
                    Err(_) => sleep(Duration::from_millis(100)).await,
                },
            }
        }
    }

    /// One phone: a handshake, one request, one answer.
    async fn talk(&self, stream: TcpStream, from: IpAddr) {
        let Some(io) = handshake(stream, self.tls.clone()).await else { return };
        let service = service_fn(|req| self.answer(req, from));
        let served = hyper::server::conn::http1::Builder::new().keep_alive(false).max_buf_size(16 * 1024).serve_connection(TokioIo::new(io), service).await;
        if let Err(e) = served {
            tracing::debug!("a pairing connection ended: {e}");
        }
    }

    async fn answer(&self, req: Request<Incoming>, from: IpAddr) -> Result<Response<Full<Bytes>>, Closed> {
        let json = req.headers().get(CONTENT_TYPE).and_then(|v| v.to_str().ok()).is_some_and(|v| v.split(';').next().is_some_and(|t| t.trim().eq_ignore_ascii_case("application/json")));
        if req.method() != Method::POST || req.uri() != "/pair" || !json {
            return Err(Closed);
        }
        let body = Limited::new(req.into_body(), MOST_REQUEST).collect().await.map_err(|_| Closed)?.to_bytes();
        // Sizes and shapes only: the daemon judges the rest, and these again.
        let request = match serde_json::from_slice::<PairRequest>(&body).map_err(|_| "this is no pairing request").and_then(|r| r.shape().map(|()| r)) {
            Ok(request) => request,
            Err(why) => return Ok(refuse(StatusCode::BAD_REQUEST, "invalid_input", why)),
        };
        let unreachable = || refuse(StatusCode::SERVICE_UNAVAILABLE, "daemon_unreachable", "KAgent does not answer");
        let Ok((status, said)) = self.control.pair(&self.key, body, from).await else { return Ok(unreachable()) };
        if status != StatusCode::OK {
            let said: Value = serde_json::from_slice(&said).unwrap_or_default();
            let code = REFUSALS.iter().find(|c| said["error"]["code"] == **c);
            return Ok(match code {
                Some(code) => refuse(status, code, said["error"]["message"].as_str().unwrap_or_default()),
                None => unreachable(),
            });
        }
        let Some(paired) = serde_json::from_slice::<Paired>(&said).ok().filter(|p| is_device_id(&p.device_id)) else { return Ok(unreachable()) };
        Ok(self.certificate(&request, &paired).await.unwrap_or_else(unreachable))
    }

    /// The certificate for the key the daemon wrote down under this id, and only when it is the key of this request.
    async fn certificate(&self, request: &PairRequest, paired: &Paired) -> Option<Response<Full<Bytes>>> {
        let mut devices = self.devices.clone();
        let listed = |l: &DeviceList| l.devices.iter().any(|d| d.id == paired.device_id && d.tls_key == request.device_key);
        timeout(LIST, devices.wait_for(listed)).await.ok()?.ok()?;
        let cert = self.authority.certify(&paired.device_id, &request.device_key, Utc::now())?;
        let body = json!({"deviceId": paired.device_id, "certificate": as_pem(&cert), "machine": paired.machine, "advertise": self.listen.advertise, "port": self.listen.port});
        tracing::info!("a phone was paired: {}", paired.device_id);
        Some(answer(StatusCode::OK, &body))
    }
}

fn answer(status: StatusCode, body: &Value) -> Response<Full<Bytes>> {
    let mut r = Response::new(Full::new(Bytes::from(body.to_string())));
    *r.status_mut() = status;
    r.headers_mut().insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
    r
}

fn refuse(status: StatusCode, code: &str, message: &str) -> Response<Full<Bytes>> {
    answer(status, &json!({"error": {"code": code, "message": message}}))
}
