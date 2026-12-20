//! How long a local Ollama model stays loaded after a request (docs/specs/footprint.md section 7.4). The provider layer knows nothing of
//! settings, power or the clock: it asks a `KeepAlive` (the daemon's keeper) for every request to a local Ollama model, sends what it
//! answers where the API takes it (the native `/api/chat` field), and drops the guard when the request ends. A request to a llama.cpp
//! router never asks it (local-models.md section 13C.4): the router's models sleep by its own idle time.

use std::sync::Arc;

/// What the keeper says about one request: the `keep_alive` value to send (none: leave it to the server), and a guard that is dropped
/// when the request is over (the keeper counts requests in flight and dates the last one).
pub struct Begun {
    pub send: Option<String>,
    pub guard: Box<dyn Send>,
}

impl Begun {
    pub fn nothing() -> Self {
        Self { send: None, guard: Box::new(()) }
    }
}

pub trait KeepAlive: Send + Sync {
    /// A request to model `model` of the Ollama at `base` (the provider's base URL as configured) begins. `asked` is the caller's own
    /// value (`ModelOptions.keep_alive`). `native` says whether the answer will be sent (the native API takes the field, the `/v1` route does not).
    fn begin(&self, base: &str, model: &str, asked: Option<&str>, native: bool) -> Begun;
}

pub type SharedKeepAlive = Arc<dyn KeepAlive>;

/// `"30s"`, `"10m"`, `"2h"`, `"0"` or a bare number of seconds, in seconds. Anything else is none (a negative number, which in Ollama
/// means "forever", is never read: nothing here keeps a model forever).
pub fn parse_secs(text: &str) -> Option<u64> {
    let t = text.trim();
    let (num, unit) = match t.char_indices().find(|(_, c)| !c.is_ascii_digit()) {
        Some((i, _)) => t.split_at(i),
        None => (t, "s"),
    };
    let n: u64 = num.parse().ok()?;
    match unit {
        "s" => Some(n),
        "m" => n.checked_mul(60),
        "h" => n.checked_mul(3600),
        _ => None,
    }
}

/// Seconds as the value Ollama takes: `"600s"`, or `"0"`.
pub fn format_secs(secs: u64) -> String {
    if secs == 0 { "0".into() } else { format!("{secs}s") }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn durations_read_and_write() {
        assert_eq!((parse_secs("30s"), parse_secs("10m"), parse_secs("2h"), parse_secs("0"), parse_secs("45")), (Some(30), Some(600), Some(7200), Some(0), Some(45)));
        for bad in ["", "-1", "forever", "5d", "1.5m", "m"] {
            assert_eq!(parse_secs(bad), None, "{bad}");
        }
        assert_eq!((format_secs(0), format_secs(600)), ("0".to_string(), "600s".to_string()));
    }
}
