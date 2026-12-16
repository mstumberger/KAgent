//! A PDF with a password (ocr.md section 12.10), with a stand-in `lit` that refuses the locked file and a stand-in unlock helper that
//! takes the password on standard input: the owner's card, three tries, the channels where it is not asked, and a search of every
//! output (the answer, every event, every command line and environment, every file left) for the password.

use std::path::Path;

use kagent_core::protocol::AgentEvent;
use kagent_core::session::SessionOrigin;
use serde_json::{json, Value};
use tokio::sync::broadcast;

use super::run::{tests::script, Program, CAP, TIMEOUT};
use super::settings::Engine;
use super::tests_pdf::{rig, Rig};
use super::tool::pdf::{IN_THE_WINDOW, NOT_GIVEN, WRONG_THRICE};

const GOOD: &str = "pass-123 Zg!";
const WRONG: &str = "wrong-pw-1";
/// `sha256sum` of `GOOD`, so that no file of the rig holds the password itself.
fn good_sum() -> String {
    use sha2::Digest;
    format!("{:x}", sha2::Sha256::digest(GOOD.as_bytes()))
}

/// The stand-ins: `lit` reads only a copy the helper wrote (`open-*.pdf`); the helper logs its arguments and environment, compares
/// the sum of what it read on standard input, and copies the file.
fn stand_ins(r: &Rig) {
    let d = r.tools();
    let d = d.display();
    script(&r.tools(), "lit", &format!(
        "echo \"$*\" >> {d}/calls.log\n/usr/bin/env >> {d}/env.log\ncase \"$*\" in *open-*) cat {d}/out.json;; *) echo 'Error: Pdf(PasswordRequired)' >&2; exit 1;; esac"));
    script(&r.tools(), "unlock", &format!(
        "echo \"$*\" >> {d}/unlock.log\n/usr/bin/env >> {d}/env.log\nsum=$(/usr/bin/sha256sum | /usr/bin/cut -d' ' -f1)\n\
         if [ \"$sum\" = \"{}\" ]; then /bin/cp \"$3\" \"$4\"; exit 0; fi\necho 'wrong password' >&2; exit 10", good_sum()));
}

fn events(r: &Rig) -> broadcast::Receiver<AgentEvent> {
    let (tx, rx) = broadcast::channel(64);
    r.cell.get().unwrap().ocr.passwords.connect(tx);
    rx
}

/// Answers each card that is asked with the next of `answers` (a password, or `None` to cancel); every event seen, as JSON.
fn owner(r: &Rig, mut rx: broadcast::Receiver<AgentEvent>, answers: Vec<Option<&'static str>>) -> tokio::task::JoinHandle<Vec<String>> {
    let deps = r.cell.clone();
    tokio::spawn(async move {
        let (mut seen, mut answers) = (Vec::new(), answers.into_iter());
        while let Ok(Ok(ev)) = tokio::time::timeout(std::time::Duration::from_secs(3), rx.recv()).await {
            seen.push(serde_json::to_string(&ev).unwrap());
            if let AgentEvent::DocumentPassword { id, state, .. } = &ev {
                if state == "asked" {
                    let body = match answers.next().flatten() {
                        Some(p) => json!({"password": p}).to_string(),
                        None => json!({"cancel": true}).to_string(),
                    };
                    deps.get().unwrap().ocr.passwords.answer(id, body.as_bytes()).unwrap();
                }
            }
        }
        seen
    })
}

/// Every file under `dir`, read as text where it can be.
fn every_file(dir: &Path, out: &mut Vec<(String, String)>) {
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        let p = e.path();
        if p.is_dir() {
            every_file(&p, out);
        } else {
            out.push((p.display().to_string(), String::from_utf8_lossy(&std::fs::read(&p).unwrap_or_default()).into_owned()));
        }
    }
}

fn lines(r: &Rig, name: &str) -> Vec<String> {
    std::fs::read_to_string(r.tools().join(name)).map(|s| s.lines().map(str::to_string).collect()).unwrap_or_default()
}

#[tokio::test]
async fn the_owner_types_the_password_on_a_card_and_it_appears_in_no_output() {
    let r = rig(true, false, Engine::Auto).await;
    stand_ins(&r);
    let f = r.file("locked.pdf", &super::pdf_fixture::stub());
    let side = owner(&r, events(&r), vec![Some(WRONG), Some(GOOD)]);
    let out = r.run(json!({"image": {"file": f}})).await;
    let seen = side.await.unwrap();
    assert!(!out.is_error && out.content.contains("--- page 1 ---"), "{}", out.content);
    // Two cards, the second a second try; each opened and closed.
    let cards: Vec<Value> = seen.iter().map(|s| serde_json::from_str(s).unwrap()).collect();
    let asked: Vec<(u64, &str)> = cards.iter().filter(|c| c["state"] == "asked").map(|c| (c["attempt"].as_u64().unwrap(), c["name"].as_str().unwrap())).collect();
    assert_eq!(asked, [(1, "locked.pdf"), (2, "locked.pdf")]);
    assert!(cards.iter().all(|c| c["type"] == "documentPassword" && c["sessionId"] == r.session.as_str() && c["tries"] == 3));
    assert_eq!(lines(&r, "unlock.log").len(), 2, "one helper run per password");
    // Nowhere: the answer, the events, every command line, every environment, every file left in the rig (sessions, the ocr folder).
    let mut files = Vec::new();
    every_file(r.dir.path(), &mut files);
    for secret in [GOOD, WRONG] {
        assert!(!out.content.contains(secret) && !format!("{out:?}").contains(secret));
        for s in &seen {
            assert!(!s.contains(secret), "an event holds it: {s}");
        }
        for (path, text) in &files {
            assert!(!text.contains(secret), "{path} holds it");
        }
    }
    assert!(lines(&r, "unlock.log").iter().all(|l| l.starts_with("pdf-unlock ") && l.contains("libpdfium.so")), "{:?}", lines(&r, "unlock.log"));
    // The copy without the password is gone.
    assert!(files.iter().all(|(p, _)| !p.contains("/open-") && !p.contains("/locked-")), "{files:?}");
}

