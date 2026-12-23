use super::*;

/// A moment of the tests: `Instant` has no zero of its own, so every moment is the start plus some seconds.
static START: std::sync::LazyLock<Instant> = std::sync::LazyLock::new(Instant::now);
fn at(secs: u64) -> Instant {
    *START + Duration::from_secs(secs)
}

fn w(id: &str, ruled: bool) -> Waiting {
    Waiting { id: id.into(), source: Source::Subagent, minutes: 15, ruled }
}

#[test]
fn the_line_names_a_kind_the_time_and_a_short_id_only() {
    assert_eq!(
        line(Source::OutsideAgent, 15, "0123456789abcdef"),
        "A card from an outside agent has waited over 15 min for your answer (id 01234567). Answer it in KAgent; nothing happens until you do."
    );
    for (source, phrase) in [(Source::Subagent, "a subagent"), (Source::Worker, "a worker"), (Source::Task, "a scheduled task"), (Source::Conversation, "a conversation")] {
        assert!(line(source, 1, "x").contains(&format!("from {phrase} has")));
    }
}

#[test]
fn a_burst_is_three_messages_and_one_more_line() {
    let batch: Vec<Waiting> = (0..6).map(|n| w(&format!("id{n}"), false)).collect();
    let out = compose(&batch, 0, 10);
    assert_eq!(out.len(), 4, "{out:?}");
    assert_eq!(out[3], "and 3 more cards wait for you in KAgent.");
    assert_eq!(compose(&batch[..4], 0, 10)[3], "and 1 more card waits for you in KAgent.");
    assert_eq!(compose(&batch[..3], 0, 10).len(), 3, "no more line when all fit");
    let mixed = [w("a", true), w("b", true), w("c", false), w("d", false), w("e", false)];
    let out = compose(&mixed, 0, 10);
    assert_eq!(out[0], super::super::agent::CARD_IN_WINDOW, "all ruled cards are one sentence");
    assert_eq!(out.len(), 4, "{out:?}");
    assert!(out[1].contains("id c") && out[2].contains("id d"), "{out:?}");
    assert_eq!(out[3], "and 1 more card waits for you in KAgent.");
}

#[test]
fn a_card_is_told_once_also_after_a_restart_and_the_list_is_bounded_and_private() {
    let dir = tempfile::tempdir().unwrap();
    let first = Unanswered::load(dir.path());
    assert_eq!(first.submit(w("r1", false), at(0)), Submit::Queued { gather: true, wait: GATHER });
    assert_eq!(first.submit(w("r2", false), at(0)), Submit::Queued { gather: false, wait: GATHER }, "one gathering at a time");
    assert_eq!(first.submit(w("r1", false), at(0)), Submit::Duplicate);
    assert!(matches!(first.take(at(0)), Take::Send(v) if v.len() == 2));
    let again = Unanswered::load(dir.path());
    assert_eq!(again.submit(w("r1", false), at(0)), Submit::Duplicate, "a restart does not tell it again");
    use std::os::unix::fs::PermissionsExt;
    assert_eq!(std::fs::metadata(dir.path().join("telegram-unanswered.json")).unwrap().permissions().mode() & 0o777, 0o600);
    for n in 0..KEPT + 20 {
        again.submit(w(&format!("n{n}"), false), at(0));
    }
    let raw: Saved = serde_json::from_slice(&std::fs::read(dir.path().join("telegram-unanswered.json")).unwrap()).unwrap();
    assert_eq!(raw.told.len(), KEPT);
    assert_eq!(raw.told.last().unwrap(), &format!("n{}", KEPT + 19));
}

fn burst(n: usize) -> Vec<Waiting> {
    (0..n).map(|i| w(&format!("id{i}"), false)).collect()
}

#[test]
fn the_budget_cuts_a_gathering_to_a_closing_line_that_counts_every_card_without_a_line() {
    let b = burst(6);
    assert_eq!(compose(&b, 0, 4).len(), 4);
    let two = compose(&b, 0, 2);
    assert_eq!(two.len(), 2, "{two:?}");
    assert!(two[0].starts_with("A card from a subagent"), "{two:?}");
    assert_eq!(two[1], "and 5 more cards wait for you in KAgent.");
    assert_eq!(compose(&b, 0, 1), ["6 cards wait for you in KAgent."]);
    assert_eq!(compose(&b[..1], 0, 1).len(), 1, "one card fits one message");
    assert_eq!(compose(&b[..3], 4, 10)[3], "and 4 more cards wait for you in KAgent.", "cards that were only counted are in the count");
    let mixed = [w("a", true), w("b", false), w("c", false)];
    assert_eq!(compose(&mixed, 0, 1), ["3 cards wait for you in KAgent."]);
}

