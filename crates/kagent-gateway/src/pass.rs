//! Pass-through (remote.md section 8.2): the request of a Paired device goes to the daemon on loopback, one connection for each. The
//! Gateway says who asks: `Authorization` and the device's headers are its own, whatever the phone sent under these names. Only the
//! headers of a short list pass, and what the daemon answers comes back as it is.
//!
//! SECURITY: nothing of a request is written to the log, and no text of a phone is ever a part of a command.

use std::convert::Infallible;
use std::net::Ipv4Addr;
use std::sync::Arc;
use std::time::Duration;

use http_body_util::{BodyExt, Full, Limited};
use hyper::body::{Body, Bytes, Incoming};
use hyper::header::{self, HeaderName, HeaderValue};
use hyper::service::service_fn;
use hyper::{HeaderMap, Request, Response, StatusCode};
use hyper_util::rt::TokioIo;
use serde_json::Value;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::TcpStream;
use tokio::task::JoinSet;
use tokio::time::timeout;

use crate::answer::Refused;
use crate::body::{most, Answer, Progress, Upload, TOO_LARGE};
use crate::control::GatewayKey;
use crate::health::{own, NOT_FOUND};
use crate::line::{Line, Wire};
use crate::sessions::Presence;
use crate::target::{way, Way};

/// The daemon has this long to begin its answer.
const ANSWER: Duration = Duration::from_secs(15 * 60);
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
    line: Arc<Line>,
}

/// Until the answer is over: the connection rests again, and the way to the daemon is closed with it.
struct Held {
    guest: Arc<Guest>,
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
enum Own {
    Refused(Refused),
    Other(Box<Response<Full<Bytes>>>),
}

impl From<Refused> for Own {
    fn from(why: Refused) -> Self {
        Self::Refused(why)
    }
}

impl Own {
    fn response(self) -> Response<Full<Bytes>> {
        match self {
            Self::Refused(why) => why.response(),
            Self::Other(answer) => *answer,
        }
    }
}

/// The daemon's answer, and the connection it comes on.
type Passed = (Response<Incoming>, JoinSet<()>);

/// Serve one connection until it ends.
pub async fn converse<T: AsyncRead + AsyncWrite + Unpin + Send + 'static>(io: T, daemon: Daemon, presence: Presence) {
    let line = Line::new();
    let guest = Arc::new(Guest { daemon, presence, line: line.clone() });
    let service = service_fn(move |req| {
        let guest = guest.clone();
        async move { Ok::<_, Infallible>(guest.answer(req).await) }
    });
    let connection = hyper::server::conn::http1::Builder::new().max_buf_size(BUFFER).serve_connection(TokioIo::new(Wire::new(io, line)), service).with_upgrades();
    if let Err(e) = connection.await {
        tracing::debug!("a connection ended: {e}");
    }
}

impl Guest {
    async fn answer(self: Arc<Self>, req: Request<Incoming>) -> Reply {
        self.presence.asks();
        let progress = Arc::new(Progress::default());
        // Made first: whatever ends this early, the connection rests again.
        let mut held = Held { guest: self.clone(), progress: progress.clone(), _way: None };
        let judged = self.line.arrived();
        let upload = |req: Request<Incoming>| {
            let (parts, body) = req.into_parts();
            let most = most(parts.method.as_str(), parts.uri.path());
            Request::from_parts(parts, Upload::new(body, most, progress.clone()))
        };
        let req = upload(req);
        let passed = if judged { self.pass(req).await } else { Err(ONE_AT_A_TIME.into()) };
        let mut reply = match passed {
            Ok((answer, way)) => {
                held._way = Some(way);
                answer.map(|body| Answer::daemon(body, held))
            }
            Err(here) => here.response().map(|body| Answer::here(body, held)),
        };
        if !judged || !progress.is_over() {
            reply.headers_mut().insert(header::CONNECTION, HeaderValue::from_static("close"));
        }
        reply
    }

    async fn pass(&self, req: Request<Upload>) -> Result<Passed, Own> {
        if req.headers().contains_key(header::ORIGIN) {
            return Err(BROWSER.into());
        }
        match way(req.uri().path()) {
            Way::Api => {}
            Way::Own => return Err(Own::Other(Box::new(own(req.method(), req.uri().path())))),
            Way::Events | Way::Live | Way::Nowhere => return Err(NOT_FOUND.into()),
        }
        let most = most(req.method().as_str(), req.uri().path());
        if req.body().size_hint().lower() > most {
            return Err(TOO_LARGE.into());
        }
        self.forward(req).await
    }

    async fn forward(&self, req: Request<Upload>) -> Result<Passed, Own> {
        let progress = req.body().progress();
        let (parts, body) = req.into_parts();
        let mut out = Request::new(body);
        *out.method_mut() = parts.method;
        *out.uri_mut() = parts.uri;
        *out.headers_mut() = self.headers(&parts.headers).ok_or(UNREACHABLE)?;

        let tcp = TcpStream::connect((Ipv4Addr::LOCALHOST, self.daemon.port)).await.map_err(|_| UNREACHABLE)?;
        tcp.set_nodelay(true).map_err(|_| UNREACHABLE)?;
        let (mut sender, connection) = hyper::client::conn::http1::handshake(TokioIo::new(tcp)).await.map_err(|_| UNREACHABLE)?;
        // Dropped with the answer: a phone that goes away ends its request at the daemon too.
        let mut running = JoinSet::new();
        running.spawn(async move {
            // Its end is seen by who waits for the answer.
            let _ = connection.await;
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
        for name in HOPS {
            answer.headers_mut().remove(name);
        }
        Ok((answer, running))
    }

    /// The headers of the request to the daemon: those that pass, and the Gateway's own.
    fn headers(&self, theirs: &HeaderMap) -> Option<HeaderMap> {
        let mut out = HeaderMap::new();
        for name in PASSED {
            for value in theirs.get_all(&name) {
                out.append(name.clone(), value.clone());
            }
        }
        let mut key = HeaderValue::from_str(&format!("Bearer {}", self.daemon.key.expose())).ok()?;
        key.set_sensitive(true);
        out.insert(header::HOST, HeaderValue::from_str(&format!("127.0.0.1:{}", self.daemon.port)).ok()?);
        out.insert(header::AUTHORIZATION, key);
        out.insert(DEVICE, HeaderValue::from_str(self.presence.device()).ok()?);
        out.insert(REMOTE_SESSION, HeaderValue::from_str(self.presence.session()).ok()?);
        Some(out)
    }
}

/// A 401 of the Gateway key is a fault of this machine and nothing the phone can mend; any other one passes.
async fn unauthorized(answer: Response<Incoming>) -> Own {
    let (mut parts, body) = answer.into_parts();
    let Ok(body) = Limited::new(body, MOST_401).collect().await else { return UNREACHABLE.into() };
    let body = body.to_bytes();
    if serde_json::from_slice::<Value>(&body).is_ok_and(|said| said["error"]["code"] == "gateway_key_refused") {
        return KEY_REFUSED.into();
    }
    for name in HOPS {
        parts.headers.remove(name);
    }
    Own::Other(Box::new(Response::from_parts(parts, Full::new(body))))
}
