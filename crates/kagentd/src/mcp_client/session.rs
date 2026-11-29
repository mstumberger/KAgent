//! The client side of one connection to an MCP server (mcp-client.md section 3): requests with timeouts, the reading task, and the
//! fault that cuts a server off. It knows nothing of processes: it works over any reader and writer.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{json, Value};
use tokio::io::{AsyncBufRead, AsyncWrite, AsyncWriteExt};
use tokio::sync::{oneshot, watch, Mutex as AsyncMutex, Notify};

use super::proto::{self, CallOutput, LineError, RemoteTool};

#[derive(Debug, Clone, PartialEq)]
pub enum CallError {
    /// The server answered with an error.
    Rpc(String),
    /// The server is cut off (and the connection is dead): the reason.
    Fault(String),
}

impl CallError {
    pub fn text(&self) -> &str {
        match self {
            Self::Rpc(t) | Self::Fault(t) => t,
        }
    }
}

enum Reply {
    Ok(Value),
    Rpc(String),
    Fault(String),
}

pub struct Client {
    writer: AsyncMutex<Box<dyn AsyncWrite + Send + Unpin>>,
    pending: Mutex<HashMap<u64, oneshot::Sender<Reply>>>,
    next: AtomicU64,
    fault: watch::Sender<Option<String>>,
    /// `notifications/tools/list_changed` arrived.
    pub list_changed: Notify,
}

impl Client {
    /// Start the reading task over `reader`; requests go to `writer`. `max_line` bounds one message.
    pub fn start(reader: impl AsyncBufRead + Send + Unpin + 'static, writer: impl AsyncWrite + Send + Unpin + 'static, max_line: usize) -> Arc<Self> {
        let client = Arc::new(Self { writer: AsyncMutex::new(Box::new(writer)), pending: Mutex::new(HashMap::new()), next: AtomicU64::new(1), fault: watch::channel(None).0, list_changed: Notify::new() });
        let reading = client.clone();
        tokio::spawn(async move { reading.read_loop(reader, max_line).await });
        client
    }

    /// The reason the server was cut off, once it was.
    pub fn faulted(&self) -> Option<String> {
        self.fault.borrow().clone()
    }

    /// Resolves with the reason when the connection is cut off.
    pub async fn wait_fault(&self) -> String {
        let mut rx = self.fault.subscribe();
        loop {
            if let Some(reason) = rx.borrow_and_update().clone() {
                return reason;
            }
            if rx.changed().await.is_err() {
                return "the connection was dropped".into();
            }
        }
    }

    /// Cut the connection off: the first reason stays, and every request that waits gets it.
    pub fn fail(&self, reason: impl Into<String>) {
        let reason = reason.into();
        self.fault.send_if_modified(|f| {
            if f.is_none() {
                *f = Some(reason.clone());
                true
            } else {
                false
            }
        });
        let reason = self.faulted().unwrap_or(reason);
        for (_, tx) in self.pending.lock().unwrap().drain() {
            let _ = tx.send(Reply::Fault(reason.clone()));
        }
    }

    async fn read_loop(self: Arc<Self>, mut reader: impl AsyncBufRead + Send + Unpin, max_line: usize) {
        loop {
            match proto::read_line(&mut reader, max_line).await {
                Ok(Some(line)) if line.iter().all(u8::is_ascii_whitespace) => {}
                Ok(Some(line)) => {
                    if let Err(reason) = self.handle(&line).await {
                        return self.fail(reason);
                    }
                }
                // The process that ended gives a better reason (its exit code and last line of stderr): it has a moment to say it.
                Ok(None) => {
                    tokio::time::sleep(Duration::from_secs(1)).await;
                    return self.fail("its output ended");
                }
                Err(LineError::TooLong) => return self.fail(format!("a message over {} MiB", max_line / (1024 * 1024))),
                Err(LineError::Io(e)) => return self.fail(format!("its output could not be read: {e}")),
            }
        }
    }

