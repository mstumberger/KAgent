//! The rules of flows.md sections 3.7 and 3.8: one test per refusal, by its sentence.

use serde_json::{json, Value};

use super::check_tests::{good, known, push, read};
use super::*;

/// `good` with `fix` giving a list, a `for_each` over it after the checks, and the worker it runs.
fn with_each() -> Value {
    let mut v = good();
    push(&mut v, "nodes", json!({"id": "each", "kind": "for_each", "list": "nodes.fix.fields.parts", "node": "one", "parallel": 3}));
    push(&mut v, "nodes", json!({"id": "one", "kind": "worker", "worker": {"kind": "subagent", "profile": "explore"}, "model": "p::m", "prompt": "do {{item}} after {{nodes.fix.text}}"}));
    for e in v["edges"].as_array_mut().unwrap() {
        if e["from"] == "risky" && e["on"] == "no" {
            e["to"] = json!("each");
        }
    }
    push(&mut v, "edges", json!({"from": "each", "to": "done"}));
    v
}

fn refused(change: impl FnOnce(&mut Value), sentence: &str) {
    let mut v = with_each();
    change(&mut v);
    let got = read(&v).unwrap_err();
    assert!(got.starts_with(sentence), "wanted: {sentence}\ngot:    {got}");
}

const EACH: usize = 7;
const ONE: usize = 8;

#[test]
fn a_for_each_is_kept_as_it_was_given_and_its_worker_works_on_its_task() {
    let def = read(&with_each()).unwrap();
    assert_eq!(FlowDefinition::parse(&to_yaml(&def).unwrap(), "a-flow", &known()).unwrap(), def);
    let run = def.as_run_definition();
    assert_eq!(run.steps.iter().map(|s| (s.id.as_str(), s.worker.as_ref().unwrap().profile.as_str(), s.model.as_deref())).collect::<Vec<_>>(), [("fix", "implementer", None), ("each", "explore", Some("p::m"))]);
    assert_eq!(FlowRun::new(def.clone(), true, chrono::Utc::now()).tasks().iter().map(|t| t.id.clone()).collect::<Vec<_>>(), ["fix", "tests", "each"]);
    let asked = def.fields_request("fix");
    assert!(asked.contains("each a text, a number or true/false: risk; and each a list of at most 20 texts of at most 500 characters: parts.") && asked.contains("{\"risk\": ..., \"parts\": [\"...\", \"...\"]}"), "{asked}");
}

#[test]
fn the_node_a_for_each_runs() {
    refused(|v| v["nodes"][EACH]["node"] = "nope".into(), "node `each`: there is no node `nope` to run");
    refused(|v| v["nodes"][EACH]["node"] = "risky".into(), "node `each`: it runs a worker, a check or a tool node, and `risky` is none of them");
    refused(|v| v["nodes"][EACH]["node"] = "each".into(), "node `each`: it runs a worker, a check or a tool node, and `each` is none of them");
    refused(|v| v["nodes"][EACH]["node"] = "fix".into(), "edge `start` -> `fix`: `fix` is run by the for_each `each`, so no edge touches it");
    refused(|v| push(v, "edges", json!({"from": "one", "to": "done"})), "edge `one` -> `done`: `one` is run by the for_each `each`");
    refused(|v| push(v, "nodes", json!({"id": "more", "kind": "for_each", "list": "nodes.fix.fields.parts", "node": "one"})), "node `more`: another for_each runs `one` already");
    for n in [0, 5] {
        refused(|v| v["nodes"][EACH]["parallel"] = n.into(), &format!("node `each`: `parallel` is 1 to 4, not {n}"));
    }
    // Without the for_each the same node is one that nothing leads to.
    refused(|v| v["nodes"][EACH] = json!({"id": "each", "kind": "notify", "text": "x"}), "node `one`: it has no edge for `ok`");
}

