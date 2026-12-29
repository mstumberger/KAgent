//! `settings.kube` (kubernetes.md section 3).

use serde_json::{json, Value};

use super::settings::*;
use crate::settings::Settings;

fn one(over: Value) -> Value {
    let mut c = json!({"name": "home", "kubeconfig": "/tmp/k.yaml", "context": "default"});
    c.as_object_mut().unwrap().extend(over.as_object().unwrap().clone());
    json!({"kube": {"clusters": [c]}})
}

fn refused(patch: Value) -> String {
    Settings::defaults().patch(patch.clone()).map(|_| panic!("accepted: {patch}")).unwrap_err().to_string()
}

#[test]
fn it_is_off_by_default_and_the_switch_needs_a_cluster() {
    let mut s = Settings::defaults();
    assert_eq!(s.kube_config(), KubeSection::default());
    assert!(!s.kube_config().active());
    assert!(refused(json!({"kube": {"enabled": true}})).contains("add a cluster before switching it on"));
    s.patch(one(json!({}))).unwrap();
    assert!(!s.kube_config().active(), "a cluster alone switches nothing on");
    s.patch(json!({"kube": {"enabled": true}})).unwrap();
    assert!(s.kube_config().active());
    assert!(s.patch(json!({"kube": {"clusters": []}})).is_err(), "the last cluster is not taken away while it is on");
}

#[test]
fn every_rule_refuses_its_bad_value() {
    for (patch, why) in [
        (one(json!({"name": ""})), "the name is empty"),
        (one(json!({"name": "Home"})), "is not valid"),
        (one(json!({"name": "-x"})), "may not start with '-'"),
        (one(json!({"context": ""})), "the context is empty"),
        (one(json!({"context": "--raw"})), "may not start with '-'"),
        (one(json!({"context": "a b"})), "is not valid"),
        (one(json!({"context": "a\nb"})), "control character"),
        (one(json!({"kubeconfig": "relative.yaml"})), "absolute path"),
        (one(json!({"kubeconfig": "/tmp/../etc/rancher/k3s/k3s.yaml"})), "'..'"),
        (one(json!({"kubeconfig": "/etc/rancher/k3s/k3s.yaml"})), "never reads /etc/rancher"),
        (one(json!({"kubeconfig": "/a:/b"})), "':'"),
        (one(json!({"token": "x"})), "token"),
        (json!({"kube": {"kubectl": "kubectl"}}), "absolute path"),
        (json!({"kube": {"requestTimeoutSec": 0}}), "between 5 and 60"),
        (json!({"kube": {"logs": {"maxLines": 5000}}}), "between 10 and 1000"),
        (json!({"kube": {"logs": {"maxBytes": 1}}}), "between 4096 and 262144"),
        (json!({"kube": {"defaultCluster": "x"}}), "defaultCluster"),
        (json!({"kube": {"changes": {}}}), "changes"),
        (json!({"kube": {"clusters": [{"name": "a", "context": "x"}, {"name": "a", "context": "y"}]}}), "two clusters"),
        (json!({"kube": {"clusters": (0..21).map(|i| json!({"name": format!("c{i}"), "context": "x"})).collect::<Vec<_>>()}}), "at most 20"),
    ] {
        let e = refused(patch.clone());
        assert!(e.contains(why), "{patch}: {e}");
    }
}

#[test]
fn a_context_of_eks_or_gke_is_accepted_and_the_one_cluster_is_the_default() {
    let mut s = Settings::defaults();
    s.patch(one(json!({"context": "arn:aws:eks:eu-west-1:1234:cluster/shop", "production": true}))).unwrap();
    let k = s.kube_config();
    assert_eq!((k.default_name(), k.cluster("home").unwrap().production), (Some("home"), true));
    s.patch(json!({"kube": {"clusters": [{"name": "a", "context": "x"}, {"name": "b", "context": "gke_p_z_c"}]}})).unwrap();
    assert_eq!(s.kube_config().default_name(), None, "two clusters and no default: the call names one");
    assert!(s.kube_config().files().iter().all(|f| f.ends_with(".kube/config")), "no file named: the default one");
}

#[test]
fn the_file_is_checked_again_when_it_is_used() {
    use std::os::unix::fs::PermissionsExt;
    let d = tempfile::tempdir().unwrap();
    let file = d.path().join("k.yaml");
    let raw = file.display().to_string();
    assert!(check_file(&raw).unwrap_err().contains("does not exist"));
    std::fs::write(&file, "x").unwrap();
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600)).unwrap(); // not a program
    assert_eq!(check_file(&raw).unwrap().0, std::fs::canonicalize(&file).unwrap());
    let link = d.path().join("link.yaml");
    std::os::unix::fs::symlink(&file, &link).unwrap();
    assert_eq!(check_file(link.to_str().unwrap()).unwrap().0, std::fs::canonicalize(&file).unwrap(), "a link is followed to what it is");
    assert!(check_file(d.path().to_str().unwrap()).unwrap_err().contains("not a file"));
    for mode in [0o666, 0o620, 0o602] {
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(mode)).unwrap(); // not a program
        assert!(check_file(&raw).unwrap_err().contains("can be written by others"), "{mode:o}");
    }
}

/// L2 of the review: the owner's own file or root's, and nobody else writes it.
#[test]
fn a_kubeconfig_of_another_user_is_refused() {
    for (uid, mode, fine) in [(1000, 0o600, true), (0, 0o644, true), (1001, 0o600, false), (1000, 0o660, false), (0, 0o646, false)] {
        assert_eq!(owned("k", uid, 1000, mode).is_ok(), fine, "{uid} {mode:o}");
    }
}
