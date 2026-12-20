//! Which question the owner's words answer in live voice (voice.md section 12, amendment 2026-12-16 "heard last"): the rule of pipeline
//! voice (`pipeline/asked.rs`) with what the Gemini Live protocol tells the daemon. A card of another origin or an outcome is answerable
//! only once the model's turn that says it has begun its audio and that turn has ended (not cut: he did not hear a question he cut off),
//! and the page has played it to its end or a second has passed: his next utterance answers it, and only the question said last. A
//! newer question or a newer turn of the model ends it (a card is said again later).
//!
//! What the protocol gives (protocol.rs `translate`): the model's audio, `turnComplete`, `interrupted`, and the transcripts with no time
//! and no utterance on them. So the safe side is taken where it is silent: words that arrive before the question's audio or while its
//! turn is still being said count for nothing (they may be a late transcript of words begun earlier), and a frame sent while a turn of
//! the model is still open is said only by the audio after that turn's end. Pure over its inputs, so every rule has a test.

use std::sync::Mutex;
use std::time::{Duration, Instant};

use super::announce::Announce;

/// The turn that says a card gave no audio in this long: the card was not heard and is said again later.
pub const SAY_WAIT: Duration = super::returns::FALLBACK_AFTER;

/// After the turn's end his words may still be a late transcript of words he began over the question, for about this long: unless the
/// page reported that it played the turn's audio to its end, words this soon lose the question like words before its audio.
pub const LATE_WORDS: Duration = Duration::from_secs(1);

/// A question the daemon put to the owner through the live model.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Question {
    /// The card of another origin with this id (`announce.rs`).
    Card(String),
    /// The outcome on its way, or told (`returns.rs`).
    Outcome,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    /// Its frame is sent, no audio of the turn that says it yet. `after_turn`: a turn of the model was open when it was sent, so the
    /// audio that follows may be that turn's tail: the end of that turn must come first.
    Sent { after_turn: bool, at: Instant },
    /// The turn that says it began its audio and goes on: words heard now count for nothing.
    Saying,
    /// The turn ended (`at`): his next utterance answers it. `spoke`: his words were heard since.
    Open { spoke: bool, at: Instant },
}

#[derive(Debug, Default)]
pub struct HeardLast {
    /// Audio of the model came since the last `turnComplete` or `interrupted`.
    in_turn: bool,
    asking: Option<(Question, Phase)>,
    /// The question that stopped being answerable before he answered it, for the session to act on once.
    lost: Option<Question>,
    /// An outcome's frame went out and the turn that says it has not begun (`true`: a turn was open then, its end comes first). It is
    /// told by that turn's audio even when it is no longer the question (the model says it anyway; `returns.rs` must not say it again).
    outcome_flight: Option<bool>,
    /// Audio messages sent to the page, and the most of them the page reported played to their end (`{"type": "playback"}`).
    chunks: u64,
    played: u64,
}

/// What the start of a turn's audio did.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Began {
    /// The turn that says this question began (an outcome is made his subject now).
    pub question: Option<Question>,
    /// The turn after an outcome's frame began: the outcome is told, whatever became of its question.
    pub told: bool,
}

impl HeardLast {
    /// The frame that asks `question` is sent now: from now on it is the only question; the one before it is lost (said again later).
    pub fn sent(&mut self, question: Question, now: Instant) {
        if self.asking.as_ref().is_some_and(|(q, _)| *q != question) {
            self.lose();
        }
        if question == Question::Outcome {
            self.outcome_flight = Some(self.in_turn);
        }
        self.asking = Some((question, Phase::Sent { after_turn: self.in_turn, at: now }));
    }

    /// Something else asks the owner now (a spoken confirmation, an alert): the question before it is lost.
    pub fn other(&mut self) {
        self.lose();
    }

    fn lose(&mut self) {
        if let Some((q, _)) = self.asking.take() {
            self.lost = Some(q);
        }
    }

    /// Audio of the model arrived (one message, sent on to the page).
    pub fn audio(&mut self) -> Began {
        let new_turn = !self.in_turn;
        self.in_turn = true;
        self.chunks += 1;
        let told = new_turn && self.outcome_flight == Some(false);
        if told {
            self.outcome_flight = None;
        }
        Began { question: self.said(new_turn), told }
    }

    fn said(&mut self, new_turn: bool) -> Option<Question> {
        let (q, phase) = self.asking.clone()?;
        match phase {
            Phase::Sent { after_turn: false, .. } if new_turn => {
                self.asking = Some((q.clone(), Phase::Saying));
                Some(q)
            }
            // A newer turn of the model: the question before it is no longer what his words answer. An outcome he already spoke about is
            // left to its subject (`hand_off::subject`: the reply about it is a turn of the same subject).
            Phase::Open { spoke, .. } if new_turn => {
                if q == Question::Outcome && spoke {
                    self.asking = None;
                } else {
                    self.lose();
                }
                None
            }
            _ => None,
        }
    }