#[test]
fn a_card_every_three_seconds_for_an_hour_sends_at_most_six_messages_five_minutes_apart_and_loses_no_count() {
    let u = Unanswered::default();
    let (mut messages, mut ends, mut submitted): (Vec<String>, Option<u64>, usize) = (Vec::new(), None, 0);
    let mut taken_at: Vec<u64> = Vec::new();
    for t in (0..3600u64).step_by(3) {
        if ends.is_some_and(|end| t >= end) {
            match u.take(at(t)) {
                Take::Send(texts) => {
                    taken_at.push(t);
                    messages.extend(texts);
                    ends = None;
                }
                Take::Wait(d) => ends = Some(t + d.as_secs()),
            }
        }
        submitted += 1;
        if let Submit::Queued { gather: true, wait } = u.submit(w(&format!("c{submitted}"), false), at(t)) {
            ends = Some(t + wait.as_secs());
        }
    }
    assert!(messages.len() <= MAX_PER_HOUR, "{messages:?}");
    assert!(taken_at.windows(2).all(|p| p[1] - p[0] >= MIN_BETWEEN.as_secs()), "{taken_at:?}");
    assert!(messages.last().unwrap().starts_with("and "), "the rest is counted: {messages:?}");
    let counted: usize = messages.iter().map(|m| if m.starts_with("A card from ") { 1 } else { m.trim_start_matches("and ").split(' ').next().unwrap().parse().unwrap() }).sum();
    let held = { let s = u.state.lock().unwrap(); s.queue.len() + s.extra };
    assert_eq!(counted + held, submitted, "every card is in a line, in a count or still held: {messages:?}");
}

#[test]
fn a_full_hour_budget_waits_until_the_oldest_message_is_an_hour_old_and_drops_nothing() {
    let u = Unanswered::default();
    for round in 0..2u64 {
        for i in 0..4 {
            u.submit(w(&format!("r{round}-{i}"), false), at(round * 301));
        }
        let Take::Send(texts) = u.take(at(round * 301 + 20)) else { panic!() };
        assert_eq!(texts.len(), if round == 0 { 4 } else { 2 }, "{texts:?}");
        if round == 1 {
            assert_eq!(texts[1], "and 3 more cards wait for you in KAgent.");
        }
    }
    // The budget is used: the next cards are only held, and the wait ends when the first message is an hour old.
    for i in 0..40 {
        u.submit(w(&format!("late{i}"), false), at(700 + i));
    }
    let Take::Wait(d) = u.take(at(740)) else { panic!("the budget is used") };
    assert_eq!(d, Duration::from_secs(3600 - 740 + 20));
    let Take::Send(texts) = u.take(at(3620)) else { panic!("the first four are an hour old") };
    assert_eq!(texts.len(), 4, "{texts:?}");
    assert_eq!(texts[3], "and 37 more cards wait for you in KAgent.", "16 held plus 24 only counted, minus 3 lines: {texts:?}");
}

#[test]
fn the_second_gathering_starts_no_earlier_than_five_minutes_after_the_first() {
    let u = Unanswered::default();
    assert_eq!(u.submit(w("a", false), at(0)), Submit::Queued { gather: true, wait: GATHER });
    u.take(at(20));
    assert_eq!(u.submit(w("b", false), at(30)), Submit::Queued { gather: true, wait: Duration::from_secs(290) });
    assert_eq!(u.submit(w("c", false), at(400)), Submit::Queued { gather: false, wait: GATHER }, "one gathering at a time");
}

#[test]
fn a_damaged_file_is_set_aside_and_not_overwritten() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("telegram-unanswered.json");
    std::fs::write(&file, b"{ \"told\": [ not json").unwrap();
    let u = Unanswered::load(dir.path());
    assert!(!file.exists(), "moved away");
    let aside: Vec<_> = std::fs::read_dir(dir.path()).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().to_string()).collect();
    assert!(aside.iter().any(|n| n.starts_with("telegram-unanswered.json.damaged-")), "{aside:?}");
    assert!(matches!(u.submit(w("x", false), at(0)), Submit::Queued { .. }));
    let saved: Saved = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    assert_eq!(saved.told, ["x"]);
}
