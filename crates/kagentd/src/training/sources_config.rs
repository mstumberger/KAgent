//! The sources of a run's config (training.md section 18.1): the owner's code folders, the share of the teacher's prompts that carry an
//! excerpt, the datasets, and the rules that tie them to `sources`.

use std::collections::HashSet;

use serde::{Deserialize, Serialize};

use super::types::RunConfig;

/// At most this many folders of the owner's code, and datasets, in one run.
pub const MAX_FOLDERS: usize = 8;
pub const MAX_DATASETS: usize = 4;
/// The most rows one dataset gives a run.
pub const MAX_ROWS: u32 = 20_000;

/// A folder of the owner's code. `send_to_teacher` is the owner's confirmation that excerpts may go to a teacher that is not on this
/// machine: the ref of the teacher it was given for (training.md section 18.1). A confirmation for another teacher is none.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CodeFolder {
    pub folder: String,
    #[serde(default)]
    pub send_to_teacher: Option<String>,
}

impl CodeFolder {
    /// Whether the owner confirmed this folder for the teacher `model_ref`.
    pub fn confirmed_for(&self, model_ref: &str) -> bool {
        self.send_to_teacher.as_deref() == Some(model_ref)
    }
}

/// A dataset of the registry and how many of its rows the run takes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RunDataset {
    pub id: String,
    pub max: u32,
}

/// `ds-` and 8 lower case hex digits.
pub fn valid_dataset_id(id: &str) -> bool {
    id.strip_prefix("ds-").is_some_and(|h| h.len() == 8 && h.chars().all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c)))
}

