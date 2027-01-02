//! Backups with keys (backup.md section 5.1): made-up keys, a made-up keyring and a made-up owner; the real `gpg`.

use std::collections::VecDeque;
use std::path::Path;

use chrono::Utc;

use super::keys::{known_lock, new_lock, offer, Owner, Returned, Ring};
use super::locked::{looks_locked, Lock, Passphrase};
use super::make::{make, Made};
use super::restore::{restore, Restored};
use super::tests::{Home, GO};
use super::*;
use crate::secrets::all::Kept;

const PHRASE: &str = "a made up phrase žš";
const KEYS: [&str; 5] = ["sk-made-up-provider-key", "made-up-secret-file-key", "made-up-gateway-key", "made-up-ring-key-one", "made-up-ring-key-two"];

struct Person {
    typed: VecDeque<String>,
    yes: VecDeque<bool>,
    asked: Vec<String>,
}

impl Person {
    fn new(typed: &[&str], yes: &[bool]) -> Self {
        Self { typed: typed.iter().map(|t| t.to_string()).collect(), yes: yes.iter().copied().collect(), asked: Vec::new() }
    }
}

impl Owner for Person {
    fn hidden(&mut self, prompt: &str) -> Result<Passphrase, String> {
        self.asked.push(prompt.into());
        self.typed.pop_front().map(Passphrase::new).ok_or_else(|| "stopped".into())
    }
    fn yes(&mut self, question: &str) -> Result<bool, String> {
        self.asked.push(question.into());
        self.yes.pop_front().ok_or_else(|| "stopped".into())
    }
}

struct FakeRing(Option<Vec<Kept>>);

impl Ring for FakeRing {
    fn all(&mut self) -> Result<Option<Vec<Kept>>, String> {
        Ok(self.0.clone())
    }
    fn names(&mut self) -> Result<Option<Vec<(String, String)>>, String> {
        Ok(self.0.as_ref().map(|all| all.iter().map(|k| (k.kind.clone(), k.id.clone())).collect()))
    }
    fn now(&mut self, k: &Kept) -> Result<Option<String>, String> {
        Ok(self.0.iter().flatten().find(|o| o.kind == k.kind && o.id == k.id).map(|o| o.value.clone()))
    }
    fn keep(&mut self, k: &Kept) -> Result<(), String> {
        let all = self.0.as_mut().ok_or("none")?;
        all.retain(|o| o.kind != k.kind || o.id != k.id);
        all.push(k.clone());
        Ok(())
    }
}

fn kept(kind: &str, id: &str, value: &str) -> Kept {
    Kept { kind: kind.into(), id: id.into(), label: format!("KAgent {kind}"), value: value.into() }
}

fn ring() -> FakeRing {
    FakeRing(Some(vec![kept("provider", "acme", KEYS[3]), kept("telegram", "bot", KEYS[4])]))
}

fn lock(phrase: &str) -> Lock {
    known_lock(&mut Person::new(&[phrase], &[])).unwrap()
}

fn home() -> Home {
    let h = Home::new();
    h.put("config/token", "the-access-token-of-the-api");
    h.put("config/jira.secret", KEYS[1]);
    h.put("config/gateway/tls.key", KEYS[2]);
    h.put("config/providers.json", &format!("{{\"providers\":{{\"acme\":{{\"apiKey\":\"{}\"}}}}}}", KEYS[0]));
    h.put("data/sessions/s.jsonl", "{}\n");
    h
}

fn sealed(h: &Home, lock: &Lock) -> Made {
    make(&h.paths, h.to(), Utc::now(), Some(lock), &mut ring(), &Stop(&GO)).unwrap()
}

fn back(h: &Home, file: &Path, lock: &Lock, into: &str) -> Result<Restored, String> {
    restore(&h.paths, file, &h.dir.path().join(into), Some(lock), &Stop(&GO))
}

fn verified(file: &Path, lock: Option<&Lock>) -> Result<manifest::Manifest, Vec<String>> {
    check::verify(&mut Source::new(file, lock).map_err(|e| vec![e])?, &Stop(&GO))
}

