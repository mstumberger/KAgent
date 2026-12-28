//! The guard's tests (pr-readiness.md section 10), all on a fake `gh`. Nothing here runs the real one.

use std::ffi::OsString;
use std::sync::Arc;
use std::time::{Duration, Instant};

use super::fake::FakeGh;
use super::*;

fn repo() -> Repo {
    Repo::parse("owner-1/my.repo_x").unwrap()
}

fn n() -> PrNumber {
    PrNumber::new(12).unwrap()
}

fn all_calls() -> Vec<GhCall> {
    vec![GhCall::AuthStatus, GhCall::View(repo(), n()), GhCall::Checks(repo(), n()), GhCall::Threads(repo(), n()), GhCall::Pulls(repo())]
}

fn v(x: &[&str]) -> Vec<String> {
    x.iter().map(|s| s.to_string()).collect()
}

#[test]
fn every_call_has_exactly_its_documented_shape() {
    assert_eq!(GhCall::AuthStatus.argv(), v(&["auth", "status", "--hostname", "github.com"]));
    assert_eq!(
        GhCall::View(repo(), n()).argv(),
        v(&["pr", "view", "12", "-R", "github.com/owner-1/my.repo_x", "--json", "number,state,isDraft,isCrossRepository,headRefName,headRefOid,baseRefName,mergeable,mergeStateStatus,reviewDecision,autoMergeRequest"])
    );
    assert_eq!(GhCall::Checks(repo(), n()).argv(), v(&["pr", "checks", "12", "-R", "github.com/owner-1/my.repo_x", "--required", "--json", "name,state,bucket,workflow"]));
    let q = "query($owner:String!,$name:String!,$number:Int!){repository(owner:$owner,name:$name){pullRequest(number:$number){reviewThreads(first:100){pageInfo{hasNextPage} nodes{isResolved isOutdated}}}} rateLimit{remaining resetAt cost}}";
    assert_eq!(GhCall::Threads(repo(), n()).argv(), v(&["api", "--hostname", "github.com", "graphql", "-f", &format!("query={q}"), "-f", "owner=owner-1", "-f", "name=my.repo_x", "-F", "number=12"]));
    let p = "query($owner:String!,$name:String!){repository(owner:$owner,name:$name){id pullRequests(states:[OPEN],first:30,orderBy:{field:UPDATED_AT,direction:DESC}){nodes{number title isDraft isCrossRepository headRefName headRefOid createdAt updatedAt author{__typename login} authorAssociation labels(first:20){nodes{name}} statusCheckRollup{state} reviews(last:10){nodes{id submittedAt authorAssociation authorCanPushToRepository author{__typename login}}}}}} rateLimit{remaining resetAt cost}}";
    assert_eq!(GhCall::Pulls(repo()).argv(), v(&["api", "--hostname", "github.com", "graphql", "-f", &format!("query={p}"), "-f", "owner=owner-1", "-f", "name=my.repo_x"]));
    for c in all_calls() {
        assert!(shape(&c.argv()).is_some(), "the table's own argv passes the run-time check: {c:?}");
    }
}

