use super::*;

fn small() -> Rules {
    Rules { slow_after: 3, lock_after: 5, window: Duration::from_secs(60), slow_delay: Duration::from_millis(500), first_lock: Duration::from_secs(60), max_lock: Duration::from_secs(300), forget_after: Duration::from_secs(3600), max_counts: 4 }
}

fn strikes(f: &Flood, key: &str, n: usize, at: Instant) -> Vec<Option<Locked>> {
    (0..n).map(|_| f.strike(key, "claude-code", at)).collect()
}

#[test]
fn strikes_slow_then_lock_and_a_lock_ends_by_itself() {
    let f = Flood::with(small());
    let t = Instant::now();
    assert_eq!(f.verdict("a_1", t), Verdict::Go, "an unknown count goes");
    assert!(strikes(&f, "a_1", 2, t).iter().all(Option::is_none));
    assert_eq!(f.verdict("a_1", t), Verdict::Go);
    f.strike("a_1", "claude-code", t);
    assert_eq!(f.verdict("a_1", t), Verdict::Slow(Duration::from_millis(500)), "three strikes slow");
    f.strike("a_1", "claude-code", t);
    let lock = f.strike("a_1", "claude-code", t).expect("the fifth strike locks");
    assert_eq!(lock, Locked { key: "a_1".into(), name: "claude-code".into(), secs: 60, level: 1, tell: true });
    assert_eq!(f.verdict("a_1", t + Duration::from_secs(1)), Verdict::Locked(59));
    assert!(f.strike("a_1", "claude-code", t).is_none(), "a strike while locked counts nothing");
    assert_eq!(f.verdict("b_2", t), Verdict::Go, "another token is not touched");
    assert_eq!(f.verdict("a_1", t + Duration::from_secs(60)), Verdict::Go, "the lock ends, and the strikes started again from zero");
}

#[test]
fn strikes_older_than_the_window_are_forgotten() {
    let f = Flood::with(small());
    let t = Instant::now();
    strikes(&f, "a_1", 4, t);
    assert!(f.strike("a_1", "x", t + Duration::from_secs(61)).is_none(), "the old four are gone, this is the first");
    assert_eq!(f.verdict("a_1", t + Duration::from_secs(61)), Verdict::Go);
}

#[test]
fn each_lock_is_longer_up_to_the_most_and_the_owner_is_told_once() {
    let f = Flood::with(small());
    let mut t = Instant::now();
    let mut seen = Vec::new();
    for _ in 0..5 {
        let lock = strikes(&f, "a_1", 5, t).pop().unwrap().expect("locked");
        seen.push((lock.secs, lock.tell));
        t += Duration::from_secs(lock.secs);
    }
    assert_eq!(seen, [(60, true), (120, false), (240, false), (300, false), (300, false)]);
    assert_eq!(f.locks(t - Duration::from_secs(1))[0].level, 5);
}

#[test]
fn an_hour_without_a_lock_starts_again_and_tells_again() {
    let f = Flood::with(small());
    let t = Instant::now();
    strikes(&f, "a_1", 5, t);
    strikes(&f, "a_1", 5, t + Duration::from_secs(60));
    let later = t + Duration::from_secs(60 + 3600);
    let lock = strikes(&f, "a_1", 5, later).pop().unwrap().unwrap();
    assert_eq!((lock.secs, lock.level, lock.tell), (60, 1, true));
}

#[test]
fn the_owner_unlocks_a_count_and_is_told_again_next_time() {
    let f = Flood::with(small());
    let t = Instant::now();
    assert!(!f.unlock("a_1", t), "nothing to unlock");
    strikes(&f, "a_1", 5, t);
    assert_eq!(f.locks(t).len(), 1);
    assert!(f.unlock("a_1", t));
    assert_eq!(f.verdict("a_1", t), Verdict::Go);
    assert!(f.locks(t).is_empty());
    let lock = strikes(&f, "a_1", 5, t).pop().unwrap().unwrap();
    assert_eq!((lock.secs, lock.tell), (60, true), "a fresh start after the unlock");
}

#[test]
fn wrong_tokens_share_one_count_and_the_list_names_it() {
    let f = Flood::with(small());
    let t = Instant::now();
    strikes(&f, WRONG, 5, t);
    strikes(&f, "a_1", 5, t);
    let locks = f.locks(t);
    assert_eq!(locks.iter().map(|l| (l.token_id.as_str(), l.reason)).collect::<Vec<_>>(), [("wrong", "wrong"), ("a_1", "limits")]);
    assert!(locks[0].until > chrono::Utc::now() + chrono::Duration::seconds(50));
}

#[test]
fn the_counts_are_bounded_and_a_locked_one_and_the_wrong_one_stay() {
    let f = Flood::with(small());
    let t = Instant::now();
    strikes(&f, "locked", 5, t);
    strikes(&f, WRONG, 1, t);
    for i in 0..100 {
        f.strike(&format!("t{i}"), "x", t + Duration::from_millis(i));
    }
    assert_eq!(f.counts(), 4 + 1, "four counts of tokens and the wrong one");
    assert_eq!(f.verdict("locked", t), Verdict::Locked(60), "a locked count is not dropped for a quiet one");
    assert_eq!(f.verdict("t99", t), Verdict::Go);
    // The strikes kept for one count are bounded too: a lock clears them.
    for _ in 0..1000 {
        f.strike("t99", "x", t + Duration::from_secs(1000));
    }
    assert!(f.inner.lock().unwrap().counts.values().all(|c| c.strikes.len() < 5));
}

#[test]
fn a_revoked_token_is_forgotten() {
    let f = Flood::with(small());
    let t = Instant::now();
    strikes(&f, "a_1", 5, t);
    f.forget("a_1");
    assert_eq!(f.verdict("a_1", t), Verdict::Go);
}
