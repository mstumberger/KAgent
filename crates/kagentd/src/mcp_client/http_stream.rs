//! The optional GET stream of a server at an address (mcp-client.md section 8.7): server messages after initialization. Used for one
//! thing, `notifications/tools/list_changed`. Everything on it is untrusted: a notice can only trigger the shared re-list; a request of
//! the server is refused as on a POST; a response is dropped. A fault of this stream ends the stream, never the server.

use std::sync::Arc;
use std::time::{Duration, Instant};

use reqwest::{Method, Response};
use serde_json::Value;

use super::http_wire::{media, HttpWire, Mode};
use super::session::{Client, Stream};
use super::sse_pump::{message_of, SseReader, READ_BROKEN};
use super::untrusted;
use super::wire::SendError;

/// At most this many events and bytes in a minute, else the stream ends (an endless flow of events is not something to follow).
pub const MAX_EVENTS_PER_MINUTE: u32 = 600;
pub const MAX_BYTES_PER_MINUTE: u64 = 16 * 1024 * 1024;
/// The GET has this long to begin its answer.
const OPEN_WAIT: Duration = Duration::from_secs(20);
/// Reconnects in a row that delivered nothing before the stream is given up.
const MAX_FAILURES: usize = 3;
/// A server's message list (an older server may batch) is read this far.
const MAX_BATCH: usize = 100;

enum Opened {
    Stream(Response),
    /// 405 and the like: the server has no such stream.
    Absent,
    /// A 404 for a request that carried this session id.
    SessionEnded(String),
    /// 429, 5xx, a timeout: try again.
    Retry(String),
    /// The request itself faulted (a redirect, a refused token, a refused address, no connection).
    Fault(String),
    /// Not an event stream: no point in trying again.
    Stop(String),
}

struct Budget {
    since: Instant,
    events: u32,
    base: u64,
}

impl Budget {
    fn new(total: u64) -> Self {
        Self { since: Instant::now(), events: 0, base: total }
    }

    /// One event more, `total` bytes read so far.
    fn event(&mut self, total: u64) -> Result<(), String> {
        if self.since.elapsed() >= Duration::from_secs(60) {
            *self = Self::new(total);
        }
        self.events += 1;
        if self.events > MAX_EVENTS_PER_MINUTE || total.saturating_sub(self.base) > MAX_BYTES_PER_MINUTE {
            return Err(format!("the change stream sent too much (over {MAX_EVENTS_PER_MINUTE} events or {} MiB a minute)", MAX_BYTES_PER_MINUTE / (1024 * 1024)));
        }
        Ok(())
    }
}

/// An event id that may be sent back: visible ASCII and spaces, at most 512.
fn sendable(id: &str) -> Option<String> {
    (!id.is_empty() && id.len() <= 512 && id.bytes().all(|b| (0x20..0x7f).contains(&b))).then(|| id.to_string())
}

fn end(client: &Arc<Client>, why: &str) {
    client.set_stream(Stream::Ended(untrusted::line(why, 200)));
}

impl HttpWire {
    async fn open_stream(&self, sid: Option<&str>, version: Option<&str>, resume: Option<&str>) -> Opened {
        let sent = tokio::time::timeout(OPEN_WAIT, self.call(Method::GET, &self.url, sid, version, None, true, resume)).await;
        let resp = match sent {
            Err(_) => return Opened::Retry("the server did not begin the stream in time".into()),
            Ok(Err(SendError::Fault(why) | SendError::Failed(why))) => return Opened::Fault(why),
            Ok(Ok(r)) => r,
        };
        let status = resp.status().as_u16();
        if resp.status().is_success() {
            return match media(&resp) {
                Ok(true) => Opened::Stream(resp),
                _ => Opened::Stop("the server answered the stream request with something other than an event stream".into()),
            };
        }
        match status {
            404 if sid.is_some() => Opened::SessionEnded(sid.unwrap_or_default().to_string()),
            429 | 500..=599 => Opened::Retry(format!("the server answered HTTP {status}")),
            400..=499 => Opened::Absent,
            _ => Opened::Stop(format!("the server answered HTTP {status} to the stream request")),
        }
    }

