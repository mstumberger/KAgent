use super::*;

fn f(kinds: &[&str], sources: u32, touches: bool) -> Facts {
    Facts { kinds: kinds.iter().map(|s| s.to_string()).collect(), sources, touches, ..Facts::default() }
}

fn rule_of(f: &Facts) -> (Urgency, String) {
    let d = decide(&default_rules(), f);
    (d.urgency, d.rule)
}

#[test]
fn each_rule_of_the_shipped_table() {
    // A fake clock: the age of an event is the difference of two instants the test chooses.
    let (first, now) = (1_000_000i64, 1_000_000 + 30 * 60);
    let age = ((now - first) / 60) as u32;
    let table: Vec<(Facts, Urgency, &str)> = vec![
        (Facts { age_min: age, ..f(&["opinion"], 3, true) }, Urgency::Drop, "noise"),
        (Facts { age_min: age, ..f(&["prediction", "hack"], 3, true) }, Urgency::Drop, "noise"),
        (Facts { age_min: age, ..f(&["hack"], 2, true) }, Urgency::Now, "severe"),
        (Facts { age_min: age, market_wide: true, ..f(&["exchange_failure"], 2, false) }, Urgency::Now, "severe"),
        (Facts { age_min: age, price: true, ..f(&[], 1, true) }, Urgency::Now, "price-threshold"),
        (Facts { age_min: age, ..f(&["rates"], 1, true) }, Urgency::Soon, "relevant"),
        (Facts { age_min: age, ..f(&["hack"], 1, true) }, Urgency::Soon, "severe-single"),
        (Facts { age_min: age, follow_up: true, ..f(&["rates"], 1, true) }, Urgency::Digest, "other"),
        (Facts { age_min: age, ..f(&["earnings"], 1, false) }, Urgency::Digest, "other"),
    ];
    for (facts, urgency, rule) in table {
        assert_eq!(rule_of(&facts), (urgency, rule.to_string()), "{facts:?}");
    }
}

#[test]
fn an_old_event_never_wakes_the_owner_and_a_stale_price_move_neither() {
    let old = Facts { age_min: 181, ..f(&["hack"], 3, true) };
    assert_eq!(rule_of(&old).0, Urgency::Soon, "old news of a severe type is soon at most");
    let stale = Facts { age_min: 61, price: true, ..f(&[], 1, true) };
    assert_ne!(rule_of(&stale).0, Urgency::Now);
}

#[test]
fn a_models_opinion_alone_never_makes_now() {
    // The model said "hack" with full confidence: one source, no watchlist, no price: not now.
    for facts in [f(&["hack"], 1, true), f(&["hack"], 2, false), f(&["exchange_failure"], 1, false), f(&[], 5, true)] {
        assert_ne!(rule_of(&facts).0, Urgency::Now, "{facts:?}");
    }
    // A table that tries to make now from nothing is refused.
    let bad = vec![UrgencyRule { urgency: Urgency::Now, ..rule("always", Urgency::Now, "") }];
    assert!(validate(&bad).unwrap_err().contains("never makes"));
    let one_source = vec![UrgencyRule { types: vec!["hack".into()], min_sources: 1, ..rule("one", Urgency::Now, "") }];
    assert!(validate(&one_source).is_err());
    let mixed = vec![UrgencyRule { types: vec!["hack".into(), "rates".into()], min_sources: 2, ..rule("mixed", Urgency::Now, "") }];
    assert!(validate(&mixed).is_err(), "a mild type cannot make now");
    assert!(validate(&default_rules()).is_ok());
}

#[test]
fn the_owner_can_edit_the_table() {
    let mut rules = default_rules();
    rules.retain(|r| r.id != "severe-single");
    assert_eq!(decide(&rules, &Facts { age_min: 5, ..f(&["hack"], 1, true) }).rule, "relevant");
    rules.insert(0, UrgencyRule { types: vec!["earnings".into()], touches: true, ..rule("earn", Urgency::Soon, "earnings of my stocks") });
    assert_eq!(decide(&rules, &f(&["earnings"], 1, true)).rule, "earn");
    assert_eq!(decide(&[], &f(&["rates"], 1, true)).urgency, Urgency::Digest, "no rule: the summaries");
    let dup = vec![rule("a", Urgency::Soon, ""), rule("a", Urgency::Digest, "")];
    assert!(validate(&dup).is_err());
    assert!(validate(&[UrgencyRule { types: vec!["nonsense".into()], ..rule("t", Urgency::Soon, "") }]).is_err());
}

#[test]
fn the_why_names_the_rule_and_the_sources() {
    let d = decide(&default_rules(), &Facts { age_min: 5, ..f(&["bankruptcy"], 2, true) });
    assert!(d.why.contains("severe") && d.why.contains("2 sources"), "{}", d.why);
}

#[test]
fn a_note_with_a_forbidden_word_is_refused() {
    let bad = vec![UrgencyRule { note: "it will go up".into(), ..rule("n", Urgency::Soon, "") }];
    assert!(validate(&bad).unwrap_err().contains("a word KAgent does not use"));
}
