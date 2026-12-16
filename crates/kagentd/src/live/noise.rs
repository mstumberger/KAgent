//! A call that follows only a noise fragment (voice.md section 13, agent-loop.md A.2). The live
//! transcript of 2026-11-27 turned background noise into "Sie sollen das Fruehstueck selbst
//! bezahlen.", "Oh, que. Oh, que. Oh, que.", "Ya es tarde." and a Devanagari fragment, and the
//! model acted on them. The instruction says to ignore such a fragment; this is the check.

use std::sync::Mutex;

use kagent_core::tool::CallAssessment;

/// The owner's words of the turn in progress (the input transcript), cleared when the turn completes; the turns before are kept
/// for `RECENT` (network-guard.md section 13.5: a target he named a moment ago is his).
#[derive(Default)]
pub struct Heard(Mutex<String>, Mutex<std::collections::VecDeque<(std::time::Instant, String)>>);

/// How long the owner's earlier turns count as his words for naming a target.
pub const RECENT: std::time::Duration = std::time::Duration::from_secs(300);

impl Heard {
    pub fn push(&self, chunk: &str) {
        self.0.lock().unwrap().push_str(chunk);
    }
    pub fn clear(&self) {
        let text = std::mem::take(&mut *self.0.lock().unwrap());
        let mut recent = self.1.lock().unwrap();
        let now = std::time::Instant::now();
        recent.retain(|(at, _)| now.duration_since(*at) <= RECENT);
        if !text.trim().is_empty() {
            recent.push_back((now, text));
        }
    }
    pub fn text(&self) -> String {
        self.0.lock().unwrap().clone()
    }
    /// His words of the last `RECENT`, this turn's included, oldest first.
    pub fn recent(&self) -> String {
        let now = std::time::Instant::now();
        let mut out: Vec<String> = self.1.lock().unwrap().iter().filter(|(at, _)| now.duration_since(*at) <= RECENT).map(|(_, t)| t.clone()).collect();
        out.push(self.text());
        out.join(" ")
    }
}

/// Words of German, Spanish, French, Italian and Portuguese that are not Slovenian or English words.
const FOREIGN: &[&str] = &[
    "sie", "sollen", "das", "und", "ist", "ich", "nicht", "wir", "ein", "eine", "der", "den", "dem", "mit", "für", "auch", "aber", "wie", "wo",
    "bitte", "danke", "nein", "selbst", "bezahlen", "können", "müssen", "haben", "sind", "von", "bei", "nach", "auf", "dass", "wenn", "noch",
    "schon", "sehr", "heute", "guten", "tag", "es", "ya", "que", "el", "los", "las", "una", "por", "para", "muy", "bien", "gracias", "hoy",
    "tarde", "pero", "como", "está", "esto", "eso", "hola", "est", "les", "des", "il", "elle", "nous", "vous", "suis", "pour", "dans", "avec", "quoi", "pourquoi", "warum", "donde", "perché",
    "bonjour", "merci", "oui", "che", "sono", "noi", "ciao", "grazie", "prego", "è", "não", "obrigado", "uma", "mais", "très", "señor",
];

/// Common words of Slovenian and English: a text that has more of them than foreign words is not noise.
/// One-letter words ("a", "i", "e", "o", "y") are in Spanish, Italian, Portuguese, English and Slovenian alike: they never count as
/// evidence for English or Slovenian.
const KNOWN: &[&str] = &[
    "the", "is", "and", "you", "to", "of", "in", "it", "that", "we", "this", "for", "on", "with", "are", "was", "can", "do", "not", "what",
    "how", "please", "yes", "no", "ok", "okay", "my", "me", "open", "close", "je", "da", "se", "na", "ne", "ki", "za", "tudi", "ali", "sem", "si",
    "so", "bi", "pa", "to", "ni", "ste", "smo", "kaj", "kako", "prosim", "ja", "jaz", "mi", "ti", "ga", "jo", "od", "do", "po", "pri", "kot", "ker",
];

