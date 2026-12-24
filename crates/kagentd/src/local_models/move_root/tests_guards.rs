//! The Move against what runs beside it and what it finds (models-folder.md section 8.1, fix round S3, S5, S7, S9, S10): a nested
//! folder, a download during a Move, a temp name that was there already, an old model row with a data-folder destination.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::json;

use super::journal::temp_of;
use super::run::{polite, Active};
use super::tests::{mrig, old_download, run_move, state_of};
use crate::local_models::download::DlState;
use crate::local_models::pull::Refusal;

async fn until(what: &str, ok: impl Fn() -> bool) {
    for _ in 0..500 {
        if ok() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("timeout: {what}");
}

#[tokio::test]
async fn a_new_folder_nested_with_the_one_in_use_is_refused() {
    let m = mrig().await;
    m.r.lm.models_root_to_write().unwrap();
    let inside = m.root.join("kagent/x");
    std::fs::create_dir_all(&inside).unwrap();
    let e = m.r.lm.check_folder_change(&inside.to_string_lossy()).unwrap_err();
    assert!(matches!(&e, Refusal::Invalid(w) if w.contains("inside the kagent folder")), "{e:?}");
    let above = m.root.parent().unwrap().to_path_buf();
    let e = m.r.lm.check_folder_change(&above.to_string_lossy()).unwrap_err();
    assert!(matches!(&e, Refusal::Invalid(w) if w.contains("holds the models folder in use")), "{e:?}");
    let beside = m.r._dir.path().join("disk2/models");
    std::fs::create_dir_all(&beside).unwrap();
    assert!(m.r.lm.check_folder_change(&beside.to_string_lossy()).is_ok(), "a folder beside it is fine");
}

#[tokio::test]
async fn nothing_writes_a_model_file_while_a_move_runs() {
    let m = mrig().await;
    *m.r.lm.moves.active.lock().unwrap() = Some(Arc::new(Active { id: "move-test".into(), cancel: AtomicBool::new(false), current: Mutex::new(None) }));
    let e = m.r.lm.start_install("au/Repo-GGUF", "q4.gguf").await.unwrap_err();
    assert!(matches!(&e, Refusal::Conflict(w) if w.contains("a Move of the models is going")), "{e:?}");
    let e = m.r.lm.start_install("au/Repo-GGUF", "Big-00001-of-00002.gguf").await.unwrap_err();
    assert!(matches!(&e, Refusal::Conflict(w) if w.contains("a Move of the models is going")), "a split set too: {e:?}");
    // A row that reached the transfer anyway (queued before the Move's slot was set) fails at the transfer, before a byte is written.
    let dest = m.root.join("kagent/speech/whisper/ggml-x.bin");
    m.r.lm.start_url_download("speech", "ggml-x.bin", "http://127.0.0.1:1/x", dest.clone(), 4, &"a".repeat(64)).await.unwrap();
    until("the row to fail", || m.r.lm.download_rows().iter().any(|r| r.state == DlState::Failed)).await;
    let row = m.r.lm.download_rows().into_iter().next().unwrap();
    assert!(row.error.as_deref().is_some_and(|e| e.contains("a Move of the models is going")), "{row:?}");
    assert!(!dest.exists() && !dest.with_extension("bin.part").exists() && !m.root.join("kagent/speech").exists(), "nothing was written");
    *m.r.lm.moves.active.lock().unwrap() = None;
}

#[tokio::test]
async fn a_temp_name_that_was_there_already_is_not_removed() {
    let m = mrig().await;
    m.r.lm.moves.cfg.exdev.store(true, Ordering::SeqCst);
    let old = old_download(&m, "au/Repo-GGUF/q4.gguf", b"GGUF temp");
    let to = m.root.join("kagent/hf/au/Repo-GGUF/q4.gguf");
    std::fs::create_dir_all(to.parent().unwrap()).unwrap();
    let theirs = temp_of(&to);
    std::fs::write(&theirs, b"SOMETHING ELSE").unwrap();
    let run = run_move(&m).await;
    assert_eq!(state_of(&run, &old), "failed", "{run}");
    assert_eq!(std::fs::read(&theirs).unwrap(), b"SOMETHING ELSE", "a name this step did not make stays as it was");
    assert!(old.exists() && !to.exists());
}

#[tokio::test]
async fn an_old_model_row_with_a_data_folder_destination_is_refused_at_the_transfer() {
    let m = mrig().await;
    let dest = m.r.lm.dirs.data.join("speech/whisper/ggml-z.bin");
    m.r.lm.start_url_download("speech", "ggml-z.bin", "http://127.0.0.1:1/z", dest.clone(), 4, &"c".repeat(64)).await.unwrap();
    until("the row to fail", || m.r.lm.download_rows().iter().any(|r| r.state == DlState::Failed)).await;
    let row = m.r.lm.download_rows().into_iter().next().unwrap();
    assert!(row.error.as_deref().is_some_and(|e| e.contains("only files inside the models folder")), "{row:?}");
    assert!(!dest.exists() && !m.r.lm.dirs.data.join("speech/whisper").exists(), "nothing in the data folder");
}

#[tokio::test]
async fn the_polite_thread_returns_the_work_and_a_panic_is_an_error() {
    assert_eq!(polite(|| 6 * 7).await, Ok(42));
    let e = polite(|| -> u8 { panic!("the work broke") }).await;
    assert!(e.is_err());
    assert_eq!(json!(polite(|| std::thread::current().name().map(String::from)).await.unwrap()), json!("kagent-polite"), "a thread of its own");
}

#[tokio::test]
async fn a_download_sees_the_previous_folder_before_the_default_folder_is_made() {
    use super::waiting::IN_OLD_FOLDER;
    let m = mrig().await;
    let own = super::tests::put(&m.root.join("kagent/hf/au/Repo-GGUF/q4.gguf"), b"GGUF prev");
    // The owner went to another folder and back to the default `~/models`, which was never made (or was deleted).
    let other = m.r._dir.path().join("disk2/models");
    std::fs::create_dir_all(&other).unwrap();
    m.r.settings.write().unwrap().extra.insert("models".into(), json!({"dir": other}));
    Arc::clone(&m.r.lm).after_folder_change().await;
    m.r.settings.write().unwrap().extra.remove("models");
    let default = m.r.lm.models_dir();
    assert!(!default.exists() && default.parent().unwrap().is_dir(), "the default folder is not made: {}", default.display());
    let e = Arc::clone(&m.r.lm).start_install("au/Repo-GGUF", "q4.gguf").await.unwrap_err();
    assert!(matches!(&e, Refusal::Conflict(t) if t.contains(IN_OLD_FOLDER) && t.contains(own.to_str().unwrap())), "{e:?}");
    assert!(!default.exists(), "a refused download makes no folder");
    assert!(m.r.lm.download_rows().is_empty());
}

