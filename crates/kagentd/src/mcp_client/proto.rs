//! The wire of an MCP server over stdio (mcp-client.md section 3): newline-delimited JSON-RPC 2.0. Pure functions: the reading of
//! one bounded line, and the parsing of the answers of `tools/list` and `tools/call`.

use std::time::Duration;

use serde_json::{json, Value};
use tokio::io::{AsyncBufRead, AsyncBufReadExt};

/// The protocol version KAgent asks for.
pub const PROTOCOL_VERSION: &str = "2025-03-26";

/// The most `tools/list` pages, and tools, that are taken from one server.
pub const MAX_PAGES: usize = 20;
pub const MAX_TOOLS: usize = 200;

#[derive(Debug, PartialEq)]
pub enum LineError {
    TooLong,
    Io(String),
}

/// The next line (without the newline), `Ok(None)` at the end of the stream. A line over `max` bytes is an error as soon as it
/// is seen: it is never held whole.
pub async fn read_line<R: AsyncBufRead + Unpin>(reader: &mut R, max: usize) -> Result<Option<Vec<u8>>, LineError> {
    let mut line: Vec<u8> = Vec::new();
    loop {
        let chunk = reader.fill_buf().await.map_err(|e| LineError::Io(e.to_string()))?;
        if chunk.is_empty() {
            return Ok(if line.is_empty() { None } else { Some(line) });
        }
        match chunk.iter().position(|b| *b == b'\n') {
            Some(i) => {
                if line.len() + i > max {
                    return Err(LineError::TooLong);
                }
                line.extend_from_slice(&chunk[..i]);
                reader.consume(i + 1);
                if line.last() == Some(&b'\r') {
                    line.pop();
                }
                return Ok(Some(line));
            }
            None => {
                let n = chunk.len();
                if line.len() + n > max {
                    return Err(LineError::TooLong);
                }
                line.extend_from_slice(chunk);
                reader.consume(n);
            }
        }
    }
}

/// One tool as a server lists it. Nothing in it is trusted: the owner reads it on the page before the model does.
#[derive(Debug, Clone, PartialEq)]
pub struct RemoteTool {
    pub name: String,
    pub description: String,
    pub input_schema: Value,
    /// The server's own `readOnlyHint` and `destructiveHint`: shown on the page, never read by the permission engine.
    pub read_only_hint: Option<bool>,
    pub destructive_hint: Option<bool>,
}

