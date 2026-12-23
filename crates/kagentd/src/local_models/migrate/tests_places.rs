//! Which places a model may be moved into, what a change made while the move runs does, and what keeps the Ollama provider on
//! (local-models.md section 13D.3 steps 6 and 8), against the same rig as apply.


use serde_json::json;

use super::apply::sh_quote;
use super::http::test_click;
use super::run::State;
use super::tests_apply::{apply_rig, report_model, run_through, setting};
use super::tests_plan::patch;
use super::undo::UndoReq;
use super::super::tests_router::wait_for;

fn ref_row<'a>(run: &'a super::run::Run, at: &str) -> &'a serde_json::Value {
    run.report.as_ref().unwrap().refs.iter().find(|r| r["at"] == at).unwrap_or_else(|| panic!("{at} in {:?}", run.report.as_ref().unwrap().refs))
}

#[tokio::test]
async fn a_route_entry_is_a_vision_place_when_a_vision_setting_names_the_route() {
    use super::fake_store::{gguf, layer};
    use super::store::MODEL;
    use super::tests_plan::ollama_row;
    let a = apply_rig().await;
    // A model whose projector is merged into its file: Ollama reads images with it, the router row has no vision role.
    let w = gguf("gemma3", "gemma", true, None);
    let h = a.store.blob(&w);
    a.store.manifest("manifests", ["registry.ollama.ai", "library", "gemma3", "latest"], vec![layer(MODEL, &h, w.len())], json!({}));
    let mut row = ollama_row("gemma3:latest", None);
    row.roles = vec!["chat".into(), "vision".into()];
    row.config.supports_image = Some(true);
    a.r.providers.update("ollama", |p| p.models.push(row)).unwrap();
    for m in a.r.lm.migrate_preview(None).await.models.iter().filter_map(|m| m.preset_id.clone()) {
        a.fake.inner.lock().unwrap().models.entry(m).or_insert_with(|| "unloaded".into());
    }
    patch(&a.r, json!({
        "visionModel": "route::eyes",
        "fastModel": "route::talk",
        "routing": {"routes": {
            "eyes": {"job": "vision", "entries": [{"model": "ollama::gemma3:latest"}]},
            "talk": {"job": "chat", "entries": [{"model": "ollama::qwen4:35b"}]}
        }}
    }));
    let p = a.r.lm.migrate_preview(None).await;
    let row = |at: &str| p.refs.iter().find(|r| r.at == at).unwrap().clone();
    assert!(row("routing.routes.eyes.entries[0].model").new.is_none(), "{:?}", row("routing.routes.eyes.entries[0].model"));
    assert!(row("routing.routes.eyes.entries[0].model").why.contains("merged projector"));
    assert!(row("routing.routes.talk.entries[0].model").new.is_some());
    let run = run_through(&a, false).await;
    assert_eq!(run.state, State::Done, "{run:?}");
    assert_eq!(ref_row(&run, "routing.routes.eyes.entries[0].model")["result"], "kept");
    assert_eq!(setting(&a, "routing.routes.eyes.entries")[0]["model"], json!("ollama::gemma3:latest"), "a model that reads no images stays out of a vision route");
    // The rest was saved: one place that cannot take the model no longer sinks the patch.
    let router = a.r.providers.kagent_router().unwrap().id;
    let id = report_model(&run, "qwen4:35b")["presetId"].as_str().unwrap().to_string();
    assert_eq!(setting(&a, "routing.routes.talk.entries")[0]["model"], json!(format!("{router}::{id}")), "{:?}", run.report.as_ref().unwrap().refs);
    assert!(setting(&a, "chatModel").as_str().unwrap().starts_with(&format!("{router}::")));
}