    async fn handle(&self, line: &[u8]) -> Result<(), String> {
        let v: Value = serde_json::from_slice(line).map_err(|_| "a line on its output is not JSON".to_string())?;
        let Some(obj) = v.as_object() else { return Err("a line on its output is not a JSON-RPC message".into()) };
        let id = obj.get("id").filter(|i| !i.is_null());
        match (obj.get("method").and_then(Value::as_str), id) {
            // An answer.
            (None, Some(id)) => {
                let Some(id) = id.as_u64() else { return Ok(()) };
                let reply = match obj.get("error") {
                    Some(e) => Reply::Rpc(e.get("message").and_then(Value::as_str).unwrap_or("the server returned an error").to_string()),
                    None => Reply::Ok(obj.get("result").cloned().unwrap_or(Value::Null)),
                };
                if let Some(tx) = self.pending.lock().unwrap().remove(&id) {
                    let _ = tx.send(reply);
                }
                Ok(())
            }
            // A request of the server: it may not ask KAgent for anything.
            (Some(method), Some(id)) => {
                let reply = if method == "ping" {
                    json!({"jsonrpc": "2.0", "id": id, "result": {}})
                } else {
                    json!({"jsonrpc": "2.0", "id": id, "error": {"code": -32601, "message": "method not found"}})
                };
                self.send(&reply).await.map_err(|e| format!("it could not be written to: {e}"))
            }
            (Some("notifications/tools/list_changed"), None) => {
                self.list_changed.notify_one();
                Ok(())
            }
            (Some(_), None) => Ok(()),
            (None, None) => Err("a line on its output is not a JSON-RPC message".into()),
        }
    }

    async fn send(&self, message: &Value) -> std::io::Result<()> {
        let mut line = serde_json::to_vec(message).unwrap_or_default();
        line.push(b'\n');
        let mut w = self.writer.lock().await;
        w.write_all(&line).await?;
        w.flush().await
    }

    pub async fn notify(&self, method: &str, params: Value) {
        let _ = self.send(&proto::notification(method, params)).await;
    }

    /// One request. A server that does not answer in `timeout` is cut off.
    pub async fn request(&self, method: &str, params: Value, timeout: Duration) -> Result<Value, CallError> {
        if let Some(reason) = self.faulted() {
            return Err(CallError::Fault(reason));
        }
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = oneshot::channel();
        self.pending.lock().unwrap().insert(id, tx);
        if let Err(e) = self.send(&proto::request(id, method, params)).await {
            self.pending.lock().unwrap().remove(&id);
            let reason = format!("it could not be written to: {e}");
            self.fail(reason.clone());
            return Err(CallError::Fault(self.faulted().unwrap_or(reason)));
        }
        match tokio::time::timeout(timeout, rx).await {
            Ok(Ok(Reply::Ok(v))) => Ok(v),
            Ok(Ok(Reply::Rpc(m))) => Err(CallError::Rpc(m)),
            Ok(Ok(Reply::Fault(m))) => Err(CallError::Fault(m)),
            Ok(Err(_)) => Err(CallError::Fault(self.faulted().unwrap_or_else(|| "the connection was dropped".into()))),
            Err(_) => {
                self.pending.lock().unwrap().remove(&id);
                self.notify("notifications/cancelled", json!({"requestId": id, "reason": "timeout"})).await;
                let reason = format!("no answer to {method} in {}", proto::human(timeout));
                self.fail(reason.clone());
                Err(CallError::Fault(self.faulted().unwrap_or(reason)))
            }
        }
    }

    pub async fn initialize(&self, timeout: Duration) -> Result<(), CallError> {
        self.request("initialize", proto::initialize_params(), timeout).await?;
        self.notify("notifications/initialized", json!({})).await;
        Ok(())
    }

    /// Every page of `tools/list`, within the limits of `proto`.
    pub async fn list_tools(&self, timeout: Duration) -> Result<Vec<RemoteTool>, CallError> {
        let mut all: Vec<RemoteTool> = Vec::new();
        let mut cursor: Option<String> = None;
        for _ in 0..proto::MAX_PAGES {
            let params = cursor.as_ref().map_or_else(|| json!({}), |c| json!({"cursor": c}));
            let result = self.request("tools/list", params, timeout).await?;
            let (tools, next) = proto::parse_tools(&result);
            all.extend(tools);
            if all.len() >= proto::MAX_TOOLS {
                all.truncate(proto::MAX_TOOLS);
                break;
            }
            match next {
                Some(c) => cursor = Some(c),
                None => break,
            }
        }
        Ok(all)
    }

    pub async fn call_tool(&self, name: &str, arguments: Value, timeout: Duration) -> Result<CallOutput, CallError> {
        let result = self.request("tools/call", json!({"name": name, "arguments": arguments}), timeout).await?;
        Ok(proto::parse_call(&result))
    }
}
