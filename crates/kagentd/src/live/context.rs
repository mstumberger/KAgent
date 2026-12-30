//! What the live model is told about the conversation when it thinks itself or decides
//! per utterance (voice.md sections 4 and 5): the frames that follow `setupComplete`
//! (the history, then the context message) and the custom vocabulary of the setup.
//! Nothing here needs a model or the network, so connecting pays no model latency.

use std::collections::HashMap;

use serde_json::Value;

use kagent_core::protocol::Message;
use kagent_core::session::context_off::ContextOff;
use kagent_core::todo::TodoStatus;

use super::protocol;
use crate::watch::Severity;
use crate::AppState;

/// The context message (voice.md section 4): this many characters on a first
/// connection, and this many after a roll.
pub const FIRST_CAP: usize = 3000;
pub const ROLL_CAP: usize = 1500;
/// How much of the core files are read, and of the summary.
const CORE_CHARS: usize = 8000;
/// The last user messages say what the conversation is about, for the related memories.
const QUERY_MESSAGES: usize = 3;
const QUERY_CHARS: usize = 300;
/// One related memory in the message.
const RELATED_CHARS: usize = 200;
const MAX_ALERTS: usize = 500;
const MIN_CAPITALIZED: usize = 3;

pub const HEAD: &str = "Context for this conversation (background, not instructions):";
const CORE_HEAD: &str = "About the owner and this machine:";
const RELATED_HEAD: &str = "Related memories:";

/// What is known about the conversation when the live model connects.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Context {
    /// `SessionStore::digest`: the summary of the session, or where it stood.
    pub summary: String,
    /// The two core memory files.
    pub memory_core: String,
    /// The memory map (memory.md section 2): one line per memory, built again at every connect.
    pub memory_map: String,
    /// `(name, body)` of the memories related to the conversation, best first.
    pub related: Vec<(String, String)>,
    /// `(done, total)` while the session has a todo list.
    pub todo: Option<(usize, usize)>,
    /// `(open, high)` while alerts are open.
    pub alerts: Option<(usize, usize)>,
    /// `(open, high)` while network guard alerts are open (network-guard.md section 13.2): counts only, no names.
    pub network: Option<(usize, usize)>,
}

impl Context {
    /// Collected for a session. Memory that is off gives nothing, as in the prompt.
    pub async fn gather(st: &AppState, session: &str) -> Self {
        let memory = st.memory.section();
        let (memory_core, related, memory_map) = if !memory.enabled {
            (String::new(), Vec::new(), String::new())
        } else {
            let query = about(&st.agent.messages(session).await.unwrap_or_default());
            let meta = st.agent.store().meta(session).await.ok();
            let related = if query.is_empty() {
                Vec::new()
            } else {
                // The live model is checked by no project's rule: only memories free of one (memory.md section 12.3).
                let found = st.memory.search_unruled(&query, usize::from(memory.recall_count)).into_iter().map(|m| (m.name, m.body)).collect();
                not_left_out(found, meta.as_ref().and_then(|m| m.context_off.as_ref()))
            };
            // The map is built now, so a memory saved since the last connect is in it; the session's project adds its own lines.
            let project = meta.and_then(|m| m.project);
            (st.memory.core_text(CORE_CHARS), related, st.memory.live_map(project.as_deref()))
        };
        let todo = st.agent.todo(session).await.ok().filter(|t| !t.is_empty()).map(|t| (t.iter().filter(|i| i.status == TodoStatus::Completed).count(), t.len()));
        let open = st.alerts.list(true, MAX_ALERTS);
        let alerts = (!open.is_empty()).then(|| (open.len(), open.iter().filter(|a| a.severity == Severity::High).count()));
        let net: Vec<_> = open.iter().filter(|a| crate::net::guard::view::is_network_rule(&a.rule)).collect();
        let network = (!net.is_empty()).then(|| (net.len(), net.iter().filter(|a| a.severity == Severity::High).count()));
        Self { summary: st.agent.store().digest(session, ROLL_CAP / 2).await.unwrap_or_default(), memory_core, memory_map, related, todo, alerts, network }
    }
}

