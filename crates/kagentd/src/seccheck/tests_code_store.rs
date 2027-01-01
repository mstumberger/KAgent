//! The store of the code checks (security-checks.md sections 9, 16.2 and 16.5): a damaged fingerprint key, the modes, and files that
//! could not be read this time.

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use super::checks::Outcome;
use super::test_rig::{deps, rig};
use super::tests_code::password;
use super::tests_code_runs::{git, planted, put};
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
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap(); // not a program
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o644)).unwrap();
    super::store::Store::open(&dir).unwrap();
    assert_eq!((mode(&dir), mode(&file)), (0o700, 0o600));
}

#[tokio::test]
async fn a_file_that_could_not_be_read_keeps_its_findings_open() {
    let r = rig();
    let secret = format!("PASSWORD = \"{}\"\n", password());
    let t = planted(&r, "work", &[("a.py", &secret), ("b.py", &secret), ("compose.yml", "privileged: true\n"), ("k.jks", "x\n")]);
    let dir = PathBuf::from(&t.value);
    std::fs::set_permissions(dir.join("k.jks"), std::fs::Permissions::from_mode(0o644)).unwrap();
    let states = || r.sec.store.findings(None, None, r.sec.now()).unwrap().into_iter().map(|f| (f.place.split([':', ' ']).next().unwrap().to_string(), f.severity, f.state, f.caveat.contains("Not read this time"))).collect::<Vec<_>>();
    let of = |name: &str| states().into_iter().filter(|s| s.0 == name).map(|s| (s.2, s.3)).collect::<Vec<_>>();
    let both = || async {
        for check in ["secrets", "files"] {
            assert_eq!(run(&r, &t.id, check).await.unwrap(), Outcome::Ran);
        }
    };
    both().await;
    assert_eq!(of("k.jks").len(), 2, "its name and its mode");
    std::fs::write(dir.join("a.py"), [secret.as_bytes(), b"\0"].concat()).unwrap();
    std::fs::File::options().write(true).open(dir.join("b.py")).unwrap().set_len(2 << 20).unwrap();
    std::fs::write(dir.join("compose.yml"), "privileged: true\n\0").unwrap();
    std::fs::write(dir.join("k.jks"), "x\0").unwrap();
    std::fs::set_permissions(dir.join("k.jks"), std::fs::Permissions::from_mode(0o600)).unwrap();
    for _ in 0..2 {
        both().await;
        for name in ["a.py", "b.py", "compose.yml"] {
            assert_eq!(of(name), [("open".to_string(), true)], "{name}");
        }
        assert!(r.sec.store.findings(None, None, r.sec.now()).unwrap().iter().all(|f| f.caveat.matches("Not read this time").count() <= 1), "said once");
    }
    let mut jks = of("k.jks");
    jks.sort();
    assert_eq!(jks, [("fixed".to_string(), false), ("open".to_string(), false)], "the mode was looked at: it is fixed");
    std::fs::write(dir.join("a.py"), &secret).unwrap();
    git(&dir, "rm", &["-q", "-f", "--", "b.py"]);
    put(&dir, "compose.yml", "privileged: false\n");
    both().await;
    assert_eq!(of("a.py"), [("open".to_string(), false)], "read again");
    assert!(of("b.py")[0].0 == "fixed" && of("compose.yml")[0].0 == "fixed");
}
