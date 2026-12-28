//! routes.md section 12: which rule applies to a folder, and the provider client under a rule. The fakes are on loopback and record
//! every request; the "remote" one has a name that needs a lookup (not local by `is_local_url`), which the test's own HTTP client
//! resolves to loopback.

use std::collections::BTreeMap;
use std::sync::atomic::Ordering;
use std::sync::Arc;

use kagent_core::model::{ModelClient, CALL_PROJECT};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use super::*;
use crate::client::tests::{request_for, serve_seen, sse_answer};
use crate::client::ProvidersClient;
use crate::config::ModelConfigPatch;

fn row(id: &str) -> crate::config::ModelEntry {
    crate::config::ModelEntry { id: id.into(), name: String::new(), enabled: true, roles: vec!["chat".into()], smart: true, config: ModelConfigPatch::default(), api_type: None, details: None, capabilities: Default::default(), roles_pinned: false, router_wrote: None, tags: Default::default() }
}

fn rules(entries: &[(&str, ProjectRule)]) -> BTreeMap<String, ProjectRule> {
    entries.iter().map(|(k, r)| (k.to_string(), r.clone())).collect()
}

fn local_only() -> ProjectRule {
    ProjectRule { mode: RuleMode::LocalOnly, ..Default::default() }
}

#[test]
fn a_symlink_dots_and_a_subfolder_get_the_projects_rule_and_a_sibling_with_the_same_prefix_does_not() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("acme");
    std::fs::create_dir_all(project.join("src/deep")).unwrap();
    std::fs::create_dir_all(dir.path().join("acme-old")).unwrap();
    std::os::unix::fs::symlink(&project, dir.path().join("link")).unwrap();
    let key = std::fs::canonicalize(&project).unwrap().display().to_string();
    let r = rules(&[(&key, local_only())]);
    for folder in [key.clone(), format!("{}/link", dir.path().display()), format!("{key}/src/../src/deep"), format!("{key}/src/deep"), format!("{key}/not-made-yet")] {
        assert_eq!(find(&r, &folder).map(|a| a.folder), Some(key.clone()), "{folder}");
    }
    for folder in [format!("{}/acme-old", dir.path().display()), dir.path().display().to_string(), String::new()] {
        assert!(find(&r, &folder).is_none(), "{folder}");
    }
    // The deepest rule wins: the owner's own rule for a subfolder.
    let sub = format!("{key}/src");
    let r = rules(&[(&key, local_only()), (&sub, ProjectRule::default())]);
    assert_eq!(find(&r, &format!("{key}/src/deep")).map(|a| a.rule.mode), Some(RuleMode::Any));
    assert_eq!(find(&r, &key).map(|a| (a.rule.mode, a.name())), Some((RuleMode::LocalOnly, "acme".to_string())));
}

struct Rig {
    _dir: tempfile::TempDir,
    store: Arc<ProviderStore>,
    client: ProvidersClient,
    local: (Arc<std::sync::atomic::AtomicUsize>, Arc<std::sync::Mutex<Vec<String>>>),
    remote: (Arc<std::sync::atomic::AtomicUsize>, Arc<std::sync::Mutex<Vec<String>>>),
}

/// Provider `custom` (L) at a loopback address, `custom-2` (R) at `remote.test` (a name: not local), each with model `m`; R has a
/// named credential `work`.
async fn rig(rule: Option<ProjectRule>) -> Rig {
    let dir = tempfile::tempdir().unwrap();
    let store = Arc::new(ProviderStore::load(dir.path().join("providers.json"), ProviderStore::builtin_catalog().unwrap(), &[]).unwrap());
    let (local_base, lh, ls) = serve_seen(sse_answer("")).await;
    let (remote_loopback, rh, rs) = serve_seen(sse_answer("")).await;
    let port: u16 = remote_loopback.trim_start_matches("http://127.0.0.1:").trim_end_matches("/v1").parse().unwrap();
    for (name, base) in [("L", local_base.clone()), ("R", format!("http://remote.test:{port}/v1"))] {
        let p = store.add_from_template("custom", Some(name.into()), Some(base), Some("k-secret-0001".into()), Default::default(), None).unwrap();
        store.update(&p.id, |p| p.models = vec![row("m")]).unwrap();
    }
    store.add_credential("custom-2", "work", "k-work-secret-0002").unwrap();
    let held = rule.map(|r| rules(&[("/w/acme", r)])).unwrap_or_default();
    store.set_rule_source(Arc::new(move |folder| Ok(find_lexical(&held, folder))));
    let http = reqwest::Client::builder().resolve("remote.test", ([127, 0, 0, 1], port).into()).build().unwrap();
    let client = ProvidersClient::new(store.clone()).with_http(http);
    Rig { _dir: dir, store, client, local: (lh, ls), remote: (rh, rs) }
}

/// `find` for folders that do not exist (`/w/acme`): the lexical form is the canonical one.
fn find_lexical(rules: &BTreeMap<String, ProjectRule>, folder: &str) -> Option<Applied> {
    find(rules, folder)
}

async fn ask(rig: &Rig, model: &str, project: Option<&str>) -> anyhow::Result<String> {
    let (tx, _rx) = mpsc::unbounded_channel();
    let request = request_for(model);
    let call = rig.client.complete(request, tx, CancellationToken::new());
    let r = CALL_PROJECT.scope(project.map(str::to_string), call).await;
    r.map(|a| a.text)
}

