//! Running kubectl (kubernetes.md section 4), against the fake.

use serde_json::json;

use super::fake::{ctx, rig, view, MARKER};
use super::kubeconfig::{Contexts, SignIn};

#[tokio::test]
async fn the_environment_is_cleared_but_for_five_variables() {
    let r = rig(true);
    r.answer("get_nodes", r#"{"kind":"List","items":[]}"#);
    let (text, bad) = r.run(json!({"action": "list", "kind": "node"})).await;
    assert!(!bad, "{text}");
    let env = r.environment();
    // `PWD`, `SHLVL` and `_` are the shell's of the fake itself, `OLDPWD` too on some.
    let names: Vec<&str> = env.lines().filter_map(|l| l.split_once('=')).map(|(k, _)| k).filter(|k| !matches!(*k, "PWD" | "SHLVL" | "_" | "OLDPWD")).collect();
    let mut sorted = names.clone();
    sorted.sort_unstable();
    assert_eq!(sorted, ["HOME", "KUBECONFIG", "KUBECTL_KUBERC", "LC_ALL", "PATH"], "{env}");
    let file = std::fs::canonicalize(r.dir.path().join("kubeconfig.yaml")).unwrap();
    assert!(env.contains("KUBECTL_KUBERC=false\n") && env.contains("PATH=/usr/bin:/bin\n") && env.contains(&format!("KUBECONFIG={}\n", file.display())), "{env}");
    // The look at the file first, then the read, both on the listed file.
    let calls = r.calls();
    assert_eq!(calls.len(), 2);
    assert_eq!(calls[0], ["config".to_string(), "view".into(), "--output=json".into(), format!("--kubeconfig={}", file.display())]);
    assert_eq!(calls[1][..2], ["get", "nodes"]);
    assert!(calls[1].contains(&format!("--kubeconfig={}", file.display())));
}

#[tokio::test]
async fn a_cloud_sign_in_is_refused_before_the_cluster() {
    let r = rig(true);
    let (text, bad) = r.run(json!({"action": "list", "kind": "node", "cluster": "cloud"})).await;
    assert!(bad && text.contains("needs cloud sign-in, not supported yet") && text.contains("Nothing was sent to the cluster."), "{text}");
    assert!(r.sent().is_empty(), "{:?}", r.sent());
    let file = r.dir.path().join("kubeconfig.yaml").display().to_string();
    for (context, why) in [("old-gke", "needs cloud sign-in"), ("orphan", "names a user the kubeconfig does not have"), ("gone", "has no context 'gone'. It has: default, arn:aws:eks:eu-west-1:1234:cluster/shop, old-gke, orphan")] {
        r.patch(json!({"kube": {"clusters": [{"name": "home", "kubeconfig": file, "context": context}]}}));
        let (text, bad) = r.run(json!({"action": "list", "kind": "node"})).await;
        assert!(bad && text.contains(why), "{context}: {text}");
    }
    assert!(r.sent().is_empty());
}

#[test]
fn the_sign_in_is_read_from_the_view_and_no_error_quotes_it() {
    let all = Contexts::parse(&view().to_string()).unwrap();
    assert_eq!(all.sign_in("default"), Ok(SignIn::InFile), "a null exec is none");
    assert_eq!(all.sign_in("old-gke"), Ok(SignIn::Helper));
    assert!(!format!("{all:?}").contains(MARKER));
    // Two users of one name: the helper counts.
    let mut twice = view();
    twice["users"].as_array_mut().unwrap().push(json!({"name": "file", "user": {"exec": {"command": "x"}}}));
    assert_eq!(Contexts::parse(&twice.to_string()).unwrap().sign_in("default"), Ok(SignIn::Helper));
    for broken in [format!("{{\"users\": \"{MARKER}\"}}"), format!("not json {MARKER}")] {
        assert!(!Contexts::parse(&broken).unwrap_err().contains(MARKER));
    }
    assert!(Contexts::parse(r#"{"contexts": null, "users": null}"#).unwrap().sign_in("default").unwrap_err().contains("It has: none"));
}

#[tokio::test]
async fn a_kubeconfig_kubectl_cannot_read_is_refused_without_its_words() {
    let r = rig(true);
    r.answer("config_view.err", &format!("error loading config: yaml: token: {MARKER}"));
    r.answer("config_view.code", "1");
    let (text, bad) = r.run(json!({"action": "list", "kind": "node"})).await;
    assert!(bad && text.contains("kubectl cannot read the kubeconfig") && !text.contains("yaml: token"), "{text}");
    assert!(r.sent().is_empty());
}

#[tokio::test]
async fn an_answer_that_is_too_big_ends_the_program_and_says_what_to_do() {
    let r = rig(true);
    r.answer("get_nodes", "");
    r.answer("get_nodes.sh", "/usr/bin/yes xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx");
    let (text, bad) = r.run(json!({"action": "list", "kind": "node"})).await;
    assert!(bad && text.contains("too much output"), "{text}");
}

#[tokio::test]
async fn a_failure_is_kubectls_first_words_without_a_secret_and_cut() {
    let r = rig(true);
    r.answer("get_nodes.err", &format!("error: Authorization: Bearer {MARKER}\nThe connection to https://u:{MARKER}@h was refused \u{1b}[31m{}", "x ".repeat(400)));
    r.answer("get_nodes.code", "1");
    let (text, bad) = r.run(json!({"action": "list", "kind": "node"})).await;
    assert!(bad && text.contains("kubectl reports: error: Authorization:") && text.contains("was refused") && text.starts_with(super::text::FENCE), "{text}");
    assert!(text.len() < 700 && !text.contains('\u{1b}'), "{text}");
}

#[tokio::test]
async fn without_a_kubectl_the_sentence_says_what_the_owner_does() {
    let r = rig(true);
    let cell: crate::web::SettingsCell = Default::default();
    let _ = cell.set(r.settings.clone());
    let kube = super::Kube::with_finder(cell, Box::new(|_| Err("kubectl is not installed".into())));
    let out = kagent_core::tool::Tool::call(&super::tool::KubeTool::new(kube), json!({"action": "list", "kind": "node"}), ctx()).await.unwrap();
    assert!(out.is_error && out.content.contains("kubectl is not installed"), "{}", out.content);
    assert!(r.calls().is_empty());
}
