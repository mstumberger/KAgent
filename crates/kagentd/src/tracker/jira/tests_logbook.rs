//! The logbook on every front of the fake Jira (time-tracker.md sections 13.3 and 13.9): one worklog after a lost answer and a retry, a
//! failure that may have written is looked up, hostile keys never reach a backend, and a comment is data on every front.

use super::contract::{at, eu, rigs, Rig};
use super::logbook::{Done, Entry, Logbook};
use super::JiraError;

fn entry(r: &Rig, issue: &str, local: &str, seconds: i64, comment: &str) -> Entry {
    Entry { issue: issue.into(), start: at(&r.zone, local), seconds, comment: comment.into() }
}

fn count(r: &Rig) -> usize {
    r.m.lock().unwrap().worklogs.len()
}

#[tokio::test]
async fn a_lost_answer_and_a_retry_make_one_worklog_on_every_front() {
    for r in rigs(eu(), 100).await {
        let book = Logbook::new(r.backend.clone());
        let e = entry(&r, "KA-1", "2026-11-27 09:00", 2700, "wired it");
        r.m.lock().unwrap().lose_answers = 1;
        let first = book.confirmed_add(&e, &[]).await.unwrap_or_else(|err| panic!("{}: {err}", r.name));
        let Done::Found(id) = first else { panic!("{}: the add's answer was lost, then it was found: {first:?}", r.name) };
        assert_eq!(count(&r), 1, "{}: written once", r.name);
        assert_eq!(book.confirmed_add(&e, &[]).await, Ok(Done::Found(id.clone())), "{}: a retry (a second click) takes the one that is there", r.name);
        assert_eq!(count(&r), 1, "{}: still one", r.name);
        let other = entry(&r, "KA-1", "2026-11-27 10:00", 900, "");
        assert!(matches!(book.confirmed_add(&other, &[]).await, Ok(Done::Added(_))), "{}: another start is another worklog", r.name);
        assert_eq!(count(&r), 2, "{}", r.name);
    }
}

#[tokio::test]
async fn someone_elses_worklog_with_the_same_start_is_not_taken_for_mine() {
    for r in rigs(eu(), 100).await {
        let e = entry(&r, "KA-2", "2026-11-27 09:00", 3600, "");
        r.m.lock().unwrap().log("KA-2", false, e.start, e.seconds, "a colleague");
        let done = Logbook::new(r.backend.clone()).confirmed_add(&e, &[]).await.unwrap();
        assert!(matches!(done, Done::Added(_)), "{}: {done:?}", r.name);
        assert_eq!(count(&r), 2, "{}", r.name);
    }
}

#[tokio::test]
async fn a_definite_refusal_is_not_looked_up_and_nothing_is_written() {
    for r in rigs(eu(), 100).await {
        let book = Logbook::new(r.backend.clone());
        assert_eq!(book.confirmed_add(&entry(&r, "KA-99", "2026-11-27 09:00", 900, ""), &[]).await, Err(JiraError::NotFound), "{}", r.name);
        assert_eq!(count(&r), 0, "{}", r.name);
    }
}

#[tokio::test]
async fn hostile_keys_never_reach_a_backend_on_any_front() {
    for r in rigs(eu(), 100).await {
        let book = Logbook::new(r.backend.clone());
        let before = r.m.lock().unwrap().requests.len();
        for key in ["-KA-1", "--yes", "KA-1 --json", "KA-1;rm -rf ~", "../KA-1", "KA-1/worklog", "KA-1\n--yes", "", "-1"] {
            let e = entry(&r, key, "2026-11-27 09:00", 900, "");
            assert!(matches!(book.confirmed_add(&e, &[]).await, Err(JiraError::Invalid(_))), "{}: {key:?}", r.name);
            assert!(matches!(book.confirmed_update("10001", &e).await, Err(JiraError::Invalid(_))), "{}: {key:?}", r.name);
            assert!(matches!(book.confirmed_delete(key, "10001").await, Err(JiraError::Invalid(_))), "{}: {key:?}", r.name);
        }
        for id in ["-1", "--yes", "1 2", "1;2", ""] {
            assert!(matches!(book.confirmed_delete("KA-1", id).await, Err(JiraError::Invalid(_))), "{}: id {id:?}", r.name);
        }
        assert_eq!(r.m.lock().unwrap().requests.len(), before, "{}: not one request", r.name);
    }
}

