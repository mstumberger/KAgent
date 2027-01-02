//! What an editor offers (flows.md section 3.9): the kinds of node with their fields and limits, and the tools a `tool` node may name now. Only a
//! help: a save and a start check everything again (`check.rs`). A test holds the table to the types.

use serde_json::{json, Value};

use super::inner::MAX_PARALLEL;
use super::*;
use crate::workflow::checks::{DEFAULT_TIMEOUT, MAX_CHECKS};
use crate::workflow::engine::Engine;

/// A field that must be there.
fn must(name: &str, kind: &str) -> Value {
    json!({"name": name, "type": kind, "required": true})
}

fn may(name: &str, kind: &str) -> Value {
    json!({"name": name, "type": kind, "required": false})
}

/// From `min` to `max` characters, entries or, of a number, itself.
fn sized(mut field: Value, min: usize, max: usize) -> Value {
    (field["min"], field["max"]) = (min.into(), max.into());
    field
}

fn of(mut field: Value, values: &[&str]) -> Value {
    field["values"] = json!(values);
    field
}

/// `gives`: the fields of its output that are the engine's own; null: the answer of a worker decides.
fn kind(name: &str, fields: Vec<Value>, outcomes: &[&str], gives: Option<&[&str]>) -> Value {
    let mut all = vec![must("id", "id")];
    all.extend(fields);
    json!({"kind": name, "fields": all, "outcomes": outcomes, "gives": gives})
}

pub fn kinds() -> Vec<Value> {
    let (ends, next): (&[&str], &[&str]) = (&["ok", "failed"], &["ok"]);
    let prompt = || sized(must("prompt", "template"), 1, MAX_PROMPT_CHARS);
    let text = || sized(must("text", "template"), 1, MAX_TEXT_CHARS);
    vec![
        kind("start", vec![of(may("by", "choices"), &["hand", "schedule", "trigger"])], next, Some(&[])),
        kind("workflow", vec![must("workflow", "workflow"), sized(must("goal", "template"), 1, MAX_PROMPT_CHARS)], ends, Some(&["run", "state", "done", "total"])),
        kind("worker", vec![must("worker", "worker"), may("model", "model"), prompt()], ends, None),
        kind("skill", vec![must("worker", "worker"), may("model", "model"), must("skill", "skill"), prompt()], ends, None),
        kind("tool", vec![must("tool", "tool"), sized(may("args", "object"), 0, MAX_ARGS_BYTES)], ends, Some(&["status"])),
        kind("for_each", vec![must("list", "reference"), must("node", "node"), sized(may("parallel", "number"), 1, MAX_PARALLEL as usize)], ends, Some(&["total", "done", "failed", "failed_items"])),
        kind("conversation", vec![of(must("to", "choice"), &["origin", "new"]), sized(may("title", "text"), 1, MAX_TITLE_CHARS), sized(must("text", "template"), 1, MAX_PROMPT_CHARS)], next, Some(&["posted", "session"])),
        kind("check", vec![must("argv", "words"), may("cwd", "text"), may("timeout", "number"), may("env", "words")], ends, Some(&["outcome", "exit_code", "seconds"])),
        kind("decision", vec![must("field", "reference"), of(must("op", "choice"), &["equals", "contains", "lt", "gt"]), sized(must("value", "value"), 1, MAX_TEXT_CHARS)], &["yes", "no"], Some(&["answer"])),
        // Its outcomes are its buttons.
        kind("wait_owner", vec![text(), sized(must("buttons", "words"), 1, MAX_BUTTONS)], &[], Some(&["button"])),
        kind("notify", vec![text()], next, Some(&[])),
        kind("end", vec![of(must("result", "choice"), &["ok", "failed"])], &[], Some(&[])),
    ]
}

impl Engine {
    /// The answer of `GET /api/flows/node-kinds`.
    pub fn flow_kinds(&self) -> Value {
        let mut tools: Vec<_> = self.agent.tools().contracts().into_iter().filter(|c| tool_denied(&c.name).is_none() && self.agent.tool_enabled(&c.name)).collect();
        tools.sort_by(|a, b| a.name.cmp(&b.name));
        let tools: Vec<Value> = tools.iter().map(|c| json!({"name": c.name, "description": c.description, "schema": c.input_schema})).collect();
        json!({
            "kinds": kinds(),
            "tools": tools,
            "limits": {
                "nodes": MAX_NODES, "edges": MAX_EDGES, "maxRounds": MAX_EDGE_ROUNDS, "checks": MAX_CHECKS, "buttonChars": MAX_BUTTON_CHARS, "references": MAX_REFS,
                "checkTimeout": DEFAULT_TIMEOUT, "argsBytes": MAX_ARGS_BYTES, "toolCalls": state::MAX_TOOL_CALLS, "items": MAX_ITEMS, "itemChars": MAX_ITEM_CHARS,
                "startsPerHourByHand": MAX_STARTS_BY_HAND, "startsPerHourUnattended": MAX_STARTS_UNATTENDED,
            },
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The names between backticks after `expected`, as serde lists them.
    fn names(error: &str) -> Vec<String> {
        error.split_once("expected").unwrap().1.split('`').skip(1).step_by(2).map(String::from).collect()
    }

    fn sorted(mut v: Vec<String>) -> Vec<String> {
        v.sort();
        v
    }

    fn of_field(k: &Value, only: impl Fn(&Value) -> bool) -> Vec<String> {
        k["fields"].as_array().unwrap().iter().filter(|f| only(f)).map(|f| f["name"].as_str().unwrap().to_string()).collect()
    }

    #[test]
    fn the_table_is_the_types() {
        let all = kinds();
        let error = |v: Value| serde_json::from_value::<Node>(v).unwrap_err().to_string();
        assert_eq!(sorted(all.iter().map(|k| k["kind"].as_str().unwrap().into()).collect()), sorted(names(&error(json!({"id": "x", "kind": "nope"})))));
        for k in &all {
            assert_eq!(sorted(of_field(k, |_| true)), sorted(names(&error(json!({"kind": k["kind"], "zzz": 1})))), "{}", k["kind"]);
            // Every field that must be there is missed, and none that may be left out.
            let full = json!({"id": "x", "kind": k["kind"], "workflow": "w", "goal": "g", "worker": {"kind": "subagent", "profile": "p"}, "prompt": "p", "skill": "s", "tool": "t", "list": "l", "node": "n", "to": "new", "text": "t", "argv": ["a"], "field": "f", "op": "lt", "value": 1, "buttons": ["b"], "result": "ok"});
            let with = |names: &[String]| Value::Object(full.as_object().unwrap().iter().filter(|(n, _)| *n == "kind" || names.contains(n)).map(|(n, v)| (n.clone(), v.clone())).collect());
            let must = of_field(k, |f| f["required"] == true);
            let node = serde_json::from_value::<Node>(with(&must)).unwrap_or_else(|e| panic!("{}: {e}", k["kind"]));
            for gone in &must {
                let rest: Vec<String> = must.iter().filter(|n| *n != gone).cloned().collect();
                assert_eq!(error(with(&rest)), format!("missing field `{gone}`"));
            }
            assert_eq!(k["gives"], json!(node.fields()), "{}", k["kind"]);
            if k["kind"] != "wait_owner" {
                assert_eq!(k["outcomes"], json!(node.outcomes()), "{}", k["kind"]);
            }
        }
    }
}
