//! The argument lists (kubernetes.md section 4): every row the table can make is made here, and none holds anything it must not.

use std::path::Path;

use serde_json::{json, Value};

use super::argv::{config_view, read, Target};
use super::settings::KubeSection;
use super::table::{check, Plan, ACTIONS, KINDS, VERBS};

fn cfg() -> KubeSection {
    serde_json::from_value(json!({"enabled": true, "clusters": [{"name": "home", "kubeconfig": "/tmp/k.yaml", "context": "default"}]})).unwrap()
}

fn target() -> Target<'static> {
    Target { file: Path::new("/tmp/k.yaml"), context: "default", timeout_sec: 15 }
}

/// Every input the table accepts, over all actions, kinds, places and switches.
fn plans() -> Vec<(Value, Plan)> {
    let places = [json!({}), json!({"namespace": "shop"}), json!({"all_namespaces": true})];
    let extras = [json!({}), json!({"name": "web-1"}), json!({"name": "web-1", "container": "app", "previous": true, "tail": 5, "since_minutes": 10}), json!({"warnings_only": false}), json!({"name": "web-1", "warnings_only": false}), json!({"limit": 3})];
    let mut out = Vec::new();
    for action in ACTIONS {
        for kind in KINDS.iter().map(|k| Some(k.word)).chain([None]) {
            for place in &places {
                for extra in &extras {
                    for verb in VERBS.iter().map(Some).chain([None]) {
                        let mut input = json!({"action": action});
                        let m = input.as_object_mut().unwrap();
                        m.extend(place.as_object().unwrap().clone());
                        m.extend(extra.as_object().unwrap().clone());
                        m.extend(kind.map(|k| ("kind".to_string(), json!(k))));
                        m.extend(verb.map(|v| ("verb".to_string(), json!(v))));
                        if let Ok(c) = check(&input, &cfg()) {
                            out.push((input, c.plan));
                        }
                    }
                }
            }
        }
    }
    out
}

#[test]
fn every_argv_is_in_the_table() {
    let all = plans();
    for action in ACTIONS {
        assert!(all.iter().any(|(i, _)| i["action"] == action), "{action} is never made");
    }
    let rows = [&["get"][..], &["events"], &["logs"], &["top"], &["rollout", "status"], &["rollout", "history"], &["auth", "can-i"]];
    let flags = ["--namespace", "--all-namespaces", "--output", "--no-headers", "--for", "--types", "--tail", "--limit-bytes", "--timestamps", "--container", "--previous", "--since", "--watch", "--kubeconfig", "--context", "--request-timeout"];
    let outputs = ["--output=json", "--output=custom-columns=NAMESPACE:.metadata.namespace,NAME:.metadata.name,TYPE:.type,CREATED:.metadata.creationTimestamp"];
    for (input, plan) in &all {
        let Some(argv) = read(plan, target(), 65_536) else {
            assert_eq!(*plan, Plan::Clusters, "only `clusters` has no command: {input}");
            continue;
        };
        assert!(rows.iter().any(|r| argv.iter().zip(*r).all(|(a, w)| a == w)), "{argv:?}");
        assert_eq!(argv[argv.len() - 3..], ["--kubeconfig=/tmp/k.yaml", "--context=default", "--request-timeout=15s"], "{argv:?}");
        let first_flag = argv.iter().position(|a| a.starts_with('-')).unwrap();
        for (i, a) in argv.iter().enumerate() {
            assert!(!a.contains("://"), "a URL: {argv:?}");
            if i < first_flag {
                continue;
            }
            let (flag, value) = a.split_once('=').unwrap_or_else(|| panic!("a flag without its value, or a word after the flags: {argv:?}"));
            assert!(flags.contains(&flag) && !value.is_empty(), "{a} in {argv:?}");
            assert!(flag != "--output" || outputs.contains(&a.as_str()), "{a}");
            assert!(flag != "--watch" || value == "false", "{a}");
        }
        for once in ["--kubeconfig=", "--context=", "--output=", "--namespace="] {
            assert!(argv.iter().filter(|a| a.starts_with(once)).count() <= 1, "{once} twice: {argv:?}");
        }
        // A Secret is only ever listed by the fixed columns.
        if argv.iter().any(|a| a.contains("secret")) {
            assert!(argv[..2] == ["get", "secrets"] && argv.contains(&outputs[1].to_string()), "{argv:?}");
        }
    }
}

#[test]
fn a_secret_never_becomes_a_json_read_even_past_the_table() {
    let secret = KINDS.iter().find(|k| k.word == "secret").unwrap();
    let plan = Plan::Get { kind: secret, name: "db".into(), scope: super::table::Scope::Namespace("shop".into()) };
    assert_eq!(read(&plan, target(), 1), None);
}

#[test]
fn the_look_at_a_kubeconfig_is_one_fixed_line_without_raw() {
    assert_eq!(config_view(Path::new("/tmp/k.yaml")), ["config", "view", "--output=json", "--kubeconfig=/tmp/k.yaml"]);
}

/// No other file of the module writes a word of a kubectl command line: a flag, or one of the command words that is not an action's name.
#[test]
fn the_source_names_kubectl_words_only_in_argv() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/kube");
    let mut read = 0;
    for path in ["settings.rs", "copy.rs", "names.rs", "table.rs", "kubeconfig.rs", "run.rs", "redact.rs", "render.rs", "text.rs", "mod.rs", "tool.rs", "tool/reads.rs"].map(|f| dir.join(f)) {
        let text = std::fs::read_to_string(&path).unwrap();
        // A flag is two dashes and a letter; the dashes of a PEM header in the redaction are none.
        let flag = text.match_indices("\"--").any(|(i, m)| text[i + m.len()..].starts_with(|c: char| c.is_ascii_alphabetic()));
        assert!(!flag, "a flag in {}", path.display());
        for word in ["\"config\"", "\"can-i\"", "\"rollout\"", "\"view\"", "\"apply\"", "\"exec\"", "\"scale\"", "\"proxy\""] {
            assert!(!text.contains(word), "{word} in {}", path.display());
        }
        read += 1;
    }
    let here = std::fs::read_dir(&dir).unwrap().chain(std::fs::read_dir(dir.join("tool")).unwrap()).flatten().map(|e| e.file_name().to_string_lossy().to_string()).filter(|n| n.ends_with(".rs") && !n.ends_with("_tests.rs") && n != "fake.rs" && n != "argv.rs").count();
    assert_eq!(read, here, "a new file of the module is on the list above");
}
