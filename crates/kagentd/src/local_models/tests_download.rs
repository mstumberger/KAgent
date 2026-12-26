//! Downloads against a fake Hub on loopback (local-models.md section 11): resume with the right
//! checksum, a wrong checksum, no space, a gated repository and its token, the limit of two, pause,
//! a restart, the host rule, and that nothing but a click starts one.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use super::download::{DlState, DownloadRow};
use super::hub::fake::FakeHub;
use super::hub::Hub;
use super::pull::Refusal;
use super::tests::{gpu, rig, Rig};
use super::LocalModels;

const REPO: &str = "acme/Tiny-GGUF";
const FILE: &str = "Tiny-Q4_K_M.gguf";
const TOKEN: &str = "hf_SECRETTOKEN0123456789";

fn bytes(n: usize) -> Vec<u8> {
    (0..n).map(|i| ((i * 31 + i / 7) % 251) as u8).collect()
}

fn sha(b: &[u8]) -> String {
    Sha256::digest(b).iter().map(|x| format!("{x:02x}")).collect()
}

fn info(files: &[(&str, &[u8], Option<&str>)], gated: Value) -> Value {
    let siblings: Vec<Value> = files.iter().map(|(n, b, sum)| json!({"rfilename": n, "size": b.len(), "lfs": {"sha256": sum.map(String::from).unwrap_or_else(|| sha(b)), "size": b.len()}})).collect();
    json!({"id": REPO, "author": "acme", "gated": gated, "siblings": siblings, "tags": ["license:apache-2.0"]})
}

struct Setup {
    r: Rig,
    hub: FakeHub,
    data: Vec<u8>,
}

fn resolve_path(file: &str) -> String {
    format!("/{REPO}/resolve/main/{file}")
}

async fn setup(len: usize) -> Setup {
    let mut r = rig(gpu(12288, 12000), 64000).await;
    let hub = FakeHub::start().await;
    let data = bytes(len);
    hub.json(&format!("/api/models/{REPO}"), 200, info(&[(FILE, &data, None)], json!(false)));
    hub.file(&resolve_path(FILE), data.clone());
    let token = r.lm.dirs.config.join("hf.secret");
    Arc::get_mut(&mut r.lm).unwrap().hub = Hub::for_test(hub.base(), token);
    Setup { r, hub, data }
}

