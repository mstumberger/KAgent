//! The decoy paths through the real passes on the fake server (security-checks.md section 19.8, Y3, Y5 and Y7).

use serde_json::json;

use super::export::Of;
use super::settings::Kind;
use super::signs_decoys::Decoys;
use super::signs_rules::{DECOY, PERSISTS};
use super::tests_decoys_drill::{decoys, SLASH};
use super::tests_signs_run::{watch, Watch};

/// A watched server with decoys, its first pass done.
async fn drilled(behind_proxy: bool, trusted: &[&str]) -> (Watch, String) {
    let w = watch().await;
    w.switch(behind_proxy, trusted);
    w.r.sec.make_decoys(&w.t.id).unwrap();
    let path = w.r.sec.store.decoys(&w.t.id).unwrap().paths()[0].clone();
    w.tick().await;
    (w, path)
}

fn asked(w: &Watch, source: &str, path: &str) -> String {
    let at = w.now().format("%d/%b/%Y:%H:%M:%S +0000");
    format!("{source} - - [{at}] \"GET {path} HTTP/1.1\" 404 10 \"-\" \"x\"\n")
}

#[tokio::test]
async fn a_pass_raises_the_touch_and_persistence_beside_it() {
    let (w, path) = drilled(false, &[]).await;
    let mut log: String = (0..45).map(|i| asked(&w, "203.0.113.9", &format!("/p{i}")).replace(" 404 ", if i < 20 { " 429 " } else { " 200 " })).collect();
    log += &asked(&w, "203.0.113.9", &path);
    w.web_log(&log);
    w.tick().await;
    let mut rules: Vec<String> = w.raised().into_iter().map(|a| a.rule).collect();
    rules.sort();
    assert_eq!(rules, [DECOY, PERSISTS]);
}

#[tokio::test]
async fn behind_a_proxy_the_pass_keeps_the_decoy_request_and_no_other() {
    let (w, path) = drilled(true, &[]).await;
    let mut log: String = (0..40).map(|i| asked(&w, "198.51.100.9", &format!("/p{i}"))).collect();
    log += &asked(&w, "198.51.100.9", &path);
    w.web_log(&log);
    w.tick().await;
    let raised = w.raised();
    assert_eq!(raised.iter().map(|a| a.rule.as_str()).collect::<Vec<_>>(), [DECOY]);
    assert!(!serde_json::to_string(&raised).unwrap().contains("198.51.100.9"));
}

#[tokio::test]
async fn a_trusted_address_and_another_server_without_decoys_raise_nothing() {
    let (w, path) = drilled(false, &["198.51.100.0/24"]).await;
    w.web_log(&asked(&w, "198.51.100.9", &path));
    w.tick().await;
    assert!(w.raised().is_empty());
    // The same path where there are no decoys.
    w.r.sec.remove_decoys(&w.t.id).unwrap();
    w.web_log(&asked(&w, "203.0.113.9", &path));
    w.tick().await;
    assert!(w.raised().is_empty());
}

/// Everything the process traces on this thread.
#[derive(Clone, Default)]
struct Traced(std::sync::Arc<std::sync::Mutex<Vec<u8>>>);

impl std::io::Write for Traced {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn files(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let entry = entry.unwrap();
        match entry.file_type().unwrap() {
            t if t.is_dir() => files(&entry.path(), out),
            t if t.is_file() => out.push(entry.path()),
            _ => {}
        }
    }
}

