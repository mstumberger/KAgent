//! Unit tests of the context helpers; moved from context.rs.

use super::*;
use crate::protocol::ToolCall;
use serde_json::json;

fn convo(turns: usize, size: usize) -> Vec<Message> {
    let mut v = Vec::new();
    for t in 0..turns {
        v.push(Message::user(format!("q{t} {}", "x".repeat(size))));
        let call = ToolCall { id: format!("c{t}"), name: "system_info".into(), input: json!({}) };
        v.push(Message::assistant("", vec![call.clone()]));
        v.push(Message::tool_result(&call, "y".repeat(size), false));
        v.push(Message::assistant(format!("a{t}"), vec![]));
    }
    v
}

#[test]
fn no_trim_when_it_fits_or_budget_unknown() {
    let (kept, dropped) = fit_to_budget(convo(3, 10), 10_000);
    assert_eq!((kept.len(), dropped), (12, 0));
    let (kept, dropped) = fit_to_budget(convo(3, 10_000), history_budget_tokens(0, 0, 0, 0));
    assert_eq!((kept.len(), dropped), (12, 0));
}

#[test]
fn trims_at_user_boundary_and_keeps_pairs() {
    // Each turn is ~2 KB; budget for ~2 turns.
    let (kept, dropped) = fit_to_budget(convo(6, 1000), 1500);
    assert!(dropped > 0);
    assert_eq!(kept[0].role, Role::User);
    assert!(kept[0].content.starts_with("[Note:"));
    // Every assistant tool call is still followed by its result.
    let fixed = sanitize_history(&kept);
    assert_eq!(fixed.len(), kept.len());
    assert!(kept.last().unwrap().content.starts_with("a5"));
}

#[test]
fn a_summary_starts_the_request_and_only_the_messages_after_it_follow() {
    let summary = Message::user("Conversation so far (summary of the first 8 messages):\nEarlier: q0 and q1 were answered.");
    // Without a summary the request is what it was.
    let (plain, dropped) = request_history(&convo(3, 10), None, usize::MAX);
    assert_eq!((dropped, plain.len()), (0, 12));

    let (messages, dropped) = request_history(&convo(3, 10), Some(HistorySummary { message: &summary, upto: 8 }), usize::MAX);
    assert_eq!((dropped, messages.len()), (0, 5), "the summary message, then the stored messages from 8 on");
    assert_eq!(messages[0].content, summary.content, "the summary message comes first");
    assert!(messages[1].content.starts_with("q2"), "{:?}", messages[1].content);
    assert!(messages.iter().skip(1).all(|m| !m.content.starts_with("[Note:")), "nothing was dropped, so there is no note");

    // Still too long: the summary stays and the oldest turns after it go, with the note.
    let (small, dropped) = request_history(&convo(5, 10), Some(HistorySummary { message: &summary, upto: 4 }), 60);
    assert_eq!((dropped, small.len()), (12, 5), "three whole turns after the summary, the last one kept");
    assert_eq!(small[0].content, summary.content, "the summary is never what is dropped");
    assert!(small[1].content.starts_with("[Note: 12 earlier messages were omitted to fit the context window.]\n\nq4"), "the note is on the first kept user message: {}", small[1].content);
}

#[test]
fn always_keeps_the_last_user_turn() {
    let (kept, _) = fit_to_budget(convo(3, 50_000), 10);
    assert_eq!(kept.len(), 4);
    assert!(kept[0].content.contains("q2"));
}

#[test]
fn tool_budget_keeps_priority_groups() {
    use crate::tool::ToolSpec;
    let mk = |n: &str| ToolSpec { name: n.into(), description: "x".repeat(300), input_schema: json!({"type":"object"}) };
    let specs = vec![mk("shell"), mk("system_info"), mk("kernel_info"), mk("trace"), mk("journal")];
    assert_eq!(budget_tools(specs.clone(), 0, 0.35, "").len(), 5);
    assert_eq!(budget_tools(specs.clone(), 100_000, 0.35, "").len(), 5);
    // ~360 chars per tool, 3 chars/token: 1000 tokens * 0.35 = 1050 chars -> 2 tools.
    let kept: Vec<String> = budget_tools(specs.clone(), 1000, 0.35, "").into_iter().map(|t| t.name).collect();
    assert_eq!(kept, vec!["system_info", "kernel_info"]);
    // The request names a group: it is kept first.
    let kept: Vec<String> = budget_tools(specs, 1000, 0.35, "Run this bash command").into_iter().map(|t| t.name).collect();
    assert_eq!(kept, vec!["shell", "system_info"]);
}

