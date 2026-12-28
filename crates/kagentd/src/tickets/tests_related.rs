//! Related work (tickets.md section 11): what is matched, why, and the bounds.

use std::time::{Duration, Instant};

use super::related::{compute, compute_within, words, ChangeRef, RunRef, SessionRef, Sources, PER_KIND, TOTAL};
use super::*;

fn t(key: &str, title: &str, description: &str) -> Ticket {
    let now = Utc::now();
    Ticket {
        key: key.into(),
        project: Some("/p".into()),
        title: title.into(),
        description: description.into(),
        state: State::Todo,
        priority: Priority::None,
        labels: vec![],
        parent: None,
        links: vec![],
        assignee: None,
        done_when: vec![],
        kind: None,
        ready: true,
        context: None,
        outside_text: false, from_phone: false,
        notes: vec![],
        history: vec![],
        out_of_line: vec![],
        jira: None,
        created_at: now,
        updated_at: now,
    }
}

fn link(kind: LinkKind, value: &str) -> Link {
    Link { kind, value: value.into(), label: String::new() }
}

fn why_of<'a>(r: &'a super::related::Related, id: &str) -> &'a Vec<String> {
    &r.related.iter().find(|i| i.id == id).unwrap_or_else(|| panic!("{id} not related: {:?}", r.related)).why
}

#[test]
fn tickets_are_related_by_relation_mention_link_and_words() {
    let mut a = t("KA-1", "Fix the overlay focus", "The overlay loses focus after a click on the panel. See KA-4.");
    a.links = vec![link(LinkKind::Commit, "abc1234def"), link(LinkKind::Url, "https://x.test/a")];
    let mut child = t("KA-2", "Child", "unrelated words only");
    child.parent = Some("KA-1".into());
    let mut linked = t("KA-3", "Other", "zzz");
    linked.links = vec![link(LinkKind::Commit, "ABC1234ffff")];
    let mentioned = t("KA-4", "Something", "zzz");
    let mentions_me = t("KA-5", "Else", "this relates to KA-1 somehow");
    let not_me = t("KA-6", "Else", "this relates to KA-12 somehow, not KA-1x");
    let words_only = t("KA-7", "Overlay focus click", "the panel overlay focus click");
    let two_words = t("KA-8", "Overlay focus", "nothing else");
    let mut other_project = t("KA-9", "Overlay focus click panel", "");
    other_project.project = Some("/other".into());
    let src = Sources { tickets: vec![a.clone(), child, linked, mentioned, mentions_me, not_me, words_only, two_words, other_project], ..Default::default() };
    let r = compute(&a, &src);
    assert_eq!(why_of(&r, "KA-2"), &vec!["its child".to_string()]);
    assert_eq!(why_of(&r, "KA-3"), &vec!["links the same commit abc1234".to_string()]);
    assert_eq!(why_of(&r, "KA-4"), &vec!["mentions KA-4".to_string()]);
    assert_eq!(why_of(&r, "KA-5"), &vec!["KA-5 mentions it".to_string()]);
    assert!(why_of(&r, "KA-7")[0].starts_with("shares words: "), "{:?}", why_of(&r, "KA-7"));
    for id in ["KA-6", "KA-8", "KA-9", "KA-1"] {
        assert!(!r.related.iter().any(|i| i.id == id), "{id} must not be listed");
    }
    assert!(!r.truncated);
}

