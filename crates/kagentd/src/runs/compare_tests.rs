//! The routes of comparisons (workflows.md section 22.8) without a server: the body, the answers, what the owner sees and what is left out of
//! the list, and that the only caller of `start_comparison` is the owner's route (every other surface is a different file).

use std::collections::HashMap;

use axum::http::StatusCode;
use kagent_core::workflow::scorecard::Row;
use serde_json::{json, Value};
use std::sync::Arc;

use super::tests::{rig_with, Hang};
use super::{compare, http, scorecard};
use crate::server::HttpError;

fn refused(r: Result<impl std::fmt::Debug, HttpError>) -> (StatusCode, String) {
    let HttpError(status, _, message) = r.unwrap_err();
    (status, message)
}

fn git(dir: &std::path::Path, args: &[&str]) {
    let o = std::process::Command::new("git").arg("-C").arg(dir).args(["-c", "user.name=Owner", "-c", "user.email=o@example.test"]).args(args).output().unwrap();
    assert!(o.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&o.stderr));
}

fn body(project: &str) -> Value {
    json!({"workflow": "implement-review", "project": project, "goal": "build it", "budget": {"requests": 20}, "workers": [
        {"kind": "subagent", "profile": "implementer", "model": "fake::alpha-1"}, {"kind": "subagent", "profile": "implementer", "model": "fake::beta-2"}]})
}