#[tokio::test]
async fn under_local_only_the_remote_provider_records_nothing_and_the_local_one_answers() {
    let r = rig(Some(local_only())).await;
    let e = ask(&r, "custom-2::m", Some("/w/acme/src")).await.unwrap_err().to_string();
    assert!(e.starts_with("not sent: project acme allows only local providers; m is at R (http://remote.test:"), "{e}");
    assert!(!e.contains("secret"), "{e}");
    assert_eq!(r.remote.0.load(Ordering::SeqCst), 0, "the refused provider got no connection");
    assert!(r.remote.1.lock().unwrap().is_empty());
    assert_eq!(ask(&r, "custom::m", Some("/w/acme")).await.unwrap(), "hello");
    assert_eq!(r.local.0.load(Ordering::SeqCst), 1);
    assert!(r.local.1.lock().unwrap()[0].contains("\"hi\""), "the allowed one got the body");
}

#[tokio::test]
async fn a_request_with_no_project_or_of_another_project_is_not_restricted() {
    let r = rig(Some(local_only())).await;
    assert_eq!(ask(&r, "custom-2::m", None).await.unwrap(), "hello");
    assert_eq!(ask(&r, "custom-2::m", Some("/w/other")).await.unwrap(), "hello");
    assert_eq!(ask(&r, "custom-2::m", Some("/w/acme-old")).await.unwrap(), "hello");
    assert_eq!(r.remote.0.load(Ordering::SeqCst), 3);
}

#[tokio::test]
async fn any_is_todays_behaviour() {
    let r = rig(Some(ProjectRule::default())).await;
    assert_eq!(ask(&r, "custom-2::m", Some("/w/acme")).await.unwrap(), "hello");
    assert_eq!(r.remote.0.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn an_allow_list_by_provider_and_by_named_credential() {
    let r = rig(Some(ProjectRule { mode: RuleMode::Allow, providers: vec!["custom-2#work".into()], coders: vec![] })).await;
    // The provider's own key is not the named one: refused, nothing sent.
    let e = ask(&r, "custom-2::m", Some("/w/acme")).await.unwrap_err().to_string();
    assert!(e.starts_with("not sent: project acme allows only R (work); m is at R ("), "{e}");
    let e = ask(&r, "custom::m", Some("/w/acme")).await.unwrap_err().to_string();
    assert!(e.contains("m is at L ("), "{e}");
    assert_eq!((r.remote.0.load(Ordering::SeqCst), r.local.0.load(Ordering::SeqCst)), (0, 0));
    assert_eq!(ask(&r, "custom-2#work::m", Some("/w/acme")).await.unwrap(), "hello");
    assert_eq!(r.remote.0.load(Ordering::SeqCst), 1);
    assert!(r.remote.1.lock().unwrap()[0].contains("k-work-secret-0002"), "the named key was the one used");
    // A plain id allows every key of the provider; an id that names no provider allows nothing.
    let applied = Applied { folder: "/w/acme".into(), rule: ProjectRule { mode: RuleMode::Allow, providers: vec!["custom-2".into(), "gone".into()], coders: vec![] } };
    let p = r.store.provider("custom-2").unwrap();
    assert!(allows(&applied.rule, &p, None) && allows(&applied.rule, &p, Some("work")));
    assert!(!allows(&applied.rule, &r.store.provider("custom").unwrap(), None));
    assert_eq!(rule_words(&applied, &r.store), "allows only R, gone");
}

#[tokio::test]
async fn rules_that_cannot_be_read_refuse_every_request_of_a_project_and_no_other() {
    let r = rig(None).await;
    r.store.set_rule_source(Arc::new(|_| Err("projectRules: bad".into())));
    let e = ask(&r, "custom::m", Some("/w/acme")).await.unwrap_err().to_string();
    assert!(e.starts_with("not sent: the project rules cannot be read"), "{e}");
    assert_eq!(r.local.0.load(Ordering::SeqCst), 0);
    assert_eq!(ask(&r, "custom::m", None).await.unwrap(), "hello");
}

#[tokio::test]
async fn a_route_is_refused_only_when_none_of_its_entries_is_allowed() {
    let r = rig(Some(local_only())).await;
    let entries = Arc::new(std::sync::Mutex::new(vec!["custom-2::m".to_string(), "custom::m".to_string()]));
    let held = entries.clone();
    r.store.set_route_source(Arc::new(move |name| (name == "main").then(|| held.lock().unwrap().clone())));
    assert_eq!(r.store.project_refusal("/w/acme", "route::main"), None);
    *entries.lock().unwrap() = vec!["custom-2::m".to_string()];
    assert!(r.store.project_refusal("/w/acme", "route::main").is_some_and(|w| w.starts_with("not sent: project acme")));
    assert_eq!(r.store.project_refusal("/w/other", "route::main"), None);
    // The client checks what the route resolved to, not the route.
    let e = ask(&r, "route::main", Some("/w/acme")).await.unwrap_err().to_string();
    assert!(e.starts_with("not sent:"), "{e}");
    assert_eq!(r.remote.0.load(Ordering::SeqCst), 0);
}

#[test]
fn a_coder_is_allowed_only_by_name_under_a_rule() {
    let mut rule = local_only();
    assert!(!allows_coder(&rule, "claude-edit"));
    rule.coders.push(CoderAllow { profile: "claude-edit".into(), sends_to: "Anthropic, work".into() });
    assert!(allows_coder(&rule, "claude-edit") && !allows_coder(&rule, "codex-edit"));
    assert!(allows_coder(&ProjectRule::default(), "codex-edit"));
}
