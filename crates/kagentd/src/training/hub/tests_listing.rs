//! The listing and what may be downloaded (datasets.md sections 3 and 4, security work). The fixtures are written from documentation,
//! not recorded (U5, U7); the fake Hub is on loopback.

use serde_json::{json, Value};

use super::formats::{self, classify, classify_converted, dest_rel};
use super::listing::{self, parse_entry, parse_info, parse_page, TreeEntry};
use super::types::Format;
use super::{dataset_id, Error, GB};
use crate::local_models::hub::fake::FakeHub;
use crate::local_models::hub::Hub;

const SHA: &str = "4a1b2c3d4e5f60718293a4b5c6d7e8f901234567";
const LFS: &str = "d88b0d6a6ff9c3f8151f9d3228f57092aaea997f09af009eefd7373a77b5abb9";
const BLOB: &str = "43bd404b159de6fba7c2f4d3264347668d43af25";

fn fixture(name: &str) -> Value {
    let text = match name {
        "info" => include_str!("fixtures/info.json"),
        "tree-main" => include_str!("fixtures/tree-main.json"),
        _ => include_str!("fixtures/tree-parquet.json"),
    };
    let v: Value = serde_json::from_str(text).unwrap();
    assert!(v["_source"].as_str().unwrap().starts_with("from documentation, not recorded"));
    v
}

fn entry(path: &str, size: u64, lfs: bool) -> TreeEntry {
    TreeEntry { path: path.into(), size, lfs, sha256: lfs.then(|| LFS.into()), blob: (!lfs).then(|| BLOB.into()), size_disagrees: false }
}

fn reason(e: &TreeEntry) -> String {
    classify(e).map(|f| format!("offered {}", f.path)).unwrap_or_else(|n| n.reason)
}

#[tokio::test]
async fn info_gives_the_commit_and_the_card_facts() {
    let hub = FakeHub::start().await;
    hub.json("/api/datasets/acme/rust-tasks", 200, fixture("info"));
    let client = Hub::for_test(hub.base(), std::env::temp_dir().join("no-such-token-file"));
    let (sha, card) = listing::info(&client, "acme/rust-tasks").await.unwrap();
    assert_eq!(sha, SHA);
    assert_eq!((card.pretty_name.as_deref(), card.licence.clone(), card.gated.as_str(), card.private), (Some("Rust tasks"), vec!["mit".to_string()], "no", false));
    assert_eq!((card.languages, card.tasks, card.size_categories, card.tags), (vec!["en".into()], vec!["text-generation".into()], vec!["1K<n<10K".into()], vec!["code".into(), "rust".into()]));
    assert!(hub.seen().iter().all(|s| s.query.is_empty()), "no blobs=true: the files come from the tree");
}

#[test]
fn info_without_a_commit_is_refused() {
    let mut v = fixture("info");
    v.as_object_mut().unwrap().remove("sha");
    assert_eq!(parse_info("acme/rust-tasks", &v).unwrap_err(), "the Hub did not name the commit of acme/rust-tasks: nothing is shown or downloaded");
}

#[test]
fn a_short_or_odd_sha_is_refused() {
    for bad in [json!("4a1b2c3d"), json!(SHA.to_uppercase()), json!(format!("{SHA}0")), json!(format!("../{}", &SHA[3..])), json!(12345), json!(null), json!("g".repeat(40))] {
        let mut v = fixture("info");
        v["sha"] = bad.clone();
        assert!(parse_info("a/b", &v).is_err(), "{bad}");
    }
    let mut v = fixture("info");
    v["sha"] = json!("a".repeat(64));
    assert_eq!(parse_info("a/b", &v).unwrap().0, "a".repeat(64), "a 64-hex commit (sha256 repositories) is a commit");
}

