//! Pass-through (remote.md section 8.2): the request of a Paired device goes to the daemon on loopback, one connection for each. The
//! Gateway says who asks: `Authorization` and the device's headers are its own, whatever the phone sent under these names. Only the
//! headers of a short list pass, and what the daemon answers comes back as it is.
//!
//! SECURITY: nothing of a request is written to the log, and no text of a phone is ever a part of a command.

use std::convert::Infallible;
use std::future::Future;
use std::net::Ipv4Addr;
use std::pin::pin;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use http_body_util::{BodyExt, Full, Limited};
use hyper::body::{Body, Incoming};
use hyper::header::{self, HeaderName, HeaderValue};
use hyper::service::service_fn;
use hyper::{HeaderMap, Method, Request, Response, StatusCode};
use hyper_util::rt::TokioIo;
use serde_json::Value;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::TcpStream;
use tokio::sync::OwnedSemaphorePermit;
use tokio::task::JoinSet;
use tokio::time::timeout;

use crate::answer::Refused;
use crate::apk::Offer;
use crate::body::{most, Answer, Progress, Upload, TOO_LARGE};
use crate::control::GatewayKey;
use crate::download::Own;
use crate::health::{own, NOT_FOUND};
use crate::line::{Line, Wire};
use crate::sessions::Presence;
use crate::socket::Socket;
use crate::target::{way, Way};

/// The daemon has this long to begin its answer.
const ANSWER: Duration = Duration::from_secs(15 * 60);
/// A connection whose device is out has this long to end its answer or its socket: a phone that revoked itself hears that it is done.
const GOODBYE: Duration = Duration::from_millis(300);
/// The most of a 401 that is read to see what it is.
const MOST_401: usize = 16 * 1024;
/// A whole head fits: `head.rs` lets none pass that is larger.
const BUFFER: usize = 32 * 1024;

const STEP_UP: HeaderName = HeaderName::from_static("x-kagent-step-up");
const DEVICE: HeaderName = HeaderName::from_static("x-kagent-device");
const REMOTE_SESSION: HeaderName = HeaderName::from_static("x-kagent-remote-session");

/// What passes of a request. Everything else is dropped, a header nobody thought of too.
pub const PASSED: [HeaderName; 10] = [
    header::ACCEPT,
    header::ACCEPT_LANGUAGE,
    header::CONTENT_TYPE,
    header::CONTENT_LENGTH,
    header::TRANSFER_ENCODING,
    header::RANGE,
    header::IF_RANGE,
    header::IF_NONE_MATCH,
    header::IF_MODIFIED_SINCE,
    STEP_UP,
];

/// What passes beside them of a request that opens a socket. `Connection` and `Upgrade` are the Gateway's own, and an extension is never
/// offered: the size of a packed frame would say nothing of its message.
const SOCKET: [HeaderName; 3] = [header::SEC_WEBSOCKET_KEY, header::SEC_WEBSOCKET_VERSION, header::SEC_WEBSOCKET_PROTOCOL];

/// What belongs to one connection and not to the answer.
const HOPS: [HeaderName; 7] = [header::CONNECTION, HeaderName::from_static("keep-alive"), header::TRANSFER_ENCODING, header::TE, header::TRAILER, header::UPGRADE, HeaderName::from_static("proxy-connection")];

const UNREACHABLE: Refused = Refused::new(StatusCode::SERVICE_UNAVAILABLE, "daemon_unreachable", "KAgent does not answer");
const KEY_REFUSED: Refused = Refused::new(StatusCode::SERVICE_UNAVAILABLE, "gateway_key_refused", "KAgent does not take the key of its Gateway");
const NO_ANSWER: Refused = Refused::new(StatusCode::GATEWAY_TIMEOUT, "timeout", "KAgent did not answer in time");
const BROWSER: Refused = Refused::new(StatusCode::FORBIDDEN, "forbidden", "the Gateway is not for a browser");
const ONE_AT_A_TIME: Refused = Refused::bad("a request was sent before the one before it was answered");

/// The way to the daemon.
#[derive(Clone)]
pub struct Daemon {
    pub port: u16,
    pub key: GatewayKey,
}

/// One connection of a Paired device.
pub struct Guest {
    pub daemon: Daemon,
    /// Who it is, by its certificate.
    pub presence: Presence,
    offer: Arc<Offer>,
    line: Arc<Line>,
    /// A socket the daemon took: carried when the HTTP library is done with the connection.
    socket: Mutex<Option<Socket<Held>>>,
}

/// Until the answer is over: the connection rests again, and the way to the daemon is closed with it.
struct Held {
    guest: Arc<Guest>,
    /// Its place among what the device may run at once.
    _place: Option<OwnedSemaphorePermit>,
    progress: Arc<Progress>,
    _way: Option<JoinSet<()>>,
}

