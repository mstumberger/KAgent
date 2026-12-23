//! A card nobody answered (bots.md section 4.1): a card that waited `unansweredAfterMin` minutes gets ONE line in the chat, never its content.
//!
//! What is here: the kinds a line names, the text of the lines, the small file of the cards already told (so a restart never repeats a
//! line), the gathering of a burst, and the wait of one card (`ToChat::unanswered`). Time is the bot's `Clock`, never a loop of sleeps.

use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;

use super::settings::write_private;

/// Of one gathering at most this many messages are sent; the rest are one "and N more" line.
pub const MAX_LINES: usize = 3;
/// A card at its limit waits this long so that the cards of one burst go out together.
pub const GATHER: Duration = Duration::from_secs(20);
/// The ids told that are remembered.
const KEPT: usize = 500;
/// Two gatherings are at least this far apart: cards that come in between wait for the next one (bots.md section 4.1, "Bursts").
pub const MIN_BETWEEN: Duration = Duration::from_secs(5 * 60);
/// Of all gatherings together at most this many messages go out in a rolling hour, the closing "and N more" line included.
pub const MAX_PER_HOUR: usize = 6;
/// The hour of `MAX_PER_HOUR`.
const HOUR: Duration = Duration::from_secs(3600);
/// Cards held for the next gathering; more are only counted.
const QUEUE_MAX: usize = 16;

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
    /// It cannot be told (the record of the session could not be read): the line names no kind rather than a guess.
    Unknown,
}

impl Source {
    fn phrase(self) -> &'static str {
        match self {
            Self::OutsideAgent => "an outside agent",
            Self::Subagent => "a subagent",
            Self::Worker => "a worker",
            Self::Task => "a scheduled task",
            Self::Conversation => "a conversation",
            Self::Unknown => "",
        }
    }
}

/// The line of one card: its kind, how long, its short id. Nothing of the card's content.
pub fn line(source: Source, minutes: u32, id: &str) -> String {
    let short: String = id.chars().take(8).collect();
    if source == Source::Unknown {
        return format!("A card has waited over {minutes} min for your answer (id {short}). Answer it in KAgent; nothing happens until you do.");
    }
    format!("A card from {} has waited over {minutes} min for your answer (id {short}). Answer it in KAgent; nothing happens until you do.", source.phrase())
}

/// The line after the ones sent.
pub fn more_line(n: usize) -> String {
    if n == 1 { "and 1 more card waits for you in KAgent.".into() } else { format!("and {n} more cards wait for you in KAgent.") }
}

