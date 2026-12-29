//! The fixed table of the `kube` tool (kubernetes.md sections 5, 6 and 12; security work): an input becomes a `Plan` or a refusal. Pure, and
//! run in `assess`, `precheck` and `call`; no kubectl starts for an input it refuses.

use serde_json::Value;

use super::names;
use super::settings::{KubeCluster, KubeSection};
use crate::net::guard::clean;

/// A kind KAgent reads: the model's word, the word kubectl gets for a list, the `kind` of its JSON.
#[derive(Debug, PartialEq, Eq)]
pub struct Kind {
    pub word: &'static str,
    pub plural: &'static str,
    pub json: &'static str,
    pub namespaced: bool,
}

const fn kind(word: &'static str, plural: &'static str, json: &'static str) -> Kind {
    Kind { word, plural, json, namespaced: true }
}

pub const KINDS: [Kind; 15] = [
    kind("pod", "pods", "Pod"),
    kind("deployment", "deployments", "Deployment"),
    kind("statefulset", "statefulsets", "StatefulSet"),
    kind("daemonset", "daemonsets", "DaemonSet"),
    kind("replicaset", "replicasets", "ReplicaSet"),
    kind("job", "jobs", "Job"),
    kind("cronjob", "cronjobs", "CronJob"),
    kind("service", "services", "Service"),
    kind("ingress", "ingresses", "Ingress"),
    kind("configmap", "configmaps", "ConfigMap"),
    kind(SECRET, "secrets", "Secret"),
    kind("persistentvolumeclaim", "persistentvolumeclaims", "PersistentVolumeClaim"),
    kind("horizontalpodautoscaler", "horizontalpodautoscalers", "HorizontalPodAutoscaler"),
    Kind { word: "node", plural: "nodes", json: "Node", namespaced: false },
    Kind { word: "namespace", plural: "namespaces", json: "Namespace", namespaced: false },
];

pub const SECRET: &str = "secret";
pub const ACTIONS: [&str; 9] = ["clusters", "list", "get", "events", "logs", "top", "rollout_status", "rollout_history", "can_i"];
pub const VERBS: [&str; 6] = ["get", "list", "create", "update", "patch", "delete"];
const ROLLOUT_KINDS: [&str; 3] = ["deployment", "statefulset", "daemonset"];

pub const LIST_DEFAULT: u64 = 50;
pub const LIST_MAX: u64 = 200;
const SINCE_MAX: u64 = 10_080;

pub const OFF: &str = "Kubernetes is off: the owner adds a cluster and switches it on (settings.kube)";
const NO_SECRET: &str = "KAgent never reads a Secret. It can list their names with `list`";
/// The end of every refusal that reached no cluster.
pub const NOTHING: &str = "Nothing was sent to the cluster.";

