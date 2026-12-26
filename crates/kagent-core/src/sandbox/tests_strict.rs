//! The strict sandbox for Hub data (datasets.md section 8, security work): bwrap or nothing; under the unshare fallback no program starts.

use std::time::Duration;

use std::path::PathBuf;

use super::{run_strict, strict, strict_line, Job, Mechanism, Probe, MISSING, NEEDS_BWRAP};

fn probe(mechanism: Option<Mechanism>) -> Probe {
    Probe { mechanism, scope: false, tried: Vec::new(), missing: mechanism.is_none().then(|| MISSING.to_string()) }
}

#[test]
fn strict_is_bwrap_or_a_sentence_that_names_bubblewrap() {
    assert_eq!(strict(&probe(Some(Mechanism::Bwrap))), Ok(Mechanism::Bwrap));
    assert_eq!(strict(&probe(Some(Mechanism::Unshare))), Err(NEEDS_BWRAP.to_string()));
    assert_eq!(strict(&probe(None)), Err(MISSING.to_string()));
    assert!(NEEDS_BWRAP.contains("bubblewrap") && NEEDS_BWRAP.contains("bwrap"));
}

#[tokio::test]
async fn under_unshare_the_strict_run_starts_nothing() {
    let d = tempfile::tempdir().unwrap();
    let marker = d.path().join("ran");
    let job = Job { argv: vec!["sh".into(), "-c".into(), format!("touch '{}'", marker.display())], work: d.path().to_path_buf(), target: None, toolchain: None, env: Vec::new(), timeout: Duration::from_secs(5), memory_mb: 256, tasks_max: 16 };
    for p in [probe(Some(Mechanism::Unshare)), probe(None)] {
        let out = run_strict(&p, &job, &[]).await;
        assert!(out.broken.is_some() && out.code.is_none(), "{out:?}");
        assert!(!marker.exists(), "the program never started");
    }
    assert_eq!(run_strict(&probe(Some(Mechanism::Unshare)), &job, &[]).await.broken.as_deref(), Some(NEEDS_BWRAP));
}

#[test]
fn the_strict_line_binds_each_input_read_only_after_the_work_folder() {
    let job = Job { argv: vec!["true".into()], work: PathBuf::from("/w"), target: None, toolchain: None, env: Vec::new(), timeout: Duration::from_secs(5), memory_mb: 256, tasks_max: 16 };
    let line = strict_line(&job, "/home/someone", &[(PathBuf::from("/models/kagent/datasets/a/b/raw/x.parquet"), "/input/data.parquet".into())]);
    assert_eq!(line[0], "bwrap");
    let at = |w: &[&str]| line.windows(w.len()).position(|x| x.iter().zip(w).all(|(a, b)| a == b));
    let ro = at(&["--ro-bind", "/models/kagent/datasets/a/b/raw/x.parquet", "/input/data.parquet"]).expect("the input is bound read-only");
    assert!(at(&["--bind", "/w", "/work"]).unwrap() < ro && ro < at(&["--remount-ro", "/"]).unwrap());
    assert_eq!(line.windows(2).filter(|w| w[0] == "--bind").count(), 1, "the work folder is the only writable bind");
}