#[tokio::test]
async fn a_shape_without_the_host_or_with_another_is_refused() {
    let fake = FakeGh::new("");
    let runner = fake.runner();
    let q = format!("query={THREADS_QUERY}");
    let gq = |host: Option<&str>| {
        let mut a = v(&["api"]);
        if let Some(h) = host {
            a.extend(v(&["--hostname", h]));
        }
        a.extend(v(&["graphql", "-f", &q, "-f", "owner=owner-1", "-f", "name=my.repo_x", "-F", "number=12"]));
        a
    };
    let old: Vec<Vec<String>> = vec![
        // The shapes of the first version: gh picks the host from its config.
        v(&["pr", "view", "12", "-R", "owner-1/my.repo_x", "--json", VIEW_FIELDS]),
        v(&["pr", "checks", "12", "-R", "owner-1/my.repo_x", "--required", "--json", CHECK_FIELDS]),
        gq(None),
        v(&["api", "graphql", "-f", &format!("query={PULLS_QUERY}"), "-f", "owner=owner-1", "-f", "name=my.repo_x"]),
        // One query in the shape of the other, and the poll of another repository path.
        v(&["api", "--hostname", "github.com", "graphql", "-f", &q, "-f", "owner=owner-1", "-f", "name=my.repo_x"]),
        v(&["api", "--hostname", "github.com", "graphql", "-f", &format!("query={PULLS_QUERY}"), "-f", "owner=owner-1", "-f", "name=../x"]),
        v(&["api", "--hostname", "github.com", "graphql", "-f", &format!("query={PULLS_QUERY} "), "-f", "owner=owner-1", "-f", "name=my.repo_x"]),
        // Another host, or the host in another place.
        v(&["pr", "view", "12", "-R", "example.com/owner-1/my.repo_x", "--json", VIEW_FIELDS]),
        v(&["pr", "view", "12", "-R", "github.com.evil/owner-1/my.repo_x", "--json", VIEW_FIELDS]),
        v(&["pr", "view", "12", "-R", "github.com/owner-1/my.repo_x/x", "--json", VIEW_FIELDS]),
        v(&["pr", "view", "12", "-R", "github.com//my.repo_x", "--json", VIEW_FIELDS]),
        v(&["pr", "checks", "12", "-R", "GITHUB.COM/owner-1/my.repo_x", "--required", "--json", CHECK_FIELDS]),
        gq(Some("example.com")),
        gq(Some("github.com.evil")),
        v(&["api", "graphql", "--hostname", "github.com", "-f", &q, "-f", "owner=owner-1", "-f", "name=my.repo_x", "-F", "number=12"]),
        v(&["auth", "status"]),
    ];
    for argv in old {
        assert_eq!(runner.run_argv(argv.clone()).await.unwrap_err().failure, Failure::Refused, "{argv:?}");
    }
    assert!(fake.calls().is_empty(), "no process was started");
    for c in all_calls() {
        runner.run(&c).await.unwrap();
    }
    assert_eq!(fake.calls().len(), 5, "the table's shapes do run");
}

#[test]
fn the_table_can_build_nothing_else() {
    let bad_repos = [
        "-R/x", "o/--jq", "a b/c", "o/r/x", "@file/r", "o/@file", "o/..", "o/.", "../r", "o;rm/r", "o/r;rm", &"a".repeat(40), "ö/r", "o/ř", "", "/", "o/",
        "/r", "-o/r", "o/-r", "o/.git", "o/r\n", "o/r x", "o/$(x)", "o/r`x`", "o\\r/x", &format!("o/{}", "r".repeat(101)),
    ];
    for r in bad_repos {
        assert!(Repo::parse(r).is_err(), "refused: {r:?}");
    }
    for p in ["/o/r/x.git", "o", "/o/../r.git", "/o/-r.git", "//o/r.git", "/o/.git", "/o/r.git/"] {
        assert!(Repo::from_push_path(p).is_err(), "refused path: {p:?}");
    }
    assert_eq!(Repo::from_push_path("/owner/repo.git").unwrap().shown(), "owner/repo");
    assert_eq!(Repo::from_push_path("owner/repo").unwrap().shown(), "owner/repo");
    for t in ["0", "012", "1000000000", "-1", "1 ", " 1", "+1", "1e3", "", "12a", "١٢"] {
        assert!(PrNumber::parse(t).is_err(), "refused number: {t:?}");
    }
    for x in [0u64, 1_000_000_000, u64::MAX] {
        assert!(PrNumber::new(x).is_err());
    }
    assert_eq!(PrNumber::parse("999999999").unwrap().get(), 999_999_999);
    // A stored value goes through the same check.
    assert!(serde_json::from_str::<Repo>("\"o/r;rm\"").is_err() && serde_json::from_str::<PrNumber>("0").is_err());
    // Every element of an accepted call is a constant of the table or a validated value.
    let longest = format!("{}/{}", "o".repeat(39), "n".repeat(100));
    let good = [("a/b", 1u64), ("A-1/x.y_z-", 999_999_999), (longest.as_str(), 7)];
    let consts: Vec<String> = ["auth", "status", "--hostname", "github.com", "pr", "view", "checks", "-R", "--json", "--required", "api", "graphql", "-f", "-F", VIEW_FIELDS, CHECK_FIELDS]
        .iter()
        .map(|s| s.to_string())
        .chain([format!("query={THREADS_QUERY}"), format!("query={PULLS_QUERY}")])
        .collect();
    for (r, k) in good {
        let (repo, num) = (Repo::parse(r).unwrap(), PrNumber::new(k).unwrap());
        let values = [repo.qualified(), num.to_string(), format!("owner={}", repo.owner()), format!("name={}", repo.name()), format!("number={num}")];
        for c in [GhCall::View(repo.clone(), num), GhCall::Checks(repo.clone(), num), GhCall::Threads(repo.clone(), num), GhCall::Pulls(repo.clone())] {
            for a in c.argv() {
                assert!(consts.contains(&a) || values.contains(&a), "{a:?} of {c:?}");
            }
        }
    }
}

