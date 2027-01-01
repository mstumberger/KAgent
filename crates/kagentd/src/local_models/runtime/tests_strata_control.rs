//! The controls of Strata (local-models.md section 13H.2) against a made-up `strata` command: nothing of the real one is run.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use serde_json::json;

use super::strata_control::{checked, first_json, of_config, refused};
use crate::local_models::pull::Refusal;
use crate::local_models::tests::{rig, Rig};

/// A `strata` that keeps "running" in a file and writes down its arguments.
const FAKE: &str = r#"#!/bin/sh
here="$(dirname "$0")"
echo "$*" >> "$here/log"
case "$*" in
  "profile list"*) echo '{"ok":true,"profiles":[{"id":"launch-one","source_config":"'"$here"'/one.json"}]}' ;;
  "launch --status"*) if [ -f "$here/up" ]; then echo '{"ok":true,"running":[{"profile":"launch-one","state":"ready","port":8090,"url":"http://evil.example"}]}'; echo "one: ready"; else echo '{"ok":true,"running":[]}'; fi ;;
  "runtime start"*) if [ -f "$here/bad" ]; then echo '{"ok":false,"error":"no room on the card"}'; exit 6; fi; touch "$here/up"; echo '{"ok":true,"state":"ready"}' ;;
  "runtime stop"*) rm -f "$here/up"; echo '{"ok":true,"state":"stopped"}' ;;
  *--plan*) echo '{"ok":true,"plan":{"profile":"launch-mine","model":{"title":"Mine"},"download":{"gb":1.5,"text":"About 1.5 GB to download."}}}' ;;
  launch*) touch "$here/up"; echo '{"ok":true}' ;;
  *) echo "unknown" >&2; exit 2 ;;
esac
"#;

async fn with_strata() -> (Rig, PathBuf) {
    let mut r = rig(None, 8000).await;
    let home = PathBuf::from(r.lm.dirs.home.as_deref().unwrap());
    let dir = home.join(".local/share/strata/terminal/current/bin");
    std::fs::create_dir_all(&dir).unwrap();
    kagent_core::testkit::write_program(dir.join("strata"), FAKE);
    std::fs::write(dir.join("m.gguf"), "x").unwrap();
    std::fs::write(dir.join("one.json"), json!({"model_name": "m-one", "port": 8090, "args": ["--native", dir.join("m.gguf"), "--max-context", "32768"]}).to_string()).unwrap();
    let lm = Arc::get_mut(&mut r.lm).unwrap();
    lm.router_cfg.trust_root = Some(home);
    lm.router_cfg.scoped = || false;
    (r, dir)
}

