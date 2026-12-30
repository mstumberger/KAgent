//! The store of the code checks (security-checks.md sections 9 and 16.2): a damaged fingerprint key and the modes.

use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use super::checks::Outcome;
use super::test_rig::{deps, rig};
use super::tests_code::password;
use super::tests_code_runs::planted;
use super::tests_runs::run;
use super::SecCheck;

#[tokio::test]
async fn damaged_key() {
    for damage in ["UPDATE keys SET key=x'00ff'", "UPDATE keys SET key='text'", "UPDATE keys SET key=zeroblob(0)"] {
        let mut r = rig();
        let t = planted(&r, "work", &[("a.py", &format!("PASSWORD = \"{}\"\n", password())), (".env", "x\n")]);
        r.sec.store.conn().execute(damage, []).unwrap();
        r.sec = SecCheck::new(deps(r.dir.path(), &r.net, &r.clock, &r.settings, &r.records)).expect("the daemon starts");
        for check in ["secrets", "secrets-history"] {
            assert_eq!(run(&r, &t.id, check).await.unwrap(), Outcome::Failed("the fingerprint key is damaged".into()), "{check}");
        }
        assert!(r.sec.store.findings(None, None, r.sec.now()).unwrap().is_empty(), "no fingerprint without the key");
        assert_eq!(run(&r, &t.id, "files").await.unwrap(), Outcome::Ran, "the others go on");
    }
}

#[test]
fn an_old_store_gets_its_modes_back() {
    let r = rig();
    let dir = r.sec.store.dir.clone();
    let file = dir.join("seccheck.sqlite");
    let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o644)).unwrap();
    super::store::Store::open(&dir).unwrap();
    assert_eq!((mode(&dir), mode(&file)), (0o700, 0o600));
}
