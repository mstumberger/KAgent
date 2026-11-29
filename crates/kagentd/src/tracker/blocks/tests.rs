use super::*;

fn act(start: i64, end: i64, kind: Kind, project: &str, branch: &str) -> Activity {
    let folder = if project.is_empty() { String::new() } else { format!("/w/{project}") };
    Activity { id: start, start, end, kind, app: "code".into(), title: "t".into(), project: project.into(), folder, branch: branch.into(), url: String::new() }
}

const MIN: i64 = 60;

fn work(start_min: i64, end_min: i64, project: &str) -> Activity {
    act(start_min * MIN, end_min * MIN, Kind::Work, project, "")
}

#[test]
fn activities_of_one_project_with_no_big_gap_are_one_block() {
    let a = [work(0, 10, "kagent"), work(10, 20, "kagent"), work(25, 30, "kagent")];
    let b = blocks(&a, 10 * MIN, 2 * MIN);
    assert_eq!(b.len(), 1);
    assert_eq!((b[0].start, b[0].end, b[0].seconds, b[0].project.as_str()), (0, 30 * MIN, 25 * MIN, "kagent"), "the seconds are the activities, not the span");
    assert_eq!(b[0].activities.len(), 3);
}

#[test]
fn a_gap_longer_than_the_setting_or_another_project_ends_a_block() {
    let b = blocks(&[work(0, 10, "kagent"), work(25, 35, "kagent"), work(35, 50, "web")], 10 * MIN, 2 * MIN);
    assert_eq!(b.iter().map(|x| (x.project.as_str(), x.start / MIN, x.end / MIN)).collect::<Vec<_>>(), [("kagent", 0, 10), ("kagent", 25, 35), ("web", 35, 50)]);
}

#[test]
fn a_short_visit_between_two_stretches_of_a_project_does_not_split_it_and_one_elsewhere_is_no_block() {
    // 90 seconds in another project in the middle of kagent work.
    let a = [work(0, 20, "kagent"), act(20 * MIN, 20 * MIN + 90, Kind::Work, "web", ""), work(21, 40, "kagent")];
    let b = blocks(&a, 10 * MIN, 2 * MIN);
    assert_eq!(b.len(), 1, "{b:?}");
    assert_eq!(b[0].activities.len(), 3);
    // The same visit at the end of the day has nothing to be absorbed into: it is left out.
    let b = blocks(&[work(0, 20, "kagent"), act(20 * MIN, 20 * MIN + 90, Kind::Work, "web", "")], 10 * MIN, 2 * MIN);
    assert_eq!(b.len(), 1);
    assert_eq!(b[0].project, "kagent");
    // A minimum of nothing keeps every visit.
    assert_eq!(blocks(&[work(0, 20, "kagent"), act(20 * MIN, 20 * MIN + 90, Kind::Work, "web", "")], 10 * MIN, 0).len(), 2);
}

#[test]
fn time_outside_work_and_excluded_time_make_blocks_of_their_own_with_no_project() {
    let b = blocks(&[work(0, 10, "kagent"), act(10 * MIN, 20 * MIN, Kind::Outside, "", ""), act(20 * MIN, 30 * MIN, Kind::Excluded, "", ""), work(30, 40, "kagent")], 10 * MIN, 2 * MIN);
    assert_eq!(b.iter().map(|x| x.kind).collect::<Vec<_>>(), [Kind::Work, Kind::Outside, Kind::Excluded, Kind::Work]);
    assert!(b[1].project.is_empty() && b[2].project.is_empty());
}

#[test]
fn the_branch_of_a_block_is_the_latest_one_it_had() {
    let a = [act(0, 600, Kind::Work, "kagent", "KA-30-old"), act(600, 1200, Kind::Work, "kagent", "KA-31-new"), act(1200, 1800, Kind::Work, "kagent", "")];
    assert_eq!(blocks(&a, 600, 60)[0].branch, "KA-31-new");
}

#[test]
fn a_day_with_nothing_has_no_blocks() {
    assert!(blocks(&[], 600, 120).is_empty());
}