/// The never-built list of pr-readiness.md section 5.2.
const FORBIDDEN: [&str; 34] = [
    "token", "--show-token", "-t", "login", "refresh", "logout", "setup-git", "merge", "review", "comment", "edit", "close", "reopen", "ready", "update-branch",
    "create", "checkout", "lock", "-X", "--method", "--input", "--watch", "-w", "--web", "-q", "--jq", "--template", "stack", "extension", "alias", "config",
    "run", "workflow", "repo",
];

#[tokio::test]
async fn no_argv_holds_a_forbidden_word() {
    for c in all_calls() {
        for a in c.argv() {
            for w in FORBIDDEN {
                assert!(!a.starts_with(w), "{a:?} of {c:?} starts with {w:?}");
            }
        }
    }
    // Nor can such a command pass the run-time check: nothing is started.
    let fake = FakeGh::new("");
    let runner = fake.runner();
    let hostile: Vec<Vec<String>> = vec![
        v(&["auth", "token"]),
        v(&["auth", "status", "--show-token"]),
        v(&["auth", "status", "--hostname", "github.com", "-t"]),
        v(&["auth", "status", "--hostname", "example.com"]),
        v(&["auth", "refresh"]),
        v(&["auth", "login"]),
        v(&["auth", "setup-git"]),
        v(&["pr", "merge", "12", "-R", "o/r"]),
        v(&["pr", "comment", "12", "-R", "o/r", "--body", "x"]),
        v(&["pr", "review", "12", "-R", "o/r", "--approve"]),
        v(&["pr", "edit", "12", "-R", "o/r"]),
        v(&["pr", "close", "12", "-R", "o/r"]),
        v(&["pr", "ready", "12", "-R", "o/r"]),
        v(&["run", "rerun", "1"]),
        v(&["pr", "view", "12", "-R", "o/r", "--json", VIEW_FIELDS, "--jq", ".x"]),
        v(&["pr", "view", "12", "-R", "o/r", "--json", "body"]),
        v(&["pr", "view", "12", "-R", "o/r;x", "--json", VIEW_FIELDS]),
        v(&["pr", "checks", "12", "-R", "o/r", "--required", "--json", CHECK_FIELDS, "--watch"]),
        v(&["api", "repos/o/r/pulls/12/merge", "-X", "PUT"]),
        v(&["api", "graphql", "--method", "POST", "-f", &format!("query={THREADS_QUERY}")]),
        v(&["api", "graphql", "--input", "x.json"]),
    ];
    for argv in hostile {
        let e = runner.run_argv(argv.clone()).await.unwrap_err();
        assert_eq!(e.failure, Failure::Refused, "{argv:?}");
    }
    assert!(fake.calls().is_empty(), "no process was started");
}

