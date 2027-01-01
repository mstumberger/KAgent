//! Tests of diagrams.md sections 1, 3, 4 and 8: the tool, the store and the route, without a server.

use super::*;
use axum::body::to_bytes;
use axum::http::header::HeaderMap;
use kagent_core::session::SessionOrigin;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::time::Duration;

const SESSION: &str = "0f1e2d3c-aaaa-4bbb-8ccc-1234567890ab";

fn sample() -> Value {
    json!({"title": "Login", "type": "sequence", "evidence": "illustrative",
        "actors": [{"id": "a", "label": "A"}, {"id": "b", "label": "B"}], "messages": [{"from": "a", "to": "b", "label": "hello"}]})
}

fn setup() -> (tempfile::TempDir, Arc<Diagrams>, DiagramShow) {
    let dir = tempfile::tempdir().unwrap();
    let store = Arc::new(Diagrams::new(dir.path()));
    let tool = DiagramShow::new(store.clone());
    (dir, store, tool)
}

async fn call(tool: &DiagramShow, session: &str, input: Value) -> ToolOutput {
    let mut ctx = ToolContext::standalone(Duration::from_secs(5), 10_000);
    ctx.session_id = session.into();
    tool.call(input, ctx).await.unwrap()
}

fn status_of(res: ApiResult<Response>) -> StatusCode {
    match res {
        Ok(r) => r.status(),
        Err(e) => e.0,
    }
}

async fn read(res: ApiResult<Response>) -> (StatusCode, HeaderMap, String) {
    let res = res.unwrap_or_else(|e| e.into_response());
    let status = res.status();
    let headers = res.headers().clone();
    let bytes = to_bytes(res.into_body(), usize::MAX).await.unwrap();
    (status, headers, String::from_utf8(bytes.to_vec()).unwrap())
}

fn mode(path: &Path) -> u32 {
    std::fs::metadata(path).unwrap().permissions().mode() & 0o777
}

#[tokio::test]
async fn the_call_stores_the_checked_form_and_answers_the_marker() {
    let (dir, store, tool) = setup();
    let out = call(&tool, SESSION, sample()).await;
    assert!(!out.is_error, "{}", out.content);
    assert_eq!(out.content, format!("::diagram{{id=\"{SESSION}/1\"}}\nPut this line on its own line in your answer, exactly as it is, where the diagram belongs."));
    let (status, headers, body) = read(store.stored(SESSION, "1").await).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers[header::CONTENT_TYPE], "application/json");
    assert_eq!(headers[header::CACHE_CONTROL], "no-store");
    let got: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(got["version"], 1);
    assert_eq!(got["type"], "sequence");
    assert_eq!(got["messages"][0]["kind"], "call", "the defaults are filled in");
    let root = dir.path().join("diagrams");
    assert_eq!(mode(&root), 0o700);
    assert_eq!(mode(&root.join(SESSION)), 0o700);
    assert_eq!(mode(&root.join(SESSION).join("1.json")), 0o600);
    assert_eq!(std::fs::read_to_string(root.join(SESSION).join(".count")).unwrap(), "1");
}

#[tokio::test]
async fn a_refused_call_writes_nothing() {
    let (dir, _, tool) = setup();
    let mut bad = sample();
    bad["messages"][0]["to"] = json!("z");
    bad["extra"] = json!(1);
    let out = call(&tool, SESSION, bad).await;
    assert!(out.is_error && out.content.starts_with("not done: the diagram has 2 problems."), "{}", out.content);
    assert!(!dir.path().join("diagrams").exists());
}

#[tokio::test]
async fn a_session_without_a_chat_is_refused() {
    let (dir, store, tool) = setup();
    for id in ["mcp", "", "../evil", "a/b"] {
        let out = call(&tool, id, sample()).await;
        assert!(out.is_error && out.content == NO_SESSION, "{id:?}: {}", out.content);
    }
    let checked = diagram::check(&sample()).unwrap();
    assert_eq!(store.save("../evil", &checked).await.expect_err("refused").to_string(), NO_SESSION);
    assert!(!dir.path().join("diagrams").exists());
}

