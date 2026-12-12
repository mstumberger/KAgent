//! The contracts and the arguments of the subagent tools (tools.md section 21): what a call
//! may do, how long it may wait, and how the job and the profile are read.

use super::*;
use crate::agent::children::MAX_DESCRIPTION_CHARS;

#[test]
fn the_job_takes_one_text_or_its_lines() {
    let run = |v: Value| serde_json::from_value::<RunArgs>(v).map(|a| (a.description, a.prompt, a.profile, a.model, a.background));
    assert_eq!(run(json!({"description": "d", "prompt": "one text"})).unwrap(), ("d".into(), "one text".into(), None, None, None));
    let lines = run(json!({"description": "d", "prompt": ["line 1", "line 2"], "profile": "explore", "background": false})).unwrap();
    assert_eq!((lines.1.as_str(), lines.2.as_deref(), lines.4), ("line 1\nline 2", Some("explore"), Some(false)), "lines are joined with line breaks");
    assert!(run(json!({"description": "d", "prompt": 7})).is_err(), "the job must be text");
    assert!(run(json!({"description": "d", "prompt": ["ok", 7]})).is_err(), "and every line of it");
    assert!(run(json!({"prompt": "p"})).is_err(), "the description is required");
    assert!(run(json!({"description": "d", "prompt": "p", "background": true})).unwrap().4 == Some(true));
    // The brief (agent-loop.md F.2): `done_when`, `known` and `constraints` are text or lines, the budget a number.
    let brief = serde_json::from_value::<RunArgs>(json!({"description": "d", "prompt": "p", "done_when": "a\nb", "known": ["x (source: y)"], "budget_calls": 12, "budget_minutes": 3})).unwrap();
    assert_eq!((brief.done_when.len(), brief.known.len(), brief.constraints.len()), (2, 1, 0));
    assert!(serde_json::from_value::<RunArgs>(json!({"description": "d", "prompt": "p", "done_when": 7})).is_err());
    assert!(serde_json::from_value::<WaitArgs>(json!({"ids": ["a"], "timeout_sec": 5})).is_ok() && serde_json::from_value::<WaitArgs>(json!({"timeoutSec": 5})).is_err());
    assert!(serde_json::from_value::<WaitArgs>(json!({"id": "a"})).is_err(), "a key that is not a field is refused");
}

#[test]
fn the_tools_are_what_the_section_says() {
    let access = AgentAccess::default();
    let run = AgentRun::new(access.clone());
    let stop = AgentStop::new(access.clone());
    let wait = AgentWait::new(access.clone());
    let list = AgentList::new(access);
    // `agent_run` and `agent_stop`: MUT, risk low, no approval.
    for contract in [run.contract().clone(), stop.contract().clone()] {
        assert!(!contract.read_only && !contract.needs_approval && !contract.always_ask && contract.concurrency_safe, "{}", contract.name);
        assert_eq!(contract.risk, Risk::Low, "{}", contract.name);
    }
    // `agent_wait` and `agent_list`: RO.
    for contract in [wait.contract().clone(), list.contract().clone()] {
        assert!(contract.read_only && !contract.needs_approval, "{}", contract.name);
    }
    // Longer than a read-only call's 15 s: `agent_run` waits up to 120 s, `agent_wait` as long.
    for contract in [run.contract().clone(), wait.contract().clone()] {
        assert!(contract.default_timeout_ms >= children::RUN_WAIT.as_millis() as u64, "{} waits up to 120 s: the call must outlive it", contract.name);
    }
    let mut long = run.contract().clone();
    long.name = "x".into();
    assert_eq!(run.assess(&json!({"description": "Check the disk"})).summary, "subagent: Check the disk");
    assert_eq!(run.assess(&json!({})).rule_key, "agent_run", "not rememberable: it never asks");
    let cut = run.assess(&json!({"description": "x".repeat(100)})).summary;
    assert_eq!(cut.chars().count(), "subagent: ".len() + MAX_DESCRIPTION_CHARS, "{cut}");
    assert_eq!(stop.assess(&json!({"id": "c1"})).summary, "stop subagent c1");
    // A job marked strong says so on its card and its row (agents.md section 2a); without a reason it says nothing it cannot back.
    assert_eq!(run.assess(&json!({"description": "Audit the token guard", "strong": true, "why": " security work "})).summary, "subagent: Audit the token guard (strong model: security work)");
    assert_eq!(run.assess(&json!({"description": "d", "strong": true})).summary, "subagent: d");
    assert_eq!(run.assess(&json!({"description": "d", "strong": false, "why": "x"})).summary, "subagent: d");
    // The schemas name their keys as the tools read them.
    for (contract, keys) in [
        (run.contract(), vec!["description", "prompt", "done_when", "out_of_scope", "read_first", "known", "checks", "constraints", "budget_calls", "budget_minutes", "profile", "model", "background", "strong", "why"]),
        (wait.contract(), vec!["ids", "timeout_sec"]),
        (stop.contract(), vec!["id"]),
    ] {
        let mut named: Vec<&str> = contract.input_schema["properties"].as_object().unwrap().keys().map(String::as_str).collect();
        named.sort_unstable();
        let mut keys = keys;
        keys.sort_unstable();
        assert_eq!(named, keys, "{}", contract.name);
    }
    assert_eq!(run.contract().input_schema["properties"]["prompt"]["anyOf"][0]["type"], "string");
    // The description shows the fields of the brief, so that the Brain fills them (agent-loop.md F.2).
    for field in ["`prompt` is the goal", "`done_when` (needed)", "`out_of_scope`", "`read_first`", "`known`", "`checks` the exact commands", "`constraints`", "`budget_calls`", "`strong: true` with `why`", "Result, Verified, Not verified, Decisions taken and Open questions"] {
        assert!(run.contract().description.contains(field), "the description of agent_run names {field}");
    }
}

