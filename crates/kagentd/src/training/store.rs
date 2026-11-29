//! The folder of a run (training.md section 2): files written to a temporary name and renamed, `.jsonl` files appended to, a
//! line that does not parse skipped.

use std::io::Write;
use std::path::{Path, PathBuf};

use chrono::Utc;
use serde::de::DeserializeOwned;
use serde::Serialize;

use super::types::{Counts, RunConfig, RunState, Spend, State, TrainProgress};

/// `<data>/training`.
#[derive(Debug, Clone)]
pub struct Store {
    pub root: PathBuf,
}

pub fn write_atomic(path: &Path, text: &str) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, text)?;
    std::fs::rename(tmp, path)
}

impl Store {
    pub fn new(data: &Path) -> Self {
        Self { root: data.join("training") }
    }

    pub fn run_dir(&self, id: &str) -> PathBuf {
        self.root.join(id)
    }

    pub fn file(&self, id: &str, name: &str) -> PathBuf {
        self.run_dir(id).join(name)
    }

    /// A run id names a folder of this store: `r-` and plain characters, never a path.
    pub fn valid_id(id: &str) -> bool {
        id.starts_with("r-") && id.len() <= 40 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
    }

    /// Every run id, oldest first.
    pub fn ids(&self) -> Vec<String> {
        let mut ids: Vec<String> = std::fs::read_dir(&self.root).into_iter().flatten().flatten().filter(|e| e.path().join("state.json").is_file()).filter_map(|e| e.file_name().into_string().ok()).filter(|n| Self::valid_id(n)).collect();
        ids.sort();
        ids
    }

    /// The version a new run of `name` gets: one above the highest one a run of that name has.
    pub fn next_version(&self, name: &str) -> u32 {
        self.ids().iter().filter(|id| self.config(id).is_some_and(|c| c.name == name)).filter_map(|id| self.state(id)).map(|s| s.version).max().unwrap_or(0) + 1
    }

    /// A folder with its config and a first state (`generating`, to be started by the caller).
    pub fn create(&self, config: &RunConfig) -> std::io::Result<State> {
        let now = Utc::now();
        let suffix: String = format!("{:04x}", rand::random::<u16>());
        let id = format!("r-{}-{suffix}", now.format("%Y%m%d-%H%M%S"));
        let state = State {
            schema_version: 1,
            id: id.clone(),
            state: RunState::Generating,
            stage: Some(super::types::Stage::Generating),
            pause: None,
            error: None,
            created_at: now,
            updated_at: now,
            version: self.next_version(&config.name),
            counts: Counts::default(),
            spend: Spend::default(),
            train: TrainProgress::default(),
            model: None,
        };
        write_atomic(&self.file(&id, "config.json"), &serde_json::to_string_pretty(config).unwrap_or_default())?;
        self.save(&state)?;
        Ok(state)
    }

    pub fn config(&self, id: &str) -> Option<RunConfig> {
        serde_json::from_str(&std::fs::read_to_string(self.file(id, "config.json")).ok()?).ok()
    }

    pub fn state(&self, id: &str) -> Option<State> {
        serde_json::from_str(&std::fs::read_to_string(self.file(id, "state.json")).ok()?).ok()
    }

    pub fn save(&self, state: &State) -> std::io::Result<()> {
        let mut s = state.clone();
        s.updated_at = Utc::now();
        write_atomic(&self.file(&s.id, "state.json"), &serde_json::to_string_pretty(&s).unwrap_or_default())
    }

    /// One line appended to `name`.
    pub fn append<T: Serialize>(&self, id: &str, name: &str, record: &T) -> std::io::Result<()> {
        let path = self.file(id, name);
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let mut f = std::fs::OpenOptions::new().create(true).append(true).open(path)?;
        let mut line = serde_json::to_string(record).unwrap_or_default();
        line.push('\n');
        f.write_all(line.as_bytes())
    }

