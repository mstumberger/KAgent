//! When llama.cpp counts as available (local-models.md section 13.1a), on the made-up `/proc` of `tests_detect`: the owner's router runs as
//! a systemd user service from a folder that is not on PATH, as on the owner's machine. Nothing real is read and nothing is sent.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde_json::Value;

use super::tests_detect::{machine, process};
use super::Fixed;
use crate::local_models::tests::{rig, Rig};

const UNIT: &str = "0::/user.slice/user-1000.slice/user@1000.service/app.slice/llama-cpp-router.service\n";
const HEAD: &str = "  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode\n";

/// A daemon that finds no llama-server of its own (no build, none on PATH).
async fn without_a_program() -> Rig {
    let mut r = rig(None, 8000).await;
    Arc::get_mut(&mut r.lm).unwrap().router_cfg.search_path = false;
    r
}

fn look_at(r: &Rig, proc_root: PathBuf, unit_dirs: Vec<(PathBuf, &'static str)>) {
    *r.lm.setup.fixed.lock().unwrap() = Some(Fixed { proc_root: Some(proc_root), unit_dirs, ..Default::default() });
}

/// One llama-server with `args`, listening on the socket of `tcp` (a file name of `net/` and its local address).
async fn one_server(args: &[&str], tcp: Option<(&str, &str)>) -> Value {
    let r = without_a_program().await;
    let root = r._dir.path().join("proc");
    let mut argv = vec!["/opt/x/llama-server"];
    argv.extend(args);
    process(&root, 100, 1, &argv, UNIT, &[5555]);
    std::fs::create_dir_all(root.join("net")).unwrap();
    if let Some((file, local)) = tcp {
        let line = format!("{HEAD}   0: {local} 00000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 5555 1 0 100 0 0 10 0\n");
        std::fs::write(root.join("net").join(file), line).unwrap();
    }
    look_at(&r, root, vec![]);
    r.lm.llama_info().await
}

fn unit_file(dir: &Path) {
    std::fs::create_dir_all(dir).unwrap();
    std::fs::write(dir.join("llama-cpp-router.service"), "[Service]\nExecStart=/run/media/u/bench/llama-server --models-preset /x/serve.ini --host 127.0.0.1 --port 8080\n").unwrap();
}

#[tokio::test]
async fn the_owners_router_service_outside_path_counts_as_available() {
    let r = without_a_program().await;
    let root = r._dir.path().join("proc");
    machine(&root, &r.lm.presets_file());
    look_at(&r, root, vec![]);
    let info = r.lm.llama_info().await;
    assert_eq!((info["available"].as_bool(), info["installed"].as_bool()), (Some(true), Some(false)), "{info}");
    let y = &info["yours"];
    assert_eq!((y["state"].as_str(), y["unit"].as_str(), y["url"].as_str()), (Some("running"), Some("llama-cpp-router.service"), Some("http://127.0.0.1:8080/v1")));
    assert_eq!((y["router"].as_bool(), y["wantsKey"].as_bool(), y["provider"].is_null()), (Some(true), Some(false), true));
    let text = y["text"].as_str().unwrap();
    assert!(text.contains("http://127.0.0.1:8080/v1") && text.contains("llama-cpp-router.service"), "{text}");
    // The reason KAgent has no router of its own no longer reads as "llama.cpp is not there".
    let hint = info["hint"].as_str().unwrap();
    assert!(!hint.contains("is not installed") && hint.contains("your own"), "{hint}");
}

#[tokio::test]
async fn once_it_is_a_provider_the_page_names_it() {
    let r = without_a_program().await;
    let root = r._dir.path().join("proc");
    machine(&root, &r.lm.presets_file());
    look_at(&r, root, vec![]);
    let add = |name: &str, url: &str| r.lm.providers.add_from_template("llama-router", Some(name.into()), Some(url.into()), None, Default::default(), None).unwrap();
    // Another port and another machine are not this server.
    add("Other port", "http://127.0.0.1:8081/v1");
    add("Other machine", "http://192.168.1.20:8080/v1");
    assert!(r.lm.llama_info().await["yours"]["provider"].is_null());
    let mine = add("My router", "http://localhost:8080/v1");
    let y = r.lm.llama_info().await["yours"].clone();
    assert_eq!((y["provider"]["id"].as_str(), y["provider"]["name"].as_str(), y["provider"]["enabled"].as_bool()), (Some(mine.id.as_str()), Some("My router"), Some(true)));
    assert!(y["text"].as_str().unwrap().contains("My router"), "{y}");
}

#[tokio::test]
async fn a_stopped_service_is_not_available_and_says_how_to_start_it() {
    let r = without_a_program().await;
    let (user, system) = (r._dir.path().join("user"), r._dir.path().join("system"));
    unit_file(&user);
    look_at(&r, r._dir.path().join("no-proc"), vec![(user, "user")]);
    let info = r.lm.llama_info().await;
    assert_eq!((info["available"].as_bool(), info["yours"]["state"].as_str()), (Some(false), Some("stopped")), "{info}");
    assert!(info["yours"]["text"].as_str().unwrap().contains("systemctl --user start llama-cpp-router.service"), "{info}");
    unit_file(&system);
    look_at(&r, r._dir.path().join("no-proc"), vec![(system, "system")]);
    assert!(r.lm.llama_info().await["yours"]["text"].as_str().unwrap().contains("sudo systemctl start llama-cpp-router.service"));
}

#[tokio::test]
async fn with_nothing_anywhere_it_says_what_was_looked_at() {
    let r = without_a_program().await;
    look_at(&r, r._dir.path().join("no-proc"), vec![]);
    let info = r.lm.llama_info().await;
    assert_eq!((info["available"].as_bool(), info["yours"].is_null()), (Some(false), true));
    let hint = info["hint"].as_str().unwrap();
    for said in ["is not installed", "Set up llama.cpp", "PATH", "running", "unit file"] {
        assert!(hint.contains(said), "{said}: {hint}");
    }
}

#[tokio::test]
async fn a_server_without_a_port_is_not_available() {
    let info = one_server(&["--models-preset", "/x/serve.ini"], None).await;
    assert_eq!((info["available"].as_bool(), info["yours"]["state"].as_str(), info["yours"]["url"].is_null()), (Some(false), Some("noPort"), true), "{info}");
}

#[tokio::test]
async fn the_address_is_the_one_of_the_socket() {
    for (file, local, url) in [
        ("tcp", "00000000:1F91", "http://127.0.0.1:8081/v1"),
        ("tcp", "1401A8C0:1F91", "http://192.168.1.20:8081/v1"),
        ("tcp6", "00000000000000000000000000000000:1F91", "http://[::1]:8081/v1"),
        ("tcp6", "00000000000000000000000001000000:1F91", "http://[::1]:8081/v1"),
        ("tcp6", "0000000000000000FFFF00000100007F:1F91", "http://127.0.0.1:8081/v1"),
    ] {
        // The arguments say another port: they are not believed.
        let info = one_server(&["--port", "9"], Some((file, local))).await;
        assert_eq!(info["yours"]["url"].as_str(), Some(url), "{file} {local}");
    }
}

#[tokio::test]
async fn a_single_model_and_a_key_are_seen_and_the_key_is_never_shown() {
    let key = ["made", "up", "7f3a"].join("-");
    let info = one_server(&["-m", "/x/a.gguf", "--api-key", &key], Some(("tcp", "0100007F:1F91"))).await;
    assert_eq!((info["yours"]["router"].as_bool(), info["yours"]["wantsKey"].as_bool()), (Some(false), Some(true)), "{info}");
    assert!(info["yours"]["text"].as_str().unwrap().contains("key"));
    assert!(!info.to_string().contains(&key), "the key's value is nowhere in the answer");
    let info = one_server(&["--model=/x/a.gguf", "--api-key-file=/x/k"], Some(("tcp", "0100007F:1F91"))).await;
    assert_eq!((info["yours"]["router"].as_bool(), info["yours"]["wantsKey"].as_bool()), (Some(false), Some(true)));
}
