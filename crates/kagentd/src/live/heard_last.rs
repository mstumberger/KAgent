//! Which question the owner's words answer in live voice (voice.md section 12, amendment 2026-12-16 "heard last"): the rule of pipeline
//! voice (`pipeline/asked.rs`) with what the Gemini Live protocol tells the daemon. A card of another origin or an outcome is answerable
//! only once the model's turn that says it has begun its audio and that turn has ended (or he cut into it): his next utterance answers
//! it, and only the question said last. A newer question or a newer turn of the model ends it (a card is said again later).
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
    /// The turn ended, or he cut into it: his next utterance answers it. `spoke`: his words were heard since.
    Open { spoke: bool },
}

#[derive(Debug, Default)]
pub struct HeardLast {
    /// Audio of the model came since the last `turnComplete` or `interrupted`.
    in_turn: bool,
    asking: Option<(Question, Phase)>,
    /// The question that stopped being answerable before he answered it, for the session to act on once.
    lost: Option<Question>,
}

impl HeardLast {
    /// The frame that asks `question` is sent now: from now on it is the only question; the one before it is lost (said again later).
    pub fn sent(&mut self, question: Question, now: Instant) {
        if self.asking.as_ref().is_some_and(|(q, _)| *q != question) {
            self.lose();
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

    /// Audio of the model arrived. `Some`: the turn that says this question began with it (an outcome is told now).
    pub fn audio(&mut self) -> Option<Question> {
        let new_turn = !self.in_turn;
        self.in_turn = true;
        let (q, phase) = self.asking.clone()?;
        match phase {
            Phase::Sent { after_turn: false, .. } if new_turn => {
                self.asking = Some((q.clone(), Phase::Saying));
                Some(q)
            }
            // A newer turn of the model: the question before it is no longer what his words answer. An outcome he already spoke about is
            // left to its subject (`hand_off::subject`: the reply about it is a turn of the same subject).
            Phase::Open { spoke } if new_turn => {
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

    /// A turn of the model ended (`turnComplete`) or was cut (`interrupted`). `Some`: the turn that said this question is over now, so his
    /// next utterance answers it.
    pub fn boundary(&mut self) -> Option<Question> {
        self.in_turn = false;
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
            Phase::Saying => {
                self.asking = Some((q.clone(), Phase::Open { spoke: false }));
                Some(q)
            }
            Phase::Open { .. } => None,
        }
    }

    /// His words arrived (typed, or a transcript with a word in it). Before the question's audio they are no answer and it was not heard
    /// over them: it is lost.
    pub fn words(&mut self) {
        match self.asking.as_mut() {
            Some((_, Phase::Sent { .. })) => self.lose(),
            Some((_, Phase::Open { spoke })) => *spoke = true,
            _ => {}
        }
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
mod tests {
    use super::*;

    fn card() -> Question {
        Question::Card("r1".into())
    }

    /// Fault 1: a card was answerable as soon as its frame was sent, before any audio of the model.
    #[test]
    fn a_card_is_answerable_only_after_the_turn_that_says_it() {
        let t = Instant::now();
        let mut a = HeardLast::default();
        a.sent(card(), t);
        assert_eq!(a.answers(), None, "sent, not said");
        assert_eq!(a.audio(), Some(card()), "the turn that says it began");
        assert_eq!(a.answers(), None, "words while it is being said are no answer");
        a.words();
        assert_eq!(a.boundary(), Some(card()));
        assert_eq!(a.answers(), Some(&card()), "his next utterance answers it");
        a.end(&card());
        assert_eq!((a.answers().cloned(), a.take_lost()), (None, None), "answered: nothing lost");
    }

    /// Words before its audio (his own or a late transcript): it was not heard over them, and is said again.
    #[test]
    fn words_before_the_audio_lose_the_question() {
        let mut a = HeardLast::default();
        a.sent(card(), Instant::now());
        a.words();
        assert_eq!(a.audio(), None, "the audio after it says nothing that counts");
        assert_eq!(a.answers(), None);
        assert_eq!(a.take_lost(), Some(card()));
    }

    /// Fault 3: the frame went out while a reply of the model was still open: the audio that follows is that reply's tail.
    #[test]
    fn a_frame_sent_during_a_turn_counts_only_the_audio_after_that_turns_end() {
        let mut a = HeardLast::default();
        assert_eq!(a.audio(), None, "an earlier reply");
        a.sent(Question::Outcome, Instant::now());
        assert_eq!(a.audio(), None, "the tail of the earlier reply");
        assert_eq!(a.boundary(), None, "the earlier reply ended");
        assert_eq!(a.audio(), Some(Question::Outcome), "the turn that says it");
        assert_eq!(a.boundary(), Some(Question::Outcome));
    }

    /// Fault 2: a newer turn or question ends the card; an outcome he spoke about is left to its subject.
    #[test]
    fn a_newer_turn_or_question_ends_the_question() {
        let t = Instant::now();
        let mut a = HeardLast::default();
        a.sent(card(), t);
        a.audio();
        a.boundary();
        a.audio();
        assert_eq!((a.answers().cloned(), a.take_lost()), (None, Some(card())), "a newer turn of the model");
        a.sent(card(), t);
        a.audio();
        a.boundary();
        a.sent(Question::Outcome, t);
        assert_eq!(a.take_lost(), Some(card()), "a newer question");
        a.audio();
        a.boundary();
        a.words();
        a.audio();
        assert_eq!((a.current().cloned(), a.take_lost()), (None, None), "the reply about the outcome is its subject's");
        a.boundary();
        a.sent(Question::Outcome, t);
        a.audio();
        a.boundary();
        a.other();
        assert_eq!(a.take_lost(), Some(Question::Outcome), "a spoken confirmation is a newer question");
    }

    /// A turn with no audio, a reconnect before the audio, and no audio within `SAY_WAIT`: not heard.
    #[test]
    fn a_question_never_said_is_lost() {
        let t = Instant::now();
        let mut a = HeardLast::default();
        a.sent(card(), t);
        a.boundary();
        assert_eq!(a.take_lost(), Some(card()), "the turn ended silent");
        a.sent(card(), t);
        a.connected();
        assert_eq!(a.take_lost(), Some(card()), "the frame may be lost with the old connection");
        a.sent(card(), t);
        a.tick(t + SAY_WAIT - Duration::from_millis(1));
        assert_eq!(a.take_lost(), None);
        a.tick(t + SAY_WAIT);
        assert_eq!(a.take_lost(), Some(card()));
        a.sent(Question::Outcome, t);
        a.tick(t + SAY_WAIT);
        assert_eq!(a.take_lost(), None, "an outcome has the fallback of returns.rs");
        // Open and heard: a reconnect keeps it.
        a.sent(card(), t);
        a.audio();
        a.boundary();
        a.connected();
        assert_eq!(a.answers(), Some(&card()));
    }
}
