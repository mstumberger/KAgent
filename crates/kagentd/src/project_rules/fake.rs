//! Fake providers for the tests of the provider rule (routes.md section 12.9): an OpenAI-style server on loopback that answers every
//! request with a short streamed answer and records each request (head and body). `remote()` gives it a base URL at a name that needs a
//! lookup (`remote.test`, not local by `is_local_url`) and an HTTP client that resolves that name to the loopback server.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use tokio::io::{AsyncReadExt, AsyncWriteExt};

pub struct Fake {
    pub port: u16,
    pub hits: Arc<AtomicUsize>,
    pub seen: Arc<Mutex<Vec<String>>>,
}

impl Fake {
    pub async fn start(answer: &str) -> Self {
        let body = Self::sse(answer);
        Self::with_response(format!("HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len())).await
    }

    /// A provider that is out of quota: every request gets a 429.
    pub async fn busy() -> Self {
        let body = "{\"error\":{\"message\":\"rate limit reached\"}}";
        Self::with_response(format!("HTTP/1.1 429 Too Many Requests\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len())).await
    }

    fn sse(answer: &str) -> String {
        format!("data: {{\"choices\":[{{\"delta\":{{\"content\":{}}}}}]}}\n\ndata: {{\"choices\":[{{\"delta\":{{}}}}],\"usage\":{{\"prompt_tokens\":3,\"completion_tokens\":2}}}}\n\ndata: [DONE]\n\n", serde_json::json!(answer))
    }

    /// A server that answers every request with `response`, a whole HTTP response.
    pub async fn with_response(response: String) -> Self {
        Self::with_responder(Arc::new(move |_| response.clone())).await
    }

    /// A chat provider that calls `tool` once per turn: a request that carries no tool result gets the call (the tool and its input
    /// as `call` holds them now), the next one a short answer. The tests of the side doors (routes.md section 12.11) read what the tool
    /// gave the model in the bodies the fake recorded.
    pub async fn calling(call: Arc<Mutex<(String, serde_json::Value)>>) -> Self {
        Self::with_responder(Arc::new(move |request: &str| {
            let body = if request.contains("\"role\":\"tool\"") || !request.contains("\"tools\"") {
                Self::sse("done")
            } else {
                let (name, input) = call.lock().unwrap().clone();
                let delta = serde_json::json!({"tool_calls": [{"index": 0, "id": "call_1", "type": "function", "function": {"name": name, "arguments": input.to_string()}}]});
                format!("data: {}\n\ndata: {{\"choices\":[{{\"delta\":{{}},\"finish_reason\":\"tool_calls\"}}]}}\n\ndata: [DONE]\n\n", serde_json::json!({"choices": [{"delta": delta}]}))
            };
            format!("HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len())
        }))
        .await
    }

    /// A server that answers each request with what `respond` makes of the request (head and body).
    pub async fn with_responder(respond: Arc<dyn Fn(&str) -> String + Send + Sync>) -> Self {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let (hits, seen): (Arc<AtomicUsize>, Arc<Mutex<Vec<String>>>) = Default::default();
        let (h, s) = (hits.clone(), seen.clone());
        tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = listener.accept().await else { return };
                h.fetch_add(1, Ordering::SeqCst);
                let (respond, s) = (respond.clone(), s.clone());
                tokio::spawn(async move {
                    let mut buf = vec![0u8; 1 << 20];
                    let mut got = 0;
                    loop {
                        let n = sock.read(&mut buf[got..]).await.unwrap_or(0);
                        if n == 0 {
                            break;
                        }
                        got += n;
                        let text = String::from_utf8_lossy(&buf[..got]).to_string();
                        if let Some(end) = text.find("\r\n\r\n") {
                            let len = text[..end].to_ascii_lowercase().split("content-length:").nth(1).and_then(|r| r.lines().next()).and_then(|v| v.trim().parse::<usize>().ok()).unwrap_or(0);
                            if got >= end + 4 + len {
                                break;
                            }
                        }
                    }
                    let request = String::from_utf8_lossy(&buf[..got]).to_string();
                    let response = respond(&request);
                    s.lock().unwrap().push(request);
                    let _ = sock.write_all(response.as_bytes()).await;
                    let _ = sock.shutdown().await;
                });
            }
        });
        Self { port, hits, seen }
    }

    /// The base URL at loopback: a local provider.
    pub fn local(&self) -> String {
        format!("http://127.0.0.1:{}/v1", self.port)
    }

    /// The base URL at `remote.test`: not local by the rule; `http_for` makes it reachable.
    pub fn remote(&self) -> String {
        format!("http://remote.test:{}/v1", self.port)
    }

    pub fn count(&self) -> usize {
        self.hits.load(Ordering::SeqCst)
    }

    pub fn bodies(&self) -> Vec<String> {
        self.seen.lock().unwrap().clone()
    }
}

/// An HTTP client that sends `remote.test` to the fake on `port`.
pub fn http_for(port: u16) -> reqwest::Client {
    reqwest::Client::builder().resolve("remote.test", ([127, 0, 0, 1], port).into()).build().unwrap()
}