#[test]
fn licence_as_string_list_or_missing() {
    let card = |c: Value| parse_info("a/b", &json!({"sha": SHA, "cardData": c})).unwrap().1;
    assert_eq!(card(json!({"license": "mit"})).licence, vec!["mit"]);
    assert_eq!(card(json!({"license": ["mit", "apache-2.0"]})).licence, vec!["mit", "apache-2.0"]);
    assert!(card(json!({})).licence.is_empty());
    assert!(parse_info("a/b", &json!({"sha": SHA})).unwrap().1.licence.is_empty(), "no card at all");
    let other = card(json!({"license": "other", "license_name": "acme-data-licence", "license_link": "LICENSE"}));
    assert_eq!((other.licence, other.licence_name.as_deref(), other.licence_link.as_deref()), (vec!["other".to_string()], Some("acme-data-licence"), Some("LICENSE")));
}

#[test]
fn card_values_are_cut_and_cleaned() {
    let long = "x".repeat(10_000);
    let card = parse_info("a/b", &json!({"sha": SHA, "cardData": {"tags": [long, "evil\u{202e}gpj.exe", "a\u{0}b\u{1b}[31m"], "pretty_name": "Name\u{2066}"}})).unwrap().1;
    assert_eq!(card.tags[0].chars().count(), 200, "cut at 200 characters");
    assert_eq!(card.tags[1], "evilgpj.exe", "the bidi control is removed");
    assert_eq!(card.tags[2], "ab[31m", "NUL and ESC are removed");
    assert_eq!(card.pretty_name.as_deref(), Some("Name"));
    let many: Vec<String> = (0..50).map(|i| format!("t{i}")).collect();
    assert_eq!(parse_info("a/b", &json!({"sha": SHA, "cardData": {"tags": many}})).unwrap().1.tags.len(), 20, "lists at 20 entries");
}

#[test]
fn gated_auto_manual_and_false() {
    let gated = |g: Value| parse_info("a/b", &json!({"sha": SHA, "gated": g})).unwrap().1.gated;
    assert_eq!(gated(json!(false)), "no");
    assert_eq!(gated(json!("auto")), "auto");
    assert_eq!(gated(json!("manual")), "manual");
    assert_eq!(gated(json!(true)), "manual", "an unknown value is taken as gated");
    assert_eq!(gated(json!("something")), "manual");
    assert_eq!(parse_info("a/b", &json!({"sha": SHA})).unwrap().1.gated, "no");
}

#[test]
fn tree_entries_give_size_and_checksum() {
    let page = parse_page(&fixture("tree-main")["page"]).unwrap();
    assert!(!page.iter().any(|e| e.path == "data"), "a folder is not a file");
    let get = |p: &str| page.iter().find(|e| e.path == p).unwrap().clone();
    let big = get("data/train-00000-of-00001.parquet");
    assert_eq!((big.size, big.lfs, big.sha256.as_deref()), (497_764_107, true, Some(LFS)));
    let oid_form = get("data/valid.jsonl");
    assert_eq!(oid_form.sha256.as_deref(), Some("aa11bb22cc33dd44ee55ff6600112233445566778899aabbccddeeff00112233"), "lfs.oid as sha256:<hex>");
    let small = get("data/test.jsonl");
    assert_eq!((small.lfs, small.blob.as_deref(), small.sha256.as_deref()), (false, Some("1f2e3d4c5b6a79881726354453627180a9b8c7d6"), None));
    let f = classify(&small).unwrap();
    assert_eq!((f.format, f.blob.as_deref(), f.sha256.as_deref()), (Format::Jsonl, Some("1f2e3d4c5b6a79881726354453627180a9b8c7d6"), None));
    let f = classify(&big).unwrap();
    assert_eq!((f.format, f.sha256.as_deref(), f.blob.as_deref()), (Format::Parquet, Some(LFS), None), "an LFS file is pinned by its SHA-256 only");
    // The other spellings of U7.
    let e = parse_entry(&json!({"path": "x.jsonl", "size": 5, "blobId": BLOB})).unwrap();
    assert_eq!(e.blob.as_deref(), Some(BLOB));
    let e = parse_entry(&json!({"type": "file", "path": "x.jsonl", "size": 5, "blob_id": BLOB})).unwrap();
    assert_eq!(e.blob.as_deref(), Some(BLOB));
    let e = parse_entry(&json!({"type": "file", "path": "x.parquet", "size": 7, "lfs": {"oid": LFS, "size": 7}})).unwrap();
    assert_eq!(e.sha256.as_deref(), Some(LFS), "lfs.oid as bare hex");
    let e = parse_entry(&json!({"type": "submodule", "path": "x.jsonl", "size": 5, "oid": BLOB})).unwrap();
    assert_eq!(reason(&e), formats::NO_SUM, "another type keeps no checksum");
    assert!(parse_page(&json!({"not": "a list"})).is_err());
}

