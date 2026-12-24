//! The strict sandbox for Hub data (datasets.md section 8, security work): bwrap or nothing; under the unshare fallback no program starts.

use std::time::Duration;

use super::{run_strict, strict, Job, Mechanism, Probe, MISSING, NEEDS_BWRAP};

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
        let out = run_strict(&p, &job).await;
        assert!(out.broken.is_some() && out.code.is_none(), "{out:?}");
        assert!(!marker.exists(), "the program never started");
    }
    assert_eq!(run_strict(&probe(Some(Mechanism::Unshare)), &job).await.broken.as_deref(), Some(NEEDS_BWRAP));
}
