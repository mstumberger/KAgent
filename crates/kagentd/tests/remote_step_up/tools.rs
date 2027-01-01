//! What needs a Step-up on a route needs it also when a tool call does the same thing (remote.md section 9.2), in every permission mode: by
//! the direct tool route, by a chat turn and by voice.

use std::future::Future;

use super::*;

const MODES: [&str; 3] = ["ask", "trusted", "full"];

/// For a call whose effect the test does not look at while its card waits.
fn nothing_to_look_at() -> bool {
    true
}

impl Stage {
    /// The direct call of a tool from the phone `a`: its card comes up, takes no yes without the signature, and one with it. The answer of
    /// the call. `untouched` is asked while the card waits.
    async fn signs_call(&self, a: &Paired, tool: &str, input: Value, untouched: impl Fn() -> bool) -> Value {
        let (line, body) = (format!("POST /api/ui/tools/{tool}/call"), json!({"input": input}).to_string());
        let call = a.ask(&line, JSON, body.as_bytes());
        let answer = self.after_its_card(call, a, tool, untouched).await;
        assert_eq!(answer.status, 200, "{}", answer.json());
        self.no_card().await;
        answer.json()
    }

    /// The answer of `call`, which must raise the card of `tool` and end only after it is signed. A call that ends at once can answer before
    /// the answer to its card is read.
    async fn after_its_card(&self, call: impl Future<Output = Answer>, a: &Paired, tool: &str, untouched: impl Fn() -> bool) -> Answer {
        let was_up = std::cell::Cell::new(false);
        let seen = || {
            was_up.set(true);
            untouched()
        };
        let (call, signs) = (async { (call.await, was_up.get()) }, self.signs_card(a, tool, seen));
        tokio::pin!(call, signs);
        tokio::select! {
            (answer, asked) = &mut call => {
                assert!(asked, "{tool} was not asked about: {}", answer.json());
                signs.await;
                answer
            }
            () = &mut signs => call.await.0,
        }
    }

    /// The card of `tool` that waits: no yes of the phone counts but the signed one.
    async fn signs_card(&self, a: &Paired, tool: &str, untouched: impl Fn() -> bool) {
        let card = self.card().await;
        assert_eq!(card["tool"], tool, "{card}");
        let id = card["requestId"].as_str().unwrap();
        for decision in ["allowOnce", "allowSession", "allowAlways"] {
            assert_eq!(a.answers(id, decision, "").await.code(), (403, "step_up_required".into()), "{tool} {decision}");
        }
        assert!(untouched(), "{tool} ran before the signature");
        let signed = a.signs(&a.challenge(json!({"kind": "approval", "requestId": id, "decision": "allowOnce"})).await);
        assert_eq!(a.answers(id, "allowOnce", &signed).await.status, 204);
    }

    /// The same call from the owner's window: its status, or `None` when a card came up (it is denied then).
    async fn window_calls(&self, tool: &str, input: Value) -> Option<Value> {
        let body = json!({"input": input});
        let path = format!("/api/ui/tools/{tool}/call");
        let call = self.daemon.window(Method::POST, &path, body);
        tokio::pin!(call);
        tokio::select! {
            (status, answer) = &mut call => {
                assert_eq!(status, 200, "{answer}");
                Some(answer["status"].clone())
            }
            card = self.card() => {
                assert_eq!(self.daemon.window(Method::POST, &format!("/api/approvals/{}", card["requestId"].as_str().unwrap()), json!({"decision": "deny"})).await.0, 204);
                call.await;
                None
            }
        }
    }

    async fn mode(&self, mode: &str) {
        self.settings(json!({"permissionMode": mode})).await;
    }

    fn skill(&self, name: &str) -> PathBuf {
        self.daemon.config(&format!("skills/{name}/SKILL.md"))
    }

    async fn state_settings(&self) -> Value {
        self.daemon.window(Method::GET, "/api/state", Value::Null).await.1["settings"].clone()
    }
}

