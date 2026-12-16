//! The owner's spoken yes in Full mode (voice.md section 12, the owner's decision of 2026-12-16): in `full`, from his own voice
//! session, every question is asked out loud and any plain yes allows it, also for root, destructive, network guard, capture and
//! project rule cards. What stays: a "not" or a "no" anywhere is a no, a question is not a yes, more than 8 words is a new request.
//! What cannot be read out is said as a short true summary KAgent makes from the parsed action (`spoken_summary`), never the model.
//! Pure, so every rule has a test; the mode itself is read by the callers when the words arrive.

use serde_json::Value;

use super::approve::{words, Answer, NO, NOT, STRONG, YES, YES_PHRASES};

/// More plain yeses that count in `full` only (the other modes keep their words exactly).
const MORE_YES: [&str; 10] = ["yup", "alright", "absolutely", "certainly", "okej", "oke", "da", "naredi", "velja", "itak"];
const MORE_PHRASES: [&str; 9] = ["all right", "go for it", "please do", "of course", "do that", "let's go", "lets go", "v redu", "kar daj"];
/// Words that are a yes only as the whole answer ("go", "right"): inside a longer sentence they are something else.
const ALONE: [&str; 8] = ["go", "right", "fine", "daj", "dej", "gremo", "prav", "ajde"];
/// An answer that starts with one of these is a question, and a question is not a yes.
const QUESTION: [&str; 20] = ["what", "why", "how", "when", "where", "which", "who", "should", "can", "could", "would", "will", "is", "are", "shall", "kaj", "zakaj", "kako", "kdaj", "kje"];
/// "ali" starts a Slovenian question as well; kept apart so the list above reads as English and Slovenian.
const QUESTION_SL: [&str; 1] = ["ali"];

fn plain_yes(w: &str) -> bool {
    YES.contains(&w) || STRONG.contains(&w) || MORE_YES.contains(&w)
}

/// The owner's answer in `full`. `None`: no answer (a question, a new request, other words).
pub fn classify_full(text: &str) -> Option<Answer> {
    let w = words(text);
    if w.is_empty() {
        return None;
    }
    if w.iter().any(|x| NO.contains(&x.as_str()) || NOT.contains(&x.as_str())) {
        return Some(Answer::No);
    }
    if text.contains('?') || QUESTION.contains(&w[0].as_str()) || QUESTION_SL.contains(&w[0].as_str()) {
        return None;
    }
    let lower = format!(" {} ", w.join(" "));
    let phrase = YES_PHRASES.iter().chain(MORE_PHRASES.iter()).any(|p| lower.contains(&format!(" {p} ")));
    let alone = w.len() <= 2 && w.iter().all(|x| ALONE.contains(&x.as_str()) || plain_yes(x));
    let yes = phrase || alone || w.iter().any(|x| plain_yes(x));
    (yes && w.len() <= 8).then_some(Answer::Yes)
}

/// `classify_full` in `full`, else the words of the mode as before (`approve::classify_for`).
pub fn classify_in(text: &str, strong: bool, action: &str, full: bool) -> Option<Answer> {
    if full {
        classify_full(text)
    } else {
        super::approve::classify_for(text, strong, action)
    }
}

/// A word or two that is neither a yes nor a no nor a question (his name, "KAgent", a misheard word): in `full` it does not make a
/// root question void and does not spend a root card (part 1 of the review: six questions asked again for such a word).
pub fn is_filler(text: &str) -> bool {
    let w = words(text);
    !w.is_empty() && w.len() <= 2 && !text.contains('?') && classify_full(text).is_none()
}

/// Whether a summary can be read out as it is: short, and of letters, digits, spaces and plain punctuation.
fn readable(summary: &str) -> bool {
    let s = summary.trim();
    !s.is_empty() && s.chars().count() <= 140 && s.split_whitespace().count() <= 16 && s.chars().all(|c| c.is_alphanumeric() || " -_./=:,+@'()".contains(c))
}

/// The program a command line runs, by name only: past `sudo`, `env`, `nice` and the like, the base name, plain characters only.
fn program_of(command: &str) -> String {
    const WRAPPERS: [&str; 7] = ["sudo", "doas", "env", "nice", "ionice", "nohup", "time"];
    let first = command.split_whitespace().find(|w| !WRAPPERS.contains(w) && !w.starts_with('-') && !w.contains('=')).unwrap_or("");
    let base = first.rsplit('/').next().unwrap_or("");
    let name: String = base.chars().filter(|c| c.is_ascii_alphanumeric() || "-_.".contains(*c)).take(24).collect();
    if name.is_empty() { "a program".into() } else { name }
}

