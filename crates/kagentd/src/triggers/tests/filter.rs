use super::*;
use crate::triggers::filter::matches;

fn source(change: serde_json::Value) -> Source {
    let mut v = serde_json::to_value(github()).unwrap();
    for (k, x) in change.as_object().unwrap() {
        v[k] = x.clone();
    }
    serde_json::from_value(v).unwrap()
}

#[test]
fn every_filter_lets_through_only_what_it_names() {
    use serde_json::json;
    let labelled = changed(&pr('a'), "labels", json!(["ready", "bug"]));
    let (bot, draft) = (changed(&pr('a'), "bot", true.into()), changed(&pr('a'), "draft", true.into()));
    let fork = changed(&pr('a'), "fork", true.into());
    let stranger = changed(&pr('a'), "stranger", true.into());
    let deep = changed(&pr('a'), "branch", "kagent/run_1/t1".into());
    let table: [(serde_json::Value, &Event, Option<&str>); 21] = [
        (json!({}), &pr('a'), None),
        (json!({"repositories": ["ME/App"]}), &pr('a'), None),
        (json!({"repositories": ["me/app2", "me2/app"]}), &pr('a'), Some("repository")),
        (json!({"events": ["pr_opened"]}), &pr('a'), Some("pr_updated is not asked for")),
        (json!({"labels": ["ready"]}), &pr('a'), Some("labels")),
        (json!({"labels": ["other", "ready"]}), &labelled, None),
        (json!({"labels": ["Ready"]}), &labelled, Some("labels")),
        (json!({"branches": ["fix/*"]}), &pr('a'), None),
        (json!({"branches": ["fix"]}), &pr('a'), Some("branch")),
        (json!({"branches": ["*/parser"]}), &pr('a'), None),
        (json!({"branches": ["*/pars"]}), &pr('a'), Some("branch")),
        (json!({"branches": ["main", "kagent/*"]}), &deep, None),
        (json!({"branches": ["kagent/*/t2"]}), &deep, Some("branch")),
        (json!({}), &bot, Some("bot")),
        (json!({"ignoreBots": false}), &bot, None),
        (json!({}), &draft, Some("draft")),
        (json!({"ignoreDrafts": false}), &draft, None),
        (json!({"ignoreDrafts": false, "labels": ["x"]}), &draft, Some("labels")),
        (json!({}), &fork, Some("from a fork")),
        (json!({"ignoreBots": false, "ignoreDrafts": false}), &fork, Some("from a fork")),
        (json!({"ignoreBots": false, "ignoreDrafts": false}), &stranger, Some("write access")),
    ];
    for (change, event, no) in table {
        match (matches(&source(change.clone()), event), no) {
            (Ok(()), None) => {}
            (Err(why), Some(part)) if why.contains(part) => {}
            (got, want) => panic!("{change}: {got:?}, expected {want:?}"),
        }
    }
}

#[test]
fn a_run_is_filtered_by_its_workflow_its_end_and_its_project() {
    let run = Event::Run { run: "run_1".into(), workflow: "plan-only".into(), outcome: Outcome::Failed, project: "/a".into(), title: "t".into() };
    let of = |workflows: &[&str], outcomes: &[Outcome], project: Option<&str>| Source::Run { workflows: workflows.iter().map(|w| w.to_string()).collect(), outcomes: outcomes.to_vec(), project: project.map(Into::into) };
    use Outcome::{Done, Failed};
    for source in [of(&[], &[Failed], None), of(&["review-only", "plan-only"], &[Done, Failed], Some("/a"))] {
        matches(&source, &run).unwrap();
    }
    for source in [of(&["review-only"], &[Failed], None), of(&[], &[Done], None), of(&[], &[Failed], Some("/a/b")), github()] {
        assert!(matches(&source, &run).is_err(), "{source:?}");
    }
}