#[test]
fn the_keys_go_in_encrypted_and_come_back() {
    let h = home();
    let lock = lock(PHRASE);
    let made = sealed(&h, &lock);
    let name = made.file.file_name().unwrap().to_string_lossy().into_owned();
    assert!(name.starts_with("kagent-keys-") && name.ends_with(".tar.gz.gpg") && looks_locked(&made.file), "{name}");
    let raw = std::fs::read(&made.file).unwrap();
    assert!(KEYS.iter().all(|k| !raw.windows(k.len()).any(|w| w == k.as_bytes())));
    let said = report::made(&made);
    assert!(said.contains("encrypted with your passphrase") && !KEYS.iter().any(|k| said.contains(k)) && !said.contains(PHRASE), "{said}");
    assert!(made.manifest.lists.blanked.is_empty());
    assert!(made.manifest.lists.left_out.iter().any(|l| l.path == "config/token"), "a restored KAgent makes its own");

    let r = back(&h, &made.file, &lock, "back").unwrap();
    let read = |p: &str| std::fs::read_to_string(r.into.join(p)).unwrap();
    assert!(read("config/providers.json").contains(KEYS[0]) && read("config/jira.secret") == KEYS[1] && read("config/gateway/tls.key") == KEYS[2]);
    assert!(!r.into.join("config/token").exists() && !r.into.join("keys.json").exists(), "the keyring's part is not on the disk");
    assert_eq!(r.keys.iter().map(|k| k.value.as_str()).collect::<Vec<_>>(), [KEYS[3], KEYS[4]]);
    assert!(report::restored(&r, &h.paths).contains("start in the restored copy too"));
}

#[test]
fn a_wrong_passphrase_and_damage_give_nothing() {
    let h = home();
    let good = lock(PHRASE);
    let file = sealed(&h, &good).file;
    let wrong = lock("another made up phrase");
    let why = back(&h, &file, &wrong, "back").err().unwrap();
    assert!(why.contains("passphrase is wrong"), "{why}");
    assert!(verified(&file, Some(&wrong)).is_err() && verified(&file, None).is_err());
    let bytes = std::fs::read(&file).unwrap();
    let bad = h.dir.path().join("bad.tar.gz.gpg");
    // The last bytes hold gpg's own sum: a change there leaves the whole archive readable, and only gpg's word at the end tells.
    for at in [0, 40, bytes.len() / 2, bytes.len() - 25, bytes.len() - 1] {
        let mut b = bytes.clone();
        b[at] ^= 1;
        std::fs::write(&bad, b).unwrap();
        assert!(verified(&bad, Some(&good)).is_err(), "byte {at}");
        assert!(back(&h, &bad, &good, "back").is_err(), "byte {at}");
    }
    for cut in [0, 10, bytes.len() / 2, bytes.len() - 1] {
        std::fs::write(&bad, &bytes[..cut]).unwrap();
        assert!(back(&h, &bad, &good, "back").is_err(), "cut at {cut}");
    }
    assert!(!h.dir.path().join("back").exists());
    assert!(verified(&file, Some(&good)).is_ok());
}

#[test]
fn a_new_passphrase_is_long_and_typed_twice() {
    let say = |typed: &[&str]| new_lock(&mut Person::new(typed, &[])).err();
    assert!(say(&["short", "short"]).unwrap().contains("fewer than 12"));
    assert!(say(&["žščžščžščžš"]).unwrap().contains("fewer than 12"), "characters are counted, not bytes");
    assert!(say(&[PHRASE, "another made up phrase"]).unwrap().contains("not the same"));
    assert_eq!(say(&[PHRASE]).unwrap(), "stopped");
    assert_eq!(say(&[PHRASE, PHRASE]), None);
    let mut p = Person::new(&[PHRASE, PHRASE], &[]);
    new_lock(&mut p).unwrap();
    assert!(p.asked[0].contains("without it nobody can open the backup"), "said before it is typed");
}

#[test]
fn each_key_goes_back_only_on_a_yes() {
    let keys = [kept("provider", "acme", "from the backup"), kept("telegram", "bot", KEYS[4]), kept("jira", "x", "one"), kept("maps", "y", "two")];
    let mut now = ring();
    let mut p = Person::new(&[], &[true, false]);
    let r = offer(&keys, &mut now, &mut p);
    assert_eq!(r, Returned { put: vec!["provider key \"acme\"".into()], left: vec!["jira key \"x\"".into(), "maps key \"y\"".into()], same: 1, failed: vec![], nowhere: false });
    assert_eq!(now.now(&keys[0]).unwrap().as_deref(), Some("from the backup"));
    assert_eq!(now.now(&keys[2]).unwrap(), None);
    assert!(p.asked[0].contains("Replace it") && !p.asked.iter().any(|a| a.contains("from the backup")), "{:?}", p.asked);
    let r = offer(&keys, &mut FakeRing(None), &mut Person::new(&[], &[]));
    assert!(r.nowhere && r.left.len() == 4);
}

