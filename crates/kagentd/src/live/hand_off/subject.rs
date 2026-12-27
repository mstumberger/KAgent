//! The outcome the owner was told last, and his next words about it (factory.md section 6.6): later, a question, or the spoken go,
//! which is read back first and needs his own second go. Security work: a spoken word starts Claude Code in his project, so only his
//! transcript after the outcome counts, never the call's words or any text of a plan, a ticket or a tool result.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use super::interview::{read, Reply, Said as Read, NOT_SAID, POLL};
use super::words::{self, Match};
use crate::live::approve::{classify_for, Answer};
use crate::tickets::desk::go::Caller;
use crate::tickets::desk::{Desk, Phase as DeskPhase};
use crate::tickets::outcome::{Event, Outcome};
use crate::tickets::{Kind, Tickets};

/// An outcome that waits for his answer holds the next one back this long at most.
pub const ANSWER_WAIT: Duration = Duration::from_secs(60);
/// A go with no outcome to go to.
pub const NO_SUBJECT: &str = "nothing waits for a spoken go: the owner clicks Go on the ticket in the window. Nothing started.";
/// Words that mean go, besides a yes.
const GO: [&str; 8] = ["go", "build", "start", "gremo", "začni", "zacni", "naredi", "daj"];
/// Words of a question about the outcome.
const ABOUT: [&str; 15] = ["what", "show", "change", "changed", "changes", "tell", "details", "which", "explain", "kaj", "pokaži", "pokazi", "povej", "spremenil", "spremembe"];
const ABOUT_WORDS: usize = 12;
/// Words that turn a go into its opposite wherever they stand ("please do not start that one now"; `norm` splits "don't").
const NOT: [&str; 16] = ["not", "no", "never", "don", "dont", "without", "wait", "hold", "until", "ne", "ni", "nikar", "nikoli", "brez", "počakaj", "pocakaj"];
/// The go after the read-back is a short answer: anything longer is read back again.
const SECOND_GO_WORDS: usize = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Said {
    Later,
    Go,
    About,
    Other,
}

/// What an utterance says about the outcome. No wins over yes ("no, don't build it").
pub fn classify(text: &str) -> Said {
    let w = words::norm(text);
    if w.is_empty() {
        return Said::Other;
    }
    // A no is a short answer; "make it stop flickering when it opens" is a new wish.
    if super::fields::is_stop(text) || (w.len() <= 5 && classify_for(text, false, "") == Some(Answer::No)) {
        return Said::Later;
    }
    // A go with a "not" in it is none, however long the sentence is.
    let go_word = w.iter().any(|x| GO.contains(&x.as_str()));
    if go_word && w.iter().any(|x| NOT.contains(&x.as_str())) {
        return Said::Later;
    }
    // A question that holds a go word ("what do you build first?") is a question.
    if w.len() <= ABOUT_WORDS && w.first().is_some_and(|x| ABOUT.contains(&x.as_str())) {
        return Said::About;
    }
    if classify_for(text, false, "") == Some(Answer::Yes) || (w.len() <= 8 && go_word) {
        return Said::Go;
    }
    if w.len() <= ABOUT_WORDS && w.iter().any(|x| ABOUT.contains(&x.as_str())) {
        return Said::About;
    }
    Said::Other
}

/// Where the subject stands in the live turns (as an interview question, section 4.6).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    Asked,
    Open,
    Answering,
}

/// Where the owner's words stood when the outcome was told (or read back): his answer is what he said after it. By position, so a
/// "go" he said before counts for nothing even when he says the same word again.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Mark {
    /// His stored utterances then.
    stored: usize,
    /// The words of his turn in progress then (stored later as the next utterance; still before the outcome).
    heard: String,
}

fn owner_texts(r: &Read) -> Vec<String> {
    r.messages.iter().filter(|m| crate::tickets::context::is_owner(m)).map(|m| m.content.trim().to_string()).filter(|t| !t.is_empty()).collect()
}

fn mark_of(r: &Read) -> Mark {
    Mark { stored: owner_texts(r).len(), heard: words::key(&r.heard) }
}