async fn wait(lm: &Arc<LocalModels>, what: &str, ok: impl Fn(&[DownloadRow]) -> bool) -> Vec<DownloadRow> {
    for _ in 0..600 {
        let rows = lm.download_rows();
        if ok(&rows) {
            return rows;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("timeout: {what}: {:?}", lm.download_rows());
}

fn dest(lm: &LocalModels) -> PathBuf {
    lm.models_dir().join("kagent/hf/acme/Tiny-GGUF").join(FILE)
}

#[tokio::test]
async fn a_download_interrupted_and_resumed_has_the_right_checksum() {
    let s = setup(3_000_000).await;
    s.hub.break_next_after(1_000_000);
    let row = s.r.lm.start_download(REPO, FILE).await.unwrap();
    assert_eq!((row.state, row.size_bytes, row.sha256.clone()), (DlState::Queued, 3_000_000, sha(&s.data)));
    let rows = wait(&s.r.lm, "the interruption", |r| r.iter().any(|x| x.state == DlState::Failed)).await;
    assert!(rows[0].error.as_deref().unwrap().contains("Resume continues from there"), "{:?}", rows[0].error);
    let part = super::download::part_path(&rows[0].dest);
    let kept = std::fs::metadata(&part).unwrap().len();
    assert!(kept > 0 && kept <= 1_000_000, "the part stays: {kept}");
    assert!(!dest(&s.r.lm).exists(), "nothing is in place yet");

    s.r.lm.resume_download(&row.id).unwrap();
    wait(&s.r.lm, "the end", |r| r.is_empty()).await;
    assert_eq!(std::fs::read(dest(&s.r.lm)).unwrap(), s.data, "the file is whole and right");
    assert!(!part.exists());
    let second = s.hub.seen().into_iter().filter(|x| x.path == resolve_path(FILE)).nth(1).unwrap();
    assert_eq!(second.range, Some(format!("bytes={kept}-")), "the second request asked for the rest only");
    let saved = std::fs::read_to_string(s.r.lm.dirs.data.join("models/downloads.json")).unwrap();
    assert!(!saved.contains(FILE), "a finished download leaves the saved list: {saved}");
}

#[tokio::test]
async fn the_end_is_a_notice_and_the_row_was_announced_on_the_way() {
    let mut s = setup(500_000).await;
    s.r.lm.start_download(REPO, FILE).await.unwrap();
    wait(&s.r.lm, "the end", |r| r.is_empty()).await;
    let mut notice = None;
    let mut changed = 0;
    while let Ok(ev) = s.r.events.try_recv() {
        match ev {
            kagent_core::protocol::AgentEvent::Notice { text, level, .. } => notice = Some((level, text)),
            kagent_core::protocol::AgentEvent::ModelDownloadsChanged { .. } => changed += 1,
            _ => {}
        }
    }
    let (level, text) = notice.expect("a notice at the end");
    assert_eq!(level, "info");
    assert!(text.contains(FILE) && text.contains("checksum matches"), "{text}");
    assert!(changed >= 3, "queued, downloading, verifying, gone: {changed}");
}

#[tokio::test]
async fn a_wrong_checksum_is_refused_and_the_file_is_deleted() {
    let mut s = setup(400_000).await;
    let wrong = "0".repeat(64);
    s.hub.json(&format!("/api/models/{REPO}"), 200, info(&[(FILE, &s.data, Some(&wrong))], json!(false)));
    let _ = &mut s;
    s.r.lm.start_download(REPO, FILE).await.unwrap();
    let rows = wait(&s.r.lm, "the verdict", |r| r.iter().any(|x| x.state == DlState::Failed)).await;
    assert!(rows[0].error.as_deref().unwrap().contains("did not match its checksum and was deleted"), "{:?}", rows[0].error);
    assert!(!dest(&s.r.lm).exists() && !super::download::part_path(&rows[0].dest).exists(), "nothing is left of it");
}

#[tokio::test]
async fn not_enough_space_refuses_before_the_first_byte() {
    let mut s = setup(3_000_000).await;
    // 3 000 000 bytes and 10 % need 3.15 MB: 3 MB free is not enough.
    Arc::get_mut(&mut s.r.lm).unwrap().disk = super::Disk::Fixed(Some(3));
    let err = s.r.lm.start_download(REPO, FILE).await.unwrap_err();
    let Refusal::Conflict(why) = err else { panic!("{err:?}") };
    assert!(why.contains("not enough disk space") && why.contains("3 MB are free") && why.contains("4 MB are needed"), "{why}");
    assert_eq!(s.hub.file_requests(), 0, "no byte was asked for");
    assert!(!s.r.lm.models_dir().exists(), "no folder was made");
    assert!(s.r.lm.download_rows().is_empty());
    Arc::get_mut(&mut s.r.lm).unwrap().disk = super::Disk::Fixed(Some(4));
    assert!(s.r.lm.start_download(REPO, FILE).await.is_ok(), "4 MB is enough");
    wait(&s.r.lm, "the end", |r| r.is_empty()).await;
}

#[tokio::test]
async fn a_gated_repository_asks_for_a_token_and_the_token_goes_to_the_hub_only_and_is_never_shown() {
    let s = setup(300_000).await;
    s.hub.json(&format!("/api/models/{REPO}"), 200, info(&[(FILE, &s.data, None)], json!("auto")));
    let err = s.r.lm.start_download(REPO, FILE).await.unwrap_err();
    let Refusal::Conflict(why) = err else { panic!("{err:?}") };
    assert!(why.contains("gated") && why.contains("token"), "{why}");
    assert_eq!(s.hub.file_requests(), 0);

    // With a token the file is asked for at the Hub, which sends it on to a file host: the token stays at the Hub.
    s.r.lm.hub.set_token(TOKEN).await.unwrap();
    let cdn = FakeHub::start().await;
    cdn.file("/cdn/blob", s.data.clone());
    s.hub.file(&resolve_path(FILE), Vec::new());
    s.hub.redirect(&resolve_path(FILE), &format!("{}/cdn/blob", cdn.base()));
    let mut events = s.r.events.resubscribe();
    s.r.lm.start_download(REPO, FILE).await.unwrap();
    wait(&s.r.lm, "the end", |r| r.is_empty()).await;
    let at_hub: Vec<_> = s.hub.seen().into_iter().filter(|x| x.path == resolve_path(FILE)).collect();
    assert_eq!(at_hub[0].authorization.as_deref(), Some(&format!("Bearer {TOKEN}")[..]), "the Hub gets the token");
    assert!(cdn.seen().iter().all(|x| x.authorization.is_none()), "the file host never does: {:?}", cdn.seen());
    assert_eq!(std::fs::read(dest(&s.r.lm)).unwrap(), s.data);

    // It is in no row, no saved file, no event.
    let mut all = serde_json::to_string(&s.r.lm.download_rows()).unwrap();
    all += &std::fs::read_to_string(s.r.lm.dirs.data.join("models/downloads.json")).unwrap();
    while let Ok(ev) = events.try_recv() {
        all += &format!("{ev:?}");
    }
    assert!(!all.contains(TOKEN) && !all.contains("SECRETTOKEN"), "{all}");
}

#[tokio::test]
async fn a_refused_token_is_told_without_the_token() {
    let s = setup(100_000).await;
    s.r.lm.hub.set_token(TOKEN).await.unwrap();
    s.hub.status(&resolve_path(FILE), 403);
    s.r.lm.start_download(REPO, FILE).await.unwrap();
    let rows = wait(&s.r.lm, "the refusal", |r| r.iter().any(|x| x.state == DlState::Failed)).await;
    let why = rows[0].error.clone().unwrap();
    assert!(why.contains("refused the token") && !why.contains("SECRETTOKEN"), "{why}");
    // The info answer 401 without a token says it needs one.
    s.hub.json(&format!("/api/models/{REPO}"), 401, json!({"error": "Invalid credentials"}));
    s.r.lm.hub.clear_token().await.unwrap();
    let err = s.r.lm.hub.repo(REPO).await.unwrap_err();
    assert!(err.to_string().contains("needs a Hugging Face token"), "{err}");
}

#[tokio::test]
async fn a_server_that_ignores_the_range_starts_the_file_again() {
    let s = setup(600_000).await;
    s.hub.break_next_after(200_000);
    let row = s.r.lm.start_download(REPO, FILE).await.unwrap();
    wait(&s.r.lm, "the break", |r| r.iter().any(|x| x.state == DlState::Failed)).await;
    s.hub.ignore_range(true);
    s.r.lm.resume_download(&row.id).unwrap();
    wait(&s.r.lm, "the end", |r| r.is_empty()).await;
    assert_eq!(std::fs::read(dest(&s.r.lm)).unwrap(), s.data, "no doubled bytes");
}

#[tokio::test]
async fn pause_keeps_the_part_and_resume_finishes_and_cancel_deletes_it() {
    let s = setup(2_000_000).await;
    s.hub.slow(true);
    let row = s.r.lm.start_download(REPO, FILE).await.unwrap();
    wait(&s.r.lm, "some bytes", |r| r.first().is_some_and(|x| x.state == DlState::Downloading && x.done_bytes > 0)).await;
    s.r.lm.pause_download(&row.id).unwrap();
    let rows = wait(&s.r.lm, "the pause", |r| r.first().is_some_and(|x| x.state == DlState::Paused)).await;
    let part = super::download::part_path(&rows[0].dest);
    assert!(part.exists() && std::fs::metadata(&part).unwrap().len() < 2_000_000);
    s.r.lm.resume_download(&row.id).unwrap();
    wait(&s.r.lm, "the end", |r| r.is_empty()).await;
    assert_eq!(sha(&std::fs::read(dest(&s.r.lm)).unwrap()), sha(&s.data));

    // Cancel while running deletes the part and the row.
    std::fs::remove_file(dest(&s.r.lm)).unwrap();
    let row = s.r.lm.start_download(REPO, FILE).await.unwrap();
    wait(&s.r.lm, "bytes again", |r| r.first().is_some_and(|x| x.done_bytes > 0)).await;
    s.r.lm.cancel_download(&row.id).unwrap();
    wait(&s.r.lm, "the cancel", |r| r.is_empty()).await;
    assert!(!super::download::part_path(&rows[0].dest).exists() && !dest(&s.r.lm).exists());
    assert!(matches!(s.r.lm.cancel_download(&row.id), Err(Refusal::Missing(_))));
}

#[tokio::test]
async fn at_most_two_come_down_at_once() {
    let mut s = setup(1_500_000).await;
    let (a, b, c) = ("a-Q4_K_M.gguf", "b-Q4_K_M.gguf", "c-Q4_K_M.gguf");
    let data = s.data.clone();
    let files: Vec<(&str, &[u8], Option<&str>)> = vec![(a, &data, None), (b, &data, None), (c, &data, None)];
    s.hub.json(&format!("/api/models/{REPO}"), 200, info(&files, json!(false)));
    for f in [a, b, c] {
        s.hub.file(&resolve_path(f), data.clone());
    }
    s.hub.slow(true);
    for f in [a, b, c] {
        s.r.lm.start_download(REPO, f).await.unwrap();
    }
    let rows = wait(&s.r.lm, "two running", |r| r.iter().filter(|x| x.state == DlState::Downloading).count() == 2).await;
    assert_eq!(rows.iter().filter(|x| x.state == DlState::Queued).count(), 1, "the third waits: {rows:?}");
    wait(&s.r.lm, "all done", |r| r.is_empty()).await;
    let lib = s.r.lm.found();
    assert_eq!(lib.len(), 3);
    let _ = &mut s;
}

#[tokio::test]
async fn a_restart_keeps_the_rows_paused_and_starts_nothing() {
    let s = setup(2_000_000).await;
    s.hub.slow(true);
    s.r.lm.start_download(REPO, FILE).await.unwrap();
    wait(&s.r.lm, "some bytes", |r| r.first().is_some_and(|x| x.done_bytes > 0)).await;
    let saved = std::fs::read_to_string(s.r.lm.dirs.data.join("models/downloads.json")).unwrap();
    // A second daemon over the same folders reads what the first saved.
    let mut again = rig(gpu(12288, 12000), 64000).await;
    {
        let m = Arc::get_mut(&mut again.lm).unwrap();
        m.dirs = s.r.lm.dirs.clone();
        m.hub = Hub::for_test(s.hub.base(), s.r.lm.dirs.config.join("hf.secret"));
    }
    let before = s.hub.file_requests();
    assert!(saved.contains("downloading"));
    again.lm.restore();
    let rows = again.lm.download_rows();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].state, DlState::Paused, "a restart never starts a download by itself");
    assert!(rows[0].done_bytes > 0, "it knows what the part holds");
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(again.lm.download_rows()[0].state, DlState::Paused);
    // The first one is still running against the same file; stop it before the test ends.
    s.r.lm.cancel_download(&rows[0].id).unwrap();
    let _ = before;
}

