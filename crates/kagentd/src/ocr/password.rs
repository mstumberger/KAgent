//! The password of a PDF (ocr.md section 12.10): the owner types it into a card of KAgent's own; the waiting `read_text` call gets it
//! through a one-shot channel and hands it to the unlock helper on standard input. It is never in an event, a log line, an error text,
//! the transcript or a model request, and it lives only as long as that one call.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use kagent_core::protocol::AgentEvent;
use tokio::sync::{broadcast, oneshot};
use tokio_util::sync::CancellationToken;

/// The owner has this long to answer a card.
pub const WAIT: Duration = Duration::from_secs(300);
/// A password is at most this long.
pub const MAX_BYTES: usize = 1024;
/// Tries for one call.
pub const TRIES: u32 = 3;

/// A password: its bytes are overwritten when it is dropped, and it never prints.
pub struct Secret(Vec<u8>);

impl Secret {
    pub fn bytes(&self) -> &[u8] {
        &self.0
    }
}

impl Drop for Secret {
    fn drop(&mut self) {
        for b in self.0.iter_mut() {
            // SAFETY: a valid, aligned, exclusive pointer into the vector's own buffer.
            unsafe { std::ptr::write_volatile(b, 0) };
        }
    }
}

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Secret([hidden])")
    }
}

/// What the owner answered.
#[derive(Debug)]
pub enum Answer {
    Password(Secret),
    Cancel,
}

struct Waiting {
    session: String,
    tx: oneshot::Sender<Answer>,
}

/// The cards that wait for a password, by id.
#[derive(Default)]
pub struct Passwords {
    waiting: Mutex<HashMap<String, Waiting>>,
    events: OnceLock<broadcast::Sender<AgentEvent>>,
    /// How long a card waits; `WAIT`, shorter in a test.
    wait: OnceLock<Duration>,
}

