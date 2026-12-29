//! Another project's tickets follow its rule (tickets.md section 5, routes.md section 12.11): `tickets list` with all projects leaves
//! out the tickets of a project whose rule refuses the turn's models; the turn's own project and the Inbox are always there.

use serde_json::json;

use super::doors::{doors, scope, Doors, LOCAL, REMOTE};
use crate::tickets::{By, Create};

fn create(d: &Doors, project: Option<&str>, title: &str) -> String {
    let c = Create { project: project.map(String::from), title: title.into(), description: String::new(), state: None, priority: None, labels: Vec::new(), parent: None, links: Vec::new(), assignee: None, done_when: Vec::new(), kind: None, context: None, answers: Vec::new(), outside_text: false, carried: Default::default() };
    d.tickets.create(c, By::Owner).unwrap().key
}

async fn rig() -> (Doors, String) {
    let d = doors(json!({"mode": "localOnly"})).await;
    let acme = create(&d, Some(&d.acme.clone()), "Fix the zebrahollow lever");
    create(&d, Some(&d.beta.clone()), "Water the beta garden");
    create(&d, None, "Renew the certificate");
    (d, acme)
}

fn clean(text: &str, key: &str) -> bool {
    !text.contains("zebrahollow") && !text.contains(key)
}

#[tokio::test]
async fn a_turn_the_rule_refuses_gets_no_ticket_of_the_project() {
    let (d, acme) = rig().await;
    d.turn(None, REMOTE, "tickets", json!({"action": "list", "all_projects": true})).await;
    let told = Doors::told(&d.remote);
    assert!(told.contains("Water the beta garden") && told.contains("Renew the certificate"), "the list reached the model: {told}");
    assert!(clean(&Doors::sent(&d.remote), &acme), "the remote provider got a ticket of acme");
    assert!(told.contains("2 tickets in all projects"), "the count is of what is listed: {told}");
    d.turn(None, LOCAL, "tickets", json!({"action": "list", "all_projects": true})).await;
    assert!(Doors::told(&d.local).contains("Fix the zebrahollow lever"), "an allowed turn");
}

#[tokio::test]
async fn its_own_project_has_them_and_unreadable_rules_or_no_scope_withhold() {
    let (d, acme) = rig().await;
    let all = json!({"action": "list", "all_projects": true});
    let (_, own) = d.call("tickets", "s-acme", Some(scope(Some(&d.acme), &[REMOTE])), all.clone()).await;
    assert!(own.contains("Fix the zebrahollow lever"), "{own}");
    let (_, other) = d.call("tickets", "s-beta", Some(scope(Some(&d.beta), &[LOCAL, REMOTE])), all.clone()).await;
    assert!(clean(&other, &acme) && other.contains("Water the beta garden"), "{other}");
    let (_, none) = d.call("tickets", "no-turn", None, all.clone()).await;
    assert!(clean(&none, &acme) && none.contains("Renew the certificate"), "{none}");
    // Updating or closing another project's ticket answers as an unknown key (as before).
    let (_, said) = d.call("tickets", "s-beta", None, json!({"action": "close", "key": acme})).await;
    assert!(said.contains(&format!("no ticket {acme}")), "{said}");
    d.break_rules();
    let (_, broken) = d.call("tickets", "s-local", Some(scope(None, &[LOCAL])), all).await;
    assert!(clean(&broken, &acme) && broken.contains("Renew the certificate"), "fail closed: {broken}");
}
