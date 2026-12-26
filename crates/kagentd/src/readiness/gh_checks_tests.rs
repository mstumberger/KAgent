//! The guard's reading of `gh pr checks` when it has nothing to report (pr-readiness.md section 5.4), on a fake `gh`.

use super::fake::FakeGh;
use super::*;

fn repo() -> Repo {
    Repo::parse("owner-1/my.repo_x").unwrap()
}

fn n() -> PrNumber {
    PrNumber::new(12).unwrap()
}

/// From gh's source (checks.go, read 2026-12-23), not recorded: a pull request with no checks, or with `--required` and none required,
/// fails with one of two fixed lines and prints nothing on stdout. Exit 1 is what the exit-codes page implies: UNVERIFIED.
const NO_REQUIRED: &str = "no required checks reported on the 'kagent/run_x/t1' branch\n";
const NO_CHECKS: &str = "no checks reported on the 'kagent/run_x/t1' branch\n";

#[tokio::test]
async fn no_checks_reported_is_an_empty_list_and_nothing_else_is() {
    let fake = FakeGh::new("");
    let runner = fake.runner();
    let checks = GhCall::Checks(repo(), n());
    for msg in [NO_REQUIRED, NO_CHECKS, "no checks reported on the 'it''s odd: \u{202e}' branch"] {
        fake.scene("", msg, 1);
        let out = runner.run(&checks).await.unwrap();
        assert!(out.no_checks && out.stdout.is_empty(), "{msg:?}");
    }
    let not_it = [
        ("", "something else broke", 1),
        ("", "error: no required checks reported on the 'x' branch", 1),
        ("", "no required checks reported on the 'x' branch, and more", 1),
        ("", "no required checks reported on the '' branch", 1),
        ("", "no required checks reported on the 'x' branch\nno checks reported on the 'y' branch", 1),
        ("", "No Required Checks Reported on the 'x' branch", 1),
        ("[]", NO_REQUIRED, 1),
        (" ", NO_CHECKS, 1),
        ("", NO_REQUIRED, 8),
        ("", NO_REQUIRED, 0),
    ];
    for (out, err, code) in not_it {
        fake.scene(out, err, code);
        let got = runner.run(&checks).await.unwrap();
        assert!(!got.no_checks, "{out:?} {err:?} {code}");
    }
    fake.scene("", NO_REQUIRED, 1);
    let e = runner.run(&GhCall::View(repo(), n())).await.unwrap_err();
    assert_eq!(e.failure, Failure::Error, "only the checks call reads this line");
    assert!(!no_checks_reported("") && no_checks_reported(NO_CHECKS.trim_end()));
}
