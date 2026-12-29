//! What is taken out before anything is shown (kubernetes.md section 7).

use serde_json::{json, Value};

use super::fake::MARKER;
use super::redact::{events, lines, list, object};
use super::table::{Kind, KINDS};

fn kind(word: &str) -> &'static Kind {
    KINDS.iter().find(|k| k.word == word).unwrap()
}

#[test]
fn a_secret_or_another_kind_than_asked_is_never_an_object() {
    let secret = json!({"kind": "Secret", "data": {"p": MARKER}});
    for v in [secret.clone(), json!({"data": {"p": MARKER}}), json!({"kind": "List", "items": [secret]})] {
        for k in KINDS.iter() {
            let e = object(v.clone(), k).unwrap_err();
            assert!(!e.contains(MARKER));
        }
    }
    assert!(list(json!({"kind": "List", "items": [{"kind": "Pod"}, {"kind": "Secret"}]}), kind("pod")).is_err());
    assert!(events(json!({"items": [{"kind": "Secret"}]})).is_err());
    assert_eq!(events(json!({"items": [{"type": "Warning"}, {"kind": "Event"}]})).unwrap().len(), 2);
    assert!(list(json!({"kind": "Pod"}), kind("pod")).is_err());
}

#[test]
fn every_place_a_value_stands_is_emptied() {
    let container = json!({"name": "app", "image": "shop/web:1", "command": ["run", MARKER], "args": [format!("--password={MARKER}")],
        "env": [{"name": "DB_PASSWORD", "value": MARKER}, {"name": "KEY", "valueFrom": {"secretKeyRef": {"name": "db", "key": "password"}}}, {"name": "MODE", "valueFrom": {"configMapKeyRef": {"name": "web", "key": "mode"}}}, {"name": "IP", "valueFrom": {"fieldRef": {"fieldPath": "status.podIP"}}}],
        "livenessProbe": {"httpGet": {"httpHeaders": [{"name": "Authorization", "value": MARKER}]}}, "lifecycle": {"preStop": {"exec": {"command": [MARKER]}}}});
    let spec = json!({"containers": [container], "initContainers": [container], "ephemeralContainers": [container]});
    let meta = json!({"name": "web", "managedFields": [{"x": MARKER}], "annotations": {"kubectl.kubernetes.io/last-applied-configuration": MARKER, "other": MARKER, "kubernetes.io/change-cause": "v2"}});
    let pod = object(json!({"kind": "Pod", "metadata": meta, "spec": spec}), kind("pod")).unwrap();
    let cron = object(json!({"kind": "CronJob", "metadata": meta, "spec": {"jobTemplate": {"spec": {"template": {"metadata": {"annotations": {"x": MARKER}}, "spec": spec}}}}}), kind("cronjob")).unwrap();
    for o in [&pod, &cron] {
        assert!(!o.value().to_string().contains(MARKER), "{}", o.value());
    }
    assert_eq!(pod.value()["metadata"]["annotations"], json!({"kubernetes.io/change-cause": "v2"}));
    let env: Vec<&str> = pod.value()["spec"]["containers"][0]["env"].as_array().unwrap().iter().filter_map(|e| e["from"].as_str()).collect();
    assert_eq!(env, [format!("hidden, {} bytes", MARKER.len()).as_str(), "from secret db/password", "from configmap web/mode", "from the pod itself"]);
}

#[test]
fn a_config_map_is_keys_and_sizes() {
    let c = object(json!({"kind": "ConfigMap", "data": {"app.properties": MARKER}, "binaryData": {"logo": "QUJD"}}), kind("configmap")).unwrap();
    assert_eq!((&c.value()["data"], &c.value()["binaryData"]), (&json!({"app.properties": MARKER.len()}), &json!({"logo": 4})));
    let odd: Value = json!({"kind": "ConfigMap", "data": {"a": {"nested": MARKER}}});
    assert!(!object(odd, kind("configmap")).unwrap().value().to_string().contains(MARKER));
}