#[tokio::test]
async fn the_file_name_and_the_repository_are_checked_before_anything() {
    let s = setup(1000).await;
    for (repo, file) in [("../x/y", FILE), ("acme/Tiny-GGUF", "../../evil.gguf"), ("acme/Tiny-GGUF", "model.bin"), ("acme/Tiny-GGUF", ".hidden.gguf"), ("nope", FILE)] {
        let err = s.r.lm.start_download(repo, file).await.unwrap_err();
        assert!(matches!(err, Refusal::Invalid(_)), "{repo} {file}: {err:?}");
    }
    assert!(matches!(s.r.lm.start_download(REPO, "missing.gguf").await.unwrap_err(), Refusal::Missing(_)));
    assert!(s.hub.file_requests() == 0 && !s.r.lm.models_dir().exists());
}

#[tokio::test]
async fn a_split_set_and_a_file_without_a_checksum_are_refused_in_words() {
    let s = setup(1000).await;
    let v = json!({"id": REPO, "siblings": [
        {"rfilename": "Big-Q8_0-00001-of-00002.gguf", "size": 10, "lfs": {"sha256": "aa", "size": 10}},
        {"rfilename": "Big-Q8_0-00002-of-00002.gguf", "size": 10, "lfs": {"sha256": "bb", "size": 10}},
        {"rfilename": "Plain-Q2_K.gguf", "size": 10}]});
    s.hub.json(&format!("/api/models/{REPO}"), 200, v);
    let split = s.r.lm.start_download(REPO, "Big-Q8_0-00001-of-00002.gguf").await.unwrap_err();
    assert!(matches!(&split, Refusal::Invalid(m) if m.contains("split into 2 parts") && m.contains("Add from disk")), "{split:?}");
    let plain = s.r.lm.start_download(REPO, "Plain-Q2_K.gguf").await.unwrap_err();
    assert!(matches!(&plain, Refusal::Conflict(m) if m.contains("no checksum")), "{plain:?}");
}

