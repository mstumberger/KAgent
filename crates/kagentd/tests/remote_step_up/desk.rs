//! Start and Resume of the ticket desk (remote.md section 9.2 B): what makes plans start by themselves needs the signature of the phone, runs
//! once with it, and what waits of the phone goes with it. The queue is paused while a ticket waits: no coding agent is started here.

use super::*;

impl Stage {
    async fn queue(&self) -> Value {
        self.daemon.window(Method::GET, "/api/desk/queue", Value::Null).await.1
    }

    /// The keys of the tickets that wait for their plan.
    async fn waiting(&self) -> Vec<Value> {
        self.queue().await["items"].as_array().unwrap().iter().map(|i| i["key"].clone()).collect()
    }
}

/// `POST route {}` from the phone with a new signature, and the same signature once more, which is refused.
async fn signs_once(a: &Paired, route: &str) {
    let signed = a.signs(&a.for_request("POST", route, b"{}").await);
    let (line, headers) = (format!("POST {route}"), format!("{JSON}{signed}"));
    let done = a.ask(&line, &headers, b"{}").await;
    assert_eq!(done.status, 200, "{route}: {}", done.json());
    assert_eq!(a.ask(&line, &headers, b"{}").await.code(), (403, "step_up_unknown".into()), "{route}: the same proof again");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn start_and_resume_of_the_desk_run_once_with_the_signature_and_not_without() {
    let s = Stage::up().await;
    let a = Paired::new(&s).await;
    let project = std::fs::canonicalize(s.victim("app")).unwrap();
    assert_eq!(s.daemon.window(Method::POST, "/api/projects", json!({"path": project})).await.0, 201);
    // A ready ticket in todo that nothing queued: the project's switch comes after it.
    s.settings(json!({"desk": {"autoPlan": false}})).await;
    let (status, t) = s.daemon.window(Method::POST, "/api/tickets", json!({"project": project, "title": "one", "kind": "project", "state": "todo", "doneWhen": ["it is done"]})).await;
    assert!(status < 300, "{t}");
    let key = t["key"].as_str().or(t["ticket"]["key"].as_str()).expect("a key").to_string();
    s.settings(json!({"desk": {"auto": {project.to_str().unwrap(): {"on": true}}}})).await;

    // Resume, with nothing in the queue. To pause it needs nothing.
    assert_eq!(a.ask("POST /api/desk/pause", JSON, b"{}").await.status, 200);
    assert_eq!(a.ask("POST /api/desk/resume", JSON, b"{}").await.code(), (403, "step_up_required".into()));
    assert_eq!(s.queue().await["paused"], true, "still the owner's pause");
    signs_once(&a, "/api/desk/resume").await;
    assert_eq!(s.queue().await["paused"], false);
    assert_eq!(a.ask("POST /api/desk/pause", JSON, b"{}").await.status, 200);

    // Start. A drag of the phone is no way around it.
    let start = format!("/api/tickets/{key}/desk/start");
    assert_eq!(a.ask(&format!("POST {start}"), JSON, b"{}").await.code(), (403, "step_up_required".into()));
    for state in ["backlog", "todo"] {
        assert_eq!(a.ask(&format!("PUT /api/tickets/{key}"), JSON, json!({"state": state}).to_string().as_bytes()).await.status, 200);
    }
    // Nor is the tool: a move of the agent starts nothing, whoever is behind it.
    s.settings(json!({"permissionMode": "full"})).await;
    let moved = json!({"input": {"action": "update", "key": key, "state": "todo"}}).to_string();
    assert_eq!(a.ask("POST /api/ui/tools/tickets/call", JSON, moved.as_bytes()).await.status, 200);
    assert!(s.waiting().await.is_empty());
    signs_once(&a, &start).await;
    assert_eq!(s.waiting().await, [json!(key)], "once");

    // What waits is the phone's: it goes with it, and the ticket says why.
    assert_eq!(s.daemon.window(Method::DELETE, &format!("/api/remote/devices/{}", a.id), Value::Null).await.0, 200);
    assert!(s.waiting().await.is_empty(), "a revoke takes it out");
    let (_, desk) = s.daemon.window(Method::GET, &format!("/api/tickets/{key}/desk"), Value::Null).await;
    assert_eq!((&desk["round"], &desk["planRun"]), (&json!(0), &Value::Null), "no plan was ever started: {desk}");
}
