//! Which question the owner's words answer in pipeline voice (voice.md section 15.7): only the question said last, and a spoken answer
//! only when he began to speak after that question's audio began to play. One place for cards of another origin and for outcomes. Any
//! newer speech of KAgent (a question of the gate, a card of the session's own, the Brain's words) ends the question as the thing his
//! words answer; so does a barge-in or a failure that cut it before it was played to its end. Typed text is not bound to the audio.
//! Pure over its inputs (`Ctl` feeds it), so every rule has a test.

use std::time::{Duration, Instant};

/// The start of a question's audio is the daemon's reckoning unless the page reported it: words he began less than this after the
/// reckoned start may have begun before the sound reached him (the page's buffer), and answer nothing.
pub const START_MARGIN: Duration = Duration::from_millis(300);

/// A question his next words may answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Question {
    /// The card of another origin with this id (announce.rs).
    Card(String),
    /// The outcome told last, or the reply to his words about it (`hand_off::subject`).
    Outcome,
}

/// Why a question stopped being the one his words answer before he answered it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lost {
    /// Something newer was said.
    Superseded,
    /// A barge-in or a stop cut it before it was played to its end.
    Interrupted,
    /// Text to speech failed, or gave no audio.
    Failed,
}

#[derive(Debug)]
struct Asking {
    question: Question,
    mark: u64,
    /// When its audio began to play, and until when it plays (`None` while its audio is still being sent).
    from: Option<Instant>,
    until: Option<Instant>,
    cut: Option<Lost>,
    /// The number of its first audio message, and whether the page reported that its playback began with it (`from` is measured then).
    first_chunk: u64,
    reported: bool,
}

#[derive(Debug, Default)]
pub struct Asked {
    last: Option<Asking>,
    /// The question that stopped being answerable, for the pause side to act on once (a card is said again later).
    lost: Option<(Question, Lost)>,
}

impl Asked {
    /// `question` is said now as the piece numbered `mark`: from now on it is the only one his words may answer.
    pub fn ask(&mut self, question: Question, mark: u64) {
        let same = self.last.as_ref().is_some_and(|a| a.question == question && a.cut.is_none());
        if !same {
            self.supersede();
        }
        self.last = Some(Asking { question, mark, from: None, until: None, cut: None, first_chunk: 0, reported: false });
    }

    /// Something else is said: the question before it is no longer answered.
    pub fn other(&mut self) {
        self.supersede();
        self.last = None;
    }

    fn supersede(&mut self) {
        if let Some(a) = self.last.take() {
            if a.cut.is_none() {
                self.lost = Some((a.question, Lost::Superseded));
            }
        }
    }

    /// The audio of piece `mark` begins to play at `from` (the daemon's reckoning of the page's playback), its first audio message
    /// numbered `first_chunk`.
    pub fn playing(&mut self, mark: u64, from: Instant, first_chunk: u64) {
        if let Some(a) = self.last.as_mut().filter(|a| a.mark == mark && a.cut.is_none()) {
            a.from = Some(from);
            a.first_chunk = first_chunk;
        }
    }

    /// The page reported that its playback began at `at` with audio message `chunk` after silence: when that is the first message of the
    /// question, its start is measured, not reckoned. A report earlier than the reckoned start is not this question's (the page cannot
    /// play audio before the daemon sent it): it is ignored.
    pub fn page_started(&mut self, chunk: u64, at: Instant) {
        let fits = |a: &&mut Asking| a.from.is_some_and(|from| at >= from) && a.first_chunk == chunk && a.cut.is_none() && !a.reported;
        if let Some(a) = self.last.as_mut().filter(fits) {
            a.from = Some(at);
            a.reported = true;
        }
    }

    /// Piece `mark` is still the question said last, not cut.
    pub fn still_asks(&self, mark: u64) -> bool {
        self.last.as_ref().is_some_and(|a| a.mark == mark && a.cut.is_none())
    }

