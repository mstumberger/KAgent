//! Graph flows at the real daemon (flows.md sections 2.7 and 2.9): what a phone may do without its signature, and the boot that denies a card
//! of a flow nobody watches.

use super::*;

const PROJECT: &str = "flow-project";

fn flow() -> Value {
    json!({"definition": {"name": "mine", "description": "d", "nodes": [
        {"id": "start", "kind": "start"},
        {"id": "ask", "kind": "wait_owner", "text": "Go on?", "buttons": ["Go"]},
        {"id": "work", "kind": "worker", "worker": {"kind": "subagent", "profile": "implementer"}, "prompt": "Clean up."},
        {"id": "done", "kind": "end", "result": "ok"}
    ], "edges": [{"from": "start", "to": "ask"}, {"from": "ask", "to": "work", "on": "Go"}, {"from": "work", "to": "done"}]}})
}

impl Stage {
    async fn run(&self, id: &str) -> Value {
        self.daemon.window(Method::GET, &format!("/api/runs/{id}"), Value::Null).await.1
    }

    /// The node of the run once `is` holds for it.
    async fn node(&self, id: &str, node: &str, what: &str, is: impl Fn(&Value) -> bool) -> Value {
        for _ in 0..500 {
            let run = self.run(id).await;
            let one = run["flow"]["nodes"].as_array().and_then(|n| n.iter().find(|n| n["id"] == node)).cloned().unwrap_or_default();
            if is(&one) {
                return one;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!("the node {node} never was {what}: {}", self.run(id).await);
    }

    /// The flow `mine`, started by the owner; it stands at its question.
    async fn started(&self) -> String {
        let project = std::fs::canonicalize(self.victim(PROJECT)).unwrap();
        assert_eq!(self.daemon.window(Method::POST, "/api/projects", json!({"path": project})).await.0, 201);
        let (status, made) = self.daemon.window(Method::POST, "/api/flows", flow()).await;
        assert_eq!(status, 201, "{made}");
        let (status, run) = self.daemon.window(Method::POST, "/api/flows/mine/run", json!({"project": project, "goal": "g"})).await;
        assert_eq!(status, 201, "{run}");
        let id = run["id"].as_str().unwrap().to_string();
        self.node(&id, "ask", "asking", |n| n["ask"]["since"].is_string()).await;
        id
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_phone_reads_flows_and_writes_starts_and_answers_none_without_its_signature() {
    let s = Stage::up().await;
    let a = Paired::new(&s).await;
    let id = s.started().await;
    for path in ["/api/flows", "/api/flows/mine", "/api/flows/mine/schedule", &format!("/api/runs/{id}")] {
        assert_eq!(a.ask(&format!("GET {path}"), "", b"").await.status, 200, "{path}");
    }
    assert_eq!(a.ask("POST /api/flows/mine/check", JSON, flow().to_string().as_bytes()).await.status, 200, "it writes nothing");
    let since = s.run(&id).await["flow"]["nodes"][1]["ask"]["since"].clone();
    let mut other = flow();
    other["definition"]["name"] = "other".into();
    let answer = format!("/api/runs/{id}/nodes/ask/answer");
    for (method, path, body) in [
        ("POST", "/api/flows", other),
        ("PUT", "/api/flows/mine", flow()),
        ("DELETE", "/api/flows/mine", json!({})),
        ("POST", "/api/flows/mine/run", json!({"project": s.daemon.home.path().join(PROJECT), "goal": "g"})),
        ("PUT", "/api/flows/mine/schedule", json!({"schedule": "weekdays 08:30", "goal": "g", "project": s.daemon.home.path().join(PROJECT)})),
        ("DELETE", "/api/flows/mine/schedule", json!({})),
        ("POST", &answer, json!({"button": "Go", "since": since})),
    ] {
        assert_eq!(a.ask(&format!("{method} {path}"), JSON, body.to_string().as_bytes()).await.code(), (403, "step_up_required".into()), "{method} {path}");
    }
    let (_, all) = s.daemon.window(Method::GET, "/api/flows", Value::Null).await;
    assert_eq!(all["flows"].as_array().unwrap().iter().map(|f| f["name"].clone()).collect::<Vec<_>>(), [json!("mine")], "nothing was written or deleted");
    assert_eq!(s.daemon.window(Method::GET, "/api/runs", Value::Null).await.1["runs"].as_array().unwrap().len(), 1, "nothing was started");
    assert!(s.run(&id).await["flow"]["nodes"][1]["ask"].is_object(), "it still asks");
    // With the signature the same answer is taken.
    let body = json!({"button": "Go", "since": since}).to_string();
    let signed = a.signs(&a.for_request("POST", &answer, body.as_bytes()).await);
    let taken = a.ask(&format!("POST {answer}"), &format!("{JSON}{signed}"), body.as_bytes()).await;
    assert_eq!(taken.status, 200, "{}", taken.json());
}

/// The run on the disk is made one nobody watches while the daemon is down, instead of waiting for a schedule. What the boot wires is the real thing.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_daemon_denies_the_card_of_a_flow_nobody_watches_and_holds_its_node() {
    let model = Model::new().await;
    let mut s = Stage::up().await;
    s.answered_by(&model).await;
    s.settings(json!({"permissionMode": "ask"})).await;
    let folder = s.victim("victim");
    model.calls("shell", json!({"command": format!("rm -r {}", folder.display())}));
    let id = s.started().await;
    s.gateway.abort();
    s.daemon.stop();
    let file = s.daemon.home.path().join("data/runs").join(&id).join("run.json");
    let mut run: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    assert_eq!(run["flow"]["attended"], true, "the route says so");
    run["flow"]["attended"] = false.into();
    std::fs::write(&file, run.to_string()).unwrap();
    s.daemon.restart().await;
    assert_eq!(s.daemon.window(Method::POST, &format!("/api/runs/{id}/continue"), json!({})).await.0, 200);
    let ask = s.node(&id, "ask", "asking", |n| n["ask"].is_object()).await;
    let (status, said) = s.daemon.window(Method::POST, &format!("/api/runs/{id}/nodes/ask/answer"), json!({"button": "Go", "since": ask["ask"]["since"]})).await;
    assert_eq!(status, 200, "{said}");
    let held = s.node(&id, "work", "held", |n| n["ask"]["kind"] == "held").await;
    assert!(held["ask"]["text"].as_str().unwrap().starts_with("`shell` needs your approval, and nobody was there"), "{held}");
    s.no_card().await;
    assert!(folder.join("keep.txt").exists(), "the command never ran");
    let denied = s.approvals();
    assert!(denied.len() == 1 && denied[0].to_string().contains("rule"), "a rule said no, not a person: {denied:?}");
}
