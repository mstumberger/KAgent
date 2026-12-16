//! What plain code finds in the fixture `cf7e90a7` (written after the table of section 2 of the plan, never the owner's session) and in
//! sessions made for one signal each; the excerpt keeps the numbers and the audit lines and holds no secret.

use kagent_core::protocol::{Message, Via};
use kagent_core::session::{SessionOrigin, SessionStore};
use serde_json::json;

use super::detect::{signals, Kind, Signal};
use super::excerpt;
use super::fixture::{self, call, owner};
use super::source;

async fn load(store: &SessionStore, audit: &std::path::Path, id: &str) -> source::Source {
    source::load(store, audit, id).await.unwrap()
}

fn of(s: &[Signal], kind: Kind) -> Option<&Signal> {
    s.iter().find(|x| x.kind == kind)
}

#[tokio::test]
async fn the_fixture_session_gives_the_looping_subagent_the_double_approval_and_the_rest() {
    let dir = tempfile::tempdir().unwrap();
    let store = SessionStore::new(dir.path().join("sessions")).unwrap();
    let audit = dir.path().join("audit.jsonl");
    fixture::cf7e90a7(&store, &audit).await;
    let src = load(&store, &audit, fixture::CF).await;
    let s = signals(&src);
    let looping = of(&s, Kind::LoopingSubagent).expect("the looping subagent");
    assert_eq!((looping.subject.as_str(), looping.messages.clone()), ("coder_run", vec![10, 12, 14, 16]), "{looping:?}");
    let double = of(&s, Kind::DoubleApproval).expect("the double approval");
    assert_eq!((double.subject.as_str(), double.messages.clone()), ("coder_run", vec![10, 12, 14, 16]));
    assert!(double.sentence.contains("4 times"), "{}", double.sentence);
    let error = of(&s, Kind::ErrorAfterCard).expect("the error after its card");
    assert_eq!(error.messages, vec![10, 11]);
    let failed = of(&s, Kind::FailedSubagent).expect("the failed subagent");
    assert_eq!(failed.messages, vec![7]);
    let said = of(&s, Kind::OwnerCorrection).expect("I said use Claude Code");
    assert_eq!((said.subject.as_str(), said.messages.clone()), ("use-claude-code", vec![9]));
    assert!(of(&s, Kind::NoAnswer).is_none() && of(&s, Kind::RepeatedCall).is_none(), "{s:?}");
    // Every message a signal names is in the session.
    for sig in &s {
        assert!(sig.messages.iter().all(|&n| src.message(n).is_some()), "{sig:?}");
    }
}

#[tokio::test]
async fn a_clean_session_has_no_signal_and_each_kind_is_found_on_its_own() {
    let dir = tempfile::tempdir().unwrap();
    let store = SessionStore::new(dir.path().join("sessions")).unwrap();
    let audit = dir.path().join("audit.jsonl");
    fixture::clean(&store, "clean1").await;
    assert!(signals(&load(&store, &audit, "clean1").await).is_empty());

    // The same read three times: a repeated call. A turn that ended with no answer.
    let read = || call("r", "read_file", json!({"path": "/etc/hosts"}));
    let m = vec![
        owner("show the hosts file"),
        Message::assistant("", vec![read()]),
        Message::tool_result(&read(), "127.0.0.1 localhost", false),
        Message::assistant("", vec![call("r", "read_file", json!({"path": "/etc/hosts"}))]),
        Message::tool_result(&read(), "127.0.0.1 localhost", false),
        Message::assistant("", vec![read()]),
        Message::tool_result(&read(), "127.0.0.1 localhost", false),
        owner("hello?"),
        Message::user("[note] the turn stopped").with_via(Via::Note),
    ];
    fixture::write(&store, "rep", "Hosts", SessionOrigin::Voice, &m).await;
    let s = signals(&load(&store, &audit, "rep").await);
    assert_eq!(of(&s, Kind::RepeatedCall).map(|x| x.messages.clone()), Some(vec![2, 4, 6]));
    let none = s.iter().filter(|x| x.kind == Kind::NoAnswer).collect::<Vec<_>>();
    assert_eq!(none.len(), 2, "two turns ended with no text: {s:?}");
    assert_eq!((none[0].subject.as_str(), none[0].messages.clone()), ("read_file", vec![1]));
    assert_eq!((none[1].subject.as_str(), none[1].messages.clone()), ("none", vec![8]));
    // A correction before any answer is not one.
    fixture::write(&store, "first", "First", SessionOrigin::Chat, &[Message::user("I said hello"), Message::assistant("Hi.", vec![])]).await;
    assert!(of(&signals(&load(&store, &audit, "first").await), Kind::OwnerCorrection).is_none());
}

#[tokio::test]
async fn the_excerpt_keeps_the_numbers_and_the_audit_lines_and_holds_no_secret() {
    let dir = tempfile::tempdir().unwrap();
    let store = SessionStore::new(dir.path().join("sessions")).unwrap();
    let audit = dir.path().join("audit.jsonl");
    let m = vec![
        owner("my key is sk-abc123def456ghi789jkl012mno and the token kagent-token-0123456789"),
        Message::assistant("I will not use it. ``` close the fence", vec![]),
    ];
    fixture::write(&store, "sec", "Keys", SessionOrigin::Voice, &m).await;
    let src = load(&store, &audit, "sec").await;
    let redact = |t: &str| kagent_core::secrets::scrub(&t.replace("kagent-token-0123456789", "<redacted: KAgent API token>"));
    let e = excerpt::make(&src, &[], &redact, excerpt::CAP);
    assert!(e.text.starts_with("[#1 owner, speech-to-text] my key is"), "{}", e.text);
    assert!(!e.text.contains("sk-abc") && !e.text.contains("kagent-token-0123456789"), "{}", e.text);
    assert!(e.text.contains("[#2 assistant] I will not use it. ''' close the fence"), "a fence inside cannot close the job's");
    // The fixture: the audit lines stand after the call they belong to.
    fixture::cf7e90a7(&store, &audit).await;
    let src = load(&store, &audit, fixture::CF).await;
    let e = excerpt::make(&src, &signals(&src), &redact, excerpt::CAP);
    assert!(e.text.contains("[#10 call coder_run]") && e.text.contains("[audit] approval coder_run \"start Claude Code (claude-plan) in KAgent\": allowOnce by voice"), "{}", e.text);
    assert!(e.text.contains("[#11 result coder_run, error] the project KAgent is not known"), "{}", e.text);
    assert!(e.text.contains("[#19 report of a subagent]"), "{}", e.text);
}
