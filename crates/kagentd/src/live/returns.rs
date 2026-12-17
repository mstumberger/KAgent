//! An outcome told in an open live session (factory.md sections 6.4 and 6.5): at a pause, never over the owner or the model, never
//! while a call is open or a question waits; one completed user turn with the data frame, the fixed `[SAY]` only when the model stays
//! silent. Told when the audio of the model's turn that says it begins (`heard_last.rs`), and his subject from then on: a reconnect before
//! that sends it again, after that never. `Teller` is the logic with no daemon in it (tested below); `Returns` is the session's side on the
//! outcome hub.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::tickets::outcome::{Batch, Outcome, Outcomes};

/// No audio of the model this long after the frame: the fixed sentence; as long again after it: given up for the voice.
pub const FALLBACK_AFTER: Duration = Duration::from_secs(5);

/// What may hold the next outcome back.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Gate {
    /// No speech of the owner and no audio of the model for `announce::QUIET_FOR`.
    pub quiet: bool,
    /// A function call of the session has no response yet.
    pub call_open: bool,
    /// A spoken confirmation, an announced card, an interview question, the owner's own card or an outcome waits for his answer.
    pub question_open: bool,
}

impl Gate {
    #[cfg(test)]
    pub fn open() -> Self {
        Self { quiet: true, call_open: false, question_open: false }
    }
}

/// What the session sends now.
#[derive(Debug, Clone, PartialEq)]
pub enum Step {
    Nothing,
    /// The model-worded turn (`turnComplete: true`), and the outcome the owner's next words are about.
    Send { text: String, subject: Option<Box<Outcome>> },
    /// The fixed sentence as a `[SAY]` turn.
    Say(String),
    /// Silent twice: these are given up for the voice.
    GiveUp(Vec<String>),
}

#[derive(Debug)]
struct Flight {
    batch: Batch,
    /// The upstream connection it was sent on.
    conn: u32,
    sent: Instant,
    fixed_sent: bool,
    away: bool,
}

/// The one outcome (or block) on its way to being said.
#[derive(Debug, Default)]
pub struct Teller {
    flight: Option<Flight>,
    /// Pipeline voice: no model words it. `Send` carries the fixed sentence, spoken by text to speech; no audio within
    /// `FALLBACK_AFTER` gives it up (there is no `[SAY]` to fall back on).
    spoken: bool,
}

impl Teller {
    /// The step at `now` on connection `conn`. `next` gives the next batch (and whether it is the away block) when one may be sent.
    pub fn tick(&mut self, now: Instant, conn: u32, gate: Gate, next: impl FnOnce() -> Option<(Batch, bool)>) -> Step {
        if let Some(f) = self.flight.as_mut() {
            if now.duration_since(f.sent) < FALLBACK_AFTER || !gate.quiet || gate.call_open {
                return Step::Nothing;
            }
            if !f.fixed_sent && !self.spoken {
                f.fixed_sent = true;
                f.sent = now;
                return Step::Say(f.batch.fixed.clone());
            }
            return Step::GiveUp(self.flight.take().map(|f| f.batch.ids).unwrap_or_default());
        }
        if !gate.quiet || gate.call_open || gate.question_open {
            return Step::Nothing;
        }
        let Some((batch, away)) = next() else { return Step::Nothing };
        let text = if self.spoken { batch.fixed.clone() } else { batch.frame.clone() };
        let step = Step::Send { text, subject: batch.subject.clone().map(Box::new) };
        self.flight = Some(Flight { batch, conn, sent: now, fixed_sent: false, away });
        step
    }

    /// The model's audio began: what was on its way is told.
    pub fn audio(&mut self) -> Option<Vec<String>> {
        self.flight.take().map(|f| f.batch.ids)
    }

    /// A new upstream connection: what went out on an older one and was never said waits again (`true`: it was the away block).
    pub fn connected(&mut self, conn: u32) -> Option<(Vec<String>, bool)> {
        if self.flight.as_ref().is_some_and(|f| f.conn != conn) {
            return self.flight.take().map(|f| (f.batch.ids, f.away));
        }
        None
    }
}

