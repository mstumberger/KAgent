//! A `conversation` node (flows.md section 3.8, security work): a text of the flow for a conversation. It is not the owner's word and starts no
//! turn: it is kept as a message of the daemon (`Via::Agent`), with the values of other nodes in their fence.

use tokio_util::sync::CancellationToken;

use super::definition::Place;
use super::output::Output;
use super::state::FlowRun;
use super::walk::Ran;
use crate::audit::remote;
use crate::session::SessionOrigin;
use crate::workflow::engine::Engine;
use crate::workflow::model::Run;

/// Nothing was posted, and that is no failure.
fn skipped(why: &str) -> Ran {
    Ran::ok(Output::new(true, &format!("nothing was posted: {why}")).with("posted", false))
}

impl Engine {
    pub(super) async fn conversation_node(&self, run: &Run, flow: &FlowRun, (id, to, title, text): (&str, Place, Option<&str>, &str), cancel: &CancellationToken) -> Ran {
        let text = match flow.values(run).for_model(text) {
            Ok(text) => format!("[Run {} \"{}\" says]\n{text}", run.id, run.title),
            Err(why) => return Ran::broken(format!("the node `{id}`: {why}")),
        };
        let store = self.agent.store();
        let session = match to {
            Place::Origin => {
                let Some(origin) = run.origin_session.clone() else { return skipped("no conversation started this run") };
                if store.meta(&origin).await.is_err() {
                    return skipped("the conversation that started this run is gone");
                }
                // The run's text goes only to a conversation its project's rule allows (routes.md section 12.11).
                if !self.origin_hears(&origin, &run.project).await {
                    return skipped("the conversation that started this run may not hear of this project");
                }
                origin
            }
            Place::New => {
                let made = async {
                    let mut meta = store.create_with(title.unwrap_or("Flow"), SessionOrigin::Chat, None).await?;
                    meta.project = Some(run.project.clone());
                    store.save_meta(&meta).await?;
                    anyhow::Ok(meta.id)
                };
                match made.await {
                    Ok(id) => id,
                    Err(e) => return Ran::broken(format!("the node `{id}` could not open a conversation: {e}")),
                }
            }
        };
        // The devices whose words are in the run are behind this text too.
        let post = remote::scope(run.started_by.clone(), remote::with_words(remote::of_words(&run.words), self.agent.leave(&session, &text)));
        let posted = tokio::select! {
            posted = post => posted,
            _ = cancel.cancelled() => return Ran::Gone,
        };
        match posted {
            Ok(()) if to == Place::New => Ran::ok(Output::new(true, "posted in a new conversation").with("posted", true).with("session", session.as_str())),
            Ok(()) => Ran::ok(Output::new(true, "posted in the conversation that started this run").with("posted", true)),
            Err(e) => Ran::broken(format!("the node `{id}` could not post: {e}")),
        }
    }
}