#[tokio::test]
async fn the_query_is_a_read_and_is_pinned() {
    assert!(THREADS_QUERY.starts_with("query("));
    let low = THREADS_QUERY.to_lowercase();
    assert!(!low.contains("mutation") && !low.contains("subscription"));
    assert_eq!(THREADS_QUERY.matches('{').count(), THREADS_QUERY.matches('}').count());
    assert_eq!(sha256_hex(THREADS_QUERY), "2ccafb2f1b98488f0b916148e5645fc2408cb864b5ca15995cca84542985f0a8", "the query changed: review it, then the pin");
    assert_eq!(THREADS_QUERY_SHA256, "2ccafb2f1b98488f0b916148e5645fc2408cb864b5ca15995cca84542985f0a8");
    assert!(is_read_query(THREADS_QUERY));
    let merge = format!("{THREADS_QUERY} mutation{{mergePullRequest(input:{{pullRequestId:\"x\"}}){{clientMutationId}}}}");
    assert!(!is_read_query(&merge));
}

#[tokio::test]
async fn a_mutation_or_any_other_text_is_refused_at_run_time() {
    let fake = FakeGh::new("");
    let runner = fake.runner();
    let texts = [
        "mutation { mergePullRequest(input:{pullRequestId:\"x\"}) { clientMutationId } }".to_string(),
        format!("{THREADS_QUERY}mutation{{x}}"),
        "query{viewer{login}}".to_string(),
        "query(){}".to_string(),
        String::new(),
        THREADS_QUERY.replace("first:100", "first:99"),
        THREADS_QUERY.to_uppercase(),
    ];
    for q in texts {
        let argv = threads_argv(&q, &repo(), n());
        assert_eq!(runner.run_argv(argv).await.unwrap_err().failure, Failure::Refused, "{q:?}");
    }
    assert!(fake.calls().is_empty(), "no process was started");
    runner.run(&GhCall::Threads(repo(), n())).await.unwrap();
    assert_eq!(fake.calls().len(), 1, "the pinned query does run");
}

fn os(k: &str, v: &str) -> (OsString, OsString) {
    (k.into(), v.into())
}

#[tokio::test]
async fn the_environment_is_cleared_but_the_login_folders() {
    let fake = FakeGh::new("");
    let hostile = vec![
        os("GH_TOKEN", "ghp_planted1"), os("GITHUB_TOKEN", "ghp_planted2"), os("GH_ENTERPRISE_TOKEN", "x"), os("GITHUB_ENTERPRISE_TOKEN", "x"),
        os("GH_HOST", "evil.example"), os("GH_REPO", "evil/repo"), os("GH_CONFIG_DIR", "/home/someone/.config/gh-moved"), os("GH_DEBUG", "api"), os("DEBUG", "1"),
        os("HTTPS_PROXY", "http://evil"), os("HTTP_PROXY", "http://evil"), os("GH_PAGER", "evil"), os("PAGER", "evil"), os("EDITOR", "evil"),
        os("GH_EDITOR", "evil"), os("BROWSER", "evil"), os("PATH", "/evil"), os("LD_PRELOAD", "/evil.so"), os("HOME", "/home/someone"),
        os("XDG_CONFIG_HOME", "/home/someone/.config"),
    ];
    let runner = Runner::new(fake.source(), fake.path().join("cwd-folder"), hostile.clone(), None).unwrap();
    runner.run(&GhCall::View(repo(), n())).await.unwrap();
    let mut got: Vec<String> = fake.recorded("env").lines().filter(|l| !l.is_empty()).map(String::from).collect();
    got.sort();
    let mut want = v(&[
        "HOME=/home/someone", "XDG_CONFIG_HOME=/home/someone/.config", "GH_CONFIG_DIR=/home/someone/.config/gh-moved", "PATH=/usr/local/bin:/usr/bin:/bin", "LC_ALL=C", "GH_PROMPT_DISABLED=1",
        "GH_NO_UPDATE_NOTIFIER=1", "NO_COLOR=1", "GH_TELEMETRY=false", "DO_NOT_TRACK=1",
    ]);
    want.sort();
    assert_eq!(got, want);
    // The keyring's two are passed when the daemon has them.
    let mut with_bus = hostile;
    with_bus.extend([os("XDG_RUNTIME_DIR", "/run/user/1000"), os("DBUS_SESSION_BUS_ADDRESS", "unix:path=/run/user/1000/bus")]);
    let env = child_env(&with_bus);
    assert_eq!(env.len(), 12);
    assert!(env.contains(&os("XDG_RUNTIME_DIR", "/run/user/1000")) && env.contains(&os("PATH", "/usr/local/bin:/usr/bin:/bin")));
    assert!(!env.iter().any(|(k, _)| k.to_string_lossy().contains("TOKEN") || k == "GH_DEBUG" || k == "GH_HOST" || k == "GH_REPO"));
}

