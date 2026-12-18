//! After the security review of the mirror (tickets.md sections 16.2.1, 16.5 and 16.6): hidden characters are taken out of what is sent
//! and counted, and an update writes only the ticket's own issue (its label, the configured project), also when the ticket's file was
//! edited by hand to point at another issue. The fake's answers are "from documentation, not recorded".

use super::ops::{MirrorError, UpdateReq};
use super::record::preview;
use super::tests::{rig, Rig};
use crate::tracker::jira::fake::FIssue;

fn issue(key: &str, labels: &[&str]) -> FIssue {
    FIssue { key: key.into(), title: "Fix the overlay focus".into(), assigned_me: false, description: String::new(), labels: labels.iter().map(|l| l.to_string()).collect(), status: "To Do".into() }
}

/// The ticket's file, edited by hand: `from` becomes `to` in every ticket file.
fn edit_by_hand(r: &Rig, from: &str, to: &str) {
    for e in std::fs::read_dir(r.dir.path().join("tickets")).unwrap().flatten() {
        let text = std::fs::read_to_string(e.path()).unwrap();
        std::fs::write(e.path(), text.replace(from, to)).unwrap();
    }
}

async fn update_req(r: &Rig, key: &str) -> Result<UpdateReq, MirrorError> {
    let seen = r.tickets.jira_remote(key, &r.env).await?;
    Ok(UpdateReq { digest: r.digest(key), site: r.site(), remote_digest: seen["digest"].as_str().unwrap().into() })
}

#[tokio::test]
async fn hidden_characters_are_taken_out_before_the_digest_and_counted() {
    let r = rig(true).await;
    let t = r.add("Fix\u{200B} the\u{202E} overlay\u{FEFF} focus", "It\u{2066} loses\u{200D} focus.");
    let p = preview(&t, &r.env.mirror, &r.env.redact);
    assert_eq!((p.summary.as_str(), p.hidden), ("Fix the overlay focus", 5), "{p:?}");
    assert!(p.description.starts_with("It loses focus."), "{p:?}");
    let plain = r.add("Fix the overlay focus", "It loses focus.");
    assert_eq!(p.digest, preview(&plain, &r.env.mirror, &r.env.redact).digest, "the digest is of what is shown");
    assert_eq!(preview(&plain, &r.env.mirror, &r.env.redact).hidden, 0);
    // A secret split by a zero-width space is still found.
    let split = r.add("A", &format!("key {}\u{200B}{}", &super::tests::SECRET[..10], &super::tests::SECRET[10..]));
    let p = preview(&split, &r.env.mirror, &r.env.redact);
    assert!(p.removed && !p.description.contains(super::tests::SECRET), "{p:?}");
    r.tickets.jira_create(&t.key, &r.create_req(&t.key), &r.env).await.unwrap();
    let sent = r.m.lock().unwrap().issues.iter().find(|i| i.key == "KA-301").cloned().unwrap();
    assert!(!sent.title.chars().chain(sent.description.chars()).any(super::record::hidden_char), "{sent:?}");
}

#[tokio::test]
async fn an_update_writes_only_the_tickets_own_issue() {
    let r = rig(true).await;
    let t = r.add("Fix the overlay focus", "It loses focus.");
    let made = r.tickets.jira_create(&t.key, &r.create_req(&t.key), &r.env).await.unwrap();
    let label = made.jira.unwrap().label;
    {
        let mut m = r.m.lock().unwrap();
        m.issues.push(issue("KA-77", &[]));
        m.issues.push(issue("OT-5", &[label.as_str()]));
    }
    let puts = || r.m.lock().unwrap().requests.iter().filter(|q| q.starts_with("PUT ")).count();
    // The file edited by hand to point at an issue of the project without the label, then at another project's issue with it.
    for other in ["KA-77", "OT-5"] {
        edit_by_hand(&r, "KA-301", other);
        let up = update_req(&r, &t.key).await.unwrap();
        assert_eq!(r.tickets.jira_remote(&t.key, &r.env).await.unwrap()["ours"], false, "{other}");
        assert_eq!(r.tickets.jira_update(&t.key, &up, &r.env).await.unwrap_err(), MirrorError::NotOurs(other.into()), "{other}");
        assert_eq!(puts(), 0, "{other}: nothing written");
        edit_by_hand(&r, other, "KA-301");
    }
    // Someone took the label off the issue in Jira.
    r.m.lock().unwrap().issues.iter_mut().find(|i| i.key == "KA-301").unwrap().labels.clear();
    let up = update_req(&r, &t.key).await.unwrap();
    assert_eq!(r.tickets.jira_update(&t.key, &up, &r.env).await.unwrap_err(), MirrorError::NotOurs("KA-301".into()));
    assert_eq!(puts(), 0);
    // The label back: the ticket's own issue is updated.
    r.m.lock().unwrap().issues.iter_mut().find(|i| i.key == "KA-301").unwrap().labels.push(label);
    let up = update_req(&r, &t.key).await.unwrap();
    assert_eq!(r.tickets.jira_remote(&t.key, &r.env).await.unwrap()["ours"], true);
    r.tickets.jira_update(&t.key, &up, &r.env).await.unwrap();
    assert_eq!(puts(), 1);
}

#[tokio::test]
async fn a_changed_project_setting_is_not_the_tickets_project() {
    let mut r = rig(true).await;
    let t = r.add("Fix the overlay focus", "It loses focus.");
    r.tickets.jira_create(&t.key, &r.create_req(&t.key), &r.env).await.unwrap();
    r.env.mirror.project = "OT".into();
    let up = update_req(&r, &t.key).await.unwrap();
    assert_eq!(r.tickets.jira_update(&t.key, &up, &r.env).await.unwrap_err(), MirrorError::NotOurs("KA-301".into()));
}

#[test]
fn the_site_is_the_origin_and_the_context_path() {
    use crate::tracker::jira::hub::site_of;
    assert_eq!(site_of("https://h.example/jira/"), "https://h.example/jira");
    assert_eq!(site_of("https://h.example"), "https://h.example");
    assert_eq!(site_of("https://u:p@h.example/jira?x=1#f"), "https://h.example/jira", "no user, query or fragment");
    assert_ne!(site_of("https://h.example/jira"), site_of("https://h.example/other"));
    assert_eq!(site_of("not an address"), "");
}

#[tokio::test]
async fn another_context_path_on_the_same_host_is_another_site() {
    let mut r = rig(true).await;
    let t = r.add("Fix the overlay focus", "It loses focus.");
    r.tickets.jira_create(&t.key, &r.create_req(&t.key), &r.env).await.unwrap();
    let before = r.requests();
    r.env.jira.address = format!("{}/other", r.env.jira.address.trim_end_matches('/'));
    assert_eq!(r.tickets.jira_remote(&t.key, &r.env).await.unwrap_err(), MirrorError::SiteChanged);
    assert_eq!(r.requests(), before, "nothing asked of the other Jira");
}
