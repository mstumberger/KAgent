//! resources.md section 3a on KAgent's own router (the fake one): a sleeping model is unloaded after `idleMinutes`.

use std::time::{Duration, Instant};

use super::tests_router::{put_model, router_rig, wait_for, STAYS};
use crate::resources::sleeper::Sleeper;

#[tokio::test]
async fn a_sleeping_model_of_kagents_own_router_is_unloaded_after_the_idle_time() {
    let (r, fake, _log, _bins) = router_rig(STAYS, &["tiny"], Duration::from_millis(10)).await;
    put_model(&r, "x/tiny.gguf");
    r.lm.router_load("tiny").await.unwrap();
    wait_for("loaded", || fake.status("tiny").as_deref() == Some("loaded")).await;
    let sleeper = Sleeper::new(r.lm.clone());
    let later = |minutes: u64| Instant::now() + Duration::from_secs(minutes * 60);
    assert!(sleeper.run_due(later(11)).await.is_empty(), "a loaded model stays");
    fake.inner.lock().unwrap().models.insert("tiny".into(), "sleeping".into());
    assert_eq!(sleeper.run_due(later(17)).await, ["tiny"]);
    assert_eq!(fake.status("tiny").as_deref(), Some("unloaded"));
    assert_eq!(sleeper.next(), None, "nothing tracked, no timer");
    assert!(!fake.seen().iter().any(|(w, _)| w.contains("slots")));
    r.lm.shutdown().await;
}