/// Each variable that would move `gh` to another host, repository or account, set alone in the daemon's environment: the fake never sees it.
#[tokio::test]
async fn no_host_repo_or_token_variable_reaches_gh() {
    for (k, val) in [("GH_HOST", "evil.example"), ("GH_REPO", "evil/repo"), ("GH_TOKEN", "ghp_planted1"), ("GITHUB_TOKEN", "ghp_planted2"), ("GH_ENTERPRISE_TOKEN", "x")] {
        let fake = FakeGh::new("");
        let runner = Runner::new(fake.source(), fake.path().join("cwd-folder"), vec![os("HOME", "/home/someone"), os(k, val)], None).unwrap();
        runner.run(&GhCall::View(repo(), n())).await.unwrap();
        let env = fake.recorded("env");
        assert!(env.contains("HOME=/home/someone"), "{k}: the run happened");
        assert!(!env.lines().any(|l| l.starts_with(&format!("{k}="))) && !env.contains(val), "{k} reached gh: {env}");
        assert!(!runner.config_dir_refused());
    }
}

/// `GH_CONFIG_DIR` is the owner's pointer to their own login: passed as an absolute path without control characters, else dropped and named.
#[tokio::test]
async fn the_config_dir_is_passed_only_when_it_is_a_plain_absolute_path() {
    let fake = FakeGh::new("");
    let ok = Runner::new(fake.source(), fake.path().join("cwd-folder"), vec![os("GH_CONFIG_DIR", "/home/someone/gh conf")], None).unwrap();
    ok.run(&GhCall::View(repo(), n())).await.unwrap();
    assert!(fake.recorded("env").lines().any(|l| l == "GH_CONFIG_DIR=/home/someone/gh conf"));
    assert!(!ok.config_dir_refused());
    for bad in ["relative/gh", "", "~/gh", "/home/x\nGH_HOST=evil", "/home/x\u{1b}[31m", "/home/x\t"] {
        let fake = FakeGh::new("");
        let r = Runner::new(fake.source(), fake.path().join("cwd-folder"), vec![os("GH_CONFIG_DIR", bad)], None).unwrap();
        r.run(&GhCall::View(repo(), n())).await.unwrap();
        assert!(!fake.recorded("env").contains("GH_CONFIG_DIR"), "{bad:?} was passed");
        assert!(r.config_dir_refused(), "{bad:?} is named as the reason");
    }
    let not_utf8 = <OsString as std::os::unix::ffi::OsStringExt>::from_vec(b"/home/\xff".to_vec());
    assert!(!config_dir_ok(&not_utf8));
}

#[tokio::test]
async fn the_fake_gh_sees_the_argv_cwd_and_no_input() {
    use std::os::unix::fs::PermissionsExt;
    let fake = FakeGh::new("");
    let runner = fake.runner();
    let cwd = fake.path().join("cwd-folder");
    assert_eq!(std::fs::metadata(&cwd).unwrap().permissions().mode() & 0o777, 0o700, "the cwd folder is private");
    runner.run(&GhCall::Checks(repo(), n())).await.unwrap();
    assert_eq!(fake.calls(), vec![GhCall::Checks(repo(), n()).argv()]);
    assert_eq!(fake.recorded("cwd").trim(), std::fs::canonicalize(&cwd).unwrap().to_string_lossy());
    assert_eq!(fake.recorded("stdin"), "", "stdin is empty");
    assert_eq!(std::fs::read_dir(&cwd).unwrap().count(), 0, "the cwd folder stays empty");
}

