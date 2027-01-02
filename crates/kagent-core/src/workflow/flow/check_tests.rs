//! The rules of flows.md section 2.3: one test per refusal, by its sentence.

use serde_json::{json, Value};

use super::*;
use crate::workflow::definition::{Definition, Kind};
use crate::workflow::shipped;

fn profile(kind: Kind, name: &str) -> bool {
    match kind {
        Kind::Subagent => ["implementer", "reviewer", "planner", "explore"].contains(&name),
        Kind::Coder => name == "claude-edit",
    }
}

/// The shipped workflows, one with a push step, and a flow.
fn workflow(name: &str) -> Result<Definition, String> {
    let mut all = shipped::all(&|_, _| true);
    if name == "pushes" {
        let mut def = all.remove(0);
        let mut step = def.steps[0].clone();
        step.r#do = Some(crate::workflow::definition::Do::Push);
        def.steps.push(step);
        return Ok(def);
    }
    if name == "other-flow" {
        return Err("`other-flow` is a flow, and a flow runs only workflows".into());
    }
    all.into_iter().find(|d| d.name == name).ok_or_else(|| format!("there is no workflow `{name}`"))
}

fn tool(name: &str, args: &serde_json::Map<String, Value>) -> Option<String> {
    super::tools::problem(&crate::tools::builtin_registry(), name, args, None)
}

pub(super) fn known() -> Known<'static> {
    Known { profile: &profile, workflow: &workflow, tool: &tool, skill: &|name| name == "triage" }
}

pub(super) fn read(v: &Value) -> Result<FlowDefinition, String> {
    FlowDefinition::from_json(v, &known())
}

/// start -> fix -> tests -> (failed, 3 times) fix; tests -> risky -> yes ask, no done; ask -> done or stop.
pub(super) fn good() -> Value {
    json!({
        "name": "a-flow", "description": "d", "budget": {"run": {"requests": 400}},
        "nodes": [
            {"id": "start", "kind": "start"},
            {"id": "fix", "kind": "worker", "worker": {"kind": "subagent", "profile": "implementer"}, "prompt": "do {{input.goal}} {{nodes.tests.text}}"},
            {"id": "tests", "kind": "check", "argv": ["./t.sh"]},
            {"id": "risky", "kind": "decision", "field": "nodes.fix.fields.risk", "op": "gt", "value": 4},
            {"id": "ask", "kind": "wait_owner", "text": "go?", "buttons": ["Go", "No"]},
            {"id": "done", "kind": "end", "result": "ok"},
            {"id": "stop", "kind": "end", "result": "failed"}
        ],
        "edges": [
            {"from": "start", "to": "fix"},
            {"from": "fix", "to": "tests"},
            {"from": "tests", "to": "risky"},
            {"from": "tests", "to": "fix", "on": "failed", "max_rounds": 3},
            {"from": "risky", "to": "ask", "on": "yes"},
            {"from": "risky", "to": "done", "on": "no"},
            {"from": "ask", "to": "done", "on": "Go"},
            {"from": "ask", "to": "stop", "on": "No"}
        ]
    })
}

/// `good` with one change is refused with `sentence`.
fn refused(change: impl FnOnce(&mut Value), sentence: &str) {
    let mut v = good();
    change(&mut v);
    let err = read(&v).expect_err(sentence);
    assert!(err.starts_with(sentence), "wanted: {sentence}\ngot:    {err}");
    assert!(!err.contains('\n'));
}

pub(super) fn push(v: &mut Value, list: &str, item: Value) {
    v[list].as_array_mut().unwrap().push(item);
}

#[test]
fn the_example_of_the_spec_is_a_flow() {
    let spec = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/specs/flows.md")).unwrap();
    let yaml = spec.split("```yaml\n").nth(1).unwrap().split("```").next().unwrap();
    let def = FlowDefinition::parse(yaml, "fix-and-check", &known()).unwrap();
    assert_eq!((def.nodes.len(), def.edges.len()), (10, 12));
    assert_eq!(def.budget.run.requests, Some(400));
    assert_eq!(def.wanted_fields("look"), ["risk"]);
    assert!(def.fields_request("look").contains("\"risk\": ..."));
    assert_eq!(def.fields_request("fix"), "");
    let other = FlowDefinition::parse(yaml, "x", &known()).unwrap_err();
    assert_eq!(other, "name: `fix-and-check` must equal the file name `x`");
}