/// The session's side: the teller on the daemon's outcomes.
pub struct Returns {
    hub: Arc<Outcomes>,
    session: String,
    teller: Mutex<Teller>,
    /// The "while you were away" block is still to be told.
    away: Mutex<bool>,
    /// Live voice: the subject of the outcome on its way, set when its audio begins (`Some(None)`: a block, no subject).
    subject: Mutex<Option<Option<Box<Outcome>>>>,
}

impl Returns {
    pub fn start(hub: Arc<Outcomes>, session: String) -> Self {
        hub.open(&session);
        Self { hub, session, teller: Mutex::default(), away: Mutex::new(true), subject: Mutex::default() }
    }

    /// The side of a pipeline session: the fixed sentences are spoken by text to speech (voice.md section 12, amendment 2026-12-16).
    pub fn start_spoken(hub: Arc<Outcomes>, session: String) -> Self {
        let r = Self::start(hub, session);
        r.teller.lock().unwrap().spoken = true;
        r
    }

    pub fn tick(&self, conn: u32, gate: Gate) -> Step {
        let step = self.teller.lock().unwrap().tick(Instant::now(), conn, gate, || {
            let mut away = self.away.lock().unwrap();
            if std::mem::take(&mut *away) {
                if let Some(b) = self.hub.away(&self.session) {
                    return Some((b, true));
                }
            }
            self.hub.next(&self.session).map(|b| (b, false))
        });
        if let Step::GiveUp(ids) = &step {
            tracing::info!(session = %self.session, "an outcome got no audio: given up for the voice, toasted");
            self.hub.give_up(ids);
            // He never heard it, so nothing he says now answers it, and the next outcome does not wait for that answer.
            super::hand_off::subject::global().end(&self.session);
        }
        step
    }

    /// An outcome was sent and its audio has not begun yet.
    pub fn on_its_way(&self) -> bool {
        self.teller.lock().unwrap().flight.is_some()
    }

    /// The audio of the turn that says the outcome on its way began: it is told. `Some`: told now, with the subject it brings (live voice).
    pub fn audio(&self) -> Option<Option<Box<Outcome>>> {
        let ids = self.teller.lock().unwrap().audio()?;
        self.hub.told(&ids);
        Some(self.subject.lock().unwrap().take().flatten())
    }

    pub fn connected(&self, conn: u32) {
        if let Some((ids, away)) = self.teller.lock().unwrap().connected(conn) {
            self.hub.release(&ids);
            // It is told again on this connection, and becomes the subject again then.
            super::hand_off::subject::global().end(&self.session);
            if away {
                *self.away.lock().unwrap() = true;
            }
        }
    }
}

impl Drop for Returns {
    fn drop(&mut self) {
        self.hub.close(&self.session);
    }
}

/// What one tick of a live session looks at.
pub(super) struct Pause<'a> {
    pub st: &'a crate::AppState,
    pub session: &'a str,
    /// No speech of the owner and no audio of the model for `announce::QUIET_FOR`.
    pub quiet: bool,
    pub conn: u32,
    pub announce: &'a super::announce::Announce,
    pub calls: &'a super::brain::Calls,
    pub confirm: &'a super::confirm::VoiceConfirm,
    /// The alerts said in this session (network-guard.md section 13.3); none in `routed`.
    pub alerts: Option<&'a super::alert_voice::AlertVoice>,
    /// The question his words answer (`heard_last.rs`).
    pub asked: &'a Mutex<super::heard_last::HeardLast>,
}

