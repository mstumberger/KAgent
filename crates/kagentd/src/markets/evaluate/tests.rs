use super::*;
use crate::markets::measure::tests::{pts, rule};
use crate::markets::rules::Condition;

fn hit(fired: bool) -> Result<Reading, String> {
    Ok(Reading { fired, value: 1.0, text: "r".into() })
}

#[test]
fn the_gate_fires_once_per_episode_waits_for_the_cooldown_and_rearms_on_false() {
    let mut st = RuleState::default();
    let day = 86_400;
    assert!(step(&mut st, &hit(true), 1000, day), "armed and true: fires");
    assert!(!step(&mut st, &hit(true), 1000 + 5 * day, day), "still true, not armed: silent, even after the cooldown");
    assert!(!step(&mut st, &Err("no data".into()), 1000 + 6 * day, day) && !st.armed, "no reading changes nothing");
    assert!(st.note.starts_with("not evaluated: no data"));
    assert!(!step(&mut st, &hit(false), 1000 + 7 * day, day) && st.armed, "false arms it");
    assert!(step(&mut st, &hit(true), 1000 + 7 * day + 60, day), "a new episode, cooldown long over: fires");
    assert_eq!(st.fired, 2);
}

#[test]
fn a_flicker_inside_the_cooldown_does_not_fire_again() {
    let mut st = RuleState::default();
    assert!(step(&mut st, &hit(true), 1000, 3600));
    step(&mut st, &hit(false), 1100, 3600);
    assert!(!step(&mut st, &hit(true), 1200, 3600), "armed again but inside the cooldown");
    assert!(st.armed, "it stays armed and fires when the cooldown is over and the condition holds");
    assert!(step(&mut st, &hit(true), 1000 + 3600, 3600));
    assert_eq!(st.fired, 2);
}

#[test]
fn the_state_is_what_the_readings_say_and_nothing_else() {
    let s = pts(&[100.0, 100.0, 100.0, 80.0]);
    let r = rule(Condition::Fall, 15.0, 3);
    let mut st = RuleState::default();
    assert!(step(&mut st, &measure(&s, &r), 5, 10));
    assert_eq!((st.fired, st.last_fired, st.last_eval), (1, 5, 5));
}
