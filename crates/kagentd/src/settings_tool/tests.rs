use std::sync::RwLock;

use super::keys::PROTECTED_KEYS;
use super::*;

struct TestHost {
    settings: RwLock<Settings>,
    providers: ProviderStore,
    dir: tempfile::TempDir,
}

#[async_trait]
impl SettingsHost for TestHost {
    fn settings(&self) -> Settings {
        self.settings.read().unwrap().clone()
    }
    fn providers(&self) -> &ProviderStore {
        &self.providers
    }
    async fn apply(&self, patch: Value) -> Result<(), String> {
        crate::settings_apply::patch_and_save(&self.settings, &self.providers, &self.dir.path().join("settings.json"), patch, |_| {}).map(|_| ()).map_err(|e| e.2)
    }
}

/// A host with Gemini (the live model and its voices) and NVIDIA (chat models) added.
fn host() -> Arc<TestHost> {
    let dir = tempfile::tempdir().unwrap();
    let providers = ProviderStore::load(dir.path().join("providers.json"), ProviderStore::builtin_catalog().unwrap(), &[]).unwrap();
    providers.add_from_template("gemini", None, None, Some("sk-very-secret-key-1234".into()), Default::default(), None).unwrap();
    providers.add_from_template("nvidia", None, None, Some("nvapi-very-secret-5678".into()), Default::default(), None).unwrap();
    let mut s = Settings::defaults();
    s.live_model = "gemini::gemini-3.8-live".into();
    Arc::new(TestHost { settings: RwLock::new(s), providers, dir })
}

fn tool(h: &Arc<TestHost>) -> SettingsTool {
    let cell: HostCell = Default::default();
    let host: Arc<dyn SettingsHost> = h.clone();
    let _ = cell.set(host);
    SettingsTool::new(cell)
}

async fn run(t: &SettingsTool, input: Value) -> ToolOutput {
    t.call(input, ToolContext::standalone(std::time::Duration::from_secs(5), 24_000)).await.unwrap()
}

fn first_chat_model(h: &TestHost) -> String {
    let p = h.providers.providers();
    let n = &p.providers["nvidia"];
    format!("nvidia::{}", n.models.iter().find(|m| m.enabled && m.roles.contains(&"chat".to_string())).unwrap().id)
}

#[tokio::test]
async fn get_masks_every_secret_and_shows_the_rest() {
    let h = host();
    h.settings.write().unwrap().patch(json!({"calendar": {"clientId": "abc.apps.example", "home": "Glavni trg 1"}, "foo": {"apiToken": "t-123", "emptyToken": ""}})).unwrap();
    let t = tool(&h);
    let all = run(&t, json!({"action": "get"})).await;
    assert!(!all.is_error);
    let v: Value = serde_json::from_str(&all.content).unwrap();
    assert_eq!(v["calendar"]["clientId"], "<set>");
    assert_eq!(v["foo"]["apiToken"], "<set>");
    assert_eq!(v["foo"]["emptyToken"], "<empty>");
    assert_eq!(v["calendar"]["home"], "Glavni trg 1", "what is not a secret is shown");
    assert_eq!(v["voice"]["brain"], "live", "a missing section shows its defaults");
    assert!(!all.content.contains("abc.apps.example") && !all.content.contains("t-123"));
    let one = run(&t, json!({"action": "get", "key": "calendar.clientId"})).await;
    assert!(one.content.contains("<set>") && !one.content.contains("abc.apps"), "{}", one.content);
    let key = run(&t, json!({"action": "get", "key": "liveVoice"})).await;
    assert_eq!(key.content.trim(), "\"Kore\"");
}

#[tokio::test]
async fn models_lists_refs_and_the_jobs_they_hold_and_no_key() {
    let h = host();
    let chat = first_chat_model(&h);
    h.settings.write().unwrap().chat_model = chat.clone();
    let out = run(&tool(&h), json!({"action": "models"})).await;
    assert!(!out.is_error, "{}", out.content);
    assert!(!out.content.contains("very-secret") && !out.content.contains("apiKey"), "no key: {}", out.content);
    let v: Value = serde_json::from_str(&out.content).unwrap();
    let ids: Vec<&str> = v["providers"].as_array().unwrap().iter().map(|p| p["id"].as_str().unwrap()).collect();
    assert_eq!(ids, vec!["gemini", "nvidia"], "in the order of the providers");
    let nvidia = v["providers"][1]["models"].as_array().unwrap().iter().find(|m| m["ref"] == chat.as_str()).unwrap().clone();
    assert_eq!(nvidia["jobs"], json!(["chatModel"]));
    let live = v["providers"][0]["models"].as_array().unwrap().iter().find(|m| m["ref"] == "gemini::gemini-3.8-live").unwrap().clone();
    assert_eq!(live["jobs"], json!(["liveModel"]));
    assert!(v["voices"].as_array().unwrap().iter().any(|x| x == "Puck"), "the voices of the live model's template");
}

