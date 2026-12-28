//! The input rules (kubernetes.md sections 5 and 12).

use serde_json::{json, Value};

use super::settings::KubeSection;
use super::table::*;

fn cfg() -> KubeSection {
    serde_json::from_value(json!({"enabled": true, "defaultCluster": "home", "clusters": [{"name": "home", "context": "default"}, {"name": "prod", "context": "p", "production": true}]})).unwrap()
}

fn refusal(input: Value) -> String {
    check(&input, &cfg()).map(|c| panic!("accepted {input}: {c:?}")).unwrap_err()
}

#[test]
fn an_input_outside_the_table_is_refused_with_its_rule() {
    let pod = |over: Value| {
        let mut v = json!({"action": "get", "kind": "pod", "name": "web", "namespace": "shop"});
        v.as_object_mut().unwrap().extend(over.as_object().unwrap().clone());
        v
    };
    for (input, why) in [
        (json!({}), "action is one of"),
        (json!({"action": "exec"}), "'exec' is not something KAgent does"),
        (json!({"action": "drain"}), "Draining a node evicts"),
        (json!({"action": "delete", "kind": "pod", "name": "web", "namespace": "shop"}), "is not something KAgent does"),
        (json!({"action": "list", "kind": "pods", "namespace": "shop"}), "'pods' is not something"),
        (json!({"action": "list", "kind": "pod,secret", "namespace": "shop"}), "is not something"),
        (json!({"action": "list", "kind": "pod"}), "needs namespace (or all_namespaces: true)"),
        (json!({"action": "list", "kind": "node", "namespace": "shop"}), "has no namespace"),
        (json!({"action": "list", "kind": "pod", "namespace": "shop", "all_namespaces": true}), "not both"),
        (json!({"action": "list", "kind": "pod", "namespace": "shop", "limit": 0}), "from 1 to 200"),
        (json!({"action": "list", "kind": "pod", "namespace": "shop", "name": "web"}), "takes no 'name'"),
        (pod(json!({"name": "--raw"})), "may not start with '-'"),
        (pod(json!({"name": "-o"})), "may not start with '-'"),
        (pod(json!({"name": "web/log"})), "is not valid"),
        (pod(json!({"name": "a\nb"})), "control character"),
        (pod(json!({"name": "we\u{200b}b"})), "hidden character"),
        (pod(json!({"name": "a b"})), "is not valid"),
        (pod(json!({"namespace": "a.b"})), "is not valid"),
        (pod(json!({"namespace": "-n"})), "may not start with '-'"),
        (pod(json!({"name": 5})), "name is a text"),
        (pod(json!({"cluster": "other"})), "is not one the owner listed. Listed: home, prod"),
        (pod(json!({"output": "yaml"})), "takes no 'output'"),
        (pod(json!({"kubeconfig": "/tmp/x"})), "takes no 'kubeconfig'"),
        (pod(json!({"token": "x"})), "takes no 'token'"),
        (pod(json!({"kind": "secret"})), "never reads a Secret"),
        (json!({"action": "events", "kind": "secret", "name": "db", "namespace": "shop"}), "never reads a Secret"),
        (json!({"action": "can_i", "verb": "get", "kind": "secret", "namespace": "shop"}), "never reads a Secret"),
        (json!({"action": "can_i", "verb": "*", "kind": "pod", "namespace": "shop"}), "verb is one of"),
        (json!({"action": "logs", "kind": "deployment", "name": "web", "namespace": "shop"}), "logs reads a pod"),
        (json!({"action": "logs", "name": "web", "namespace": "shop", "tail": 5000}), "from 1 to 200"),
        (json!({"action": "logs", "name": "web", "namespace": "shop", "container": "a/b"}), "is not valid"),
        (json!({"action": "logs", "name": "web", "all_namespaces": true}), "takes no 'all_namespaces'"),
        (json!({"action": "top", "kind": "service", "namespace": "shop"}), "top takes a pod, node"),
        (json!({"action": "rollout_status", "kind": "pod", "name": "web", "namespace": "shop"}), "takes a deployment"),
        (json!({"action": "events", "namespace": "shop", "kind": "pod"}), "need both"),
        (json!({"action": "clusters", "cluster": "home"}), "takes no 'cluster'"),
    ] {
        let e = refusal(input.clone());
        assert!(e.contains(why), "{input}: {e}");
    }
}

#[test]
fn off_or_without_a_cluster_everything_is_refused() {
    for c in [KubeSection { enabled: false, ..cfg() }, KubeSection { clusters: vec![], ..cfg() }] {
        for action in ACTIONS {
            assert_eq!(check(&json!({"action": action}), &c).unwrap_err(), OFF);
        }
    }
}

#[test]
fn empty_and_null_are_left_out_and_the_default_cluster_is_used() {
    let c = check(&json!({"action": "list", "kind": "pod", "namespace": "shop", "name": "", "limit": null, "cluster": ""}), &cfg()).unwrap();
    assert_eq!(c.cluster.unwrap().name, "home");
    assert!(matches!(c.plan, Plan::List { limit: 50, .. }));
    let node = check(&json!({"action": "events", "kind": "node", "name": "n1"}), &cfg()).unwrap();
    assert!(matches!(node.plan, Plan::Events { scope: Scope::All, warnings_only: true, .. }));
    let two = KubeSection { default_cluster: String::new(), ..cfg() };
    assert!(check(&json!({"action": "list", "kind": "node"}), &two).unwrap_err().contains("there is no default. Listed: home, prod"));
}
