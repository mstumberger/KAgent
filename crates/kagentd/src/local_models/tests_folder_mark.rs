//! The pin's mark at the daemon, the default made once, a setting that does not read and the Disk page's folder (models-folder.md
//! sections 2 and 6, fix round S1, S11, S12, S13): temporary folders only.

use std::sync::Arc;

use kagent_core::models_folder::marker::MARKER;
use kagent_core::models_folder::Pin;
use serde_json::json;

use super::tests::rig;

#[tokio::test]
async fn the_mark_is_written_at_the_first_write_and_a_remount_with_it_stays_ready() {
    let r = rig(None, 8000).await;
    let dir = r._dir.path().join("disk/models");
    std::fs::create_dir_all(&dir).unwrap();
    r.settings.write().unwrap().extra.insert("models".into(), json!({"dir": dir}));
    // A look pins the folder by its numbers and makes nothing in it.
    r.lm.models_root().unwrap();
    assert_eq!(Pin::load(&r.lm.pin_file()).unwrap().marker, None);
    assert!(!dir.join("kagent").exists(), "a look writes nothing");
    // The first write marks it.
    r.lm.models_root_to_write().unwrap();
    let mark = Pin::load(&r.lm.pin_file()).unwrap().marker.expect("marked at the first write");
    assert_eq!(std::fs::read_to_string(dir.join("kagent").join(MARKER)).unwrap().trim(), mark);
    // The disk mounted again with another device number (here: another inode at the path) and the same mark: ready, no re-pin.
    let away = r._dir.path().join("disk/away");
    std::fs::rename(&dir, &away).unwrap();
    std::fs::create_dir_all(dir.join("kagent")).unwrap();
    std::fs::copy(away.join("kagent").join(MARKER), dir.join("kagent").join(MARKER)).unwrap();
    assert!(r.lm.models_root().is_ok());
    // Another disk at the path: changed, also for a write, and nothing is written into it.
    std::fs::remove_file(dir.join("kagent").join(MARKER)).unwrap();
    assert_eq!(r.lm.models_root_to_write().unwrap_err().state(), "changed");
    assert!(!dir.join("kagent").join(MARKER).exists(), "another disk is never marked by a write");
    // The owner's re-pin takes the folder that is there, and marks it.
    Arc::clone(&r.lm).repin_folder().await.unwrap();
    let again = Pin::load(&r.lm.pin_file()).unwrap().marker.expect("the re-pin marks the folder");
    assert_ne!(again, mark);
    assert!(r.lm.models_root().is_ok());
}

#[tokio::test]
async fn the_default_folder_is_made_at_its_first_use_only() {
    let r = rig(None, 8000).await;
    let dir = r.lm.models_dir();
    assert!(!dir.exists());
    r.lm.models_root_to_write().unwrap();
    assert!(dir.is_dir(), "made at the very first use");
    // Removed by hand (or the home not mounted): missing, never made again and pinned anew.
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!(r.lm.models_root_to_write().unwrap_err().state(), "missing");
    assert!(r.lm.models_root_to_queue().is_err(), "nothing is queued for it either");
    assert!(!dir.exists());
}

#[tokio::test]
async fn a_models_setting_that_does_not_read_is_unsafe_and_never_the_default() {
    let r = rig(None, 8000).await;
    r.settings.write().unwrap().extra.insert("models".into(), json!({"dir": "/x", "noSuchField": true}));
    let e = r.lm.models_root_to_write().unwrap_err();
    assert_eq!(e.state(), "unsafe");
    assert!(e.to_string().contains("the setting models does not read"), "{e}");
    assert!(r.lm.models_root_to_queue().is_err());
    assert!(!r.lm.models_dir().exists() && !std::path::Path::new("/x").join("kagent").exists(), "nothing was made");
    // The owner's repin does not take the default folder either: it refuses with the settings error, and pins and makes nothing.
    let e = Arc::clone(&r.lm).repin_folder().await.unwrap_err();
    assert!(matches!(&e, crate::local_models::pull::Refusal::Conflict(m) if m.contains("the setting models does not read")), "{e:?}");
    assert!(!r.lm.models_dir().exists() && !r.lm.pin_file().exists(), "nothing was pinned or made");
}

#[tokio::test]
async fn the_disk_page_lists_the_pinned_folder_only() {
    let r = rig(None, 8000).await;
    let dir = r._dir.path().join("disk/models");
    std::fs::create_dir_all(&dir).unwrap();
    r.settings.write().unwrap().extra.insert("models".into(), json!({"dir": dir}));
    r.lm.models_root_to_write().unwrap();
    let weak = Arc::downgrade(&r.lm);
    assert_eq!(crate::disk_cleanup_api::pinned_dir(&weak), dir);
    std::fs::rename(&dir, r._dir.path().join("disk/away")).unwrap();
    std::fs::create_dir_all(dir.join("kagent/hf")).unwrap();
    assert_eq!(crate::disk_cleanup_api::pinned_dir(&weak), std::path::PathBuf::new(), "another folder at the path lists nothing");
}