#[tokio::test]
async fn the_routes_check_their_bodies_show_labels_in_the_list_and_the_mapping_only_with_reveal() {
    let (runs, dir) = rig_with(Arc::new(Hang)).await;
    let e = &runs.engine;
    let project = dir.path().join("proj");
    std::fs::create_dir_all(&project).unwrap();
    git(&project, &["init", "-q"]);
    std::fs::write(project.join("a.txt"), "a\n").unwrap();
    git(&project, &["add", "a.txt"]);
    git(&project, &["commit", "-q", "-m", "first"]);
    let p = project.to_string_lossy().to_string();
    // The body: the fields and no others, a limit, a folder, the right number of workers.
    let mut b = body(&p);
    b.as_object_mut().unwrap().remove("workers");
    assert_eq!(refused(compare::start(e, &b).await).0, StatusCode::BAD_REQUEST);
    let mut b = body(&p);
    b["winner"] = json!("A");
    let r = refused(compare::start(e, &b).await);
    assert!(r.0 == StatusCode::BAD_REQUEST && r.1.contains("unknown field `winner`"), "{}", r.1);
    let mut b = body(&p);
    b["budget"] = json!({});
    let r = refused(compare::start(e, &b).await);
    assert!(r.0 == StatusCode::BAD_REQUEST && r.1.contains("needs a limit for each candidate"), "{}", r.1);
    let mut b = body(&p);
    b["project"] = json!("/no/such/folder");
    assert_eq!(refused(compare::start(e, &b).await).0, StatusCode::BAD_REQUEST);
    let mut b = body(&p);
    b["workers"] = json!([{"kind": "subagent", "profile": "implementer", "model": "fake::alpha-1"}]);
    assert_eq!(refused(compare::start(e, &b).await).0, StatusCode::BAD_REQUEST);
    assert!(e.list_comparisons(None).is_empty() && e.list(None).is_empty(), "a refusal made nothing");
    // It starts: 2 candidates with labels, each an ordinary run marked with its comparison.
    let c = compare::start(e, &body(&p)).await.unwrap();
    let again = refused(compare::start(e, &body(&p)).await);
    assert!(again.0 == StatusCode::CONFLICT && again.1.contains(&c.id), "{}", again.1);
    let hidden = compare::view(e, &c.id, false).await.unwrap();
    let shown = compare::view(e, &c.id, true).await.unwrap();
    assert!(hidden["candidates"].as_array().unwrap().iter().all(|k| k.get("worker").is_none()), "{hidden}");
    assert!(!hidden.to_string().contains("alpha-1") && !hidden.to_string().contains("beta-2"), "{hidden}");
    let mut models: Vec<&str> = shown["candidates"].as_array().unwrap().iter().map(|k| k["worker"]["model"].as_str().unwrap()).collect();
    models.sort();
    assert_eq!(models, ["fake::alpha-1", "fake::beta-2"]);
    let list = compare::list(e, None);
    assert!(!list.to_string().contains("alpha") && list["comparisons"][0]["candidates"][0]["label"] == "A", "{list}");
    assert_eq!(compare::list(e, Some("/elsewhere"))["comparisons"], json!([]));
    let first = e.comparison(&c.id).unwrap().candidates[0].run.clone().unwrap();
    let row = http::summary(&e.get(&first).unwrap());
    assert!(row["comparison"]["id"] == json!(c.id) && row["comparison"]["label"] == "A", "{row}");
    // Keep: a label only; an unknown one is refused. Approve without a card is a conflict.
    assert_eq!(refused(e.keep_candidate(&c.id, Some("Z")).map_err(HttpError::from)).0, StatusCode::BAD_REQUEST);
    assert_eq!(refused(e.approve_compare_checks(&c.id, &[]).await.map_err(HttpError::from)).0, StatusCode::CONFLICT);
    assert_eq!(refused(compare::view(e, "cmp_nope", false).await).0, StatusCode::NOT_FOUND);
    // Delete: refused while it runs; once stopped the record goes (list, view, file) and its runs stay.
    let r = refused(e.delete_comparison(&c.id).map_err(HttpError::from));
    assert!(r.0 == StatusCode::CONFLICT && r.1.contains("stop it first"), "{}", r.1);
    assert!(e.comparison(&c.id).is_some());
    // Stop ends it; a second Stop is a conflict.
    e.stop_comparison(&c.id).await.unwrap();
    assert_eq!(compare::view(e, &c.id, false).await.unwrap()["state"], "stopped");
    assert_eq!(refused(e.stop_comparison(&c.id).await.map_err(HttpError::from)).0, StatusCode::CONFLICT);
    e.delete_comparison(&c.id).unwrap();
    assert_eq!(refused(compare::view(e, &c.id, false).await).0, StatusCode::NOT_FOUND);
    assert_eq!(compare::list(e, None)["comparisons"], json!([]));
    assert!(e.get(&first).is_some(), "its runs stay");
    assert_eq!(refused(e.delete_comparison(&c.id).map_err(HttpError::from)).0, StatusCode::NOT_FOUND);
    assert_eq!(refused(e.delete_comparison("../x").map_err(HttpError::from)).0, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn the_scorecard_route_filters_the_rows_of_comparisons() {
    let (runs, dir) = rig_with(Arc::new(Hang)).await;
    let row = |i: u32, comparison: bool| Row { run: format!("run_{i}"), task: "T1".into(), role: "implementer".into(), workflow: "implement-review".into(), worker: "subagent:implementer".into(), model: format!("p::m{i}"), at: chrono::Utc::now().timestamp(), outcome: "done".into(), rounds: 1, attempts: 1, comparison, ..Row::default() };
    let rows = [row(1, false), row(2, true), row(3, true)];
    std::fs::write(dir.path().join("scorecard.jsonl"), rows.iter().map(|r| serde_json::to_string(r).unwrap() + "\n").collect::<String>()).unwrap();
    let q = |w: &str| HashMap::from([("comparison".to_string(), w.to_string())]);
    let n = |w: &str| scorecard::get(&runs.engine, &q(w)).unwrap()["groups"].as_array().unwrap().iter().map(|g| g["tasks"].as_u64().unwrap()).sum::<u64>();
    assert_eq!((n("only"), n("exclude"), n("all"), n("")), (2, 1, 3, 3));
    // A row of an ordinary run carries no flag; a comparison's is marked, and no label, id or run of its comparison is in it.
    let text = std::fs::read_to_string(dir.path().join("scorecard.jsonl")).unwrap();
    assert_eq!(text.lines().filter(|l| l.contains("\"comparison\":true")).count(), 2);
}

#[tokio::test]
async fn the_estimate_route_uses_recorded_rows_and_the_owners_prices_and_says_unknown_where_a_price_is_missing() {
    let (runs, dir) = rig_with(Arc::new(Hang)).await;
    let pdir = tempfile::tempdir().unwrap();
    let providers = kagent_providers::ProviderStore::load(pdir.path().join("providers.json"), kagent_providers::ProviderStore::builtin_catalog().unwrap(), &[]).unwrap();
    providers.add_from_template("ollama", None, Some("http://127.0.0.1:11434/v1".into()), None, Default::default(), None).unwrap();
    providers.add_from_template("anthropic", None, None, Some("sk-ant-test-0000".into()), Default::default(), None).unwrap();
    let model = |id: &str| kagent_providers::config::ModelEntry { id: id.into(), name: String::new(), enabled: true, roles: vec!["chat".into()], smart: true, config: Default::default(), api_type: None, details: None, capabilities: Default::default(), roles_pinned: false, router_wrote: None, tags: Default::default() };
    providers.update("ollama", |p| p.models.push(model("qwen"))).unwrap();
    providers
        .update("anthropic", |p| {
            let mut m = model("owned");
            m.capabilities.token_price = Some(kagent_providers::price::TokenPrice::new("2", "10", None, None, "USD").unwrap());
            p.models.push(m);
            p.models.push(model("unpriced-one"));
        })
        .unwrap();
    let row = |model: &str, input: u64, output: u64| Row { run: format!("run_{model}"), task: "T1".into(), role: "implementer".into(), workflow: "implement-review".into(), worker: "subagent:implementer".into(), model: model.into(), at: chrono::Utc::now().timestamp(), outcome: "done".into(), rounds: 1, attempts: 1, input_tokens: Some(input), output_tokens: Some(output), ..Row::default() };
    let rows = [row("anthropic::owned", 1_000_000, 100_000), row("ollama::qwen", 500, 500), row("anthropic::unpriced-one", 10, 10)];
    std::fs::write(dir.path().join("scorecard.jsonl"), rows.iter().map(|r| serde_json::to_string(r).unwrap() + "\n").collect::<String>()).unwrap();
    let worker = |m: &str| json!({"kind": "subagent", "profile": "implementer", "model": m});
    let a = compare::estimate(&runs.engine, &providers, &json!({"workflow": "implement-review", "workers": [worker("anthropic::owned"), worker("ollama::qwen")]})).unwrap();
    // 1,000,000 input at 2 and 100,000 output at 10 per million: 2 + 1 = 3 USD, in micro-units.
    assert_eq!(a["candidates"][0]["parts"][0]["cost"], json!({"state": "known", "micro": 3_000_000, "currency": "USD"}), "{a}");
    assert_eq!(a["candidates"][1]["parts"][0]["cost"], json!({"state": "free"}), "{a}");
    // The reviewer has no recorded run, so each total, and the sum, is unknown with its reason; nothing is shown as a number.
    assert_eq!(a["candidates"][0]["total"]["state"], "unknown", "{a}");
    assert_eq!(a["total"]["state"], "unknown");
    assert!(a["basis"].as_str().unwrap().contains("Not a promise"), "{a}");
    let b = compare::estimate(&runs.engine, &providers, &json!({"workflow": "implement-review", "workers": [worker("anthropic::unpriced-one"), worker("anthropic::gone")]})).unwrap();
    assert_eq!(b["candidates"][0]["parts"][0]["cost"], json!({"state": "unknown", "reason": "no price is set for anthropic::unpriced-one"}), "{b}");
    assert_eq!(b["candidates"][1]["parts"][0]["cost"]["state"], "unknown", "{b}");
    // The body: the fields and no others, 2 to 4 workers, a workflow that exists.
    assert_eq!(refused(compare::estimate(&runs.engine, &providers, &json!({"workflow": "implement-review", "workers": [], "winner": "A"}))).0, StatusCode::BAD_REQUEST);
    assert_eq!(refused(compare::estimate(&runs.engine, &providers, &json!({"workflow": "implement-review", "workers": [worker("a::b")]}))).0, StatusCode::BAD_REQUEST);
    assert_eq!(refused(compare::estimate(&runs.engine, &providers, &json!({"workflow": "no-such", "workers": [worker("a::b"), worker("a::c")]}))).0, StatusCode::BAD_REQUEST);
}

/// `start_comparison` is called from the owner's route and from tests, nowhere else: not from a tool, the Brain's or a worker's, not from the
/// schedule, a bot, the agent API or the MCP server (workflows.md section 22.2).
#[test]
fn only_the_owners_route_starts_a_comparison() {
    fn walk(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            let p = e.path();
            if p.is_dir() {
                walk(&p, out);
            } else if p.extension().is_some_and(|x| x == "rs") {
                out.push(p);
            }
        }
    }
    let here = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut files = Vec::new();
    walk(&here.join("src"), &mut files);
    walk(&here.join("../kagent-core/src"), &mut files);
    let mut callers: Vec<String> = files
        .iter()
        .filter(|f| std::fs::read_to_string(f).unwrap().contains("start_comparison("))
        .map(|f| f.strip_prefix(here).unwrap_or(f).to_string_lossy().replace("../", ""))
        .filter(|f| !f.ends_with("compare_tests.rs"))
        .collect();
    callers.sort();
    assert_eq!(callers, ["kagent-core/src/workflow/compare/start.rs", "src/runs/compare.rs"], "{callers:?}");
}