#[test]
fn runs_conversations_and_changes_are_found_with_a_reason() {
    let mut a = t("KA-1", "Fix the loop", "");
    a.links = vec![link(LinkKind::Conversation, "sess_a")];
    let run = |id: &str, ticket: Option<&str>, goal: &str, origin: Option<&str>| RunRef {
        id: id.into(),
        title: id.into(),
        goal: goal.into(),
        state: "working".into(),
        ticket: ticket.map(str::to_string),
        tasks: vec![],
        origin_session: origin.map(str::to_string),
        run_session: format!("rs_{id}"),
    };
    let mut task_run = run("run_2", None, "x", None);
    task_run.tasks = vec![("T3".into(), "KA-1".into())];
    let src = Sources {
        tickets: vec![a.clone()],
        runs: vec![run("run_1", Some("KA-1"), "x", None), task_run, run("run_3", None, "do KA-1 now", None), run("run_4", None, "other", Some("sess_a")), run("run_5", None, "KA-10", None)],
        sessions: vec![
            SessionRef { id: "sess_a".into(), title: "chat".into(), summary: String::new() },
            SessionRef { id: "sess_b".into(), title: "talk about KA-1".into(), summary: String::new() },
            SessionRef { id: "rs_run_1".into(), title: "worker".into(), summary: String::new() },
            SessionRef { id: "sess_c".into(), title: "nothing".into(), summary: "nothing".into() },
        ],
        changes: vec![
            ChangeRef { id: "c1".into(), session: "sess_a".into(), summary: "edit a".into() },
            ChangeRef { id: "c2".into(), session: "rs_run_1".into(), summary: "edit b".into() },
            ChangeRef { id: "c3".into(), session: "x".into(), summary: "edit for KA-1".into() },
            ChangeRef { id: "c4".into(), session: "x".into(), summary: "edit KA-11".into() },
        ],
    };
    let r = compute(&a, &src);
    assert_eq!(why_of(&r, "run_1"), &vec!["this is the run's ticket".to_string()]);
    assert_eq!(why_of(&r, "run_2"), &vec!["task T3 of the run is this ticket".to_string()]);
    assert_eq!(why_of(&r, "run_3"), &vec!["the goal mentions KA-1".to_string()]);
    assert_eq!(why_of(&r, "run_4"), &vec!["started from a conversation linked here".to_string()]);
    assert!(!r.related.iter().any(|i| i.id == "run_5"));
    assert_eq!(why_of(&r, "sess_a"), &vec!["linked on this ticket".to_string()]);
    assert_eq!(why_of(&r, "sess_b"), &vec!["its title or summary mentions KA-1".to_string()]);
    assert_eq!(why_of(&r, "rs_run_1"), &vec!["a run of this ticket works in it".to_string()]);
    assert!(!r.related.iter().any(|i| i.id == "sess_c"));
    assert_eq!(why_of(&r, "c1"), &vec!["made in a linked conversation".to_string()]);
    assert_eq!(why_of(&r, "c2"), &vec!["made in a run of this ticket".to_string()]);
    assert_eq!(why_of(&r, "c3"), &vec!["its summary mentions KA-1".to_string()]);
    assert!(!r.related.iter().any(|i| i.id == "c4"));
}

#[test]
fn the_list_is_bounded_by_count_and_time() {
    let a = t("KA-1", "Fix the loop", "");
    let many: Vec<SessionRef> = (0..50).map(|i| SessionRef { id: format!("s{i}"), title: "KA-1".into(), summary: String::new() }).collect();
    let many_changes: Vec<ChangeRef> = (0..50).map(|i| ChangeRef { id: format!("c{i}"), session: "x".into(), summary: "KA-1".into() }).collect();
    let src = Sources { tickets: vec![a.clone()], sessions: many, changes: many_changes, ..Default::default() };
    let r = compute(&a, &src);
    assert!(r.related.iter().filter(|i| i.kind == "conversation").count() <= PER_KIND);
    assert!(r.related.len() <= TOTAL);
    assert!(r.truncated, "a cut says so");
    // A start long ago: the budget is spent before anything is looked at.
    let late = Instant::now().checked_sub(Duration::from_secs(5)).unwrap();
    let r = compute_within(&a, &src, late);
    assert!(r.truncated && r.related.is_empty());
}

#[test]
fn words_skip_short_and_stop_words() {
    let w = words("Fix the overlay: this keeps focus on 3 panels");
    assert!(w.contains("overlay") && w.contains("focus") && w.contains("panels"));
    assert!(!w.contains("this") && !w.contains("keeps") && !w.contains("fix"));
}