    /// Read one message of the stream. `Err` ends the stream. A notification of the list of tools triggers the re-list; a request is
    /// refused by the session code (a POST); a response, or anything else, is dropped.
    async fn on_message(client: &Arc<Client>, value: Value) -> Result<(), String> {
        let items = match value {
            Value::Array(list) => list,
            one => vec![one],
        };
        for item in items.into_iter().take(MAX_BATCH) {
            // `method` must be a text: an object with a method that is not one would be read as a response by the session code.
            if item.get("method").and_then(Value::as_str).is_none() {
                continue;
            }
            client.handle_value(item).await?;
        }
        Ok(())
    }

    /// The stream, until the connection ends. Resumes with `Last-Event-ID` after a break.
    pub(super) async fn change_stream(&self, client: &Arc<Client>, delays: [Duration; 3]) {
        if self.snapshot().0 != Mode::Streamable {
            return;
        }
        let mut resume: Option<String> = None;
        let mut failures = 0usize;
        let mut reconnecting = false;
        let mut renewed = false;
        loop {
            if client.faulted().is_some() {
                return;
            }
            let (_, sid, version) = self.snapshot();
            let opened = tokio::select! {
                biased;
                _ = client.wait_fault() => return,
                o = self.open_stream(sid.as_deref(), version.as_deref(), resume.as_deref()) => o,
            };
            let retry = match opened {
                Opened::Absent => return client.set_stream(Stream::None),
                Opened::Stop(why) => return end(client, &why),
                Opened::Fault(why) if !reconnecting => return end(client, &why),
                Opened::Fault(why) | Opened::Retry(why) => why,
                Opened::SessionEnded(old) => {
                    if renewed {
                        return end(client, "the server ended the session again at once");
                    }
                    renewed = true;
                    if let Err(SendError::Fault(why) | SendError::Failed(why)) = self.new_session(&old).await {
                        return end(client, &why);
                    }
                    // A new session has no stream to resume: what was missed is found by listing the tools.
                    (resume, reconnecting) = (None, true);
                    continue;
                }
                Opened::Stream(resp) => {
                    renewed = false;
                    client.set_stream(Stream::Open);
                    if reconnecting && resume.is_none() {
                        client.list_changed.notify_one();
                    }
                    let mut reader = SseReader::new(resp, self.max);
                    let mut budget = Budget::new(0);
                    let mut delivered = false;
                    loop {
                        match reader.next(Some(client)).await {
                            Ok(Some(event)) => {
                                delivered = true;
                                resume = reader.last_event_id().and_then(sendable).or(resume);
                                if let Err(why) = budget.event(reader.bytes()) {
                                    return end(client, &why);
                                }
                                match message_of(&event) {
                                    Ok(Some(v)) => {
                                        if let Err(why) = Self::on_message(client, v).await {
                                            return end(client, &why);
                                        }
                                    }
                                    Ok(None) => {}
                                    Err(why) => return end(client, &why),
                                }
                            }
                            Ok(None) => break,
                            Err(why) if why == READ_BROKEN => break,
                            Err(why) => return end(client, &why),
                        }
                    }
                    resume = reader.last_event_id().and_then(sendable).or(resume);
                    if client.faulted().is_some() {
                        return;
                    }
                    if delivered {
                        failures = 0;
                    }
                    "the change stream ended".to_string()
                }
            };
            failures += 1;
            if failures > MAX_FAILURES {
                return end(client, &format!("the change stream broke and could not be resumed ({})", untrusted::line(&retry, 80)));
            }
            client.set_stream(Stream::Connecting);
            tokio::select! {
                biased;
                _ = client.wait_fault() => return,
                _ = tokio::time::sleep(delays[(failures - 1).min(2)]) => {}
            }
            reconnecting = true;
        }
    }
}
