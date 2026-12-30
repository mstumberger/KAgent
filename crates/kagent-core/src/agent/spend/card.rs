//! The guard before a request (spend.md section 3): the verdict of `rules::judge` turned into what the loop does, the card with its three
//! answers (Send, Summarize first, Cancel) and the card at once when the owner switches a long conversation to a priced model.

use std::sync::{Arc, Mutex};

use serde_json::{json, Value};
use tokio_util::sync::CancellationToken;

use super::rules::{self, Judge, Verdict, COVER_TIMES, SWITCH_TOKENS};
use super::{Gate, Priced, SpendCtx, TurnSpend};
use crate::agent::state::SessionState;
use crate::agent::{Agent, AgentConfig};
use crate::permission::{ApprovalDecision, ApprovalKind, ApprovalRequest};
use crate::protocol::{AgentEvent, Message, Via};
use crate::tool::Risk;

/// The tool name of the card (its `tool` and `ruleKey`).
pub const SPEND_TOOL: &str = "spend";
/// The card's title.
pub const SPEND_SUMMARY: &str = "Expensive request";

/// What the owner answered on the card.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Answer {
    Send,
    Summarize,
    Cancel(Option<String>),
}

/// The card's answer from the broker's decision: any allowance is Send (and adds no rule), an answer names one of the three, a denial
/// (the owner's, a timeout, a cancelled turn) is Cancel.
pub fn answer_of(decision: ApprovalDecision) -> Answer {
    match decision {
        ApprovalDecision::AllowOnce | ApprovalDecision::AllowSession | ApprovalDecision::AllowAlways => Answer::Send,
        ApprovalDecision::Answer { answer } => {
            let word = answer.as_str().map(str::to_string).or_else(|| answer.get("choice").and_then(Value::as_str).map(str::to_string)).unwrap_or_default();
            match word.as_str() {
                "send" => Answer::Send,
                "summarize" => Answer::Summarize,
                _ => Answer::Cancel(None),
            }
        }
        ApprovalDecision::Deny { reason } => Answer::Cancel(reason),
    }
}

/// The request the loop built, as the guard sees it.
pub(crate) struct Built<'a> {
    pub session_id: &'a str,
    pub turn_id: &'a str,
    pub state: &'a SessionState,
    pub config: &'a AgentConfig,
    /// The estimated prompt tokens of the request (the view's count).
    pub tokens: u64,
    /// It is already the turn's last.
    pub last: bool,
    pub cancel: &'a CancellationToken,
}

impl Agent {
    /// The guard before the request the loop built.
    pub(crate) async fn spend_gate(&self, built: Built<'_>, ctx: Option<&SpendCtx>, turn: &mut TurnSpend) -> Gate {
        let Some(ctx) = ctx else { return Gate::Send };
        let Built { session_id, turn_id, state, config, tokens, last, cancel } = built;
        let model = config.model_ref.as_str();
        let per_m = match ctx.source.price(model) {
            Priced::Free => return Gate::Send,
            Priced::Unseen(text) => {
                // Not guarded, and said so once a day in the conversation (spend.md section 3.4).
                if self.spend_note_due(&ctx.conversation, model) {
                    if let Err(e) = self.push_messages(session_id, state, vec![rules::unseen_note(&text)]).await {
                        tracing::warn!(session_id, "the spend guard's note was not stored: {e:#}");
                    }
                }
                return Gate::Send;
            }
            Priced::Input(per_m) => per_m,
        };
        let caps = ctx.source.caps();
        let estimate = rules::input_cost(tokens, per_m);
        if turn.cover.is_none() {
            turn.cover = self.spend_take_preapproval(session_id, model);
        }
        let spent = ctx.source.spent(&ctx.conversation);
        // "Summarize first" sends the request that follows its summary without asking again; it then covers as a Send does.
        if std::mem::take(&mut turn.approved_once) {
            turn.cover = Some(estimate.saturating_mul(COVER_TIMES));
        }
        let mut judge = Judge { caps: &caps, estimate, spent, attended: ctx.attended, cover: turn.cover, wrapping: last };
        loop {
            return match rules::judge(&judge) {
                Verdict::Send => Gate::Send,
                Verdict::Wrap(cap) => {
                    turn.ending = Some(rules::wrap_error(cap, &caps, spent));
                    match self.push_messages(session_id, state, vec![rules::wrap_note(cap, &caps, spent)]).await {
                        Ok(()) => Gate::Again,
                        // The note could not be stored: the request is not sent without it.
                        Err(_) => Gate::End(rules::stop_text(cap, &caps, spent, estimate)),
                    }
                }
                Verdict::Stop(cap) => Gate::End(rules::stop_text(cap, &caps, spent, estimate)),
                Verdict::StopUnattended => Gate::End(rules::unattended_text(tokens, model, estimate, &caps)),
                Verdict::Ask => match self.spend_card(session_id, model, tokens, estimate, &caps.currency, cancel).await {
                    Answer::Send => {
                        turn.cover = Some(estimate.saturating_mul(COVER_TIMES));
                        judge.cover = turn.cover;
                        continue;
                    }
                    Answer::Summarize => match self.compact_rest((session_id, Some(turn_id)), state, config, cancel).await {
                        Ok(_) => {
                            turn.approved_once = true;
                            Gate::Again
                        }
                        Err(e) => Gate::End(format!("Not sent: the conversation could not be summarized first ({e}).")),
                    },
                    Answer::Cancel(reason) => Gate::End(rules::cancel_text(tokens, model, estimate, &caps.currency, reason.as_deref())),
                },
            };
        }
    }