/// Words the owner says as commands and answers, in Slovenian and English: never a fragment, whatever other list they are in.
const SAFE: &[&str] = &[
    "stop", "go", "confirm", "approve", "yes", "no", "ja", "ne", "da", "ya", "yeah", "yep", "nope", "ok", "okay", "cancel", "pause", "continue", "next",
    "back", "done", "enough", "again", "repeat", "listen", "hej", "hi", "hello", "zdravo", "živjo", "hvala", "thanks", "prosim", "dobro", "super", "nehaj", "dovolj",
    "naprej", "potrdi", "ustavi", "preklic", "počakaj", "ponovi", "stoj", "odobri", "reboot", "restart", "open", "close",
];

/// Words of the foreign list that are also ordinary English or Slovenian words ("tag", "mit" a myth, "les" wood, "es" the letter): one of
/// them alone is a word of the owner's, not a fragment. Said with other foreign words they still count ("guten tag"). "Danke" is not here.
const ORDINARY: &[&str] = &["tag", "mit", "es", "des", "von", "den", "est", "el", "les", "pour", "hoy", "para"];

/// Sounds that are not words: a filler, a hum, a breath. A line made only of these is never a request.
const FILLERS: &[&str] = &["uh", "um", "uhm", "ehm", "eh", "er", "erm", "ah", "aha", "oh", "ooh", "huh", "ugh", "hm", "hmm", "hmmm", "mhm", "mm", "mmm", "mmhm", "pff", "pf", "tsk", "aah", "eee", "aaa", "ooo", "mja", "aja"];

/// Letters that are in neither Slovenian (which has č š ž) nor English.
const FOREIGN_LETTERS: &str = "ñßäöüøåãõçàèìòùâêîôûœæéíóúáë¿¡";

fn is_latin(c: char) -> bool {
    c <= '\u{024F}' || ('\u{1E00}'..='\u{1EFF}').contains(&c)
}

/// The words of `text` in lower case, apostrophes kept.
fn words_of(text: &str) -> Vec<String> {
    text.to_lowercase().split(|c: char| !(c.is_alphabetic() || c == '\'')).filter(|w| !w.is_empty()).map(str::to_string).collect()
}

/// The words of the owner's own names (projects, how he is addressed): a word of one is never foreign, whatever list it is in.
fn own_words(names: &[String]) -> Vec<String> {
    names.iter().flat_map(|n| words_of(n)).collect()
}

/// A line made only of fillers and hums ("hmm", "uh", "mhm"): a sound, never a request.
pub fn filler_only(text: &str) -> bool {
    let words = words_of(text);
    !words.is_empty() && words.iter().all(|w| FILLERS.contains(&w.as_str()) || (w.chars().count() >= 2 && w.chars().all(|c| c == 'h' || c == 'm')))
}

/// True only when `text` is surely neither Slovenian nor English. Conservative: when unsure it
/// is false, so normal speech is never held. A word list never decides alone: foreign words must
/// be at least half of the words and more than the common Slovenian and English ones.
#[cfg(test)]
pub fn not_sl_en(text: &str) -> bool {
    not_sl_en_with(text, &[])
}

/// As `not_sl_en`, knowing the owner's own names: a word of a project name, or of how he is addressed, is his, not foreign.
/// One word counts too (a lone "danke"), but only a word of the foreign list: a lone word with an accent is not judged. A command
/// or an answer of the owner's (`SAFE`: "stop", "ja", "ne", "go", "confirm") never is.
pub fn not_sl_en_with(text: &str, names: &[String]) -> bool {
    let letters: Vec<char> = text.chars().filter(|c| c.is_alphabetic()).collect();
    if letters.len() < 2 {
        return false;
    }
    let outside = letters.iter().filter(|c| !is_latin(**c)).count();
    if outside * 2 > letters.len() {
        return true;
    }
    let own = own_words(names);
    let words = words_of(text);
    let mine = |w: &str| own.iter().any(|o| o == w) || SAFE.contains(&w);
    if words.len() == 1 {
        let w = words[0].as_str();
        return !mine(w) && !KNOWN.contains(&w) && !ORDINARY.contains(&w) && FOREIGN.contains(&w);
    }
    if words.len() < 2 {
        return false;
    }
    let foreign = words.iter().filter(|w| !mine(w) && (FOREIGN.contains(&w.as_str()) || w.chars().any(|c| FOREIGN_LETTERS.contains(c)))).count();
    let known = words.iter().filter(|w| mine(w) || KNOWN.contains(&w.as_str())).count();
    foreign * 2 >= words.len() && known < foreign
}

