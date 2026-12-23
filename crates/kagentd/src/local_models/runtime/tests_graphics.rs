//! M2 of the second review (13F.9, 13F.12 condition 5): the dry run says, before the click, how much graphics memory another llama-server
//! holds (the same function as the view), and the load test stands back when the free memory is less than its model needs. A fake `/proc`
//! with the owner's router, a fixed `nvidia-smi` answer and fixed cards: nothing real is read, and nothing is sent to the foreign server.

use super::tests_apply::{cuda_facts, rg_with, Rg};
use super::tests_detect::machine;
use super::tests_install::TAG;
use super::Fixed;
use crate::local_models::tests::gpu;
use crate::local_models::Hardware;

/// The owner's router (pid 100) and its model process (101) hold 11636 + 9054 MiB (nvidia-smi's text, from documentation, not recorded).
const APPS: &str = "100, 11636\n101, 9054\n";
const HELD: u64 = 11636 + 9054;

fn with_foreign(g: &Rg) {
    let root = g.r._dir.path().join("proc");
    machine(&root, &g.r.lm.presets_file());
    *g.r.lm.setup.fixed.lock().unwrap() = Some(Fixed { facts: cuda_facts(), proc_root: Some(root), compute_apps: Some(APPS.into()), ..Default::default() });
    // The load test's model is 3 MB, so that its size is more than nothing.
    std::fs::OpenOptions::new().write(true).open(g.r.lm.models_dir().join("x/tiny.gguf")).unwrap().set_len(3 * 1024 * 1024).unwrap();
}

async fn rg_with_free(free_mb: u64) -> Rg {
    rg_with(move |m| m.hardware = Hardware::Fixed { gpu: gpu(24000, free_mb), ram_total_mb: 64000 }).await
}

#[tokio::test]
async fn the_dry_run_says_how_much_graphics_memory_a_foreign_server_holds_as_the_view_does() {
    let g = rg_with_free(3000).await;
    g.publish(TAG);
    with_foreign(&g);
    let (plan, _) = g.plan(TAG).await;
    assert_eq!(plan["foreign"][0]["pid"], 100);
    assert_eq!(plan["foreign"][0]["vramMb"], HELD, "{plan}");
    assert_eq!((plan["foreignHeldMb"].as_u64(), plan["graphicsFreeMb"].as_u64()), (Some(HELD), Some(3000)));
    let note = plan["loadTestNote"].as_str().unwrap();
    assert!(note.contains("20.2 GB") && note.contains("leaves it alone") && note.contains("skipped"), "{note}");
    // The view and the dry run give the same number for the same server.
    assert_eq!(g.r.lm.runtime_view().await["foreign"][0]["vramMb"], plan["foreign"][0]["vramMb"]);
    // Nobody holds memory: no note.
    *g.r.lm.setup.fixed.lock().unwrap() = Some(Fixed { facts: cuda_facts(), ..Default::default() });
    let (none, _) = g.plan(TAG).await;
    assert!(none["loadTestNote"].is_null() && none["foreignHeldMb"] == 0);
}

#[tokio::test]
async fn the_load_test_stands_back_when_a_foreign_server_holds_the_memory_its_model_needs() {
    let g = rg_with_free(1).await;
    g.publish(TAG);
    with_foreign(&g);
    let (_, id) = g.plan(TAG).await;
    g.apply(&id, true).await.unwrap();
    g.settled().await;
    let report = g.r.lm.setup.report.lock().unwrap().clone().unwrap();
    assert_eq!(report["loadTest"]["result"], "skipped", "{report}");
    assert!(report["loadTest"]["why"].as_str().unwrap().contains("not KAgent's") && report["loadTest"]["why"].as_str().unwrap().contains("not run"), "{report}");
    assert_eq!(g.fake.status("tiny").as_deref(), Some("unloaded"), "the model was never loaded next to the foreign server");
    assert!(g.fake.seen().iter().all(|(_, p)| !p.contains("load")), "no load request was sent: {:?}", g.fake.seen());
    assert!(super::install::read_installed(&g.r.lm.llama_layout()).unwrap().is_some(), "the install itself completed");
    assert_eq!(report["router"]["state"], "running");
    assert_eq!(g.ticks.load(std::sync::atomic::Ordering::SeqCst), 1, "a skip for a stated reason does not stop the owner's tick");
    g.r.lm.shutdown().await;
    // With room (or with no foreign server) the test runs.
    let g = rg_with_free(100_000).await;
    g.publish(TAG);
    with_foreign(&g);
    let (_, id) = g.plan(TAG).await;
    g.apply(&id, false).await.unwrap();
    g.settled().await;
    assert_eq!(g.r.lm.setup.report.lock().unwrap().clone().unwrap()["loadTest"]["result"], "passed");
    g.r.lm.shutdown().await;
    let g = rg_with_free(1).await;
    g.publish(TAG);
    let (_, id) = g.plan(TAG).await;
    g.apply(&id, false).await.unwrap();
    g.settled().await;
    assert_eq!(g.r.lm.setup.report.lock().unwrap().clone().unwrap()["loadTest"]["result"], "passed", "no foreign server: nothing to stand back for");
    g.r.lm.shutdown().await;
}
