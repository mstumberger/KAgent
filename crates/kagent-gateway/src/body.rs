//! Bodies that pass through (remote.md section 8.2): a piece at a time, never collected. What the phone sends is counted and must keep
//! moving; what the daemon answers holds whatever belongs to the request until its last byte.

use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{ready, Context, Poll};

use http_body_util::Full;
use hyper::body::{Body, Bytes, Frame, Incoming, SizeHint};
use hyper::StatusCode;
use tokio::time::{sleep, Instant, Sleep};

use crate::answer::Refused;
use crate::download::Stream;
use crate::line::{IDLE, TOO_SLOW};

/// The most bytes of a body, as the daemon's own (api.md section 1).
pub const MOST_BODY: u64 = 2 * 1024 * 1024;
/// A picture for a message.
pub const MOST_IMAGE: u64 = 9 * 1024 * 1024;
/// A picture whose text is read.
pub const MOST_READ: u64 = 21 * 1024 * 1024;
/// An artifact.
pub const MOST_FILE: u64 = 41 * 1024 * 1024;

pub const TOO_LARGE: Refused = Refused::new(StatusCode::PAYLOAD_TOO_LARGE, "too_large", "the body is too large");

/// The most bytes of the body of this request, as the daemon has it for the route.
pub fn most(method: &str, path: &str) -> u64 {
    let parts: Vec<&str> = path.split('/').skip(1).collect();
    match (method, parts.as_slice()) {
        ("POST", ["api", "sessions", _, "images"]) => MOST_IMAGE,
        ("POST", ["api", "sessions", _, "artifacts"]) => MOST_FILE,
        ("POST", ["api", "ocr", "read"]) => MOST_READ,
        _ => MOST_BODY,
    }
}

/// How far the body of a request is.
#[derive(Default)]
pub struct Progress {
    ended: AtomicBool,
    fault: Mutex<Option<Refused>>,
}

impl Progress {
    pub fn is_over(&self) -> bool {
        self.ended.load(Ordering::Acquire)
    }

    /// Why the Gateway cut the body.
    pub fn fault(&self) -> Option<Refused> {
        *self.fault.lock().unwrap()
    }
}

/// The body a phone sends.
pub struct Upload {
    body: Incoming,
    left: u64,
    timer: Pin<Box<Sleep>>,
    progress: Arc<Progress>,
}

impl Upload {
    pub fn new(body: Incoming, most: u64, progress: Arc<Progress>) -> Self {
        progress.ended.store(body.is_end_stream(), Ordering::Release);
        Self { body, left: most, timer: Box::pin(sleep(IDLE)), progress }
    }

    pub fn progress(&self) -> Arc<Progress> {
        self.progress.clone()
    }

    fn cut(&self, why: Refused) -> Poll<Option<Result<Frame<Bytes>, std::io::Error>>> {
        *self.progress.fault.lock().unwrap() = Some(why);
        Poll::Ready(Some(Err(std::io::Error::other(why.message))))
    }
}

impl Body for Upload {
    type Data = Bytes;
    type Error = std::io::Error;

    fn poll_frame(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Result<Frame<Bytes>, Self::Error>>> {
        let me = &mut *self;
        let Poll::Ready(frame) = Pin::new(&mut me.body).poll_frame(cx) else {
            ready!(me.timer.as_mut().poll(cx));
            return me.cut(TOO_SLOW);
        };
        me.timer.as_mut().reset(Instant::now() + IDLE);
        // Trailers are not passed on: nothing of the API reads one.
        let data = match frame {
            Some(Ok(frame)) => frame.into_data().ok(),
            Some(Err(e)) => return Poll::Ready(Some(Err(std::io::Error::other(e)))),
            None => None,
        };
        let Some(data) = data else {
            me.progress.ended.store(true, Ordering::Release);
            return Poll::Ready(None);
        };
        match me.left.checked_sub(data.len() as u64) {
            Some(left) => me.left = left,
            None => return me.cut(TOO_LARGE),
        }
        if me.body.is_end_stream() {
            me.progress.ended.store(true, Ordering::Release);
        }
        Poll::Ready(Some(Ok(Frame::data(data))))
    }

    fn is_end_stream(&self) -> bool {
        self.body.is_end_stream()
    }

    fn size_hint(&self) -> SizeHint {
        self.body.size_hint()
    }
}

/// Where the bytes of an answer come from.
pub enum Source {
    Here(Full<Bytes>),
    /// The app's APK.
    File(Stream),
    Daemon(Incoming),
}

/// The body of an answer. `held` is let go with the last byte, before the phone can have it: its next request finds everything free.
pub struct Answer<H> {
    from: Source,
    held: Option<H>,
}

impl<H> Answer<H> {
    pub fn here(from: Source, held: H) -> Self {
        Self { from, held: Some(held) }
    }

    pub fn daemon(body: Incoming, held: Option<H>) -> Self {
        Self { from: Source::Daemon(body), held }
    }
}

impl<H: Unpin> Body for Answer<H> {
    type Data = Bytes;
    type Error = Box<dyn std::error::Error + Send + Sync>;

    fn poll_frame(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Result<Frame<Bytes>, Self::Error>>> {
        let frame = match &mut self.from {
            Source::Here(body) => ready!(Pin::new(body).poll_frame(cx)).map(|f| f.map_err(|never| match never {})),
            Source::File(body) => ready!(Pin::new(body).poll_frame(cx)).map(|f| f.map_err(Into::into)),
            Source::Daemon(body) => ready!(Pin::new(body).poll_frame(cx)).map(|f| f.map_err(Into::into)),
        };
        if frame.is_none() || self.is_end_stream() {
            self.held = None;
        }
        Poll::Ready(frame)
    }

    fn is_end_stream(&self) -> bool {
        match &self.from {
            Source::Here(body) => body.is_end_stream(),
            Source::File(body) => body.is_end_stream(),
            Source::Daemon(body) => body.is_end_stream(),
        }
    }

    fn size_hint(&self) -> SizeHint {
        match &self.from {
            Source::Here(body) => body.size_hint(),
            Source::File(body) => body.size_hint(),
            Source::Daemon(body) => body.size_hint(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_size_belongs_to_the_route() {
        for (method, path, want) in [
            ("POST", "/api/sessions/s_1/images", MOST_IMAGE),
            ("POST", "/api/sessions/s_1/artifacts", MOST_FILE),
            ("POST", "/api/ocr/read", MOST_READ),
            ("PUT", "/api/ocr/read", MOST_BODY),
            ("POST", "/api/sessions/s_1/messages", MOST_BODY),
            ("POST", "/api/sessions/images", MOST_BODY),
            ("POST", "/api/sessions/s_1/images/x", MOST_BODY),
        ] {
            assert_eq!(most(method, path), want, "{method} {path}");
        }
    }
}
