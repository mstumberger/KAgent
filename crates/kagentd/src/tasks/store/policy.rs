//! What a task does with a time that cannot simply start a run, and the record of every time that did not (automations.md section 10).
//! `decide` is pure: it is given the clock, it reads no store. `TaskStore::claim` asks it; event triggers can use the same types.

use chrono::{DateTime, Duration, Local};
use serde::{Deserialize, Serialize};

use super::Task;

/// How old the oldest missed time may be for `catch_up_one` to still start a run.
pub const CATCH_UP_WINDOW: Duration = Duration::hours(24);
/// The longest `cooldownSec` (7 days).
pub const MAX_COOLDOWN_SEC: u32 = 604_800;

/// What becomes of a time that is late.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Missed {
    #[default]
    Skip,
    CatchUpOne,
}

/// What becomes of a time that comes while the last run still goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Overlap {
    #[default]
    Skip,
    QueueOne,
}

/// The moment of the last run a cooldown is counted from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CooldownFrom {
    #[default]
    Start,
    Finish,
}

/// The policy of a task. The default is what a task without one does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct Policy {
    pub missed: Missed,
    pub overlap: Overlap,
    #[serde(alias = "cooldown_sec")]
    pub cooldown_sec: u32,
    #[serde(alias = "cooldown_from")]
    pub cooldown_from: CooldownFrom,
    #[serde(alias = "failed_counts")]
    pub failed_counts: bool,
}

impl Default for Policy {
    fn default() -> Self {
        Self { missed: Missed::Skip, overlap: Overlap::Skip, cooldown_sec: 0, cooldown_from: CooldownFrom::Start, failed_counts: true }
    }
}

impl Policy {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    pub fn check(&self) -> Result<(), String> {
        if self.cooldown_sec > MAX_COOLDOWN_SEC {
            return Err(format!("cooldownSec must be between 0 and {MAX_COOLDOWN_SEC}, not {}", self.cooldown_sec));
        }
        Ok(())
    }

    /// The whole policy in plain words, for a list and an approval card.
    pub fn describe(&self) -> String {
        let missed = match self.missed {
            Missed::Skip => "skip it",
            Missed::CatchUpOne => "run once when possible",
        };
        let overlap = match self.overlap {
            Overlap::Skip => "skip this time",
            Overlap::QueueOne => "run once after it",
        };
        let pause = match self.cooldown_sec {
            0 => "no pause between runs".to_string(),
            sec => {
                let from = match self.cooldown_from {
                    CooldownFrom::Start => "start",
                    CooldownFrom::Finish => "finish",
                };
                let failed = if self.failed_counts { "a failed run counts" } else { "a failed run does not count" };
                format!("pause {} from the last {from} ({failed})", span(sec))
            }
        };
        format!("missed time: {missed}; last run still going: {overlap}; {pause}")
    }
}

fn span(sec: u32) -> String {
    if sec.is_multiple_of(60) { format!("{} min", sec / 60) } else { format!("{sec} s") }
}

/// A change of a task: the new policy, and whether a kept time still applies (automations.md section 10, rule 7: a pause, "done", a
/// new schedule or another `overlap` drops it, so nothing is replayed).
pub(super) fn change(task: &mut Task, policy: Option<Policy>, moved: bool) -> Result<(), String> {
    if let Some(policy) = policy {
        policy.check()?;
        task.policy = policy;
    }
    if !task.enabled || moved || task.policy.overlap != Overlap::QueueOne {
        task.queued_slot = None;
    }
    Ok(())
}

/// Why a due time did not (only) start a run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Word {
    Missed,
    Overlap,
    Cooldown,
    /// Missed, and older than the catch-up window.
    TooOld,
    /// The workflow is gone or invalid.
    NotUsable,
    /// The engine refused the start.
    Refused,
    /// Kept: it starts when the last run ends.
    Queued,
    /// One run for the missed times.
    CaughtUp,
    // Of an event of a trigger (triggers.md section 5):
    /// A filter of the trigger says no.
    Filtered,
    /// The most runs of a day were started.
    DailyLimit,
    /// The same event was claimed before.
    Duplicate,
    /// The same event was claimed before, with other contents.
    PayloadMismatch,
    /// The workflow is not the one the owner approved.
    DefinitionChanged,
    /// The permission mode allows more than when the owner approved it.
    PermissionWider,
    /// A field of the event failed its rule.
    InvalidEvent,
    /// Too many runs that started each other.
    ChainLimit,
    // Of a message of a mailbox watch (mail-watch.md section 9):
    /// The message cannot be read as one, or has not exactly one sender.
    InvalidMessage,
    /// The message is larger than what is fetched.
    TooLarge,
    /// More new messages at once than one look reads.
    TooMany,
    /// The message was claimed and its reading failed.
    Failed,
}

