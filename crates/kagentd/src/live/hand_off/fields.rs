//! What the daemon reads in the owner's words for a ticket (factory.md section 4.5): a project he named, a stop word, the title.
//! Pure but for the registry's names. Nothing is guessed: a name must be in his words, whole.

use super::words::norm;
use crate::tickets::kind::{Kind, SELF_PROJECT};
use crate::tickets::{resolve, Tickets};

/// What the owner's words name: one project (its folder and name, `None` for this computer) and the kind it gives, several, or none.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Found {
    One(Option<(String, String)>, Kind),
    Many(Vec<String>),
    None,
}

/// The words that mean this computer: a `machine` ticket, no project.
const MACHINE: &[&str] = &["this computer", "this machine", "my computer", "my machine", "the machine", "računalnik", "računalniku"];

/// The whole answer stops the interview (at most five words).
const STOP: &[&str] = &["later", "not now", "cancel", "never mind", "forget it", "stop", "kasneje", "pozneje", "ne zdaj", "prekliči", "preklici", "pusti", "pozabi"];

fn holds(words: &[String], phrase: &str) -> bool {
    let p = norm(phrase);
    !p.is_empty() && words.windows(p.len()).any(|w| w == p.as_slice())
}

/// "later", "cancel", "never mind" and their Slovenian words, as a short answer.
pub fn is_stop(text: &str) -> bool {
    let w = norm(text);
    w.len() <= 5 && STOP.iter().any(|s| holds(&w, s))
}

/// The projects the owner's words name, as whole words: a registry name (ignoring case), else a folder's name; "this computer".
pub fn find_project(hub: &Tickets, text: &str) -> Found {
    let w = norm(text);
    let entries = hub.projects().and_then(|r| r.list().ok()).unwrap_or_default();
    let mut hits: Vec<Hit> = Vec::new();
    for e in &entries {
        if holds(&w, &e.name) || holds(&w, &crate::projects::folder_name(&e.path)) {
            let kind = if e.name.eq_ignore_ascii_case(SELF_PROJECT) { Kind::SelfWork } else { Kind::Project };
            hits.push((Some((e.path.clone(), e.name.clone())), kind, e.name.clone()));
        }
    }
    if MACHINE.iter().any(|m| holds(&w, m)) {
        hits.push((None, Kind::Machine, "this computer".into()));
    }
    match hits.len() {
        0 => Found::None,
        1 => {
            let (project, kind, _) = hits.remove(0);
            Found::One(project, kind)
        }
        _ => Found::Many(hits.into_iter().map(|h| h.2).collect()),
    }
}

/// "Which project is it for: KAgent, ZCode, or this computer?"
pub fn project_question(hub: &Tickets) -> String {
    let names = resolve::names(hub);
    if names.is_empty() {
        return "Which project is it for, or is it for this computer?".into();
    }
    format!("Which project is it for: {}, or this computer?", names.join(", "))
}

/// "I heard KAgent and this computer: which one is it for?"
pub fn which_of(names: &[String]) -> String {
    let (last, rest) = names.split_last().map(|(l, r)| (l.clone(), r.to_vec())).unwrap_or_default();
    format!("I heard {} and {last}: which one is it for?", rest.join(", "))
}

/// At most `max` characters, cut at a word with "...".
pub fn cut(text: &str, max: usize) -> String {
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() <= max {
        return flat;
    }
    let mut out = String::new();
    for word in flat.split(' ') {
        if out.chars().count() + word.chars().count() + 1 > max.saturating_sub(3) {
            break;
        }
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(word);
    }
    if out.is_empty() {
        out = flat.chars().take(max.saturating_sub(3)).collect();
    }
    format!("{out}...")
}

/// The title of a ticket: the wish verbatim, its first 100 characters.
pub fn title(wish: &str) -> String {
    cut(wish, 100)
}

type Hit = (Option<(String, String)>, Kind, String);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stop_words_are_a_short_whole_answer() {
        for t in ["Later.", "not now", "Cancel that", "never mind", "forget it", "Kasneje", "ne zdaj", "prekliči", "pozabi to"] {
            assert!(is_stop(t), "{t}");
        }
        for t in ["the overlay should not stop when I talk to it later", "KAgent", "when it opens in under a second"] {
            assert!(!is_stop(t), "{t}");
        }
    }

    #[test]
    fn a_title_is_the_wish_cut_at_a_word() {
        assert_eq!(title("fix the overlay"), "fix the overlay");
        let long = "word ".repeat(40);
        let t = title(&long);
        assert!(t.ends_with("...") && t.chars().count() <= 100 && !t.contains("wo..."), "{t}");
        assert_eq!(which_of(&["KAgent".into(), "ZCode".into(), "this computer".into()]), "I heard KAgent, ZCode and this computer: which one is it for?");
    }
}
