//! What is offered of the app and what is not (remote.md section 8.5), and the two answers, on a connection without its TLS.

use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use kagent_core::remote::wire::ToDaemon;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::time::Instant;

use crate::apk::{Offer, APK, MOST, PER_HOUR, SIDECAR};
use crate::pass_tests::connect_offering;
use crate::test_rig::{set_mode, DAEMON_PORT};

const COMMIT: &str = "0123456789ab";

/// What somebody did to a release.
type Change = Box<dyn Fn(&Release)>;

/// `<release>/apk/` as the install leaves it.
struct Release {
    _dir: tempfile::TempDir,
    folder: PathBuf,
    app: Vec<u8>,
}

impl Release {
    fn new(size: usize) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("apk");
        std::fs::create_dir(&folder).unwrap();
        set_mode(&folder, 0o755); // not a program: a folder
        let app: Vec<u8> = (0..size).map(|n| (n % 251) as u8).collect();
        let r = Self { _dir: dir, folder, app };
        r.file(APK, &r.app);
        r.describe(json!({}));
        r
    }

    fn file(&self, name: &str, bytes: &[u8]) {
        std::fs::write(self.folder.join(name), bytes).unwrap();
        set_mode(&self.folder.join(name), 0o644);
    }

    fn said(&self) -> Value {
        json!({"versionCode": 7, "versionName": "0.0.4", "commit": format!("{COMMIT}{}", "0".repeat(28)), "bytes": self.app.len(), "sha256": sha256(&self.app), "signerSha256": "ab".repeat(32)})
    }

    /// The true description, with these fields instead.
    fn describe(&self, other: Value) {
        let mut said = self.said();
        said.as_object_mut().unwrap().extend(other.as_object().unwrap().clone());
        self.file(SIDECAR, said.to_string().as_bytes());
    }

    fn look(&self) -> Arc<Offer> {
        Offer::look(Some(&self.folder), Some(COMMIT), crate::start::effective_uid())
    }
}