/// How long the owner's names are kept before the project folders are read again.
const NAMES_FOR: std::time::Duration = std::time::Duration::from_secs(30);

/// The names read a moment ago, and what they were read for (the address and the roots: a change of either reads again).
#[derive(Default)]
struct NamesCache(Mutex<Option<(std::time::Instant, String, Vec<String>)>>);

impl NamesCache {
    fn get(&self, key: &str, now: std::time::Instant, load: impl FnOnce() -> Vec<String>) -> Vec<String> {
        let mut slot = self.0.lock().unwrap();
        if let Some((at, k, names)) = slot.as_ref() {
            if k == key && now.duration_since(*at) < NAMES_FOR {
                return names.clone();
            }
        }
        let names = load();
        *slot = Some((now, key.to_string(), names.clone()));
        names
    }
}

static NAMES: std::sync::OnceLock<NamesCache> = std::sync::OnceLock::new();

/// What the daemon takes as the owner's names: the project folders and how the persona addresses him. The folders are read at most
/// once in `NAMES_FOR`.
pub fn names_of(st: &crate::AppState) -> Vec<String> {
    let (address, roots) = {
        let settings = st.settings.read().unwrap();
        (settings.persona.address.clone(), settings.desktop_prefs().project_roots)
    };
    let key = format!("{address}\u{0}{}", roots.join("\u{0}"));
    NAMES.get_or_init(NamesCache::default).get(&key, std::time::Instant::now(), || {
        let mut names = vec![address];
        names.extend(kagent_core::tools::xdg::projects(&roots).iter().filter_map(|p| p.file_name().map(|n| n.to_string_lossy().into_owned())));
        names
    })
}

/// The owner's names, but only when a question can follow: names only ever rescue a line that would be held without them, so for every
/// other line (and for a read-only call) the folders are not touched.
pub fn names_for(st: &crate::AppState, heard: &str, read_only: bool) -> Vec<String> {
    if read_only || !(not_sl_en_with(heard.trim(), &[]) || filler_only(heard.trim())) {
        return Vec::new();
    }
    names_of(st)
}

/// What the live session says when a changing call follows only a noise fragment; `None` when
/// the call may go on (a read-only call, nothing heard, or speech in Slovenian or English).
#[cfg(test)]
pub fn question(heard: &str, a: &CallAssessment) -> Option<String> {
    question_with(heard, a, &[])
}

/// As `question`, knowing the owner's names; a line of fillers only counts as a fragment too.
pub fn question_with(heard: &str, a: &CallAssessment, names: &[String]) -> Option<String> {
    let heard = heard.trim();
    if a.read_only || !(not_sl_en_with(heard, names) || filler_only(heard)) {
        return None;
    }
    let what = a.summary.trim().trim_end_matches('.');
    let heard = kagent_core::util::truncate_str(heard, 80);
    Some(format!("I heard something that may not be you: \"{heard}\". Do you want me to do this: {what}? Say yes to go ahead, or no."))
}

/// What pipeline voice says when an utterance is surely neither Slovenian nor English (voice.md section 15.3): the words are not given to
/// the Brain before the owner says yes.
pub fn turn_question(heard: &str) -> String {
    let heard = kagent_core::util::truncate_str(heard.trim(), 80);
    format!("I heard something that may not be you: \"{heard}\". Do you want me to act on it? Say yes to go ahead, or no.")
}

#[cfg(test)]
mod tests {
    use super::*;
    use kagent_core::tool::ToolContract;
    use serde_json::json;

