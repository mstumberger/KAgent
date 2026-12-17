//! Which of the owner's utterances the live model's `hand_off` words are (factory.md section 4.4). Pure. What is kept is the
//! owner's text that matched, never the call's own words: a word the live model added never reaches a ticket.

/// The words of a text: lower case, every character that is not a letter or a digit is a space.
pub fn norm(text: &str) -> Vec<String> {
    text.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(String::from).collect()
}

/// The normal form of a whole text, for comparing utterances.
pub fn key(text: &str) -> String {
    norm(text).join(" ")
}

/// How well an utterance holds the call's words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Match {
    /// Every word of the call is in it.
    Full(String),
    /// At least half of the call's words are in it: taken only when the wait ends.
    Half(String),
    None,
}

/// The utterances (oldest first) and every run of two or three neighbours joined with a space: a wish said over a pause.
pub fn candidates(utterances: &[String]) -> Vec<String> {
    let mut out: Vec<String> = utterances.to_vec();
    for size in [2, 3] {
        for run in utterances.windows(size) {
            out.push(run.join(" "));
        }
    }
    out
}

/// The share of the call's words (two characters or more, or a digit) found in `said`: (found, counted).
fn coverage(said: &str, words: &str) -> (usize, usize) {
    let have: std::collections::HashSet<String> = norm(said).into_iter().collect();
    let mut want: Vec<String> = norm(words).into_iter().filter(|w| w.chars().count() >= 2 || w.chars().any(|c| c.is_ascii_digit())).collect();
    if want.is_empty() {
        want = norm(words);
    }
    want.sort();
    want.dedup();
    (want.iter().filter(|w| have.contains(*w)).count(), want.len())
}

/// The candidate that holds the call's words best; a tie goes to the shorter one (the closest to what was said), then the newest.
pub fn best(candidates: &[String], words: &str) -> Match {
    let mut top: Option<(usize, usize, usize, &String)> = None;
    for (i, c) in candidates.iter().enumerate() {
        let (found, counted) = coverage(c, words);
        if counted == 0 || found * 2 < counted {
            continue;
        }
        let better = match top {
            None => true,
            Some((f, n, len, _)) => found * n > f * counted || (found * n == f * counted && (c.len() < len || (c.len() == len && i > 0))),
        };
        if better {
            top = Some((found, counted, c.len(), c));
        }
    }
    match top {
        Some((f, n, _, c)) if f == n => Match::Full(c.clone()),
        Some((_, _, _, c)) => Match::Half(c.clone()),
        None => Match::None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(list: &[&str]) -> Vec<String> {
        candidates(&list.iter().map(|s| s.to_string()).collect::<Vec<_>>())
    }

    #[test]
    fn the_owners_text_is_kept_not_the_calls_words() {
        let pool = said(&["Add this to to-do list, you should know your own features.", "what time is it"]);
        // Case and punctuation differ: a full match, and the owner's own text comes back.
        assert_eq!(best(&pool, "add this to to do list you should know your own features"), Match::Full("Add this to to-do list, you should know your own features.".into()));
        // A paraphrase with an added word: more than half is his, his text is kept and the added word is gone.
        let Match::Half(t) = best(&pool, "add to the to-do list: know your own features") else { panic!() };
        assert!(!t.contains("the to-do"), "{t}");
    }

    #[test]
    fn an_invention_is_no_match() {
        let pool = said(&["Add this to to-do list, you should know your own features."]);
        assert_eq!(best(&pool, "use the local qwen model to build a feature list"), Match::None);
        assert_eq!(best(&pool, "use Claude Code"), Match::None);
        assert_eq!(best(&[], "anything"), Match::None);
    }

    #[test]
    fn a_wish_said_over_a_pause_is_found_joined() {
        let pool = said(&["make a ticket", "the overlay flickers when it opens"]);
        assert_eq!(best(&pool, "make a ticket: the overlay flickers when it opens"), Match::Full("make a ticket the overlay flickers when it opens".into()));
        // One word answers are exact.
        assert_eq!(best(&said(&["KAgent"]), "KAgent."), Match::Full("KAgent".into()));
    }
}
