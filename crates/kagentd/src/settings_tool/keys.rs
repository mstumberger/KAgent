//! The keys of the settings as the `settings` tool sees them: the full view (defaults of
//! the typed sections filled in), dotted paths, the protected keys and the secrets.

use serde::Serialize;
use serde_json::{json, Map, Value};

use crate::sections::edit_distance;
use crate::settings::Settings;

/// Keys (and prefixes: `hooks` is `hooks.*`) that `set` refuses, whoever asks. They decide
/// what the agent may do or reach, or hold a secret: they are changed on the screen only.
/// `tests::every_key_is_protected_or_free` makes a new key choose a side.
pub const PROTECTED_KEYS: &[&str] = &[
    "permissionMode",
    "rules",
    "toolOverrides",
    "toolGroups",
    "mcpToolGroups",
    "privilege",
    "approvalTimeoutSec",
    // agent-loop.md I.1: the reminder to say what it is doing; the agent does not turn off its own reminder.
    "silentRounds",
    "hooks",
    "telegram",
    "calendar.enabled",
    "calendar.clientId",
    // screen-watch.md section 4: it lets a frame leave the machine; telegram sends what the screen showed.
    "screenWatch.cloudConfirm",
    "screenWatch.telegram",
    "schemaVersion",
    "knownToolGroups",
    // media.md section 1: the provider that gets the prompts and the pictures of `create_image`; the owner picks it on the screen.
    "imageModel",
    // media.md section 9.4: where the prompts of video and music jobs go and what they spend.
    "videoModel",
    "musicModel",
    // decision.md section 5: where the text of a decision (a headline) is sent; the owner picks it on the screen.
    "decisionModel",
    // Decided in S44 (the spec's list is the minimum): what reaches the network or the
    // owner's browser, the router, the unit that starts the daemon, the watchers.
    "browser",
    "mikrotik",
    // network-guard.md S-31: the kill switch of blocking at the router, its caps and (later) its lists are the owner's, on the screen.
    "netguard",
    "sentinel",
    "search.searxUrl",
    // web.md section 3.1: the chain decides where queries go and whether a browser reads pages.
    "search.engines",
    // web.md section 8: the reader's switch and its sites decide where pages are read from.
    "web",
    "tasks.onApproval",
    "startup.autostart",
    // voice.md section 14: a microphone that turns itself on after login, and the greeting said into it.
    "voice.listenOnStart",
    "voice.listenOnStartIdleMinutes",
    "startup.greeting.spoken",
    // voice-providers.md section 4: where what is said goes (a provider, its address) and which engine takes the microphone.
    "voice.engine",
    "voice.sttProvider",
    "voice.sttUrl",
    "voice.ttsProvider",
    "voice.ttsUrl",
    "voice.elevenlabsRegion",
    // local-speech.md section 4: which program runs as the local speech engines.
    // voice-audio.md section 4: who holds the microphone (the page or the daemon), which devices, and the echo-cancel module; a model never moves the audio.
    "voice.audio",
    "voice.micDevice",
    "voice.speakerDevice",
    "voice.echoCancel",
    "voice.whisperProgram",
    "voice.piperProgram",
    "watchers.enabled",
    "watchers.disabled",
    // workflows.md section 3.4: how many runs of agents that change files go on unattended.
    "workflows",
    // coders.md section 5: which program runs as a coding agent (the binary), for how long and with which profile; the permission
    // checks of a tool are never skipped by a setting, and none of these keys can make that so.
    "coders",
    // factory.md section 5.2: whether a ready ticket costs a plan run of the owner's subscription at once, and how many a day.
    "desk",
    // tickets.md section 15: what an edit of a ticket may start (`do` starts the desk's plan on the owner's subscription); the agent cannot turn it on.
    "issues",
    // tickets.md section 16.1: the mirror writes to the owner's Jira; the agent can neither switch it on nor change its project.
    "tickets.jiraMirror",
    // factory.md section 9.6: whether the session review may send sessions to Claude Code on the owner's subscription, and how many a day.
    "review",
    // factory.md section 10.9: the weekend schedule spends the owner's subscription while he is away, and the caps of self builds.
    "selfQueue",
    // mcp-client.md section 1: a server is a command that runs with the owner's rights; the agent can never add, change or switch one.
    "mcp",
    // mcp-client.md section 10.2: the code graph starts a third-party program in every project; the agent can neither switch it on,
    // point it at another checkout nor allow a project whose links leave it.
    "codeGraph",
    // routes.md section 1: a route adds places where prompts are sent (and which credential pays); the owner changes it on the screen.
    "routing",
    // routes.md section 12.2: which providers may receive a project's content; the agent can never set, widen or remove a rule.
    "projectRules",
    // extension.md section 3: the switch of the browser extension's door; the agent cannot open it.
    "extension",
    // agent-integration.md section 6: what an outside agent may read and propose; the agent cannot widen its own door.
    "agents",
    // time-tracker.md section 1: it records what the owner does; he switches it on and widens it on the screen only, and the agent cannot read it.
    "tracker",
    // markets.md section 2: what is fetched, what may reach a cloud model and which channel is used: the owner's, on the screen.
    "markets",
    // local-models.md section 9: where downloaded models are written; the owner picks the folder on the screen.
    "models",
    // footprint.md section 7.1: the caps of the growth sweep (a cap of the agent's choosing could wipe a cache), the keep-alive of local
    // models and the battery switch: the owner's, on the screen. The agent may read them.
    "footprint",
    // media.md section 8.3: the media budgets and the prices of speech providers: the agent can never raise or remove a limit on what it spends.
    "media",
    // spend.md section 5: the caps and the ask line of what model requests spend; the agent can never raise them.
    "spend",
    // research.md section 6: what an unattended research may cost; the agent can neither allow itself one nor raise the amount.
    "research",
    // training.md section 1: a run spends money, executes model-written code and holds the card; the owner starts it and sets its limits on the screen.
    "training",
    // health.md section 9.2: it lets an unattended run delete KAgent's own temp files; the other health.weekly keys are free.
    "health.weekly.cleanOwnTemp",
    // home-assistant.md section 2: which server gets the owner's token, whether it is on, and how many devices one action may change.
    "home",
    // kubernetes.md section 3: which clusters KAgent reaches with whose sign-in, which program it runs for them, and whether it is on.
    "kube",
    // security-checks.md section 4: what may be checked, whether it is on, and whether findings may reach a cloud model.
    "seccheck",
    // remote.md section 3.3: who may reach this machine from outside; the agent sees the mode and changes nothing.
    "remote",
];