#[test]
fn no_keyring_is_said_and_the_file_keys_still_go_in() {
    let h = home();
    let lock = lock(PHRASE);
    let made = make(&h.paths, h.to(), Utc::now(), Some(&lock), &mut FakeRing(None), &Stop(&GO)).unwrap();
    assert!(made.manifest.lists.unreadable.iter().any(|l| l.path == "keys.json"));
    assert!(made.manifest.files.iter().any(|f| f.path == "config/jira.secret"));
}

/// While it is made nothing with a key stands in the backup folder in plain, and the passphrase is in no argument and no variable of `gpg`.
#[test]
fn nothing_is_in_plain_on_the_way() {
    let h = home();
    // Large and random enough to be written for a while.
    let big: String = (0..3_000_000u64).map(|i| char::from(33 + (i.wrapping_mul(6364136223846793005) >> 57) as u8 % 90)).collect();
    h.put("data/sessions/big.txt", &big);
    let l = lock(PHRASE);
    let done = std::sync::atomic::AtomicBool::new(false);
    let (looks, gpgs) = std::thread::scope(|s| {
        let watch = s.spawn(|| {
            let (mut looks, mut gpgs) = (0, 0);
            while !done.load(Ordering::Relaxed) {
                let mut all = vec![h.to()];
                while let Some(d) = all.pop() {
                    for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
                        if e.path().is_dir() {
                            all.push(e.path());
                        } else if let Ok(b) = std::fs::read(e.path()) {
                            looks += 1;
                            assert!(!KEYS.iter().any(|k| b.windows(k.len()).any(|w| w == k.as_bytes())), "{}", e.path().display());
                        }
                    }
                }
                for p in std::fs::read_dir("/proc").unwrap().flatten() {
                    let read = |n: &str| std::fs::read(p.path().join(n)).unwrap_or_default();
                    let line = String::from_utf8_lossy(&read("cmdline")).into_owned();
                    if read("comm") == b"gpg\n" && line.contains("--symmetric") && line.contains("kagent-gpg-") {
                        gpgs += 1;
                        assert!(!line.contains(PHRASE) && !String::from_utf8_lossy(&read("environ")).contains(PHRASE));
                    }
                }
            }
            (looks, gpgs)
        });
        for _ in 0..5 {
            sealed(&h, &l);
        }
        done.store(true, Ordering::Relaxed);
        watch.join().unwrap()
    });
    assert!(looks > 0 && gpgs > 0, "the watcher saw it: {looks} files, {gpgs} times gpg");
}

#[test]
fn both_kinds_are_tidied_apart() {
    let h = home();
    let l = lock(PHRASE);
    let locked = std::fs::read(sealed(&h, &l).file).unwrap();
    for d in 1..=12 {
        std::fs::write(h.to().join(format!("kagent-keys-202001{d:02}T000000Z.tar.gz.gpg")), &locked).unwrap();
    }
    std::fs::write(h.to().join("kagent-keys-20200120T000000Z.tar.gz.gpg"), "not from gpg").unwrap();
    let count = |end: &str| std::fs::read_dir(h.to()).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().ends_with(end)).count();
    let before = count(".gpg");
    assert!(h.make().unwrap().removed.is_empty(), "a plain one removes none with keys");
    assert_eq!(count(".gpg"), before);
    let made = sealed(&h, &l);
    assert!(!made.removed.is_empty() && made.file.exists() && h.to().join("kagent-keys-20200120T000000Z.tar.gz.gpg").exists());
    assert_eq!(count(".tar.gz"), 1, "the plain one stays");
}

/// A keyring that gives names and would fail the test if a value were asked of it.
struct NamesOnly;

impl Ring for NamesOnly {
    fn all(&mut self) -> Result<Option<Vec<Kept>>, String> {
        panic!("a backup without keys read the values of the keyring")
    }
    fn names(&mut self) -> Result<Option<Vec<(String, String)>>, String> {
        ring().names()
    }
    fn now(&mut self, _: &Kept) -> Result<Option<String>, String> {
        panic!("a backup without keys read a value of the keyring")
    }
    fn keep(&mut self, _: &Kept) -> Result<(), String> {
        panic!("a backup without keys wrote to the keyring")
    }
}

