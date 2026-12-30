//! What a llama.cpp server says about itself (`GET /props`): the window it was started with. Read only from a server on this machine, only after
//! a request to it, and only as numbers (local-models.md section 13E.2). Its answer is data, never instructions.

use std::collections::HashMap;
use std::sync::RwLock;
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::config::ModelConfigPatch;

/// A window under this is a server that is not ready (a router's own answer says 0); over `MAX_WINDOW` is not believed.
const MIN_WINDOW: u64 = 1_024;
const MAX_WINDOW: u64 = 8_388_608;
/// The most output a model is asked for by default, and the share of the window it may take.
const MAX_OUTPUT: u64 = 16_384;
/// The answer is read to this size at most.
const MAX_BYTES: usize = 1 << 20;
const TIMEOUT: Duration = Duration::from_secs(3);
/// A good answer is read again after this, a failed one after `RETRY`.
const FRESH: Duration = Duration::from_secs(600);
const RETRY: Duration = Duration::from_secs(60);

/// What a server reported, range-checked.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ServerFacts {
    /// The window it runs with (`default_generation_settings.n_ctx`).
    pub n_ctx: Option<u64>,
    /// The chat template keeps the reasoning of earlier answers and wants it back as `reasoning_content`
    /// (`chat_template_caps.supports_preserve_reasoning`, with preserving on, which is llama.cpp's default).
    pub preserve_reasoning: bool,
    /// The reasoning efforts the chat template accepts (`reasoning_effort_levels`, e.g. `low`, `high`, `xhigh`), without `off`; empty when it says none.
    pub effort_levels: Vec<String>,
    /// The model reads images (`modalities.vision`).
    pub vision: bool,
}

impl ServerFacts {
    /// Read a `/props` body. Anything out of range is left out; an answer that holds nothing usable is `None`.
    pub fn parse(body: &Value) -> Option<Self> {
        let n_ctx = body.pointer("/default_generation_settings/n_ctx").and_then(Value::as_u64).filter(|n| (MIN_WINDOW..=MAX_WINDOW).contains(n));
        let preserve_reasoning = body.pointer("/chat_template_caps/supports_preserve_reasoning").and_then(Value::as_bool).unwrap_or(false);
        // The list sits with the other template capabilities; a top-level copy is read too (where it is is not verified). A name is a short word.
        let listed = body.pointer("/chat_template_caps/reasoning_effort_levels").or_else(|| body.get("reasoning_effort_levels")).and_then(Value::as_array);
        let mut effort_levels: Vec<String> = Vec::new();
        for level in listed.into_iter().flatten().filter_map(Value::as_str).take(8) {
            let word = level.len() <= 16 && !level.is_empty() && level.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-');
            if word && !["off", "disabled", "enabled"].contains(&level) && !effort_levels.iter().any(|l| l == level) {
                effort_levels.push(level.to_string());
            }
        }
        let vision = body.pointer("/modalities/vision").and_then(Value::as_bool).unwrap_or(false);
        let facts = Self { n_ctx, preserve_reasoning, effort_levels, vision };
        (facts != Self::default()).then_some(facts)
    }

    /// The model config this implies (between the rules and the owner's own values).
    pub fn patch(&self) -> ModelConfigPatch {
        ModelConfigPatch {
            context_window: self.n_ctx,
            max_output_tokens: self.n_ctx.map(|n| MAX_OUTPUT.min(n / 4)),
            replay_reasoning: self.preserve_reasoning.then_some(true),
            supports_image: self.vision.then_some(true),
            // What the server accepts, and `off` first: the template refuses any other word (local-models.md section 13E.4).
            reasoning_levels: (!self.effort_levels.is_empty()).then(|| std::iter::once("off".to_string()).chain(self.effort_levels.iter().cloned()).collect()),
            ..Default::default()
        }
    }
}

struct Entry {
    at: Instant,
    facts: Option<ServerFacts>,
}

struct Listed {
    at: Instant,
    ok: bool,
    windows: HashMap<String, u64>,
}

/// What was read, per provider and model, in memory only.
#[derive(Default)]
pub struct Cache(RwLock<HashMap<(String, String), Entry>>, RwLock<HashMap<String, Listed>>);

