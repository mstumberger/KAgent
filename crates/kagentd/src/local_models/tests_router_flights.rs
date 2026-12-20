//! The daemon's own requests to the router are in flight (local-models.md section 13.4): a Load and a speed measurement that are still
//! waiting for the router's answer hold a restart for changed presets until they end. The fake router holds them while the test asks
//! for the restart. Also what the callers and the page see when the process ends or its binary is refused while it runs.

use std::time::Duration;

use super::router::RState;
use super::tests_router::{pid_of, put_model, router_rig, state_of, wait_for, STAYS};

fn asked(fake: &super::fake_router::FakeRouter, what: &str) -> bool {
    fake.seen().iter().any(|(w, _)| w == what)
}

#[tokio::test]
async fn a_load_that_waits_for_the_router_holds_a_restart_until_it_ends() {
    let (r, fake, _log, _bins) = router_rig(STAYS, &["tiny"], Duration::ZERO).await;
    put_model(&r, "x/tiny.gguf");
    r.lm.ensure_router().await.unwrap();
    let first = pid_of(&r).unwrap();
    fake.hold();
    let lm = r.lm.clone();
    let load = tokio::spawn(async move { lm.router_load("tiny").await.map_err(|e| format!("{e:?}")) });
    wait_for("the load at the router", || asked(&fake, "POST /models/load")).await;
    r.lm.restart_router().await;
    assert_eq!(pid_of(&r), Some(first), "the Load is not cut");
    assert!(r.lm.router.st.lock().unwrap().pending_restart, "the restart waits for it");
    fake.release();
    load.await.unwrap().unwrap();
    wait_for("the restart after the Load", || pid_of(&r).is_some_and(|p| p != first) && state_of(&r) == RState::Running).await;
    r.lm.shutdown().await;
}

#[tokio::test]
async fn a_measurement_that_waits_for_the_answer_holds_a_restart_until_it_ends() {
    let (r, fake, _log, _bins) = router_rig(STAYS, &["tiny"], Duration::ZERO).await;
    let path = put_model(&r, "x/tiny.gguf");
    r.lm.ensure_router().await.unwrap();
    let first = pid_of(&r).unwrap();
    fake.hold();
    let lm = r.lm.clone();
    let raw = path.display().to_string();
    let measure = tokio::spawn(async move { lm.measure_now(&raw).await.map(|m| m.tokens_per_second).map_err(|e| format!("{e:?}")) });
    wait_for("the measurement at the router", || asked(&fake, "POST /v1/chat/completions")).await;
    r.lm.restart_router().await;
    assert_eq!(pid_of(&r), Some(first), "the measurement is not cut");
    assert!(r.lm.router.st.lock().unwrap().pending_restart, "the restart waits for it");
    fake.release();
    assert_eq!(measure.await.unwrap().unwrap(), 42.3);
    wait_for("the restart after the measurement", || pid_of(&r).is_some_and(|p| p != first) && state_of(&r) == RState::Running).await;
    r.lm.shutdown().await;
}

#[tokio::test]
async fn the_address_goes_the_moment_the_process_ends_even_while_a_model_process_holds_its_stderr() {
    // The child leaves a process behind that keeps its stderr open (as a model worker does) for longer than the 2 s drain.
    let (r, _fake, _log, _bins) = router_rig("sleep 3 &\ntrap 'exit 0' TERM\nwhile true; do sleep 0.1; done", &["tiny"], Duration::ZERO).await;
    put_model(&r, "x/tiny.gguf");
    r.lm.ensure_router().await.unwrap();
    let pid = pid_of(&r).unwrap();
    std::process::Command::new("kill").args(["-KILL", &pid.to_string()]).status().unwrap();
    wait_for("the process reaped", || !std::path::Path::new(&format!("/proc/{pid}")).exists()).await;
    let gone = std::time::Instant::now();
    wait_for("the address withdrawn", || r.lm.router_access().is_none_or(|_| pid_of(&r) != Some(pid))).await;
    assert!(gone.elapsed() < Duration::from_millis(1500), "not after the stderr drain: {:?}", gone.elapsed());
    r.lm.shutdown().await;
}

#[tokio::test]
async fn a_running_router_stays_running_on_the_page_when_its_binary_is_refused_later() {
    let (r, _fake, _log, bins) = router_rig(STAYS, &["tiny"], Duration::ZERO).await;
    put_model(&r, "x/tiny.gguf");
    r.lm.ensure_router().await.unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(bins.path(), std::fs::Permissions::from_mode(0o777)).unwrap(); // not a program
    let view = r.lm.router_view().await;
    assert_eq!(view["state"], "running", "{view}");
    assert!(view["error"].as_str().unwrap().contains("by other users"), "the reason is shown: {view}");
    std::fs::set_permissions(bins.path(), std::fs::Permissions::from_mode(0o700)).unwrap(); // not a program
    r.lm.shutdown().await;
}
