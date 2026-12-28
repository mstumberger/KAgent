//! A card the owner did not cause, said in an open live session (voice.md section 12, amendment 2026-11-29).
//!
//! `Announce` is the session's side: a task listens to the daemon's events, tells which cards come from another origin (an outside agent,
//! a subagent, a workflow worker, a scheduled task) and queues them; the live loop asks it, when the session is quiet, for the next
//! sentence. `Queue` is the logic with no daemon in it (tested below): order, one announcement per card, a card answered elsewhere
//! is dropped, one waits for the owner's answer at a time. The card said last is the only one of another origin that the owner's words
//! are offered to (`approve::pending`), by its id.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use kagent_core::permission::ApprovalRequest;
use kagent_core::protocol::AgentEvent;
use kagent_core::session::SessionOrigin;

use super::card_voice::{voice_of, Engine, Voice};
use crate::AppState;

/// No speech of the owner and no audio of the model for this long: a pause.
pub const QUIET_FOR: Duration = Duration::from_millis(1500);
/// A card said and not answered in this long stays on the screen, no longer answerable by voice, and the next one is said.
pub const ANSWER_WAIT: Duration = Duration::from_secs(60);
/// A card that lost its place before his answer (not heard to its end, a newer question) is said again, at most this many times in all;
/// then it waits on the screen only.
pub const MOST_SAID: u32 = 3;
const SUMMARY_MAX: usize = 160;
const NAME_MAX: usize = 40;

/// The card said last in each open session, and the session's engine: the one the owner's words answer.
static SAID: OnceLock<Mutex<HashMap<String, (String, Engine)>>> = OnceLock::new();

fn said() -> &'static Mutex<HashMap<String, (String, Engine)>> {
    SAID.get_or_init(Default::default)
}

/// The id of the card of another origin that `session` said last and that waits for its answer, and the engine that said it.
pub fn announced(session: &str) -> Option<(String, Engine)> {
    said().lock().unwrap().get(session).cloned()
}

/// A card of another origin, as the voice side keeps it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Waiting {
    pub request_id: String,
    /// "The coding agent <name>", "The subagent <title>", "The workflow <title>" or "The task <title>".
    pub who: String,
    /// The card's own summary, cleaned and cut: data of another program.
    pub summary: String,
    /// Root or destructive: only an explicit approve counts as yes.
    pub strong: bool,
    /// No spoken word answers it (pipeline voice: root, destructive, a guard action): said, and answered on the screen.
    pub click: bool,
}

/// One line, no quotes, cut: text of another program that goes inside a fixed sentence.
pub fn clean(text: &str, max: usize) -> String {
    let one: String = text.chars().map(|c| if c.is_control() { ' ' } else if matches!(c, '"' | '\u{201c}' | '\u{201d}') { '\'' } else { c }).collect();
    let one = one.split_whitespace().collect::<Vec<_>>().join(" ");
    if one.chars().count() <= max {
        one
    } else {
        format!("{}...", one.chars().take(max.saturating_sub(3)).collect::<String>().trim_end())
    }
}

/// What is said (voice.md section 12): the fixed sentence around the quoted summary. The model reads it as `[SAY]`, word for word.
pub fn sentence(w: &Waiting) -> String {
    let answer = if w.click && super::phone::is_behind() {
        super::phone::ON_PHONE
    } else if w.click {
        "It is on the screen: a spoken answer does not count for this one. Click Allow or Deny there."
    } else if w.strong {
        "Say approve, or no."
    } else {
        "Say yes to approve, or no."
    };
    format!("{} wants to \"{}\". {answer}", w.who, w.summary)
}

/// The card's summary without the prefix KAgent itself put on it (`Agent <name> asks: `, `subagent "<title>": `).
fn plain_summary(request: &ApprovalRequest) -> &str {
    let s = request.summary.as_str();
    if let Some(agent) = &request.agent {
        if let Some(rest) = s.strip_prefix(&format!("Agent {} asks: ", agent.name)) {
            return rest;
        }
    }
    match s.strip_prefix("subagent \"").and_then(|rest| rest.split_once("\": ")) {
        Some((_, rest)) => rest,
        None => s,
    }
}

/// Whether the owner's own turn raised this card; true for the voice session and for any conversation of the owner's.
fn owners_own(origin: SessionOrigin) -> bool {
    !matches!(origin, SessionOrigin::Subagent | SessionOrigin::Run | SessionOrigin::Task)
}