#[test]
fn what_is_written_is_read_back() {
    let mut v = good();
    v["budget"] = json!({"run": {"minutes": 5}, "stall": {"repeats": 3}});
    v["nodes"][1]["prompt"] = "a: b # no comment\n- \"x\" 'y' \\ {{input.goal}} ž ✓".into();
    v["nodes"][1]["model"] = "p::m".into();
    v["nodes"][2] = json!({"id": "tests", "kind": "check", "argv": ["./t.sh", "a b", "true", "12"], "cwd": "web", "timeout": 5, "env": ["CI"]});
    for value in [json!(4), json!(4.5), json!("4.5"), json!("007"), json!(-1)] {
        v["nodes"][3]["value"] = value;
        let def = read(&v).unwrap();
        let text = to_yaml(&def).unwrap();
        assert_eq!(FlowDefinition::parse(&text, "a-flow", &known()).unwrap(), def, "{text}");
        assert_eq!(read(&serde_json::to_value(&def).unwrap()).unwrap(), def);
    }
    for value in [json!("true"), json!(true), json!("yes")] {
        v["nodes"][3]["value"] = value;
        v["nodes"][3]["op"] = "equals".into();
        let def = read(&v).unwrap();
        assert_eq!(FlowDefinition::parse(&to_yaml(&def).unwrap(), "a-flow", &known()).unwrap(), def);
    }
    v["nodes"][1]["prompt"] = "bell\u{7}".into();
    assert!(to_yaml(&read(&v).unwrap()).unwrap_err().starts_with("node 2: a control character (U+0007)"));
}

#[test]
fn a_name_has_the_shape_of_a_workflows_and_two_are_kept() {
    for bad in ["", "A", "a b", "-a", ".hidden", "../x", "a/b"] {
        refused(|v| v["name"] = bad.into(), "name: lower case letters, digits and hyphens");
    }
    for kept in ["map", "layouts", "node-kinds"] {
        refused(|v| v["name"] = kept.into(), &format!("name: `{kept}` is kept for KAgent's own use"));
    }
    refused(|v| v["description"] = " ".into(), "description: 1 to 300 characters");
    refused(|v| v["budget"] = json!({"run": {"requests": 0}}), "budget.run.requests: 1 to");
}

#[test]
fn counts() {
    refused(|v| v["nodes"] = json!([]), "nodes: 1 to 40, not 0");
    refused(|v| (0..34).for_each(|n| push(v, "nodes", json!({"id": format!("n{n}"), "kind": "end", "result": "ok"}))), "nodes: 1 to 40, not 41");
    refused(|v| (0..53).for_each(|_| push(v, "edges", json!({"from": "start", "to": "fix"}))), "edges: at most 60, not 61");
    refused(|v| (0..8).for_each(|n| push(v, "nodes", json!({"id": format!("c{n}"), "kind": "check", "argv": ["true"]}))), "a flow has at most 8 check nodes, not 9");
}

#[test]
fn unknown_fields_and_kinds() {
    refused(|v| v["colour"] = 1.into(), "unknown field `colour`");
    refused(|v| v["nodes"][2]["colour"] = 1.into(), "node 3 (`tests`): unknown field `colour`");
    refused(|v| v["nodes"][0]["goal"] = "x".into(), "node 1 (`start`): unknown field `goal`");
    refused(|v| v["nodes"][2]["kind"] = "teleport".into(), "node 3 (`tests`): unknown variant `teleport`");
    refused(|v| v["edges"][1]["when"] = "x".into(), "edge 2: unknown field `when`");
    refused(|v| v["budget"] = json!({"money": 1}), "budget: unknown field `money`");
    refused(|v| v["nodes"][1]["worker"]["argv"] = json!(["x"]), "node 2 (`fix`): unknown field `argv`");
}

#[test]
fn ids_and_the_one_start() {
    refused(|v| v["nodes"][1]["id"] = "Fix it".into(), "node `Fix it`: an id is lower case letters, digits and hyphens, at most 64");
    refused(|v| v["nodes"][2]["id"] = "fix".into(), "node `fix`: the id is used twice");
    refused(|v| push(v, "nodes", json!({"id": "start-2", "kind": "start"})), "a flow has exactly one start node, not 2");
    refused(|v| v["nodes"][0] = json!({"id": "start", "kind": "notify", "text": "x"}), "a flow has exactly one start node, not 0");
}

