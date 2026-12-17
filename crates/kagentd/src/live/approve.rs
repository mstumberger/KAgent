//! Answering approval cards by voice. Only the user's own speech transcript (Gemini's
//! input transcription) is matched here, never the model's output, so the agent cannot
//! approve its own actions. Root actions need an explicit "approve"/"confirm", except in `full`, where any plain yes
//! counts (`full_yes.rs`, the owner's decision of 2026-12-16).
//!
//! `is_stop` tells a stop phrase from a request (voice.md section 2). `VoiceCards` is
//! what one live session remembers of its cards: the speech heard since each appeared,
//! and the cards the user's voice answered a moment ago.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use tokio::sync::mpsc;

use kagent_core::permission::{ApprovalDecision, ApprovalKind, ApprovalRequest};

use crate::AppState;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answer {
    Yes,
    No,
}

pub(super) fn words(text: &str) -> Vec<String> {
    text.to_lowercase().split(|c: char| !c.is_alphanumeric() && c != '\'').filter(|w| !w.is_empty()).map(String::from).collect()
}

pub(super) const NO: [&str; 12] = ["no", "nope", "don't", "dont", "stop", "cancel", "deny", "wait", "ne", "nikar", "počakaj", "prekliči"];
pub(super) const YES: [&str; 20] = ["yes", "yeah", "yep", "ok", "okay", "sure", "approve", "approved", "allow", "confirm", "confirmed", "proceed", "ja", "lahko", "potrdi", "potrjujem", "potrjeno", "dovoli", "seveda", "izvedi"];
pub(super) const YES_PHRASES: [&str; 6] = ["do it", "go ahead", "send it", "run it", "go on", "daj ga"];
/// The closed list of words that confirm a root or destructive action (priv-ops.md section 8): an explicit word of
/// confirming, never a plain yes.
pub(super) const STRONG: [&str; 9] = ["approve", "approved", "confirm", "confirmed", "potrdi", "potrjujem", "potrjeno", "odobri", "dovoli"];
/// Words that turn a strong answer into a no wherever they stand ("please do not block it", "do not confirm"; network-guard.md
/// section 13.4, the list of `hand_off/subject.rs`): a root or a guard action is never confirmed by a sentence that holds one.
pub(super) const NOT: [&str; 11] = ["not", "never", "without", "hold", "until", "ni", "nikoli", "nikdar", "brez", "počakaj", "pocakaj"];

/// The user's answer in this utterance, if any. "No" wins over "yes" ("no, don't send it").
/// `privileged`: only explicit approve/confirm words count as yes.
#[cfg(test)]
pub fn classify(text: &str, privileged: bool) -> Option<Answer> {
    classify_for(text, privileged, "")
}

/// Strong confirmation (root or destructive actions): an explicit approve/confirm word,
/// or a yes together with the action's own word from the card ("yes, reboot").
/// `action` = the card summary, e.g. "reboot now".
pub fn classify_for(text: &str, strong: bool, action: &str) -> Option<Answer> {
    let privileged = strong;
    let w = words(text);
    if w.is_empty() {
        return None;
    }
    if w.iter().any(|x| NO.contains(&x.as_str())) || (privileged && w.iter().any(|x| NOT.contains(&x.as_str()))) {
        return Some(Answer::No);
    }
    let lower = format!(" {} ", w.join(" "));
    let verb = action.split_whitespace().next().unwrap_or("").to_lowercase();
    let said_yes = w.iter().any(|x| YES.contains(&x.as_str())) || YES_PHRASES.iter().any(|p| lower.contains(&format!(" {p} ")));
    let yes = if privileged {
        w.iter().any(|x| STRONG.contains(&x.as_str())) || (said_yes && verb.len() >= 3 && w.contains(&verb))
    } else {
        w.iter().any(|x| YES.contains(&x.as_str())) || YES_PHRASES.iter().any(|p| lower.contains(&format!(" {p} ")))
    };
    // Long utterances are new requests, not answers ("ok, now write to Miha that...").
    (yes && w.len() <= 8).then_some(Answer::Yes)
}

const STOP: [&str; 5] = ["stop", "cancel", "ustavi", "prekliči", "pozabi"];
const STOP_PHRASES: [&str; 3] = ["stop that", "cancel that", "never mind"];

/// The utterance is only a stop phrase (voice.md section 2): one or two words out of
/// `STOP`, or one of `STOP_PHRASES`. "Stop the music" is a request and goes to the brain.
pub fn is_stop(text: &str) -> bool {
    let w = words(text);
    match w.as_slice() {
        [a] => STOP.contains(&a.as_str()),
        [a, b] => (STOP.contains(&a.as_str()) && STOP.contains(&b.as_str())) || STOP_PHRASES.contains(&format!("{a} {b}").as_str()),
        _ => false,
    }
}

