//! The owner's Strata server (local-models.md section 13H) on a made-up `/proc` and home folder. Nothing real is read and nothing is sent.

use std::path::Path;

use serde_json::Value;

use super::strata::is_strata;
use super::tests_detect::process;
use super::Fixed;
use crate::local_models::tests::{rig, Rig};

const PY: &str = "/home/u/.local/share/strata/terminal/0.1.98/python/bin/python3.12";
const HEAD: &str = "  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode\n";

fn line(args: &[&str]) -> Vec<u8> {
    args.join("\0").into_bytes()
}

/// The rig's home with Strata's Terminal in it.
fn install(r: &Rig) {
    let dir = Path::new(r.lm.dirs.home.as_deref().unwrap()).join(".local/share/strata/terminal/current");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("VERSION"), "0.1.98\n").unwrap();
}

/// A server with `extra` arguments, listening on 127.0.0.1:8090 when `listens`.
fn serve(r: &Rig, extra: &[&str], listens: bool) {
    let root = r._dir.path().join("proc");
    let _ = std::fs::remove_dir_all(&root);
    let mut args = vec![PY, "-m", "serve.server", "--config", "/home/u/run.json", "--port", "8090"];
    args.extend(extra);
    process(&root, 100, 1, &args, "0::/x\n", &[5555]);
    std::fs::create_dir_all(root.join("net")).unwrap();
    let row = "   0: 0100007F:1F9A 00000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 5555 1 0 100 0 0 10 0\n";
    std::fs::write(root.join("net/tcp"), format!("{HEAD}{}", if listens { row } else { "" })).unwrap();
    *r.lm.setup.fixed.lock().unwrap() = Some(Fixed { proc_root: Some(root), ..Default::default() });
}

fn state(v: &Value) -> (Option<&str>, Option<&str>) {
    (v["state"].as_str(), v["url"].as_str())
}

#[test]
fn only_stratas_server_process_counts() {
    assert!(is_strata(&line(&[PY, "-m", "serve.server", "--config", "/x.json"])));
    assert!(is_strata(&line(&["/usr/bin/python3", "/opt/Strata/serve/server.py", "--config=/x.json"])));
    for no in [
        vec![PY, "-m", "serve.server"],
        vec![PY, "-m", "http.server", "--config", "/x.json"],
        vec!["/usr/bin/python3", "/srv/other/serve/server.py", "--config", "/x.json"],
        vec!["/bin/grep", "-m", "serve.server", "--config", "/x.json"],
        vec![""],
    ] {
        assert!(!is_strata(&line(&no)), "{no:?}");
    }
}

#[tokio::test]
async fn not_installed_then_installed_and_stopped() {
    let r = rig(None, 8000).await;
    let v = r.lm.strata_info().await;
    assert_eq!((state(&v), v["installed"].as_bool()), ((Some("notInstalled"), None), Some(false)), "{v}");
    install(&r);
    let v = r.lm.strata_info().await;
    assert_eq!((state(&v), v["version"].as_str()), ((Some("stopped"), None), Some("0.1.98")), "{v}");
    assert!(v["text"].as_str().unwrap().contains("strata launch"), "{v}");
}

#[tokio::test]
async fn a_running_server_is_shown_with_its_address_and_provider() {
    let r = rig(None, 8000).await;
    install(&r);
    serve(&r, &[], true);
    let v = r.lm.strata_info().await;
    assert_eq!((state(&v), v["wantsKey"].as_bool(), v["provider"].is_null()), ((Some("running"), Some("http://127.0.0.1:8090/v1")), Some(false), true), "{v}");
    let p = r.lm.providers.add_from_template("strata", None, Some("http://localhost:8090/v1".into()), None, Default::default(), None).unwrap();
    let v = r.lm.strata_info().await;
    assert_eq!(v["provider"]["id"].as_str(), Some(p.id.as_str()), "{v}");
    assert!(v["text"].as_str().unwrap().contains(&p.name), "{v}");
    // The page's route carries it too.
    assert_eq!(r.lm.view().await["runtimes"]["strata"]["state"], "running");
}

#[tokio::test]
async fn a_server_that_loads_has_no_address_and_a_key_is_never_shown() {
    let r = rig(None, 8000).await;
    serve(&r, &[], false);
    assert_eq!(state(&r.lm.strata_info().await), (Some("noPort"), None));
    let key = ["made", "up", "7f3a"].join("-");
    serve(&r, &["--api-key", &key], true);
    let v = r.lm.strata_info().await;
    assert_eq!(v["wantsKey"].as_bool(), Some(true));
    assert!(!v.to_string().contains(&key) && v["text"].as_str().unwrap().contains("API key"), "{v}");
}
