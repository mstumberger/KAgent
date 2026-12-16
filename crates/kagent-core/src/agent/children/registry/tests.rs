//! The registry's own tests: a clash of a parent and a running child on one file, and what a restricted session may call.

mod clash_tests {
    use super::super::*;

    fn child(parent: &str, id: &str, title: &str, status: ChildStatus) -> Child {
        Child {
            parent: parent.into(),
            view: ChildView::new(id.into(), title.into(), "general".into(), status),
            job: Job { model_ref: String::new(), max_iterations: 3, block: String::new(), text: None, fixed_return: false, decisions: false, watched: true },
            started: None,
            end: watch::channel(None).0,
            last_emit: None,
            interrupted: false,
            coder: None,
            watch: Watch::default(),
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
