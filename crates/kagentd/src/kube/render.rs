//! The views (kubernetes.md section 6): one line per object for `list`, the kind's fields for `get`. They take a `Redacted` only, and a field
//! that no view names is never shown. Every value is cleaned here (`text::name`, `text::free`).

use serde_json::Value;

use super::redact::Redacted;
use super::table::Kind;
use super::text::{free, name};

const LABELS_MAX: usize = 10;
const ITEMS_MAX: usize = 50;
const MESSAGE: usize = 300;

/// A number, a word or a yes-no of the object; `-` when it is not there.
fn v(x: &Value) -> String {
    match x {
        Value::Null => "-".into(),
        Value::String(s) => name(s),
        Value::Array(_) | Value::Object(_) => "...".into(),
        other => other.to_string(),
    }
}

/// A count that is left out when it is zero.
fn n(x: &Value) -> i64 {
    x.as_i64().unwrap_or(0)
}

fn arr(x: &Value) -> &[Value] {
    x.as_array().map_or(&[], Vec::as_slice)
}

/// `f` of each of the first `ITEMS_MAX` items, and how many more there are.
fn each(x: &Value, f: impl Fn(&Value) -> String) -> String {
    joined(arr(x).iter().map(f).collect(), ITEMS_MAX)
}

fn joined(mut all: Vec<String>, max: usize) -> String {
    let more = all.len().saturating_sub(max);
    all.truncate(max);
    if more > 0 {
        all.push(format!("{more} more"));
    }
    if all.is_empty() { "none".into() } else { all.join(", ") }
}

/// The pairs of a map as `key=value`, the value cleaned as free text.
fn pairs(x: &Value, max: usize) -> String {
    joined(x.as_object().into_iter().flatten().map(|(k, val)| format!("{}={}", name(k), val.as_str().map_or_else(|| v(val), |s| free(s, 120)))).collect(), max)
}

fn full_name(o: &Value) -> String {
    let m = &o["metadata"];
    match m["namespace"].as_str() {
        Some(ns) if !ns.is_empty() => format!("{}/{}", name(ns), v(&m["name"])),
        _ => v(&m["name"]),
    }
}

/// The state of a container in words: `waiting CrashLoopBackOff`, `terminated OOMKilled (exit code 137)`.
fn state(s: &Value) -> String {
    let word = |k: &str| s.get(k).filter(|x| x.is_object());
    if word("running").is_some() {
        "running".into()
    } else if let Some(w) = word("waiting") {
        format!("waiting {}", v(&w["reason"]))
    } else if let Some(t) = word("terminated") {
        format!("terminated {} (exit code {})", v(&t["reason"]), v(&t["exitCode"]))
    } else {
        "unknown".into()
    }
}

/// What a list line says of an object beside its name.
fn short(o: &Value, kind: &Kind) -> String {
    let (spec, status) = (&o["spec"], &o["status"]);
    match kind.word {
        "pod" => {
            let cs = arr(&status["containerStatuses"]);
            let ready = cs.iter().filter(|c| c["ready"] == true).count();
            let restarts: i64 = cs.iter().map(|c| n(&c["restartCount"])).sum();
            let bad: Vec<String> = arr(&status["initContainerStatuses"]).iter().chain(cs).map(|c| state(&c["state"])).filter(|s| s.starts_with("waiting") || (s.starts_with("terminated") && !s.contains("Completed"))).collect();
            format!("{}{} | ready {ready}/{} | restarts {restarts} | node {}", v(&status["phase"]), if bad.is_empty() { String::new() } else { format!(" ({})", joined(bad, 3)) }, arr(&spec["containers"]).len(), v(&spec["nodeName"]))
        }
        "deployment" | "statefulset" | "replicaset" => format!("ready {}/{} | updated {} | available {}", n(&status["readyReplicas"]), v(&spec["replicas"]), n(&status["updatedReplicas"]), n(&status["availableReplicas"])),
        "daemonset" => format!("ready {}/{} | updated {} | available {}", n(&status["numberReady"]), n(&status["desiredNumberScheduled"]), n(&status["updatedNumberScheduled"]), n(&status["numberAvailable"])),
        "job" => format!("active {} | succeeded {} | failed {}", n(&status["active"]), n(&status["succeeded"]), n(&status["failed"])),
        "cronjob" => format!("schedule {} | suspended {} | last run {}", v(&spec["schedule"]), spec["suspend"] == true, v(&status["lastScheduleTime"])),
        "service" => format!("{} | cluster IP {} | ports {}", v(&spec["type"]), v(&spec["clusterIP"]), each(&spec["ports"], port)),
        "ingress" => format!("hosts {}", each(&spec["rules"], |r| v(&r["host"]))),
        "configmap" => format!("{} keys", ["data", "binaryData"].iter().filter_map(|k| o[*k].as_object()).map(|m| m.len()).sum::<usize>()),
        "persistentvolumeclaim" => format!("{} | {} | class {}", v(&status["phase"]), v(&status["capacity"]["storage"]), v(&spec["storageClassName"])),
        "horizontalpodautoscaler" => format!("{}/{} | min {} max {} | now {}", v(&spec["scaleTargetRef"]["kind"]), v(&spec["scaleTargetRef"]["name"]), v(&spec["minReplicas"]), v(&spec["maxReplicas"]), n(&status["currentReplicas"])),
        "node" => {
            let bad: Vec<String> = arr(&status["conditions"]).iter().filter(|c| c["type"] != "Ready" && c["status"] == "True").map(|c| v(&c["type"])).collect();
            let ready = arr(&status["conditions"]).iter().find(|c| c["type"] == "Ready").map_or("unknown".into(), |c| v(&c["status"]));
            format!("ready {ready}{}{} | kubelet {}", if bad.is_empty() { String::new() } else { format!(" | {}", joined(bad, 5)) }, if spec["unschedulable"] == true { " | unschedulable" } else { "" }, v(&status["nodeInfo"]["kubeletVersion"]))
        }
        _ => v(&status["phase"]),
    }
}