#[test]
fn edges() {
    refused(|v| v["edges"][1]["to"] = "nowhere".into(), "edge `fix` -> `nowhere`: there is no node `nowhere`");
    refused(|v| push(v, "edges", json!({"from": "done", "to": "fix"})), "edge `done` -> `fix`: an end has no next node");
    refused(|v| push(v, "edges", json!({"from": "fix", "to": "start", "on": "failed"})), "edge `fix` -> `start`: nothing leads back to the start");
    refused(|v| v["edges"][1]["on"] = "yes".into(), "edge `fix` -> `tests`: `yes` is not an outcome of `fix` (ok, failed)");
    refused(|v| push(v, "edges", json!({"from": "fix", "to": "done"})), "node `fix`: two edges leave it on `ok`");
    for n in [0, 11] {
        refused(|v| v["edges"][3]["max_rounds"] = n.into(), &format!("edge `tests` -> `fix`: max_rounds is 1 to 10, not {n}"));
    }
    refused(|v| drop(v["edges"].as_array_mut().unwrap().remove(1)), "node `fix`: it has no edge for `ok`");
    refused(|v| drop(v["edges"].as_array_mut().unwrap().remove(5)), "node `risky`: a decision needs an edge for `yes` and one for `no`, and `no` is missing");
    refused(|v| drop(v["edges"].as_array_mut().unwrap().remove(7)), "node `ask`: the button `No` has no edge");
}

#[test]
fn a_button_named_failed_needs_its_edge_too() {
    refused(
        |v| {
            v["nodes"][4]["buttons"] = json!(["Go", "failed"]);
            v["edges"].as_array_mut().unwrap().pop();
        },
        "node `ask`: the button `failed` has no edge",
    );
}

#[test]
fn every_node_is_reached_and_reaches_an_end() {
    refused(
        |v| {
            push(v, "nodes", json!({"id": "alone", "kind": "notify", "text": "x"}));
            push(v, "edges", json!({"from": "alone", "to": "done"}));
        },
        "node `alone`: nothing leads to it from the start",
    );
    refused(
        |v| {
            push(v, "nodes", json!({"id": "round", "kind": "notify", "text": "x"}));
            push(v, "edges", json!({"from": "round", "to": "round", "max_rounds": 2}));
            v["edges"][6]["to"] = "round".into();
        },
        "node `round`: no end can be reached from it",
    );
}

#[test]
fn every_loop_has_a_limit() {
    refused(|v| drop(v["edges"][3].as_object_mut().unwrap().remove("max_rounds")), "the loop `fix` -> `tests` -> `fix` has no edge with max_rounds");
    // Two loops through one node, and only one of them is limited.
    refused(
        |v| {
            v["edges"][7]["to"] = "fix".into();
            v["nodes"].as_array_mut().unwrap().pop();
        },
        "the loop `fix` -> `tests` -> `risky` -> `ask` -> `fix` has no edge with max_rounds",
    );
    // One limited edge that both loops share is enough, and a node may lead to itself.
    let mut v = good();
    v["edges"][7] = json!({"from": "ask", "to": "fix", "on": "No", "max_rounds": 2});
    v["nodes"].as_array_mut().unwrap().pop();
    read(&v).unwrap();
}

#[test]
fn workflow_nodes() {
    let with = |name: &str| {
        let node = json!({"id": "fix", "kind": "workflow", "workflow": name, "goal": "{{input.goal}}"});
        move |v: &mut Value| {
            v["nodes"][1] = node;
            v["nodes"][3]["field"] = "nodes.fix.fields.done".into();
        }
    };
    let mut v = good();
    with("implement-review")(&mut v);
    read(&v).unwrap();
    refused(with("nope"), "node `fix`: there is no workflow `nope`");
    refused(with("other-flow"), "node `fix`: `other-flow` is a flow, and a flow runs only workflows");
    refused(with("pushes"), "node `fix`: the workflow `pushes` has a push or a pull request step, which a flow does not run");
    for budget in [json!({}), json!({"task": {"requests": 9}, "stall": {"repeats": 3}})] {
        let free = |v: &mut Value| {
            with("implement-review")(v);
            v["budget"] = budget;
        };
        refused(free, "node `fix`: neither the flow nor the workflow `implement-review` has a run budget (budget.run), and a run that a flow starts needs one");
    }
}

#[test]
fn worker_nodes() {
    refused(|v| v["nodes"][1]["worker"]["profile"] = "nobody".into(), "node `fix`: there is no subagent profile `nobody`");
    refused(|v| v["nodes"][1]["worker"] = json!({"kind": "coder", "profile": "nobody"}), "node `fix`: there is no coding agent profile `nobody`");
    refused(|v| v["nodes"][1]["model"] = "gpt".into(), "node `fix`: 'gpt' is not a model ref (<providerId>::<modelId>)");
    refused(
        |v| {
            v["nodes"][1]["worker"] = json!({"kind": "coder", "profile": "claude-edit"});
            v["nodes"][1]["model"] = "--yolo".into();
        },
        "node `fix`: '--yolo' is not a model name of a coding agent",
    );
}

