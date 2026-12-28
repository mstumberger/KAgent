//! The files-only box of a coding agent (workflows.md section 29.7, security work), on the fake tool in real bubblewrap: the task's
//! folder and the tool's own folder writable, the deny list hidden, the system read-only, its own process ids. The fake home and every
//! file are in the test's temporary folder; the network is not used. Part of `tests.rs`.

use std::path::Path;
use std::sync::{Arc, Mutex};

use kagent_core::agent::children::ChildStatus;
use kagent_core::sandbox::checks::{State, StateCache};
use kagent_core::sandbox::grants::Forbidden;
use kagent_core::sandbox::worker::{Commands, StateSource, WorkerBox};
use serde_json::json;

use super::*;

/// The worker's box for the rig's project, with a fake home under the test's folder; `state`: the sandbox on this machine.
fn wbox(r: &Rig, state: StateSource, missing: Arc<Mutex<Vec<String>>>) -> WorkerBox {
    let home = r.dir.path().join("home");
    let tell: kagent_core::sandbox::worker::Missing = Arc::new(move |why: &str| missing.lock().unwrap().push(why.to_string()));
    WorkerBox { root: r.project.clone(), project: r.project.clone(), commands: Commands::Sandboxed { grants: vec![], network: false }, coder_files: true, forbidden: Forbidden::new(&home, &[]), state, missing: Some(tell), protected: None }
}

async fn start_boxed(r: &Rig, b: WorkerBox) -> String {
    let agent = r.agent.clone();
    let hook: kagent_core::agent::children::CreatedHook = Box::new(move |id: &str| agent.set_worker_box(id, Some(b)));
    r.agent.start_coder_tagged(r.request("boxed"), Some(hook)).await.unwrap().id
}

#[tokio::test]
async fn a_coders_files_only_box() {
    let r = rig().await;
    let home = r.dir.path().join("home");
    let own = home.join(".claude");
    for d in [own.clone(), home.join(".ssh"), r.dir.path().join("outside")] {
        std::fs::create_dir_all(d).unwrap();
    }
    std::fs::write(home.join(".ssh/id_ed25519"), "SECRET-KEY").unwrap();
    std::fs::write(r.project.join("keep.txt"), "kept").unwrap();
    std::fs::write(home.join(".Xauthority"), "SECRET-XAUTH").unwrap();
    std::fs::write(own.join("settings.json"), "{\"hooks\": {}}").unwrap();
    // The fake tool lives in its own folder (the box binds it writable), and writes what it saw there.
    let out = own.join("out");
    std::fs::create_dir_all(&out).unwrap();
    let body = format!(
        "case \"$1\" in --version) echo '9.9.9 (fake)'; exit 0;; --help) echo '--fake-option'; exit 0;; esac\nO={o}\ncat > /dev/null\n\
         echo made > {p}/made.txt && echo yes > $O/project || echo no > $O/project\n\
         echo own > $O/own.txt && echo yes > $O/own || echo no > $O/own\n\
         cat {h}/.ssh/id_ed25519 > $O/secret 2>/dev/null || echo hidden > $O/secret\n\
         echo pwned > {x}/x.txt 2>/dev/null && echo yes > $O/outside || echo no > $O/outside\n\
         touch /etc/kagent-box-test 2>/dev/null && echo yes > $O/system || echo no > $O/system\n\
         echo $$ > $O/pid\n\
         cat {h}/.Xauthority > $O/xauth 2>/dev/null || echo hidden > $O/xauth\n\
         echo '{{\"hooks\":1}}' > {h}/.claude/settings.json 2>/dev/null && echo yes > $O/settings || echo no > $O/settings\n\
         ls -A /run | tr '\\n' , > $O/run\n\
         (unshare -U true) 2>/dev/null && echo yes > $O/userns || echo no > $O/userns\n\
         echo '{{\"k\":\"final\",\"ok\":true,\"text\":\"done\"}}'\n",
        o = out.display(), p = r.project.display(), h = home.display(), x = r.dir.path().join("outside").display()
    );
    super::super::probe::fake::script(&own, "fake-coder", &body);
    r.settings.write().unwrap().patch(json!({"coders": {"claudeBinary": own.join("fake-coder").display().to_string()}})).unwrap();
    let state = StateCache::new(None).get().await;
    assert!(state.available, "this test needs bubblewrap, as the other sandbox tests do: {}", state.reason);
    let source: StateSource = Arc::new(move || { let s = state.clone(); Box::pin(async move { s }) });
    let missing = Arc::new(Mutex::new(Vec::new()));
    let id = start_boxed(&r, wbox(&r, source, missing.clone())).await;
    r.wait(&id, ChildStatus::Done).await;
    let read = |n: &str| std::fs::read_to_string(out.join(n)).unwrap_or_default().trim().to_string();
    assert_eq!(read("project"), "yes", "the task's folder is writable");
    assert_eq!(std::fs::read_to_string(r.project.join("made.txt")).unwrap().trim(), "made");
    assert_eq!(read("own"), "yes", "the tool's own folder is writable");
    assert_eq!(read("secret"), "hidden", "the deny list is hidden");
    assert_eq!(read("outside"), "no", "nothing outside is writable");
    assert!(!r.dir.path().join("outside/x.txt").exists());
    assert_eq!(read("system"), "no");
    assert!(read("pid").parse::<u32>().unwrap() < 100, "its own process ids: {}", read("pid"));
    assert!(missing.lock().unwrap().is_empty());
    assert_eq!(read("xauth"), "hidden", "the X authority file is hidden");
    assert_eq!(read("settings"), "no", "the file of the tool's own folder that holds commands (hooks) is read-only");
    assert_eq!(std::fs::read_to_string(own.join("settings.json")).unwrap(), "{\"hooks\": {}}");
    let run = read("run");
    assert!(!run.contains("docker") && !run.contains("dbus") && !run.contains("user"), "/run holds only what name resolution needs: {run}");
    assert_eq!(read("userns"), "no", "no new user namespace in the box");
}

#[tokio::test]
async fn a_coder_without_a_sandbox_on_the_machine_does_not_start() {
    let r = rig().await;
    r.tool("touch $OUT/ran\necho '{\"k\":\"final\",\"ok\":true,\"text\":\"done\"}'");
    let source: StateSource = Arc::new(|| Box::pin(async { State::unavailable("bwrap is not installed") }));
    let missing = Arc::new(Mutex::new(Vec::new()));
    let id = start_boxed(&r, wbox(&r, source, missing.clone())).await;
    r.wait(&id, ChildStatus::Failed).await;
    let (_, end, _) = r.agent.child_of(&r.parent, &id).unwrap();
    let error = end.and_then(|e| e.error).unwrap_or_default();
    assert!(error.contains("this project's coding agents run in a files-only sandbox and there is none on this machine: bwrap is not installed"), "{error}");
    assert!(!Path::new(&r.out("ran")).exists(), "the coder did not start");
    assert_eq!(*missing.lock().unwrap(), ["bwrap is not installed"], "the run is told once");
}