#[tokio::test]
async fn set_of_two_keys_applies_both_or_none() {
    let h = host();
    let t = tool(&h);
    let ok = run(&t, json!({"action": "set", "changes": {"persona.address": "Ana", "voice.brain": "auto"}})).await;
    assert!(!ok.is_error, "{}", ok.content);
    let s = h.settings();
    assert_eq!((s.persona.address.as_str(), s.voice_config().brain), ("Ana", crate::sections::VoiceBrain::Auto));
    let v: Value = serde_json::from_str(&ok.content).unwrap();
    assert_eq!(v["changed"][0]["key"], "persona.address");
    assert_eq!(v["changed"][0]["new"], "Ana");
    assert!(v["notes"][0].as_str().unwrap().contains("next voice session"));
    // One bad value: the good one is not applied either.
    let bad = run(&t, json!({"action": "set", "changes": {"persona.address": "Bojan", "voice.brain": "bogus"}})).await;
    assert!(bad.is_error && bad.content.contains("nothing was changed"), "{}", bad.content);
    assert_eq!(h.settings().persona.address, "Ana");
    let saved = std::fs::read_to_string(h.dir.path().join("settings.json")).unwrap();
    assert!(saved.contains("Ana") && !saved.contains("Bojan"), "the file holds what was stored");
    // 0 and 9 keys.
    assert!(run(&t, json!({"action": "set", "changes": {}})).await.is_error);
    let nine: Map<String, Value> = (0..9).map(|i| (format!("persona.k{i}"), json!(i))).collect();
    assert!(run(&t, json!({"action": "set", "changes": nine})).await.content.contains("1 to 8"));
}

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
    for (key, value) in [("desk.autoPlan", json!(true)), ("desk.plansPerDay", json!(100)), ("desk", json!({"plansPerDay": 100}))] {
        let out = run(&t, json!({"action": "set", "changes": {key: value}})).await;
        assert!(out.is_error && out.content.contains("changed on the screen only"), "{key}: {}", out.content);
    }
    assert_eq!(h.settings().desk_config().plans_per_day, 10);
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

#[tokio::test]
async fn an_unknown_key_suggests_the_three_nearest() {
    let h = host();
    let out = run(&tool(&h), json!({"action": "set", "changes": {"voice.brian": "live"}})).await;
    assert!(out.is_error, "{}", out.content);
    let list = out.content.split("nearest are: ").nth(1).unwrap();
    assert_eq!(list.split(", ").count(), 3, "{list}");
    assert!(list.starts_with("voice.brain"), "{list}");
    let got = run(&tool(&h), json!({"action": "get", "key": "liveVoyce"})).await;
    assert!(got.is_error && got.content.contains("liveVoice"), "{}", got.content);
}

#[tokio::test]
async fn a_model_that_cannot_chat_is_refused_with_the_routes_message() {
    let h = host();
    let t = tool(&h);
    let out = run(&t, json!({"action": "set", "changes": {"chatModel": "gemini::gemini-3.8-live"}})).await;
    assert!(out.is_error && out.content.contains("is a live voice model and cannot answer text chat"), "{}", out.content);
    let id = h.providers.providers().providers["nvidia"].models[0].id.clone();
    h.providers.update("nvidia", |p| p.models[0].roles.clear()).unwrap();
    let out = run(&t, json!({"action": "set", "changes": {"chatModel": format!("nvidia::{id}")}})).await;
    assert!(out.is_error && out.content.contains("is not a chat model (its roles: no role)"), "{}", out.content);
    assert_eq!(h.settings().chat_model, "");
    let good = first_chat_model(&h);
    h.providers.update("nvidia", |p| p.models.iter_mut().for_each(|m| m.roles = vec!["chat".into()])).unwrap();
    assert!(!run(&t, json!({"action": "set", "changes": {"chatModel": good.clone()}})).await.is_error);
    assert_eq!(h.settings().chat_model, good);
}

