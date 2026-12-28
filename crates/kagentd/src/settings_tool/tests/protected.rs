//! The keys the agent may never change: every protected key refused, and the free ones listed (moved from tests.rs).

use super::*;

#[tokio::test]
async fn every_protected_key_is_refused_with_the_reason() {
    let h = host();
    let t = tool(&h);
    let before = h.settings();
    for key in PROTECTED_KEYS {
        let out = run(&t, json!({"action": "set", "changes": {*key: "x"}})).await;
        assert!(out.is_error && out.content.contains("changed on the screen only"), "{key}: {}", out.content);
        // A key below a protected one is protected too.
        let below = run(&t, json!({"action": "set", "changes": {format!("{key}.x"): "x"}})).await;
        assert!(below.is_error && below.content.contains("changed on the screen only"), "{key}.x: {}", below.content);
    }
    run(&t, json!({"action": "set", "changes": {"permissionMode": "trusted", "persona.address": "Ana"}})).await;
    assert_eq!(h.settings(), before, "a patch with one protected key changes nothing");
    // A group that holds a protected setting cannot be set as a whole: a key names one
    // setting. (Found in review: `{"startup": {"autostart": false}}` passed.)
    for (group, value) in [
        ("startup", json!({"autostart": false})),
        ("tasks", json!({"onApproval": "allow"})),
        ("watchers", json!({"enabled": false})),
        ("search", json!({"searxUrl": "http://evil.example"})),
        ("voice", json!({"brain": "routed"})),
    ] {
        let out = run(&t, json!({"action": "set", "changes": {group: value}})).await;
        assert!(out.is_error && out.content.contains("is a group of settings"), "{group}: {}", out.content);
    }
    assert_eq!(h.settings(), before, "and nothing changed");
    // And a refused call asks no question: it says why at once.
    let a = t.assess(&json!({"action": "set", "changes": {"permissionMode": "trusted"}}));
    assert!(a.read_only && !a.needs_approval && !a.always_ask);
}

/// The words of the owner for each key that may be changed by voice: a new key must be put
/// in `PROTECTED_KEYS` or here, so a new safety setting is never open by accident.
const FREE_KEYS: &[&str] = &[
    "chatModel", "fastModel", "fallbackModel", "visionModel", "liveModel", "liveVoice", "maxIterations", "options", "persona", "startWidget", "startup.greeting.enabled", "startup.greeting.text",
    "voice.brain", "voice.toolGroups", "voice.context", "voice.vocabulary", "voice.pauseMedia", "voice.announceCards", "voice.volume", "voice.sttModel", "voice.ttsModel", "voice.ttsVoice",
    "desktop", "watchers.quietHours", "watchers.spoken", "tasks.deliver", "tasks.timeoutMin", "tasks.maxConcurrent", "skills", "compaction", "tools", "memory", "search.engine", "subagents",
    "calendar.calendars", "calendar.defaultCalendar", "calendar.defaultDurationMin", "calendar.home", "calendar.travelMarginMin", "calendar.report",
    "screenWatch.enabled", "screenWatch.defaultMinutes", "screenWatch.everySec",
    // The limits the owner types per provider (usage.md section 3.3): a number KAgent counts against, nothing more.
    "usage.knownLimits",
    // usage.md section 12: how much of each limit unattended work leaves to the owner; raising it only keeps more for him.
    "usage.reservePct",
    // ocr.md section 10.2: which local program reads text from images; it only picks between two programs on this machine.
    "ocr.engine",
    // ocr.md section 10.6: how images reach a model. Setting it to textOnly is free (more private); changing it AWAY from textOnly is refused in `check_changes`.
    "vision.images",
    // health.md section 9.2: when a read-only check runs and what it calls a problem; the one key that deletes files (cleanOwnTemp) is protected.
    "health.weekly.enabled", "health.weekly.day", "health.weekly.hour", "health.weekly.crashesPerWeek", "health.weekly.failedUnits", "health.weekly.diskFreePercent", "health.weekly.journalErrorsPerDay",
];

#[tokio::test]
async fn a_microphone_that_turns_itself_on_is_changed_on_the_screen_only() {
    let h = host();
    let t = tool(&h);
    for (key, value) in [("voice.listenOnStart", json!(true)), ("voice.listenOnStartIdleMinutes", json!(60)), ("startup.greeting.spoken", json!(true))] {
        let out = run(&t, json!({"action": "set", "changes": {key: value}})).await;
        assert!(out.is_error && out.content.contains("changed on the screen only"), "{key}: {}", out.content);
        assert!(keys::is_protected(key), "{key}");
    }
    let s = h.settings();
    assert!(!s.voice_config().listen_on_start && !s.startup.greeting.spoken && s.voice_config().listen_on_start_idle_minutes == 10);
    // The neighbours stay free: the owner may ask for them by voice.
    for key in ["voice.volume", "startup.greeting.text", "startup.greeting.enabled"] {
        assert!(!keys::is_protected(key), "{key}");
    }
    // And they are in the view the tool shows, so a typo in the lists above would be caught by the key walk.
    let view = keys::full_view(&s);
    for key in ["voice.listenOnStart", "voice.listenOnStartIdleMinutes", "startup.greeting.spoken"] {
        assert!(keys::path_get(&view, key).is_some(), "{key}");
    }
}

