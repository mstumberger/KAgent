//! One export reads at most so much of the run folder, and writes under a file name only (workflows.md sections 33.1 and 33.4).

use super::super::collect::collect;
use super::super::http::write;
use super::rig;

#[tokio::test]
async fn past_the_total_limit_a_file_is_a_not_recorded_row() {
    let rig = rig("").await;
    for name in ["z1", "z2", "z3"] {
        rig.put(&format!("messages/{name}.txt"), &"x ".repeat(400));
    }
    let got = collect(&rig.run, &rig.run_dir(), &rig.sessions, 1900).await;
    assert_eq!(got.items.iter().filter(|i| i.role == "message").count(), 3);
    let rows: Vec<&String> = got.not_recorded.iter().map(|n| &n.what).collect();
    assert!(rows.iter().any(|w| w.contains("messages/z3.txt") && w.contains("64 MiB")), "{rows:?}");
}

#[test]
fn a_run_id_that_is_no_file_name_writes_nothing() {
    let home = tempfile::tempdir().unwrap();
    for id in ["", "../x", "a/b", "a.b"] {
        assert!(write(home.path(), id, "2030-01-01", b"x").is_err(), "{id:?}");
    }
    assert!(write(home.path(), "run_a-1", "2030-01-01", b"x").is_ok());
}
