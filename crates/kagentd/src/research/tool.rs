//! The tool `research` (research.md section 6): the agent proposes a research, the owner's card starts it. Where nobody can answer a card it
//! is refused, or runs inside the amount the owner set for that.

use std::collections::HashSet;
use std::sync::Mutex;

use async_trait::async_trait;
use kagent_core::research::report::line;
use kagent_core::research::Depth;
use kagent_core::tool::{CallAssessment, CallSite, Risk, SideEffect, Tool, ToolContext, ToolContract, ToolOutput};
use kagent_providers::price::money;
use serde_json::{json, Value};

use super::store::By;
use super::{Ask, NoStart, Place, Plan, Research, ResearchCell};

const NAME: &str = "research";
const NO_AMOUNT: &str = "nobody is here to allow it, and the owner set no amount for unattended research (Settings, research.unattendedCost)";

pub struct ResearchTool {
    contract: ToolContract,
    cell: ResearchCell,
    /// Calls that need no card, by conversation and call: looked up right before the assessment. `call` looks again and trusts none of it.
    uncarded: Mutex<HashSet<(String, String)>>,
}

fn strings(input: &Value, key: &str) -> Vec<String> {
    input.get(key).and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_str).map(str::to_string).collect()).unwrap_or_default()
}

fn ask_of(input: &Value) -> Ask {
    Ask {
        question: input.get("question").and_then(Value::as_str).unwrap_or("").into(),
        depth: input.get("depth").and_then(|d| serde_json::from_value::<Depth>(d.clone()).ok()),
        sites: strings(input, "sites"),
        without: strings(input, "without"),
        max_cost: None,
    }
}

/// `at most 0.50 USD`, or why no amount holds.
fn cost_words(plan: &Plan) -> String {
    if plan.priced {
        format!("at most {}", money(plan.max_cost, &plan.currency))
    } else {
        "the price of the model is not known, so no amount limits it".into()
    }
}

impl ResearchTool {
    pub fn new(cell: ResearchCell) -> Self {
        let mut contract = ToolContract::read_only(
            NAME,
            "Start a deep research: KAgent searches the web, reads several pages in the background and writes a report whose quotes it checked against the pages. For a question one page does not answer (comparisons, evidence, an overview). Not for a quick fact (web_search), a page you know (web_fetch), or anything on this machine. The owner is asked first. It returns at once; the report comes into the conversation later, so do not wait for it and do not search for the same thing.",
            json!({"type":"object","properties":{
                "question":{"type":"string","description":"the whole question, 1 to 1000 characters; it leaves the machine as search queries, so put nothing private in it"},
                "depth":{"type":"string","enum":["quick","normal","thorough"],"description":"about 6, 15 or 30 pages; leave out for the owner's default"},
                "sites":{"type":"array","items":{"type":"string"},"description":"read only these sites, like example.com"},
                "without":{"type":"array","items":{"type":"string"},"description":"never read these sites"}
            },"required":["question"]}),
        )
        .mutating(SideEffect::Network, Risk::Medium)
        .timeout(30_000, 30_000);
        contract.always_ask = true;
        Self { contract, cell, uncarded: Mutex::default() }
    }

    /// The amount a call from here runs under without a card (`Some`), with a card (`None`), or why it may not run.
    async fn allowed(research: &Research, session: &str) -> Result<Option<i64>, String> {
        match research.place(session).await {
            Place::Attended => Ok(None),
            Place::Never(who) => Err(format!("a research is not started from {who}")),
            Place::Unattended => research.deps.settings.read().unwrap().research_config().unattended_micro().map(Some).ok_or_else(|| NO_AMOUNT.into()),
        }
    }

    async fn checked(&self, input: &Value, session: &str) -> Result<(Plan, Option<i64>), String> {
        let research = self.cell.get().ok_or("KAgent is still starting")?;
        let cap = Self::allowed(research, session).await?;
        let plan = research.plan(session, &ask_of(input), cap).await.map_err(|e| e.text().to_string())?;
        Ok((plan, cap))
    }
}

#[async_trait]
impl Tool for ResearchTool {
    fn contract(&self) -> &ToolContract {
        &self.contract
    }

    fn assess(&self, input: &Value) -> CallAssessment {
        let question = line(input.get("question").and_then(Value::as_str).unwrap_or(""), 200);
        let mut a = CallAssessment::from_contract(&self.contract, format!("research the web: \"{question}\""), NAME.into());
        // Asked in every mode, full control included, and never remembered: the question leaves the machine and the work costs.
        a.full_asks = true;
        a.ask_reason = Some("a research sends its question to search engines and may cost: the owner is asked every time".into());
        a
    }

    async fn prime_with(&self, input: &Value, ctx: &ToolContext) {
        if matches!(self.checked(input, &ctx.session_id).await, Ok((_, Some(_)))) {
            let mut all = self.uncarded.lock().unwrap();
            if all.len() > 64 {
                all.clear();
            }
            all.insert((ctx.session_id.clone(), ctx.call_id.clone()));
        }
    }

    fn assess_for(&self, input: &Value, site: &CallSite<'_>) -> CallAssessment {
        let mut a = self.assess(input);
        if self.uncarded.lock().unwrap().remove(&(site.session_id.to_string(), site.call_id.to_string())) {
            (a.needs_approval, a.always_ask, a.full_asks) = (false, false, false);
        }
        a
    }

    async fn precheck(&self, input: &Value, ctx: &ToolContext) -> Option<String> {
        self.checked(input, &ctx.session_id).await.err().map(|why| format!("not executed: {why}"))
    }

    async fn preview(&self, input: &Value, ctx: &ToolContext) -> Option<String> {
        let (plan, _) = self.checked(input, &ctx.session_id).await.ok()?;
        let l = plan.depth.limits();
        let mut out = format!("Question, as it will be used:\n{}\n\nUp to {} pages, {} searches, {} minutes; {}.\n", plan.question, l.pages, l.searches, l.time.as_secs() / 60, cost_words(&plan));
        out.push_str(&if plan.models.main == plan.models.reader { format!("Model: {}\n", plan.models.main) } else { format!("Model: {}; pages are read by {}\n", plan.models.main, plan.models.reader) });
        for (what, sites) in [("Only these sites", &plan.sites), ("Never these sites", &plan.without)] {
            if !sites.is_empty() {
                out.push_str(&format!("{what}: {}\n", sites.join(", ")));
            }
        }
        out.push_str("The search queries go to your search engines.");
        Some(out)
    }

    async fn call(&self, input: Value, ctx: ToolContext) -> anyhow::Result<ToolOutput> {
        let (plan, cap) = match self.checked(&input, &ctx.session_id).await {
            Ok(checked) => checked,
            Err(why) => return Ok(ToolOutput::not_done(&why, "tell the owner; do not try the same research another way")),
        };
        let Some(research) = self.cell.get() else { return Ok(ToolOutput::error("KAgent is still starting")) };
        let cost = cost_words(&plan);
        Ok(match research.start(&ctx.session_id, plan, if cap.is_some() { By::Unattended } else { By::Agent }).await {
            Ok(job) => ToolOutput::ok(format!("started research {} ({cost}). The report comes into the conversation when it is done. Do not wait for it and do not search for the same thing.", job.id)),
            Err(e @ (NoStart::Bad(_) | NoStart::Gone | NoStart::Conflict(_))) => ToolOutput::not_done(e.text(), "tell the owner"),
        })
    }
}
