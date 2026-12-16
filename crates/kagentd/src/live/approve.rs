//! Answering approval cards by voice. Only the user's own speech transcript (Gemini's
//! input transcription) is matched here, never the model's output, so the agent cannot
//! approve its own actions. Root actions need an explicit "approve"/"confirm".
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

const NO: [&str; 12] = ["no", "nope", "don't", "dont", "stop", "cancel", "deny", "wait", "ne", "nikar", "počakaj", "prekliči"];
const YES: [&str; 20] = ["yes", "yeah", "yep", "ok", "okay", "sure", "approve", "approved", "allow", "confirm", "confirmed", "proceed", "ja", "lahko", "potrdi", "potrjujem", "potrjeno", "dovoli", "seveda", "izvedi"];
const YES_PHRASES: [&str; 6] = ["do it", "go ahead", "send it", "run it", "go on", "daj ga"];
/// The closed list of words that confirm a root or destructive action (priv-ops.md section 8): an explicit word of
/// confirming, never a plain yes.
const STRONG: [&str; 9] = ["approve", "approved", "confirm", "confirmed", "potrdi", "potrjujem", "potrjeno", "odobri", "dovoli"];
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
}

impl Card {
    pub fn of(request: &ApprovalRequest) -> Self {
        Self { strong: strong(request), summary: action_of(request).to_string() }
    }

