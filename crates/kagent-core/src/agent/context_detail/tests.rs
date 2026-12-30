//! context.md section 8: the items of a request with every kind of message add up to the parts of its view.

use serde_json::json;

use super::*;
use crate::agent::context_view::{part_chars, parts_of};
use crate::agent::notes::HEADER;
use crate::agent::project;
use crate::protocol::ToolCall;

fn spec(name: &str) -> ToolSpec {
    ToolSpec { name: name.into(), description: format!("does {name}"), input_schema: json!({"type": "object"}) }
}

fn call(id: &str, name: &str, input: Value) -> ToolCall {
    ToolCall { id: id.into(), name: name.into(), input }
}

fn system() -> SystemText {
    let mut s = SystemText::from("You are KAgent.\n");
    s.push("date", "Today: Wednesday 2026-12-30.\n");
    s.push("skills", "\nSkills (call load_skill with the name before using one):\n- slow-machine: why is it slow\n- tea\nAlso available (names only): a, b\n");
    s.push_with("memory", "\nAbout me: x\n", vec![("user.md".into(), 12)]);
    s.push_folder(&project::block("/w/x", &Some(format!("{}\n(cut: AGENTS.md is longer)", "n".repeat(50)))));
    s.push("suffix", "\nskill body\n");
    s.push("suffix", "\nanother\n");
    s
}

/// A summary, then every kind of message; 14 messages of the owner, so some are `more`.
fn messages() -> Vec<Message> {
    let mut thinking = Message::assistant("I will look.", vec![call("c1", "shell", json!({"command": "ls   -la\n /tmp"})), call("c2", "read_file", json!({"path": "/a"}))]);
    thinking.reasoning = Some("hmm".into());
    let mut out = vec![Message::user("Conversation so far (summary of the first 212 messages):\nS"), thinking.clone()];
    out.push(Message::tool_result(&thinking.tool_calls[0], "r".repeat(900), false));
    out.push(Message::tool_result(&thinking.tool_calls[1], "file", false));
    let note = |text: &str| Message::user(format!("{HEADER}\n{text}")).with_via(Via::Note);
    out.push(recalled::note(&["- printer: hallway".into(), "- router: 192.168.88.1".into()]));
    out.push(note(crate::agent::task_file::NOTE_LEAD));
    out.push(note("- x changed"));
    out.push(Message::user("[Agent \"a\" done in 2 s]").with_via(Via::Agent));
    out.push(Message::user("Screen watch: done").with_via(Via::Watch));
    out.extend((0..14).map(|n| Message::user(format!("message {n} {}", "o".repeat(n * 7)))));
    out
}

fn built(messages: &[Message], tools: &[ToolSpec], available: &[ToolSpec], cut: Vec<(usize, u64)>) -> (ContextDetail, Vec<ContextPart>) {
    let system = system();
    // Stored index = place in the request + 100, but for the summary.
    let origin = Origin { index: (0..messages.len()).map(|i| if i == 0 { usize::MAX } else { i + 100 }).collect(), upto: Some(212), shortened: cut };
    let parts = parts_of(part_chars(&system, tools, messages, 1), 7_919);
    let detail = build(&Input { system: &system, tools, messages, head: 1, origin: &origin, available, clean: &|t| t.replace("hunter2", "[removed]") });
    (detail.with_tokens(&parts), parts)
}

fn group<'a>(d: &'a ContextDetail, part: &str) -> &'a [Item] {
    &d.groups.iter().find(|g| g.part == part).unwrap().items
}

fn find<'a>(items: &'a [Item], id: &str) -> &'a Item {
    items.iter().find(|i| i.id == id).unwrap_or_else(|| panic!("no {id} in {items:?}"))
}

#[test]
fn the_items_of_every_part_add_up_to_it_in_characters_and_tokens() {
    let tools = [spec("shell"), spec("read_file"), spec("mcp__notes__add"), spec("mcp__notes__find")];
    let (d, parts) = built(&messages(), &tools, &tools, Vec::new());
    assert_eq!(d.groups.iter().map(|g| g.part.as_str()).collect::<Vec<_>>(), parts.iter().map(|p| p.id.as_str()).collect::<Vec<_>>());
    assert_eq!(parts.len(), 7, "every part is there");
    for part in &parts {
        let items = group(&d, &part.id);
        assert_eq!(items.iter().map(|i| i.chars).sum::<u64>(), part.chars, "{}: characters", part.id);
        assert_eq!(items.iter().map(|i| i.tokens).sum::<u64>(), part.tokens, "{}: tokens", part.id);
    }
    // Where children and `more` are all of an item, they add up too.
    for item in ["messages", "tools", "toolIo"].iter().flat_map(|p| group(&d, p)) {
        let more = item.more.clone().unwrap_or_default();
        assert_eq!(item.children.iter().map(|c| c.chars).sum::<u64>() + more.chars, item.chars, "{}", item.id);
        assert_eq!(item.children.iter().map(|c| c.tokens).sum::<u64>() + more.tokens, item.tokens, "{}", item.id);
    }
}

