//! A kubeconfig in the redactor (token-guard.md section 3): its secret values go, its ordinary words stay.

use std::path::PathBuf;
use std::sync::OnceLock;

use super::*;

/// Made up here, from pieces: no secret-shaped literal in the source.
fn token(n: &str) -> String {
    ["q7Zk", "81xw", "Vb3m", "T0sL", n].concat()
}

/// The files as the token guard lists them.
static FILES: OnceLock<Vec<PathBuf>> = OnceLock::new();

fn listed() -> Vec<Credential> {
    FILES.get().into_iter().flatten().map(|p| Credential { path: p.clone(), what: protect::kube::WHAT, folder: false }).collect()
}

#[test]
fn a_kubeconfig_gives_its_secret_values_and_not_its_words() {
    let d = tempfile::tempdir().unwrap();
    let yaml = format!(
        "apiVersion: v1\nkind: Config\nclusters:\n- cluster:\n    certificate-authority-data: QUJDREVGR0hJSktMTU5PUFFS\n    server: https://127.0.0.1:6443\n  name: default\ncontexts:\n- context:\n    cluster: default\n    user: default\n  name: default\ncurrent-context: default\nusers:\n- name: default\n  user:\n    token: {} # from k3s\n    password: \"{}\"\n    client-key-data: '{}'\n- name: flow\n  user: {{token: {}, username: admin}}\n- name: oidc\n  user:\n    auth-provider:\n      config:\n        client-secret: {}\n        id-token: >-\n          {}\n        refresh-token: {}\n",
        token("a1"), token("b2"), token("c3"), token("d4"), token("e5"), token("f6"), token("g7")
    );
    let json = serde_json::json!({"kind": "Config", "clusters": [{"name": "homelab-cluster", "cluster": {"server": "https://10.0.0.5:6443"}}], "users": [{"name": "admin-user", "user": {"token": token("h8"), "client-key-data": token("i9")}}], "id_token": token("j0")});
    let files = [("config", yaml), ("home.json", json.to_string())].map(|(name, text)| {
        std::fs::write(d.path().join(name), text).unwrap();
        d.path().join(name)
    });
    FILES.set(files.to_vec()).unwrap();
    let m = Masker { files: listed, ..Masker::new(Vec::new) };
    for line in [
        "cluster home (context default), the default: can be read",
        "clusters: 3, contexts: 3, current-context: default",
        "apiVersion: v1, kind: Config, name: default, user: default, username: admin",
        "homelab-cluster admin-user https://10.0.0.5:6443 https://127.0.0.1:6443",
        "certificate-authority-data: QUJDREVGR0hJSktMTU5PUFFS",
    ] {
        assert_eq!(m.mask(line), line);
    }
    for n in ["a1", "b2", "c3", "d4", "e5", "f6", "g7", "h8", "i9", "j0"] {
        let out = m.mask(&format!("before {} after", token(n)));
        assert_eq!(out, "before <redacted: the sign-in to a Kubernetes cluster> after", "{n}");
    }
}

#[test]
fn a_key_is_known_encoded_and_decoded_and_short_or_hidden_values_are_not_taken() {
    let body = [token("k1"), token("k2")].concat();
    let pem = format!("-----BEGIN {0}-----\n{body}\n-----END {0}-----\n", ["PRIVATE", "KEY"].join(" "));
    let data = base64(format!("{pem}{}", " ".repeat((3 - pem.len() % 3) % 3)).as_bytes());
    let found = kubeconfig::secrets(&format!("users:\n- user:\n    client-key-data: {data}\n    token: &t !!str {}\n    password: admin\n    secret: REDACTED\n", token("k3")));
    assert_eq!(found, [data, token("k3"), body]);
    assert!(kubeconfig::secrets("contexts:\n- name: token\n  context: {user: secret-admin}\ntokenizer: a-long-word\n").is_empty());
}