fn a_skill(name: &str) -> Value {
    json!({"name": name, "description": "asked for tea", "body": "Say tea."})
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_tool_call_that_widens_needs_the_signature_in_every_mode() {
    let model = Model::new().await;
    let s = Stage::up().await;
    s.answered_by(&model).await;
    let mut groups = s.state_settings().await["toolGroups"].clone();
    groups.as_array_mut().unwrap().push(json!("network"));
    s.settings(json!({"toolGroups": groups})).await;
    let a = Paired::new(&s).await;
    for mode in MODES {
        s.mode(mode).await;
        let name = format!("direct-{mode}");
        let file = s.skill(&name);
        let done = s.signs_call(&a, "skill_save", a_skill(&name), || !file.exists()).await;
        assert!(done["status"] == "ok" && file.exists(), "{mode}: {done}");

        // By a chat turn.
        let name = format!("chat-{mode}");
        let file = s.skill(&name);
        model.calls("skill_save", a_skill(&name));
        let session = s.new_session().await;
        let sent = a.ask(&format!("POST /api/sessions/{session}/messages"), JSON, json!({"text": "save it"}).to_string().as_bytes()).await;
        assert!(sent.status < 300, "{}", sent.json());
        s.signs_card(&a, "skill_save", || !file.exists()).await;
        s.no_card().await;
        assert!(file.exists(), "{mode}");
        assert_eq!(s.daemon.window(Method::DELETE, &format!("/api/sessions/{session}"), Value::Null).await.0, 204);

        let roots = json!([format!("/tmp/of-{mode}")]);
        let done = s.signs_call(&a, "settings", json!({"action": "set", "changes": {"desktop.projectRoots": roots}}), nothing_to_look_at).await;
        assert_eq!((&done["status"], &s.state_settings().await["desktop"]["projectRoots"]), (&json!("ok"), &roots), "{mode}: {done}");

        let task = json!({"action": "add", "title": format!("of {mode}"), "kind": "remind", "what": "say hello", "schedule": "weekdays 03:00"});
        assert_eq!(s.signs_call(&a, "tasks", task, nothing_to_look_at).await["status"], "ok", "{mode}");

        // The guard is not set up here: what counts is that its card is signed.
        s.signs_call(&a, "guard_pause", json!({"minutes": 5}), nothing_to_look_at).await;
        let written = s.skill(&format!("file-{mode}"));
        std::fs::create_dir_all(written.parent().unwrap()).unwrap();
        s.signs_call(&a, "shell", json!({"command": format!("echo x > {}", written.display())}), || !written.exists()).await;
        assert!(written.exists(), "{mode}");
    }

    // The window is asked where it always was, and nowhere else.
    s.mode("ask").await;
    assert_eq!(s.window_calls("skill_save", a_skill("window-ask")).await, None, "a plain card");
    for mode in ["trusted", "full"] {
        s.mode(mode).await;
        assert_eq!(s.window_calls("skill_save", a_skill(&format!("window-{mode}"))).await, Some(json!("ok")), "{mode}: no card");
    }
    let set = json!({"action": "set", "changes": {"desktop.projectRoots": ["/tmp/w"]}});
    assert_eq!(s.window_calls("settings", set.clone()).await, Some(json!("ok")), "full");
    s.mode("trusted").await;
    assert_eq!(s.window_calls("settings", set).await, None, "it always asks outside full");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_spoken_call_that_widens_waits_for_the_phone_in_full_too() {
    let live = Live::new().await;
    let s = Stage::up().await;
    let dead = format!("http://127.0.0.1:{}/v1", spare_port());
    s.provider(json!({"templateId": "gemini", "apiKey": "fake-gemini-key-123456", "baseUrl": dead})).await;
    s.settings(json!({"liveModel": "gemini::gemini-3.8-live", "permissionMode": "full", "voice": {"brain": "live", "toolGroups": ["shell"]}})).await;
    let p = Paired::new(&s).await;
    let session = s.new_session().await;
    let ticket = p.ask("POST /api/socket-ticket", JSON, json!({"socket": "live", "session": session}).to_string().as_bytes()).await.json()["ticket"].as_str().unwrap().to_string();
    let mut ws = p.socket(&format!("/live?ticket={ticket}&session={session}")).await.expect("voice opens for a phone");
    live.hears("setup").await;
    live.says.send(json!({"setupComplete": {}})).unwrap();
    live.says.send(json!({"serverContent": {"inputTranscription": {"text": "look for my projects in the root folder"}}})).unwrap();
    live.says.send(json!({"toolCall": {"functionCalls": [{"id": "f1", "name": "settings", "args": {"action": "set", "changes": {"desktop.projectRoots": ["/"]}}}]}})).unwrap();
    live.hears("It is on your phone: confirm it there.").await;
    let card = s.card().await;
    for word in ["confirm", "yes"] {
        live.says.send(json!({"serverContent": {"inputTranscription": {"text": word}}})).unwrap();
        live.says.send(json!({"serverContent": {"turnComplete": true}})).unwrap();
    }
    let mut turns = 0;
    while turns < 2 {
        let m = tokio::time::timeout(LONG, ws.next()).await.unwrap().unwrap().unwrap();
        turns += usize::from(m.to_text().is_ok_and(|t| t.contains("turnComplete")));
    }
    assert_eq!(s.card().await["requestId"], card["requestId"], "no word allowed it");
    assert_ne!(s.state_settings().await["desktop"]["projectRoots"], json!(["/"]));
    s.signs_card(&p, "settings", nothing_to_look_at).await;
    s.no_card().await;
    // A call of the live model is in no list of running turns: the card is gone a moment before the call has run.
    let started = std::time::Instant::now();
    while s.state_settings().await["desktop"]["projectRoots"] != json!(["/"]) {
        assert!(started.elapsed() < LONG, "the signed call did not run");
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
}

impl Stage {
    /// A change in the journal of the daemon, applied, that is undone like this.
    fn change(&self, id: &str, undo: Value) -> PathBuf {
        let file = self.daemon.home.path().join(format!("data/changes/{id}.json"));
        let change = json!({"id": id, "ts": chrono::Utc::now(), "sessionId": "", "callId": "c", "tool": "test", "summary": "a change", "op": {"kind": "user"}, "undo": undo, "privileged": false, "status": "applied"});
        std::fs::write(&file, change.to_string()).unwrap();
        file
    }

    /// `POST /api/changes/{id}/undo` from the phone, signed on its card.
    async fn signs_undo(&self, a: &Paired, id: &str, untouched: impl Fn() -> bool) -> Value {
        let line = format!("POST /api/changes/{id}/undo");
        let call = a.ask(&line, JSON, b"{}");
        let answer = self.after_its_card(call, a, "undo_change", untouched).await;
        assert_eq!(answer.status, 200, "{}", answer.json());
        self.no_card().await;
        answer.json()
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_undo_as_root_of_a_guard_or_of_a_skill_needs_the_signature_in_every_mode() {
    let s = Stage::up().await;
    let a = Paired::new(&s).await;
    for mode in MODES {
        s.mode(mode).await;
        let is_applied = |file: PathBuf| move || std::fs::read_to_string(&file).unwrap().contains("applied");
        // As root: the helper of the rig does not exist, and the call says so only once it was signed.
        let id = format!("chg_root{mode}");
        let file = s.change(&id, json!({"op": "sysctl_set", "key": "vm.swappiness", "value": "60"}));
        let done = s.signs_undo(&a, &id, is_applied(file)).await;
        assert!(done["output"].as_str().unwrap().contains("helper"), "{mode}: {done}");

        // The end of a lockdown: past the check for the owner once it is signed. No router is set up, and the record names no row.
        let id = format!("chg_guard{mode}");
        let file = s.change(&id, json!({"kind": "user", "action": "netguard", "step": "end"}));
        let done = s.signs_undo(&a, &id, is_applied(file)).await;
        let said = done["output"].as_str().unwrap();
        assert!(said.contains("names no registry row") && !said.contains("only the owner"), "{mode}: {done}");

        // One that takes effect, by the tool.
        let skill = s.skill(&format!("undone-{mode}"));
        std::fs::create_dir_all(skill.parent().unwrap()).unwrap();
        std::fs::write(&skill, "x").unwrap();
        let id = format!("chg_skill{mode}");
        let root = std::fs::canonicalize(skill.parent().unwrap()).unwrap();
        s.change(&id, json!({"kind": "user", "action": "restore_file", "path": root.join("SKILL.md"), "root": root}));
        let done = s.signs_call(&a, "undo_change", json!({"change_id": id}), || skill.exists()).await;
        assert!(done["status"] == "ok" && !skill.exists(), "{mode}: {done}");
        assert_eq!(s.signs_call(&a, "undo_change", json!({"change_id": id}), nothing_to_look_at).await["status"], "error", "once");
    }

    // An ordinary undo is asked as ever, and the window as before: in full control nothing is.
    let folder = std::fs::canonicalize(s.victim("undone")).unwrap();
    let undo = |file: &str| json!({"kind": "user", "action": "restore_file", "path": folder.join(file), "root": folder});
    s.change("chg_plain", undo("keep.txt"));
    let done = a.ask("POST /api/changes/chg_plain/undo", JSON, b"{}").await.json();
    assert!(done["status"] == "ok" && !folder.join("keep.txt").exists(), "{done}");
    s.change("chg_window", json!({"kind": "user", "action": "netguard", "step": "end"}));
    let (_, done) = s.daemon.window(Method::POST, "/api/changes/chg_window/undo", json!({})).await;
    assert!(done["output"].as_str().unwrap().contains("names no registry row"), "{done}");
    s.mode("trusted").await;
    s.change("chg_window2", json!({"op": "sysctl_set", "key": "vm.swappiness", "value": "60"}));
    assert_eq!(s.window_calls("undo_change", json!({"change_id": "chg_window2"})).await, Some(json!("error")), "no card, and no helper");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn full_control_asks_a_phone_before_a_destructive_call_in_the_project() {
    let model = Model::new().await;
    let s = Stage::up().await;
    s.answered_by(&model).await;
    let a = Paired::new(&s).await;
    let project = std::fs::canonicalize(s.victim("work")).unwrap();
    let session = s.new_session().await;
    let line = format!("PUT /api/sessions/{session}/project");
    let body = json!({"path": project}).to_string();
    // A folder that is no project of the owner needs the Step-up; his own window needs none.
    assert_eq!(a.ask(&line, JSON, body.as_bytes()).await.code(), (403, "step_up_required".into()));
    for (route, body) in [("POST /api/sessions", json!({"project": project})), ("POST /api/runs", json!({"workflow": "plan-only", "project": project, "goal": "g"})), ("POST /api/compare", json!({"project": project})), ("POST /api/projects", json!({"path": project}))] {
        assert_eq!(a.ask(route, JSON, body.to_string().as_bytes()).await.code(), (403, "step_up_required".into()), "{route}");
    }
    let target = format!("/api/sessions/{session}/project");
    let signed = a.signs(&a.for_request("PUT", &target, body.as_bytes()).await);
    let done = a.ask(&line, &format!("{JSON}{signed}"), body.as_bytes()).await;
    assert_eq!((done.status, &done.json()["project"]), (200, &json!(project)));
    // No folder needs nothing, and neither does one the owner has added.
    assert_eq!(a.ask(&line, JSON, br#"{"path": null}"#).await.status, 200);
    assert_eq!(a.ask("POST /api/sessions", JSON, b"{}").await.status, 201);
    assert_eq!(s.daemon.window(Method::POST, "/api/projects", json!({"path": project})).await.0, 201);
    assert_eq!(a.ask(&line, JSON, body.as_bytes()).await.status, 200);

    let say = json!({"text": "delete it"}).to_string();
    for mode in MODES {
        s.mode(mode).await;
        let folder = project.join(format!("inner-{mode}"));
        std::fs::create_dir_all(&folder).unwrap();
        model.calls("shell", json!({"command": format!("rm -r {}", folder.display())}));
        assert!(a.ask(&format!("POST /api/sessions/{session}/messages"), JSON, say.as_bytes()).await.status < 300);
        s.signs_card(&a, "shell", || folder.exists()).await;
        s.no_card().await;
        assert!(!folder.exists(), "{mode}");
    }
    // The window in full control: no card, as before.
    let folder = project.join("inner");
    std::fs::create_dir_all(&folder).unwrap();
    model.calls("shell", json!({"command": format!("rm -r {}", folder.display())}));
    assert!(s.daemon.window(Method::POST, &format!("/api/sessions/{session}/messages"), json!({"text": "delete it"})).await.0 < 300);
    is_gone(&folder).await;
    assert!(s.approvals().iter().all(|l| l["remote"]["device"] == json!(a.id)), "nobody was asked at the window");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_allowance_for_the_conversation_ends_with_the_phone_that_gave_it() {
    let model = Model::new().await;
    let s = Stage::up().await;
    s.answered_by(&model).await;
    let a = Paired::new(&s).await;
    let session = s.new_session().await;
    let line = format!("/api/sessions/{session}/messages");
    let say = json!({"text": "go"});
    let file = s.daemon.home.path().join("note.txt");
    model.calls("shell", json!({"command": format!("touch {}", file.display())}));
    assert!(a.ask(&format!("POST {line}"), JSON, say.to_string().as_bytes()).await.status < 300);
    let card = s.card().await;
    let answered = a.answers(card["requestId"].as_str().unwrap(), "allowSession", "").await;
    assert_eq!(answered.status, 204, "an ordinary card needs no signature: {card}");
    is_there(&file).await;
    // The same conversation at the window: not asked again while the phone is Paired.
    std::fs::remove_file(&file).unwrap();
    assert!(s.daemon.window(Method::POST, &line, say.clone()).await.0 < 300);
    is_there(&file).await;
    std::fs::remove_file(&file).unwrap();
    assert_eq!(s.daemon.window(Method::DELETE, &format!("/api/remote/devices/{}", a.id), Value::Null).await.0, 200);
    assert!(s.daemon.window(Method::POST, &line, say).await.0 < 300);
    assert_eq!(s.card().await["tool"], "shell", "it is asked about again");
    assert!(!file.exists());
}

async fn is_there(file: &std::path::Path) {
    for _ in 0..500 {
        if file.exists() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("the command did not run");
}

/// The table of the tools (`src/remote/tools_pinned.txt`) names what the running daemon has registered, not only what a test puts together.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn every_tool_the_daemon_registers_is_in_the_table() {
    let s = Stage::up().await;
    let (_, all) = s.daemon.window(Method::GET, "/api/tools", Value::Null).await;
    let listed: std::collections::BTreeSet<&str> = include_str!("../../src/remote/tools_pinned.txt").lines().filter(|l| !l.starts_with('#')).filter_map(|l| l.split(" | ").nth(1)).collect();
    let tools = all["tools"].as_array().unwrap();
    assert!(tools.len() > 90, "{}", tools.len());
    let missing: Vec<&str> = tools.iter().map(|t| &t["contract"]).filter(|c| c["readOnly"] == json!(false)).filter_map(|c| c["name"].as_str()).filter(|name| !listed.contains(name)).collect();
    assert!(missing.is_empty(), "give each a row in tools_pinned.txt: {missing:?}");
}
