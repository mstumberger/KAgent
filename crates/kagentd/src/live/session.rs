//! The small pieces of one live session: its status line, storing its transcripts, the one-socket-per-session
//! guard and the deadline on a write to Gemini.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures::SinkExt;
use serde_json::{json, Value};
use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::Message as UpMsg;

use kagent_core::protocol::{AgentEvent, Message, Via};

use super::peer::Kind;
use super::protocol;
use crate::AppState;

pub(super) fn status(out: &mpsc::UnboundedSender<Value>, st: &AppState, session: &str, s: &str, detail: &str) {
    let _ = out.send(json!({"type": "status", "status": s, "detail": detail}));
    let _ = st.events.send(AgentEvent::LiveStatus { session_id: session.into(), status: s.into(), detail: detail.into() });
}

pub(super) async fn flush_transcripts(st: &AppState, session: &str, user: &mut String, assistant: &mut String) {
    let mut msgs = Vec::new();
    if !user.trim().is_empty() {
        msgs.push(Message::user(user.trim().to_string()).with_via(Via::Voice));
    }
    if !assistant.trim().is_empty() {
        msgs.push(Message::assistant(assistant.trim().to_string(), vec![]).with_via(Via::Voice));
    }
    user.clear();
    assistant.clear();
    if !msgs.is_empty() {
        if let Err(e) = st.agent.append_external(session, msgs).await {
            tracing::warn!("could not store voice transcript: {e:#}");
        }
    }
}

/// Whether a session of `kind` for this conversation may begin beside the `open` ones. A phone's call begins beside nothing: no page, no
/// other phone, not the daemon's own audio (`daemon_audio`). Anyone else is refused only the conversation that is open, so a phone never
/// keeps the owner's page from another one (remote.md section 6.6).
pub(super) fn may_enter(open: &HashMap<String, Kind>, session: &str, kind: Kind, daemon_audio: impl FnOnce() -> bool) -> bool {
    match kind {
        Kind::Phone => open.is_empty() && !daemon_audio(),
        Kind::Page | Kind::Daemon => !open.contains_key(session),
    }
}

/// `may_enter`, and the entry, under one lock: of two phones that call at once one gets in. The daemon's audio takes its own slot first and
/// then looks at `open` (`audio::session::start`), so a phone and it never both begin. A refused session was never in the list.
fn enter(open: &Mutex<HashMap<String, Kind>>, session: &str, kind: Kind, daemon_audio: impl FnOnce() -> bool) -> bool {
    let mut open = open.lock().unwrap();
    let may = may_enter(&open, session, kind, daemon_audio);
    if may {
        open.insert(session.to_string(), kind);
    }
    may
}

/// The place of a session among the open ones (`AppState::live_sessions`), given back when it is dropped.
pub(super) struct BusyGuard(Arc<AppState>, String);

impl BusyGuard {
    /// `None`: busy.
    pub(super) fn enter(st: &Arc<AppState>, session: &str, kind: Kind) -> Option<Self> {
        enter(&st.live_sessions, session, kind, || st.voice_audio.running()).then(|| Self(st.clone(), session.to_string()))
    }
}

impl Drop for BusyGuard {
    fn drop(&mut self) {
        self.0.live_sessions.lock().unwrap().remove(&self.1);
    }
}

/// Send to Gemini with a deadline: a stuck write must not freeze the audio loop.
pub(super) async fn send_up<S>(up_tx: &mut S, msg: UpMsg) -> bool
where
    S: futures::Sink<UpMsg> + Unpin,
{
    matches!(tokio::time::timeout(Duration::from_secs(5), up_tx.send(msg)).await, Ok(Ok(())))
}

/// Where the live session connects: the Gemini address (with the key) and the model.
pub(super) struct Target {
    /// The provider's id and the model's id: where the live model's usage is counted.
    pub(super) provider: String,
    pub(super) url: String,
    pub(super) model: String,
}

pub(super) fn resolve_target(st: &AppState) -> Result<Target, String> {
    let model_ref = st.settings.read().unwrap().live_model.clone();
    if model_ref.trim().is_empty() {
        return Err("no live model: pick one in Settings -> Voice (a Gemini *-live model)".into());
    }
    let r = st.providers.resolve(&model_ref).map_err(|e| format!("live model {model_ref}: {e}"))?;
    if r.provider.api_key.is_empty() {
        return Err(format!("provider {} has no API key", r.provider.id));
    }
    // Tests point this at a fake server.
    let base = std::env::var("KAGENT_GEMINI_WS").unwrap_or_else(|_| protocol::GEMINI_WS.into());
    let sep = if base.contains('?') { '&' } else { '?' };
    Ok(Target { provider: r.provider.id.clone(), url: format!("{base}{sep}key={}", r.provider.api_key), model: r.model.id.clone() })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn open(list: &[(&str, Kind)]) -> Mutex<HashMap<String, Kind>> {
        Mutex::new(list.iter().map(|(s, k)| (s.to_string(), *k)).collect())
    }

    #[test]
    fn a_phone_calls_beside_no_other_voice_session_and_leaves_no_trace_when_refused() {
        for other in [Kind::Page, Kind::Phone, Kind::Daemon] {
            for session in ["theirs", "another"] {
                let list = open(&[("theirs", other)]);
                assert!(!enter(&list, session, Kind::Phone, || false), "{other:?} {session}");
                assert_eq!(*list.lock().unwrap(), HashMap::from([("theirs".to_string(), other)]));
            }
        }
        let list = open(&[]);
        let daemon_records = true;
        assert!(!enter(&list, "a", Kind::Phone, || daemon_records), "the daemon's audio has its slot and is not in the list yet");
        assert!(list.lock().unwrap().is_empty());
        assert!(enter(&list, "a", Kind::Phone, || false));
    }

    #[test]
    fn the_desktop_is_refused_only_the_conversation_that_is_open() {
        for kind in [Kind::Page, Kind::Daemon] {
            let list = open(&[("call", Kind::Phone)]);
            assert!(!enter(&list, "call", kind, || false), "{kind:?}");
            assert!(enter(&list, "another", kind, || false), "{kind:?} is not refused because of a phone");
        }
    }

    /// The whole decision is made while the list is held, and of many phones at once one gets in.
    #[test]
    fn two_phones_that_call_at_once_do_not_both_get_in() {
        let list = open(&[]);
        assert!(enter(&list, "a", Kind::Phone, || {
            assert!(list.try_lock().is_err(), "looked at without the lock");
            false
        }));
        for _ in 0..50 {
            let list = open(&[]);
            let start = std::sync::Barrier::new(8);
            let calls = |n: usize| {
                start.wait();
                enter(&list, &format!("s{n}"), Kind::Phone, || false)
            };
            let calls = &calls;
            let got = std::thread::scope(|s| {
                let all: Vec<_> = (0..8).map(|n| s.spawn(move || calls(n))).collect();
                all.into_iter().map(|t| t.join().unwrap()).filter(|got| *got).count()
            });
            assert_eq!((got, list.lock().unwrap().len()), (1, 1));
        }
    }
}