#[tokio::test]
async fn three_wrong_passwords_or_a_cancelled_card_end_the_call_with_one_sentence() {
    let r = rig(true, false, Engine::Auto).await;
    stand_ins(&r);
    let f = r.file("locked.pdf", &super::pdf_fixture::stub());
    let side = owner(&r, events(&r), vec![Some(WRONG), Some("w2"), Some("w3"), Some(GOOD)]);
    let out = r.run(json!({"image": {"file": f}})).await;
    let seen = side.await.unwrap();
    assert!(out.is_error && out.content.contains(WRONG_THRICE.trim_end_matches('.')), "{}", out.content);
    assert_eq!(seen.iter().filter(|s| s.contains("\"asked\"")).count(), 3, "no fourth card");
    assert_eq!(lines(&r, "unlock.log").len(), 3);
    // Cancelled.
    let r = rig(true, false, Engine::Auto).await;
    stand_ins(&r);
    let f = r.file("locked.pdf", &super::pdf_fixture::stub());
    let side = owner(&r, events(&r), vec![None]);
    let out = r.run(json!({"image": {"file": f}})).await;
    side.await.unwrap();
    assert!(out.content.contains(NOT_GIVEN.trim_end_matches('.')), "{}", out.content);
    assert!(lines(&r, "unlock.log").is_empty());
}

#[tokio::test]
async fn from_telegram_voice_or_a_subagent_there_is_no_card_only_open_it_in_the_window() {
    let r = rig(true, false, Engine::Auto).await;
    stand_ins(&r);
    let f = r.file("locked.pdf", &super::pdf_fixture::stub());
    let mut rx = events(&r);
    let parent = r.session.clone();
    for (origin, parent) in [(SessionOrigin::Telegram, None), (SessionOrigin::Voice, None), (SessionOrigin::Task, None), (SessionOrigin::Subagent, Some(parent))] {
        let s = r.sessions.create_with("t", origin, parent).await.unwrap().id;
        let out = r.run_in(&s, json!({"image": {"file": f}})).await;
        assert!(out.content.contains(IN_THE_WINDOW.trim_end_matches('.')), "{origin:?}: {}", out.content);
    }
    assert!(rx.try_recv().is_err(), "no card was shown");
    assert!(lines(&r, "unlock.log").is_empty());
}

#[tokio::test]
async fn the_unlock_helper_gets_the_password_on_standard_input_only() {
    let dir = tempfile::tempdir().unwrap();
    let p = script(dir.path(), "echo.sh", "echo \"args:$*\"; /usr/bin/env; echo; /bin/cat");
    let out = String::from_utf8(Program::new(&p).arg("x").run_with_input(GOOD.as_bytes(), TIMEOUT, CAP).await.unwrap()).unwrap();
    let (head, stdin) = out.rsplit_once('\n').unwrap();
    assert_eq!(stdin, GOOD);
    assert!(!head.contains(GOOD), "{head}");
}

