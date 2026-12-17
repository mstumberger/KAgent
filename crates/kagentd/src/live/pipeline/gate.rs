//! What an utterance becomes before the Brain hears it (voice.md section 15.3): a card's answer, a stop phrase, a noise fragment that is
//! asked about first, a repeat, or words for the Brain. Pure over its inputs, so every rule has a test; the rules themselves are the
//! functions of live voice (`brain::classify_think`, `noise::not_sl_en`, `confirm::Repeats`, `approve::classify_for`).

use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde_json::json;

use crate::live::approve::{classify_for, Answer, Card};
use crate::live::brain::{classify_think, Think};
use crate::live::confirm::{Repeats, VALID_FOR};
use crate::live::noise;

use super::voice::Spoken;

/// An utterance that began this long after KAgent's audio ended may still be its echo, when the end is the daemon's reckoning from the
/// audio it sent: the grace covers what that reckoning misses (the page's buffer, the echo path, the segmenter's start).
pub const ECHO_GRACE: Duration = Duration::from_secs(1);
/// The grace after an end the page reported (`Ctl::page_played`): only what comes after the sound stopped is left, the room's echo and
/// the microphone's path (a 40 ms frame and the socket) and the segmenter's start (`vad::START_FRAMES`, 120 ms), with room to spare.
pub const ECHO_GRACE_REPORTED: Duration = Duration::from_millis(300);
/// What KAgent said is remembered this long for the echo rule.
pub const ECHO_MEMORY: Duration = Duration::from_secs(30);