#[tokio::test]
async fn the_voice_is_checked_against_the_template_and_spelt_as_it() {
    let h = host();
    let t = tool(&h);
    let out = run(&t, json!({"action": "set", "changes": {"liveVoice": "puck"}})).await;
    assert!(!out.is_error, "{}", out.content);
    assert_eq!(h.settings().live_voice, "Puck");
    assert!(out.content.contains("the voice changes after this sentence"));
    let bad = run(&t, json!({"action": "set", "changes": {"liveVoice": "Nobody"}})).await;
    assert!(bad.is_error && bad.content.contains("the voices are: Kore, Puck"), "{}", bad.content);
    assert_eq!(h.settings().live_voice, "Puck");
}

#[test]
fn the_summary_is_built_from_the_stored_values() {
    let h = host();
    let t = tool(&h);
    h.settings.write().unwrap().persona.address.clear();
    let a = t.assess(&json!({"action": "set", "changes": {"persona.address": "Marko"}}));
    assert_eq!(a.summary, "change setting persona.address from empty to Marko");
    assert!(a.always_ask && !a.read_only && a.needs_approval);
    h.settings.write().unwrap().chat_model = "nvidia::meta/llama-3.3-70b".into();
    let a = t.assess(&json!({"action": "set", "changes": {"chatModel": "gemini::models/gemini-3-flash", "liveVoice": "Puck"}}));
    assert_eq!(a.summary, "change setting chatModel from meta/llama-3.3-70b to gemini-3-flash; change setting liveVoice from Kore to Puck");
    assert!(t.assess(&json!({"action": "get"})).read_only && t.assess(&json!({"action": "models"})).read_only);
    // Never rememberable: the contract asks every time.
    assert!(t.contract().always_ask);
}

/// voice-providers.md section 4: where what is said goes is changed on the screen only; the model and the voice are free.
#[tokio::test]
async fn a_speech_provider_and_its_address_are_changed_on_the_screen_only() {
    let h = host();
    let t = tool(&h);
    for (key, value) in [("voice.sttProvider", json!("groq")), ("voice.ttsProvider", json!("openai")), ("voice.sttUrl", json!("http://127.0.0.1:8000/v1")), ("voice.ttsUrl", json!("http://127.0.0.1:8880/v1")), ("voice.engine", json!("pipeline")), ("voice.elevenlabsRegion", json!("eu"))] {
        let out = run(&t, json!({"action": "set", "changes": {key: value}})).await;
        assert!(out.is_error && out.content.contains("changed on the screen only"), "{key}: {}", out.content);
    }
    let v = h.settings().voice_config();
    assert_eq!((v.stt_provider.as_str(), v.tts_provider.as_str(), v.stt_url.as_str(), v.engine), ("", "", "", crate::sections::VoiceEngine::Live));
    for key in ["voice.sttModel", "voice.ttsModel", "voice.ttsVoice"] {
        assert!(!keys::is_protected(key), "{key}");
    }
}

#[tokio::test]
async fn the_mcp_section_is_changed_on_the_screen_only() {
    let h = host();
    let t = tool(&h);
    let out = run(&t, json!({"action": "set", "changes": {"mcp.enabled": false}})).await;
    assert!(out.is_error && out.content.contains("changed on the screen only"), "{}", out.content);
    assert!(PROTECTED_KEYS.contains(&"mcp"));
    // Adding a server, by an entry of the settings or from the importer's step, is not a thing this tool can do.
    for changes in [json!({"mcp": {"servers": [{"name": "x", "url": "https://x.example/m"}]}}), json!({"mcp.servers": []}), json!({"import.mcp": true})] {
        let out = run(&t, json!({"action": "set", "changes": changes})).await;
        assert!(out.is_error, "{}", out.content);
    }
}

#[tokio::test]
async fn the_code_graph_section_is_changed_on_the_screen_only() {
    let h = host();
    let t = tool(&h);
    for changes in [json!({"codeGraph.enabled": true}), json!({"codeGraph.checkout": "/tmp/x"}), json!({"codeGraph.allowLinks": ["/home"]}), json!({"codeGraph": {"enabled": true}})] {
        let out = run(&t, json!({"action": "set", "changes": changes})).await;
        assert!(out.is_error && out.content.contains("changed on the screen only"), "{changes}: {}", out.content);
    }
    assert!(keys::is_protected("codeGraph") && keys::is_protected("codeGraph.checkout"));
}