fn port(p: &Value) -> String {
    format!("{}{}->{}", if p["name"].is_string() { format!("{} ", v(&p["name"])) } else { String::new() }, v(&p["port"]), v(&p["targetPort"]))
}

/// One line of `list`.
pub fn list_line(o: &Redacted, kind: &Kind) -> String {
    format!("{} | {}", full_name(o.value()), short(o.value(), kind))
}

fn containers(out: &mut Vec<String>, spec: &Value, status: &Value) {
    for (list, statuses, title) in [("initContainers", "initContainerStatuses", "init container"), ("containers", "containerStatuses", "container"), ("ephemeralContainers", "ephemeralContainerStatuses", "debug container")] {
        for c in arr(&spec[list]).iter().take(ITEMS_MAX) {
            out.push(format!("{title} {}: image {}", v(&c["name"]), v(&c["image"])));
            if let Some(s) = arr(&status[statuses]).iter().find(|s| s["name"] == c["name"]) {
                let last = &s["lastState"];
                out.push(format!("  {} | ready {} | restarts {}{}", state(&s["state"]), s["ready"] == true, n(&s["restartCount"]), if last["terminated"].is_object() { format!(" | before: {}", state(last)) } else { String::new() }));
                for why in [&s["state"]["waiting"]["message"], &s["state"]["terminated"]["message"], &last["terminated"]["message"]].into_iter().filter_map(Value::as_str) {
                    out.push(format!("  message: {}", free(why, MESSAGE)));
                }
            }
            for (k, title) in [("requests", "requests"), ("limits", "limits")] {
                if c["resources"][k].is_object() {
                    out.push(format!("  {title}: {}", pairs(&c["resources"][k], 10)));
                }
            }
            if !arr(&c["env"]).is_empty() {
                out.push(format!("  env: {}", each(&c["env"], |e| format!("{} ({})", v(&e["name"]), v(&e["from"])))));
            }
            if !arr(&c["envFrom"]).is_empty() {
                out.push(format!("  env from: {}", each(&c["envFrom"], |e| if e["secretRef"].is_object() { format!("secret {}", v(&e["secretRef"]["name"])) } else { format!("configmap {}", v(&e["configMapRef"]["name"])) })));
            }
        }
    }
}

fn conditions(out: &mut Vec<String>, status: &Value) {
    for c in arr(&status["conditions"]).iter().take(ITEMS_MAX) {
        let reason = c["reason"].as_str().map(|r| format!(" ({})", free(r, 120))).unwrap_or_default();
        let message = c["message"].as_str().filter(|m| !m.is_empty()).map(|m| format!(": {}", free(m, MESSAGE))).unwrap_or_default();
        out.push(format!("condition {}={}{reason}{message}", v(&c["type"]), v(&c["status"])));
    }
}