impl std::fmt::Display for Word {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Missed => "missed",
            Self::Overlap => "overlap",
            Self::Cooldown => "cooldown",
            Self::TooOld => "too_old",
            Self::NotUsable => "not_usable",
            Self::Refused => "refused",
            Self::Queued => "queued",
            Self::CaughtUp => "caught_up",
            Self::Filtered => "filtered",
            Self::DailyLimit => "daily_limit",
            Self::Duplicate => "duplicate",
            Self::PayloadMismatch => "payload_mismatch",
            Self::DefinitionChanged => "definition_changed",
            Self::PermissionWider => "permission_wider",
            Self::InvalidEvent => "invalid_event",
            Self::ChainLimit => "chain_limit",
            Self::InvalidMessage => "invalid_message",
            Self::TooLarge => "too_large",
            Self::TooMany => "too_many",
            Self::Failed => "failed",
        })
    }
}

/// One record of the decision log.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Decision {
    /// When it was decided.
    pub at: DateTime<Local>,
    /// The time that was due.
    pub slot: DateTime<Local>,
    pub decision: Word,
    pub reason: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub count: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run: Option<String>,
    /// The key of the event, of a trigger's decision.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
}

/// The last run of a task.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Last {
    pub started: DateTime<Local>,
    /// None while it goes.
    pub finished: Option<DateTime<Local>>,
    /// It ended failed, timed out, cancelled or stopped.
    pub failed: bool,
}

/// What a task has running outside the store: the workflow runs of its schedule.
#[derive(Debug, Clone, Default)]
pub struct Other {
    /// The run that is not final: its id, and what to say about it.
    pub going: Option<(String, String)>,
    pub last: Option<Last>,
}

/// A time that is due.
#[derive(Debug, Clone, Copy)]
pub struct Due {
    pub slot: DateTime<Local>,
    /// Later than this it is missed.
    pub on_time: Duration,
    /// How many times of the schedule have passed from `slot` up to now.
    pub times: u32,
}

/// What to do with a due time.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Tick {
    /// Start a run; `caught_up` is the number of missed times it stands for (0: the time is on time).
    Start { caught_up: u32 },
    Skip(Word, String),
    /// Keep the time until the last run ends.
    Queue(String),
    /// A kept time that cannot start yet.
    Wait,
}

/// The tests in their order: missed, overlap, cooldown; the first that says no decides. `running` is what still goes, in words.
/// `queued`: `due` is the kept time, which is never missed and waits instead of being dropped.
pub fn decide(now: DateTime<Local>, due: &Due, running: Option<&str>, last: Option<&Last>, policy: &Policy, queued: bool) -> Tick {
    if queued {
        return if running.is_some() || cooling(now, last, policy).is_some() { Tick::Wait } else { Tick::Start { caught_up: 0 } };
    }
    let mut caught_up = 0;
    if now - due.slot > due.on_time {
        match policy.missed {
            Missed::Skip => return Tick::Skip(Word::Missed, "the daemon was down or busy".into()),
            Missed::CatchUpOne if now - due.slot > CATCH_UP_WINDOW => {
                return Tick::Skip(Word::TooOld, format!("the oldest missed time is more than {} hours old", CATCH_UP_WINDOW.num_hours()));
            }
            Missed::CatchUpOne => caught_up = due.times.max(1),
        }
    }
    if let Some(what) = running {
        return match policy.overlap {
            Overlap::Skip => Tick::Skip(Word::Overlap, what.to_string()),
            Overlap::QueueOne => Tick::Queue(what.to_string()),
        };
    }
    match cooling(now, last, policy) {
        Some(why) => Tick::Skip(Word::Cooldown, why),
        None => Tick::Start { caught_up },
    }
}

/// Why the pause after the last run is not over, if it is not.
fn cooling(now: DateTime<Local>, last: Option<&Last>, policy: &Policy) -> Option<String> {
    if policy.cooldown_sec == 0 {
        return None;
    }
    let last = last.filter(|l| policy.failed_counts || !l.failed)?;
    let (from, word) = match policy.cooldown_from {
        CooldownFrom::Start => (Some(last.started), "started"),
        CooldownFrom::Finish => (last.finished, "finished"),
    };
    let Some(from) = from else { return Some("the last run has not finished".into()) };
    let until = from + Duration::seconds(i64::from(policy.cooldown_sec));
    (now < until).then(|| format!("less than {} since the last run {word}; free from {}", span(policy.cooldown_sec), until.format("%a %H:%M")))
}

#[cfg(test)]
#[path = "policy_tests.rs"]
mod tests;