#[test]
fn the_items_say_what_they_are() {
    let tools = [spec("shell"), spec("mcp__notes__add")];
    let all = [spec("shell"), spec("mcp__notes__add"), spec("journal"), spec("systemd")];
    let mut messages = messages();
    messages.push(Message::user(format!("the password is hunter2\n{}", "long ".repeat(400))));
    let (d, _) = built(&messages, &tools, &all, vec![(102, 4_400)]);

    let system = group(&d, "system");
    assert_eq!(system.iter().map(|i| i.id.as_str()).collect::<Vec<_>>(), ["rules", "date", "skills", "memory", "folder", "agentsMd", "suffix"], "a second suffix joins the first");
    assert_eq!(find(system, "skills").children.iter().map(|c| c.label.as_str()).collect::<Vec<_>>(), ["slow-machine", "tea", "names only: 2"]);
    assert_eq!(find(system, "memory").children[0].label, "user.md");
    assert_eq!(find(system, "agentsMd").note.as_deref(), Some("cut at 4,000 characters"));

    let mcp = find(group(&d, "tools"), "mcp__notes");
    assert_eq!((mcp.label.as_str(), mcp.children[0].label.as_str(), mcp.count), ("MCP: notes", "add", Some(1)));

    assert_eq!(group(&d, "summary")[0].note.as_deref(), Some("of the first 212 messages"));
    let owner = find(group(&d, "messages"), "owner");
    assert_eq!((owner.count, owner.children.len(), owner.more.as_ref().map(|m| m.count)), (Some(15), 10, Some(5)));
    let biggest = &owner.children[0];
    assert!(biggest.label.starts_with("the password is [removed] long long") && biggest.label.chars().count() == LABEL_CHARS && !biggest.label.contains('\n'), "{}", biggest.label);
    assert_eq!(biggest.index, Some(messages.len() - 1 + 100), "the stored index, not the request's");
    assert_eq!(find(group(&d, "messages"), "assistant").count, Some(1));

    let shell = find(group(&d, "toolIo"), "shell");
    assert_eq!((shell.count, shell.children[0].label.as_str()), (Some(1), "ls -la /tmp"));
    assert_eq!((shell.children[0].index, shell.children[0].note.as_deref()), (Some(102), Some("shortened")), "the index of the result");
    assert_eq!(find(group(&d, "toolIo"), "read_file").children[0].note, None);

    assert_eq!(group(&d, "reasoning")[0].count, Some(1));
    let notes = group(&d, "notes");
    assert_eq!(notes.iter().map(|i| i.id.as_str()).collect::<Vec<_>>(), ["recalled", "taskNote", "reports", "watch", "other"]);
    assert_eq!(find(notes, "recalled").children.iter().map(|c| c.label.as_str()).collect::<Vec<_>>(), ["printer", "router"]);
    assert_eq!(find(notes, "reports").children[0].index, Some(107));

    assert_eq!(d.not_sent.tools.iter().map(|t| (t.group.as_str(), t.count)).collect::<Vec<_>>(), [("services", 2)]);
    assert_eq!(d.not_sent.skills_by_name, ["a", "b"]);
    assert_eq!(d.not_sent.shortened, Shortened { count: 1, chars: 4_400 });
}

#[test]
fn a_call_is_named_by_its_main_argument() {
    let clean = |t: &str| crate::secrets::scrub(t);
    let named = |input: Value| call_label(&clean, &input);
    assert_eq!(named(json!({"command": "ls   -la\n /tmp", "cwd": "/w"})), "ls -la /tmp");
    assert_eq!(named(json!({"content": "body", "path": "/a/b.txt"})), "/a/b.txt", "a well-known key before any other");
    assert_eq!(named(json!({"pattern": "todo", "query": "disk"})), "disk", "the keys have an order");
    assert_eq!(named(json!({"count": 3, "unit": "sshd.service"})), "sshd.service", "else the first string");
    assert_eq!(named(json!({"path": "", "count": 3})), r#"{"count":3,"path":""}"#, "no string: the JSON");
    assert_eq!(named(json!({})), "{}");

    let secret = named(json!({"command": "login --password=hunter2hunter2 now"}));
    assert_eq!(secret, "login --[removed] now");
    assert_eq!(named(json!({"password": "hunter2hunter2"})), "[removed]", "a secret that only its key names");

    let folders = "notes/".repeat(20);
    for start in ["/tmp/", "~/", "./"] {
        let shown = named(json!({"path": format!("{start}{folders}big-file.txt")}));
        assert!(shown.starts_with("...") && shown.ends_with("notes/big-file.txt") && shown.chars().count() == LABEL_CHARS, "a path keeps its end: {shown}");
    }
    let long = named(json!({"query": format!("{}end", "word ".repeat(40))}));
    assert!(long.starts_with("word word") && !long.ends_with("end") && long.chars().count() == LABEL_CHARS, "other text keeps its start: {long}");
}

#[test]
fn an_answer_that_only_calls_a_tool_says_so() {
    let messages = [Message::assistant("", vec![call("c1", "shell", json!({"command": "ls"}))]), Message::assistant("", Vec::new())];
    let system = SystemText::from("You are KAgent.\n");
    let origin = Origin { index: vec![0, 1], upto: None, shortened: Vec::new() };
    let d = build(&Input { system: &system, tools: &[], messages: &messages, head: 0, origin: &origin, available: &[], clean: &|t| t.to_string() });
    let mut labels: Vec<&str> = find(group(&d, "messages"), "assistant").children.iter().map(|c| c.label.as_str()).collect();
    labels.sort();
    assert_eq!(labels, ["(no text)", "(tool call only)"]);
}
