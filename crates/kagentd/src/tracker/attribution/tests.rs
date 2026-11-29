use super::*;
use crate::tracker::blocks::blocks;
use crate::tracker::{Activity, Kind};

fn act(start: i64, end: i64, folder: &str, branch: &str, title: &str) -> Activity {
    Activity { id: start, start, end, kind: Kind::Work, app: "code".into(), title: title.into(), project: "kagent".into(), folder: folder.into(), branch: branch.into(), url: String::new() }
}

fn none(_: &str) -> Option<String> {
    None
}

#[test]
fn a_key_in_a_branch_is_found_without_case_and_in_a_title_only_in_capitals() {
    assert_eq!(key_in("feature/CYB-1234-fix-x", true).as_deref(), Some("CYB-1234"));
    assert_eq!(key_in("cyb-77-lowercase", true).as_deref(), Some("CYB-77"));
    assert_eq!(key_in("KA-31", true).as_deref(), Some("KA-31"));
    assert_eq!(key_in("fix/UTF-8-names", true), None);
    assert_eq!(key_in("main", true), None);
    assert_eq!(key_in("main.rs - KA-31: the tracker - Brave", false).as_deref(), Some("KA-31"));
    assert_eq!(key_in("see ka-31 for details", false), None, "a title key is in capitals");
    assert_eq!(key_in("Encoding UTF-8 and SHA-256 explained", false), None);
    assert_eq!(key_in("KA-31 and CYB-9", false).as_deref(), Some("KA-31"), "the first");
    assert_eq!(key_in("XKA-31", false).as_deref(), Some("XKA-31"), "a longer word is its own key");
    assert_eq!(key_in("A-1", false), None, "a prefix has two to ten characters");
    assert_eq!(key_in("UTF-8 notes for CYB-9", false).as_deref(), Some("CYB-9"), "a word that is no key does not hide the next");
}

#[test]
fn the_rules_apply_in_order_branch_title_in_progress_none() {
    let in_progress = |f: &str| (f == "/w/kagent").then(|| "KA-5".to_string());
    let day = |branch: &str, title: &str| blocks(&[act(0, 600, "/w/kagent", branch, title)], 600, 60);
    let a = attribute(&day("KA-31-x", "CYB-9 - Brave").remove(0), &in_progress, &[]);
    assert_eq!((a.ticket.as_deref(), a.source), (Some("KA-31"), Some(Source::Branch)), "the branch wins over the title");
    let a = attribute(&day("main", "CYB-9 - Brave").remove(0), &in_progress, &[]);
    assert_eq!((a.ticket.as_deref(), a.source), (Some("CYB-9"), Some(Source::Title)));
    let a = attribute(&day("main", "plain").remove(0), &in_progress, &[]);
    assert_eq!((a.ticket.as_deref(), a.source), (Some("KA-5"), Some(Source::InProgress)));
    let a = attribute(&day("main", "plain").remove(0), &none, &[]);
    assert_eq!(a, Attribution::default(), "else unattributed");
    let elsewhere = blocks(&[act(0, 600, "/w/other", "main", "plain")], 600, 60).remove(0);
    assert_eq!(attribute(&elsewhere, &in_progress, &[]).ticket, None, "the in-progress ticket is the project's own");
}

#[test]
fn the_latest_branch_and_the_most_frequent_title_key_of_a_block() {
    let a = [act(0, 100, "/w/k", "KA-1-old", ""), act(100, 200, "/w/k", "KA-2-new", ""), act(200, 300, "/w/k", "", "")];
    assert_eq!(attribute(&blocks(&a, 600, 0).remove(0), &none, &[]).ticket.as_deref(), Some("KA-2"));
    let t = [act(0, 100, "/w/k", "", "KA-1 a"), act(100, 200, "/w/k", "", "KA-2 b"), act(200, 300, "/w/k", "", "KA-2 c")];
    assert_eq!(attribute(&blocks(&t, 600, 0).remove(0), &none, &[]).ticket.as_deref(), Some("KA-2"));
}

#[test]
fn the_owners_decision_wins_for_the_project_and_the_evidence_it_was_about() {
    let b = blocks(&[act(1000, 2000, "/w/kagent", "KA-31-x", "")], 600, 60).remove(0);
    let d = |at: i64, project: &str, evidence: &str, ticket: &str| Decision { at, project: project.into(), evidence: evidence.into(), ticket: ticket.into() };
    // Stay on KA-30: the time that the branch puts on KA-31 goes to KA-30.
    let a = attribute(&b, &none, &[d(900, "/w/kagent", "KA-31", "KA-30")]);
    assert_eq!((a.ticket.as_deref(), a.source, a.not_work), (Some("KA-30"), Some(Source::Chosen), false));
    // Not work.
    let a = attribute(&b, &none, &[d(900, "/w/kagent", "KA-31", "")]);
    assert!(a.not_work && a.ticket.is_none());
    // No ticket at all.
    let a = attribute(&b, &none, &[d(900, "/w/kagent", "KA-31", "-")]);
    assert!(!a.not_work && a.ticket.is_none() && a.source == Some(Source::Chosen));
    // A decision about another project, another ticket, or made after the block does not apply.
    for other in [d(900, "/w/web", "KA-31", "X-1"), d(900, "/w/kagent", "KA-40", "X-1"), d(5000, "/w/kagent", "KA-31", "X-1")] {
        assert_eq!(attribute(&b, &none, &[other]).ticket.as_deref(), Some("KA-31"));
    }
    // The latest decision wins.
    let a = attribute(&b, &none, &[d(900, "/w/kagent", "KA-31", "KA-30"), d(950, "/w/kagent", "KA-31", "KA-31")]);
    assert_eq!(a.ticket.as_deref(), Some("KA-31"));
}