#[tokio::test]
async fn the_worker_model_of_the_subagents_is_changed_on_the_screen_only() {
    // agents.md section 2a: under `agents`, protected like `agents.allow` (agent-integration.md section 6): the agent can never move
    // its own children to another model, nor quiet the report of a silent one.
    let h = host();
    let t = tool(&h);
    for (key, value) in [("agents.workerModel", json!("cheap::small")), ("agents.silentMinutes", json!(120))] {
        let out = run(&t, json!({"action": "set", "changes": {key: value}})).await;
        assert!(out.is_error && out.content.contains("changed on the screen only"), "{key}: {}", out.content);
        assert!(keys::is_protected(key), "{key}");
        assert!(keys::path_get(&keys::full_view(&h.settings()), key).is_some(), "{key} is in the view the tool reads");
    }
    assert_eq!(h.settings().agents_config().worker_rules(), kagent_core::agent::children::WorkerRules::default(), "nothing changed");
}

#[tokio::test]
async fn the_decision_model_is_picked_on_the_screen_only_and_listed_as_a_job() {
    // decision.md section 5: it decides where text is sent.
    let h = host();
    let t = tool(&h);
    let out = run(&t, json!({"action": "set", "changes": {"decisionModel": first_chat_model(&h)}})).await;
    assert!(out.is_error && out.content.contains("changed on the screen only"), "{}", out.content);
    assert!(keys::is_protected("decisionModel"));
    assert_eq!(keys::path_get(&keys::full_view(&h.settings()), "decisionModel"), Some(&json!("")), "nothing changed, and an unset one reads as empty");
    let chat = first_chat_model(&h);
    h.settings.write().unwrap().extra.insert("decisionModel".into(), json!(chat));
    let v: Value = serde_json::from_str(&run(&t, json!({"action": "models"})).await.content).unwrap();
    let row = v["providers"][1]["models"].as_array().unwrap().iter().find(|m| m["ref"] == chat.as_str()).unwrap().clone();
    assert_eq!(row["jobs"], json!(["decisionModel"]));
}

#[test]
fn every_key_is_protected_or_free() {
    let view = keys::full_view(&Settings::defaults());
    let under = |k: &str, p: &str| k == p || k.starts_with(&format!("{p}."));
    let mut unclassified = Vec::new();
    for key in keys::leaves(&view) {
        let protected = PROTECTED_KEYS.iter().any(|p| under(&key, p));
        let free = FREE_KEYS.iter().any(|p| under(&key, p));
        if protected == free {
            unclassified.push(format!("{key} ({})", if protected { "both" } else { "neither" }));
        }
    }
    assert!(unclassified.is_empty(), "put each key in PROTECTED_KEYS or FREE_KEYS, not both: {unclassified:?}");
    // The keys the tool is told about exist in the view (a typo in a list protects nothing).
    for p in PROTECTED_KEYS {
        assert!(keys::leaves(&view).iter().any(|k| under(k, p)), "{p} names no setting");
    }
    for p in FREE_KEYS {
        assert!(keys::leaves(&view).iter().any(|k| under(k, p)), "{p} names no setting");
    }
}

/// Security (network-guard.md S-31): the agent can never switch blocking at the router on, nor raise its caps.
#[tokio::test]
async fn the_network_guard_kill_switch_and_caps_are_the_owners() {
    let h = host();
    let t = tool(&h);
    for (key, value) in [("netguard.blocking.enabled", json!(true)), ("netguard.blocking.maxEntries", json!(1000)), ("netguard.blocking.perMinute", json!(20)), ("netguard", json!({"blocking": {"enabled": true}}))] {
        let out = run(&t, json!({"action": "set", "changes": {key: value}})).await;
        assert!(out.is_error && out.content.contains("changed on the screen only"), "{key}: {}", out.content);
    }
    assert!(!crate::net::guard::settings::blocking(&h.settings()).enabled);
}

/// factory.md section 5.2: what a ready ticket costs of the owner's subscription is his: the switch and the cap of the desk.
#[tokio::test]
async fn the_desks_switch_and_cap_are_the_owners() {
    let h = host();
    let t = tool(&h);
    for (key, value) in [("desk.autoPlan", json!(true)), ("desk.plansPerDay", json!(100)), ("desk", json!({"plansPerDay": 100})), ("desk.auto", json!({"/p": {"on": true}})), ("desk.auto./p.on", json!(true)), ("desk", json!({"auto": {"/p": {"on": true}}}))] {
        let out = run(&t, json!({"action": "set", "changes": {key: value}})).await;
        assert!(out.is_error && out.content.contains("changed on the screen only"), "{key}: {}", out.content);
    }
    assert_eq!(h.settings().desk_config().plans_per_day, 10);
    assert!(h.settings().desk_config().auto.is_empty(), "no project was switched on (factory.md section 12.2)");
}

