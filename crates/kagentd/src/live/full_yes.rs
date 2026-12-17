//! The owner's spoken yes in Full mode (voice.md section 12, the owner's decision of 2026-12-16): in `full`, from his own voice
//! session, every question is asked out loud and any plain yes allows it, also for root, destructive, network guard, capture and
//! project rule cards. What stays: a "not" or a "no" anywhere is a no, a question is not a yes, more than 8 words is a new request.
//! The review of 2026-12-17: only a yes to the question just heard counts, so a question word, a "but" or a "later", and a request for
//! another action are no answer. What cannot be read out is said as KAgent's own summary (`spoken.rs`), never the model's words.
//! Pure, so every rule has a test; the mode itself is read by the callers when the words arrive.

use super::approve::{words, Answer, NO, NOT, STRONG, YES, YES_PHRASES};

/// More plain yeses that count in `full` only (the other modes keep their words exactly).
const MORE_YES: [&str; 10] = ["yup", "alright", "absolutely", "certainly", "okej", "oke", "da", "naredi", "velja", "itak"];
const MORE_PHRASES: [&str; 9] = ["all right", "go for it", "please do", "of course", "do that", "let's go", "lets go", "v redu", "kar daj"];
/// Words that are a yes only as the whole answer ("go", "right"): inside a longer sentence they are something else.
const ALONE: [&str; 8] = ["go", "right", "fine", "daj", "dej", "gremo", "prav", "ajde"];
/// An answer that starts with one of these is a question, and a question is not a yes.
const QUESTION: [&str; 10] = ["should", "can", "could", "would", "will", "is", "are", "shall", "does", "ali"];
/// A question word anywhere: "okay what does it do" asks, it does not answer.
const QUESTION_ANY: [&str; 15] = ["what", "why", "how", "when", "where", "which", "who", "whose", "kaj", "zakaj", "kako", "kdaj", "kje", "kateri", "čemu"];
/// A yes with one of these is not yet a yes to this question: "yes but first show me", "sure, later", "ja, ampak najprej".
const HEDGE: [&str; 17] = ["but", "first", "before", "later", "instead", "rather", "after", "ampak", "vendar", "najprej", "prej", "kasneje", "pozneje", "namesto", "raje", "potem", "šele"];
/// Words that go with a yes and name no other action ("yes, you can do it now please").
const WITH_YES: [&str; 55] = [
    "it", "that", "this", "them", "the", "a", "an", "now", "then", "just", "please", "me", "you", "can", "so", "well", "and", "thanks", "thank", "i", "said", "go",
    "on", "ahead", "for", "of", "course", "all", "let's", "lets", "send", "do", "run", "execute", "proceed", "continue", "start", "good", "great", "perfect", "v",
    "redu", "kar", "ga", "jo", "to", "ta", "zdaj", "prosim", "hvala", "pa", "dobro", "izvedi", "zaženi", "nadaljuj",
];
/// Words of one action that name the same thing ("delete it" to a question about `rm -rf ~/x`).
const SAME: [&[&str]; 7] = [
    &["delete", "remove", "erase", "rm", "rmdir", "unlink", "shred", "izbriši", "zbriši", "briši", "odstrani"],
    &["update", "upgrade", "refresh", "posodobi", "nadgradi"],
    &["install", "namesti"],
    &["reboot", "restart", "ponovno"],
    &["block", "blokiraj"],
    &["open", "launch", "odpri"],
    &["kill", "ubij"],
];

fn plain_yes(w: &str) -> bool {
    YES.contains(&w) || STRONG.contains(&w) || MORE_YES.contains(&w)
}

/// Whether `word` names the action of the question (`about`: its summary and its exact arguments): a word of it, the same word with
/// another ending ("updates"), or a word of the same action (`SAME`).
fn names(word: &str, about: &[String]) -> bool {
    let stem = |w: &str| w.chars().take(4).collect::<String>();
    about.iter().any(|a| a == word || (word.chars().count() >= 4 && a.chars().count() >= 4 && stem(a) == stem(word)))
        || SAME.iter().any(|group| group.contains(&word) && about.iter().any(|a| group.contains(&a.as_str())))
}

/// The owner's answer in `full` to the question about `about` (its summary and arguments). `None`: no answer: a question, a "but" or
/// a "later", a request for another action, or other words (the review of 2026-12-17, fault 3).
pub fn classify_full(text: &str, about: &str) -> Option<Answer> {
    let w = words(text);
    if w.is_empty() {
        return None;
    }
    if w.iter().any(|x| NO.contains(&x.as_str()) || NOT.contains(&x.as_str())) {
        return Some(Answer::No);
    }
    if text.contains('?') || QUESTION.contains(&w[0].as_str()) || w.iter().any(|x| QUESTION_ANY.contains(&x.as_str()) || HEDGE.contains(&x.as_str())) {
        return None;
    }
    let lower = format!(" {} ", w.join(" "));
    let phrase = YES_PHRASES.iter().chain(MORE_PHRASES.iter()).any(|p| lower.contains(&format!(" {p} ")));
    let alone = w.len() <= 2 && w.iter().all(|x| ALONE.contains(&x.as_str()) || plain_yes(x));
    let yes = phrase || alone || w.iter().any(|x| plain_yes(x));
    if !yes || w.len() > 8 {
        return None;
    }
    // Every other word goes with the yes or names this action: "ok open Firefox" to another question asks for something else.
    let about = words(about);
    let other = w.iter().any(|x| !(plain_yes(x) || ALONE.contains(&x.as_str()) || WITH_YES.contains(&x.as_str()) || names(x, &about)));
    (!other).then_some(Answer::Yes)
}