/// Where an action looks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Scope {
    Namespace(String),
    All,
    /// The kind has no namespace.
    Cluster,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Plan {
    Clusters,
    List { kind: &'static Kind, scope: Scope, limit: usize },
    Get { kind: &'static Kind, name: String, scope: Scope },
    Events { scope: Scope, of: Option<(&'static Kind, String)>, warnings_only: bool },
    Logs { pod: String, namespace: String, container: Option<String>, previous: bool, tail: u64, since_minutes: Option<u64> },
    Top { kind: &'static Kind, scope: Scope },
    RolloutStatus { kind: &'static Kind, name: String, namespace: String },
    RolloutHistory { kind: &'static Kind, name: String, namespace: String },
    CanI { verb: &'static str, kind: &'static Kind, scope: Scope },
}

/// A checked call: what to do and on which listed cluster (`None` for `clusters`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Checked {
    pub plan: Plan,
    pub cluster: Option<KubeCluster>,
}

/// The parameters each action takes beside `action` and `cluster`; any other one is refused, never ignored.
fn takes(action: &str) -> &'static [&'static str] {
    match action {
        "list" => &["kind", "namespace", "all_namespaces", "limit"],
        "get" => &["kind", "name", "namespace"],
        "events" => &["namespace", "all_namespaces", "kind", "name", "warnings_only"],
        "logs" => &["kind", "name", "namespace", "container", "previous", "tail", "since_minutes"],
        "top" => &["kind", "namespace", "all_namespaces"],
        "rollout_status" | "rollout_history" => &["kind", "name", "namespace"],
        "can_i" => &["verb", "kind", "namespace", "all_namespaces"],
        _ => &[],
    }
}

/// The input's own fields: a null or an empty string is a parameter left out.
struct Input<'a>(&'a Value);

impl<'a> Input<'a> {
    fn get(&self, k: &str) -> Option<&'a Value> {
        self.0.get(k).filter(|v| !v.is_null() && v.as_str() != Some(""))
    }
    fn text(&self, k: &str) -> Result<Option<&'a str>, String> {
        self.get(k).map(|v| v.as_str().ok_or(format!("{k} is a text"))).transpose()
    }
    fn needed(&self, k: &str, action: &str) -> Result<&'a str, String> {
        self.text(k)?.ok_or(format!("{action} needs {k}"))
    }
    fn flag(&self, k: &str) -> Result<Option<bool>, String> {
        self.get(k).map(|v| v.as_bool().ok_or(format!("{k} is true or false"))).transpose()
    }
    fn number(&self, k: &str, max: u64) -> Result<Option<u64>, String> {
        self.get(k).map(|v| v.as_u64().filter(|n| (1..=max).contains(n)).ok_or(format!("{k} is a whole number from 1 to {max}"))).transpose()
    }
}

fn kind_of(word: &str) -> Result<&'static Kind, String> {
    KINDS.iter().find(|k| k.word == word).ok_or_else(|| outside(word, &KINDS.map(|k| k.word)))
}

fn outside(word: &str, can: &[&str]) -> String {
    let drain = if word == "drain" { " Draining a node evicts every pod on it: the owner does it." } else { "" };
    format!("'{}' is not something KAgent does on a cluster. What it can do: {}.{drain}", clean::line(word, 60), can.join(", "))
}

/// The plan of an input, or why there is none (without `NOTHING`).
pub fn check(input: &Value, cfg: &KubeSection) -> Result<Checked, String> {
    if !cfg.active() {
        return Err(OFF.into());
    }
    let i = Input(input);
    let action = i.text("action")?.ok_or(format!("action is one of: {}", ACTIONS.join(", ")))?;
    if !ACTIONS.contains(&action) {
        return Err(outside(action, &ACTIONS));
    }
    let fields = input.as_object().ok_or("the input is an object")?;
    if let Some(extra) = fields.keys().find(|k| i.get(k).is_some() && !matches!(k.as_str(), "action" | "cluster") && !takes(action).contains(&k.as_str())) {
        return Err(format!("{action} takes no '{}' (it takes: {})", clean::line(extra, 60), [&["cluster"], takes(action)].concat().join(", ")));
    }
    if action == "clusters" {
        // Every listed cluster is shown; a name would promise a choice it does not have.
        return if i.get("cluster").is_some() { Err("clusters takes no 'cluster': it shows every listed one".into()) } else { Ok(Checked { plan: Plan::Clusters, cluster: None }) };
    }
    let cluster = cluster_of(i.text("cluster")?, cfg)?;
    Ok(Checked { plan: plan(action, &i, cfg)?, cluster: Some(cluster) })
}

fn cluster_of(name: Option<&str>, cfg: &KubeSection) -> Result<KubeCluster, String> {
    let listed = || cfg.clusters.iter().map(|c| c.name.as_str()).collect::<Vec<_>>().join(", ");
    let name = name.or(cfg.default_name()).ok_or_else(|| format!("name the cluster: there is no default. Listed: {}", listed()))?;
    cfg.cluster(name).cloned().ok_or_else(|| format!("cluster '{}' is not one the owner listed. Listed: {}. Only the owner adds a cluster", clean::line(name, 60), listed()))
}