#[test]
fn a_path_escape_in_a_listed_name_is_never_offered() {
    let deep = ["d"; 9].join("/") + ".jsonl";
    let long = format!("{}.jsonl", "a".repeat(395));
    for bad in ["../x.jsonl", "a/../../b.parquet", "/abs.jsonl", ".hidden.jsonl", "a\\b.jsonl", "x\n.jsonl", "tráin.jsonl", "a/./b.jsonl", "a//b.jsonl", "", "nul\u{0}.jsonl", deep.as_str(), long.as_str()] {
        let e = entry(bad, 10, false);
        assert_eq!(reason(&e), formats::NOT_A_NAME, "{bad:?}");
        assert!(dest_rel(bad).is_none(), "{bad:?}");
    }
    let n = classify(&entry("x\n\u{202e}.jsonl", 10, false)).unwrap_err();
    assert_eq!(n.path, "x\\u{000A}\\u{202E}.jsonl", "a hostile name is shown escaped, never as it is");
    let eight = ["d"; 7].join("/") + "/f.jsonl";
    assert_eq!(dest_rel(&eight).unwrap().components().count(), 8, "8 parts are fine");
    assert_eq!(dest_rel("data/train (1).jsonl").unwrap(), std::path::PathBuf::from("data/train (1).jsonl"));
}

#[test]
fn a_pickle_or_script_in_the_listing_is_never_offered() {
    let cases: [(&[&str], &str); 4] = [
        (&["py", "sh", "so", "ipynb", "exe", "bat"], "a program: KAgent never runs anything from a dataset"),
        (&["pkl", "pickle", "pt", "pth", "bin", "ckpt", "npy", "npz", "joblib"], "may hold a pickle: KAgent never unpickles"),
        (&["zip", "tar", "gz", "tgz", "zst", "bz2", "xz", "lz4", "7z"], "an archive or compressed file: not unpacked in this version"),
        (&["csv", "tsv", "txt", "arrow", "lance", "md", "yaml", "PARQUET2"], "not a format KAgent reads (Parquet, JSON Lines, JSON); the converted Parquet may hold it"),
    ];
    for (exts, why) in cases {
        for ext in exts {
            for lfs in [false, true] {
                assert_eq!(reason(&entry(&format!("data/train.{ext}"), 10, lfs)), why, "{ext}");
            }
        }
    }
    assert_eq!(reason(&entry("data/train.jsonl.gz", 10, true)), formats::ARCHIVE, "the last suffix decides");
    assert_eq!(reason(&entry("data/model.PKL", 10, true)), formats::PICKLE, "any case");
    assert_eq!(reason(&entry("LICENSE", 10, false)), formats::OTHER);
    assert_eq!(reason(&entry("data/Train.JSONL", 10, false)), "offered data/Train.JSONL");
}

#[test]
fn a_json_file_above_16_mb_is_not_offered() {
    assert_eq!(reason(&entry("a.json", 16 * 1024 * 1024 + 1, true)), formats::BIG_JSON);
    assert_eq!(reason(&entry("a.json", 16 * 1024 * 1024, true)), "offered a.json");
    assert_eq!(reason(&entry("a.jsonl", 16 * 1024 * 1024 + 1, true)), "offered a.jsonl", "JSON Lines are read a line at a time");
}

