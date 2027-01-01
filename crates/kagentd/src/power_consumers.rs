//! Every consumer of the power state honours it (docs/specs/footprint.md section 7.3): one test per row of `power::CONSUMERS`, each
//! calling the function the consumer's own loop calls, on a fake battery and on fake mains. A new consumer without a case here fails
//! `every_consumer_has_a_case`.

use std::sync::{Arc, RwLock};
use std::time::Duration;

use kagent_core::power::{self, Consumer};

use crate::sentinel::scan_gate::Decision;

const BOTH: Decision = Decision { usr: true, home: true };

fn waits(f: impl Fn() -> Duration) -> (Duration, Duration) {
    let on = {
        let _b = power::fake(true);
        f()
    };
    let off = {
        let _m = power::fake(false);
        f()
    };
    (on, off)
}

fn case(c: Consumer) -> bool {
    match c {
        Consumer::Periodic => {
            let (on, off) = waits(crate::watch::sources::periodic_wait);
            // Mains: 30 s (the idle flag is not idle in a test); battery: 4 times, 2 minutes.
            off == Duration::from_secs(30) && on == Duration::from_secs(120)
        }
        Consumer::Quota => {
            let (on, off) = waits(crate::usage::quota::quota_wait);
            off == Duration::from_secs(60) && on == Duration::from_secs(240)
        }
        Consumer::Markets => {
            let (on, off) = waits(crate::markets::run::tick_wait);
            off == Duration::from_secs(30) && on == Duration::from_secs(120)
        }
        Consumer::ScreenWatch => {
            let (on, off) = waits(|| crate::screen_watch::run::look_every(10));
            let capped = {
                let _b = power::fake(true);
                crate::screen_watch::run::look_every(40)
            };
            off == Duration::from_secs(10) && on == Duration::from_secs(20) && capped == Duration::from_secs(60)
        }
        Consumer::Scan => {
            let on = {
                let _b = power::fake(true);
                (crate::sentinel::persistence::gate(BOTH, true), crate::sentinel::persistence::gate(BOTH, false))
            };
            let off = {
                let _m = power::fake(false);
                crate::sentinel::persistence::gate(BOTH, true)
            };
            // On battery the walks wait, but the first baseline is taken (without it every setuid program would read as new).
            on.0 == Decision::default() && on.1 == BOTH && off == BOTH
        }
        Consumer::WeeklyCheck => weekly_check_waits_for_mains(),
        Consumer::Sweep => {
            let on = {
                let _b = power::fake(true);
                (crate::footprint_growth::sweep_postponed(1000, 1000 + 3600), crate::footprint_growth::sweep_postponed(1000, 1000 + crate::footprint_growth::BATTERY_WAIT_SECS))
            };
            let off = {
                let _m = power::fake(false);
                crate::footprint_growth::sweep_postponed(1000, 1000 + 3600)
            };
            on == (true, false) && !off
        }
        Consumer::LocalModels => {
            let (on, off) = waits(|| crate::local_models::LocalModels::idle_limit(Duration::from_secs(600)));
            let keeper = {
                let k = crate::local_models::keeper::Keeper::system(Arc::new(RwLock::new(crate::settings::Settings::defaults())));
                k.set_battery(Arc::new(power::on_battery));
                let ask = |battery: bool| {
                    let _p = power::fake(battery);
                    k.begin("http://127.0.0.1:1", "m", None, true).send
                };
                (ask(true), ask(false))
            };
            on == Duration::from_secs(60) && off == Duration::from_secs(600) && keeper == (Some("30s".into()), Some("600s".into()))
        }
        Consumer::ServerSigns => {
            let (on, off) = waits(crate::seccheck::signs_run::signs_wait);
            off == Duration::from_secs(300) && on == Duration::from_secs(600)
        }
    }
}

fn weekly_check_waits_for_mains() -> bool {
    use crate::health_weekly::{sync_task, WeeklySection};
    use crate::sections::TasksSection;
    use crate::tasks::store::{TaskStore, WEEKLY_HEALTH};
    let run = |battery: bool| {
        let dir = tempfile::tempdir().unwrap();
        let (events, _rx) = tokio::sync::broadcast::channel(8);
        let store = TaskStore::load(dir.path(), events, TasksSection::default());
        sync_task(&store, &WeeklySection { enabled: true, ..Default::default() });
        let slot = store.builtin(WEEKLY_HEALTH).unwrap().next_run.unwrap();
        let now = slot + chrono::Duration::seconds(30);
        let _p = power::fake(battery);
        let claimed = store.claim(now, 1);
        (claimed.len(), store.builtin(WEEKLY_HEALTH).unwrap().next_run.unwrap() - now)
    };
    let (on, off) = (run(true), run(false));
    // Battery: not claimed, the slot moved 30 minutes on. Mains: claimed.
    on == (0, chrono::Duration::minutes(30)) && off.0 == 1
}

#[test]
fn every_consumer_has_a_case_and_honours_the_power_state() {
    let mut failed = Vec::new();
    for (c, what, _) in power::CONSUMERS {
        if !case(c) {
            failed.push(format!("{c:?} ({what})"));
        }
    }
    assert!(failed.is_empty(), "these do not honour the power state: {failed:?}");
    // The list names every variant once (the match in `case` is exhaustive, this checks the table).
    let mut seen: Vec<Consumer> = power::CONSUMERS.iter().map(|c| c.0).collect();
    seen.sort();
    seen.dedup();
    assert_eq!(seen.len(), 9);
}

#[test]
fn the_debug_seam_stands_in_for_the_machine() {
    let _g = crate::seams::test_guard();
    std::env::set_var("KAGENT_FAKE_POWER", "battery");
    let b = crate::power_loop::read();
    std::env::set_var("KAGENT_FAKE_POWER", "mains");
    let m = crate::power_loop::read();
    std::env::remove_var("KAGENT_FAKE_POWER");
    assert!(b.on_battery && !m.on_battery && m.battery_present);
}
