//! The answers the Gateway gives itself, in the error shape of the API (api.md section 1). None names a version, a setting or a program.

use http_body_util::Full;
use hyper::body::Bytes;
use hyper::header::{HeaderValue, CONTENT_TYPE, RETRY_AFTER};
use hyper::{Response, StatusCode};
use serde_json::{json, Value};

/// A request that goes no further, and what the phone is told.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Refused {
    pub status: StatusCode,
    pub code: &'static str,
    pub message: &'static str,
}

impl Refused {
    pub const fn new(status: StatusCode, code: &'static str, message: &'static str) -> Self {
        Self { status, code, message }
    }

    pub const fn bad(message: &'static str) -> Self {
        Self::new(StatusCode::BAD_REQUEST, "invalid_input", message)
    }

    pub fn response(&self) -> Response<Full<Bytes>> {
        let mut r = refuse(self.status, self.code, self.message);
        if self.status == StatusCode::TOO_MANY_REQUESTS {
            // Places and turns are free again within a second.
            r.headers_mut().insert(RETRY_AFTER, HeaderValue::from_static("1"));
        }
        r
    }

    /// The whole answer as bytes, for a request that was refused before the HTTP library saw it. The connection closes after it.
    pub fn raw(&self) -> Vec<u8> {
        let body = error(self.code, self.message).to_string();
        let reason = self.status.canonical_reason().unwrap_or("");
        format!("HTTP/1.1 {} {reason}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", self.status.as_u16(), body.len()).into_bytes()
    }
}

fn error(code: &str, message: &str) -> Value {
    json!({"error": {"code": code, "message": message}})
}

pub fn answer(status: StatusCode, body: &Value) -> Response<Full<Bytes>> {
    let mut r = Response::new(Full::new(Bytes::from(body.to_string())));
    *r.status_mut() = status;
    r.headers_mut().insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
    r
}

pub fn refuse(status: StatusCode, code: &str, message: &str) -> Response<Full<Bytes>> {
    answer(status, &error(code, message))
}
