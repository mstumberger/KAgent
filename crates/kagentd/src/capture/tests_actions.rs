//! What a capture becomes (extension.md section 6): the ticket, the retry, the limits over HTTP, the memory candidate, the conversation,
//! the provider that must have been shown. The model is scripted; nothing leaves the machine.

use reqwest::Method;
use serde_json::{json, Value};

use super::tests::{origin, rig, rig_with, Rig};
use super::EXTENSION_ID;
use crate::memory::MemorySource;
use crate::tickets::{Filter, State};

async fn send(r: &Rig, key: &str, body: Value) -> reqwest::Response {
    r.with_key(Method::POST, "/api/capture", key, Some(&origin(EXTENSION_ID))).json(&body).send().await.unwrap()
}

fn page(extra: Value) -> Value {
    let mut v = json!({"kind": "selection", "title": "Rust 2024 news", "url": "https://example.com/news", "selection": "The edition lands in February.\n\nSecond paragraph."});
    for (k, x) in extra.as_object().unwrap() {
        v[k] = x.clone();
    }
    v
}

pub async fn wait_assistant(r: &Rig, session: &str) {
    for _ in 0..100 {
        if r.cap.agent.messages(session).await.unwrap().iter().any(|m| m.role == kagent_core::protocol::Role::Assistant) {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    panic!("the turn of {session} did not answer");
}

#[tokio::test]
async fn a_ticket_is_a_backlog_item_with_the_quote_the_links_and_the_project() {
    let r = rig().await;
    let key = r.pair_as(EXTENSION_ID).await;
    let res = send(&r, &key, page(json!({"note": "read before Monday", "project": "kagent", "labels": ["web", "rust"], "fragmentUrl": "https://example.com/news#:~:text=The%20edition"}))).await;
    assert_eq!(res.status(), 201);
    assert_eq!(res.headers()["access-control-allow-origin"], origin(EXTENSION_ID).as_str());
    let body: Value = res.json().await.unwrap();
    assert_eq!(body["action"], "ticket");
    let k = body["ticket"]["key"].as_str().unwrap();
    assert!(k.starts_with("KA"), "{k}");
    assert_eq!(body["ticket"]["url"], format!("http://127.0.0.1:7878/tickets/{k}").as_str());
    assert!(body["conversation"].is_null() && body["memory"].is_null());
    let t = r.cap.tickets.get(k).unwrap();
    assert_eq!((t.state, t.title.as_str(), t.labels.clone()), (State::Backlog, "Rust 2024 news", vec!["web".to_string(), "rust".to_string()]));
    assert!(t.project.as_deref().unwrap().ends_with("projects/kagent"));
    assert!(t.outside_text, "a page's text is marked: a move never starts it (factory.md section 12.3)");
    assert!(t.description.starts_with("read before Monday\n\n> The edition lands in February.\n>\n> Second paragraph.\n\nSource: [Rust 2024 news](https://example.com/news)"), "{}", t.description);
    let urls: Vec<(&str, &str)> = t.links.iter().map(|l| (l.value.as_str(), l.label.as_str())).collect();
    assert_eq!(urls, vec![("https://example.com/news", "Rust 2024 news"), ("https://example.com/news#:~:text=The%20edition", "Open at the text")]);
    assert_eq!(t.history[0].by, crate::tickets::By::Owner);
    // The Inbox is the default, and "Inbox" names it.
    for p in [json!({}), json!({"project": "Inbox"})] {
        let b: Value = send(&r, &key, page(p)).await.json().await.unwrap();
        assert!(b["ticket"]["key"].as_str().unwrap().starts_with("IN"), "{b}");
    }
}

/// factory.md sections 12.1 and 12.3: in a project where a move starts the plan, a capture leaves no record, and a page's text is not
/// started even by the owner's own move.
#[tokio::test]
async fn a_capture_never_starts_a_plan() {
    let r = rig().await;
    let project = r.dir.path().join("projects/kagent").to_string_lossy().to_string();
    r.settings.write().unwrap().patch(json!({"desk": {"auto": {project: {"on": true}}}})).unwrap();
    let desk = crate::tickets::desk::Desk::new(r.cap.tickets.clone(), r.cap.agent.clone(), r.settings.clone(), r.dir.path().join("desk"));
    desk.open_queue(vec![7; 32]);
    let key = r.pair_as(EXTENSION_ID).await;
    let body: Value = send(&r, &key, page(json!({"project": "kagent"}))).await.json().await.unwrap();
    let k = body["ticket"]["key"].as_str().unwrap();
    assert_eq!(desk.queue_view()["items"], json!([]));
    crate::tickets::http::change(&r.cap.tickets, k, &json!({"kind": "project", "doneWhen": ["it works"]})).unwrap();
    crate::tickets::http::change(&r.cap.tickets, k, &json!({"state": "todo"})).unwrap();
    assert_eq!(desk.queue_view()["items"], json!([]));
    assert_eq!(r.cap.tickets.get(k).unwrap().notes.last().unwrap().text, crate::tickets::desk::auto::OUTSIDE);
    // Said on purpose, it is his: the next move starts it.
    crate::tickets::http::change(&r.cap.tickets, k, &json!({"textIsMine": true, "state": "backlog"})).unwrap();
    crate::tickets::http::change(&r.cap.tickets, k, &json!({"state": "todo"})).unwrap();
    assert_eq!(desk.queue_view()["items"][0]["key"], json!(k));
}

#[tokio::test]
async fn the_state_of_a_capture_is_for_the_key_that_made_it_and_follows_the_ticket() {
    let r = rig().await;
    let key = r.pair_as(EXTENSION_ID).await;
    let other = r.pair_as("abcdefghijklmnopabcdefghijklmnop").await;
    let made: Value = send(&r, &key, page(json!({}))).await.json().await.unwrap();
    let (id, k) = (made["id"].as_str().unwrap(), made["ticket"]["key"].as_str().unwrap().to_string());
    let get = |key: String, o: String, id: String| r.with_key(Method::GET, &format!("/api/capture/{id}"), &key, Some(&o)).send();
    let st: Value = get(key.clone(), origin(EXTENSION_ID), id.into()).await.unwrap().json().await.unwrap();
    assert_eq!((st["ticket"]["state"].as_str(), st["ticket"]["title"].as_str(), st["action"].as_str()), (Some("backlog"), Some("Rust 2024 news"), Some("ticket")));
    r.cap.tickets.update(&k, crate::tickets::Update { state: Some(State::Done), ..Default::default() }, crate::tickets::By::Owner).unwrap();
    let st: Value = get(key.clone(), origin(EXTENSION_ID), id.into()).await.unwrap().json().await.unwrap();
    assert_eq!(st["ticket"]["state"], "done");
    assert_eq!(get(other, origin("abcdefghijklmnopabcdefghijklmnop"), id.into()).await.unwrap().status(), 404, "another key's capture");
    assert_eq!(get(key, origin(EXTENSION_ID), "c_nothing".into()).await.unwrap().status(), 404);
}

#[tokio::test]
async fn a_retry_with_the_same_client_id_makes_nothing_new() {
    let r = rig().await;
    let key = r.pair_as(EXTENSION_ID).await;
    let first = send(&r, &key, page(json!({"clientId": "u-1"}))).await;
    assert_eq!(first.status(), 201);
    let first: Value = first.json().await.unwrap();
    let again = send(&r, &key, page(json!({"clientId": "u-1"}))).await;
    assert_eq!(again.status(), 200);
    assert_eq!(again.json::<Value>().await.unwrap(), first);
    assert_eq!(r.cap.tickets.list(&Filter::default()).tickets.len(), 1);
}

#[tokio::test]
async fn the_limits_are_refused_before_anything_is_made() {
    let r = rig().await;
    let key = r.pair_as(EXTENSION_ID).await;
    let cases: Vec<(Value, u16)> = vec![
        (page(json!({"selection": "x".repeat(201 * 1024)})), 413),
        (page(json!({"blocks": (0..21).map(|_| json!({"tag": "p", "text": "t"})).collect::<Vec<_>>()})), 400),
        (page(json!({"url": "javascript:alert(1)"})), 400),
        (page(json!({"url": "file:///etc/passwd"})), 400),
        (page(json!({"project": "no-such-project"})), 400),
        (page(json!({"labels": (0..21).map(|i| format!("l{i}")).collect::<Vec<_>>()})), 400),
        (page(json!({"image": {"dataBase64": "AAAA"}})), 400),
        (page(json!({"action": "ask"})), 400),
        (page(json!({"surprise": true})), 400),
    ];
    for (body, status) in cases {
        let res = send(&r, &key, body.clone()).await;
        assert_eq!(res.status().as_u16(), status, "{}", body.to_string().chars().take(120).collect::<String>());
        assert!(res.json::<Value>().await.unwrap()["error"]["message"].is_string());
    }
    let big = send(&r, &key, page(json!({"selection": "x".repeat(150 * 1024), "markdown": "y".repeat(40 * 1024)}))).await;
    assert_eq!(big.status(), 201, "190 KB is under the limit");
    assert_eq!(r.cap.tickets.list(&Filter::default()).tickets.len(), 1, "only the one that passed");
    let t = &r.cap.tickets.list(&Filter::default()).tickets[0];
    assert!(t.description.chars().count() <= 20_000 && t.description.contains("(cut: "), "the quote is cut to the ticket's limit");
}

#[tokio::test]
async fn a_memory_candidate_is_a_file_that_is_not_a_memory_until_the_owner_accepts_it() {
    let r = rig().await;
    let key = r.pair_as(EXTENSION_ID).await;
    let res = send(&r, &key, page(json!({"action": "remember", "selection": "The printer vendorbrand9000 needs firmware zebra-42.", "note": "for later"}))).await;
    assert_eq!(res.status(), 201);
    let body: Value = res.json().await.unwrap();
    let name = body["memory"]["name"].as_str().unwrap().to_string();
    assert!(name.starts_with("web-rust-2024-news-") && body["ticket"].is_null() && body["conversation"].is_null(), "{body}");
    // Held (memory.md section 11.1): no model path reads it, `get` included; only the owner's reader does.
    assert!(r.cap.memory.get(&name).is_none() && r.cap.memory.is_held(&name));
    let m = r.cap.memory.owner_get(&name).unwrap();
    assert_eq!((m.source, m.reviewed, m.candidate(), m.held()), (MemorySource::Capture, false, true, true));
    assert!(m.body.contains("Owner's note: for later") && m.body.contains("> The printer vendorbrand9000") && m.body.contains("Source: [Rust 2024 news]"), "{}", m.body);
    // Not a memory yet: not recalled, not found, not in the prompt, not in the index.
    assert!(r.cap.memory.search("printer vendorbrand9000 firmware zebra-42", 5).is_empty());
    let (block, _) = r.cap.memory.prompt_parts(&crate::memory::MemorySection::default(), "tell me about the printer vendorbrand9000 firmware zebra-42", 0, true);
    assert!(!block.contains("vendorbrand9000"), "{block}");
    assert!(!std::fs::read_to_string(r.dir.path().join("memory/MEMORY.md")).unwrap().contains(&name));
    let view = crate::capture::act::state(&r.cap, &r.cap.items.get(&r.cap.keys.list()[0].id, body["id"].as_str().unwrap()).unwrap());
    assert!(view["memory"].get("status").is_none(), "the state of a memory is not told to a capture key: {view}");
    // The same capture again is the same file.
    let again: Value = send(&r, &key, page(json!({"action": "remember", "selection": "The printer vendorbrand9000 needs firmware zebra-42.", "note": "for later"}))).await.json().await.unwrap();
    assert_eq!(again["memory"]["name"], name.as_str());
    // Accepting it (the window's PUT, with the hash of the text the page showed) makes it the owner's, and then it is recalled.
    let edited = crate::memory::http::edit(&r.cap.memory, &name, &json!({"reviewed": true, "expect": m.content_hash()})).unwrap();
    assert_eq!((edited.source, edited.reviewed), (MemorySource::User, true));
    assert!(edited.origin.as_ref().is_some_and(|o| o.from == "browser" && o.path == "https://example.com/news" && o.hash.starts_with("sha256:")), "an accepted capture keeps its page: {:?}", edited.origin);
    assert_eq!(r.cap.memory.search("printer vendorbrand9000 firmware zebra-42", 5).len(), 1);
}

#[tokio::test]
async fn a_capture_that_looks_like_a_secret_is_not_written_as_a_memory() {
    let r = rig().await;
    let key = r.pair_as(EXTENSION_ID).await;
    let res = send(&r, &key, page(json!({"action": "remember", "selection": "token: abcdefghijklmnop1234"}))).await;
    assert_eq!(res.status(), 422);
    assert!(r.cap.memory.all().iter().all(|m| m.source != MemorySource::Capture));
}

#[tokio::test]
async fn start_on_it_makes_the_ticket_and_a_conversation_in_the_project_with_the_capture_attached() {
    let r = rig().await;
    let key = r.pair_as(EXTENSION_ID).await;
    let res = send(&r, &key, page(json!({"action": "ticket_and_start", "project": "kagent", "note": "Plan how to use this."}))).await;
    assert_eq!(res.status(), 201);
    let body: Value = res.json().await.unwrap();
    let (k, session) = (body["ticket"]["key"].as_str().unwrap(), body["conversation"]["id"].as_str().unwrap());
    assert_eq!(body["conversation"]["url"], format!("http://127.0.0.1:7878/chat/{session}").as_str());
    let meta = r.cap.agent.store().meta(session).await.unwrap();
    assert!(meta.project.as_deref().unwrap().ends_with("projects/kagent"));
    wait_assistant(&r, session).await;
    let first = r.cap.agent.messages(session).await.unwrap().remove(0);
    assert!(first.content.starts_with("Plan how to use this.\n\n[untrusted: page content the owner captured from https://example.com/news"), "{}", first.content);
    assert!(first.content.contains("The edition lands in February."));
    let t = r.cap.tickets.get(k).unwrap();
    assert!(t.links.iter().any(|l| l.kind == crate::tickets::LinkKind::Conversation && l.value == session), "the ticket links the conversation");
    // Without a note the first message names the ticket.
    let b: Value = send(&r, &key, page(json!({"action": "ticket_and_start"}))).await.json().await.unwrap();
    wait_assistant(&r, b["conversation"]["id"].as_str().unwrap()).await;
    let first = r.cap.agent.messages(b["conversation"]["id"].as_str().unwrap()).await.unwrap().remove(0);
    assert!(first.content.starts_with(&format!("Start on {}: Rust 2024 news\n\n[untrusted:", b["ticket"]["key"].as_str().unwrap())), "{}", first.content);
}

#[tokio::test]
async fn ask_makes_no_ticket_and_a_failure_leaves_nothing_behind() {
    let r = rig().await;
    let key = r.pair_as(EXTENSION_ID).await;
    let b: Value = send(&r, &key, page(json!({"action": "ask", "note": "is this relevant to us?"}))).await.json().await.unwrap();
    assert!(b["ticket"].is_null() && b["conversation"]["id"].is_string());
    assert!(r.cap.tickets.list(&Filter::default()).tickets.is_empty());
    // The project's folder is gone: the conversation cannot be made, and the ticket made before it is undone.
    std::fs::remove_dir_all(r.dir.path().join("projects/kagent")).unwrap();
    let before = r.cap.agent.store().list().await.unwrap().len();
    let res = send(&r, &key, page(json!({"action": "ticket_and_start", "project": "kagent"}))).await;
    assert_eq!(res.status(), 400);
    assert!(r.cap.tickets.list(&Filter::default()).tickets.is_empty(), "the ticket is undone");
    assert_eq!(r.cap.agent.store().list().await.unwrap().len(), before, "and so is the session");
}

#[tokio::test]
async fn a_cloud_brain_must_have_been_shown_to_the_owner_first() {
    let r = rig_with(false, vec![]).await;
    let key = r.pair_as(EXTENSION_ID).await;
    for action in ["ask", "ticket_and_start"] {
        let res = send(&r, &key, page(json!({"action": action, "note": "what is it?"}))).await;
        assert_eq!(res.status(), 409, "{action}");
        let e = res.json::<Value>().await.unwrap();
        assert_eq!(e["error"]["code"], "confirm_provider");
        assert!(e["error"]["message"].as_str().unwrap().contains("OpenCode"));
        let wrong = send(&r, &key, page(json!({"action": action, "note": "what is it?", "seenBy": "another"}))).await;
        assert_eq!(wrong.status(), 409, "{action}: the wrong provider");
    }
    assert!(r.cap.tickets.list(&Filter::default()).tickets.is_empty() && r.cap.agent.store().list().await.unwrap().is_empty(), "nothing was made");
    let ok = send(&r, &key, page(json!({"action": "ask", "note": "what is it?", "seenBy": "opencode"}))).await;
    assert_eq!(ok.status(), 201);
    // A ticket and a memory go nowhere: no provider to show.
    assert_eq!(send(&r, &key, page(json!({}))).await.status(), 201);
    assert_eq!(send(&r, &key, page(json!({"action": "remember"}))).await.status(), 201);
}