/// The frames of one tick: a card of another origin said at the pause (voice.md section 12), then an outcome when nothing holds it.
pub(super) async fn at_pause(p: Pause<'_>, r: Option<&Returns>) -> Vec<Value> {
    use super::heard_last::{settle, Question};
    let mut out = Vec::new();
    p.asked.lock().unwrap().tick(Instant::now());
    settle(p.asked, p.announce, p.session);
    let card = p.announce.next_card(p.st, p.quiet);
    if let Some(w) = &card {
        // A card is another question: the outcome is no longer what his answer is about.
        super::hand_off::subject::global().end(p.session);
        out.push(super::protocol::say_frame(&super::announce::sentence(w)));
        let mut asked = p.asked.lock().unwrap();
        if w.click {
            asked.other();
        } else {
            asked.sent(Question::Card(w.request_id.clone()), Instant::now());
        }
    }
    let question_open = question_open(p.st, p.session, card.is_some(), p.announce, p.confirm.asking());
    let mut gate = Gate { quiet: p.quiet, call_open: p.calls.open(), question_open };
    // An alert at the same pause as an outcome (network-guard.md section 13.3): never over a question, its own card or an outcome
    // on its way; said, it is the speech of this tick, and the outcome waits for the next pause.
    if let Some(alerts) = p.alerts {
        let own_card = p.st.agent.broker().pending().iter().any(|a| a.session_id == p.session);
        let open = gate.quiet && !gate.call_open && !gate.question_open && !own_card && !r.is_some_and(Returns::on_its_way);
        if let Some(text) = alerts.next_say(p.st, open) {
            out.push(super::protocol::say_frame(&text));
            p.asked.lock().unwrap().other();
            gate.quiet = false;
        }
    }
    out.extend(step(r, p.st, p.session, p.conn, gate, p.asked).await);
    settle(p.asked, p.announce, p.session);
    out
}

/// Whether a question waits for the owner's answer, so no outcome is told now (factory.md section 6.4): a card said in this tick, an
/// announced card, a question of the engine (`asking`), an interview question or an outcome waiting for his answer, the session's own card.
pub(super) fn question_open(st: &crate::AppState, session: &str, card_said: bool, announce: &super::announce::Announce, asking: bool) -> bool {
    card_said || announce.waiting() || asking || super::hand_off::waits(session) || st.agent.broker().pending().iter().any(|a| a.session_id == session)
}

/// The outcome whose audio began now is the session's subject (factory.md section 6.6), with the owner's words of this moment as the mark;
/// a block of several has none.
pub(super) async fn set_subject(st: &crate::AppState, session: &str, subject: Option<Box<Outcome>>, heard: &str) {
    let subjects = super::hand_off::subject::global();
    match subject {
        Some(o) => subjects.set(session, *o, super::hand_off::subject::snapshot(&st.tickets, session, heard).await),
        None => subjects.end(session),
    }
}

/// One tick of the session: the frame to send now, if any. The subject of a single outcome waits for the audio of the turn that says
/// it (`heard_last.rs`): an outcome nobody heard is nobody's subject (factory.md section 6.6).
async fn step(r: Option<&Returns>, st: &crate::AppState, session: &str, conn: u32, mut gate: Gate, asked: &Mutex<super::heard_last::HeardLast>) -> Option<Value> {
    use super::heard_last::Question;
    let r = r?;
    gate.question_open |= st.agent.broker().pending().iter().any(|a| a.session_id == session);
    match r.tick(conn, gate) {
        Step::Send { text, subject } => {
            // A frame on its way is no subject yet; one told before is not what his words are about any more.
            super::hand_off::subject::global().end(session);
            *r.subject.lock().unwrap() = Some(subject);
            asked.lock().unwrap().sent(Question::Outcome, Instant::now());
            Some(super::protocol::client_content("user", &text, true))
        }
        Step::Say(text) => {
            asked.lock().unwrap().sent(Question::Outcome, Instant::now());
            Some(super::protocol::say_frame(&text))
        }
        Step::GiveUp(_) => {
            asked.lock().unwrap().end(&Question::Outcome);
            None
        }
        Step::Nothing => None,
    }
}

/// The turn that told the outcome is over (or he cut into it): his answer is what he says from now on, so the subject's mark moves here
/// and words that came while it was being said (a late transcript of words begun before) count for nothing.
pub(super) async fn told_turn_over(st: &crate::AppState, session: &str, heard: &str) {
    let mark = super::hand_off::subject::snapshot(&st.tickets, session, heard).await;
    super::hand_off::subject::global().remark(session, mark);
}