#[test]
fn the_profile_named_is_found_or_the_others_are_listed() {
    let access = AgentAccess::default();
    assert_eq!(access.profile("general").unwrap(), Profile::general(), "the built-ins work without a daemon");
    assert_eq!(access.profile("explore").unwrap(), Profile::explore());
    assert_eq!(access.profile("disk-audit").unwrap_err(), "unknown profile 'disk-audit': general, explore");
    access.set_profiles(vec![Profile { name: "disk-audit".into(), ..Profile::general() }, Profile::general(), Profile { name: "zeta".into(), ..Profile::explore() }]);
    assert_eq!(access.profile("disk-audit").unwrap().name, "disk-audit");
    assert_eq!(access.profile("nope").unwrap_err(), "unknown profile 'nope': general, explore, disk-audit, zeta", "the profiles of the owner, in order, and no built-in twice");
    assert!(access.agent().is_err(), "nothing is attached: the tool says so");
    // The daemon's folder is read before each lookup: a file edited by hand counts at once.
    access.set_profile_source(Arc::new(|| vec![Profile { name: "late".into(), ..Profile::general() }]));
    assert_eq!(access.profile("late").unwrap().name, "late");
    assert_eq!(access.profile("disk-audit").unwrap_err(), "unknown profile 'disk-audit': general, explore, late", "the source's list replaces the one that was set");
    access.set_profile_source(Arc::new(|| vec![Profile { name: "second".into(), ..Profile::general() }]));
    assert_eq!(access.profiles()[0].name, "late", "the first source stays");
    // The wait of `agent_run` is 120 s unless a test shortens it.
    assert_eq!((access.run_wait(), access.set_run_wait(Duration::from_secs(2)), access.run_wait()), (children::RUN_WAIT, (), Duration::from_secs(2)));
}

#[test]
fn a_job_marked_strong_needs_its_reason() {
    // plan T8: `strong` without `why` (or with an empty or a too long one) is refused with what is missing.
    assert_eq!(super::run::strong_why(false, None).unwrap(), None);
    assert_eq!(super::run::strong_why(false, Some("ignored")).unwrap(), None, "a reason without strong changes nothing");
    assert_eq!(super::run::strong_why(true, Some(" a migration of the store ")).unwrap().as_deref(), Some("a migration of the store"));
    assert_eq!(super::run::strong_why(true, Some(&"x".repeat(200))).unwrap().map(|w| w.len()), Some(200));
    for why in [None, Some(""), Some("   ")] {
        let out = super::run::strong_why(true, why).unwrap_err();
        assert_eq!(out.kind, crate::tool::ResultKind::NotDone);
        assert!(out.content.starts_with("not done: a job marked strong lacks the reason (`why`). Next: say in `why` (1 to 200 characters)"), "{}", out.content);
    }
    let long = super::run::strong_why(true, Some(&"x".repeat(201))).unwrap_err();
    assert!(long.content.starts_with("not done: a job marked strong lacks a reason of at most 200 characters (`why`)."), "{}", long.content);
    let args = serde_json::from_value::<RunArgs>(json!({"description": "d", "prompt": "p", "strong": true, "why": "w", "checks": "cargo test\nnpx tsc -b", "out_of_scope": ["ui"], "read_first": "a.rs"})).unwrap();
    assert_eq!((args.strong, args.why.as_deref(), args.checks.len(), args.out_of_scope.len(), args.read_first.len()), (true, Some("w"), 2, 1, 1));
}