#[test]
fn a_group_missing_from_the_priority_list_is_still_kept() {
    use crate::tool::ToolSpec;
    let mk = |name: &str, description: usize| {
        ToolSpec { name: name.into(), description: "x".repeat(description), input_schema: json!({"type":"object"}) }
    };
    // "newgroup" is in no list, so it is considered last, in registry order.
    let specs = vec![mk("known", 300), mk("big", 700), mk("fresh", 300)];
    let groups = |name: &str| match name {
        "known" => "system",
        "big" => "shell",
        _ => "newgroup",
    };
    let names = |context: usize| {
        budget_tools_with(specs.clone(), context, 0.35, "", groups).into_iter().map(|t| t.name).collect::<Vec<_>>()
    };
    // ~1480 chars of specs in a 1050-char budget: system and newgroup fit, shell does not.
    assert_eq!(names(1000), vec!["known", "fresh"]);
    assert_eq!(names(400), vec!["known"], "when it does not fit, it yields like any other group");
}

#[test]
fn hints_in_both_languages() {
    assert_eq!(hinted_groups("pause the music"), vec!["desktop"]);
    assert_eq!(hinted_groups("Predvajaj ta film v VLC"), vec!["desktop"]);
    assert_eq!(hinted_groups("is someone hacking me? block ip on the router"), vec!["security", "router"]);
    assert!(hinted_groups("why is my machine slow").is_empty());
    // A long why question about the computer keeps `coder_run` (coders.md section 14.5: claude-research).
    assert!(hinted_groups("why is it slow since yesterday? investigate").contains(&"coders"));
    // "Claude" also hints the coding agents (coders.md section 4): the console tool and `coder_run` are both offered.
    assert_eq!(hinted_groups("Write to the Claude Code console in the KAgent folder"), vec!["coders", "desktop"]);
    assert_eq!(hinted_groups("Use Claude Code to add a unit test for the parser"), vec!["coders", "desktop"]);
    assert_eq!(hinted_groups("refaktor the parser module"), vec!["coders"]);
    assert_eq!(hinted_groups("go through the codebase and write me a changelog"), vec!["coders"]);
    assert_eq!(hinted_groups("can you see my screen?"), vec!["desktop"]);
    // The agent group (todo list, plan mode, subagents): a "todo" can also be a task.
    assert_eq!(hinted_groups("make a todo list for this"), vec!["tasks", "agent"]);
    assert_eq!(hinted_groups("plan the cleanup first"), vec!["agent"]);
    assert_eq!(hinted_groups("use a subagent for each disk"), vec!["agent"]);
    assert_eq!(hinted_groups("ok, isee no agents running"), vec!["agent"]);
    assert_eq!(hinted_groups("use a worker for each file"), vec!["agent"]);
    // The groups added for `core` mode.
    assert_eq!(hinted_groups("Is the ssh service running on this machine?"), vec!["services"]);
    assert_eq!(hinted_groups("Search the web for the latest kernel version."), vec!["kernel", "web"]);
    assert_eq!(hinted_groups("how much free space is on the disk"), vec!["system"]);
    assert_eq!(hinted_groups("what is the battery temperature"), vec!["hardware"]);
    assert!(hinted_groups("What is 12 times 12?").is_empty());
    assert_eq!(hinted_groups("Add a ticket to review the backup work."), vec!["agent"]);
    assert_eq!(hinted_groups("Naredi načrt"), vec!["agent"]);
    assert!(hinted_groups("explain this").is_empty(), "no plan in explain");
}

