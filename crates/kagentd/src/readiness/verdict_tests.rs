//! The readings and the verdict (pr-readiness.md sections 6 and 7). Every fixture in `fixtures/` is from documentation, not recorded:
//! written from the `gh` manual's field lists and GitHub's GraphQL reference; no real `gh` printed them (section 11).

use chrono::{DateTime, Duration, Utc};

use super::gh::{PrNumber, Repo};
use super::reading::*;
use super::verdict::*;

macro_rules! fx {
    ($name:literal) => {
        include_str!(concat!("fixtures/", $name, ".json"))
    };
}

fn now() -> DateTime<Utc> {
    DateTime::parse_from_rfc3339("2026-12-23T10:00:00Z").unwrap().with_timezone(&Utc)
}

const SHA: &str = "0123456789abcdef0123456789abcdef01234567";

fn view(text: &str) -> View {
    parse_view(text).unwrap()
}

fn green() -> (Result<Vec<CheckRow>, String>, Result<Threads, String>) {
    (parse_checks(fx!("checks_pass")), parse_threads(fx!("threads_none")))
}

fn judge(v: &View) -> Status {
    let (c, t) = green();
    verdict(v, &c, &t, 0, Some(SHA), now())
}

fn codes(s: &Status) -> Vec<&'static str> {
    s.reasons.iter().map(Reason::code).collect()
}

/// A view answer with one field changed (from documentation, not recorded).
fn with(field: &str, value: serde_json::Value) -> View {
    with_in(fx!("view_ready"), field, value)
}

fn with_in(fixture: &str, field: &str, value: serde_json::Value) -> View {
    let mut j: serde_json::Value = serde_json::from_str(fixture).unwrap();
    j[field] = value;
    view(&j.to_string())
}

// From documentation, not recorded: every fixture below.
#[test]
fn the_documented_mapping_row_by_row() {
    // state != OPEN: stop watching.
    assert_eq!(judge(&view(fx!("view_merged"))).verdict, Verdict::Merged);
    assert_eq!(judge(&view(fx!("view_closed"))).verdict, Verdict::Closed);
    // isDraft: waiting.
    let s = judge(&view(fx!("view_draft")));
    assert_eq!((s.verdict, codes(&s)), (Verdict::Waiting, vec!["draft"]));
    // CONFLICTING or DIRTY: blocked, merge conflicts.
    for f in [fx!("view_conflict"), fx!("view_dirty")] {
        let s = judge(&view(f));
        assert_eq!((s.verdict, codes(&s)), (Verdict::Blocked, vec!["conflict"]));
    }
    // UNKNOWN: waiting, still computing.
    let s = judge(&view(fx!("view_unknown")));
    assert_eq!((s.verdict, codes(&s)), (Verdict::Waiting, vec!["computing"]));
    // BEHIND: blocked.
    let s = judge(&view(fx!("view_behind")));
    assert_eq!((s.verdict, codes(&s)), (Verdict::Blocked, vec!["behind"]));
    // A failing or cancelled required check: blocked, with the names.
    let (_, t) = green();
    let s = verdict(&view(fx!("view_blocked")), &parse_checks(fx!("checks_fail")), &t, 0, Some(SHA), now());
    assert_eq!(s.verdict, Verdict::Blocked);
    assert_eq!(s.reasons, vec![Reason::ChecksFailing { names: vec!["build".into(), "test".into()], more: 0 }]);
    // Pending: waiting, checks running.
    let s = verdict(&view(fx!("view_blocked")), &parse_checks(fx!("checks_pending")), &t, 0, Some(SHA), now());
    assert_eq!((s.verdict, s.reasons.clone()), (Verdict::Waiting, vec![Reason::ChecksPending { count: 3 }]));
    // CHANGES_REQUESTED: blocked; REVIEW_REQUIRED: waiting.
    let s = judge(&with("reviewDecision", "CHANGES_REQUESTED".into()));
    assert_eq!((s.verdict, codes(&s)), (Verdict::Blocked, vec!["changesRequested"]));
    let s = judge(&with("reviewDecision", "REVIEW_REQUIRED".into()));
    assert_eq!((s.verdict, codes(&s)), (Verdict::Waiting, vec!["reviewRequired"]));
    // Unresolved threads: blocked, with the count.
    let (c, _) = green();
    let s = verdict(&view(fx!("view_ready")), &c, &parse_threads(fx!("threads_two_open_one_outdated")), 0, Some(SHA), now());
    assert_eq!((s.verdict, s.reasons.clone()), (Verdict::Blocked, vec![Reason::Threads { open: 2 }]));
    // BLOCKED with nothing else found: a rule not visible here.
    let s = judge(&view(fx!("view_blocked")));
    assert_eq!((s.verdict, codes(&s)), (Verdict::Blocked, vec!["blockedByRule"]));
    // CLEAN or HAS_HOOKS, MERGEABLE, green, APPROVED or null: ready.
    assert_eq!(judge(&view(fx!("view_ready"))).verdict, Verdict::Ready);
    assert_eq!(judge(&with("mergeStateStatus", "HAS_HOOKS".into())).verdict, Verdict::Ready);
    assert_eq!(judge(&with("reviewDecision", serde_json::Value::Null)).verdict, Verdict::Ready);
    assert_eq!(judge(&with("reviewDecision", "".into())).verdict, Verdict::Ready, "an empty decision reads as null");
}

