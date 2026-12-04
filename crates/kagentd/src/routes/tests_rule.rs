//! routes.md section 12.6: the walk under a project's provider rule. A refused entry is left out with its reason, a route with nothing
//! allowed ends the turn with the rule's sentence before any request, and a rotation after a failure never reaches a refused entry
//! (fake providers that record every request: the refused one records nothing).

use std::sync::{Arc, RwLock};

use kagent_core::agent::routes::WalkAsk;
use kagent_core::agent::routes::Routes;
use kagent_core::protocol::{TurnStatus, Via};
use kagent_providers::ProviderStore;
use serde_json::json;

use super::tests::rig;
use super::RouteBook;
use crate::project_rules::fake::{http_for, Fake};
use crate::project_rules::tests::{agent_over, row};
use crate::settings::Settings;

#[test]
fn a_refused_entry_is_left_out_with_its_reason_and_nothing_allowed_ends_the_turn_with_the_rule() {
    let r = rig();
    let acme = r._dir.path().join("acme");
    std::fs::create_dir_all(&acme).unwrap();
    let acme = std::fs::canonicalize(&acme).unwrap().display().to_string();
    r.settings.write().unwrap().patch(json!({"projectRules": {"rules": {&acme: {"mode": "localOnly"}}}})).unwrap();
    crate::project_rules::install(&r.providers, r.settings.clone());
    r.route("main", "chat", json!([{"model": "custom::m1"}, {"model": "custom-3::m1"}, {"model": "custom-2::m1"}]));
    let walk = |model: &str, fallback: &str, project: Option<&str>| r.book.walk(&WalkAsk { session_id: "s", turn_id: "t", model_ref: model, fallback_ref: fallback, unattended: false, project });
    let w = walk("route::main", "", Some(&acme));
    assert_eq!(w.steps.iter().map(|s| s.model_ref.as_str()).collect::<Vec<_>>(), ["custom-3::m1"], "only the local entry");
    assert_eq!(w.notice.as_deref(), Some("m1 (A) is not allowed by the provider rule of project acme - answering with m1 (L)"));
    let why = r.book.log(Some("s"), Some("t")).into_iter().find(|x| x.kind == "walk").unwrap().why;
    assert!(why.contains("skipped m1 (A): is not allowed by the provider rule of project acme") && why.contains("skipped m1 (B): is not allowed"), "{why}");
    // The old two-entry route, the fallback to a remote model: left out too.
    let w = walk("custom-3::m1", "custom::m1", Some(&acme));
    assert_eq!(w.steps.iter().map(|s| s.model_ref.as_str()).collect::<Vec<_>>(), ["custom-3::m1"]);
    // Nothing allowed: the turn ends with the rule's sentence, before any request.
    r.route("cloud", "chat", json!([{"model": "custom::m1"}, {"model": "custom-2::m1"}]));
    let w = walk("route::cloud", "", Some(&format!("{acme}/src")));
    assert!(w.steps.is_empty(), "{w:?}");
    assert_eq!(w.refuse.as_deref(), Some("not sent: project acme allows only local providers; m1 is at A (https://a.example/v1)"));
    let w = walk("custom::m1", "", Some(&acme));
    assert!(w.steps.is_empty() && w.refuse.as_deref().is_some_and(|t| t.starts_with("not sent: project acme")), "a plain model is not left to fail on its own: {w:?}");
    // Without a project, or in another folder, nothing changes.
    assert_eq!(walk("route::cloud", "", None).steps.len(), 2);
    assert_eq!(walk("route::cloud", "", Some("/elsewhere")).steps.len(), 2);
}

/// A route of: a local provider out of quota, a remote one, another local one; the project allows local providers only.
#[tokio::test]
async fn a_rotation_after_a_failure_skips_the_refused_entry_and_the_remote_provider_records_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let acme = dir.path().join("acme");
    std::fs::create_dir_all(&acme).unwrap();
    let acme = std::fs::canonicalize(&acme).unwrap().display().to_string();
    let (busy, remote, local) = (Fake::busy().await, Fake::start("from remote").await, Fake::start("from local").await);
    let providers = Arc::new(ProviderStore::load(dir.path().join("providers.json"), ProviderStore::builtin_catalog().unwrap(), &[]).unwrap());
    for (name, base) in [("Busy", busy.local()), ("R", remote.remote()), ("L", local.local())] {
        let p = providers.add_from_template("custom", Some(name.into()), Some(base), Some("k-0001".into()), Default::default(), None).unwrap();
        providers.update(&p.id, |p| p.models = vec![row("m")]).unwrap();
    }
    let mut s = Settings::defaults();
    s.patch(json!({"projectRules": {"rules": {&acme: {"mode": "localOnly"}}}, "routing": {"routes": {"main": {"job": "chat", "entries": [{"model": "custom::m"}, {"model": "custom-2::m"}, {"model": "custom-3::m"}]}}}})).unwrap();
    let settings = Arc::new(RwLock::new(s));
    crate::project_rules::install(&providers, settings.clone());
    let book = RouteBook::new(settings.clone(), providers.clone());
    book.install();
    let agent = agent_over(dir.path(), "route::main", &providers, &settings, http_for(remote.port));
    agent.set_routes(book.clone());
    let session = agent.store().create("t").await.unwrap().id;
    agent.set_project(&session, Some(acme.clone())).await.unwrap();
    agent.send(&session, "acme code".into(), Via::Text).await.unwrap();
    let end = agent.wait_idle(&session).await;
    assert_eq!((end.status, end.text.as_str()), (TurnStatus::Completed, "from local"), "{end:?}");
    assert!(busy.count() >= 1, "the first entry was asked and failed");
    assert_eq!(remote.count(), 0, "the rotation went past the refused entry");
    assert!(local.bodies()[0].contains("acme code"));
    // The same route with only the refused entry left usable ends the turn with the rule's sentence.
    settings.write().unwrap().patch(json!({"routing": {"routes": {"main": {"job": "chat", "entries": [{"model": "custom-2::m"}]}}}})).unwrap();
    agent.send(&session, "more acme code".into(), Via::Text).await.unwrap();
    let end = agent.wait_idle(&session).await;
    assert_eq!(end.status, TurnStatus::Failed);
    assert!(end.error.as_deref().is_some_and(|e| e.starts_with("not sent: project acme allows only local providers; m is at R")), "{end:?}");
    assert_eq!(remote.count(), 0);
    // Outside the project the same route answers from the remote provider: the rule is per project.
    let other = agent.store().create("t").await.unwrap().id;
    agent.send(&other, "hello".into(), Via::Text).await.unwrap();
    assert_eq!(agent.wait_idle(&other).await.text, "from remote");
    assert_eq!(remote.count(), 1);
}