/// The shapes and ranges of the sources (the folders and datasets themselves are checked at Start).
pub fn validate_sources(c: &RunConfig) -> Result<(), String> {
    let known = ["taxonomy", "code", "dataset"];
    let mut seen = HashSet::new();
    let shape_ok = c.sources.iter().all(|s| known.contains(&s.as_str()) && seen.insert(s.as_str())) && seen.contains("taxonomy");
    if !shape_ok {
        return Err("sources holds \"taxonomy\", \"code\" and \"dataset\", each at most once, and always \"taxonomy\" (the held-out set and the evaluation come from it)".into());
    }
    if seen.contains("code") != !c.code.is_empty() {
        return Err("\"code\" is in sources exactly when code names a folder".into());
    }
    if seen.contains("dataset") != !c.datasets.is_empty() {
        return Err("\"dataset\" is in sources exactly when datasets names a dataset".into());
    }
    if c.code.len() > MAX_FOLDERS {
        return Err(format!("code names at most {MAX_FOLDERS} folders"));
    }
    let mut folders = HashSet::new();
    for f in &c.code {
        if !std::path::Path::new(&f.folder).is_absolute() || f.folder.contains('\0') {
            return Err(format!("the folder {} is not an absolute path", f.folder));
        }
        if !folders.insert(f.folder.trim_end_matches('/')) {
            return Err(format!("the folder {} is named twice", f.folder));
        }
    }
    let share_ok = if c.code.is_empty() { c.code_share == 0 } else { (10..=50).contains(&c.code_share) && c.code_share.is_multiple_of(10) };
    if !share_ok {
        return Err(format!("codeShare is 10, 20, 30, 40 or 50 when code is used, else 0, not {}", c.code_share));
    }
    if c.datasets.len() > MAX_DATASETS {
        return Err(format!("datasets names at most {MAX_DATASETS} datasets"));
    }
    let mut ids = HashSet::new();
    for d in &c.datasets {
        if !valid_dataset_id(&d.id) {
            return Err(format!("\"{}\" is not a dataset id (ds- and 8 hex digits)", d.id));
        }
        if !ids.insert(d.id.as_str()) {
            return Err(format!("the dataset {} is named twice", d.id));
        }
        if !(1..=MAX_ROWS).contains(&d.max) {
            return Err(format!("the max of {} is 1 to {MAX_ROWS}, not {}", d.id, d.max));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::training::types::tests::test_config;

    fn with_code() -> RunConfig {
        RunConfig { sources: vec!["taxonomy".into(), "code".into()], code: vec![CodeFolder { folder: "/home/o/src/app".into(), send_to_teacher: None }], code_share: 20, ..test_config() }
    }

    fn with_dataset() -> RunConfig {
        RunConfig { sources: vec!["taxonomy".into(), "dataset".into()], datasets: vec![RunDataset { id: "ds-0123abcd".into(), max: 100 }], ..test_config() }
    }

    fn refusal(c: RunConfig) -> String {
        c.validate().unwrap_err()
    }

    #[test]
    fn the_taxonomy_alone_and_each_source_with_its_list_are_valid() {
        assert!(test_config().validate().is_ok());
        assert!(with_code().validate().is_ok());
        assert!(with_dataset().validate().is_ok());
        let both = RunConfig { sources: vec!["dataset".into(), "taxonomy".into(), "code".into()], datasets: with_dataset().datasets, ..with_code() };
        assert!(both.validate().is_ok());
    }

    #[test]
    fn the_sources_list_is_refused_with_the_words_of_the_spec() {
        let shape = "sources holds \"taxonomy\", \"code\" and \"dataset\", each at most once, and always \"taxonomy\" (the held-out set and the evaluation come from it)";
        for sources in [vec!["code"], vec!["taxonomy", "taxonomy"], vec!["taxonomy", "web"], vec![]] {
            let c = RunConfig { sources: sources.iter().map(|s| s.to_string()).collect(), ..test_config() };
            assert_eq!(refusal(c), shape);
        }
        assert_eq!(refusal(RunConfig { sources: vec!["taxonomy".into()], ..with_code() }), "\"code\" is in sources exactly when code names a folder");
        assert_eq!(refusal(RunConfig { sources: vec!["taxonomy".into(), "code".into()], ..test_config() }), "\"code\" is in sources exactly when code names a folder");
        assert_eq!(refusal(RunConfig { sources: vec!["taxonomy".into()], ..with_dataset() }), "\"dataset\" is in sources exactly when datasets names a dataset");
        assert_eq!(refusal(RunConfig { sources: vec!["taxonomy".into(), "dataset".into()], ..test_config() }), "\"dataset\" is in sources exactly when datasets names a dataset");
    }

    #[test]
    fn folders_share_and_datasets_are_refused_with_the_words_of_the_spec() {
        let mut c = with_code();
        c.code = (0..9).map(|i| CodeFolder { folder: format!("/src/{i}"), send_to_teacher: None }).collect();
        assert_eq!(refusal(c), "code names at most 8 folders");
        let mut c = with_code();
        c.code[0].folder = "src/app".into();
        assert_eq!(refusal(c), "the folder src/app is not an absolute path");
        let mut c = with_code();
        c.code.push(CodeFolder { folder: "/home/o/src/app/".into(), send_to_teacher: Some("p::m".into()) });
        assert_eq!(refusal(c), "the folder /home/o/src/app/ is named twice");
        for share in [0, 5, 15, 60] {
            let c = RunConfig { code_share: share, ..with_code() };
            assert_eq!(refusal(c), format!("codeShare is 10, 20, 30, 40 or 50 when code is used, else 0, not {share}"));
        }
        assert_eq!(refusal(RunConfig { code_share: 10, ..test_config() }), "codeShare is 10, 20, 30, 40 or 50 when code is used, else 0, not 10");
        let mut c = with_dataset();
        c.datasets = (0..5).map(|i| RunDataset { id: format!("ds-0000000{i}"), max: 1 }).collect();
        assert_eq!(refusal(c), "datasets names at most 4 datasets");
        for bad in ["ds-0123ABCD", "ds-0123abc", "x-0123abcd", "ds-0123abcg"] {
            let mut c = with_dataset();
            c.datasets[0].id = bad.into();
            assert_eq!(refusal(c), format!("\"{bad}\" is not a dataset id (ds- and 8 hex digits)"));
        }
        let mut c = with_dataset();
        c.datasets.push(c.datasets[0].clone());
        assert_eq!(refusal(c), "the dataset ds-0123abcd is named twice");
        for max in [0, 20_001] {
            let mut c = with_dataset();
            c.datasets[0].max = max;
            assert_eq!(refusal(c), format!("the max of ds-0123abcd is 1 to 20000, not {max}"));
        }
    }

    #[test]
    fn an_old_config_without_the_new_fields_still_reads_and_a_typo_in_a_folder_fails() {
        let old = r#"{"name":"rust-coder","language":"rust","sources":["taxonomy"],"teacher":"p::m","budget":{"samples":100,"maxUsd":null,"maxRequests":5,"requestsPerMinute":30,"concurrency":2},"student":"qwen2.5-coder-7b","when":"window","seed":3,"tryPipeline":false}"#;
        let c: RunConfig = serde_json::from_str(old).unwrap();
        assert!(c.code.is_empty() && c.datasets.is_empty() && c.code_share == 0);
        assert!(c.validate().is_ok());
        let text = serde_json::to_string(&with_code()).unwrap();
        assert!(text.contains("\"sendToTeacher\":null") && text.contains("\"codeShare\":20"));
        assert!(serde_json::from_str::<RunConfig>(&text).is_ok());
        assert!(serde_json::from_str::<RunConfig>(&text.replace("sendToTeacher", "sendTeacher")).is_err(), "a typo in a folder fails loudly");
        let ds = serde_json::to_string(&with_dataset()).unwrap();
        assert!(serde_json::from_str::<RunConfig>(&ds.replace("\"max\"", "\"maximum\"")).is_err());
    }
}