/// Settings the agent itself may change when it is asked to, and that still change what it is told or may reach: from a phone they need a
/// Step-up as the protected ones do, by the route and by the `settings` tool (remote.md section 9.2). `skills.disabled` is the switch of a
/// skill by its other name.
pub const WIDENING_KEYS: &[&str] = &["memory.embeddingModel", "desktop.projectRoots", "skills.disabled"];

fn under(key: &str, prefix: &str) -> bool {
    key == prefix || key.strip_prefix(prefix).is_some_and(|rest| rest.starts_with('.'))
}

pub fn is_protected(key: &str) -> bool {
    PROTECTED_KEYS.iter().any(|p| under(key, p))
}

/// A path that is protected or stands above a protected one: a value set there changes the protected setting too.
pub fn touches_protected(path: &str) -> bool {
    touches(path, PROTECTED_KEYS)
}

/// A path a phone may change with a Step-up only, though the agent may change it when the owner says yes.
pub fn widens(path: &str) -> bool {
    touches(path, WIDENING_KEYS)
}

/// Whether `value` at `path` lets pictures go to a model (ocr.md section 10.6): `vision.images` with anything but `textOnly`, and a value that
/// replaces the whole group. From a phone it is signed, whatever the setting is now.
pub fn lets_pictures_out(path: &str, value: Option<&Value>) -> bool {
    touches(path, &["vision.images"]) && value.and_then(Value::as_str) != Some("textOnly")
}

