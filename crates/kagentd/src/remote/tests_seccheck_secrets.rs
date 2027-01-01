//! What an answer shows a paired phone (security-checks.md section 22.2): the plain reads hold no proof token, no decoy path and no
//! evidence, with a Step-up for something else neither; the routes that are about them show them after one.

use kagent_core::audit::remote::{scope, RemoteOrigin};

use super::tests_door::{auth, Answer, OWNER};
use super::tests_seccheck::{answer, Phone};
use super::*;
use crate::seccheck::settings::{Kind, Target};
use crate::seccheck::test_deep_rig::{audit, first_area, reported, second, text, KEEP, NONE};
use crate::seccheck::tests_code_runs::planted;
use crate::seccheck::{phone, tests_retest};

/// A site and a watched server with decoys: everything secret there is about a target.
struct Things {
    site: Target,
    server: Target,
    /// The two proof tokens, the decoy paths, and those without their first and last character.
    secrets: Vec<String>,
}

fn things(p: &Phone) -> Things {
    let sec = &p.sec.sec;
    let (site, token) = p.sec.site("example.org");
    let server = sec.add_target(Kind::Server, "web1", Some("My server")).unwrap();
    p.sec.owner_sets(json!({"signs": {"servers": [{"target": server.id}]}}));
    sec.make_decoys(&server.id).unwrap();
    let mut secrets = vec![token, sec.store.proof(&server).unwrap().token];
    let paths = sec.store.decoys(&server.id).unwrap().paths().to_vec();
    secrets.extend(paths.iter().map(|p| p[1..p.len() - 1].to_string()));
    secrets.extend(paths);
    assert!(secrets.len() == 10 && secrets.iter().all(|s| s.len() > 12), "{secrets:?}");
    Things { site, server, secrets }
}

impl Things {
    fn none_in(&self, text: &str, of: &str) {
        for secret in &self.secrets {
            assert!(!text.contains(secret.as_str()), "{of} holds {secret}: {text}");
        }
    }
}

#[tokio::test]
async fn no_answer_that_passes_holds_a_token_a_decoy_path_or_evidence() {
    let p = Phone::new().await;
    let t = things(&p);
    let (_, finding) = tests_retest::leaked(&p.sec).await;
    let run = p.sec.sec.store.last_run(&finding.target).unwrap().unwrap().id;
    let window = p.window("GET", "/api/seccheck", "").await.1;
    for secret in &t.secrets {
        assert!(window.to_string().contains(secret.as_str()), "the owner's page has it: {secret}");
    }
    assert!(!window.to_string().contains("withheld"));
    let (_, evidence) = p.sec.sec.store.evidence(&finding.id, &finding.evidence[0].sha256).unwrap();
    for path in ["/api/seccheck".to_string(), "/api/seccheck/findings".into(), "/api/seccheck/guide".into(), format!("/api/seccheck/runs/{run}")] {
        let Answer(status, body) = p.plain("GET", &path, "").await;
        assert_eq!(status, 200, "{path}");
        t.none_in(&body.to_string(), &path);
        assert!(!body.to_string().contains(evidence.trim()), "{path}: the text of the evidence");
    }
    let seen = p.plain("GET", "/api/seccheck", "").await.1;
    let withheld = |id: &str| seen["targets"].as_array().unwrap().iter().find(|t| t["id"] == id).unwrap()["withheld"].clone();
    assert_eq!((withheld(&t.site.id), withheld(&t.server.id), withheld(&finding.target)), (json!(["token"]), json!(["decoys", "token"]), Value::Null));
    // All else is what the page has.
    let mut page = window.clone();
    for target in page["targets"].as_array_mut().unwrap() {
        let target = target.as_object_mut().unwrap();
        let held: Vec<&str> = ["decoys", "token"].into_iter().filter(|k| target.remove(*k).is_some()).collect();
        if !held.is_empty() {
            target.insert("withheld".into(), json!(held));
        }
    }
    assert_eq!(seen, page);
}