#[test]
fn a_backup_without_keys_names_the_keyrings_entries_for_the_restore() {
    let h = home();
    let made = make(&h.paths, h.to(), Utc::now(), None, &mut NamesOnly, &Stop(&GO)).unwrap();
    let names = ["provider key \"acme\"", "telegram key \"bot\""];
    assert_eq!(made.manifest.lists.keyring, names);
    for (name, bytes) in super::tests::unpacked(&made.file) {
        assert!(!KEYS.iter().any(|k| bytes.windows(k.len()).any(|w| w == k.as_bytes())), "a key in {name}");
    }
    let said = report::made(&made);
    assert!(names.iter().all(|n| said.contains(n)) && said.contains("entered again") && !KEYS.iter().any(|k| said.contains(k)), "{said}");
    let r = restore(&h.paths, &made.file, &h.dir.path().join("back"), None, &Stop(&GO)).unwrap();
    assert!(r.keys.is_empty());
    let said = report::restored(&r, &h.paths);
    assert!(names.iter().all(|n| said.contains(n)) && said.contains("to be entered again") && said.contains("config/jira.secret") && !KEYS.iter().any(|k| said.contains(k)), "{said}");
    // No keyring: the sentence without names, as before.
    let none = make(&h.paths, h.to(), Utc::now(), None, &mut FakeRing(None), &Stop(&GO)).unwrap();
    assert!(none.manifest.lists.keyring.is_empty() && report::made(&none).contains("After a restore the keys are entered again."));
    // With keys the entries themselves are in it, so no list of names.
    assert!(sealed(&h, &lock(PHRASE)).manifest.lists.keyring.is_empty());
}

/// A record of keys that KAgent set aside as unreadable is a key still: out of a plain backup (`tests.rs`), in one with keys, and back.
#[test]
fn a_set_aside_record_of_keys_goes_into_a_backup_with_keys_and_comes_back() {
    let h = home();
    for aside in ["gateway-key.damaged", "agent-tokens.damaged", "capture-keys.json.damaged-20261103T080000.000000Z"] {
        h.put(&format!("config/{aside}"), KEYS[1]);
    }
    let lock = lock(PHRASE);
    let made = sealed(&h, &lock);
    let names: Vec<&str> = made.manifest.files.iter().map(|f| f.path.as_str()).filter(|p| p.contains("damaged")).collect();
    assert_eq!(names, ["config/agent-tokens.damaged", "config/capture-keys.json.damaged-20261103T080000.000000Z", "config/gateway-key.damaged"]);
    assert!(!made.manifest.lists.left_out.iter().any(|l| l.path.contains("damaged")));
    let raw = std::fs::read(&made.file).unwrap();
    assert!(!raw.windows(KEYS[1].len()).any(|w| w == KEYS[1].as_bytes()), "encrypted");
    let r = back(&h, &made.file, &lock, "back-aside").unwrap();
    assert_eq!(std::fs::read_to_string(r.into.join("config/gateway-key.damaged")).unwrap(), KEYS[1]);
    // Without keys none of them is in it.
    let plain = h.make().unwrap();
    assert!(!plain.manifest.files.iter().any(|f| f.path.contains("damaged")));
    assert_eq!(plain.manifest.lists.left_out.iter().filter(|l| l.path.contains("damaged")).count(), 3);
}

#[test]
fn a_keyring_that_connects_and_then_says_nothing_ends_with_an_error() {
    let never = std::future::pending::<anyhow::Result<()>>();
    let said = Desktop::run_within(std::time::Duration::from_millis(50), never).unwrap_err();
    assert!(said.contains("gave no answer"), "{said}");
    assert_eq!(Desktop::run_within(std::time::Duration::from_secs(5), async { Ok(7) }), Ok(7));
    let failed = Desktop::run_within(std::time::Duration::from_secs(5), async { anyhow::bail!("locked") as anyhow::Result<()> }).unwrap_err();
    assert!(failed.contains("locked"), "{failed}");
}

/// The wiring: each of the four calls of the desktop keyring goes through the one that has the limit.
#[test]
fn every_call_of_the_desktop_keyring_has_the_limit() {
    let code = include_str!("keys.rs");
    let ring = code.split("impl Ring for Desktop {").nth(1).unwrap().split("\n}\n").next().unwrap();
    assert_eq!((ring.matches("Self::run(all::").count(), ring.matches("fn ").count()), (4, 4), "{ring}");
    assert!(code.contains("Self::run_within(RING_WAIT, work)") && code.contains("const RING_WAIT: std::time::Duration = std::time::Duration::from_secs(120);"));
}
