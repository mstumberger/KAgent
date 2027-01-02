//! A `for_each` node (flows.md section 3.7, security work): one worker, check or tool, once per item of a list that a worker gave. The items are
//! data: they reach the prompt of the inner worker, fenced, and nothing else. Everything an inner run uses counts for this node and its run.

use std::sync::Arc;

use futures::stream::{FuturesUnordered, StreamExt};
use tokio_util::sync::CancellationToken;

use super::definition::Node;
use super::inner::MAX_PARALLEL;
use super::nodes::brief;
use super::output::Output;
use super::state::{FlowRun, ItemRun};
use super::template::OneItem;
use super::walk::Ran;
use crate::agent::children::cut;
use crate::workflow::definition::Role;
use crate::workflow::engine::Engine;
use crate::workflow::model::{Run, TaskState};
use crate::workflow::prompts;
use crate::workflow::worker::Prompt;

/// What is kept of the result of one item.
const MAX_KEPT_CHARS: usize = 600;

/// Of two things that end the node's look, the one that counts: the run cannot go on, it was stopped, or the record changed.
fn graver(was: Option<Ran>, new: Ran) -> Option<Ran> {
    Some(match (was, new) {
        (Some(was @ Ran::Finish(..)), _) => was,
        (Some(was @ Ran::Gone), new) if !matches!(new, Ran::Finish(..)) => was,
        (_, new) => new,
    })
}

/// What the node gives when every item ended.
fn outcome(mut items: Vec<ItemRun>) -> Ran {
    items.sort_unstable_by_key(|i| i.n);
    let failed: Vec<String> = items.iter().filter(|i| !i.ok).map(|i| i.n.to_string()).collect();
    let lines: Vec<String> = items.iter().map(|i| format!("{}. {}: {}", i.n, if i.ok { "ok" } else { "failed" }, i.text)).collect();
    let (total, bad) = (items.len() as u64, failed.len() as u64);
    let output = Output::new(bad == 0, &lines.join("\n")).with("total", total).with("done", total - bad).with("failed", bad).with("failed_items", failed.join(", ").as_str());
    let (on, why) = if bad == 0 { ("ok", String::new()) } else { ("failed", format!("{bad} of {total} items failed")) };
    Ran::Ended { on: on.into(), output, why, used: None }
}

impl Engine {
    pub(super) async fn for_each_node(self: &Arc<Self>, run: &Run, flow: &FlowRun, (id, list, inner, parallel): (&str, &str, &str, u32), cancel: &CancellationToken) -> Ran {
        let (Some(task), Some(inner), Some(now)) = (run.task(id).cloned(), flow.definition.node(inner), flow.now()) else { return Ran::broken(format!("the node `{id}` has nothing to run")) };
        // The parks were used up.
        if task.state == TaskState::Failed {
            return Ran::failed_with("it was parked too often", &task.error);
        }
        if self.ensure_attempt(run, &task, cancel) {
            return Ran::Again;
        }
        let (from, items) = match flow.items(list) {
            Ok(found) => found,
            Err(why) => return Ran::failed(&why),
        };
        let restarted = task.workers.iter().any(|w| w.round == now.rounds);
        // What ended before a park, a pause or a hold is not run again.
        let mut todo = (1u32..).zip(&items).filter(|(n, _)| !now.items.iter().any(|i| i.n == *n)).map(|(n, text)| OneItem { n, from: &from, text });
        let (mut running, mut stop) = (FuturesUnordered::new(), None);
        loop {
            while stop.is_none() && running.len() < parallel.clamp(1, MAX_PARALLEL) as usize {
                let Some(item) = todo.next() else { break };
                match self.may_start(&run.id, id, cancel) {
                    None => running.push(async move { (item.n, self.one_item(run, flow, (id, inner), item, restarted, cancel).await) }),
                    Some(why) => stop = Some(why),
                }
            }
            let Some((n, ran)) = running.next().await else { break };
            match ran {
                Ran::Ended { output, .. } => {
                    if !self.keep_item(&run.id, id, ItemRun { n, ok: output.ok, text: cut(output.text.trim(), MAX_KEPT_CHARS).to_string() }, cancel) {
                        stop = graver(stop, Ran::Gone);
                    }
                }
                other => stop = graver(stop, other),
            }
        }
        if let Some(stop) = stop {
            return stop;
        }
        match self.get(&run.id).and_then(|r| r.flow).and_then(|f| f.node(id).map(|n| n.items.clone())) {
            Some(ended) if ended.len() == items.len() => outcome(ended),
            _ => Ran::Gone,
        }
    }

