//! Security review 2 of local speech, S3 and N5: a transfer that is cancelled or removed while its file is checked finishes nothing, and
//! a second start of the same file cannot begin while the first one still runs. Driven through the public calls (Install, Remove) with
//! the transfer held at `verifying` by the test gate of `LocalModels`; the fake file host on loopback, no network.

use std::sync::Arc;
use std::time::Duration;

use super::tests_install::{files, setup, sha, wait, TINY};
use crate::local_models::download::DlState;

const SIZE: usize = 400_000;

/// Hold every transfer at `verifying` until the test lets it go.
fn gate(s: &super::tests_install::Setup) -> Arc<tokio::sync::Semaphore> {
    let g = Arc::new(tokio::sync::Semaphore::new(0));
    *s._r.lm.verify_gate.lock().unwrap() = Some(g.clone());
    g
}

async fn until(what: &str, f: impl Fn() -> bool) {
    for _ in 0..1000 {
        if f() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    panic!("timeout waiting for {what}");
}

fn verifying(s: &super::tests_install::Setup) -> bool {
    s._r.lm.download_rows().iter().any(|r| r.state == DlState::Verifying)
}

#[tokio::test]
async fn a_second_install_while_the_first_is_checked_cannot_record_a_wrong_fingerprint() {
    let s = setup(|_| {}).await;
    let full = vec![3u8; SIZE];
    s.hub.file(TINY, full.clone());
    let g = gate(&s);
    s.local.install("whisper", "tiny", true).await.unwrap();
    until("the first transfer at verifying", || verifying(&s)).await;
    // The owner cancels the row (the Local models page) and presses Install again at once.
    let id = s._r.lm.download_rows()[0].id.clone();
    s._r.lm.cancel_download(&id).unwrap();
    s.hub.slow(true);
    let again = s.local.install("whisper", "tiny", true).await;
    if again.is_ok() {
        // The old code: a second transfer writes the same part file; let the first one go while the second is half way.
        until("the second transfer under way", || s._r.lm.download_rows().iter().any(|r| r.state == DlState::Downloading && r.done_bytes > 0)).await;
    }
    g.add_permits(1);
    tokio::time::sleep(Duration::from_millis(300)).await;
    g.add_permits(100);
    until("no rows left", || s._r.lm.download_rows().iter().all(|r| r.state == DlState::Failed)).await;
    let url = format!("{}{TINY}", s.hub.base());
    let known = s.local.store.known(&url).unwrap().map(|k| k.sha256);
    assert!(known.is_none() || known.as_deref() == Some(sha(&full).as_str()), "a wrong fingerprint was recorded: {known:?}");
    if s.local.installed("whisper", "tiny") {
        assert_eq!(std::fs::read(s.root.join("whisper/ggml-tiny.bin")).unwrap(), full, "a partial file was taken as installed");
    }
    let e = again.expect_err("a second start of the same file waits for the first to end");
    assert!(format!("{e:?}").contains("is being downloaded"), "{e:?}");
    assert!(files(&s.root).is_empty(), "the cancelled start left nothing: {:?}", files(&s.root));
    // Then Install works and records the right file.
    s.hub.slow(false);
    s.local.install("whisper", "tiny", true).await.unwrap();
    wait(&s.local, "whisper", "tiny", "installed").await;
    assert_eq!(s.local.store.known(&url).unwrap().unwrap().sha256, sha(&full));
}

/// N5: Remove while the file is checked (the moment between the transfer's end and its hook): nothing is recorded, nothing stays.
#[tokio::test]
async fn remove_while_the_file_is_checked_records_nothing() {
    let s = setup(|_| {}).await;
    s.hub.file(TINY, vec![5u8; SIZE]);
    let g = gate(&s);
    s.local.install("whisper", "tiny", true).await.unwrap();
    until("the transfer at verifying", || verifying(&s)).await;
    s.local.remove("whisper", "tiny", false).unwrap();
    g.add_permits(100);
    until("no rows left", || s._r.lm.download_rows().is_empty()).await;
    assert!(!s.local.installed("whisper", "tiny"), "nothing installed");
    assert!(s.local.store.known(&format!("{}{TINY}", s.hub.base())).unwrap().is_none(), "no fingerprint recorded");
    assert!(files(&s.root).is_empty(), "{:?}", files(&s.root));
}
