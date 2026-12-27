//! The registry's own tests: a clash of a parent and a running child on one file, and what a restricted session may call.

mod clash_tests {
    use super::super::*;

    fn child(parent: &str, id: &str, title: &str, status: ChildStatus) -> Child {
        Child {
            parent: parent.into(),
            view: ChildView::new(id.into(), title.into(), "general".into(), status),
            job: Job { model_ref: String::new(), max_iterations: 3, block: String::new(), text: None, fixed_return: false, decisions: false, watched: true, contract: None },
            started: None,
            end: watch::channel(None).0,
            last_emit: None,
            interrupted: false,
            coder: None,
            watch: Watch::default(),
            rows: Default::default(),
            remote: None,
        }
    }

    #[test]
    fn a_running_child_that_touched_a_file_is_a_clash_for_its_parent() {
        let c = Children::default();
        let mut one = child("p", "c1", "job-a", ChildStatus::Running);
        one.view.files.push(live::TouchedFile { path: "/w/a.cpp".into(), changed: true });
        c.insert(one);
        c.insert(child("p", "c2", "job-b", ChildStatus::Queued));
        assert_eq!(c.clash("p", "/w/a.cpp"), Some(("job-a".into(), "c1".into())), "context.md section 5: the parent is told before it writes over the child");
        assert_eq!(c.clash("p", "/w/b.cpp"), None);
        assert_eq!(c.clash("q", "/w/a.cpp"), None, "only a child of that session");
        c.finish("c1", ChildStatus::Done, None, "done".into());
        assert_eq!(c.clash("p", "/w/a.cpp"), None, "a child that ended is no writer anymore");
    }

    #[test]
    fn the_pulse_counts_the_same_call_and_the_same_error_in_a_row_and_is_gone_with_the_child() {
        use crate::protocol::ToolCallStatus;
        let c = Children::default();
        c.insert(child("p", "c1", "job-a", ChildStatus::Running));
        let input = serde_json::json!({"path": "/w/a.rs"});
        for _ in 0..3 {
            c.note_call("c1", "edit_file", &input, "edit");
            c.note_result("c1", "edit_file", "edit", ToolCallStatus::Error, "no such file");
        }
        let p = c.pulse("p", "c1").unwrap();
        assert_eq!((p.same_call, p.same_call_tool.as_str(), p.same_error, p.same_error_tool.as_str()), (3, "edit_file", 3, "edit_file"));
        assert_eq!(p.changed, vec!["/w/a.rs".to_string()]);
        c.note_call("c1", "edit_file", &serde_json::json!({"path": "/w/b.rs"}), "edit");
        c.note_result("c1", "edit_file", "edit", ToolCallStatus::Ok, "done");
        let p = c.pulse("p", "c1").unwrap();
        assert_eq!((p.same_call, p.same_error), (1, 0), "another call and an answer that worked end both rows");
        assert!(c.pulse("q", "c1").is_none(), "only the parent's own child");
        c.finish("c1", ChildStatus::Done, None, "done".into());
        assert!(c.pulse("p", "c1").is_none(), "a child that ended has no pulse");
    }

    #[test]
    fn a_coders_events_that_arrive_count_as_its_activity_and_nothing_it_says_reaches_the_pulse() {
        use crate::agent::children::live::ActionStatus;
        let c = Children::default();
        let mut coder = child("p", "c1", "job-a", ChildStatus::Running);
        coder.view.tool = Some("claude".into());
        c.insert(coder);
        let before = c.pulse("p", "c1").unwrap();
        assert!(before.external && before.active_at.is_none());
        // Its stream says it wrote a file, and says the same call twice: KAgent counts the arrival, not the words.
        c.note_external("c1", "edit_file", "all done", Some(("/w/a.rs".into(), true)), None);
        let first = c.pulse("p", "c1").unwrap();
        assert!(first.active_at.is_some(), "an event arrived: its time is the activity (it was none before)");
        std::thread::sleep(std::time::Duration::from_millis(5));
        c.note_external("c1", "edit_file", "all done", Some(("/w/a.rs".into(), true)), Some(ActionStatus::Done));
        c.push_tail("c1", "I am finished");
        let p = c.pulse("p", "c1").unwrap();
        assert!(p.active_at > first.active_at, "each event moves the time");
        assert!(p.changed.is_empty() && p.last_action.is_none() && p.steering.is_empty() && (p.same_call, p.same_error) == (0, 0), "the coder's claims are not in its pulse");
    }
}

mod mcp_tests {
    use super::super::Restriction;

    #[test]
    fn a_subagent_has_the_tools_of_an_mcp_server_only_when_its_groups_name_the_server() {
        let free = Restriction { groups: None, read_only: false, child: true, worker: false, planner: false, answer_schema: None, write_guard: None, worker_box: None };
        assert!(free.allows("system_info") && !free.allows("mcp__files__read"), "no group list: every enabled built-in group, no server");
        let named = Restriction { groups: Some(vec!["mcp__files".into()]), ..free };
        assert!(named.allows("mcp__files__read") && !named.allows("mcp__other__read") && !named.allows("system_info"));
    }

    #[test]
    fn the_code_graph_is_in_a_profile_without_groups_and_in_one_that_names_it() {
        let free = Restriction { groups: None, read_only: true, child: true, worker: false, planner: false, answer_schema: None, write_guard: None, worker_box: None };
        assert!(free.allows("mcp__code-graph__query_graph"), "explore and general have it (the session's project decides the rest)");
        assert!(!free.allows("mcp__code-graphs__query_graph") && !free.allows("mcp__code-graph"), "only the group itself");
        let named = Restriction { groups: Some(vec!["files".into()]), ..free.clone() };
        assert!(!named.allows("mcp__code-graph__query_graph"), "a group list without it");
        let with = Restriction { groups: Some(vec![kagent_core_group()]), ..free };
        assert!(with.allows("mcp__code-graph__get_minimal_context"));
    }

    fn kagent_core_group() -> String {
        crate::tools::CODE_GRAPH_GROUP.to_string()
    }
}
