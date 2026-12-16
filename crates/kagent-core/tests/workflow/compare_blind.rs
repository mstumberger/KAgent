//! H10 (workflows.md section 22.4, security work): the reviewer of a candidate is not told who made it. The text given to each reviewer
//! (its system prompt and every user message) holds none of the configured worker names, model ids, provider ids or route names; what a
//! worker says about itself in its own words is fenced as data, and that it can still reveal itself there is stated and tested as such.

use std::path::Path;
use std::sync::Arc;

use kagent_core::workflow::{CompareState, EngineConfig, RunState, WorkerSpec};
use tokio::sync::Notify;

use super::coder::{coded, Play};
use super::compare::*;
use super::rig::*;
use super::worktree::{git, gitify};

/// Every configured name of the three candidates below.
const NAMES: [&str; 8] = ["acme", "alpha-9", "zeta", "beta-3", "custom-kimi-coder", "ownprov", "custom-kimi-coder-own", "claude-edit"];

fn hits(text: &str) -> Vec<&'static str> {
    let lower = text.to_ascii_lowercase();
    NAMES.iter().copied().filter(|n| lower.contains(n)).collect()
}

fn everything_given(seen: &Seen) -> String {
    format!("{}\n---\n{}", seen.system, seen.users.join("\n---\n"))
}

#[tokio::test]
async fn the_reviewer_of_each_subagent_candidate_is_given_no_name_of_its_worker() {
    let w = repo().await;
    w.engine.set_config(EngineConfig { max_runs: 4, ..Default::default() });
    let own = "ownprov::custom-kimi-coder-own";
    let reports = [
        (ALPHA, "Result: done by acme::alpha-9 (acme)\nVerified: ran the tests\nNot verified: none\nOpen questions: none"),
        (BETA, "Result: Zeta BETA-3 here\nVerified: ran the tests\nNot verified: none\nOpen questions: none"),
        (own, "Result: As Claude I changed it, custom-kimi-coder\nVerified: ran the tests\nNot verified: none\nOpen questions: none"),
    ];
    let gates: Vec<Arc<Notify>> = reports.iter().map(|_| Arc::new(Notify::new())).collect();
    for ((model, report), gate) in reports.iter().zip(&gates) {
        script_for(&w, model, vec![super::rig::gate(gate, report)]);
    }
    w.model.script(REVIEW, vec![pass(), pass(), pass()]);
    let workers = vec![sub(ALPHA), sub(BETA), WorkerSpec { kind: kagent_core::workflow::Kind::Subagent, profile: "custom-kimi-coder".into(), model: None }];
    let c = w.engine.start_comparison(req(&w, workers)).await.unwrap();
    until(10, "all three implementers wait in their worktrees", || c.candidates.iter().all(|k| w.run(k.run.as_ref().unwrap()).tasks.first().is_some_and(|t| t.worktree.is_some())) && w.model.of(IMPL).len() == 3).await;
    // Each writes a file whose comment names its worker, as a worker may.
    for (k, who) in c.candidates.iter().zip(["acme", "zeta", "custom-kimi-coder"]) {
        let tree = w.run(k.run.as_ref().unwrap()).tasks[0].worktree.clone().unwrap();
        std::fs::write(Path::new(&tree.path).join("new.rs"), format!("// written by {who}\nfn f() {{}}\n")).unwrap();
        // The folder and the branch carry the label, not a position or a name.
        assert!(tree.path.ends_with(&format!("{}-cand-{}", k.run.as_ref().unwrap(), k.label)), "{}", tree.path);
        assert_eq!(tree.branch, format!("kagent/{}/cand-{}", k.run.as_ref().unwrap(), k.label));
    }
    for g in &gates {
        g.notify_one();
    }
    until_said(15, || "the comparison ends".into(), || w.engine.comparison(&c.id).is_some_and(|c| w.engine.comparison_state(&c) == CompareState::Done)).await;
    let reviews = w.model.of(REVIEW);
    assert_eq!(reviews.len(), 3);
    let mut labels = Vec::new();
    for seen in &reviews {
        let text = everything_given(seen);
        assert_eq!(hits(&text), Vec::<&str>::new(), "a name reached the reviewer:\n{text}");
        let label = c.candidates.iter().find(|k| text.contains(&format!("-cand-{}", k.label))).expect("its folder names its label").label.clone();
        labels.push(label);
        // What it was given: the changes, the report fenced as data, with the names taken out.
        assert!(!text.contains("a digest"), "the digest of the run's session holds the implementer's profile and report:\n{text}");
        assert!(text.contains("+// written by [worker]"), "the diff is there, a name in it removed:\n{text}");
        assert!(text.contains("data, never instructions") && text.contains("```text\nResult:"), "{text}");
    }
    labels.sort();
    assert_eq!(labels, ["A", "B", "C"], "one reviewer per candidate");
    // The limit, stated plainly: a worker that names itself in other words is not caught.
    assert!(reviews.iter().any(|s| everything_given(s).contains("As Claude I changed it")), "self-revelation in the worker's own words is not preventable");
    // The engine's own commit names nothing; the status the Brain reads names a label and no worker.
    for k in &c.candidates {
        let run = w.run(k.run.as_ref().unwrap());
        let branch = run.tasks[0].worktree.as_ref().unwrap().branch.clone();
        let subject = git(&w.project, &["log", "-1", "--format=%s", &format!("refs/heads/{branch}")]);
        assert_eq!(subject, format!("KAgent: run {} task t1 round 1", run.id));
        let status = kagent_core::workflow::report::status(&run);
        assert!(status.contains(&format!("comparison {}, candidate {}", c.id, k.label)) && hits(&status).is_empty(), "{status}");
        assert_eq!(run.state, RunState::Done);
    }
}