/// Why the route refused a body: the status and fixed words (never the body).
pub type Refused = (u16, &'static str);

impl Passwords {
    pub fn connect(&self, events: broadcast::Sender<AgentEvent>) {
        let _ = self.events.set(events);
    }

    #[cfg(test)]
    pub fn set_wait(&self, wait: Duration) {
        let _ = self.wait.set(wait);
    }

    fn send(&self, session: &str, id: &str, name: &str, attempt: u32, state: &str) {
        if let Some(events) = self.events.get() {
            let _ = events.send(AgentEvent::DocumentPassword { session_id: session.into(), id: id.into(), name: name.into(), attempt, tries: TRIES, state: state.into() });
        }
    }

    /// Ask the owner of `session` for the password of document `name` (try `attempt` of `TRIES`): the password, or `None` when he
    /// cancelled, did not answer in time, or the call was stopped.
    pub async fn ask(&self, session: &str, name: &str, attempt: u32, cancel: &CancellationToken) -> Option<Secret> {
        let id = uuid::Uuid::new_v4().simple().to_string();
        let (tx, rx) = oneshot::channel();
        self.waiting.lock().unwrap().insert(id.clone(), Waiting { session: session.into(), tx });
        self.send(session, &id, name, attempt, "asked");
        let wait = *self.wait.get().unwrap_or(&WAIT);
        let answer = tokio::select! {
            a = rx => a.ok(),
            () = tokio::time::sleep(wait) => None,
            () = cancel.cancelled() => None,
        };
        self.waiting.lock().unwrap().remove(&id);
        self.send(session, &id, name, attempt, "closed");
        match answer {
            Some(Answer::Password(secret)) => Some(secret),
            _ => None,
        }
    }

    /// The ids that wait, with their session (the window shows a card for each after a reload).
    pub fn open(&self) -> Vec<(String, String)> {
        self.waiting.lock().unwrap().iter().map(|(id, w)| (id.clone(), w.session.clone())).collect()
    }

    /// `POST /api/document-password/:id` with `{"password": "..."}` or `{"cancel": true}`. The body is parsed here so that no error
    /// ever echoes it.
    pub fn answer(&self, id: &str, body: &[u8]) -> Result<(), Refused> {
        let answer = parse(body)?;
        let waiting = self.waiting.lock().unwrap().remove(id).ok_or((404, "no card waits for a password with this id"))?;
        let _ = waiting.tx.send(answer);
        Ok(())
    }
}

/// The body as an answer, refused with fixed words.
fn parse(body: &[u8]) -> Result<Answer, Refused> {
    const SHAPE: Refused = (400, "the body is {\"password\": \"...\"} or {\"cancel\": true}");
    let value: serde_json::Value = serde_json::from_slice(body).map_err(|_| SHAPE)?;
    let map = value.as_object().ok_or(SHAPE)?;
    match (map.len(), map.get("password"), map.get("cancel")) {
        (1, Some(serde_json::Value::String(p)), None) => {
            let bytes = p.as_bytes().to_vec();
            if bytes.is_empty() {
                return Err((400, "the password is empty"));
            }
            if bytes.len() > MAX_BYTES || bytes.contains(&0) {
                return Err((400, "the password is over 1024 bytes or holds a NUL character"));
            }
            Ok(Answer::Password(Secret(bytes)))
        }
        (1, None, Some(serde_json::Value::Bool(true))) => Ok(Answer::Cancel),
        _ => Err(SHAPE),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_body_is_refused_with_fixed_words_that_never_echo_it() {
        for body in [&b"not json pass-123"[..], br#"{"password": 5}"#, br#"{"password": "pass-123", "x": 1}"#, br#"{"cancel": false}"#, br#"["pass-123"]"#] {
            let (code, why) = parse(body).err().unwrap();
            assert_eq!(code, 400);
            assert!(!why.contains("pass-123") && !why.contains('5'), "{why}");
        }
        assert_eq!(parse(br#"{"password": ""}"#).err().unwrap().1, "the password is empty");
        assert!(parse(format!("{{\"password\": \"{}\"}}", "x".repeat(1025)).as_bytes()).is_err());
        assert!(parse(br#"{"password": "a\u0000b"}"#).is_err());
        assert!(matches!(parse(br#"{"cancel": true}"#), Ok(Answer::Cancel)));
        let Ok(Answer::Password(s)) = parse(br#"{"password": "pass-123"}"#) else { panic!() };
        assert_eq!(s.bytes(), b"pass-123");
        assert_eq!(format!("{s:?}"), "Secret([hidden])");
    }

    #[tokio::test]
    async fn the_card_carries_no_password_and_the_answer_reaches_only_the_waiting_call() {
        let p = std::sync::Arc::new(Passwords::default());
        let (tx, mut rx) = broadcast::channel(16);
        p.connect(tx);
        let asker = p.clone();
        let call = tokio::spawn(async move { asker.ask("s1", "report.pdf", 1, &CancellationToken::new()).await });
        let AgentEvent::DocumentPassword { id, session_id, name, attempt, tries, state } = rx.recv().await.unwrap() else { panic!() };
        assert_eq!((session_id.as_str(), name.as_str(), attempt, tries, state.as_str()), ("s1", "report.pdf", 1, 3, "asked"));
        assert_eq!(p.answer("nope", br#"{"password": "pass-123"}"#).err().unwrap().0, 404);
        p.answer(&id, br#"{"password": "pass-123"}"#).unwrap();
        assert_eq!(call.await.unwrap().unwrap().bytes(), b"pass-123");
        let closed = serde_json::to_string(&rx.recv().await.unwrap()).unwrap();
        assert!(closed.contains("\"closed\"") && !closed.contains("pass-123"), "{closed}");
        assert_eq!(p.answer(&id, br#"{"password": "again"}"#).err().unwrap().0, 404, "answered once");
        // Cancel, and a card nobody answers.
        let asker = p.clone();
        let call = tokio::spawn(async move { asker.ask("s1", "r.pdf", 2, &CancellationToken::new()).await });
        let AgentEvent::DocumentPassword { id, .. } = rx.recv().await.unwrap() else { panic!() };
        p.answer(&id, br#"{"cancel": true}"#).unwrap();
        assert!(call.await.unwrap().is_none());
        let quiet = Passwords::default();
        quiet.set_wait(Duration::from_millis(50));
        assert!(quiet.ask("s1", "r.pdf", 1, &CancellationToken::new()).await.is_none(), "no answer in time");
        assert!(quiet.open().is_empty(), "a card that ended waits no more");
    }
}