#[test]
fn ready_needs_every_part() {
    let ready = view(fx!("view_ready"));
    assert_eq!(judge(&ready).verdict, Verdict::Ready);
    let (c, t) = green();
    let flips: Vec<(&str, Status)> = vec![
        ("draft", judge(&with("isDraft", true.into()))),
        ("mergeable", judge(&with("mergeable", "CONFLICTING".into()))),
        ("state", judge(&with("mergeStateStatus", "BLOCKED".into()))),
        ("review", judge(&with("reviewDecision", "REVIEW_REQUIRED".into()))),
        ("checks failing", verdict(&ready, &parse_checks(fx!("checks_fail")), &t, 0, None, now())),
        ("checks pending", verdict(&ready, &parse_checks(fx!("checks_pending")), &t, 0, None, now())),
        ("checks unreadable", verdict(&ready, &Err("x".into()), &t, 0, None, now())),
        ("threads open", verdict(&ready, &c, &parse_threads(fx!("threads_two_open_one_outdated")), 0, None, now())),
        ("threads unreadable", verdict(&ready, &c, &Err("x".into()), 0, None, now())),
        ("deprecated DRAFT alone", judge(&with("mergeStateStatus", "DRAFT".into()))),
        ("mergeable unknown alone", judge(&with("mergeable", "UNKNOWN".into()))),
    ];
    for (what, s) in flips {
        assert_ne!(s.verdict, Verdict::Ready, "{what} alone must make it not ready");
        assert!(!s.reasons.is_empty(), "{what}: a reason is given");
    }
}

#[test]
fn unstable_with_required_green_is_ready_with_a_note() {
    let s = judge(&view(fx!("view_unstable")));
    assert_eq!((s.verdict, s.notes.clone()), (Verdict::Ready, vec![Note::NonRequiredFail]));
}

#[test]
fn unknown_never_becomes_ready_and_counts() {
    let v = view(fx!("view_unknown"));
    let (c, t) = green();
    for before in 0..8u32 {
        let s = verdict(&v, &c, &t, before, Some(SHA), now());
        assert_eq!(s.verdict, Verdict::Waiting);
        assert!(s.computing());
        assert_eq!(s.reasons, vec![Reason::Computing { reads: before + 1 }]);
        let phrase = s.reasons[0].phrase();
        if before + 1 >= UNKNOWN_SAID_AFTER {
            assert_eq!(phrase, format!("GitHub has not said whether it can merge after {} readings", before + 1));
        } else {
            assert_eq!(phrase, "GitHub is still working out whether it can merge");
        }
    }
    assert_eq!(verdict(&v, &c, &t, 0, None, now()).key, verdict(&v, &c, &t, 6, None, now()).key, "the count is not news");
    assert!(!judge(&view(fx!("view_ready"))).computing());
}

#[test]
fn an_unexpected_enum_is_never_ready() {
    let s = judge(&view(fx!("view_new_enum")));
    assert_eq!(s.verdict, Verdict::Waiting);
    assert_eq!(s.reasons, vec![Reason::Unexpected { what: "merge state".into() }]);
    assert_eq!(view(fx!("view_new_enum")).merge_state, MergeState::Unexpected("FROZEN".into()));
    for (field, value) in [("mergeable", "MAYBE"), ("reviewDecision", "DISMISSED"), ("state", "LOCKED"), ("mergeStateStatus", "evil <b>text</b>")] {
        let s = judge(&with(field, value.into()));
        assert_ne!(s.verdict, Verdict::Ready, "{field}={value}");
    }
    assert_eq!(with("mergeStateStatus", "evil <b>text</b>".into()).merge_state, MergeState::Unexpected("?".into()), "only an enum-looking value is kept");
    let mut rows = parse_checks(fx!("checks_pass")).unwrap();
    rows[0].bucket = Bucket::from_text("exploded");
    let (_, t) = green();
    assert_eq!(verdict(&view(fx!("view_ready")), &Ok(rows), &t, 0, None, now()).verdict, Verdict::Waiting);
    // A missing field refuses the reading, never a default.
    for field in ["number", "state", "isDraft", "isCrossRepository", "headRefName", "headRefOid", "mergeable", "mergeStateStatus", "reviewDecision", "autoMergeRequest"] {
        let mut j: serde_json::Value = serde_json::from_str(fx!("view_ready")).unwrap();
        j.as_object_mut().unwrap().remove(field);
        assert!(parse_view(&j.to_string()).is_err(), "without {field}");
    }
    assert!(parse_view("[]").is_err() && parse_view("").is_err() && parse_view("{\"number\": \"12\"}").is_err());
    assert!(parse_checks("[{\"name\":\"x\",\"state\":\"SUCCESS\",\"bucket\":\"pass\"}]").is_err(), "a row without workflow");
}