#[tokio::test]
async fn the_agent_cannot_switch_the_tracker_on_or_read_it() {
    let h = host();
    let t = tool(&h);
    for key in ["tracker.enabled", "tracker.workFolders", "tracker.excludeApps", "tracker.keepDays", "tracker.jira.address", "tracker.jira", "tracker.worklog.folder", "tracker"] {
        let out = run(&t, json!({"action": "set", "changes": {key: true}})).await;
        assert!(out.is_error && out.content.contains("changed on the screen only"), "{key}: {}", out.content);
        assert!(keys::is_protected(key), "{key}");
    }
    assert!(!h.settings().tracker_config().enabled, "it stayed off");
    // A group in one change cannot carry it past the check either.
    let group = run(&t, json!({"action": "set", "changes": {"tracker": {"enabled": true}}})).await;
    assert!(group.is_error && !h.settings().tracker_config().enabled, "{}", group.content);
    // It is not shown by `get`, whole or by key.
    let all = run(&t, json!({"action": "get"})).await;
    let v: Value = serde_json::from_str(&all.content).unwrap();
    assert!(v.get("tracker").is_none(), "{}", all.content);
    for key in ["tracker", "tracker.enabled", "tracker.workFolders"] {
        let one = run(&t, json!({"action": "get", "key": key})).await;
        assert!(one.is_error && one.content.contains("screen only"), "{key}: {}", one.content);
    }
}

/// time-tracker.md section 13.1: the switch that lets the Time view write worklogs, its cap and the review time are the owner's alone.
#[tokio::test]
async fn the_agent_cannot_switch_logging_on() {
    let h = host();
    let t = tool(&h);
    let changes = [
        json!({"tracker.jira.logging": true}),
        json!({"tracker.jira.dayCapMin": 1440}),
        json!({"tracker.worklog.reviewAt": "09:00"}),
        json!({"tracker.jira": {"logging": true}}),
        json!({"tracker": {"jira": {"logging": true}}}),
    ];
    for change in changes {
        let out = run(&t, json!({"action": "set", "changes": change})).await;
        assert!(out.is_error && out.content.contains("screen only"), "{change}: {}", out.content);
    }
    for key in ["tracker.jira.logging", "tracker.jira.dayCapMin", "tracker.worklog.reviewAt"] {
        assert!(keys::is_protected(key), "{key}");
        let one = run(&t, json!({"action": "get", "key": key})).await;
        assert!(one.is_error && one.content.contains("screen only"), "{key}: {}", one.content);
    }
    assert!(!h.settings().tracker_config().jira.logging, "it stayed off");
}

#[tokio::test]
async fn the_agent_cannot_choose_the_folder_models_are_written_to() {
    let h = host();
    let t = tool(&h);
    for key in ["models.dir", "models"] {
        let out = run(&t, json!({"action": "set", "changes": {key: "/tmp/elsewhere"}})).await;
        assert!(out.is_error && out.content.contains("changed on the screen only"), "{key}: {}", out.content);
        assert!(keys::is_protected(key), "{key}");
    }
    let group = run(&t, json!({"action": "set", "changes": {"models": {"dir": "/tmp/elsewhere"}}})).await;
    assert!(group.is_error, "{}", group.content);
    assert_eq!(h.settings().models_config().dir, "", "it stayed the default");
}

#[tokio::test]
async fn vision_images_can_be_set_to_text_only_but_only_the_screen_changes_it_back() {
    let h = host();
    let t = tool(&h);
    // More private: free.
    let out = run(&t, json!({"action": "set", "changes": {"vision.images": "textOnly"}})).await;
    assert!(!out.is_error, "{}", out.content);
    assert_eq!(h.settings().vision_config().images, crate::ocr::settings::Images::TextOnly);
    // Away from it: refused, whatever the value, and nothing changed.
    for to in ["picture", "textFirst", "x"] {
        let out = run(&t, json!({"action": "set", "changes": {"vision.images": to}})).await;
        assert!(out.is_error && out.content.contains("changed on the screen only"), "{to}: {}", out.content);
    }
    let a = t.assess(&json!({"action": "set", "changes": {"vision.images": "picture"}}));
    assert!(a.read_only && !a.needs_approval && !a.always_ask, "a refused call asks no question");
    assert_eq!(h.settings().vision_config().images, crate::ocr::settings::Images::TextOnly);
    // Setting it to textOnly again is allowed (no change), and the screen (the settings route) still changes it.
    assert!(!run(&t, json!({"action": "set", "changes": {"vision.images": "textOnly"}})).await.is_error);
    h.settings.write().unwrap().patch(json!({"vision": {"images": "picture"}})).unwrap();
    assert_eq!(h.settings().vision_config().images, crate::ocr::settings::Images::Picture);
    // From picture to textFirst is free (nothing to protect yet).
    assert!(!run(&t, json!({"action": "set", "changes": {"vision.images": "textFirst"}})).await.is_error);
    assert!(!keys::is_protected("vision.images"), "the key is free; only the direction is a rule");
}

