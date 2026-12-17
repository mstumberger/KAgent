//! H10 (workflows.md section 22.5, 22.6, 22.8): the facts side by side, Keep and cleanup, and the scorecard's rows. A comparison is built by
//! running one on the scripted model, then read as the owner reads it.

use std::path::Path;
use std::sync::Arc;

use kagent_core::workflow::compare::facts::Lines;
use kagent_core::workflow::scorecard::Scorecard;
use kagent_core::workflow::{CompareState, EngineError, RunState, TaskState};
use tokio::sync::Notify;

use super::compare::*;
use super::rig::*;
use super::worktree::{git, REPORT};

async fn until_done(w: &Wf, cid: &str) {
    until_said(15, || format!("comparison {cid}: {:?}", w.engine.comparison(cid).map(|c| w.engine.comparison_state(&c))), || w.engine.comparison(cid).is_some_and(|c| w.engine.comparison_state(&c) == CompareState::Done)).await;
}

/// ALPHA changes a file (3 lines added, 1 removed) and passes in the second round; BETA is stopped at its first request.
async fn alpha_done_beta_stopped() -> (Wf, String, String, String) {
    let w = repo().await;
    std::fs::write(w.project.join("lib.rs"), "one\ntwo\n").unwrap();
    git(&w.project, &["add", "lib.rs"]);
    git(&w.project, &["commit", "-q", "-m", "lib"]);
    let gate1 = Arc::new(Notify::new());
    script_for(&w, ALPHA, vec![with_usage(gate(&gate1, REPORT), 100, 20, None), say(&format!("{REPORT}\nf1: fixed - the loop ends now"))]);
    script_for(&w, BETA, vec![Step::Hold]);
    w.model.script(REVIEW, vec![changes("the loop never ends"), pass()]);
    let c = w.engine.start_comparison(req(&w, vec![sub(ALPHA), sub(BETA)])).await.unwrap();
    let a = label_of(&w, &c.id, ALPHA);
    let b = label_of(&w, &c.id, BETA);
    let tree = {
        until(10, "ALPHA's worktree", || run_of(&w, &c.id, &a).tasks[0].worktree.is_some() && w.model.of(IMPL).len() == 2).await;
        run_of(&w, &c.id, &a).tasks[0].worktree.clone().unwrap()
    };
    std::fs::write(Path::new(&tree.path).join("lib.rs"), "one\nnew a\nnew b\nnew c\n").unwrap();
    gate1.notify_one();
    until_task(&w, &c.id, &a, TaskState::Done).await;
    w.engine.stop_run(c.candidates.iter().find(|k| k.label == b).unwrap().run.as_ref().unwrap()).await.unwrap();
    until_done(&w, &c.id).await;
    (w, c.id, a, b)
}

async fn until_task(w: &Wf, cid: &str, label: &str, state: TaskState) {
    until_said(15, || format!("task of {label} is {:?}", run_of(w, cid, label).tasks[0].state), || run_of(w, cid, label).tasks[0].state == state).await;
}

#[tokio::test]
async fn the_facts_side_by_side_are_the_runs_own_and_the_mapping_comes_only_when_asked() {
    let (w, cid, a, b) = alpha_done_beta_stopped().await;
    let view = w.engine.comparison_view(&cid, false).await.unwrap();
    let (fa, fb) = (view.candidates.iter().find(|f| f.label == a).unwrap(), view.candidates.iter().find(|f| f.label == b).unwrap());
    // Done or not, rounds, the reviewer's last verdict, lines from git, usage from H1, parks.
    assert_eq!((fa.done, fa.rounds, fa.task_state.as_deref(), fa.run_state), (true, 2, Some("done"), Some(RunState::Done)));
    assert_eq!(fa.verdict, Some(kagent_core::workflow::model::Verdict::Pass));
    assert_eq!(fa.lines, Some(Lines { files: 1, added: 3, removed: 1 }), "one file, 3 lines added and 1 removed against the base");
    assert_eq!(fa.usage.requests, Some(2), "the implementer's two requests: {:?}", fa.usage);
    assert_eq!((fa.usage.input_tokens, fa.usage.output_tokens), (Some(100), Some(20)), "what the first answer reported; the second reported none and says so in the request counts");
    assert_eq!((fa.parks.limit, fa.parks.budget, fa.parks.stall), (0, 0, 0));
    assert_eq!((fb.done, fb.task_state.as_deref(), fb.run_state, fb.verdict), (false, Some("stopped"), Some(RunState::Stopped), None));
    assert_eq!(view.state, CompareState::Done);
    // No winner, no score, no rank, no price, no conflict between candidates in what is said.
    let json = serde_json::to_value(&view).unwrap();
    let text = json.to_string().to_ascii_lowercase();
    let mut keys: Vec<String> = json.as_object().unwrap().keys().cloned().collect();
    keys.extend(json["candidates"][0].as_object().unwrap().keys().cloned());
    for word in ["winner", "score", "rank", "price", "cost", "conflict", "best", "merge"] {
        assert!(!keys.iter().any(|k| k.to_ascii_lowercase().contains(word)), "{word} in {keys:?}");
    }
    // The mapping: absent by default, present with reveal.
    assert!(view.candidates.iter().all(|f| f.worker.is_none()) && !text.contains("alpha-9") && !text.contains("beta-3"), "{text}");
    let shown = w.engine.comparison_view(&cid, true).await.unwrap();
    assert_eq!(shown.candidates.iter().find(|f| f.label == a).unwrap().worker.as_ref().and_then(|x| x.model.as_deref()), Some(ALPHA));
    assert_eq!(shown.candidates.iter().find(|f| f.label == b).unwrap().worker.as_ref().and_then(|x| x.model.as_deref()), Some(BETA));
}