/// `classify_full` in `full`, else the words of the mode as before (`approve::classify_for`).
pub fn classify_in(text: &str, strong: bool, action: &str, full: bool) -> Option<Answer> {
    if full {
        classify_full(text, action)
    } else {
        super::approve::classify_for(text, strong, action)
    }
}

/// A word or two that is neither a yes nor a no nor a question (his name, "KAgent", a misheard word): in `full` it does not make a
/// root question void and does not spend a root card (part 1 of the review: six questions asked again for such a word).
pub fn is_filler(text: &str) -> bool {
    let w = words(text);
    !w.is_empty() && w.len() <= 2 && !text.contains('?') && classify_full(text, "").is_none()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The owner's words of 2026-12-16: "confirming means yes ok sure do it, not explicit I confirm".
    #[test]
    fn any_plain_yes_counts_in_full() {
        for said in [
            "yes", "Yes.", "ok", "okay", "sure", "do it", "Do it.", "go ahead", "Go ahead.", "Proceed.", "yeah", "yep", "yup", "alright", "all right",
            "go", "Go.", "fine", "right", "sure, do it", "yes please", "of course", "go for it", "confirm", "Confirm.", "approve", "I said confirm.",
            "Confirm and go ahead.", "Yes, you can go ahead.", "ja", "da", "Ja, lahko.", "seveda", "kar daj", "v redu", "daj", "gremo", "potrdi", "izvedi",
        ] {
            assert_eq!(classify_full(said, ""), Some(Answer::Yes), "{said}");
        }
    }

    /// What stays: a not or a no is a no, a question is not a yes, a long sentence is a new request, other words are no answer.
    #[test]
    fn a_not_a_question_and_other_words_stay() {
        for said in ["no", "No.", "nope", "don't", "do not do it", "not now", "yes, but not now", "why not, yes", "wait", "hold on", "stop", "ne", "nikar", "ne, počakaj"] {
            assert_eq!(classify_full(said, ""), Some(Answer::No), "{said}");
        }
        for said in ["Should we reboot?", "yes?", "what should I do", "can you do it", "is it ok", "Kaj boš naredil?", "ali lahko", "why"] {
            assert_eq!(classify_full(said, ""), None, "{said} is a question");
        }
        for said in ["", "...", "Marko", "KAgent", "Allora.", "Europe", "update", "go to the settings page", "right now open the browser", "ok now write to Miha that I will be late for the meeting"] {
            assert_eq!(classify_full(said, ""), None, "{said} is no answer");
        }
    }

    /// The review of 2026-12-17 (fault 3): only a yes to the question just heard counts. A question word anywhere, a "but", "first",
    /// "wait", "before", "later" or "instead" (and the Slovenian ones), or a request for another action is no answer; the natural yeses
    /// all still count, also with the action's own word. One table: (what he said, what the question was about, the answer).
    #[test]
    fn only_a_yes_to_the_question_just_heard_counts() {
        const UPDATE: &str = "as ROOT: apt update";
        const DELETE: &str = "run a command that deletes ~/x with rm";
        let yes = Some(Answer::Yes);
        let rows: &[(&str, &str, Option<Answer>)] = &[
            ("yes", UPDATE, yes),
            ("ok", UPDATE, yes),
            ("sure", UPDATE, yes),
            ("do it", UPDATE, yes),
            ("yes do it", UPDATE, yes),
            ("ok go ahead", UPDATE, yes),
            ("yes please", UPDATE, yes),
            ("yeah sure go on", UPDATE, yes),
            ("yes, update it", UPDATE, yes),
            ("ok run the update", UPDATE, yes),
            ("sure, delete it", DELETE, yes),
            ("ja daj", UPDATE, yes),
            ("seveda, naredi", UPDATE, yes),
            ("ok open Firefox", "open firefox", yes),
            ("okay what does it do", UPDATE, None),
            ("yes but first show me", UPDATE, None),
            ("ok open Firefox", UPDATE, None),
            ("yes, and what is it for", UPDATE, None),
            ("sure, but later", UPDATE, None),
            ("ok, update the browser instead", UPDATE, None),
            ("yes, before that close the window", UPDATE, None),
            ("ok first tell me how long it takes", UPDATE, None),
            ("sure, write to Miha", DELETE, None),
            ("ja, ampak najprej", UPDATE, None),
            ("ja, kasneje", UPDATE, None),
            ("ok, kaj pa to", UPDATE, None),
            ("seveda, raje odpri brskalnik", UPDATE, None),
            ("yes, wait", UPDATE, Some(Answer::No)),
        ];
        for (said, about, want) in rows {
            assert_eq!(classify_full(said, about), *want, "{said:?} to a question about {about:?}");
        }
    }

    #[test]
    fn a_word_or_two_that_is_no_answer_is_a_filler() {
        for said in ["Marko", "KAgent", "Allora.", "Update Pakdahl.", "the system", "Europe"] {
            assert!(is_filler(said), "{said}");
        }
        for said in ["", "yes", "no", "confirm", "why?", "open the browser now", "what about this"] {
            assert!(!is_filler(said), "{said}");
        }
    }

    /// The other modes keep their words exactly: `classify_in` outside full is `classify_for`.
    #[test]
    fn outside_full_the_words_are_unchanged() {
        assert_eq!(classify_in("yes", true, "", false), None, "a root yes outside full still takes the strong word");
        assert_eq!(classify_in("yes", true, "", true), Some(Answer::Yes));
        assert_eq!(classify_in("alright", false, "", false), None, "the extra words are for full only");
        assert_eq!(classify_in("why not, yes", false, "", false), Some(Answer::Yes), "a plain card outside full is as before");
    }
}
