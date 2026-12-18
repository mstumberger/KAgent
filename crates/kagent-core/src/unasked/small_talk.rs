//! Work the owner stopped stays stopped (agent-loop.md H.2a): which words of the owner's next message are small talk (answered in words
//! only, the pause stays), and the refusal of a call in a words-only turn. When in doubt a message is NOT small talk. There is no list of
//! words that go on: an instruction to go on and a doubtful message get the same turn (tools and the pause note).

use super::{is_acknowledgement, is_vague_question, words, FILLER};

/// Greetings and small talk, whole (after the fillers in front and an address behind are dropped).
const GREETING: &[&str] = &[
    "hi", "hello", "hey", "hej", "yo", "sup", "wassup", "whats up", "hiya", "howdy", "morning", "good morning", "good evening", "how are you", "how is it going", "how's it going",
    "zivjo", "živjo", "zdravo", "pozdravljen", "pozdrav", "kaj dogaja", "kako si", "kako gre", "dober dan", "dobro jutro",
];

/// Words behind a greeting that only address someone ("hey there", "sup bro").
const ADDRESS: &[&str] = &["there", "bro", "man", "kagent"];

/// The refusal of a call in a words-only turn.
pub const STOPPED_REFUSAL: &str = "not executed: the owner stopped the earlier work and this message does not ask for anything. Answer in words; say in one line that the stopped work can be resumed when they ask.";

/// Is the whole message small talk: an acknowledgement, a vague question, or a greeting of at most five words?
pub fn is_small_talk(text: &str) -> bool {
    if is_acknowledgement(text) || is_vague_question(text) {
        return true;
    }
    let w = words(text);
    if w.is_empty() || w.len() > 5 {
        return false;
    }
    // "hey" is a filler in front of a question and a greeting on its own: both readings are tried.
    let front = w.iter().take_while(|x| FILLER.contains(&x.as_str())).count();
    [0, front].into_iter().any(|start| {
        let end = w.len() - w[start..].iter().rev().take_while(|x| ADDRESS.contains(&x.as_str())).count();
        GREETING.contains(&w[start..end].join(" ").as_str())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn greetings_and_slang_are_small_talk_and_a_request_is_not() {
        for talk in ["sup", "Sup?", "yo", "hey", "Hey there!", "hi", "hello KAgent", "zivjo", "Živjo!", "kaj dogaja?", "whats up", "what's up", "how's it going?", "good morning", "Ok.", "So, what happened?", "sup bro"] {
            assert!(is_small_talk(talk), "{talk}");
        }
        for task in ["hey, fix the build", "sup with the tests?", "hi, what is using swap?", "build it", "continue", "zivjo, poženi teste", "", "hello hello hello hello hello hello", "do not continue that, just tell me what happened", "should we continue?", "how should I proceed?", "kaj je naprej?"] {
            assert!(!is_small_talk(task), "{task}");
        }
    }
}