    /// All of piece `mark`'s audio was sent: it plays until `until`.
    pub fn played_until(&mut self, mark: u64, until: Instant) {
        if let Some(a) = self.last.as_mut().filter(|a| a.mark == mark && a.cut.is_none()) {
            a.until = Some(until);
        }
    }

    /// Piece `mark` was dropped without audio: by a barge-in (`interrupted`) or a failure.
    pub fn dropped(&mut self, mark: u64, interrupted: bool) {
        if let Some(a) = self.last.as_ref().filter(|a| a.mark == mark) {
            if a.cut.is_none() {
                self.cut(if interrupted { Lost::Interrupted } else { Lost::Failed });
            }
        }
    }

    /// What plays stopped at `at` (a barge-in, a stop): a question not played to its end was not heard.
    pub fn interrupted(&mut self, at: Instant) {
        let unheard = self.last.as_ref().is_some_and(|a| a.cut.is_none() && (a.from.is_none() || a.until.is_none_or(|u| at < u)));
        if unheard {
            self.cut(Lost::Interrupted);
        }
    }

    fn cut(&mut self, why: Lost) {
        if let Some(a) = self.last.as_mut() {
            a.cut = Some(why);
            self.lost = Some((a.question.clone(), why));
        }
    }

    /// The question words answer: the one said last, not cut; spoken words (`began`: when he began to speak) only when he began after its
    /// audio began to play: at least `START_MARGIN` after the reckoned start, or at the start the page reported. Typed words (`None`)
    /// answer it as soon as it is asked.
    pub fn answers(&self, began: Option<Instant>) -> Option<&Question> {
        let a = self.last.as_ref().filter(|a| a.cut.is_none())?;
        let margin = if a.reported { Duration::ZERO } else { START_MARGIN };
        match began {
            None => Some(&a.question),
            Some(b) => a.from.filter(|from| b >= *from + margin).map(|_| &a.question),
        }
    }

    /// He answered it, or it was ended: his next words answer nothing.
    pub fn end(&mut self) {
        self.last = None;
    }

