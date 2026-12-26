//! The folder is asked again at every access of the router (models-folder.md section 2, M2 of the security review): a folder that went
//! away stops KAgent's own router at the next request; the same folder back starts it again; another folder at the path stays refused.

use std::sync::Arc;
use std::time::Duration;

use super::pull::Refusal;
use super::router::Hook;
use super::tests_router::{put_model, router_rig, wait_for, STAYS};

/// M2: the router that runs is stopped at the next request when the folder went away, and starts again when the SAME folder is back.
#[tokio::test]
async fn a_folder_that_is_not_ready_stops_the_running_router_at_the_next_request() {
    let (r, fake, _log, _bins) = router_rig(STAYS, &["tiny"], Duration::ZERO).await;
    // A folder the owner chose on another disk (the default ~/models is the only folder KAgent makes, so it is not the case here).
    let disk = r._dir.path().join("disk/models");
    std::fs::create_dir_all(&disk).unwrap();
    r.settings.write().unwrap().extra.insert("models".into(), serde_json::json!({"dir": disk}));
    put_model(&r, "x/tiny.gguf");
    r.providers.set_local_router(Arc::new(Hook(Arc::downgrade(&r.lm))));
    r.lm.ensure_router().await.unwrap();
    let pid = super::tests_router::pid_of(&r).unwrap();
    let dir = r.lm.models_dir();
    let away = dir.with_file_name("models.unmounted");
    // Unmounted: the mount point is gone.
    std::fs::rename(&dir, &away).unwrap();
    let client = kagent_providers::ProvidersClient::new(r.providers.clone());
    let req = || kagent_core::model::ModelRequest { model_ref: "local::tiny".into(), system: String::new(), messages: vec![kagent_core::protocol::Message::user("hi")], tools: vec![], options: Default::default(), layout: Default::default() };
    let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
    let e = format!("{:#}", kagent_core::model::ModelClient::complete(&client, req(), tx, tokio_util::sync::CancellationToken::new()).await.unwrap_err());
    assert!(e.contains("is not available") && e.contains("is its disk mounted?"), "{e}");
    assert!(fake.bodies().is_empty(), "nothing reached the router");
    assert!(r.lm.router_access().is_none() && super::tests_router::pid_of(&r).is_none(), "the router was stopped");
    wait_for("the old router process to end", || !kagent_core::tools::exec::group_alive(pid)).await;
    assert!(r.lm.router_view().await["error"].as_str().unwrap_or("").contains("is not available"));
    assert!(matches!(r.lm.router_load("tiny").await, Err(Refusal::Upstream(m)) if m.contains("is not available")));
    // The same folder mounted again (same pin): it works again.
    std::fs::rename(&away, &dir).unwrap();
    let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
    assert_eq!(kagent_core::model::ModelClient::complete(&client, req(), tx, tokio_util::sync::CancellationToken::new()).await.unwrap().text, "hello");
    let again = super::tests_router::pid_of(&r).unwrap();
    assert_ne!(again, pid, "a new router");
    // Another folder at the path (another disk): refused, and the router stops again.
    std::fs::rename(&dir, &away).unwrap();
    std::fs::create_dir(&dir).unwrap();
    let e = r.lm.ensure_router().await.unwrap_err();
    assert!(e.contains("it is not the folder you chose"), "{e}");
    assert!(super::tests_router::pid_of(&r).is_none());
    r.lm.shutdown().await;
}