    /// A turn of the model ended (`turnComplete`, `cut` false) or was cut (`interrupted`, `cut` true). `Some`: the turn that said this
    /// question is over now, so his next utterance answers it. A question he cut off while it was being said was not heard: it is lost,
    /// and a "yes" he said over it answers nothing.
    pub fn boundary(&mut self, cut: bool, now: Instant) -> Option<Question> {
        self.in_turn = false;
        match self.outcome_flight {
            Some(true) => self.outcome_flight = Some(false),
            Some(false) => self.outcome_flight = None,
            None => {}
        }
        let (q, phase) = self.asking.clone()?;
        match phase {
            Phase::Sent { after_turn: true, at } => {
                self.asking = Some((q, Phase::Sent { after_turn: false, at }));
                None
            }
            // The turn after the frame ended with no audio (the model stayed silent, or he cut it before it began): not heard.
            Phase::Sent { after_turn: false, .. } => {
                self.lose();
                None
            }
            Phase::Saying if cut => {
                self.lose();
                None
            }
            Phase::Saying => {
                self.asking = Some((q.clone(), Phase::Open { spoke: false, at: now }));
                Some(q)
            }
            Phase::Open { .. } => None,
        }
    }

    /// His words arrived (typed, or a transcript with a word in it). Before the question's audio they are no answer and it was not heard
    /// over them: it is lost. The same within `LATE_WORDS` of the turn's end, before the page reported that all it got was played: they
    /// may be a late transcript of words begun over it.
    pub fn words(&mut self, now: Instant) {
        let played = self.played >= self.chunks;
        match self.asking.as_mut() {
            Some((_, Phase::Sent { .. })) => self.lose(),
            Some((_, Phase::Open { spoke: false, at })) if !played && now.duration_since(*at) < LATE_WORDS => self.lose(),
            Some((_, Phase::Open { spoke, .. })) => *spoke = true,
            _ => {}
        }
    }

    /// The page reported that it played audio message `chunk` (it counts them from its start) and all before it to their end.
    pub fn played(&mut self, chunk: u64) {
        self.played = self.played.max(chunk);
    }

    /// The page reported that it played every audio message it got to its end.
    pub fn all_played(&self) -> bool {
        self.played >= self.chunks
    }

    /// The question his words answer now.
    pub fn answers(&self) -> Option<&Question> {
        match &self.asking {
            Some((q, Phase::Open { .. })) => Some(q),
            _ => None,
        }
    }

    /// The question asked last, whatever its phase.
    pub fn current(&self) -> Option<&Question> {
        self.asking.as_ref().map(|(q, _)| q)
    }

    /// It was answered, or ended where it is kept (the card left the queue, the outcome was given up): nothing is lost.
    pub fn end(&mut self, question: &Question) {
        if self.current() == Some(question) {
            self.asking = None;
        }
    }

    /// A new upstream connection: no turn is open; a question not open yet is lost with the old connection (its frame may be too).
    pub fn connected(&mut self) {
        self.in_turn = false;
        // An outcome's frame on the old connection is sent again on the new one (`returns.rs`), or was said.
        self.outcome_flight = None;
        if !matches!(self.asking, Some((_, Phase::Open { .. }))) {
            self.lose();
        }
    }

    /// A card whose turn gave no audio within `SAY_WAIT` was not heard. (An outcome has its own fallback in `returns.rs`.)
    pub fn tick(&mut self, now: Instant) {
        if let Some((Question::Card(_), Phase::Sent { at, .. })) = &self.asking {
            if now.duration_since(*at) >= SAY_WAIT {
                self.lose();
            }
        }
    }

    pub fn take_lost(&mut self) -> Option<Question> {
        self.lost.take()
    }
}

/// After every change: a card that lost its place is put back (said again later, at most three times), an outcome that lost it is no
/// longer his subject, and the one card his words may answer (`announce::announced`, read by `approve::pending`) is the open one.
pub fn settle(asked: &Mutex<HeardLast>, announce: &Announce, session: &str) {
    let mut a = asked.lock().unwrap();
    match a.take_lost() {
        Some(Question::Card(id)) => announce.put_back(&id),
        Some(Question::Outcome) => super::hand_off::subject::global().end(session),
        None => {}
    }
    // A card the queue let go of (answered on the screen, or 60 s without an answer) is no question any more.
    if let Some(Question::Card(id)) = a.current().cloned() {
        if announce.current().as_deref() != Some(id.as_str()) {
            a.end(&Question::Card(id));
        }
    }
    let open = match a.answers() {
        Some(Question::Card(id)) => Some(id.as_str()),
        _ => None,
    };
    announce.hold_open(open);
}

#[cfg(test)]
mod tests;
