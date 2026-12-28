//! One connection of a phone below HTTP (remote.md section 8.3). It hands the HTTP library whole heads only, each judged before (`head.rs`),
//! and keeps the times: a connection with no request, a head that arrives slowly, bytes the phone does not take.

use std::future::Future;
use std::io;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{ready, Context, Poll};
use std::time::Duration;

use hyper::body::{Buf, Bytes};
use hyper::StatusCode;
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::time::{sleep, sleep_until, Instant, Sleep};

use crate::answer::Refused;
use crate::head::Head;

/// A connection on which nothing moves is closed after this.
pub const IDLE: Duration = Duration::from_secs(120);
/// The request line and the headers arrive within this, from their first byte on.
pub const SLOW: Duration = Duration::from_secs(10);
/// A closed connection waits this long for the phone to stop sending: closed with bytes unread, the last answer could be lost.
const GOODBYE: Duration = Duration::from_secs(1);

pub const TOO_SLOW: Refused = Refused::new(StatusCode::REQUEST_TIMEOUT, "timeout", "the request did not arrive in time");

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    /// No request, since then.
    Rest(Instant),
    /// A head arrives, since then.
    Head(Instant),
    /// A request and its answer; what is read now is its body.
    Message,
}

/// What the layer below HTTP and the service above it know of the connection.
pub struct Line {
    phase: Mutex<Phase>,
    /// A judged head was handed on and its request did not arrive at the service yet.
    fresh: Mutex<bool>,
}

impl Line {
    pub fn new() -> Arc<Self> {
        Arc::new(Self { phase: Mutex::new(Phase::Rest(Instant::now())), fresh: Mutex::new(false) })
    }

    /// A request arrived at the service. `false`: its head was not judged, because it was sent before the request before it was answered.
    pub fn arrived(&self) -> bool {
        std::mem::take(&mut *self.fresh.lock().unwrap())
    }

    /// The answer is over and the request was read to its end: the next bytes are a head.
    pub fn over(&self) {
        *self.phase.lock().unwrap() = Phase::Rest(Instant::now());
    }

    fn phase(&self) -> Phase {
        *self.phase.lock().unwrap()
    }

    fn set(&self, phase: Phase) {
        *self.phase.lock().unwrap() = phase;
    }
}

/// The connection as the HTTP library reads and writes it.
pub struct Wire<T> {
    io: T,
    line: Arc<Line>,
    head: Head,
    /// Read and judged, not handed on yet.
    ready: Bytes,
    timer: Pin<Box<Sleep>>,
    /// Runs while the phone takes no byte.
    stuck: Option<Pin<Box<Sleep>>>,
    /// The answer to a head that was refused. The library never saw that head: it closes the connection, and this goes out before.
    last: Bytes,
    goodbye: Option<Pin<Box<Sleep>>>,
}

impl<T> Wire<T> {
    pub fn new(io: T, line: Arc<Line>) -> Self {
        Self { io, line, head: Head::default(), ready: Bytes::new(), timer: Box::pin(sleep(IDLE)), stuck: None, last: Bytes::new(), goodbye: None }
    }

    /// No more is read. The error is only for the library.
    fn refuse(&mut self, why: Refused) -> Poll<io::Result<()>> {
        self.last = why.raw().into();
        Poll::Ready(Err(io::Error::other(why.message)))
    }

    /// `Pending` until something moved or it took too long.
    fn unless_stuck<R>(&mut self, cx: &mut Context<'_>, moved: Poll<io::Result<R>>) -> Poll<io::Result<R>> {
        if moved.is_ready() {
            self.stuck = None;
            return moved;
        }
        let stuck = self.stuck.get_or_insert_with(|| Box::pin(sleep(IDLE)));
        ready!(stuck.as_mut().poll(cx));
        Poll::Ready(Err(io::ErrorKind::TimedOut.into()))
    }
}

impl<T: AsyncRead + Unpin> AsyncRead for Wire<T> {
    fn poll_read(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &mut ReadBuf<'_>) -> Poll<io::Result<()>> {
        let me = &mut *self;
        loop {
            if !me.ready.is_empty() {
                let n = me.ready.len().min(buf.remaining());
                buf.put_slice(&me.ready[..n]);
                me.ready.advance(n);
                return Poll::Ready(Ok(()));
            }
            let (end, begun) = match me.line.phase() {
                Phase::Message => return Pin::new(&mut me.io).poll_read(cx, buf),
                Phase::Rest(since) => (since + IDLE, false),
                Phase::Head(since) => (since + SLOW, true),
            };
            let mut space = [0u8; 4096];
            let mut got = ReadBuf::new(&mut space);
            if Pin::new(&mut me.io).poll_read(cx, &mut got)?.is_pending() {
                me.timer.as_mut().reset(end);
                ready!(me.timer.as_mut().poll(cx));
                // Nothing begun: the connection just ends.
                return if begun { me.refuse(TOO_SLOW) } else { Poll::Ready(Ok(())) };
            }
            if got.filled().is_empty() {
                return Poll::Ready(Ok(()));
            }
            // A head that drips in never lets the timer above be asked.
            if begun && Instant::now() >= end {
                return me.refuse(TOO_SLOW);
            }
            if !begun {
                me.line.set(Phase::Head(Instant::now()));
            }
            match me.head.take(got.filled()) {
                Ok(None) => {}
                Ok(Some(head)) => {
                    *me.line.fresh.lock().unwrap() = true;
                    me.line.set(Phase::Message);
                    me.ready = head.into();
                }
                Err(why) => return me.refuse(why),
            }
        }
    }
}

impl<T: AsyncRead + AsyncWrite + Unpin> AsyncWrite for Wire<T> {
    fn poll_write(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &[u8]) -> Poll<io::Result<usize>> {
        let wrote = Pin::new(&mut self.io).poll_write(cx, buf);
        self.unless_stuck(cx, wrote)
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        let flushed = Pin::new(&mut self.io).poll_flush(cx);
        self.unless_stuck(cx, flushed)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        let me = &mut *self;
        while !me.last.is_empty() {
            let wrote = Pin::new(&mut me.io).poll_write(cx, &me.last);
            let n = ready!(me.unless_stuck(cx, wrote))?;
            if n == 0 {
                return Poll::Ready(Err(io::ErrorKind::WriteZero.into()));
            }
            me.last.advance(n);
        }
        if me.goodbye.is_none() {
            let closed = Pin::new(&mut me.io).poll_shutdown(cx);
            ready!(me.unless_stuck(cx, closed))?;
        }
        let goodbye = me.goodbye.get_or_insert_with(|| Box::pin(sleep_until(Instant::now() + GOODBYE)));
        if goodbye.as_mut().poll(cx).is_ready() {
            return Poll::Ready(Ok(()));
        }
        loop {
            let mut space = [0u8; 4096];
            let mut got = ReadBuf::new(&mut space);
            match ready!(Pin::new(&mut me.io).poll_read(cx, &mut got)) {
                Ok(()) if !got.filled().is_empty() && Instant::now() < goodbye.deadline() => {}
                _ => return Poll::Ready(Ok(())),
            }
        }
    }
}
