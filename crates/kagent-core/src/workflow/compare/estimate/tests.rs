//! The estimate of a comparison (workflows.md section 22.11): means of recorded rows at the owner's price, and "unknown" with its reason.

use super::*;

fn def() -> Definition {
    let text = include_str!("../../../../../../workflows/implement-review.yaml");
    Definition::parse(text, "implement-review", &|_, _| true).unwrap()
}

fn row(role: &str, worker: &str, model: &str, tokens: Option<(u64, u64)>) -> Row {
    Row { role: role.into(), worker: worker.into(), model: model.into(), input_tokens: tokens.map(|t| t.0), output_tokens: tokens.map(|t| t.1), ..Default::default() }
}

fn spec(profile: &str, model: Option<&str>) -> WorkerSpec {
    WorkerSpec { kind: Kind::Subagent, profile: profile.into(), model: model.map(Into::into) }
}

/// A price: 3 and 15 units per million tokens in USD (made up for the test).
fn billing(model: &str) -> Billing {
    match model {
        "cloud::big" => Billing::Priced { input: 3_000_000, output: 15_000_000, currency: "USD".into() },
        "cloud::eur" => Billing::Priced { input: 1_000_000, output: 1_000_000, currency: "EUR".into() },
        "local::small" => Billing::Free,
        other => Billing::Unknown(format!("no price is set for {other}")),
    }
}

fn model_of(w: &WorkerSpec) -> Result<String, String> {
    if w.profile == "reviewer" {
        return Ok("local::small".into());
    }
    w.model.clone().ok_or_else(|| format!("{} follows the chat model", w.profile))
}

fn reviewer() -> (String, String) {
    let d = def();
    let step = d.step(Role::Reviewer).unwrap();
    (worker_word(step.worker.as_ref().unwrap()), String::new())
}

#[test]
fn a_known_price_and_recorded_runs_give_a_number_from_the_mean() {
    let (rw, rm) = reviewer();
    let mut rows = vec![row("implementer", "subagent:general", "cloud::big", Some((100_000, 10_000))), row("implementer", "subagent:general", "cloud::big", Some((300_000, 30_000)))];
    rows.push(row("reviewer", &rw, &rm, Some((50_000, 2_000))));
    let local = |_: &str| Billing::Free;
    let workers = [spec("general", Some("cloud::big")), spec("general", Some("local::small"))];
    let e = estimate(&def(), &workers, &rows, &model_of, &|m| if m == "cloud::big" { billing(m) } else { local(m) });
    let first = &e.candidates[0];
    // Mean 200k in and 20k out: 200000*3 + 20000*15 = 900000 micro-units of a million: 0.9 units = 900_000 micro.
    assert_eq!(first.parts[0].runs, 2);
    assert_eq!((first.parts[0].input_tokens, first.parts[0].output_tokens), (Some(200_000), Some(20_000)));
    assert_eq!(first.parts[0].cost, Amount::Known { micro: 900_000, currency: "USD".into() });
    assert!(first.parts[0].few, "two runs are fewer than the scorecard calls enough");
    // The second worker has no recorded run: unknown, with the reason, and so is its total and the sum of both.
    assert!(matches!(&e.candidates[1].parts[0].cost, Amount::Unknown { reason } if reason.contains("no recorded run")), "{:?}", e.candidates[1]);
    assert!(matches!(e.candidates[1].total, Amount::Unknown { .. }));
    assert!(matches!(e.total, Amount::Unknown { .. }), "an unknown part makes the whole unknown, never a partial sum");
}

#[test]
fn a_missing_price_is_unknown_and_never_zero_while_a_local_model_is_free() {
    let (rw, rm) = reviewer();
    let rows = vec![row("implementer", "subagent:a", "nowhere::x", Some((10, 10))), row("implementer", "subagent:b", "local::small", Some((10, 10))), row("reviewer", &rw, &rm, Some((10, 10)))];
    let e = estimate(&def(), &[spec("a", Some("nowhere::x")), spec("b", Some("local::small"))], &rows, &model_of, &|m| if m == "local::small" || m == rm { Billing::Free } else { billing(m) });
    assert_eq!(e.candidates[0].parts[0].cost, Amount::Unknown { reason: "no price is set for nowhere::x".into() });
    assert_eq!(e.candidates[0].total, Amount::Unknown { reason: "no price is set for nowhere::x".into() });
    assert_eq!(e.candidates[1].parts[0].cost, Amount::Free);
    assert_eq!(e.candidates[1].total, Amount::Free);
}

#[test]
fn rows_that_are_not_the_workers_or_do_not_know_their_tokens_are_not_used() {
    let mut backfilled = row("implementer", "subagent:general", "cloud::big", Some((9_000_000, 9_000_000)));
    backfilled.unknown = vec!["inputTokens".into()];
    let rows = vec![
        row("implementer", "subagent:general", "cloud::big", Some((1_000, 100))),
        backfilled,
        row("implementer", "subagent:general", "cloud::big", None),
        row("implementer", "subagent:other", "cloud::big", Some((7_000_000, 7_000_000))),
        row("implementer", "subagent:general", "cloud::other", Some((7_000_000, 7_000_000))),
        row("reviewer", "subagent:general", "cloud::big", Some((7_000_000, 7_000_000))),
    ];
    let (runs, i, o) = mean(&rows, Role::Implementer, &WorkerRef { kind: Kind::Subagent, profile: "general".into() }, "cloud::big", false);
    assert_eq!((runs, i, o), (1, Some(1_000), Some(100)));
    // A row of "the profile's own model" counts only for a worker that names no model.
    let own = vec![row("implementer", "subagent:general", "", Some((5, 5)))];
    let w = WorkerRef { kind: Kind::Subagent, profile: "general".into() };
    assert_eq!(mean(&own, Role::Implementer, &w, "cloud::big", true).0, 1);
    assert_eq!(mean(&own, Role::Implementer, &w, "cloud::big", false).0, 0);
}

#[test]
fn a_coder_a_profile_without_a_model_and_two_currencies_are_unknown_with_their_reasons() {
    let (rw, rm) = reviewer();
    let rows = vec![row("implementer", "subagent:a", "cloud::big", Some((1, 1))), row("implementer", "subagent:b", "cloud::eur", Some((1_000_000, 0))), row("reviewer", &rw, &rm, Some((1, 1)))];
    let workers = [WorkerSpec { kind: Kind::Coder, profile: "claude".into(), model: None }, spec("c", None)];
    let e = estimate(&def(), &workers, &rows, &model_of, &billing);
    assert!(matches!(&e.candidates[0].parts[0].cost, Amount::Unknown { reason } if reason.contains("outside KAgent")));
    assert!(matches!(&e.candidates[1].parts[0].cost, Amount::Unknown { reason } if reason.contains("follows the chat model")));
    let usd = Amount::Known { micro: 5, currency: "USD".into() };
    let eur = Amount::Known { micro: 7, currency: "EUR".into() };
    assert!(matches!(sum(&[&usd, &eur]), Amount::Unknown { reason } if reason.contains("no currency is converted")));
    assert_eq!(sum(&[&usd, &Amount::Free, &usd]), Amount::Known { micro: 10, currency: "USD".into() });
    assert_eq!(sum(&[&Amount::Free]), Amount::Free);
}