    #[test]
    fn noise_fragments_are_not_slovenian_or_english() {
        // The fragments recorded on 2026-11-27, and others of the same kind.
        for noise in [
            "Sie sollen das Fruehstueck selbst bezahlen.",
            "Oh, que. Oh, que. Oh, que.",
            "Ya es tarde.",
            "यह एक परीक्षण है",
            "今日は天気がいいですね",
            "Привет, как дела",
            "Das ist nicht gut, ich bin müde",
            "Bonjour, merci beaucoup",
            "Ciao, grazie mille",
            // Short fragments in Latin script (invented), also with a one-letter word that is in every language.
            "por qué no",
            "a dónde",
            "c'est quoi",
            "warum nicht",
        ] {
            assert!(not_sl_en(noise), "{noise}");
        }
    }

    #[test]
    fn normal_speech_is_never_noise() {
        for speech in [
            "",
            "ok",
            "Ya",
            "da",
            "Zapri vsa okna.",
            "Kako si danes? Kaj je novega?",
            "Prosim, odpri brskalnik in poišči vreme za jutri.",
            "Restart the bluetooth service and tell me what the log says.",
            "Should we reboot? I think the update needs it.",
            "Open the café menu on the screen",
            "Send Müller a message that I am late",
            "Pošlji Marku sporočilo, da bom zamudil",
            "What does the word que mean in Spanish?",
            "Set the Brain to Gemma and read it to me",
            "Zdravo, KAgent!",
            "yes, reboot",
            "I can open it",
            "Open a new tab",
        ] {
            assert!(!not_sl_en(speech), "{speech}");
        }
    }

    /// A lone word of another language is noise too; the owner's commands and his names never are, a hum is a sound and not a request.
    #[test]
    fn one_foreign_word_and_a_hum_are_noise_but_commands_and_names_are_not() {
        for noise in ["Danke.", "gracias", "bonjour", "Oui", "Hola"] {
            assert!(not_sl_en(noise), "{noise}");
        }
        for speech in ["stop", "Stop!", "ja", "Ne", "go", "confirm", "approve", "da", "yes", "OK", "kagent", "hello", "hvala", "Zapri", "café", "Müller"] {
            assert!(!not_sl_en(speech), "{speech}");
        }
        let names = vec!["hola-site".to_string(), "Marko".to_string()];
        assert!(not_sl_en("hola") && !not_sl_en_with("hola", &names), "a project named hola is the owner's word");
        assert!(!not_sl_en_with("open hola site", &names));
        for hum in ["hm", "Hmm.", "mhm", "mmmm", "uh", "um uh", "ugh", "huh"] {
            assert!(filler_only(hum), "{hum}");
        }
        for word in ["", "...", "hum", "ma", "ok", "yes", "mhm yes", "m", "home"] {
            assert!(!filler_only(word), "{word}");
        }
        // A changing call after only a hum is asked about, like one after a foreign fragment; after a command it is not.
        assert!(question("hmm", &call(false)).is_some());
        assert!(question("stop", &call(false)).is_none() && question("ja", &call(false)).is_none());
    }

    /// A line that is half noise and half the owner's words (invented) is not held as a whole: the owner's half is not lost,
    /// and a changing call after it is not asked about a fragment of another language that is not there.
    #[test]
    fn a_line_that_is_half_noise_and_half_the_owners_words_is_kept_whole() {
        for mixed in ["です。 the disk is full", "the disk is full です。", "Ya es. Close the notes window please", "今日は close the notes window"] {
            assert!(!not_sl_en(mixed), "{mixed}");
            assert_eq!(question(mixed, &call(false)), None, "{mixed}");
        }
        // The same fragments alone are noise.
        assert!(not_sl_en("です。") && not_sl_en("Ya es tarde."));
    }

    fn call(read_only: bool) -> CallAssessment {
        let contract = ToolContract::read_only("terminal", "", json!({"type": "object"}));
        let mut a = CallAssessment::from_contract(&contract, "terminal send ls".into(), "terminal".into());
        a.read_only = read_only;
        a
    }