/// The tools of one page of `tools/list`, and the cursor of the next page. A tool without a string name is left out.
pub fn parse_tools(result: &Value) -> (Vec<RemoteTool>, Option<String>) {
    let tools = result
        .get("tools")
        .and_then(Value::as_array)
        .map(|list| {
            list.iter()
                .filter_map(|t| {
                    let name = t.get("name")?.as_str()?.to_string();
                    let ann = t.get("annotations");
                    Some(RemoteTool {
                        name,
                        description: t.get("description").and_then(Value::as_str).unwrap_or_default().to_string(),
                        input_schema: t.get("inputSchema").cloned().unwrap_or(Value::Null),
                        read_only_hint: ann.and_then(|a| a.get("readOnlyHint")).and_then(Value::as_bool),
                        destructive_hint: ann.and_then(|a| a.get("destructiveHint")).and_then(Value::as_bool),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    let cursor = result.get("nextCursor").and_then(Value::as_str).filter(|c| !c.is_empty()).map(str::to_string);
    (tools, cursor)
}

/// What `tools/call` answered, as text.
#[derive(Debug, Clone, PartialEq)]
pub struct CallOutput {
    pub text: String,
    pub is_error: bool,
}

/// Only text blocks are used; any other block is a line that names its kind (an image is never passed on).
pub fn parse_call(result: &Value) -> CallOutput {
    let is_error = result.get("isError").and_then(Value::as_bool).unwrap_or(false);
    let mut parts: Vec<String> = Vec::new();
    for block in result.get("content").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default() {
        match block.get("type").and_then(Value::as_str) {
            Some("text") => parts.push(block.get("text").and_then(Value::as_str).unwrap_or_default().to_string()),
            Some("resource") => {
                let uri = block.pointer("/resource/uri").and_then(Value::as_str).unwrap_or("?");
                match block.pointer("/resource/text").and_then(Value::as_str) {
                    Some(text) => parts.push(format!("[resource {uri}]\n{text}")),
                    None => parts.push(format!("[resource {uri}: not text]")),
                }
            }
            Some(other) => parts.push(format!("[{other} omitted]")),
            None => parts.push("[block without a type omitted]".into()),
        }
    }
    if parts.is_empty() {
        if let Some(structured) = result.get("structuredContent") {
            parts.push(structured.to_string());
        }
    }
    CallOutput { text: parts.join("\n"), is_error }
}

pub fn request(id: u64, method: &str, params: Value) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params})
}

pub fn notification(method: &str, params: Value) -> Value {
    json!({"jsonrpc": "2.0", "method": method, "params": params})
}

pub fn initialize_params(version: &str) -> Value {
    json!({"protocolVersion": version, "capabilities": {}, "clientInfo": {"name": "kagent", "version": env!("CARGO_PKG_VERSION")}})
}

/// `5 s`, `300 ms`.
pub fn human(d: Duration) -> String {
    if d >= Duration::from_secs(1) {
        format!("{} s", d.as_secs())
    } else {
        format!("{} ms", d.as_millis())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::BufReader;

    #[tokio::test]
    async fn lines_are_read_one_by_one_and_a_long_one_is_an_error() {
        let mut r = BufReader::with_capacity(4, &b"{\"a\":1}\r\n\nsecond\nlast"[..]);
        assert_eq!(read_line(&mut r, 100).await, Ok(Some(b"{\"a\":1}".to_vec())));
        assert_eq!(read_line(&mut r, 100).await, Ok(Some(Vec::new())));
        assert_eq!(read_line(&mut r, 100).await, Ok(Some(b"second".to_vec())));
        assert_eq!(read_line(&mut r, 100).await, Ok(Some(b"last".to_vec())), "a last line without a newline");
        assert_eq!(read_line(&mut r, 100).await, Ok(None));
        let mut long = BufReader::with_capacity(8, &b"0123456789012345\nok\n"[..]);
        assert_eq!(read_line(&mut long, 10).await, Err(LineError::TooLong));
        let mut exact = BufReader::new(&b"0123456789\n"[..]);
        assert_eq!(read_line(&mut exact, 10).await, Ok(Some(b"0123456789".to_vec())), "the cap is inclusive");
    }

    #[test]
    fn tools_and_their_hints_are_read_and_a_nameless_tool_is_left_out() {
        let page = json!({"tools": [
            {"name": "a", "description": "does a", "inputSchema": {"type": "object"}, "annotations": {"readOnlyHint": true, "destructiveHint": false}},
            {"description": "no name"}, {"name": 5}, {"name": "b"}], "nextCursor": "c2"});
        let (tools, next) = parse_tools(&page);
        assert_eq!(next.as_deref(), Some("c2"));
        assert_eq!(tools.iter().map(|t| t.name.as_str()).collect::<Vec<_>>(), ["a", "b"]);
        assert_eq!((tools[0].read_only_hint, tools[0].destructive_hint, tools[1].read_only_hint), (Some(true), Some(false), None));
        assert_eq!(parse_tools(&json!({"tools": 3})).0.len(), 0);
        assert_eq!(parse_tools(&json!({"tools": [], "nextCursor": ""})).1, None);
    }

    #[test]
    fn a_call_result_is_text_and_other_blocks_are_named() {
        let out = parse_call(&json!({"content": [{"type": "text", "text": "one"}, {"type": "image", "data": "AAAA", "mimeType": "image/png"}, {"type": "resource", "resource": {"uri": "file:///x", "text": "body"}}, {"text": "x"}], "isError": true}));
        assert!(out.is_error);
        assert_eq!(out.text, "one\n[image omitted]\n[resource file:///x]\nbody\n[block without a type omitted]");
        assert_eq!(parse_call(&json!({"structuredContent": {"k": 1}})).text, r#"{"k":1}"#);
        assert_eq!(parse_call(&json!({})), CallOutput { text: String::new(), is_error: false });
    }
}