    /// The question that stopped being answerable since the last call, once.
    pub fn take_lost(&mut self) -> Option<(Question, Lost)> {
        self.lost.take()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn card() -> Question {
        Question::Card("r1".into())
    }

    fn ms(t: Instant, n: u64) -> Instant {
        t + Duration::from_millis(n)
    }

    /// Review fault 1: a card counted as said when its speech was queued, so a "yes" begun before its audio answered it.
    #[test]
    fn a_spoken_answer_counts_only_when_he_began_after_the_audio_began() {
        let t = Instant::now();
        let mut a = Asked::default();
        a.ask(card(), 1);
        assert_eq!(a.answers(Some(ms(t, 100))), None, "queued, not playing: no spoken answer");
        assert_eq!(a.answers(None), Some(&card()), "typed text answers it");
        a.playing(1, ms(t, 500), 1);
        assert_eq!(a.answers(Some(ms(t, 400))), None, "he began before the audio began");
        assert_eq!(a.answers(Some(ms(t, 800))), Some(&card()));
        a.played_until(1, ms(t, 3000));
        assert_eq!(a.answers(Some(ms(t, 3500))), Some(&card()));
        a.end();
        assert_eq!(a.answers(Some(ms(t, 3600))), None);
        assert_eq!(a.take_lost(), None, "answered, nothing lost");
    }

    /// Review fault 2: a newer question (a "Did you mean ...?", the Brain's words, a card of the session's own) ends the card.
    #[test]
    fn only_the_question_said_last_is_answered_and_a_newer_one_ends_the_older() {
        let t = Instant::now();
        let mut a = Asked::default();
        a.ask(card(), 1);
        a.playing(1, t, 1);
        a.played_until(1, ms(t, 2000));
        a.other();
        assert_eq!(a.answers(Some(ms(t, 3000))), None);
        assert_eq!(a.answers(None), None, "typed words do not answer it either");
        assert_eq!(a.take_lost(), Some((card(), Lost::Superseded)), "said again later");
        assert_eq!(a.take_lost(), None, "once");
        a.ask(card(), 2);
        a.ask(Question::Outcome, 3);
        assert_eq!(a.take_lost(), Some((card(), Lost::Superseded)));
        a.playing(3, ms(t, 4000), 1);
        assert_eq!(a.answers(Some(ms(t, 4300))), Some(&Question::Outcome));
        // The reply about the same outcome is the same question: nothing is lost.
        a.ask(Question::Outcome, 4);
        assert_eq!(a.take_lost(), None);
    }

    /// Review fault 3: an outcome cut off before it was heard took his next words.
    #[test]
    fn a_question_cut_before_its_end_or_before_its_audio_answers_nothing() {
        let t = Instant::now();
        let mut a = Asked::default();
        a.ask(Question::Outcome, 1);
        a.playing(1, t, 1);
        a.interrupted(ms(t, 800));
        assert_eq!(a.answers(Some(ms(t, 800))), None, "his barge-in is no answer to it");
        assert_eq!(a.take_lost(), Some((Question::Outcome, Lost::Interrupted)));
        a.ask(card(), 2);
        a.dropped(2, true);
        assert_eq!(a.answers(None), None, "dropped before its audio");
        assert_eq!(a.take_lost(), Some((card(), Lost::Interrupted)));
        a.ask(card(), 3);
        a.dropped(3, false);
        assert_eq!(a.take_lost(), Some((card(), Lost::Failed)));
        // Played to its end: a later interruption (of something else) does not take it away.
        a.ask(card(), 4);
        a.playing(4, t, 1);
        a.played_until(4, ms(t, 1000));
        a.interrupted(ms(t, 1500));
        assert_eq!(a.answers(Some(ms(t, 1600))), Some(&card()));
        a.interrupted(ms(t, 500));
        assert_eq!(a.answers(None), None, "cut while it played");
        // Marks of other pieces do not touch it.
        a.ask(card(), 5);
        a.playing(6, t, 1);
        a.dropped(6, true);
        assert_eq!(a.answers(None), Some(&card()));
    }

    /// Review item 7: the start of the audio is the daemon's reckoning; an utterance begun within `START_MARGIN` after it answers nothing,
    /// unless the page reported the start of that question's audio.
    #[test]
    fn a_reckoned_start_needs_a_margin_and_a_reported_one_does_not() {
        let t = Instant::now();
        let mut a = Asked::default();
        a.ask(card(), 1);
        a.playing(1, t, 7);
        assert_eq!(a.answers(Some(ms(t, 100))), None, "within the margin after the reckoned start");
        assert_eq!(a.answers(Some(ms(t, 299))), None);
        assert_eq!(a.answers(Some(ms(t, 300))), Some(&card()));
        a.page_started(6, ms(t, 50));
        assert_eq!(a.answers(Some(ms(t, 100))), None, "a report of another message measures nothing");
        a.page_started(7, ms(t, 50));
        assert_eq!(a.answers(Some(ms(t, 40))), None, "before the measured start");
        assert_eq!(a.answers(Some(ms(t, 50))), Some(&card()), "the measured start needs no margin");
        assert!(a.still_asks(1) && !a.still_asks(2));
        a.other();
        assert!(!a.still_asks(1));
    }

    /// Review 2026-12-16, SHOULD 4: the page cannot play audio before the daemon sent it, so a start reported before the reckoned one
    /// is not this question's.
    #[test]
    fn a_start_reported_before_the_reckoned_one_is_ignored() {
        let t = Instant::now();
        let mut a = Asked::default();
        a.ask(card(), 1);
        a.playing(1, ms(t, 500), 3);
        a.page_started(3, ms(t, 400));
        assert_eq!(a.answers(Some(ms(t, 450))), None, "the early report is ignored");
        assert_eq!(a.answers(Some(ms(t, 700))), None, "the reckoned start still needs its margin");
        a.page_started(3, ms(t, 520));
        assert_eq!(a.answers(Some(ms(t, 530))), Some(&card()), "a measured start");
    }
}
