//! The body of an HTTP answer of an MCP server (mcp-client.md section 8.2): one JSON object, or an SSE stream of them. Bounded: one
//! message is at most the stdio line limit, bytes that make no message count against it, and a connection that faults ends the read.
//! The SSE parser is the one of the model providers (`kagent_providers::sse`), fed only with whole lines so that a character split
//! between two chunks is not damaged.

use std::collections::VecDeque;
use std::sync::Arc;

use kagent_providers::sse::{SseEvent, SseParser};
use serde_json::Value;

use super::session::Client;

/// Where the messages of an answer go: into the session (the usual way), or into a list (the re-initialization of a session).
pub enum Sink<'a> {
    Client(&'a Arc<Client>),
    Collect(&'a mut Vec<Value>),
}

pub struct SseReader {
    resp: reqwest::Response,
    parser: SseParser,
    carry: Vec<u8>,
    queue: VecDeque<SseEvent>,
    since_event: usize,
    max: usize,
    done: bool,
    /// Every byte read from the body so far.
    total: u64,
}

/// The sentence of a body that could not be read to its end (the connection broke): a stream that is resumed, not a limit.
pub const READ_BROKEN: &str = "the answer could not be read to its end";

fn too_long(max: usize) -> String {
    format!("a message over {} MiB", (max / (1024 * 1024)).max(1))
}

/// The next chunk of a body, or `None` at its end, or when the connection faulted meanwhile.
async fn chunk(resp: &mut reqwest::Response, client: Option<&Arc<Client>>) -> Result<Option<Vec<u8>>, String> {
    let next = async { resp.chunk().await.map(|c| c.map(|b| b.to_vec())).map_err(|_| READ_BROKEN.to_string()) };
    match client {
        Some(c) => tokio::select! {
            _ = c.wait_fault() => Ok(None),
            got = next => got,
        },
        None => next.await,
    }
}

impl SseReader {
    pub fn new(resp: reqwest::Response, max: usize) -> Self {
        Self { resp, parser: SseParser::new(), carry: Vec::new(), queue: VecDeque::new(), since_event: 0, max, done: false, total: 0 }
    }

    /// The `id` of the last event that ended, to resume with.
    pub fn last_event_id(&self) -> Option<&str> {
        self.parser.last_event_id()
    }

    /// Bytes read from the body so far.
    pub fn bytes(&self) -> u64 {
        self.total
    }

    /// The next event, `None` when the stream ended.
    pub async fn next(&mut self, client: Option<&Arc<Client>>) -> Result<Option<SseEvent>, String> {
        loop {
            if let Some(event) = self.queue.pop_front() {
                return Ok(Some(event));
            }
            if self.done {
                return Ok(None);
            }
            match chunk(&mut self.resp, client).await? {
                Some(bytes) => {
                    self.since_event += bytes.len();
                    self.total += bytes.len() as u64;
                    self.carry.extend_from_slice(&bytes);
                    if let Some(i) = self.carry.iter().rposition(|b| *b == b'\n') {
                        let whole: Vec<u8> = self.carry.drain(..=i).collect();
                        let events = self.parser.feed(&whole);
                        if !events.is_empty() {
                            self.since_event = self.carry.len();
                        }
                        self.queue.extend(events);
                    }
                    if self.since_event > self.max {
                        return Err(too_long(self.max));
                    }
                }
                None => {
                    self.done = true;
                    let rest = std::mem::take(&mut self.carry);
                    let mut events = self.parser.feed(&rest);
                    events.extend(self.parser.finish());
                    self.queue.extend(events);
                }
            }
        }
    }
}

/// A message event: no event name, or `message`. Anything else (`ping`, ...) is not a message.
pub fn message_of(event: &SseEvent) -> Result<Option<Value>, String> {
    if event.event.as_deref().is_some_and(|e| e != "message") || event.data.trim().is_empty() {
        return Ok(None);
    }
    serde_json::from_str(&event.data).map(Some).map_err(|_| "an event of the server is not JSON".to_string())
}

/// Hand one message (or a batch of an older server) to the sink. `true` when it is the answer to `id`.
async fn deliver(sink: &mut Sink<'_>, value: Value, id: Option<u64>) -> Result<bool, String> {
    let items = match value {
        Value::Array(list) => list,
        one => vec![one],
    };
    let mut answered = false;
    for v in items {
        answered |= id.is_some_and(|i| v.get("method").is_none() && v.get("id").and_then(Value::as_u64) == Some(i));
        match sink {
            Sink::Client(c) => c.handle_value(v).await?,
            Sink::Collect(out) => out.push(v),
        }
    }
    Ok(answered)
}

/// Read the answer to the request `id` into the sink: a JSON body is one delivery, a stream delivers every message until the answer.
pub async fn pump(resp: reqwest::Response, sse: bool, id: Option<u64>, max: usize, mut sink: Sink<'_>) -> Result<(), String> {
    let client = match &sink {
        Sink::Client(c) => Some((*c).clone()),
        Sink::Collect(_) => None,
    };
    if sse {
        let mut reader = SseReader::new(resp, max);
        while let Some(event) = reader.next(client.as_ref()).await? {
            if let Some(value) = message_of(&event)? {
                if deliver(&mut sink, value, id).await? {
                    return Ok(());
                }
            }
        }
        return Ok(());
    }
    let mut resp = resp;
    let mut body: Vec<u8> = Vec::new();
    while let Some(bytes) = chunk(&mut resp, client.as_ref()).await? {
        if body.len() + bytes.len() > max {
            return Err(too_long(max));
        }
        body.extend_from_slice(&bytes);
    }
    if body.iter().all(u8::is_ascii_whitespace) {
        return Ok(());
    }
    let value: Value = serde_json::from_slice(&body).map_err(|_| "the answer of the server is not JSON".to_string())?;
    deliver(&mut sink, value, id).await.map(|_| ())
}
