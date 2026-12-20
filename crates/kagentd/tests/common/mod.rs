//! What the route tests share: waiting for a daemon they started. The token file is written early in startup and the port is bound
//! only at its end (`server::serve`), so a refused connection, a reset or a timeout means "not ready yet" until the deadline, never a
//! panic (the way `footprint.rs` waits).

use std::path::Path;
use std::time::{Duration, Instant};

/// The daemon's token once `GET /api/state` with it answers 200 on `port`, or `None` after `limit`.
pub async fn ready_token(http: &reqwest::Client, port: u16, token_file: &Path, limit: Duration) -> Option<String> {
    let started = Instant::now();
    while started.elapsed() < limit {
        if let Ok(token) = std::fs::read_to_string(token_file) {
            let token = token.trim().to_string();
            let answer = http.get(format!("http://127.0.0.1:{port}/api/state")).bearer_auth(&token).send().await;
            if answer.is_ok_and(|r| r.status().as_u16() == 200) {
                return Some(token);
            }
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    None
}