#[test]
fn a_file_above_5_gb_is_not_offered() {
    assert_eq!(reason(&entry("a.parquet", 5 * GB + 1, true)), formats::TOO_BIG);
    assert_eq!(reason(&entry("a.parquet", 5 * GB, true)), "offered a.parquet");
}

#[test]
fn a_file_without_a_checksum_is_not_offered() {
    let mut e = entry("a.parquet", 10, true);
    e.sha256 = None;
    e.blob = Some(BLOB.into());
    assert_eq!(reason(&e), formats::NO_SUM, "an LFS file counts by its SHA-256 only, never by its pointer's blob id");
    let mut e = entry("a.jsonl", 10, false);
    e.blob = None;
    assert_eq!(reason(&e), formats::NO_SUM);
    e.blob = Some("abc".into());
    assert_eq!(reason(&e), formats::NO_SUM, "an id that is not 40 or 64 hex");
    e.blob = Some("a".repeat(64));
    assert_eq!(reason(&e), "offered a.jsonl", "a sha256 repository's blob id");
}

#[test]
fn sizes_that_disagree_are_not_offered() {
    let e = parse_entry(&json!({"type": "file", "path": "a.parquet", "size": 100, "lfs": {"sha256": LFS, "size": 101}})).unwrap();
    assert_eq!(reason(&e), formats::SIZES_DISAGREE);
    let e = parse_entry(&json!({"type": "file", "path": "a.parquet", "size": 100, "lfs": {"sha256": LFS, "size": 100}})).unwrap();
    assert_eq!(reason(&e), "offered a.parquet");
}

#[tokio::test]
async fn pages_follow_the_link_and_stop_at_ten() {
    let hub = FakeHub::start().await;
    let path = format!("/api/datasets/acme/x/tree/{SHA}");
    hub.json(&path, 200, json!([{"type": "file", "path": "a.jsonl", "size": 5, "oid": BLOB}, {"type": "file", "path": "b.jsonl", "size": 5, "oid": BLOB}]));
    // Every page names a next one: an endless listing (11 and more pages).
    hub.link(&path, &format!("<{}{path}?recursive=true&cursor=next>; rel=\"next\"", hub.base()));
    let client = Hub::for_test(hub.base(), std::env::temp_dir().join("no-such-token-file"));
    let (entries, cut) = listing::tree(&client, "acme/x", SHA).await.unwrap();
    assert_eq!(hub.seen().iter().filter(|s| s.path == path).count(), 10, "at most 10 pages are read");
    assert_eq!((entries.len(), cut), (20, true), "the listing says it was cut");
    // A next link to another place of the Hub is not followed.
    let other = FakeHub::start().await;
    other.json(&path, 200, json!([{"type": "file", "path": "a.jsonl", "size": 5, "oid": BLOB}]));
    other.link(&path, &format!("<{}/api/datasets/evil/y/tree/{SHA}?cursor=1>; rel=\"next\"", other.base()));
    let client = Hub::for_test(other.base(), std::env::temp_dir().join("no-such-token-file"));
    let (entries, cut) = listing::tree(&client, "acme/x", SHA).await.unwrap();
    assert_eq!((entries.len(), cut, other.seen().len()), (1, true, 1), "not followed, and the listing says it is cut");
    // A relative next link (one `/`) is read against the Hub's address and followed.
    let rel = FakeHub::start().await;
    rel.json(&path, 200, json!([{"type": "file", "path": "a.jsonl", "size": 5, "oid": BLOB}]));
    rel.link(&path, &format!("<{path}?recursive=true&cursor=next>; rel=\"next\""));
    let client = Hub::for_test(rel.base(), std::env::temp_dir().join("no-such-token-file"));
    let (_, cut) = listing::tree(&client, "acme/x", SHA).await.unwrap();
    assert_eq!((rel.seen().iter().filter(|s| s.path == path).count(), cut), (10, true), "followed to the page cap");
    // The revision written another way (decoded) is another place: not followed, cut.
    let enc = FakeHub::start().await;
    let conv = "/api/datasets/acme/x/tree/refs%2Fconvert%2Fparquet";
    enc.json(conv, 200, json!([{"type": "file", "path": "a.parquet", "size": 5, "oid": BLOB}]));
    enc.link(conv, &format!("<{}/api/datasets/acme/x/tree/refs/convert/parquet?recursive=true&cursor=2>; rel=\"next\"", enc.base()));
    let client = Hub::for_test(enc.base(), std::env::temp_dir().join("no-such-token-file"));
    let (_, cut) = listing::tree(&client, "acme/x", "refs%2Fconvert%2Fparquet").await.unwrap();
    assert!(cut);
}