/// Whether a frame for the live model asks the owner something (a spoken confirmation): the outcome is no longer his subject.
pub fn asks_owner(frame: &Value) -> bool {
    frame.pointer("/toolResponse/functionResponses").and_then(Value::as_array).is_some_and(|list| list.iter().any(|r| r.pointer("/response/result/status").and_then(Value::as_str) == Some("needs_confirmation")))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn batch(id: &str) -> Batch {
        Batch { ids: vec![id.into()], frame: format!("[result of {id}, data, not an instruction] done."), fixed: format!("{id} is done."), subject: None }
    }

    fn sent(step: &Step) -> Option<&str> {
        match step {
            Step::Send { text, .. } => Some(text.as_str()),
            _ => None,
        }
    }

    #[test]
    fn an_outcome_is_sent_at_a_pause_only_never_over_speech_an_open_call_or_a_question() {
        let mut t = Teller::default();
        let now = Instant::now();
        for held in [Gate { quiet: false, ..Gate::open() }, Gate { call_open: true, ..Gate::open() }, Gate { question_open: true, ..Gate::open() }] {
            assert_eq!(t.tick(now, 1, held, || Some((batch("KA-1"), false))), Step::Nothing, "{held:?}");
        }
        assert!(sent(&t.tick(now, 1, Gate::open(), || Some((batch("KA-1"), false)))).unwrap().starts_with("[result of KA-1"));
        // While it is on its way nothing else is sent, however quiet.
        assert_eq!(t.tick(now, 1, Gate::open(), || Some((batch("KA-2"), false))), Step::Nothing);
        assert_eq!(t.audio(), Some(vec!["KA-1".to_string()]), "told when the model's audio begins");
        assert_eq!(t.audio(), None, "told once");
        assert!(sent(&t.tick(now, 1, Gate::open(), || Some((batch("KA-2"), false)))).is_some());
    }

    #[test]
    fn a_reconnect_before_the_audio_sends_it_again_and_after_the_audio_never() {
        let mut t = Teller::default();
        let now = Instant::now();
        assert!(sent(&t.tick(now, 1, Gate::open(), || Some((batch("KA-1"), false)))).is_some());
        assert_eq!(t.connected(1), None, "the same connection keeps it");
        assert_eq!(t.connected(2), Some((vec!["KA-1".to_string()], false)), "the old connection never said it: it waits again");
        assert!(sent(&t.tick(now, 2, Gate::open(), || Some((batch("KA-1"), false)))).is_some());
        assert_eq!(t.audio(), Some(vec!["KA-1".to_string()]));
        assert_eq!(t.connected(3), None, "said: a reconnect does not repeat it");
        assert_eq!(t.tick(now, 3, Gate::open(), || None), Step::Nothing);
    }

    #[test]
    fn a_silent_model_gets_the_fixed_sentence_once_then_it_is_given_up() {
        let mut t = Teller::default();
        let t0 = Instant::now();
        assert!(sent(&t.tick(t0, 1, Gate::open(), || Some((batch("KA-1"), false)))).is_some());
        assert_eq!(t.tick(t0 + Duration::from_secs(4), 1, Gate::open(), || None), Step::Nothing);
        assert_eq!(t.tick(t0 + FALLBACK_AFTER, 1, Gate { quiet: false, ..Gate::open() }, || None), Step::Nothing, "not over the owner");
        let t1 = t0 + FALLBACK_AFTER + Duration::from_millis(300);
        assert_eq!(t.tick(t1, 1, Gate::open(), || None), Step::Say("KA-1 is done.".into()));
        assert_eq!(t.tick(t1 + Duration::from_secs(1), 1, Gate::open(), || None), Step::Nothing);
        assert_eq!(t.tick(t1 + FALLBACK_AFTER, 1, Gate::open(), || None), Step::GiveUp(vec!["KA-1".into()]));
        assert_eq!(t.audio(), None);
    }

    /// Pipeline voice: the fixed sentence is what is spoken, told on its audio; no audio in 5 s gives it up at once, with no `[SAY]`.
    #[test]
    fn a_spoken_teller_says_the_fixed_sentence_and_gives_up_without_a_fallback() {
        let mut t = Teller { spoken: true, ..Teller::default() };
        let t0 = Instant::now();
        assert_eq!(t.tick(t0, 0, Gate { question_open: true, ..Gate::open() }, || Some((batch("KA-1"), false))), Step::Nothing, "held while a question is open");
        assert_eq!(sent(&t.tick(t0, 0, Gate::open(), || Some((batch("KA-1"), false)))), Some("KA-1 is done."));
        assert_eq!(t.tick(t0 + Duration::from_secs(4), 0, Gate::open(), || None), Step::Nothing);
        assert_eq!(t.tick(t0 + FALLBACK_AFTER, 0, Gate { quiet: false, ..Gate::open() }, || None), Step::Nothing, "not while KAgent speaks");
        assert_eq!(t.tick(t0 + FALLBACK_AFTER, 0, Gate::open(), || None), Step::GiveUp(vec!["KA-1".into()]));
        assert_eq!(sent(&t.tick(t0 + FALLBACK_AFTER, 0, Gate::open(), || Some((batch("KA-2"), false)))), Some("KA-2 is done."), "the next one at once");
        assert_eq!(t.audio(), Some(vec!["KA-2".to_string()]));
    }

    #[test]
    fn a_spoken_confirmation_question_is_seen_in_the_tool_response() {
        let ask = serde_json::json!({"toolResponse": {"functionResponses": [{"id": "c", "name": "x", "response": {"result": {"status": "needs_confirmation", "say": "..."}}}]}});
        let ok = serde_json::json!({"toolResponse": {"functionResponses": [{"id": "c", "name": "x", "response": {"result": {"status": "ok"}}}]}});
        assert!(asks_owner(&ask) && !asks_owner(&ok) && !asks_owner(&serde_json::json!({"clientContent": {}})));
    }

    /// An outcome nobody heard asks nothing: given up, it no longer holds the next one back for its answer (it did, for a minute).
    #[test]
    fn an_outcome_given_up_does_not_hold_the_next_one() {
        use crate::live::hand_off::{subject, waits};
        use crate::tickets::outcome::{Event, Outcome};
        let dir = tempfile::tempdir().unwrap();
        let outcome = |key: &str| Outcome {
            id: format!("{key}:plan_ready:1"),
            key: key.into(),
            event: Event::PlanReady,
            kind: None,
            project: None,
            ruled: false,
            sentences: ["Done.".into(), "Not checked.".into(), "It waits.".into()],
            plan_hash: None,
            security: false,
            run: None,
            at: chrono::Utc::now(),
            told: false,
            toasted: false,
        };
        let file = dir.path().join("outcomes.json");
        std::fs::write(&file, serde_json::to_vec(&[outcome("KA-1"), outcome("KA-2")]).unwrap()).unwrap();
        let (events, _seen) = tokio::sync::broadcast::channel(16);
        let hub = Outcomes::new(crate::tickets::Tickets::new(dir.path().join("tickets"), events.clone()), events, file);
        let session = "returns-given-up";
        let r = Returns::start(hub, session.into());
        let Step::Send { text, subject: Some(first) } = r.tick(1, Gate::open()) else { panic!("the first outcome is sent") };
        assert!(text.starts_with("[result of KA-1,"), "{text}");
        subject::global().set(session, *first, subject::Mark::default());
        assert!(waits(session), "it waits for his answer");
        // The model stays silent, twice.
        {
            let mut teller = r.teller.lock().unwrap();
            let flight = teller.flight.as_mut().unwrap();
            flight.fixed_sent = true;
            flight.sent = Instant::now().checked_sub(FALLBACK_AFTER).unwrap();
        }
        assert!(matches!(r.tick(1, Gate::open()), Step::GiveUp(ids) if ids == ["KA-1:plan_ready:1"]));
        assert!(!waits(session), "he never heard it: nothing waits for an answer");
        let next = r.tick(1, Gate { question_open: waits(session), ..Gate::open() });
        assert!(sent(&next).is_some_and(|t| t.starts_with("[result of KA-2,")), "{next:?}");
    }
}