#[tokio::test]
async fn a_redirect_to_a_host_that_is_not_the_hubs_stops_the_download_and_names_the_host() {
    let s = setup(1000).await;
    s.hub.redirect(&resolve_path(FILE), "http://evil.example/steal.gguf");
    s.r.lm.start_download(REPO, FILE).await.unwrap();
    let rows = wait(&s.r.lm, "the refusal", |r| r.iter().any(|x| x.state == DlState::Failed)).await;
    let why = rows[0].error.clone().unwrap();
    assert!(why.contains("evil.example") && why.contains("not a Hugging Face host"), "{why}");
}

#[tokio::test]
async fn deleting_a_file_asks_for_its_size_and_stays_inside_the_folder() {
    let s = setup(2 * 1024 * 1024).await;
    s.r.lm.start_download(REPO, FILE).await.unwrap();
    wait(&s.r.lm, "the end", |r| r.is_empty()).await;
    let path = dest(&s.r.lm);
    let p = path.to_str().unwrap();
    assert!(matches!(s.r.lm.delete_file(p, 5).await, Err(Refusal::Conflict(m)) if m.contains("is 2 MB, not 5 MB")));
    assert!(path.exists());
    let outside = tempfile::tempdir().unwrap();
    let foreign = outside.path().join("x.gguf");
    std::fs::write(&foreign, b"x").unwrap();
    assert!(matches!(s.r.lm.delete_file(foreign.to_str().unwrap(), 0).await, Err(Refusal::Invalid(_))), "a file outside the folder is not deleted here");
    assert!(foreign.exists());
    let up = format!("{}/../../x.gguf", s.r.lm.models_dir().display());
    assert!(matches!(s.r.lm.delete_file(&up, 0).await, Err(Refusal::Invalid(_))));
    s.r.lm.delete_file(p, 2).await.unwrap();
    assert!(!path.exists());
    assert!(!s.r.lm.models_dir().join("kagent/hf/acme").exists(), "the folders the download made go too");
    assert!(s.r.lm.models_dir().exists(), "the models folder stays");
}