/// One approval card as the voice side sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Card {
    /// Root or destructive: only an explicit approve/confirm counts as yes.
    pub strong: bool,
    pub summary: String,
    /// The mode was `full` when the words came and the card is of the owner's own KAgent work: any plain yes to it answers it
    /// (`full_yes.rs`); an outside agent's card keeps its word.
    pub full: bool,
    /// What the card is about (its summary and arguments): in `full` a yes that names another action is no answer.
    pub about: String,
}

impl Card {
    /// The card as the owner's words answer it now; `full`: the permission mode at this moment (`approve::full`).
    pub fn of(request: &ApprovalRequest, full: bool) -> Self {
        Self { strong: strong(request), summary: action_of(request).to_string(), full: full && !outside(request), about: about(request) }
    }

    /// The owner's answer to this card in `text`, if any.
    pub fn answer(&self, text: &str) -> Option<Answer> {
        if self.full {
            return super::full_yes::classify_full(text, &self.about);
        }
        classify_for(text, self.strong, &self.summary)
    }

    /// Whether `text` answers this card.
    pub fn answers(&self, text: &str) -> bool {
        self.answer(text).is_some()
    }
}

/// A card of an outside agent (agent-integration.md section 5): it keeps its own word in `full` too.
pub fn outside(request: &ApprovalRequest) -> bool {
    request.agent.is_some() || request.session_id.starts_with("agent:")
}

/// What a card is about, for the words of an answer: its tool, summary and arguments.
pub fn about(request: &ApprovalRequest) -> String {
    format!("{} {} {}", request.tool, request.summary, request.input)
}

/// Whether the permission mode is `full` now: read when the owner's words arrive, so a switch out of `full` counts at once.
pub fn full(st: &AppState) -> bool {
    st.agent.permissions().mode() == kagent_core::permission::PermissionMode::Full
}

/// A `think` text of at most this many words is only the answer to a card its words
/// resolved a moment ago; a longer one asks for something too and goes to the brain.
pub const ANSWER_WORDS: usize = 3;

/// The approval cards of one live session, answered from the user's own speech.
pub struct VoiceCards {
    /// The user's speech of the utterance in progress, for each waiting card.
    heard: Mutex<HashMap<String, String>>,
    /// Cards the voice answered, oldest first, with when.
    answered: Mutex<Vec<(Card, Instant)>>,
}

impl VoiceCards {
    pub fn new() -> Self {
        Self { heard: Mutex::new(HashMap::new()), answered: Mutex::new(Vec::new()) }
    }

    /// The cards of the session that wait now.
    pub fn pending(&self, st: &AppState, session: &str) -> Vec<ApprovalRequest> {
        pending(st, session)
    }

    /// An utterance ended (the live model's turn ended, or he cut into it): a root card that heard words which did not answer it is no
    /// longer answered by voice (priv-ops.md section 8). What each card heard is one utterance: it starts again empty, so words of two
    /// utterances never add up to an answer ("what should I do" ... "it is raining" is no "do it").
    pub fn utterance_end(&self, st: &AppState, session: &str) {
        let mut heard = self.heard.lock().unwrap();
        // In `full` a word or two that is no answer (his name, a misheard word) does not spend it (`full_yes::is_filler`).
        let full = full(st);
        for p in self.pending(st, session).into_iter().filter(|p| p.root_action) {
            if heard.get(&p.request_id).is_some_and(|h| !h.trim().is_empty() && !(full && super::full_yes::is_filler(h))) {
                spend(&p.request_id);
            }
        }
        heard.clear();
    }

