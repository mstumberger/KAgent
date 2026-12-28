//! Identity in run text (workflows.md section 33.4). The values are made up.

use serde_json::json;

use super::super::identity::{without_account, Identity};
use super::super::scrub::Scrubber;

fn scrubber() -> Scrubber {
    let identity = Identity { host: Some("quartz-box".into()), login: Some("dana".into()), git: vec!["Dana Example".into(), "dana@corp.test".into()] };
    Scrubber::new(None, Vec::new()).with_identity(identity)
}

#[test]
fn the_host_the_git_identity_and_the_logins_forms_are_removed() {
    let text = "on Quartz-Box by Dana Example <dana@corp.test>; ssh dana@build01; ~/.claude/projects/-home-dana-app; x?p=%2Fhome%2Fdana%2Fa\n\
                -rw-r--r-- 1 dana dana 12 Jan 1 a.txt\nthe dana word stays";
    let out = String::from_utf8(scrubber().text(text).bytes().to_vec()).unwrap();
    for gone in ["uartz", "Dana Example", "corp.test", "dana@", "-home-dana", "Fdana", "1 dana", "dana 12"] {
        assert!(!out.contains(gone), "{gone}: {out}");
    }
    assert!(out.contains("the dana word stays") && out.contains("a.txt"), "{out}");
    let json = String::from_utf8(scrubber().json(json!({"tail": text, "quartz-box": 1})).unwrap().bytes().to_vec()).unwrap();
    assert!(!json.contains("uartz") && !json.contains("Dana Example"), "{json}");
}

#[test]
fn the_account_of_a_push_address_is_replaced() {
    assert_eq!(without_account("https://github.com/dana/app.git"), "https://github.com/[removed]/app.git");
    assert_eq!(without_account("ssh://git@example.test/dana/app.git"), "ssh://[removed]@example.test/[removed]/app.git");
    assert_eq!(without_account("git@example.test:dana/app.git"), "[removed]@example.test:[removed]/app.git");
}

#[test]
fn the_projects_git_identity_is_read_and_one_that_is_not_set_is_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let git = |args: &[&str]| assert!(std::process::Command::new("git").arg("-C").arg(dir.path()).args(args).status().unwrap().success(), "{args:?}");
    git(&["init", "-q"]);
    git(&["config", "user.name", "Zed Planted"]);
    let identity = Identity::read(dir.path());
    assert!(identity.git.iter().any(|v| v == "Zed Planted"), "{:?}", identity.git);
    assert!(identity.git.iter().all(|v| !v.is_empty()));
}
