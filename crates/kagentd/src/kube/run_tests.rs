//! Running kubectl (kubernetes.md section 4), against the fake.

use std::path::Path;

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
    // The look at the file first, then the read, both on one copy (its own test below).
    let calls = r.calls();
    assert_eq!(calls.len(), 2);
    let file = calls[0][3].strip_prefix("--kubeconfig=").unwrap();
    assert_eq!(calls[0][..3], ["config", "view", "--output=json"]);
    assert!(env.contains("KUBECTL_KUBERC=false\n") && env.contains("PATH=/usr/bin:/bin\n") && env.contains(&format!("KUBECONFIG={file}\n")), "{env}");
    assert_eq!(calls[1][..2], ["get", "nodes"]);
    assert!(calls[1].contains(&format!("--kubeconfig={file}")));
}

/// L1 of the review: what was checked is what is used, also when the listed file changes in between; and nothing of it stays.
#[tokio::test]
async fn both_calls_use_one_private_copy_that_is_removed() {
    let r = rig(true);
    let listed = r.dir.path().join("kubeconfig.yaml");
    std::fs::write(&listed, "first").unwrap();
    let d = r.dir.path().display();
    let look = |n: &str| format!("f=$KUBECONFIG; cat \"$f\" > '{d}/seen{n}'; stat -c '%a' \"$f\" \"${{f%/*}}\" > '{d}/mode{n}'; echo second > '{d}/kubeconfig.yaml'");
    r.answer("config_view.sh", &look("1"));
    r.answer("get_nodes.sh", &look("2"));
    r.answer("get_nodes", r#"{"kind":"List","items":[]}"#);
    let (text, bad) = r.run(json!({"action": "list", "kind": "node"})).await;
    assert!(!bad, "{text}");
    let read = |n: &str| std::fs::read_to_string(r.dir.path().join(n)).unwrap();
    assert_eq!((read("seen1"), read("seen2")), ("first".into(), "first".into()));
    assert_eq!((read("mode1"), read("mode2")), ("600\n700\n".into(), "600\n700\n".into()));
    for call in r.calls() {
        let used = call.iter().find_map(|a| a.strip_prefix("--kubeconfig=")).unwrap();
        let folder = Path::new(used).parent().unwrap();
        assert!(used != listed.to_str().unwrap() && !folder.exists(), "{used} is still there");
    }
}

/// H2 and L1 of the review: a field that makes kubectl read another file. `tokenFile` is sent to the server the file names.
#[tokio::test]
async fn a_kubeconfig_that_reads_a_token_file_or_a_relative_path_is_refused_before_the_cluster() {
    let r = rig(true);
    r.answer("get_nodes", r#"{"kind":"List","items":[]}"#);
    let list = json!({"action": "list", "kind": "node"});
    for (part, key, value, why) in [
        ("user", "tokenFile", "/home/o/.config/kagent/token", "tokenFile"),
        ("user", "client-key", "key.pem", "relative path"),
        ("user", "client-certificate", "../cert.pem", "relative path"),
        ("cluster", "certificate-authority", "ca.pem", "relative path"),
    ] {
        let mut v = view();
        v[format!("{part}s")][0][part][key] = json!(value);
        r.answer("config_view", &v.to_string());
        let (text, bad) = r.run(list.clone()).await;
        assert!(bad && text.contains(why) && text.contains("Nothing was sent to the cluster.") && !text.contains(value), "{key}: {text}");
        let (text, _) = r.run(json!({"action": "clusters"})).await;
        assert!(text.contains(why), "{key}: {text}");
    }
    assert!(r.sent().is_empty(), "{:?}", r.sent());
    // As minikube writes them: absolute paths of a certificate and its key.
    let mut v = view();
    v["users"][0]["user"]["client-key"] = json!("/home/o/.minikube/client.key");
    v["clusters"][0]["cluster"]["certificate-authority"] = json!("/home/o/.minikube/ca.crt");
    r.answer("config_view", &v.to_string());
    let (text, bad) = r.run(list).await;
    assert!(!bad, "{text}");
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
    let all = Contexts::parse(&view().to_string(), Path::new("/copy")).unwrap();
    assert_eq!(all.sign_in("default"), Ok(SignIn::InFile), "a null exec is none");
    assert_eq!(all.sign_in("old-gke"), Ok(SignIn::Helper));
    assert!(!format!("{all:?}").contains(MARKER));
    // Two users of one name: the helper counts.
    let mut twice = view();
    twice["users"].as_array_mut().unwrap().push(json!({"name": "file", "user": {"exec": {"command": "x"}}}));
    assert_eq!(Contexts::parse(&twice.to_string(), Path::new("/copy")).unwrap().sign_in("default"), Ok(SignIn::Helper));
    // A relative path that kubectl wrote out in full, from the folder of the copy.
    let mut full = view();
    full["users"][0]["user"]["client-key"] = json!("/copy/key.pem");
    assert!(Contexts::parse(&full.to_string(), Path::new("/copy")).unwrap().sign_in("default").unwrap_err().contains("relative path"));
    for broken in [format!("{{\"users\": \"{MARKER}\"}}"), format!("not json {MARKER}")] {
        assert!(!Contexts::parse(&broken, Path::new("/copy")).unwrap_err().contains(MARKER));
    }
    assert!(Contexts::parse(r#"{"contexts": null, "users": null}"#, Path::new("/copy")).unwrap().sign_in("default").unwrap_err().contains("It has: none"));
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