    /// Offer the user's latest words to the waiting cards; only the card said last that they answer is resolved (the review of
    /// 2026-12-17): the card of another origin his words may answer (said last, `heard_last.rs`), else the newest of this session's.
    /// In `full` a card of this session hears only words said once it was put to him (`armed`: given when the card went up, whether a
    /// turn of the model ended since and was heard, `VoiceConfirm::card_armed`), so his request itself never answers it.
    pub fn hear(&self, st: &AppState, session: &str, chunk: &str, out: &mpsc::UnboundedSender<Value>, armed: &dyn Fn(Instant) -> bool) {
        let mut pending = pending_timed(st, session);
        let full = full(st);
        let mut heard = self.heard.lock().unwrap();
        heard.retain(|id, _| pending.iter().any(|(p, _)| &p.request_id == id));
        pending.sort_by_key(|(p, at)| (p.session_id == session, std::cmp::Reverse(*at)));
        let said = pending.into_iter().filter(|(p, at)| !guard_card(p) && !(full && p.session_id == session && !armed(*at))).map(|(p, _)| p);
        for p in said {
            let buf = heard.entry(p.request_id.clone()).or_default();
            buf.push_str(chunk);
            if p.kind == ApprovalKind::Question {
                // A question card is answered by naming an option (tools.md section 19b);
                // "no" still dismisses it, any other words just keep waiting.
                if classify_for(buf, false, "") == Some(Answer::No) {
                    if resolve(st, &p, Answer::No, buf, out) {
                        self.answered.lock().unwrap().push((Card::of(&p, full), Instant::now()));
                    }
                    heard.remove(&p.request_id);
                    break;
                }
                if let Some(label) = question_answer(&p, buf) {
                    if resolve_answer(st, &p, label, buf, out) {
                        self.answered.lock().unwrap().push((Card::of(&p, full), Instant::now()));
                    }
                    heard.remove(&p.request_id);
                    break;
                }
                continue;
            }
            let card = Card::of(&p, full);
            let Some(answer) = card.answer(buf) else { continue };
            if resolve(st, &p, answer, buf, out) {
                self.answered.lock().unwrap().push((card, Instant::now()));
            }
            heard.remove(&p.request_id);
            break;
        }
    }

    /// The cards the voice answered within `within`, oldest first.
    pub fn answered(&self, within: Duration) -> Vec<Card> {
        let mut answered = self.answered.lock().unwrap();
        answered.retain(|(_, at)| at.elapsed() <= within);
        answered.iter().map(|(card, _)| card.clone()).collect()
    }

    /// Forget the oldest recently answered card that `text` answers, so the same words
    /// count once.
    pub fn forget_answer(&self, text: &str) {
        let mut answered = self.answered.lock().unwrap();
        if let Some(i) = answered.iter().position(|(card, _)| card.answers(text)) {
            answered.remove(i);
        }
    }
}

/// Whether only an explicit approve/confirm word answers the card: a root or destructive action, or a guard change from voice.
pub fn strong(request: &ApprovalRequest) -> bool {
    request.privileged || request.destructive || request.root_action
}

/// A change of the network guard carded from voice: only the live model's repeated call answers it after the owner's confirm,
/// never his words directly (network-guard.md section 13.4), so the order question, confirm, repeated call is the only way.
pub fn guard_card(request: &ApprovalRequest) -> bool {
    request.root_action && kagent_core::permission::is_guard(&request.tool)
}

/// The action word that counts with a yes for a strong card: its summary, but never for a card of another origin (only "approve" or
/// "confirm" answers that one: its summary is the other program's words).
pub fn action_of(request: &ApprovalRequest) -> &str {
    // A root action: only "confirm" or "approve" (priv-ops.md section 8).
    if request.agent.is_some() || request.session_id.starts_with("agent:") || request.root_action {
        ""
    } else {
        &request.summary
    }
}

/// The cards the owner's words may answer in a session: its own, and the one card of another origin that the session said last
/// (`announce.rs`), in live voice only once the turn that says it is over (`heard_last.rs`). A card of another origin that was not said
/// is never offered the owner's words: not by "yes", not by "approve".
/// A pipeline session answers the card it said itself (`pipeline/pause.rs`, with the rules of `card_voice.rs`): it is not offered here.
pub fn pending(st: &AppState, session: &str) -> Vec<ApprovalRequest> {
    let said = super::announce::announced(session).filter(|(_, engine)| *engine == super::card_voice::Engine::Live).map(|(id, _)| id);
    st.agent.broker().pending().into_iter().filter(|a| a.session_id == session || said.as_deref() == Some(a.request_id.as_str())).collect()
}

/// `pending` with when each card went up.
pub fn pending_timed(st: &AppState, session: &str) -> Vec<(ApprovalRequest, Instant)> {
    let said = super::announce::announced(session).filter(|(_, engine)| *engine == super::card_voice::Engine::Live).map(|(id, _)| id);
    st.agent.broker().pending_timed().into_iter().filter(|(a, _)| a.session_id == session || said.as_deref() == Some(a.request_id.as_str())).collect()
}

/// Root cards that something else was said after (priv-ops.md section 8): no spoken yes answers them any more.
static SPENT: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// The owner said something that did not answer this root card: from now on only a click does.
pub fn spend(request_id: &str) {
    let mut spent = SPENT.lock().unwrap();
    if !spent.iter().any(|s| s == request_id) {
        spent.push(request_id.to_string());
        let n = spent.len();
        if n > 64 {
            spent.drain(..n - 64);
        }
    }
}

