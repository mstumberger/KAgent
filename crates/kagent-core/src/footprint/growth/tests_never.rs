//! What the sweep never trims (docs/specs/footprint.md section 7.2): the owner's content survives every cap at its smallest.

use super::tests::{put, NOW};
use super::*;

#[test]
fn the_owners_content_survives_a_sweep_with_every_cap_at_its_smallest() {
    let d = tempfile::tempdir().unwrap();
    let old = 3000 * DAY;
    let big = 3 * MB as usize;
    let keep = [
        "sessions/s1.jsonl", "sessions/s1.meta.json", "sessions/s1.artifacts/made.png", "sessions/s1.artifacts/a.json", "sessions/s1.images/a.json",
        "changes/chg_1.json", "changes/chg_1.bak", "audit.jsonl", "audit.20260101T000000Z.jsonl", "alerts.json", "tasks.json", "scorecard.jsonl", "tickets/T-1.json",
        "tracker.sqlite", "usage.sqlite", "markets.sqlite", "net.sqlite", "memory-vectors.json", "calendar-state.json", "window.json", "last-kernel", "heartbeat",
        "models/m.gguf", "browser-profile/Default/Cookies", "browser-profile/Default/Cache/data_0", "sentinel/baseline.json", "sentinel/honeytokens.json",
        "app-profile/Default/Cookies", "window-profile/localstorage/x.localstorage", "window-profile/Cache/data_0", "window-profile/WebKitCache/a", "app-profile/Local State", "reader-profile/Default/Preferences", "worktrees/w/file",
    ];
    for k in keep {
        put(&d.path().join(k), if k.ends_with(".gguf") || k.contains("Cache") { big } else { 50 }, old);
    }
    let tightest = Caps { screenshot_days: 1, image_days: 1, task_out_days: 1, logs_max_mb: 5, cache_max_mb: 10, prompt_cache_max_mb: 256 };
    let r = sweep(d.path(), &tightest, NOW);
    for k in keep {
        assert!(d.path().join(k).exists(), "{k} was removed: {r:?}");
    }
    assert!(r.errors.is_empty(), "{r:?}");
    assert!(r.trimmed.is_empty(), "{r:?}");
}
