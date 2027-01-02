//! A made-up home of every class, damage, stops and the tidying (backup.md section 11). Everything lies in a temporary folder.

use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::os::unix::fs::{symlink, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use chrono::{TimeZone, Utc};

use super::folder::Folder;
use super::make::Made;
use super::manifest::{EntryKind, HEAD, MANIFEST};
use super::*;

pub(super) static GO: AtomicBool = AtomicBool::new(false);
static HALT: AtomicBool = AtomicBool::new(true);
const KEY: &str = "sk-made-up-0123456789";

type Entries = Vec<(String, Vec<u8>)>;

pub(super) struct Home {
    pub dir: tempfile::TempDir,
    pub paths: Paths,
}

impl Home {
    pub fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths { config: dir.path().join("config"), data: dir.path().join("data") };
        std::fs::create_dir_all(&paths.config).unwrap();
        std::fs::create_dir_all(&paths.data).unwrap();
        Self { dir, paths }
    }
    pub fn put(&self, rel: &str, text: &str) -> PathBuf {
        let p = self.dir.path().join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, text).unwrap();
        p
    }
    pub fn to(&self) -> PathBuf {
        self.dir.path().join("out")
    }
    pub fn make(&self) -> Result<Made, String> {
        make(&self.paths, self.to(), Utc::now(), None, &mut NoRing, &Stop(&GO))
    }
}

/// A KAgent without a desktop keyring, as one under `KAGENT_HOME` is.
pub(super) struct NoRing;

impl keys::Ring for NoRing {
    fn all(&mut self) -> Result<Option<Vec<crate::secrets::all::Kept>>, String> {
        Ok(None)
    }
    fn names(&mut self) -> Result<Option<Vec<(String, String)>>, String> {
        Ok(None)
    }
    fn now(&mut self, _: &crate::secrets::all::Kept) -> Result<Option<String>, String> {
        Ok(None)
    }
    fn keep(&mut self, _: &crate::secrets::all::Kept) -> Result<(), String> {
        Err("no keyring".into())
    }
}

pub(super) fn verified(file: &Path) -> Result<manifest::Manifest, Vec<String>> {
    check::verify(&mut Source::new(file, None).map_err(|e| vec![e])?, &Stop(&GO))
}

/// The entries of an archive, read by the plain `tar` crate.
pub(super) fn unpacked(file: &Path) -> BTreeMap<String, Vec<u8>> {
    let mut a = tar::Archive::new(flate2::read::GzDecoder::new(std::fs::File::open(file).unwrap()));
    let read = |e: std::io::Result<tar::Entry<_>>| {
        let mut e = e.unwrap();
        let name = String::from_utf8(e.path_bytes().into_owned()).unwrap();
        let mut b = Vec::new();
        e.read_to_end(&mut b).unwrap();
        (name, b)
    };
    a.entries().unwrap().map(read).collect()
}

pub(super) fn names_in(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).filter(|n| n != ".lock").collect();
    v.sort();
    v
}