/// What he said after `mark`: stored utterances after it (the piece in progress at the mark left out) and his turn in progress.
fn after(mark: &Mark, r: &Read) -> Vec<String> {
    let before = |text: &str| {
        let k = words::key(text);
        !mark.heard.is_empty() && (k == mark.heard || k.starts_with(&format!("{} ", mark.heard)) || mark.heard.starts_with(&format!("{k} ")))
    };
    let mut out: Vec<String> = owner_texts(r).into_iter().skip(mark.stored).collect();
    if out.first().is_some_and(|t| before(t)) {
        out.remove(0);
    }
    let heard = words::key(&r.heard);
    if !heard.is_empty() {
        if mark.heard.is_empty() || !heard.starts_with(&mark.heard) {
            out.push(r.heard.clone());
        } else if let Some(rest) = heard.strip_prefix(&mark.heard).map(str::trim).filter(|x| !x.is_empty()) {
            out.push(rest.to_string());
        }
    }
    out
}

#[derive(Debug, Clone)]
struct Subject {
    o: Outcome,
    mark: Mark,
    phase: Phase,
    called: bool,
    /// The go was read back: the next go starts the build.
    read_back: bool,
    at: Instant,
}

/// The subject of each live session.
#[derive(Default)]
pub struct Subjects {
    map: Mutex<HashMap<String, Subject>>,
}

pub fn global() -> &'static Subjects {
    static ONE: OnceLock<Subjects> = OnceLock::new();
    ONE.get_or_init(Subjects::default)
}

/// Where the owner's words stand now.
pub async fn snapshot(hub: &Tickets, session: &str, heard: &str) -> Mark {
    let heard = heard.to_string();
    mark_of(&read(hub, session, &move || heard.clone()).await)
}

impl Subjects {
    /// The outcome told to `session` now; `mark`: where the owner's words stand at this moment.
    pub fn set(&self, session: &str, o: Outcome, mark: Mark) {
        self.map.lock().unwrap().insert(session.to_string(), Subject { o, mark, phase: Phase::Asked, called: false, read_back: false, at: Instant::now() });
    }

    /// The turn that told the outcome is over: his answer is what he says after `mark` (live voice, `returns::told_turn_over`).
    pub fn remark(&self, session: &str, mark: Mark) {
        if let Some(s) = self.map.lock().unwrap().get_mut(session) {
            s.mark = mark;
        }
    }

    /// Another question was asked (a spoken confirmation, a card): the outcome is no longer what his words answer.
    pub fn end(&self, session: &str) {
        self.map.lock().unwrap().remove(session);
    }

    /// An outcome waits for his answer: the next one is held (at most `ANSWER_WAIT`).
    pub fn waits(&self, session: &str) -> bool {
        self.map.lock().unwrap().get(session).is_some_and(|s| s.at.elapsed() < ANSWER_WAIT)
    }

    pub fn called(&self, session: &str) {
        if let Some(s) = self.map.lock().unwrap().get_mut(session) {
            s.called = true;
        }
    }

    pub fn heard(&self, session: &str) {
        if let Some(s) = self.map.lock().unwrap().get_mut(session).filter(|s| s.phase == Phase::Open) {
            s.phase = Phase::Answering;
        }
    }

    /// A live turn ended: he spoke of something else (no `hand_off` in his turn), so the outcome is no longer the subject.
    pub fn turn_end(&self, session: &str) {
        let mut map = self.map.lock().unwrap();
        let Some(s) = map.get_mut(session) else { return };
        let called = std::mem::take(&mut s.called);
        match s.phase {
            Phase::Asked => s.phase = Phase::Open,
            Phase::Answering if !called => {
                map.remove(session);
            }
            _ => {}
        }
    }

    #[cfg(test)]
    pub fn has(&self, session: &str) -> bool {
        self.map.lock().unwrap().contains_key(session)
    }

