use super::*;

fn old_installation(data: &Path) {
    for p in ["app-profile/Default/Local Storage/leveldb", "app-profile/Default/Cache", "widget-profile/Default/Local Storage/leveldb", "widget-profile/Default/Cache", "widget-profile/Default/Code Cache", "widget-profile/GrShaderCache", "browser-profile/Default", "reader-profile/Default"] {
        std::fs::create_dir_all(data.join(p)).unwrap();
    }
    std::fs::write(data.join("widget-profile/Default/Local Storage/leveldb/000003.log"), "widget state").unwrap();
    std::fs::write(data.join("widget-profile/Default/Cache/data_0"), vec![0u8; 4096]).unwrap();
    std::fs::write(data.join("widget-profile/Default/Preferences"), "{}").unwrap();
    std::fs::write(data.join("app-profile/Default/Local Storage/leveldb/000003.log"), "app state").unwrap();
}

#[test]
fn the_second_profile_is_retired_once_and_nothing_else_is_touched() {
    let d = tempfile::tempdir().unwrap();
    old_installation(d.path());
    let out = migrate(d.path());
    assert_eq!(out, Outcome::Retired { freed_bytes: 4096 });
    assert!(!d.path().join("widget-profile").exists(), "nothing reads it any more");
    let kept = d.path().join(RETIRED);
    assert!(kept.join("Default/Local Storage/leveldb/000003.log").is_file(), "its local storage is not deleted");
    assert!(kept.join("Default/Preferences").is_file());
    assert!(!kept.join("Default/Cache").exists() && !kept.join("Default/Code Cache").exists() && !kept.join("GrShaderCache").exists(), "its caches are gone");
    assert_eq!(std::fs::read_to_string(d.path().join("app-profile/Default/Local Storage/leveldb/000003.log")).unwrap(), "app state", "the app profile is as it was");
    assert!(d.path().join("browser-profile/Default").is_dir() && d.path().join("reader-profile/Default").is_dir(), "the agent's and the reader's browsers are not touched");
    assert_eq!(migrate(d.path()), Outcome::Nothing, "idempotent: the second run does nothing");
    assert!(kept.is_dir());
}

#[test]
fn a_profile_in_use_or_a_failed_step_leaves_the_old_one_in_place() {
    let d = tempfile::tempdir().unwrap();
    old_installation(d.path());
    // A browser of this very process id "has" the widget profile.
    std::os::unix::fs::symlink(format!("host-{}", std::process::id()), d.path().join("widget-profile/SingletonLock")).unwrap();
    assert!(in_use(&d.path().join("widget-profile")));
    assert_eq!(migrate(d.path()), Outcome::InUse);
    assert!(d.path().join("widget-profile/Default/Cache/data_0").is_file(), "left whole");
    std::fs::remove_file(d.path().join("widget-profile/SingletonLock")).unwrap();
    // A stale lock (the process is gone) does not hold it.
    std::os::unix::fs::symlink("host-4000000000", d.path().join("widget-profile/SingletonLock")).unwrap();
    assert!(!in_use(&d.path().join("widget-profile")));
    std::fs::remove_file(d.path().join("widget-profile/SingletonLock")).unwrap();
    // The target exists: the rename is not attempted, everything stays.
    std::fs::create_dir_all(d.path().join(RETIRED)).unwrap();
    assert!(matches!(migrate(d.path()), Outcome::Failed(_)));
    assert!(d.path().join("widget-profile/Default/Cache/data_0").is_file());
}

#[test]
fn an_installation_without_a_second_profile_is_left_alone() {
    let d = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(d.path().join("app-profile")).unwrap();
    assert_eq!(migrate(d.path()), Outcome::Nothing);
    assert_eq!(path(d.path()), d.path().join("app-profile"));
}
