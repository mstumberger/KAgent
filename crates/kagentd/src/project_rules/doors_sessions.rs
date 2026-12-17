//! A ruled project's conversations are not listed, read, exported, archived, moved or found by `session_search` in a turn its rule
//! does not allow (routes.md section 12.11): asserted on the tool's answer and on the bodies that reach the fake providers.

use serde_json::json;

use super::doors::{doors, scope, Doors, LOCAL, REMOTE};

/// Words only acme's conversation holds (its title and its text).
const TITLE: &str = "Acme quarterly zebrahollow plan";
const TEXT: &str = "the zebrahollow lever of acme opens the vault";

async fn rig() -> (Doors, String, String) {
    let d = doors(json!({"mode": "localOnly"})).await;
    let acme = d.conversation(Some(&d.acme.clone()), TITLE, TEXT).await;
    let beta = d.conversation(Some(&d.beta.clone()), "Beta garden notes", "the beta garden needs water").await;
    (d, acme, beta)
}

/// Nothing of acme's conversation: its title, its text, its id. (A query echoes the model's own words, so the check is on what
/// only the conversation holds.)
fn clean(text: &str, acme_id: &str) -> bool {
    !text.contains("opens the vault") && !text.contains("Acme quarterly") && !text.contains(acme_id)
}

#[tokio::test]
async fn a_turn_whose_model_the_rule_refuses_gets_nothing_of_the_projects_conversations() {
    let (d, acme, _) = rig().await;
    d.turn(None, REMOTE, "sessions", json!({"action": "list"})).await;
    let told = Doors::told(&d.remote);
    assert!(told.contains("Beta garden notes"), "the list reached the model: {told}");
    d.turn(None, REMOTE, "sessions", json!({"action": "read", "session": acme})).await;
    d.turn(None, REMOTE, "session_search", json!({"query": "zebrahollow lever vault"})).await;
    assert!(clean(&told, &acme), "{told}");
    // The id is in the bodies only as the model's own argument of `read`; no title, no text.
    let sent = Doors::sent(&d.remote);
    assert!(!sent.contains("opens the vault") && !sent.contains("Acme quarterly"), "the remote provider got something of acme");
    assert!(d.remote.count() >= 6, "three turns, each a call and an answer: {}", d.remote.count());
    // The local model, which the rule allows, gets them in a turn of no project.
    d.turn(None, LOCAL, "sessions", json!({"action": "list"})).await;
    assert!(Doors::told(&d.local).contains(TITLE), "{}", Doors::told(&d.local));
    d.turn(None, LOCAL, "session_search", json!({"query": "zebrahollow lever"})).await;
    assert!(Doors::told(&d.local).contains("opens the vault"), "{}", Doors::told(&d.local));
}

#[tokio::test]
async fn the_list_leaves_it_out_and_says_nothing_about_it() {
    let (d, acme, _) = rig().await;
    let (_, list) = d.call("sessions", "s-remote", Some(scope(None, &[REMOTE])), json!({"action": "list"})).await;
    assert!(clean(&list, &acme) && list.contains("Beta garden notes"), "{list}");
    assert!(!list.contains("more") && !list.to_lowercase().contains("withheld") && !list.contains("rule") && !list.contains("acme"), "nothing about what was left out: {list}");
    // The project's own turn, and a turn the rule allows, get it.
    let (_, own) = d.call("sessions", "s-acme", Some(scope(Some(&d.acme), &[REMOTE])), json!({"action": "list"})).await;
    assert!(own.contains(TITLE), "{own}");
    let (_, allowed) = d.call("sessions", "s-local", Some(scope(None, &[LOCAL])), json!({"action": "list"})).await;
    assert!(allowed.contains(TITLE), "{allowed}");
    // A turn of another project, without a rule of its own, whose fallback is remote.
    let (_, other) = d.call("sessions", "s-beta", Some(scope(Some(&d.beta), &[LOCAL, REMOTE])), json!({"action": "list"})).await;
    assert!(clean(&other, &acme), "{other}");
}

