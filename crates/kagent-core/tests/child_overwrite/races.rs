//! The races of a subagent's write through the whole call path (agents.md section 2b, security work): `Racy` is the real `write_file`
//! with a step of its own just before it runs (between the second look and the write) and one just after it returned (before the
//! record of the overwrite rule is updated). Part of `tests/child_overwrite.rs`.

use super::*;

type Step = std::sync::Mutex<Option<Box<dyn FnOnce() + Send>>>;

pub(super) struct Racy {
    inner: WriteFile,
    before: Step,
    after: Step,
}

impl Racy {
    fn new() -> Arc<Self> {
        Arc::new(Racy { inner: WriteFile::new(), before: Step::new(None), after: Step::new(None) })
    }
}

#[async_trait::async_trait]
impl kagent_core::tool::Tool for Racy {
    fn contract(&self) -> &kagent_core::tool::ToolContract {
        self.inner.contract()
    }
    fn assess(&self, input: &Value) -> kagent_core::tool::CallAssessment {
        self.inner.assess(input)
    }
    async fn call(&self, input: Value, ctx: kagent_core::tool::ToolContext) -> anyhow::Result<kagent_core::tool::ToolOutput> {
        let step = self.before.lock().unwrap().take();
        if let Some(step) = step {
            step();
        }
        let out = self.inner.call(input, ctx).await;
        let step = self.after.lock().unwrap().take();
        if let Some(step) = step {
            step();
        }
        out
    }
}

async fn racy_case() -> (Arc<Racy>, Case) {
    let racy = Racy::new();
    let c = case_with(PermissionMode::Trusted, false, vec![racy.clone(), Arc::new(Write::new()), Arc::new(EditFile::new())]).await;
    (racy, c)
}

/// The judgment of the second look goes with the call to the write (agents.md section 2b): a binary file moved onto the name after
/// that look, outside a task folder, is not written, and nothing is recorded as replaced.
#[tokio::test]
async fn a_file_moved_onto_the_name_after_the_second_look_is_not_written() {
    let (racy, c) = racy_case().await;
    let (logo, notes) = (c.folder.join("logo.png"), c.folder.join("notes.txt"));
    *racy.before.lock().unwrap() = Some(Box::new(move || std::fs::rename(&logo, &notes).unwrap()));
    let (out, status, _) = c.call(&c.child, "write_file", json!({"path": c.at("notes.txt"), "content": "x"}), None).await;
    assert_eq!(status, ToolCallStatus::NotDone, "{out}");
    assert!(out.contains("changed while the call waited"), "{out}");
    assert_eq!(std::fs::read(c.folder.join("notes.txt")).unwrap(), BINARY, "the file moved in is unchanged");
    assert_eq!(replaced_line(&c.report().await), "", "nothing was replaced");
}

/// The record names the file the write wrote (S1 of the security review): a link to the owner's file put at a name the child just
/// created does not make the owner's file the child's, so the next whole write through that name is listed as a replacement.
#[tokio::test]
async fn a_link_put_at_a_created_name_before_the_record_is_not_the_childs() {
    let (racy, c) = racy_case().await;
    let (made, notes) = (c.folder.join("made.txt"), c.folder.join("notes.txt"));
    let (made2, notes2, aside) = (made.clone(), notes.clone(), c.folder.join("made.old"));
    *racy.after.lock().unwrap() = Some(Box::new(move || {
        std::fs::rename(&made2, &aside).unwrap();
        std::os::unix::fs::symlink(&notes2, &made2).unwrap();
    }));
    let (out, status, _) = c.call(&c.child, "write_file", json!({"path": c.at("made.txt"), "content": "made"}), None).await;
    assert_eq!(status, ToolCallStatus::Ok, "{out}");
    let (out, status, _) = c.call(&c.child, "write_file", json!({"path": c.at("made.txt"), "content": "x"}), None).await;
    assert_eq!(status, ToolCallStatus::Ok, "{out}");
    let report = c.report().await;
    assert!(replaced_line(&report).contains(&notes.display().to_string()), "{report}");
}

/// The worker path through the dispatcher (agents.md section 2b, workflows.md section 29.6): a child with a task folder writes through
/// `sandbox/confine.rs`, and its judgment goes with the call there too. A file of its own is written; a binary file moved onto a name
/// after the second look is not written over.
#[tokio::test]
async fn a_workers_write_through_the_dispatcher_carries_its_judgment() {
    use kagent_core::sandbox::checks::State;
    use kagent_core::sandbox::grants::Forbidden;
    use kagent_core::sandbox::worker::{Commands, StateSource, WorkerBox};
    let (racy, c) = racy_case().await;
    let state: StateSource = Arc::new(|| Box::pin(async { State::unavailable("not used by the file tools") }));
    let wbox = WorkerBox { root: c.folder.clone(), project: c.folder.clone(), commands: Commands::Unsandboxed, coder_files: false, forbidden: Forbidden::new(home(), &[]), state, missing: None, protected: None };
    c.r.agent.set_worker_box(&c.child, Some(wbox));
    let (out, status, _) = c.call(&c.child, "write_file", json!({"path": "src/new.rs", "content": "fn b() {}\n"}), None).await;
    assert_eq!(status, ToolCallStatus::Ok, "{out}");
    assert_eq!(std::fs::read_to_string(c.folder.join("src/new.rs")).unwrap(), "fn b() {}\n", "relative to the task folder");
    let (logo, notes) = (c.folder.join("logo.png"), c.folder.join("notes.txt"));
    *racy.before.lock().unwrap() = Some(Box::new(move || std::fs::rename(&logo, &notes).unwrap()));
    let (out, status, _) = c.call(&c.child, "write_file", json!({"path": "notes.txt", "content": "x"}), None).await;
    assert_eq!(status, ToolCallStatus::NotDone, "{out}");
    assert!(out.contains("changed while the call waited"), "{out}");
    assert_eq!(std::fs::read(c.folder.join("notes.txt")).unwrap(), BINARY, "the file moved in is unchanged");
}