fn full() -> Home {
    let h = Home::new();
    h.put("config/settings.json", "{}");
    h.put("config/token", KEY);
    h.put("config/new-thing.secret", KEY);
    h.put("config/gateway/tls.key", KEY);
    // Key records that KAgent could not read and moved aside (`remote/devices.rs`, `remote/key.rs`, `capture/keys.rs`, `agent_api/tokens.rs`).
    for aside in ["remote-devices", "gateway-key", "capture-keys", "agent-tokens"] {
        h.put(&format!("config/{aside}.damaged"), KEY);
    }
    h.put("config/providers.json", &format!(r#"[{{"id":"a","apiKey":"{KEY}","credentials":[{{"apiKey":"{KEY}"}}],"headers":{{"X-Api-Key":"{KEY}","X-Team":"blue"}}}}]"#));
    h.put("config/memory/user/me.md", "likes tea");
    h.put("data/sessions/s1.jsonl", "{\"a\":1}\n{\"half");
    h.put("data/logs/x.log", KEY);
    h.put("data/llama/big.gguf", "x");
    h.put("data/newborn/store.json", "{}");
    let db = rusqlite::Connection::open(h.paths.data.join("usage.sqlite")).unwrap();
    db.execute_batch("create table t(x); insert into t values (7);").unwrap();
    let outside = h.put("elsewhere/skill/SKILL.md", "not KAgent's");
    std::fs::create_dir_all(h.paths.config.join("skills")).unwrap();
    symlink(outside.parent().unwrap(), h.paths.config.join("skills/linked")).unwrap();
    h
}

#[test]
fn a_full_home_keeps_the_data_and_none_of_the_keys() {
    let h = full();
    let made = h.make().unwrap();
    let got = unpacked(&made.file);
    let names: Vec<&str> = got.keys().map(String::as_str).collect();
    assert_eq!(names, ["config/memory/user/me.md", "config/providers.json", "config/settings.json", "config/skills/linked", "data/newborn/store.json", "data/sessions/s1.jsonl", "data/usage.sqlite", HEAD, MANIFEST]);
    for (name, bytes) in &got {
        assert!(!String::from_utf8_lossy(bytes).contains(KEY), "a key in {name}");
    }
    assert!(String::from_utf8_lossy(&got["config/providers.json"]).contains("blue"), "what is no key stays");
    assert_eq!(got["data/sessions/s1.jsonl"], b"{\"a\":1}\n", "cut at the last whole line");
    let l = &made.manifest.lists;
    assert_eq!((l.unknown.as_slice(), l.fetch_again.as_slice(), l.blanked.as_slice()), (["data/newborn".to_string()].as_slice(), ["data/llama".to_string()].as_slice(), ["config/providers.json".to_string()].as_slice()));
    assert!(l.unreadable.is_empty() && l.links_out.len() == 1);
    let link = made.manifest.files.iter().find(|f| f.path == "config/skills/linked").unwrap();
    assert_eq!(link.kind, EntryKind::Link);
    assert_eq!(std::fs::metadata(&made.file).unwrap().permissions().mode() & 0o777, 0o600);
    assert_eq!(std::fs::metadata(h.to()).unwrap().permissions().mode() & 0o777, 0o700);
    assert_eq!(names_in(&h.to()).len(), 1, "no leftovers");
    let said = report::made(&made);
    assert!(said.contains("data/newborn") && said.contains("same disk") && !said.contains(KEY), "{said}");
    let kept = std::fs::read_to_string(h.paths.config.join("providers.json")).unwrap();
    assert!(kept.contains(KEY), "the live file is only read");
    assert!(verified(&made.file).is_ok());
}

#[test]
fn what_cannot_be_read_is_named_and_not_hidden() {
    let h = Home::new();
    h.put("config/providers.json", "{ not json");
    h.put("data/usage.sqlite", "not a database at all, long enough to be looked at");
    h.put("data/alerts.json", "[]");
    symlink("/nowhere/else", h.paths.data.join("sessions")).unwrap();
    let made = h.make().unwrap();
    let bad: Vec<&str> = made.manifest.lists.unreadable.iter().map(|l| l.path.as_str()).collect();
    assert_eq!(bad, ["data/sessions", "config/providers.json", "data/usage.sqlite"]);
    assert!(unpacked(&made.file).contains_key("data/alerts.json"));
}

#[test]
fn damage_of_any_kind_is_found() {
    let h = full();
    let file = h.make().unwrap().file;
    let good = std::fs::read(&file).unwrap();
    let test = |bytes: &[u8]| {
        let p = h.put("damaged.tar.gz", "");
        std::fs::write(&p, bytes).unwrap();
        verified(&p).err()
    };
    assert_eq!(test(&good), None);
    for at in (0..good.len()).step_by(good.len() / 40) {
        // The time, the flags and the system in the gzip head (bytes 4 to 9) are nobody's data.
        if (4..10).contains(&at) {
            continue;
        }
        let mut b = good.clone();
        b[at] ^= 0x55;
        assert!(test(&b).is_some(), "byte {at}");
    }
    let mut long = good.clone();
    long.push(0);
    assert!(test(&long).is_some(), "something after its end");
    for cut in [0, 1, good.len() / 2, good.len() - 1] {
        assert!(test(&good[..cut]).is_some(), "cut at {cut}");
    }
    // A sound archive whose entries are not the ones on its list.
    let rebuilt = |change: &dyn Fn(&mut Entries)| {
        let mut all: Vec<_> = unpacked(&file).into_iter().filter(|(n, _)| n != "config/skills/linked").collect();
        all.sort_by_key(|(n, _)| (n == MANIFEST, n != HEAD));
        let mut list: serde_json::Value = serde_json::from_slice(&all.last().unwrap().1).unwrap();
        list["files"].as_array_mut().unwrap().retain(|f| f["kind"] != "link");
        all.last_mut().unwrap().1 = serde_json::to_vec(&list).unwrap();
        change(&mut all);
        let mut t = tar::Builder::new(flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast()));
        for (n, b) in &all {
            let mut head = tar::Header::new_gnu();
            head.set_size(b.len() as u64);
            head.set_mode(0o600);
            t.append_data(&mut head, n, b.as_slice()).unwrap();
        }
        test(&t.into_inner().unwrap().finish().unwrap())
    };
    assert_eq!(rebuilt(&|_| {}), None);
    assert!(rebuilt(&|a| { a.remove(1); }).unwrap()[0].contains("is missing"));
    assert!(rebuilt(&|a| a[1].1.push(b'!')).unwrap()[0].contains("not what was saved"));
    assert!(rebuilt(&|a| a.insert(1, ("config/extra".into(), vec![1]))).unwrap()[0].contains("not on its list"));
    assert!(rebuilt(&|a| { let e = a[1].clone(); a.insert(1, e); }).unwrap()[0].contains("twice"));
    assert!(rebuilt(&|a| { a.pop(); }).unwrap()[0].contains("cut off"));
    assert!(rebuilt(&|a| { a.remove(0); }).unwrap()[0].contains("not a backup"));
}

#[test]
fn a_run_that_ends_early_leaves_nothing_and_the_next_one_cleans_up() {
    let h = full();
    let first = h.make().unwrap().file;
    assert!(make(&h.paths, h.to(), Utc::now(), None, &mut NoRing, &Stop(&HALT)).is_err());
    assert_eq!(names_in(&h.to()).len(), 1, "a stop removes what it began");
    // What a kill leaves, and what is not ours.
    h.put("out/kagent-20200101T000000Z.tar.gz.partial", "x");
    h.put("out/.work-123/db", "x");
    h.put("out/notes.partial", "x");
    h.make().unwrap();
    let left = names_in(&h.to());
    assert_eq!(left.len(), 3, "{left:?}");
    assert!(left.contains(&"notes.partial".to_string()) && first.exists());
}

#[test]
fn folders_that_are_not_safe_are_refused() {
    let h = full();
    for inside in ["config", "data/backups", "config/../data/x"] {
        let e = make(&h.paths, h.dir.path().join(inside), Utc::now(), None, &mut NoRing, &Stop(&GO)).err().unwrap();
        assert!(e.contains("KAgent's own folder"), "{e}");
    }
    symlink(&h.paths.data, h.dir.path().join("way-in")).unwrap();
    assert!(make(&h.paths, h.dir.path().join("way-in/b"), Utc::now(), None, &mut NoRing, &Stop(&GO)).is_err());
    let open = h.dir.path().join("open");
    std::fs::create_dir(&open).unwrap();
    std::fs::set_permissions(&open, std::fs::Permissions::from_mode(0o777)).unwrap(); // not a program
    assert!(make(&h.paths, open, Utc::now(), None, &mut NoRing, &Stop(&GO)).err().unwrap().contains("others can write"));
    let held = Folder::open(&h.to(), &h.paths).unwrap();
    assert!(h.make().err().unwrap().contains("another backup"));
    drop(held);
    assert!(h.make().is_ok());
}

#[test]
fn a_broken_audit_log_is_said_and_saved() {
    let h = Home::new();
    h.put("data/audit.jsonl", "{\"not\":\"a chain\"}\n");
    let made = h.make().unwrap();
    assert!(made.audit.is_err() && report::made(&made).contains("not one unbroken chain"));
    assert!(unpacked(&made.file).contains_key("data/audit.jsonl"));
}

#[test]
fn the_newest_the_weeks_and_the_months_stay() {
    // One a day for 300 days, newest first.
    let last = Utc.with_ymd_and_hms(2026, 12, 30, 8, 0, 0).unwrap();
    let days: Vec<_> = (0..300).map(|d| last - chrono::Duration::days(d)).collect();
    let stay: Vec<String> = tidy::stays(&days).into_iter().rev().map(|t| t.format("%m-%d").to_string()).collect();
    assert_eq!(stay, ["12-30", "12-29", "12-28", "12-27", "12-26", "12-25", "12-24", "12-20", "12-13", "11-30", "10-31", "09-30", "08-31", "07-31"]);
    assert_eq!(tidy::stays(&days[..3]).len(), 3);
    // Seldom made: the last ones stay however old they are.
    let years: Vec<_> = (0..9).map(|y| last - chrono::Duration::days(400 * y)).collect();
    assert_eq!(tidy::stays(&years).len(), 7);
}

#[test]
fn tidying_takes_only_backups_of_kagent() {
    let h = full();
    let good = std::fs::read(h.make().unwrap().file).unwrap();
    let day = |d: u32| format!("kagent-202001{d:02}T000000Z.tar.gz");
    for d in 1..=20 {
        std::fs::File::create(h.to().join(day(d))).unwrap().write_all(&good).unwrap();
    }
    h.put(&format!("out/{}", day(21)), "somebody else's file");
    h.put("out/kagent-mine.tar.gz", "x");
    symlink(h.to().join(day(20)), h.to().join(day(22))).unwrap();
    let made = h.make().unwrap();
    let left = names_in(&h.to());
    for stays in [&day(21), &day(22), &"kagent-mine.tar.gz".to_string(), &day(20), &day(12)] {
        assert!(left.contains(stays), "{stays}: {left:?}");
    }
    assert!(made.file.exists() && !left.contains(&day(1)) && !made.removed.is_empty());
}

#[test]
fn the_words_of_the_command() {
    let p = |t: &str| parse(&t.split_whitespace().map(String::from).collect::<Vec<_>>());
    assert_eq!(p(""), Ok(Asked::Make { to: None, dry_run: false, keys: false }));
    assert_eq!(p("--dry-run --to /x"), Ok(Asked::Make { to: Some("/x".into()), dry_run: true, keys: false }));
    assert_eq!(p("list --to /x"), Ok(Asked::List { to: Some("/x".into()) }));
    assert_eq!(p("verify f"), Ok(Asked::Verify("f".into())));
    for bad in ["--to", "verify", "verify a b", "list x", "--keys", "make", "list --dry-run"] {
        assert!(p(bad).is_err(), "{bad}");
    }
    assert_eq!(p("--with-keys"), Ok(Asked::Make { to: None, dry_run: false, keys: true }));
    assert!(p("list --with-keys").is_err() && p("verify f --with-keys").is_err());
}