/// `Some` for a card of another origin. `None`: the owner's own card (or a session nobody knows).
async fn waiting_of(st: &AppState, voice_session: &str, request: &ApprovalRequest, engine: Engine) -> Option<Waiting> {
    if request.session_id == voice_session {
        return None;
    }
    let voice = voice_of(engine, request, super::approve::full(st));
    let (strong, click) = (voice == Voice::Strong, voice == Voice::Click);
    let summary = clean(plain_summary(request), SUMMARY_MAX);
    if let Some(agent) = &request.agent {
        return Some(Waiting { request_id: request.request_id.clone(), who: format!("The coding agent {}", clean(&agent.name, NAME_MAX)), summary, strong, click });
    }
    let meta = st.agent.store().meta(&request.session_id).await.ok()?;
    if owners_own(meta.origin) {
        return None;
    }
    let who = match meta.origin {
        SessionOrigin::Task => format!("The task {}", clean(&meta.title, NAME_MAX)),
        _ => match st.runs.engine.worker_of(&request.session_id).and_then(|(run, _)| st.runs.engine.get(&run)) {
            Some(run) => format!("The workflow {}", clean(&run.title, NAME_MAX)),
            None => format!("The subagent {}", clean(&meta.title, NAME_MAX)),
        },
    };
    Some(Waiting { request_id: request.request_id.clone(), who, summary, strong, click })
}

/// What may keep a card from being said now.
#[derive(Debug, Clone, Copy)]
pub struct Gates {
    /// `voice.announceCards`.
    pub enabled: bool,
    /// A pause: nobody is speaking.
    pub quiet: bool,
    /// Quiet hours (`watchers.quietHours`).
    pub quiet_hours: bool,
    /// A card of the session's own turn waits: it is asked first, by the owner's turn.
    pub own_waiting: bool,
}

/// The cards of another origin that wait to be said, and the one said last.
#[derive(Default)]
pub struct Queue {
    waiting: VecDeque<Waiting>,
    seen: HashSet<String>,
    said: Option<(Waiting, Instant)>,
    /// How often each card was said.
    times: HashMap<String, u32>,
}

impl Queue {
    /// A card raised: queued once, however often it is offered.
    pub fn push(&mut self, w: Waiting) {
        if self.seen.insert(w.request_id.clone()) {
            self.waiting.push_back(w);
        }
    }

    /// The id of the card said last while it still waits for its answer.
    pub fn current(&self) -> Option<&str> {
        self.said.as_ref().map(|(w, _)| w.request_id.as_str())
    }

    /// The next card to say, when now is the time. `pending`: the ids of the cards that wait on the screen.
    pub fn next(&mut self, pending: &HashSet<String>, gates: Gates, now: Instant) -> Option<Waiting> {
        if let Some((w, at)) = &self.said {
            if !pending.contains(&w.request_id) || now.duration_since(*at) >= ANSWER_WAIT {
                self.said = None;
            } else {
                return None;
            }
        }
        // A card answered on the screen, expired or cancelled before its turn is never said.
        self.waiting.retain(|w| pending.contains(&w.request_id));
        self.times.retain(|id, _| pending.contains(id));
        if !gates.enabled || !gates.quiet || gates.quiet_hours || gates.own_waiting {
            return None;
        }
        let w = self.waiting.pop_front()?;
        *self.times.entry(w.request_id.clone()).or_default() += 1;
        // A card only a click answers waits for no spoken answer: the next one may follow at the next pause.
        if !w.click {
            self.said = Some((w.clone(), now));
        }
        Some(w)
    }

    /// The card said last was not heard to its end, or a newer question came before his answer (`pipeline/asked.rs`, `heard_last.rs`):
    /// it waits again at the front, to be said at a later pause; said `MOST_SAID` times, it waits on the screen only. False: it is not
    /// the card said last.
    pub fn put_back(&mut self, id: &str) -> bool {
        match self.said.take() {
            Some((w, _)) if w.request_id == id => {
                if self.times.get(id).copied().unwrap_or_default() < MOST_SAID {
                    self.waiting.push_front(w);
                }
                true
            }
            other => {
                self.said = other;
                false
            }
        }
    }

    /// The card said last waits for no spoken answer any more (its sentence could not be spoken): it stays on the screen only.
    pub fn forget(&mut self, id: &str) {
        if self.current() == Some(id) {
            self.said = None;
        }
    }
}

/// The open session's announcer: the queue and the task that fills it.
pub struct Announce {
    session: String,
    engine: Engine,
    queue: Arc<Mutex<Queue>>,
    listener: tokio::task::JoinHandle<()>,
}

