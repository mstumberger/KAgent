//! What the owner's page reads of a trigger (api.md section 35).

use serde::Serialize;
use serde_json::{json, Value};

use super::claim::{Receipt, ReceiptState};
use super::fire::Triggers;
use super::state::Queued;
use super::{Source, Trigger};
use crate::tasks::store::policy::Word;

/// A receipt with the name its route takes.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ReceiptView {
    hash: String,
    #[serde(flatten)]
    receipt: Receipt,
}

impl Triggers {
    pub fn view(&self, t: &Trigger) -> Value {
        let (changed, unusable) = match self.still_approved(t) {
            Ok(()) => (None, None),
            Err((Word::NotUsable, why)) => (None, Some(why)),
            Err((_, why)) => (Some(why), None),
        };
        let state = self.states.get(&t.id);
        let unstarted: Vec<ReceiptView> = self.unstarted(&t.id).into_iter().map(|r| ReceiptView { hash: r.hash(), receipt: r }).collect();
        let last = self.receipts.list(&t.id).into_iter().find(|r| r.state == ReceiptState::Started);
        let mut out = serde_json::to_value(t).unwrap_or_default();
        if let Value::Object(out) = &mut out {
            out.remove("mac");
        }
        let more = json!({
            "problem": t.problem,
            "definitionChanged": changed.is_some(),
            "changed": changed,
            "workflowProblem": unusable,
            "sourceText": t.source.describe(),
            "lastStart": last.map(|r| json!({"at": r.at, "run": r.run})),
            "unstarted": unstarted,
            "mismatch": state.mismatch,
            "queued": state.queued.map(|Queued { at, event, .. }| json!({"at": at, "key": event.key()})),
            "poll": matches!(t.source, Source::Github { .. }).then(|| json!({"at": state.polled_at, "problem": self.polls.lock().unwrap().get(&t.id).and_then(|p| p.problem.clone())})),
        });
        if let (Value::Object(out), Value::Object(more)) = (&mut out, more) {
            out.extend(more);
        }
        out
    }

    pub fn views(&self) -> Vec<Value> {
        self.store.list().iter().map(|t| self.view(t)).collect()
    }
}
