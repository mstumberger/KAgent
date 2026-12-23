//! A card nobody answered (bots.md section 4.1): a card that waited `unansweredAfterMin` minutes gets ONE line in the chat, never its content.
//!
//! What is here: the kinds a line names, the text of the lines, the small file of the cards already told (so a restart never repeats a
//! line), the gathering of a burst, and the wait of one card (`ToChat::unanswered`). Time is the bot's `Clock`, never a loop of sleeps.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

use kagent_core::permission::ApprovalRequest;
use serde::{Deserialize, Serialize};

use super::forward::ToChat;
use super::settings::{write_private, TelegramSection};

/// Of one gathering at most this many messages are sent; the rest are one "and N more" line.
pub const MAX_LINES: usize = 3;
/// A card at its limit waits this long so that the cards of one burst go out together.
pub const GATHER: Duration = Duration::from_secs(20);
/// The ids told that are remembered.
const KEPT: usize = 500;

/// Who raised the card, as a kind and nothing more: no name is ever sent (bots.md section 4.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    OutsideAgent,
    Subagent,
    /// A subagent of a workflow run.
    Worker,
    Task,
    /// The owner's own conversation (the window, voice, an alert investigation).
    Conversation,
}

impl Source {
    fn phrase(self) -> &'static str {
        match self {
            Self::OutsideAgent => "an outside agent",
            Self::Subagent => "a subagent",
            Self::Worker => "a worker",
            Self::Task => "a scheduled task",
            Self::Conversation => "a conversation",
        }
    }
}

/// The line of one card: its kind, how long, its short id. Nothing of the card's content.
pub fn line(source: Source, minutes: u32, id: &str) -> String {
    let short: String = id.chars().take(8).collect();
    format!("A card from {} has waited over {minutes} min for your answer (id {short}). Answer it in KAgent; nothing happens until you do.", source.phrase())
}

/// The line after the ones sent.
pub fn more_line(n: usize) -> String {
    if n == 1 { "and 1 more card waits for you in KAgent.".into() } else { format!("and {n} more cards wait for you in KAgent.") }
}

/// A card at its limit, waiting for the gathering to end.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Waiting {
    pub id: String,
    pub source: Source,
    pub minutes: u32,
    /// The card's conversation is under a project's rule: only the sentence of the window goes (routes.md section 12.12.5).
    pub ruled: bool,
}

