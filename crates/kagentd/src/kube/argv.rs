//! Every argument list KAgent gives kubectl (kubernetes.md section 4; security work). Pure, and the only file that names a kubectl word.
//! Fixed words first, then `TYPE` or `TYPE/NAME`, then flags, each joined to its value with `=`: a value is never a word of its own. No
//! row can carry `--raw`, `-f`, another identity, another server, or an output form that prints a Secret.

use std::path::Path;

use super::table::{Plan, Scope, SECRET};

/// Which cluster, and how long one request may take: the end of every list that reaches one.
#[derive(Debug, Clone, Copy)]
pub struct Target<'a> {
    pub file: &'a Path,
    pub context: &'a str,
    pub timeout_sec: u32,
}

/// The columns of a list of Secrets: no value is asked from the cluster.
const SECRET_COLUMNS: &str = "--output=custom-columns=NAMESPACE:.metadata.namespace,NAME:.metadata.name,TYPE:.type,CREATED:.metadata.creationTimestamp";
const JSON: &str = "--output=json";

/// What a kubeconfig holds, as JSON. Sends nothing, so it has no context and no time limit.
pub fn config_view(file: &Path) -> Vec<String> {
    vec!["config".into(), "view".into(), JSON.into(), format!("--kubeconfig={}", file.display())]
}

fn scoped(scope: &Scope) -> Option<String> {
    match scope {
        Scope::Namespace(n) => Some(format!("--namespace={n}")),
        Scope::All => Some("--all-namespaces=true".into()),
        Scope::Cluster => None,
    }
}

/// The arguments of a plan; none for `Plan::Clusters`, which reads the settings. `log_bytes`: the owner's cap for logs.
pub fn read(plan: &Plan, target: Target, log_bytes: u32) -> Option<Vec<String>> {
    let mut a: Vec<String> = Vec::new();
    let mut add = |words: &[&str]| a.extend(words.iter().map(|w| w.to_string()));
    match plan {
        Plan::Clusters => return None,
        Plan::List { kind, scope, .. } => {
            add(&["get", kind.plural]);
            a.extend(scoped(scope));
            if kind.word == SECRET {
                a.extend([SECRET_COLUMNS.to_string(), "--no-headers=true".into()]);
            } else {
                a.push(JSON.into());
            }
        }
        Plan::Get { kind, name, scope } => {
            // The table has refused it already; a Secret still never becomes a JSON read here.
            if kind.word == SECRET {
                return None;
            }
            add(&["get", &format!("{}/{name}", kind.word)]);
            a.extend(scoped(scope));
            a.push(JSON.into());
        }
        Plan::Events { scope, of, warnings_only } => {
            add(&["events"]);
            a.extend(scoped(scope));
            a.push(JSON.into());
            a.extend(of.as_ref().map(|(k, n)| format!("--for={}/{n}", k.word)));
            a.extend(warnings_only.then(|| "--types=Warning".to_string()));
        }
        Plan::Logs { pod, namespace, container, previous, tail, since_minutes } => {
            add(&["logs", pod, &format!("--namespace={namespace}"), &format!("--tail={tail}"), &format!("--limit-bytes={log_bytes}"), "--timestamps=true"]);
            a.extend(container.as_ref().map(|c| format!("--container={c}")));
            a.extend(previous.then(|| "--previous=true".to_string()));
            a.extend(since_minutes.map(|m| format!("--since={m}m")));
        }
        Plan::Top { kind, scope } => {
            add(&["top", kind.word]);
            a.extend(scoped(scope));
            a.push("--no-headers=true".into());
        }
        Plan::RolloutStatus { kind, name, namespace } => add(&["rollout", "status", &format!("{}/{name}", kind.word), &format!("--namespace={namespace}"), "--watch=false"]),
        Plan::RolloutHistory { kind, name, namespace } => add(&["rollout", "history", &format!("{}/{name}", kind.word), &format!("--namespace={namespace}")]),
        Plan::CanI { verb, kind, scope } => {
            add(&["auth", "can-i", verb, kind.plural]);
            a.extend(scoped(scope));
        }
    }
    a.extend([format!("--kubeconfig={}", target.file.display()), format!("--context={}", target.context), format!("--request-timeout={}s", target.timeout_sec)]);
    Some(a)
}