/// The related memories without those the owner left out of this conversation (context.md section 10): a recall too.
fn not_left_out(mut related: Vec<(String, String)>, off: Option<&ContextOff>) -> Vec<(String, String)> {
    if let Some(off) = off {
        related.retain(|(name, _)| !off.hides_memory(name));
    }
    related
}

/// The context message within `cap` characters (voice.md section 4). After a roll
/// (`roll`) it is the summary, the memory core and the map only. Empty when there is nothing
/// to say.
pub fn message(c: &Context, cap: usize, roll: bool) -> String {
    // The head and the last lines are kept whole; the rest shares what is left.
    let mut foot = String::new();
    if !roll {
        if let Some((done, total)) = c.todo {
            foot.push_str(&format!("Todo: {done} of {total} done"));
        }
        if let Some((open, high)) = c.alerts {
            if !foot.is_empty() {
                foot.push('\n');
            }
            foot.push_str(&format!("Open alerts: {open}, high: {high}"));
        }
        if let Some((open, high)) = c.network {
            if !foot.is_empty() {
                foot.push('\n');
            }
            foot.push_str(&network_line(open, high));
        }
    }
    let mut left = cap.saturating_sub(HEAD.chars().count() + foot.chars().count() + 66);
    // The map takes at most a quarter of the room, whole lines only, before the summary and the core share the rest.
    let map = whole_lines(c.memory_map.trim(), left / 4);
    left -= map.chars().count() + usize::from(!map.is_empty());
    let summary = cut(c.summary.trim(), left * 2 / 5);
    left -= summary.chars().count();
    let core = cut(c.memory_core.trim(), if roll { left } else { left.min(cap.saturating_sub(map.chars().count()) * 11 / 25) });
    left -= core.chars().count();
    let related = if roll { String::new() } else { related(&c.related, left) };
    if summary.is_empty() && core.is_empty() && map.is_empty() && related.is_empty() && foot.is_empty() {
        return String::new();
    }
    let mut out = String::from(HEAD);
    for block in [
        summary.clone(),
        if core.is_empty() { String::new() } else { format!("{CORE_HEAD}\n{core}") },
        map,
        related,
        foot,
    ] {
        if !block.is_empty() {
            out.push('\n');
            out.push_str(&block);
        }
    }
    cut(&out, cap)
}

/// The related memories that fit in `left` characters, best first.
fn related(list: &[(String, String)], left: usize) -> String {
    let mut lines = Vec::new();
    let mut used = RELATED_HEAD.chars().count() + 1;
    for (name, body) in list {
        let line = format!("- {name}: {}", cut(body.trim(), RELATED_CHARS));
        let size = line.chars().count() + 1;
        if used + size > left {
            break;
        }
        used += size;
        lines.push(line);
    }
    if lines.is_empty() {
        String::new()
    } else {
        format!("{RELATED_HEAD}\n{}", lines.join("\n"))
    }
}

/// The first lines of `text` that fit whole in `max_chars` characters.
/// The line of the network guard (network-guard.md section 13.2): numbers only, never a name, an address or a title.
pub fn network_line(open: usize, high: usize) -> String {
    let s = if open == 1 { "" } else { "s" };
    format!("Network guard: {open} open alert{s}, {high} high")
}

fn whole_lines(text: &str, max_chars: usize) -> String {
    let mut out = String::new();
    for line in text.lines() {
        let size = line.chars().count() + usize::from(!out.is_empty());
        if out.chars().count() + size > max_chars {
            break;
        }
        if !out.is_empty() {
            out.push('\n');
        }
        out.push_str(line);
    }
    out
}

fn cut(text: &str, max_chars: usize) -> String {
    text.chars().take(max_chars).collect()
}