impl Drop for Held {
    fn drop(&mut self) {
        self.guest.presence.rests();
        // With a part of the body still to come the next bytes are no head: the connection closes instead (`answer`).
        if self.progress.is_over() {
            self.guest.line.over();
        }
    }
}

type Reply = Response<Answer<Held>>;

/// An answer that is not the daemon's as it came.
enum Here {
    Refused(Refused),
    Other(Box<Own>),
}

impl From<Refused> for Here {
    fn from(why: Refused) -> Self {
        Self::Refused(why)
    }
}

impl Here {
    fn own(self) -> Own {
        match self {
            Self::Refused(why) => why.response().into(),
            Self::Other(answer) => *answer,
        }
    }
}

/// The daemon's answer, the connection it comes on, and the place it takes.
type Passed = (Response<Incoming>, JoinSet<()>, OwnedSemaphorePermit);

/// Serve one connection until it ends. `leave` ends when its device is out: no request is taken after that, and what is on its way has
/// `GOODBYE` to end. The daemon refuses the device already.
pub async fn converse<T: AsyncRead + AsyncWrite + Unpin + Send + 'static>(io: T, daemon: Daemon, presence: Presence, offer: Arc<Offer>, leave: impl Future<Output = ()>) {
    let line = Line::new();
    let guest = Arc::new(Guest { daemon, presence, offer, line: line.clone(), socket: Mutex::default() });
    let asked = guest.clone();
    let service = service_fn(move |req| {
        let guest = asked.clone();
        async move { Ok::<_, Infallible>(guest.answer(req).await) }
    });
    let connection = hyper::server::conn::http1::Builder::new().max_buf_size(BUFFER).serve_connection(TokioIo::new(Wire::new(io, line)), service).with_upgrades();
    let (mut connection, mut leave) = (pin!(connection), pin!(leave));
    let ended = tokio::select! {
        biased;
        () = &mut leave => {
            connection.as_mut().graceful_shutdown();
            let _ = timeout(GOODBYE, connection).await;
            return;
        }
        ended = &mut connection => ended,
    };
    if let Err(e) = ended {
        tracing::debug!("a connection ended: {e}");
    }
    let socket = guest.socket.lock().unwrap().take();
    let Some(socket) = socket else { return };
    let mut carried = pin!(socket.carry());
    tokio::select! {
        biased;
        // The daemon closes the socket of a device that is out with a word of its own (4003).
        () = &mut leave => drop(timeout(GOODBYE, carried).await),
        () = &mut carried => {}
    }
}

impl Guest {
    async fn answer(self: Arc<Self>, req: Request<Incoming>) -> Reply {
        self.presence.asks();
        let progress = Arc::new(Progress::default());
        // Made first: whatever ends this early, the connection rests again.
        let mut held = Held { guest: self.clone(), _place: None, progress: progress.clone(), _way: None };
        let judged = self.line.arrived();
        let upload = |req: Request<Incoming>| {
            let (parts, body) = req.into_parts();
            let most = most(parts.method.as_str(), parts.uri.path());
            Request::from_parts(parts, Upload::new(body, most, progress.clone()))
        };
        let mut req = upload(req);
        let phone = is_socket(&req).then(|| hyper::upgrade::on(&mut req));
        let passed = if judged { self.pass(req).await } else { Err(ONE_AT_A_TIME.into()) };
        let mut reply = match passed {
            Ok((mut answer, way, place)) => {
                (held._way, held._place) = (Some(way), Some(place));
                let held = match phone.filter(|_| answer.status() == StatusCode::SWITCHING_PROTOCOLS) {
                    Some(phone) => {
                        *self.socket.lock().unwrap() = Some(Socket { phone, daemon: hyper::upgrade::on(&mut answer), held });
                        None
                    }
                    None => Some(held),
                };
                answer.map(|body| Answer::daemon(body, held))
            }
            Err(here) => {
                let own = here.own();
                held._place = own.place;
                own.answer.map(|body| Answer::here(body, held))
            }
        };
        if !judged || !progress.is_over() {
            reply.headers_mut().insert(header::CONNECTION, HeaderValue::from_static("close"));
        }
        reply
    }

    async fn pass(&self, req: Request<Upload>) -> Result<Passed, Here> {
        let quota = self.presence.quota();
        quota.count()?;
        if req.headers().contains_key(header::ORIGIN) {
            return Err(BROWSER.into());
        }
        let to = way(req.uri().path());
        match to {
            Way::Api | Way::Events | Way::Live => {}
            Way::Own => return Err(Here::Other(Box::new(own(req.method(), req.uri().path(), req.headers(), &self.offer, &self.presence)))),
            Way::Nowhere => return Err(NOT_FOUND.into()),
        }
        let most = most(req.method().as_str(), req.uri().path());
        if req.body().size_hint().lower() > most {
            return Err(TOO_LARGE.into());
        }
        let place = quota.place(to, is_socket(&req))?;
        let (answer, way) = self.forward(req).await?;
        Ok((answer, way, place))
    }

