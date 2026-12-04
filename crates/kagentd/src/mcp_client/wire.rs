//! What the session code needs of a connection (mcp-client.md section 8.2): send one message, and say which protocol version to
//! offer. The answers come back through `Client::handle`, from the stdio reader or from the body of an HTTP response, so everything
//! above (`tools/list`, `tools/call`, the limits, the untrusted text, the states) is one code for both.

use std::sync::Arc;

use async_trait::async_trait;
use serde_json::Value;
use tokio::io::{AsyncWrite, AsyncWriteExt};
use tokio::sync::Mutex as AsyncMutex;

use super::proto;
use super::session::Client;

#[derive(Debug)]
pub enum SendError {
    /// The connection is cut off: the reason.
    Fault(String),
    /// This message failed and the connection may go on: the sentence.
    Failed(String),
}

#[async_trait]
pub trait Wire: Send + Sync {
    /// Send one JSON-RPC message. A transport that answers inside the HTTP response feeds `client.handle_value` itself.
    async fn send(&self, client: &Arc<Client>, message: &Value) -> Result<(), SendError>;
    /// The protocol version to offer in `initialize`.
    fn offer(&self) -> &'static str {
        proto::PROTOCOL_VERSION
    }
    /// The answer to `initialize`: an error sentence when the server's version cannot be used.
    fn negotiated(&self, _result: &Value) -> Result<(), String> {
        Ok(())
    }
    /// `stdio`, `streamable-http` or `sse`: what the server turned out to speak.
    fn transport(&self) -> &'static str {
        "stdio"
    }
    /// The optional stream of server messages (HTTP: the GET stream); runs until the connection ends. Others have none.
    async fn listen(&self, _client: &Arc<Client>, _delays: [std::time::Duration; 3]) {}
    /// The end of the connection (HTTP: the DELETE of the session).
    async fn close(&self) {}
}

/// Newline-delimited JSON on the standard input of a child process.
pub struct StdioWire {
    writer: AsyncMutex<Box<dyn AsyncWrite + Send + Unpin>>,
}

impl StdioWire {
    pub fn new(writer: impl AsyncWrite + Send + Unpin + 'static) -> Self {
        Self { writer: AsyncMutex::new(Box::new(writer)) }
    }
}

#[async_trait]
impl Wire for StdioWire {
    async fn send(&self, _client: &Arc<Client>, message: &Value) -> Result<(), SendError> {
        let mut line = serde_json::to_vec(message).unwrap_or_default();
        line.push(b'\n');
        let mut w = self.writer.lock().await;
        let sent = async {
            w.write_all(&line).await?;
            w.flush().await
        };
        sent.await.map_err(|e| SendError::Fault(format!("it could not be written to: {e}")))
    }
}