#[tokio::test]
async fn a_comment_is_data_on_every_front() {
    let hostile = ["--yes --json", "-x", "--comment=other", "$(rm -rf ~) `id` ; | & > out", "line one\nline two", "\"quoted\" 'single' \\back"];
    for r in rigs(eu(), 100).await {
        let book = Logbook::new(r.backend.clone());
        for (i, c) in hostile.iter().enumerate() {
            let e = entry(&r, "KA-1", &format!("2026-11-27 {:02}:00", 8 + i), 900, c);
            assert!(matches!(book.confirmed_add(&e, &[]).await, Ok(Done::Added(_))), "{}: {c:?}", r.name);
        }
        let m = r.m.lock().unwrap();
        let kept: Vec<&str> = m.worklogs.iter().map(|w| w.comment.as_str()).collect();
        assert_eq!(kept, hostile, "{}: each comment arrived whole, as it was written", r.name);
        if r.name == "acli" {
            assert!(m.requests.iter().filter(|q| q.contains("worklog add")).all(|q| q.contains(" --comment=") && q.contains(" --started=")), "{}: one argument each: {:?}", r.name, m.requests);
        }
    }
}

#[tokio::test]
async fn limits_are_checked_again_by_the_logbook() {
    for r in rigs(eu(), 100).await {
        let book = Logbook::new(r.backend.clone());
        for (seconds, comment) in [(0, String::new()), (86_401, String::new()), (900, "x".repeat(2001)), (900, "a\u{0}b".into())] {
            assert!(matches!(book.confirmed_add(&entry(&r, "KA-1", "2026-11-27 09:00", seconds, &comment), &[]).await, Err(JiraError::Invalid(_))), "{}: {seconds} {}", r.name, comment.len());
        }
        assert_eq!(count(&r), 0, "{}", r.name);
    }
}

#[tokio::test]
async fn update_and_delete_go_to_the_logged_worklog() {
    for r in rigs(eu(), 100).await {
        let book = Logbook::new(r.backend.clone());
        let Ok(Done::Added(id)) = book.confirmed_add(&entry(&r, "KA-1", "2026-11-27 09:00", 900, "first"), &[]).await else { panic!("{}", r.name) };
        let done = book.confirmed_update(&id, &entry(&r, "KA-1", "2026-11-27 09:15", 1800, "better")).await.unwrap();
        assert!(matches!(done, Done::Updated(_)), "{}", r.name);
        {
            let m = r.m.lock().unwrap();
            assert_eq!((m.worklogs.len(), m.worklogs[0].seconds, m.worklogs[0].comment.as_str()), (1, 1800, "better"), "{}", r.name);
        }
        assert_eq!(book.confirmed_delete("KA-1", &id).await, Ok(Done::Deleted), "{}", r.name);
        assert_eq!(count(&r), 0, "{}", r.name);
        assert_eq!(book.confirmed_delete("KA-1", &id).await, Ok(Done::Deleted), "{}: one that is gone counts as deleted", r.name);
    }
}

/// A day file is text a program can change: a colleague's worklog id put into a row is never updated or deleted (security review, 3).
#[tokio::test]
async fn another_users_worklog_is_never_updated_or_deleted_on_any_front() {
    for r in rigs(eu(), 100).await {
        let book = Logbook::new(r.backend.clone());
        let e = entry(&r, "KA-1", "2026-11-27 09:00", 900, "mine now");
        let theirs = r.m.lock().unwrap().log("KA-1", false, e.start, 3600, "a colleague's day").to_string();
        assert_eq!(book.confirmed_update(&theirs, &e).await, Err(JiraError::Invalid(super::logbook::NOT_YOURS.into())), "{}", r.name);
        assert_eq!(book.confirmed_delete("KA-1", &theirs).await, Err(JiraError::Invalid(super::logbook::NOT_YOURS.into())), "{}", r.name);
        {
            let m = r.m.lock().unwrap();
            assert_eq!((m.worklogs.len(), m.worklogs[0].seconds, m.worklogs[0].comment.as_str()), (1, 3600, "a colleague's day"), "{}: untouched", r.name);
        }
        assert_eq!(book.confirmed_update("999999", &e).await, Err(JiraError::NotFound), "{}: an id the issue does not have", r.name);
    }
}

/// Two equal rows of one day: the second does not take the first one's new worklog for its own (security review, 6).
#[tokio::test]
async fn a_worklog_another_row_holds_is_not_found_for_this_one() {
    for r in rigs(eu(), 100).await {
        let book = Logbook::new(r.backend.clone());
        let e = entry(&r, "KA-2", "2026-11-27 09:00", 900, "");
        let Ok(Done::Added(first)) = book.confirmed_add(&e, &[]).await else { panic!("{}", r.name) };
        let second = book.confirmed_add(&e, std::slice::from_ref(&first)).await.unwrap();
        assert!(matches!(&second, Done::Added(id) if *id != first), "{}: {second:?}", r.name);
        assert_eq!(count(&r), 2, "{}", r.name);
    }
}