#[tokio::test]
async fn the_route_answers_400_and_404() {
    let (dir, store, tool) = setup();
    for id in ["..", "../evil", "a/b", "a.b", "", "a b"] {
        assert_eq!(status_of(store.stored(id, "1").await), StatusCode::BAD_REQUEST, "session {id:?}");
    }
    for n in ["", "0", "01", "201", "x", "1.json", "-1"] {
        assert_eq!(status_of(store.stored(SESSION, n).await), StatusCode::BAD_REQUEST, "id {n:?}");
    }
    let (status, _, body) = read(store.stored(SESSION, "1").await).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert!(body.contains("no such diagram"), "{body}");
    call(&tool, SESSION, sample()).await;
    assert_eq!(status_of(store.stored(SESSION, "2").await), StatusCode::NOT_FOUND);
    // A link in place of a file is not followed.
    let other = "0f1e2d3c-aaaa-4bbb-8ccc-000000000001";
    std::fs::create_dir(dir.path().join("diagrams").join(other)).unwrap();
    std::os::unix::fs::symlink(dir.path().join("diagrams").join(SESSION).join("1.json"), dir.path().join("diagrams").join(other).join("1.json")).unwrap();
    assert_eq!(status_of(store.stored(other, "1").await), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn the_numbers_wrap_at_200() {
    let (dir, _, tool) = setup();
    for i in 1..=201 {
        let out = call(&tool, SESSION, sample()).await;
        let want = if i <= 200 { i } else { 1 };
        assert!(out.content.starts_with(&marker(SESSION, want)), "call {i}: {}", out.content);
    }
    let n = std::fs::read_dir(dir.path().join("diagrams").join(SESSION)).unwrap().count();
    assert_eq!(n, 201, "200 diagrams and the count");
}

#[tokio::test]
async fn files_go_with_the_session_and_its_subagents() {
    let (dir, store, tool) = setup();
    let sessions = SessionStore::new(dir.path().join("sessions")).unwrap();
    let parent = sessions.create_with("parent", SessionOrigin::Chat, None).await.unwrap().id;
    let child = sessions.create_with("child", SessionOrigin::Subagent, Some(parent.clone())).await.unwrap().id;
    let other = sessions.create("other").await.unwrap().id;
    for session in [&parent, &child, &other] {
        call(&tool, session, sample()).await;
    }
    store.remove_all(&store.family(&sessions, &parent).await).await;
    let root = dir.path().join("diagrams");
    assert!(!root.join(&parent).exists() && !root.join(&child).exists());
    assert!(root.join(&other).join("1.json").is_file());
}

/// tools.md section 22: MUT, risk low, no approval; the schema stays small and lets a list come as text.
#[test]
fn the_contract() {
    let (_dir, _, tool) = setup();
    let c = tool.contract();
    assert_eq!(c.name, "diagram_show");
    assert!(!c.read_only && !c.needs_approval && !c.always_ask && !c.privileged && !c.destructive);
    assert_eq!((c.risk, c.side_effect), (Risk::Low, SideEffect::Workspace));
    let a = tool.assess(&sample());
    assert!(!a.needs_approval && a.rule_key == "diagram_show" && a.summary == "diagram Login");
    assert_eq!(c.input_schema["required"], json!(["title", "type", "evidence"]));
    for list in ["actors", "messages", "spans", "nodes", "edges"] {
        assert!(c.input_schema["properties"][list]["anyOf"][1] == json!({"type": "string"}), "{list}");
    }
    let size = serde_json::to_string(&json!({"description": c.description, "input_schema": c.input_schema})).unwrap().len();
    println!("diagram_show: {size} characters of JSON");
    assert!(size < 3_300, "{size}");
    // The shared schema check lets the lists and enums through to the tool's own refusals.
    let bad = json!({"title": "t", "type": "timeline", "evidence": "x", "actors": "nope", "spans": 3, "nodes": 4});
    assert!(kagent_core::util::validate_schema(&c.input_schema, &bad).is_empty());
}

/// diagrams.md section 6: the bundled skill is there, short, reserved, and says what the model has to decide.
#[test]
fn the_bundled_skill() {
    let raw = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../skills/diagram-design/SKILL.md")).unwrap();
    assert!(raw.starts_with("---\nname: diagram-design\n"), "{}", &raw[..40.min(raw.len())]);
    assert!(raw.lines().count() <= 60, "{} lines", raw.lines().count());
    assert!(!raw.contains('\u{2014}'), "no em dashes");
    assert!(kagent_core::skills::author::RESERVED.contains(&"diagram-design"), "a user skill cannot take its name");
    for said in ["diagram_show", "sequence", "waterfall", "`flow`", "widget_show", "measured", "from_source", "illustrative", "one or two lines", "marker line"] {
        assert!(raw.contains(said), "the skill says '{said}'");
    }
    // Each example of the skill is a diagram the tool accepts.
    let examples: Vec<&str> = raw.split("```json\n").skip(1).map(|p| p.split("```").next().unwrap()).collect();
    assert_eq!(examples.len(), 3);
    for example in examples {
        let value: Value = serde_json::from_str(example).unwrap();
        diagram::check(&value).unwrap_or_else(|e| panic!("{e}"));
    }
}