/// The messages of one gathering: the sentence of the window once for all ruled cards, then a line per card, at most `MAX_LINES` in all,
/// then one "and N more" line.
pub fn compose(batch: &[Waiting]) -> Vec<String> {
    let mut out = Vec::new();
    if batch.iter().any(|w| w.ruled) {
        out.push(super::agent::CARD_IN_WINDOW.to_string());
    }
    let plain: Vec<&Waiting> = batch.iter().filter(|w| !w.ruled).collect();
    let room = MAX_LINES.saturating_sub(out.len());
    out.extend(plain.iter().take(room).map(|w| line(w.source, w.minutes, &w.id)));
    if plain.len() > room {
        out.push(more_line(plain.len() - room));
    }
    out
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
struct Saved {
    /// The ids of the cards told, oldest first.
    told: Vec<String>,
}

/// What `submit` did.
#[derive(Debug, PartialEq, Eq)]
pub enum Submit {
    /// Told before (in this run of the daemon or an earlier one): nothing more.
    Duplicate,
    /// Marked as told and queued; `gather` when the caller is the one that ends the gathering.
    Queued { gather: bool },
}

#[derive(Default)]
struct State {
    saved: Saved,
    queue: Vec<Waiting>,
    gathering: bool,
}

#[derive(Default)]
pub struct Unanswered {
    /// Empty: nothing is written (a bot made without a folder).
    path: PathBuf,
    state: Mutex<State>,
}

impl Unanswered {
    pub fn load(config_dir: &Path) -> Self {
        let path = config_dir.join("telegram-unanswered.json");
        let saved = match std::fs::read(&path) {
            Ok(raw) => serde_json::from_slice(&raw).unwrap_or_else(|e| {
                tracing::warn!("{}: not read, so no card is known as told: {e}", path.display());
                Saved::default()
            }),
            Err(_) => Saved::default(),
        };
        Self { path, state: Mutex::new(State { saved, ..State::default() }) }
    }

    /// Mark the card as told (written before anything is sent, so a failed send is not repeated) and queue it.
    pub fn submit(&self, waiting: Waiting) -> Submit {
        let mut state = self.state.lock().unwrap();
        if state.saved.told.contains(&waiting.id) {
            return Submit::Duplicate;
        }
        state.saved.told.push(waiting.id.clone());
        let over = state.saved.told.len().saturating_sub(KEPT);
        state.saved.told.drain(..over);
        if !self.path.as_os_str().is_empty() {
            let bytes = serde_json::to_vec_pretty(&state.saved).unwrap_or_default();
            if let Err(e) = write_private(&self.path, bytes) {
                tracing::warn!("telegram: the cards told could not be saved: {e:#}");
            }
        }
        state.queue.push(waiting);
        let gather = !state.gathering;
        state.gathering = true;
        Submit::Queued { gather }
    }

    /// The end of a gathering: what waited.
    pub fn take(&self) -> Vec<Waiting> {
        let mut state = self.state.lock().unwrap();
        state.gathering = false;
        std::mem::take(&mut state.queue)
    }
}

impl ToChat {
    /// One card: wait the limit, look again, and queue its line (bots.md section 4.1).
    pub(super) async fn unanswered(&self, card: ApprovalRequest) {
        let section = self.bots.section();
        if !self.on(&section) || self.bots.bot.is_working(&card.session_id) {
            return;
        }
        let minutes = section.unanswered_after_min;
        self.bots.clock.sleep(Duration::from_secs(u64::from(minutes) * 60)).await;
        // Everything is asked again: the owner may have answered, switched the line off or unpaired meanwhile.
        let section = self.bots.section();
        if !self.on(&section) || self.bots.bot.is_working(&card.session_id) {
            return;
        }
        if !self.bots.agent.pending().iter().any(|p| p.request_id == card.request_id) {
            return;
        }
        let ruled = self.bots.agent.withheld(&card.session_id).await;
        // A card the chat has had since the forward delay (with its buttons, or the sentence of the window) needs no second line.
        let forwarded = section.forward_approvals && u64::from(section.approval_forward_sec) <= u64::from(minutes) * 60 && (ruled || self.goes(&card));
        if forwarded {
            return;
        }
        let source = if card.agent.is_some() { Source::OutsideAgent } else { self.bots.agent.source_of(&card.session_id).await };
        match self.bots.unanswered.submit(Waiting { id: card.request_id.clone(), source, minutes, ruled }) {
            Submit::Duplicate | Submit::Queued { gather: false } => {}
            Submit::Queued { gather: true } => {
                self.bots.clock.sleep(GATHER).await;
                let batch = self.bots.unanswered.take();
                let Some(pairing) = self.bots.served() else { return };
                tracing::info!(cards = batch.len(), "telegram: cards nobody answered are announced");
                for text in compose(&batch) {
                    self.bots.bot.say(pairing.chat_id, &text).await;
                }
            }
        }
    }

    fn on(&self, section: &TelegramSection) -> bool {
        section.notify_unanswered && self.bots.served().is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn w(id: &str, ruled: bool) -> Waiting {
        Waiting { id: id.into(), source: Source::Subagent, minutes: 15, ruled }
    }

    #[test]
    fn the_line_names_a_kind_the_time_and_a_short_id_only() {
        assert_eq!(
            line(Source::OutsideAgent, 15, "0123456789abcdef"),
            "A card from an outside agent has waited over 15 min for your answer (id 01234567). Answer it in KAgent; nothing happens until you do."
        );
        for (source, phrase) in [(Source::Subagent, "a subagent"), (Source::Worker, "a worker"), (Source::Task, "a scheduled task"), (Source::Conversation, "a conversation")] {
            assert!(line(source, 1, "x").contains(&format!("from {phrase} has")));
        }
    }

    #[test]
    fn a_burst_is_three_messages_and_one_more_line() {
        let batch: Vec<Waiting> = (0..6).map(|n| w(&format!("id{n}"), false)).collect();
        let out = compose(&batch);
        assert_eq!(out.len(), 4, "{out:?}");
        assert_eq!(out[3], "and 3 more cards wait for you in KAgent.");
        assert_eq!(compose(&batch[..4])[3], "and 1 more card waits for you in KAgent.");
        assert_eq!(compose(&batch[..3]).len(), 3, "no more line when all fit");
        let mixed = [w("a", true), w("b", true), w("c", false), w("d", false), w("e", false)];
        let out = compose(&mixed);
        assert_eq!(out[0], super::super::agent::CARD_IN_WINDOW, "all ruled cards are one sentence");
        assert_eq!(out.len(), 4, "{out:?}");
        assert!(out[1].contains("id c") && out[2].contains("id d"), "{out:?}");
        assert_eq!(out[3], "and 1 more card waits for you in KAgent.");
    }

    #[test]
    fn a_card_is_told_once_also_after_a_restart_and_the_list_is_bounded_and_private() {
        let dir = tempfile::tempdir().unwrap();
        let first = Unanswered::load(dir.path());
        assert_eq!(first.submit(w("r1", false)), Submit::Queued { gather: true });
        assert_eq!(first.submit(w("r2", false)), Submit::Queued { gather: false }, "one gathering at a time");
        assert_eq!(first.submit(w("r1", false)), Submit::Duplicate);
        assert_eq!(first.take().len(), 2);
        let again = Unanswered::load(dir.path());
        assert_eq!(again.submit(w("r1", false)), Submit::Duplicate, "a restart does not tell it again");
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(dir.path().join("telegram-unanswered.json")).unwrap().permissions().mode() & 0o777, 0o600);
        for n in 0..KEPT + 20 {
            again.submit(w(&format!("n{n}"), false));
        }
        let raw: Saved = serde_json::from_slice(&std::fs::read(dir.path().join("telegram-unanswered.json")).unwrap()).unwrap();
        assert_eq!(raw.told.len(), KEPT);
        assert_eq!(raw.told.last().unwrap(), &format!("n{}", KEPT + 19));
    }
}