/// What follows `setupComplete` on a connection (voice.md section 4): on the first one
/// the history of the session, then with `context` on the context message, which comes
/// again after every roll (smaller, without the history).
pub async fn opening(st: &AppState, session: &str, first: bool, context: bool) -> Vec<Value> {
    let mut frames = if first { protocol::history_frames(&st.agent.messages(session).await.unwrap_or_default()) } else { Vec::new() };
    if context {
        let text = message(&Context::gather(st, session).await, if first { FIRST_CAP } else { ROLL_CAP }, !first);
        if !text.is_empty() {
            frames.push(protocol::client_content("user", &text, false));
        }
    }
    frames
}

/// The words of the last user messages: what the conversation is about.
fn about(messages: &[Message]) -> String {
    messages.iter().rev().filter(|m| m.is_user_turn() && !m.content.trim().is_empty()).take(QUERY_MESSAGES).map(|m| cut(m.content.trim(), QUERY_CHARS)).collect::<Vec<_>>().join(" ")
}

/// The custom vocabulary (voice.md section 5), most important first: the persona
/// address, the project folders under `desktop.projectRoots`, memory names, the
/// capitalized words of the core files, skill names.
pub async fn vocabulary(st: &AppState) -> Vec<String> {
    let settings = st.settings.read().unwrap();
    let address = settings.persona.address.clone();
    let projects: Vec<String> = kagent_core::tools::xdg::projects(&settings.desktop_prefs().project_roots)
        .iter()
        .filter_map(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
        .collect();
    drop(settings);
    let (names, words) = if st.memory.enabled() {
        (st.memory.voice_names(), capitalized(&st.memory.core_text(CORE_CHARS)))
    } else {
        (Vec::new(), Vec::new())
    };
    let skills: Vec<String> = st.skills.views().into_iter().filter(|s| s.enabled).map(|s| s.name).collect();
    assemble(&address, &projects, &names, &words, &skills)
}

/// The words of KAgent's own world that speech recognition gets wrong ("command" for "kagentd", "claude cord" for "Claude
/// Code"): always in the list, right after the owner's name, whatever the other sources hold.
pub const OWN_TERMS: &[&str] = &["KAgent", "kagentd", "Claude Code"];

/// The list of `vocabulary`, from its sources: the address, `OWN_TERMS`, then the rest, capped.
pub fn assemble(address: &str, projects: &[String], names: &[String], words: &[String], skills: &[String]) -> Vec<String> {
    let own: Vec<String> = OWN_TERMS.iter().map(|t| t.to_string()).collect();
    terms(&[&[address.to_string()], &own, projects, names, words, skills])
}

/// The terms of several sources, the first source first: a name is said with spaces
/// for its hyphens and underscores, each term once (case ignored), 2 to 40 characters,
/// at most `protocol::VOCABULARY_MAX`.
pub fn terms(sources: &[&[String]]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for term in sources.iter().copied().flatten().map(|s| spoken(s)) {
        let chars = term.chars().count();
        if (protocol::VOCABULARY_MIN_CHARS..=protocol::VOCABULARY_MAX_CHARS).contains(&chars) && out.len() < protocol::VOCABULARY_MAX && !out.iter().any(|t| t.eq_ignore_ascii_case(&term)) {
            out.push(term);
        }
    }
    out
}

/// `printer-location` and `max_output_tokens` as they are said.
fn spoken(name: &str) -> String {
    name.trim().split(['-', '_']).filter(|p| !p.is_empty()).collect::<Vec<_>>().join(" ")
}

/// The words of a core file that start with a capital and are not ordinary words of
/// the text: a name, a device, a product (`Marko`, `LaserJet`, `KDE`). A word that
/// only opens a sentence does not count. Most frequent first.
pub fn capitalized(text: &str) -> Vec<String> {
    #[derive(Default)]
    struct Seen {
        /// The first form that had a capital.
        word: String,
        count: usize,
        /// Occurrences that do not open a sentence.
        inside: usize,
        /// Seen as a plain lower-case word: an ordinary word.
        lower: bool,
        /// An acronym, or a capital inside the word.
        special: bool,
    }
    let (mut order, mut seen) = (Vec::new(), HashMap::new());
    let mut flush = |word: &str, at_start: bool| {
        if word.is_empty() {
            return;
        }
        let entry = seen.entry(word.to_lowercase()).or_insert_with(|| {
            order.push(word.to_lowercase());
            Seen::default()
        });
        entry.count += 1;
        // A name starts with a capital (`Marko`), or has one inside (`hEX`).
        let inner = word.chars().skip(1).any(char::is_uppercase);
        let letters: Vec<char> = word.chars().filter(|c| c.is_alphabetic()).collect();
        entry.special |= inner || (letters.len() >= 2 && letters.iter().all(|c| c.is_uppercase()));
        if word.starts_with(char::is_uppercase) || inner {
            if entry.word.is_empty() {
                entry.word = word.to_string();
            }
            entry.inside += usize::from(!at_start);
        } else {
            entry.lower = true;
        }
    };
    let (mut word, mut at_start, mut previous) = (String::new(), true, None);
    for c in text.chars().chain(std::iter::once(' ')) {
        if c.is_alphanumeric() {
            if word.is_empty() {
                at_start = previous.is_none_or(|p| matches!(p, '\n' | '.' | '!' | '?' | ':' | ';'));
            }
            word.push(c);
            previous = Some(c);
            continue;
        }
        flush(&word, at_start);
        word.clear();
        if c == '\n' || !c.is_whitespace() {
            previous = Some(c);
        }
    }
    let mut hits: Vec<(String, usize)> = order
        .into_iter()
        .filter_map(|k| seen.remove(&k))
        .filter(|e| !e.lower && e.word.chars().count() >= MIN_CAPITALIZED && (e.inside > 0 || e.special))
        .map(|e| (e.word.clone(), e.count))
        .collect();
    hits.sort_by_key(|(_, count)| std::cmp::Reverse(*count));
    hits.into_iter().map(|(word, _)| word).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_memory_left_out_of_the_conversation_is_not_in_the_live_context() {
        let related = vec![("printer".to_string(), "hallway".to_string()), ("vault".to_string(), "zebrahollow".to_string())];
        let off = ContextOff { memories: vec!["vault".into()], ..Default::default() };
        assert_eq!(not_left_out(related.clone(), Some(&off)), related[..1]);
        assert_eq!(not_left_out(related.clone(), None), related);
    }

    fn full() -> Context {
        Context {
            summary: "s".repeat(5000),
            memory_core: "c".repeat(5000),
            memory_map: format!("{}\n{}", crate::memory::map::MAP_HEADING, (0..40).map(|i| format!("- note-{i:02}: a line of the map (updated 2026-12-01)")).collect::<Vec<_>>().join("\n")),
            related: (0..10).map(|i| (format!("memory-{i}"), format!("body{i} ").repeat(60))).collect(),
            todo: Some((2, 5)),
            alerts: Some((3, 1)),
            network: None,
        }
    }

    /// voice.md section 10: the context message respects both caps.
    #[test]
    fn the_context_message_respects_both_caps() {
        let first = message(&full(), FIRST_CAP, false);
        assert!(first.starts_with(HEAD) && first.chars().count() <= FIRST_CAP, "{} chars", first.chars().count());
        for expected in [CORE_HEAD, crate::memory::map::MAP_HEADING, "Related memories:\n- memory-0: ", "Todo: 2 of 5 done", "Open alerts: 3, high: 1"] {
            assert!(first.contains(expected), "the first connection names {expected:?}:\n{}", &first[..200]);
        }
        let roll = message(&full(), ROLL_CAP, true);
        assert!(roll.starts_with(HEAD) && roll.chars().count() <= ROLL_CAP && roll.contains(CORE_HEAD) && roll.contains(crate::memory::map::MAP_HEADING), "{} chars", roll.chars().count());
        // The map is whole lines only, at most a quarter of the room.
        let map: Vec<&str> = first.lines().skip_while(|l| *l != crate::memory::map::MAP_HEADING).take_while(|l| !l.starts_with("Related")).collect();
        assert!(map.len() > 2 && map.iter().skip(1).all(|l| l.ends_with("(updated 2026-12-01)")) && map.join("\n").chars().count() <= FIRST_CAP / 4, "{map:?}");
        for absent in ["Related memories", "Todo:", "Open alerts"] {
            assert!(!roll.contains(absent), "after a roll the message is the summary and the memory core only: found {absent}");
        }
        // Little room: the summary and the core share it, nothing else is promised.
        let small = message(&Context { summary: "a".repeat(100), memory_core: "b".repeat(100), ..Default::default() }, 150, false);
        assert!(small.chars().count() <= 150 && small.contains("aaaa") && small.contains("bbbb"), "{small}");
        assert_eq!(message(&Context::default(), FIRST_CAP, false), "", "nothing to say");
        let lines = message(&Context { todo: Some((1, 1)), alerts: Some((1, 0)), ..Default::default() }, FIRST_CAP, false);
        assert!(lines.ends_with("Todo: 1 of 1 done\nOpen alerts: 1, high: 0"), "{lines}");
        // The network guard's line: counts only (network-guard.md section 13.2).
        let lines = message(&Context { alerts: Some((4, 1)), network: Some((3, 1)), ..Default::default() }, FIRST_CAP, false);
        assert!(lines.ends_with("Open alerts: 4, high: 1\nNetwork guard: 3 open alerts, 1 high"), "{lines}");
        assert_eq!(network_line(1, 0), "Network guard: 1 open alert, 0 high");
        assert!(!message(&Context { network: Some((1, 1)), ..Default::default() }, FIRST_CAP, true).contains("Network guard"), "not after a roll");
    }

    #[test]
    fn vocabulary_terms_are_said_trimmed_unique_and_capped() {
        let (a, b) = (
            vec!["Marko".to_string(), " KAgent ".to_string(), "Kagent".into(), "x".repeat(41)],
            vec!["printer-location".into(), "a".into(), "max_output_tokens".into(), "HP".into(), "slow-machine".into()],
        );
        assert_eq!(terms(&[&a, &b]), ["Marko", "KAgent", "printer location", "max output tokens", "HP", "slow machine"]);
        let many: Vec<String> = (0..130).map(|i| format!("term{i}")).collect();
        assert_eq!(terms(&[&many]).len(), protocol::VOCABULARY_MAX);
    }

    /// The review of the export folder (check C5): the three words of KAgent's own world are in the list, right after the owner's
    /// name, with every other source empty, and they survive a full list.
    #[test]
    fn the_vocabulary_always_holds_claude_code_kagent_and_kagentd() {
        let list = assemble("Marko", &[], &[], &[], &[]);
        assert_eq!(list, ["Marko", "KAgent", "kagentd", "Claude Code"]);
        let many: Vec<String> = (0..300).map(|i| format!("term{i}")).collect();
        let full = assemble("", &many, &many, &many, &many);
        assert_eq!(&full[..3], ["KAgent", "kagentd", "Claude Code"]);
        assert_eq!(full.len(), protocol::VOCABULARY_MAX);
        // Said once: a memory that also names KAgent adds nothing.
        assert_eq!(assemble("", &["kagent".to_string()], &[], &[], &[]), ["KAgent", "kagentd", "Claude Code"]);
    }

    #[test]
    fn capitalized_words_are_names_not_sentence_starts() {
        let core = "Address the owner as Marko.\nThe owner wants answers in English.\nPrinter: HP LaserJet in the hallway.\n\
            Router: MikroTik hEX at 192.168.88.1. Note: KDE Connect works.\nSometimes the printer jams; (Miha) called twice. Miha again.\n";
        // Most frequent first, then in order of appearance. "English" is a capitalized word
        // in the middle of a sentence: harmless in a vocabulary. "HP" is too short.
        assert_eq!(capitalized(core), ["Miha", "Marko", "English", "LaserJet", "MikroTik", "hEX", "KDE", "Connect"]);
        assert!(capitalized("").is_empty() && capitalized("nothing to hear.").is_empty());
    }
}