#[test]
fn commands_have_the_rules_of_a_workflows_checks_and_no_reference() {
    refused(|v| v["nodes"][2]["argv"] = json!([]), "node `tests`.argv: 1 to 32 words, not 0");
    refused(|v| v["nodes"][2]["argv"] = json!(["sudo", "ls"]), "node `tests`.argv: it runs a program as root");
    refused(|v| v["nodes"][2]["argv"] = json!(["rm", "-rf", "x"]), "node `tests`.argv: it looks destructive");
    refused(|v| v["nodes"][2]["cwd"] = "../x".into(), "node `tests`.cwd:");
    refused(|v| v["nodes"][2]["timeout"] = 4000.into(), "node `tests`.timeout:");
    refused(|v| v["nodes"][2]["env"] = json!(["API_TOKEN"]), "node `tests`.env:");
    let never = "node `tests`: a command never holds `{{`: text of another node is not put into a command";
    refused(|v| v["nodes"][2]["argv"] = json!(["echo", "{{nodes.fix.text}}"]), never);
    refused(|v| v["nodes"][2]["argv"] = json!(["sh", "-c", "sudo {{input.goal}}"]), never);
    refused(|v| v["nodes"][2]["cwd"] = "{{input.project}}".into(), never);
    refused(|v| v["nodes"][2]["env"] = json!(["{{input.goal}}"]), never);
}

#[test]
fn decisions() {
    for bad in ["risk", "{{nodes.fix.text}}", "nodes.fix.text > 3", "nodes.fix.fields.risk + 1", ""] {
        refused(|v| v["nodes"][3]["field"] = bad.into(), "node `risky`: `field` is one reference like nodes.<id>.fields.<name>, not");
    }
    refused(|v| v["nodes"][3]["value"] = "high".into(), "node `risky`: `gt` needs a number in `value`");
    refused(|v| v["nodes"][3]["op"] = "matches".into(), "node 4 (`risky`): unknown variant `matches`");
    refused(|v| v["nodes"][3]["value"] = json!({"a": 1}), "node 4 (`risky`):");
}

#[test]
fn texts_and_buttons() {
    refused(|v| v["nodes"][1]["prompt"] = "".into(), "node `fix`: `prompt` is 1 to 8000 characters");
    refused(|v| v["nodes"][1]["prompt"] = "x".repeat(8001).into(), "node `fix`: `prompt` is 1 to 8000 characters");
    refused(|v| v["nodes"][4]["text"] = "x".repeat(501).into(), "node `ask`: `text` is 1 to 500 characters");
    refused(|v| v["nodes"][4]["buttons"] = json!([]), "node `ask`: 1 to 4 buttons, not 0");
    refused(|v| v["nodes"][4]["buttons"] = json!(["a", "b", "c", "d", "e"]), "node `ask`: 1 to 4 buttons, not 5");
    for bad in [json!(["Go", "Go"]), json!(["Go", ""]), json!(["Go", " No"]), json!(["Go", "x".repeat(41)]), json!(["Go", "a\nb"])] {
        refused(|v| v["nodes"][4]["buttons"] = bad, "node `ask`: a button is 1 to 40 characters, and each one once");
    }
}

#[test]
fn references() {
    for bad in ["env.HOME", "nodes.fix", "input.goal | sh", "nodes.fix.fields.Risk"] {
        refused(|v| v["nodes"][1]["prompt"] = format!("x {{{{{bad}}}}}").into(), &format!("node `fix`: `{{{{{bad}}}}}` is not known: a template has only {{{{input.goal}}}}"));
    }
    refused(|v| v["nodes"][4]["text"] = "{{nodes.nope.text}}".into(), "node `ask`: `{{nodes.nope.text}}` names a node that does not exist");
    refused(|v| v["nodes"][1]["prompt"] = "{{nodes.ask.text}}".into(), "node `fix`: `nodes.ask.text`: node `ask` never runs before it");
    refused(|v| v["nodes"][3]["field"] = "nodes.risky.fields.answer".into(), "node `risky`: `nodes.risky.fields.answer`: node `risky` never runs before it");
    refused(|v| v["nodes"][4]["text"] = "{{nodes.tests.fields.risk}}".into(), "node `ask`: `nodes.tests.fields.risk`: node `tests` has no field `risk`");
    refused(|v| v["nodes"][1]["prompt"] = "{{input.goal}}".repeat(11).into(), "node `fix`: at most 10 references in one text");
}