#[tokio::test]
async fn a_setting_the_owner_changes_while_the_move_runs_is_left_and_the_others_go_on() {
    let a = apply_rig().await;
    let r = a.r.settings.clone();
    *a.r.lm.migrations.cfg.between.lock().unwrap() = Some(Box::new(move || {
        r.write().unwrap().patch(json!({"chatModel": "openai::mine"})).unwrap();
    }));
    let run = run_through(&a, false).await;
    assert_eq!(run.state, State::Done, "{run:?}");
    assert_eq!(setting(&a, "chatModel"), json!("openai::mine"), "the owner's change is not overwritten");
    let row = ref_row(&run, "chatModel");
    assert_eq!(row["result"], "left");
    assert!(row["why"].as_str().unwrap().contains("changed meanwhile"), "{row}");
    let router = a.r.providers.kagent_router().unwrap().id;
    assert!(setting(&a, "visionModel").as_str().unwrap().starts_with(&format!("{router}::")), "the other key went on");
}

#[tokio::test]
async fn an_undo_leaves_a_setting_the_owner_changed_while_it_ran() {
    let a = apply_rig().await;
    let run = run_through(&a, false).await;
    let r = a.r.settings.clone();
    *a.r.lm.migrations.cfg.between.lock().unwrap() = Some(Box::new(move || {
        r.write().unwrap().patch(json!({"chatModel": "openai::mine"})).unwrap();
    }));
    a.r.lm.migrate_undo(test_click(), a.host.clone(), &run.id, UndoReq::default()).await.unwrap();
    wait_for("the undo to end", || a.r.lm.migrations.active.lock().unwrap().is_none()).await;
    let run = a.r.lm.run_view(&run.id).unwrap();
    assert_eq!(setting(&a, "chatModel"), json!("openai::mine"));
    assert_eq!(setting(&a, "visionModel"), json!("ollama::qwen2.5vl:7b"), "the others are put back");
    let rows = run.report.as_ref().unwrap().undo.clone();
    assert!(rows.iter().any(|u| u["what"] == "chatModel" && u["result"] == "left" && u["why"].as_str().unwrap().contains("changed meanwhile")), "{rows:?}");
}

#[tokio::test]
async fn a_model_that_stays_on_ollama_keeps_its_provider_on_and_the_report_says_which() {
    let a = apply_rig().await;
    // Nothing names the provider any more, but one of its models cannot be loaded by the router.
    patch(&a.r, json!({"memory": {"embeddingModel": "openai::text-embedding-3-small"}}));
    let p = a.r.lm.migrate_preview(None).await;
    let id = p.models.iter().find(|m| m.name == "qwen4:35b").unwrap().preset_id.clone().unwrap();
    a.fake.fail_load(&id);
    let run = run_through(&a, false).await;
    assert_eq!(run.state, State::Done, "{run:?}");
    assert!(a.r.providers.provider("ollama").unwrap().enabled, "a model of it did not move: it stays on");
    let prov = &run.report.as_ref().unwrap().providers[0];
    assert_eq!(prov["disabled"], false);
    assert!(prov["keptBy"].to_string().contains("model qwen4:35b stays on Ollama"), "{prov}");
}

#[test]
fn a_file_name_with_a_quote_is_quoted_for_the_shell_in_the_restore_command() {
    assert_eq!(sh_quote("/a/it's.md"), r"'/a/it'\''s.md'");
    assert_eq!(sh_quote("plain"), "'plain'");
    assert_eq!(sh_quote("a b;rm -rf x"), "'a b;rm -rf x'");
}

#[tokio::test]
async fn the_restore_commands_quote_a_profile_whose_name_holds_a_quote() {
    let a = apply_rig().await;
    std::fs::write(a.r.lm.dirs.config.join("agents/it's.md"), "---\nname: q\nmodel: ollama::qwen4:35b\n---\n").unwrap();
    let run = run_through(&a, false).await;
    assert_eq!(run.state, State::Done, "{run:?}");
    let restore = &run.report.as_ref().unwrap().restore;
    let cmd = restore.iter().find(|c| c.contains("it'\\''s.md")).unwrap_or_else(|| panic!("{restore:?}"));
    assert!(cmd.starts_with("cp -p '") && cmd.ends_with("it'\\''s.md'"), "{cmd}");
}
