//! What the Gateway answers itself (remote.md section 8.2). Forwarding to the daemon is ticket 05: until then everything else is 404.
//! No answer names a version, a setting or a program.

use http_body_util::Full;
use hyper::body::Bytes;
use hyper::header::{HeaderValue, CONTENT_TYPE};
use hyper::{Method, Request, Response, StatusCode};

pub fn answer<B>(req: &Request<B>) -> Response<Full<Bytes>> {
    let (status, body) = match (req.method(), req.uri().path()) {
        (&Method::GET, "/gateway/health") => (StatusCode::OK, r#"{"ok":true}"#),
        _ => (StatusCode::NOT_FOUND, r#"{"error":{"code":"not_found","message":"not found"}}"#),
    };
    let mut r = Response::new(Full::new(Bytes::from_static(body.as_bytes())));
    *r.status_mut() = status;
    r.headers_mut().insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
    r
}