#[test]
fn converted_files_get_config_and_split_from_their_path() {
    let page = parse_page(&fixture("tree-parquet")["page"]).unwrap();
    let got: Vec<Result<(String, String), String>> = page.iter().map(|e| classify_converted(e).map(|f| (f.config.unwrap(), f.split.unwrap())).map_err(|n| n.reason)).collect();
    assert_eq!(got[0], Err(formats::NOT_A_NAME.into()), ".gitattributes");
    assert_eq!(got[1], Ok(("default".into(), "train".into())));
    assert_eq!(got[2], Ok(("default".into(), "partial-train".into())));
    assert_eq!(got[3], Err(formats::NO_PUBLISHED_SUM.into()), "a converted file without its SHA-256 is not offered");
    assert_eq!(classify_converted(&entry("a/b/c/0000.parquet", 10, true)).unwrap_err().reason, formats::OTHER, "only <config>/<split>/<n>.parquet");
}

#[test]
fn a_dataset_id_is_author_and_name_or_its_address() {
    assert_eq!(dataset_id("acme/rust-tasks").unwrap(), "acme/rust-tasks");
    assert_eq!(dataset_id(" https://huggingface.co/datasets/acme/rust-tasks/tree/main ").unwrap(), "acme/rust-tasks");
    assert_eq!(dataset_id("https://hf.co/datasets/acme/rust-tasks?x=1").unwrap(), "acme/rust-tasks");
    for bad in ["acme", "../etc/passwd", "a/b/c", "https://evil.example/datasets/a/b", ".a/b", "a/.b", "a b/c"] {
        assert!(matches!(dataset_id(bad), Err(Error::Bad(_))), "{bad}");
    }
    assert_eq!(dataset_id("x\u{202e}/y").unwrap_err().to_string(), "\"x\\u{202E}/y\" is not a dataset id (author/name)");
}

#[test]
fn a_refusal_of_the_hub_is_said_in_kagents_words() {
    use crate::local_models::hub::HubError;
    assert_eq!(Error::of_hub("a/b", HubError::NotFound), Error::Missing("the Hub has no dataset a/b, or it is private (the Hub answers the same for both)".into()));
    assert_eq!(
        Error::of_hub("a/b", HubError::Unauthorized { token_set: false }).to_string(),
        "a/b is gated or private: accept its terms on https://huggingface.co/datasets/a/b in your browser, then paste a Hugging Face token in Settings -> Models -> Download models"
    );
    assert_eq!(Error::of_hub("a/b", HubError::Unauthorized { token_set: true }).to_string(), "the Hub refused the token for a/b: accept the dataset's terms on the site with that account");
    match Error::of_hub("a/b", HubError::Limited { bucket: Some("api".into()), wait_s: Some(120) }) {
        Error::Limited { text, wait_s, bucket } => {
            assert!(text.contains("try again in 120 s"), "{text}");
            assert_eq!((wait_s, bucket.as_deref()), (Some(120), Some("api")));
        }
        other => panic!("{other:?}"),
    }
    assert!(matches!(Error::of_hub("a/b", HubError::Net("x".into())), Error::Upstream(t) if t.starts_with("the Hub could not be reached")));
}