fn sha256(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

/// The status, the head in lower case and the body of the answer to one request.
async fn get(offer: &Arc<Offer>, path: &str, headers: &str) -> (u16, String, Vec<u8>) {
    let mut phone = connect_offering(DAEMON_PORT, offer.clone());
    phone.io.write_all(format!("GET {path} HTTP/1.1\r\nHost: x\r\nConnection: close\r\n{headers}\r\n").as_bytes()).await.unwrap();
    let mut all = Vec::new();
    phone.io.read_to_end(&mut all).await.unwrap();
    let end = all.windows(4).position(|w| w == b"\r\n\r\n").expect("a whole head");
    let head = String::from_utf8(all[..end].to_vec()).unwrap().to_lowercase();
    (head.split(' ').nth(1).unwrap().parse().unwrap(), head, all[end + 4..].to_vec())
}

async fn version(offer: &Arc<Offer>) -> Value {
    let (status, _, body) = get(offer, "/gateway/version", "").await;
    assert_eq!(status, 200);
    serde_json::from_slice(&body).unwrap()
}

async fn assert_none(offer: &Arc<Offer>, why: &str) {
    assert_eq!(version(offer).await["apk"], Value::Null, "{why}");
    let (status, _, body) = get(offer, "/gateway/apk", "").await;
    let body: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!((status, body), (404, json!({"error": {"code": "not_found", "message": "no app update is offered"}})), "{why}");
}

#[tokio::test]
async fn the_description_and_the_file_are_those_of_the_release() {
    let r = Release::new(700_000);
    let offer = r.look();
    let want = json!({"commit": crate::COMMIT, "daemonVersion": env!("CARGO_PKG_VERSION"), "minApp": 1, "apk": {"versionCode": 7, "versionName": "0.0.4", "bytes": 700_000, "sha256": sha256(&r.app), "signerSha256": "ab".repeat(32)}});
    assert_eq!(version(&offer).await, want);
    let etag = format!("\"{}\"", sha256(&r.app));
    // What a phone says beside the path chooses nothing.
    let (status, head, body) = get(&offer, "/gateway/apk?file=../../etc/passwd", "").await;
    assert!(status == 200 && body == r.app);
    for line in ["content-type: application/vnd.android.package-archive", "content-length: 700000", "accept-ranges: bytes", &format!("etag: {etag}")] {
        assert!(head.lines().any(|l| l == line), "{line}: {head}");
    }
    let (status, head, body) = get(&offer, "/gateway/apk", &format!("Range: bytes=300000-\r\nIf-Range: {etag}\r\n")).await;
    assert!(status == 206 && body == r.app[300_000..] && head.contains("content-range: bytes 300000-699999/700000"), "{head}");
    let (status, _, body) = get(&offer, "/gateway/apk", "Range: bytes=300000-\r\nIf-Range: \"old\"\r\n").await;
    assert!(status == 200 && body == r.app, "the file changed since: the whole of it");
    let (status, head, body) = get(&offer, "/gateway/apk", "Range: bytes=700000-\r\n").await;
    assert!(status == 416 && head.contains("content-range: bytes */700000") && String::from_utf8_lossy(&body).contains("range_not_satisfiable"), "{head}");
    for path in ["/gateway/apk/", "/gateway/apk/kagent.json", "/gateway/kagent.apk", "/gateway/%61pk"] {
        assert_eq!(get(&offer, path, "").await.0, 404, "{path}");
    }
}

#[tokio::test]
async fn what_does_not_match_is_not_offered() {
    let changed = |f: &dyn Fn(&Release)| {
        let r = Release::new(1000);
        f(&r);
        (r.look(), r)
    };
    let cases: Vec<(&str, Change)> = vec![
        ("one byte differs", Box::new(|r| r.file(APK, &[&r.app[..999], b"x"].concat()))),
        ("another size", Box::new(|r| r.file(APK, &[&r.app[..], b"x"].concat()))),
        ("another hash", Box::new(|r| r.describe(json!({"sha256": "00".repeat(32)})))),
        ("another commit", Box::new(|r| r.describe(json!({"commit": "f".repeat(40)})))),
        ("a short commit", Box::new(|r| r.describe(json!({"commit": COMMIT})))),
        ("a field nobody knows", Box::new(|r| r.describe(json!({"url": "https://example.org"})))),
        ("no version", Box::new(|r| r.describe(json!({"versionCode": 0})))),
        ("a version over two lines", Box::new(|r| r.describe(json!({"versionName": "1\n2"})))),
        ("a signer that is none", Box::new(|r| r.describe(json!({"signerSha256": "AB"})))),
        ("a field is missing", Box::new(|r| r.file(SIDECAR, br#"{"versionCode": 7}"#))),
        ("no JSON", Box::new(|r| r.file(SIDECAR, b"PK"))),
        ("a description that is too large", Box::new(|r| r.file(SIDECAR, format!("{}{}", r.said(), " ".repeat(5000)).as_bytes()))),
        ("no description", Box::new(|r| std::fs::remove_file(r.folder.join(SIDECAR)).unwrap())),
        ("no file", Box::new(|r| std::fs::remove_file(r.folder.join(APK)).unwrap())),
        ("others may write to the file", Box::new(|r| set_mode(&r.folder.join(APK), 0o666))),
        ("others may write to the folder", Box::new(|r| set_mode(&r.folder, 0o777))), // not a program: a folder
        (
            "a link",
            Box::new(|r| {
                std::fs::rename(r.folder.join(APK), r.folder.join("real")).unwrap();
                std::os::unix::fs::symlink(r.folder.join("real"), r.folder.join(APK)).unwrap();
            }),
        ),
    ];
    assert!(changed(&|_| {}).0.apk().is_some(), "without a change it is offered");
    for (why, change) in &cases {
        let (offer, _r) = changed(change.as_ref());
        assert_none(&offer, why).await;
    }
}

#[tokio::test]
async fn a_file_over_the_limit_is_not_offered_whatever_its_description_says() {
    let r = Release::new(10);
    // Only its size is made: it takes no space.
    std::fs::OpenOptions::new().write(true).open(r.folder.join(APK)).unwrap().set_len(MOST + 1).unwrap();
    for bytes in [MOST + 1, MOST, 10] {
        r.describe(json!({"bytes": bytes}));
        assert_none(&r.look(), "over the limit").await;
    }
}

#[tokio::test]
async fn no_file_no_release_and_no_commit_are_no_fault() {
    let empty = tempfile::tempdir().unwrap();
    let uid = crate::start::effective_uid();
    for folder in [Some(empty.path().join("apk")), Some(empty.path().to_path_buf()), None] {
        if let Some(there) = folder.as_ref().filter(|f| f.is_dir()) {
            std::fs::set_permissions(there, std::fs::Permissions::from_mode(0o755)).unwrap(); // not a program: a folder
        }
        assert_none(&Offer::look(folder.as_deref(), Some(COMMIT), uid), "there is none").await;
    }
    let r = Release::new(10);
    for commit in [None, Some(""), Some("0123")] {
        assert_none(&Offer::look(Some(&r.folder), commit, uid), "a Gateway that was built from no commit").await;
    }
    assert_none(&Offer::look(Some(&r.folder), Some(COMMIT), uid + 1), "another user's file").await;
}

#[tokio::test]
async fn a_file_that_is_changed_later_is_not_offered_any_more() {
    let r = Release::new(1000);
    let offer = r.look();
    // Another file in its place: the one that was checked goes on.
    std::fs::rename(r.folder.join(APK), r.folder.join("old")).unwrap();
    r.file(APK, b"other");
    let same = offer.apk().is_none() || get(&offer, "/gateway/apk", "").await.2 == r.app;
    assert!(same, "never the other file");

    let r = Release::new(1000);
    let offer = r.look();
    assert_eq!(get(&offer, "/gateway/apk", "").await.0, 200);
    tokio::time::sleep(Duration::from_millis(20)).await;
    let file = std::fs::OpenOptions::new().write(true).open(r.folder.join(APK)).unwrap();
    std::os::unix::fs::FileExt::write_all_at(&file, b"x", 500).unwrap();
    assert_none(&offer, "one byte was written").await;
}

#[tokio::test]
async fn a_change_during_a_download_cuts_it_off() {
    let r = Release::new(8 * 1024 * 1024);
    let offer = r.look();
    let mut phone = connect_offering(DAEMON_PORT, offer);
    phone.io.write_all(b"GET /gateway/apk HTTP/1.1\r\n\r\n").await.unwrap();
    let mut all = vec![0; 1000];
    phone.io.read_exact(&mut all).await.unwrap();
    let file = std::fs::OpenOptions::new().write(true).open(r.folder.join(APK)).unwrap();
    std::os::unix::fs::FileExt::write_all_at(&file, &[0xff; 4096], 8 * 1024 * 1024 - 4096).unwrap();
    phone.io.read_to_end(&mut all).await.unwrap();
    assert!(all.len() < 8 * 1024 * 1024 && !all.ends_with(&[0xff; 100]), "{} bytes came", all.len());
}

#[tokio::test(start_paused = true)]
async fn so_many_downloads_an_hour_for_each_device_and_a_line_for_each() {
    let r = Release::new(1000);
    let offer = r.look();
    let mut phone = connect_offering(DAEMON_PORT, offer.clone());
    let mut buf = vec![0; 4096];
    for n in 0..PER_HOUR {
        phone.io.write_all(b"GET /gateway/apk HTTP/1.1\r\nRange: bytes=990-\r\n\r\n").await.unwrap();
        let mut got = Vec::new();
        while !got.ends_with(&r.app[990..]) {
            let n = phone.io.read(&mut buf).await.unwrap();
            assert!(n > 0);
            got.extend_from_slice(&buf[..n]);
        }
        assert!(got.starts_with(b"HTTP/1.1 206 "), "{n}");
        tokio::time::advance(Duration::from_secs(60)).await;
    }
    // Another connection and another Remote session are the same phone.
    let (status, head, body) = get(&offer, "/gateway/apk", "").await;
    assert!(status == 429 && String::from_utf8_lossy(&body).contains(r#""code":"rate_limited""#), "{head}");
    let wait: u64 = head.lines().find_map(|l| l.strip_prefix("retry-after: ")).unwrap().parse().unwrap();
    assert!((2999..=3001).contains(&wait), "{wait}");
    assert!(version(&offer).await["apk"].is_object(), "the description is free");
    assert!(offer.begin("d_00000002", Instant::now()).is_ok(), "another phone has its own");
    tokio::time::advance(Duration::from_secs(wait)).await;
    assert_eq!(get(&offer, "/gateway/apk", "").await.0, 200, "as it was told");

    let session = phone.seat().presence().session().to_string();
    let told: Vec<ToDaemon> = std::iter::from_fn(|| phone.said.try_recv().ok()).filter(|m| matches!(m, ToDaemon::ApkDownload { .. })).collect();
    assert_eq!(told, vec![ToDaemon::ApkDownload { device: phone.seat().presence().device().into(), id: session, version_code: 7, bytes: 10 }; PER_HOUR]);
}