pub fn spent(request_id: &str) -> bool {
    SPENT.lock().unwrap().iter().any(|s| s == request_id)
}

/// Resolve a waiting card with the user's answer, as a click on it would. False when
/// it was resolved already (by the page, or by these words a moment earlier), or when the voice may not allow it (a root
/// card: the broker's rules, and not after other words). The mode is read now: the broker takes a spoken yes on a root card or
/// a rule's card only in `full` (`resolve_spoken`).
pub(super) fn resolve(st: &AppState, request: &ApprovalRequest, answer: Answer, said: &str, out: &mpsc::UnboundedSender<Value>) -> bool {
    resolve_asked(st, request, answer, said, out, None)
}

/// `resolve` for a card whose spoken question ended at `asked_end` (the card went up before it): its 30 s count from there.
pub(super) fn resolve_asked(st: &AppState, request: &ApprovalRequest, answer: Answer, said: &str, out: &mpsc::UnboundedSender<Value>, asked_end: Option<Instant>) -> bool {
    if answer == Answer::Yes && request.root_action && spent(&request.request_id) {
        return false;
    }
    let decision = match answer {
        Answer::Yes => ApprovalDecision::AllowOnce,
        Answer::No => ApprovalDecision::Deny { reason: Some("denied by voice".into()) },
    };
    let broker = st.agent.broker();
    let taken = match asked_end {
        Some(at) => broker.resolve_spoken_since(&request.request_id, decision, full(st), at),
        None => broker.resolve_spoken(&request.request_id, decision, full(st)),
    };
    if !taken {
        return false;
    }
    tracing::info!("voice {} '{}' for {}: \"{}\"", if answer == Answer::Yes { "approved" } else { "denied" }, request.tool, request.summary, said.trim());
    let _ = out.send(json!({"type": "tool", "callId": request.call_id, "name": request.tool, "state": if answer == Answer::Yes { "approved by voice" } else { "denied by voice" }}));
    true
}

/// The option of a single-choice question card the utterance names (tools.md section
/// 19b): its number ("one", "1", "first") or its label. None for a card that is no
/// question, a card with several questions or a question the words do not name.
pub fn question_answer(request: &ApprovalRequest, text: &str) -> Option<String> {
    if request.kind != ApprovalKind::Question {
        return None;
    }
    let Ok(questions) = kagent_core::ask::questions_of(&request.input) else { return None };
    if questions.len() != 1 || questions[0].multi_select {
        return None;
    }
    let question = &questions[0];
    let w = words(text);
    if w.is_empty() {
        return None;
    }
    const ORDINALS: [&[&str]; 4] = [
        &["one", "first", "1", "prva", "prvo"],
        &["two", "second", "2", "druga", "drugo"],
        &["three", "third", "3", "tretja", "tretje"],
        &["four", "fourth", "4", "četrta", "četrto"],
    ];
    for (i, names) in ORDINALS.iter().enumerate() {
        if w.iter().any(|x| names.contains(&x.as_str())) {
            return question.options.get(i).map(|o| o.label.clone());
        }
    }
    question
        .options
        .iter()
        .find(|o| {
            let label = words(&o.label);
            !label.is_empty() && label.iter().all(|x| w.contains(x))
        })
        .map(|o| o.label.clone())
}

/// Resolve a question card with the owner's spoken option, as a click on it would: the
/// answer the tool renders is `{"answers": {"<question>": "<label>"}}`.
pub(super) fn resolve_answer(st: &AppState, request: &ApprovalRequest, label: String, said: &str, out: &mpsc::UnboundedSender<Value>) -> bool {
    let Ok(questions) = kagent_core::ask::questions_of(&request.input) else { return false };
    let Some(question) = questions.into_iter().next() else { return false };
    let mut picked = serde_json::Map::new();
    picked.insert(question.question.clone(), Value::String(label));
    if !st.agent.broker().resolve(&request.request_id, ApprovalDecision::Answer { answer: Value::Object(picked) }, kagent_core::permission::ApprovalVia::Voice) {
        return false;
    }
    tracing::info!("voice answered '{}' for {}: \"{}\"", question.question, request.tool, said.trim());
    let _ = out.send(json!({"type": "tool", "callId": request.call_id, "name": request.tool, "state": "answered by voice"}));
    true
}

#[cfg(test)]
#[path = "approve_tests.rs"]
mod tests;