/// The closing line when no line of a card is sent before it (the budget of the hour is nearly used).
pub fn waiting_line(n: usize) -> String {
    if n == 1 { "1 card waits for you in KAgent.".into() } else { format!("{n} cards wait for you in KAgent.") }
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
/// then one "and N more" line that counts the rest, `extra` (cards that were only counted) included. At most `budget` messages (at least 1):
/// when more would be needed the last one is a closing line that counts every card without a line. Nothing of a card's content is in a count.
pub fn compose(batch: &[Waiting], extra: usize, budget: usize) -> Vec<String> {
    let mut lines: Vec<(String, usize)> = Vec::new();
    let ruled = batch.iter().filter(|w| w.ruled).count();
    if ruled > 0 {
        lines.push((super::agent::CARD_IN_WINDOW.to_string(), ruled));
    }
    let room = MAX_LINES.saturating_sub(lines.len());
    lines.extend(batch.iter().filter(|w| !w.ruled).take(room).map(|w| (line(w.source, w.minutes, &w.id), 1)));
    let total = batch.len() + extra;
    let more = total - lines.iter().map(|l| l.1).sum::<usize>();
    let mut out: Vec<String> = lines.iter().map(|l| l.0.clone()).collect();
    if more > 0 {
        out.push(more_line(more));
    }
    if out.len() <= budget.max(1) {
        return out;
    }
    let keep = budget.max(1).saturating_sub(1).min(lines.len());
    let rest = total - lines[..keep].iter().map(|l| l.1).sum::<usize>();
    let mut out: Vec<String> = lines[..keep].iter().map(|l| l.0.clone()).collect();
    out.push(if keep == 0 { waiting_line(rest) } else { more_line(rest) });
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
    /// Marked as told and queued; `gather` when the caller is the one that ends the gathering, after `wait` (the pause of a gathering, or
    /// longer when the last gathering was less than `MIN_BETWEEN` ago).
    Queued { gather: bool, wait: Duration },
}

/// The end of a gathering.
#[derive(Debug, PartialEq, Eq)]
pub enum Take {
    /// These messages go out now (they are already counted against the hour).
    Send(Vec<String>),
    /// The hour's budget is used: nothing is dropped, ask again after this long.
    Wait(Duration),
}

#[derive(Default)]
struct State {
    saved: Saved,
    queue: Vec<Waiting>,
    /// Cards that came while the queue was full: only counted, told in the "and N more" line. Lost on a restart, on purpose.
    extra: usize,
    gathering: bool,
    last_end: Option<Instant>,
    /// When each message of the rolling hour was sent (at most `MAX_PER_HOUR`).
    sent: VecDeque<Instant>,
}

#[derive(Default)]
pub struct Unanswered {
    /// Empty: nothing is written (a bot made without a folder).
    path: PathBuf,
    state: Mutex<State>,
    /// A cancel token per card that waits for its limit, so a card answered meanwhile ends its wait at once.
    waits: Mutex<HashMap<String, CancellationToken>>,
}

impl Unanswered {
    pub fn load(config_dir: &Path) -> Self {
        let path = config_dir.join("telegram-unanswered.json");
        let saved = match std::fs::read(&path) {
            Ok(raw) => serde_json::from_slice(&raw).unwrap_or_else(|e| {
                // A file that cannot be read is put aside, never overwritten by the next card.
                let aside = path.with_extension(format!("json.damaged-{}", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())));
                tracing::warn!("{}: not read ({e}), kept as {}; no card is known as told", path.display(), aside.display());
                if let Err(e) = std::fs::rename(&path, &aside) {
                    tracing::warn!("{}: not set aside: {e}", path.display());
                }
                Saved::default()
            }),
            Err(_) => Saved::default(),
        };
        Self { path, state: Mutex::new(State { saved, ..State::default() }), waits: Mutex::default() }
    }

    /// Mark the card as told (written before anything is sent, so a failed send is not repeated) and queue it.
    pub fn submit(&self, waiting: Waiting, now: Instant) -> Submit {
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
        if state.queue.len() < QUEUE_MAX {
            state.queue.push(waiting);
        } else {
            state.extra = state.extra.saturating_add(1);
        }
        let gather = !state.gathering;
        state.gathering = true;
        let wait = GATHER.max(state.last_end.map_or(Duration::ZERO, |end| (end + MIN_BETWEEN).saturating_duration_since(now)));
        Submit::Queued { gather, wait }
    }

    /// The end of a gathering: the messages of what waited, within what is left of the hour's budget, or how long to wait for it.
    pub fn take(&self, now: Instant) -> Take {
        let mut state = self.state.lock().unwrap();
        while state.sent.front().is_some_and(|at| now.saturating_duration_since(*at) >= HOUR) {
            state.sent.pop_front();
        }
        let budget = MAX_PER_HOUR.saturating_sub(state.sent.len());
        if budget == 0 {
            let oldest = state.sent.front().copied().unwrap_or(now);
            return Take::Wait((oldest + HOUR).saturating_duration_since(now).max(Duration::from_secs(1)));
        }
        let (batch, extra) = (std::mem::take(&mut state.queue), std::mem::take(&mut state.extra));
        state.gathering = false;
        let texts = compose(&batch, extra, budget);
        if !texts.is_empty() {
            state.last_end = Some(now);
            state.sent.extend(texts.iter().map(|_| now));
        }
        Take::Send(texts)
    }

    /// Nobody is paired any more: nothing waits for a chat.
    pub fn discard(&self) {
        let mut state = self.state.lock().unwrap();
        state.gathering = false;
        state.extra = 0;
        state.queue.clear();
    }

    /// A card starts its wait: the token that ends it early.
    pub fn watch(&self, id: &str) -> CancellationToken {
        let token = CancellationToken::new();
        self.waits.lock().unwrap().insert(id.to_string(), token.clone());
        token
    }

    /// The card was answered: its wait ends at once (the wait removes itself with `done`).
    pub fn resolved(&self, id: &str) {
        if let Some(token) = self.waits.lock().unwrap().get(id) {
            token.cancel();
        }
    }

    /// The wait of the card is over, whatever the way.
    pub fn done(&self, id: &str) {
        self.waits.lock().unwrap().remove(id);
    }

    /// How many cards are waiting for their limit.
    #[cfg(test)]
    pub fn waiting(&self) -> usize {
        self.waits.lock().unwrap().len()
    }
}

#[cfg(test)]
mod tests;