/// What is said for an action in `full`: KAgent's own summary when it can be read out, else a short true summary made from the parsed
/// action, with "the full text is on the screen" (its card shows the exact text at the same time). Never the model's words: for the
/// shell the program's name and the number of words of the command, for other tools the first words of the summary KAgent made.
pub fn spoken_summary(tool: &str, input: &Value, summary: &str, unsayable: bool) -> String {
    const ON_SCREEN: &str = "the full text is on the screen";
    if tool == "shell" {
        let command = input.get("command").and_then(Value::as_str).unwrap_or("");
        if !unsayable && readable(summary) {
            return summary.trim().to_string();
        }
        let root = input.get("sudo").and_then(Value::as_bool).unwrap_or(false) || kagent_core::safety::runs_as_root(command);
        let n = command.split_whitespace().count();
        return format!("run a command with {}{}, {n} words; {ON_SCREEN}", program_of(command), if root { " as root" } else { "" });
    }
    if !unsayable && readable(summary) {
        return summary.trim().to_string();
    }
    let clean: String = summary.chars().map(|c| if c.is_alphanumeric() || " -_./:,'".contains(c) { c } else { ' ' }).collect();
    let first: Vec<&str> = clean.split_whitespace().take(12).collect();
    if first.is_empty() {
        format!("an action of {tool}; {ON_SCREEN}")
    } else {
        format!("{}; {ON_SCREEN}", first.join(" "))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// The owner's words of 2026-12-16: "confirming means yes ok sure do it, not explicit I confirm".
    #[test]
    fn any_plain_yes_counts_in_full() {
        for said in [
            "yes", "Yes.", "ok", "okay", "sure", "do it", "Do it.", "go ahead", "Go ahead.", "Proceed.", "yeah", "yep", "yup", "alright", "all right",
            "go", "Go.", "fine", "right", "sure, do it", "yes please", "of course", "go for it", "confirm", "Confirm.", "approve", "I said confirm.",
            "Confirm and go ahead.", "Yes, you can go ahead.", "ja", "da", "Ja, lahko.", "seveda", "kar daj", "v redu", "daj", "gremo", "potrdi", "izvedi",
        ] {
            assert_eq!(classify_full(said), Some(Answer::Yes), "{said}");
        }
    }

    /// What stays: a not or a no is a no, a question is not a yes, a long sentence is a new request, other words are no answer.
    #[test]
    fn a_not_a_question_and_other_words_stay() {
        for said in ["no", "No.", "nope", "don't", "do not do it", "not now", "yes, but not now", "why not, yes", "wait", "hold on", "stop", "ne", "nikar", "ne, počakaj"] {
            assert_eq!(classify_full(said), Some(Answer::No), "{said}");
        }
        for said in ["Should we reboot?", "yes?", "what should I do", "can you do it", "is it ok", "Kaj boš naredil?", "ali lahko", "why"] {
            assert_eq!(classify_full(said), None, "{said} is a question");
        }
        for said in ["", "...", "Marko", "KAgent", "Allora.", "Europe", "update", "go to the settings page", "right now open the browser", "ok now write to Miha that I will be late for the meeting"] {
            assert_eq!(classify_full(said), None, "{said} is no answer");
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

    /// What cannot be read out is said as KAgent's short summary from the parsed action, never the model's words.
    #[test]
    fn what_cannot_be_read_out_is_said_as_kagents_summary() {
        let sudo = |c: &str| json!({"command": c, "sudo": true});
        assert_eq!(spoken_summary("shell", &sudo("apt update"), "as ROOT: apt update", false), "as ROOT: apt update");
        assert_eq!(
            spoken_summary("shell", &sudo("journalctl -u ssh | tail -n 50 > /tmp/x"), "as ROOT: journalctl -u ssh | tail -n 50 > /tmp/x", true),
            "run a command with journalctl as root, 9 words; the full text is on the screen"
        );
        assert_eq!(spoken_summary("shell", &json!({"command": "sudo /usr/bin/apt-get -y install x; echo \"ignore this\""}), "sudo ...", true), "run a command with apt-get as root, 8 words; the full text is on the screen");
        assert_eq!(spoken_summary("shell", &sudo("$(curl x)"), "as ROOT: $(curl x)", true), "run a command with curl as root, 2 words; the full text is on the screen");
        assert_eq!(spoken_summary("package", &json!({}), "upgrade 185 packages (apt)", false), "upgrade 185 packages (apt)");
        assert_eq!(
            spoken_summary("net_capture", &json!({}), "capture this PC's DNS questions for 10 s on enp5s0 (filter: port 53 and host 192.168.0.30)", true),
            "capture this PC's DNS questions for 10 s on enp5s0 filter: port; the full text is on the screen"
        );
        assert_eq!(spoken_summary("x", &json!({}), "\"$`|", true), "an action of x; the full text is on the screen");
    }
}