#[test]
fn the_known_forms_of_a_secret_leave_a_text() {
    let s = "hunter2pw";
    for line in [
        format!("password={s}"),
        format!("DB_PASSWORD={s} started"),
        format!("db.password : {s}"),
        format!("{{\"password\":\"{s}\",\"user\":\"bob\"}}"),
        format!("{{\"password\": \"a \\\"quoted\\\" {s}\"}}"),
        format!("msg=\"{{\\\"api_key\\\":\\\"{s} x\\\"}}\""),
        format!("clientSecret: '{s} with words'"),
        format!("AWS_SECRET_ACCESS_KEY={s}"),
        format!("login --token {s}"),
        format!("Authorization: Basic {s}"),
        format!("\"authorization\": \"Bearer {s}\""),
        format!("Cookie: session={s}; theme=dark"),
        format!("bearer {s}"),
        format!("postgres://app:{s}@db:5432/shop"),
        format!("redis://:p@ss/{s}@cache"),
        format!("eyJhbGciOi.eyJzdWIi.{s}"),
        format!("K10{}::server:{s}", "0a1b2c3d".repeat(4)),
        format!("-----BEGIN PRIVATE KEY-----\\n{s}\\n-----END PRIVATE KEY----- done"),
        format!("pass\u{200b}word={s}"),
        // M3 of the review: the name part `pass`, and a value with `,`, `;` or `&` in it.
        format!("SMTP_PASS={s}"),
        format!("{{\"pass\":\"{s}\"}}"),
        format!("db.pass: {s}"),
        format!("pass-db={s}"),
        format!("password=a,b;c&{s} next"),
        format!("\u{1b}[1mpassword\u{1b}[0m={s}"),
    ] {
        let clean = lines(&line).join("\n");
        assert!(!clean.contains(s), "{line} -> {clean}");
    }
    // A key over many lines, with the timestamps of the logs.
    let key = format!("t1 before\nt2 -----BEGIN RSA PRIVATE KEY-----\nt3 {s}\nt4 {s}==\nt5 -----END RSA PRIVATE KEY-----\nt6 after");
    assert_eq!(lines(&key), ["t1 before", "t2 [removed: key]", "t6 after"]);
    // One that never ends hides a bounded number of lines.
    let open = format!("-----BEGIN PRIVATE KEY-----\n{}last", "x\n".repeat(400));
    assert!(lines(&open).last().unwrap() == "last");
}

/// A change cause is a command line of someone else's, its quotes lost: every value in it goes.
#[test]
fn a_change_cause_shows_names_and_no_value() {
    let s = "rk_plain_words";
    for (cause, want) in [
        (format!("kubectl set env deployment/web STRIPE={s} MODE={s} --namespace=shop --record=true"), "kubectl set env deployment/web STRIPE=*** MODE=*** --namespace=*** --record=***"),
        (format!("kubectl create secret generic x --from-literal=a={s} --from-literal b={s},{s}"), "kubectl create secret generic x --from-literal=*** --from-literal b=***"),
        (format!("kubectl set env deployment/web NOTE=two {s} --record"), "kubectl set env deployment/web NOTE=*** --record"),
        (format!("kubectl patch deployment web -p {{\"a\": \"{s}\"}}"), "kubectl patch deployment web -p ***"),
        ("kubectl apply -f web.yaml".to_string(), "kubectl apply -f web.yaml"),
    ] {
        let d = object(json!({"kind": "Deployment", "metadata": {"name": "web", "annotations": {"kubernetes.io/change-cause": cause}}}), kind("deployment")).unwrap();
        assert_eq!(d.value()["metadata"]["annotations"]["kubernetes.io/change-cause"], want);
    }
}

#[test]
fn an_ordinary_line_is_left_as_it_is() {
    for line in ["2026-12-28T10:00:00Z GET /health 200 3ms", "Error: secret \"db-creds\" not found", "Back-off restarting failed container app in pod web-7d9c5b6f8-abcde", "listening on http://0.0.0.0:8080/", "basic configuration loaded", "3 tests passed: ok", "bypass=on compass: north"] {
        assert_eq!(lines(line), [line]);
    }
}