#[tokio::test]
async fn reading_a_withheld_conversation_answers_as_one_that_does_not_exist() {
    let (d, acme, _) = rig().await;
    let remote = Some(scope(None, &[REMOTE]));
    let missing = "0f0f0f0f-aaaa-4bbb-8ccc-1234567890ab";
    for action in ["read", "export", "archive"] {
        let withheld = d.call("sessions", "s-remote", remote.clone(), json!({"action": action, "session": acme})).await;
        let absent = d.call("sessions", "s-remote", remote.clone(), json!({"action": action, "session": missing})).await;
        assert_eq!(withheld.0, absent.0, "{action}: the same status");
        assert_eq!(withheld.1.replace(&acme, "<id>"), absent.1.replace(missing, "<id>"), "{action}: the same words");
        assert!(clean(&withheld.1.replace(&acme, ""), &acme), "{action}: {}", withheld.1);
    }
    // A prefix of its id is not found either.
    let (_, prefix) = d.call("sessions", "s-remote", remote.clone(), json!({"action": "read", "session": &acme[..8]})).await;
    assert!(!prefix.contains("opens the vault"), "{prefix}");
    let (_, moved) = d.call("sessions", "s-remote", remote, json!({"action": "move", "session": acme, "path": ""})).await;
    assert!(!moved.contains("Acme quarterly"), "{moved}");
    assert_eq!(d.agent.store().meta(&acme).await.unwrap().project.as_deref(), Some(d.acme.as_str()), "nothing changed");
    // Its own project reads it.
    let (error, read) = d.call("sessions", "s-acme", Some(scope(Some(&d.acme), &[LOCAL])), json!({"action": "read", "session": acme})).await;
    assert!(!error && read.contains("opens the vault"), "{read}");
}

#[tokio::test]
async fn session_search_skips_it_and_rules_that_cannot_be_read_withhold_everywhere() {
    let (d, acme, _) = rig().await;
    let (_, found) = d.call("session_search", "s-remote", Some(scope(None, &[REMOTE])), json!({"query": "zebrahollow lever garden"})).await;
    assert!(clean(&found, &acme) && found.contains("Beta garden notes"), "{found}");
    let (_, found) = d.call("session_search", "s-local", Some(scope(None, &[LOCAL])), json!({"query": "zebrahollow lever"})).await;
    assert!(found.contains("opens the vault") && found.contains(TITLE), "{found}");
    d.break_rules();
    let (_, list) = d.call("sessions", "s-local", Some(scope(None, &[LOCAL])), json!({"action": "list"})).await;
    let (_, found) = d.call("session_search", "s-local", None, json!({"query": "zebrahollow lever"})).await;
    assert!(clean(&list, &acme) && clean(&found, &acme), "fail closed: {list} {found}");
}

#[tokio::test]
async fn no_scope_withholds_only_a_restricting_project_and_any_changes_nothing() {
    let (d, acme, _) = rig().await;
    let (_, list) = d.call("sessions", "no-turn", None, json!({"action": "list"})).await;
    assert!(clean(&list, &acme) && list.contains("Beta garden notes"), "{list}");
    d.settings.write().unwrap().patch(json!({"projectRules": {"rules": {&d.acme: {"mode": "any"}}}})).unwrap();
    let (_, list) = d.call("sessions", "s-remote", Some(scope(None, &[REMOTE])), json!({"action": "list"})).await;
    assert!(list.contains(TITLE), "a rule of any: as before: {list}");
}

#[tokio::test]
async fn the_live_voice_model_gets_nothing_even_after_an_allowed_turn_of_its_session() {
    let (d, acme, _) = rig().await;
    d.rules.set_scope("voice-1", scope(None, &[LOCAL]));
    let call = kagent_core::protocol::ToolCall { id: "c1".into(), name: "sessions".into(), input: json!({"action": "list"}) };
    let cancel = tokio_util::sync::CancellationToken::new();
    let (turn, _) = d.agent.execute_call("voice-1", "turn-1", &call, &cancel, Default::default()).await;
    assert!(turn.content.contains(TITLE), "{}", turn.content);
    let (live, _) = d.agent.execute_call("voice-1", "live", &call, &cancel, Default::default()).await;
    assert!(clean(&live.content, &acme) && live.content.contains("Beta garden notes"), "{}", live.content);
}