    /// A changing call that follows only a fragment is asked out loud; every other call runs on.
    #[test]
    fn only_a_changing_call_after_noise_is_held() {
        let say = question("Ya es tarde.", &call(false)).expect("held");
        assert_eq!(say, "I heard something that may not be you: \"Ya es tarde.\". Do you want me to do this: terminal send ls? Say yes to go ahead, or no.");
        assert_eq!(question("Ya es tarde.", &call(true)), None, "a look is never held");
        assert_eq!(question("Zapri okno", &call(false)), None, "speech goes on");
        assert_eq!(question("", &call(false)), None, "a turn with no transcript goes on");
        let heard = Heard::default();
        heard.push("Oh, que.");
        heard.push(" Oh, que.");
        assert!(question(&heard.text(), &call(false)).is_some());
        heard.clear();
        assert_eq!(question(&heard.text(), &call(false)), None, "a new turn starts empty");
    }

    /// The held call is asked with the noise sentence; the owner's yes runs it, a no refuses it, in any mode.
    #[test]
    fn a_held_call_runs_after_a_yes_and_not_after_a_no() {
        use super::super::approve::Answer;
        use super::super::confirm::{Step, VoiceConfirm};
        let (a, args) = (call(false), json!({"action": "send", "text": "ls"}));
        let say = question("Ya es tarde.", &a);
        let c = VoiceConfirm::default();
        let t0 = std::time::Instant::now();
        let Step::Ask(v) = c.step_saying("terminal", &args, &a, t0, say.as_deref()) else { panic!("asked") };
        assert_eq!((v["status"].as_str(), v["say"].as_str()), (Some("needs_confirmation"), say.as_deref()));
        assert_eq!(c.hear("yes"), Some(Answer::Yes));
        // The yes may be in the same transcript buffer as the fragment: the answered call still runs.
        assert_eq!(c.step_saying("terminal", &args, &a, t0, question("Ya es tarde. Yes", &a).as_deref()), Step::Run);
        let Step::Ask(_) = c.step_saying("terminal", &args, &a, t0, say.as_deref()) else { panic!("one yes runs one call") };
        assert_eq!(c.hear("no"), Some(Answer::No));
        assert!(matches!(c.step_saying("terminal", &args, &a, t0, say.as_deref()), Step::Refused(_)));
    }

    /// An ordinary word that is also in the foreign list is not a fragment alone; "Danke" still is; commands always get through.
    #[test]
    fn an_ordinary_word_alone_is_not_foreign_and_the_commands_always_get_through() {
        for word in ["tag", "Mit", "es", "des", "von", "den", "les", "pour"] {
            assert!(!not_sl_en(word), "{word}");
        }
        assert!(not_sl_en("Danke") && not_sl_en("danke."), "still foreign");
        assert!(not_sl_en("guten tag"), "with other foreign words it is still a fragment");
        let names = vec!["Marko".to_string(), "hola-site".to_string()];
        for word in ["da", "dovolj", "nehaj", "stop", "ja", "ne", "potrdi", "confirm"] {
            for said in [word.to_string(), format!("{}!", word.to_uppercase()), format!("{word}.")] {
                assert!(!not_sl_en(&said) && !not_sl_en_with(&said, &names) && !filler_only(&said), "{said}");
                assert_eq!(question(&said, &call(false)), None, "{said}");
            }
        }
    }

    /// The project folders are read once in a short time, again after it, and again when what they were read for changed.
    #[test]
    fn the_names_are_read_once_in_a_short_time() {
        use std::cell::Cell;
        let cache = NamesCache::default();
        let reads = Cell::new(0);
        let load = || {
            reads.set(reads.get() + 1);
            vec!["a".to_string()]
        };
        let t = std::time::Instant::now();
        for i in 0..5 {
            assert_eq!(cache.get("k", t + std::time::Duration::from_secs(i), load), ["a"]);
        }
        assert_eq!(reads.get(), 1, "five questions, one read");
        cache.get("k", t + NAMES_FOR + std::time::Duration::from_secs(1), load);
        assert_eq!(reads.get(), 2, "read again after the time");
        cache.get("other roots", t + NAMES_FOR + std::time::Duration::from_secs(2), load);
        assert_eq!(reads.get(), 3, "read again when the roots changed");
    }
}