/// The real helper code with the real `libpdfium.so` and `lit` of `~/.cache/kagent-ocr-bench` (`KAGENT_IT_OCR=1`): a PDF that
/// LibreOffice encrypts in the test (its own profile in the temporary folder) is refused with a wrong password, unlocked with the right
/// one into a 0600 copy, and read by `lit`.
#[tokio::test]
async fn real_a_pdf_encrypted_by_libreoffice_is_unlocked_and_read() {
    if std::env::var("KAGENT_IT_OCR").as_deref() != Ok("1") {
        eprintln!("skipped: set KAGENT_IT_OCR=1 to run the real unlock helper and lit");
        return;
    }
    use std::os::unix::fs::PermissionsExt;
    let cache = std::path::PathBuf::from(std::env::var("HOME").unwrap()).join(".cache/kagent-ocr-bench");
    let lib = cache.join("lit/lit-linux-x64/libpdfium.so");
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("note.txt"), "Quarterly figures of the orchard: 42 crates of apples.\n").unwrap();
    let filter = format!("pdf:writer_pdf_Export:{{\"EncryptFile\":{{\"type\":\"boolean\",\"value\":\"true\"}},\"DocumentOpenPassword\":{{\"type\":\"string\",\"value\":\"{GOOD}\"}}}}");
    let status = std::process::Command::new("soffice")
        .arg(format!("-env:UserInstallation=file://{}/profile", dir.path().display()))
        .args(["--headless", "--convert-to", &filter, "--outdir"])
        .arg(dir.path())
        .arg(dir.path().join("note.txt"))
        // LibreOffice prints the filter, password included: not into the test's output.
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .unwrap();
    assert!(status.success());
    let locked = dir.path().join("note.pdf");
    let (lib_s, in_s) = (lib.display().to_string(), locked.display().to_string());
    let wrong_out = dir.path().join("wrong.pdf").display().to_string();
    assert_eq!(super::unlock::unlock(&lib_s, &in_s, &wrong_out, &mut WRONG.as_bytes().to_vec()), super::unlock::WRONG);
    assert!(!std::path::Path::new(&wrong_out).exists());
    let open = dir.path().join("open.pdf");
    assert_eq!(super::unlock::unlock(&lib_s, &in_s, &open.display().to_string(), &mut GOOD.as_bytes().to_vec()), 0);
    assert_eq!(std::fs::metadata(&open).unwrap().permissions().mode() & 0o777, 0o600);
    let mut loc = super::locations::Locations::under(&dir.path().join("ocr"));
    loc.lit = cache.join("lit/lit-linux-x64/lit");
    loc.models = cache.join("liteparse-models");
    loc.fake = true;
    let ocr = super::Ocr::with_locations(loc, std::sync::Arc::new(std::sync::RwLock::new(crate::settings::Settings::defaults())));
    let locked_read = ocr.read_pdf(&locked, &[1], false).await;
    assert!(locked_read.as_ref().is_err_and(super::pdf::needs_password), "lit refuses the locked file: {:?}", locked_read.err());
    let read = ocr.read_pdf(&open, &[1], false).await.unwrap();
    assert!(read.pages[0].page.text.contains("42 crates of apples"), "{}", read.pages[0].page.text);
}

/// A live voice turn (its calls run unscoped, routes.md 12.11) gets no card: "open it in the window" (ocr.md section 12.10).
#[tokio::test]
async fn a_live_voice_call_gets_no_card_only_open_it_in_the_window() {
    let r = rig(true, false, Engine::Auto).await;
    stand_ins(&r);
    let f = r.file("locked.pdf", &super::pdf_fixture::stub());
    let mut rx = events(&r);
    let out = kagent_core::content_rule::UNSCOPED.scope(true, r.run(json!({"image": {"file": f}}))).await;
    assert!(out.content.contains(IN_THE_WINDOW.trim_end_matches('.')), "{}", out.content);
    assert!(rx.try_recv().is_err(), "no card was shown");
}

#[derive(Clone, Default)]
struct Capture(std::sync::Arc<std::sync::Mutex<Vec<u8>>>);

impl std::io::Write for Capture {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(b);
        Ok(b.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for Capture {
    type Writer = Capture;
    fn make_writer(&'a self) -> Capture {
        self.clone()
    }
}

/// The daemon's log during a call with a wrong and a right password holds neither (the capture of `net/guard/tests_actions.rs`).
#[tokio::test]
async fn the_log_of_a_password_call_holds_no_password() {
    let logs = Capture::default();
    let sub = tracing_subscriber::fmt().with_writer(logs.clone()).with_max_level(tracing::Level::TRACE).with_ansi(false).finish();
    let _guard = tracing::subscriber::set_default(sub);
    // A second subscriber, kept to the end, so that a line another test's thread reached first is asked again (see tests_actions.rs).
    let _second = tracing::Dispatch::new(tracing_subscriber::registry());
    tracing::callsite::rebuild_interest_cache();
    let r = rig(true, false, Engine::Auto).await;
    stand_ins(&r);
    let f = r.file("locked.pdf", &super::pdf_fixture::stub());
    let side = owner(&r, events(&r), vec![Some(WRONG), Some(GOOD)]);
    let out = r.run(json!({"image": {"file": f}})).await;
    side.await.unwrap();
    assert!(!out.is_error, "{}", out.content);
    let logged = String::from_utf8(logs.0.lock().unwrap().clone()).unwrap();
    assert!(logged.contains("read_text: the PDF needs its password"), "the capture works: {logged}");
    assert!(!logged.contains(GOOD) && !logged.contains(WRONG), "a password is in the log: {logged}");
}

/// What a call left when KAgent stopped in the middle of it goes at the next start; other files stay.
#[test]
fn the_copies_a_stopped_call_left_are_removed_at_the_start() {
    let dir = tempfile::tempdir().unwrap();
    let tmp = dir.path().join("tmp");
    std::fs::create_dir_all(&tmp).unwrap();
    for name in ["open-1a2b.pdf", "locked-3c4d.pdf", "read-5e6f.pdf", "keep.txt"] {
        std::fs::write(tmp.join(name), b"x").unwrap();
    }
    super::unlocking::clean_leftovers(dir.path());
    let mut left: Vec<String> = std::fs::read_dir(&tmp).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    left.sort();
    assert_eq!(left, ["keep.txt"]);
}
