//! The proof of a server (security-checks.md sections 5.3 and 18.2): through the fake ssh only.

use super::checks;
use super::server_check::{same, NO_MATCH};
use super::server_script::{PROOF_SCRIPT, SCRIPT};
use super::server_ssh::{NOT_INSTALLED, TOOK_TOO_LONG, UNKNOWN_HOST};
use super::settings::{Kind, Target};
use super::test_rig::{rig, Rig, DAY};
use super::tests_server_rig::{proven, Fake};
use super::tests_server_ssh::ended;

/// A rig with one server target; the fake ssh prints `play`.
pub fn server(play: &str) -> (Rig, Fake, Target, String) {
    let r = rig();
    let fake = Fake::new(r.dir.path(), play);
    let t = r.sec.add_target(Kind::Server, "web1", None).unwrap();
    let token = r.sec.store.proof(&t).unwrap().token;
    (r, fake, t, token)
}

fn line(token: &str) -> String {
    format!("echo 'kagent-check={token}'")
}

/// No connection sent anything but the proof script.
fn only_proof_reads(f: &Fake) {
    for call in f.calls() {
        assert_eq!(call.input, PROOF_SCRIPT);
        assert!(!call.input.contains(SCRIPT));
    }
}

#[test]
fn the_compare_takes_only_the_very_line() {
    assert!(same(b"abc", b"abc"));
    for found in [b"".as_slice(), b"ab", b"abd", b"abcd", b"abc\0"] {
        assert!(!same(found, b"abc"), "{found:?}");
    }
}

#[tokio::test]
async fn the_right_line_proves_a_server_with_one_connection() {
    let (r, f, t, token) = server("printf ''");
    assert_eq!(token.len(), 32);
    f.plays(&line(&token));
    r.sec.verify(&t.id, "owner").await.unwrap();
    let proof = r.sec.store.proof(&t).unwrap();
    assert_eq!((proof.last_success, proof.how.as_deref()), (Some(r.sec.now()), Some("file")));
    assert_eq!(f.calls().len(), 1);
    assert_eq!(f.calls()[0].arguments.last().map(String::as_str), Some("sh"));
    only_proof_reads(&f);
    assert_eq!(r.records.kept.lock().unwrap()[0]["check"], checks::PROOF);
}

#[tokio::test]
async fn a_wrong_missing_or_huge_file_and_an_unknown_host_prove_nothing() {
    let (r, f, t, token) = server("printf ''");
    let cases = [
        ("echo kagent-check=00000000000000000000000000000000".to_string(), NO_MATCH),
        ("echo 'no such file' >&2; exit 1".to_string(), NO_MATCH),
        (format!("{}; head -c 5242880 /dev/zero", line(&token)), NO_MATCH),
        (format!("{}; echo and-more", line(&token)), NO_MATCH),
        (format!("{}; exit 1", line(&token)), NO_MATCH),
        ("echo 'Host key verification failed.' >&2; exit 255".to_string(), UNKNOWN_HOST),
    ];
    for (play, why) in &cases {
        f.plays(play);
        let refused = r.sec.verify(&t.id, "owner").await.unwrap_err();
        assert_eq!((refused.code, refused.message.as_str()), ("not_proven", *why), "{play}");
        assert_eq!(r.sec.store.proof(&t).unwrap().last_success, None);
    }
    assert_eq!(f.calls().len(), cases.len());
    only_proof_reads(&f);
}

/// The content of the file is shown, stored and logged nowhere.
#[tokio::test]
async fn what_the_proof_file_holds_is_kept_nowhere() {
    let (r, f, t, _) = server("printf ''");
    let planted = ["hunter", "2-planted"].concat();
    f.plays(&format!("echo '{planted}'"));
    let refused = r.sec.verify(&t.id, "owner").await.unwrap_err();
    let mut said = format!("{refused:?} {:?} {:?}", r.records.kept.lock().unwrap(), r.sec.store.last_run(&t.id).unwrap());
    said.push_str(&r.sec.report_text(None, |_| true).unwrap());
    said.push_str(&String::from_utf8_lossy(&std::fs::read(r.sec.store.dir.join("seccheck.sqlite")).unwrap()));
    assert!(!said.contains(&planted));
}