    async fn forward(&self, req: Request<Upload>) -> Result<(Response<Incoming>, JoinSet<()>), Here> {
        let progress = req.body().progress();
        let socket = is_socket(&req);
        let (parts, body) = req.into_parts();
        let mut out = Request::new(body);
        *out.method_mut() = parts.method;
        *out.uri_mut() = parts.uri;
        *out.headers_mut() = self.headers(&parts.headers, socket).ok_or(UNREACHABLE)?;

        let tcp = TcpStream::connect((Ipv4Addr::LOCALHOST, self.daemon.port)).await.map_err(|_| UNREACHABLE)?;
        tcp.set_nodelay(true).map_err(|_| UNREACHABLE)?;
        let (mut sender, connection) = hyper::client::conn::http1::handshake(TokioIo::new(tcp)).await.map_err(|_| UNREACHABLE)?;
        // Dropped with the answer: a phone that goes away ends its request at the daemon too.
        let mut running = JoinSet::new();
        running.spawn(async move {
            // Its end is seen by who waits for the answer.
            let _ = connection.with_upgrades().await;
        });
        let mut answer = match timeout(ANSWER, sender.send_request(out)).await {
            Ok(Ok(answer)) => answer,
            Ok(Err(_)) => return Err(progress.fault().unwrap_or(UNREACHABLE).into()),
            Err(_) => return Err(NO_ANSWER.into()),
        };
        // `sender` ends here; the connection goes on until the body is read.
        if answer.status() == StatusCode::UNAUTHORIZED {
            return Err(unauthorized(answer).await);
        }
        if answer.status() == StatusCode::SWITCHING_PROTOCOLS {
            // Nobody but a socket asked to leave HTTP.
            return if socket { Ok((answer, running)) } else { Err(UNREACHABLE.into()) };
        }
        for name in HOPS {
            answer.headers_mut().remove(name);
        }
        Ok((answer, running))
    }

    /// The headers of the request to the daemon: those that pass, and the Gateway's own.
    fn headers(&self, theirs: &HeaderMap, socket: bool) -> Option<HeaderMap> {
        let mut out = HeaderMap::new();
        for name in PASSED.iter().chain(SOCKET.iter().filter(|_| socket)) {
            for value in theirs.get_all(name) {
                out.append(name.clone(), value.clone());
            }
        }
        let mut key = HeaderValue::from_str(&format!("Bearer {}", self.daemon.key.expose())).ok()?;
        key.set_sensitive(true);
        out.insert(header::HOST, HeaderValue::from_str(&format!("127.0.0.1:{}", self.daemon.port)).ok()?);
        out.insert(header::AUTHORIZATION, key);
        out.insert(DEVICE, HeaderValue::from_str(self.presence.device()).ok()?);
        out.insert(REMOTE_SESSION, HeaderValue::from_str(self.presence.session()).ok()?);
        if socket {
            out.insert(header::CONNECTION, HeaderValue::from_static("Upgrade"));
            out.insert(header::UPGRADE, HeaderValue::from_static("websocket"));
        }
        Some(out)
    }
}

/// A request that opens one of the two sockets.
fn is_socket<B>(req: &Request<B>) -> bool {
    let has = |name: HeaderName, word: &str| req.headers().get_all(name).iter().filter_map(|v| v.to_str().ok()).flat_map(|v| v.split(',')).any(|w| w.trim().eq_ignore_ascii_case(word));
    req.method() == Method::GET && matches!(way(req.uri().path()), Way::Events | Way::Live) && has(header::UPGRADE, "websocket") && has(header::CONNECTION, "upgrade")
}

/// A 401 of the Gateway key is a fault of this machine and nothing the phone can mend; any other one passes.
async fn unauthorized(answer: Response<Incoming>) -> Here {
    let (mut parts, body) = answer.into_parts();
    let Ok(body) = Limited::new(body, MOST_401).collect().await else { return UNREACHABLE.into() };
    let body = body.to_bytes();
    if serde_json::from_slice::<Value>(&body).is_ok_and(|said| said["error"]["code"] == "gateway_key_refused") {
        return KEY_REFUSED.into();
    }
    for name in HOPS {
        parts.headers.remove(name);
    }
    Here::Other(Box::new(Response::from_parts(parts, Full::new(body)).into()))
}