    /// Whether `text` answers this card.
    pub fn answers(&self, text: &str) -> bool {
        classify_for(text, self.strong, &self.summary).is_some()
    }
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
        for p in self.pending(st, session).into_iter().filter(|p| p.root_action) {
            if heard.get(&p.request_id).is_some_and(|h| !h.trim().is_empty()) {
                spend(&p.request_id);
            }
        }
        heard.clear();
    }

    /// Offer the user's latest words to the waiting cards; the first one they answer is resolved.
    pub fn hear(&self, st: &AppState, session: &str, chunk: &str, out: &mpsc::UnboundedSender<Value>) {
        let pending = self.pending(st, session);
        let mut heard = self.heard.lock().unwrap();
        heard.retain(|id, _| pending.iter().any(|p| &p.request_id == id));
        for p in pending.into_iter().filter(|p| !guard_card(p)) {
            let buf = heard.entry(p.request_id.clone()).or_default();
            buf.push_str(chunk);
            if p.kind == ApprovalKind::Question {
                // A question card is answered by naming an option (tools.md section 19b);
                // "no" still dismisses it, any other words just keep waiting.
                if classify_for(buf, false, "") == Some(Answer::No) {
                    if resolve(st, &p, Answer::No, buf, out) {
                        self.answered.lock().unwrap().push((Card::of(&p), Instant::now()));
                    }
                    heard.remove(&p.request_id);
                    continue;
                }
                if let Some(label) = question_answer(&p, buf) {
                    if resolve_answer(st, &p, label, buf, out) {
                        self.answered.lock().unwrap().push((Card::of(&p), Instant::now()));
                    }
                    heard.remove(&p.request_id);
                }
                continue;
            }
            let Some(answer) = classify_for(buf, strong(&p), action_of(&p)) else { continue };
            if resolve(st, &p, answer, buf, out) {
                self.answered.lock().unwrap().push((Card::of(&p), Instant::now()));
            }
            heard.remove(&p.request_id);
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
/// card: the broker's rules, and not after other words).
pub(super) fn resolve(st: &AppState, request: &ApprovalRequest, answer: Answer, said: &str, out: &mpsc::UnboundedSender<Value>) -> bool {
    if answer == Answer::Yes && request.root_action && spent(&request.request_id) {
        return false;
    }
    let decision = match answer {
        Answer::Yes => ApprovalDecision::AllowOnce,
        Answer::No => ApprovalDecision::Deny { reason: Some("denied by voice".into()) },
    };
    if !st.agent.broker().resolve(&request.request_id, decision, kagent_core::permission::ApprovalVia::Voice) {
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
mod tests {
    use super::*;

    #[test]
    fn answers() {
        assert_eq!(classify("Yes.", false), Some(Answer::Yes));
        assert_eq!(classify("go ahead", false), Some(Answer::Yes));
        assert_eq!(classify("Ja, lahko.", false), Some(Answer::Yes));
        assert_eq!(classify("No, don't send it", false), Some(Answer::No));
        assert_eq!(classify("wait", false), Some(Answer::No));
        assert_eq!(classify("prosecco", false), None);
        assert_eq!(classify("ok now write to Miha that I will be late for the meeting today", false), None, "a new request, not an answer");
        assert_eq!(classify("yes", true), None, "root needs an explicit approve");
        assert_eq!(classify("I approve", true), Some(Answer::Yes));
        for said in ["Confirmed.", "Potrjujem.", "Da, potrdi.", "potrjeno"] {
            assert_eq!(classify(said, true), Some(Answer::Yes), "{said}: a word of the closed list");
        }
        for said in ["Yes.", "Go ahead.", "Allora.", "upgrade", "da"] {
            assert_eq!(classify(said, true), None, "{said}: not a root confirmation");
        }
        // Destructive: the transcript that rebooted the PC must not confirm anything.
        assert_eq!(classify_for("Should we reboot?", true, "reboot now"), None);
        assert_eq!(classify_for("Ezel", true, "reboot now"), None);
        assert_eq!(classify_for("b", true, "reboot now"), None);
        assert_eq!(classify_for("yes", true, "reboot now"), None, "a bare yes is not enough");
        assert_eq!(classify_for("Yes, reboot.", true, "reboot now"), Some(Answer::Yes));
        assert_eq!(classify_for("confirm", true, "reboot now"), Some(Answer::Yes));
        assert_eq!(classify_for("no, don't reboot", true, "reboot now"), Some(Answer::No));
    }

    /// voice.md section 10: the `is_stop` table.
    #[test]
    fn stop_phrases() {
        for said in ["stop", "Stop.", "cancel", "ustavi", "prekliči", "pozabi", "stop that", "cancel that", "never mind", "Stop that!", "ustavi, prekliči"] {
            assert!(is_stop(said), "{said} is only a stop phrase");
        }
        for said in ["", "...", "stop the music", "stop it", "cancel the reboot", "can you stop the music", "never", "that", "please stop the printer job", "stoppodal"] {
            assert!(!is_stop(said), "{said} is a request");
        }
        // "Stop" is also a "no" to a waiting card: the card comes first (classify_think).
        let agent_card = kagent_core::permission::ApprovalRequest {
            request_id: "r".into(),
            session_id: "agent:a_1".into(),
            call_id: "c".into(),
            tool: "systemd".into(),
            kind: Default::default(),
            input: json!([]),
            summary: "Agent claude-code asks: restart nginx".into(),
            reason: String::new(),
            risk: kagent_core::tool::Risk::Medium,
            privileged: false,
            destructive: false,
            can_remember: false,
            rule_key: String::new(),
            preview: None,
            agent: Some(kagent_core::permission::AgentAsk { name: "claude-code".into(), reason: "x".into(), token_id: String::new(), proposal_id: String::new() }),
            root_action: false,
            voice_ok: false,
            click_only: false,
        };
        // A card of another origin is answered only once it was said, so a plain yes answers it; its summary is never the action word.
        assert!(!strong(&agent_card) && action_of(&agent_card).is_empty());
        let c = Card::of(&agent_card);
        assert!(c.answers("yes") && c.answers("ok go ahead") && c.answers("no") && c.answers("stop"));
        assert!(!c.answers("yes agent please restart the nginx service and then the database too"), "a long utterance is a new request");
        // A root action (priv-ops.md section 8): "yes" with the action's word does not answer it, only confirm/approve.
        let mut upgrade = agent_card.clone();
        upgrade.agent = None;
        upgrade.session_id = "s".into();
        upgrade.summary = "upgrade 2 packages (apt)".into();
        upgrade.privileged = true;
        upgrade.root_action = true;
        let c = Card::of(&upgrade);
        assert!(!c.answers("yes upgrade") && !c.answers("yes") && c.answers("confirm") && c.answers("approve"));
        let root = Card { strong: true, summary: String::new() };
        assert!(!root.answers("yes") && root.answers("approve") && root.answers("confirm") && root.answers("no"), "root needs approve");
        let card = Card { strong: false, summary: "send the message".into() };
        assert!(card.answers("stop the music") && card.answers("stop"));
    }

    /// network-guard.md section 13.4: a "not" anywhere makes a strong answer a no; a plain card keeps today's rules.
    #[test]
    fn a_not_in_a_strong_answer_is_a_no() {
        for said in ["please do not block it", "do not confirm", "confirm, no wait", "never confirm that", "hold on, confirm later", "ne potrdi", "nikar ne potrdi", "brez tega, potrdi"] {
            assert_ne!(classify_for(said, true, ""), Some(Answer::Yes), "{said}");
        }
        assert_eq!(classify_for("do not confirm", true, ""), Some(Answer::No));
        for said in ["confirm", "Confirm.", "approve", "potrdi", "confirm please", "yes, confirm"] {
            assert_eq!(classify_for(said, true, ""), Some(Answer::Yes), "{said}");
        }
        for said in ["yes", "ok", "go ahead", "yes, block it", "sure, do it"] {
            assert_eq!(classify_for(said, true, ""), None, "{said} is not a strong yes");
        }
        assert_eq!(classify_for("why not, yes", false, ""), Some(Answer::Yes), "a plain card is unchanged");
    }

    /// A guard card carded from voice is strong, and the transcript never answers it (only the repeated call does).
    #[test]
    fn a_guard_card_is_strong_and_not_answered_by_the_transcript() {
        let mut card = question_card(json!({}));
        card.kind = ApprovalKind::Tool;
        card.tool = "router_block_ip".into();
        card.summary = "block 203.0.113.9 at the router for 1 hour".into();
        card.root_action = true;
        card.voice_ok = true;
        assert!(strong(&card) && guard_card(&card) && action_of(&card).is_empty());
        card.root_action = false;
        assert!(!guard_card(&card), "from chat it is a plain card");
    }

    fn question_card(input: Value) -> ApprovalRequest {
        ApprovalRequest {
            request_id: "q".into(),
            session_id: "s".into(),
            call_id: "c".into(),
            tool: "ask_owner".into(),
            kind: ApprovalKind::Question,
            input,
            summary: "Ask owner".into(),
            reason: String::new(),
            risk: kagent_core::tool::Risk::Low,
            privileged: false,
            destructive: false,
            can_remember: false,
            rule_key: String::new(),
            preview: None,
            agent: None,
            root_action: false,
            voice_ok: false,
            click_only: false,
        }
    }

    #[test]
    fn a_question_card_is_answered_by_number_or_label() {
        let card = question_card(json!({"questions": [{"question": "Which engine type?", "header": "Engine type",
            "options": [{"label": "Hybrid"}, {"label": "Synthesis"}], "multiSelect": false}]}));
        assert_eq!(question_answer(&card, "the first"), Some("Hybrid".into()));
        assert_eq!(question_answer(&card, "two"), Some("Synthesis".into()));
        assert_eq!(question_answer(&card, "2"), Some("Synthesis".into()));
        assert_eq!(question_answer(&card, "hybrid please"), Some("Hybrid".into()));
        assert_eq!(question_answer(&card, "yes"), None, "a plain yes does not answer a question card");
        assert_eq!(question_answer(&card, "maybe later"), None);
        let multi = question_card(json!({"questions": [{"question": "Which?", "header": "Pick", "options": [{"label": "A"}, {"label": "B"}], "multiSelect": true}]}));
        assert_eq!(question_answer(&multi, "A"), None, "a multi-choice question is answered by click");
        let two = question_card(json!({"questions": [{"question": "a?", "header": "A", "options": [{"label": "x"}, {"label": "y"}]}, {"question": "b?", "header": "B", "options": [{"label": "m"}, {"label": "n"}]}]}));
        assert_eq!(question_answer(&two, "x"), None, "two questions are answered by click");
        let mut tool_card = question_card(json!({"questions": [{"question": "q", "header": "h", "options": [{"label": "a"}, {"label": "b"}]}]}));
        tool_card.kind = ApprovalKind::Tool;
        assert_eq!(question_answer(&tool_card, "a"), None, "only a question card");
    }
}
