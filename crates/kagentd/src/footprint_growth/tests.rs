use super::*;

fn growth_in(dir: &std::path::Path, now: i64) -> Arc<Growth> {
    let settings = Arc::new(RwLock::new(Settings::defaults()));
    Growth::new(dir.to_path_buf(), settings).with_clock(Arc::new(move || now))
}

fn old(p: &std::path::Path, bytes: usize, age: i64, now: i64) {
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, vec![b'x'; bytes]).unwrap();
    let t = std::time::UNIX_EPOCH + Duration::from_secs((now - age) as u64);
    std::fs::File::options().write(true).open(p).unwrap().set_modified(t).unwrap();
}

#[test]
fn the_first_sweep_is_ten_minutes_after_the_start_and_then_every_sweep_hours() {
    assert_eq!(next_due(None, 1000, 24, 600), 1600);
    assert_eq!(next_due(Some(5000), 1000, 24, 600), 5000 + 86_400);
    assert_eq!(next_due(Some(5000), 1000, 1, 600), 8600);
}

#[tokio::test]
async fn a_sweep_trims_reports_and_is_remembered_over_a_restart() {
    let d = tempfile::tempdir().unwrap();
    let now = 2_000_000_000;
    old(&d.path().join("screenshots/a.png"), 100, 9 * 86_400, now);
    old(&d.path().join("sessions/s.jsonl"), 100, 900 * 86_400, now);
    let g = growth_in(d.path(), now);
    let r = g.sweep_now().await.ok().unwrap();
    assert_eq!((r.trimmed.len(), r.trimmed[0].store.as_str(), r.trimmed[0].files), (1, "screenshots", 1));
    assert!(d.path().join("sessions/s.jsonl").exists());
    assert_eq!(g.last().unwrap().at, now);
    // A new daemon reads the last sweep.
    let again = growth_in(d.path(), now + 10);
    assert_eq!(again.last().unwrap().trimmed[0].files, 1);
    assert!(!g.running());
}

#[tokio::test]
async fn a_second_sweep_while_one_runs_is_refused() {
    let d = tempfile::tempdir().unwrap();
    let g = growth_in(d.path(), 2_000_000_000);
    g.running.store(true, Ordering::SeqCst);
    assert!(g.sweep_now().await.is_err());
}

#[tokio::test]
async fn a_database_log_over_its_cap_is_folded_in_and_no_row_goes() {
    let d = tempfile::tempdir().unwrap();
    let db = d.path().join("net.sqlite");
    let c = rusqlite::Connection::open(&db).unwrap();
    c.pragma_update(None, "journal_mode", "WAL").unwrap();
    c.pragma_update(None, "wal_autocheckpoint", 0).unwrap();
    c.execute_batch("CREATE TABLE t(x BLOB)").unwrap();
    for _ in 0..20 {
        c.execute("INSERT INTO t VALUES (zeroblob(1000000))", []).unwrap();
    }
    let wal = d.path().join("net.sqlite-wal");
    assert!(std::fs::metadata(&wal).unwrap().len() > growth::WAL_MAX);
    let g = growth_in(d.path(), 2_000_000_000);
    let r = g.sweep_now().await.ok().unwrap();
    assert!(r.trimmed.iter().any(|t| t.store == "database logs" && t.files == 1), "{r:?}");
    assert_eq!(std::fs::metadata(&wal).map_or(0, |m| m.len()), 0);
    let rows: i64 = c.query_row("SELECT count(*) FROM t", [], |r| r.get(0)).unwrap();
    assert_eq!(rows, 20);
}

#[test]
fn a_due_sweep_waits_for_idle_but_not_longer_than_six_hours() {
    assert!(may_run(1000, 1000, true));
    assert!(!may_run(1000, 1000 + 3600, false));
    assert!(may_run(1000, 1000 + IDLE_WAIT_SECS, false));
}

/// Security: the sweep and (later) the unload are the daemon's own timers and the owner's buttons. No tool, no outside-agent route and no MCP
/// door names them. The sources are read, as `health_weekly` does for its fixes.
#[test]
fn nothing_the_agent_can_call_reaches_the_sweep() {
    fn walk(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            let p = e.path();
            if p.is_dir() {
                walk(&p, out);
            } else if p.extension().is_some_and(|x| x == "rs") {
                out.push(p);
            }
        }
    }
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut files = Vec::new();
    walk(&root.join("kagentd/src"), &mut files);
    walk(&root.join("kagent-core/src"), &mut files);
    for f in files {
        let name = f.to_string_lossy().to_string();
        let text = std::fs::read_to_string(&f).unwrap();
        let mentions = text.contains("footprint/sweep") || text.contains("sweep_now") || text.contains("fn unload_now");
        let allowed = name.contains("footprint_growth") || name.ends_with("kagentd/src/server.rs") || name.contains("local_models/keeper");
        assert!(!mentions || allowed, "{name} reaches the sweep or the unload: only the daemon's timers and the owner's routes may");
        if name.contains("/tools/") || name.contains("agent_api") || name.ends_with("kagentd/src/mcp.rs") || name.contains("tool_catalog") {
            assert!(!text.contains("growth::sweep") && !text.contains("footprint_growth"), "{name}");
        }
    }
}