#[test]
fn the_list_of_a_for_each() {
    for bad in ["nodes.fix.text", "input.goal", "item", "parts"] {
        refused(|v| v["nodes"][EACH]["list"] = bad.into(), &format!("node `each`: `list` is nodes.<id>.fields.<name>, not `{bad}`"));
    }
    refused(|v| v["nodes"][EACH]["list"] = "nodes.nope.fields.x".into(), "node `each`: `nodes.nope.fields.x` names a node that does not exist");
    refused(|v| v["nodes"][EACH]["list"] = "nodes.tests.fields.x".into(), "node `each`: `nodes.tests.fields.x`: only a worker or a skill node gives a list");
    refused(|v| v["nodes"][EACH]["list"] = "nodes.one.fields.x".into(), "node `each`: `nodes.one.fields.x`: node `one` never runs before it");
    // A list is no value of a text.
    refused(|v| v["nodes"][4]["text"] = "{{nodes.fix.fields.parts}}".into(), "node `ask`: `nodes.fix.fields.parts` is the list of a for_each, and no value of a text or a decision");
    refused(|v| v["nodes"][3]["field"] = "nodes.fix.fields.parts".into(), "node `risky`: `nodes.fix.fields.parts` is the list");
}

#[test]
fn an_item_is_known_only_to_the_worker_a_for_each_runs() {
    let only = |id: &str| format!("node `{id}`: `{{{{item}}}}` is known only to the worker that a for_each runs");
    refused(|v| v["nodes"][1]["prompt"] = "do {{item}}".into(), &only("fix"));
    refused(|v| v["nodes"][4]["text"] = "{{item}}".into(), &only("ask"));
    refused(|v| v["nodes"][3]["field"] = "item".into(), &only("risky"));
    refused(|v| v["nodes"][ONE] = json!({"id": "one", "kind": "check", "argv": ["./x.sh", "{{item}}"]}), "node `one`: a command never holds `{{`");
    refused(|v| v["nodes"][ONE] = json!({"id": "one", "kind": "tool", "tool": "read_file", "args": {"path": "{{item}}"}}), "node `one`: the arguments of a tool never hold `{{`");
    // What the worker names stands before the for_each.
    refused(|v| v["nodes"][ONE]["prompt"] = "{{nodes.ask.text}}".into(), "node `one`: `nodes.ask.text`: node `ask` never runs before it");
}

#[test]
fn a_conversation_node() {
    let with = |node: Value| {
        let mut v = good();
        push(&mut v, "nodes", node);
        v["edges"][5]["to"] = json!("say");
        push(&mut v, "edges", json!({"from": "say", "to": "done"}));
        v
    };
    let node = |to: &str, title: Option<&str>, text: &str| {
        let mut n = json!({"id": "say", "kind": "conversation", "to": to, "text": text});
        title.into_iter().for_each(|t| n["title"] = t.into());
        with(n)
    };
    for good in [node("origin", None, "{{nodes.fix.text}}"), node("new", Some("Nightly: a \"look\""), "x")] {
        let def = read(&good).unwrap();
        assert_eq!(FlowDefinition::parse(&to_yaml(&def).unwrap(), "a-flow", &known()).unwrap(), def);
    }
    let title = "node `say`: a new conversation needs a `title` of 1 to 120 characters on one line, without `{{`";
    for bad in [None, Some(" "), Some("about {{input.goal}}"), Some("two\nlines"), Some(&*"x".repeat(121))] {
        assert_eq!(read(&node("new", bad, "x")).unwrap_err(), title);
    }
    assert_eq!(read(&node("origin", Some("t"), "x")).unwrap_err(), "node `say`: `title` is for a new conversation only");
    assert_eq!(read(&node("origin", None, &"x".repeat(8_001))).unwrap_err(), "node `say`: `text` is 1 to 8000 characters");
    assert!(read(&node("telegram", None, "x")).unwrap_err().contains("unknown variant `telegram`"));
}