fn refs(w: &Wf) -> (String, String, String) {
    (git(&w.project, &["for-each-ref", "--format=%(refname) %(objectname)"]), git(&w.project, &["status", "--porcelain"]), git(&w.project, &["worktree", "list", "--porcelain"]))
}

#[tokio::test]
async fn keep_is_a_label_and_changes_nothing_in_git_and_cleanup_removes_only_the_others_worktrees() {
    let (w, cid, a, b) = alpha_done_beta_stopped().await;
    let before = refs(&w);
    let kept = w.engine.keep_candidate(&cid, Some(&a)).unwrap();
    assert_eq!(kept.kept.as_deref(), Some(a.as_str()));
    assert_eq!(refs(&w), before, "Keep touched no ref, no worktree and no file");
    assert!(matches!(w.engine.keep_candidate(&cid, Some("Z")), Err(EngineError::Invalid(_))));
    assert_eq!(w.engine.comparison(&cid).unwrap().kept.as_deref(), Some(a.as_str()), "a refused label changes nothing");
    // Cleanup: the other candidate's worktree goes, the kept one stays, and no branch is deleted.
    let (path_a, path_b) = (run_of(&w, &cid, &a).tasks[0].worktree.clone().unwrap().path, run_of(&w, &cid, &b).tasks[0].worktree.clone().unwrap().path);
    let rows = w.engine.cleanup_comparison(&cid).await.unwrap();
    assert_eq!(rows.iter().map(|(l, r)| (l.as_str(), r.iter().filter(|x| x.removed).count())).collect::<Vec<_>>(), [(b.as_str(), 1)], "{rows:?}");
    assert!(Path::new(&path_a).join(".git").exists() && !Path::new(&path_b).exists());
    assert_eq!(git(&w.project, &["branch", "--list", "kagent/*"]).lines().count(), 2, "both branches are still there");
    // Clearing the mark is a label too; with none kept the button looks at every candidate (the kept one is clean and goes now).
    assert_eq!(w.engine.keep_candidate(&cid, None).unwrap().kept, None);
    let rows = w.engine.cleanup_comparison(&cid).await.unwrap();
    assert!(rows.iter().flat_map(|(_, r)| r).any(|r| r.removed && r.path == path_a));
    assert_eq!(git(&w.project, &["branch", "--list", "kagent/*"]).lines().count(), 2, "no branch is ever deleted");
}

#[tokio::test]
async fn the_scorecard_counts_each_candidate_as_a_task_of_its_worker_marked_as_a_comparison() {
    let w = repo().await;
    let sc = Arc::new(Scorecard::new(w.dir.path().join("scorecard.jsonl")));
    w.engine.set_scorecard(sc.clone());
    script_for(&w, ALPHA, vec![say(REPORT)]);
    script_for(&w, BETA, vec![say(REPORT)]);
    w.model.script(REVIEW, vec![pass(), pass()]);
    let c = w.engine.start_comparison(req(&w, vec![sub(ALPHA), sub(BETA)])).await.unwrap();
    until_done(&w, &c.id).await;
    // An ordinary run beside them.
    w.model.script(IMPL, vec![say(REPORT)]);
    w.model.script(REVIEW, vec![pass()]);
    let r = w.start("implement-review", "build it").await;
    w.until_state(&r.id, RunState::Done).await;
    let (rows, _) = sc.snapshot();
    let implementers: Vec<_> = rows.iter().filter(|r| r.role == "implementer").collect();
    assert_eq!(implementers.len(), 3);
    for row in &implementers {
        let candidate = c.candidates.iter().any(|k| k.run.as_deref() == Some(row.run.as_str()));
        assert_eq!(row.comparison, candidate, "{row:?}");
    }
    let mut models: Vec<&str> = implementers.iter().filter(|r| r.comparison).map(|r| r.model.as_str()).collect();
    models.sort();
    assert_eq!(models, [ALPHA, BETA], "each candidate is a task of its own worker and model");
    // The filters, and what the Brain's text leaves out.
    use kagent_core::workflow::scorecard::{groups, Filter, Mix};
    let only = groups(&rows, &Filter { comparison: Mix::Only, ..Default::default() }, w.engine.now().timestamp());
    assert!(only.iter().all(|g| g.model.is_empty() || g.model == ALPHA || g.model == BETA || g.role == "reviewer"));
    let none = groups(&rows, &Filter { comparison: Mix::Exclude, ..Default::default() }, w.engine.now().timestamp());
    assert!(none.iter().all(|g| g.model != ALPHA && g.model != BETA));
    let text = w.engine.scorecard_text(None, None);
    assert!(!text.contains("alpha-9") && !text.contains("beta-3"), "the Brain's text has no comparison rows: {text}");
}