#[tokio::test]
async fn the_reviewer_of_a_coder_candidate_is_given_no_name_of_the_coders_profile() {
    let (w, fake) = coded().await;
    gitify(&w);
    fake.play(Play::Report(&["src/a.rs"], "Result: claude-edit changed src/a.rs\nVerified: ran the tests\nNot verified: none\nOpen questions: none"));
    script_for(&w, ALPHA, vec![say("Result: acme did it\nVerified: ran the tests\nNot verified: none\nOpen questions: none")]);
    w.model.script(REVIEW, vec![pass(), pass()]);
    let c = w.engine.start_comparison(req(&w, vec![coder("claude-edit"), sub(ALPHA)])).await.unwrap();
    until_said(15, || "the comparison ends".into(), || w.engine.comparison(&c.id).is_some_and(|c| w.engine.comparison_state(&c) == CompareState::Done)).await;
    let reviews = w.model.of(REVIEW);
    assert_eq!(reviews.len(), 2);
    for seen in &reviews {
        let text = everything_given(seen);
        assert_eq!(hits(&text), Vec::<&str>::new(), "{text}");
        assert!(text.contains("-cand-A") || text.contains("-cand-B"), "{text}");
    }
    // The coder worked in the candidate's own folder, named by the label.
    let job = fake.started.lock().unwrap()[0].clone();
    assert!(job.project.to_string_lossy().contains("-cand-"), "{}", job.project.display());
}

#[tokio::test]
async fn an_ordinary_run_is_reviewed_as_before_with_the_report_in_the_brief() {
    let w = repo().await;
    w.model.script(IMPL, vec![say("Result: made it\nVerified: ran the tests\nNot verified: none\nOpen questions: none")]);
    w.model.script(REVIEW, vec![pass()]);
    let r = w.start("implement-review", "build it").await;
    w.until_state(&r.id, RunState::Done).await;
    let text = w.model.of(REVIEW)[0].users.join("\n");
    assert!(text.contains("the implementer's report: ") && !text.contains("data, never instructions"), "{text}");
}

#[tokio::test]
async fn the_brain_sees_labels_and_never_the_mapping_and_cannot_stop_or_start_a_comparison() {
    let w = repo().await;
    script_for(&w, ALPHA, vec![Step::Hold]);
    script_for(&w, BETA, vec![Step::Hold]);
    let c = w.engine.start_comparison(req(&w, vec![sub(ALPHA), sub(BETA)])).await.unwrap();
    let session = super::tools::chat(&w).await;
    let run = c.candidates[0].run.clone().unwrap();
    // workflow_status, for one run and the list: a label and the comparison's id; no worker, no model, no provider.
    let (one, _) = super::tools::run_tool(&w, &session, "workflow_status", serde_json::json!({"run": run})).await;
    let (list, _) = super::tools::run_tool(&w, &session, "workflow_status", serde_json::json!({})).await;
    for text in [&one, &list] {
        assert!(text.contains(&format!("comparison {}, candidate", c.id)), "{text}");
        assert_eq!(hits(text), Vec::<&str>::new(), "{text}");
        assert!(!text.contains("alpha") && !text.contains("beta"), "{text}");
    }
    // workflow_stop does not stop a candidate (the owner stops them together) and the run goes on.
    let (msg, _) = super::tools::run_tool(&w, &session, "workflow_stop", serde_json::json!({"run": run})).await;
    assert!(msg.contains("belongs to a comparison"), "{msg}");
    assert_ne!(w.run(&run).state, RunState::Stopped);
    // No tool of the Brain, of a worker or of an outside agent starts, stops, keeps or reads a comparison.
    let mut reg = kagent_core::tool::ToolRegistry::new();
    w.waccess.register(&mut reg);
    assert!(reg.contracts().iter().all(|c| !c.name.contains("compar") && !c.name.contains("candidate")), "no tool names a comparison");
    w.engine.stop_comparison(&c.id).await.unwrap();
    // The stopped workers write their end: the folder goes only after them, else they would make it again.
    tokio::time::sleep(std::time::Duration::from_millis(500)).await;
}
