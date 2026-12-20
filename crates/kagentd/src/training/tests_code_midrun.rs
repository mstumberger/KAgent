//! What changes during a run stops the excerpts at the next request (training.md section 18.3, security work): the teacher looked up again
//! per request, the folder checked again, and a refusal of the provider layer counted as `code-refused`, never as an error.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use super::sources_config::CodeFolder;
use super::tests::{local_teacher, rig_with, Rig, Scripted};
use super::tests_generate::answer;
use super::types::tests::test_config;
use super::types::{BudgetConfig, RunConfig, Stage, State};
use super::{teacher, Training};

fn git(dir: &Path, sub: &str, args: &[&str]) {
    let out = kagent_core::gitsafe::command(dir, sub, args).unwrap().env("GIT_CONFIG_GLOBAL", "/dev/null").env("GIT_CONFIG_NOSYSTEM", "1").output().unwrap();
    assert!(out.status.success(), "git {sub} failed");
}

fn repo() -> (tempfile::TempDir, String) {
    let d = tempfile::tempdir().unwrap();
    let top = d.path().join("app");
    std::fs::create_dir_all(top.join("src")).unwrap();
    std::fs::write(top.join("src/lib.rs"), "pub fn area(w: u32, h: u32) -> u32 {\n    w * h\n}\n").unwrap();
    std::fs::write(top.join("src/util.rs"), "pub fn clamp(v: i32) -> i32 {\n    v.clamp(0, 9)\n}\n").unwrap();
    git(&top, "init", &["-q"]);
    git(&top, "add", &["--", "src"]);
    let canonical = std::fs::canonicalize(&top).unwrap().display().to_string();
    (d, canonical)
}

fn variation(req: &kagent_core::model::ModelRequest) -> u32 {
    let text = req.messages.first().map(|m| m.content.clone()).unwrap_or_default();
    text.lines().find_map(|l| l.strip_prefix("Variation: ")).and_then(|n| n.trim().parse().ok()).unwrap_or(0)
}

fn carries_code(req: &kagent_core::model::ModelRequest) -> bool {
    req.messages.iter().any(|m| m.content.contains("<<<OWNER CODE "))
}

fn config(folder: &str) -> RunConfig {
    RunConfig {
        sources: vec!["taxonomy".into(), "code".into()],
        code: vec![CodeFolder { folder: folder.into(), send_to_teacher: None }],
        code_share: 50,
        teacher: "p::local".into(),
        budget: BudgetConfig { samples: 20, max_usd: None, max_requests: Some(200), requests_per_minute: 600, concurrency: 1 },
        ..test_config()
    }
}

/// Run `config` to the end of generation on `t`; the state, and whether any request after the second carried an excerpt.
async fn run(r: &Rig, t: &Arc<Training>, folder: &str) -> (State, bool) {
    *t.stop_after.lock().unwrap() = Some(Stage::Generating);
    let s = t.start(config(folder)).unwrap();
    t.wait_idle().await;
    let late = r.teacher.seen.lock().unwrap().iter().skip(2).any(carries_code);
    (t.state(&s.id).unwrap(), late)
}

fn refused(st: &State) -> u32 {
    st.counts.dropped.get("code-refused").copied().unwrap_or(0)
}

#[tokio::test]
async fn a_teacher_that_is_no_longer_on_this_machine_gets_no_excerpt_from_the_next_request() {
    let (_d, folder) = repo();
    let away = Arc::new(AtomicBool::new(false));
    let flip = away.clone();
    let r = rig_with(
        Scripted::new(move |n, req| {
            if n >= 2 {
                flip.store(true, Ordering::SeqCst);
            }
            Ok(answer(variation(req), None))
        }),
        local_teacher(),
    );
    let now = away.clone();
    let teachers: super::Teachers = Arc::new(move |_| Ok(if now.load(Ordering::SeqCst) { teacher::TeacherInfo { name: "Moved / box".into(), on_this_machine: false, ..local_teacher() } } else { local_teacher() }));
    let t = Training::build(r.dir.path(), r.t.settings.clone(), r.t.providers.clone(), r.t.events.clone(), r.teacher.clone(), teachers, r.host.clone());
    let (st, late) = run(&r, &t, &folder).await;
    assert!(!late, "the teacher is looked up again before each send");
    assert!(refused(&st) >= 1, "{:?}", st.counts.dropped);
    assert!(t.store.log_tail(&st.id, 400).join("\n").contains("is not on this machine"));
}

#[tokio::test]
async fn a_folder_that_moved_away_during_the_run_sends_nothing_more() {
    let (d, folder) = repo();
    let moved = d.path().join("elsewhere");
    let (from, to) = (folder.clone(), moved.clone());
    let r = rig_with(
        Scripted::new(move |n, req| {
            if n == 2 {
                std::fs::rename(&from, &to).unwrap();
            }
            Ok(answer(variation(req), None))
        }),
        local_teacher(),
    );
    let t = r.t.clone();
    let (st, late) = run(&r, &t, &folder).await;
    assert!(!late, "the folder is checked again before each send");
    assert!(refused(&st) >= 1, "{:?}", st.counts.dropped);
}

#[tokio::test]
async fn a_refusal_of_the_provider_layer_is_code_refused_not_an_error() {
    let (_d, folder) = repo();
    let r = rig_with(
        Scripted::new(|_, req| {
            if carries_code(req) {
                anyhow::bail!("not sent: project {} allows only local providers", "/x");
            }
            Ok(answer(variation(req), None))
        }),
        local_teacher(),
    );
    let t = r.t.clone();
    let (st, _) = run(&r, &t, &folder).await;
    assert!(refused(&st) >= 1, "{:?}", st.counts.dropped);
    assert_eq!(st.counts.dropped.get("error"), None, "a rule's refusal is not a failure of the teacher");
}