/// A path that is one of `keys`, or stands under or above one.
pub fn touches(path: &str, keys: &[&str]) -> bool {
    keys.iter().any(|k| under(path, k) || under(k, path))
}

/// A value that must not be shown: a key, token, secret or password by its name.
pub fn is_secret(path: &str) -> bool {
    let last = path.rsplit('.').next().unwrap_or("").to_lowercase();
    ["token", "secret", "password", "apikey", "api_key"].iter().any(|w| last.contains(w)) || path == "calendar.clientId"
}

/// Keys that exist in the settings but may be absent from a file that never set them.
fn known_defaults() -> Value {
    json!({
        "visionModel": "",
        "imageModel": "",
        "videoModel": "",
        "musicModel": "",
        "decisionModel": "",
        "startWidget": true,
        "desktop": {"editor": "", "projectRoots": []},
        "mcp": {"enabled": true},
        "watchers": {"enabled": true, "disabled": [], "quietHours": "23:00-07:00", "spoken": false},
        "remote": {"mode": "off"},
        "sentinel": {"honeytokens": false, "persistenceWatch": true},
        "mikrotik": {"host": "", "user": "kagent-ro", "fingerprint": "", "flowPort": 2055, "honeypotIp": "", "trapUser": "", "https": false},
    })
}

fn section<T: Serialize + serde::de::DeserializeOwned + Default>(s: &Settings, key: &str) -> Value {
    serde_json::to_value(s.section::<T>(key).unwrap_or_default()).unwrap_or(Value::Null)
}

/// The settings as the API shows them, plus what a missing section or key would read as.
pub fn full_view(s: &Settings) -> Value {
    let mut view = serde_json::to_value(s).unwrap_or(Value::Null);
    let Value::Object(m) = &mut view else { return view };
    let sections = [
        ("voice", section::<crate::sections::VoiceSection>(s, "voice")),
        ("browser", section::<crate::sections::BrowserSection>(s, "browser")),
        ("tasks", section::<crate::sections::TasksSection>(s, "tasks")),
        ("skills", section::<crate::sections::SkillsSection>(s, "skills")),
        ("compaction", section::<crate::sections::CompactionSection>(s, "compaction")),
        ("tools", section::<crate::sections::ToolsSection>(s, "tools")),
        ("memory", section::<crate::memory::MemorySection>(s, "memory")),
        ("search", section::<crate::web::settings::SearchSection>(s, "search")),
        ("web", section::<crate::web::reader::config::WebSection>(s, "web")),
        ("telegram", section::<crate::bots::settings::TelegramSection>(s, "telegram")),
        ("calendar", section::<crate::calendar::settings::CalendarSection>(s, "calendar")),
        ("screenWatch", section::<crate::screen_watch::ScreenWatchSection>(s, "screenWatch")),
        ("subagents", section::<crate::subagents::SubagentsSection>(s, "subagents")),
        ("coders", section::<crate::coders::CodersSection>(s, "coders")),
        ("desk", section::<crate::tickets::desk::settings::DeskSection>(s, "desk")),
        ("issues", section::<crate::tickets::signals::settings::IssuesSection>(s, "issues")),
        ("tickets", section::<crate::tickets::jira::settings::TicketsSection>(s, "tickets")),
        ("review", section::<crate::review::settings::ReviewSection>(s, "review")),
        ("selfQueue", section::<crate::self_queue::settings::SelfSection>(s, "selfQueue")),
        ("hooks", section::<crate::hooks::config::HooksSection>(s, "hooks")),
        ("usage", section::<crate::usage::settings::UsageSection>(s, "usage")),
        ("media", section::<crate::media::settings::MediaSection>(s, "media")),
        ("spend", section::<crate::spend::settings::SpendSection>(s, "spend")),
        ("research", section::<crate::research::settings::ResearchSection>(s, "research")),
        ("routing", section::<crate::routes::RoutingSection>(s, "routing")),
        ("projectRules", section::<crate::project_rules::ProjectRulesSection>(s, "projectRules")),
        ("extension", section::<crate::capture::settings::ExtensionSection>(s, "extension")),
        ("agents", section::<crate::agent_api::settings::AgentsSection>(s, "agents")),
        ("tracker", section::<crate::tracker::settings::TrackerSection>(s, "tracker")),
        ("markets", section::<crate::markets::MarketsSection>(s, "markets")),
        ("home", section::<crate::home::settings::HomeSection>(s, "home")),
        ("kube", section::<crate::kube::settings::KubeSection>(s, "kube")),
        ("netguard", section::<crate::net::guard::settings::NetguardSection>(s, "netguard")),
        ("models", section::<crate::local_models::settings::ModelsSection>(s, "models")),
        ("health", section::<crate::health_weekly::HealthSection>(s, "health")),
        ("footprint", section::<crate::footprint_settings::FootprintSection>(s, "footprint")),
        ("ocr", section::<crate::ocr::settings::OcrSection>(s, "ocr")),
        ("vision", section::<crate::ocr::settings::VisionSection>(s, "vision")),
        ("training", section::<crate::training::settings::TrainingSection>(s, "training")),
        ("workflows", section::<crate::runs::WorkflowsSection>(s, "workflows")),
        ("codeGraph", section::<crate::code_graph::setup::CodeGraphSection>(s, crate::code_graph::setup::KEY)),
    ];
    for (key, v) in sections {
        m.insert(key.into(), v);
    }
    // The `settings` tool shows the switch only: the targets and `cloudReports` are the owner's (security-checks.md section 4).
    m.insert("seccheck".into(), json!({"enabled": s.seccheck_config().enabled}));
    // What the file holds wins over a default; a default fills the gap.
    if let Value::Object(defaults) = known_defaults() {
        for (k, d) in defaults {
            match m.get_mut(&k) {
                Some(have) if have.is_object() && d.is_object() => {
                    let mut merged = d.clone();
                    crate::settings::merge_patch(&mut merged, have);
                    *have = merged;
                }
                Some(_) => {}
                None => {
                    m.insert(k, d);
                }
            }
        }
    }
    view
}