/// Y3: a planted decoy is made, asked for and reported; it is in the store's own table and nowhere else.
#[tokio::test]
async fn a_planted_decoy_is_in_no_file_record_trace_export_ticket_or_report() {
    const PLANT: &str = "planted9x7q2";
    let traced = Traced::default();
    let sink = traced.clone();
    let subscriber = tracing_subscriber::fmt().with_ansi(false).with_max_level(tracing::Level::TRACE).with_writer(move || sink.clone()).finish();
    let _second = tracing::Dispatch::new(tracing::subscriber::NoSubscriber::default());
    let _trace = tracing::subscriber::set_default(subscriber);
    tracing::trace!("capture-control");
    let w = watch().await;
    w.switch(false, &[]);
    let path = format!("/backup-{PLANT}.zip");
    w.r.sec.store.set_decoys(&w.t.id, &Decoys::of(vec![path.clone()])).unwrap();
    w.tick().await;
    w.web_log(&asked(&w, "203.0.113.9", &path));
    w.tick().await;
    assert_eq!(w.raised().iter().map(|a| a.rule.as_str()).collect::<Vec<_>>(), [DECOY]);
    let mut said = serde_json::to_string(&w.raised()).unwrap();
    said += &serde_json::to_string(&*w.r.records.kept.lock().unwrap()).unwrap();
    said += &serde_json::to_string(&w.r.sec.store.signs_record(&w.t.id).unwrap()).unwrap();
    said += &w.r.sec.guide().unwrap().to_string();
    said += &crate::settings_tool::keys::full_view(&w.r.settings.read().unwrap()).to_string();
    for format in ["md", "json", "csv", "zip"] {
        said += &String::from_utf8_lossy(&w.r.sec.export(&Of::Target(w.t.id.clone()), format, "owner").unwrap().bytes);
    }
    let (_, finding) = super::tests_retest::leaked(&w.r).await;
    let (events, _) = tokio::sync::broadcast::channel(16);
    let tickets = crate::tickets::Tickets::new(w.r.dir.path().join("tickets"), events);
    let (key, _) = w.r.sec.make_ticket(&tickets, &finding.id, Some("inbox"), "owner").await.unwrap();
    said += &serde_json::to_string(&tickets.get(&key).unwrap()).unwrap();
    let captured = String::from_utf8_lossy(&traced.0.lock().unwrap()).into_owned();
    assert!(captured.contains("capture-control"), "nothing was captured");
    said += &captured;
    let mut kept = Vec::new();
    files(w.r.dir.path(), &mut kept);
    for file in kept {
        // The store holds them, and the fake server's own log is where the request was read from.
        let name = file.file_name().unwrap().to_string_lossy().to_string();
        if name.starts_with("seccheck.sqlite") || name == "access" {
            continue;
        }
        said += &String::from_utf8_lossy(&std::fs::read(&file).unwrap());
    }
    assert!(said.contains("203.0.113.9") && said.contains(&w.t.value), "the search looks where things are said");
    assert!(!said.contains(PLANT), "{said}");
    // Off and on again changes no settings file for them either.
    w.r.owner_sets(json!({"enabled": false}));
    assert_eq!(w.r.sec.store.decoys(&w.t.id).unwrap().paths(), [path]);
}

const MISSED: &str = "a request for a decoy path may be in what was not read";

fn notes(w: &Watch) -> Vec<String> {
    w.r.sec.store.signs_record(&w.t.id).unwrap().unwrap().last.unwrap().notes
}

/// R4: what was not read may hold a touch, and the pass says so where there are decoys.
#[tokio::test]
async fn a_pass_that_skipped_bytes_says_a_touch_may_be_among_them() {
    for with_decoys in [true, false] {
        let (w, _) = drilled(false, &[]).await;
        if !with_decoys {
            w.r.sec.remove_decoys(&w.t.id).unwrap();
        }
        let full = "a\n".repeat(super::signs_cursor::ACCESS_CAP / 2);
        for pass in 1..=3 {
            w.says("access", &format!("7 {}\n{full}", 100_000_000));
            w.tick().await;
            let said = notes(&w);
            assert_eq!(said.iter().any(|n| n == MISSED), with_decoys && pass == 3, "{pass} {said:?}");
        }
    }
}

#[tokio::test]
async fn a_rotated_log_says_a_touch_may_be_in_the_lines_between() {
    for with_decoys in [true, false] {
        let (w, _) = drilled(false, &[]).await;
        if !with_decoys {
            w.r.sec.remove_decoys(&w.t.id).unwrap();
        }
        w.tick().await;
        assert!(!notes(&w).iter().any(|n| n == MISSED));
        w.says("access", "8 0\n");
        w.tick().await;
        assert_eq!(notes(&w).iter().any(|n| n == MISSED), with_decoys, "{:?}", notes(&w));
    }
}

/// Each server has its own decoys: a path of one is nothing on the other.
#[tokio::test]
async fn two_watched_servers_each_answer_for_their_own_decoys() {
    let (w, first) = drilled(false, &[]).await;
    let other = w.r.sec.add_target(Kind::Server, "web2", None).unwrap();
    w.r.owner_sets(json!({"signs": {"servers": [{"target": w.t.id}, {"target": other.id}]}}));
    w.r.sec.make_decoys(&other.id).unwrap();
    let of = |id: &str| w.r.sec.store.decoys(id).unwrap().paths().to_vec();
    let (mine, theirs) = (of(&w.t.id), of(&other.id));
    assert_eq!((mine.len(), theirs.len()), (4, 4));
    assert!(mine.iter().all(|p| !theirs.contains(p)) && mine[0] == first);
    // The first server's log holds the other's path: nothing.
    w.web_log(&asked(&w, "203.0.113.9", &theirs[0]));
    w.tick().await;
    assert!(w.raised().is_empty());
}

#[tokio::test]
async fn with_decoys_and_the_watching_or_the_feature_off_nothing_is_read() {
    for off in [json!({"signs": {"servers": []}}), json!({"enabled": false})] {
        let (w, _) = drilled(false, &[]).await;
        let reads = w.reads();
        w.r.owner_sets(off.clone());
        // Also when rows are there for a server that is not watched.
        w.r.sec.store.set_decoys(&w.t.id, &decoys()).unwrap();
        w.web_log(&asked(&w, "203.0.113.9", SLASH));
        w.tick().await;
        assert_eq!((w.reads(), w.raised().len()), (reads, 0), "{off}");
    }
}