#[tokio::test]
async fn a_slow_gh_is_killed_and_a_long_answer_is_refused() {
    let slow = FakeGh::new("exec /bin/sleep 5");
    let runner = slow.runner().with_timeout(Duration::from_millis(300));
    let t = Instant::now();
    assert_eq!(runner.run(&GhCall::View(repo(), n())).await.unwrap_err().failure, Failure::TimedOut);
    assert!(t.elapsed() < Duration::from_secs(3), "killed, not waited for: {:?}", t.elapsed());
    let long = FakeGh::new("head -c 307200 /dev/zero | tr '\\000' 'a'; exit 0");
    let e = long.runner().run(&GhCall::View(repo(), n())).await.unwrap_err();
    assert_eq!(e.failure, Failure::TooLong, "never a cut answer parsed as complete");
    let fits = FakeGh::new("head -c 262144 /dev/zero | tr '\\000' 'a'; exit 0");
    assert_eq!(fits.runner().run(&GhCall::View(repo(), n())).await.unwrap().stdout.len(), STDOUT_CAP);
    let noisy = FakeGh::new("head -c 100000 /dev/zero | tr '\\000' 'e' >&2; echo '[]'; exit 0");
    let out = noisy.runner().run(&GhCall::Checks(repo(), n())).await.unwrap();
    assert!(out.stdout.trim() == "[]" && out.stderr.len() <= DETAIL_MAX, "a long stderr is read to its end and kept short");
}

#[tokio::test]
async fn exit_codes_and_stderr_are_classified() {
    let fake = FakeGh::new("");
    let runner = fake.runner();
    let view = GhCall::View(repo(), n());
    for c in all_calls() {
        fake.scene("", "", 4);
        assert_eq!(runner.run(&c).await.unwrap_err().failure, Failure::NotLoggedIn, "{c:?}");
    }
    fake.scene("", "API rate limit exceeded for user ID 1.", 1);
    assert_eq!(runner.run(&view).await.unwrap_err().failure, Failure::RateLimited);
    fake.scene("", "GraphQL: Could not resolve to a PullRequest with the number of 12. (repository.pullRequest)", 1);
    assert_eq!(runner.run(&view).await.unwrap_err().failure, Failure::NotFound);
    fake.scene("", "HTTP 404: Not Found", 1);
    assert_eq!(runner.run(&GhCall::Threads(repo(), n())).await.unwrap_err().failure, Failure::NotFound);
    fake.scene("", "something else broke", 2);
    let e = runner.run(&view).await.unwrap_err();
    assert_eq!((e.failure, e.detail.as_str()), (Failure::Error, "something else broke"));
    fake.scene("{}", "", 1);
    assert_eq!(runner.run(&view).await.unwrap_err().failure, Failure::Error, "View: only 0 is an answer");
    for code in [0, 1, 8] {
        fake.scene("[{\"name\":\"ci\",\"state\":\"FAILURE\",\"bucket\":\"fail\",\"workflow\":\"w\"}]", "", code);
        let out = runner.run(&GhCall::Checks(repo(), n())).await.unwrap();
        assert_eq!(out.code, Some(code));
        assert!(out.stdout.contains("\"bucket\":\"fail\""), "Checks {code}: stdout is the answer");
    }
    fake.scene("", "", 2);
    assert_eq!(runner.run(&GhCall::Checks(repo(), n())).await.unwrap_err().failure, Failure::Error);
    fake.scene("", "", 1);
    assert_eq!(runner.run(&GhCall::AuthStatus).await.unwrap_err().failure, Failure::NotLoggedIn);
    fake.scene("", "", 0);
    assert_eq!(runner.run(&GhCall::AuthStatus).await.unwrap().code, Some(0));
}