    /// Every line of `name` that parses, in order.
    pub fn read_lines<T: DeserializeOwned>(&self, id: &str, name: &str) -> Vec<T> {
        std::fs::read_to_string(self.file(id, name)).unwrap_or_default().lines().filter_map(|l| serde_json::from_str(l).ok()).collect()
    }

    /// Replace `name` with `records`, one per line.
    pub fn rewrite<T: Serialize>(&self, id: &str, name: &str, records: &[T]) -> std::io::Result<()> {
        let text: String = records.iter().map(|r| serde_json::to_string(r).unwrap_or_default() + "\n").collect();
        write_atomic(&self.file(id, name), &text)
    }

    /// A line of the run's log.
    pub fn log(&self, id: &str, line: &str) {
        let path = self.file(id, "log.txt");
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
            let _ = writeln!(f, "{} {line}", Utc::now().format("%H:%M:%S"));
        }
    }

    /// The last `n` lines of the log.
    pub fn log_tail(&self, id: &str, n: usize) -> Vec<String> {
        let text = std::fs::read_to_string(self.file(id, "log.txt")).unwrap_or_default();
        let lines: Vec<&str> = text.lines().collect();
        lines[lines.len().saturating_sub(n)..].iter().map(|s| s.to_string()).collect()
    }

    /// The folder of a run that is over, removed.
    pub fn remove(&self, id: &str) -> std::io::Result<()> {
        std::fs::remove_dir_all(self.run_dir(id))
    }
}

#[cfg(test)]
mod tests {
    use super::super::types::tests::test_config;
    use super::*;

    fn store() -> (tempfile::TempDir, Store) {
        let d = tempfile::tempdir().unwrap();
        let s = Store::new(d.path());
        (d, s)
    }

    #[test]
    fn a_run_is_a_folder_with_its_config_and_state_and_versions_count_up() {
        let (_d, s) = store();
        let a = s.create(&test_config()).unwrap();
        assert!(Store::valid_id(&a.id) && a.version == 1);
        assert_eq!(s.config(&a.id).unwrap(), test_config());
        assert_eq!(s.state(&a.id).unwrap().state, RunState::Generating);
        let b = s.create(&test_config()).unwrap();
        assert_eq!(b.version, 2, "the same name gets the next version");
        let mut other = test_config();
        other.name = "other".into();
        assert_eq!(s.create(&other).unwrap().version, 1);
        assert_eq!(s.ids().len(), 3);
    }

    #[test]
    fn jsonl_files_append_skip_broken_lines_and_rewrite() {
        let (_d, s) = store();
        let run = s.create(&test_config()).unwrap();
        s.append(&run.id, "x.jsonl", &serde_json::json!({"a": 1})).unwrap();
        std::fs::OpenOptions::new().append(true).open(s.file(&run.id, "x.jsonl")).unwrap().write_all(b"not json\n").unwrap();
        s.append(&run.id, "x.jsonl", &serde_json::json!({"a": 2})).unwrap();
        let got: Vec<serde_json::Value> = s.read_lines(&run.id, "x.jsonl");
        assert_eq!(got.len(), 2);
        s.rewrite(&run.id, "x.jsonl", &[serde_json::json!({"a": 9})]).unwrap();
        assert_eq!(s.read_lines::<serde_json::Value>(&run.id, "x.jsonl").len(), 1);
        assert!(s.read_lines::<serde_json::Value>(&run.id, "missing.jsonl").is_empty());
    }

    #[test]
    fn an_id_is_never_a_path() {
        for bad in ["", "env", "r-../x", "r-a/b", "../r-1"] {
            assert!(!Store::valid_id(bad), "{bad}");
        }
        assert!(Store::valid_id("r-20261129-010203-ab12"));
    }

    #[test]
    fn the_log_keeps_its_tail() {
        let (_d, s) = store();
        let run = s.create(&test_config()).unwrap();
        for i in 0..10 {
            s.log(&run.id, &format!("line {i}"));
        }
        let tail = s.log_tail(&run.id, 3);
        assert_eq!(tail.len(), 3);
        assert!(tail[2].ends_with("line 9"));
    }
}