#[test]
fn replayed_reasoning_is_counted() {
    let plain = Message::assistant("answer", vec![]);
    let thinking = Message { provider_state: Some(json!([{"type": "thinking", "thinking": "t".repeat(3_000), "signature": "s"}])), ..plain.clone() };
    assert!(message_chars(&thinking) >= message_chars(&plain) + 3_000, "the thinking blocks go with every request that carries them (context.md section 1)");
}

#[test]
fn the_reasoning_kept_for_a_server_is_counted_and_an_old_message_loads() {
    let plain = Message::assistant("answer", vec![]);
    let kept = Message { reasoning: Some("r".repeat(3_000)), ..plain.clone() };
    assert_eq!(message_chars(&kept), message_chars(&plain) + 3_000);
    assert_eq!(reasoning_chars(&kept), 3_000);
    // A file from before the field has none; a message without reasoning does not write the key.
    let old: Message = serde_json::from_value(json!({"role": "assistant", "content": "x"})).unwrap();
    assert_eq!(old.reasoning, None);
    assert!(serde_json::to_value(&plain).unwrap().get("reasoning").is_none());
    assert_eq!(serde_json::to_value(&kept).unwrap()["reasoning"].as_str().map(str::len), Some(3_000));
}

#[test]
fn budget_reserves_prompt_tools_and_output() {
    assert_eq!(history_budget_tokens(32_000, 4_000, 3_000, 9_000), 28_800 - 4_000 - 4_000);
    assert_eq!(history_budget_tokens(1_000, 4_000, 0, 0), 900 - 250);
}

#[test]
fn a_known_window_with_a_larger_output_limit_still_has_a_budget() {
    // The lamma case: the server's window 65,536, the catch-all's output limit 128,000: the budget was 0 and every request was cut to the last message.
    let budget = history_budget_tokens(65_536, 128_000, 4_000, 60_000);
    assert_eq!(budget, 65_536 * 9 / 10 - 16_384 - 64_000 / CHARS_PER_TOKEN);
    assert!(budget > 0);
    assert!(history_budget_tokens(65_536, 128_000, 4_000, 60_000) > 0);
}

#[test]
fn a_large_output_limit_that_still_leaves_a_budget_keeps_the_old_budget() {
    // glm-5v-turbo: 200,000 window, 131,072 output: the budget is what it was (180,000 - 131,072), not 130,000.
    assert_eq!(history_budget_tokens(200_000, 131_072, 0, 0), 48_928);
    // The catch-all, 1,000,000 / 128,000: master's value, 900,000 - 128,000 - (3,000 + 9,000) / 4.
    assert_eq!(history_budget_tokens(1_000_000, 128_000, 3_000, 9_000), 900_000 - 128_000 - 4_000);
    // The case where the old formula had nothing keeps a positive budget.
    assert!(history_budget_tokens(1_000, 4_000, 0, 0) > 0);
}

/// context.md section 8: every message of a request knows its stored index, also past a summary, a repair and a trim.
#[test]
fn the_stored_index_follows_a_message_through_the_summary_the_repair_and_the_trim() {
    let mut stored = convo(5, 10);
    stored.insert(2, Message::tool_result(&crate::protocol::ToolCall { id: "orphan".into(), name: "shell".into(), input: serde_json::json!({}) }, "lost", false));
    let note = Message::user("summary");
    for (upto, budget) in [(None, usize::MAX), (None, 60), (Some(4), usize::MAX), (Some(4), 60)] {
        let (messages, _) = request_history(&stored, upto.map(|upto| HistorySummary { message: &note, upto }), budget);
        let index = request_indices(&stored, upto, messages.len());
        assert_eq!(index.len(), messages.len());
        for (at, (m, i)) in messages.iter().zip(&index).enumerate() {
            if upto.is_some() && at == 0 {
                assert_eq!(*i, usize::MAX);
            } else {
                assert_eq!((m.role, &m.tool_call_id), (stored[*i].role, &stored[*i].tool_call_id), "{upto:?} {budget} at {at}");
                assert!(m.content.ends_with(&stored[*i].content), "{upto:?} {budget} at {at}");
            }
        }
    }
}