#[tokio::test]
async fn an_older_proof_is_read_again_and_a_lapsed_one_is_not_asked() {
    let (r, f, t, token) = server("printf ''");
    let other = checks::check(checks::SERVER_LISTEN).unwrap();
    assert_eq!(r.sec.ready(&t, other).await.unwrap_err().code, "not_proven");
    assert!(f.calls().is_empty(), "nothing is sent to a server that is not proven");
    f.plays(&line(&token));
    r.sec.verify(&t.id, "owner").await.unwrap();
    r.sec.ready(&t, other).await.unwrap();
    assert_eq!(f.calls().len(), 1, "a proof younger than a day is not read again");
    r.pass(2 * DAY);
    r.sec.ready(&t, other).await.unwrap();
    assert_eq!(f.calls().len(), 2);
    r.pass(2 * DAY);
    f.plays("echo kagent-check=changed");
    assert_eq!(r.sec.ready(&t, other).await.unwrap_err().code, "not_proven");
    assert!(r.sec.store.proof(&t).unwrap().problem.is_some());
    r.pass(31 * DAY);
    let before = f.calls().len();
    assert_eq!(r.sec.ready(&t, other).await.unwrap_err().code, "lapsed");
    assert_eq!(f.calls().len(), before);
    only_proof_reads(&f);
}

#[tokio::test]
async fn without_ssh_a_server_stays_unproven() {
    let r = rig();
    let t = r.sec.add_target(Kind::Server, "web1", None).unwrap();
    let refused = r.sec.verify(&t.id, "owner").await.unwrap_err();
    assert_eq!((refused.code, refused.message.as_str()), ("not_proven", NOT_INSTALLED));
}

#[test]
fn a_server_added_before_the_proof_existed_gets_its_line() {
    let (r, _f, t, _) = server("printf ''");
    r.sec.store.conn().execute("UPDATE proofs SET token='' WHERE target=?1", [&t.id]).unwrap();
    let again = super::store::Store::open(&r.sec.store.dir).unwrap();
    assert_eq!(again.proof(&t).unwrap().token.len(), 32);
}

/// The V4 rule end to end: a refused proof sends no check script.
#[tokio::test]
async fn a_run_sends_the_check_script_only_to_a_server_proven_today_or_just_read() {
    let (r, f, t, token) = server("printf ''");
    let run = |r: &Rig| {
        let sec = r.sec.clone();
        let id = t.id.clone();
        async move { sec.start(&id, checks::SERVER_LISTEN, "owner").await }
    };
    assert_eq!(run(&r).await.err().unwrap().code, "not_proven");
    assert!(f.calls().is_empty());
    let proves = format!("if [ -z \"$T\" ]; then echo 'kagent-check={token}'; else :; fi");
    f.plays(&proves);
    r.sec.verify(&t.id, "owner").await.unwrap();
    for play in ["echo kagent-check=wrong", "exit 1", "head -c 5242880 /dev/zero", "echo 'Host key verification failed.' >&2; exit 255"] {
        r.pass(2 * DAY);
        r.sec.store.proof_result(&t, Ok(("file", r.sec.now() - 2 * DAY))).unwrap();
        f.plays(play);
        let before = f.calls().len();
        assert_eq!(run(&r).await.err().unwrap().code, "not_proven", "{play}");
        assert_eq!(f.calls().len(), before + 1, "{play}");
    }
    only_proof_reads(&f);
    r.pass(31 * DAY);
    let before = f.calls().len();
    assert_eq!(run(&r).await.err().unwrap().code, "lapsed");
    assert_eq!(f.calls().len(), before);
    // Read again and right: one proof connection, then one check connection.
    f.plays(&proves);
    r.sec.verify(&t.id, "owner").await.unwrap();
    r.pass(2 * DAY);
    let before = f.calls().len();
    run(&r).await.unwrap().done.await.unwrap();
    let calls = f.calls();
    assert_eq!(calls.len(), before + 2);
    assert_eq!(calls[before].input, PROOF_SCRIPT);
    assert!(calls[before + 1].input.ends_with(SCRIPT) && calls[before + 1].input.starts_with("T="));
    let records = r.records.kept.lock().unwrap();
    let start = records.iter().rev().find(|d| d["phase"] == "start").unwrap();
    assert!(start["script"] == 6 && start["rows"].as_array().unwrap().len() > 10);
}

