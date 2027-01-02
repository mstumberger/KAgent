//! `<data>/runs/<runId>/` (workflows.md section 3.5): `run.json` written atomically, the plan beside it, long messages in
//! `messages/`.

use std::path::{Path, PathBuf};

use super::model::{PlanDoc, Run};

pub struct RunStore {
    dir: PathBuf,
}

impl RunStore {
    /// The folder of the runs (`<data>/runs`).
    pub fn dir(&self) -> &std::path::Path {
        &self.dir
    }

    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into() }
    }

    pub fn run_dir(&self, id: &str) -> PathBuf {
        self.dir.join(id)
    }

    pub fn save(&self, run: &Run) -> std::io::Result<()> {
        let dir = self.run_dir(&run.id);
        std::fs::create_dir_all(&dir)?;
        write_atomic(&dir.join("run.json"), &serde_json::to_vec_pretty(run).map_err(std::io::Error::other)?)
    }

    pub fn save_plan(&self, id: &str, plan: &PlanDoc) -> std::io::Result<()> {
        let dir = self.run_dir(id);
        std::fs::create_dir_all(&dir)?;
        write_atomic(&dir.join("plan.json"), &serde_json::to_vec_pretty(plan).map_err(std::io::Error::other)?)?;
        write_atomic(&dir.join("plan.md"), super::plan::markdown(plan).as_bytes())
    }

    /// The plan beside the run: the planner's, or what the owner approved of it.
    pub fn load_plan(&self, id: &str) -> Result<PlanDoc, String> {
        let raw = std::fs::read(self.run_dir(id).join("plan.json")).map_err(|e| e.to_string())?;
        serde_json::from_slice(&raw).map_err(|e| e.to_string())
    }

    /// A long message as a file; its path relative to the run's folder.
    pub fn save_message(&self, id: &str, message_id: &str, text: &str) -> std::io::Result<String> {
        let dir = self.run_dir(id).join("messages");
        std::fs::create_dir_all(&dir)?;
        let name = format!("{message_id}.txt");
        write_atomic(&dir.join(&name), text.as_bytes())?;
        Ok(format!("messages/{name}"))
    }

    /// Every readable run, and the files that were not (left on disk).
    pub fn load_all(&self) -> (Vec<Run>, Vec<String>) {
        let (mut runs, mut skipped) = (Vec::new(), Vec::new());
        let Ok(entries) = std::fs::read_dir(&self.dir) else { return (runs, skipped) };
        for entry in entries.flatten() {
            let path = entry.path().join("run.json");
            if !path.is_file() {
                continue;
            }
            match std::fs::read(&path).map_err(|e| e.to_string()).and_then(|raw| serde_json::from_slice::<Run>(&raw).map_err(|e| e.to_string())) {
                // Every path of a run is built from its id: a record that names another folder is not loaded.
                Ok(run) if entry.file_name().to_str() == Some(run.id.as_str()) => runs.push(run),
                Ok(run) => {
                    tracing::warn!("the run file {} is not used: it names the run {:?}, not its folder", path.display(), run.id);
                    skipped.push(path.display().to_string());
                }
                Err(e) => {
                    tracing::warn!("the run file {} is not used: {e}", path.display());
                    skipped.push(path.display().to_string());
                }
            }
        }
        (runs, skipped)
    }
}

