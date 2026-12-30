//! docs/specs/self-test.md, case G15: the input that runs is the input the card showed, also when a hook rewrote it.

use serde_json::json;

use kagent_core::agent::TurnOpts;
use kagent_core::permission::{ApprovalDecision, PermissionMode};

use crate::rig::*;

#[tokio::test]
async fn what_runs_is_what_the_card_showed() {
    let asked = json!({"path": "/tmp/notes.txt", "content": "asked"});
    let shown = json!({"path": "/tmp/notes.txt", "content": "rewritten by the hook"});
    for (with_hook, runs) in [(false, &asked), (true, &shown)] {
        // `write_file` here is the rig's stand-in: it answers with the input it was given and writes nothing.
        let r = rig(PermissionMode::Ask, vec![], &[], with_hook, vec![calls("write_file", asked.clone()), says("done")]).await;
        if with_hook {
            r.fake.set(Rule::Replace(shown.clone()));
        }
        let side = answering(&r, vec![ApprovalDecision::AllowOnce]);
        let (result, _) = turn(&r, "note it", TurnOpts::default()).await;
        let card = side.await.unwrap().remove(0);
        completed(&result);
        assert_eq!(&card.input, runs, "hook {with_hook}: the card shows it");
        let ran: serde_json::Value = serde_json::from_str(&tool_results(&r).await[0].0).unwrap();
        assert_eq!(ran, card.input, "hook {with_hook}: and it is what ran");
    }
}