/// Stop while the proof is read again: ssh is killed, the check script is never sent and the proof is not judged.
#[tokio::test]
async fn stop_during_proof() {
    let (r, f, t) = proven(&[]).await;
    r.pass(2 * DAY);
    f.plays("if [ -z \"$T\" ]; then echo $$ > \"$d/pid\"; exec sleep 30; fi");
    let before = f.calls().len();
    let began = std::time::Instant::now();
    let (sec, id) = (r.sec.clone(), t.id.clone());
    let start = tokio::spawn(async move { sec.start(&id, checks::SERVER_LISTEN, "owner").await.map(|s| s.run_id).map_err(|e| e.code) });
    let pid = r.dir.path().join(format!("call{before}/pid"));
    while std::fs::read_to_string(&pid).map_or(true, |s| !s.ends_with('\n')) {
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    let run = r.records.kept.lock().unwrap().iter().rev().find(|d| d["phase"] == "start").unwrap()["run"].as_str().unwrap().to_string();
    // Listed while the server is still being proved, so the page has its Stop.
    let listed = r.sec.store.last_run(&t.id).unwrap().unwrap();
    assert_eq!((listed.id.as_str(), listed.state.as_str(), listed.checks[0].outcome.as_str()), (run.as_str(), "running", "running"));
    assert_eq!(r.sec.stop(&run).unwrap(), "stopped");
    assert_eq!(start.await.unwrap(), Err("stopped"));
    assert!(began.elapsed() < std::time::Duration::from_secs(10));
    assert!(ended(&pid).await);
    let calls = f.calls();
    assert_eq!(calls.len(), before + 1);
    assert_eq!(calls[before].input, PROOF_SCRIPT);
    assert_eq!(r.sec.store.proof(&t).unwrap().problem, None);
    assert_eq!(r.records.kept.lock().unwrap().last().unwrap()["refused"], "stopped");
    let ended_run = r.sec.store.run(&run).unwrap().unwrap();
    assert_eq!((ended_run.state.as_str(), ended_run.checks[0].outcome.as_str(), ended_run.checks[0].why.as_deref()), ("stopped", "skipped", Some("stopped")));
    // The target is free again.
    assert_eq!(r.sec.stop(&run).unwrap_err().code, "not_running");
}

/// The right line and then no end is no proof: the run is refused and no script is sent.
#[tokio::test]
async fn proof_times_out() {
    let mut r = rig();
    let mut deps = super::test_rig::deps(r.dir.path(), &r.net, &r.clock, &r.settings, &r.records);
    deps.ssh.time = std::time::Duration::from_secs(2);
    r.sec = super::SecCheck::new(deps).unwrap();
    let f = Fake::new(r.dir.path(), "printf ''");
    let t = r.sec.add_target(Kind::Server, "web1", None).unwrap();
    let token = r.sec.store.proof(&t).unwrap().token;
    r.sec.store.proof_result(&t, Ok(("file", r.sec.now() - 2 * DAY))).unwrap();
    f.plays(&format!("if [ -z \"$T\" ]; then echo 'kagent-check={token}'; exec sleep 30; fi"));
    let refused = r.sec.start(&t.id, checks::SERVER_LISTEN, "owner").await.err().unwrap();
    assert_eq!((refused.code, refused.message.as_str()), ("not_proven", TOOK_TOO_LONG));
    assert_eq!(f.calls().len(), 1);
    only_proof_reads(&f);
}

#[tokio::test]
async fn a_failed_proof_ends_the_listed_run_as_refused() {
    let (r, f, t) = proven(&[]).await;
    r.pass(2 * DAY);
    f.plays("echo kagent-check=wrong");
    let refused = r.sec.start(&t.id, checks::SERVER_LISTEN, "owner").await.err().unwrap();
    assert_eq!(refused.code, "not_proven");
    let run = r.sec.store.last_run(&t.id).unwrap().unwrap();
    assert_eq!((run.state.as_str(), run.checks[0].check.as_str(), run.checks[0].outcome.as_str()), ("refused", checks::SERVER_LISTEN, "failed"));
    assert_eq!((run.checks[0].why.as_deref(), run.ended_at), (Some(NO_MATCH), Some(r.sec.now())));
    only_proof_reads(&Fake { dir: f.dir.clone(), ssh: f.ssh.clone() });
}

/// A caller that gives up during the proof (a closed request, a stopped turn) leaves no run that runs for ever.
#[tokio::test]
async fn a_start_given_up_during_the_proof_leaves_no_running_run() {
    let (r, f, t) = proven(&[]).await;
    r.pass(2 * DAY);
    f.plays("if [ -z \"$T\" ]; then echo $$ > \"$d/pid\"; exec sleep 30; fi");
    let pid = r.dir.path().join(format!("call{}/pid", f.calls().len()));
    let (sec, id) = (r.sec.clone(), t.id.clone());
    let start = tokio::spawn(async move { sec.start(&id, checks::SERVER_LISTEN, "owner").await.map(|s| s.run_id).map_err(|e| e.code) });
    while std::fs::read_to_string(&pid).map_or(true, |s| !s.ends_with('\n')) {
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    start.abort();
    assert!(start.await.is_err());
    let run = r.sec.store.last_run(&t.id).unwrap().unwrap();
    assert_eq!((run.state.as_str(), run.checks[0].outcome.as_str()), ("stopped", "skipped"));
    assert!(!r.sec.is_running(&t.id) && ended(&pid).await);
}

/// The same when it is the phone that goes: the request is dropped, and the log and the list say how the run ended (section 22.3 P7).
#[tokio::test]
async fn a_phone_that_is_out_during_the_proof_leaves_the_end_of_its_run() {
    use kagent_core::audit::remote::{scope, RemoteOrigin, REVOKED};
    let phone = RemoteOrigin { device: "d_1a2b3c4d".into(), name: "Pixel".into(), ..Default::default() };
    let (r, f, t) = proven(&[]).await;
    r.pass(2 * DAY);
    f.plays("if [ -z \"$T\" ]; then echo $$ > \"$d/pid\"; exec sleep 30; fi");
    let pid = r.dir.path().join(format!("call{}/pid", f.calls().len()));
    // As the door does it: the handler runs for the phone until the phone is out.
    let (sec, id, by) = (r.sec.clone(), t.id.clone(), phone.clone());
    let request = tokio::spawn(async move {
        let handler = scope(Some(by.clone()), async move { sec.start(&id, checks::SERVER_LISTEN, "phone").await.map(|s| s.run_id).map_err(|e| e.code) });
        tokio::select! { biased; () = by.stay.over() => None, done = handler => Some(done) }
    });
    while std::fs::read_to_string(&pid).map_or(true, |s| !s.ends_with('\n')) {
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    phone.stay.end();
    assert_eq!(request.await.unwrap(), None);
    let run = r.sec.store.last_run(&t.id).unwrap().unwrap();
    assert_eq!((run.state.as_str(), run.checks[0].why.as_deref()), ("stopped", Some(REVOKED)));
    let records = r.records.kept.lock().unwrap().clone();
    let of_run: Vec<_> = records.iter().filter(|d| d["run"] == run.id.as_str()).collect();
    assert_eq!(of_run.iter().map(|d| d["phase"].as_str().unwrap()).collect::<Vec<_>>(), ["start", "end"]);
    assert_eq!((of_run[1]["refused"].as_str(), of_run[1]["remote"]["device"].as_str()), (Some("stopped"), Some("d_1a2b3c4d")));
    assert!(!r.sec.is_running(&t.id) && ended(&pid).await);
}