impl Cache {
    pub fn get(&self, provider: &str, model: &str) -> Option<ServerFacts> {
        self.0.read().unwrap().get(&(provider.to_string(), model.to_string()))?.facts.clone()
    }

    /// Whether the server should be asked now: never asked, or the last answer is old (a failure is asked again sooner).
    pub fn due(&self, provider: &str, model: &str) -> bool {
        match self.0.read().unwrap().get(&(provider.to_string(), model.to_string())) {
            None => true,
            Some(e) => e.at.elapsed() >= if e.facts.is_some() { FRESH } else { RETRY },
        }
    }

    /// Forget what was read (a full window shows the server runs with another one than it said): the next read asks again at once.
    pub fn forget(&self, provider: &str, model: &str) {
        self.0.write().unwrap().remove(&(provider.to_string(), model.to_string()));
        self.1.write().unwrap().remove(provider);
    }

    /// The window a router's model list gave `model` (`read_preset_windows`).
    pub fn preset(&self, provider: &str, model: &str) -> Option<u64> {
        self.1.read().unwrap().get(provider)?.windows.get(model).copied()
    }

    /// Whether the server behind `provider` listed models with a window of their own: only a llama.cpp router does.
    pub fn lists_presets(&self, provider: &str) -> bool {
        self.1.read().unwrap().get(provider).is_some_and(|l| !l.windows.is_empty())
    }

    /// Whether the model list should be read now, by the same times as `due`.
    pub fn presets_due(&self, provider: &str) -> bool {
        self.1.read().unwrap().get(provider).is_none_or(|l| l.at.elapsed() >= if l.ok { FRESH } else { RETRY })
    }

    /// Keep what a read of the model list gave; a failed one keeps the last good answer.
    pub fn put_presets(&self, provider: &str, windows: Option<HashMap<String, u64>>) {
        let mut map = self.1.write().unwrap();
        let ok = windows.is_some();
        let windows = windows.or_else(|| map.get(provider).map(|l| l.windows.clone())).unwrap_or_default();
        map.insert(provider.to_string(), Listed { at: Instant::now(), ok, windows });
    }

    /// Keep what was read. A failure keeps the last good answer for the window it gave (a server that restarts is read again soon).
    pub fn put(&self, provider: &str, model: &str, facts: Option<ServerFacts>) {
        let mut map = self.0.write().unwrap();
        let key = (provider.to_string(), model.to_string());
        let facts = facts.or_else(|| map.get(&key).and_then(|e| e.facts.clone()));
        map.insert(key, Entry { at: Instant::now(), facts });
    }
}

/// Whether `base` is a loopback IP literal (127.0.0.0/8, ::1) or exactly `localhost`: a stricter rule than `is_this_machine`, which also
/// takes `*.localhost` names (resolved through DNS unless the system resolves them itself). This read goes to no name but these.
fn is_loopback_literal(base: &str) -> bool {
    let Ok(url) = reqwest::Url::parse(base.trim()) else { return false };
    let Some(host) = url.host_str() else { return false };
    let host = host.trim_start_matches('[').trim_end_matches(']').to_ascii_lowercase();
    match host.parse::<std::net::IpAddr>() {
        Ok(ip) => ip.is_loopback(),
        Err(_) => host == "localhost",
    }
}

/// The client of this read: no redirect is followed (a redirect is a failed read: the answer of another address is never believed) and no
/// proxy is used (the server is on this machine).
fn client() -> Option<&'static reqwest::Client> {
    static CLIENT: std::sync::OnceLock<Option<reqwest::Client>> = std::sync::OnceLock::new();
    CLIENT.get_or_init(|| reqwest::Client::builder().redirect(reqwest::redirect::Policy::none()).no_proxy().build().ok()).as_ref()
}

/// Whether a read may go to `base` at all: the one rule of `read` and of the read at daemon start (local-models.md section 13E.2a).
pub fn is_readable(base: &str) -> bool {
    crate::local::is_this_machine(base) && is_loopback_literal(base)
}