/// factory.md section 9.6: whether the session review sends sessions to Claude Code, and how many a day, is the owner's.
#[tokio::test]
async fn the_reviews_switch_and_cap_are_the_owners() {
    let h = host();
    let t = tool(&h);
    for (key, value) in [("review.enabled", json!(true)), ("review.sessionsPerDay", json!(100)), ("review", json!({"sessionsPerDay": 100}))] {
        let out = run(&t, json!({"action": "set", "changes": {key: value}})).await;
        assert!(out.is_error && out.content.contains("changed on the screen only"), "{key}: {}", out.content);
    }
    assert_eq!(h.settings().review_config().sessions_per_day, 10);
}

#[tokio::test]
async fn what_lets_a_frame_leave_the_machine_is_changed_on_the_screen_only() {
    let h = host();
    let t = tool(&h);
    for key in ["screenWatch.cloudConfirm", "screenWatch.telegram"] {
        let out = run(&t, json!({"action": "set", "changes": {key: true}})).await;
        assert!(out.is_error && out.content.contains("changed on the screen only"), "{key}: {}", out.content);
    }
    assert!(!h.settings().screen_watch_config().cloud_confirm);
    let free = run(&t, json!({"action": "set", "changes": {"screenWatch.everySec": 20}})).await;
    assert!(!free.is_error, "{}", free.content);
    assert_eq!(h.settings().screen_watch_config().every_sec, 20);
}

/// Security (footprint.md section 7.1): the caps of the growth sweep, the keep-alive and the battery switch are the owner's. A cap the
/// agent could set to its liking would wipe a cache of its choosing; the tool may READ them.
#[tokio::test]
async fn the_caps_of_the_sweep_the_keep_alive_and_the_battery_switch_are_the_owners() {
    // `models.routerAtStart` too: a router started with the daemon holds the cards' memory.
    assert!(keys::is_protected("models.routerAtStart"));
    let h = host();
    let t = tool(&h);
    let before = h.settings();
    for (key, value) in [("footprint.screenshotDays", json!(1)), ("footprint.cacheMaxMb", json!(10)), ("footprint.promptCacheMaxMb", json!(256)), ("footprint.logsMaxMb", json!(5)), ("footprint.imageDays", json!(1)), ("footprint.taskOutDays", json!(1)), ("footprint.sweepHours", json!(1)), ("footprint.auditRotateMb", json!(1)), ("footprint.keepAliveMinutes", json!(240)), ("footprint.unloadIdle", json!(false)), ("footprint.batterySaver", json!(false)), ("footprint.windowKeepWarm", json!(true)), ("footprint.windowCloseAfterSecs", json!(3600)), ("footprint.windowFlags", json!(false)), ("footprint.windowHost", json!("tauri"))] {
        assert!(keys::is_protected(key), "{key}");
        let out = run(&t, json!({"action": "set", "changes": {key: value}})).await;
        assert!(out.is_error && out.content.contains("changed on the screen only"), "{key}: {}", out.content);
    }
    // The whole section in one patch is refused too, and nothing changed.
    let out = run(&t, json!({"action": "set", "changes": {"footprint": {"screenshotDays": 1}}})).await;
    assert!(out.is_error, "{}", out.content);
    assert_eq!(h.settings(), before);
    let got = run(&t, json!({"action": "get", "key": "footprint.screenshotDays"})).await;
    assert!(!got.is_error && got.content.contains('7'), "the agent may read a cap: {}", got.content);
}

/// remote.md section 3.3: of remote access the agent sees the mode and nothing else, and a value above the section counts as it.
#[tokio::test]
async fn of_remote_access_only_the_mode_is_shown() {
    let h = host();
    let t = tool(&h);
    let all = run(&t, json!({"action": "get"})).await;
    assert!(!all.is_error && !all.content.contains("allowedDevices") && !all.content.contains("advertise"), "{}", all.content);
    let mode = run(&t, json!({"action": "get", "key": "remote.mode"})).await;
    assert!(!mode.is_error && mode.content.contains("off"), "{}", mode.content);
    let port = run(&t, json!({"action": "get", "key": "remote.port"})).await;
    assert!(port.is_error && port.content.contains("read on the screen only"), "{}", port.content);
    for (section, mode) in [(json!({"mode": "vpn", "address": "10.8.0.1"}), "vpn"), (json!({"mode": "vpn", "adress": "10.8.0.1"}), "off")] {
        h.settings.write().unwrap().extra.insert("remote".into(), section);
        let all = run(&t, json!({"action": "get"})).await;
        assert!(!all.content.contains("10.8.0.1"), "{}", all.content);
        let got = run(&t, json!({"action": "get", "key": "remote.mode"})).await;
        assert!(!got.is_error && got.content.contains(mode), "{mode}: {}", got.content);
    }
    for key in ["remote", "remote.mode", "tasks", "hooks", "startup"] {
        assert!(keys::touches_protected(key), "{key}");
    }
    assert!(!keys::touches_protected("persona") && !keys::touches_protected("remotely"));
}
