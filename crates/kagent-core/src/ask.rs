//! The `ask_owner` tool (tools.md section 19b): the agent asks the owner a question with
//! options and waits for the answer. Modelled on ZCode's interactive question window
//! (AskUserQuestion): one to four questions, each with a short header, two to four
//! options and a free "Other" text the card offers. The answer comes back as the result
//! of the call, so the model goes on with it.

use std::sync::{Arc, OnceLock, Weak};

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::agent::Agent;
use crate::permission::{ApprovalDecision, ApprovalKind, ApprovalRequest};
use crate::tool::{CallAssessment, Risk, Tool, ToolContext, ToolContract, ToolOutput};

pub const ASK_TOOL: &str = "ask_owner";
pub const ASK_SUMMARY: &str = "Ask owner";
pub const ASK_REASON: &str = "The agent asks you a question and waits for your answer.";
/// At most this many questions in one card.
pub const MAX_QUESTIONS: usize = 4;
/// At most this many options in one question.
pub const MAX_OPTIONS: usize = 12;
/// At most this long a header.
pub const MAX_HEADER_CHARS: usize = 12;

const DESCRIPTION: &str = "Ask the owner a question with options, and wait for the answer. Use it only when you \
    are blocked on a decision that is genuinely the owner's to make: what to build, which approach to take, or anything \
    else where guessing would waste work. Never ask for something you can decide yourself. questions: 1 to 4, each with \
    the whole question, a short header of at most 12 characters, and 1 to 12 options (the owner can always type another answer); multiSelect (default false) lets \
    the owner pick several options. The owner answers on the screen (every option is a button, and a free answer can be \
    typed); the answer comes back as the result of this call: {\"answers\": {<question>: <label> or [<labels>]}}. \
    If the owner dismisses the question or does not answer, go on without it.";

/// One option the owner can pick.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Choice {
    pub label: String,
    #[serde(default)]
    pub description: String,
    /// Optional example the card shows in a box of its own, as ZCode does.
    #[serde(default)]
    pub preview: String,
}

/// One question of an `ask_owner` call.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Question {
    pub question: String,
    pub header: String,
    pub options: Vec<Choice>,
    #[serde(default)]
    pub multi_select: bool,
}

fn schema() -> Value {
    json!({
        "type": "object",
        "required": ["questions"],
        "properties": {
            "questions": {
                "type": "array",
                "items": {
                    "type": "object",
                    "required": ["question", "header", "options"],
                    "properties": {
                        "question": {"type": "string", "description": "the whole question, one sentence"},
                        "header": {"type": "string", "description": "a short label of at most 12 characters, e.g. 'Engine type'"},
                        "options": {
                            "type": "array",
                            "items": {
                                "type": "object",
                                "required": ["label"],
                                "properties": {
                                    "label": {"type": "string", "description": "a short answer the owner can pick, e.g. 'Hybrid'"},
                                    "description": {"type": "string", "description": "optional: one line explaining the option"},
                                    "preview": {"type": "string", "description": "optional: an example shown in a box"}
                                }
                            }
                        },
                        "multiSelect": {"type": "boolean", "description": "default false: the owner picks one option"}
                    }
                }
            }
        }
    })
}

/// Parse and check the input (the schema subset does not enforce counts): the questions as
/// the card shows them, or the error the model can fix.
pub fn questions_of(input: &Value) -> Result<Vec<Question>, String> {
    let raw = input
        .get("questions")
        .and_then(Value::as_array)
        .ok_or("questions is required: 1 to 4, each with `question`, `header` and 1 to 12 options")?;
    if raw.is_empty() || raw.len() > MAX_QUESTIONS {
        return Err(format!("questions: 1 to {MAX_QUESTIONS}, not {}", raw.len()));
    }
    let mut out = Vec::with_capacity(raw.len());
    for item in raw {
        let question: Question = serde_json::from_value(item.clone())
            .map_err(|e| format!("a question needs `question`, `header` and 1 to 12 options: {e}"))?;
        if question.question.trim().is_empty() {
            return Err("every question needs a text".into());
        }
        if question.header.chars().count() > MAX_HEADER_CHARS {
            return Err(format!("header '{}' is longer than {MAX_HEADER_CHARS} characters", question.header));
        }
        if !(1..=MAX_OPTIONS).contains(&question.options.len()) {
            return Err(format!("question '{}' needs 1 to {MAX_OPTIONS} options, not {}", question.header, question.options.len()));
        }
        if question.options.iter().any(|o| o.label.trim().is_empty()) {
            return Err("every option needs a label".into());
        }
        out.push(question);
    }
    Ok(out)
}

/// How the tools reach the agent, as `plan::PlanAccess` does: the daemon creates it
/// before its registry, gives it to the tool, and attaches the agent once it exists.
#[derive(Clone, Default)]
pub struct AskAccess(Arc<OnceLock<Weak<Agent>>>);

impl AskAccess {
    /// The agent whose broker the tool asks through. The first one stays.
    pub fn attach(&self, agent: &Arc<Agent>) {
        let _ = self.0.set(Arc::downgrade(agent));
    }

    fn agent(&self) -> anyhow::Result<Arc<Agent>> {
        self.0.get().and_then(Weak::upgrade).ok_or_else(|| anyhow::anyhow!("ask_owner is not available: the agent is not attached"))
    }
}