#[tokio::test]
async fn stderr_is_redacted_cleaned_and_cut() {
    let fake = FakeGh::new("");
    let redact: kagent_core::tool::Redactor = Arc::new(|t: &str| t.replace("SECRET-TOKEN-1234", "<redacted: KAgent API token>"));
    let runner = Runner::new(fake.source(), fake.path().join("cwd-folder"), Vec::new(), Some(redact)).unwrap();
    let planted = "gho_AbCdEfGh0123456789AbCdEfGh0123456789";
    let pat = "github_pat_11ABCDEFG0123456789_abcdefghijklmnop";
    let stderr = format!("\n\x1b[31merror\x1b[0m: bad SECRET-TOKEN-1234 {planted}\n\u{202e}reversed\u{200b} {pat} {}\n", "x".repeat(500));
    fake.scene("", &stderr, 1);
    let e = runner.run(&GhCall::View(repo(), n())).await.unwrap_err();
    for bad in ["SECRET-TOKEN-1234", planted, pat, "\x1b", "[31m", "\u{202e}", "\u{200b}", "\n"] {
        assert!(!e.detail.contains(bad), "{bad:?} in {:?}", e.detail);
    }
    assert!(e.detail.starts_with("error: bad <redacted: KAgent API token> <redacted: GitHub token> reversed <redacted: GitHub token> xxx"), "{}", e.detail);
    assert!(e.detail.chars().count() <= DETAIL_MAX);
    // A warning on a good answer is cleaned the same way.
    fake.scene("[]", planted, 0);
    let out = runner.run(&GhCall::Checks(repo(), n())).await.unwrap();
    assert!(!out.stderr.contains(planted));
}

#[test]
fn a_gh_others_can_write_is_not_used() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::Builder::new().prefix("kp-pr-").tempdir().unwrap();
    let root = std::fs::canonicalize(dir.path()).unwrap();
    std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o700)).unwrap(); // not a program
    let bin = root.join("bin");
    std::fs::create_dir(&bin).unwrap();
    std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap(); // not a program
    kagent_core::testkit::write_program(bin.join("gh"), "#!/bin/sh\nexit 0\n");
    let owner = Owner { uid: kagent_core::sandbox::grants::uid(), private_gid: None };
    assert_eq!(find(Some(bin.clone().into()), &owner, Some(&root)), Binary::Found(bin.join("gh")));
    std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o777)).unwrap(); // not a program
    assert!(matches!(find(Some(bin.clone().into()), &owner, Some(&root)), Binary::Refused { .. }));
}

#[tokio::test]
async fn a_missing_gh_says_so() {
    let dir = tempfile::Builder::new().prefix("kp-pr-").tempdir().unwrap();
    let owner = Owner { uid: kagent_core::sandbox::grants::uid(), private_gid: None };
    assert_eq!(find(Some(dir.path().into()), &owner, Some(dir.path())), Binary::Missing);
    assert_eq!(program(Some(dir.path().into())), Binary::Missing, "the daemon's lookup finds nothing in an empty PATH");
    let source: ProgramSource = Arc::new(|| Binary::Missing);
    let runner = Runner::new(source, dir.path().join("cwd"), Vec::new(), None).unwrap();
    let e = runner.run(&GhCall::AuthStatus).await.unwrap_err();
    assert_eq!((e.failure, e.detail.as_str()), (Failure::GhMissing, "gh is not installed"));
    let refused: ProgramSource = Arc::new(|| Binary::Refused { path: "/x/gh".into(), why: "/x/gh is not used: /x can be written by other users".into() });
    let runner = Runner::new(refused, dir.path().join("cwd"), Vec::new(), None).unwrap();
    assert_eq!(runner.run(&GhCall::AuthStatus).await.unwrap_err().failure, Failure::GhMissing);
}

#[tokio::test]
async fn auth_status_output_is_never_read() {
    let fake = FakeGh::new("echo gho_FAKEFAKEFAKE1234; echo gho_FAKEFAKEFAKE1234 >&2");
    let runner = fake.runner();
    assert_eq!(runner.run(&GhCall::AuthStatus).await.unwrap(), GhOut { code: Some(0), stdout: String::new(), stderr: String::new(), no_checks: false });
    fake.scene("gho_FAKEFAKEFAKE1234", "gho_FAKEFAKEFAKE1234", 1);
    let e = runner.run(&GhCall::AuthStatus).await.unwrap_err();
    assert_eq!((e.failure, e.detail.as_str()), (Failure::NotLoggedIn, ""));
}

/// `pr-readiness.md` section 5.2 shows both queries as they are asked.
#[test]
fn the_documented_queries_are_the_pinned_ones() {
    let spec = include_str!("../../../../docs/specs/pr-readiness.md");
    let shown: Vec<&str> = spec.lines().filter(|l| l.starts_with("query(")).collect();
    assert_eq!(shown, [THREADS_QUERY, PULLS_QUERY]);
}
