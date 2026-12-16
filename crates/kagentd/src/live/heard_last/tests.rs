use super::*;

fn card() -> Question {
    Question::Card("r1".into())
}

/// Words well after the turn's end: no late transcript.
fn later() -> Instant {
    Instant::now() + LATE_WORDS
}

/// Fault 1: a card was answerable as soon as its frame was sent, before any audio of the model.
#[test]
fn a_card_is_answerable_only_after_the_turn_that_says_it() {
    let t = Instant::now();
    let mut a = HeardLast::default();
    a.sent(card(), t);
    assert_eq!(a.answers(), None, "sent, not said");
    assert_eq!(a.audio().question, Some(card()), "the turn that says it began");
    assert_eq!(a.answers(), None, "words while it is being said are no answer");
    a.words(later());
    assert_eq!(a.boundary(false, Instant::now()), Some(card()));
    assert_eq!(a.answers(), Some(&card()), "his next utterance answers it");
    a.end(&card());
    assert_eq!((a.answers().cloned(), a.take_lost()), (None, None), "answered: nothing lost");
}

/// Words before its audio (his own or a late transcript): it was not heard over them, and is said again.
#[test]
fn words_before_the_audio_lose_the_question() {
    let mut a = HeardLast::default();
    a.sent(card(), Instant::now());
    a.words(later());
    assert_eq!(a.audio().question, None, "the audio after it says nothing that counts");
    assert_eq!(a.answers(), None);
    assert_eq!(a.take_lost(), Some(card()));
}

/// Fault 3: the frame went out while a reply of the model was still open: the audio that follows is that reply's tail.
#[test]
fn a_frame_sent_during_a_turn_counts_only_the_audio_after_that_turns_end() {
    let mut a = HeardLast::default();
    assert_eq!(a.audio().question, None, "an earlier reply");
    a.sent(Question::Outcome, Instant::now());
    assert_eq!(a.audio().question, None, "the tail of the earlier reply");
    assert_eq!(a.boundary(false, Instant::now()), None, "the earlier reply ended");
    assert_eq!(a.audio().question, Some(Question::Outcome), "the turn that says it");
    assert_eq!(a.boundary(false, Instant::now()), Some(Question::Outcome));
}

/// Fault 2: a newer turn or question ends the card; an outcome he spoke about is left to its subject.
#[test]
fn a_newer_turn_or_question_ends_the_question() {
    let t = Instant::now();
    let mut a = HeardLast::default();
    a.sent(card(), t);
    a.audio();
    a.boundary(false, Instant::now());
    a.audio();
    assert_eq!((a.answers().cloned(), a.take_lost()), (None, Some(card())), "a newer turn of the model");
    a.sent(card(), t);
    a.audio();
    a.boundary(false, Instant::now());
    a.sent(Question::Outcome, t);
    assert_eq!(a.take_lost(), Some(card()), "a newer question");
    a.audio();
    a.boundary(false, Instant::now());
    a.words(later());
    a.audio();
    assert_eq!((a.current().cloned(), a.take_lost()), (None, None), "the reply about the outcome is its subject's");
    a.boundary(false, Instant::now());
    a.sent(Question::Outcome, t);
    a.audio();
    a.boundary(false, Instant::now());
    a.other();
    assert_eq!(a.take_lost(), Some(Question::Outcome), "a spoken confirmation is a newer question");
}

/// A turn with no audio, a reconnect before the audio, and no audio within `SAY_WAIT`: not heard.
#[test]
fn a_question_never_said_is_lost() {
    let t = Instant::now();
    let mut a = HeardLast::default();
    a.sent(card(), t);
    a.boundary(false, Instant::now());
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
    a.boundary(false, Instant::now());
    a.connected();
    assert_eq!(a.answers(), Some(&card()));
}

/// Review 2026-12-16, MUST 1: he cut into the card while it was being said, so his "yes" over it answered a question he had not heard.
/// A card or an outcome cut off before its turn ended is lost (a card is said again), not opened.
#[test]
fn a_question_he_cut_off_while_it_was_said_is_lost() {
    let t = Instant::now();
    let mut a = HeardLast::default();
    a.sent(card(), t);
    assert_eq!(a.audio().question, Some(card()));
    assert_eq!(a.boundary(true, t), None, "cut off: not heard");
    assert_eq!((a.answers().cloned(), a.take_lost()), (None, Some(card())));
    a.sent(Question::Outcome, t);
    a.audio();
    assert_eq!(a.boundary(true, t), None);
    assert_eq!(a.take_lost(), Some(Question::Outcome), "an outcome cut off takes no words");
    // A frame sent during a reply he then cut: the reply's end, not the question's.
    a.audio();
    a.sent(card(), t);
    assert_eq!(a.boundary(true, t), None);
    assert_eq!(a.audio().question, Some(card()), "the turn after the cut says it");
}

/// SHOULD 2: words within `LATE_WORDS` of the turn's end may be a late transcript; once the page reported its playback's end, a quick
/// answer counts at once.
#[test]
fn words_right_after_the_turn_count_only_once_the_page_played_it() {
    let t = Instant::now();
    let soon = t + LATE_WORDS - Duration::from_millis(1);
    let mut a = HeardLast::default();
    a.sent(card(), t);
    a.audio();
    a.audio();
    a.boundary(false, t);
    a.words(soon);
    assert_eq!((a.answers().cloned(), a.take_lost()), (None, Some(card())), "may be a late transcript");
    a.sent(card(), t);
    a.audio();
    a.boundary(false, t);
    a.words(t + LATE_WORDS);
    assert_eq!(a.answers(), Some(&card()), "a second after the turn's end");
    a.end(&card());
    a.sent(card(), t);
    a.audio();
    a.boundary(false, t);
    a.played(4);
    a.words(soon);
    assert_eq!(a.answers(), Some(&card()), "the page played it all: a quick answer counts");
    a.end(&card());
    a.sent(card(), t);
    a.audio();
    a.boundary(false, t);
    a.played(4);
    a.words(soon);
    assert_eq!(a.take_lost(), Some(card()), "a report of earlier audio is not the end of this turn's");
}

/// SHOULD 3: an outcome that lost its place before its turn began is still told by that turn's audio, so it is not said twice.
#[test]
fn an_outcome_that_lost_its_place_is_told_by_its_turn() {
    let t = Instant::now();
    let mut a = HeardLast::default();
    a.sent(Question::Outcome, t);
    a.words(t);
    assert_eq!(a.take_lost(), Some(Question::Outcome));
    assert_eq!(a.audio(), Began { question: None, told: true }, "the model says it anyway");
    assert!(!a.audio().told, "once");
    a.boundary(false, t);
    // During a reply: only the turn after that reply's end tells it.
    a.audio();
    a.sent(Question::Outcome, t);
    a.other();
    assert!(!a.audio().told, "the reply's tail");
    a.boundary(false, t);
    assert!(a.audio().told);
    // A turn with no audio after the frame: nothing in flight any more.
    a.boundary(false, t);
    a.sent(Question::Outcome, t);
    a.boundary(false, t);
    assert!(!a.audio().told);
}
