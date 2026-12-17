//! What an utterance becomes before the Brain hears it (voice.md section 15.3): a card's answer, a stop phrase, a noise fragment that is
//! asked about first, a repeat, or words for the Brain. Pure over its inputs, so every rule has a test; the rules themselves are the
//! functions of live voice (`brain::classify_think`, `noise::not_sl_en`, `confirm::Repeats`, `approve::classify_for`).

use std::sync::Mutex;
use std::time::Instant;

use serde_json::json;

use crate::live::approve::{classify_for, Answer, Card};
use crate::live::brain::{classify_think, Think};
use crate::live::confirm::{Repeats, VALID_FOR};
use crate::live::noise;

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
    /// `pending` are the cards that wait, `answered` those the owner's voice answered a moment ago (`brain::classify_think`).
    pub fn decide(&self, text: &str, pending: &[Card], answered: &[Card], now: Instant) -> Decision {
        let text = text.trim();
        if !text.chars().any(char::is_alphanumeric) {
            return Decision::Ignore("nothing heard");
        }
        // A noise fragment asked about first: a yes releases it, a no drops it, anything else is a new request and drops it too.
        if let Some((held, at)) = self.held.lock().unwrap().take() {
            if now.duration_since(at) <= VALID_FOR {
                match classify_for(text, false, "") {
                    Some(Answer::Yes) => return Decision::Run(held),
                    Some(Answer::No) => return Decision::Ignore("dropped"),
                    None => {}
                }
            }
        }
        match classify_think(text, pending, answered) {
            // An answer to a card, or a stop phrase: never held, never a repeat.
            Think::Handled | Think::Stop => Decision::Run(text.to_string()),
            Think::Brain if noise::not_sl_en(text) => {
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
    use std::time::Duration;

    fn card(summary: &str, strong: bool) -> Card {
        Card { strong, summary: summary.into() }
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
}