fn plan(action: &str, i: &Input, cfg: &KubeSection) -> Result<Plan, String> {
    let kind = i.text("kind")?.map(kind_of).transpose()?;
    if kind.is_some_and(|k| k.word == SECRET) && action != "list" {
        return Err(NO_SECRET.into());
    }
    let needed_kind = || kind.ok_or(format!("{action} needs kind"));
    let name = i.text("name")?;
    if let Some(n) = name {
        names::object("name", n)?;
    }
    let needed_name = || name.map(str::to_string).ok_or(format!("{action} needs name"));
    let namespace = i.text("namespace")?;
    if let Some(n) = namespace {
        names::label("namespace", n)?;
    }
    let all = i.flag("all_namespaces")?.unwrap_or(false);
    let scope = |namespaced: bool| match (namespaced, namespace, all) {
        (false, None, _) => Ok(Scope::Cluster),
        (false, Some(_), _) => Err(format!("a {} has no namespace: leave it out", kind.map_or("node", |k| k.word))),
        (true, Some(_), true) => Err("give namespace or all_namespaces, not both".to_string()),
        (true, Some(n), false) => Ok(Scope::Namespace(n.to_string())),
        (true, None, true) => Ok(Scope::All),
        (true, None, false) => Err(format!("{action} needs namespace{}", if takes(action).contains(&"all_namespaces") { " (or all_namespaces: true)" } else { "" })),
    };
    let in_namespace = || namespace.map(str::to_string).ok_or(format!("{action} needs namespace"));
    let one_of = |words: &[&str]| needed_kind().and_then(|k| if words.contains(&k.word) { Ok(k) } else { Err(format!("{action} takes a {}", words.join(", "))) });
    Ok(match action {
        "list" => {
            let kind = needed_kind()?;
            Plan::List { kind, scope: scope(kind.namespaced)?, limit: i.number("limit", LIST_MAX)?.unwrap_or(LIST_DEFAULT) as usize }
        }
        "get" => {
            let kind = needed_kind()?;
            Plan::Get { kind, name: needed_name()?, scope: scope(kind.namespaced)? }
        }
        "events" => {
            let of = match (kind, name) {
                (None, None) => None,
                (Some(k), Some(n)) => Some((k, n.to_string())),
                _ => return Err("events of one object need both kind and name".into()),
            };
            // The events of a node or a namespace lie in a namespace nobody should have to guess.
            let scope = if of.as_ref().is_some_and(|(k, _)| !k.namespaced) && namespace.is_none() { Scope::All } else { scope(true)? };
            Plan::Events { scope, of, warnings_only: i.flag("warnings_only")?.unwrap_or(true) }
        }
        "logs" => {
            if kind.is_some_and(|k| k.word != "pod") {
                return Err("logs reads a pod: give the pod's name (list pods first)".into());
            }
            let container = i.text("container")?;
            if let Some(c) = container {
                names::label("container", c)?;
            }
            let max = u64::from(cfg.logs.max_lines);
            Plan::Logs { pod: needed_name()?, namespace: in_namespace()?, container: container.map(str::to_string), previous: i.flag("previous")?.unwrap_or(false), tail: i.number("tail", max)?.unwrap_or(max), since_minutes: i.number("since_minutes", SINCE_MAX)? }
        }
        "top" => {
            let kind = one_of(&["pod", "node"])?;
            Plan::Top { kind, scope: scope(kind.namespaced)? }
        }
        "rollout_status" => Plan::RolloutStatus { kind: one_of(&ROLLOUT_KINDS)?, name: needed_name()?, namespace: in_namespace()? },
        "rollout_history" => Plan::RolloutHistory { kind: one_of(&ROLLOUT_KINDS)?, name: needed_name()?, namespace: in_namespace()? },
        "can_i" => {
            let word = i.needed("verb", action)?;
            let verb = VERBS.iter().find(|v| **v == word).ok_or(format!("verb is one of: {}", VERBS.join(", ")))?;
            let kind = needed_kind()?;
            Plan::CanI { verb, kind, scope: scope(kind.namespaced)? }
        }
        other => return Err(outside(other, &ACTIONS)),
    })
}