#[tokio::test]
async fn a_signed_request_for_the_secrets_shows_them_and_one_for_a_switch_does_not() {
    let p = Phone::new().await;
    let t = things(&p);
    let of = |id: &str| format!("/api/seccheck/targets/{id}/secrets");
    let shown = p.signed("GET", &of(&t.server.id), "").await;
    assert_eq!(shown.headers()["cache-control"], "no-store");
    let shown = answer(shown).await.1;
    let paths = p.sec.sec.store.decoys(&t.server.id).unwrap().paths().to_vec();
    assert_eq!((&shown["id"], &shown["token"], &shown["decoys"]["paths"]), (&json!(t.server.id), &json!(t.secrets[1]), &json!(paths)));
    assert_eq!((shown["decoys"]["robots"].as_array().unwrap().len(), shown["decoys"]["nginx"].as_array().unwrap().len()), (5, 4));
    assert_eq!(answer(p.signed("GET", &of(&t.site.id), "").await).await.1, json!({"id": t.site.id, "token": t.secrets[0]}));
    assert_eq!(answer(p.signed("GET", &of("t_00000000"), "").await).await.code(), (404, "not_found"));

    // Verify is no wish to see the token. The name of the rig answers it.
    p.sec.net.answer(200, &format!("kagent-check={}", t.secrets[0]));
    let Answer(status, verified) = answer(p.signed("POST", &format!("/api/seccheck/targets/{}/verify", t.site.id), "{}").await).await;
    assert_eq!((status, &verified["proof"]["state"], &verified["withheld"]), (200, &json!("proven"), &json!(["token"])));
    t.none_in(&verified.to_string(), "verify");
    p.sec.folder_with_git("shop");
    let repo = p.sec.sec.add_target(Kind::Repo, &p.sec.home.join("shop").display().to_string(), None).unwrap();
    let Answer(status, switched) = answer(p.signed("POST", &format!("/api/seccheck/targets/{}/cloud-code", repo.id), r#"{"on":true}"#).await).await;
    assert_eq!((status, &switched["audit"]["cloudCode"]), (200, &json!(true)));

    // What was just made is shown to who made it.
    let Answer(status, made) = answer(p.signed("POST", "/api/seccheck/targets", r#"{"kind":"site","value":"example.net"}"#).await).await;
    assert_eq!((status, made["token"].as_str().map(str::len)), (201, Some(32)), "{made}");
    let Answer(status, made) = answer(p.signed("POST", &format!("/api/seccheck/targets/{}/decoys", t.server.id), "{}").await).await;
    let new = p.sec.sec.store.decoys(&t.server.id).unwrap().paths().to_vec();
    assert_eq!((status, &made["decoys"]["paths"]), (200, &json!(new)));
    assert!(new != paths);
}

#[tokio::test]
async fn evidence_and_downloads_come_with_a_step_up_and_nobody_keeps_a_copy() {
    let p = Phone::new().await;
    let (_, f) = tests_retest::leaked(&p.sec).await;
    let sha = &f.evidence[0].sha256;
    let piece = p.signed("GET", &format!("/api/seccheck/findings/{}/evidence/{sha}", f.id), "").await;
    assert_eq!((piece.status().as_u16(), &piece.headers()["cache-control"]), (200, &"no-store".parse().unwrap()));
    assert_eq!(answer(piece).await.1["sha256"], json!(sha));
    for (of, format) in [(format!("findings/{}", f.id), "json"), (format!("targets/{}", f.target), "zip")] {
        let file = p.signed("GET", &format!("/api/seccheck/{of}/export?format={format}"), "").await;
        assert_eq!((file.status().as_u16(), &file.headers()["cache-control"]), (200, &"no-store".parse().unwrap()), "{of}");
        assert!(file.headers()["content-disposition"].to_str().unwrap().starts_with("attachment; filename=\"kagent-security-t_"));
        assert!(!file.bytes().await.unwrap().is_empty());
    }
}

/// The handler looks for itself: were the door's class ever wrong, a phone without a Step-up would still get no secret.
#[tokio::test]
async fn an_unsigned_phone_is_told_what_is_withheld_whatever_the_door_says() {
    let unsigned = RemoteOrigin { device: "d_1a2b3c4d".into(), name: "Pixel".into(), ..Default::default() };
    let signed = RemoteOrigin { step_up: true, ..unsigned.clone() };
    assert!(phone::may_see_secrets() && phone::at_the_machine());
    assert_eq!(scope(Some(unsigned), async { (phone::may_see_secrets(), phone::at_the_machine()) }).await, (false, false));
    assert_eq!(scope(Some(signed), async { (phone::may_see_secrets(), phone::at_the_machine()) }).await, (true, false));
}

/// A finding of a deep audit that the owner accepted: it has a model's words and the owner's.
#[tokio::test]
async fn the_words_of_a_finding_come_only_with_a_step_up() {
    let a = audit(|r, _| match (second(r), first_area(r)) {
        (true, _) => text(KEEP),
        (_, true) => text(&reported("app.py", 3, 4, "missing-owner-check", "any order is read by its number")),
        _ => text(NONE),
    });
    let t = planted(&a.r, "work", &[("app.py", "import db\n\ndef order(id):\n    return db.get(id)\n")]);
    a.ran(&t).await;
    let id = a.found(&t)[0].id.clone();
    let p = Phone::of(a.r).await;
    let (claim, reason) = ("any order is read by its number", "only on the test bench until spring");
    let accept = json!({"state": "accepted", "reason": reason, "until": "2027-02-01"}).to_string();
    // The answer of the phone's own change has them as little as the list.
    let Answer(status, accepted) = answer(p.signed("POST", &format!("/api/seccheck/findings/{id}/state"), &accept).await).await;
    assert_eq!((status, &accepted["state"], &accepted["withheld"]), (200, &json!("accepted"), &json!(["acceptedReason", "claim"])));
    let Answer(status, list) = p.plain("GET", "/api/seccheck/findings", "").await;
    assert_eq!((status, &list["findings"][0]["withheld"], &list["findings"][0]["title"]), (200, &json!(["acceptedReason", "claim"]), &accepted["title"]));
    for (of, body) in [("the change", &accepted), ("the list", &list)] {
        assert!(!body.to_string().contains(claim) && !body.to_string().contains(reason), "{of}: {body}");
    }
    for path in ["/api/seccheck".to_string(), "/api/seccheck/guide".into(), format!("/api/seccheck/runs/{}", p.sec.sec.store.last_run(&t.id).unwrap().unwrap().id)] {
        let body = p.plain("GET", &path, "").await.1.to_string();
        assert!(!body.contains(claim) && !body.contains(reason), "{path}: {body}");
    }
    // The page has them in the list.
    let page = p.window("GET", "/api/seccheck/findings", "").await.1;
    assert_eq!((&page["findings"][0]["claim"], &page["findings"][0]["acceptedReason"], page["findings"][0].get("withheld")), (&json!(claim), &json!(reason), None));
    let words = format!("/api/seccheck/findings/{id}/words");
    assert_eq!(p.plain("GET", &words, "").await.code(), (403, "step_up_required"));
    let shown = p.signed("GET", &words, "").await;
    assert_eq!(shown.headers()["cache-control"], "no-store");
    assert_eq!(answer(shown).await.1, json!({"id": id, "claim": claim, "acceptedReason": reason}));
    assert_eq!(answer(p.signed("GET", "/api/seccheck/findings/f_none/words", "").await).await.code(), (404, "not_found"));
    // The handler looks for itself.
    let finding = p.sec.sec.store.findings(None, None, p.sec.sec.now()).unwrap().remove(0);
    let unsigned = RemoteOrigin { device: "d_1a2b3c4d".into(), ..Default::default() };
    assert_eq!(scope(Some(unsigned), async { phone::words(&finding) }).await, json!({"id": id, "withheld": ["acceptedReason", "claim"]}));
}

#[tokio::test]
async fn no_answer_with_a_secret_is_kept_on_the_way_for_the_window_either() {
    let p = Phone::new().await;
    let t = things(&p);
    let owner = auth(OWNER);
    let window = [("authorization", owner.as_str())];
    let target = format!("/api/seccheck/targets/{}", t.server.id);
    let mut kept = Vec::new();
    for (method, path, body) in [
        ("GET", "/api/seccheck".to_string(), ""),
        ("GET", "/api/seccheck/findings".into(), ""),
        ("POST", "/api/seccheck/targets".into(), r#"{"kind":"site","value":"example.net"}"#),
        ("POST", format!("{target}/decoys"), "{}"),
        ("GET", format!("{target}/secrets"), ""),
    ] {
        let res = p.send(&window, method, &path, body).await;
        assert!(res.status().is_success(), "{method} {path}: {}", res.status());
        if res.headers().get("cache-control").is_none_or(|c| c != "no-store") {
            kept.push(path);
        }
    }
    assert!(kept.is_empty(), "{kept:?}");
    let made = p.signed("POST", "/api/seccheck/targets", r#"{"kind":"site","value":"example.com"}"#).await;
    assert_eq!((made.status().as_u16(), made.headers()["cache-control"].to_str().unwrap()), (201, "no-store"));
}