/// Nothing but the owner's click starts a download: the function is called by its route and nowhere else,
/// no tool of the registry mentions one, and the settings tool cannot reach the folder it writes to.
#[test]
fn no_tool_can_start_a_download() {
    fn walk(dir: &std::path::Path, out: &mut Vec<PathBuf>) {
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            let p = e.path();
            if p.is_dir() {
                walk(&p, out);
            } else if p.extension().is_some_and(|x| x == "rs") {
                out.push(p);
            }
        }
    }
    let mut files = Vec::new();
    walk(&PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src"), &mut files);
    let callers: Vec<String> = files
        .iter()
        .filter(|p| std::fs::read_to_string(p).unwrap().contains("start_download("))
        .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    let mut callers = callers;
    callers.sort();
    assert_eq!(callers, vec!["download_start.rs", "tests_download.rs", "tests_models_folder.rs"], "start_download is the tests' wrapper of start_one");
    let mut ones: Vec<String> = files.iter().filter(|p| std::fs::read_to_string(p).unwrap().contains("start_one(")).map(|p| p.file_name().unwrap().to_string_lossy().into_owned()).collect();
    ones.sort();
    assert_eq!(ones, vec!["download_split.rs", "download_start.rs", "tests_dedupe.rs", "tests_download.rs"], "start_one is the route's (through start_install), and the module's own");
    let mut installs: Vec<String> = files.iter().filter(|p| std::fs::read_to_string(p).unwrap().contains("start_install(")).map(|p| p.file_name().unwrap().to_string_lossy().into_owned()).collect();
    installs.sort();
    assert_eq!(installs, vec!["download_http.rs", "download_split.rs", "tests_download.rs", "tests_guards.rs", "tests_install.rs", "tests_split.rs"], "a split model starts only from the route (and the tests)");
    let mut removes: Vec<String> = files.iter().filter(|p| std::fs::read_to_string(p).unwrap().contains("remove_catalog(")).map(|p| p.file_name().unwrap().to_string_lossy().into_owned()).collect();
    removes.sort();
    assert_eq!(removes, vec!["catalog_install.rs", "library_http.rs", "tests_download.rs", "tests_guards.rs", "tests_install.rs"], "a llama model is removed only from the owner's route (and the tests)");
    // The tool that talks about local models only reads.
    let tool = super::tool::LocalModelsTool::new(Default::default());
    use kagent_core::tool::Tool as _;
    assert!(tool.contract().read_only);
    let src = std::fs::read_to_string(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src/local_models/tool.rs")).unwrap();
    assert!(!src.contains("download") || src.contains("you cannot download it"), "the tool only says the owner downloads");
}
