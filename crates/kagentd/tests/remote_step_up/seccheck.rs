//! The security checks over the whole path (security-checks.md section 22, scenario S-seccheck-S10): the list without its secrets, the
//! secrets, a switch and a check with the signature, once each, and the end of the check when the phone is revoked. Nothing here leaves the
//! machine: the site is never asked, and the repository is the test's own.

use super::*;

/// The same request with a new signature, and the same signature once more, which is refused.
async fn signs_once(a: &Paired, method: &str, target: &str, body: &str) -> Answer {
    let signed = a.signs(&a.for_request(method, target, body.as_bytes()).await);
    let (line, headers) = (format!("{method} {target}"), format!("{JSON}{signed}"));
    assert_eq!(a.ask(&line, JSON, body.as_bytes()).await.code(), (403, "step_up_required".into()), "{line}: without one");
    let done = a.ask(&line, &headers, body.as_bytes()).await;
    assert_eq!(a.ask(&line, &headers, body.as_bytes()).await.code(), (403, "step_up_unknown".into()), "{line}: the same proof again");
    done
}

impl Stage {
    async fn seccheck(&self) -> Value {
        self.daemon.window(Method::GET, "/api/seccheck", Value::Null).await.1
    }

    fn seccheck_records(&self) -> Vec<Value> {
        let text = std::fs::read_to_string(self.daemon.home.path().join("data/audit.jsonl")).unwrap();
        text.lines().map(|l| serde_json::from_str::<Value>(l).unwrap()).filter(|l| l["kind"] == "seccheck").map(|l| l["data"].clone()).collect()
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_phone_uses_the_security_checks_with_a_signature_for_each_action_and_secret() {
    let s = Stage::up().await;
    let a = Paired::new(&s).await;

    // The switch, from the phone.
    let on = json!({"seccheck": {"enabled": true}}).to_string();
    let answer = signs_once(&a, "PUT", "/api/settings", &on).await;
    assert_eq!((answer.status, &answer.json()["seccheck"]), (200, &json!({"enabled": true})));
    assert_eq!(s.seccheck().await["enabled"], true);

    // A site: its token is shown to who made it, and not in the list.
    let made = signs_once(&a, "POST", "/api/seccheck/targets", r#"{"kind":"site","value":"example.org"}"#).await;
    assert_eq!(made.status, 201, "{}", made.json());
    let (id, token) = (made.json()["id"].as_str().unwrap().to_string(), made.json()["token"].as_str().unwrap().to_string());
    let list = a.ask("GET /api/seccheck", "", b"").await;
    assert_eq!((list.status, &list.json()["targets"][0]["withheld"]), (200, &json!(["token"])));
    assert!(!String::from_utf8_lossy(&list.body).contains(&token));
    assert_eq!(s.seccheck().await["targets"][0]["token"], json!(token), "the owner's page has it");
    let secrets = signs_once(&a, "GET", &format!("/api/seccheck/targets/{id}/secrets"), "").await;
    assert_eq!((secrets.status, secrets.json()), (200, json!({"id": id, "token": token})));

    // A check of a repository whose git waits for a pipe that nobody writes. The phone goes while it waits.
    let repo = s.victim("app");
    assert!(std::process::Command::new("git").args(["init", "-q"]).current_dir(&repo).status().unwrap().success());
    assert!(std::process::Command::new("mkfifo").arg(repo.join(".git/index")).status().unwrap().success());
    let made = signs_once(&a, "POST", "/api/seccheck/targets", &json!({"kind": "repo", "value": repo}).to_string()).await;
    assert_eq!(made.status, 201, "{}", made.json());
    let route = format!("/api/seccheck/targets/{}/run", made.json()["id"].as_str().unwrap());
    let started = signs_once(&a, "POST", &route, r#"{"check":"inventory"}"#).await;
    assert_eq!(started.status, 202, "{}", started.json());
    let run = format!("/api/seccheck/runs/{}", started.json()["runId"].as_str().unwrap());
    assert_eq!(a.ask(&format!("GET {run}"), "", b"").await.json()["state"], "running");
    let (status, gone) = s.daemon.window(Method::DELETE, &format!("/api/remote/devices/{}", a.id), Value::Null).await;
    assert_eq!((status, &gone["stoppedRuns"]), (200, &json!(1)), "{gone}");
    let mut ended = Value::Null;
    for _ in 0..500 {
        ended = s.daemon.window(Method::GET, &run, Value::Null).await.1;
        if ended["state"] != "running" {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!((&ended["state"], &ended["checks"][0]["why"]), (&json!("stopped"), &json!("the phone that started this was revoked")), "{ended}");

    // Every record names the phone and holds no secret.
    let mut records = s.seccheck_records();
    for _ in 0..500 {
        if records.last().is_some_and(|r| r["phase"] == "end") {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
        records = s.seccheck_records();
    }
    let phases: Vec<&str> = records.iter().filter_map(|r| r["phase"].as_str()).collect();
    assert_eq!(phases, ["settings", "target-add", "read", "target-add", "start", "end"]);
    assert_eq!(records[0]["changed"], json!({"enabled": true}));
    for r in &records {
        assert_eq!(r["remote"]["device"], json!(a.id), "{r}");
        assert!(r["phase"] == "end" || r["who"] == json!(format!("phone:{}", a.id)), "{r}");
        assert!(!r.to_string().contains(&token) && !r.to_string().contains("example.org"), "{r}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_change_at_the_computer_while_the_phone_signs_is_not_overwritten() {
    let s = Stage::up().await;
    let a = Paired::new(&s).await;
    s.settings(json!({"seccheck": {"enabled": true, "signs": {"trusted": ["198.51.100.7", "203.0.113.9"]}}})).await;
    let seen = a.ask("GET /api/seccheck", "", b"").await.json()["revision"].clone();
    assert!(seen.is_string(), "{seen}");
    let more = |revision: &Value| json!({"seccheck": {"revision": revision, "signs": {"trusted": ["198.51.100.7", "203.0.113.9", "192.0.2.1"]}}}).to_string();
    let signed = a.signs(&a.for_request("PUT", "/api/settings", more(&seen).as_bytes()).await);
    // An address is taken out at the computer while the sheet is open.
    s.settings(json!({"seccheck": {"revision": seen, "signs": {"trusted": ["198.51.100.7"]}}})).await;
    let refused = a.ask("PUT /api/settings", &format!("{JSON}{signed}"), more(&seen).as_bytes()).await;
    assert_eq!(refused.code(), (409, "revision_changed".into()));
    assert_eq!(s.seccheck().await["trusted"], json!(["198.51.100.7"]));

    // The revision is part of what was signed: another one on the way is another request.
    let now = s.seccheck().await["revision"].clone();
    let signed = a.signs(&a.for_request("PUT", "/api/settings", more(&seen).as_bytes()).await);
    let swapped = a.ask("PUT /api/settings", &format!("{JSON}{signed}"), more(&now).as_bytes()).await;
    assert_eq!(swapped.code(), (403, "step_up_mismatch".into()));
    assert_eq!(s.seccheck().await["trusted"], json!(["198.51.100.7"]));
    assert_eq!(signs_once(&a, "PUT", "/api/settings", &more(&now)).await.status, 200);
    assert_eq!(s.seccheck().await["trusted"].as_array().unwrap().len(), 3);
}