#[test]
fn the_runs_definition_has_a_step_per_worker_and_each_command_once() {
    let mut v = good();
    push(&mut v, "nodes", json!({"id": "again", "kind": "check", "argv": ["./t.sh"]}));
    push(&mut v, "nodes", json!({"id": "look", "kind": "worker", "worker": {"kind": "subagent", "profile": "reviewer"}, "model": "p::m", "prompt": "x"}));
    push(&mut v, "edges", json!({"from": "again", "to": "look"}));
    push(&mut v, "edges", json!({"from": "look", "to": "done"}));
    v["edges"][6]["to"] = "again".into();
    let def = read(&v).unwrap().as_run_definition();
    assert_eq!(def.steps.iter().map(|s| (s.id.as_str(), s.worker.as_ref().unwrap().profile.as_str(), s.model.as_deref())).collect::<Vec<_>>(), [("fix", "implementer", None), ("look", "reviewer", Some("p::m"))]);
    assert_eq!(def.checks.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(), ["tests"]);
}

/// `good` with a tool node and a skill node in place of its worker.
fn with_calls(tool: Value, skill: Value) -> Value {
    let mut v = good();
    push(&mut v, "nodes", tool);
    push(&mut v, "nodes", skill);
    for e in v["edges"].as_array_mut().unwrap() {
        if e["from"] == "start" {
            e["to"] = json!("t");
        }
    }
    push(&mut v, "edges", json!({"from": "t", "to": "s"}));
    push(&mut v, "edges", json!({"from": "s", "to": "fix"}));
    v
}

fn skill(name: &str) -> Value {
    json!({"id": "s", "kind": "skill", "worker": {"kind": "subagent", "profile": "implementer"}, "skill": name, "prompt": "after {{nodes.t.fields.status}}"})
}

#[test]
fn a_tool_node_and_a_skill_node_are_kept_in_the_file_as_they_were_given() {
    let args = json!({"path": "~/a: \"b\" #c, {d}.txt", "start_line": -3, "max_lines": 20});
    let def = read(&with_calls(json!({"id": "t", "kind": "tool", "tool": "read_file", "args": args}), skill("triage"))).unwrap();
    assert_eq!(FlowDefinition::parse(&to_yaml(&def).unwrap(), "a-flow", &known()).unwrap(), def);
    assert_eq!(def.as_run_definition().steps.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(), ["fix", "s"]);
    let bare = read(&with_calls(json!({"id": "t", "kind": "tool", "tool": "system_info"}), skill("triage"))).unwrap();
    assert_eq!(FlowDefinition::parse(&to_yaml(&bare).unwrap(), "a-flow", &known()).unwrap(), bare);
}

#[test]
fn a_tool_node_and_a_skill_node_are_refused_by_name() {
    let said = |v: Value| read(&v).unwrap_err();
    let tool = |tool: &str, args: Value| json!({"id": "t", "kind": "tool", "tool": tool, "args": args});
    assert!(said(with_calls(tool("shell", json!({"command": "id"})), skill("triage"))).starts_with("node `t`: a flow does not call `shell`: it runs any command"));
    assert_eq!(said(with_calls(tool("nope\n", json!({})), skill("triage"))), "node `t`: there is no tool `nope\\n`");
    assert!(said(with_calls(tool("read_file", json!({"path": "{{nodes.fix.text}}"})), skill("triage"))).starts_with("node `t`: the arguments of a tool never hold `{{`"));
    assert!(said(with_calls(tool("read_file", json!(["x"])), skill("triage"))).contains("(`t`)"), "arguments are an object");
    let ok = || tool("system_info", json!({}));
    assert_eq!(said(with_calls(ok(), skill("nope"))), "node `s`: there is no skill `nope`");
    let mut other = skill("triage");
    other["worker"]["profile"] = json!("nobody");
    assert_eq!(said(with_calls(ok(), other)), "node `s`: there is no subagent profile `nobody`");
    let mut field = skill("triage");
    field["prompt"] = json!("{{nodes.t.fields.exit_code}}");
    assert_eq!(said(with_calls(ok(), field)), "node `s`: `nodes.t.fields.exit_code`: node `t` has no field `exit_code`");
}