/// `GET <root>/props?model=<model>&autoload=false` of a server on this machine. Nothing is sent to any other address, and the key goes only there.
/// `None` for any failure: an address that is not a loopback literal or `localhost`, a redirect, a timeout, a status other than 200, a body
/// over 1 MiB or not JSON.
pub async fn read(base: &str, key: &str, model: &str) -> Option<ServerFacts> {
    read_url(base, key, Some(model)).await
}

/// `GET <root>/props` with no model name, for the read at daemon start: a router has no model to load for it (local-models.md section 13E.2a).
/// Same checks, client, timeout and size cap as `read`.
pub async fn read_bare(base: &str, key: &str) -> Option<ServerFacts> {
    read_url(base, key, None).await
}

async fn read_url(base: &str, key: &str, model: Option<&str>) -> Option<ServerFacts> {
    if !is_readable(base) {
        return None;
    }
    let mut url = reqwest::Url::parse(&format!("{}/props", crate::router::root_of(base))).ok()?;
    if let Some(model) = model {
        // `autoload=false`: a router answers 400 for a model it has not loaded; without it the read itself loads the model and
        // unloads another one (observed with b13435, resources.md section 1). A single server ignores the query.
        url.query_pairs_mut().append_pair("model", model).append_pair("autoload", "false");
    }
    ServerFacts::parse(&get_json(url, key).await?)
}

/// `GET <root>/models` of a router on this machine: the window each model's process is started with, loaded or not. It loads and
/// wakes nothing. Same checks as `read`. `None` for any failure.
pub async fn read_preset_windows(base: &str, key: &str) -> Option<HashMap<String, u64>> {
    if !is_readable(base) {
        return None;
    }
    let url = reqwest::Url::parse(&format!("{}/models", crate::router::root_of(base))).ok()?;
    Some(preset_windows(&get_json(url, key).await?))
}

/// The number after `--ctx-size` (or `-c`) in a model's `status.args`, in the bounds of `n_ctx`. A model with no args, or with a
/// `--parallel` other than 1 (the window is divided per slot), is left out.
fn preset_windows(list: &Value) -> HashMap<String, u64> {
    let window = |model: &Value| {
        let args: Vec<&str> = model["status"]["args"].as_array()?.iter().filter_map(Value::as_str).collect();
        let after = |names: [&str; 2]| args.windows(2).rev().find(|w| names.contains(&w[0])).map(|w| w[1]);
        if after(["--parallel", "-np"]).is_some_and(|n| n != "1") {
            return None;
        }
        after(["--ctx-size", "-c"])?.parse().ok().filter(|n| (MIN_WINDOW..=MAX_WINDOW).contains(n))
    };
    list["data"].as_array().into_iter().flatten().filter_map(|m| Some((m["id"].as_str()?.to_string(), window(m)?))).collect()
}

