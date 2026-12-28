//! A secret planted in every place an export takes text from (workflows.md section 33.4): the messages of a stored request, the pinned
//! profile prompt, the pins, a command's argv, a question and the workflow's name.

use kagent_core::agent::children::SUBAGENT_HEAD;
use kagent_core::workflow::pins::{PinnedModel, PinnedProfile, Pins, PINS_VERSION};
use kagent_core::workflow::{Kind, Role};
use serde_json::json;

use super::rig;

/// Made up; a form the older scrub did not know.
const PLANTED: &str = "DB_PASSWORD=pw-planted";

#[tokio::test]
async fn a_secret_in_any_of_these_places_is_in_no_byte_of_the_archive() {
    let mut rig = rig("plain").await;
    let implementer = rig.run.tasks[0].workers[0].session.clone();
    let sent = json!({"session": implementer, "role": "implementer", "task": "T1", "model": "p::m", "system": format!("{SUBAGENT_HEAD}Implement."),
        "messages": [{"role": "user", "content": "do it"}, {"role": "user", "content": format!("SENT-MESSAGE {PLANTED}")}], "tools": [], "cut": false});
    rig.put(&format!("prompts/{implementer}.json"), &sent.to_string());
    let name = rig.run.definition.step(Role::Implementer).and_then(|s| s.worker.as_ref()).unwrap().profile.clone();
    let profile = serde_json::from_value(json!({"name": name, "description": "d", "model": "", "toolGroups": [], "maxIterations": 3, "prompt": format!("PINNED-PROMPT {PLANTED}"), "readOnly": false})).unwrap();
    let pinned = PinnedProfile { kind: Kind::Subagent, name, hash: "a".repeat(64), model: format!("PINNED-MODEL {PLANTED}"), subagent: Some(profile), coder: None, withheld: None };
    let models = vec![serde_json::from_value::<PinnedModel>(json!({"who": "implementer", "model": format!("ROLE-MODEL {PLANTED}")})).unwrap()];
    rig.run.pins = Some(Pins { version: PINS_VERSION, engine: "9".into(), definition_hash: "b".repeat(64), checks_hash: "c".repeat(64), profiles: vec![pinned], models, rerun_of: None, mac: "d".repeat(64) });
    rig.run.tasks[0].rounds[0].checks[0].argv = vec!["deploy".into(), "--password".into(), "pw-planted".into()];
    rig.run.questions = vec![serde_json::from_value(json!({"id": "q1", "task": "T1", "text": format!("QUESTION {PLANTED}"), "options": [PLANTED], "blocking": false, "state": "open", "askedAt": chrono::Utc::now()})).unwrap()];
    rig.run.workflow = format!("WORKFLOW {PLANTED}");
    let entries = rig.build().await;
    let raw = String::from_utf8_lossy(&super::super::tar::tests::gunzip(&super::super::tar::pack(&entries, 0).unwrap())).into_owned();
    assert!(!raw.contains("pw-planted"), "...{}", raw.split("pw-planted").next().unwrap().chars().rev().take(120).collect::<String>().chars().rev().collect::<String>());
    for place in ["SENT-MESSAGE", "PINNED-PROMPT", "PINNED-MODEL", "QUESTION", "WORKFLOW", "--password"] {
        assert!(raw.contains(place), "{place} is in the archive, so the search above saw it");
    }
}