impl Announce {
    pub fn start(st: Arc<AppState>, session: String) -> Arc<Self> {
        Self::start_for(st, session, Engine::Live)
    }

    /// The announcer of a session of `engine`: the rules of `card_voice.rs` say who may answer each card.
    pub fn start_for(st: Arc<AppState>, session: String, engine: Engine) -> Arc<Self> {
        let queue = Arc::new(Mutex::new(Queue::default()));
        let events = st.events.subscribe();
        let listener = crate::live::phone::spawn(listen(st, session.clone(), engine, queue.clone(), events));
        Arc::new(Self { session, engine, queue, listener })
    }

    /// The card to say now, when there is one (its sentence is `sentence`).
    pub fn next_card(&self, st: &AppState, quiet: bool) -> Option<Waiting> {
        let pending: HashSet<String> = st.agent.broker().pending().into_iter().map(|a| a.request_id).collect();
        let own_waiting = st.agent.broker().pending().iter().any(|a| a.session_id == self.session);
        let gates = Gates { enabled: st.settings.read().unwrap().voice_config().announce_cards, quiet, quiet_hours: st.alerts.quiet_now(), own_waiting };
        let mut q = self.queue.lock().unwrap();
        let next = q.next(&pending, gates, Instant::now());
        match (&next, q.current()) {
            // Live voice offers it to his words only when the turn that says it is over (`heard_last.rs`, `hold_open`).
            (Some(_), _) if self.engine == Engine::Live => {
                said().lock().unwrap().remove(&self.session);
            }
            (Some(w), _) if !w.click => {
                said().lock().unwrap().insert(self.session.clone(), (w.request_id.clone(), self.engine));
            }
            (_, None) => {
                said().lock().unwrap().remove(&self.session);
            }
            _ => {}
        }
        next
    }

    /// See `Queue::put_back`: the card is no longer the one his words answer, and is said again later.
    pub fn put_back(&self, id: &str) {
        if self.queue.lock().unwrap().put_back(id) {
            self.unsaid(id);
        }
    }

    /// Live voice: the card his words may answer now (`heard_last::settle`), or none.
    pub fn hold_open(&self, id: Option<&str>) {
        // The queue first, then the map of said cards: the order `next_card` takes them in.
        let id = id.filter(|id| self.queue.lock().unwrap().current() == Some(*id));
        let mut said = said().lock().unwrap();
        match id {
            Some(id) => {
                said.insert(self.session.clone(), (id.to_string(), self.engine));
            }
            None => {
                said.remove(&self.session);
            }
        }
    }

    /// The card said last while it waits for its answer.
    pub fn current(&self) -> Option<String> {
        self.queue.lock().unwrap().current().map(str::to_string)
    }

    /// See `Queue::forget`.
    pub fn forget(&self, id: &str) {
        self.queue.lock().unwrap().forget(id);
        self.unsaid(id);
    }

    fn unsaid(&self, id: &str) {
        let mut said = said().lock().unwrap();
        if said.get(&self.session).is_some_and(|(said, _)| said == id) {
            said.remove(&self.session);
        }
    }
}

impl Announce {
    /// A card said in this session waits for the owner's answer.
    pub fn waiting(&self) -> bool {
        self.queue.lock().unwrap().current().is_some()
    }
}

impl Drop for Announce {
    fn drop(&mut self) {
        self.listener.abort();
        said().lock().unwrap().remove(&self.session);
    }
}

async fn listen(st: Arc<AppState>, session: String, engine: Engine, queue: Arc<Mutex<Queue>>, mut events: tokio::sync::broadcast::Receiver<AgentEvent>) {
    let offer = |waiting: Option<Waiting>| {
        if let Some(w) = waiting {
            queue.lock().unwrap().push(w);
        }
    };
    // Cards that wait when the session opens are said too.
    for request in st.agent.broker().pending() {
        offer(waiting_of(&st, &session, &request, engine).await);
    }
    loop {
        match events.recv().await {
            Ok(AgentEvent::ApprovalRequested(request)) => offer(waiting_of(&st, &session, &request, engine).await),
            Ok(_) => {}
            // Events were missed: what waits now is read again (a card already queued is not queued twice).
            Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                for request in st.agent.broker().pending() {
                    offer(waiting_of(&st, &session, &request, engine).await);
                }
            }
            Err(_) => return,
        }
    }
}

#[cfg(test)]
mod tests;