/// Through `crate::atomic`: a temporary file of its own per write (two saves of one file never share a name), 0600 from the
/// first byte, synced before the rename.
fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    crate::atomic::write_with(path, bytes, crate::atomic::Options::PRIVATE_SYNCED)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_run() -> Run {
        let def = super::super::Definition::parse(include_str!("../../../../workflows/plan-only.yaml"), "plan-only", &|_, _| true).unwrap();
        let now = chrono::Utc::now();
        Run {
            id: "run_aaaa1111".into(),
            workflow: "plan-only".into(),
            definition: def,
            project: "/tmp".into(),
            goal: "g".into(),
            title: "g".into(),
            state: super::super::RunState::Planning,
            reason: String::new(),
            origin_session: None,
            run_session: "s".into(),
            ticket: None,
            plan_summary: String::new(),
            tasks: vec![],
            questions: vec![],
            messages: vec![],
            planner_session: None,
            feedback: None,
            rejections: 0,
            schedule: None,
            report: String::new(),
            parked_until: None,
            planner_park: None,
            planner_parks: 0,
            base: None,
            stack: Vec::new(),
            conflicts: Default::default(),
            usage: Default::default(),
            planner_usage: Default::default(),
            pending_checks: Vec::new(),
            raised: Default::default(),
            cap: Default::default(),
            over: Vec::new(),
            warned: Vec::new(),
            compare: None,
            joined: None, self_branch: None, pins: None, worker_sandbox: None, pushes: vec![], push_address: None, desk: false, backtest: None, started_by: None, words: vec![], protected: vec![], protect_base: None, trigger: None, event: None, flow: None, parent_run: None, parent_node: None,
            created_at: now,
            updated_at: now,
        }
    }

    #[test]
    fn a_record_that_names_another_folder_is_not_loaded() {
        let dir = tempfile::tempdir().unwrap();
        let store = RunStore::new(dir.path().join("runs"));
        store.save(&sample_run()).unwrap();
        std::fs::create_dir_all(store.run_dir("run_other")).unwrap();
        std::fs::copy(store.run_dir("run_aaaa1111").join("run.json"), store.run_dir("run_other").join("run.json")).unwrap();
        let (runs, skipped) = store.load_all();
        assert_eq!((runs.len(), skipped.len()), (1, 1));
        assert!(skipped[0].contains("run_other"), "{skipped:?}");
    }

    #[test]
    fn a_run_round_trips_and_a_damaged_file_is_skipped_not_overwritten() {
        let dir = tempfile::tempdir().unwrap();
        let store = RunStore::new(dir.path().join("runs"));
        let run = sample_run();
        store.save(&run).unwrap();
        let mode = std::os::unix::fs::PermissionsExt::mode(&std::fs::metadata(store.run_dir("run_aaaa1111").join("run.json")).unwrap().permissions());
        assert_eq!(mode & 0o777, 0o600);
        std::fs::create_dir_all(store.run_dir("run_bad")).unwrap();
        std::fs::write(store.run_dir("run_bad").join("run.json"), "{oops").unwrap();
        let (runs, skipped) = store.load_all();
        assert_eq!((runs.len(), runs[0].id.as_str(), skipped.len()), (1, "run_aaaa1111", 1));
        assert_eq!(std::fs::read_to_string(store.run_dir("run_bad").join("run.json")).unwrap(), "{oops");
        assert_eq!(std::fs::read_dir(store.run_dir("run_aaaa1111")).unwrap().count(), 1, "no temporary file is left");
    }

    #[test]
    fn a_run_file_from_before_the_desk_record_reads_as_not_a_desk_build() {
        let run = sample_run();
        let old = serde_json::to_value(&run).unwrap();
        assert!(old.get("desk").is_none(), "only a desk build carries the field: an older file has the same shape");
        assert!(!serde_json::from_value::<Run>(old).unwrap().desk);
        let desk = serde_json::to_value(Run { desk: true, ..run }).unwrap();
        assert!(serde_json::from_value::<Run>(desk).unwrap().desk, "and it is read back");
    }

    /// Eight threads save the same run at once (the same file, as the driver, a route and a worker's tap can): every save
    /// succeeds, the file is whole and is one of the saved runs, and no temporary file is left.
    #[test]
    fn concurrent_saves_of_one_run_all_succeed_and_leave_one_whole_file() {
        let dir = tempfile::tempdir().unwrap();
        let store = RunStore::new(dir.path().join("runs"));
        std::thread::scope(|s| {
            for i in 0..8 {
                let store = &store;
                s.spawn(move || {
                    for n in 0..30 {
                        let mut run = sample_run();
                        run.goal = format!("writer {i} save {n} {}", "x".repeat(50_000));
                        store.save(&run).unwrap();
                    }
                });
            }
        });
        let (runs, skipped) = store.load_all();
        assert_eq!((runs.len(), skipped.len()), (1, 0), "the file is whole");
        assert!(runs[0].goal.starts_with("writer "));
        assert_eq!(std::fs::read_dir(store.run_dir("run_aaaa1111")).unwrap().count(), 1, "no temporary file is left");
    }
}