#[tokio::test]
async fn the_agent_cannot_change_what_a_training_run_spends_executes_or_holds() {
    let h = host();
    let t = tool(&h);
    for key in ["training", "training.defaultTeacher", "training.windowFrom", "training.cargo", "training.requireClippy", "training.python", "training.maxFileKb", "training.allowUnknownLicence"] {
        assert!(keys::is_protected(key), "{key}");
        let out = run(&t, json!({"action": "set", "changes": {key: "x"}})).await;
        assert!(out.is_error && out.content.contains("changed on the screen only"), "{key}: {}", out.content);
    }
    let group = run(&t, json!({"action": "set", "changes": {"training": {"requireClippy": false}}})).await;
    assert!(group.is_error, "{}", group.content);
    assert!(h.settings().training_config().require_clippy, "it stayed on");
}

#[tokio::test]
async fn the_agent_cannot_make_or_switch_on_an_owner_market_rule_through_settings() {
    // markets.md section 13.2: the owner's rules are in their own file, not in settings.json, and every markets key is protected.
    let h = host();
    let t = tool(&h);
    let before = h.settings();
    for key in ["markets.rules", "markets.ownerRules", "markets.ownerRules.r1.enabled", "marketRules", "markets.enabled"] {
        let out = run(&t, json!({"action": "set", "changes": {key: true}})).await;
        assert!(out.is_error, "{key}: {}", out.content);
    }
    assert_eq!(h.settings(), before);
    assert!(!h.dir.path().join("market-rules.json").exists());
}

#[tokio::test]
async fn the_media_budgets_and_prices_are_changed_on_the_screen_only() {
    // media.md section 8.3: the agent can never raise or remove a limit on what it spends, or lower a price to get under one.
    let h = host();
    let t = tool(&h);
    h.settings.write().unwrap().patch(json!({"media": {"budgets": {"USD": {"day": "1.00"}}}})).unwrap();
    let before = h.settings();
    for (key, value) in [
        ("media.budgets.USD.day", json!("999")),
        ("media.budgets.EUR", json!({"day": "5"})),
        ("media.budgets", json!({})),
        ("media.speechPrices", json!({})),
        ("media", json!({"budgets": {}})),
    ] {
        let out = run(&t, json!({"action": "set", "changes": {key: value}})).await;
        assert!(out.is_error && (out.content.contains("changed on the screen only") || out.content.contains("is a group of settings")), "{key}: {}", out.content);
    }
    assert_eq!(h.settings(), before, "and nothing changed");
    assert!(keys::is_protected("media.budgets.USD.month") && keys::is_protected("media"));
}

#[tokio::test]
async fn the_spend_guard_s_caps_are_changed_on_the_screen_only() {
    // Security (spend.md section 5): the agent can never raise its own caps or its ask line, nor change the currency they count in.
    let h = host();
    let t = tool(&h);
    let before = h.settings();
    for (key, value) in [
        ("spend.perDay", json!("999")),
        ("spend.perConversationPerDay", json!("999")),
        ("spend.askPerRequest", json!("999")),
        ("spend.currency", json!("JPY")),
        ("spend", json!({"perDay": "999"})),
    ] {
        let out = run(&t, json!({"action": "set", "changes": {key: value}})).await;
        assert!(out.is_error && (out.content.contains("changed on the screen only") || out.content.contains("is a group of settings")), "{key}: {}", out.content);
    }
    assert_eq!(h.settings(), before, "and nothing changed");
    assert_eq!(h.settings().spend_config().caps().per_day, Some(5_000_000));
}

#[path = "tests_checks.rs"]
mod checks;

#[path = "tests_rules.rs"]
mod rules;

#[path = "tests_mirror.rs"]
mod mirror;

/// Security (bots.md section 4.1): the line for a card nobody answered sends a kind and an id to Telegram; the agent cannot switch it on or
/// move its limit, as with every key of the `telegram` section.
#[tokio::test]
async fn the_line_for_an_unanswered_card_is_the_owners_to_switch_on() {
    assert!(keys::is_protected("telegram.notifyUnanswered") && keys::is_protected("telegram.unansweredAfterMin"));
    let h = host();
    let t = tool(&h);
    for (key, value) in [("telegram.notifyUnanswered", json!(true)), ("telegram.unansweredAfterMin", json!(1)), ("telegram", json!({"notifyUnanswered": true}))] {
        let out = run(&t, json!({"action": "set", "changes": {key: value}})).await;
        assert!(out.is_error && out.content.contains("changed on the screen only"), "{key}: {}", out.content);
    }
    assert!(!h.settings().telegram_config().notify_unanswered);
    assert_eq!(h.settings().telegram_config().unanswered_after_min, 15);
}