    /// Why no further item starts now: the run is over or was paused, the node is held, or a budget is spent.
    fn may_start(&self, run_id: &str, id: &str, cancel: &CancellationToken) -> Option<Ran> {
        let Some(run) = self.get(run_id).filter(|_| !cancel.is_cancelled()) else { return Some(Ran::Gone) };
        if self.held(run_id) || run.task(id).is_none_or(|t| !t.state.is_working()) {
            return Some(Ran::Again);
        }
        let hold = self.gate_start(&run, id, Role::Implementer)?;
        self.park_hold(run_id, id, cancel, &hold);
        Some(Ran::Again)
    }

    /// One inner run. The command of a check and the arguments of a tool are the definition's own words every time.
    async fn one_item(self: &Arc<Self>, run: &Run, flow: &FlowRun, (id, inner): (&str, &Node), item: OneItem<'_>, restarted: bool, cancel: &CancellationToken) -> Ran {
        match inner {
            Node::Worker { prompt, .. } => {
                let mut values = flow.values(run);
                values.item = Some(item);
                let asked = match values.for_model(prompt) {
                    Ok(text) => text,
                    Err(why) => return Ran::broken(format!("the node `{}`: {why}", inner.id())),
                };
                let fresh = brief(&asked, restarted, "") + &prompts::event_block(run.event.as_ref());
                let what = format!("Step {id} of {}, item {}", run.workflow, item.n);
                let out = self.watched(run, id, &what, Prompt { fresh, resume: None, skill: None }, flow.now().map_or(1, |n| n.rounds), cancel).await;
                // Stopped because the node waits for the owner: no failure of this item.
                if out.is_err() && self.held(&run.id) {
                    return Ran::Again;
                }
                self.worker_ended(run, id, out, true, cancel)
            }
            Node::Check { .. } => self.check_node(run, flow, id, inner, cancel).await,
            Node::Tool { tool, args, .. } => self.tool_node(run, flow, &format!("{id}:{}", item.n), (tool, args), cancel).await,
            _ => Ran::broken(format!("the node `{id}` cannot run `{}`", inner.id())),
        }
    }

    fn keep_item(&self, run_id: &str, id: &str, item: ItemRun, cancel: &CancellationToken) -> bool {
        let kept = self.modify_if(run_id, Some(cancel), |r| r.flow.as_mut().and_then(|f| f.node_mut(id)).map(|n| n.items.push(item)).is_some());
        matches!(kept, Ok(Some(true)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_outcome_says_which_items_failed_in_their_order() {
        let item = |n, ok| ItemRun { n, ok, text: format!("said {n}") };
        let Ran::Ended { on, output, why, .. } = outcome(vec![item(3, false), item(1, true), item(2, false)]) else { panic!("it ended") };
        assert_eq!((on.as_str(), why.as_str(), output.ok), ("failed", "2 of 3 items failed", false));
        assert_eq!(output.text, "1. ok: said 1\n2. failed: said 2\n3. failed: said 3");
        let field = |name: &str| output.fields[name].text();
        assert_eq!([field("total"), field("done"), field("failed"), field("failed_items")], ["3", "1", "2", "2, 3"]);
        assert!(matches!(outcome(vec![]), Ran::Ended { on, .. } if on == "ok"), "an empty list is no failure");
    }
}