/// `ask_owner`: shows the questions to the owner and waits for the answer.
pub struct AskOwner {
    contract: ToolContract,
    access: AskAccess,
}

impl AskOwner {
    pub fn new(access: AskAccess) -> Self {
        Self {
            contract: ToolContract::read_only(ASK_TOOL, DESCRIPTION, schema())
                // The card waits for the owner, as a plan does.
                .timeout(3_600_000, 3_600_000),
            access,
        }
    }
}

#[async_trait]
impl Tool for AskOwner {
    fn contract(&self) -> &ToolContract {
        &self.contract
    }

    fn assess(&self, _input: &Value) -> CallAssessment {
        CallAssessment::from_contract(&self.contract, "ask the owner".into(), ASK_TOOL.into())
    }

    async fn call(&self, input: Value, ctx: ToolContext) -> anyhow::Result<ToolOutput> {
        let questions = match questions_of(&input) {
            Ok(questions) => questions,
            Err(e) => return Ok(ToolOutput::error(e)),
        };
        let agent = self.access.agent()?;
        let request = ApprovalRequest {
            request_id: uuid::Uuid::new_v4().to_string(),
            session_id: ctx.session_id.clone(),
            call_id: ctx.call_id.clone(),
            tool: ASK_TOOL.into(),
            input: json!({ "questions": questions }),
            summary: ASK_SUMMARY.into(),
            reason: ASK_REASON.into(),
            risk: Risk::Low,
            privileged: false,
            destructive: false,
            can_remember: false,
            rule_key: ASK_TOOL.into(),
            kind: ApprovalKind::Question,
            preview: None,
            agent: None,
            root_action: false,
            voice_ok: false,
            click_only: false,
            widens: false,
        };
        let request_id = request.request_id.clone();
        let (decision, via, by) = agent.broker().request_answered(request, &ctx.cancel).await;
        agent.answered_with_words(&ctx.session_id, &decision, &by);
        if let Some(audit) = &agent.audit {
            let mut data = json!({ "requestId": request_id, "tool": ASK_TOOL, "summary": ASK_SUMMARY, "decision": decision.label(), "via": via.label() });
            crate::audit::remote::answered(&mut data, by);
            if let Err(e) = audit.append(crate::audit::AuditKind::Approval, &ctx.session_id, data) {
                tracing::warn!("audit append failed: {e:#}");
            }
        }
        Ok(match decision {
            ApprovalDecision::Answer { answer } => ToolOutput::ok(serde_json::to_string(&json!({ "answers": answer })).unwrap_or_else(|_| "the owner answered".into())),
            ApprovalDecision::Deny { reason } => {
                let reason = reason.unwrap_or_else(|| "the owner dismissed the question".into());
                ToolOutput::ok(format!("the owner did not answer ({reason}); go on without it"))
            }
            other => ToolOutput::ok(format!("the owner {} the question without naming an option; go on as best you can", other.label())),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn q(label: &str) -> Value {
        json!({"questions": [{"question": "Which engine type?", "header": "Engine type",
            "options": [{"label": label, "description": "d"}, {"label": "Samples"}]}]})
    }

    #[test]
    fn the_questions_are_checked() {
        assert!(questions_of(&json!({})).unwrap_err().contains("questions is required"));
        assert!(questions_of(&json!({"questions": []})).unwrap_err().contains("1 to 4"));
        assert!(questions_of(&json!({"questions": [q("Hybrid"), q("A"), q("B"), q("C"), q("D")]})).unwrap_err().contains("1 to 4"));
        assert!(questions_of(&json!({"questions": [{"question": "q", "header": "h", "options": []}]})).unwrap_err().contains("1 to 12"));
        let many: Vec<Value> = (0..13).map(|i| json!({"label": format!("o{i}")})).collect();
        assert!(questions_of(&json!({"questions": [{"question": "q", "header": "h", "options": many}]})).unwrap_err().contains("1 to 12"), "13 options are too many");
        let few = questions_of(&json!({"questions": [{"question": "q", "header": "h", "options": [{"label": "Later"}]}]})).unwrap();
        assert_eq!(few[0].options.len(), 1, "one option is enough: the card always has the free answer");
        assert!(questions_of(&json!({"questions": [{"question": "q", "header": "a very long header", "options": [{"label": "a"}, {"label": "b"}]}]})).unwrap_err().contains("longer than 12"));
        let one = questions_of(&q("Hybrid")).unwrap();
        assert_eq!((one.len(), one[0].header.as_str(), one[0].options.len(), one[0].multi_select), (1, "Engine type", 2, false));
    }

    #[test]
    fn the_tool_is_read_only_and_in_the_agent_group() {
        let tool = AskOwner::new(AskAccess::default());
        assert_eq!(tool.contract().name, ASK_TOOL);
        assert!(tool.contract().read_only && !tool.contract().needs_approval && !tool.contract().always_ask, "the card it raises is its own wait, not an approval of the call");
        assert!(tool.contract().default_timeout_ms >= 3_600_000, "the card can wait for the owner");
        assert!(tool.assess(&json!({})).summary.contains("ask"));
        assert_eq!(crate::tools::group_of(ASK_TOOL), "agent", "tools.md section 19b: the agent group");
    }
}