    /// A `hand_off` call: `Some` when it is about the outcome (or a go with none), `None` when the interview takes the words.
    pub async fn resolve(&self, desk: &Desk, hub: &Tickets, session: &str, call: &str, heard: &(dyn Fn() -> String + Send + Sync), wait: Duration) -> Option<Reply> {
        let class = classify(call);
        let Some(s) = self.map.lock().unwrap().get(session).cloned() else {
            return (class == Said::Go && words::norm(call).len() <= 3).then(|| Reply::NotDone { output: NO_SUBJECT.into() });
        };
        if class == Said::Other {
            self.end(session);
            return None;
        }
        // His words after the outcome (or the read-back), never the call's: wait for the transcript as an interview answer does.
        let deadline = Instant::now() + wait;
        let (text, said) = loop {
            let said = read(hub, session, heard).await;
            let pool = after(&s.mark, &said);
            match words::best(&words::candidates(&pool), call) {
                Match::Full(t) => break (t, said),
                Match::Half(t) if Instant::now() >= deadline => break (t, said),
                _ if Instant::now() >= deadline => return Some(Reply::NotDone { output: NOT_SAID.into() }),
                _ => tokio::time::sleep(POLL).await,
            }
        };
        let key = s.o.key.clone();
        let known = mark_of(&said);
        match classify(&text) {
            Said::Later => {
                self.end(session);
                let say = if s.o.event == Event::SelfPlans {
                    "The plans wait on their tickets.".to_string()
                } else if s.read_back {
                    format!("I did not start {key}: it waits for your go on its ticket.")
                } else {
                    format!("{key} waits on its ticket.")
                };
                Some(Reply::Later { say })
            }
            Said::About => {
                self.again(session, &s.o.id, known, false);
                let more = match (s.o.ruled, s.o.event) {
                    (true, _) => String::new(),
                    (_, Event::PlanReady | Event::PlanFailed) => format!(" The whole plan is on {key} in the window."),
                    (_, Event::ResearchReady | Event::ResearchFailed) => format!(" The whole report is on {key} in the window."),
                    (_, Event::SelfPlans) => " Each plan is on its ticket in the window.".to_string(),
                    _ => " The diff is on the run's board.".to_string(),
                };
                Some(Reply::About { say: format!("{}{more}", s.o.spoken()) })
            }
            Said::Go => {
                let sure = words::norm(&text).len() <= SECOND_GO_WORDS;
                Some(self.go(desk, session, &s, known, sure).await)
            }
            Said::Other => {
                self.end(session);
                None
            }
        }
    }

    /// The subject waits for his next utterance again (after a question about it, or the read-back).
    fn again(&self, session: &str, id: &str, mark: Mark, read_back: bool) {
        if let Some(s) = self.map.lock().unwrap().get_mut(session).filter(|s| s.o.id == id) {
            s.mark = mark;
            s.phase = Phase::Asked;
            s.read_back = read_back;
            s.at = Instant::now();
        }
    }

    async fn go(&self, desk: &Desk, session: &str, s: &Subject, known: Mark, sure: bool) -> Reply {
        let key = s.o.key.clone();
        if let Err(why) = may_go(desk, &s.o) {
            self.end(session);
            return Reply::Window { say: format!("{key} needs your click in the window: {why}.") };
        }
        if !s.read_back || !sure {
            self.again(session, &s.o.id, known, true);
            return Reply::Confirm { say: format!("I start building {key} by the plan you heard. Say go, or no.") };
        }
        self.end(session);
        let hash = s.o.plan_hash.clone().unwrap_or_default();
        match desk.go(&key, &hash, Caller::OwnerVoice).await {
            Ok(view) if view.go_waits => Reply::Window { say: format!("{key} waits for a free run: too many are going on. I start it by itself when one ends.") },
            Ok(view) => Reply::Started { key: key.clone(), say: format!("I started building {key}: run {}. I will tell you when it is done.", view.build_run.unwrap_or_default()) },
            Err(e) => Reply::Window { say: format!("I did not start {key}: {}. Click Go on the ticket in the window.", e.message()) },
        }
    }
}

/// Whether the plan the owner was told about may be started by his voice (factory.md section 6.6, step 1). `Err`: why not.
fn may_go(desk: &Desk, o: &Outcome) -> Result<(), &'static str> {
    if o.event != Event::PlanReady || o.plan_hash.is_none() {
        return Err("nothing of it waits for a go");
    }
    if o.ruled {
        return Err("its project's rule keeps its content out of the voice");
    }
    let view = desk.view(&o.key).map_err(|_| "the ticket is gone")?;
    if !matches!(view.kind, Some(Kind::Project | Kind::SelfWork)) {
        return Err("a spoken go is only for project and self tickets");
    }
    if view.security || o.security {
        return Err("it touches the safety of the system");
    }
    if view.phase != DeskPhase::Planned || view.stale || view.plan_hash != o.plan_hash {
        return Err("the plan changed after you heard it");
    }
    Ok(())
}