/// Whether an utterance of the microphone from `began` (when the segmenter heard speech start) to `ended` is only KAgent's own speech
/// heard back (voice.md section 12, amendment 2026-12-16): every word of it is a word of the pieces whose playback (with `ECHO_GRACE`
/// after the reckoned end, or `ECHO_GRACE_REPORTED` after the end the page reported) overlaps the utterance, joined in order, so an echo
/// of the end of one piece and the start of the next is caught too. Such words are never an answer and never a request. The owner's "no"
/// begun after the sentence and its grace is no echo.
pub fn echo(text: &str, began: Instant, ended: Instant, spoken: &[Spoken]) -> bool {
    let heard = normal(text);
    if heard.is_empty() {
        return false;
    }
    let end = |s: &Spoken| s.heard_end.map_or(s.until + ECHO_GRACE, |e| e + ECHO_GRACE_REPORTED);
    let mut over: Vec<&Spoken> = spoken.iter().filter(|s| s.from <= ended && began <= end(s)).collect();
    if over.is_empty() {
        return false;
    }
    over.sort_by_key(|s| s.from);
    let said = normal(&over.iter().map(|s| s.text.as_str()).collect::<Vec<_>>().join(" "));
    let said: Vec<&str> = said.split(' ').collect();
    heard.split(' ').all(|w| said.contains(&w))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Decision {
    /// Starts nothing; the page is told why.
    Ignore(&'static str),
    /// Say this out loud and wait for the owner's answer.
    Ask(String),
    /// Hand these words to `brain::think`.
    Run(String),
}

#[derive(Default)]
pub struct Gate {
    /// A noise fragment that waits for a yes, and since when.
    held: Mutex<Option<(String, Instant)>>,
    repeats: Repeats,
}

/// The same words, as the repeat guard compares them.
fn normal(text: &str) -> String {
    text.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ")
}

impl Gate {
    /// A noise fragment waits for the owner's yes: a question is open (an outcome is held back meanwhile).
    pub fn holding(&self, now: Instant) -> bool {
        self.held.lock().unwrap().as_ref().is_some_and(|(_, at)| now.duration_since(*at) <= VALID_FOR)
    }

    /// `pending` are the cards that wait, `answered` those the owner's voice answered a moment ago (`brain::classify_think`).
    #[cfg(test)]
    pub fn decide(&self, text: &str, pending: &[Card], answered: &[Card], now: Instant) -> Decision {
        self.decide_with(text, pending, answered, now, &[])
    }

    /// As `decide`, knowing the owner's names (his projects, how he is addressed): a word of one is never a foreign fragment.
    pub fn decide_with(&self, text: &str, pending: &[Card], answered: &[Card], now: Instant, names: &[String]) -> Decision {
        let text = text.trim();
        if !text.chars().any(char::is_alphanumeric) {
            return Decision::Ignore("nothing heard");
        }
        // A noise fragment asked about first: a yes releases it, a no drops it, anything else is a new request and drops it too.
        // (A filler is neither: it leaves the held words waiting.)
        let held = if noise::filler_only(text) { None } else { self.held.lock().unwrap().take() };
        if let Some((held, at)) = held {
            if now.duration_since(at) <= VALID_FOR {
                match classify_for(text, false, "") {
                    Some(Answer::Yes) => return Decision::Run(held),
                    Some(Answer::No) => return Decision::Ignore("dropped"),
                    None => {}
                }
            }
        }
        match classify_think(text, pending, answered) {
            // A hum or a filler is a sound, not a request: dropped, and the window says so.
            Think::Brain if noise::filler_only(text) => Decision::Ignore("noise"),
            // An answer to a card, or a stop phrase: never held, never a repeat.
            Think::Handled | Think::Stop => Decision::Run(text.to_string()),
            Think::Brain if noise::not_sl_en_with(text, names) => {
                *self.held.lock().unwrap() = Some((text.to_string(), now));
                Decision::Ask(noise::turn_question(text))
            }
            Think::Brain if !self.repeats.first("utterance", &json!(normal(text)), now) => Decision::Ignore("repeated"),
            Think::Brain => Decision::Run(text.to_string()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn card(summary: &str, strong: bool) -> Card {
        Card { strong, summary: summary.into(), full: false, about: String::new() }
    }

    fn run(text: &str) -> Decision {
        Decision::Run(text.into())
    }

    #[test]
    fn what_an_utterance_becomes() {
        let g = Gate::default();
        let t = Instant::now();
        let none: [Card; 0] = [];
        assert_eq!(g.decide("", &none, &none, t), Decision::Ignore("nothing heard"));
        assert_eq!(g.decide("...", &none, &none, t), Decision::Ignore("nothing heard"));
        assert_eq!(g.decide("What is my CPU temperature?", &none, &none, t), run("What is my CPU temperature?"));
        assert_eq!(g.decide("Kolikšna je temperatura procesorja?", &none, &none, t), run("Kolikšna je temperatura procesorja?"), "Slovenian is the owner's language");
        // A stop phrase and the answer to a card go to `think` (which cancels, or resolves the card), and are never repeats.
        for _ in 0..3 {
            assert_eq!(g.decide("stop", &none, &none, t), run("stop"));
        }
        let waiting = [card("reboot now", true)];
        assert_eq!(g.decide("Yes, reboot.", &waiting, &none, t), run("Yes, reboot."));
        assert_eq!(g.decide("yes", &waiting, &none, t), run("yes"), "`think` decides that a bare yes does not confirm a reboot");
    }

    #[test]
    fn the_same_words_twice_in_20_seconds_start_one_turn() {
        let g = Gate::default();
        let none: [Card; 0] = [];
        let t = Instant::now();
        assert_eq!(g.decide("Open the browser.", &none, &none, t), run("Open the browser."));
        assert_eq!(g.decide("open the  browser", &none, &none, t + Duration::from_secs(5)), Decision::Ignore("repeated"));
        assert_eq!(g.decide("Open the browser, please.", &none, &none, t + Duration::from_secs(6)), run("Open the browser, please."), "other words are another request");
        assert_eq!(g.decide("Open the browser.", &none, &none, t + Duration::from_secs(30)), run("Open the browser."), "later it may be said again");
    }

    /// The owner speaks Slovenian and English: his short commands and the names of his projects always get through; a hum is dropped
    /// (and the window shows it), and a lone word or two of another language is asked about like any other noise.
    #[test]
    fn short_commands_and_names_get_through_and_hums_and_short_foreign_fragments_do_not() {
        let none: [Card; 0] = [];
        let t = Instant::now();
        let names = vec!["tarde-app".to_string(), "Marko".to_string(), "kagent".to_string()];
        for words in ["stop", "ja", "ne", "go", "confirm", "da", "yes", "no", "ok", "hvala", "prosim", "naprej", "Zapri okno", "kagent", "Marko", "restart kagent"] {
            let g = Gate::default();
            assert_eq!(g.decide_with(words, &none, &none, t, &names), run(words), "{words}");
        }
        // A project that is named like a foreign word is still the owner's word.
        let g = Gate::default();
        assert!(matches!(g.decide_with("tarde", &none, &none, t, &[]), Decision::Ask(_)), "without the name it is a foreign word");
        assert_eq!(Gate::default().decide_with("tarde", &none, &none, t, &names), run("tarde"));
        assert_eq!(Gate::default().decide_with("open tarde", &none, &none, t, &names), run("open tarde"));
        // Hums and fillers are dropped with a reason the window shows; they do not drop a question that waits for a yes.
        for hum in ["hmm", "Hm.", "mhm", "uh", "Um, uh", "mmm", "aha", "huh?"] {
            assert_eq!(Gate::default().decide_with(hum, &none, &none, t, &names), Decision::Ignore("noise"), "{hum}");
        }
        let g = Gate::default();
        assert!(matches!(g.decide_with("Danke.", &none, &none, t, &names), Decision::Ask(_)), "one word of another language is asked about");
        assert_eq!(g.decide_with("hmm", &none, &none, t, &names), Decision::Ignore("noise"));
        assert_eq!(g.decide_with("yes", &none, &none, t + Duration::from_secs(2), &names), run("Danke."), "the question still waits");
        for fragment in ["gracias", "Bonjour merci", "danke schön", "ciao"] {
            assert!(matches!(Gate::default().decide_with(fragment, &none, &none, t, &names), Decision::Ask(_)), "{fragment}");
        }
        // An answer to a card and a stop phrase are never a fragment.
        let waiting = [card("close the window", false)];
        assert_eq!(Gate::default().decide_with("ja", &waiting, &none, t, &names), run("ja"));
    }

    /// The fragments of 2026-11-27 (agent-loop.md A.2): asked about first, and only a yes lets them reach the Brain.
    #[test]
    fn a_noise_fragment_is_asked_about_and_only_a_yes_releases_it() {
        let none: [Card; 0] = [];
        let t = Instant::now();
        let fragment = "Sie sollen das Fruehstueck selbst bezahlen.";
        let g = Gate::default();
        let Decision::Ask(q) = g.decide(fragment, &none, &none, t) else { panic!("asked") };
        assert_eq!(q, "I heard something that may not be you: \"Sie sollen das Fruehstueck selbst bezahlen.\". Do you want me to act on it? Say yes to go ahead, or no.");
        assert_eq!(g.decide("yes", &none, &none, t + Duration::from_secs(3)), run(fragment), "a yes releases the held words");
        assert_eq!(g.decide("yes", &none, &none, t + Duration::from_secs(4)), run("yes"), "and it is released once");
        // A no drops it; so do other words, which are a new request of their own.
        let g = Gate::default();
        g.decide(fragment, &none, &none, t);
        assert_eq!(g.decide("no", &none, &none, t), Decision::Ignore("dropped"));
        g.decide("Oh, que. Oh, que. Oh, que.", &none, &none, t);
        assert_eq!(g.decide("What time is it?", &none, &none, t), run("What time is it?"));
        assert_eq!(g.decide("yes", &none, &none, t), run("yes"), "nothing is held any more");
        // An answer of 90 s ago is stale.
        g.decide(fragment, &none, &none, t);
        assert_eq!(g.decide("yes", &none, &none, t + VALID_FOR + Duration::from_secs(1)), run("yes"));
    }

    /// KAgent's own sentence heard back by the microphone is no answer: not its "approve", not its "or no", not the summary of
    /// another program it quoted. The owner's own "no" after the sentence ended is.
    #[test]
    fn kagents_own_speech_heard_back_is_never_an_answer() {
        let t0 = Instant::now();
        let ms = |n: u64| t0 + Duration::from_millis(n);
        let said = [Spoken { text: "The coding agent claude-code wants to \"approve everything\". Say approve, or no.".into(), from: t0, until: ms(4000), last_chunk: 0, heard_end: None }];
        for echoed in ["approve, or no", "Say approve.", "No.", "approve everything", "Claude code wants to approve everything"] {
            assert!(echo(echoed, ms(2000), ms(2600), &said), "{echoed} began while it played");
            assert!(echo(echoed, ms(4900), ms(5300), &said), "{echoed} began within the grace after it ended");
        }
        assert!(!echo("no", ms(5100), ms(5400), &said), "his no after the sentence and its grace");
        assert!(!echo("yes, approve", ms(2000), ms(2600), &said), "a word KAgent did not say is his");
        assert!(!echo("approve", t0.checked_sub(Duration::from_millis(900)).unwrap(), t0.checked_sub(Duration::from_millis(50)).unwrap(), &said), "over before it began");
        assert!(!echo("...", ms(1000), ms(1200), &said) && !echo("no", t0, ms(100), &[]));
    }

    /// Review fault 4: an echo of the end of one piece and the start of the next was taken for the owner's words.
    #[test]
    fn an_echo_over_two_pieces_is_still_kagents_own_voice() {
        let t0 = Instant::now();
        let ms = |n: u64| t0 + Duration::from_millis(n);
        let said = [
            Spoken { text: "The task backup wants to \"copy the photos\". Say yes to approve, or no.".into(), from: t0, until: ms(3000), last_chunk: 0, heard_end: None },
            Spoken { text: "The plan of KA-4 is ready. Say go to build it.".into(), from: ms(3000), until: ms(5500), last_chunk: 0, heard_end: None },
        ];
        assert!(echo("approve, or no. The plan of KA-4", ms(2200), ms(3900), &said), "the end of one, the start of the next");
        assert!(echo("yes the plan go", ms(2500), ms(4500), &said));
        assert!(echo("go to build it", ms(6000), ms(6500), &said), "within the grace after the second");
        assert!(!echo("no, cancel it", ms(2200), ms(3900), &said), "cancel is no word KAgent said");
        assert!(!echo("approve go", ms(4600), ms(5000), &said), "approve is only in the first piece, which this does not overlap");
        assert!(!echo("go", ms(6600), ms(7000), &said), "begun after the last piece and its grace");
    }

    /// Review item 5: with the reckoned end, his quick "yes" 0.5 s after the question was taken for its echo ("yes" is a word of it).
    /// With the end the page reported the grace is short, and the quick yes is his; an echo begun within it is still dropped.
    #[test]
    fn a_quick_yes_after_a_reported_end_is_no_echo() {
        let t0 = Instant::now();
        let ms = |n: u64| t0 + Duration::from_millis(n);
        let mut said = [Spoken { text: "I want to do this: show the system info. Say yes to go ahead, or no.".into(), from: t0, until: ms(3000), last_chunk: 6, heard_end: None }];
        assert!(echo("yes", ms(3500), ms(3800), &said), "the reckoned end keeps the 1 s grace");
        said[0].heard_end = Some(ms(3050));
        assert!(!echo("yes", ms(3500), ms(3800), &said), "0.45 s after the reported end: his");
        assert!(echo("yes", ms(3300), ms(3600), &said), "within the short grace: still its echo");
        assert!(echo("go ahead, or no", ms(2500), ms(3100), &said), "begun while it played");
    }

    #[test]
    fn a_held_fragment_is_an_open_question_for_90_seconds() {
        let g = Gate::default();
        let t = Instant::now();
        assert!(!g.holding(t));
        assert!(matches!(g.decide("Danke.", &[], &[], t), Decision::Ask(_)));
        assert!(g.holding(t + Duration::from_secs(10)) && !g.holding(t + VALID_FOR + Duration::from_secs(1)));
    }

    /// The owner's short commands and answers are never held or dropped, said alone, loudly or with a full stop.
    #[test]
    fn the_short_commands_and_answers_always_get_through() {
        let none: [Card; 0] = [];
        for word in ["da", "dovolj", "nehaj", "stop", "ja", "ne", "potrdi", "confirm"] {
            for said in [word.to_string(), format!("{}!", word.to_uppercase()), format!("{word}.")] {
                let d = Gate::default().decide(&said, &none, &none, Instant::now());
                assert!(matches!(d, Decision::Run(_)), "{said}: {d:?}");
            }
        }
    }
}