    /// The card (`ApprovalKind::Spend`) and its answer. Never rememberable: nothing of the answer outlives what `spend_gate` keeps for
    /// the turn. Recorded in the audit log like every card.
    pub(crate) async fn spend_card(&self, session_id: &str, model: &str, tokens: u64, estimate: i64, currency: &str, cancel: &CancellationToken) -> Answer {
        let summarizer = self.compaction_config().fast_model_ref;
        let request = ApprovalRequest {
            request_id: uuid::Uuid::new_v4().to_string(),
            session_id: session_id.into(),
            call_id: String::new(),
            tool: SPEND_TOOL.into(),
            kind: ApprovalKind::Spend,
            input: json!({"model": model, "tokens": tokens, "estimateMicro": estimate, "currency": currency, "coverTimes": COVER_TIMES, "summarizer": summarizer}),
            summary: SPEND_SUMMARY.into(),
            reason: rules::card_text(tokens, model, estimate, currency),
            risk: Risk::Medium,
            privileged: false,
            destructive: false,
            can_remember: false,
            rule_key: SPEND_TOOL.into(),
            preview: None,
            agent: None,
            root_action: false,
            voice_ok: false,
            click_only: false,
            widens: false,
        };
        let request_id = request.request_id.clone();
        let (decision, via, by) = self.broker.request_answered(request, cancel).await;
        if let Some(audit) = &self.audit {
            let mut data = json!({"requestId": request_id, "tool": SPEND_TOOL, "summary": SPEND_SUMMARY, "model": model, "tokens": tokens, "estimateMicro": estimate, "currency": currency, "decision": decision.label(), "via": via.label()});
            crate::audit::remote::answered(&mut data, by);
            if let Err(e) = audit.append(crate::audit::AuditKind::Approval, session_id, data) {
                tracing::warn!("audit append failed: {e:#}");
            }
        }
        answer_of(decision)
    }

    /// A turn that the guard ends: its text is stored as the answer (so the conversation says why) and streamed to the turn's text.
    pub(crate) async fn spend_end(&self, session_id: &str, turn_id: &str, state: &SessionState, via: Via, text: &str, cell: &Arc<Mutex<String>>) {
        if let Err(e) = self.push_messages(session_id, state, vec![Message::assistant(text, vec![]).with_via(via)]).await {
            tracing::warn!(session_id, "the spend guard's ending was not stored: {e:#}");
        }
        cell.lock().unwrap().push_str(text);
        let _ = self.events.send(AgentEvent::TextDelta { session_id: session_id.into(), turn_id: turn_id.into(), text: text.into() });
    }

    /// The owner switched `session_id` to another model (spend.md section 3.2): when its context is over `SWITCH_TOKENS` and the model
    /// has a price, the card comes at once, before the first request. Send covers that request; Summarize first summarizes now; Cancel
    /// puts the conversation's choice back to `previous`.
    pub fn spend_on_switch(self: &Arc<Self>, session_id: &str, previous: (Option<String>, Option<String>)) {
        let (this, sid) = (self.clone(), session_id.to_string());
        tokio::spawn(async move {
            let Some(source) = this.spend_source() else { return };
            let Ok(meta) = this.store.meta(&sid).await else { return };
            let Some(model) = meta.model.clone().filter(|m| Some(m) != previous.0.as_ref()) else { return };
            let Priced::Input(per_m) = source.price(&model) else { return };
            let tokens = match this.context_usage(&sid).await {
                Ok(view) => view.used,
                Err(_) => return,
            };
            if tokens <= SWITCH_TOKENS {
                return;
            }
            let caps = source.caps();
            let estimate = rules::input_cost(tokens, per_m);
            match this.spend_card(&sid, &model, tokens, estimate, &caps.currency, &CancellationToken::new()).await {
                Answer::Send => this.spend_preapprove(&sid, &model, estimate),
                Answer::Summarize => {
                    if let Err(e) = this.compact(&sid).await {
                        let _ = this.events.send(AgentEvent::notice("warn", format!("the conversation was not summarized: {e}")).in_session(&sid));
                    }
                }
                Answer::Cancel(_) => {
                    if let Err(e) = this.set_model_choice(&sid, previous.0, previous.1).await {
                        tracing::warn!(session_id = sid, "the model choice was not put back: {e:#}");
                    }
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_decision_is_one_of_the_three_answers_and_nothing_else_sends() {
        assert_eq!(answer_of(ApprovalDecision::AllowOnce), Answer::Send);
        assert_eq!(answer_of(ApprovalDecision::AllowAlways), Answer::Send, "and nothing is remembered: the card is never rememberable");
        assert_eq!(answer_of(ApprovalDecision::Answer { answer: json!("summarize") }), Answer::Summarize);
        assert_eq!(answer_of(ApprovalDecision::Answer { answer: json!({"choice": "send"}) }), Answer::Send);
        assert_eq!(answer_of(ApprovalDecision::Answer { answer: json!({"choice": "whatever"}) }), Answer::Cancel(None), "an unknown answer sends nothing");
        assert_eq!(answer_of(ApprovalDecision::Deny { reason: Some("approval timed out".into()) }), Answer::Cancel(Some("approval timed out".into())));
    }
}