/// The lines of `get`.
pub fn detail(o: &Redacted, kind: &Kind) -> Vec<String> {
    let o = o.value();
    let (meta, spec, status) = (&o["metadata"], &o["spec"], &o["status"]);
    let mut out = vec![format!("{} {}", kind.word, full_name(o)), short(o, kind), format!("created {}", v(&meta["creationTimestamp"]))];
    if meta["labels"].is_object() {
        out.push(format!("labels: {}", pairs(&meta["labels"], LABELS_MAX)));
    }
    if meta["annotations"].as_object().is_some_and(|a| !a.is_empty()) {
        out.push(format!("annotations: {}", pairs(&meta["annotations"], LABELS_MAX)));
    }
    if !arr(&meta["ownerReferences"]).is_empty() {
        out.push(format!("owned by {}", each(&meta["ownerReferences"], |r| format!("{} {}", v(&r["kind"]), v(&r["name"])))));
    }
    if meta["deletionTimestamp"].is_string() {
        out.push(format!("being deleted since {}", v(&meta["deletionTimestamp"])));
    }
    match kind.word {
        "pod" => {
            for why in [&status["reason"], &status["message"]].into_iter().filter_map(Value::as_str) {
                out.push(format!("status: {}", free(why, MESSAGE)));
            }
            containers(&mut out, spec, status);
        }
        "deployment" | "statefulset" | "daemonset" | "replicaset" | "job" => {
            out.push(format!("selector: {}", pairs(&spec["selector"]["matchLabels"], LABELS_MAX)));
            containers(&mut out, &spec["template"]["spec"], &Value::Null);
        }
        "cronjob" => containers(&mut out, &spec["jobTemplate"]["spec"]["template"]["spec"], &Value::Null),
        "service" => out.push(format!("selector: {}", pairs(&spec["selector"], LABELS_MAX))),
        "ingress" => {
            for r in arr(&spec["rules"]).iter().take(ITEMS_MAX) {
                out.push(format!("host {}: {}", v(&r["host"]), each(&r["http"]["paths"], |p| format!("{} -> {}:{}", v(&p["path"]), v(&p["backend"]["service"]["name"]), v(&backend_port(p))))));
            }
        }
        "configmap" => {
            for k in ["data", "binaryData"] {
                for (key, size) in o[k].as_object().into_iter().flatten().take(ITEMS_MAX) {
                    out.push(format!("key {}: hidden, {} bytes", name(key), v(size)));
                }
            }
        }
        "persistentvolumeclaim" => out.push(format!("asked for {} | access {} | volume {}", v(&spec["resources"]["requests"]["storage"]), each(&spec["accessModes"], v), v(&spec["volumeName"]))),
        "node" => {
            out.push(format!("capacity: {}", pairs(&status["capacity"], LABELS_MAX)));
            out.push(format!("taints: {}", each(&spec["taints"], |t| format!("{}:{}", v(&t["key"]), v(&t["effect"])))));
        }
        _ => {}
    }
    conditions(&mut out, status);
    out
}

fn backend_port(path: &Value) -> Value {
    let p = &path["backend"]["service"]["port"];
    if p["number"].is_null() { p["name"].clone() } else { p["number"].clone() }
}

/// The newest `max` events, newest first, one line each. Both shapes of an event are read (section 2, M5).
pub fn events(list: &[Redacted], max: usize) -> Vec<String> {
    let first = |o: &Value, keys: &[&str]| keys.iter().find_map(|k| o.pointer(k).filter(|x| !x.is_null()).cloned()).unwrap_or(Value::Null);
    let when = |o: &Value| first(o, &["/series/lastObservedTime", "/lastTimestamp", "/deprecatedLastTimestamp", "/eventTime", "/metadata/creationTimestamp"]).as_str().unwrap_or("").to_string();
    let mut all: Vec<&Value> = list.iter().map(Redacted::value).collect();
    all.sort_by_key(|o| std::cmp::Reverse(when(o)));
    let mut out: Vec<String> = all
        .iter()
        .take(max)
        .map(|o| {
            let of = first(o, &["/involvedObject", "/regarding"]);
            let count = first(o, &["/series/count", "/count", "/deprecatedCount"]).as_i64().filter(|c| *c > 1).map(|c| format!(" x{c}")).unwrap_or_default();
            let message = first(o, &["/message", "/note"]);
            format!("{} {} {}{count} {} {}: {}", name(&when(o)), v(&o["type"]), free(o["reason"].as_str().unwrap_or("-"), 120), v(&of["kind"]).to_lowercase(), v(&of["name"]), free(message.as_str().unwrap_or(""), MESSAGE))
        })
        .collect();
    if all.len() > max {
        out.push(format!("{} older ones left out.", all.len() - max));
    }
    out
}