#[test]
fn empty_checks_are_no_required_checks_but_unreadable_ones_wait() {
    let (_, t) = green();
    let v = view(fx!("view_ready"));
    assert_eq!(parse_checks(fx!("checks_empty")).unwrap(), vec![]);
    assert_eq!(verdict(&v, &parse_checks(fx!("checks_empty")), &t, 0, None, now()).verdict, Verdict::Ready);
    for bad in ["", "no checks reported on the 'kagent/run_x/t1' branch", "{}", "null"] {
        let c = parse_checks(bad);
        assert!(c.is_err(), "{bad:?}");
        let s = verdict(&v, &c, &t, 0, None, now());
        assert_eq!((s.verdict, codes(&s)), (Verdict::Waiting, vec!["checksUnreadable"]));
    }
}

#[test]
fn outdated_threads_still_count_and_more_than_100_blocks() {
    let t = parse_threads(fx!("threads_two_open_one_outdated")).unwrap();
    assert_eq!((t.open, t.open_outdated, t.more), (2, 1, false));
    let rate = t.rate.unwrap();
    assert_eq!(rate.remaining, 4990);
    assert_eq!(rate.reset_at.unwrap().to_rfc3339(), "2026-12-23T12:00:00+00:00");
    let more = parse_threads(fx!("threads_more"));
    assert!(more.as_ref().unwrap().more && more.as_ref().unwrap().open == 0);
    let (c, _) = green();
    let s = verdict(&view(fx!("view_ready")), &c, &more, 0, None, now());
    assert_eq!((s.verdict, codes(&s)), (Verdict::Blocked, vec!["threadsMore"]));
    assert!(parse_threads(fx!("graphql_errors")).is_err());
    assert!(parse_threads("{\"data\":{\"repository\":null},\"errors\":[{\"message\":\"x\"}]}").is_err());
    assert!(parse_threads("{\"data\":{\"repository\":{\"pullRequest\":null}}}").is_err());
    let odd = "{\"data\":{\"repository\":{\"pullRequest\":{\"reviewThreads\":{\"pageInfo\":{\"hasNextPage\":false},\"nodes\":[]}}},\"rateLimit\":{\"remaining\":1,\"resetAt\":\"soon\"}}}";
    assert_eq!(parse_threads(odd).unwrap().rate.unwrap().reset_at, None, "a time that is not a time is unknown");
}

#[test]
fn merged_and_closed_end_without_more() {
    for f in [fx!("view_merged"), fx!("view_closed")] {
        let s = verdict(&view(f), &Err("not read".into()), &Err("not read".into()), 3, Some("f".repeat(40).as_str()), now());
        assert!(matches!(s.verdict, Verdict::Merged | Verdict::Closed));
        assert!(s.reasons.is_empty() && s.notes.is_empty(), "nothing else is judged: {s:?}");
    }
    let repo = Repo::parse("owner/name").unwrap();
    let n = PrNumber::new(12).unwrap();
    assert_eq!(headline(&repo, n, &judge(&view(fx!("view_merged")))), "owner/name #12 was merged. KAgent stopped watching it.");
    assert_eq!(headline(&repo, n, &judge(&view(fx!("view_closed")))), "owner/name #12 was closed without a merge.");
}

#[test]
fn the_key_ignores_the_pending_count_but_not_a_new_failure_or_head() {
    let v = view(fx!("view_blocked"));
    let (_, t) = green();
    let rows = parse_checks(fx!("checks_pending")).unwrap();
    let k3 = verdict(&v, &Ok(rows.clone()), &t, 0, None, now()).key;
    let k2 = verdict(&v, &Ok(rows[1..].to_vec()), &t, 0, None, now() + Duration::minutes(2)).key;
    assert_eq!(k3, k2, "3 -> 2 pending is not news, nor the time");
    let fail = parse_checks(fx!("checks_fail")).unwrap();
    let k_fail = verdict(&v, &Ok(fail.clone()), &t, 0, None, now()).key;
    let mut more = fail.clone();
    more.push(CheckRow { name: "docs".into(), workflow: "CI".into(), state: "FAILURE".into(), bucket: Bucket::Fail });
    assert_ne!(k_fail, verdict(&v, &Ok(more), &t, 0, None, now()).key, "a new failing check is news");
    let other_head = with_in(fx!("view_blocked"), "headRefOid", "f".repeat(40).into());
    assert_ne!(k_fail, verdict(&other_head, &Ok(fail), &t, 0, None, now()).key, "a new head is news");
    assert_eq!(judge(&view(fx!("view_ready"))).key, key(&judge(&view(fx!("view_ready")))));
}