/// Every dotted path of `view` that holds a value (an object that is empty counts).
pub fn leaves(view: &Value) -> Vec<String> {
    fn walk(v: &Value, path: &str, out: &mut Vec<String>) {
        match v {
            Value::Object(m) if !m.is_empty() => m.iter().for_each(|(k, v)| walk(v, &if path.is_empty() { k.clone() } else { format!("{path}.{k}") }, out)),
            _ => out.push(path.to_string()),
        }
    }
    let mut out = Vec::new();
    walk(view, "", &mut out);
    out
}

/// The value at a dotted path (an object too), or `None`.
pub fn path_get<'a>(view: &'a Value, path: &str) -> Option<&'a Value> {
    path.split('.').try_fold(view, |v, part| v.get(part))
}

/// `{"voice.brain": "live"}` as the nested patch `{"voice": {"brain": "live"}}`.
pub fn patch_of(changes: &Map<String, Value>) -> Value {
    let mut patch = Value::Object(Map::new());
    for (key, value) in changes {
        let nested = key.rsplit('.').fold(value.clone(), |inner, part| json!({ part: inner }));
        crate::settings::merge_patch(&mut patch, &nested);
    }
    patch
}

/// The `n` known keys nearest to `key` (case ignored; a key that holds the typed one first).
pub fn nearest(key: &str, known: &[String], n: usize) -> Vec<String> {
    let lower = key.to_lowercase();
    let mut scored: Vec<(usize, &String)> = known
        .iter()
        .map(|k| {
            let kl = k.to_lowercase();
            let leaf = kl.rsplit('.').next().unwrap_or("");
            let d = edit_distance(&lower, &kl).min(edit_distance(&lower, leaf) + 1);
            (if kl.contains(&lower) { 0 } else { d }, k)
        })
        .collect();
    scored.sort();
    scored.into_iter().take(n).map(|(_, k)| k.clone()).collect()
}