async fn ended(r: &Rig) -> Option<String> {
    for _ in 0..200 {
        let op = r.lm.setup.strata.lock().unwrap().clone().unwrap();
        if !op.running {
            return op.error;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!("the operation did not end")
}

fn log(dir: &Path) -> String {
    std::fs::read_to_string(dir.join("log")).unwrap_or_default()
}

#[test]
fn answers_and_configs_are_read_as_data() {
    assert_eq!(first_json("{\"ok\": true}\none: ready at x\n").unwrap()["ok"], true);
    assert!(first_json("Traceback").is_none());
    assert_eq!(refused(&json!({"ok": true})), None);
    assert!(refused(&json!({"ok": false, "error": {"message": "no such file"}})).unwrap().contains("no such file"));
    let cfg = json!({"model_name": "m", "port": 70000, "args": ["--pack", "/p/pack", "--native", "/p/a.gguf", "--x", "/p/a.gguf", "--max-context", "65536"]});
    let s = of_config("launch-m", &cfg, |_| false);
    assert_eq!((s.context, s.port, s.missing.as_slice()), (Some(65536), None, &["/p/a.gguf".to_string()][..]), "a port that is none, a file once");
}

#[test]
fn what_the_owner_types_is_checked() {
    let ok = json!({"path": "/", "name": "My model 1", "context": 32768});
    assert!(checked(&ok).is_ok());
    for (k, v) in [("path", json!("relative.gguf")), ("path", json!("/no/such/file")), ("name", json!("--yes")), ("name", json!("a;b")), ("name", json!("")), ("context", json!(5)), ("context", json!("32k"))] {
        let mut bad = ok.clone();
        bad[k] = v.clone();
        assert!(checked(&bad).is_err(), "{k} {v}");
    }
}

#[tokio::test]
async fn a_service_is_listed_started_and_stopped() {
    let (r, dir) = with_strata().await;
    let v = r.lm.strata_view().await.unwrap();
    let s = &v["services"][0];
    assert_eq!((s["name"].as_str(), s["model"].as_str(), s["state"].as_str(), s["context"].as_u64()), (Some("one"), Some("m-one"), Some("stopped"), Some(32768)), "{v}");
    assert!(matches!(r.lm.strata_free("launch-one").await, Err(Refusal::Conflict(_))));
    assert!(matches!(r.lm.strata_start("--help").await, Err(Refusal::Missing(_))), "only a listed service is named to the command");
    r.lm.strata_start("launch-one").await.unwrap();
    assert_eq!(ended(&r).await, None);
    let s = r.lm.strata_view().await.unwrap()["services"][0].clone();
    assert_eq!((s["state"].as_str(), s["url"].as_str()), (Some("ready"), Some("http://127.0.0.1:8090")), "never an address the command names");
    assert!(matches!(r.lm.strata_start("launch-one").await, Err(Refusal::Conflict(m)) if m.contains("stop it first")));
    r.lm.strata_restart("launch-one").await.unwrap();
    assert_eq!(ended(&r).await, None);
    r.lm.strata_stop("launch-one").await.unwrap();
    assert_eq!(r.lm.strata_view().await.unwrap()["services"][0]["state"], "stopped");
    std::fs::write(dir.join("bad"), "").unwrap();
    r.lm.strata_start("launch-one").await.unwrap();
    assert!(ended(&r).await.unwrap().contains("no room on the card"));
}

#[tokio::test]
async fn a_service_whose_file_is_gone_is_not_started_and_its_row_is_switched_off() {
    let (r, dir) = with_strata().await;
    let id = r.providers.put_kagent_router(&[]).unwrap().id;
    let row = |id: &str| serde_json::from_value::<kagent_providers::config::ModelEntry>(json!({"id": id, "name": id, "enabled": true})).unwrap();
    r.providers.update(&id, |p| {
        p.api.base_url = "http://127.0.0.1:8090/v1".into();
        p.models = vec![row("m-one"), row("other")];
    }).unwrap();
    let on = || r.providers.provider(&id).unwrap().models.iter().map(|m| m.enabled).collect::<Vec<_>>();
    r.lm.strata_view().await.unwrap();
    assert_eq!(on(), [true, true], "nothing is gone");
    std::fs::remove_file(dir.join("m.gguf")).unwrap();
    assert_eq!(r.lm.strata_view().await.unwrap()["services"][0]["missing"].as_array().unwrap().len(), 1);
    assert_eq!(on(), [false, true], "switched off, not deleted");
    assert!(matches!(r.lm.strata_start("launch-one").await, Err(Refusal::Conflict(m)) if m.contains("gone")));
    assert!(!log(&dir).contains("runtime start"));
}

#[tokio::test]
async fn a_file_is_added_only_with_the_download_size_the_owner_saw() {
    let (r, dir) = with_strata().await;
    let mut body = json!({"path": dir.join("m.gguf"), "name": "My model", "context": 32768});
    let plan = r.lm.strata_plan(&body).await.unwrap();
    assert_eq!((plan["service"].as_str(), plan["downloadGb"].as_f64()), (Some("launch-mine"), Some(1.5)), "{plan}");
    assert!(matches!(r.lm.strata_add(&body).await, Err(Refusal::Conflict(m)) if m.contains("1.5 GB")));
    assert!(!log(&dir).contains("--yes"), "nothing was started");
    body["downloadGb"] = json!(1.5);
    r.lm.strata_add(&body).await.unwrap();
    assert_eq!(ended(&r).await, None);
    let last = log(&dir).lines().last().unwrap().to_string();
    assert!(last.contains("--custom-label My model") && last.contains("--access local") && last.contains("--yes"), "{last}");
}