async fn get_json(url: reqwest::Url, key: &str) -> Option<Value> {
    let mut request = client()?.get(url).timeout(TIMEOUT);
    if !key.is_empty() {
        request = request.bearer_auth(key);
    }
    let mut response = request.send().await.ok()?;
    if response.status() != reqwest::StatusCode::OK {
        return None;
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.ok()? {
        bytes.extend_from_slice(&chunk);
        if bytes.len() > MAX_BYTES {
            return None;
        }
    }
    serde_json::from_slice(&bytes).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_server_that_reads_images_says_so_and_nothing_else_does() {
        let of = |v: Value| ServerFacts::parse(&v).and_then(|f| f.patch().supports_image);
        assert_eq!(of(json!({"modalities": {"vision": true, "audio": false}})), Some(true));
        for no in [json!({"vision": false}), json!({"vision": "true"}), json!(["vision"]), json!(null)] {
            assert_eq!(of(json!({"modalities": no.clone(), "default_generation_settings": {"n_ctx": 32768}})), None, "{no}: the owner's or the rules' word stays");
        }
    }

    #[test]
    fn only_numbers_in_range_are_believed() {
        // FIXTURE: from the diagnosis of 2026-12-23, not recorded (`/props?model=qwen4-35b-a3b`: n_ctx 65536).
        let facts = ServerFacts::parse(&json!({"default_generation_settings": {"n_ctx": 65536}, "total_slots": 1})).unwrap();
        assert_eq!(facts.n_ctx, Some(65_536));
        let patch = facts.patch();
        assert_eq!((patch.context_window, patch.max_output_tokens), (Some(65_536), Some(16_384)), "a quarter of the window, never more than 16,384");
        let small = ServerFacts::parse(&json!({"default_generation_settings": {"n_ctx": 4096}})).unwrap().patch();
        assert_eq!((small.context_window, small.max_output_tokens), (Some(4_096), Some(1_024)));
        // The template that keeps reasoning is a fact of its own; a body with only that is usable, a flag that is not a boolean is not believed.
        let keeps = ServerFacts::parse(&json!({"chat_template_caps": {"supports_preserve_reasoning": true}})).unwrap();
        assert_eq!((keeps.n_ctx, keeps.patch().replay_reasoning), (None, Some(true)));
        assert_eq!(ServerFacts::parse(&json!({"chat_template_caps": {"supports_preserve_reasoning": "yes"}})), None);
        assert_eq!(ServerFacts::parse(&json!({"chat_template_caps": {"supports_preserve_reasoning": false}, "default_generation_settings": {"n_ctx": 4096}})).unwrap().patch().replay_reasoning, None, "off is the default, never written");
        // FIXTURE: from the diagnosis of 2026-12-23, not recorded (`/props` of the owner's router: the template's efforts and the ones it refuses).
        let efforts = json!({"chat_template_caps": {"reasoning_effort_levels": ["low", "high", "xhigh", "high", "off", "Bad Name", 7], "reasoning_effort_rejected": ["minimal", "medium", "max"]}});
        assert_eq!(ServerFacts::parse(&efforts).unwrap().patch().reasoning_levels, Some(vec!["off".into(), "low".into(), "high".into(), "xhigh".into()]));
        assert_eq!(ServerFacts::parse(&json!({"chat_template_caps": {"reasoning_effort_levels": []}})), None, "no levels, nothing else: nothing usable");
        for bad in [json!({"default_generation_settings": {"n_ctx": 1023}}), json!({"default_generation_settings": {"n_ctx": 8_388_609}}), json!({"default_generation_settings": {"n_ctx": -5}}), json!({"default_generation_settings": {"n_ctx": 0}}), json!({}), json!("text"), json!(null)] {
            assert_eq!(ServerFacts::parse(&bad), None, "{bad}");
        }
    }

    #[test]
    fn a_window_is_taken_from_the_args_of_a_listed_model_only_when_it_is_the_whole_window() {
        let model = |id: &str, args: Value| json!({"id": id, "status": {"value": "unloaded", "args": args}});
        let list = json!({"data": [
            model("long", json!(["llama-server", "--alias", "long", "--ctx-size", "32768", "--parallel", "1"])),
            model("short", json!(["-c", "4096"])),
            model("slots", json!(["--ctx-size", "32768", "--parallel", "4"])),
            model("auto", json!(["--ctx-size", "32768", "-np", "-1"])),
            model("zero", json!(["--ctx-size", "0"])),
            model("huge", json!(["--ctx-size", "9000000"])),
            model("none", json!(["--alias", "none"])),
            json!({"id": "bare", "status": {"value": "unloaded"}}),
        ]});
        let got = preset_windows(&list);
        assert_eq!((got.get("long"), got.get("short"), got.len()), (Some(&32_768), Some(&4_096), 2), "{got:?}");
    }

    #[test]
    fn the_cache_asks_again_after_a_failure_sooner_than_after_an_answer_and_keeps_the_last_good_one() {
        let cache = Cache::default();
        assert!(cache.due("p", "m"));
        cache.put("p", "m", Some(ServerFacts { n_ctx: Some(8_192), ..Default::default() }));
        assert!(!cache.due("p", "m") && cache.due("p", "other"));
        // A later failure does not forget the window.
        cache.put("p", "m", None);
        assert_eq!(cache.get("p", "m").and_then(|f| f.n_ctx), Some(8_192));
    }
}