#[test]
fn hostile_names_are_cleaned_cut_and_never_in_the_sentence() {
    let rows = parse_checks(fx!("checks_hostile")).unwrap();
    for r in &rows {
        assert!(!r.name.chars().any(|c| c.is_control() || c == '\u{202e}') && r.name.chars().count() <= NAME_MAX, "{:?}", r.name);
        assert!(!r.workflow.contains('\u{202e}'));
    }
    let (_, t) = green();
    let s = verdict(&view(fx!("view_ready")), &Ok(rows.clone()), &t, 0, None, now());
    assert_eq!(s.verdict, Verdict::Blocked);
    let repo = Repo::parse("owner/name").unwrap();
    let line = sentence(&repo, PrNumber::new(12).unwrap(), "t1", &s, now() + Duration::minutes(3));
    assert_eq!(line, "owner/name #12 is blocked: 4 required checks fail. (task t1; read 3 min ago)");
    for bad in ["\u{1b}", "[31m", "[0m", "evil", "\u{202e}", "$(", "rm -rf", "<img", "onerror", "xxxx", "kagent/run_x/t1", "main"] {
        assert!(!line.contains(bad), "{bad:?} in {line:?}");
    }
    // At most ten names are kept, the rest counted.
    let many: Vec<CheckRow> = (0..14).map(|i| CheckRow { name: format!("c{i:02}"), workflow: "w".into(), state: "FAILURE".into(), bucket: Bucket::Fail }).collect();
    let s = verdict(&view(fx!("view_ready")), &Ok(many), &t, 0, None, now());
    assert!(matches!(&s.reasons[0], Reason::ChecksFailing { names, more: 4 } if names.len() == MAX_NAMES));
    assert_eq!(s.reasons[0].phrase(), "14 required checks fail");
    let ready = sentence(&repo, PrNumber::new(12).unwrap(), "t1", &judge(&view(fx!("view_ready"))), now());
    assert_eq!(ready, "owner/name #12 is ready to merge: required checks pass, no conflict, no open review thread. KAgent does not merge it. (task t1; read just now)");
    // The branch is compared byte for byte, shown only cleaned.
    let v = view(fx!("view_ready"));
    assert!(v.belongs(12, "kagent/run_x/t1") && !v.belongs(13, "kagent/run_x/t1") && !v.belongs(12, "kagent/run_x/t1 ") && !v.belongs(12, "Kagent/run_x/t1"));
    assert!(!view(fx!("view_cross_repo")).belongs(12, "kagent/run_x/t1"), "a fork is not KAgent's");
    assert!(!view(fx!("view_other_branch")).belongs(12, "kagent/run_x/t1"));
    assert_eq!(v.head_shown(), "kagent/run_x/t1");
}

#[test]
fn a_bad_head_sha_is_unreadable() {
    for bad in ["", "0123", "0123456789ABCDEF0123456789ABCDEF01234567", "g123456789abcdef0123456789abcdef01234567", "0123456789abcdef0123456789abcdef01234567 "] {
        let mut j: serde_json::Value = serde_json::from_str(fx!("view_ready")).unwrap();
        j["headRefOid"] = bad.into();
        assert!(parse_view(&j.to_string()).is_err(), "{bad:?}");
    }
    assert!(is_sha(&"a".repeat(64)) && is_sha(SHA));
    let s = verdict(&with("headRefOid", "a".repeat(40).into()), &green().0, &green().1, 0, Some(SHA), now());
    assert_eq!((s.verdict, s.notes.clone()), (Verdict::Ready, vec![Note::HeadMoved]), "a moved head is a note, not a mismatch");
}

#[test]
fn auto_merge_is_a_note_only() {
    let s = judge(&with("autoMergeRequest", serde_json::json!({"enabledAt": "2026-12-23T09:00:00Z", "mergeMethod": "SQUASH"})));
    assert_eq!((s.verdict, s.notes.clone(), s.reasons.clone()), (Verdict::Ready, vec![Note::AutoMerge], vec![]));
    let repo = Repo::parse("owner/name").unwrap();
    assert!(headline(&repo, PrNumber::new(12).unwrap(), &s).ends_with("KAgent does not merge it. Note: auto-merge is already on."));
}
